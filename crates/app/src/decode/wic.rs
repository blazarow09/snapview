//! Every format Windows has a codec for, including the ones from the Store.

use super::animation::MAX_FRAME;
use super::{LoadError, MAX_PIXELS, Profile, Raw};
use crate::orient::{Orient, exif_orientation};
use pixels::Pixels;
use windows::Win32::Foundation::{
    WINCODEC_ERR_BADIMAGE, WINCODEC_ERR_COMPONENTNOTFOUND, WINCODEC_ERR_UNKNOWNIMAGEFORMAT,
    WINCODEC_ERR_UNSUPPORTEDPIXELFORMAT, WINCODEC_ERR_UNSUPPORTEDVERSION,
};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{Interface, PCWSTR, Result, w};

thread_local! {
    static FACTORY: Result<IWICImagingFactory> =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) };
}

pub fn factory() -> Result<IWICImagingFactory> {
    FACTORY.with(Clone::clone)
}

/// The decoder reads from `data` for as long as it lives.
pub unsafe fn open(factory: &IWICImagingFactory, data: &[u8]) -> Result<IWICBitmapDecoder> {
    if u32::try_from(data.len()).is_err() {
        return Err(WINCODEC_ERR_BADIMAGE.into());
    }
    unsafe {
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(data)?;
        factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
    }
}

/// Of the picture that `decode` would return, without decoding it.
pub fn size_of(data: &[u8]) -> Result<(u32, u32)> {
    unsafe { size(&main_frame(&open(&factory()?, data)?)?.cast()?) }
}

pub fn decode(data: &[u8]) -> std::result::Result<Raw, LoadError> {
    unsafe { decode_inner(data) }.map_err(|e| match e.code() {
        WINCODEC_ERR_COMPONENTNOTFOUND
        | WINCODEC_ERR_UNKNOWNIMAGEFORMAT
        | WINCODEC_ERR_UNSUPPORTEDPIXELFORMAT
        | WINCODEC_ERR_UNSUPPORTEDVERSION => LoadError::Unsupported,
        _ => LoadError::Damaged,
    })
}

unsafe fn decode_inner(data: &[u8]) -> Result<Raw> {
    unsafe {
        let factory = factory()?;
        let decoder = open(&factory, data)?;
        let frame = main_frame(&decoder)?;
        let (width, height) = size(&frame.cast()?)?;
        let context = color_context(&factory, &frame);
        let format = frame.GetPixelFormat()?;
        let cmyk = [
            GUID_WICPixelFormat32bppCMYK,
            GUID_WICPixelFormat40bppCMYKAlpha,
            GUID_WICPixelFormat64bppCMYK,
            GUID_WICPixelFormat80bppCMYKAlpha,
        ]
        .contains(&format);

        let mut source: IWICBitmapSource = frame.cast()?;
        let mut profile = None;
        match (cmyk, context) {
            (true, Some(context)) => {
                let srgb = factory.CreateColorContext()?;
                srgb.InitializeFromExifColorSpace(1)?;
                let transform = factory.CreateColorTransformer()?;
                transform.Initialize(&source, &context, &srgb, &GUID_WICPixelFormat32bppBGRA)?;
                source = transform.cast()?;
            }
            (_, context) => profile = context.and_then(|c| read_profile(&c)),
        }
        // Nothing real is larger than this, but a few bytes can claim to be.
        let is_gif = decoder.GetContainerFormat()? == GUID_ContainerFormatGif;
        let limit = if is_gif { MAX_FRAME } else { MAX_PIXELS };
        let source = fit_in_memory(&factory, source, (width, height), limit)?;
        Ok(Raw {
            width,
            height,
            pixels: copy(&factory, &source, &GUID_WICPixelFormat32bppBGRA)?,
            may_have_alpha: true,
            profile,
            orient: orientation(&frame)
                .or_else(|| webp_orientation(data))
                .unwrap_or_default(),
        })
    }
}

/// The first frame, or the largest one of an icon.
unsafe fn main_frame(decoder: &IWICBitmapDecoder) -> Result<IWICBitmapFrameDecode> {
    unsafe {
        if decoder.GetContainerFormat()? != GUID_ContainerFormatIco {
            return decoder.GetFrame(0);
        }
        let mut best = (0, decoder.GetFrame(0)?);
        for i in 0..decoder.GetFrameCount()? {
            let frame = decoder.GetFrame(i)?;
            let (width, height) = size(&frame.cast()?)?;
            if width * height > best.0 {
                best = (width * height, frame);
            }
        }
        Ok(best.1)
    }
}

