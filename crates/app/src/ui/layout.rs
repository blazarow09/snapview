//! Where everything in the window goes, in DIPs. No drawing and no window handles, so that hit
//! testing and painting always agree.

use super::control::{Action, Control, Dial, Look};
use super::dialog;
use super::tokens::{BAR, BUTTON, CONTROL, GAP, GROUP, LABEL_INSET};
use crate::command::Command;
use crate::gfx::{Fonts, Rect, Text};

const FILMSTRIP: f32 = 84.0;
const INFO_WIDTH: f32 = 320.0;
const MARGIN: f32 = 6.0;
const CAPTION_WIDTH: f32 = 46.0;
const ZOOM_WIDTH: f32 = 76.0;
const SLIDER_WIDTH: f32 = 140.0;
const EDGE_ARROW: f32 = 40.0;
const FACTS_WIDTH: f32 = 240.0;
/// "Scan text" with its icon.
const SCAN_WIDTH: f32 = 108.0;
/// Windows at least this wide have room for the zoom slider next to "Scan text".
const WITH_SLIDER: f32 = 700.0;
/// Title and folder of the info panel, which do not scroll.
const INFO_HEAD: f32 = 52.0;
const INFO_FOOT: f32 = 52.0;
/// From the middle of the stage to the button of a message there.
pub const MESSAGE_BUTTON: f32 = 64.0;
pub const THUMB: f32 = 64.0;
pub const THUMB_PITCH: f32 = 70.0;

/// What decides the layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub width: f32,
    pub height: f32,
    pub filmstrip: bool,
    pub info: bool,
    pub fullscreen: bool,
    /// Bars and arrows are showing over a fullscreen image.
    pub overlay: bool,
    /// A file is open, even if it could not be shown.
    pub has_file: bool,
    /// The open file cannot be shown, but maybe by another app.
    pub offer_other_app: bool,
}

/// A message that floats over the bottom of the picture, with something to do about it.
pub struct Card {
    pub text: String,
    /// Shows that work is going on.
    pub busy: bool,
    pub buttons: Vec<(Command, Look)>,
}

#[derive(Clone, Debug, Default)]
pub struct PlacedCard {
    pub rect: Rect,
    pub text: Rect,
    /// Middle of the busy sign.
    pub busy: Option<(f32, f32)>,
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    /// The area the image is shown in.
    pub stage: Rect,
    pub top: Option<Rect>,
    pub title: Rect,
    pub bottom: Option<Rect>,
    /// Type, dimensions and size of the file.
    pub facts: Option<Rect>,
    pub filmstrip: Option<Rect>,
    pub info: Option<Rect>,
    /// The part of the info panel that scrolls.
    pub info_body: Rect,
    /// Edit mode's tools.
    pub panel: Option<Rect>,
    /// Names of groups in that panel, and the part of it they scroll in.
    pub headings: Vec<(&'static str, Rect)>,
    pub card: Option<PlacedCard>,
    /// Keeps everything else out of reach.
    pub dialog: Option<dialog::Placed>,
    /// In the order Tab goes through them.
    pub controls: Vec<Control>,
}

impl Layout {
    pub fn new(shape: Shape) -> Self {
        let Shape {
            width,
            height,
            fullscreen,
            overlay,
            has_file,
            ..
        } = shape;
        let mut layout = Self::default();
        let bars = !fullscreen || overlay;
        if !fullscreen {
            layout.place_top(width, has_file);
        }
        if bars && has_file {
            layout.place_bottom(width, height, fullscreen);
        }

        let top = layout.top.map_or(0.0, |r| r.h);
        // In fullscreen the bars float, so the image does not move when they come and go.
        let mut below = if fullscreen {
            0.0
        } else {
            layout.bottom.map_or(0.0, |r| r.h)
        };
        if shape.filmstrip && has_file && !fullscreen {
            layout.filmstrip = Some(Rect::new(0.0, height - below - FILMSTRIP, width, FILMSTRIP));
            below += FILMSTRIP;
        }
        let mut stage = Rect::new(0.0, top, width, (height - top - below).max(1.0));
        if shape.info && has_file && !fullscreen && width > INFO_WIDTH * 1.5 {
            stage.w -= INFO_WIDTH;
            let panel = Rect::new(stage.w, top, INFO_WIDTH, stage.h);
            layout.info = Some(panel);
            layout.info_body = Rect {
                y: panel.y + INFO_HEAD,
                h: (panel.h - INFO_HEAD - INFO_FOOT).max(0.0),
                ..panel
            };
            // The bottom bar would only repeat what the panel says.
            layout.facts = None;
            let folder = Rect::new(
                panel.x + 12.0,
                panel.bottom() - (INFO_FOOT + BUTTON.1) / 2.0,
                INFO_WIDTH - 24.0,
                BUTTON.1,
            );
            layout.add(Command::ShowInExplorer, folder, Look::Link);
        }
        layout.stage = stage;

        if !has_file {
            let rect = Rect::new(
                stage.x + stage.w / 2.0 - 70.0,
                stage.y + stage.h / 2.0 + MESSAGE_BUTTON,
                140.0,
                CONTROL,
            );
            layout.add(Command::Open, rect, Look::Primary);
        } else if bars {
            let y = stage.y + (stage.h - EDGE_ARROW) / 2.0;
            let left = Rect::new(stage.x + 12.0, y, EDGE_ARROW, EDGE_ARROW);
            let right = Rect::new(stage.right() - 12.0 - EDGE_ARROW, y, EDGE_ARROW, EDGE_ARROW);
            layout.add(Command::Previous, left, Look::EdgeArrow);
            layout.add(Command::Next, right, Look::EdgeArrow);
        }
        if has_file && shape.offer_other_app && !fullscreen {
            let rect = Rect::new(
                stage.x + stage.w / 2.0 - 90.0,
                stage.y + stage.h / 2.0 + MESSAGE_BUTTON,
                180.0,
                CONTROL,
            );
            layout.add(Command::ChooseApp, rect, Look::Button);
        }
        layout
    }

