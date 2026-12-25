//! Everything that can be pressed, dragged or typed into, and how each looks in each state.

use super::tokens::{self, GRID, RADIUS};
use crate::command::Command;
use crate::editing::{Aspect, INKS};
use crate::gfx::{Align, Color, Image, Painter, Rect, Text};
use edit::Filter;

/// What a control does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Do(Command),
    Slide(Dial),
    /// An app of the "Open with" menu.
    OpenWith(usize),
    Aspect(Aspect),
    Filter(Filter),
    /// One of `INKS`.
    Ink(usize),
    /// A button of the dialog.
    Answer(usize),
    /// A number in the resize dialog.
    Field(usize),
    KeepShape,
    Percent(u32),
}

/// What a slider sets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dial {
    Zoom,
    Straighten,
    /// One of `editing::ADJUSTMENTS`.
    Adjust(usize),
    Width,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Icon,
    /// An icon with its name next to it, for what should not have to be guessed.
    IconLabel,
    /// A button of the window frame.
    Caption,
    /// Text and an arrow, opens a menu.
    DropDown,
    /// Floats over the picture and only shows with the pointer near.
    EdgeArrow,
    Button,
    /// The one thing most people want here.
    Primary,
    /// The same, but it opens a menu.
    PrimaryMenu,
    /// An icon and a place to go to, whose middle is left out if it is too long.
    Link,
    Tab,
    Slider,
    /// A slider below its name and value.
    NamedSlider,
    Swatch,
    /// A picture with a name below.
    Tile,
    Field,
    Check,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Control {
    pub action: Action,
    pub rect: Rect,
    pub look: Look,
    /// The scrolled panel it is in, beyond which it is out of sight and reach.
    pub clip: Option<Rect>,
}

impl Control {
    pub fn new(action: Action, rect: Rect, look: Look) -> Self {
        Self {
            action,
            rect,
            look,
            clip: None,
        }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.rect.contains(x, y) && self.clip.is_none_or(|clip| clip.contains(x, y))
    }

    /// Where a slider's knob can be, at the slider's full height.
    pub fn track(&self) -> Rect {
        let rect = match self.look {
            Look::NamedSlider => Rect {
                y: self.rect.bottom() - SLIDER_ROW,
                h: SLIDER_ROW,
                ..self.rect
            },
            _ => self.rect,
        };
        rect.inset(KNOB, 0.0)
    }
}

/// Radius of a slider's knob, which also has to fit at both ends.
pub const KNOB: f32 = 10.0;
const SLIDER_ROW: f32 = 24.0;
pub const NAMED_SLIDER: f32 = 20.0 + SLIDER_ROW;
pub const TILE_LABEL: f32 = 20.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    pub enabled: bool,
    pub hovered: bool,
    /// How far the press has sunk in, 0 to 1.
    pub press: f32,
    /// Reached with the keyboard.
    pub focused: bool,
    /// Switched on, chosen or ticked.
    pub active: bool,
    /// The whole window is in the background.
    pub away: bool,
}

/// What is written or drawn on a control.
#[derive(Clone, Copy, Default)]
pub struct Face<'a> {
    pub glyph: Option<char>,
    /// The glyph points the other way.
    pub mirrored: bool,
    pub label: &'a str,
    /// Next to the name of a slider.
    pub value: &'a str,
    /// Where the knob is and where the coloured part of the track starts, both 0 to 1.
    pub knob: Option<(f32, f32)>,
    pub image: Option<&'a Image>,
    /// The field's whole text is marked.
    pub marked: bool,
}

pub fn draw(p: &Painter, control: &Control, face: Face, state: State) {
    match control.clip {
        Some(clip) => p.clipped(clip, || draw_unclipped(p, control, face, state)),
        None => draw_unclipped(p, control, face, state),
    }
}

