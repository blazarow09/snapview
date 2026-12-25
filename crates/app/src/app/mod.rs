//! The viewer's state and what commands do to it. Anything that makes Windows call back into the
//! window procedure is returned as an `Effect` and carried out after the state is released.

mod accessible;
mod background;
mod edit_mode;
mod edit_paint;
mod files;
mod info_panel;
mod input;
mod jobs;
mod paint;
mod questions;
#[cfg(test)]
mod tests;
mod text_mode;

pub use accessible::{Key, Node};
pub use input::{Cursor, FramePart};
pub use jobs::Then;

use crate::cache::Cache;
use crate::command::{Command, Scope};
use crate::decode::LoadError;
use crate::editing::crop::Handle;
use crate::events::{Event, Notifier};
use crate::folder::Folder;
use crate::gfx::{Fonts, Rect};
use crate::gpu::{Device, Screen};
use crate::info::Row;
use crate::loader::Loader;
use crate::orient::Orient;
use crate::original::Original;
use crate::picture::Picture;
use crate::player::Player;
use crate::soft::{Kit, Surface};
use crate::theme::Theme;
use crate::thumbs::Thumbnailer;
use crate::ui::control::{Action, Dial, Look};
use crate::ui::edit_layout::editing;
use crate::ui::layout::{Card, Layout, Shape, THUMB_PITCH};
use crate::ui::menu::{Anchor, Item, Menu};
use crate::ui::motion::Motion;
use crate::ui::tokens;
use crate::ui::{layout, menu};
use crate::view::{Stage, View, ZoomAnimation};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use text_mode::TextMode;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer, SetWindowTextW};
use windows::core::HSTRING;

/// Main memory for decoded images; video memory use is about the same.
const CACHE_BYTES: usize = 512 << 20;
const ZOOM_STEP: f64 = 1.25;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Timer {
    Tooltip = 1,
    /// The previous image has stayed up long enough for one that is slow to decode.
    Loading,
    Slide,
    Frame,
    /// Hides the pointer and bars in fullscreen.
    Idle,
    Toast,
    /// Turns the sign that shows that work is going on.
    Busy,
}

pub enum Effect {
    /// Something that can call back into the window, and what to do with its result.
    Ask(Box<dyn FnOnce(HWND) -> Then>),
    SetFullscreen(bool),
    Minimize,
    ToggleMaximize,
    Close,
}

enum Content {
    /// No file is open.
    Empty,
    Loading,
    Shown(Shown),
    /// Which file it is about, and what is wrong with it.
    Failed(PathBuf, LoadError),
}

struct Shown {
    path: PathBuf,
    picture: Arc<Picture>,
    /// Orientation from the file plus the user's turns.
    orient: Orient,
}

enum Mode {
    View,
    Text(text_mode::TextMode),
    Edit(Box<edit_mode::Editor>),
}

/// What the pointer is on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Nothing,
    Stage,
    Control(Action),
    Thumb(usize),
    MenuItem(usize),
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    Pan {
        x: i32,
        y: i32,
    },
    Dial(Dial),
    /// Selects text, from a word on.
    Select {
        word: usize,
        from: (f32, f32),
    },
    /// Moves an edge of the crop, which was at `start` when the pointer was at `from`.
    Crop {
        handle: Handle,
        start: Rect,
        from: (f32, f32),
    },
    Stroke,
    Erase,
}

pub struct App {
    window: HWND,
    dpi: u32,
    size: (i32, i32),
    maximized: bool,
    /// Whether this is the window the user works in.
    active: bool,
    theme: Theme,
    /// The first complete frame is out and background work has begun.
    started: bool,

    notifier: Notifier,
    events: Receiver<Event>,
    loader: Loader,
    thumbnailer: Option<Thumbnailer>,
    thumbs: paint::Thumbs,

    folder: Folder,
    last_scan: Option<Instant>,
    scans: u64,
    moving_forward: bool,
    cache: Cache<Result<Arc<Picture>, LoadError>>,
    turns: HashMap<PathBuf, i32>,
    content: Content,
    player: Option<Player>,
    info_rows: Option<(PathBuf, Vec<Row>)>,
    info_scroll: f32,
    /// Of the file on screen, also while an animation plays.
    file_size: u64,

