//! What screen readers and other tools are told is in the window.

use super::App;
use crate::editing::FILTERS;
use crate::gfx::Rect;
use crate::ui::control::{Action, Dial, Look};
use windows::Win32::UI::Accessibility::*;

/// Finds something in the window again after everything around it has changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Control(Action),
    MenuItem(usize),
    /// Text that cannot be pressed.
    Text(&'static str),
}

pub struct Node {
    pub key: Key,
    pub role: UIA_CONTROLTYPE_ID,
    pub name: String,
    pub enabled: bool,
    /// Switched on or chosen.
    pub active: bool,
    /// In window pixels.
    pub rect: Rect,
}

impl App {
    /// In reading order. A menu or dialog keeps everything else out of reach.
    pub fn nodes(&self) -> Vec<Node> {
        let mut nodes = Vec::new();
        let scale = self.scale();
        let mut add = |key, role, name, action: Option<Action>, r: Rect| {
            nodes.push(Node {
                key,
                role,
                name,
                enabled: action.is_none_or(|a| self.is_usable(a)),
                active: action.is_some_and(|a| self.is_active(a)),
                rect: Rect::new(r.x * scale, r.y * scale, r.w * scale, r.h * scale),
            })
        };
        if let Some(menu) = &self.menu {
            for (i, item, rect) in menu.rows().filter(|(_, item, _)| item.action.is_some()) {
                let (key, name) = (Key::MenuItem(i), item.label.clone());
                add(key, UIA_MenuItemControlTypeId, name, item.action, rect);
            }
            return nodes;
        }
        let layout = self.layout();
        let mut text = |what, text: String, rect| {
            add(Key::Text(what), UIA_TextControlTypeId, text, None, rect);
        };
        if let Some((question, placed)) = self.question.as_ref().zip(layout.dialog.as_ref()) {
            let dialog = &question.dialog;
            let words = format!("{} {}", dialog.title, dialog.body);
            text("dialog", words, placed.card);
        } else {
            if let Some((_, title, detail)) = self.message() {
                text("message", format!("{title}. {detail}"), layout.stage);
            }
            if let Some(card) = &layout.card {
                text("card", self.card_text(), card.rect);
            }
        }
        for control in layout.reachable() {
            let role = match control.look {
                Look::Link => UIA_HyperlinkControlTypeId,
                Look::Slider | Look::NamedSlider => UIA_SliderControlTypeId,
                Look::Field => UIA_EditControlTypeId,
                _ => UIA_ButtonControlTypeId,
            };
            let action = control.action;
            let (key, name) = (Key::Control(action), self.spoken_name(action));
            add(key, role, name, Some(action), control.rect);
        }
        nodes
    }

    /// What it does, and what it is set to.
    fn spoken_name(&self, action: Action) -> String {
        let (name, value) = match action {
            Action::Do(command) => {
                let label = self.label(action);
                let value = if label == command.label().0 {
                    String::new()
                } else {
                    label
                };
                (self.name_and_keys(command).0, value)
            }
            Action::Slide(Dial::Zoom) => ("Zoom", String::new()),
            Action::Slide(dial) => self
                .editor()
                .map_or_else(Default::default, |e| e.dial_text(dial)),
            Action::Filter(filter) => {
                let name = FILTERS.iter().find(|f| f.1 == filter).map_or("", |f| f.0);
                (name, String::new())
            }
            Action::Field(i) => (["Width", "Height"][i], self.label(action)),
            _ => return self.label(action),
        };
        if value.is_empty() {
            name.into()
        } else {
            format!("{name}, {value}")
        }
    }

    pub fn focused_key(&self) -> Option<Key> {
        match &self.menu {
            Some(menu) => menu.selected.map(Key::MenuItem),
            None => self.focus.map(Key::Control),
        }
    }

    pub fn invoke(&mut self, key: Key) {
        // It may be about something that a dialog has covered since.
        if !self.nodes().iter().any(|n| n.key == key) {
            return;
        }
        match key {
            Key::Control(action) => self.perform(action),
            Key::MenuItem(index) => self.run_menu_item(index),
            Key::Text(_) => {}
        }
    }
}
