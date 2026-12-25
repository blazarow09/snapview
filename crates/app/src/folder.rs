//! The images next to the open one, in the order Explorer shows them by name.

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::io;
use std::os::windows::{ffi::OsStrExt, fs::MetadataExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use windows::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM};
use windows::Win32::UI::Shell::StrCmpLogicalW;
use windows::core::PCWSTR;

pub const EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "exif", "png", "apng", "gif", "bmp", "dib", "rle", "ico", "cur",
    "tif", "tiff", "webp", "heic", "heif", "hif", "heics", "heifs", "avif", "avifs", "avci", "jxl",
    "jxr", "wdp", "hdp", "dds", "3fr", "ari", "arw", "bay", "cap", "cr2", "cr3", "crw", "dcr",
    "dcs", "dng", "drf", "eip", "erf", "fff", "iiq", "k25", "kdc", "mef", "mos", "mrw", "nef",
    "nrw", "orf", "ori", "pef", "ptx", "pxn", "raf", "raw", "rw2", "rwl", "sr2", "srf", "srw",
    "x3f",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    /// None while it is not known.
    pub modified: Option<SystemTime>,
}

#[derive(Debug, Default)]
pub struct Folder {
    pub entries: Vec<Entry>,
    pub index: usize,
}

impl Folder {
    pub fn single(path: PathBuf) -> Self {
        Self {
            entries: vec![Entry {
                path,
                modified: None,
            }],
            index: 0,
        }
    }

    /// `entries` with `current` selected; it is added in place when the scan did not list it.
    pub fn around(mut entries: Vec<Entry>, current: &Path) -> Self {
        let name = current.file_name().unwrap_or_default();
        let same = |e: &Entry| same_name(e.path.file_name().unwrap_or_default(), name);
        if let Some(index) = entries.iter().position(same) {
            return Self { entries, index };
        }
        let index = entries
            .partition_point(|e| natural(e.path.file_name().unwrap_or_default(), name).is_lt());
        entries.extend(Self::single(current.to_path_buf()).entries);
        entries[index..].rotate_right(1);
        Self { entries, index }
    }

    pub fn current(&self) -> Option<&Path> {
        self.entries.get(self.index).map(|e| e.path.as_path())
    }

    pub fn neighbour(&self, step: isize) -> Option<usize> {
        self.index
            .checked_add_signed(step)
            .filter(|&i| i < self.entries.len())
    }

    /// Indices worth having decoded, most useful first. `forward` is the direction last moved in.
    pub fn preload_order(&self, forward: bool) -> Vec<usize> {
        let ahead = if forward { 1 } else { -1 };
        [ahead, -ahead, 2 * ahead]
            .iter()
            .filter_map(|&step| self.neighbour(step))
            .collect()
    }
}

pub fn is_image(path: &Path) -> bool {
    path.extension().and_then(OsStr::to_str).is_some_and(|ext| {
        EXTENSIONS
            .iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
    })
}

/// Whether Windows takes both names for the same file.
fn same_name(a: &OsStr, b: &OsStr) -> bool {
    let wide = |s: &OsStr| s.encode_wide().collect::<Vec<u16>>();
    unsafe { CompareStringOrdinal(&wide(a), &wide(b), true) == CSTR_EQUAL }
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    same_name(a.as_os_str(), b.as_os_str())
}

/// Like `same_path`, and also finds out about other ways to the same file. Blocking.
pub fn is_same_file(a: &Path, b: &Path) -> bool {
    let real = |path: &Path| std::fs::canonicalize(path).ok();
    same_path(a, b) || real(a).is_some_and(|a| real(b) == Some(a))
}

/// The folder that `path` is or is in, and its images. If `path` is a file, it is listed whatever
/// its type. Blocking.
pub fn look_around(path: &Path) -> (PathBuf, io::Result<Vec<Entry>>) {
    let Some(parent) = path.parent().filter(|_| !path.is_dir()) else {
        return (path.to_path_buf(), scan(path));
    };
    let entries = scan(parent).map(|entries| {
        let Ok(meta) = std::fs::metadata(path) else {
            return entries;
        };
        let Folder { mut entries, index } = Folder::around(entries, path);
        entries[index].modified = meta.modified().ok();
        entries
    });
    (parent.to_path_buf(), entries)
}

