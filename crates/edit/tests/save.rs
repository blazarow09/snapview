//! Files are read back with Windows' own decoders, as other programs would.

mod common;

use common::{Folder, difference, load, picture, pixel, tiff};
use edit::{resize, save};
use pixels::Pixels;
use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

const EVERY_FORMAT: [&str; 6] = ["jpg", "png", "bmp", "tif", "gif", "webp"];

fn photo() -> Pixels {
    picture(120, 80, |x, y| [(x * 2) as u8, (y * 3) as u8, (200 - x - y / 2) as u8, 255])
}

fn see_through() -> Pixels {
    picture(64, 40, |x, y| {
        let alpha = x * 4;
        [(y * 6 * alpha / 255) as u8, 0, alpha as u8, alpha as u8]
    })
}

/// A JPEG as a camera held sideways writes it.
fn camera_jpeg(folder: &Folder, name: &str) -> std::path::PathBuf {
    let path = folder.file(name);
    save(&photo(), &path, 0.9, None).unwrap();
    let mut file = fs::read(&path).unwrap();
    let exif = tiff::sample(true);
    let length = (exif.len() + 8) as u16;
    file.splice(2..2, [&[0xFF, 0xE1], &length.to_be_bytes()[..], b"Exif\0\0", &exif].concat());
    fs::write(&path, file).unwrap();
    path
}

/// The EXIF block in a file, wherever the format keeps it.
fn exif_in(path: &Path) -> tiff::Facts {
    let file = fs::read(path).unwrap();
    let after = |mark: &[u8]| file.windows(mark.len()).position(|w| w == mark).expect("no EXIF") + mark.len();
    let start = match path.extension().unwrap().to_str().unwrap() {
        "jpg" => after(b"Exif\0\0"),
        "png" => after(b"eXIf"),
        "webp" => after(b"EXIF") + 4,
        _ => 0,
    };
    tiff::facts(&file[start..])
}

#[test]
fn lossless_formats_return_the_same_pixels() {
    let folder = Folder::new("lossless");
    for extension in ["png", "bmp", "tif", "tiff", "webp", "PNG"] {
        let path = folder.file(&format!("a.{extension}"));
        save(&photo(), &path, 0.5, None).unwrap();
        assert_eq!(difference(&load(&path), &photo()), 0, "{extension}");
    }
}

#[test]
fn transparency_survives_where_the_format_has_it() {
    let folder = Folder::new("alpha");
    for extension in ["png", "tif", "webp", "bmp"] {
        let path = folder.file(&format!("a.{extension}"));
        save(&see_through(), &path, 0.5, None).unwrap();
        assert!(difference(&load(&path), &see_through()) <= 1, "{extension}");
    }
    let path = folder.file("a.gif");
    save(&see_through(), &path, 0.5, None).unwrap();
    let gif = load(&path);
    assert_eq!((pixel(&gif, 0, 20)[3], pixel(&gif, 63, 20)[3]), (0, 255));
}

#[test]
fn jpeg_shows_transparent_images_on_white() {
    let folder = Folder::new("white");
    let path = folder.file("a.jpg");
    save(&picture(32, 32, |_, _| [0; 4]), &path, 0.95, None).unwrap();
    assert_eq!(pixel(&load(&path), 16, 16), [255; 4]);
    save(&picture(32, 32, |_, _| [0, 0, 128, 128]), &path, 0.95, None).unwrap();
    let [b, g, r, a] = pixel(&load(&path), 16, 16);
    assert!(r > 250 && b.abs_diff(127) < 5 && g.abs_diff(127) < 5 && a == 255, "{b} {g} {r}");
}

#[test]
fn jpeg_quality_trades_size_for_accuracy() {
    let folder = Folder::new("quality");
    let noisy = picture(200, 200, |x, y| [(x * y) as u8, ((x * 3) ^ y) as u8, (x + y * 5) as u8, 255]);
    let saved = |quality| {
        let path = folder.file("a.jpg");
        save(&noisy, &path, quality, None).unwrap();
        let error: u64 = load(&path).data.iter().zip(&noisy.data).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
        (fs::metadata(&path).unwrap().len(), error)
    };
    let (low, high) = (saved(0.3), saved(0.95));
    assert!(low.0 * 2 < high.0 && low.1 > high.1 * 2, "{low:?} {high:?}");
    for careless in [-1.0, 7.0, f32::NAN] {
        saved(careless);
    }
}

#[test]
fn fine_coloured_detail_stays_crisp_in_a_good_jpeg() {
    let folder = Folder::new("chroma");
    let stripes = picture(64, 64, |x, _| if x % 2 == 0 { [0, 0, 255, 255] } else { [255, 255, 255, 255] });
    save(&stripes, &folder.file("a.jpg"), 0.95, None).unwrap();
    let result = load(&folder.file("a.jpg"));
    let contrast = pixel(&result, 33, 30)[0].saturating_sub(pixel(&result, 32, 30)[0]);
    assert!(contrast > 200, "{contrast}");
}

