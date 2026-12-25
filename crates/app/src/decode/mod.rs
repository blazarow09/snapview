//! Files to pictures. JPEG and PNG go through pure Rust decoders that are two to three times
//! faster than WIC; WIC handles every other format and whatever those two refuse.

pub mod animation;
mod color;
mod fast;
mod wic;

use crate::orient::Orient;
use crate::parallel;
use crate::picture::Picture;
use color::Profile;
use pixels::Pixels;
use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Larger images are decoded at a reduced size so that they fit in memory.
const MAX_PIXELS: u64 = 300_000_000;
/// WIC takes no more than this at once.
const MAX_FILE: u64 = u32::MAX as u64;

#[derive(Clone, Debug, PartialEq)]
pub enum LoadError {
    Missing,
    /// The path is a directory; its first image is opened instead.
    Directory,
    Unreadable(String),
    Unsupported,
    Damaged,
    TooLarge,
}

/// Bytes, of a file or its pixels, from which on pictures are only decoded ahead one by one.
const LARGE: u64 = 200 << 20;

/// Straight-alpha BGRA as it comes out of a decoder.
struct Raw {
    /// Size of the image in the file, which `pixels` may be a reduction of.
    width: u32,
    height: u32,
    pixels: Pixels,
    may_have_alpha: bool,
    profile: Option<Profile>,
    orient: Orient,
}

pub fn read(path: &Path) -> Result<Vec<u8>, LoadError> {
    let explain = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::NotFound => LoadError::Missing,
        _ if path.is_dir() => LoadError::Directory,
        _ => LoadError::Unreadable(e.to_string()),
    };
    let mut file = File::open(path).map_err(explain)?;
    let size = file.metadata().map_err(explain)?.len();
    if size > MAX_FILE {
        return Err(LoadError::TooLarge);
    }
    let mut data = Vec::new();
    data.try_reserve_exact(size as usize)
        .map_err(|_| LoadError::TooLarge)?;
    file.read_to_end(&mut data).map_err(explain)?;
    if data.is_empty() {
        return Err(LoadError::Damaged);
    }
    Ok(data)
}

/// The calling thread must have COM initialised.
pub fn load(path: &Path) -> Result<Picture, LoadError> {
    finish_loading(&read(path)?)
}

/// For a picture that nobody waits for yet. Files that take a lot of memory are held back until
/// `turn` lets them go on, which it does by returning something to hold on to, or None to give up.
pub fn load_in_turn<T>(
    path: &Path,
    turn: impl Fn() -> Option<T>,
) -> Option<Result<Picture, LoadError>> {
    let large_file = std::fs::metadata(path).is_ok_and(|m| m.len() > LARGE);
    let mut held = if large_file { Some(turn()?) } else { None };
    let data = match read(path) {
        Ok(data) => data,
        Err(error) => return Some(Err(error)),
    };
    if held.is_none() && pixel_count(&data) * 4 > LARGE {
        held = Some(turn()?);
    }
    let result = finish_loading(&data);
    drop(held);
    Some(result)
}

fn finish_loading(data: &[u8]) -> Result<Picture, LoadError> {
    let mut picture = decode(data)?;
    picture.file_size = data.len() as u64;
    Ok(picture)
}

/// How many pixels decoding will produce; 0 if that is unknown.
fn pixel_count(data: &[u8]) -> u64 {
    let size = fast::size(data).or_else(|| wic::size_of(data).ok());
    size.map_or(0, |(width, height)| u64::from(width) * u64::from(height))
}

fn decode(data: &[u8]) -> Result<Picture, LoadError> {
    if animation::is_candidate(data)
        && let Ok(mut animation) = animation::Animation::open(data.to_vec())
        && animation.frame_count() > 1
        && let Ok(frame) = animation.next_frame()
    {
        let mut picture = frame.picture;
        picture.animated = true;
        return Ok(picture);
    }
    let quick = if data.starts_with(&[0xff, 0xd8, 0xff]) {
        fast::jpeg(data)
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        fast::png(data)
    } else {
        None
    };
    match quick {
        Some(raw) => Ok(finish(raw)),
        None => wic::decode(data).map(finish),
    }
}

