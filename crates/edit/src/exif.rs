//! Carries EXIF from one image file to another. EXIF is a small TIFF file inside the image file; it is moved
//! as it is wherever possible, because camera makers' private data does not survive rearranging.

use crate::containers::{Kind, chunk, jpeg_length, jpeg_segments};
use crate::heif;
use std::ops::Range;

const DESCRIPTION: [u16; 14] =
    [0x010E, 0x010F, 0x0110, 0x0131, 0x0132, 0x013B, 0x013C, 0x4746, 0x4749, 0x8298, 0x9C9B, 0x9C9C, 0x9C9D, 0x9C9E];
const ORIENTATION: u16 = 0x0112;
const EXIF_IFD: u16 = 0x8769;
const GPS_IFD: u16 = 0x8825;
const MAKER_NOTE: u16 = 0x927C;
const COLOR_SPACE: u16 = 0xA001;
const WIDTH: u16 = 0xA002;
const HEIGHT: u16 = 0xA003;
const INTEROP_IFD: u16 = 0xA005;
const X_RESOLUTION: u16 = 0x011A;
const Y_RESOLUTION: u16 = 0x011B;
const RESOLUTION_UNIT: u16 = 0x0128;
const XMP: u16 = 0x02BC;
/// Where a thumbnail's data is and how long: in rows, or as a JPEG.
const THUMBNAIL: [(u16, u16); 2] = [(0x0111, 0x0117), (0x0201, 0x0202)];
const SHORT: u16 = 3;
const LONG: u16 = 4;

/// The EXIF of an image file, whatever its format.
pub fn read(file: &[u8]) -> Option<Vec<u8>> {
    let found = match Kind::of(file) {
        Kind::Jpeg => {
            jpeg_segments(file).find_map(|(marker, body)| (marker == 0xE1).then(|| body.strip_prefix(b"Exif\0\0")).flatten())
        }
        Kind::Png => chunk(file, b"eXIf"),
        Kind::Webp => chunk(file, b"EXIF").map(|body| body.strip_prefix(b"Exif\0\0").unwrap_or(body)),
        Kind::Heif => return heif::exif(file).filter(|exif| Tiff::open(exif).is_some()),
        Kind::Other => return rebuilt(file),
    };
    found.filter(|exif| Tiff::open(exif).is_some()).map(<[u8]>::to_vec)
}

/// The XMP inside a TIFF file.
pub fn xmp(tiff: &[u8]) -> Option<Vec<u8>> {
    let tiff = Tiff::open(tiff)?;
    Some(tiff.read_entry(tiff.entry(tiff.root()?, XMP)?)?.data)
}

/// Pixels per inch, across and down.
pub fn resolution(exif: &[u8]) -> Option<(f64, f64)> {
    let tiff = Tiff::open(exif)?;
    let root = tiff.root()?;
    let ratio = |tag| {
        let data = tiff.read_entry(tiff.entry(root, tag)?)?.data;
        let part = |at: usize| Some(f64::from(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?)));
        Some(part(0)? / part(4)?)
    };
    let scale = match tiff.entry(root, RESOLUTION_UNIT).and_then(|at| tiff.u16(at + 8)) {
        Some(1) => return None,
        Some(3) => 2.54,
        _ => 1.0,
    };
    Some((ratio(X_RESOLUTION)? * scale, ratio(Y_RESOLUTION)? * scale))
}

/// Makes `exif` true for a new, upright sRGB image of the given size. Pictures inside it are wiped out, as they
/// show the image before the edit, with what was cropped away.
pub fn refresh(exif: &mut [u8], width: u32, height: u32) {
    let Some(tiff) = Tiff::open(exif) else { return };
    let big = tiff.big;
    let root = tiff.root();
    let camera = tiff.pointer(root, EXIF_IFD);
    let mut changes: Vec<(usize, u32, u16)> = Vec::new();
    let mut change = |ifd: Option<usize>, tag: u16, value: u32| {
        if let Some(at) = ifd.and_then(|ifd| tiff.entry(ifd, tag)) {
            let kind = tiff.u16(at + 2).unwrap_or(0);
            if tiff.u32(at + 4) == Some(1) && (kind == LONG || kind == SHORT && value <= 0xFFFF) {
                changes.push((at + 8, value, kind));
            }
        }
    };
    change(root, ORIENTATION, 1);
    change(camera, COLOR_SPACE, 1);
    change(camera, WIDTH, width);
    change(camera, HEIGHT, height);
    let thumbnail = root.and_then(|root| Some(root + 2 + 12 * usize::from(tiff.u16(root)?)));
    let thumbnail = thumbnail.and_then(|link| Some((link, tiff.u32(link)? as usize)));
    let mut pictures = previews(exif);
    if let Some((link, directory)) = thumbnail {
        changes.push((link, 0, LONG));
        pictures.extend(tiff.thumbnail(directory));
    }
    // In a damaged file these places may be anywhere.
    let needed = [Some(0), root, camera, tiff.pointer(root, GPS_IFD)];
    pictures.retain(|p| p.end <= exif.len() && !needed.iter().flatten().any(|at| p.contains(at)));
    for picture in pictures {
        exif[picture].fill(0);
    }
    for (at, value, kind) in changes {
        match (kind, big) {
            (SHORT, true) => exif[at..at + 2].copy_from_slice(&(value as u16).to_be_bytes()),
            (SHORT, false) => exif[at..at + 2].copy_from_slice(&(value as u16).to_le_bytes()),
            (_, true) => exif[at..at + 4].copy_from_slice(&value.to_be_bytes()),
            (_, false) => exif[at..at + 4].copy_from_slice(&value.to_le_bytes()),
        }
    }
}

