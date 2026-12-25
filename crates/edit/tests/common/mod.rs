//! Loading saved files back, and small pictures to work on.
#![allow(dead_code)]

pub mod tiff;

use pixels::Pixels;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::core::{GUID, HSTRING};

/// Decodes the way other programs do, without looking at the orientation tag.
pub fn load(path: &Path) -> Pixels {
    // This form of a path may be longer than 260 characters.
    let path = path.canonicalize().unwrap();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        let decoder = wic
            .CreateDecoderFromFilename(&HSTRING::from(path.as_path()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .unwrap();
        let frame = decoder.GetFrame(0).unwrap();
        let format: GUID = GUID_WICPixelFormat32bppPBGRA;
        let source = WICConvertBitmapSource(&format, &frame).unwrap();
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height).unwrap();
        let mut data = vec![0; width as usize * height as usize * 4];
        source.CopyPixels(std::ptr::null(), width * 4, &mut data).unwrap();
        Pixels { width, height, data }
    }
}

pub fn picture(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Pixels {
    Pixels { width, height, data: (0..width * height).flat_map(|i| pixel(i % width, i / width)).collect() }
}

pub fn pixel(image: &Pixels, x: u32, y: u32) -> [u8; 4] {
    assert!(x < image.width && y < image.height);
    image.data[((y * image.width + x) * 4) as usize..][..4].try_into().unwrap()
}

/// Largest difference between any two channel values.
pub fn difference(a: &Pixels, b: &Pixels) -> u8 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    a.data.iter().zip(&b.data).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
}

/// An empty folder that is deleted afterwards.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("snapview-edit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> =
            std::fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
