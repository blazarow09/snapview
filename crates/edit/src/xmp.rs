//! Takes out of an XMP packet what is no longer true after an edit.

/// Settings of raw converters, which would be applied a second time, panoramas, depth maps, motion photos, face
/// frames and gain maps: all belong to the pixels of the old file.
const OUTDATED_GROUPS: [&str; 12] =
    ["crs", "crd", "GPano", "GDepth", "GImage", "GCamera", "GContainer", "Container", "Item", "mwg-rs", "hdrgm", "HDRGainMap"];
const OUTDATED: [&str; 12] = [
    "tiff:Orientation",
    "tiff:ImageWidth",
    "tiff:ImageLength",
    "exif:PixelXDimension",
    "exif:PixelYDimension",
    "exif:ColorSpace",
    "photoshop:ICCProfile",
    "photoshop:ColorMode",
    "xmp:Thumbnails",
    "xap:Thumbnails",
    "xmpNote:HasExtendedXMP",
    "xmpGImg:image",
];

fn is_outdated(name: &str) -> bool {
    OUTDATED.contains(&name) || name.split_once(':').is_some_and(|(group, _)| OUTDATED_GROUPS.contains(&group))
}

/// The packet without outdated properties; `None` when it is not well formed.
pub fn refreshed(xmp: &str) -> Option<String> {
    let mut out = String::with_capacity(xmp.len());
    let mut rest = xmp;
    // Elements open around `rest`, those written and those inside an outdated one.
    let (mut kept, mut dropped) = (0usize, 0usize);
    while let Some(at) = rest.find('<') {
        let (text, markup) = rest.split_at(at);
        let (tag, after) = markup.split_at(markup_length(markup)?);
        rest = after;
        let opens = usize::from(!tag.ends_with("/>"));
        if dropped == 0 {
            out.push_str(text);
        }
        match tag.as_bytes().get(1)? {
            b'?' | b'!' if dropped == 0 => out.push_str(tag),
            b'?' | b'!' => {}
            b'/' if dropped > 0 => dropped -= 1,
            b'/' => {
                kept = kept.checked_sub(1)?;
                out.push_str(tag);
            }
            _ if dropped > 0 => dropped += opens,
            _ if is_outdated(name(tag)) => dropped = opens,
            _ => {
                kept += opens;
                push_tag(&mut out, tag)?;
            }
        }
    }
    (kept == 0 && dropped == 0 && !out.is_empty()).then(|| out + rest)
}

/// Length of the tag, comment or instruction at the start of `markup`.
fn markup_length(markup: &str) -> Option<usize> {
    for (start, end) in [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")] {
        if markup.starts_with(start) {
            return Some(markup.find(end)? + end.len());
        }
    }
    let mut quote = None;
    let end = markup.bytes().position(|b| {
        match quote {
            Some(q) if b == q => quote = None,
            None if b == b'"' || b == b'\'' => quote = Some(b),
            _ => {}
        }
        quote.is_none() && b == b'>'
    })?;
    (!markup.starts_with("<!")).then_some(end + 1)
}

fn name(tag: &str) -> &str {
    let name = &tag[1..];
    &name[..name.find(|c: char| c.is_whitespace() || c == '/' || c == '>').unwrap_or(name.len())]
}

/// Writes a tag without its outdated attributes.
fn push_tag(out: &mut String, tag: &str) -> Option<()> {
    let (start, mut rest) = tag.split_at(1 + name(tag).len());
    out.push_str(start);
    loop {
        let attribute = rest.trim_start();
        if attribute.starts_with(['/', '>']) {
            out.push_str(rest);
            return Some(());
        }
        let equals = attribute.find('=')?;
        let value = attribute[equals + 1..].trim_start();
        let quote = value.chars().next().filter(|q| ['"', '\''].contains(q))?;
        let after = &value[1 + value[1..].find(quote)? + 1..];
        if !is_outdated(attribute[..equals].trim_end()) {
            out.push_str(&rest[..rest.len() - after.len()]);
        }
        rest = after;
    }
}