/// The JPEGs inside `exif`: the usual thumbnail, and previews in the maker's private data.
fn previews(exif: &[u8]) -> Vec<Range<usize>> {
    let mut found: Vec<Range<usize>> = Vec::new();
    for at in 0..exif.len() {
        if exif[at..].starts_with(&[0xFF, 0xD8, 0xFF])
            && found.last().is_none_or(|last| last.end <= at)
            && let Some(length) = jpeg_length(&exif[at..])
        {
            found.push(at..at + length);
        }
    }
    found
}

/// `exif`, or what matters of it, in at most `limit` bytes.
pub fn within(exif: &[u8], limit: usize) -> Option<Vec<u8>> {
    if exif.len() <= limit { Some(exif.to_vec()) } else { rebuilt(exif).filter(|e| e.len() <= limit) }
}

/// Adds the entries to the file's own directory, which is written anew at the end.
pub fn add_to_tiff(file: &mut Vec<u8>, exif: Option<&[u8]>, xmp: Option<&str>) {
    let Some(target) = Tiff::open(file).filter(|t| !t.big) else { return };
    let Some(root) = target.root() else { return };
    let mut entries = target.entries(root);
    let mut additions = exif.and_then(Tiff::open).map(|source| Description::of(&source)).unwrap_or_default();
    if let Some(xmp) = xmp {
        additions.root.push(Entry { tag: XMP, kind: 1, count: xmp.len() as u32, data: xmp.as_bytes().to_vec() });
    }
    entries.retain(|e| e.tag != EXIF_IFD && e.tag != GPS_IFD && !additions.root.iter().any(|a| a.tag == e.tag));
    additions.write(file, entries);
}

/// A new EXIF block with the descriptive entries of any TIFF file, raw photo or other EXIF block.
fn rebuilt(tiff: &[u8]) -> Option<Vec<u8>> {
    let description = Description::of(&Tiff::open(tiff)?);
    if description.root.is_empty() && description.camera.is_empty() && description.place.is_empty() {
        return None;
    }
    let mut out = b"II*\0\0\0\0\0".to_vec();
    description.write(&mut out, Vec::new());
    Some(out)
}

struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
    /// The value in little-endian order.
    data: Vec<u8>,
}

/// What a TIFF says about the picture rather than about how its pixels are stored.
#[derive(Default)]
struct Description {
    root: Vec<Entry>,
    camera: Vec<Entry>,
    place: Vec<Entry>,
}

impl Description {
    fn of(tiff: &Tiff) -> Description {
        let entries = |ifd: Option<usize>| ifd.map(|ifd| tiff.entries(ifd)).unwrap_or_default();
        let root = tiff.root();
        let sub = |tag| entries(tiff.pointer(root, tag));
        Description {
            root: entries(root).into_iter().filter(|e| DESCRIPTION.contains(&e.tag)).collect(),
            // These two hold offsets of their own, which moving would break.
            camera: sub(EXIF_IFD).into_iter().filter(|e| e.tag != MAKER_NOTE && e.tag != INTEROP_IFD).collect(),
            place: sub(GPS_IFD),
        }
    }

    /// Appends all directories to a little-endian TIFF, the first one merged with `others`.
    fn write(self, out: &mut Vec<u8>, others: Vec<Entry>) {
        let mut root = others;
        root.extend(self.root);
        for (tag, entries) in [(EXIF_IFD, self.camera), (GPS_IFD, self.place)] {
            if !entries.is_empty() {
                let at = write_directory(out, entries);
                root.push(Entry { tag, kind: LONG, count: 1, data: at.to_le_bytes().to_vec() });
            }
        }
        let at = write_directory(out, root);
        out[4..8].copy_from_slice(&at.to_le_bytes());
    }
}

