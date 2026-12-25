//! Replaces files so that at every moment either the old or the new content is there in full.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::Foundation::{ERROR_CALL_NOT_IMPLEMENTED, ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED};
use windows::Win32::Storage::FileSystem::{REPLACEFILE_IGNORE_ACL_ERRORS, REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW};
use windows::core::HSTRING;

pub fn write(path: &Path, content: &[u8]) -> io::Result<()> {
    // Through a link, the file it points to is meant.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let (mut file, temp) = create_beside(&target, "tmp")?;
    let written = file.write_all(content).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| put_in_place(&temp, &target));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn put_in_place(temp: &Path, target: &Path) -> io::Result<()> {
    let Ok(old) = fs::metadata(target) else { return fs::rename(temp, target) };
    if old.permissions().readonly() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the file is read-only"));
    }
    // Permission to change the folder is enough to replace a file that may not be written to.
    OpenOptions::new().write(true).open(target)?;
    // Keeps permissions, creation date and other attributes, unlike a rename. The backup name matters: should
    // the last step fail, the old file is left there rather than under a name nobody knows.
    let backup = free_name(target, "bak");
    let flags = REPLACEFILE_IGNORE_MERGE_ERRORS | REPLACEFILE_IGNORE_ACL_ERRORS;
    let name = |path: &Path| HSTRING::from(path);
    let Err(error) = (unsafe { ReplaceFileW(&name(target), &name(temp), &name(&backup), flags, None, None) }) else {
        let _ = fs::remove_file(&backup);
        return Ok(());
    };
    if !target.exists() && backup.exists() {
        fs::rename(&backup, target)
            .map_err(|e| io::Error::new(e.kind(), format!("{e}. The original is now called {}", backup.display())))?;
    }
    // Some network drives do not know ReplaceFile. After any other error a rename might still succeed, but
    // against the permissions of the file, and these would be lost.
    let unsupported = [ERROR_NOT_SUPPORTED, ERROR_INVALID_FUNCTION, ERROR_CALL_NOT_IMPLEMENTED];
    if unsupported.iter().any(|e| e.to_hresult() == error.code()) { fs::rename(temp, target) } else { Err(error.into()) }
}

/// A new hidden-looking file next to `target`, on the same drive so that it can be renamed onto it.
fn create_beside(target: &Path, extension: &str) -> io::Result<(File, PathBuf)> {
    loop {
        let path = free_name(target, extension);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

fn free_name(target: &Path, extension: &str) -> PathBuf {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    loop {
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = target.with_file_name(format!("~snapview-{}-{number}.{extension}", std::process::id()));
        if !path.exists() {
            return path;
        }
    }
}
