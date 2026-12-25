//! Flyout menus.

use super::control::Action;
use super::tokens::{FLYOUT_SCALE, RADIUS, RADIUS_FLYOUT};
use crate::command::Command::{self, *};
use crate::gfx::{Align, Fonts, Image, Painter, Rect, Text};

const ROW: f32 = 34.0;
const SEPARATOR: f32 = 9.0;
const PADDING: f32 = 4.0;
/// Room for a check mark or icon on the left of the text, or only air in menus without them.
const MARK_INSET: f32 = 40.0;
const TEXT_INSET: f32 = 12.0;
/// From the text to the right edge.
const AIR: f32 = 12.0;
/// Menus begin where the bar of their button ends.
const FROM_BUTTON: f32 = 8.0;

/// Commands in groups, which are drawn with a line between them.
pub type Groups = &'static [&'static [Command]];

pub const MORE: Groups = &[
    &[Open, OpenWith, SaveAs, Print, Share],
    &[Copy, CopyPath, ShowInExplorer],
    &[RotateLeft, Resize, Slideshow],
    &[SetBackground, SetLockScreen, SetDefault],
    &[Properties],
];

pub const CONTEXT: Groups = &[
    &[Copy, ScanText],
    &[Edit, RotateRight, Fullscreen, Info],
    &[OpenWith, CopyPath, ShowInExplorer],
    &[Print, Delete, Properties],
];

/// For a file that cannot be shown.
pub const CONTEXT_FAILED: Groups = &[&[OpenWith, CopyPath, ShowInExplorer], &[Delete, Properties]];

pub const TEXT: Groups = &[&[CopyText, SelectAll, CopyAllText]];

pub const ZOOM: Groups = &[
    &[ZoomToFit],
    &[Zoom25, Zoom50, Zoom100, Zoom200, Zoom400, Zoom800],
];

pub const SAVE: Groups = &[&[SaveCopy, SaveEdits], &[Copy]];

pub struct Item {
    /// None for a line between groups.
    pub action: Option<Action>,
    pub label: String,
    pub keys: &'static str,
    pub icon: Option<Image>,
}

impl Item {
    pub const LINE: Item = Item {
        action: None,
        label: String::new(),
        keys: "",
        icon: None,
    };

    pub fn new(action: Action, label: impl Into<String>) -> Self {
        Self {
            action: Some(action),
            label: label.into(),
            keys: "",
            icon: None,
        }
    }

    /// Whether there is something in front of the label, or can be.
    fn has_mark(&self) -> bool {
        let choice = match self.action {
            Some(Action::Do(command)) => ZOOM.iter().any(|group| group.contains(&command)),
            Some(Action::Aspect(_)) => true,
            _ => false,
        };
        choice || self.icon.is_some()
    }
}

impl From<Command> for Item {
    fn from(command: Command) -> Self {
        let (label, keys) = command.label();
        Self {
            keys,
            ..Self::new(Action::Do(command), label)
        }
    }
}

pub fn items(groups: Groups) -> Vec<Item> {
    let mut items = Vec::new();
    for group in groups {
        if !items.is_empty() {
            items.push(Item::LINE);
        }
        items.extend(group.iter().copied().map(Item::from));
    }
    items
}

/// Where a menu grows from.
pub enum Anchor {
    Below(Rect),
    Above(Rect),
    At(f32, f32),
}

pub struct Menu {
    items: Vec<Item>,
    pub rect: Rect,
    /// The point it grows from.
    origin: (f32, f32),
    /// What rows are scaled down by to fit.
    squeeze: f32,
    /// Where the labels start.
    inset: f32,
    /// Set by the pointer and by the arrow keys.
    pub selected: Option<usize>,
}

impl Menu {
    pub fn new(items: Vec<Item>, anchor: Anchor, window: (f32, f32), fonts: &Fonts) -> Self {
        let text_width = |item: &Item| {
            let keys = if item.keys.is_empty() {
                0.0
            } else {
                fonts.measure(item.keys, Text::Caption, 1000.0).0 + 32.0
            };
            fonts.measure(&item.label, Text::Body, 1000.0).0 + keys
        };
        let widest = items.iter().map(text_width).fold(100.0, f32::max);
        let inset = if items.iter().any(Item::has_mark) {
            MARK_INSET
        } else {
            TEXT_INSET
        };
        let width = widest.min(window.0 / 2.0) + inset + AIR + 2.0 * PADDING;
        // Rows get lower where a small window has no room for all of them.
        let rows = items.iter().map(item_height).sum::<f32>();
        let squeeze = ((window.1 - 2.0 * MARGIN - 2.0 * PADDING) / rows).min(1.0);
        let height = rows * squeeze + 2.0 * PADDING;
        let origin = match anchor {
            Anchor::Below(r) => (r.x + r.w / 2.0, r.bottom()),
            Anchor::Above(r) => (r.x + r.w / 2.0, r.y),
            Anchor::At(x, y) => (x, y),
        };
        let (x, y) = match anchor {
            Anchor::Below(r) => (r.x, r.bottom() + FROM_BUTTON),
            Anchor::Above(r) => (r.x + (r.w - width) / 2.0, r.y - height - FROM_BUTTON),
            Anchor::At(x, y) => (x, y),
        };
        let keep_in = |at: f32, size: f32, room: f32| at.min(room - size - MARGIN).max(MARGIN);
        let rect = Rect::new(
            keep_in(x, width, window.0),
            keep_in(y, height, window.1),
            width,
            height,
        );
        Self {
            items,
            rect,
            origin,
            squeeze,
            inset,
            selected: None,
        }
    }

