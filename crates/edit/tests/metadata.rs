//! XMP, IPTC and resolution, and what must not survive of the picture before the edit.

mod common;

use common::{Folder, picture, tiff};
use edit::save;
use pixels::Pixels;
use std::fs;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::core::HSTRING;

const XMP_MARK: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const XMP: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:tiff="http://ns.adobe.com/tiff/1.0/" xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
 xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:exif="http://ns.adobe.com/exif/1.0/" xmlns:dc="http://purl.org/dc/elements/1.1/"
 xmlns:xmpNote="http://ns.adobe.com/xmp/note/" xmlns:xmpGImg="http://ns.adobe.com/xap/1.0/g/img/"
 xmlns:mwg-rs="http://www.metadataworkinggroup.com/schemas/regions/" xmlns:GPano="http://ns.google.com/photos/1.0/panorama/"
 xmp:Rating="4" tiff:Orientation="6" tiff:Make='ACME > "Best"' exif:PixelXDimension="4000" crs:CropTop="0.25"
 xmpNote:HasExtendedXMP="00112233445566778899AABBCCDDEEFF">
<dc:title><rdf:Alt><rdf:li xml:lang="x-default">Залив &amp; пристан</rdf:li></rdf:Alt></dc:title>
<dc:subject><rdf:Bag><rdf:li>sea</rdf:li></rdf:Bag></dc:subject>
<!-- a <remark> -->
<exif:PixelYDimension>3000</exif:PixelYDimension>
<crs:ToneCurve><rdf:Seq><rdf:li>0, 0</rdf:li><crs:ToneCurve/></rdf:Seq></crs:ToneCurve>
<xmp:Thumbnails><rdf:Alt><rdf:li xmpGImg:image="OLDPICTURE"/></rdf:Alt></xmp:Thumbnails>
<mwg-rs:Regions rdf:parseType="Resource"><mwg-rs:RegionList>face</mwg-rs:RegionList></mwg-rs:Regions>
<GPano:FullPanoWidthPixels>9000</GPano:FullPanoWidthPixels>
<xmp:Label/>
</rdf:Description></rdf:RDF></x:xmpmeta>
<?xpacket end="w"?>"#;
const KEPT: [&str; 6] =
    ["xmp:Rating=\"4\"", "ACME > \"Best\"", "Залив &amp; пристан", "<rdf:li>sea</rdf:li>", "<xmp:Label/>", "end=\"w\""];
const OUTDATED: [&str; 9] =
    ["Orientation", "PixelX", "PixelY", "3000", "crs:Crop", "ToneCurve", "OLDPICTURE", "face", "GPano:Full"];
/// Record 2: a caption, the orientation and a preview.
const CAPTION: &[u8] = b"\x1C\x02\x78\0\x07Harbour";
const IPTC: &[u8] = b"\x1C\x02\x78\0\x07Harbour\x1C\x02\x83\0\x01L\x1C\x02\xCA\0\x0AOLDPREVIEW\x1C\x02\x19\0\x03sea";

fn photo(width: u32, height: u32) -> Pixels {
    picture(width, height, |x, y| [(x * 2) as u8, (y * 3) as u8, 90, 255])
}

fn segment(marker: u8, body: &[&[u8]]) -> Vec<u8> {
    let body = body.concat();
    [&[0xFF, marker][..], &(body.len() as u16 + 2).to_be_bytes(), &body].concat()
}

/// A resource as Photoshop stores it.
fn resource(id: u16, data: &[u8]) -> Vec<u8> {
    let padding = vec![0; data.len() % 2];
    [b"8BIM", &id.to_be_bytes()[..], &[0, 0], &(data.len() as u32).to_be_bytes(), data, &padding].concat()
}

/// A JPEG at 300 dpi with `segments` after its JFIF header.
fn jpeg(folder: &Folder, name: &str, segments: &[Vec<u8>]) -> PathBuf {
    let path = folder.file(name);
    save(&photo(80, 60), &path, 0.9, None).unwrap();
    let mut file = fs::read(&path).unwrap();
    assert_eq!(&file[6..11], b"JFIF\0");
    file[13] = 1;
    file[14..18].copy_from_slice(&[1, 44, 1, 44]);
    file.splice(20..20, segments.concat());
    fs::write(&path, file).unwrap();
    path
}

fn text_in(path: &Path) -> String {
    String::from_utf8_lossy(&fs::read(path).unwrap()).into_owned()
}

fn dpi(path: &Path) -> (f64, f64) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        let name = HSTRING::from(path);
        let decoder = wic.CreateDecoderFromFilename(&name, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).unwrap();
        let (mut x, mut y) = (0.0, 0.0);
        decoder.GetFrame(0).unwrap().GetResolution(&mut x, &mut y).unwrap();
        (x.round(), y.round())
    }
}

#[test]
fn xmp_follows_the_photo_without_the_old_geometry() {
    let folder = Folder::new("xmp");
    let mut source = jpeg(&folder, "source.jpg", &[segment(0xE1, &[XMP_MARK, XMP.as_bytes()])]);
    // From each file on to the next.
    for name in ["a.jpg", "b.png", "c.webp", "d.tif", "e.jpg"] {
        let path = folder.file(name);
        save(&photo(40, 30), &path, 0.9, Some(&source)).unwrap();
        let text = text_in(&path);
        for kept in KEPT {
            assert!(text.contains(kept), "{name} lost {kept}");
        }
        for outdated in OUTDATED {
            assert!(!text.contains(outdated), "{name} still has {outdated}");
        }
        assert_eq!(text.matches("x:xmpmeta").count(), 2, "{name}");
        source = path;
    }
}

