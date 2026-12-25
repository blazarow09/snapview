//! Edit mode: its state, its tools and their use with the pointer.

use super::files::Source;
use super::jobs::Then;
use super::{App, Drag, Mode};
use crate::command::Command;
use crate::editing::crop::{self, Handle};
use crate::editing::geometry;
use crate::editing::history::History;
use crate::editing::preview::{Done, Previewer, Request, step_for};
use crate::editing::{ADJUSTMENTS, Aspect, INKS};
use crate::gfx::{Image, Rect};
use crate::picture::Picture;
use crate::ui::control::{Action, Dial};
use crate::ui::edit_layout::{Tab, scroll_range};
use crate::ui::menu::{Anchor, Item};
use edit::{Adjust, Edits, Filter, Stroke};
use std::path::PathBuf;
use std::sync::Arc;

/// Room around the picture for the crop handles.
const MARGIN: f32 = 24.0;
/// How close to a crop edge counts as on it.
const REACH: f32 = 14.0;
const SMALLEST_CROP: f32 = 24.0;
const ERASER_REACH: f32 = 8.0;
/// Small pictures are enlarged up to this much, to have something to aim at.
const MAX_ENLARGED: f32 = 4.0;
const MAX_TILT: f32 = 45.0;
const PEN_WIDTHS: (f32, f32) = (1.0, 40.0);
const HIGHLIGHTER_ALPHA: u8 = 110;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tool {
    Pen,
    Highlighter,
    Eraser,
}

pub(super) struct Editor {
    id: u64,
    path: PathBuf,
    picture: Arc<Picture>,
    /// What the picture looked like when editing began.
    start: Edits,
    history: History<Edits>,
    pub tab: Tab,
    pub tool: Tool,
    pub ink: usize,
    /// Of the pen and the highlighter, on screen.
    widths: [f32; 2],
    pub aspect: Aspect,
    upright: bool,
    pub comparing: bool,
    pub scroll: f32,

    previewer: Previewer,
    requested: Option<(Request, Edits)>,
    /// What was asked for, all edits as they were then, and the result.
    preview: Option<(Request, Edits, Image)>,
    sampled: Option<Edits>,
    pub samples: Vec<Image>,
}

/// Where the preview is in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    pub rect: Rect,
    /// DIPs per pixel of the full-size result.
    pub scale: f32,
    /// Where the cropped image starts in what is shown, in its pixels.
    pub origin: (f32, f32),
}

impl Place {
    fn to_image(self, (x, y): (f32, f32)) -> (f32, f32) {
        (
            (x - self.rect.x) / self.scale,
            (y - self.rect.y) / self.scale,
        )
    }

    /// For stroke points, which count from the corner of the crop.
    pub fn to_window(self, [x, y]: [f32; 2]) -> (f32, f32) {
        (
            self.rect.x + (x + self.origin.0) * self.scale,
            self.rect.y + (y + self.origin.1) * self.scale,
        )
    }
}

/// The part of the edits that decides the picture's shape.
fn shape_of(edits: &Edits) -> Edits {
    Edits {
        adjust: Adjust::default(),
        filter: Filter::None,
        strokes: Vec::new(),
        ..edits.clone()
    }
}

impl Editor {
    pub fn is_changed(&self) -> bool {
        self.history.now != self.start
    }

    pub fn source(&self) -> Source {
        Source {
            path: self.path.clone(),
            picture: self.picture.clone(),
            edits: self.history.now.clone(),
        }
    }

    pub fn name(&self) -> String {
        super::files::name_of(&self.path)
    }

    fn size(&self) -> (u32, u32) {
        (self.picture.width, self.picture.height)
    }

    /// Size of the picture the crop is a part of.
    fn uncropped(&self, edits: &Edits) -> (f32, f32) {
        let (width, height) = geometry::uncropped(self.size(), edits);
        (width as f32, height as f32)
    }

