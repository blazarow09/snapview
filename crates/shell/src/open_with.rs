//! "Open with": the applications registered for a file and the system's own dialog.

use std::path::{Path, PathBuf};

use pixels::Pixels;
use windows::Win32::Foundation::{HWND, SIZE};
use windows::Win32::UI::Shell::{
    ASSOC_FILTER_RECOMMENDED, IAssocHandler, IObjectWithAppUserModelID, IShellItemImageFactory,
    OAIF_ALLOW_REGISTRATION, OAIF_EXEC, OPENASINFO, SHAssocEnumHandlers,
    SHCreateItemFromParsingName, SHOpenWithDialog, SIIGBF_ICONONLY,
};
use windows::core::{HSTRING, Interface, PCWSTR};

use crate::com::{
    Apartment, Explain, data_object, display_name, is_cancelled, shell_item, shell_path, take_path,
    take_string,
};
use crate::raster::take_bitmap;

/// An application that can open a file. Holds a COM object, so it stays on the thread that listed it,
/// and that thread must keep COM initialised for as long as the value lives.
pub struct App {
    name: String,
    handler: IAssocHandler,
}

impl App {
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The application's icon, `size` pixels square. Loading takes a few milliseconds from disk, so
    /// keep the result.
    pub fn icon(&self, size: u32) -> Option<Pixels> {
        let source = self.icon_source()?;
        let square = SIZE {
            cx: size as i32,
            cy: size as i32,
        };
        unsafe {
            let factory: IShellItemImageFactory =
                SHCreateItemFromParsingName(&source, None).ok()?;
            take_bitmap(factory.GetImage(square, SIIGBF_ICONONLY).ok()?)
        }
    }

    /// Opens the file in this application.
    pub fn open(&self, file: &Path) -> Result<(), String> {
        let failure = format!(
            "“{}” could not be opened with {}",
            display_name(file),
            self.name
        );
        unsafe { self.handler.Invoke(&data_object(file)?) }.explain(&failure)
    }

    /// The shell's name for the application itself, whose icon is the one the user knows: the
    /// program file, or the Start menu entry of a Store app.
    fn icon_source(&self) -> Option<HSTRING> {
        let program = self.program();
        if program.is_absolute() {
            return Some(HSTRING::from(program.as_path()));
        }
        let app: IObjectWithAppUserModelID = self.handler.cast().ok()?;
        let id = take_string(unsafe { app.GetAppID() }.ok()?);
        Some(HSTRING::from(format!(
            "shell:AppsFolder\\{}",
            id.to_string_lossy()
        )))
    }

    fn program(&self) -> PathBuf {
        unsafe { self.handler.GetName() }
            .map(take_path)
            .unwrap_or_default()
    }
}

/// The applications Windows recommends for this kind of file, without SnapView itself.
pub fn apps_for(file: &Path) -> Result<Vec<App>, String> {
    let _apartment = Apartment::enter()?;
    let Some(extension) = file.extension() else {
        return Ok(Vec::new());
    };
    let mut dotted = std::ffi::OsString::from(".");
    dotted.push(extension);

    let this_program = std::env::current_exe().unwrap_or_default();
    let mut apps = Vec::new();
    unsafe {
        let handlers = SHAssocEnumHandlers(&HSTRING::from(&dotted), ASSOC_FILTER_RECOMMENDED)
            .explain("The list of apps could not be read")?;
        loop {
            let mut next = [None];
            if handlers.Next(&mut next, None).is_err() {
                break;
            }
            let [Some(handler)] = next else { break };
            let Ok(name) = handler.GetUIName() else {
                continue;
            };
            let app = App {
                name: take_string(name).to_string_lossy().into_owned(),
                handler,
            };
            // Without an icon source it is the leftover of a program that is no longer installed.
            if app.icon_source().is_some()
                && !app
                    .program()
                    .as_os_str()
                    .eq_ignore_ascii_case(&this_program)
            {
                apps.push(app);
            }
        }
    }
    Ok(apps)
}

/// Shows the system's "Open with" window, which opens the file in the application the user picks.
pub fn show_open_with_dialog(owner: HWND, file: &Path) -> Result<(), String> {
    let _apartment = Apartment::enter()?;
    shell_item(file)?;
    let name = shell_path(file)?;
    let request = OPENASINFO {
        pcszFile: PCWSTR(name.as_ptr()),
        oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC,
        ..Default::default()
    };
    match unsafe { SHOpenWithDialog(Some(owner), &request) } {
        Err(error) if !is_cancelled(&error) => {
            Err(error).explain("The “Open with” window could not be shown")
        }
        _ => Ok(()),
    }
}
