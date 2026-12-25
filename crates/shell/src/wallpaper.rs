//! Desktop background and lock screen.
//!
//! Windows reads the file itself, so it has to be a format that Windows has a codec for. For an
//! edited picture, or a format only SnapView can read, save a PNG or JPEG copy that stays on disk
//! and pass that.

use std::path::Path;

use windows::Storage::StorageFile;
use windows::System::UserProfile::LockScreen;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};

use crate::com::{Apartment, Explain, shell_item, shell_path};

/// Shows the picture on every monitor. The user's fit setting (fill, fit, centre...) is kept.
pub fn set_desktop_background(path: &Path) -> Result<(), String> {
    const FAILURE: &str = "The desktop background could not be changed";
    let _apartment = Apartment::enter()?;
    shell_item(path)?;
    let name = shell_path(path)?;
    unsafe {
        let wallpaper: IDesktopWallpaper =
            CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL).explain(FAILURE)?;
        wallpaper.SetWallpaper(None, &name).explain(FAILURE)
    }
}

/// Sets the lock screen picture. Blocks until Windows has taken its own copy of the file.
pub fn set_lock_screen(path: &Path) -> Result<(), String> {
    let name = shell_path(path)?;
    // A thread that never joined an apartment, so that waiting cannot block a message loop that the
    // operation depends on.
    std::thread::spawn(move || {
        let file = StorageFile::GetFileFromPathAsync(&name)?.join()?;
        LockScreen::SetImageFileAsync(&file)?.join()
    })
    .join()
    .map_err(|_| "The lock screen picture could not be changed.".to_string())?
    .explain("The lock screen picture could not be changed")
}
