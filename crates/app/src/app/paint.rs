//! Painting the window, with whichever of the two back ends is in use.

use super::edit_mode::{Editor, Tool};
use super::{App, Content, Hit, Mode, Shown};
use crate::command::Command;
use crate::decode::LoadError;
use crate::editing::{Aspect, FILTERS, INKS};
use crate::gfx::{Align, Color, Image, Painter, Rect, Text};
use crate::gpu::Placed;
use crate::info;
use crate::resample::Area;
use crate::trace;
use crate::ui::control::{self, Action, Control, Dial, Face, Look, State};
use crate::ui::edit_layout::{Tab, adjustments_height};
use crate::ui::layout::{self, Layout};
use crate::ui::tokens::{RADIUS, RADIUS_FLYOUT};
use pixels::Pixels;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::HDC;

impl App {
    pub fn paint(&mut self, window: HDC) {
        if self.awaits_kit && self.screen.is_none() {
            // The last frame stays for a moment; one without controls would only flash by.
            return;
        }
        let animating = self.advance();
        let layout = self.layout();
        self.refresh_preview(layout.stage);
        if self.screen.is_some() {
            self.paint_on_gpu(&layout);
        } else {
            self.paint_in_memory(window, &layout);
        }
        self.request_thumbs();
        if animating {
            if self.screen.is_none() {
                let _ = unsafe { DwmFlush() };
            }
            self.invalidate();
        }
    }

    fn paint_on_gpu(&mut self, layout: &Layout) {
        let (Some(mut screen), Some(fonts)) = (self.screen.take(), &self.fonts) else {
            return;
        };
        let shown = self.picture_on_stage().and_then(|shown| {
            if !self.has_textures(&shown.picture) {
                // Only frames of an animation that were decoded before this device existed.
                let textures = screen.device.upload(&shown.picture).ok()?;
                *shown.picture.textures.lock().unwrap() = Some(textures.into());
            }
            let textures = shown.picture.textures.lock().unwrap().clone()?;
            Some((shown, textures, self.image_areas(shown)?))
        });
        let placed = shown
            .as_ref()
            .map(|(shown, textures, (target, clip))| Placed {
                picture: &shown.picture,
                textures,
                orient: shown.orient,
                target: *target,
                clip: *clip,
            });
        let result = screen.resize(self.size.0, self.size.1).and_then(|()| {
            screen.frame(
                self.dpi as f32,
                fonts,
                &self.theme,
                self.backdrop(),
                placed,
                |p| self.draw_chrome(p, layout),
            )
        });
        drop(shown);
        match result {
            Ok(()) => self.screen = Some(screen),
            Err(_) => {
                drop(screen);
                self.device_lost();
            }
        }
    }

    fn paint_in_memory(&mut self, window: HDC, layout: &Layout) {
        let mut surface = std::mem::take(&mut self.surface);
        if surface.resize(self.size.0, self.size.1).is_err() {
            return;
        }
        surface.clear(self.backdrop());
        if let Some(shown) = self.picture_on_stage()
            && let Some((target, clip)) = self.image_areas(shown)
        {
            surface.draw_picture(&shown.picture, shown.orient, target, clip, &self.theme);
        }
        let mut complete = false;
        if let (Some(kit), Some(fonts)) = (&self.kit, &self.fonts) {
            let drawn = kit.draw(&surface, self.dpi as f32, fonts, &self.theme, |p| {
                self.draw_chrome(p, layout);
            });
            complete = drawn.is_ok();
        }
        surface.show(window);
        self.surface = surface;
        if !self.started {
            trace::mark(if complete {
                "first frame with controls"
            } else {
                "first frame, image only"
            });
            if complete {
                self.start_background_work();
            }
        }
    }

    /// The picture to paint below the controls; edit mode paints its own.
    fn picture_on_stage(&self) -> Option<&Shown> {
        self.shown().filter(|_| !matches!(self.mode, Mode::Edit(_)))
    }