fn draw_unclipped(p: &Painter, control: &Control, face: Face, state: State) {
    let theme = p.theme;
    let rect = control.rect;
    let highlight = Color(
        theme.hover.0,
        theme.hover.1 + (theme.pressed.1 - theme.hover.1) * state.press,
    );
    let text = if state.enabled {
        theme.text
    } else {
        theme.text_disabled
    };
    let pressed_or_hovered = state.hovered || state.press > 0.0;
    // On the highlight, which is a strong colour in high contrast.
    let on_highlight = match state {
        State { enabled: false, .. } => theme.text_disabled,
        State { press, .. } if press > 0.5 && !theme.contrast => theme.text_dim,
        _ => theme.on_hover,
    };
    let filled = |is_filled: bool| if is_filled { on_highlight } else { text };
    match control.look {
        Look::Icon | Look::IconLabel | Look::DropDown | Look::EdgeArrow => {
            if control.look == Look::EdgeArrow {
                p.card(rect, RADIUS);
            }
            let is_filled = pressed_or_hovered || state.active;
            let text = filled(is_filled);
            if is_filled {
                p.fill_round(rect, RADIUS, highlight);
            }
            if state.active {
                let mark = Rect::new(rect.x + rect.w / 2.0 - 8.0, rect.bottom() - 3.0, 16.0, 3.0);
                p.fill_round(mark, 1.5, theme.mark());
            }
            if control.look == Look::DropDown {
                const ARROW: f32 = 24.0;
                // Nothing to choose from.
                if face.label.is_empty() {
                    return;
                }
                let label = Rect::new(rect.x + 8.0, rect.y, rect.w - 8.0 - ARROW, rect.h);
                p.text(face.label, label, Text::Number, Align::Right, text);
                let arrow = Rect::new(rect.right() - ARROW, rect.y, ARROW, rect.h);
                p.icon('\u{e70d}', arrow, Text::SmallIcon, text);
            } else if control.look == Look::IconLabel {
                let icon = Rect { w: 40.0, ..rect };
                p.icon(face.glyph.unwrap_or(' '), icon, Text::Icon, text);
                let label = Rect::new(rect.x + 36.0, rect.y, rect.w - 36.0, rect.h);
                p.text(face.label, label, Text::Body, Align::Left, text);
            } else if let Some(glyph) = face.glyph {
                let draw = || p.icon(glyph, rect, Text::Icon, text);
                if face.mirrored {
                    p.mirrored(rect, draw)
                } else {
                    draw()
                }
            } else {
                p.text(face.label, rect, Text::Strong, Align::Center, text);
            }
        }
        Look::Caption => {
            let closing = control.action == Action::Do(Command::Close) && pressed_or_hovered;
            if closing {
                p.fill(rect, theme.danger.faded(1.0 - 0.1 * state.press));
            } else if pressed_or_hovered {
                p.fill(rect, highlight);
            }
            let color = match (closing, state.away && !state.hovered) {
                (true, _) => theme.on_danger,
                (false, true) => theme.text_disabled,
                (false, false) => filled(pressed_or_hovered),
            };
            p.icon(face.glyph.unwrap_or(' '), rect, Text::SmallIcon, color);
        }
        Look::Primary | Look::PrimaryMenu if state.enabled => {
            // Darker and not paler, which would cost the white label of a light theme its contrast.
            let light = 1.0 - 0.1 * f32::from(u8::from(state.hovered)) - 0.1 * state.press;
            p.fill_round(rect, RADIUS, theme.accent.darker(light));
            if theme.contrast && pressed_or_hovered {
                p.outline(rect, RADIUS, 2.0, theme.text);
            }
            draw_label(p, control, face.label, theme.on_accent);
        }
        Look::Button | Look::Primary | Look::PrimaryMenu => {
            p.fill_round(rect, RADIUS, theme.control);
            if pressed_or_hovered {
                p.fill_round(rect, RADIUS, highlight);
            }
            p.outline(rect, RADIUS, 1.0, theme.divider);
            draw_label(p, control, face.label, filled(pressed_or_hovered));
        }
        Look::Link => {
            if pressed_or_hovered {
                p.fill_round(rect, RADIUS, highlight);
            }
            let color = filled(pressed_or_hovered);
            let icon = Rect { w: 32.0, ..rect };
            p.icon(face.glyph.unwrap_or(' '), icon, Text::Icon, color);
            let label = Rect::new(rect.x + 36.0, rect.y, rect.w - 36.0 - 8.0, rect.h);
            let short = p.fonts.shorten(face.label, Text::Body, label.w);
            p.text(&short, label, Text::Body, Align::Left, color);
        }
        Look::Tab => {
            if pressed_or_hovered {
                p.fill_round(rect.inset(0.0, 4.0), RADIUS, highlight);
            }
            let color = match state.active || pressed_or_hovered {
                true => filled(pressed_or_hovered),
                false => theme.text_dim,
            };
            let style = if state.active {
                Text::Strong
            } else {
                Text::Body
            };
            p.text(face.label, rect, style, Align::Center, color);
            if state.active {
                let mark = Rect::new(rect.x + rect.w / 2.0 - 12.0, rect.bottom() - 3.0, 24.0, 3.0);
                p.fill_round(mark, 1.5, theme.accent);
            }
        }
        Look::Slider | Look::NamedSlider => {
            if control.look == Look::NamedSlider {
                let row = Rect {
                    h: rect.h - SLIDER_ROW,
                    ..rect
                }
                .inset(KNOB, 0.0);
                p.text(face.label, row, Text::Body, Align::Left, text);
                p.text(face.value, row, Text::Number, Align::Right, theme.text_dim);
            }
            draw_slider(p, control.track(), face.knob, state);
        }
        Look::Swatch => {
            let ink = match control.action {
                Action::Ink(i) => Color::rgb(INKS[i].1),
                _ => theme.text,
            };
            let middle = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
            if state.active {
                p.circle(middle, 12.0, theme.accent);
                p.circle(middle, 10.0, theme.background);
            } else if pressed_or_hovered {
                p.circle(middle, 12.0, highlight);
            }
            p.circle(middle, 8.0, theme.edge);
            p.circle(middle, 7.0, ink);
        }
        Look::Tile => {
            let picture = Rect {
                h: rect.h - TILE_LABEL,
                ..rect
            }
            .inset(4.0, 4.0);
            if state.active {
                p.fill_round(picture.inset(-4.0, -4.0), RADIUS, theme.accent);
                p.fill_round(picture.inset(-2.0, -2.0), RADIUS, theme.background);
            }
            match face.image {
                Some(image) => p.image_cover(image, picture),
                None => p.fill(picture, theme.control),
            }
            if pressed_or_hovered {
                p.highlight_picture(picture, highlight);
            }
            let label = Rect::new(rect.x, rect.bottom() - TILE_LABEL, rect.w, TILE_LABEL);
            let color = if state.active {
                theme.text
            } else {
                theme.text_dim
            };
            p.text(face.label, label, Text::Caption, Align::Center, color);
        }
        Look::Field => {
            p.fill_round(rect, RADIUS, theme.control);
            p.outline(rect, RADIUS, 1.0, theme.edge);
            let inner = rect.inset(tokens::LABEL_INSET, 0.0);
            let width = p.fonts.measure(face.label, Text::Body, 1000.0).0;
            if state.active {
                p.fill(
                    Rect::new(rect.x + 2.0, rect.bottom() - 2.0, rect.w - 4.0, 2.0),
                    theme.accent,
                );
                let middle = rect.y + rect.h / 2.0;
                if face.marked {
                    p.fill(
                        Rect::new(inner.x - 1.0, middle - 10.0, width + 2.0, 20.0),
                        theme.accent.faded(0.35),
                    );
                } else {
                    p.fill(
                        Rect::new(inner.x + width + 1.0, middle - 9.0, 1.0, 18.0),
                        theme.text,
                    );
                }
            }
            p.text(face.label, inner, Text::Body, Align::Left, text);
        }
        Look::Check => {
            let mark = Rect::new(rect.x, rect.y + (rect.h - 20.0) / 2.0, 20.0, 20.0);
            if state.active {
                p.fill_round(mark, RADIUS, theme.accent);
                p.icon('\u{e73e}', mark, Text::SmallIcon, theme.on_accent);
            } else {
                p.outline(mark, RADIUS, 1.0, theme.edge);
            }
            if pressed_or_hovered && !theme.contrast {
                p.fill_round(mark, RADIUS, highlight);
            }
            let label = Rect::new(mark.right() + 8.0, rect.y, rect.w - 28.0, rect.h);
            p.text(face.label, label, Text::Body, Align::Left, text);
        }
    }
    if state.focused {
        // Outside of the control, except where that is out of the window or panel.
        let (grow, radius) = match control.look {
            Look::Caption => (0.0, 0.0),
            Look::Tile | Look::NamedSlider => (0.0, RADIUS),
            _ => (2.0, RADIUS + 2.0),
        };
        p.outline(
            rect.inset(-grow, -grow),
            radius,
            tokens::FOCUS_RING,
            theme.text,
        );
    }
}

