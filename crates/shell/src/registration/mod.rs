//! Registering SnapView for the current user as an application that opens pictures.
//!
//! This makes SnapView available in "Open with" and in Settings > Default apps. Once a file type has
//! a default that the user or Windows chose, Windows lets only the user change it, in Settings.
//! [`Registration::make_default`] takes the types without such a choice and leaves the others alone.

mod key;

use std::path::Path;

use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{Error, HSTRING, Result as WindowsResult, w};

use crate::com::{Apartment, Explain, shell_path};
use crate::formats::FORMATS;
use key::{Key, delete_if_empty, delete_tree};

const NAME: &str = "SnapView";
const DESCRIPTION: &str = "Fast picture viewer";
const APPLICATIONS: &str = r"Software\Classes\Applications";
const APPLICATION: &str = r"Software\Classes\Applications\snapview.exe";
const APPLICATION_DATA: &str = r"Software\SnapView";
const CAPABILITIES: &str = r"Software\SnapView\Capabilities";
const REGISTERED_APPLICATIONS: &str = r"Software\RegisteredApplications";
/// What the types that [`Registration::make_default`] took opened with before, by extension.
const PREVIOUS: &str = r"Software\SnapView\PreviousDefaults";
const CHOICES: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts";

/// The set of registry keys that make up the registration.
pub struct Registration {
    /// Put before every path. Empty for the real registration.
    root: String,
}

impl Registration {
    /// The real registration of the current user.
    pub fn current_user() -> Self {
        Self {
            root: String::new(),
        }
    }

