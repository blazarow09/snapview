//! Runs in a window station of its own, whose clipboard is not the user's.

mod support;

use pixels::Pixels;
use shell::{ClipboardImage, copy_image, copy_path, copy_text};
use support::{Window, scratch, use_private_window_station, write_test_picture};
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EnumClipboardFormats, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::w;

const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;

/// One test, because the window station and the clipboard belong to the whole process.
#[test]
fn clipboard() {
    use_private_window_station();
    let window = Window::new();
    let folder = scratch("clipboard");

    copy_text(window.0, "first\nsecond\r\nthird ąę").unwrap();
    assert_eq!(read_text(&window), "first\r\nsecond\r\nthird ąę");

    let file = folder.join("zdjęcie 1.bmp");
    write_test_picture(&file);
    copy_path(window.0, &std::fs::canonicalize(&file).unwrap()).unwrap();
    assert_eq!(read_text(&window), file.to_str().unwrap());

    opaque_picture_with_file(&window, &file);
    transparent_picture(&window);
    waits_for_a_busy_clipboard(&window);
    timing(&window);
    std::fs::remove_dir_all(folder).unwrap();
}

fn opaque_picture_with_file(window: &Window, file: &std::path::Path) {
    // 3 pixels wide so that 24-bit rows need padding; top row red, bottom row blue.
    let data = [[0, 0, 255, 255].repeat(3), [255, 0, 0, 255].repeat(3)].concat();
    let image = Pixels {
        width: 3,
        height: 2,
        data,
    };
    copy_image(window.0, &image, Some(file)).unwrap();

    let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    let formats = formats(window);
    assert_eq!(formats[..2], [png, CF_DIBV5]);
    assert!(formats.contains(&CF_HDROP));
    assert!(
        formats.contains(&CF_DIB),
        "Windows derives the plain bitmap"
    );

    let v5 = read(window, CF_DIBV5);
    assert_eq!(v5[..4], 124u32.to_le_bytes());
    assert_eq!(v5[124..128], [255, 0, 0, 255], "bottom row first");
    assert_eq!(v5[136..140], [0, 0, 255, 255]);

    let png = read(window, png);
    assert_eq!(png[..8], *b"\x89PNG\r\n\x1a\n");
    assert_eq!(
        png[16..26],
        [0, 0, 0, 3, 0, 0, 0, 2, 8, 2],
        "3x2, 8 bits, RGB"
    );
    assert_eq!(files(window), [file.to_str().unwrap()]);
}

fn transparent_picture(window: &Window) {
    // Half-transparent white (premultiplied) and a fully transparent pixel.
    let image = Pixels {
        width: 2,
        height: 1,
        data: vec![128, 128, 128, 128, 0, 0, 0, 0],
    };
    // Prepared elsewhere, as the app does for large pictures.
    let prepared = std::thread::spawn(move || ClipboardImage::new(&image, None).unwrap())
        .join()
        .unwrap();
    prepared.copy(window.0).unwrap();

    assert!(!formats(window).contains(&CF_HDROP));
    assert_eq!(
        read(window, CF_DIBV5)[124..132],
        [255, 255, 255, 128, 0, 0, 0, 0]
    );
    let dib = read(window, CF_DIB);
    assert_eq!(dib[40..46], [255; 6], "transparency turns into white paper");
    let png = read(window, unsafe { RegisterClipboardFormatW(w!("PNG")) });
    assert_eq!(png[24..26], [8, 6], "RGBA");
}

fn waits_for_a_busy_clipboard(window: &Window) {
    let hold = |milliseconds| {
        let (ready, wait) = std::sync::mpsc::channel();
        let holder = std::thread::spawn(move || unsafe {
            OpenClipboard(None).unwrap();
            ready.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(milliseconds));
            CloseClipboard().unwrap();
        });
        wait.recv().unwrap();
        holder
    };
    let holder = hold(150);
    copy_text(window.0, "after waiting").unwrap();
    holder.join().unwrap();
    assert_eq!(read_text(window), "after waiting");

    let holder = hold(1500);
    let error = copy_text(window.0, "never").unwrap_err();
    assert_eq!(error, "Another program is using the clipboard. Try again.");
    holder.join().unwrap();
}

fn timing(window: &Window) {
    let (width, height) = (6000, 4000);
    let data = (0..width * height)
        .flat_map(|index| {
            let (x, y) = (index % width, index / width);
            [(x / 24) as u8, (y / 16) as u8, ((x * y) >> 14) as u8, 255]
        })
        .collect();
    let image = Pixels {
        width,
        height,
        data,
    };
    let start = std::time::Instant::now();
    let prepared = ClipboardImage::new(&image, None).unwrap();
    let encoded = start.elapsed();
    prepared.copy(window.0).unwrap();
    println!(
        "24 megapixels: prepared in {encoded:?}, copied in {:?}",
        start.elapsed() - encoded
    );
}

fn with_clipboard<T>(window: &Window, action: impl FnOnce() -> T) -> T {
    unsafe {
        OpenClipboard(Some(window.0)).unwrap();
        let result = action();
        CloseClipboard().unwrap();
        result
    }
}

fn formats(window: &Window) -> Vec<u32> {
    with_clipboard(window, || {
        std::iter::successors(Some(0), |&last| Some(unsafe { EnumClipboardFormats(last) }))
            .skip(1)
            .take_while(|&format| format != 0)
            .collect()
    })
}

fn read(window: &Window, format: u32) -> Vec<u8> {
    with_clipboard(window, || unsafe {
        let memory = HGLOBAL(GetClipboardData(format).unwrap().0);
        let bytes = std::slice::from_raw_parts(GlobalLock(memory).cast::<u8>(), GlobalSize(memory));
        let copy = bytes.to_vec();
        let _ = GlobalUnlock(memory);
        copy
    })
}

fn read_text(window: &Window) -> String {
    let units: Vec<u16> = read(window, CF_UNICODETEXT)
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|&unit| unit != 0)
        .collect();
    String::from_utf16(&units).unwrap()
}

fn files(window: &Window) -> Vec<String> {
    with_clipboard(window, || unsafe {
        let drop = HDROP(GetClipboardData(CF_HDROP).unwrap().0);
        (0..DragQueryFileW(drop, u32::MAX, None))
            .map(|index| {
                let mut buffer = [0; 1024];
                let length = DragQueryFileW(drop, index, Some(&mut buffer));
                String::from_utf16_lossy(&buffer[..length as usize])
            })
            .collect()
    })
}
