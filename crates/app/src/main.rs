#![windows_subsystem = "windows"]

mod app;
mod cache;
mod command;
mod debug;
mod decode;
mod editing;
mod events;
mod folder;
mod gfx;
mod gpu;
mod info;
mod loader;
mod orient;
mod original;
mod parallel;
mod picture;
mod placement;
mod player;
mod priority;
mod resample;
mod soft;
mod text;
mod theme;
mod thumbs;
mod trace;
mod ui;
mod uia;
mod view;
mod window;

use events::{Event, Notifier};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long the window waits for the image before it opens without it.
const PATIENCE: Duration = Duration::from_millis(200);

/// Decoding, the drawing tools and the window are prepared side by side; the window appears
/// together with the image. The graphics card comes later, see `soft`.
fn main() -> windows::core::Result<()> {
    trace::mark("main");
    priority::raise();
    let argument = std::env::args_os().nth(1);
    if let Some(done) = argument.as_deref().and_then(run_silently) {
        std::process::exit(if done.is_ok() { 0 } else { 1 });
    }
    let file = argument.map(PathBuf::from);
    let file = file.map(|path| std::path::absolute(&path).unwrap_or(path));

    let (notifier, events) = Notifier::new();
    let loader = loader::Loader::new(notifier.clone(), file.clone());
    let painter = notifier.clone();
    std::thread::spawn(move || painter.send(Event::SoftReady(soft::create_kit())));

    let theme = theme::Theme::system();
    let place = placement::choose();
    let window = window::create(&theme, place)?;
    trace::mark("window created");

    let app = app::App::new(window, theme, file, loader, notifier.clone(), events);
    notifier.attach(window);
    window::open(window, app, place.maximized);
    trace::mark("window open, still hidden");
    window::reveal(window, Instant::now() + PATIENCE);
    trace::mark("window on screen");
    priority::restore(window::is_loading(window));
    window::start_ole();
    trace::mark("ready for dialogs");
    window::run_message_loop();
    Ok(())
}

/// For installing and removing: `--register` offers this exe as an image viewer, `--make-default`
/// also makes it the default, `--unregister` takes both back. None for anything else, which is a
/// file to open.
fn run_silently(argument: &std::ffi::OsStr) -> Option<Result<(), String>> {
    if argument == "--register" {
        let exe = std::env::current_exe().map_err(|e| e.to_string());
        return Some(exe.and_then(|exe| registration().register(&exe)));
    }
    if argument == "--make-default" {
        return Some(make_default().map(drop));
    }
    (argument == "--unregister").then(|| registration().unregister())
}

/// Makes this exe the default for pictures. Opens Settings for the types that Windows lets only the
/// user change, and returns how many there are.
pub fn make_default() -> Result<usize, String> {
    let exe =
        std::env::current_exe().map_err(|e| format!("SnapView's own file was not found: {e}"))?;
    let left = registration().make_default(&exe)?;
    if left > 0 {
        shell::open_default_apps_settings()?;
    }
    Ok(left)
}

pub fn registration() -> shell::Registration {
    debug::registry_key().map_or_else(shell::Registration::current_user, |key| {
        shell::Registration::under(&key)
    })
}