    pub(super) fn add(&mut self, command: Command, rect: Rect, look: Look) {
        self.controls
            .push(Control::new(Action::Do(command), rect, look));
    }

    fn place_top(&mut self, width: f32, has_file: bool) {
        use Command::*;
        self.top = Some(Rect::new(0.0, 0.0, width, BAR));
        let mut x = MARGIN;
        // The rest are also in the menu, so they make room for the file name.
        let narrow = width < 680.0;
        let left: &[Command] = match has_file {
            false => &[More],
            true if narrow => &[Edit, RotateRight, Delete, More],
            true => &[Edit, RotateRight, Delete, Print, Share, More],
        };
        for &command in left {
            self.add(
                command,
                Rect::new(x, (BAR - BUTTON.1) / 2.0, BUTTON.0, BUTTON.1),
                Look::Icon,
            );
            x += BUTTON.0 + GAP;
        }
        let mut right = self.place_window_buttons(width);
        if has_file && !narrow {
            right -= BUTTON.0 + GAP;
            self.add(
                OpenWith,
                Rect::new(right, (BAR - BUTTON.1) / 2.0, BUTTON.0, BUTTON.1),
                Look::Icon,
            );
        }
        // Centred in the window, so both sides give way equally.
        let side = (x + 8.0).max(width - right + 8.0);
        self.title = if width - 2.0 * side > 160.0 {
            Rect::new(side, 0.0, width - 2.0 * side, BAR)
        } else {
            Rect::new(x + 8.0, 0.0, (right - x - 16.0).max(0.0), BAR)
        };
    }

    /// Returns where the space left of them ends.
    pub(super) fn place_window_buttons(&mut self, width: f32) -> f32 {
        let mut right = width;
        for command in [Command::Close, Command::Maximize, Command::Minimize] {
            right -= CAPTION_WIDTH;
            self.add(
                command,
                Rect::new(right, 0.0, CAPTION_WIDTH, BAR),
                Look::Caption,
            );
        }
        right
    }

