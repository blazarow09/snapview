//! Mouse, touchpad, touch and keyboard. Positions come in window pixels.

use super::{App, Content, Drag, Hit, Mode, Timer};
use crate::command::Command;
use crate::editing::crop::Handle;
use crate::theme::Theme;
use crate::ui::control::{Action, Control, Dial, Look};
use crate::ui::layout::{self, THUMB_PITCH};
use crate::ui::menu::{self, Anchor};
use crate::ui::tokens;
use std::time::Duration;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const WHEEL_NOTCH: f64 = 120.0;

/// What a point is to the window manager.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FramePart {
    Client,
    /// Moves the window.
    Caption,
    /// Shows the snap layouts.
    MaximizeButton,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cursor {
    Hidden,
    Text,
    Draw,
    Move,
    ResizeH,
    ResizeV,
    ResizeDown,
    ResizeUp,
}

impl App {
    pub fn frame_part(&self, x: i32, y: i32) -> FramePart {
        let (x, y) = self.to_dips(x, y);
        if self.menu.as_ref().is_some_and(|m| m.rect.contains(x, y)) {
            return FramePart::Client;
        }
        let layout = self.layout();
        if !layout.top.is_some_and(|r| r.contains(x, y)) {
            return FramePart::Client;
        }
        match layout.control_at(x, y) {
            Some(Control {
                action: Action::Do(Command::Maximize),
                ..
            }) => FramePart::MaximizeButton,
            Some(_) => FramePart::Client,
            None => FramePart::Caption,
        }
    }

    fn to_dips(&self, x: i32, y: i32) -> (f32, f32) {
        (x as f32 / self.scale(), y as f32 / self.scale())
    }

    fn hit(&self, x: i32, y: i32) -> Hit {
        let (x, y) = self.to_dips(x, y);
        if let Some(menu) = &self.menu {
            return menu.item_at(x, y).map_or(Hit::Nothing, Hit::MenuItem);
        }
        let layout = self.layout();
        if let Some(control) = layout.control_at(x, y) {
            return Hit::Control(control.action);
        }
        if layout.is_covered(x, y) {
            return Hit::Nothing;
        }
        if let Some(strip) = layout.filmstrip.filter(|r| r.contains(x, y)) {
            return self
                .strip_range(strip)
                .find(|&i| layout::thumb_rect(strip, self.strip_offset, i).contains(x, y))
                .map_or(Hit::Nothing, Hit::Thumb);
        }
        // Fullscreen bars float over the stage.
        if layout.bottom.is_some_and(|r| r.contains(x, y)) || !layout.stage.contains(x, y) {
            return Hit::Nothing;
        }
        Hit::Stage
    }

    // --- Mouse --------------------------------------------------------------------------------

    pub fn pointer_moved(&mut self, x: i32, y: i32) {
        let at = self.to_dips(x, y);
        // Windows repeats the message without any movement when windows change.
        if self.pointer.replace(at) == Some(at) {
            return;
        }
        if self.fullscreen {
            self.wake();
        }
        match self.drag {
            Drag::Pan {
                x: from_x,
                y: from_y,
            } => {
                self.drag = Drag::Pan { x, y };
                if let Some(stage) = self.stage() {
                    self.view = stage.pan(self.view, (x - from_x) as f64, (y - from_y) as f64);
                }
                return self.invalidate();
            }
            Drag::Dial(dial) => return self.drag_dial(dial, at.0),
            Drag::Select { word, from } => return self.drag_text(word, from, at),
            Drag::Crop { .. } | Drag::Stroke | Drag::Erase => return self.drag_edit(self.drag, at),
            Drag::None => {}
        }
        let hit = self.hit(x, y);
        if hit != self.hover {
            self.hover = hit;
            let had_tooltip = self.tooltip.take().is_some();
            match (hit, &mut self.menu) {
                (Hit::MenuItem(i), Some(menu)) => menu.selected = Some(i),
                // The wait is only for the first of a row.
                (Hit::Control(_), None) if had_tooltip => self.show_tooltip(),
                (Hit::Control(_), None) => self.start_timer(Timer::Tooltip, tokens::TOOLTIP_DELAY),
                _ => {}
            }
            self.invalidate();
        }
    }

