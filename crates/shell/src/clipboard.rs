//! Copying pictures, files and text to the clipboard.

use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

use pixels::Pixels;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{BI_BITFIELDS, BITMAPV5HEADER, LCS_GM_IMAGES};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT, CLIPBOARD_FORMAT, DROPEFFECT_COPY,
};
use windows::Win32::UI::ColorSystem::LCS_sRGB;
use windows::Win32::UI::Shell::{CFSTR_PREFERREDDROPEFFECT, DROPFILES};
use windows::core::{HSTRING, w};

use crate::com::{Apartment, Explain, shell_item, shell_path};
use crate::raster::{FlatBitmap, check, encode_png, is_opaque, straight};

const FAILURE: &str = "The clipboard could not be changed";

/// A picture ready to be copied. Making one encodes a PNG, which takes a while for a large picture,
/// so it can be done on a worker thread and [`copy`](Self::copy) called on the UI thread.
pub struct ClipboardImage(Vec<Entry>);

impl ClipboardImage {
    /// `file` is the picture's file, given only when the file shows the same picture (no unsaved
    /// edits). It lets File Explorer and mail programs paste the original.
    pub fn new(image: &Pixels, file: Option<&Path>) -> Result<Self, String> {
        const FAILURE: &str = "The picture could not be copied";
        check(image)?;
        let _apartment = Apartment::enter()?;
        // Applications take the first format they understand, so the best one leads. Browsers read
        // "PNG"; Office reads it too and falls back to the bitmap.
        let png = encode_png(image).explain(FAILURE)?;
        let mut entries = vec![
            Entry::new(unsafe { RegisterClipboardFormatW(w!("PNG")) }, &[&png])?,
            Entry::new(
                id(CF_DIBV5),
                &[bytes_of(&v5_header(image)), &v5_bits(image)],
            )?,
        ];
        if !is_opaque(image) {
            // Windows would derive this from CF_DIBV5 by dropping the alpha channel, which turns
            // transparent areas black.
            let flat = FlatBitmap::new(image);
            entries.push(Entry::new(
                id(CF_DIB),
                &[bytes_of(&flat.header), &flat.bits],
            )?);
        }
        if let Some(file) = file {
            shell_item(file)?;
            let effect = unsafe { RegisterClipboardFormatW(CFSTR_PREFERREDDROPEFFECT) };
            entries.push(file_list(file)?);
            entries.push(Entry::new(effect, &[&DROPEFFECT_COPY.0.to_le_bytes()])?);
        }
        Ok(Self(entries))
    }

    pub fn copy(self, owner: HWND) -> Result<(), String> {
        put(owner, self.0)
    }
}

/// Copies the picture, and also the file if one is given. See [`ClipboardImage::new`].
pub fn copy_image(owner: HWND, image: &Pixels, file: Option<&Path>) -> Result<(), String> {
    ClipboardImage::new(image, file)?.copy(owner)
}

/// Copies the full path as text, without quotes.
pub fn copy_path(owner: HWND, path: &Path) -> Result<(), String> {
    put(owner, vec![text(&shell_path(path)?)?])
}

pub fn copy_text(owner: HWND, content: &str) -> Result<(), String> {
    // Windows applications expect CRLF; a lone LF shows as one long line in some of them.
    let content = content.replace("\r\n", "\n").replace('\n', "\r\n");
    put(owner, vec![text(&HSTRING::from(content))?])
}

fn put(owner: HWND, entries: Vec<Entry>) -> Result<(), String> {
    let _clipboard = OpenedClipboard::open(owner)?;
    unsafe { EmptyClipboard() }.explain(FAILURE)?;
    entries.into_iter().try_for_each(Entry::set)
}

struct OpenedClipboard;

impl OpenedClipboard {
    /// Another program (a clipboard manager, remote desktop) often holds the clipboard for a few
    /// milliseconds after a change, so this keeps trying for about half a second.
    fn open(owner: HWND) -> Result<Self, String> {
        for attempt in 0..10 {
            if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
                return Ok(Self);
            }
            sleep(Duration::from_millis(10 * (attempt + 1)));
        }
        Err("Another program is using the clipboard. Try again.".into())
    }
}

impl Drop for OpenedClipboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

/// One clipboard format with its data in the global memory that the clipboard takes over.
struct Entry {
    format: u32,
    memory: HGLOBAL,
}

// Global memory belongs to the process, not to a thread.
unsafe impl Send for Entry {}

impl Entry {
    fn new(format: u32, parts: &[&[u8]]) -> Result<Self, String> {
        let size = parts.iter().map(|part| part.len()).sum();
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, size)
                .explain("There is not enough memory to copy this")?;
            let entry = Self { format, memory };
            let mut target: *mut u8 = GlobalLock(memory).cast();
            if target.is_null() {
                return Err(format!("{FAILURE}."));
            }
            for part in parts {
                target.copy_from_nonoverlapping(part.as_ptr(), part.len());
                target = target.add(part.len());
            }
            // Reports an error even on success, when the lock count reaches zero.
            let _ = GlobalUnlock(memory);
            Ok(entry)
        }
    }

    fn set(self) -> Result<(), String> {
        unsafe { SetClipboardData(self.format, Some(HANDLE(self.memory.0))) }.explain(FAILURE)?;
        std::mem::forget(self);
        Ok(())
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        let _ = unsafe { GlobalFree(Some(self.memory)) };
    }
}

fn id(format: CLIPBOARD_FORMAT) -> u32 {
    format.0.into()
}

fn text(content: &HSTRING) -> Result<Entry, String> {
    Entry::new(id(CF_UNICODETEXT), &[wide_bytes(content), &[0, 0]])
}

fn file_list(file: &Path) -> Result<Entry, String> {
    let header = DROPFILES {
        pFiles: size_of::<DROPFILES>() as u32,
        fWide: true.into(),
        ..Default::default()
    };
    // The list ends with an empty string, hence two terminators.
    Entry::new(
        id(CF_HDROP),
        &[bytes_of(&header), wide_bytes(&shell_path(file)?), &[0; 4]],
    )
}

fn v5_header(image: &Pixels) -> BITMAPV5HEADER {
    BITMAPV5HEADER {
        bV5Size: size_of::<BITMAPV5HEADER>() as u32,
        bV5Width: image.width as i32,
        bV5Height: image.height as i32,
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: image.data.len() as u32,
        bV5RedMask: 0x00ff_0000,
        bV5GreenMask: 0x0000_ff00,
        bV5BlueMask: 0x0000_00ff,
        bV5AlphaMask: 0xff00_0000,
        bV5CSType: LCS_sRGB.0 as u32,
        bV5Intent: LCS_GM_IMAGES as u32,
        ..Default::default()
    }
}

fn v5_bits(image: &Pixels) -> Vec<u8> {
    let mut bits = Vec::with_capacity(image.data.len());
    for row in image.data.chunks_exact(image.width as usize * 4).rev() {
        bits.extend(row.as_chunks().0.iter().copied().flat_map(straight));
    }
    bits
}

fn wide_bytes(content: &[u16]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(content.as_ptr().cast(), size_of_val(content)) }
}

/// The memory of a plain Windows structure without padding.
fn bytes_of<T: Copy>(value: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts((&raw const *value).cast(), size_of::<T>()) }
}