    pub(super) fn shown(&self) -> Option<&Shown> {
        match &self.content {
            Content::Shown(shown) => Some(shown),
            _ => None,
        }
    }

    fn backdrop(&self) -> Color {
        if self.fullscreen {
            Color::rgb(0)
        } else {
            self.theme.canvas
        }
    }

    /// Below everything that is not the picture.
    fn draw_surfaces(&self, p: &Painter, layout: &Layout) {
        let theme = p.theme;
        if self.fullscreen {
            layout
                .bottom
                .into_iter()
                .for_each(|bar| p.fill(bar, theme.overlay));
            return;
        }
        let bars = [layout.top, layout.filmstrip, layout.bottom, layout.panel];
        for bar in bars.into_iter().flatten() {
            p.fill(bar, theme.background);
        }
        // Without shades there are lines.
        if theme.contrast {
            let stage = layout.stage;
            let line = |y: f32| Rect::new(0.0, y, self.size_dips().0, 1.0);
            p.fill(line(stage.y - 1.0), theme.divider);
            if stage.bottom() < self.size_dips().1 {
                p.fill(line(stage.bottom()), theme.divider);
            }
            if let Some(beside) = layout.panel.filter(|panel| panel.x > 0.0) {
                p.fill(Rect { w: 1.0, ..beside }, theme.divider);
            }
        }
    }

    /// Where the image goes and what it may cover, in window pixels.
    fn image_areas(&self, shown: &Shown) -> Option<(Area, Area)> {
        let stage = self.stage()?;
        let (left, top, width, height) = self.stage_pixels();
        let (x, y, w, h) = stage.image_rect(self.view);
        debug_assert!(shown.picture.width > 0);
        let target = Area {
            x: left + x.round() as i32,
            y: top + y.round() as i32,
            width: (w.round() as i32).max(1),
            height: (h.round() as i32).max(1),
        };
        let window = Area {
            x: 0,
            y: 0,
            width: self.size.0,
            height: self.size.1,
        };
        Some((
            target,
            Area {
                x: left,
                y: top,
                width,
                height,
            }
            .intersect(window)?,
        ))
    }

    // --- Chrome -------------------------------------------------------------------------------

    fn draw_chrome(&self, p: &Painter, layout: &Layout) {
        if self.editor().is_some() {
            self.draw_edited(p, layout.stage);
        } else {
            self.draw_text_marks(p, layout.stage);
            self.draw_message(p, layout);
        }
        self.draw_surfaces(p, layout);
        if layout.top.is_some() && layout.title.w > 0.0 {
            let name = self.folder.current().and_then(Path::file_name);
            let title = name.map_or("SnapView".into(), |n| n.to_string_lossy());
            let color = if self.active {
                p.theme.text
            } else {
                p.theme.text_disabled
            };
            let title = p.fonts.shorten(&title, Text::Body, layout.title.w);
            p.text(&title, layout.title, Text::Body, Align::Center, color);
        }
        if let Some(facts) = layout.facts {
            p.text(
                &self.facts(),
                facts,
                Text::Caption,
                Align::Left,
                p.theme.text_dim,
            );
        }
        if let Some(strip) = layout.filmstrip {
            self.draw_filmstrip(p, strip);
        }
        if layout.info.is_some() {
            self.draw_info(p, layout);
        }
        if let Some(card) = &layout.card {
            p.card(card.rect, RADIUS_FLYOUT);
            if let Some(middle) = card.busy {
                control::draw_busy(p, middle, 8.0, self.busy_turn());
            }
            p.text(
                &self.card_text(),
                card.text,
                Text::Body,
                Align::Left,
                p.theme.text,
            );
        }
        for control in &layout.controls {
            self.draw_control(p, control);
        }
        if let (false, Some(panel), Some(editor)) =
            (layout.headings.is_empty(), layout.panel, self.editor())
        {
            p.clipped(panel, || {
                for (name, place) in &layout.headings {
                    p.text(name, *place, Text::Strong, Align::Left, p.theme.text);
                }
            });
            control::draw_scrollbar(p, panel, editor.scroll, adjustments_height());
        }
        self.draw_toast(p, layout);
        if let (Some(question), Some(placed)) = (&self.question, &layout.dialog) {
            let (width, height) = self.size_dips();
            p.fill(Rect::new(0.0, 0.0, width, height), p.theme.scrim);
            question.dialog.draw(p, placed);
            placed.controls.iter().for_each(|c| self.draw_control(p, c));
        }
        let state = |action| (self.looks_usable(action), self.is_active(action));
        if let Some((menu, shown)) = &self.old_menu {
            menu.draw(p, shown.value(), state);
        }
        if let Some(menu) = &self.menu {
            menu.draw(p, self.menu_shown.value(), state);
        } else if let Some(control) = self.tooltip.and_then(|a| layout.control(a)) {
            control::draw_tooltip(
                p,
                control.rect,
                &self.tooltip_text(control.action),
                self.size_dips().0,
            );
        }
    }

