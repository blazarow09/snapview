//! Splits work on pixel rows over all processor cores.

/// Below this many bytes per thread, starting the thread costs more than it saves.
const MIN_BYTES: usize = 1 << 18;

/// Calls `work` with bands of whole rows and the number of each band's first row.
pub fn bands<T: Send>(data: &mut [T], row: usize, work: impl Fn(usize, &mut [T]) + Sync) {
    if row == 0 || data.is_empty() {
        return;
    }
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let threads = (size_of_val(data) / MIN_BYTES).clamp(1, cores);
    if threads == 1 {
        return work(0, data);
    }
    // More bands than threads, so that a busy core does not hold up the rest.
    let rows = (data.len() / row).div_ceil(threads * 4);
    let bands = std::sync::Mutex::new(data.chunks_mut(rows * row).enumerate());
    let next = || bands.lock().ok().and_then(|mut bands| bands.next());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some((i, band)) = next() {
                    work(i * rows, band);
                }
            });
        }
    });
}

/// Calls `work` with each row and its number.
pub fn rows<T: Send>(data: &mut [T], row: usize, work: impl Fn(usize, &mut [T]) + Sync) {
    bands(data, row, |first, band| band.chunks_exact_mut(row).enumerate().for_each(|(i, row)| work(first + i, row)));
}
