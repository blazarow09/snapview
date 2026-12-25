//! What a new file takes over from the one it was made from.

use crate::containers::{self, Kind, SEGMENT, chunks, insert_png_chunk, insert_segments, jpeg_segments};
use crate::{exif, iptc, xmp};

const JPEG_EXIF: &[u8] = b"Exif\0\0";
const JPEG_XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const PNG_XMP: &[u8] = b"XML:com.adobe.xmp\0";

#[derive(Default)]
pub struct Metadata {
    pub exif: Option<Vec<u8>>,
    pub xmp: Option<String>,
    iptc: Option<Vec<u8>>,
    /// Pixels per inch, across and down.
    pub dpi: Option<(f64, f64)>,
}

impl Metadata {
    /// The metadata in `file`, made true for a new image of the given size.
    pub fn read(file: &[u8], width: u32, height: u32) -> Metadata {
        let mut exif = exif::read(file);
        if let Some(exif) = &mut exif {
            exif::refresh(exif, width, height);
        }
        let jpeg = Kind::of(file) == Kind::Jpeg;
        Metadata {
            exif,
            xmp: old_xmp(file).and_then(|old| xmp::refreshed(std::str::from_utf8(&old).ok()?)),
            iptc: jpeg.then(|| iptc::refreshed(jpeg_segments(file))).flatten(),
            dpi: resolution(file).filter(|&(x, y)| [x, y].iter().all(|v| (1.0..=65535.0).contains(v))),
        }
    }

    pub fn add_to_jpeg(&self, file: &mut Vec<u8>) {
        let exif = self.exif.as_ref().and_then(|exif| exif::within(exif, SEGMENT - JPEG_EXIF.len()));
        let xmp = self.xmp.as_ref().filter(|xmp| xmp.len() <= SEGMENT - JPEG_XMP.len());
        let segments = [
            exif.map(|exif| (0xE1, [JPEG_EXIF, &exif].concat())),
            xmp.map(|xmp| (0xE1, [JPEG_XMP, xmp.as_bytes()].concat())),
            self.iptc.as_ref().filter(|iptc| iptc.len() <= SEGMENT).map(|iptc| (0xED, iptc.clone())),
        ];
        insert_segments(file, &segments.into_iter().flatten().collect::<Vec<_>>());
    }

    pub fn add_to_png(&self, file: &mut Vec<u8>) {
        if let Some(xmp) = &self.xmp {
            // Not compressed, no language, no translated keyword.
            insert_png_chunk(file, b"iTXt", &[PNG_XMP, &[0; 4], xmp.as_bytes()].concat());
        }
        if let Some(exif) = &self.exif {
            insert_png_chunk(file, b"eXIf", exif);
        }
    }

    pub fn add_to_tiff(&self, file: &mut Vec<u8>) {
        exif::add_to_tiff(file, self.exif.as_deref(), self.xmp.as_deref());
    }
}

fn old_xmp(file: &[u8]) -> Option<Vec<u8>> {
    let found = match Kind::of(file) {
        Kind::Jpeg => {
            jpeg_segments(file).find_map(|(marker, body)| (marker == 0xE1).then(|| body.strip_prefix(JPEG_XMP)).flatten())
        }
        Kind::Png => chunks(file).find_map(|(name, body)| {
            let rest = (name == b"iTXt").then(|| body.strip_prefix(PNG_XMP)).flatten()?;
            let &[0, _, ref rest @ ..] = rest else { return None };
            // Language, translated keyword, text.
            rest.splitn(3, |&b| b == 0).nth(2)
        }),
        Kind::Webp => containers::chunk(file, b"XMP "),
        Kind::Heif => None,
        Kind::Other => return exif::xmp(file),
    };
    found.map(<[u8]>::to_vec)
}

fn resolution(file: &[u8]) -> Option<(f64, f64)> {
    let own = match Kind::of(file) {
        Kind::Jpeg => jpeg_segments(file).find_map(|(marker, body)| match (marker, body) {
            (0xE0, &[b'J', b'F', b'I', b'F', 0, _, _, unit @ 1..=2, x1, x0, y1, y0, ..]) => {
                let scale = if unit == 1 { 1.0 } else { 2.54 };
                Some([[x1, x0], [y1, y0]].map(|v| f64::from(u16::from_be_bytes(v)) * scale))
            }
            _ => None,
        }),
        Kind::Png => containers::chunk(file, b"pHYs").and_then(|body| {
            let &[x3, x2, x1, x0, y3, y2, y1, y0, 1] = body else { return None };
            // Per metre.
            Some([[x3, x2, x1, x0], [y3, y2, y1, y0]].map(|v| f64::from(u32::from_be_bytes(v)) * 0.0254))
        }),
        _ => None,
    };
    let exif = || exif::resolution(&exif::read(file)?);
    own.map(|[x, y]| (x, y)).or_else(|| exif::resolution(file)).or_else(exif)
}