    fn draw_toast(&self, p: &Painter, layout: &Layout) {
        const HEIGHT: f32 = 40.0;
        let Some(toast) = &self.toast else { return };
        let stage = layout.stage;
        let room = (stage.w - 64.0).max(120.0);
        let (text_width, _) = p.fonts.measure(&toast.text, Text::Wrapped, room - 32.0);
        let (_, text_height) = p
            .fonts
            .measure(&toast.text, Text::Wrapped, text_width + 1.0);
        let height = HEIGHT.max(text_height + 20.0);
        let bottom = layout
            .card
            .as_ref()
            .map_or(stage.bottom() - 16.0, |c| c.rect.y - 8.0);
        let x = stage.x + (stage.w - text_width - 32.0) / 2.0;
        let rect = Rect::new(x, bottom - height, text_width + 32.0, height).rounded();
        p.faded(toast.shown.value(), 1.0, (0.0, 0.0), || {
            p.card(rect, RADIUS_FLYOUT);
            let text = Rect::new(
                rect.x + 16.0,
                rect.y + (height - text_height) / 2.0,
                text_width + 1.0,
                text_height,
            );
            p.text(&toast.text, text, Text::Wrapped, Align::Left, p.theme.text);
        });
    }

    fn busy_turn(&self) -> f32 {
        self.busy_since.elapsed().as_secs_f32() % 1.0
    }

    /// What there is to say instead of a picture.
    pub(super) fn message(&self) -> Option<(char, &str, &str)> {
        const WARNING: char = '\u{e7ba}';
        Some(match &self.content {
            Content::Shown(_) | Content::Loading => return None,
            Content::Empty => (
                '\u{eb9f}',
                "Open an image",
                "Drop a file here, or pick one from a folder.",
            ),
            Content::Failed(_, error) => match error {
                LoadError::Missing => (
                    WARNING,
                    "This file isn't there anymore",
                    "It may have been moved, renamed or deleted.",
                ),
                LoadError::Unsupported => (
                    WARNING,
                    "This file can't be shown",
                    "It isn't an image, or Windows needs an extension from the Microsoft Store for this format.",
                ),
                LoadError::Damaged => (
                    WARNING,
                    "This file is damaged",
                    "There is no image in it that can be read. Another app may still open it.",
                ),
                LoadError::TooLarge => (
                    WARNING,
                    "This file is too large",
                    "SnapView opens files of up to 4 GB. Another app may still open it.",
                ),
                LoadError::Unreadable(why) => (WARNING, "This file can't be opened", why),
                LoadError::Directory => return None,
            },
        })
    }