    /// For controls that do not say what they are.
    pub(super) fn show_tooltip(&mut self) {
        let Hit::Control(action) = self.hover else {
            return;
        };
        let look = self.layout().control(action).map(|c| c.look);
        let silent = [
            Look::Icon,
            Look::Caption,
            Look::DropDown,
            Look::EdgeArrow,
            Look::Swatch,
            // Its shortcut and its whole path are not on it.
            Look::IconLabel,
            Look::Link,
        ];
        if self.menu.is_none() && look.is_some_and(|l| silent.contains(&l)) {
            self.tooltip = Some(action);
        }
    }

    pub fn pointer_left(&mut self) {
        if crate::debug::ignore_mouse_leave() || self.drag != Drag::None {
            return;
        }
        self.pointer = None;
        self.hover = Hit::Nothing;
        self.pressed = Hit::Nothing;
        self.tooltip = None;
        self.invalidate();
    }

    /// Returns whether the mouse should be captured until the button is released.
    pub fn pointer_down(&mut self, x: i32, y: i32) -> bool {
        self.press_at(x, y, false)
    }

    fn press_at(&mut self, x: i32, y: i32, double: bool) -> bool {
        self.by_keyboard = false;
        self.pointer_moved(x, y);
        self.tooltip = None;
        self.focus = None;
        self.stop_timer(Timer::Tooltip);
        let at = self.to_dips(x, y);
        let hit = self.hit(x, y);
        self.pressed = hit;
        match hit {
            Hit::Nothing => self.close_menu(),
            Hit::Stage if self.editor().is_some() => self.press_edit(at),
            Hit::Stage => {
                if self.press_text(at, double) {
                } else if self.stage().is_some_and(|s| s.can_pan(self.view)) {
                    self.zoom_animation = None;
                    self.drag = Drag::Pan { x, y };
                } else {
                    self.press_beside_text(at);
                }
            }
            Hit::Control(action) if self.is_usable(action) => {
                self.last_pressed = Some(action);
                self.press.go(1.0, tokens::PRESS);
                match action {
                    Action::Slide(dial) => {
                        self.drag = Drag::Dial(dial);
                        self.drag_dial(dial, at.0);
                    }
                    Action::Do(command @ Command::Compare) => self.run(command),
                    Action::Field(field) => {
                        self.form().into_iter().for_each(|f| f.focus(field));
                    }
                    _ => {}
                }
            }
            Hit::Control(_) | Hit::Thumb(_) | Hit::MenuItem(_) => {}
        }
        self.invalidate();
        hit != Hit::Nothing
    }

    pub fn pointer_up(&mut self, x: i32, y: i32) {
        self.by_keyboard = false;
        self.end_drag();
        let pressed = std::mem::replace(&mut self.pressed, Hit::Nothing);
        self.invalidate();
        let compare = Action::Do(Command::Compare);
        if pressed == Hit::Control(compare) {
            return self.stop_comparing();
        }
        if self.hit(x, y) != pressed {
            return;
        }
        match pressed {
            Hit::Control(action) => self.perform(action),
            Hit::Thumb(index) => self.go_to(index),
            Hit::MenuItem(index) => self.run_menu_item(index),
            Hit::Nothing | Hit::Stage => {}
        }
    }

    pub(super) fn end_drag(&mut self) {
        self.press.go(0.0, tokens::PRESS);
        if std::mem::replace(&mut self.drag, Drag::None) != Drag::None {
            self.commit_edit();
        }
    }

    fn stop_comparing(&mut self) {
        self.editor_mut()
            .into_iter()
            .for_each(|e| e.comparing = false);
    }

    /// Ends a drag when the mouse was taken away.
    pub fn capture_lost(&mut self) {
        self.end_drag();
        if std::mem::replace(&mut self.pressed, Hit::Nothing) != Hit::Nothing {
            self.stop_comparing();
            self.invalidate();
        }
    }

    /// Returns whether the mouse should be captured until the button is released.
    pub fn double_clicked(&mut self, x: i32, y: i32) -> bool {
        match self.hit(x, y) {
            Hit::Stage if matches!(self.mode, Mode::View) && self.shown().is_some() => {
                self.by_keyboard = false;
                self.toggle_fit(Some((x, y)));
                false
            }
            Hit::Control(action @ Action::Slide(dial))
                if dial != Dial::Zoom && self.is_usable(action) =>
            {
                self.reset_edit_dial(dial);
                self.invalidate();
                false
            }
            _ => self.press_at(x, y, true),
        }
    }

