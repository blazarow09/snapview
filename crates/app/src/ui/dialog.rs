//! Questions asked inside the window.

use super::control::{Action, Control, Look};
use super::resize_form::{HEIGHT, ResizeForm, WIDTH};
use super::tokens::{CONTROL, GAP, GROUP, LABEL_INSET, PADDING, RADIUS_FLYOUT};
use crate::gfx::{Align, Fonts, Painter, Rect, Text};

const MAX_WIDTH: f32 = 440.0;

pub struct Dialog {
    pub title: String,
    pub body: String,
    /// The first is what Enter does, the last what Escape does.
    pub buttons: &'static [&'static str],
    pub form: Option<ResizeForm>,
}

#[derive(Clone, Debug, Default)]
pub struct Placed {
    pub card: Rect,
    title: Rect,
    body: Rect,
    /// Above each field.
    names: [Rect; 2],
    pub controls: Vec<Control>,
}

impl Dialog {
    pub fn place(&self, window: (f32, f32), fonts: &Fonts) -> Placed {
        let width = MAX_WIDTH.min(window.0 - 2.0 * GROUP);
        let inner = width - 2.0 * PADDING;
        let body_height = fonts.measure(&self.body, Text::Wrapped, inner).1;
        let form_height = if self.form.is_some() { FORM } else { 0.0 };
        let height = PADDING + 28.0 + 8.0 + body_height + form_height + PADDING + CONTROL + PADDING;
        let card = Rect::new(
            (window.0 - width) / 2.0,
            ((window.1 - height) / 2.0).max(GAP),
            width,
            height,
        )
        .rounded();
        let (x, mut y) = (card.x + PADDING, card.y + PADDING);
        let mut placed = Placed {
            card,
            title: Rect::new(x, y, inner, 28.0),
            ..Placed::default()
        };
        y += 36.0;
        placed.body = Rect::new(x, y, inner, body_height);
        y += body_height;
        if self.form.is_some() {
            placed.place_form(x, y + GROUP, inner);
        }

        let mut right = x + inner;
        let y = card.bottom() - PADDING - CONTROL;
        for (i, label) in self.buttons.iter().enumerate().rev() {
            let w = (fonts.measure(label, Text::Body, 1000.0).0 + 2.0 * LABEL_INSET).max(88.0);
            right -= w;
            let look = if i == 0 { Look::Primary } else { Look::Button };
            placed.controls.push(Control::new(
                Action::Answer(i),
                Rect::new(right, y, w, CONTROL),
                look,
            ));
            right -= 2.0 * GAP;
        }
        // Placed from the right, but reached from the left with Tab.
        let first = placed.controls.len() - self.buttons.len();
        placed.controls[first..].reverse();
        placed
    }

    pub fn draw(&self, p: &Painter, placed: &Placed) {
        p.card(placed.card, RADIUS_FLYOUT);
        p.text(
            &self.title,
            placed.title,
            Text::Title,
            Align::Left,
            p.theme.text,
        );
        p.text(
            &self.body,
            placed.body,
            Text::Wrapped,
            Align::Left,
            p.theme.text_dim,
        );
        if self.form.is_some() {
            p.text(
                "Width",
                placed.names[WIDTH],
                Text::Caption,
                Align::Left,
                p.theme.text_dim,
            );
            p.text(
                "Height",
                placed.names[HEIGHT],
                Text::Caption,
                Align::Left,
                p.theme.text_dim,
            );
        }
    }
}

const FORM: f32 = GROUP + 20.0 + CONTROL + 2.0 * (8.0 + CONTROL);

impl Placed {
    fn place_form(&mut self, x: f32, y: f32, inner: f32) {
        let half = (inner - GROUP) / 2.0;
        for field in [WIDTH, HEIGHT] {
            let x = x + field as f32 * (half + GROUP);
            self.names[field] = Rect::new(x, y, half, 16.0);
            let rect = Rect::new(x, y + 20.0, half, CONTROL);
            self.controls
                .push(Control::new(Action::Field(field), rect, Look::Field));
        }
        let mut y = y + 20.0 + CONTROL + 8.0;
        let percents = [25, 50, 75, 200];
        let w = (inner - 3.0 * 2.0 * GAP) / percents.len() as f32;
        for (i, percent) in percents.into_iter().enumerate() {
            let rect = Rect::new(x + i as f32 * (w + 2.0 * GAP), y, w, CONTROL);
            self.controls
                .push(Control::new(Action::Percent(percent), rect, Look::Button));
        }
        y += CONTROL + 8.0;
        self.controls.push(Control::new(
            Action::KeepShape,
            Rect::new(x, y, inner, CONTROL),
            Look::Check,
        ));
    }
}
