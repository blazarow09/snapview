//! Opens one of the system's windows, for checking by eye what the tests cannot see.
//!
//! `cargo run -p shell --example dialogs -- <open|save|print|share|open-with|properties> <picture>`
//!
//! With a number of seconds as the third argument the window is described, photographed (see
//! `support::save_picture`) and cancelled after that time.

#[path = "../tests/support/mod.rs"]
mod support;

use std::path::PathBuf;
use std::time::Duration;

use pixels::Pixels;
use shell::SaveType;
use support::{Window, cancel_popups, pump};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOW, ShowWindow};

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [action, file, rest @ ..] = arguments.as_slice() else {
        eprintln!(
            "usage: dialogs <open|save|print|share|open-with|properties> <picture> [seconds]"
        );
        return;
    };
    let file = PathBuf::from(file);
    let seconds: Option<u64> = rest.first().and_then(|text| text.parse().ok());

    unsafe { OleInitialize(None) }.unwrap();
    let window = Window::new();
    let owner = window.0;
    let _ = unsafe { ShowWindow(owner, SW_SHOW) };
    pump(Duration::from_millis(300));

    let raw_owner = owner.0 as usize;
    if let Some(seconds) = seconds {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(seconds));
            cancel_popups(raw_owner);
            // Takes a window that refused to close down with this one.
            std::thread::sleep(Duration::from_secs(5));
            std::process::exit(1);
        });
    }
    match action.as_str() {
        "open" => println!("{:?}", shell::open_image_dialog(owner)),
        "save" => {
            let types = [
                SaveType {
                    name: "JPEG",
                    extensions: &["jpg", "jpeg"],
                },
                SaveType {
                    name: "PNG",
                    extensions: &["png"],
                },
            ];
            println!("{:?}", shell::save_image_dialog(owner, &file, &types));
        }
        "print" => {
            let (width, height) = (1200, 800);
            let data = (0..width * height)
                .flat_map(|index| {
                    [
                        (index % width / 5) as u8,
                        (index / width / 4) as u8,
                        90,
                        255,
                    ]
                })
                .collect();
            let image = Pixels {
                width,
                height,
                data,
            };
            println!("{:?}", shell::print_image(owner, &image, "SnapView test"));
        }
        "share" => println!("{:?}", shell::share_file(owner, &file)),
        "open-with" => println!("{:?}", shell::show_open_with_dialog(owner, &file)),
        "properties" => println!("{:?}", shell::show_properties(owner, &file)),
        other => eprintln!("unknown action {other}"),
    }
    // The share sheet and the Properties window outlive the call.
    pump(Duration::from_secs(
        seconds.map_or(60, |seconds| seconds + 2),
    ));
    drop(window);
    unsafe { OleUninitialize() };
}