    pub fn open_context_menu(&mut self, x: i32, y: i32) {
        self.by_keyboard = false;
        self.close_popups();
        if self.hit(x, y) != Hit::Stage || self.editor().is_some() {
            return;
        }
        let (x, y) = self.to_dips(x, y);
        let on_text = self.is_over_text((x, y)) || self.has_text_selected();
        let groups = match self.content {
            Content::Shown(_) if on_text => menu::TEXT,
            Content::Shown(_) => menu::CONTEXT,
            Content::Failed(..) => menu::CONTEXT_FAILED,
            Content::Empty | Content::Loading => return,
        };
        self.show_menu(menu::items(groups), Anchor::At(x, y));
    }

    pub fn close_popups(&mut self) {
        self.close_menu();
        if self.tooltip.take().is_some() {
            self.invalidate();
        }
    }

    /// Shows the bars and the pointer in fullscreen for a while.
    fn wake(&mut self) {
        if !self.awake {
            self.awake = true;
            self.invalidate();
        }
        self.start_timer(Timer::Idle, Duration::from_secs(2));
    }

    pub(super) fn fall_asleep(&mut self) {
        if self.menu.is_some() || self.question.is_some() || matches!(self.hover, Hit::Control(_)) {
            return self.wake();
        }
        self.awake = false;
        self.tooltip = None;
        if self.hides_pointer() {
            crate::window::hide_pointer();
        }
        self.invalidate();
    }

    pub fn hides_pointer(&self) -> bool {
        self.fullscreen && !self.awake && self.pointer.is_some()
    }

    /// None for the usual arrow.
    pub fn cursor(&self) -> Option<Cursor> {
        if self.hides_pointer() {
            return Some(Cursor::Hidden);
        }
        let at = self.pointer?;
        let handle = match self.drag {
            Drag::Select { .. } => return Some(Cursor::Text),
            Drag::Stroke | Drag::Erase => return Some(Cursor::Draw),
            Drag::Crop { handle, .. } => Some(handle),
            Drag::None if self.hover == Hit::Stage => self.crop_handle_at(at),
            _ => return None,
        };
        if let Some(Handle { x, y }) = handle {
            return Some(match x * y {
                1 => Cursor::ResizeDown,
                -1 => Cursor::ResizeUp,
                _ if x != 0 => Cursor::ResizeH,
                _ if y != 0 => Cursor::ResizeV,
                _ => Cursor::Move,
            });
        }
        if self.is_over_text(at) {
            return Some(Cursor::Text);
        }
        self.is_marking_up().then_some(Cursor::Draw)
    }

    // --- Wheel and gestures -------------------------------------------------------------------

    pub fn wheel(&mut self, delta: i32, x: i32, y: i32) {
        self.by_keyboard = false;
        self.close_popups();
        if self.question.is_some() {
            return;
        }
        let notches = delta as f64 / WHEEL_NOTCH;
        if self.editor().is_some() {
            return self.scroll_edit_panel(-notches as f32 * 60.0);
        }
        let (dip_x, dip_y) = self.to_dips(x, y);
        let layout = self.layout();
        if layout.filmstrip.is_some_and(|r| r.contains(dip_x, dip_y)) {
            return self.scroll_strip(-notches as f32 * 3.0 * THUMB_PITCH);
        }
        if layout.info.is_some_and(|r| r.contains(dip_x, dip_y)) {
            return self.scroll_info(&layout, -notches as f32 * 60.0);
        }
        let factor = super::ZOOM_STEP.powf(notches);
        if delta.unsigned_abs() as f64 >= WHEEL_NOTCH {
            self.zoom_by(factor, Some((x, y)));
        } else {
            // Touchpads send many small steps, which are smooth by themselves.
            self.zoom_now(self.view.zoom * factor, Some((x, y)));
        }
    }

    pub fn horizontal_wheel(&mut self, delta: i32) {
        self.pan_by(-delta as f64, 0.0);
    }

    pub fn pan_by(&mut self, dx: f64, dy: f64) {
        if self.editor().is_none()
            && let Some(stage) = self.stage()
            && stage.can_pan(self.view)
        {
            self.view = stage.pan(self.view, dx, dy);
            self.invalidate();
        }
    }

    pub fn pinch(&mut self, factor: f64, x: i32, y: i32) {
        if self.editor().is_none() {
            self.zoom_now(self.view.zoom * factor, Some((x, y)));
        }
    }

    fn scroll_strip(&mut self, by: f32) {
        let end = self.folder.entries.len().saturating_sub(1) as f32 * THUMB_PITCH;
        self.strip_target = (self.strip_target + by).clamp(0.0, end);
        self.last_frame = std::time::Instant::now();
        self.invalidate();
    }