#[test]
fn gif_colours_are_close() {
    let folder = Folder::new("gif");
    save(&photo(), &folder.file("a.gif"), 0.9, None).unwrap();
    let result = load(&folder.file("a.gif"));
    let error: u64 = result.data.iter().zip(&photo().data).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    assert!(error / (result.data.len() as u64) < 8);
}

#[test]
fn metadata_follows_the_photo_and_describes_the_new_image() {
    let folder = Folder::new("metadata");
    let original = camera_jpeg(&folder, "camera.jpg");
    let small = resize(&photo(), 60, 40);
    for extension in ["jpg", "png", "webp", "tif"] {
        let path = folder.file(&format!("copy.{extension}"));
        save(&small, &path, 0.9, Some(&original)).unwrap();
        let facts = exif_in(&path);
        assert_eq!(facts.make, b"ACME Cameras\0", "{extension}");
        assert_eq!(facts.date, tiff::DATE, "{extension}");
        assert!(matches!(facts.orientation, None | Some(1)), "{extension}: {facts:?}");
        assert_eq!(facts.color_space, Some(1), "{extension}");
        assert_eq!(facts.size, Some((60, 40)), "{extension}");
        assert!(!facts.thumbnail, "{extension} keeps the old thumbnail");
        assert_eq!(facts.maker_note.is_empty(), extension == "tif", "{extension}");
        let loaded = load(&path);
        assert_eq!((loaded.width, loaded.height), (60, 40), "{extension}");

        // And from there on to the next file.
        let next = folder.file("next.jpg");
        save(&small, &next, 0.9, Some(&path)).unwrap();
        assert_eq!(exif_in(&next).date, tiff::DATE, "from {extension}");
    }
    for extension in ["bmp", "gif"] {
        save(&small, &folder.file(&format!("copy.{extension}")), 0.9, Some(&original)).unwrap();
    }
}

#[test]
fn overwriting_a_photo_keeps_its_metadata() {
    let folder = Folder::new("overwrite");
    for name in ["camera.jpg", "again.jpg"] {
        let path = camera_jpeg(&folder, name);
        save(&resize(&photo(), 50, 50), &path, 0.9, Some(&path)).unwrap();
        save(&resize(&photo(), 30, 20), &path, 0.9, Some(&path)).unwrap();
        let facts = exif_in(&path);
        assert_eq!((facts.orientation, facts.size, facts.maker_note.as_slice()), (Some(1), Some((30, 20)), tiff::MAKER_NOTE));
        assert_eq!(load(&path).width, 30);
    }
    assert_eq!(folder.names(), ["again.jpg", "camera.jpg"]);
}

#[test]
fn metadata_is_read_from_heic() {
    let boxed = |name: &[u8], body: &[u8]| [&(body.len() as u32 + 8).to_be_bytes()[..], name, body].concat();
    let folder = Folder::new("heic");
    let exif = [&[0, 0, 0, 6][..], b"Exif\0\0", &tiff::sample(false)].concat();
    let head = boxed(b"ftyp", b"heic\0\0\0\0mif1heic");
    let item = |id: u8, kind: &[u8]| boxed(b"infe", &[&[2, 0, 0, 0, 0, id, 0, 0], kind, b"\0"].concat());
    let items = boxed(b"iinf", &[&[0, 0, 0, 0, 0, 2][..], &item(1, b"hvc1"), &item(2, b"Exif")].concat());
    let meta = |at: u32| {
        let extent = |id: u8, at: u32, length: u32| [&[0, id, 0, 0, 0, 1][..], &at.to_be_bytes(), &length.to_be_bytes()].concat();
        let places = [&[0, 0, 0, 0, 0x44, 0, 0, 2][..], &extent(1, at, 1), &extent(2, at, exif.len() as u32)].concat();
        boxed(b"meta", &[&[0; 4][..], &items, &boxed(b"iloc", &places)].concat())
    };
    let at = head.len() + meta(0).len() + 8;
    let source = folder.file("phone.heic");
    fs::write(&source, [head, meta(at as u32), boxed(b"mdat", &exif)].concat()).unwrap();
    let path = folder.file("phone.jpg");
    save(&photo(), &path, 0.9, Some(&source)).unwrap();
    let facts = exif_in(&path);
    assert_eq!((facts.date.as_slice(), facts.orientation), (tiff::DATE, Some(1)));
}

