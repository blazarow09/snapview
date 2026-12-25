//! Plays an animated image: a thread decodes a few frames ahead, the window shows them on time.

use crate::decode;
use crate::decode::animation::{Animation, Frame};
use crate::gpu::Device;
use crate::picture::Picture;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

const FRAMES_AHEAD: usize = 3;

pub struct Player {
    frames: Receiver<Frame>,
    /// When the frame after the current one is due.
    due: Instant,
    device: DeviceSlot,
}

type DeviceSlot = Arc<Mutex<Option<Arc<Device>>>>;

pub enum Next {
    Show(Arc<Picture>),
    Wait(Duration),
    Ended,
}

impl Player {
    pub fn start(path: PathBuf, device: Option<Arc<Device>>) -> Self {
        let (sender, frames) = sync_channel(FRAMES_AHEAD);
        let device: DeviceSlot = Arc::new(Mutex::new(device));
        let slot = device.clone();
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let Some(mut animation) = decode::read(&path)
                .ok()
                .and_then(|data| Animation::open(data).ok())
            else {
                return;
            };
            while let Ok(frame) = animation.next_frame() {
                let device = slot.lock().unwrap().clone();
                if let Some(textures) = device.and_then(|d| d.upload(&frame.picture).ok()) {
                    *frame.picture.textures.lock().unwrap() = Some(Arc::new(textures));
                }
                if sender.send(frame).is_err() {
                    return;
                }
            }
        });
        Self {
            frames,
            due: Instant::now(),
            device,
        }
    }

    /// Frames decoded from now on are copied to this device.
    pub fn set_device(&self, device: Option<Arc<Device>>) {
        *self.device.lock().unwrap() = device;
    }

    pub fn next(&mut self) -> Next {
        let now = Instant::now();
        if now < self.due {
            return Next::Wait(self.due - now);
        }
        match self.frames.try_recv() {
            Ok(frame) => {
                // Catch up after a stall instead of racing through the missed frames.
                let late = now - self.due;
                self.due = if late > frame.delay { now } else { self.due } + frame.delay;
                Next::Show(Arc::new(frame.picture))
            }
            Err(TryRecvError::Empty) => Next::Wait(Duration::from_millis(5)),
            Err(TryRecvError::Disconnected) => Next::Ended,
        }
    }
}