/// Lists the images Explorer would show in `dir`, sorted by name.
fn scan(dir: &Path) -> io::Result<Vec<Entry>> {
    let hidden = FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0;
    // Half a list, as from a drive that goes away, is no list.
    let found = std::fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
    let mut entries: Vec<Entry> = found
        .into_iter()
        .filter_map(|item| {
            let path = item.path();
            let meta = is_image(&path).then(|| item.metadata().ok())??;
            (!meta.is_dir() && meta.file_attributes() & hidden == 0).then(|| Entry {
                path,
                modified: meta.modified().ok(),
            })
        })
        .collect();
    sort(&mut entries);
    Ok(entries)
}

fn sort(entries: &mut [Entry]) {
    entries.sort_by(|a, b| {
        natural(
            a.path.file_name().unwrap_or_default(),
            b.path.file_name().unwrap_or_default(),
        )
    });
}

fn natural(a: &OsStr, b: &OsStr) -> Ordering {
    let wide = |s: &OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (wa, wb) = (wide(a), wide(b));
    let order = unsafe { StrCmpLogicalW(PCWSTR(wa.as_ptr()), PCWSTR(wb.as_ptr())) };
    order.cmp(&0).then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(names: &[&str]) -> Vec<Entry> {
        let mut list: Vec<Entry> = names
            .iter()
            .map(|n| Entry {
                path: Path::new(r"C:\p").join(n),
                modified: None,
            })
            .collect();
        sort(&mut list);
        list
    }

    fn names(folder: &Folder) -> Vec<String> {
        folder
            .entries
            .iter()
            .map(|e| e.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn numbers_sort_by_value_and_case_is_ignored() {
        let f = Folder::around(
            entries(&[
                "img10.jpg",
                "IMG2.jpg",
                "img1.jpg",
                "Zoë.png",
                "żaba.png",
                "2.jpg",
                "10.jpg",
            ]),
            Path::new(r"C:\p\img2.JPG"),
        );
        assert_eq!(
            names(&f)[..5],
            ["2.jpg", "10.jpg", "img1.jpg", "IMG2.jpg", "img10.jpg"]
        );
        assert_eq!(f.index, 3);
    }

    #[test]
    fn one_file_is_listed_once_whatever_the_case_of_its_name() {
        let f = Folder::around(entries(&["Zo\u{eb}.jpg"]), Path::new("C:\\p\\ZO\u{cb}.jpg"));
        assert_eq!((names(&f).len(), f.index), (1, 0));
        assert!(same_path(
            Path::new("C:\\\u{415}\u{437}\u{435}\u{440}\u{43e}\\a.jpg"),
            Path::new("c:\\\u{435}\u{437}\u{435}\u{440}\u{43e}\\A.JPG")
        ));
        assert!(!same_path(Path::new("a.jpg"), Path::new("b.jpg")));
    }

    #[test]
    fn a_folder_that_cannot_be_read_is_not_an_empty_one() {
        let missing = std::env::temp_dir().join("snapview-no-such-folder");
        let (directory, entries) = look_around(&missing.join("a.jpg"));
        assert_eq!(directory, missing);
        assert!(entries.is_err());
    }

    #[test]
    fn a_file_the_scan_missed_is_inserted_in_order() {
        let f = Folder::around(
            entries(&["a1.png", "a3.png", "b.png"]),
            Path::new(r"C:\p\a2.odd"),
        );
        assert_eq!(names(&f), ["a1.png", "a2.odd", "a3.png", "b.png"]);
        assert_eq!(f.index, 1);
        let alone = Folder::around(vec![], Path::new(r"C:\p\x.png"));
        assert_eq!(
            (alone.index, alone.neighbour(1), alone.neighbour(-1)),
            (0, None, None)
        );
    }

    #[test]
    fn preloading_prefers_the_direction_of_travel() {
        let mut f = Folder {
            entries: entries(&["1.png", "2.png", "3.png", "4.png", "5.png"]),
            index: 2,
        };
        assert_eq!(f.preload_order(true), [3, 1, 4]);
        assert_eq!(f.preload_order(false), [1, 3, 0]);
        f.index = 4;
        assert_eq!(f.preload_order(true), [3]);
    }

    #[test]
    fn extensions_are_case_insensitive() {
        assert!(is_image(Path::new("a.JPG")) && is_image(Path::new("ü.HeIc")));
        assert!(!is_image(Path::new("a.txt")) && !is_image(Path::new("jpg")));
    }
}
