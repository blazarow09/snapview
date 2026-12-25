//! JPEG and PNG without WIC. `None` means "let WIC try".

use super::{MAX_PIXELS, Profile, Raw};
use crate::orient::{Orient, exif_orientation};
use crate::parallel;
use pixels::Pixels;
use std::io::Cursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;
use zune_png::PngDecoder;

fn options() -> DecoderOptions {
    DecoderOptions::new_fast()
        .set_max_width(65_535)
        .set_max_height(65_535)
        .set_strict_mode(false)
}

fn orient_of(exif: Option<&Vec<u8>>) -> Orient {
    exif.and_then(|e| exif_orientation(e))
        .map(Orient::from_exif)
        .unwrap_or_default()
}

fn fits(width: usize, height: usize) -> bool {
    width as u64 * height as u64 <= MAX_PIXELS
}

/// From the header, if the format is one of these.
pub fn size(data: &[u8]) -> Option<(u32, u32)> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let number = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
        return Some((number(16)?, number(20)?));
    }
    if !data.starts_with(&[0xff, 0xd8, 0xff]) {
        return None;
    }
    let mut decoder = JpegDecoder::new_with_options(Cursor::new(data), options());
    decoder.decode_headers().ok()?;
    let (width, height) = decoder.dimensions()?;
    Some((width as u32, height as u32))
}

pub fn jpeg(data: &[u8]) -> Option<Raw> {
    let options = options().jpeg_set_out_colorspace(ColorSpace::BGRA);
    let mut decoder = JpegDecoder::new_with_options(Cursor::new(data), options);
    decoder.decode_headers().ok()?;
    let (width, height) = decoder.dimensions()?;
    let input = decoder.input_colorspace()?;
    if !fits(width, height)
        || !matches!(
            input,
            ColorSpace::YCbCr | ColorSpace::RGB | ColorSpace::Luma
        )
    {
        return None;
    }
    let mut out = vec![0; decoder.output_buffer_size()?];
    decoder.decode_into(&mut out).ok()?;
    Some(Raw {
        width: width as u32,
        height: height as u32,
        pixels: Pixels {
            width: width as u32,
            height: height as u32,
            data: out,
        },
        may_have_alpha: false,
        profile: decoder.icc_profile().map(Profile::Icc),
        orient: orient_of(decoder.exif()),
    })
}

pub fn png(data: &[u8]) -> Option<Raw> {
    let options = options()
        .png_set_strip_to_8bit(true)
        .png_set_add_alpha_channel(true)
        .png_set_decode_animated(false);
    let mut decoder = PngDecoder::new_with_options(Cursor::new(data), options);
    decoder.decode_headers().ok()?;
    let (width, height) = decoder.dimensions()?;
    if !fits(width, height) {
        return None;
    }
    let mut out = vec![0; decoder.output_buffer_size()?];
    decoder.decode_into(&mut out).ok()?;
    let out = match decoder.colorspace()? {
        ColorSpace::RGBA => {
            parallel::rows(&mut out, width * 4, |_, band| {
                band.as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .for_each(|px| px.swap(0, 2));
            });
            out
        }
        ColorSpace::LumaA => {
            let mut wide = vec![0; width * height * 4];
            parallel::rows(&mut wide, width * 4, |first, band| {
                let gray = out[first * width * 2..].as_chunks::<2>().0.iter();
                for (px, la) in band.as_chunks_mut::<4>().0.iter_mut().zip(gray) {
                    px.copy_from_slice(&[la[0], la[0], la[0], la[1]]);
                }
            });
            wide
        }
        _ => return None,
    };
    let info = decoder.info()?;
    Some(Raw {
        width: width as u32,
        height: height as u32,
        profile: info.icc_profile.clone().map(Profile::Icc),
        orient: orient_of(info.exif.as_ref()),
        pixels: Pixels {
            width: width as u32,
            height: height as u32,
            data: out,
        },
        may_have_alpha: true,
    })
}
