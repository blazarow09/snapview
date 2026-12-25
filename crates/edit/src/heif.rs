//! Finds the EXIF item in HEIC and AVIF files, which are built from nested boxes.

/// Reads big-endian numbers in sequence.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(length)?;
        self.0 = tail;
        Some(head)
    }

    /// A number of `length` bytes, 0 when that is none.
    fn number(&mut self, length: usize) -> Option<u64> {
        Some(self.take(length)?.iter().fold(0, |n, &b| n << 8 | u64::from(b)))
    }

    fn next_box(&mut self) -> Option<(&'a [u8], &'a [u8])> {
        let size = self.number(4)?;
        let name = self.take(4)?;
        let length = match size {
            0 => self.0.len(),
            1 => usize::try_from(self.number(8)?.checked_sub(16)?).ok()?,
            _ => (size as usize).checked_sub(8)?,
        };
        Some((name, self.take(length)?))
    }

    fn find(mut self, wanted: &[u8; 4]) -> Option<&'a [u8]> {
        loop {
            let (name, body) = self.next_box()?;
            if name == wanted {
                return Some(body);
            }
        }
    }
}

pub fn exif(file: &[u8]) -> Option<Vec<u8>> {
    let meta = Reader(file).find(b"meta")?.get(4..)?;
    let item = exif_item(Reader(meta).find(b"iinf")?)?;
    let data = item_data(file, meta, item)?;
    // The item starts with the distance to the actual data.
    let skip = u32::from_be_bytes(data.get(..4)?.try_into().ok()?) as usize;
    data.get(4usize.checked_add(skip)?..).map(<[u8]>::to_vec)
}

fn exif_item(iinf: &[u8]) -> Option<u64> {
    let mut reader = Reader(iinf);
    let version = reader.number(4)? >> 24;
    reader.number(if version == 0 { 2 } else { 4 })?;
    loop {
        let (_, body) = reader.next_box()?;
        let mut entry = Reader(body);
        let version = entry.number(4)? >> 24;
        if version >= 2 {
            let id = entry.number(if version == 2 { 2 } else { 4 })?;
            entry.number(2)?;
            if entry.take(4)? == b"Exif" {
                return Some(id);
            }
        }
    }
}

fn item_data(file: &[u8], meta: &[u8], wanted: u64) -> Option<Vec<u8>> {
    let mut iloc = Reader(Reader(meta).find(b"iloc")?);
    let version = iloc.number(4)? >> 24;
    let sizes = iloc.number(2)?;
    let size = |shift: u32| (sizes >> shift & 15) as usize;
    let id_size = if version < 2 { 2 } else { 4 };
    for _ in 0..iloc.number(id_size)? {
        let id = iloc.number(id_size)?;
        let inside_meta = version > 0 && iloc.number(2)? & 15 == 1;
        iloc.number(2)?;
        let base = iloc.number(size(4))?;
        let mut data = Vec::new();
        for _ in 0..iloc.number(2)? {
            iloc.number(if version > 0 { size(0) } else { 0 })?;
            let (offset, length) = (iloc.number(size(12))?, iloc.number(size(8))?);
            if id == wanted {
                let source = if inside_meta { Reader(meta).find(b"idat")? } else { file };
                let from = usize::try_from(base.checked_add(offset)?).ok()?;
                data.extend_from_slice(source.get(from..from.checked_add(usize::try_from(length).ok()?)?)?);
            }
        }
        if id == wanted {
            return Some(data);
        }
    }
    None
}
