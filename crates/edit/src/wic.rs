//! Encoding with the codecs built into Windows.

use crate::alpha::{is_opaque, on_white, straight};
use crate::memory::Memory;
use pixels::Pixels;
use std::path::Path;
use std::sync::OnceLock;
use windows::Win32::Foundation::{E_UNEXPECTED, GENERIC_READ};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{IPropertyBag2, PROPBAG2};
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VARIANT;
use windows::core::{HSTRING, PWSTR, Result};

/// The formats Windows can write.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    Jpeg,
    Png,
    Bmp,
    Tiff,
    Gif,
}

/// `dpi` is only noted in the file, where the format allows it.
pub fn encode(image: &Pixels, codec: Codec, jpeg_quality: f32, dpi: (f64, f64)) -> std::result::Result<Vec<u8>, String> {
    unsafe { encode_frame(image, codec, jpeg_quality, dpi) }.map_err(|e| format!("Could not encode the image: {}", e.message()))
}

/// Pictures in the file, as far as Windows can read it.
pub fn frame_count(path: &Path) -> Result<u32> {
    // In this form a path may be longer than 260 characters.
    let name = HSTRING::from(path.canonicalize()?.as_path());
    unsafe { factory()?.CreateDecoderFromFilename(&name, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrameCount() }
}

fn factory() -> Result<IWICImagingFactory> {
    // Keeps COM available on threads that never set it up.
    static MTA: OnceLock<()> = OnceLock::new();
    MTA.get_or_init(|| {
        let _ = unsafe { CoIncrementMTAUsage() };
    });
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

unsafe fn encode_frame(image: &Pixels, codec: Codec, jpeg_quality: f32, dpi: (f64, f64)) -> Result<Vec<u8>> {
    unsafe {
        let container = match codec {
            Codec::Jpeg => GUID_ContainerFormatJpeg,
            Codec::Png => GUID_ContainerFormatPng,
            Codec::Bmp => GUID_ContainerFormatBmp,
            Codec::Tiff => GUID_ContainerFormatTiff,
            Codec::Gif => GUID_ContainerFormatGif,
        };
        let wic = factory()?;
        let encoder = wic.CreateEncoder(&container, std::ptr::null())?;
        let memory = Memory::default();
        encoder.Initialize(&memory.stream(), WICBitmapEncoderNoCache)?;
        let (mut frame, mut options) = (None, None);
        encoder.CreateNewFrame(&mut frame, &mut options)?;
        let (Some(frame), Some(options)) = (frame, options) else { return Err(E_UNEXPECTED.into()) };

        let opaque = is_opaque(image);
        match codec {
            Codec::Jpeg => {
                let quality = if jpeg_quality.is_nan() { 0.9 } else { jpeg_quality.clamp(0.0, 1.0) };
                set(&options, "ImageQuality", quality.into())?;
                // Halving the colour resolution smears red text and thin coloured lines.
                let colour = if quality >= 0.85 { WICJpegYCrCbSubsampling444 } else { WICJpegYCrCbSubsampling420 };
                set(&options, "JpegYCrCbSubsampling", (colour.0 as u8).into())?;
            }
            Codec::Bmp if !opaque => set(&options, "EnableV5Header32bppBGRA", true.into())?,
            Codec::Tiff => set(&options, "TiffCompressionMethod", (WICTiffCompressionZIP.0 as u8).into())?,
            _ => {}
        }
        frame.Initialize(&options)?;
        frame.SetSize(image.width, image.height)?;
        frame.SetResolution(dpi.0, dpi.1)?;

        let (data, format, bytes) = if opaque || codec == Codec::Jpeg {
            (on_white(image), GUID_WICPixelFormat24bppBGR, 3)
        } else {
            (straight(image), GUID_WICPixelFormat32bppBGRA, 4)
        };
        let source = wic.CreateBitmapFromMemory(image.width, image.height, &format, image.width * bytes, &data)?;
        if codec == Codec::Gif {
            write_palette(&wic, &frame, &source, !opaque)?;
        } else {
            frame.SetPixelFormat(&mut format.clone())?;
            // Converts where the encoder settled for another pixel format.
            frame.WriteSource(&source, std::ptr::null())?;
        }
        frame.Commit()?;
        encoder.Commit()?;
        Ok(memory.take())
    }
}

unsafe fn set(options: &IPropertyBag2, name: &str, value: VARIANT) -> Result<()> {
    let mut name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let option = PROPBAG2 { pstrName: PWSTR(name.as_mut_ptr()), ..Default::default() };
    unsafe { options.Write(1, &option, &value) }
}

/// Picks the best 256 colours and dithers.
unsafe fn write_palette(wic: &IWICImagingFactory, frame: &IWICBitmapFrameEncode, source: &IWICBitmap, clear: bool) -> Result<()> {
    unsafe {
        let palette = wic.CreatePalette()?;
        palette.InitializeFromBitmap(source, 256, clear)?;
        let converter = wic.CreateFormatConverter()?;
        let format = GUID_WICPixelFormat8bppIndexed;
        converter.Initialize(source, &format, WICBitmapDitherTypeErrorDiffusion, &palette, 50.0, WICBitmapPaletteTypeCustom)?;
        frame.SetPixelFormat(&mut format.clone())?;
        frame.SetPalette(&palette)?;
        frame.WriteSource(&converter, std::ptr::null())
    }
}
