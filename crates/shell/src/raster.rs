//! Pixel conversions for the clipboard, the printer and icons.

use pixels::Pixels;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, ReleaseDC,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICImagingFactory,
    WICBitmapEncoderNoCache, WICBitmapInterpolationModeFant,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{Error, Result};

/// Checks that the buffer matches the size, because the raw size goes to Windows below.
pub(crate) fn check(image: &Pixels) -> std::result::Result<(), String> {
    let expected = u64::from(image.width) * u64::from(image.height) * 4;
    if expected == 0 || image.data.len() as u64 != expected {
        return Err("The picture is empty or damaged.".into());
    }
    if expected > i32::MAX as u64 {
        return Err("The picture is too large for this.".into());
    }
    Ok(())
}

pub(crate) fn is_opaque(image: &Pixels) -> bool {
    image
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .all(|pixel| pixel[3] == 255)
}

/// Undoes the alpha premultiplication, giving the straight BGRA that files and apps expect.
pub(crate) fn straight([blue, green, red, alpha]: [u8; 4]) -> [u8; 4] {
    match alpha {
        0 => [0; 4],
        255 => [blue, green, red, alpha],
        _ => {
            let divide = |value: u8| {
                let (value, alpha) = (u32::from(value), u32::from(alpha));
                ((value * 255 + alpha / 2) / alpha).min(255) as u8
            };
            [divide(blue), divide(green), divide(red), alpha]
        }
    }
}

/// Bytes per row of a 24-bit bitmap, whose rows are padded to four bytes.
fn stride_24(width: u32) -> usize {
    (width as usize * 3).next_multiple_of(4)
}

/// The picture on white paper as a 24-bit bottom-up bitmap, the form that every printer driver and
/// old application understands.
pub(crate) struct FlatBitmap {
    pub header: BITMAPINFOHEADER,
    pub bits: Vec<u8>,
}

impl FlatBitmap {
    pub fn new(image: &Pixels) -> Self {
        let stride = stride_24(image.width);
        let mut bits = vec![0; stride * image.height as usize];
        let source_rows = image.data.chunks_exact(image.width as usize * 4).rev();
        for (row, source) in bits.chunks_exact_mut(stride).zip(source_rows) {
            let targets = row.as_chunks_mut::<3>().0;
            for (target, pixel) in targets.iter_mut().zip(source.as_chunks::<4>().0) {
                let paper = 255 - pixel[3];
                for channel in 0..3 {
                    target[channel] = pixel[channel].saturating_add(paper);
                }
            }
        }
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: image.width as i32,
            biHeight: image.height as i32,
            biPlanes: 1,
            biBitCount: 24,
            biCompression: BI_RGB.0,
            biSizeImage: bits.len() as u32,
            ..Default::default()
        };
        Self { header, bits }
    }
}

fn factory() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

fn wic_bitmap(factory: &IWICImagingFactory, image: &Pixels) -> Result<IWICBitmap> {
    unsafe {
        factory.CreateBitmapFromMemory(
            image.width,
            image.height,
            &GUID_WICPixelFormat32bppPBGRA,
            image.width * 4,
            &image.data,
        )
    }
}

pub(crate) fn encode_png(image: &Pixels) -> Result<Vec<u8>> {
    let (mut format, bytes_per_pixel) = if is_opaque(image) {
        (GUID_WICPixelFormat24bppBGR, 3)
    } else {
        (GUID_WICPixelFormat32bppBGRA, 4)
    };
    let mut row = vec![0; image.width as usize * bytes_per_pixel];
    unsafe {
        let factory = factory()?;
        let stream = SHCreateMemStream(None).ok_or_else(Error::from_thread)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(Error::empty)?;
        frame.Initialize(None)?;
        frame.SetSize(image.width, image.height)?;
        frame.SetPixelFormat(&mut format)?;
        for source in image.data.chunks_exact(image.width as usize * 4) {
            for (target, pixel) in row
                .chunks_exact_mut(bytes_per_pixel)
                .zip(source.as_chunks::<4>().0)
            {
                target.copy_from_slice(&straight(*pixel)[..bytes_per_pixel]);
            }
            frame.WritePixels(1, row.len() as u32, &row)?;
        }
        frame.Commit()?;
        encoder.Commit()?;

        let mut status = STATSTG::default();
        stream.Stat(&mut status, STATFLAG_NONAME)?;
        let mut png = vec![0; status.cbSize as usize];
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        stream
            .Read(png.as_mut_ptr().cast(), png.len() as u32, None)
            .ok()?;
        Ok(png)
    }
}

pub(crate) fn scale(image: &Pixels, width: u32, height: u32) -> Result<Pixels> {
    let mut data = vec![0; width as usize * height as usize * 4];
    unsafe {
        let factory = factory()?;
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(
            &wic_bitmap(&factory, image)?,
            width,
            height,
            WICBitmapInterpolationModeFant,
        )?;
        scaler.CopyPixels(std::ptr::null(), width * 4, &mut data)?;
    }
    Ok(Pixels {
        width,
        height,
        data,
    })
}

/// Reads a 32-bit bitmap from the shell, whose colours are already premultiplied, and deletes it.
pub(crate) fn take_bitmap(bitmap: HBITMAP) -> Option<Pixels> {
    unsafe {
        let mut shape = BITMAP::default();
        let read = GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&raw mut shape).cast()),
        );
        let (width, height) = (shape.bmWidth, shape.bmHeight.abs());
        let mut pixels = None;
        if read != 0 && shape.bmBitsPixel == 32 && width > 0 && height > 0 {
            let mut data = vec![0; width as usize * height as usize * 4];
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let screen = GetDC(None);
            let rows = GetDIBits(
                screen,
                bitmap,
                0,
                height as u32,
                Some(data.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, screen);
            if rows == height {
                pixels = Some(Pixels {
                    width: width as u32,
                    height: height as u32,
                    data,
                });
            }
        }
        let _ = DeleteObject(bitmap.into());
        pixels
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::com::Apartment;

    #[test]
    fn straight_alpha() {
        assert_eq!(straight([10, 20, 30, 255]), [10, 20, 30, 255]);
        assert_eq!(straight([64, 0, 128, 128]), [128, 0, 255, 128]);
        assert_eq!(straight([0, 0, 0, 0]), [0, 0, 0, 0]);
    }

    #[test]
    fn flat_bitmap_is_bottom_up_on_white() {
        let image = Pixels {
            width: 1,
            height: 2,
            data: vec![1, 2, 3, 255, 0, 0, 0, 0],
        };
        let flat = FlatBitmap::new(&image);
        assert_eq!(flat.bits, [255, 255, 255, 0, 1, 2, 3, 0]);
    }

    #[test]
    fn check_rejects_wrong_sizes() {
        let image = |width, height, bytes| Pixels {
            width,
            height,
            data: vec![0; bytes],
        };
        assert!(check(&image(2, 2, 16)).is_ok());
        assert!(check(&image(2, 2, 15)).is_err());
        assert!(check(&image(0, 2, 0)).is_err());
    }

    #[test]
    fn scaling_keeps_a_flat_colour() {
        let _apartment = Apartment::enter().unwrap();
        let image = Pixels {
            width: 40,
            height: 20,
            data: [9, 8, 7, 255].repeat(800),
        };
        let small = scale(&image, 10, 5).unwrap();
        assert_eq!((small.width, small.height), (10, 5));
        assert_eq!(small.data, [9, 8, 7, 255].repeat(50));
    }
}
