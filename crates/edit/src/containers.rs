//! Finds and adds the parts that JPEG, PNG and WebP files are made of.

use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Jpeg,
    Png,
    Webp,
    /// HEIC and AVIF.
    Heif,
    Other,
}

impl Kind {
    /// Judged by the first twelve bytes.
    pub fn of(file: &[u8]) -> Kind {
        match file {
            [0xFF, 0xD8, ..] => Kind::Jpeg,
            [0x89, b'P', b'N', b'G', ..] => Kind::Png,
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Kind::Webp,
            [_, _, _, _, b'f', b't', b'y', b'p', ..] => Kind::Heif,
            _ => Kind::Other,
        }
    }
}

/// Longest content of a JPEG segment.
pub const SEGMENT: usize = 0xFFFF - 2;

const START_OF_SCAN: u8 = 0xDA;

/// Marker and content of the segments before the image data.
pub fn jpeg_segments(file: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut at = 2;
    std::iter::from_fn(move || {
        let (marker, body) = segment(file, at)?;
        at = body.end;
        (marker != START_OF_SCAN).then(|| (marker, &file[body]))
    })
}

/// Length of the JPEG that `bytes` begin with.
pub fn jpeg_length(bytes: &[u8]) -> Option<usize> {
    let mut at = 2;
    loop {
        let (marker, body) = segment(bytes, at)?;
        at = body.end;
        if marker == START_OF_SCAN {
            // Within the image data 0xFF is never followed by a marker's number, other than that of a restart.
            return Some(at + bytes[at..].windows(2).position(|w| w == [0xFF, 0xD9])? + 2);
        }
    }
}

fn segment(file: &[u8], mut at: usize) -> Option<(u8, Range<usize>)> {
    while file.get(at) == Some(&0xFF) && file.get(at + 1) == Some(&0xFF) {
        at += 1;
    }
    let &[0xFF, marker, high, low] = file.get(at..at + 4)? else { return None };
    let body = at + 4..at + 2 + usize::from(u16::from_be_bytes([high, low]));
    (!matches!(marker, 0xD8 | 0xD9) && file.get(body.clone()).is_some()).then_some((marker, body))
}

/// Adds segments after the JFIF header, which has to be the first.
pub fn insert_segments(file: &mut Vec<u8>, segments: &[(u8, Vec<u8>)]) {
    let at = segment(file, 2).filter(|s| s.0 == 0xE0).map_or(2, |s| s.1.end);
    let whole = |(marker, body): &(u8, Vec<u8>)| [&[0xFF, *marker], &(body.len() as u16 + 2).to_be_bytes()[..], body].concat();
    file.splice(at..at, segments.iter().flat_map(whole));
}

/// Name and content of the chunks of a PNG or WebP file.
pub fn chunks(file: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let png = Kind::of(file) == Kind::Png;
    let mut at = if png { 8 } else { 12 };
    std::iter::from_fn(move || {
        let head = file.get(at..at + 8)?;
        let (name, length) = if png { (&head[4..], &head[..4]) } else { (&head[..4], &head[4..]) };
        let length: [u8; 4] = length.try_into().ok()?;
        let length = if png { u32::from_be_bytes(length) } else { u32::from_le_bytes(length) } as usize;
        let body = file.get(at + 8..at + 8 + length)?;
        // After it comes a checksum, or a byte that makes the length even.
        at += 8 + if png { length + 4 } else { length.next_multiple_of(2) };
        Some((name, body))
    })
}

pub fn chunk<'a>(file: &'a [u8], wanted: &[u8; 4]) -> Option<&'a [u8]> {
    chunks(file).find(|c| c.0 == wanted).map(|c| c.1)
}

pub fn insert_png_chunk(file: &mut Vec<u8>, name: &[u8; 4], body: &[u8]) {
    // Directly after the signature and the IHDR chunk.
    const AT: usize = 8 + 25;
    let content = [name, body].concat();
    let chunk = [&(body.len() as u32).to_be_bytes()[..], &content, &crc32(&content).to_be_bytes()].concat();
    if file.len() > AT {
        file.splice(AT..AT, chunk);
    }
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| if crc & 1 == 1 { crc >> 1 ^ 0xEDB8_8320 } else { crc >> 1 })
    })
}
