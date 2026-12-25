//! Registering SnapView for the current user as an application that opens pictures.
//!
//! This makes SnapView available in "Open with" and in Settings > Default apps. The default itself
//! is the user's choice: Windows protects it, and nothing here touches it.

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

    /// Removes everything [`register`](Self::register) added and nothing else.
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

    fn remove(&self) -> WindowsResult<()> {
        self.open(REGISTERED_APPLICATIONS, |key| key.delete_value(NAME))?;
        delete_tree(&self.path(CAPABILITIES))?;
        delete_if_empty(&self.path(APPLICATION_DATA))?;
        for format in FORMATS {
            for extension in format.extensions {
                // Other applications share these keys. An empty one means nothing to Windows.
                let list = open_with_list(extension);
                self.open(&list, |key| key.delete_value(format.prog_id))?;
                delete_if_empty(&self.path(&list))?;
                delete_if_empty(&self.path(&format!(r"Software\Classes\.{extension}")))?;
            }
            delete_tree(&self.path(&format!(r"Software\Classes\{}", format.prog_id)))?;
        }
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
