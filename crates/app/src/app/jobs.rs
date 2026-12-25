//! Work that must not hold up the window, and how its outcome is told.

use super::{App, Effect, Timer};
use crate::events::Event;
use crate::ui::motion::Motion;
use crate::ui::tokens;
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::HWND;

/// What to do with a result, once the state is at hand again.
pub type Then = Box<dyn FnOnce(&mut App)>;

/// A short message that goes away by itself.
pub(super) struct Toast {
    pub text: String,
    pub shown: Motion,
}

impl App {
    /// Runs `work` on this thread while the state is released: for system dialogs, and for
    /// everything else that lets Windows call back into the window.
    pub(super) fn ask<R: 'static>(
        &mut self,
        work: impl FnOnce(HWND) -> R + 'static,
        then: impl FnOnce(&mut App, R) + 'static,
    ) {
        self.effects.push(Effect::Ask(Box::new(move |window| {
            let result = work(window);
            Box::new(move |app: &mut App| then(app, result))
        })));
    }

    pub(super) fn in_background<R: Send + 'static>(
        &self,
        work: impl FnOnce() -> R + Send + 'static,
        then: impl FnOnce(&mut App, R) + Send + 'static,
    ) {
        let notifier = self.notifier.clone();
        std::thread::spawn(move || {
            let result = work();
            notifier.send(Event::Done(Box::new(move |app| then(app, result))));
        });
    }

    /// Like `in_background`, for work the user waits for. `what` is on screen meanwhile and no
    /// other such work can start.
    pub(super) fn wait_for<R: Send + 'static>(
        &mut self,
        what: &'static str,
        work: impl FnOnce() -> R + Send + 'static,
        then: impl FnOnce(&mut App, R) + 'static,
    ) {
        self.busy = Some(what);
        self.start_busy_sign();
        // `then` stays on this thread; only the result travels.
        let result = Arc::new(Mutex::new(None));
        let done = result.clone();
        self.after_wait = Some(Box::new(move |app| {
            if let Some(result) = result.lock().unwrap().take() {
                then(app, result);
            }
        }));
        self.in_background(
            move || *done.lock().unwrap() = Some(work()),
            |app, ()| {
                app.busy = None;
                if let Some(then) = app.after_wait.take() {
                    then(app);
                }
                if app.question.is_some() {
                    app.close_when_idle = false;
                }
                if app.busy.is_none() && std::mem::take(&mut app.close_when_idle) {
                    app.effects.push(Effect::Close);
                }
                app.invalidate();
            },
        );
    }

    pub(super) fn say(&mut self, text: impl Into<String>) {
        self.show_toast(text.into(), tokens::TOAST);
    }

    /// Keeps the window open: nobody would see what went wrong.
    pub(super) fn complain(&mut self, text: impl Into<String>) {
        self.close_when_idle = false;
        self.show_toast(text.into(), tokens::TOAST_ERROR);
    }

    pub(super) fn complain_about<T>(&mut self, result: Result<T, String>) -> Option<T> {
        result.map_err(|why| self.complain(why)).ok()
    }

    fn show_toast(&mut self, text: String, time: std::time::Duration) {
        let mut shown = Motion::at(if self.toast.is_some() || self.by_keyboard {
            1.0
        } else {
            0.0
        });
        shown.go(1.0, tokens::FLYOUT_IN);
        self.toast = Some(Toast { text, shown });
        self.start_timer(Timer::Toast, time);
        self.invalidate();
    }

    pub(super) fn start_busy_sign(&mut self) {
        self.busy_since = std::time::Instant::now();
        self.start_timer(Timer::Busy, std::time::Duration::from_millis(33));
        self.invalidate();
    }
}