    view: View,
    zoom_animation: Option<ZoomAnimation>,
    strip_offset: f32,
    strip_target: f32,
    last_frame: Instant,

    show_filmstrip: bool,
    show_info: bool,
    fullscreen: bool,
    slideshow: bool,
    /// Recent pointer movement, which brings up the bars in fullscreen.
    awake: bool,
    mode: Mode,
    /// Tells apart scans and edits, so that late results of earlier ones can be dropped.
    last_id: u64,
    /// The apps of the open "Open with" menu.
    apps: Vec<shell::App>,
    question: Option<questions::Question>,
    /// A turn that was saved to another file, which is not brought up again.
    copied_turn: Option<(PathBuf, i32)>,
    /// About the last file that was turned or edited.
    original: Option<Original>,
    /// Goes on with the result of what the user is waiting for.
    after_wait: Option<Then>,
    toast: Option<jobs::Toast>,
    /// What the user is waiting for.
    busy: Option<&'static str>,
    busy_since: Instant,
    /// The window was closed while a file was being written.
    close_when_idle: bool,
    /// A system dialog is open.
    asking: bool,

    menu: Option<Menu>,
    menu_shown: Motion,
    /// The last menu on its way out.
    old_menu: Option<(Menu, Motion)>,
    pointer: Option<(f32, f32)>,
    hover: Hit,
    pressed: Hit,
    tooltip: Option<Action>,
    drag: Drag,
    /// The control reached with Tab.
    focus: Option<Action>,
    last_pressed: Option<Action>,
    press: Motion,
    /// The last input came from the keyboard, which nothing on screen may lag behind.
    by_keyboard: bool,

    surface: Surface,
    kit: Option<Kit>,
    fonts: Option<Fonts>,
    device: Option<Arc<Device>>,
    devices_created: u64,
    device_since: Instant,
    /// How often in a row a device was lost soon after it was there.
    device_failures: u32,
    screen: Option<Screen>,
    /// A new `kit` is on its way, after the graphics card failed.
    awaits_kit: bool,

    effects: Vec<Effect>,
}

impl App {
    pub fn new(
        window: HWND,
        theme: Theme,
        file: Option<PathBuf>,
        loader: Loader,
        notifier: Notifier,
        events: Receiver<Event>,
    ) -> Self {
        let content = if file.is_some() {
            Content::Loading
        } else {
            Content::Empty
        };
        let app = Self {
            window,
            dpi: 96,
            size: (1, 1),
            maximized: false,
            active: true,
            theme,
            started: false,
            notifier,
            events,
            loader,
            thumbnailer: None,
            thumbs: paint::Thumbs::default(),
            folder: file.map(Folder::single).unwrap_or_default(),
            last_scan: None,
            scans: 0,
            moving_forward: true,
            cache: Cache::new(CACHE_BYTES),
            turns: HashMap::new(),
            content,
            player: None,
            info_rows: None,
            info_scroll: 0.0,
            file_size: 0,
            view: View {
                zoom: 1.0,
                center: (0.0, 0.0),
                fit: true,
            },
            zoom_animation: None,
            strip_offset: 0.0,
            strip_target: 0.0,
            last_frame: Instant::now(),
            show_filmstrip: false,
            show_info: false,
            fullscreen: false,
            slideshow: false,
            awake: false,
            mode: Mode::View,
            last_id: 0,
            apps: Vec::new(),
            question: None,
            copied_turn: None,
            original: None,
            after_wait: None,
            toast: None,
            busy: None,
            busy_since: Instant::now(),
            close_when_idle: false,
            asking: false,
            menu: None,
            menu_shown: Motion::at(1.0),
            old_menu: None,
            pointer: None,
            hover: Hit::Nothing,
            pressed: Hit::Nothing,
            tooltip: None,
            drag: Drag::None,
            focus: None,
            last_pressed: None,
            press: Motion::at(0.0),
            by_keyboard: false,
            surface: Surface::default(),
            kit: None,
            fonts: None,
            device: None,
            devices_created: 0,
            device_since: Instant::now(),
            device_failures: 0,
            screen: None,
            awaits_kit: false,
            effects: Vec::new(),
        };
        app.update_title();
        app
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub fn invalidate(&self) {
        let _ = unsafe { InvalidateRect(Some(self.window), None, false) };
    }

    fn start_timer(&self, timer: Timer, after: Duration) {
        unsafe {
            SetTimer(
                Some(self.window),
                timer as usize,
                after.as_millis() as u32,
                None,
            )
        };
    }

    fn stop_timer(&self, timer: Timer) {
        // Fails when the timer is not running, which is fine.
        let _ = unsafe { KillTimer(Some(self.window), timer as usize) };
    }

    // --- Geometry -----------------------------------------------------------------------------

    fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }

