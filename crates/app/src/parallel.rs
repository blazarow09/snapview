//! Splitting row work over the cores with scoped threads.

use std::sync::OnceLock;

fn threads() -> usize {
    static COUNT: OnceLock<usize> = OnceLock::new();
    *COUNT.get_or_init(|| std::thread::available_parallelism().map_or(4, |n| n.get().clamp(1, 12)))
}

/// Calls `work(first_row, rows)` on bands of whole rows. Small buffers stay on the calling thread.
pub fn rows(data: &mut [u8], row_bytes: usize, work: impl Fn(usize, &mut [u8]) + Sync) {
    const MIN_BAND_BYTES: usize = 256 * 1024;
    if row_bytes == 0 || data.is_empty() {
        return;
    }
    let bands = (data.len() / MIN_BAND_BYTES).clamp(1, threads());
    let band_rows = (data.len() / row_bytes).div_ceil(bands).max(1);
    if bands == 1 {
        return work(0, data);
    }
    std::thread::scope(|scope| {
        for (i, band) in data.chunks_mut(band_rows * row_bytes).enumerate() {
            let work = &work;
            scope.spawn(move || work(i * band_rows, band));
        }
    });
}
