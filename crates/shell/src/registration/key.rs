//! A small owner type for registry keys.

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_SZ,
    RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteTreeW, RegDeleteValueW,
    RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW, RegSetValueExW,
};
use windows::core::{Error, HSTRING, Result};

pub(crate) struct Key(HKEY);

impl Key {
    /// Opens a key under HKEY_CURRENT_USER, creating it if needed.
    pub fn create(path: &str) -> Result<Self> {
        let mut key = HKEY::default();
        unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                &HSTRING::from(path),
                None,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_READ | KEY_WRITE,
                None,
                &mut key,
                None,
            )
        }
        .ok()?;
        Ok(Self(key))
    }

    /// Opens a key under HKEY_CURRENT_USER, or returns `None` if there is none.
    pub fn open(path: &str) -> Result<Option<Self>> {
        Self::open_with(path, KEY_READ | KEY_WRITE)
    }

    /// Like [`open`](Self::open), for keys that may not be changed.
    pub fn open_to_read(path: &str) -> Result<Option<Self>> {
        Self::open_with(path, KEY_READ)
    }

    fn open_with(path: &str, access: REG_SAM_FLAGS) -> Result<Option<Self>> {
        let mut key = HKEY::default();
        let opened = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                &HSTRING::from(path),
                None,
                access,
                &mut key,
            )
        };
        found(opened.ok()).map(|found| found.map(|()| Self(key)))
    }

    /// Writes a text value. An empty name is the key's default value.
    pub fn set(&self, name: &str, value: &str) -> Result<()> {
        let bytes: Vec<u8> = value
            .encode_utf16()
            .chain([0])
            .flat_map(|unit| unit.to_le_bytes())
            .collect();
        unsafe { RegSetValueExW(self.0, &HSTRING::from(name), None, REG_SZ, Some(&bytes)) }.ok()
    }

    pub fn get(&self, name: &str) -> Result<Option<String>> {
        let name = HSTRING::from(name);
        let read = |buffer: Option<*mut u16>, size: &mut u32| unsafe {
            RegGetValueW(
                self.0,
                None,
                &name,
                RRF_RT_REG_SZ,
                None,
                buffer.map(|buffer| buffer.cast()),
                Some(size),
            )
            .ok()
        };
        let mut size = 0;
        if found(read(None, &mut size))?.is_none() {
            return Ok(None);
        }
        let mut text = vec![0; size.div_ceil(2) as usize];
        read(Some(text.as_mut_ptr()), &mut size)?;
        text.truncate((size / 2).saturating_sub(1) as usize);
        Ok(Some(String::from_utf16_lossy(&text)))
    }

    pub fn delete_value(&self, name: &str) -> Result<()> {
        found(unsafe { RegDeleteValueW(self.0, &HSTRING::from(name)) }.ok()).map(drop)
    }

    fn is_empty(&self) -> Result<bool> {
        let (mut keys, mut values) = (0, 0);
        unsafe {
            RegQueryInfoKeyW(
                self.0,
                None,
                None,
                None,
                Some(&mut keys),
                None,
                None,
                Some(&mut values),
                None,
                None,
                None,
                None,
            )
        }
        .ok()?;
        Ok(keys == 0 && values == 0)
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

/// Deletes the key with everything in it. A key that does not exist is fine.
pub(crate) fn delete_tree(path: &str) -> Result<()> {
    found(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(path)) }.ok()).map(drop)
}

/// Deletes the key only if it holds no values and no keys.
pub(crate) fn delete_if_empty(path: &str) -> Result<()> {
    match Key::open(path)? {
        Some(key) if key.is_empty()? => {
            unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(path)) }.ok()
        }
        _ => Ok(()),
    }
}

fn found<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if is_missing(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

fn is_missing(error: &Error) -> bool {
    error.code() == ERROR_FILE_NOT_FOUND.to_hresult()
}