    /// Puts a card over the bottom of the stage.
    pub fn place_card(&mut self, card: &Card, fonts: &Fonts) {
        const HEIGHT: f32 = 48.0;
        const BUSY: f32 = 28.0;
        let width_of = |label: &str| fonts.measure(label, Text::Body, 1000.0).0;
        let buttons: Vec<f32> = card
            .buttons
            .iter()
            .map(|(c, _)| width_of(c.label().0) + 2.0 * LABEL_INSET)
            .collect();
        let busy = if card.busy { BUSY } else { 0.0 };
        let actions: f32 = buttons.iter().map(|w| w + 2.0 * GAP).sum();
        let room =
            (self.stage.w - 2.0 * GROUP - 2.0 * LABEL_INSET - busy - actions - GROUP).max(0.0);
        let text = width_of(&card.text).min(room);
        let width = GROUP + busy + text + GROUP + actions;
        let x = self.stage.x + (self.stage.w - width) / 2.0;
        let rect = Rect::new(x, self.stage.bottom() - HEIGHT - GROUP, width, HEIGHT).rounded();
        let middle = rect.y + HEIGHT / 2.0;
        let text = Rect::new(rect.x + GROUP + busy, rect.y, text, HEIGHT);
        let mut x = text.right() + GROUP;
        for (&(command, look), w) in card.buttons.iter().zip(buttons) {
            self.add(
                command,
                Rect::new(x, middle - CONTROL / 2.0, w, CONTROL),
                look,
            );
            x += w + 2.0 * GAP;
        }
        self.card = Some(PlacedCard {
            rect,
            text,
            busy: card.busy.then_some((rect.x + GROUP + 8.0, middle)),
        });
    }

    fn place_bottom(&mut self, width: f32, height: f32, fullscreen: bool) {
        use Command::*;
        let bar = Rect::new(0.0, height - BAR, width, BAR);
        self.bottom = Some(bar);
        let y = bar.y + (BAR - BUTTON.1) / 2.0;
        let button = |x: f32, w: f32| Rect::new(x, y, w, BUTTON.1);

        let mut left = MARGIN;
        let on_left: &[Command] = if fullscreen {
            &[Slideshow]
        } else {
            &[Filmstrip, Slideshow]
        };
        for &command in on_left {
            self.add(command, button(left, BUTTON.0), Look::Icon);
            left += BUTTON.0 + GAP;
        }

        let mut right = width - MARGIN;
        let mut take = |w: f32| {
            right -= w;
            let x = right;
            right -= GAP;
            x
        };
        self.add(Fullscreen, button(take(BUTTON.0), BUTTON.0), Look::Icon);
        self.add(ZoomIn, button(take(BUTTON.0), BUTTON.0), Look::Icon);
        if width >= WITH_SLIDER {
            let rect = button(take(SLIDER_WIDTH), SLIDER_WIDTH);
            self.controls
                .push(Control::new(Action::Slide(Dial::Zoom), rect, Look::Slider));
        }
        self.add(ZoomOut, button(take(BUTTON.0), BUTTON.0), Look::Icon);
        self.add(
            ZoomMenu,
            button(take(ZOOM_WIDTH), ZOOM_WIDTH),
            Look::DropDown,
        );
        self.add(ToggleFit, button(take(BUTTON.0), BUTTON.0), Look::Icon);

        let info = if fullscreen { 0.0 } else { BUTTON.0 + GAP };
        // Named as long as there is room, being what the app is opened for besides looking.
        let (scan, look) = if right - left >= info + SCAN_WIDTH {
            (SCAN_WIDTH, Look::IconLabel)
        } else {
            (BUTTON.0, Look::Icon)
        };
        let centred = ((width - scan) / 2.0 - info).round();
        let x = centred.min(right - scan - info - GAP).max(left);
        if x - left > FACTS_WIDTH + 8.0 {
            self.facts = Some(Rect::new(left + 8.0, bar.y, x - left - 16.0, BAR));
        }
        if !fullscreen {
            self.add(Info, button(x, BUTTON.0), Look::Icon);
        }
        self.add(ScanText, button(x + info, scan), look);
    }

    /// What can be reached now: the dialog's controls while there is one.
    pub fn reachable(&self) -> &[Control] {
        self.dialog.as_ref().map_or(&self.controls, |d| &d.controls)
    }

    pub fn control_at(&self, x: f32, y: f32) -> Option<Control> {
        self.reachable()
            .iter()
            .rev()
            .find(|c| c.contains(x, y))
            .copied()
    }

