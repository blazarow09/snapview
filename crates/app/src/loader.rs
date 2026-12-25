//! Worker threads that decode images and copy them to video memory.

use crate::decode::{self, LoadError};
use crate::events::{Event, Notifier};
use crate::gpu::Device;
use crate::picture::Picture;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

/// One of them only takes the image that is open, so preloading never delays it.
const WORKERS: usize = 3;

pub struct Loader {
    shared: Arc<Shared>,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    notifier: Notifier,
}

#[derive(Default)]
struct State {
    open: Option<PathBuf>,
    /// Neighbours to have ready, most useful first.
    preload: Vec<PathBuf>,
    busy: HashSet<PathBuf>,
    /// One of the neighbours being decoded takes a lot of memory.
    large: bool,
    /// Counts the calls of `want`.
    wishes: u64,
    uploads: Vec<Arc<Picture>>,
    device: Option<Arc<Device>>,
}

enum Job {
    Open(PathBuf),
    /// With the number of wishes until then.
    Preload(PathBuf, u64),
    Upload(Arc<Picture>, Arc<Device>),
}

impl Loader {
    /// Starts decoding `open` right away.
    pub fn new(notifier: Notifier, open: Option<PathBuf>) -> Self {
        let state = State {
            open,
            ..Default::default()
        };
        let shared = Arc::new(Shared {
            state: Mutex::new(state),
            changed: Condvar::new(),
            notifier,
        });
        let loader = Self { shared };
        loader.start_worker(0);
        loader
    }

    pub fn start_preloading(&self) {
        (1..WORKERS).for_each(|i| self.start_worker(i));
    }

    fn start_worker(&self, index: usize) {
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            shared.work(index == 0);
        });
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.shared.state.lock().unwrap()
    }

    /// Replaces what is still to be decoded.
    pub fn want(&self, open: Option<PathBuf>, preload: Vec<PathBuf>) {
        let mut state = self.state();
        state.open = open;
        state.preload = preload;
        state.wishes += 1;
        drop(state);
        self.shared.changed.notify_all();
    }

    pub fn upload(&self, picture: Arc<Picture>) {
        self.state().uploads.push(picture);
        self.shared.changed.notify_all();
    }

    /// From now on decoded images are copied to this device before they are reported.
    pub fn set_device(&self, device: Option<Arc<Device>>) {
        self.state().device = device;
    }
}

impl Shared {
    fn work(&self, only_open: bool) {
        loop {
            match self.next_job(only_open) {
                Job::Upload(picture, device) => {
                    let uploaded = attach_textures(&picture, &device);
                    self.notifier.send(if uploaded {
                        Event::Uploaded
                    } else {
                        Event::UploadFailed { device: device.id }
                    });
                }
                Job::Open(path) => {
                    let result = decode::load(&path);
                    self.report(path, Some(result));
                }
                Job::Preload(path, wish) => {
                    let result = decode::load_in_turn(&path, || self.large_turn(&path, wish));
                    self.report(path, result);
                }
            }
        }
    }

    /// None for a picture that is not wanted any more.
    fn report(&self, path: PathBuf, result: Option<Result<Picture, LoadError>>) {
        let result = result.map(|r| r.map(Arc::new));
        let device = self.state.lock().unwrap().device.clone();
        if let (Some(Ok(picture)), Some(device)) = (&result, device) {
            attach_textures(picture, &device);
        }
        self.state.lock().unwrap().busy.remove(&path);
        match result {
            Some(result) => self.notifier.send(Event::Loaded { path, result }),
            // It may have been asked for again just now.
            None => self.changed.notify_all(),
        }
    }

    /// Waits until no other large neighbour is being decoded, unless the user goes to this one.
    fn large_turn(&self, path: &Path, wish: u64) -> Option<LargeTurn<'_>> {
        let mut state = self.state.lock().unwrap();
        loop {
            if state.open.as_deref() == Some(path) {
                return Some(LargeTurn(None));
            }
            if state.wishes != wish && !state.preload.iter().any(|p| p == path) {
                return None;
            }
            if !state.large {
                state.large = true;
                return Some(LargeTurn(Some(self)));
            }
            state = self.changed.wait(state).unwrap();
        }
    }

    fn next_job(&self, only_open: bool) -> Job {
        let mut state = self.state.lock().unwrap();
        loop {
            if let Some(device) = state.device.clone()
                && let Some(picture) = state.uploads.pop()
            {
                return Job::Upload(picture, device);
            }
            let state_ref = &mut *state;
            if let Some(path) = state_ref.open.take_if(|p| !state_ref.busy.contains(p)) {
                state_ref.busy.insert(path.clone());
                return Job::Open(path);
            }
            if !only_open
                && let Some(i) = state_ref
                    .preload
                    .iter()
                    .position(|p| !state_ref.busy.contains(p))
            {
                let path = state_ref.preload.remove(i);
                state_ref.busy.insert(path.clone());
                return Job::Preload(path, state_ref.wishes);
            }
            state = self.changed.wait(state).unwrap();
        }
    }
}

/// Lets the next large neighbour go on when it is dropped.
struct LargeTurn<'a>(Option<&'a Shared>);

impl Drop for LargeTurn<'_> {
    fn drop(&mut self) {
        if let Some(shared) = self.0 {
            shared.state.lock().unwrap().large = false;
            shared.changed.notify_all();
        }
    }
}

fn attach_textures(picture: &Picture, device: &Device) -> bool {
    let textures = device.upload(picture).ok().map(Arc::new);
    let uploaded = textures.is_some();
    *picture.textures.lock().unwrap() = textures;
    uploaded
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn shared() -> Arc<Shared> {
        Arc::new(Shared {
            state: Mutex::default(),
            changed: Condvar::new(),
            notifier: Notifier::new().0,
        })
    }

    #[test]
    fn large_neighbours_are_decoded_one_by_one() {
        let shared = shared();
        let first = shared.large_turn(Path::new("a"), 0).unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::scope(|threads| {
            threads.spawn(|| {
                let turn = shared.large_turn(Path::new("b"), 0);
                sender.send(turn.is_some()).unwrap();
            });
            let wait = |ms| receiver.recv_timeout(Duration::from_millis(ms));
            assert!(wait(100).is_err(), "waits while the other one is busy");
            drop(first);
            assert_eq!(wait(5000), Ok(true));
        });
    }

    #[test]
    fn a_waiting_neighbour_goes_ahead_when_it_is_opened_and_gives_up_when_unwanted() {
        for (open, goes_on) in [(Some("b"), true), (Some("c"), false)] {
            let shared = shared();
            let loader = Loader {
                shared: shared.clone(),
            };
            let _first = shared.large_turn(Path::new("a"), 0).unwrap();
            std::thread::scope(|threads| {
                let waiting = threads.spawn(|| shared.large_turn(Path::new("b"), 0).is_some());
                std::thread::sleep(Duration::from_millis(30));
                loader.want(open.map(PathBuf::from), Vec::new());
                assert_eq!(waiting.join().unwrap(), goes_on);
            });
        }
    }
}
