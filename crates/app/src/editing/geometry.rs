//! Changing an image's shape without moving what was drawn on it: strokes are kept in pixels of the
//! final image, so every change of turns, tilt or crop has to carry them along.

use edit::Edits;

type Point = [f32; 2];

/// Size after turns, flips and straightening, which the crop is a part of.
pub fn uncropped(size: (u32, u32), edits: &Edits) -> (u32, u32) {
    edit::output_size(
        size,
        &Edits {
            strokes: Vec::new(),
            crop: None,
            ..edits.clone()
        },
    )
}

/// The steps from the turned and flipped image to the final one.
struct Frame {
    turned: Point,
    straight: Point,
    crop: Point,
    sin: f32,
    cos: f32,
}

impl Frame {
    fn new(size: (u32, u32), edits: &Edits) -> Self {
        let turned = if edits.quarter_turns % 2 == 1 {
            (size.1, size.0)
        } else {
            size
        };
        let straight = uncropped(size, edits);
        let [x, y, ..] = edits.crop.unwrap_or_default();
        let (sin, cos) = edits.straighten.to_radians().sin_cos();
        Self {
            turned: [turned.0 as f32, turned.1 as f32],
            straight: [straight.0 as f32, straight.1 as f32],
            crop: [
                (x * straight.0 as f32).round(),
                (y * straight.1 as f32).round(),
            ],
            sin,
            cos,
        }
    }

    fn to_turned(&self, [x, y]: Point) -> Point {
        let (x, y) = (
            x + self.crop[0] - self.straight[0] / 2.0,
            y + self.crop[1] - self.straight[1] / 2.0,
        );
        [
            x * self.cos + y * self.sin + self.turned[0] / 2.0,
            y * self.cos - x * self.sin + self.turned[1] / 2.0,
        ]
    }

    fn to_final(&self, [x, y]: Point) -> Point {
        let (x, y) = (x - self.turned[0] / 2.0, y - self.turned[1] / 2.0);
        [
            x * self.cos - y * self.sin + self.straight[0] / 2.0 - self.crop[0],
            x * self.sin + y * self.cos + self.straight[1] / 2.0 - self.crop[1],
        ]
    }
}

/// Moves strokes along with a change of tilt or crop. `size` is the image's before all edits.
pub fn reshape(edits: &mut Edits, size: (u32, u32), change: impl FnOnce(&mut Edits)) {
    let before = Frame::new(size, edits);
    change(edits);
    let after = Frame::new(size, edits);
    move_points(edits, |p| after.to_final(before.to_turned(p)));
}

/// Strokes as they lie on the uncropped image, for showing them while cropping.
pub fn crop_origin(size: (u32, u32), edits: &Edits) -> (f32, f32) {
    let [x, y] = Frame::new(size, edits).crop;
    (x, y)
}

fn move_points(edits: &mut Edits, place: impl Fn(Point) -> Point) {
    edits
        .strokes
        .iter_mut()
        .flat_map(|s| &mut s.points)
        .for_each(|p| *p = place(*p));
}

/// Turns the result as it is on screen.
pub fn turn(edits: &mut Edits, size: (u32, u32), clockwise: bool) {
    let (width, height) = edit::output_size(size, edits);
    let (width, height) = (width as f32, height as f32);
    edits.quarter_turns = (edits.quarter_turns + if clockwise { 1 } else { 3 }) % 4;
    // Flips come after the turns, and a turn makes left-right out of top-bottom.
    std::mem::swap(&mut edits.flip_h, &mut edits.flip_v);
    edits.crop = edits.crop.map(|[x, y, w, h]| {
        if clockwise {
            [1.0 - y - h, x, h, w]
        } else {
            [y, 1.0 - x - w, h, w]
        }
    });
    move_points(edits, |[x, y]| {
        if clockwise {
            [height - y, x]
        } else {
            [y, width - x]
        }
    });
}