    /// The same keys below `HKEY_CURRENT_USER\<key>`, where Windows does not look. For tests.
    pub fn under(key: &str) -> Self {
        Self {
            root: format!(r"{key}\"),
        }
    }

    /// Adds or updates the registration so that pictures open with the program `exe`.
    pub fn register(&self, exe: &Path) -> Result<(), String> {
        let exe = shell_path(exe)?.to_string_lossy();
        self.write(&exe)
            .explain("SnapView could not be registered")?;
        self.notify();
        Ok(())
    }

    /// Registers `exe` and makes it the default for every type that has no protected choice.
    /// Returns how many types the user still has to change in Settings.
    pub fn make_default(&self, exe: &Path) -> Result<usize, String> {
        self.register(exe)?;
        let left = self
            .take_free_types()
            .explain("SnapView could not be made the default")?;
        self.notify();
        Ok(left)
    }

    /// Removes everything [`register`](Self::register) and [`make_default`](Self::make_default)
    /// added and nothing else.
    pub fn unregister(&self) -> Result<(), String> {
        self.remove()
            .explain("The registration of SnapView could not be removed")?;
        self.notify();
        Ok(())
    }

    /// True if pictures would open with the program `exe`. False if there is no registration or it
    /// points to another place, for example because the program was moved.
    pub fn is_registered(&self, exe: &Path) -> bool {
        let Ok(exe) = shell_path(exe) else {
            return false;
        };
        let registered = self.open(REGISTERED_APPLICATIONS, |key| key.get(NAME));
        let command = self.open(&format!(r"{APPLICATION}\shell\open\command"), |key| {
            key.get("")
        });
        matches!(registered, Ok(Some(Some(_))))
            && matches!(command, Ok(Some(Some(text))) if text == open_command(&exe.to_string_lossy()))
    }

    fn write(&self, exe: &str) -> WindowsResult<()> {
        let icon = format!("{exe},0");
        let command = open_command(exe);

        let application = self.create(APPLICATION)?;
        application.set("FriendlyAppName", NAME)?;
        self.create(&format!(r"{APPLICATION}\DefaultIcon"))?
            .set("", &icon)?;
        self.create(&format!(r"{APPLICATION}\shell\open\command"))?
            .set("", &command)?;
        let supported_types = self.create(&format!(r"{APPLICATION}\SupportedTypes"))?;

        let capabilities = self.create(CAPABILITIES)?;
        capabilities.set("ApplicationName", NAME)?;
        capabilities.set("ApplicationDescription", DESCRIPTION)?;
        capabilities.set("ApplicationIcon", &icon)?;
        let associations = self.create(&format!(r"{CAPABILITIES}\FileAssociations"))?;

        for format in FORMATS {
            let class = format!(r"Software\Classes\{}", format.prog_id);
            self.create(&class)?.set("", format.name)?;
            self.create(&format!(r"{class}\DefaultIcon"))?
                .set("", &icon)?;
            self.create(&format!(r"{class}\shell\open"))?
                .set("FriendlyAppName", NAME)?;
            self.create(&format!(r"{class}\shell\open\command"))?
                .set("", &command)?;
            for extension in format.extensions {
                supported_types.set(&format!(".{extension}"), "")?;
                associations.set(&format!(".{extension}"), format.prog_id)?;
                self.create(&open_with_list(extension))?
                    .set(format.prog_id, "")?;
            }
        }

        // Last, so that Windows never sees a registration that is only half written.
        self.create(REGISTERED_APPLICATIONS)?
            .set(NAME, CAPABILITIES)
    }

    fn take_free_types(&self) -> WindowsResult<usize> {
        let mut left = 0;
        for format in FORMATS {
            for extension in format.extensions {
                if let Some(chosen) = self.protected_choice(extension)? {
                    left += usize::from(chosen != format.prog_id);
                    continue;
                }
                let class = self.create(&class_of(extension))?;
                let current = class.get("")?.unwrap_or_default();
                if current != format.prog_id {
                    self.create(PREVIOUS)?.set(extension, &current)?;
                    class.set("", format.prog_id)?;
                }
            }
        }
        Ok(left)
    }

    /// What the type opens with by a choice that only the user can change. Newer versions of
    /// Windows keep it in the first of these places and ignore the second.
    fn protected_choice(&self, extension: &str) -> WindowsResult<Option<String>> {
        for place in [r"UserChoiceLatest\ProgId", "UserChoice"] {
            let path = self.path(&format!(r"{CHOICES}\.{extension}\{place}"));
            if let Some(key) = Key::open_to_read(&path)? {
                return Ok(Some(key.get("ProgId")?.unwrap_or_default()));
            }
        }
        Ok(None)
    }

    /// Undoes [`take_free_types`](Self::take_free_types), except where another application has
    /// become the default since.
    fn give_back(&self, extension: &str, prog_id: &str) -> WindowsResult<()> {
        let previous = self.open(PREVIOUS, |key| key.get(extension))?.flatten();
        self.open(&class_of(extension), |key| {
            if key.get("")?.as_deref() != Some(prog_id) {
                return Ok(());
            }
            match previous.as_deref() {
                None | Some("") => key.delete_value(""),
                Some(previous) => key.set("", previous),
            }
        })
        .map(drop)
    }

    fn remove(&self) -> WindowsResult<()> {
        self.open(REGISTERED_APPLICATIONS, |key| key.delete_value(NAME))?;
        delete_tree(&self.path(CAPABILITIES))?;
        for format in FORMATS {
            for extension in format.extensions {
                self.give_back(extension, format.prog_id)?;
                // Other applications share these keys. An empty one means nothing to Windows.
                let list = open_with_list(extension);
                self.open(&list, |key| key.delete_value(format.prog_id))?;
                delete_if_empty(&self.path(&list))?;
                delete_if_empty(&self.path(&class_of(extension)))?;
            }
            delete_tree(&self.path(&format!(r"Software\Classes\{}", format.prog_id)))?;
        }
        delete_tree(&self.path(PREVIOUS))?;
        delete_if_empty(&self.path(APPLICATION_DATA))?;
        delete_tree(&self.path(APPLICATION))?;
        delete_if_empty(&self.path(APPLICATIONS))
    }

    fn path(&self, path: &str) -> String {
        format!("{}{path}", self.root)
    }

    fn create(&self, path: &str) -> WindowsResult<Key> {
        Key::create(&self.path(path))
    }

    /// Runs `action` on the key if it exists.
    fn open<T>(
        &self,
        path: &str,
        action: impl FnOnce(&Key) -> WindowsResult<T>,
    ) -> WindowsResult<Option<T>> {
        Key::open(&self.path(path))?
            .as_ref()
            .map(action)
            .transpose()
    }

    fn notify(&self) {
        if self.root.is_empty() {
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
        }
    }
}

fn open_command(exe: &str) -> String {
    format!(r#""{exe}" "%1""#)
}

fn class_of(extension: &str) -> String {
    format!(r"Software\Classes\.{extension}")
}

fn open_with_list(extension: &str) -> String {
    format!(r"Software\Classes\.{extension}\OpenWithProgids")
}

/// Opens SnapView's page in Settings > Default apps, where the user can make it the default. Needs
/// the registration to exist; without it Windows shows the general page.
pub fn open_default_apps_settings() -> Result<(), String> {
    let _apartment = Apartment::enter()?;
    let page = HSTRING::from(format!("ms-settings:defaultapps?registeredAppUser={NAME}"));
    let result = unsafe { ShellExecuteW(None, w!("open"), &page, None, None, SW_SHOWNORMAL) };
    // The documented success test: any value above 32.
    if result.0 as usize > 32 {
        Ok(())
    } else {
        Err(Error::from_thread()).explain("Settings could not be opened")
    }
}
