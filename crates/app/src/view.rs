//! Zoom and pan maths. Everything is in device pixels relative to the viewport's top-left corner.

/// Zoom limits in device pixels per image pixel.
const MIN_ZOOM: f64 = 0.02;
pub const MAX_ZOOM: f64 = 64.0;

/// The image (as oriented on screen) and the area it is shown in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    pub image: (f64, f64),
    pub viewport: (f64, f64),
}

/// `center` is the image point shown in the middle of the viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub zoom: f64,
    pub center: (f64, f64),
    /// Follows the window size instead of keeping its zoom.
    pub fit: bool,
}

impl Stage {
    /// Never enlarges: small images are shown at their real size.
    pub fn fit_zoom(&self) -> f64 {
        let fill = (self.viewport.0 / self.image.0).min(self.viewport.1 / self.image.1);
        fill.clamp(1e-4, 1.0)
    }

    pub fn min_zoom(&self) -> f64 {
        self.fit_zoom()
            .min(MIN_ZOOM.max(16.0 / self.image.0.max(self.image.1)))
    }

    pub fn fit(&self) -> View {
        View {
            zoom: self.fit_zoom(),
            center: (self.image.0 / 2.0, self.image.1 / 2.0),
            fit: true,
        }
    }

    /// Where the image lands: x, y, width, height.
    pub fn image_rect(&self, view: View) -> (f64, f64, f64, f64) {
        (
            self.viewport.0 / 2.0 - view.center.0 * view.zoom,
            self.viewport.1 / 2.0 - view.center.1 * view.zoom,
            self.image.0 * view.zoom,
            self.image.1 * view.zoom,
        )
    }

    pub fn image_point(&self, view: View, at: (f64, f64)) -> (f64, f64) {
        (
            (at.0 - self.viewport.0 / 2.0) / view.zoom + view.center.0,
            (at.1 - self.viewport.1 / 2.0) / view.zoom + view.center.1,
        )
    }

    /// Changes the zoom while the image point under `at` stays put, as far as the edges allow.
    pub fn zoom_at(&self, view: View, zoom: f64, at: (f64, f64)) -> View {
        let zoom = zoom.clamp(self.min_zoom(), MAX_ZOOM);
        let anchor = self.image_point(view, at);
        self.clamp(View {
            zoom,
            center: (
                anchor.0 - (at.0 - self.viewport.0 / 2.0) / zoom,
                anchor.1 - (at.1 - self.viewport.1 / 2.0) / zoom,
            ),
            fit: false,
        })
    }

    pub fn pan(&self, view: View, dx: f64, dy: f64) -> View {
        self.clamp(View {
            center: (
                view.center.0 - dx / view.zoom,
                view.center.1 - dy / view.zoom,
            ),
            ..view
        })
    }

    /// Whether some of the image is outside the viewport.
    pub fn can_pan(&self, view: View) -> bool {
        self.image.0 * view.zoom > self.viewport.0 + 0.5
            || self.image.1 * view.zoom > self.viewport.1 + 0.5
    }

    /// Centres an axis that fits and keeps the edges of one that does not out of the viewport.
    pub fn clamp(&self, view: View) -> View {
        let axis = |center: f64, image: f64, viewport: f64| {
            let half = viewport / view.zoom / 2.0;
            if image <= half * 2.0 {
                image / 2.0
            } else {
                center.clamp(half, image - half)
            }
        };
        View {
            center: (
                axis(view.center.0, self.image.0, self.viewport.0),
                axis(view.center.1, self.image.1, self.viewport.1),
            ),
            ..view
        }
    }

    /// Position of a zoom on the slider, 0..=1. Logarithmic, so every doubling takes the same distance.
    pub fn slider_from_zoom(&self, zoom: f64) -> f64 {
        let (lo, hi) = self.slider_range();
        ((zoom.ln() - lo) / (hi - lo)).clamp(0.0, 1.0)
    }

    pub fn zoom_from_slider(&self, position: f64) -> f64 {
        let (lo, hi) = self.slider_range();
        (lo + (hi - lo) * position.clamp(0.0, 1.0)).exp()
    }

    fn slider_range(&self) -> (f64, f64) {
        (self.fit_zoom().min(0.1).ln(), 8f64.ln())
    }
}

/// An animated zoom towards `zoom`, holding the image point under `at`.
#[derive(Clone, Copy, Debug)]
pub struct ZoomAnimation {
    pub zoom: f64,
    pub at: (f64, f64),
    pub to_fit: bool,
}

