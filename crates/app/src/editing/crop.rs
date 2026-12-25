//! Moving and resizing the crop rectangle. Everything is in pixels of the uncropped image.

use crate::gfx::Rect;

/// Which sides a drag moves: -1 for left or top, 1 for right or bottom. Neither moves the whole rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle {
    pub x: i8,
    pub y: i8,
}

pub const MOVE: Handle = Handle { x: 0, y: 0 };

/// The handle under a point, given how close is close enough.
pub fn handle_at(rect: Rect, x: f32, y: f32, reach: f32) -> Option<Handle> {
    if !rect.inset(-reach, -reach).contains(x, y) {
        return None;
    }
    // On a tiny rectangle both sides are in reach; the nearer one wins.
    let side = |at: f32, low: f32, high: f32| match (at - low, high - at) {
        (a, b) if a < reach && a <= b => -1,
        (_, b) if b < reach => 1,
        _ => 0,
    };
    Some(Handle {
        x: side(x, rect.x, rect.right()),
        y: side(y, rect.y, rect.bottom()),
    })
}

/// The rectangle after dragging `handle` by `dx`, `dy` from where it was `start`. `ratio` is width / height.
pub fn drag(
    start: Rect,
    handle: Handle,
    dx: f32,
    dy: f32,
    ratio: Option<f32>,
    bounds: (f32, f32),
    min: f32,
) -> Rect {
    if handle == MOVE {
        let x = (start.x + dx).clamp(0.0, (bounds.0 - start.w).max(0.0));
        let y = (start.y + dy).clamp(0.0, (bounds.1 - start.h).max(0.0));
        return Rect { x, y, ..start };
    }
    // Size asked for along an axis, and the most that fits with the opposite side (or the middle) in place.
    let room = |from: f32, size: f32, bound: f32, side: i8| match side {
        -1 => from + size,
        1 => bound - from,
        _ => bound,
    };
    let max = (
        room(start.x, start.w, bounds.0, handle.x),
        room(start.y, start.h, bounds.1, handle.y),
    );
    let (mut w, mut h) = (
        start.w + dx * handle.x as f32,
        start.h + dy * handle.y as f32,
    );
    match ratio {
        None => {
            w = w.min(max.0).max(min.min(max.0));
            h = h.min(max.1).max(min.min(max.1));
        }
        Some(ratio) => {
            let wanted = match (handle.x, handle.y) {
                (0, _) => h * ratio,
                (_, 0) => w,
                _ => w.max(h * ratio),
            };
            let most = max.0.min(max.1 * ratio);
            w = wanted.min(most).max((min * ratio.max(1.0)).min(most));
            h = w / ratio;
        }
    }
    let place = |from: f32, before: f32, after: f32, bound: f32, side: i8| match side {
        -1 => from + before - after,
        1 => from,
        _ => (from + (before - after) / 2.0).clamp(0.0, (bound - after).max(0.0)),
    };
    Rect {
        x: place(start.x, start.w, w, bounds.0, handle.x),
        y: place(start.y, start.h, h, bounds.1, handle.y),
        w,
        h,
    }
}

/// The largest rectangle of a shape inside the image, around the middle of `rect` as far as possible.
pub fn largest(rect: Rect, ratio: f32, bounds: (f32, f32)) -> Rect {
    let w = bounds.0.min(bounds.1 * ratio);
    let h = w / ratio;
    let place = |from: f32, size: f32, new: f32, bound: f32| {
        (from + (size - new) / 2.0).clamp(0.0, (bound - new).max(0.0))
    };
    Rect {
        x: place(rect.x, rect.w, w, bounds.0),
        y: place(rect.y, rect.h, h, bounds.1),
        w,
        h,
    }
}

pub fn from_fractions(crop: Option<[f32; 4]>, bounds: (f32, f32)) -> Rect {
    let [x, y, w, h] = crop.unwrap_or([0.0, 0.0, 1.0, 1.0]);
    Rect::new(x * bounds.0, y * bounds.1, w * bounds.0, h * bounds.1)
}