    fn draw_message(&self, p: &Painter, layout: &Layout) {
        let stage = layout.stage;
        let middle = stage.y + stage.h / 2.0;
        let row = |y: f32, h: f32| Rect::new(stage.x + 24.0, middle + y, stage.w - 48.0, h);
        if matches!(self.content, Content::Loading) {
            return p.text(
                "Loading\u{2026}",
                row(-12.0, 24.0),
                Text::Body,
                Align::Center,
                p.theme.text_dim,
            );
        }
        let Some((icon, title, detail)) = self.message() else {
            return;
        };
        p.icon(icon, row(-76.0, 48.0), Text::LargeIcon, p.theme.text_dim);
        p.text(
            title,
            row(-16.0, 28.0),
            Text::Title,
            Align::Center,
            p.theme.text,
        );
        let place = row(14.0, layout::MESSAGE_BUTTON - 14.0);
        p.text(
            detail,
            place,
            Text::Wrapped,
            Align::Center,
            p.theme.text_dim,
        );
    }

    fn facts(&self) -> String {
        let Some(path) = self.folder.current() else {
            return String::new();
        };
        let mut facts = vec![kind_of(path)];
        if let Some(shown) = self.shown().filter(|s| s.path == path) {
            let (width, height) = shown.orient.size(shown.picture.width, shown.picture.height);
            facts.push(format!("{width} \u{d7} {height}"));
            facts.push(info::file_size(self.file_size));
        }
        facts.join("     ")
    }

    fn draw_control(&self, p: &Painter, control: &Control) {
        let action = control.action;
        let enabled = self.looks_usable(action);
        let hovered = enabled && self.hover == Hit::Control(action);
        if control.look == Look::EdgeArrow {
            let arrows = [Command::Previous, Command::Next].map(|c| Hit::Control(Action::Do(c)));
            let near = self.hover == Hit::Stage || arrows.contains(&self.hover);
            let focused = self.focus == Some(action);
            if !(enabled && (near && self.pointer.is_some() || focused)) || self.editor().is_some()
            {
                return;
            }
        }
        let state = State {
            enabled,
            hovered,
            press: if self.last_pressed == Some(action) {
                self.press.value()
            } else {
                0.0
            },
            focused: self.focus == Some(action),
            active: self.is_active(action),
            away: !self.active,
        };
        let mut face = Face::default();
        let (label, value);
        match action {
            Action::Slide(dial) => {
                (label, value) = self
                    .editor()
                    .map_or_else(Default::default, |e| e.dial_text(dial));
                (face.label, face.value) = (label, &value);
                face.knob = match (dial, self.editor()) {
                    (Dial::Zoom, _) => self
                        .stage()
                        .map(|s| (s.slider_from_zoom(self.view.zoom) as f32, 0.0)),
                    (_, editor) => editor.map(|e| e.knob(dial)),
                };
            }
            Action::Filter(filter) => {
                let i = FILTERS.iter().position(|f| f.1 == filter).unwrap_or(0);
                face.label = FILTERS[i].0;
                face.image = self.editor().and_then(|e| e.samples.get(i));
            }
            _ => {
                value = self.label(action);
                face.label = &value;
                face.glyph = match action {
                    // No glyph says this as well as the usual way to write it.
                    Action::Do(Command::ToggleFit) if self.view.fit => {
                        face.label = "1:1";
                        None
                    }
                    Action::Do(command) => Some(self.glyph(command)),
                    _ => None,
                };
            }
        }
        face.mirrored = action == Action::Do(Command::RotateLeft);
        face.marked = self
            .question
            .as_ref()
            .and_then(|q| q.dialog.form.as_ref())
            .is_some_and(|f| f.marked);
        control::draw(p, control, face, state);
    }