pub unsafe fn size(source: &IWICBitmapSource) -> Result<(u32, u32)> {
    let (mut width, mut height) = (0, 0);
    unsafe { source.GetSize(&mut width, &mut height)? };
    if width == 0 || height == 0 {
        return Err(WINCODEC_ERR_BADIMAGE.into());
    }
    Ok((width, height))
}

unsafe fn fit_in_memory(
    factory: &IWICImagingFactory,
    source: IWICBitmapSource,
    (width, height): (u32, u32),
    limit: u64,
) -> Result<IWICBitmapSource> {
    let count = width as u64 * height as u64;
    if count <= limit {
        return Ok(source);
    }
    let divisor = (count as f64 / limit as f64).sqrt().ceil() as u32;
    unsafe {
        let scaler = factory.CreateBitmapScaler()?;
        let (w, h) = ((width / divisor).max(1), (height / divisor).max(1));
        scaler.Initialize(&source, w, h, WICBitmapInterpolationModeFant)?;
        scaler.cast()
    }
}

pub unsafe fn copy(
    factory: &IWICImagingFactory,
    source: &IWICBitmapSource,
    format: &windows::core::GUID,
) -> Result<Pixels> {
    unsafe {
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            source,
            format,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let (width, height) = size(source)?;
        let stride = width as usize * 4;
        let mut data = vec![0u8; stride * height as usize];
        // WIC buffer sizes are 32 bit.
        let band = ((1usize << 30) / stride).max(1);
        for (i, rows) in data.chunks_mut(band * stride).enumerate() {
            let rect = WICRect {
                X: 0,
                Y: (i * band) as i32,
                Width: width as i32,
                Height: (rows.len() / stride) as i32,
            };
            converter.CopyPixels(&rect, stride as u32, rows)?;
        }
        Ok(Pixels {
            width,
            height,
            data,
        })
    }
}

unsafe fn color_context(
    factory: &IWICImagingFactory,
    frame: &IWICBitmapFrameDecode,
) -> Option<IWICColorContext> {
    unsafe {
        let mut count = 0;
        frame.GetColorContexts(&mut [], &mut count).ok()?;
        let mut contexts = (0..count)
            .map(|_| factory.CreateColorContext().map(Some))
            .collect::<Result<Vec<_>>>()
            .ok()?;
        frame.GetColorContexts(&mut contexts, &mut count).ok()?;
        // Cameras add an EXIF colour space next to the profile; the profile is the precise one.
        contexts.sort_by_key(|c| {
            let is_profile =
                |c: &IWICColorContext| c.GetType().is_ok_and(|t| t == WICColorContextProfile);
            !c.as_ref().is_some_and(is_profile)
        });
        contexts.into_iter().flatten().next()
    }
}

unsafe fn read_profile(context: &IWICColorContext) -> Option<Profile> {
    const EXIF_ADOBE_RGB: u32 = 2;
    unsafe {
        if context.GetType().ok()? == WICColorContextExifColorSpace {
            return (context.GetExifColorSpace().ok()? == EXIF_ADOBE_RGB)
                .then_some(Profile::AdobeRgb);
        }
        let mut size = 0;
        // The first call only reports the size; it may do so through an error code.
        let _ = context.GetProfileBytes(&mut [], &mut size);
        let mut bytes = vec![0; size as usize];
        context.GetProfileBytes(&mut bytes, &mut size).ok()?;
        Some(Profile::Icc(bytes))
    }
}

unsafe fn orientation(frame: &IWICBitmapFrameDecode) -> Option<Orient> {
    unsafe {
        let reader = frame.GetMetadataQueryReader().ok()?;
        number(&reader, w!("System.Photo.Orientation")).map(|tag| Orient::from_exif(tag as u16))
    }
}

/// The WebP codec does not pass on the orientation, so its EXIF chunk is looked up here.
fn webp_orientation(data: &[u8]) -> Option<Orient> {
    let mut rest = data.strip_prefix(b"RIFF")?.get(8..)?;
    while let Some((header, body)) = rest.split_at_checked(8) {
        let size = u32::from_le_bytes(header[4..].try_into().ok()?) as usize;
        if header.starts_with(b"EXIF") {
            return exif_orientation(body.get(..size)?).map(Orient::from_exif);
        }
        rest = body.get(size.next_multiple_of(2)..)?;
    }
    None
}

pub unsafe fn number(reader: &IWICMetadataQueryReader, name: PCWSTR) -> Option<u32> {
    unsafe {
        let mut value = PROPVARIANT::default();
        reader.GetMetadataByName(name, &mut value).ok()?;
        u32::try_from(&value).ok()
    }
}