    /// The edits behind the pixels that should be on screen. Strokes are drawn on top of them, and
    /// while cropping the rest of the picture stays visible.
    fn wanted(&self) -> Edits {
        let now = if self.comparing {
            &self.start
        } else {
            &self.history.now
        };
        let crop = if self.tab == Tab::Crop && !self.comparing {
            None
        } else {
            now.crop
        };
        Edits {
            crop,
            strokes: Vec::new(),
            ..now.clone()
        }
    }

    /// `stage` is in DIPs of `dpi_scale` pixels.
    fn place_of(&self, shown: &Edits, all: &Edits, stage: Rect, dpi_scale: f32) -> Place {
        let (width, height) = edit::output_size(self.size(), shown);
        let (width, height) = (width as f32, height as f32);
        let room = stage.inset(MARGIN, MARGIN);
        let fit = (room.w / width)
            .min(room.h / height)
            .min(MAX_ENLARGED / dpi_scale)
            .max(1e-4);
        let snap = |v: f32| (v * dpi_scale).round() / dpi_scale;
        let (w, h) = (width * fit, height * fit);
        let rect = Rect::new(
            snap(stage.x + (stage.w - w) / 2.0),
            snap(stage.y + (stage.h - h) / 2.0),
            w,
            h,
        );
        let origin = if shown.crop.is_none() {
            geometry::crop_origin(self.size(), all)
        } else {
            (0.0, 0.0)
        };
        Place {
            rect,
            scale: fit,
            origin,
        }
    }

    /// Asks for new pixels if the edits or the space for them changed.
    fn refresh(&mut self, stage: Rect, dpi_scale: f32) {
        let edits = self.wanted();
        let fit = self.place_of(&edits, &edits, stage, dpi_scale).scale * dpi_scale;
        let request = Request {
            edits,
            step: step_for(f64::from(fit)),
        };
        if self.requested.as_ref().is_none_or(|(r, _)| *r != request) {
            self.previewer.request(request.clone());
            self.requested = Some((request, self.history.now.clone()));
        }
        // Filters come after the adjustments and look different with them.
        let below = Edits {
            adjust: self.history.now.adjust,
            ..shape_of(&self.history.now)
        };
        if self.tab == Tab::Filter && self.sampled.as_ref() != Some(&below) {
            self.previewer.request_samples(below.clone());
            self.sampled = Some(below);
        }
    }

    fn done(&mut self, done: Done) {
        match done {
            Done::Preview(request, pixels) => {
                let all = match &self.requested {
                    Some((newest, all)) if *newest == request => all.clone(),
                    // Overtaken, but still better than what is on screen. Its strokes are not
                    // known any more, and drawing today's in the wrong place would be worse.
                    _ => request.edits.clone(),
                };
                self.preview = Some((request, all, Image::new(pixels)));
            }
            Done::Samples(samples) => self.samples = samples.into_iter().map(Image::new).collect(),
        }
    }

    /// The pixels to show, the edits to draw on top of them, and where.
    pub fn shown(&self, stage: Rect, dpi_scale: f32) -> Option<(&Image, &Edits, Place)> {
        let (request, then, image) = self.preview.as_ref()?;
        // Until a changed shape is ready, everything stays as it was.
        let current = shape_of(&request.edits) == shape_of(&self.wanted());
        let all = if current && !self.comparing {
            &self.history.now
        } else {
            then
        };
        Some((
            image,
            all,
            self.place_of(&request.edits, all, stage, dpi_scale),
        ))
    }

    pub fn crop_rect(&self, edits: &Edits) -> Rect {
        crop::from_fractions(edits.crop, self.uncropped(edits))
    }

    fn ratio(&self) -> Option<f32> {
        self.aspect
            .ratio(self.uncropped(&self.history.now), self.upright)
    }

    fn set_aspect(&mut self, aspect: Aspect) {
        self.aspect = aspect;
        self.apply_aspect();
    }

    fn apply_aspect(&mut self) {
        let Some(ratio) = self.ratio() else { return };
        let bounds = self.uncropped(&self.history.now);
        let rect = crop::largest(self.crop_rect(&self.history.now), ratio, bounds);
        let size = self.size();
        geometry::reshape(&mut self.history.now, size, |e| {
            e.crop = crop::to_fractions(rect, bounds)
        });
        self.history.commit();
    }