    fn size_dips(&self) -> (f32, f32) {
        (
            self.size.0 as f32 / self.scale(),
            self.size.1 as f32 / self.scale(),
        )
    }

    fn layout(&self) -> Layout {
        let (width, height) = self.size_dips();
        let mut layout = match self.editor() {
            Some(editor) => editing(width, height, editor.tab, editor.scroll),
            None => Layout::new(Shape {
                width,
                height,
                filmstrip: self.show_filmstrip,
                info: self.show_info,
                fullscreen: self.fullscreen,
                overlay: self.awake || self.menu.is_some(),
                has_file: !matches!(self.content, Content::Empty),
                offer_other_app: matches!(
                    self.content,
                    Content::Failed(
                        _,
                        LoadError::Unsupported
                            | LoadError::Damaged
                            | LoadError::Unreadable(_)
                            | LoadError::TooLarge
                    )
                ),
            }),
        };
        if let Some(fonts) = &self.fonts {
            if let Some(card) = self.card() {
                layout.place_card(&card, fonts);
            }
            layout.dialog = self
                .question
                .as_ref()
                .map(|q| q.dialog.place((width, height), fonts));
        }
        layout
    }

    /// What floats over the picture, most important first.
    fn card(&self) -> Option<Card> {
        // Short work would only flash by.
        if let Some(what) = self
            .busy
            .filter(|_| self.busy_since.elapsed() > tokens::BUSY_DELAY)
        {
            return Some(Card {
                text: what.into(),
                busy: true,
                buttons: Vec::new(),
            });
        }
        if matches!(self.mode, Mode::View)
            && self.has_unsaved_turn()
            && !self.slideshow
            && self.can_offer_save()
        {
            let save = if self.can_overwrite() {
                Command::SaveTurn
            } else {
                Command::SaveAs
            };
            return Some(Card {
                text: "Rotated, not saved".into(),
                busy: false,
                buttons: vec![(save, Look::Primary), (Command::ResetTurn, Look::Button)],
            });
        }
        self.text_card()
    }

    fn can_offer_save(&self) -> bool {
        self.current()
            .is_some_and(|s| !s.picture.animated && s.picture.is_full())
    }

    fn card_text(&self) -> String {
        self.card().map(|c| c.text).unwrap_or_default()
    }

    /// The area for the image in whole window pixels: x, y, width, height.
    fn stage_pixels(&self) -> (i32, i32, i32, i32) {
        let stage = self.layout().stage;
        let px = |v: f32| (v * self.scale()).round() as i32;
        let (x, y) = (px(stage.x), px(stage.y));
        (x, y, px(stage.right()) - x, px(stage.bottom()) - y)
    }

    fn stage(&self) -> Option<Stage> {
        let Content::Shown(shown) = &self.content else {
            return None;
        };
        let (width, height) = shown.orient.size(shown.picture.width, shown.picture.height);
        let (_, _, w, h) = self.stage_pixels();
        Some(Stage {
            image: (width as f64, height as f64),
            viewport: (w.max(1) as f64, h.max(1) as f64),
        })
    }

    pub fn resized(&mut self, width: i32, height: i32, maximized: bool) {
        self.size = (width.max(1), height.max(1));
        self.maximized = maximized;
        self.menu = None;
        self.old_menu = None;
        self.settle_view();
    }

    pub fn set_dpi(&mut self, dpi: u32) {
        self.dpi = crate::debug::dpi().unwrap_or(dpi);
        self.settle_view();
    }

