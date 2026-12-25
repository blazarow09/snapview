//! The panel with what is known about the file: what it is, the picture in it and how it was taken.

use super::App;
use crate::gfx::{Align, Fonts, Painter, Rect, Text};
use crate::info::{self, Part, Row};
use crate::ui::control;
use crate::ui::layout::Layout;
use crate::ui::tokens::GRID;

const PADDING: f32 = 20.0;
const LABEL: f32 = 92.0;
const HEADING: f32 = 28.0;
const BETWEEN_ROWS: f32 = 2.0 * GRID;
const BETWEEN_GROUPS: f32 = 4.0 * GRID;

type Group = (&'static str, Vec<Row>);

impl App {
    fn info_groups(&self) -> Vec<Group> {
        let Some(path) = self.folder.current() else {
            return Vec::new();
        };
        let mut rows = vec![Row {
            part: Part::File,
            label: "Name",
            value: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
        }];
        if let Some(shown) = self.shown().filter(|s| s.path == path) {
            let (width, height) = shown.orient.size(shown.picture.width, shown.picture.height);
            let megapixels = f64::from(width) * f64::from(height) / 1e6;
            rows.push(Row {
                part: Part::File,
                label: "Size",
                value: info::file_size(self.file_size),
            });
            rows.push(Row {
                part: Part::Picture,
                label: "Dimensions",
                value: format!("{width} \u{d7} {height}"),
            });
            // A screenshot's fraction of a megapixel says nothing.
            if megapixels >= 1.0 {
                rows.push(Row {
                    part: Part::Picture,
                    label: "Megapixels",
                    value: format!("{megapixels:.1}"),
                });
            }
        }
        if let Some((_, found)) = self.info_rows.as_ref().filter(|(p, _)| p == path) {
            rows.extend(found.iter().cloned());
        }
        [
            ("File", Part::File),
            ("Picture", Part::Picture),
            ("Camera", Part::Camera),
        ]
        .into_iter()
        .map(|(name, part)| (name, rows.extract_if(.., |r| r.part == part).collect()))
        .filter(|(_, rows): &Group| !rows.is_empty())
        .collect()
    }

    /// Scrolls the panel as far as its text goes.
    pub(super) fn scroll_info(&mut self, layout: &Layout, by: f32) {
        let Some(fonts) = &self.fonts else { return };
        let body = layout.info_body;
        let height = content_height(fonts, &self.info_groups(), body.w);
        self.info_scroll = (self.info_scroll + by).clamp(0.0, (height - body.h).max(0.0));
        self.invalidate();
    }

    pub(super) fn draw_info(&self, p: &Painter, layout: &Layout) {
        let (Some(panel), body) = (layout.info, layout.info_body) else {
            return;
        };
        let theme = p.theme;
        p.fill(panel, theme.background);
        if theme.contrast {
            p.fill(Rect { w: 1.0, ..panel }, theme.divider);
        }
        let head = Rect::new(panel.x, panel.y, panel.w, body.y - panel.y).inset(PADDING, 0.0);
        p.text("File info", head, Text::Title, Align::Left, theme.text);

        let groups = self.info_groups();
        let height = content_height(p.fonts, &groups, body.w);
        let scroll = self.info_scroll.min((height - body.h).max(0.0));
        let mut y = body.y - scroll;
        p.clipped(body, || {
            for (name, rows) in &groups {
                let row =
                    |y: f32, h: f32| Rect::new(body.x + PADDING, y, body.w - 2.0 * PADDING, h);
                p.text(name, row(y, 20.0), Text::Strong, Align::Left, theme.text);
                y += HEADING;
                for item in rows {
                    let height = row_height(p.fonts, item, body.w);
                    let place = row(y, height);
                    p.text(
                        item.label,
                        place,
                        Text::Wrapped,
                        Align::Left,
                        theme.text_dim,
                    );
                    let value = Rect {
                        x: place.right() - value_width(item, body.w),
                        w: value_width(item, body.w),
                        ..place
                    };
                    p.text(&item.value, value, Text::Wrapped, Align::Left, theme.text);
                    y += height + BETWEEN_ROWS;
                }
                y += BETWEEN_GROUPS;
            }
        });
        control::draw_scrollbar(p, body, scroll, height);
        if height > body.h {
            let line = Rect::new(body.x, body.bottom(), body.w, 1.0);
            p.fill(line, theme.divider);
        }
    }
}

/// What has no label takes the whole width.
fn value_width(row: &Row, panel: f32) -> f32 {
    let label = if row.label.is_empty() { 0.0 } else { LABEL };
    panel - 2.0 * PADDING - label
}

fn row_height(fonts: &Fonts, row: &Row, panel: f32) -> f32 {
    fonts
        .measure(&row.value, Text::Wrapped, value_width(row, panel))
        .1
}

fn content_height(fonts: &Fonts, groups: &[Group], panel: f32) -> f32 {
    let group = |(_, rows): &Group| -> f32 {
        let rows = rows
            .iter()
            .map(|r| row_height(fonts, r, panel) + BETWEEN_ROWS);
        HEADING + rows.sum::<f32>() + BETWEEN_GROUPS
    };
    groups.iter().map(group).sum::<f32>() - BETWEEN_GROUPS
}
