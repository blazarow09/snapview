//! What must never happen to a file that is saved over.

mod common;

use common::{Folder, load, picture};
use edit::{frame_count, save};
use pixels::Pixels;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

fn photo() -> Pixels {
    picture(40, 30, |x, y| [(x * 5) as u8, (y * 7) as u8, 90, 255])
}

fn animated_gif(frames: usize) -> Vec<u8> {
    let frame = b"\x21\xF9\x04\0\x0A\0\0\0\x2C\0\0\0\0\x02\0\x02\0\0\x02\x02\x84\x51\0";
    [b"GIF89a\x02\0\x02\0\x80\0\0\0\0\0\xFF\xFF\xFF".to_vec(), frame.repeat(frames), b"\x3B".to_vec()].concat()
}

/// White pages of one pixel.
fn tiff(pages: usize) -> Vec<u8> {
    let mut file = b"II*\0\x08\0\0\0".to_vec();
    for page in 1..=pages {
        let at = file.len() as u32;
        let end = at + 2 + 9 * 12 + 4;
        let tags = [(256, 1), (257, 1), (258, 8), (259, 1), (262, 1), (273, end), (277, 1), (278, 1), (279, 1)];
        file.extend((tags.len() as u16).to_le_bytes());
        for (tag, value) in tags {
            file.extend([(tag as u16).to_le_bytes(), 4u16.to_le_bytes()].concat());
            file.extend([1u32.to_le_bytes(), value.to_le_bytes()].concat());
        }
        file.extend(if page == pages { 0 } else { end + 2 }.to_le_bytes());
        file.extend([255, 0]);
    }
    file
}

fn chunk(name: &[u8], body: &[u8]) -> Vec<u8> {
    let padding = vec![0; body.len() % 2];
    [name, &(body.len() as u32).to_le_bytes(), body, &padding].concat()
}

fn animated_webp(folder: &Folder, frames: usize) -> Vec<u8> {
    let path = folder.file("still.webp");
    save(&photo(), &path, 0.9, None).unwrap();
    let image = fs::read(&path).unwrap()[12..].to_vec();
    fs::remove_file(path).unwrap();
    let size = [39, 0, 0, 29, 0, 0];
    let frame = chunk(b"ANMF", &[&[0; 6][..], &size, &[100, 0, 0, 0], &image].concat());
    let head = [chunk(b"VP8X", &[&[0b10010, 0, 0, 0][..], &size].concat()), chunk(b"ANIM", &[0; 6])].concat();
    chunk(b"RIFF", &[b"WEBP".to_vec(), head, frame.repeat(frames)].concat())
}

fn animated_png(folder: &Folder, frames: u32) -> Vec<u8> {
    let path = folder.file("still.png");
    save(&photo(), &path, 0.9, None).unwrap();
    let mut file = fs::read(&path).unwrap();
    fs::remove_file(path).unwrap();
    file.splice(33..33, [&[0, 0, 0, 8][..], b"acTL", &frames.to_be_bytes(), &[0; 8]].concat());
    file
}

#[test]
fn frames_are_counted_in_every_format() {
    let folder = Folder::new("frames");
    let count = |name: &str, content: Vec<u8>| {
        let path = folder.file(name);
        fs::write(&path, content).unwrap();
        frame_count(&path)
    };
    for frames in [1, 3] {
        assert_eq!(count("a.gif", animated_gif(frames)), Ok(frames as u32));
        assert_eq!(count("a.tif", tiff(frames)), Ok(frames as u32));
        assert_eq!(count("a.webp", animated_webp(&folder, frames)), Ok(frames as u32));
        assert_eq!(count("a.png", animated_png(&folder, frames as u32)), Ok(frames as u32));
    }
    assert_eq!(count("misnamed.jpg", animated_gif(2)), Ok(2));
    for extension in ["jpg", "png", "bmp", "tif", "gif", "webp"] {
        let path = folder.file(&format!("still.{extension}"));
        save(&photo(), &path, 0.9, None).unwrap();
        assert_eq!(frame_count(&path), Ok(1), "{extension}");
    }
    assert!(count("empty.gif", Vec::new()).is_err());
    assert!(count("text.png", b"not a picture".to_vec()).is_err());
    assert!(frame_count(&folder.file("missing.gif")).is_err());
}