    pub fn rows(&self) -> impl Iterator<Item = (usize, &Item, Rect)> {
        let inner = self.rect.inset(PADDING, PADDING);
        let mut y = inner.y;
        self.items.iter().enumerate().map(move |(i, item)| {
            let row = Rect::new(inner.x, y, inner.w, item_height(item) * self.squeeze);
            y += row.h;
            (i, item, row)
        })
    }

    pub fn item_at(&self, x: f32, y: f32) -> Option<usize> {
        self.rows()
            .find(|(_, item, row)| item.action.is_some() && row.contains(x, y))
            .map(|(i, ..)| i)
    }

    pub fn action(&self, index: usize) -> Option<Action> {
        self.items.get(index)?.action
    }

    /// Moves the selection to the next item that is `usable`, wrapping around.
    pub fn step(&mut self, forward: bool, usable: impl Fn(Action) -> bool) {
        let count = self.items.len();
        let start = self.selected.unwrap_or(if forward { count - 1 } else { 0 });
        self.selected = (1..=count)
            .map(|step| if forward { start + step } else { start + count - step } % count)
            .find(|&at| self.action(at).is_some_and(&usable))
            .or(self.selected);
    }

    /// `shown` goes from 0 to 1 as the menu opens. `state` tells whether an item can be used and is ticked.
    pub fn draw(&self, p: &Painter, shown: f32, state: impl Fn(Action) -> (bool, bool)) {
        let scale = FLYOUT_SCALE + (1.0 - FLYOUT_SCALE) * shown;
        p.faded(shown, scale, self.origin, || {
            p.card(self.rect, RADIUS_FLYOUT);
            for (i, item, row) in self.rows() {
                let Some(action) = item.action else {
                    p.fill(
                        Rect::new(row.x, row.y + (row.h / 2.0).floor(), row.w, 1.0),
                        p.theme.divider,
                    );
                    continue;
                };
                let (enabled, ticked) = state(action);
                let selected = enabled && self.selected == Some(i);
                if selected {
                    p.fill_round(row, RADIUS, p.theme.hover);
                }
                let (color, dim) = match (enabled, selected && p.theme.contrast) {
                    (false, _) => (p.theme.text_disabled, p.theme.text_disabled),
                    (true, true) => (p.theme.on_hover, p.theme.on_hover),
                    (true, false) => (p.theme.text, p.theme.text_dim),
                };
                let slot = Rect {
                    w: MARK_INSET,
                    ..row
                };
                match &item.icon {
                    Some(icon) => p.image(
                        icon,
                        slot.inset((slot.w - 16.0) / 2.0, (slot.h - 16.0) / 2.0),
                    ),
                    None if ticked => p.icon('\u{e73e}', slot, Text::Icon, color),
                    None => {}
                }
                let label = Rect::new(row.x + self.inset, row.y, row.w - self.inset - AIR, row.h);
                p.text(&item.label, label, Text::Body, Align::Left, color);
                p.text(item.keys, label, Text::Caption, Align::Right, dim);
            }
        });
    }
}

/// Least distance to the edges of the window.
const MARGIN: f32 = 8.0;

fn item_height(item: &Item) -> f32 {
    if item.action.is_some() {
        ROW
    } else {
        SEPARATOR
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(at: f32) -> Menu {
        Menu {
            items: items(ZOOM),
            rect: Rect::new(at, at, 200.0, 300.0),
            origin: (at, at),
            squeeze: 1.0,
            inset: MARK_INSET,
            selected: None,
        }
    }

    #[test]
    fn keyboard_selection_skips_what_cannot_be_used_and_wraps() {
        let mut menu = menu(0.0);
        let usable = |action| action != Action::Do(Zoom25);
        let mut step = |forward| {
            menu.step(forward, usable);
            menu.selected
        };
        assert_eq!(step(true), Some(0));
        assert_eq!(step(true), Some(3));
        assert_eq!(step(false), Some(0));
        assert_eq!(step(false), Some(7));
        menu.step(true, |_| false);
        assert_eq!(menu.selected, Some(7));
    }

    #[test]
    fn rows_are_found_by_position() {
        let menu = menu(10.0);
        assert_eq!(menu.item_at(20.0, 20.0), Some(0));
        assert_eq!(menu.item_at(20.0, 14.0 + ROW + 2.0), None);
        assert_eq!(menu.item_at(20.0, 14.0 + ROW + SEPARATOR + 2.0), Some(2));
        assert_eq!(menu.item_at(500.0, 20.0), None);
    }
}
