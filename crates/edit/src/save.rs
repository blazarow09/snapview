//! Encodes an image and puts it safely in place.

use crate::metadata::Metadata;
use crate::wic::{self, Codec};
use crate::{MAX_PIXELS, frames, replace, webp};
use pixels::Pixels;
use std::path::Path;

pub fn save(image: &Pixels, path: &Path, jpeg_quality: f32, metadata_from: Option<&Path>) -> Result<(), String> {
    let pixels = u64::from(image.width) * u64::from(image.height);
    if pixels == 0 || image.data.len() as u64 != pixels * 4 {
        return Err("The image is empty or incomplete".to_owned());
    }
    if pixels > MAX_PIXELS {
        return Err(format!("The image is too large to save: {} x {} pixels", image.width, image.height));
    }
    if let Ok(frames @ 2..) = frames::count(path) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        return Err(format!("{name} holds {frames} frames or pages, and only one would be left. Save a copy instead."));
    }
    // Read before anything is replaced: the source is often the very file being saved. Losing the metadata of
    // a damaged or missing source is no reason not to save the image.
    let source = metadata_from.and_then(|source| std::fs::read(source).ok());
    let metadata = source.map(|file| Metadata::read(&file, image.width, image.height)).unwrap_or_default();
    let dpi = metadata.dpi.unwrap_or((96.0, 96.0));
    let encode = |codec| wic::encode(image, codec, jpeg_quality, dpi);
    let with_metadata = |codec, insert: fn(&Metadata, &mut Vec<u8>)| {
        encode(codec).map(|mut file| {
            insert(&metadata, &mut file);
            file
        })
    };
    let extension = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let file = match extension.as_str() {
        "jpg" | "jpeg" | "jpe" | "jfif" => with_metadata(Codec::Jpeg, Metadata::add_to_jpeg),
        "png" => with_metadata(Codec::Png, Metadata::add_to_png),
        "tif" | "tiff" => with_metadata(Codec::Tiff, Metadata::add_to_tiff),
        "bmp" | "dib" => encode(Codec::Bmp),
        "gif" => encode(Codec::Gif),
        "webp" => webp::encode(image, &metadata),
        "" => Err("The file name has no extension, so its format is unknown".to_owned()),
        other => Err(format!("Saving as .{other} is not supported")),
    }?;
    replace::write(path, &file).map_err(|e| format!("Could not save {}: {e}", path.display()))
}
