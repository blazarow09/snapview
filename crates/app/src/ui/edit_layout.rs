//! Where everything goes in edit mode.

use super::control::{Action, Control, Dial, KNOB, Look, NAMED_SLIDER};
use super::layout::Layout;
use super::tokens::{BAR, BUTTON, CONTROL, GAP, GROUP, SWATCH};
use crate::command::Command;
use crate::editing::{ADJUSTMENTS, FILTERS, INKS};
use crate::gfx::Rect;

const PANEL: f32 = 280.0;
const TILE: (f32, f32) = (92.0, 88.0);
const STRIP: f32 = TILE.1 + 2.0 * 8.0;
const TAB: f32 = 76.0;
const ROW: f32 = NAMED_SLIDER + 4.0;
/// From the edge of the adjustments to their text and tracks.
const INSET: f32 = 20.0;
const HEADING: f32 = 28.0;

/// The adjustments by what they change, as places in `ADJUSTMENTS`.
const GROUPS: [(&str, &[usize]); 3] = [
    ("Light", &[0, 1, 2, 3, 4]),
    ("Color", &[6, 7, 8]),
    ("Detail", &[9, 5]),
];

/// Height of everything in the panel of adjustments.
pub fn adjustments_height() -> f32 {
    let groups = GROUPS.len() as f32 * (HEADING + GROUP);
    GROUP + groups + ADJUSTMENTS.len() as f32 * ROW + CONTROL + GROUP
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Crop,
    Adjust,
    Filter,
    Markup,
}

/// How far the adjustments or filters can be scrolled.
pub fn scroll_range(layout: &Layout, tab: Tab) -> f32 {
    let area = layout.panel.unwrap_or_default();
    match tab {
        Tab::Adjust => (adjustments_height() - area.h).max(0.0),
        Tab::Filter => (FILTERS.len() as f32 * TILE.0 + 2.0 * GROUP - area.w).max(0.0),
        Tab::Crop | Tab::Markup => 0.0,
    }
}

pub fn editing(width: f32, height: f32, tab: Tab, scroll: f32) -> Layout {
    use Command::*;
    let mut l = Layout::default();
    let y = (BAR - BUTTON.1) / 2.0;
    l.top = Some(Rect::new(0.0, 0.0, width, 2.0 * BAR));
    // The others also have keys, and Undo gets back to the start.
    let tools: &[Command] = if width < 560.0 {
        &[Undo, Redo]
    } else {
        &[Undo, Redo, Compare, ResetEdits]
    };
    let after = l.row(GROUP - 8.0, y, tools);
    let mut right = l.place_window_buttons(width) - 8.0;
    for (command, w, look) in [
        (Cancel, 76.0, Look::Button),
        (SaveMenu, 92.0, Look::PrimaryMenu),
    ] {
        right -= w;
        let rect = Rect::new(right, (BAR - CONTROL) / 2.0, w, CONTROL);
        l.controls
            .push(Control::new(Action::Do(command), rect, look));
        right -= 2.0 * GAP;
    }
    l.title = Rect::new(after + 8.0, 0.0, (right - after - 16.0).max(0.0), BAR);
    if l.title.w < 80.0 {
        l.title.w = 0.0;
    }

    let mut x = ((width - 4.0 * TAB) / 2.0).round();
    for command in [TabCrop, TabAdjust, TabFilter, TabMarkup] {
        l.controls.push(Control::new(
            Action::Do(command),
            Rect::new(x, BAR, TAB, BAR - 4.0),
            Look::Tab,
        ));
        x += TAB;
    }

    let top = 2.0 * BAR;
    let mut stage = Rect::new(0.0, top, width, (height - top).max(1.0));
    match tab {
        Tab::Crop | Tab::Markup => {
            let bar = Rect::new(0.0, height - BAR - 8.0, width, BAR + 8.0);
            stage.h = (bar.y - top).max(1.0);
            l.panel = Some(bar);
            if tab == Tab::Crop {
                l.place_crop(bar)
            } else {
                l.place_markup(bar)
            }
        }
        Tab::Filter => {
            let bar = Rect::new(0.0, height - STRIP, width, STRIP);
            stage.h = (bar.y - top).max(1.0);
            l.panel = Some(bar);
            let whole = FILTERS.len() as f32 * TILE.0;
            let start = ((width - whole) / 2.0).round().max(GROUP) - scroll;
            for (i, &(_, filter)) in FILTERS.iter().enumerate() {
                let rect = Rect::new(
                    start + i as f32 * TILE.0 + 4.0,
                    bar.y + 8.0,
                    TILE.0 - 8.0,
                    TILE.1,
                );
                l.add_clipped(Control::new(Action::Filter(filter), rect, Look::Tile), bar);
            }
        }
        Tab::Adjust => {
            stage.w = (width - PANEL).max(1.0);
            let panel = Rect::new(stage.w, top, PANEL, stage.h);
            l.panel = Some(panel);
            let row = |y: f32, h: f32| Rect::new(panel.x + INSET, y, PANEL - 2.0 * INSET, h);
            let mut y = panel.y + GROUP - scroll;
            for (name, adjustments) in GROUPS {
                l.headings.push((name, row(y, 20.0)));
                y += HEADING;
                for &i in adjustments {
                    // The track ends where the text does, and the knob reaches over it.
                    let rect = row(y, NAMED_SLIDER).inset(-KNOB, 0.0);
                    l.add_clipped(
                        Control::new(Action::Slide(Dial::Adjust(i)), rect, Look::NamedSlider),
                        panel,
                    );
                    y += ROW;
                }
                y += GROUP;
            }
            let rect = row(y, CONTROL);
            l.add_clipped(
                Control::new(Action::Do(ResetAdjustments), rect, Look::Button),
                panel,
            );
        }
    }
    l.stage = stage;
    l
}