    pub fn control(&self, action: Action) -> Option<Control> {
        self.reachable()
            .iter()
            .find(|c| c.action == action)
            .copied()
    }

    /// Whether a floating surface is at this place, so that nothing below it is meant.
    pub fn is_covered(&self, x: f32, y: f32) -> bool {
        self.dialog.is_some() || self.card.as_ref().is_some_and(|c| c.rect.contains(x, y))
    }
}

/// The filmstrip square of item `index` when the strip is scrolled to `offset`.
pub fn thumb_rect(strip: Rect, offset: f32, index: usize) -> Rect {
    Rect::new(
        strip.x + (strip.w - THUMB) / 2.0 + index as f32 * THUMB_PITCH - offset,
        strip.y + (strip.h - THUMB) / 2.0,
        THUMB,
        THUMB,
    )
}

/// The items at least partly visible in the filmstrip.
pub fn visible_thumbs(strip: Rect, offset: f32, count: usize) -> std::ops::Range<usize> {
    let start = thumb_rect(strip, offset, 0).x;
    let first = ((strip.x - start - THUMB) / THUMB_PITCH).ceil().max(0.0) as usize;
    let end = ((strip.right() - start) / THUMB_PITCH).ceil().max(0.0) as usize;
    first.min(count)..end.min(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(width: f32) -> Shape {
        Shape {
            width,
            height: 700.0,
            filmstrip: true,
            info: true,
            fullscreen: false,
            overlay: false,
            has_file: true,
            offer_other_app: false,
        }
    }

    fn overlaps(a: Rect, b: Rect) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    #[test]
    fn nothing_overlaps_at_any_width() {
        for width in (500..3000).step_by(7) {
            for fullscreen in [false, true] {
                let l = Layout::new(Shape {
                    fullscreen,
                    overlay: true,
                    ..shape(width as f32)
                });
                let mut rects: Vec<Rect> = l.controls.iter().map(|b| b.rect).collect();
                rects.extend(l.facts);
                if l.title.w > 0.0 {
                    rects.push(l.title);
                }
                for (i, a) in rects.iter().enumerate() {
                    assert!(a.x >= 0.0 && a.right() <= width as f32, "{a:?} at {width}");
                    for b in &rects[i + 1..] {
                        assert!(!overlaps(*a, *b), "{a:?} {b:?} at {width}, {fullscreen}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_stage_gives_way_to_panels_but_not_to_fullscreen_bars() {
        let l = Layout::new(shape(1400.0));
        assert_eq!(l.stage, Rect::new(0.0, 48.0, 1080.0, 700.0 - 96.0 - 84.0));
        let full = Layout::new(Shape {
            fullscreen: true,
            overlay: true,
            ..shape(1400.0)
        });
        assert_eq!(full.stage, Rect::new(0.0, 0.0, 1400.0, 700.0));
        assert!(full.bottom.is_some() && full.top.is_none());
        let idle = Layout::new(Shape {
            fullscreen: true,
            overlay: false,
            ..shape(1400.0)
        });
        assert!(idle.controls.is_empty());
    }

    #[test]
    fn scanning_text_is_named_in_every_window_size() {
        for width in (504..3000).step_by(7) {
            for info in [false, true] {
                let l = Layout::new(Shape {
                    info,
                    ..shape(width as f32)
                });
                let scan = l.control(Action::Do(Command::ScanText)).unwrap();
                let named = scan.look == Look::IconLabel;
                assert!(named || width < 540, "{width}");
            }
        }
    }

    #[test]
    fn filmstrip_shows_only_what_is_in_view() {
        let strip = Rect::new(0.0, 0.0, 700.0, 84.0);
        assert_eq!(visible_thumbs(strip, 0.0, 1000), 0..6);
        let range = visible_thumbs(strip, 500.0 * THUMB_PITCH, 1000);
        assert!(range.contains(&500) && range.len() <= 11);
        for i in range.clone() {
            assert!(overlaps(thumb_rect(strip, 500.0 * THUMB_PITCH, i), strip));
        }
        assert!(!overlaps(
            thumb_rect(strip, 500.0 * THUMB_PITCH, range.end),
            strip
        ));
        assert_eq!(visible_thumbs(strip, 0.0, 2), 0..2);
    }
}