/// The label of a text button, with an arrow if it opens a menu.
fn draw_label(p: &Painter, control: &Control, label: &str, color: Color) {
    let rect = control.rect;
    if control.look != Look::PrimaryMenu {
        return p.text(label, rect, Text::Body, Align::Center, color);
    }
    const ARROW: f32 = 32.0;
    let name = Rect::new(rect.x + 8.0, rect.y, rect.w - ARROW - 4.0, rect.h);
    p.text(label, name, Text::Body, Align::Center, color);
    let arrow = Rect::new(rect.right() - ARROW, rect.y, ARROW, rect.h);
    p.icon('\u{e70d}', arrow, Text::SmallIcon, color);
}

/// Shows that `area` is a part of something `content` high that can be scrolled.
pub fn draw_scrollbar(p: &Painter, area: Rect, offset: f32, content: f32) {
    const WIDTH: f32 = 3.0;
    let rail = area.inset(0.0, GRID);
    if content <= area.h || rail.h <= 0.0 {
        return;
    }
    let height = (rail.h * area.h / content).max(24.0).min(rail.h);
    let y = rail.y + (rail.h - height) * (offset / (content - area.h)).clamp(0.0, 1.0);
    let bar = Rect::new(area.right() - GRID - WIDTH, y, WIDTH, height);
    p.fill_round(bar, WIDTH / 2.0, p.theme.track);
}