impl ZoomAnimation {
    pub fn end(&self, stage: &Stage, view: View) -> View {
        if self.to_fit {
            stage.fit()
        } else {
            stage.zoom_at(view, self.zoom, self.at)
        }
    }

    /// Advances by `seconds`. The second value is false once the animation has arrived.
    pub fn step(&self, stage: &Stage, view: View, seconds: f64) -> (View, bool) {
        const TIME_CONSTANT: f64 = 0.045;
        let left = (self.zoom / view.zoom).ln();
        let travelled = 1.0 - (-seconds / TIME_CONSTANT).exp();
        if (left * (1.0 - travelled)).abs() < 0.002 {
            return (self.end(stage, view), false);
        }
        let zoom = view.zoom * (left * travelled).exp();
        (stage.zoom_at(view, zoom, self.at), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHOTO: Stage = Stage {
        image: (4000.0, 3000.0),
        viewport: (1600.0, 900.0),
    };

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
    }

    #[test]
    fn fit_shrinks_large_images_and_leaves_small_ones() {
        assert_eq!(PHOTO.fit_zoom(), 0.3);
        assert_eq!(PHOTO.image_rect(PHOTO.fit()), (200.0, 0.0, 1200.0, 900.0));
        let icon = Stage {
            image: (32.0, 32.0),
            ..PHOTO
        };
        assert_eq!(icon.fit_zoom(), 1.0);
        assert_eq!(icon.image_rect(icon.fit()), (784.0, 434.0, 32.0, 32.0));
    }

    #[test]
    fn zooming_keeps_the_point_under_the_cursor() {
        let start = PHOTO.zoom_at(PHOTO.fit(), 1.0, (800.0, 450.0));
        let at = (1000.0, 300.0);
        let before = PHOTO.image_point(start, at);
        let after = PHOTO.zoom_at(start, 2.5, at);
        assert!(close(before, PHOTO.image_point(after, at)));
        assert!(!after.fit);
    }

    #[test]
    fn zooming_out_recentres_and_respects_limits() {
        let corner = PHOTO.zoom_at(PHOTO.fit(), 4.0, (200.0, 0.0));
        let out = PHOTO.zoom_at(corner, 0.1, (0.0, 0.0));
        assert_eq!(out.center, (2000.0, 1500.0));
        assert_eq!(PHOTO.zoom_at(out, 1e9, (0.0, 0.0)).zoom, MAX_ZOOM);
        assert_eq!(PHOTO.zoom_at(out, 0.0, (0.0, 0.0)).zoom, PHOTO.min_zoom());
    }

    #[test]
    fn panning_stops_at_the_edges() {
        let v = PHOTO.zoom_at(PHOTO.fit(), 1.0, (800.0, 450.0));
        assert!(PHOTO.can_pan(v) && !PHOTO.can_pan(PHOTO.fit()));
        let far = PHOTO.pan(v, 1e6, -1e6);
        let (x, y, w, h) = PHOTO.image_rect(far);
        assert_eq!((x, y + h, w), (0.0, 900.0, 4000.0));
        let back = PHOTO.pan(PHOTO.pan(v, 30.0, 40.0), -30.0, -40.0);
        assert!(close(back.center, v.center));
    }

    #[test]
    fn slider_round_trips() {
        for zoom in [0.1, 0.3, 1.0, 5.0, 8.0] {
            let there = PHOTO.zoom_from_slider(PHOTO.slider_from_zoom(zoom));
            assert!((there / zoom - 1.0).abs() < 1e-9);
        }
        assert_eq!(PHOTO.slider_from_zoom(64.0), 1.0);
    }

    #[test]
    fn animation_arrives_exactly_and_holds_its_anchor() {
        let at = (700.0, 500.0);
        let mut view = PHOTO.zoom_at(PHOTO.fit(), 1.0, (800.0, 450.0));
        let anchor = PHOTO.image_point(view, at);
        let animation = ZoomAnimation {
            zoom: 3.0,
            at,
            to_fit: false,
        };
        let mut frames = 0;
        loop {
            let (next, more) = animation.step(&PHOTO, view, 1.0 / 60.0);
            assert!(next.zoom >= view.zoom);
            assert!(close(PHOTO.image_point(next, at), anchor));
            view = next;
            frames += 1;
            if !more {
                break;
            }
        }
        assert_eq!(view.zoom, 3.0);
        assert!(frames < 30);
    }
}