    fn turn(&mut self, clockwise: bool) {
        let size = self.size();
        geometry::turn(&mut self.history.now, size, clockwise);
        self.history.commit();
        self.upright = !self.upright;
    }

    fn flip(&mut self, horizontal: bool) {
        let size = self.size();
        geometry::flip(&mut self.history.now, size, horizontal);
        self.history.commit();
    }

    fn width_index(&self) -> usize {
        usize::from(self.tool == Tool::Highlighter)
    }

    // --- Dials --------------------------------------------------------------------------------

    /// Lowest and highest value of a dial, and the one it rests at.
    fn range(dial: Dial) -> (f32, f32, f32) {
        match dial {
            Dial::Straighten => (-MAX_TILT, MAX_TILT, 0.0),
            Dial::Adjust(_) => (-100.0, 100.0, 0.0),
            Dial::Width => (PEN_WIDTHS.0, PEN_WIDTHS.1, PEN_WIDTHS.0),
            Dial::Zoom => (0.0, 1.0, 0.0),
        }
    }

    fn dial(&self, dial: Dial) -> f32 {
        match dial {
            Dial::Straighten => self.history.now.straighten,
            Dial::Adjust(i) => *ADJUSTMENTS[i].1(&mut self.history.now.adjust.clone()) * 100.0,
            Dial::Width => self.widths[self.width_index()],
            Dial::Zoom => 0.0,
        }
    }

    /// Knob and origin as fractions of the track.
    pub fn knob(&self, dial: Dial) -> (f32, f32) {
        let (low, high, rest) = Self::range(dial);
        let at = |v: f32| (v - low) / (high - low);
        (at(self.dial(dial)), at(rest))
    }

    pub fn dial_text(&self, dial: Dial) -> (&'static str, String) {
        let value = self.dial(dial);
        match dial {
            Dial::Straighten => ("Straighten", format!("{:.1}\u{b0}", value + 0.0)),
            Dial::Adjust(i) if value.round() > 0.0 => (ADJUSTMENTS[i].0, format!("+{value:.0}")),
            Dial::Adjust(i) => (ADJUSTMENTS[i].0, format!("{:.0}", value.round() + 0.0)),
            Dial::Width => ("Size", format!("{value:.0}")),
            Dial::Zoom => ("", String::new()),
        }
    }

    fn set_dial(&mut self, dial: Dial, value: f32) {
        let (low, high, _) = Self::range(dial);
        let value = value.clamp(low, high);
        match dial {
            Dial::Straighten => {
                let degrees = (value * 10.0).round() / 10.0;
                let size = self.size();
                // From the last step on, so that strokes do not drift during a drag.
                self.history.revert();
                geometry::reshape(&mut self.history.now, size, |e| e.straighten = degrees);
            }
            Dial::Adjust(i) => {
                *ADJUSTMENTS[i].1(&mut self.history.now.adjust) = value.round() / 100.0
            }
            Dial::Width => {
                let index = self.width_index();
                self.widths[index] = value.round();
            }
            Dial::Zoom => {}
        }
    }

    // --- Pointer ------------------------------------------------------------------------------

    fn handle_at(&self, place: Place, at: (f32, f32)) -> Option<Handle> {
        let (x, y) = place.to_image(at);
        crop::handle_at(self.crop_rect(&self.history.now), x, y, REACH / place.scale)
    }

    fn drag_crop(
        &mut self,
        place: Place,
        handle: Handle,
        start: Rect,
        from: (f32, f32),
        at: (f32, f32),
    ) {
        let (dx, dy) = ((at.0 - from.0) / place.scale, (at.1 - from.1) / place.scale);
        let bounds = self.uncropped(&self.history.now);
        let min = (SMALLEST_CROP / place.scale).max(1.0);
        let rect = crop::drag(start, handle, dx, dy, self.ratio(), bounds, min);
        let size = self.size();
        self.history.revert();
        geometry::reshape(&mut self.history.now, size, |e| {
            e.crop = crop::to_fractions(rect, bounds)
        });
    }