    /// Adjusts the view after the image or the space for it changed.
    fn settle_view(&mut self) {
        self.zoom_animation = None;
        if let Some(stage) = self.stage() {
            self.view = if self.view.fit {
                stage.fit()
            } else {
                stage.clamp(self.view)
            };
        }
        self.invalidate();
    }

    // --- Files --------------------------------------------------------------------------------

    pub fn is_loading(&self) -> bool {
        matches!(self.content, Content::Loading)
    }

    /// Opens a file, or the first image of a directory.
    pub fn open(&mut self, path: PathBuf) {
        if self.is_held_up() {
            return;
        }
        if self.editor().is_some() {
            return self.after_editing(Box::new(move |app| app.open(path)));
        }
        let path = std::path::absolute(&path).unwrap_or(path);
        self.folder = Folder::single(path);
        self.cache.trim(&[]);
        self.thumbs.clear();
        self.content = Content::Loading;
        self.show_current();
        self.scan();
    }

    /// Whether something about the current picture has to be finished or decided first.
    fn is_held_up(&self) -> bool {
        self.asking || self.busy.is_some() || self.question.is_some()
    }

    fn go_to(&mut self, index: usize) {
        if self.is_held_up() || index == self.folder.index || index >= self.folder.entries.len() {
            return;
        }
        self.moving_forward = index > self.folder.index;
        self.folder.index = index;
        self.show_current();
        if self.slideshow {
            self.start_slide_timer();
        }
    }

    fn show_current(&mut self) {
        const PATIENCE: Duration = Duration::from_millis(300);
        self.mode = Mode::View;
        self.player = None;
        self.stop_timer(Timer::Frame);
        self.info_scroll = 0.0;
        self.cache.forget_refusals();
        // Whatever kept a file from being read may be over.
        self.cache.retain(|_, result| result.is_ok());
        self.strip_target = self.folder.index as f32 * THUMB_PITCH;
        self.strip_offset = self.strip_target;
        self.update_title();
        if !self.present_if_ready() {
            self.start_timer(Timer::Loading, PATIENCE);
        }
        self.request_images();
        self.request_info();
        self.invalidate();
    }

    /// Shows the current file if it is decoded and, when painting on the graphics card, uploaded.
    fn present_if_ready(&mut self) -> bool {
        let Some(path) = self.folder.current() else {
            return false;
        };
        let content = match self.cache.get(path) {
            None => return false,
            Some(Err(error)) => Content::Failed(path.to_path_buf(), error.clone()),
            Some(Ok(picture)) => {
                self.file_size = picture.file_size;
                if self.screen.is_some() && !self.has_textures(picture) {
                    self.loader.upload(picture.clone());
                    return false;
                }
                Content::Shown(Shown {
                    path: path.to_path_buf(),
                    picture: picture.clone(),
                    orient: picture
                        .orient
                        .turned(self.turns.get(path).copied().unwrap_or(0)),
                })
            }
        };
        self.settle(content);
        self.start_player();
        if self.is_turned() {
            self.examine_original();
        }
        true
    }

    /// Puts up what there is to see of the current file, which ends the wait for it.
    fn settle(&mut self, content: Content) {
        self.stop_timer(Timer::Loading);
        self.content = content;
        crate::priority::image_is_ready();
        self.leave_text();
        self.view.fit = true;
        self.drag = Drag::None;
        self.settle_view();
    }

    /// The start page, when there is no file left to show.
    fn show_nothing(&mut self) {
        self.folder = Folder::default();
        self.leave_mode();
        self.player = None;
        self.set_slideshow(false);
        self.update_title();
        self.settle(Content::Empty);
    }

    /// Whether what is on screen belongs to the current file.
    fn is_settled(&self) -> bool {
        let path = match &self.content {
            Content::Shown(shown) => &shown.path,
            Content::Failed(path, _) => path,
            Content::Empty | Content::Loading => return self.folder.current().is_none(),
        };
        self.folder.current() == Some(path)
    }

    fn start_player(&mut self) {
        if let Content::Shown(shown) = &self.content
            && shown.picture.animated
        {
            self.player = Some(Player::start(shown.path.clone(), self.device.clone()));
            self.next_animation_frame();
        }
    }