fn draw_slider(p: &Painter, track: Rect, knob: Option<(f32, f32)>, state: State) {
    let theme = p.theme;
    let y = track.y + track.h / 2.0;
    let line = |x: f32, right: f32| Rect::new(x, y - 2.0, right - x, 4.0);
    let Some((knob, origin)) = knob.filter(|_| state.enabled) else {
        return p.fill_round(line(track.x, track.right()), 2.0, theme.divider);
    };
    let at = |v: f32| track.x + track.w * v.clamp(0.0, 1.0);
    p.fill_round(line(track.x, track.right()), 2.0, theme.track);
    p.fill_round(
        line(at(knob.min(origin)), at(knob.max(origin))),
        2.0,
        theme.accent,
    );
    let middle = (at(knob), y);
    p.circle(middle, KNOB, theme.outline);
    p.circle(middle, KNOB - 1.0, theme.knob);
    p.circle(
        middle,
        if state.hovered && state.press < 0.5 {
            7.0
        } else {
            5.5
        },
        theme.accent,
    );
}

/// The name of the control under the pointer.
pub fn draw_tooltip(p: &Painter, near: Rect, label: &str, window_width: f32) {
    const HEIGHT: f32 = 28.0;
    let width = p.fonts.measure(label, Text::Caption, 1000.0).0 + 18.0;
    let x = (near.x + (near.w - width) / 2.0)
        .min(window_width - width - 6.0)
        .max(6.0);
    let y = if near.y < 100.0 {
        near.bottom() + 8.0
    } else {
        near.y - HEIGHT - 10.0
    };
    let rect = Rect::new(x, y, width, HEIGHT);
    p.card(rect, RADIUS);
    p.text(label, rect, Text::Caption, Align::Center, p.theme.text);
}

/// A turning arc. `turn` counts turns; without motion the arc stands still.
pub fn draw_busy(p: &Painter, middle: (f32, f32), radius: f32, turn: f32) {
    let arc = |from: f32, length: f32| {
        (0..=24).map(move |i| {
            let angle = (from + length * i as f32 / 24.0) * std::f32::consts::TAU;
            (
                middle.0 + radius * angle.sin(),
                middle.1 - radius * angle.cos(),
            )
        })
    };
    p.line(arc(0.0, 1.0), 2.0, p.theme.divider);
    p.line(arc(turn, 0.3), 2.0, p.theme.accent);
}
