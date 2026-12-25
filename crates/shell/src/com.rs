//! COM set-up, string and error helpers shared by the other modules.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{E_ABORT, ERROR_CANCELLED};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, IDataObject,
};
use windows::Win32::UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName};
use windows::core::{HSTRING, PWSTR};

/// Keeps the current thread in a single-threaded apartment, which the shell's objects require.
pub(crate) struct Apartment;

impl Apartment {
    pub fn enter() -> Result<Self, String> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
            .ok()
            .explain("Windows components could not be started")?;
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

pub(crate) trait Explain<T> {
    /// Turns a Windows error into "`what`: reason".
    fn explain(self, what: &str) -> Result<T, String>;
}

impl<T> Explain<T> for windows::core::Result<T> {
    fn explain(self, what: &str) -> Result<T, String> {
        self.map_err(|error| {
            let reason = error.message();
            let reason = reason.trim();
            if reason.is_empty() {
                format!("{what} (error {:#010x}).", error.code().0)
            } else {
                format!("{what}: {reason}")
            }
        })
    }
}

/// True for the errors that mean the user closed or cancelled the dialog.
pub(crate) fn is_cancelled(error: &windows::core::Error) -> bool {
    error.code() == ERROR_CANCELLED.to_hresult() || error.code() == E_ABORT
}

/// The file name for use in messages.
pub(crate) fn display_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// An absolute path in the form the shell accepts, which excludes the `\\?\` prefix that
/// `fs::canonicalize` adds.
///
/// Some files can only be named with that prefix: without it, Windows reads `Trip.\a.jpg` as
/// `Trip\a.jpg`. Those are refused, because the shell would act on the other file.
pub(crate) fn shell_path(path: &Path) -> Result<HSTRING, String> {
    let absolute = |path: &Path| {
        std::path::absolute(path)
            .map_err(|error| format!("“{}” is not a valid path: {error}", path.display()))
    };
    let full = absolute(path)?;
    let wide: Vec<u16> = full.as_os_str().encode_wide().collect();
    let unc = wide_literal(r"\\?\UNC\");
    let verbatim = wide_literal(r"\\?\");
    let plain = if let Some(rest) = wide.strip_prefix(unc.as_slice()) {
        [&wide_literal(r"\\"), rest].concat()
    } else if let Some(rest) = wide.strip_prefix(verbatim.as_slice()) {
        rest.to_vec()
    } else {
        wide
    };
    let plain = OsString::from_wide(&plain);
    if absolute(Path::new(&plain))?.as_os_str() != plain
        || has_ambiguous_name(&plain.to_string_lossy())
    {
        return Err(format!(
            "“{}” cannot be used here, because its name or the name of one of its folders ends \
             with a dot or a space or is reserved by Windows. Rename it first.",
            display_name(path)
        ));
    }
    Ok(HSTRING::from(plain.as_os_str()))
}

/// True if a part of the path is a name that Windows programs may take for another one.
fn has_ambiguous_name(path: &str) -> bool {
    path.split('\\').any(|name| {
        let stem = name.split('.').next().unwrap_or_default().trim_end();
        name.ends_with(['.', ' ']) || is_device_name(&stem.to_uppercase())
    })
}

fn is_device_name(stem: &str) -> bool {
    let numbered = |prefix| {
        stem.strip_prefix(prefix).is_some_and(|rest| {
            let mut rest = rest.chars();
            matches!(rest.next(), Some('0'..='9' | '¹' | '²' | '³')) && rest.next().is_none()
        })
    };
    matches!(stem, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || numbered("COM")
        || numbered("LPT")
}

fn wide_literal(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub(crate) fn shell_item(path: &Path) -> Result<IShellItem, String> {
    let name = shell_path(path)?;
    unsafe { SHCreateItemFromParsingName(&name, None) }
        .explain(&format!("“{}” could not be opened", display_name(path)))
}

pub(crate) fn data_object(path: &Path) -> Result<IDataObject, String> {
    unsafe { shell_item(path)?.BindToHandler(None, &BHID_DataObject) }
        .explain(&format!("“{}” could not be opened", display_name(path)))
}

/// Takes ownership of a string that Windows allocated for the caller.
pub(crate) fn take_string(text: PWSTR) -> OsString {
    if text.is_null() {
        return OsString::new();
    }
    unsafe {
        let owned = OsString::from_wide(text.as_wide());
        CoTaskMemFree(Some(text.0.cast()));
        owned
    }
}

pub(crate) fn take_path(text: PWSTR) -> PathBuf {
    take_string(text).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbatim_prefixes_are_removed() {
        let shown = |path: &str| shell_path(Path::new(path)).unwrap().to_string_lossy();
        assert_eq!(shown(r"\\?\C:\a\b.png"), r"C:\a\b.png");
        assert_eq!(
            shown(r"\\?\UNC\server\share\b.png"),
            r"\\server\share\b.png"
        );
        assert_eq!(shown(r"C:\a\..\b.png"), r"C:\b.png");
    }

    #[test]
    fn names_that_would_change_are_refused() {
        for path in [
            r"\\?\C:\Trip.\a.jpg",
            r"\\?\C:\Trip \a.jpg",
            r"\\?\C:\Trip\a.jpg.",
            r"\\?\C:\Trip\a.jpg ",
            r"\\?\C:\Trip\..\a.jpg",
            r"\\?\C:\Trip\NUL",
            r"\\?\C:\Trip\com1.jpg",
            r"\\?\C:\aux\a.jpg",
            r"\\?\UNC\server\share\Trip.\a.jpg",
            r"\\?\Volume{b75e2c83-0000-0000-0000-602f00000000}\a.jpg",
            r"C:\Trip \a.jpg",
        ] {
            assert!(shell_path(Path::new(path)).is_err(), "{path}");
        }
        for path in [
            r"\\?\C:\Trip.2024\.hidden\a b.c.jpg",
            r"\\?\C:\Console\com10.jpg",
            r"\\?\C:\",
        ] {
            assert!(shell_path(Path::new(path)).is_ok(), "{path}");
        }
    }
}
