//! Everything that talks to the Windows shell. `HWND`s are the app's main window.
//!
//! Errors are sentences meant to be shown to the user.
//!
//! # Threads
//!
//! Every function enters a single-threaded COM apartment for the duration of the call, so it works
//! on the UI thread and on a worker thread, but not on a thread that already joined the
//! multi-threaded apartment. The dialogs run their own message loop until they are closed.
//!
//! [`share_file`] and [`App::open`] return before Windows is done with the file. Call them on the UI
//! thread, which must have initialised COM itself (`OleInitialize`) and keep pumping messages.

mod clipboard;
mod com;
mod explorer;
mod file_dialog;
mod formats;
mod open_with;
mod print;
mod raster;
mod recycle;
mod registration;
mod share;
mod wallpaper;

pub use clipboard::{ClipboardImage, copy_image, copy_path, copy_text};
pub use explorer::{show_in_explorer, show_properties};
pub use file_dialog::{SaveType, open_image_dialog, save_image_dialog};
pub use formats::{FORMATS, Format, is_image};
pub use open_with::{App, apps_for, show_open_with_dialog};
pub use print::{PrintOutcome, print_image};
pub use recycle::{DeleteOutcome, delete_file};
pub use registration::{Registration, open_default_apps_settings};
pub use share::share_file;
pub use wallpaper::{set_desktop_background, set_lock_screen};
