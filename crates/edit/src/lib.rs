//! Image edits: geometry, colour, strokes, resizing and saving.

mod adjust;
mod alpha;
mod containers;
mod exif;
mod filters;
mod frames;
mod geometry;
mod grade;
mod heif;
mod iptc;
mod kernel;
mod memory;
mod metadata;
mod parallel;
mod replace;
mod resample;
mod save;
mod sharpen;
mod srgb;
mod strokes;
mod webp;
mod wic;
mod xmp;

use pixels::Pixels;
use std::path::Path;

pub use geometry::output_size;

/// Everything the edit mode can change. `Default` leaves the image untouched.
/// Order of application: quarter turns, flips, straighten, crop, adjustments, filter, strokes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edits {
    /// Clockwise, 0..=3.
    pub quarter_turns: u8,
    pub flip_h: bool,
    pub flip_v: bool,
    /// Degrees clockwise, -45..=45. The result is cropped to the same shape so no empty corners show.
    pub straighten: f32,
    /// x, y, w, h as fractions of the straightened image.
    pub crop: Option<[f32; 4]>,
    pub adjust: Adjust,
    pub filter: Filter,
    pub strokes: Vec<Stroke>,
}

/// Every field is -1.0..=1.0 with 0.0 neutral.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Adjust {
    pub brightness: f32, pub exposure: f32, pub contrast: f32, pub highlights: f32, pub shadows: f32,
    pub vignette: f32, pub saturation: f32, pub warmth: f32, pub tint: f32, pub sharpness: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter { #[default] None, Punch, Golden, Radiate, WarmContrast, Calm, CoolLight, VividCool, DramaticCool, BlackWhite, Sepia }

/// Points and width are pixels of the cropped image. Color is straight-alpha RGBA; a highlighter is just alpha < 255.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke { pub points: Vec<[f32; 2]>, pub width: f32, pub color: [u8; 4] }

pub fn apply(src: &Pixels, edits: &Edits) -> Pixels {
    let mut image = geometry::transform(src, edits);
    adjust::adjust(&mut image, &edits.adjust, edits.filter);
    strokes::draw(&mut image, &edits.strokes);
    image
}

/// The most pixels an image can have to be saved: Windows' encoders take at most 4 GiB.
pub const MAX_PIXELS: u64 = u32::MAX as u64 / 4;

/// Averages in linear light when shrinking; sharp and free of halos when enlarging. A size of more than
/// `MAX_PIXELS` is reduced to that, keeping its shape.
pub fn resize(src: &Pixels, width: u32, height: u32) -> Pixels {
    resample::resize(src, width, height)
}

/// Pictures in a file: the frames of an animated GIF, PNG or WebP, the pages of a TIFF, else 1.
pub fn frame_count(path: &Path) -> Result<u32, String> {
    frames::count(path)
}

/// Format from the extension: jpg, png, bmp, tif, gif, webp if possible. Writes to a temp file in the same
/// folder and then replaces, so a failure never damages an existing file. An existing file with several frames
/// (see `frame_count`) is an error, as all but one would be lost.
///
/// `metadata_from` copies metadata from the original where the container allows it, corrected for the new
/// image: EXIF (JPEG, PNG, WebP, TIFF; orientation reset to 1), XMP (the same formats), IPTC (from JPEG to
/// JPEG) and the resolution (all but GIF and WebP).
///
/// Not kept: colour profiles, as the pixels are sRGB by now; thumbnails and previews, wiped as they show the
/// old picture; from XMP the size, orientation, face frames, raw converter settings, panorama and depth data,
/// and everything beyond 64 KB; Photoshop's layers, paths and other private data; PNG and GIF comments; HDR
/// gain maps, and the video in motion photos. In TIFFs also the camera maker's notes and IPTC.
///
/// The new content is a new file, so other hard links to the old one keep the old content.
pub fn save(image: &Pixels, path: &Path, jpeg_quality: f32, metadata_from: Option<&Path>) -> Result<(), String> {
    save::save(image, path, jpeg_quality, metadata_from)
}
