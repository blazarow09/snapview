//! Asking for background work and taking in its results.

use super::{App, Content, Timer};
use crate::decode::LoadError;
use crate::events::Event;
use crate::folder::{self, Folder};
use crate::gfx::{Fonts, Sendable};
use crate::gpu::{Device, Screen};
use crate::info;
use crate::picture::Picture;
use crate::player::Next;
use crate::soft;
use crate::thumbs::Thumbnailer;
use crate::trace;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_THUMBS: usize = 300;
/// Does without a graphics card that fails this often in a row. `soft` cannot take over then:
/// what it paints stays hidden behind the last frame that came from a swap chain.
pub(super) const MAX_FAILURES: u32 = 5;
/// After this long a graphics card has worked, whatever happens to it then.
const STEADY: Duration = Duration::from_secs(10);

impl App {
    /// Waits until there is something to show: the image, or the start page's text.
    pub fn wait_for_content(&mut self, deadline: Instant) {
        while match self.content {
            Content::Loading => true,
            Content::Empty | Content::Failed(..) => self.fonts.is_none(),
            Content::Shown(_) => false,
        } && let Some(left) = deadline.checked_duration_since(Instant::now())
            && let Ok(event) = self.events.recv_timeout(left)
        {
            self.handle(event);
        }
        trace::mark("image ready");
    }

