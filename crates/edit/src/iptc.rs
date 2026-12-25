//! Captions and keywords in the older format of news agencies, which JPEGs keep among Photoshop's own data.

const MARK: &[u8] = b"Photoshop 3.0\0";
const CAPTIONS: u16 = 0x0404;
/// Orientation, and a preview with its format.
const OUTDATED: [u8; 4] = [131, 200, 201, 202];

/// The content for a new APP13 segment, made from those of the old file. Everything else of Photoshop's,
/// like thumbnails, paths and colour profiles, describes the old picture.
pub fn refreshed<'a>(segments: impl Iterator<Item = (u8, &'a [u8])>) -> Option<Vec<u8>> {
    let old: Vec<u8> = segments.filter(|s| s.0 == 0xED).filter_map(|s| s.1.strip_prefix(MARK)).flatten().copied().collect();
    let captions = without_outdated(captions(&old)?);
    if captions.is_empty() {
        return None;
    }
    let head = [MARK, b"8BIM", &CAPTIONS.to_be_bytes(), &[0, 0], &(captions.len() as u32).to_be_bytes()].concat();
    let padding = vec![0; captions.len() % 2];
    Some([head, captions, padding].concat())
}

fn captions(mut resources: &[u8]) -> Option<&[u8]> {
    loop {
        let rest = resources.strip_prefix(b"8BIM")?;
        let id = u16::from_be_bytes(*rest.first_chunk()?);
        // The name with its length in front is padded to an even size, and so is the content.
        let name = (usize::from(*rest.get(2)?) + 1).next_multiple_of(2);
        let rest = rest.get(2 + name..)?;
        let length = u32::from_be_bytes(*rest.first_chunk()?) as usize;
        let content = rest.get(4..4 + length)?;
        if id == CAPTIONS {
            return Some(content);
        }
        resources = rest.get(4 + length.next_multiple_of(2)..)?;
    }
}

fn without_outdated(mut fields: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let &[0x1C, record, number, high, low, ..] = fields {
        let length = usize::from(u16::from_be_bytes([high, low]));
        // Lengths beyond 32 KB are written differently; only previews are that long.
        let Some((field, rest)) = fields.split_at_checked(5 + length).filter(|_| length < 0x8000) else { break };
        if record != 2 || !OUTDATED.contains(&number) {
            out.extend(field);
        }
        fields = rest;
    }
    out
}