    /// What is written on a control.
    pub(super) fn label(&self, action: Action) -> String {
        let form = || self.question.as_ref().and_then(|q| q.dialog.form.as_ref());
        match action {
            Action::Do(Command::ZoomMenu) if self.shown().is_none() => String::new(),
            Action::Do(Command::ZoomMenu) => format!("{}%", percent(self.view.zoom)),
            Action::Do(Command::AspectMenu) => self
                .editor()
                .map_or(Aspect::Free, |e| e.aspect)
                .label()
                .into(),
            // The whole path.
            Action::Do(Command::ShowInExplorer) => self
                .folder
                .current()
                .and_then(Path::parent)
                .map_or_else(String::new, |p| p.to_string_lossy().into_owned()),
            Action::Do(command) => command.label().0.into(),
            Action::OpenWith(i) => self.apps.get(i).map_or("", shell::App::name).into(),
            Action::Aspect(aspect) => aspect.label().into(),
            Action::Ink(i) => INKS[i].0.into(),
            Action::Answer(i) => self
                .question
                .as_ref()
                .map_or("", |q| q.dialog.buttons[i])
                .into(),
            Action::Field(i) => form().map_or_else(String::new, |f| f.fields[i].clone()),
            Action::KeepShape => "Keep the proportions".into(),
            Action::Percent(percent) => format!("{percent}%"),
            Action::Slide(_) | Action::Filter(_) => String::new(),
        }
    }

    /// Whether a toggle is switched on, or a choice is the current one.
    pub(super) fn is_active(&self, action: Action) -> bool {
        let editing = |check: &dyn Fn(&Editor) -> bool| self.editor().is_some_and(check);
        match action {
            Action::Do(command) => match command {
                Command::Filmstrip => self.show_filmstrip,
                Command::Info => self.show_info,
                Command::ScanText => matches!(self.mode, Mode::Text(_)),
                Command::Compare => editing(&|e| e.comparing),
                Command::TabCrop => editing(&|e| e.tab == Tab::Crop),
                Command::TabAdjust => editing(&|e| e.tab == Tab::Adjust),
                Command::TabFilter => editing(&|e| e.tab == Tab::Filter),
                Command::TabMarkup => editing(&|e| e.tab == Tab::Markup),
                Command::Pen => editing(&|e| e.tool == Tool::Pen),
                Command::Highlighter => editing(&|e| e.tool == Tool::Highlighter),
                Command::Eraser => editing(&|e| e.tool == Tool::Eraser),
                _ => self.is_checked(command),
            },
            Action::Aspect(aspect) => editing(&|e| e.aspect == aspect),
            Action::Filter(filter) => editing(&|e| e.filter() == filter),
            Action::Ink(ink) => editing(&|e| e.ink == ink),
            Action::Field(field) => self
                .question
                .as_ref()
                .and_then(|q| q.dialog.form.as_ref())
                .is_some_and(|f| f.focus == field),
            Action::KeepShape => self
                .question
                .as_ref()
                .and_then(|q| q.dialog.form.as_ref())
                .is_some_and(|f| f.keep_shape),
            _ => false,
        }
    }

    fn glyph(&self, command: Command) -> char {
        match command {
            Command::Edit => '\u{e70f}',
            Command::RotateRight => '\u{e7ad}',
            Command::Delete => '\u{e74d}',
            Command::Print => '\u{e749}',
            Command::Share => '\u{e72d}',
            Command::More => '\u{e712}',
            Command::OpenWith => '\u{e8a7}',
            Command::ShowInExplorer => '\u{e8b7}',
            Command::Filmstrip => '\u{e8b9}',
            Command::Slideshow => '\u{e786}',
            Command::Info => '\u{e946}',
            Command::ScanText => '\u{e8ac}',
            Command::ToggleFit => '\u{e9a6}',
            Command::ZoomOut => '\u{e71f}',
            Command::ZoomIn => '\u{e8a3}',
            Command::Fullscreen if self.fullscreen => '\u{e73f}',
            Command::Fullscreen => '\u{e740}',
            Command::Previous => '\u{e76b}',
            Command::Next => '\u{e76c}',
            Command::Minimize => '\u{e921}',
            Command::Maximize if self.maximized => '\u{e923}',
            Command::Maximize => '\u{e922}',
            Command::Close => '\u{e8bb}',
            Command::Undo => '\u{e7a7}',
            Command::Redo => '\u{e7a6}',
            Command::Compare => '\u{e890}',
            Command::ResetEdits => '\u{e777}',
            Command::RotateLeft => '\u{e7ad}',
            Command::FlipH => '\u{e8ab}',
            Command::FlipV => '\u{e8cb}',
            Command::SwapAspect => '\u{e8b4}',
            Command::Pen => '\u{e76d}',
            Command::Highlighter => '\u{e7e6}',
            Command::Eraser => '\u{e75c}',
            _ => ' ',
        }
    }

