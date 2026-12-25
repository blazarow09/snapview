//! The numbers in the "Resize image" dialog.

/// JPEG cannot store more, and other formats are rarely readable beyond it.
const MAX_SIDE: u32 = 65_500;
const MAX_PIXELS: u64 = 300_000_000;
const _: () = assert!(MAX_PIXELS <= edit::MAX_PIXELS);

pub const WIDTH: usize = 0;
pub const HEIGHT: usize = 1;

pub struct ResizeForm {
    original: (u32, u32),
    /// What is typed as width and height.
    pub fields: [String; 2],
    pub keep_shape: bool,
    pub focus: usize,
    /// Everything in the focused field is marked, so typing replaces it.
    pub marked: bool,
}

impl ResizeForm {
    pub fn new(width: u32, height: u32) -> Self {
        let fields = [width.to_string(), height.to_string()];
        Self {
            original: (width, height),
            fields,
            keep_shape: true,
            focus: WIDTH,
            marked: true,
        }
    }

    pub fn focus(&mut self, field: usize) {
        self.focus = field;
        self.marked = true;
    }

    pub fn digit(&mut self, digit: u8) {
        let field = &mut self.fields[self.focus];
        if std::mem::take(&mut self.marked) {
            field.clear();
        }
        if field.len() < 5 {
            field.push((b'0' + digit) as char);
        }
        self.follow();
    }

    pub fn backspace(&mut self) {
        let field = &mut self.fields[self.focus];
        if std::mem::take(&mut self.marked) {
            field.clear();
        } else {
            field.pop();
        }
        self.follow();
    }

    pub fn toggle_shape(&mut self) {
        self.keep_shape = !self.keep_shape;
        self.follow();
    }

    pub fn set_percent(&mut self, percent: u32) {
        let (width, height) = self.original;
        let part = |size: u32| {
            ((size as u64 * percent as u64 + 50) / 100)
                .max(1)
                .to_string()
        };
        self.fields = [part(width), part(height)];
        self.marked = true;
    }

    /// Keeps the other field in proportion.
    fn follow(&mut self) {
        if !self.keep_shape {
            return;
        }
        let (width, height) = (self.original.0 as f64, self.original.1 as f64);
        let ratio = if self.focus == WIDTH {
            height / width
        } else {
            width / height
        };
        self.fields[1 - self.focus] = match self.fields[self.focus].parse::<f64>() {
            Ok(value) if value > 0.0 => (value * ratio).round().max(1.0).to_string(),
            _ => String::new(),
        };
    }

    /// The new size, or why it cannot be used.
    pub fn size(&self) -> Result<(u32, u32), &'static str> {
        let side = |field: &String| field.parse::<u32>().ok().filter(|&v| v > 0);
        let (Some(width), Some(height)) = (side(&self.fields[WIDTH]), side(&self.fields[HEIGHT]))
        else {
            return Err("Enter a width and a height.");
        };
        if width > MAX_SIDE || height > MAX_SIDE || width as u64 * height as u64 > MAX_PIXELS {
            return Err("That is too large.");
        }
        Ok((width, height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(form: &mut ResizeForm, digits: &str) {
        digits.bytes().for_each(|d| form.digit(d - b'0'));
    }

    #[test]
    fn typing_replaces_and_the_other_side_follows() {
        let mut form = ResizeForm::new(4000, 3000);
        typed(&mut form, "1000");
        assert_eq!(form.size(), Ok((1000, 750)));
        form.backspace();
        assert_eq!(form.size(), Ok((100, 75)));
        form.focus(HEIGHT);
        typed(&mut form, "300");
        assert_eq!(form.size(), Ok((400, 300)));
        form.toggle_shape();
        typed(&mut form, "0");
        assert_eq!(form.size(), Ok((400, 3000)));
        form.toggle_shape();
        assert_eq!(form.size(), Ok((4000, 3000)));
    }

    #[test]
    fn impossible_sizes_are_refused() {
        let mut form = ResizeForm::new(100, 1);
        typed(&mut form, "10");
        assert_eq!(form.size(), Ok((10, 1)), "never zero");
        form.backspace();
        form.backspace();
        assert!(form.size().is_err() && form.fields[HEIGHT].is_empty());
        form.set_percent(50);
        assert_eq!(form.size(), Ok((50, 1)));
        form.toggle_shape();
        typed(&mut form, "99999");
        assert!(form.size().is_err());
    }
}
