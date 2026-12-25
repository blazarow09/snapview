//! Counts the pictures in a file.

use crate::containers::{Kind, chunk, chunks};
use crate::wic;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

pub fn count(path: &Path) -> Result<u32, String> {
    let mut head = Vec::new();
    let opened = File::open(path).and_then(|file| file.take(12).read_to_end(&mut head));
    let whole = || fs::read(path).map_err(|e| describe(path, e));
    opened.map_err(|e| describe(path, e))?;
    match Kind::of(&head) {
        // Windows shows only the first picture of an animated PNG, and does not always know WebP.
        Kind::Png => {
            let file = whole()?;
            chunk(&file, b"IHDR").ok_or_else(|| describe(path, "The file is damaged"))?;
            let frames = chunk(&file, b"acTL").and_then(|body| Some(u32::from_be_bytes(*body.first_chunk()?)));
            Ok(frames.unwrap_or(1).max(1))
        }
        Kind::Webp => {
            let file = whole()?;
            let frames = chunks(&file).filter(|c| c.0 == b"ANMF").count() as u32;
            let still = chunks(&file).any(|c| c.0.starts_with(b"VP8"));
            if frames > 0 || still { Ok(frames.max(1)) } else { Err(describe(path, "The file is damaged")) }
        }
        _ => wic::frame_count(path).map_err(|e| describe(path, io::Error::other(e.message()))),
    }
}

fn describe(path: &Path, error: impl std::fmt::Display) -> String {
    format!("Could not read {}: {error}", path.display())
}