    // --- Sliders ------------------------------------------------------------------------------

    fn drag_dial(&mut self, dial: Dial, x: f32) {
        let Some(control) = self.layout().control(Action::Slide(dial)) else {
            return;
        };
        let track = control.track();
        let position = ((x - track.x) / track.w).clamp(0.0, 1.0);
        if dial != Dial::Zoom {
            self.set_edit_dial(dial, position);
        } else if let Some(stage) = self.stage() {
            self.zoom_now(stage.zoom_from_slider(position as f64), None);
        }
        self.invalidate();
    }

    fn nudge_dial(&mut self, dial: Dial, steps: f32) {
        if !self.is_usable(Action::Slide(dial)) {
            return;
        }
        match dial {
            Dial::Zoom => self.zoom_by(super::ZOOM_STEP.powf(f64::from(steps)), None),
            _ => self.nudge_edit_dial(dial, steps),
        }
    }

    // --- Keyboard -----------------------------------------------------------------------------

    /// Returns whether the key meant something. `repeated` is for a key that is being held.
    pub fn key(
        &mut self,
        key: VIRTUAL_KEY,
        ctrl: bool,
        shift: bool,
        alt: bool,
        repeated: bool,
    ) -> bool {
        self.by_keyboard = true;
        if self.tooltip.take().is_some() {
            self.invalidate();
        }
        if self.menu.is_some() {
            return self.menu_key(key);
        }
        if alt {
            return self.shortcut(key, ctrl, shift, alt);
        }
        match (key, self.focus) {
            (VK_TAB, _) if !ctrl => self.move_focus(!shift),
            (VK_RETURN | VK_SPACE, Some(action)) if !ctrl => {
                if !repeated && self.is_usable(action) {
                    self.perform(action);
                }
            }
            (VK_LEFT | VK_DOWN, Some(Action::Slide(dial))) => {
                self.nudge_dial(dial, if shift { -10.0 } else { -1.0 })
            }
            (VK_RIGHT | VK_UP, Some(Action::Slide(dial))) => {
                self.nudge_dial(dial, if shift { 10.0 } else { 1.0 })
            }
            _ if self.question.is_some() => self.dialog_key(key),
            // One press is one file.
            (VK_DELETE, _) if repeated => {}
            _ => return self.shortcut(key, ctrl, shift, alt),
        }
        self.invalidate();
        true
    }

    fn shortcut(&mut self, key: VIRTUAL_KEY, ctrl: bool, shift: bool, alt: bool) -> bool {
        let command = Command::from_key(key, ctrl, shift, alt);
        command.into_iter().for_each(|c| self.run(c));
        command.is_some()
    }

    fn menu_key(&mut self, key: VIRTUAL_KEY) -> bool {
        let Some(mut menu) = self.menu.take() else {
            return false;
        };
        let chosen = menu.selected;
        if matches!(key, VK_UP | VK_DOWN | VK_TAB) {
            menu.step(key != VK_UP, |action| self.is_usable(action));
        }
        self.menu = Some(menu);
        match key {
            VK_UP | VK_DOWN | VK_TAB => {}
            VK_ESCAPE | VK_LMENU | VK_RMENU | VK_MENU => self.close_menu(),
            VK_RETURN | VK_SPACE => chosen.into_iter().for_each(|i| self.run_menu_item(i)),
            _ => return false,
        }
        self.invalidate();
        true
    }

    /// To the next usable control, or the one before it.
    fn move_focus(&mut self, forward: bool) {
        let layout = self.layout();
        let mut stops: Vec<Action> = layout
            .reachable()
            .iter()
            .map(|c| c.action)
            .filter(|&a| self.is_usable(a))
            .collect();
        if !forward {
            stops.reverse();
        }
        let at = self.focus.and_then(|f| stops.iter().position(|&a| a == f));
        self.focus = stops.get(at.map_or(0, |i| (i + 1) % stops.len())).copied();
        if let Some(Action::Field(field)) = self.focus {
            self.form().into_iter().for_each(|f| f.focus(field));
        }
    }

    pub(super) fn run_menu_item(&mut self, index: usize) {
        if let Some(action) = self.menu.as_ref().and_then(|m| m.action(index))
            && self.is_usable(action)
        {
            self.close_menu();
            self.perform(action);
        }
    }

    // --- System -------------------------------------------------------------------------------

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        self.invalidate();
    }
}