#[test]
fn saving_never_drops_frames() {
    let folder = Folder::new("dropped");
    let files = [
        ("a.gif", animated_gif(3)),
        ("b.tif", tiff(2)),
        ("c.webp", animated_webp(&folder, 3)),
        ("d.png", animated_png(&folder, 5)),
        ("e.jpg", animated_gif(2)),
    ];
    for (name, content) in &files {
        let path = folder.file(name);
        fs::write(&path, content).unwrap();
        let error = save(&photo(), &path, 0.9, Some(&path)).unwrap_err();
        assert!(error.contains("frames"), "{error}");
        assert!(fs::read(&path).unwrap() == *content, "{name} was changed");
        // Elsewhere, one frame of it may be saved.
        save(&photo(), &folder.file("copy.jpg"), 0.9, Some(&path)).unwrap();
        fs::remove_file(folder.file("copy.jpg")).unwrap();
    }
    assert_eq!(folder.names(), files.map(|f| f.0));
}

#[test]
fn a_damaged_file_can_be_saved_over() {
    let folder = Folder::new("broken");
    for name in ["a.gif", "a.webp", "a.png"] {
        fs::write(folder.file(name), b"broken").unwrap();
        save(&photo(), &folder.file(name), 0.9, None).unwrap();
        assert_eq!(load(&folder.file(name)).width, 40);
    }
}

/// Runs icacls and returns the permissions it lists.
fn permissions(path: &Path, change: &[&str]) -> String {
    const NO_WINDOW: u32 = 0x0800_0000;
    let run = |arguments: &[&str]| {
        let output = Command::new("icacls").arg(path).args(arguments).creation_flags(NO_WINDOW).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    if !change.is_empty() {
        run(change);
    }
    run(&[])
}

#[test]
fn permissions_are_respected_and_kept() {
    let folder = Folder::new("permissions");
    // S-1-1-0 is everyone, whatever the language of Windows.
    for (name, change, writable) in [
        ("private.png", &["/inheritance:r", "/grant:r", "*S-1-1-0:F"][..], true),
        ("shared.png", &["/inheritance:r", "/grant:r", "*S-1-1-0:R"], false),
        ("locked.png", &["/deny", "*S-1-1-0:(WD,AD)"], false),
    ] {
        let path = folder.file(name);
        save(&photo(), &path, 0.9, None).unwrap();
        let content = fs::read(&path).unwrap();
        let before = permissions(&path, change);
        let result = save(&picture(10, 10, |_, _| [255; 4]), &path, 0.9, None);
        assert_eq!(result.is_ok(), writable, "{name}: {result:?}");
        assert_eq!(fs::read(&path).unwrap() != content, writable, "{name}");
        assert_eq!(permissions(&path, &[]), before, "{name}");
    }
    assert_eq!(folder.names().len(), 3);
}

#[test]
fn oversized_images_are_errors() {
    let folder = Folder::new("oversized");
    // Just over 4 GiB, which Windows only sets aside, as nothing is written to it.
    let (width, height) = (32_768, 32_769);
    let huge = Pixels { width, height, data: vec![0; width as usize * height as usize * 4] };
    for extension in ["jpg", "png", "bmp", "tif", "gif", "webp"] {
        assert!(save(&huge, &folder.file(&format!("a.{extension}")), 0.9, None).is_err(), "{extension}");
    }
    let short = Pixels { width: 10, height: 10, data: vec![0; 399] };
    assert!(save(&short, &folder.file("a.png"), 0.9, None).is_err());
    assert!(folder.names().is_empty());
}