/// Converts to sRGB, premultiplies and builds the reduced levels.
fn finish(mut raw: Raw) -> Picture {
    if let Some(convert) = raw.profile.take().and_then(color::Converter::to_srgb) {
        convert.apply(&mut raw.pixels);
    }
    let has_alpha = raw.may_have_alpha && premultiply(&mut raw.pixels);
    Picture::new(raw.width, raw.height, raw.pixels, has_alpha, raw.orient)
}

/// Returns whether anything was transparent.
fn premultiply(pixels: &mut Pixels) -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    let transparent = AtomicBool::new(false);
    parallel::rows(&mut pixels.data, pixels.width as usize * 4, |_, band| {
        let lowest = band
            .as_chunks::<4>()
            .0
            .iter()
            .fold(255, |low, px| px[3].min(low));
        if lowest == 255 {
            return;
        }
        transparent.store(true, Ordering::Relaxed);
        for px in band.as_chunks_mut::<4>().0.iter_mut() {
            let alpha = px[3] as u32;
            for c in &mut px[..3] {
                *c = ((*c as u32 * alpha + 127) / 255) as u8;
            }
        }
    });
    transparent.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    /// A picture of one pixel on a canvas, or with a frame, of any size.
    fn gif(canvas: u16, frame: u16) -> Vec<u8> {
        let mut data = b"GIF89a".to_vec();
        data.extend([canvas.to_le_bytes(), canvas.to_le_bytes()].concat());
        data.extend([0x80, 0, 0, 0, 0, 0, 255, 255, 255]);
        for _ in 0..2 {
            data.extend([0x2c, 0, 0, 0, 0]);
            data.extend([frame.to_le_bytes(), frame.to_le_bytes()].concat());
            data.extend([0, 2, 2, 0x44, 1, 0]);
        }
        data.push(0x3b);
        data
    }

    #[test]
    fn a_tiny_file_cannot_ask_for_gigabytes() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        assert!(decode(&gif(8, 1)).is_ok_and(|p| p.animated && p.width == 8));
        for data in [gif(u16::MAX, 1), gif(u16::MAX, u16::MAX), gif(1, u16::MAX)] {
            assert!(animation::Animation::open(data.clone()).is_err());
            let bytes = decode(&data).map_or(0, |p| p.bytes());
            assert!(bytes < 400 << 20, "{bytes} bytes");
        }
    }

    #[test]
    fn a_file_beyond_wics_limit_is_refused_before_it_is_read() {
        let path = std::env::temp_dir().join(format!("snapview-huge-{}.tif", std::process::id()));
        // Takes no space on the disk, since nothing is written to it.
        let file = File::create(&path).unwrap();
        let sparse = std::process::Command::new("fsutil")
            .args(["sparse", "setflag"])
            .arg(&path)
            .output();
        assert!(sparse.is_ok_and(|o| o.status.success()));
        file.set_len(MAX_FILE + 1).unwrap();
        let result = load(&path).map(|p| p.width);
        let ahead = load_in_turn(&path, || Some(())).map(|r| r.map(|p| p.width));
        drop(file);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(result, Err(LoadError::TooLarge));
        assert_eq!(ahead, Some(Err(LoadError::TooLarge)));
    }

    #[test]
    fn only_large_pictures_wait_for_their_turn() {
        let folder = std::env::temp_dir().join(format!("snapview-turn-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let turns = std::cell::Cell::new(0);
        let load = |name: &str, side: u32| {
            let path = folder.join(name);
            // Only the header is looked at before the turn.
            let mut data = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
            data.extend([side.to_be_bytes(), side.to_be_bytes()].concat());
            data.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
            std::fs::write(&path, data).unwrap();
            load_in_turn(&path, || {
                turns.set(turns.get() + 1);
                None::<()>
            })
        };
        assert!(load("small.png", 100).is_some());
        assert_eq!(turns.get(), 0);
        assert!(load("large.png", 9000).is_none(), "given up");
        assert_eq!(turns.get(), 1);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