    fn draw_filmstrip(&self, p: &Painter, strip: Rect) {
        p.clipped(strip, || {
            for i in self.strip_range(strip) {
                let rect = layout::thumb_rect(strip, self.strip_offset, i);
                if i == self.folder.index {
                    p.fill_round(rect.inset(-4.0, -4.0), RADIUS, p.theme.accent);
                    p.fill_round(rect.inset(-2.0, -2.0), RADIUS, p.theme.background);
                }
                match self.thumbs.image(&self.folder.entries[i].path) {
                    Some(image) => p.image_cover(image, rect),
                    None => {
                        p.fill(rect, p.theme.control);
                        p.icon('\u{eb9f}', rect, Text::Icon, p.theme.text_disabled);
                    }
                }
                if self.hover == Hit::Thumb(i) {
                    p.highlight_picture(rect, p.theme.hover);
                }
            }
        });
    }

    fn is_checked(&self, command: Command) -> bool {
        let zoom = match command {
            Command::ZoomToFit => return self.view.fit,
            Command::Zoom25 => 0.25,
            Command::Zoom50 => 0.5,
            Command::Zoom100 => 1.0,
            Command::Zoom200 => 2.0,
            Command::Zoom400 => 4.0,
            Command::Zoom800 => 8.0,
            _ => return false,
        };
        !self.view.fit && self.view.zoom == zoom
    }

    fn tooltip_text(&self, action: Action) -> String {
        let Action::Do(command) = action else {
            return self.label(action);
        };
        let (name, keys) = self.name_and_keys(command);
        if keys.is_empty() {
            name.into()
        } else {
            format!("{name} ({keys})")
        }
    }

    /// What a command does at the moment.
    pub(super) fn name_and_keys(&self, command: Command) -> (&'static str, &'static str) {
        match command {
            Command::ToggleFit if !self.view.fit => ("Zoom to fit", "Ctrl+0"),
            Command::Maximize if self.maximized => ("Restore", ""),
            Command::ShowInExplorer => ("Open file location", ""),
            Command::Fullscreen if self.fullscreen => ("Exit full screen", "F11"),
            command => command.label(),
        }
    }
}

fn kind_of(path: &Path) -> String {
    path.extension()
        .map_or("File".into(), |e| e.to_string_lossy().to_uppercase())
}

fn percent(zoom: f64) -> String {
    let percent = zoom * 100.0;
    if percent < 10.0 {
        format!("{percent:.1}")
    } else {
        format!("{percent:.0}")
    }
}

/// Filmstrip images. None is for files that Windows has no thumbnail of.
#[derive(Default)]
pub(super) struct Thumbs(HashMap<PathBuf, Option<Image>>);

impl Thumbs {
    pub fn insert(&mut self, path: PathBuf, pixels: Option<Pixels>) {
        self.0.insert(path, pixels.map(Image::new));
    }

    pub fn is_known(&self, path: &Path) -> bool {
        self.0.contains_key(path)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn retain(&mut self, keep: impl Fn(&Path) -> bool) {
        self.0.retain(|path, _| keep(path));
    }

    fn image(&self, path: &Path) -> Option<&Image> {
        self.0.get(path)?.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::percent;

    #[test]
    fn small_zooms_keep_a_decimal() {
        assert_eq!(
            [0.034, 0.2989, 1.0, 64.0].map(percent),
            ["3.4", "30", "100", "6400"]
        );
    }
}
