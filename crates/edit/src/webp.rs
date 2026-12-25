//! Lossless WebP; Windows itself can only read the format.

use crate::alpha::straight;
use crate::metadata::Metadata;
use image_webp::{ColorType, WebPEncoder};
use pixels::Pixels;

const LARGEST: u32 = 16383;

pub fn encode(image: &Pixels, metadata: &Metadata) -> Result<Vec<u8>, String> {
    if image.width.max(image.height) > LARGEST {
        return Err(format!("WebP images can be at most {LARGEST} pixels wide and high"));
    }
    let mut data = straight(image);
    data.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    let mut out = Vec::new();
    let mut encoder = WebPEncoder::new(&mut out);
    if let Some(exif) = &metadata.exif {
        encoder.set_exif_metadata(exif.clone());
    }
    if let Some(xmp) = &metadata.xmp {
        encoder.set_xmp_metadata(xmp.clone().into_bytes());
    }
    encoder.encode(&data, image.width, image.height, ColorType::Rgba8).map_err(|e| format!("Could not encode the image: {e}"))?;
    Ok(out)
}