    fn update_title(&self) {
        let name = self.folder.current().and_then(|p| p.file_name());
        let title = match name {
            Some(name) => format!("{} - SnapView", name.to_string_lossy()),
            None => "SnapView".into(),
        };
        let _ = unsafe { SetWindowTextW(self.window, &HSTRING::from(title)) };
    }

    // --- Commands -----------------------------------------------------------------------------

    pub fn is_enabled(&self, command: Command) -> bool {
        self.allows(command, self.busy.is_none())
    }

    /// `idle` is whether the user is not waiting for anything, such as a file being written.
    fn allows(&self, command: Command, idle: bool) -> bool {
        let in_reach = match command.scope() {
            Scope::Always => true,
            Scope::Viewing => self.editor().is_none(),
            Scope::Text => self.ready_text().is_some(),
            // The same word also stops a scan.
            Scope::Editing => self.editor().is_some() || command == Command::Cancel,
        };
        let shown = self.shown().is_some();
        in_reach
            && (shown || !command.needs_image())
            && match command {
                Command::Previous | Command::First => idle && self.folder.neighbour(-1).is_some(),
                Command::Next | Command::Last => idle && self.folder.neighbour(1).is_some(),
                Command::CopyText => self.has_text_selected(),
                Command::Delete
                | Command::OpenWith
                | Command::ChooseApp
                | Command::CopyPath
                | Command::ShowInExplorer
                | Command::Properties => idle && self.current_file().is_some(),
                Command::Print
                | Command::Share
                | Command::SetBackground
                | Command::SetLockScreen
                | Command::Resize
                | Command::ScanText => idle && self.current().is_some(),
                Command::SaveAs | Command::SaveCopy | Command::Copy => {
                    idle && (self.current().is_some() || self.editor().is_some())
                }
                // What was changed while a file is written would be missing from it.
                Command::RotateRight | Command::RotateLeft | Command::ResetTurn => idle,
                Command::Back => idle || self.editor().is_none(),
                Command::Edit => idle && self.can_edit(),
                Command::SaveTurn => idle && self.is_turned() && self.can_overwrite(),
                Command::Open | Command::Cancel => idle,
                _ if command.scope() == Scope::Editing => {
                    idle && self.is_edit_command_usable(command)
                }
                _ => true,
            }
    }

    /// Whether something can be done now, for whatever starts it.
    fn is_usable(&self, action: Action) -> bool {
        self.offers(action, self.busy.is_none())
    }

    /// Like `is_usable`, but work that is over in a moment does not make controls flicker.
    fn looks_usable(&self, action: Action) -> bool {
        let idle = self.busy.is_none() || self.busy_since.elapsed() <= tokens::BUSY_DELAY;
        self.offers(action, idle)
    }

    fn offers(&self, action: Action, idle: bool) -> bool {
        match action {
            Action::Do(command) => self.allows(command, idle),
            Action::Slide(Dial::Zoom) => self.shown().is_some(),
            Action::Slide(_) | Action::Aspect(_) | Action::Filter(_) | Action::Ink(_) => idle,
            Action::Answer(0) => {
                match self.question.as_ref().and_then(|q| q.dialog.form.as_ref()) {
                    Some(form) => form.size().is_ok(),
                    None => true,
                }
            }
            _ => true,
        }
    }

    fn perform(&mut self, action: Action) {
        if !self.is_usable(action) {
            return;
        }
        match action {
            Action::Do(command) => return self.run(command),
            Action::Slide(_) | Action::Field(_) => {}
            Action::OpenWith(index) => self.open_with(index),
            Action::Aspect(aspect) => self.set_aspect(aspect),
            Action::Filter(filter) => self.set_filter(filter),
            Action::Ink(ink) => self.set_ink(ink),
            Action::Answer(button) => self.answer(button),
            Action::KeepShape => self.form().into_iter().for_each(|f| f.toggle_shape()),
            Action::Percent(percent) => {
                self.form().into_iter().for_each(|f| f.set_percent(percent))
            }
        }
        self.invalidate();
    }