/// None for the whole image, so that a crop dragged back out leaves no edit behind.
pub fn to_fractions(rect: Rect, bounds: (f32, f32)) -> Option<[f32; 4]> {
    let whole = rect.w > bounds.0 - 0.5 && rect.h > bounds.1 - 0.5;
    (!whole).then(|| {
        [
            rect.x / bounds.0,
            rect.y / bounds.1,
            rect.w / bounds.0,
            rect.h / bounds.1,
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMAGE: (f32, f32) = (400.0, 300.0);
    const START: Rect = Rect::new(100.0, 100.0, 200.0, 100.0);

    fn dragged(x: i8, y: i8, dx: f32, dy: f32, ratio: Option<f32>) -> Rect {
        drag(START, Handle { x, y }, dx, dy, ratio, IMAGE, 20.0)
    }

    #[test]
    fn free_drags_move_only_their_sides_and_stay_inside() {
        assert_eq!(
            dragged(1, 1, 30.0, 20.0, None),
            Rect::new(100.0, 100.0, 230.0, 120.0)
        );
        assert_eq!(
            dragged(-1, 0, 30.0, 20.0, None),
            Rect::new(130.0, 100.0, 170.0, 100.0)
        );
        assert_eq!(
            dragged(-1, -1, -500.0, -500.0, None),
            Rect::new(0.0, 0.0, 300.0, 200.0)
        );
        assert_eq!(
            dragged(1, 0, -500.0, 0.0, None),
            Rect::new(100.0, 100.0, 20.0, 100.0),
            "not below the minimum"
        );
        assert_eq!(
            dragged(0, 0, 500.0, -30.0, None),
            Rect::new(200.0, 70.0, 200.0, 100.0)
        );
    }

    #[test]
    fn a_ratio_holds_in_every_direction_and_at_the_edges() {
        for (x, y) in [
            (-1, -1),
            (0, -1),
            (1, -1),
            (-1, 0),
            (1, 0),
            (-1, 1),
            (0, 1),
            (1, 1),
        ] {
            for step in [-1000.0, -60.0, -7.0, 0.0, 33.0, 90.0, 1000.0] {
                for ratio in [1.0, 16.0 / 9.0, 9.0 / 16.0] {
                    let r = dragged(x, y, step, step / 2.0, Some(ratio));
                    assert!((r.w / r.h - ratio).abs() < 1e-3, "{r:?}");
                    let inside =
                        r.x >= -0.01 && r.y >= -0.01 && r.right() <= 400.01 && r.bottom() <= 300.01;
                    assert!(
                        inside && r.w >= 19.9 && r.h >= 19.9,
                        "{x} {y} {step} {ratio}: {r:?}"
                    );
                }
            }
        }
        assert_eq!(
            dragged(-1, -1, -20.0, 0.0, Some(2.0)),
            Rect::new(80.0, 90.0, 220.0, 110.0),
            "opposite corner stays"
        );
    }

    #[test]
    fn a_new_shape_is_as_large_as_possible_near_the_old_middle() {
        assert_eq!(
            largest(START, 1.0, IMAGE),
            Rect::new(50.0, 0.0, 300.0, 300.0)
        );
        assert_eq!(
            largest(Rect::new(0.0, 0.0, 50.0, 50.0), 0.5, IMAGE),
            Rect::new(0.0, 0.0, 150.0, 300.0)
        );
        assert_eq!(
            largest(START, 4.0, IMAGE),
            Rect::new(0.0, 100.0, 400.0, 100.0)
        );
    }

    #[test]
    fn handles_are_found_near_the_sides() {
        let at = |x, y| handle_at(START, x, y, 10.0);
        assert_eq!(at(95.0, 105.0), Some(Handle { x: -1, y: -1 }));
        assert_eq!(at(200.0, 203.0), Some(Handle { x: 0, y: 1 }));
        assert_eq!(at(200.0, 150.0), Some(MOVE));
        assert_eq!(at(80.0, 150.0), None);
        let tiny = Rect::new(0.0, 0.0, 8.0, 8.0);
        assert_eq!(
            handle_at(tiny, 7.0, 1.0, 10.0),
            Some(Handle { x: 1, y: -1 })
        );
    }

    #[test]
    fn fractions_round_trip_and_the_whole_image_is_no_crop() {
        let crop = to_fractions(START, IMAGE);
        assert_eq!(crop, Some([0.25, 1.0 / 3.0, 0.5, 1.0 / 3.0]));
        assert_eq!(from_fractions(crop, IMAGE), START);
        assert_eq!(to_fractions(from_fractions(None, IMAGE), IMAGE), None);
    }
}
