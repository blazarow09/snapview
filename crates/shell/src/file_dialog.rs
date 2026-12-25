//! The Open and Save As dialogs.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FILEOPENDIALOGOPTIONS, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
    FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_STRICTFILETYPES, FileOpenDialog, FileSaveDialog,
    IFileDialog, IFileOpenDialog, IFileSaveDialog, SIGDN_FILESYSPATH,
};
use windows::core::{HSTRING, Interface, PCWSTR};

use crate::com::{Apartment, Explain, is_cancelled, shell_item, take_path};
use crate::formats::FORMATS;

/// One entry in the "Save as type" list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveType<'a> {
    pub name: &'a str,
    /// Without the dot. The first one is added to a name typed without an extension.
    pub extensions: &'a [&'a str],
}

/// Asks for a picture to open. `None` means the user cancelled.
pub fn open_image_dialog(owner: HWND) -> Result<Option<PathBuf>, String> {
    const FAILURE: &str = "The Open window could not be shown";
    let _apartment = Apartment::enter()?;
    let mut filters = Filters::default();
    let every: Vec<_> = FORMATS
        .iter()
        .flat_map(|format| format.extensions)
        .copied()
        .collect();
    filters.add("All pictures", &every);
    for format in FORMATS {
        filters.add(format.name, format.extensions);
    }
    filters.add_pattern("All files", "*.*");

    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).explain(FAILURE)?;
        dialog.SetFileTypes(&filters.specs()).explain(FAILURE)?;
        show(&dialog.cast().explain(FAILURE)?, owner, FOS_FILEMUSTEXIST).explain(FAILURE)
    }
}

/// Asks where to save, starting in the folder and with the name of `suggested`. Windows confirms
/// before an existing file is chosen. The returned path has an extension of the chosen type.
/// `None` means the user cancelled.
pub fn save_image_dialog(
    owner: HWND,
    suggested: &Path,
    types: &[SaveType],
) -> Result<Option<PathBuf>, String> {
    const FAILURE: &str = "The Save As window could not be shown";
    let _apartment = Apartment::enter()?;
    let mut filters = Filters::default();
    for kind in types {
        filters.add(kind.name, kind.extensions);
    }
    let (selected, extension) = initial_type(suggested, types);
    let mut name = suggested.file_stem().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(extension);

    unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL).explain(FAILURE)?;
        dialog.SetFileTypes(&filters.specs()).explain(FAILURE)?;
        dialog
            .SetFileTypeIndex(selected as u32 + 1)
            .explain(FAILURE)?;
        // This also makes the dialog change the extension when the user picks another type.
        dialog
            .SetDefaultExtension(&HSTRING::from(extension))
            .explain(FAILURE)?;
        dialog.SetFileName(&HSTRING::from(name)).explain(FAILURE)?;
        if let Some(folder) = suggested
            .parent()
            .and_then(|folder| shell_item(folder).ok())
        {
            dialog.SetFolder(&folder).explain(FAILURE)?;
        }
        show(
            &dialog.cast().explain(FAILURE)?,
            owner,
            FOS_OVERWRITEPROMPT | FOS_STRICTFILETYPES,
        )
        .explain(FAILURE)
    }
}

/// The type that matches the suggested name and the extension to start with; the first type if none
/// matches.
fn initial_type<'a>(suggested: &Path, types: &[SaveType<'a>]) -> (usize, &'a str) {
    let current = suggested
        .extension()
        .and_then(|text| text.to_str())
        .unwrap_or("");
    types
        .iter()
        .enumerate()
        .find_map(|(index, kind)| {
            let known = kind
                .extensions
                .iter()
                .find(|known| known.eq_ignore_ascii_case(current))?;
            Some((index, *known))
        })
        .or_else(|| Some((0, *types.first()?.extensions.first()?)))
        .unwrap_or((0, ""))
}

fn show(
    dialog: &IFileDialog,
    owner: HWND,
    options: FILEOPENDIALOGOPTIONS,
) -> windows::core::Result<Option<PathBuf>> {
    unsafe {
        dialog.SetOptions(
            dialog.GetOptions()?
                | options
                | FOS_FORCEFILESYSTEM
                | FOS_PATHMUSTEXIST
                | FOS_NOCHANGEDIR,
        )?;
        match dialog.Show(Some(owner)) {
            Ok(()) => {
                let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
                Ok(Some(take_path(path)))
            }
            Err(error) if is_cancelled(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// Owns the strings that `COMDLG_FILTERSPEC` points to.
#[derive(Default)]
struct Filters(Vec<(HSTRING, HSTRING)>);

impl Filters {
    fn add(&mut self, name: &str, extensions: &[&str]) {
        let patterns: Vec<_> = extensions.iter().map(|text| format!("*.{text}")).collect();
        self.add_pattern(name, &patterns.join(";"));
    }

    fn add_pattern(&mut self, name: &str, pattern: &str) {
        self.0.push((name.into(), pattern.into()));
    }

    fn specs(&self) -> Vec<COMDLG_FILTERSPEC> {
        self.0
            .iter()
            .map(|(name, pattern)| COMDLG_FILTERSPEC {
                pszName: PCWSTR(name.as_ptr()),
                pszSpec: PCWSTR(pattern.as_ptr()),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_starts_with_the_type_of_the_suggested_name() {
        let types = [
            SaveType {
                name: "PNG",
                extensions: &["png"],
            },
            SaveType {
                name: "JPEG",
                extensions: &["jpg", "jpeg"],
            },
        ];
        assert_eq!(initial_type(Path::new("a.JPEG"), &types), (1, "jpeg"));
        assert_eq!(initial_type(Path::new("a.cr2"), &types), (0, "png"));
        assert_eq!(initial_type(Path::new("a"), &[]), (0, ""));
    }
}