    fn begin_stroke(&mut self, place: Place, at: (f32, f32)) {
        let [_, r, g, b] = INKS[self.ink].1.to_be_bytes();
        let alpha = if self.tool == Tool::Highlighter {
            HIGHLIGHTER_ALPHA
        } else {
            255
        };
        let (x, y) = place.to_image(at);
        let width = self.widths[self.width_index()] / place.scale;
        self.history.now.strokes.push(Stroke {
            points: vec![[x, y]],
            width,
            color: [r, g, b, alpha],
        });
    }

    fn extend_stroke(&mut self, place: Place, at: (f32, f32)) {
        let (x, y) = place.to_image(at);
        if let Some(stroke) = self.history.now.strokes.last_mut()
            && let Some(&[last_x, last_y]) = stroke.points.last()
            && (x - last_x).hypot(y - last_y) * place.scale >= 1.0
        {
            stroke.points.push([x, y]);
        }
    }

    fn erase(&mut self, place: Place, at: (f32, f32)) {
        let (x, y) = place.to_image(at);
        self.history
            .now
            .strokes
            .retain(|s| !touches(s, x, y, ERASER_REACH / place.scale));
    }
}

fn touches(stroke: &Stroke, x: f32, y: f32, reach: f32) -> bool {
    let near = |a: [f32; 2], b: [f32; 2]| {
        let along = (b[0] - a[0], b[1] - a[1]);
        let length = along.0 * along.0 + along.1 * along.1;
        let t = if length > 0.0 {
            ((x - a[0]) * along.0 + (y - a[1]) * along.1) / length
        } else {
            0.0
        };
        let t = t.clamp(0.0, 1.0);
        (x - a[0] - t * along.0).hypot(y - a[1] - t * along.1) <= stroke.width / 2.0 + reach
    };
    let points = &stroke.points;
    points.windows(2).any(|p| near(p[0], p[1])) || points.first().is_some_and(|&p| near(p, p))
}

impl App {
    pub(super) fn editor(&self) -> Option<&Editor> {
        match &self.mode {
            Mode::Edit(editor) => Some(editor),
            _ => None,
        }
    }

    pub(super) fn editor_mut(&mut self) -> Option<&mut Editor> {
        match &mut self.mode {
            Mode::Edit(editor) => Some(editor),
            _ => None,
        }
    }

    pub(super) fn can_edit(&self) -> bool {
        self.current()
            .is_some_and(|s| !s.picture.animated && s.picture.is_full())
    }

    pub(super) fn start_editing(&mut self) {
        if !self.can_edit() {
            return self.complain("Animations and very large pictures cannot be edited.");
        }
        self.set_slideshow(false);
        self.set_fullscreen(false);
        self.examine_original();
        let Some(shown) = self.current() else { return };
        let (path, picture, start) = (
            shown.path.clone(),
            shown.picture.clone(),
            shown.orient.as_edits(),
        );
        let (width, height) = shown.orient.size(picture.width, picture.height);
        self.last_id += 1;
        let id = self.last_id;
        let notifier = self.notifier.clone();
        let previewer = Previewer::new(picture.clone(), move |done| {
            notifier.send(crate::events::Event::Done(Box::new(move |app| {
                if let Some(editor) = app.editor_mut().filter(|e| e.id == id) {
                    editor.done(done);
                    app.invalidate();
                }
            })));
        });
        self.mode = Mode::Edit(Box::new(Editor {
            id,
            path,
            picture,
            history: History::new(start.clone()),
            start,
            tab: Tab::Crop,
            tool: Tool::Pen,
            ink: 0,
            widths: [4.0, 18.0],
            aspect: Aspect::Free,
            upright: height > width,
            comparing: false,
            scroll: 0.0,
            previewer,
            requested: None,
            preview: None,
            sampled: None,
            samples: Vec::new(),
        }));
        self.focus = None;
        self.invalidate();
    }

