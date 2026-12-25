//! File Explorer and the Properties dialog.

use std::path::Path;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::{
    SHGetIDListFromObject, SHOP_FILEPATH, SHObjectProperties, SHOpenFolderAndSelectItems,
};

use crate::com::{Apartment, Explain, display_name, shell_item, shell_path};
use windows::Win32::System::Com::CoTaskMemFree;

/// Opens the file's folder in File Explorer with the file selected. Can take a second or more when
/// Explorer has no window open yet.
pub fn show_in_explorer(path: &Path) -> Result<(), String> {
    let _apartment = Apartment::enter()?;
    let failure = format!(
        "“{}” could not be shown in File Explorer",
        display_name(path)
    );
    let item = shell_item(path)?;
    unsafe {
        let id_list = SHGetIDListFromObject(&item).explain(&failure)?;
        // With no children given, the function opens the parent and selects the item itself.
        let opened = SHOpenFolderAndSelectItems(id_list, None, 0);
        CoTaskMemFree(Some(id_list.cast()));
        opened.explain(&failure)
    }
}

/// Shows the file's Properties dialog. Returns at once; the dialog lives on a thread of its own and
/// closes when the process ends.
pub fn show_properties(owner: HWND, path: &Path) -> Result<(), String> {
    let _apartment = Apartment::enter()?;
    let name = shell_path(path)?;
    // SHObjectProperties reports success for a file that does not exist.
    shell_item(path)?;
    unsafe { SHObjectProperties(Some(owner), SHOP_FILEPATH, &name, None) }
        .ok()
        .explain(&format!(
            "The properties of “{}” could not be shown",
            display_name(path)
        ))
}