/// Mirrors the result as it is on screen, left-right or top-bottom.
pub fn flip(edits: &mut Edits, size: (u32, u32), horizontal: bool) {
    let (width, height) = edit::output_size(size, edits);
    edits.straighten = -edits.straighten;
    if horizontal {
        edits.flip_h = !edits.flip_h;
        edits.crop = edits.crop.map(|[x, y, w, h]| [1.0 - x - w, y, w, h]);
        move_points(edits, |[x, y]| [width as f32 - x, y]);
    } else {
        edits.flip_v = !edits.flip_v;
        edits.crop = edits.crop.map(|[x, y, w, h]| [x, 1.0 - y - h, w, h]);
        move_points(edits, |[x, y]| [x, height as f32 - y]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use edit::Stroke;
    use pixels::Pixels;

    const SIZE: (u32, u32) = (160, 100);
    const SPOT: Point = [50.0, 30.0];

    /// White with a black spot around `SPOT`.
    fn image() -> Pixels {
        let (width, height) = SIZE;
        let shade = |x: u32, y: u32| {
            let near = (x as f32 + 0.5 - SPOT[0]).hypot(y as f32 + 0.5 - SPOT[1]) < 4.0;
            if near { 0 } else { 255 }
        };
        let data = (0..width * height)
            .flat_map(|i| {
                let v = shade(i % width, i / width);
                [v, v, v, 255]
            })
            .collect();
        Pixels {
            width,
            height,
            data,
        }
    }

    /// The middle of the dark pixels.
    fn spot(image: &Pixels) -> Point {
        let mut sum = [0.0; 3];
        for (i, px) in image.data.as_chunks::<4>().0.iter().enumerate() {
            let dark = (255 - px[0]) as f32;
            let (x, y) = (i as u32 % image.width, i as u32 / image.width);
            sum = [
                sum[0] + dark * (x as f32 + 0.5),
                sum[1] + dark * (y as f32 + 0.5),
                sum[2] + dark,
            ];
        }
        [sum[0] / sum[2], sum[1] / sum[2]]
    }

    fn check(edits: &Edits, what: &str) {
        let bare = Edits {
            strokes: Vec::new(),
            ..edits.clone()
        };
        let there = spot(&edit::apply(&image(), &bare));
        let stroke = edits.strokes[0].points[0];
        let off = (there[0] - stroke[0]).hypot(there[1] - stroke[1]);
        assert!(off < 0.8, "{what}: spot {there:?}, stroke {stroke:?}");
    }

    #[test]
    fn strokes_stay_on_what_they_mark() {
        let stroke = Stroke {
            points: vec![SPOT],
            width: 3.0,
            color: [255, 0, 0, 255],
        };
        let mut e = Edits {
            strokes: vec![stroke],
            ..Edits::default()
        };
        check(&e, "start");
        reshape(&mut e, SIZE, |e| e.crop = Some([0.1, 0.05, 0.7, 0.8]));
        check(&e, "crop");
        turn(&mut e, SIZE, true);
        check(&e, "turn right");
        reshape(&mut e, SIZE, |e| e.straighten = 12.0);
        check(&e, "straighten");
        flip(&mut e, SIZE, true);
        check(&e, "flip left-right");
        turn(&mut e, SIZE, true);
        check(&e, "turn right after a flip");
        flip(&mut e, SIZE, false);
        check(&e, "flip top-bottom");
        turn(&mut e, SIZE, false);
        check(&e, "turn left");
        reshape(&mut e, SIZE, |e| (e.straighten, e.crop) = (-5.0, None));
        check(&e, "crop and tilt together");
    }

    #[test]
    fn turning_and_flipping_back_changes_nothing() {
        let start = Edits {
            crop: Some([0.25, 0.5, 0.5, 0.25]),
            straighten: 8.0,
            ..Edits::default()
        };
        let mut e = start.clone();
        (0..4).for_each(|_| turn(&mut e, SIZE, true));
        assert_eq!(e, start);
        turn(&mut e, SIZE, true);
        turn(&mut e, SIZE, false);
        flip(&mut e, SIZE, true);
        flip(&mut e, SIZE, true);
        assert_eq!(e, start);
    }

    #[test]
    fn a_turn_shows_the_same_part() {
        let mut e = Edits {
            crop: Some([0.0, 0.0, 0.5, 0.5]),
            ..Edits::default()
        };
        let before = edit::apply(&image(), &e);
        turn(&mut e, SIZE, true);
        let turned = edit::apply(
            &before,
            &Edits {
                quarter_turns: 1,
                ..Edits::default()
            },
        );
        assert_eq!(edit::apply(&image(), &e), turned);
    }
}