    /// Back to viewing without asking.
    pub(super) fn leave_mode(&mut self) {
        self.leave_text();
        if self.editor().is_some() {
            self.mode = Mode::View;
            self.focus = None;
            self.drag = Drag::None;
            self.settle_view();
        }
    }

    /// Goes on with `then` once edits are saved or given up, or right away if there are none.
    pub(super) fn after_editing(&mut self, then: Then) {
        if !self.editor().is_some_and(Editor::is_changed) {
            self.leave_mode();
            return then(self);
        }
        let body = "The original file stays as it is unless you save over it.".into();
        self.question(
            "Save your changes?",
            body,
            &["Save as copy", "Discard", "Keep editing"],
            move |app, button| match button {
                0 => app.save_copy(then),
                1 => {
                    app.leave_mode();
                    then(app);
                }
                _ => {}
            },
        );
    }

    pub(super) fn run_edit_command(&mut self, command: Command) {
        match command {
            Command::Cancel | Command::Back => return self.after_editing(Box::new(|_| {})),
            Command::SaveEdits => return self.save_edits(),
            Command::SaveCopy | Command::SaveAs => return self.save_copy(Box::new(|_| {})),
            Command::AspectMenu => {
                let items = Aspect::ALL
                    .map(|a| Item::new(Action::Aspect(a), a.label()))
                    .into();
                return self.open_menu(items, Action::Do(command), Anchor::Above);
            }
            _ => {}
        }
        let Some(editor) = self.editor_mut() else {
            return;
        };
        match command {
            Command::Undo => editor.history.undo(),
            Command::Redo => editor.history.redo(),
            Command::Compare => editor.comparing = !editor.comparing,
            Command::ResetEdits => {
                editor.history.now = editor.start.clone();
                editor.history.commit();
            }
            Command::ResetAdjustments => {
                editor.history.now.adjust = Adjust::default();
                editor.history.commit();
            }
            Command::TabCrop => editor.open_tab(Tab::Crop),
            Command::TabAdjust => editor.open_tab(Tab::Adjust),
            Command::TabFilter => editor.open_tab(Tab::Filter),
            Command::TabMarkup => editor.open_tab(Tab::Markup),
            Command::RotateRight => editor.turn(true),
            Command::RotateLeft => editor.turn(false),
            Command::FlipH => editor.flip(true),
            Command::FlipV => editor.flip(false),
            Command::SwapAspect => {
                editor.upright = !editor.upright;
                editor.apply_aspect();
            }
            Command::Pen => editor.tool = Tool::Pen,
            Command::Highlighter => editor.tool = Tool::Highlighter,
            Command::Eraser => editor.tool = Tool::Eraser,
            _ => {}
        }
    }

    pub(super) fn is_edit_command_usable(&self, command: Command) -> bool {
        let Some(editor) = self.editor() else {
            return false;
        };
        match command {
            Command::Undo => editor.history.can_undo(),
            Command::Redo => editor.history.can_redo(),
            Command::ResetEdits | Command::Compare | Command::SaveEdits => editor.is_changed(),
            Command::ResetAdjustments => editor.history.now.adjust != Adjust::default(),
            Command::SwapAspect => !matches!(editor.aspect, Aspect::Free | Aspect::Square),
            _ => true,
        }
    }

    pub(super) fn set_aspect(&mut self, aspect: Aspect) {
        self.editor_mut()
            .into_iter()
            .for_each(|e| e.set_aspect(aspect));
    }

    pub(super) fn set_filter(&mut self, filter: Filter) {
        if let Some(editor) = self.editor_mut() {
            editor.history.now.filter = filter;
            editor.history.commit();
        }
    }

    pub(super) fn set_ink(&mut self, ink: usize) {
        if let Some(editor) = self.editor_mut() {
            editor.ink = ink;
            if editor.tool == Tool::Eraser {
                editor.tool = Tool::Pen;
            }
        }
    }

    /// `position` is a fraction of the track.
    pub(super) fn set_edit_dial(&mut self, dial: Dial, position: f32) {
        let (low, high, _) = Editor::range(dial);
        self.editor_mut()
            .into_iter()
            .for_each(|e| e.set_dial(dial, low + (high - low) * position));
    }

