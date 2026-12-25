//! What a file holds besides the picture on screen, and would lose if that were saved over it.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

pub struct Original {
    pub path: PathBuf,
    /// More than one for animations and files with several pages, which are never saved over.
    pub frames: u32,
}

impl Original {
    pub fn read(path: PathBuf) -> Self {
        Self {
            // What cannot be counted cannot be saved over either, and saving says why.
            frames: edit::frame_count(&path).unwrap_or(1),
            path,
        }
    }
}

/// Something else in a file that is worth a warning, as in "This photo also holds ...".
pub fn extra_in(path: &Path) -> Option<&'static str> {
    extra(&head(path)?)
}

/// The start of a file, where cameras put their notes about the rest of it.
fn head(path: &Path) -> Option<Vec<u8>> {
    const LENGTH: u64 = 256 * 1024;
    let mut head = Vec::new();
    File::open(path)
        .ok()?
        .take(LENGTH)
        .read_to_end(&mut head)
        .ok()?;
    Some(head)
}

fn extra(head: &[u8]) -> Option<&'static str> {
    let holds = |text: &str| head.windows(text.len()).any(|w| w == text.as_bytes());
    let video = [
        "MotionPhoto=\"1",
        "MotionPhoto>1",
        "MicroVideo=\"1",
        "MicroVideo>1",
    ];
    if video.into_iter().any(holds) {
        return Some("a short video");
    }
    // The namespace that all HDR photos with a gain map declare.
    holds("http://ns.adobe.com/hdr-gain-map/1.0/").then_some("extra brightness for HDR screens")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn videos_and_hdr_are_recognised_by_their_notes() {
        assert_eq!(
            extra(b"..GCamera:MotionPhoto=\"1\".."),
            Some("a short video")
        );
        assert_eq!(extra(b"<GCamera:MicroVideo>1</"), Some("a short video"));
        assert_eq!(extra(b"GCamera:MotionPhoto=\"0\""), None);
        assert!(extra(b"xmlns:hdrgm=\"http://ns.adobe.com/hdr-gain-map/1.0/\"").is_some());
        assert_eq!(extra(b""), None);
    }
}
