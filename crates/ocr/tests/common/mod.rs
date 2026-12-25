//! Renders known text through DirectWrite/Direct2D into memory, the way Windows apps draw it.
#![allow(dead_code)]

use pixels::Pixels;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::core::{HSTRING, w};
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone, Copy)]
pub struct Style {
    pub font: &'static str,
    pub px: f32,
    pub fg: [f32; 4],
    pub bg: [f32; 4],
    pub clear_type: bool,
    pub bold: bool,
    pub degrees: f32,
}

pub const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
pub const WHITE: [f32; 4] = [1.0; 4];

impl Default for Style {
    fn default() -> Self {
        Style { font: "Segoe UI", px: 16.0, fg: BLACK, bg: WHITE, clear_type: false, bold: false, degrees: 0.0 }
    }
}

/// Text wrapped inside `[x, y, w, h]`.
pub struct Block<'a> {
    pub text: &'a str,
    pub area: [f32; 4],
    pub px: f32,
}

pub fn render_blocks(width: u32, height: u32, style: Style, blocks: &[Block]) -> Pixels {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        let bitmap = wic.CreateBitmap(width, height, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad).unwrap();
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap();
        let target = d2d
            .CreateWicBitmapRenderTarget(
                &bitmap,
                &D2D1_RENDER_TARGET_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                },
            )
            .unwrap();
        let color = |[r, g, b, a]: [f32; 4]| D2D1_COLOR_F { r, g, b, a };
        target.BeginDraw();
        target.SetTextAntialiasMode(if style.clear_type {
            D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE
        } else {
            D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE
        });
        target.Clear(Some(&color(style.bg)));
        let brush = target.CreateSolidColorBrush(&color(style.fg), None).unwrap();
        let centre = Vector2 { x: width as f32 / 2.0, y: height as f32 / 2.0 };
        target.SetTransform(&Matrix3x2::rotation_around(style.degrees, centre));
        for block in blocks {
            let format = dwrite
                .CreateTextFormat(
                    &HSTRING::from(style.font),
                    None,
                    if style.bold { DWRITE_FONT_WEIGHT_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL },
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    block.px,
                    w!("en-us"),
                )
                .unwrap();
            let text: Vec<u16> = block.text.encode_utf16().collect();
            let [x, y, w, h] = block.area;
            let area = D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h };
            target.DrawText(&text, &format, &area, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
        }
        target.EndDraw(None, None).unwrap();
        let mut data = vec![0; (width * height * 4) as usize];
        bitmap.CopyPixels(std::ptr::null(), width * 4, &mut data).unwrap();
        Pixels { width, height, data }
    }
}

/// A paragraph in one style, on a canvas about 60 em wide.
pub fn render(text: &str, style: Style) -> Pixels {
    let width = (style.px * 48.0) as u32;
    let rows = text.lines().map(|l| l.chars().count() / 60 + 1).sum::<usize>();
    let margin = style.px * if style.degrees == 0.0 { 1.0 } else { 3.5 };
    let height = (rows as f32 * style.px * 1.5 + 2.0 * margin) as u32;
    let area = [margin, margin, width as f32 - 2.0 * margin, height as f32];
    render_blocks(width, height, style, &[Block { text, area, px: style.px }])
}

pub fn save_png(image: &Pixels, path: &std::path::Path) {
    use windows::Win32::Foundation::GENERIC_WRITE;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        let stream = wic.CreateStream().unwrap();
        stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0).unwrap();
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()).unwrap();
        encoder.Initialize(&stream, WICBitmapEncoderNoCache).unwrap();
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut()).unwrap();
        let frame = frame.unwrap();
        frame.Initialize(None).unwrap();
        let source = wic
            .CreateBitmapFromMemory(image.width, image.height, &GUID_WICPixelFormat32bppPBGRA, image.width * 4, &image.data)
            .unwrap();
        frame.WriteSource(&source, std::ptr::null()).unwrap();
        frame.Commit().unwrap();
        encoder.Commit().unwrap();
    }
}

/// Edit distance over the expected length, ignoring how whitespace is laid out.
pub fn char_error_rate(expected: &str, actual: &str) -> f64 {
    let squash = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect::<Vec<_>>();
    let (a, b) = (squash(expected), squash(actual));
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, expected) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for j in 0..b.len() {
            let cost = diagonal + usize::from(*expected != b[j]);
            diagonal = row[j + 1];
            row[j + 1] = cost.min(row[j] + 1).min(row[j + 1] + 1);
        }
    }
    row[b.len()] as f64 / a.len().max(1) as f64
}
