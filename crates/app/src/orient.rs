//! Quarter turns and mirroring, applied at draw time so that rotating never touches pixels.

use edit::Edits;

/// Mirror left-right first (if `mirror`), then turn clockwise `turns` quarter turns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Orient {
    pub turns: u8,
    pub mirror: bool,
}

impl Orient {
    pub fn from_exif(tag: u16) -> Self {
        let (turns, mirror) = match tag {
            2 => (0, true),
            3 => (2, false),
            4 => (2, true),
            5 => (3, true),
            6 => (1, false),
            7 => (1, true),
            8 => (3, false),
            _ => (0, false),
        };
        Self { turns, mirror }
    }

    /// Turns what is on screen by `quarters` clockwise quarter turns.
    pub fn turned(self, quarters: i32) -> Self {
        Self {
            turns: (self.turns as i32 + quarters).rem_euclid(4) as u8,
            mirror: self.mirror,
        }
    }

    pub fn swaps_axes(self) -> bool {
        self.turns % 2 == 1
    }

    pub fn size(self, width: u32, height: u32) -> (u32, u32) {
        if self.swaps_axes() {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// Where a stored image point is on screen, both as fractions of the image's size.
    pub fn place(self, (x, y): (f32, f32)) -> (f32, f32) {
        let m = self.matrix().map(|row| row.map(|v| v as f32));
        let (x, y) = (x - 0.5, y - 0.5);
        (
            m[0][0] * x + m[0][1] * y + 0.5,
            m[1][0] * x + m[1][1] * y + 0.5,
        )
    }

    /// Undoes `place`.
    pub fn unplace(self, (x, y): (f32, f32)) -> (f32, f32) {
        let m = self.matrix().map(|row| row.map(|v| v as f32));
        let (x, y) = (x - 0.5, y - 0.5);
        (
            m[0][0] * x + m[1][0] * y + 0.5,
            m[0][1] * x + m[1][1] * y + 0.5,
        )
    }

    /// The same as edits, which turn first and mirror after.
    pub fn as_edits(self) -> Edits {
        let sideways = self.turns % 2 == 1;
        Edits {
            quarter_turns: self.turns,
            flip_h: self.mirror && !sideways,
            flip_v: self.mirror && sideways,
            ..Edits::default()
        }
    }

    /// Row-major 2x2 matrix taking stored image axes to screen axes (y down).
    pub fn matrix(self) -> [[i32; 2]; 2] {
        let m = if self.mirror { -1 } else { 1 };
        match self.turns {
            0 => [[m, 0], [0, 1]],
            1 => [[0, -1], [m, 0]],
            2 => [[-m, 0], [0, -1]],
            _ => [[0, 1], [-m, 0]],
        }
    }
}

/// The orientation tag of an EXIF block, with or without the `Exif\0\0` prefix.
pub fn exif_orientation(exif: &[u8]) -> Option<u16> {
    const ORIENTATION: u16 = 0x0112;
    let tiff = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
    let little = match tiff.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |at: usize| {
        let b: [u8; 2] = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    };
    let u32_at = |at: usize| {
        let b: [u8; 4] = tiff.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    };
    let ifd = u32_at(4)? as usize;
    (0..u16_at(ifd)? as usize)
        .map(|i| ifd + 2 + i * 12)
        .find(|&entry| u16_at(entry) == Some(ORIENTATION))
        .and_then(|entry| u16_at(entry + 8))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the stored top-left corner and the pixel to its right end up, per the EXIF specification.
    #[test]
    fn exif_tags_place_the_first_row_and_column() {
        // tag -> (screen side of row 0, screen side of column 0)
        let expected = [
            (1, "top", "left"),
            (2, "top", "right"),
            (3, "bottom", "right"),
            (4, "bottom", "left"),
            (5, "left", "top"),
            (6, "right", "top"),
            (7, "right", "bottom"),
            (8, "left", "bottom"),
        ];
        let side = |x: i32, y: i32| match (x, y) {
            (0, -1) => "top",
            (0, 1) => "bottom",
            (-1, 0) => "left",
            _ => "right",
        };
        for (tag, row0, col0) in expected {
            let m = Orient::from_exif(tag).matrix();
            assert_eq!(side(-m[0][1], -m[1][1]), row0, "row 0 of tag {tag}");
            assert_eq!(side(-m[0][0], -m[1][0]), col0, "column 0 of tag {tag}");
        }
    }

    #[test]
    fn four_turns_are_identity_and_swap_sizes() {
        let o = Orient::from_exif(7);
        assert_eq!(o.turned(4), o);
        assert_eq!(o.turned(-1).turned(1), o);
        assert_eq!(o.size(40, 30), (30, 40));
        assert_eq!(o.turned(1).size(40, 30), (40, 30));
    }

    #[test]
    fn points_and_edits_agree_for_every_orientation() {
        // One dark pixel in the stored top left corner, the rest white.
        let mut stored = pixels::Pixels {
            width: 3,
            height: 2,
            data: vec![255; 24],
        };
        stored.data[..3].fill(0);
        for tag in 1..=8 {
            let o = Orient::from_exif(tag);
            let shown = edit::apply(&stored, &o.as_edits());
            assert_eq!((shown.width, shown.height), o.size(3, 2));
            let (x, y) = o.place((0.5 / 3.0, 0.5 / 2.0));
            let (px, py) = (
                (x * shown.width as f32) as u32,
                (y * shown.height as f32) as u32,
            );
            assert_eq!(
                shown.data[((py * shown.width + px) * 4) as usize],
                0,
                "tag {tag}"
            );
            let back = o.unplace((x, y));
            assert!(
                (back.0 - 0.5 / 3.0).abs() < 1e-5 && (back.1 - 0.25).abs() < 1e-5,
                "tag {tag}"
            );
        }
    }

    #[test]
    fn reads_the_orientation_tag_in_both_byte_orders() {
        let le = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0";
        let be = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x08\0\0";
        assert_eq!(exif_orientation(le), Some(6));
        assert_eq!(exif_orientation(be), Some(8));
        assert_eq!(exif_orientation(&le[..20]), None);
        assert_eq!(exif_orientation(b"II*\0\xff\xff\xff\xff"), None);
    }
}