    pub fn run(&mut self, command: Command) {
        // Nothing but the dialog on top is in reach.
        let frame = matches!(
            command,
            Command::Minimize | Command::Maximize | Command::Close
        );
        if self.asking || self.question.is_some() && !frame || !self.is_enabled(command) {
            return;
        }
        if self.menu.is_some() {
            self.close_menu();
            if command == Command::Back {
                return;
            }
        }
        self.tooltip = None;
        if self.editor().is_some() && self.drag != Drag::None {
            self.end_drag();
        }
        if self.editor().is_some()
            && !matches!(command, Command::Copy | Command::Open | Command::SaveMenu)
            && !frame
        {
            self.run_edit_command(command);
            return self.invalidate();
        }
        match command {
            Command::Open => self.ask(shell::open_image_dialog, |app, result| {
                if let Some(Some(path)) = app.complain_about(result) {
                    app.open(path);
                }
            }),
            Command::Previous => self.go_to(self.folder.index - 1),
            Command::Next => self.go_to(self.folder.index + 1),
            Command::First => self.go_to(0),
            Command::Last => self.go_to(self.folder.entries.len() - 1),
            Command::RotateRight => self.rotate(1),
            Command::RotateLeft => self.rotate(-1),
            Command::ZoomIn => self.zoom_by(ZOOM_STEP, None),
            Command::ZoomOut => self.zoom_by(1.0 / ZOOM_STEP, None),
            Command::ToggleFit => self.toggle_fit(None),
            Command::ZoomToFit => self.zoom_to_fit(),
            Command::Zoom25 => self.zoom_to(0.25, None),
            Command::Zoom50 => self.zoom_to(0.5, None),
            Command::Zoom100 => self.zoom_to(1.0, None),
            Command::Zoom200 => self.zoom_to(2.0, None),
            Command::Zoom400 => self.zoom_to(4.0, None),
            Command::Zoom800 => self.zoom_to(8.0, None),
            Command::More => {
                self.open_menu(menu::items(menu::MORE), Action::Do(command), Anchor::Below)
            }
            Command::ZoomMenu => {
                self.open_menu(menu::items(menu::ZOOM), Action::Do(command), Anchor::Above)
            }
            Command::Filmstrip => {
                self.show_filmstrip = !self.show_filmstrip;
                self.strip_offset = self.strip_target;
                self.settle_view();
            }
            Command::Info => {
                self.show_info = !self.show_info;
                self.request_info();
                self.settle_view();
            }
            Command::Slideshow => self.set_slideshow(!self.slideshow),
            Command::Fullscreen => {
                self.set_slideshow(false);
                self.set_fullscreen(!self.fullscreen);
            }
            Command::Minimize => self.effects.push(Effect::Minimize),
            Command::Maximize => self.effects.push(Effect::ToggleMaximize),
            Command::Close => self.effects.push(Effect::Close),
            Command::Back if self.slideshow => self.set_slideshow(false),
            Command::Back | Command::Cancel if matches!(self.mode, Mode::Text(_)) => {
                self.leave_text()
            }
            Command::Back if self.fullscreen => self.set_fullscreen(false),
            Command::Back => self.effects.push(Effect::Close),
            Command::Edit => self.start_editing(),
            Command::ScanText => self.toggle_scan(),
            Command::DoneText => self.leave_text(),
            Command::SelectAll => self.select_all_text(),
            Command::CopyText => self.copy_text(false),
            Command::CopyAllText => self.copy_text(true),
            Command::Copy if self.has_text_selected() => self.copy_text(false),
            Command::Copy => self.copy_picture(),
            Command::SaveAs => self.save_as(),
            Command::SaveMenu => {
                let mut items = menu::items(menu::SAVE);
                if !self.can_overwrite() {
                    items.retain(|i| i.action != Some(Action::Do(Command::SaveEdits)));
                }
                self.open_menu(items, Action::Do(command), Anchor::Below)
            }
            Command::SetDefault => self.set_default(),
            Command::ResetTurn => {
                let turns = self
                    .current()
                    .and_then(|s| self.turns.get(&s.path))
                    .copied()
                    .unwrap_or(0);
                self.rotate(-turns);
            }
            _ => self.run_file_command(command),
        }
        self.invalidate();
    }

