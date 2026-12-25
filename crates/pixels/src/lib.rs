/// A decoded image: BGRA8, premultiplied alpha, rows tightly packed (`width * 4` bytes), sRGB.
#[derive(Clone, Debug, PartialEq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}