    pub fn handle_events(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            self.handle(event);
        }
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Loaded { path, result } => {
                if matches!(result, Err(LoadError::Directory)) {
                    return;
                }
                let bytes = result.as_ref().map_or(0, |p| p.bytes());
                let current = self.folder.current() == Some(&path);
                self.cache.insert(path, result, bytes);
                if current {
                    self.present_if_ready();
                }
                self.request_images();
            }
            Event::Uploaded => {
                if self.screen.is_none() {
                    self.move_to_gpu();
                } else if !self.is_current_shown() {
                    self.present_if_ready();
                }
                self.invalidate();
            }
            Event::UploadFailed { device } => {
                if self.device.as_ref().is_some_and(|d| d.id == device) {
                    self.device_lost();
                }
            }
            Event::Scanned {
                id,
                directory,
                entries,
            } => {
                if id == self.scans {
                    self.scanned(directory, entries);
                }
            }
            Event::SoftReady(Ok(Sendable((kit, fonts)))) => {
                self.awaits_kit = false;
                self.kit = self.screen.is_none().then_some(kit);
                self.fonts = Some(fonts);
                self.invalidate();
            }
            Event::SoftReady(Err(_)) => {
                self.awaits_kit = false;
                if self.fonts.is_none() {
                    self.fonts = Fonts::new().ok();
                }
                self.start_background_work();
            }
            Event::GpuReady(Ok(device)) => {
                trace::mark("graphics device ready");
                let device = Arc::new(device);
                self.loader.set_device(Some(device.clone()));
                if let Some(player) = &self.player {
                    player.set_device(Some(device.clone()));
                }
                self.device = Some(device);
                self.device_since = Instant::now();
                self.cache
                    .values()
                    .flatten()
                    .for_each(|picture| self.loader.upload(picture.clone()));
                self.move_to_gpu();
            }
            // The software path keeps working.
            Event::GpuReady(Err(_)) => {}
            Event::Thumbnail { path, pixels } => {
                self.thumbs.insert(path, pixels);
                self.invalidate();
            }
            Event::Done(then) => then(self),
            Event::Info { path, rows } => {
                if self.folder.current() == Some(&path) {
                    self.info_rows = Some((path, rows));
                    self.invalidate();
                }
            }
        }
    }

    // --- Graphics card ------------------------------------------------------------------------

    /// What can wait until the window is on screen.
    pub(super) fn start_background_work(&mut self) {
        if !std::mem::replace(&mut self.started, true) {
            trace::write();
            self.start_gpu();
            self.scan();
            self.loader.start_preloading();
        }
    }

    fn start_gpu(&mut self) {
        self.devices_created += 1;
        let (notifier, id) = (self.notifier.clone(), self.devices_created);
        let in_software = self.device_failures > MAX_FAILURES;
        std::thread::spawn(move || {
            notifier.send(Event::GpuReady(Device::create(id, in_software)));
        });
    }

    pub(super) fn has_textures(&self, picture: &Picture) -> bool {
        let textures = picture.textures.lock().unwrap();
        textures.as_ref().map(|t| t.device) == self.device.as_ref().map(|d| d.id)
    }

    /// Switches over once the image on screen is in video memory, so that nothing flickers.
    fn move_to_gpu(&mut self) {
        let Some(device) = &self.device else { return };
        if let Content::Shown(shown) = &self.content
            && !self.has_textures(&shown.picture)
        {
            return;
        }
        let (width, height) = self.size;
        match Screen::new(device.clone(), self.window, width, height) {
            Ok(screen) => {
                self.screen = Some(screen);
                self.kit = None;
                self.surface = Default::default();
                crate::gfx::target_changed();
                trace::mark("moved to graphics card");
                trace::write();
                self.invalidate();
            }
            // At first, `soft` does as well. Later it does not, see `MAX_FAILURES`.
            Err(_) if self.device_failures > 0 => self.device_lost(),
            Err(_) => {}
        }
    }

    /// After a driver update or reset. The last frame stays on screen until a new device is ready.
    pub(super) fn device_lost(&mut self) {
        if self.device_since.elapsed() > STEADY {
            self.device_failures = 0;
        }
        self.device_failures += 1;
        self.screen = None;
        self.device = None;
        self.loader.set_device(None);
        if let Some(player) = &self.player {
            player.set_device(None);
        }
        crate::gfx::target_changed();
        self.awaits_kit = true;
        let notifier = self.notifier.clone();
        std::thread::spawn(move || notifier.send(Event::SoftReady(soft::create_kit())));
        if self.device_failures <= 2 * MAX_FAILURES {
            self.start_gpu();
        }
    }

    // --- Images -------------------------------------------------------------------------------

    fn is_current_shown(&self) -> bool {
        matches!(&self.content, Content::Shown(s) if Some(s.path.as_path()) == self.folder.current())
    }

    /// Tells the loader what to decode, given what is already in memory.
    pub(super) fn request_images(&mut self) {
        let path_of = |i: usize| self.folder.entries[i].path.clone();
        let Some(current) = self.folder.current().map(PathBuf::from) else {
            return;
        };
        let mut ranking = vec![current.clone()];
        ranking.extend(
            self.folder
                .preload_order(self.moving_forward)
                .into_iter()
                .map(path_of),
        );
        let mut missing = self.cache.trim(&ranking);
        let open = missing
            .first()
            .is_some_and(|p| *p == current)
            .then(|| missing.remove(0));
        // Neighbours can wait until the open image is there.
        self.loader.want(open, missing);
    }

    pub(super) fn next_animation_frame(&mut self) {
        if matches!(self.mode, super::Mode::Text(_) | super::Mode::Edit(_)) {
            return;
        }
        let Some(player) = &mut self.player else {
            return;
        };
        let mut picture = None;
        let wait = loop {
            match player.next() {
                Next::Show(frame) => picture = Some(frame),
                Next::Wait(wait) => break wait,
                Next::Ended => {
                    self.player = None;
                    return self.stop_timer(Timer::Frame);
                }
            }
        };
        self.start_timer(Timer::Frame, wait);
        if let (Some(picture), Content::Shown(shown)) = (picture, &mut self.content) {
            shown.picture = picture;
            if self.screen.is_none() {
                self.move_to_gpu();
            }
            self.invalidate();
        }
    }

    // --- Folder -------------------------------------------------------------------------------

    pub fn scan(&mut self) {
        let Some(current) = self.folder.current().map(PathBuf::from) else {
            return;
        };
        self.last_scan = Some(Instant::now());
        self.scans += 1;
        let (notifier, id) = (self.notifier.clone(), self.scans);
        std::thread::spawn(move || {
            let (directory, entries) = folder::look_around(&current);
            notifier.send(Event::Scanned {
                id,
                directory,
                entries,
            });
        });
    }

    /// Files may have come and gone while the window was in the background.
    pub fn activated(&mut self) {
        self.active = true;
        self.invalidate();
        // Edits belong to the picture as it was opened.
        if self.editor().is_none()
            && self
                .last_scan
                .is_some_and(|at| at.elapsed() > Duration::from_secs(2))
        {
            self.scan();
        }
    }

    pub fn deactivated(&mut self) {
        self.active = false;
        self.close_popups();
        self.invalidate();
    }

    fn scanned(&mut self, directory: PathBuf, entries: io::Result<Vec<folder::Entry>>) {
        if self.editor().is_some() {
            return;
        }
        let Some(current) = self.folder.current().map(PathBuf::from) else {
            return;
        };
        let entries = match entries {
            Ok(entries) => entries,
            Err(error) if current == directory => {
                return self.settle(Content::Failed(
                    current,
                    LoadError::Unreadable(error.to_string()),
                ));
            }
            // The drive is away for a moment, or for good. The list is still the best guess.
            Err(_) => return,
        };
        if current == directory {
            if entries.is_empty() {
                self.show_nothing();
                return self.say("There are no pictures in this folder.");
            }
            self.folder = Folder { index: 0, entries };
            return self.show_current();
        }
        if current.parent() != Some(&directory) {
            return;
        }
        let before = std::mem::replace(&mut self.folder, Folder::around(entries, &current));
        let old: HashMap<PathBuf, _> = before
            .entries
            .into_iter()
            .map(|e| (e.path, e.modified))
            .collect();
        let unchanged: HashSet<&Path> = self
            .folder
            .entries
            .iter()
            .filter(|e| {
                old.get(&e.path)
                    .is_some_and(|before| before.is_none() || *before == e.modified)
            })
            .map(|e| e.path.as_path())
            .collect();
        // What could not be read may only have been locked for a moment.
        self.cache
            .retain(|path, result| result.is_ok() && unchanged.contains(path));
        self.thumbs.retain(|path| unchanged.contains(path));
        self.strip_target = self.folder.index as f32 * crate::ui::layout::THUMB_PITCH;
        self.strip_offset = self.strip_target;
        if self.cache.get(&current).is_none() && !matches!(self.content, Content::Loading) {
            self.show_current();
        } else {
            self.request_images();
        }
        self.invalidate();
    }

    // --- Panels -------------------------------------------------------------------------------

    pub(super) fn request_info(&mut self) {
        let Some(path) = self
            .folder
            .current()
            .filter(|_| self.show_info)
            .map(PathBuf::from)
        else {
            return;
        };
        if self.info_rows.as_ref().is_some_and(|(p, _)| *p == path) {
            return;
        }
        let notifier = self.notifier.clone();
        std::thread::spawn(move || {
            let rows = info::read(&path);
            notifier.send(Event::Info { path, rows });
        });
    }

    /// Asks for the visible thumbnails that are missing, nearest to the current image first.
    pub(super) fn request_thumbs(&mut self) {
        let Some(strip) = self.layout().filmstrip else {
            return;
        };
        let mut wanted: Vec<usize> = self
            .strip_range(strip)
            .filter(|&i| !self.thumbs.is_known(&self.folder.entries[i].path))
            .collect();
        if wanted.is_empty() {
            return;
        }
        wanted.sort_by_key(|i| i.abs_diff(self.folder.index));
        let paths: Vec<PathBuf> = wanted
            .into_iter()
            .map(|i| self.folder.entries[i].path.clone())
            .collect();
        let notifier = &self.notifier;
        self.thumbnailer
            .get_or_insert_with(|| Thumbnailer::new(notifier))
            .request(paths);
        if self.thumbs.len() > MAX_THUMBS {
            let visible = self.strip_range(strip);
            let entries = &self.folder.entries[visible];
            self.thumbs
                .retain(|path| entries.iter().any(|e| e.path == path));
        }
    }
}
