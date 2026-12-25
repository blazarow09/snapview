//! Painting the picture being edited with its strokes and crop.

use super::App;
use super::edit_mode::Place;
use crate::gfx::{Color, Painter, Rect};
use crate::ui::edit_layout::Tab;

impl App {
    pub(super) fn draw_edited(&self, p: &Painter, stage: Rect) {
        let Some(editor) = self.editor() else { return };
        let Some((image, edits, place)) = editor.shown(stage, self.scale()) else {
            return;
        };
        p.clipped(stage, || {
            p.fill(place.rect, p.theme.checker[0]);
            p.image(image, place.rect);
            let cropping = editor.tab == Tab::Crop && !editor.comparing;
            if !editor.comparing {
                let crop = if cropping {
                    place_crop(place, editor.crop_rect(edits))
                } else {
                    place.rect
                };
                p.clipped(crop, || {
                    for stroke in &edits.strokes {
                        let [r, g, b, a] = stroke.color;
                        let color = Color(u32::from_be_bytes([0, r, g, b]), f32::from(a) / 255.0);
                        let points = stroke.points.iter().map(|&point| place.to_window(point));
                        p.line(points, stroke.width * place.scale, color);
                    }
                });
                if cropping {
                    draw_crop(p, place.rect, crop);
                }
            }
        });
    }
}

fn place_crop(place: Place, crop: Rect) -> Rect {
    let s = place.scale;
    Rect::new(
        place.rect.x + crop.x * s,
        place.rect.y + crop.y * s,
        crop.w * s,
        crop.h * s,
    )
}

fn draw_crop(p: &Painter, image: Rect, crop: Rect) {
    const THICK: f32 = 4.0;
    let (white, shade) = (p.theme.on_picture, p.theme.on_picture_shade);
    p.fill_around(image, [crop], 0.0, p.theme.crop_dim);
    for i in [1.0, 2.0] {
        let (x, y) = (crop.x + crop.w * i / 3.0, crop.y + crop.h * i / 3.0);
        for (offset, color) in [(0.0, shade), (1.0, white.faded(0.6))] {
            p.fill(Rect::new(x + offset, crop.y, 1.0, crop.h), color);
            p.fill(Rect::new(crop.x, y + offset, crop.w, 1.0), color);
        }
    }
    p.outline(crop.inset(-2.0, -2.0), 0.0, 1.0, shade);
    p.outline(crop.inset(-1.0, -1.0), 0.0, 1.0, white);
    // Corners and the middles of the sides, on the outside of the crop.
    let length = 20f32.min(crop.w / 3.0).min(crop.h / 3.0);
    let bars = |grow: f32, color: Color| {
        let o = crop.inset(-THICK, -THICK);
        let (mx, my) = (
            crop.x + (crop.w - length) / 2.0,
            crop.y + (crop.h - length) / 2.0,
        );
        for (x, y) in [
            (o.x, o.y),
            (o.right() - length, o.y),
            (o.x, o.bottom() - THICK),
            (o.right() - length, o.bottom() - THICK),
        ] {
            p.fill(Rect::new(x, y, length, THICK).inset(-grow, -grow), color);
        }
        for (x, y) in [
            (o.x, o.y),
            (o.right() - THICK, o.y),
            (o.x, o.bottom() - length),
            (o.right() - THICK, o.bottom() - length),
        ] {
            p.fill(Rect::new(x, y, THICK, length).inset(-grow, -grow), color);
        }
        for y in [o.y, o.bottom() - THICK] {
            p.fill(Rect::new(mx, y, length, THICK).inset(-grow, -grow), color);
        }
        for x in [o.x, o.right() - THICK] {
            p.fill(Rect::new(x, my, THICK, length).inset(-grow, -grow), color);
        }
    };
    bars(1.0, shade);
    bars(0.0, white);
}
