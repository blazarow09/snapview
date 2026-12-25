//! Builds and reads EXIF independently of the code under test.
#![allow(dead_code)]

const ASCII: u16 = 2;
const SHORT: u16 = 3;
const LONG: u16 = 4;
const UNDEFINED: u16 = 7;

pub const MAKER_NOTE: &[u8] = b"private data of the camera maker";
pub const DATE: &[u8] = b"2024:05:17 09:30:00\0";

struct Writer {
    big: bool,
    bytes: Vec<u8>,
}

impl Writer {
    fn short(&self, v: u16) -> [u8; 2] {
        if self.big { v.to_be_bytes() } else { v.to_le_bytes() }
    }

    fn long(&self, v: u32) -> [u8; 4] {
        if self.big { v.to_be_bytes() } else { v.to_le_bytes() }
    }

    /// Writes a directory at the current end, its values after it, and returns where the link to the next one is.
    fn directory(&mut self, entries: &[(u16, u16, Vec<u8>)]) -> usize {
        let mut values = self.bytes.len() + 2 + entries.len() * 12 + 4;
        let mut tail: Vec<u8> = Vec::new();
        let count = self.short(entries.len() as u16);
        self.bytes.extend(count);
        for (tag, kind, data) in entries {
            let size = match *kind {
                SHORT => 2,
                LONG => 4,
                _ => 1,
            };
            let head = [self.short(*tag), self.short(*kind)].concat();
            self.bytes.extend(head);
            let count = self.long((data.len() / size) as u32);
            self.bytes.extend(count);
            if data.len() <= 4 {
                self.bytes.extend(data.iter().copied().chain([0; 4]).take(4));
            } else {
                let at = self.long(values as u32);
                self.bytes.extend(at);
                tail.extend(data);
                values += data.len();
            }
        }
        let link = self.bytes.len();
        self.bytes.extend([0; 4]);
        self.bytes.extend(tail);
        link
    }

    fn point(&mut self, link: usize) {
        let at = self.long(self.bytes.len() as u32);
        self.bytes[link..link + 4].copy_from_slice(&at);
    }
}

/// EXIF of a sideways photo: orientation 6, another colour space, an old size, a maker note and a thumbnail.
pub fn sample(big: bool) -> Vec<u8> {
    build(big, MAKER_NOTE.to_vec(), |_| Vec::new(), &[])
}

/// The same with a picture as its thumbnail, as a JPEG or in rows, and a preview in the maker note.
pub fn with_thumbnail(big: bool, compressed: bool, picture: &[u8], preview: &[u8]) -> Vec<u8> {
    let note = [MAKER_NOTE, preview, b"after"].concat();
    let half = picture.len() as u32 / 2;
    let entries = |w: &Writer| {
        if compressed {
            let at = w.bytes.len() as u32 + 2 + 2 * 12 + 4;
            return vec![(0x0201, LONG, w.long(at).to_vec()), (0x0202, LONG, w.long(half * 2).to_vec())];
        }
        // Two strips, whose positions and lengths are lists.
        let at = w.bytes.len() as u32 + 2 + 2 * 12 + 4 + 8 + 4;
        let lengths = [w.short(half as u16), w.short(half as u16)].concat();
        vec![(0x0111, LONG, [w.long(at), w.long(at + half)].concat()), (0x0117, SHORT, lengths)]
    };
    build(big, note, entries, picture)
}

fn build(big: bool, note: Vec<u8>, thumbnail: impl Fn(&Writer) -> Vec<(u16, u16, Vec<u8>)>, picture: &[u8]) -> Vec<u8> {
    let mut w = Writer { big, bytes: if big { b"MM\0*\0\0\0\x08".to_vec() } else { b"II*\0\x08\0\0\0".to_vec() } };
    let make = b"ACME Cameras\0".to_vec();
    let link = w.directory(&[(0x010F, ASCII, make), (0x0112, SHORT, w.short(6).to_vec()), (0x8769, LONG, vec![0; 4])]);
    let camera_pointer = link - 4;
    w.point(camera_pointer);
    w.directory(&[
        (0x9003, ASCII, DATE.to_vec()),
        (0x927C, UNDEFINED, note),
        (0xA001, SHORT, w.short(0xFFFF).to_vec()),
        (0xA002, LONG, w.long(4000).to_vec()),
        (0xA003, SHORT, w.short(3000).to_vec()),
    ]);
    w.point(link);
    let mut entries = thumbnail(&w);
    if entries.is_empty() {
        entries.push((0x0103, SHORT, w.short(6).to_vec()));
    }
    w.directory(&entries);
    if picture.is_empty() {
        return w.bytes;
    }
    // Lists of up to four bytes stay in the directory, longer ones follow it.
    if entries[0].0 == 0x0111 {
        w.bytes.extend([0; 4]);
    }
    w.bytes.extend(picture);
    w.bytes
}

/// The values the tests ask about.
#[derive(Debug, PartialEq)]
pub struct Facts {
    pub make: Vec<u8>,
    pub orientation: Option<u32>,
    pub date: Vec<u8>,
    pub color_space: Option<u32>,
    pub size: Option<(u32, u32)>,
    pub maker_note: Vec<u8>,
    pub thumbnail: bool,
}

pub fn facts(tiff: &[u8]) -> Facts {
    let big = match &tiff[..4] {
        b"MM\0*" => true,
        b"II*\0" => false,
        other => panic!("not EXIF: {other:?}"),
    };
    let number = |at: usize, length: usize| {
        let fold = |n: u32, b: &u8| n << 8 | u32::from(*b);
        let bytes = &tiff[at..at + length];
        if big { bytes.iter().fold(0, fold) } else { bytes.iter().rev().fold(0, fold) }
    };
    let entry = |ifd: usize, tag: u32| (0..number(ifd, 2) as usize).map(|i| ifd + 2 + i * 12).find(|at| number(*at, 2) == tag);
    let value = |ifd, tag| entry(ifd, tag).map(|at| number(at + 8, if number(at + 2, 2) == u32::from(SHORT) { 2 } else { 4 }));
    let bytes = |ifd, tag| {
        entry(ifd, tag).map_or(Vec::new(), |at| tiff[number(at + 8, 4) as usize..][..number(at + 4, 4) as usize].to_vec())
    };
    let root = number(4, 4) as usize;
    let camera = value(root, 0x8769).expect("no camera directory") as usize;
    Facts {
        make: bytes(root, 0x010F),
        orientation: value(root, 0x0112),
        date: bytes(camera, 0x9003),
        color_space: value(camera, 0xA001),
        size: value(camera, 0xA002).zip(value(camera, 0xA003)),
        maker_note: bytes(camera, 0x927C),
        thumbnail: number(root + 2 + 12 * number(root, 2) as usize, 4) != 0,
    }
}