    fn open_menu(&mut self, items: Vec<Item>, from: Action, anchor: fn(Rect) -> Anchor) {
        if let Some(control) = self.layout().control(from) {
            self.show_menu(items, anchor(control.rect));
        } else {
            // Opened from another menu, whose button is not on screen.
            let (x, y) = self.pointer.unwrap_or((0.0, tokens::BAR));
            self.show_menu(items, Anchor::At(x, y));
        }
    }

    fn show_menu(&mut self, items: Vec<Item>, anchor: Anchor) {
        let Some(fonts) = &self.fonts else { return };
        let mut menu = Menu::new(items, anchor, self.size_dips(), fonts);
        if self.by_keyboard {
            menu.step(true, |action| self.is_usable(action));
            self.menu_shown.jump(1.0);
        } else {
            self.menu_shown.jump(0.0);
            self.menu_shown.go(1.0, tokens::FLYOUT_IN);
        }
        self.menu = Some(menu);
        self.invalidate();
    }

    fn close_menu(&mut self) {
        if let Some(menu) = self.menu.take() {
            if !self.by_keyboard {
                let mut shown = self.menu_shown;
                shown.go(0.0, tokens::FLYOUT_OUT);
                self.old_menu = Some((menu, shown));
            }
            self.invalidate();
        }
    }

    /// Returns false when there is something to finish or to ask first.
    pub fn may_close(&mut self) -> bool {
        if self.asking {
            return false;
        }
        if self.busy.is_some() {
            self.close_when_idle = true;
            return false;
        }
        if self.editor().is_some_and(|e| e.is_changed()) {
            self.after_editing(Box::new(|app| app.effects.push(Effect::Close)));
            return false;
        }
        true
    }

    /// What would be lost if Windows ended now, for the screen on which it says so.
    pub fn unfinished(&self) -> Option<String> {
        if self.busy == Some(files::SAVING) {
            return Some("A picture is being saved.".into());
        }
        let editor = self.editor().filter(|e| e.is_changed())?;
        Some(format!("Your changes to {} are not saved.", editor.name()))
    }

    pub fn set_asking(&mut self, asking: bool) {
        self.asking = asking;
    }

    fn rotate(&mut self, quarters: i32) {
        if let Content::Shown(shown) = &mut self.content {
            shown.orient = shown.orient.turned(quarters);
            *self.turns.entry(shown.path.clone()).or_default() += quarters;
            self.view.fit = true;
            self.settle_view();
            self.examine_original();
        }
    }

    fn set_fullscreen(&mut self, on: bool) {
        if on != self.fullscreen {
            self.fullscreen = on;
            self.awake = false;
            self.hover = Hit::Nothing;
            self.effects.push(Effect::SetFullscreen(on));
        }
    }

    fn set_slideshow(&mut self, on: bool) {
        if on == self.slideshow {
            return;
        }
        self.slideshow = on;
        self.set_fullscreen(on);
        crate::window::keep_display_on(on);
        if on {
            self.start_slide_timer();
        } else {
            self.stop_timer(Timer::Slide);
        }
    }

    fn start_slide_timer(&self) {
        self.start_timer(Timer::Slide, Duration::from_secs(4));
    }

    pub fn timer(&mut self, id: usize) {
        let is = |timer: Timer| id == timer as usize;
        if is(Timer::Frame) {
            return self.next_animation_frame();
        }
        if is(Timer::Slide) {
            // Also stops what was already in the message queue.
            if !self.slideshow || self.is_held_up() {
                return;
            }
            let next = (self.folder.index + 1) % self.folder.entries.len().max(1);
            return self.go_to(next);
        }
        if is(Timer::Busy)
            && (self.busy.is_some() || matches!(self.mode, Mode::Text(TextMode::Scanning { .. })))
        {
            return self.invalidate();
        }
        let _ = unsafe { KillTimer(Some(self.window), id) };
        if is(Timer::Toast) {
            self.toast
                .iter_mut()
                .for_each(|t| t.shown.go(0.0, tokens::FLYOUT_OUT));
        } else if is(Timer::Tooltip) {
            self.show_tooltip();
        } else if is(Timer::Loading) && !self.is_settled() {
            self.content = Content::Loading;
        } else if is(Timer::Idle) {
            self.fall_asleep();
        }
        self.invalidate();
    }