    pub(super) fn nudge_edit_dial(&mut self, dial: Dial, steps: f32) {
        if let Some(editor) = self.editor_mut() {
            let step = if dial == Dial::Straighten { 0.1 } else { 1.0 };
            editor.set_dial(dial, editor.dial(dial) + steps * step);
            editor.history.commit();
        }
    }

    pub(super) fn reset_edit_dial(&mut self, dial: Dial) {
        if dial != Dial::Width
            && let Some(editor) = self.editor_mut()
        {
            editor.set_dial(dial, 0.0);
            editor.history.commit();
        }
    }

    pub(super) fn commit_edit(&mut self) {
        self.editor_mut()
            .into_iter()
            .for_each(|e| e.history.commit());
    }

    pub(super) fn scroll_edit_panel(&mut self, by: f32) {
        let layout = self.layout();
        if let Some(editor) = self.editor_mut() {
            editor.scroll = (editor.scroll + by).clamp(0.0, scroll_range(&layout, editor.tab));
            self.invalidate();
        }
    }

    pub(super) fn refresh_preview(&mut self, stage: Rect) {
        let scale = self.scale();
        self.editor_mut()
            .into_iter()
            .for_each(|e| e.refresh(stage, scale));
    }

    pub(super) fn edit_place(&self) -> Option<Place> {
        self.editor()?
            .shown(self.layout().stage, self.scale())
            .map(|(.., place)| place)
    }

    pub(super) fn crop_handle_at(&self, at: (f32, f32)) -> Option<Handle> {
        let editor = self.editor().filter(|e| e.tab == Tab::Crop)?;
        editor.handle_at(self.edit_place()?, at)
    }

    pub(super) fn is_marking_up(&self) -> bool {
        self.hover == super::Hit::Stage && self.editor().is_some_and(|e| e.tab == Tab::Markup)
    }

    pub(super) fn press_edit(&mut self, at: (f32, f32)) {
        // Changes made while the picture is written would be missing from the file.
        if self.busy.is_some() {
            return;
        }
        let Some(place) = self.edit_place() else {
            return;
        };
        let Some(editor) = self.editor_mut() else {
            return;
        };
        self.drag = match editor.tab {
            Tab::Crop => match editor.handle_at(place, at) {
                Some(handle) => Drag::Crop {
                    handle,
                    start: editor.crop_rect(&editor.history.now),
                    from: at,
                },
                None => return,
            },
            Tab::Markup if editor.tool == Tool::Eraser => {
                editor.erase(place, at);
                Drag::Erase
            }
            Tab::Markup => {
                editor.begin_stroke(place, at);
                Drag::Stroke
            }
            Tab::Adjust | Tab::Filter => return,
        };
    }

    pub(super) fn drag_edit(&mut self, drag: Drag, at: (f32, f32)) {
        let Some(place) = self.edit_place() else {
            return;
        };
        let Some(editor) = self.editor_mut() else {
            return;
        };
        match drag {
            Drag::Crop {
                handle,
                start,
                from,
            } => editor.drag_crop(place, handle, start, from, at),
            Drag::Stroke => editor.extend_stroke(place, at),
            Drag::Erase => editor.erase(place, at),
            _ => {}
        }
        self.invalidate();
    }
}

impl Editor {
    fn open_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.scroll = 0.0;
    }

    pub fn filter(&self) -> Filter {
        self.history.now.filter
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_eraser_takes_strokes_it_touches() {
        let stroke = Stroke {
            points: vec![[0.0, 0.0], [100.0, 0.0]],
            width: 10.0,
            color: [0; 4],
        };
        assert!(touches(&stroke, 50.0, 6.0, 2.0));
        assert!(!touches(&stroke, 50.0, 8.0, 2.0));
        assert!(!touches(&stroke, 110.0, 0.0, 2.0));
        let dot = Stroke {
            points: vec![[5.0, 5.0]],
            ..stroke
        };
        assert!(touches(&dot, 9.0, 5.0, 0.0) && !touches(&dot, 20.0, 5.0, 0.0));
    }
}