impl Layout {
    /// Icon buttons from `x` on. Returns where the last one ends.
    fn row(&mut self, mut x: f32, y: f32, commands: &[Command]) -> f32 {
        for &command in commands {
            self.add(command, Rect::new(x, y, BUTTON.0, BUTTON.1), Look::Icon);
            x += BUTTON.0 + GAP;
        }
        x - GAP
    }

    fn add_clipped(&mut self, control: Control, clip: Rect) {
        let r = control.rect;
        if r.x < clip.right() && r.right() > clip.x && r.y < clip.bottom() && r.bottom() > clip.y {
            self.controls.push(Control {
                clip: Some(clip),
                ..control
            });
        }
    }

    fn place_crop(&mut self, bar: Rect) {
        use Command::*;
        const ASPECT: f32 = 84.0;
        let buttons = 5.0 * BUTTON.0 + ASPECT + 3.0 * GAP + 3.0 * GROUP;
        let slider = (bar.w - buttons - 2.0 * GROUP).clamp(60.0, 320.0);
        let y = bar.y + (bar.h - BUTTON.1) / 2.0;
        let x = ((bar.w - buttons - slider) / 2.0).round();
        let x = self.row(x, y, &[RotateLeft, RotateRight]) + GROUP;
        let rect = Rect::new(
            x,
            bar.y + (bar.h - NAMED_SLIDER) / 2.0,
            slider,
            NAMED_SLIDER,
        );
        self.controls.push(Control::new(
            Action::Slide(Dial::Straighten),
            rect,
            Look::NamedSlider,
        ));
        let x = self.row(x + slider + GROUP, y, &[FlipH, FlipV]) + GROUP;
        self.add(
            AspectMenu,
            Rect::new(x, y, ASPECT, BUTTON.1),
            Look::DropDown,
        );
        self.row(x + ASPECT + GAP, y, &[SwapAspect]);
    }

    fn place_markup(&mut self, bar: Rect) {
        use Command::*;
        const TOOLS: f32 = 3.0 * (BUTTON.0 + GAP) - GAP;
        let inks = INKS.len() as f32 * SWATCH;
        let slider = (bar.w - TOOLS - inks - 4.0 * GROUP).clamp(60.0, 180.0);
        let y = bar.y + (bar.h - BUTTON.1) / 2.0;
        let x = ((bar.w - TOOLS - inks - slider - 2.0 * GROUP) / 2.0).round();
        let mut x = self.row(x, y, &[Pen, Highlighter, Eraser]) + GROUP;
        for i in 0..INKS.len() {
            let rect = Rect::new(x, bar.y + (bar.h - SWATCH) / 2.0, SWATCH, SWATCH);
            self.controls
                .push(Control::new(Action::Ink(i), rect, Look::Swatch));
            x += SWATCH;
        }
        let rect = Rect::new(
            x + GROUP,
            bar.y + (bar.h - NAMED_SLIDER) / 2.0,
            slider,
            NAMED_SLIDER,
        );
        self.controls.push(Control::new(
            Action::Slide(Dial::Width),
            rect,
            Look::NamedSlider,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_fits_and_nothing_overlaps() {
        for width in (504..2600).step_by(13) {
            for tab in [Tab::Crop, Tab::Adjust, Tab::Filter, Tab::Markup] {
                let l = editing(width as f32, 380.0, tab, 0.0);
                for (i, a) in l.controls.iter().enumerate() {
                    let r = a.rect;
                    let inside = r.x >= 0.0 && r.right() <= width as f32 && r.bottom() <= 380.0;
                    assert!(inside || a.clip.is_some(), "{a:?} at {width}");
                    for b in &l.controls[i + 1..] {
                        let o = b.rect;
                        let apart = r.x >= o.right()
                            || o.x >= r.right()
                            || r.y >= o.bottom()
                            || o.y >= r.bottom();
                        assert!(apart || a.clip.is_some(), "{a:?} {b:?} at {width}");
                    }
                }
            }
        }
    }

    #[test]
    fn every_adjustment_is_in_one_group() {
        let mut all: Vec<usize> = GROUPS.iter().flat_map(|g| g.1).copied().collect();
        all.sort();
        assert!(all.into_iter().eq(0..ADJUSTMENTS.len()));
    }

    #[test]
    fn scrolling_reaches_the_last_control() {
        for (tab, last) in [
            (Tab::Adjust, Action::Do(Command::ResetAdjustments)),
            (Tab::Filter, Action::Filter(FILTERS[10].1)),
        ] {
            let range = scroll_range(&editing(600.0, 500.0, tab, 0.0), tab);
            assert!(range > 0.0);
            let l = editing(600.0, 500.0, tab, range);
            let end = l.controls.iter().find(|c| c.action == last).unwrap();
            let panel = l.panel.unwrap();
            assert!(end.rect.right() <= panel.right() && end.rect.bottom() <= panel.bottom());
        }
    }
}
