//! Results of background work on their way to the window.

use crate::app::App;
use crate::decode::LoadError;
use crate::folder::Entry;
use crate::gfx::{Fonts, Sendable};
use crate::gpu::Device;
use crate::info::Row;
use crate::picture::Picture;
use crate::soft::Kit;
use pixels::Pixels;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Posted to the window when events are waiting.
pub const WM_EVENTS: u32 = WM_APP + 1;

pub enum Event {
    Loaded {
        path: PathBuf,
        result: Result<Arc<Picture>, LoadError>,
    },
    /// The picture's textures are in place.
    Uploaded,
    /// Not even a small version could be copied to this device.
    UploadFailed {
        device: u64,
    },
    Scanned {
        /// Tells apart the scans, of which only the last one counts.
        id: u64,
        directory: PathBuf,
        entries: std::io::Result<Vec<Entry>>,
    },
    SoftReady(windows::core::Result<Sendable<(Kit, Fonts)>>),
    GpuReady(windows::core::Result<Device>),
    Thumbnail {
        path: PathBuf,
        pixels: Option<Pixels>,
    },
    Info {
        path: PathBuf,
        rows: Vec<Row>,
    },
    /// Other work is finished and knows itself what to do with its result.
    Done(Box<dyn FnOnce(&mut App) + Send>),
}

#[derive(Clone)]
pub struct Notifier {
    sender: Sender<Event>,
    window: Arc<AtomicIsize>,
}

impl Notifier {
    pub fn new() -> (Self, Receiver<Event>) {
        let (sender, receiver) = channel();
        (
            Self {
                sender,
                window: Arc::default(),
            },
            receiver,
        )
    }

    /// Events sent before this are only in the channel.
    pub fn attach(&self, window: HWND) {
        self.window.store(window.0 as isize, Ordering::Release);
    }

    pub fn send(&self, event: Event) {
        let window = self.window.load(Ordering::Acquire);
        if self.sender.send(event).is_ok() && window != 0 {
            let window = HWND(window as *mut _);
            // Fails only while the window is going away.
            let _ = unsafe { PostMessageW(Some(window), WM_EVENTS, WPARAM(0), LPARAM(0)) };
        }
    }
}
