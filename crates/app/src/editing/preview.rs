//! Applies edits at screen resolution on a thread of its own. Only the newest request counts, so
//! dragging a slider never queues up work.

use crate::editing::FILTERS;
use crate::picture::Picture;
use edit::Edits;
use pixels::Pixels;
use std::sync::{Arc, Condvar, Mutex};

/// Preview sizes are powers of this fraction of the real size, so that a window being resized does
/// not need a new reduced copy for every pixel.
const SCALE_STEP: f64 = 0.8;
/// Longer side of the filter samples.
const SAMPLE: f64 = 180.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub edits: Edits,
    /// How often the image is reduced by `SCALE_STEP`.
    pub step: i32,
}

pub enum Done {
    Preview(Request, Pixels),
    /// Samples in the order of `FILTERS`, for an image with these edits.
    Samples(Vec<Pixels>),
}

/// The smallest step that has a pixel for every one on screen. `fit` is the zoom it is shown at.
pub fn step_for(fit: f64) -> i32 {
    if fit >= 1.0 {
        0
    } else {
        (fit.ln() / SCALE_STEP.ln() + 1e-9).floor() as i32
    }
}

#[derive(Default)]
struct Waiting {
    preview: Option<Request>,
    samples: Option<Edits>,
    closed: bool,
}

pub struct Previewer {
    waiting: Arc<(Mutex<Waiting>, Condvar)>,
}

impl Previewer {
    pub fn new(picture: Arc<Picture>, done: impl Fn(Done) + Send + 'static) -> Self {
        let waiting: Arc<(Mutex<Waiting>, Condvar)> = Arc::default();
        let shared = waiting.clone();
        std::thread::spawn(move || {
            let mut reduced: Option<(i32, Pixels)> = None;
            loop {
                let mut state = shared.0.lock().unwrap();
                while !state.closed && state.preview.is_none() && state.samples.is_none() {
                    state = shared.1.wait(state).unwrap();
                }
                if state.closed {
                    return;
                }
                if let Some(request) = state.preview.take() {
                    drop(state);
                    if reduced
                        .as_ref()
                        .is_none_or(|(step, _)| *step != request.step)
                    {
                        reduced = Some((
                            request.step,
                            reduce(&picture, SCALE_STEP.powi(request.step)),
                        ));
                    }
                    if let Some((_, base)) = &reduced {
                        let pixels = edit::apply(base, &request.edits);
                        done(Done::Preview(request, pixels));
                    }
                } else if let Some(edits) = state.samples.take() {
                    drop(state);
                    let longer = f64::from(picture.width.max(picture.height));
                    let base = edit::apply(&reduce(&picture, (SAMPLE / longer).min(1.0)), &edits);
                    let filtered = |&(_, filter)| {
                        edit::apply(
                            &base,
                            &Edits {
                                filter,
                                ..Edits::default()
                            },
                        )
                    };
                    done(Done::Samples(FILTERS.iter().map(filtered).collect()));
                }
            }
        });
        Self { waiting }
    }

    pub fn request(&self, request: Request) {
        self.waiting.0.lock().unwrap().preview = Some(request);
        self.waiting.1.notify_all();
    }

    pub fn request_samples(&self, edits: Edits) {
        self.waiting.0.lock().unwrap().samples = Some(edits);
        self.waiting.1.notify_all();
    }
}

impl Drop for Previewer {
    fn drop(&mut self) {
        self.waiting.0.lock().unwrap().closed = true;
        self.waiting.1.notify_all();
    }
}

fn reduce(picture: &Picture, scale: f64) -> Pixels {
    let source = &picture.levels[picture.level_for(scale)];
    let side = |size: u32| ((f64::from(size) * scale).round() as u32).max(1);
    let (width, height) = (side(picture.width), side(picture.height));
    if (width, height) == (source.width, source.height) {
        return source.clone();
    }
    edit::resize(source, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orient::Orient;
    use std::sync::mpsc::channel;

    #[test]
    fn previews_have_a_pixel_for_every_one_on_screen() {
        for fit in [1.0, 0.99, 0.8, 0.5, 0.33, 0.02] {
            let scale = SCALE_STEP.powi(step_for(fit));
            assert!(
                scale >= fit - 1e-6 && scale * SCALE_STEP < fit + 1e-6,
                "{fit} {scale}"
            );
        }
        assert_eq!(step_for(3.0), 0);
    }

    #[test]
    fn the_newest_request_wins() {
        let base = Pixels {
            width: 600,
            height: 400,
            data: vec![128; 600 * 400 * 4],
        };
        let picture = Arc::new(Picture::new(600, 400, base, false, Orient::default()));
        let (sender, results) = channel();
        let previewer = Previewer::new(picture, move |done| sender.send(done).unwrap());
        let request = |straighten| Request {
            edits: Edits {
                straighten,
                ..Edits::default()
            },
            step: 2,
        };
        (0..=30).for_each(|degrees| previewer.request(request(degrees as f32)));
        let mut finished = 0;
        loop {
            let Done::Preview(done, pixels) = results.recv().unwrap() else {
                panic!("not asked for")
            };
            finished += 1;
            assert_eq!(
                (pixels.width, pixels.height),
                edit::output_size((384, 256), &done.edits)
            );
            if done == request(30.0) {
                break;
            }
        }
        assert!(finished < 31, "requests are skipped");
    }
}