#[test]
fn damaged_metadata_never_stops_a_save() {
    let folder = Folder::new("damaged");
    let whole = fs::read(camera_jpeg(&folder, "camera.jpg")).unwrap();
    let source = folder.file("damaged.jpg");
    let path = folder.file("copy.jpg");
    for length in 0..360 {
        fs::write(&source, &whole[..length]).unwrap();
        save(&photo(), &path, 0.9, Some(&source)).unwrap();
    }
    // Every byte of the EXIF block in turn turned into nonsense.
    for at in 0..340 {
        let mut file = whole.clone();
        file[at] ^= 0xFF;
        fs::write(&source, file).unwrap();
        save(&photo(), &path, 0.9, Some(&source)).unwrap();
        assert_eq!(load(&path).width, 120);
    }
    save(&photo(), &path, 0.9, Some(&folder.file("missing.jpg"))).unwrap();
}

#[test]
fn a_failed_save_leaves_the_original_alone() {
    let folder = Folder::new("failure");
    let path = camera_jpeg(&folder, "camera.jpg");
    let original = fs::read(&path).unwrap();
    let untouched = |why: &str| {
        assert_eq!(fs::read(&path).unwrap(), original, "{why}");
        assert_eq!(folder.names(), ["camera.jpg"], "{why}");
    };

    let set_read_only = |on| {
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(on);
        fs::set_permissions(&path, permissions).unwrap();
    };
    set_read_only(true);
    assert!(save(&photo(), &path, 0.9, Some(&path)).is_err());
    untouched("read-only");
    set_read_only(false);

    const SHARE_READ: u32 = 1;
    let other_program = fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(&path).unwrap();
    assert!(save(&photo(), &path, 0.9, Some(&path)).is_err());
    untouched("in use");
    drop(other_program);

    assert!(save(&picture(0, 0, |_, _| [0; 4]), &path, 0.9, None).is_err());
    untouched("empty image");

    save(&photo(), &path, 0.9, None).unwrap();
    assert_ne!(fs::read(&path).unwrap(), original);
}

#[test]
fn impossible_targets_are_errors() {
    let folder = Folder::new("impossible");
    for name in ["a.xyz", "a.heic", "noextension", "missing/a.png", "a\0b.png", "a<b.png"] {
        assert!(save(&photo(), &folder.file(name), 0.9, None).is_err(), "{name:?}");
    }
    fs::create_dir(folder.file("folder.png")).unwrap();
    assert!(save(&photo(), &folder.file("folder.png"), 0.9, None).is_err());
    let too_wide = picture(16_400, 1, |_, _| [255; 4]);
    assert!(save(&too_wide, &folder.file("wide.webp"), 0.9, None).is_err());
    assert_eq!(folder.names(), ["folder.png"]);
}

#[test]
fn replacing_keeps_the_creation_date() {
    let folder = Folder::new("created");
    let path = folder.file("a.png");
    save(&photo(), &path, 0.9, None).unwrap();
    let before = fs::metadata(&path).unwrap().created().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(50));
    save(&see_through(), &path, 0.9, None).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().created().unwrap(), before);
    assert_eq!(load(&path).width, 64);
}

#[test]
fn unusual_names_work() {
    let folder = Folder::new("names");
    let long = format!("{}.jpg", "много дълго име ".repeat(12));
    for name in ["Снимка от морето.jpg", "日本 🌊.png", "a.b.c.tif", long.as_str()] {
        save(&see_through(), &folder.file(name), 0.9, None).unwrap();
        save(&photo(), &folder.file(name), 0.9, None).unwrap();
        assert_eq!(load(&folder.file(name)).width, 120, "{name}");
    }
    assert_eq!(folder.names().len(), 4);
}

#[test]
fn many_threads_can_save_at_once() {
    let folder = Folder::new("threads");
    std::thread::scope(|scope| {
        for n in 0..12 {
            let path = folder.file(&format!("{n}.{}", EVERY_FORMAT[n % 6]));
            scope.spawn(move || {
                if n % 2 == 0 {
                    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
                    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
                }
                save(&photo(), &path, 0.9, None).unwrap();
            });
        }
        // The same file from several threads: one of them wins, whole.
        for _ in 0..4 {
            scope.spawn(|| save(&photo(), &folder.file("same.png"), 0.9, None));
        }
    });
    assert_eq!(folder.names().len(), 13);
    assert!(folder.names().iter().all(|name| load(&folder.file(name)).width == 120));
}

#[test]
fn one_pixel_images_can_be_saved() {
    let folder = Folder::new("one");
    for extension in EVERY_FORMAT {
        let path = folder.file(&format!("a.{extension}"));
        save(&picture(1, 1, |_, _| [10, 200, 30, 255]), &path, 1.0, None).unwrap();
        assert!(difference(&load(&path), &picture(1, 1, |_, _| [10, 200, 30, 255])) < 6, "{extension}");
    }
}