fn write_directory(out: &mut Vec<u8>, mut entries: Vec<Entry>) -> u32 {
    entries.sort_by_key(|e| e.tag);
    let mut directory = (entries.len() as u16).to_le_bytes().to_vec();
    for entry in entries {
        directory.extend(entry.tag.to_le_bytes());
        directory.extend(entry.kind.to_le_bytes());
        directory.extend(entry.count.to_le_bytes());
        let mut value = entry.data;
        if value.len() > 4 {
            out.resize(out.len().next_multiple_of(2), 0);
            let at = out.len() as u32;
            out.append(&mut value);
            value = at.to_le_bytes().to_vec();
        }
        value.resize(4, 0);
        directory.extend(value);
    }
    directory.extend([0; 4]);
    out.resize(out.len().next_multiple_of(2), 0);
    let at = out.len() as u32;
    out.extend(directory);
    at
}

/// Reads the directories of a TIFF file. All positions are checked, as files may be damaged.
struct Tiff<'a> {
    bytes: &'a [u8],
    big: bool,
}

impl<'a> Tiff<'a> {
    fn open(bytes: &'a [u8]) -> Option<Tiff<'a>> {
        match bytes.get(..4)? {
            b"II*\0" => Some(Tiff { bytes, big: false }),
            b"MM\0*" => Some(Tiff { bytes, big: true }),
            _ => None,
        }
    }

    fn u16(&self, at: usize) -> Option<u16> {
        let bytes = self.bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.big { u16::from_be_bytes(bytes) } else { u16::from_le_bytes(bytes) })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let bytes = self.bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.big { u32::from_be_bytes(bytes) } else { u32::from_le_bytes(bytes) })
    }

    fn root(&self) -> Option<usize> {
        self.u32(4).map(|at| at as usize)
    }

    fn positions(&self, ifd: usize) -> impl Iterator<Item = usize> {
        let count = usize::from(self.u16(ifd).unwrap_or(0));
        (0..count).map(move |i| ifd + 2 + 12 * i)
    }

    /// Position of the entry for `tag`.
    fn entry(&self, ifd: usize, tag: u16) -> Option<usize> {
        self.positions(ifd).find(|&at| self.u16(at) == Some(tag) && at + 12 <= self.bytes.len())
    }

    fn pointer(&self, ifd: Option<usize>, tag: u16) -> Option<usize> {
        self.u32(self.entry(ifd?, tag)? + 8).map(|at| at as usize)
    }

    /// Where the pictures described by the directory at `ifd` are.
    fn thumbnail(&self, ifd: usize) -> Vec<Range<usize>> {
        let numbers = |tag| {
            let entry = self.entry(ifd, tag).and_then(|at| self.read_entry(at));
            let size = if entry.as_ref().is_some_and(|e| e.kind == SHORT) { 2 } else { 4 };
            let number = |bytes: &[u8]| bytes.iter().rev().fold(0, |n, &b| n << 8 | usize::from(b));
            entry.map(|e| e.data.chunks_exact(size).map(number).collect::<Vec<_>>()).unwrap_or_default()
        };
        THUMBNAIL
            .iter()
            .flat_map(|&(at, length)| numbers(at).into_iter().zip(numbers(length)))
            .map(|(at, n)| at..at + n)
            .collect()
    }

    fn entries(&self, ifd: usize) -> Vec<Entry> {
        self.positions(ifd).filter_map(|at| self.read_entry(at)).collect()
    }

    fn read_entry(&self, at: usize) -> Option<Entry> {
        let (tag, kind, count) = (self.u16(at)?, self.u16(at + 2)?, self.u32(at + 4)?);
        // Size of a value, and of the numbers it is made of.
        let (size, unit) = match kind {
            1 | 2 | 6 | 7 => (1, 1),
            3 | 8 => (2, 2),
            4 | 9 | 11 | 13 => (4, 4),
            5 | 10 => (8, 4),
            12 => (8, 8),
            _ => return None,
        };
        let length = size * count as usize;
        let from = if length <= 4 { at + 8 } else { self.u32(at + 8)? as usize };
        let mut data = self.bytes.get(from..from.checked_add(length)?)?.to_vec();
        if self.big {
            data.chunks_exact_mut(unit).for_each(<[u8]>::reverse);
        }
        Some(Entry { tag, kind, count, data })
    }
}
