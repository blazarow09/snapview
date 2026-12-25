//! The picture formats SnapView offers to open.

use std::path::Path;

/// A group of extensions that is one entry in the file type filters and one ProgID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub name: &'static str,
    /// Lowercase, without the dot, most common first.
    pub extensions: &'static [&'static str],
    pub(crate) prog_id: &'static str,
}

pub const FORMATS: &[Format] = &[
    format(
        "JPEG image",
        "SnapView.jpeg",
        &["jpg", "jpeg", "jpe", "jfif"],
    ),
    format("PNG image", "SnapView.png", &["png"]),
    format("GIF image", "SnapView.gif", &["gif"]),
    format("Bitmap image", "SnapView.bmp", &["bmp", "dib"]),
    format("WebP image", "SnapView.webp", &["webp"]),
    format("TIFF image", "SnapView.tiff", &["tif", "tiff"]),
    format("HEIF image", "SnapView.heif", &["heic", "heif"]),
    format("AVIF image", "SnapView.avif", &["avif"]),
    format("Icon", "SnapView.ico", &["ico"]),
    format("JPEG XL image", "SnapView.jxl", &["jxl"]),
    format(
        "Raw photo",
        "SnapView.raw",
        &[
            "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "raf", "orf", "rw2",
            "rwl", "pef", "srw", "x3f", "3fr", "erf", "kdc", "dcr", "mrw", "mef", "iiq",
        ],
    ),
];

const fn format(
    name: &'static str,
    prog_id: &'static str,
    extensions: &'static [&'static str],
) -> Format {
    Format {
        name,
        extensions,
        prog_id,
    }
}

/// True if the file's extension is one of [`FORMATS`].
pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            FORMATS
                .iter()
                .flat_map(|format| format.extensions)
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_are_unique_and_matched_without_case() {
        let mut all: Vec<_> = FORMATS
            .iter()
            .flat_map(|format| format.extensions)
            .collect();
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count);
        assert!(is_image(Path::new(r"C:\Photos\IMG_1.JPG")));
        assert!(!is_image(Path::new(r"C:\Photos\notes.txt")));
        assert!(!is_image(Path::new("jpg")));
    }
}