#[test]
fn windows_reads_the_copied_xmp() {
    let folder = Folder::new("wicxmp");
    let source = jpeg(&folder, "source.jpg", &[segment(0xE1, &[XMP_MARK, XMP.as_bytes()])]);
    for (name, query) in [("a.jpg", "/xmp/xmp:Rating"), ("a.png", "/xmp/xmp:Rating"), ("a.tif", "/ifd/xmp/xmp:Rating")] {
        let path = folder.file(name);
        save(&photo(40, 30), &path, 0.9, Some(&source)).unwrap();
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
            let file = HSTRING::from(path.as_path());
            let decoder = wic.CreateDecoderFromFilename(&file, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).unwrap();
            let reader = decoder.GetFrame(0).unwrap().GetMetadataQueryReader().unwrap();
            let mut value = Default::default();
            reader.GetMetadataByName(&HSTRING::from(query), &mut value).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }
}

#[test]
fn iptc_captions_survive_overwriting_a_jpeg() {
    let folder = Folder::new("iptc");
    let resources = [resource(0x0409, b"OLDTHUMBNAIL"), resource(0x0404, IPTC), resource(0x040F, b"PROFILE")].concat();
    let path = jpeg(&folder, "a.jpg", &[segment(0xED, &[b"Photoshop 3.0\0", &resources])]);
    save(&photo(40, 30), &path, 0.9, Some(&path)).unwrap();
    save(&photo(30, 30), &path, 0.9, Some(&path)).unwrap();
    let file = fs::read(&path).unwrap();
    let expected = [CAPTION, b"\x1C\x02\x19\0\x03sea"].concat();
    let whole = segment(0xED, &[b"Photoshop 3.0\0", &resource(0x0404, &expected)]);
    assert!(file.windows(whole.len()).any(|w| w == whole));
    assert!(!text_in(&path).contains("OLD") && !text_in(&path).contains("PROFILE"));
}

#[test]
fn resolution_survives() {
    let folder = Folder::new("dpi");
    let source = jpeg(&folder, "source.jpg", &[]);
    assert_eq!(dpi(&source), (300.0, 300.0));
    for name in ["a.jpg", "a.png", "a.tif", "a.bmp"] {
        let path = folder.file(name);
        save(&photo(40, 30), &path, 0.9, Some(&source)).unwrap();
        assert_eq!(dpi(&path), (300.0, 300.0), "{name}");
        save(&photo(20, 30), &path, 0.9, Some(&path)).unwrap();
        assert_eq!(dpi(&path), if name == "a.bmp" { (96.0, 96.0) } else { (300.0, 300.0) }, "{name} saved over");
        save(&photo(20, 30), &path, 0.9, None).unwrap();
        assert_eq!(dpi(&path), (96.0, 96.0), "{name} without a source");
    }
    // Nonsense and pixel shapes are not resolutions.
    for (unit, value, expected) in [(1, 0, 96.0), (0, 1, 96.0), (2, 100, 254.0)] {
        let path = jpeg(&folder, "odd.jpg", &[]);
        let mut file = fs::read(&path).unwrap();
        file[13..18].copy_from_slice(&[unit, 0, value, 0, value]);
        fs::write(&path, file).unwrap();
        save(&photo(20, 30), &path, 0.9, Some(&path)).unwrap();
        assert_eq!(dpi(&path), (expected, expected), "{unit} {value}");
    }
}

#[test]
fn nothing_of_the_old_picture_stays_in_the_exif() {
    let folder = Folder::new("thumbnail");
    let old = |file: &[u8]| file.windows(9).any(|w| w == b"OLDPIXELS");
    // A small JPEG inside the maker's private data.
    let preview =
        [&[0xFF, 0xD8][..], &segment(0xFE, &[b"OLDPIXELS"]), &segment(0xDA, &[b"\x01"]), b"OLDPIXELS\xFF\0\xFF\xD9"].concat();
    for big in [true, false] {
        for compressed in [true, false] {
            let exif = tiff::with_thumbnail(big, compressed, b"OLDPIXELS and more OLDPIXELS", &preview);
            assert!(old(&exif));
            let path = jpeg(&folder, "a.jpg", &[segment(0xE1, &[b"Exif\0\0", &exif])]);
            save(&photo(20, 20), &path, 0.9, Some(&path)).unwrap();
            let file = fs::read(&path).unwrap();
            assert!(!old(&file), "big: {big}, compressed: {compressed}");
            let at = file.windows(6).position(|w| w == b"Exif\0\0").unwrap() + 6;
            let facts = tiff::facts(&file[at..]);
            assert_eq!((facts.date.as_slice(), facts.thumbnail), (tiff::DATE, false));
            assert!(facts.maker_note.starts_with(tiff::MAKER_NOTE) && facts.maker_note.ends_with(b"after"));
        }
    }
}

#[test]
fn damaged_xmp_and_iptc_never_stop_a_save() {
    let folder = Folder::new("damaged-xmp");
    let resources = resource(0x0404, IPTC);
    let segments = [segment(0xE1, &[XMP_MARK, XMP.as_bytes()]), segment(0xED, &[b"Photoshop 3.0\0", &resources])];
    let source = jpeg(&folder, "a.jpg", &segments);
    let whole = fs::read(&source).unwrap();
    let path = folder.file("copy.jpg");
    let end = 20 + segments.concat().len();
    for at in (18..end).step_by(7) {
        fs::write(&source, &whole[..at]).unwrap();
        save(&photo(9, 9), &path, 0.9, Some(&source)).unwrap();
        let mut file = whole.clone();
        file[at] ^= 0xFF;
        fs::write(&source, file).unwrap();
        save(&photo(9, 9), &path, 0.9, Some(&source)).unwrap();
        assert_eq!(common::load(&path).width, 9);
    }
}
