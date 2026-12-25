//! Filmstrip thumbnails from the Explorer thumbnail cache.

use crate::events::{Event, Notifier};
use pixels::Pixels;
use std::collections::HashSet;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY,
};
use windows::core::{PCWSTR, Result};

const WORKERS: usize = 2;
/// Large enough for the strip at 250 % scaling.
const SIZE_PIXELS: i32 = 160;

pub struct Thumbnailer {
    queue: Arc<(Mutex<Queue>, Condvar)>,
}

#[derive(Default)]
struct Queue {
    /// The most urgent one is last.
    waiting: Vec<PathBuf>,
    busy: HashSet<PathBuf>,
}

impl Thumbnailer {
    pub fn new(notifier: &Notifier) -> Self {
        let queue: Arc<(Mutex<Queue>, Condvar)> = Arc::default();
        for _ in 0..WORKERS {
            let (queue, notifier) = (queue.clone(), notifier.clone());
            std::thread::spawn(move || {
                let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                loop {
                    let mut state = queue.0.lock().unwrap();
                    let path = loop {
                        match state.waiting.pop() {
                            Some(path) => break path,
                            None => state = queue.1.wait(state).unwrap(),
                        }
                    };
                    state.busy.insert(path.clone());
                    drop(state);
                    let pixels = unsafe { shell_thumbnail(&path) }.ok();
                    queue.0.lock().unwrap().busy.remove(&path);
                    notifier.send(Event::Thumbnail { path, pixels });
                }
            });
        }
        Self { queue }
    }

    /// Replaces what is still waiting, most urgent first.
    pub fn request(&self, paths: Vec<PathBuf>) {
        let mut state = self.queue.0.lock().unwrap();
        state.waiting = paths
            .into_iter()
            .rev()
            .filter(|p| !state.busy.contains(p))
            .collect();
        drop(state);
        self.queue.1.notify_all();
    }
}

unsafe fn shell_thumbnail(path: &Path) -> Result<Pixels> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None)?;
        let size = SIZE {
            cx: SIZE_PIXELS,
            cy: SIZE_PIXELS,
        };
        let bitmap = item.GetImage(size, SIIGBF_BIGGERSIZEOK | SIIGBF_THUMBNAILONLY)?;
        let pixels = read_bitmap(bitmap);
        let _ = DeleteObject(bitmap.into());
        pixels
    }
}

unsafe fn read_bitmap(bitmap: HBITMAP) -> Result<Pixels> {
    unsafe {
        let mut shape = BITMAP::default();
        GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&raw mut shape).cast()),
        );
        let (width, height) = (shape.bmWidth, shape.bmHeight);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut data = vec![0u8; width as usize * height as usize * 4];
        let dc = CreateCompatibleDC(None);
        let rows = GetDIBits(
            dc,
            bitmap,
            0,
            height as u32,
            Some(data.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        if rows == 0 {
            return Err(windows::core::Error::from_thread());
        }
        // Handlers for opaque formats leave the alpha channel empty.
        if shape.bmBitsPixel < 32 || data.as_chunks::<4>().0.iter().all(|px| px[3] == 0) {
            data.as_chunks_mut::<4>()
                .0
                .iter_mut()
                .for_each(|px| px[3] = 255);
        }
        Ok(Pixels {
            width: width as u32,
            height: height as u32,
            data,
        })
    }
}