    // --- Zoom ---------------------------------------------------------------------------------

    /// `at` is in window pixels; the middle of the stage by default.
    fn zoom_by(&mut self, factor: f64, at: Option<(i32, i32)>) {
        let from = self.zoom_animation.map_or(self.view.zoom, |a| a.zoom);
        self.zoom_to(from * factor, at);
    }

    fn zoom_to(&mut self, zoom: f64, at: Option<(i32, i32)>) {
        if let Some(stage) = self.stage() {
            let zoom = zoom.clamp(stage.min_zoom(), crate::view::MAX_ZOOM);
            self.animate(ZoomAnimation {
                zoom,
                at: self.stage_point(&stage, at),
                to_fit: false,
            });
        }
    }

    fn zoom_to_fit(&mut self) {
        if let Some(stage) = self.stage() {
            let at = self.stage_point(&stage, None);
            self.animate(ZoomAnimation {
                zoom: stage.fit_zoom(),
                at,
                to_fit: true,
            });
        }
    }

    /// Between the whole image and its real size, or filling the window for images smaller than it.
    fn toggle_fit(&mut self, at: Option<(i32, i32)>) {
        let Some(stage) = self.stage() else { return };
        if !self.view.fit {
            return self.zoom_to_fit();
        }
        let fills = (stage.viewport.0 / stage.image.0).min(stage.viewport.1 / stage.image.1);
        self.zoom_to(fills.max(1.0), at);
    }

    fn animate(&mut self, animation: ZoomAnimation) {
        if self.by_keyboard || !crate::ui::motion::is_enabled() {
            let Some(stage) = self.stage() else { return };
            self.zoom_animation = None;
            self.view = animation.end(&stage, self.view);
            return self.invalidate();
        }
        if self.zoom_animation.is_none() {
            self.last_frame = Instant::now();
        }
        self.zoom_animation = Some(animation);
        self.view.fit = false;
        self.invalidate();
    }

    /// Without animation, for input that is already smooth.
    fn zoom_now(&mut self, zoom: f64, at: Option<(i32, i32)>) {
        if let Some(stage) = self.stage() {
            self.zoom_animation = None;
            self.view = stage.zoom_at(self.view, zoom, self.stage_point(&stage, at));
            self.invalidate();
        }
    }

    fn stage_point(&self, stage: &Stage, at: Option<(i32, i32)>) -> (f64, f64) {
        let (left, top, ..) = self.stage_pixels();
        at.map_or(
            (stage.viewport.0 / 2.0, stage.viewport.1 / 2.0),
            |(x, y)| ((x - left) as f64, (y - top) as f64),
        )
    }

    /// Moves running animations to now. Returns whether they need another frame.
    fn advance(&mut self) -> bool {
        let now = Instant::now();
        let seconds = (now - self.last_frame).as_secs_f64().min(0.05);
        self.last_frame = now;
        let mut running = false;
        if let (Some(animation), Some(stage)) = (self.zoom_animation, self.stage()) {
            let (view, more) = animation.step(&stage, self.view, seconds);
            self.view = view;
            running |= more;
            if !more {
                self.zoom_animation = None;
            }
        }
        running |= self.press.is_moving() || self.menu_shown.is_moving() || self.is_text_moving();
        self.old_menu = self.old_menu.take().filter(|(_, shown)| shown.is_moving());
        self.toast = self
            .toast
            .take()
            .filter(|t| t.shown.is_moving() || t.shown.target() > 0.0);
        running |=
            self.old_menu.is_some() || self.toast.as_ref().is_some_and(|t| t.shown.is_moving());
        let left = self.strip_target - self.strip_offset;
        if self.show_filmstrip && left.abs() > 0.5 {
            self.strip_offset += left * (1.0 - (-seconds as f32 / 0.06).exp());
            running = true;
        } else {
            self.strip_offset = self.strip_target;
        }
        running
    }

    fn strip_range(&self, strip: Rect) -> std::ops::Range<usize> {
        layout::visible_thumbs(strip, self.strip_offset, self.folder.entries.len())
    }
}
