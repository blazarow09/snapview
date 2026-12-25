//! From premultiplied pixels to what file formats store.

use pixels::Pixels;

pub fn is_opaque(image: &Pixels) -> bool {
    image.data.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
}

/// BGR without alpha, on a white page.
pub fn on_white(image: &Pixels) -> Vec<u8> {
    let pixels = image.data.as_chunks::<4>().0;
    pixels.iter().flat_map(|p| [0, 1, 2].map(|c| p[c].saturating_add(255 - p[3]))).collect()
}

/// BGRA with colours independent of alpha.
pub fn straight(image: &Pixels) -> Vec<u8> {
    let mut data = image.data.clone();
    for pixel in data.as_chunks_mut::<4>().0.iter_mut().filter(|p| p[3] != 255) {
        let [b, g, r, alpha] = pixel.map(u32::from);
        let whole = |v: u32| (v * 255 + alpha / 2).checked_div(alpha).unwrap_or(0).min(255) as u8;
        *pixel = [whole(b), whole(g), whole(r), pixel[3]];
    }
    data
}
