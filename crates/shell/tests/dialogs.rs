//! Opens the real dialogs on an invisible desktop and closes them again.

mod support;

use pixels::Pixels;
use shell::{PrintOutcome, SaveType, apps_for, open_image_dialog, print_image, save_image_dialog};
use support::{on_hidden_desktop, scratch, use_windows_file_dialogs, write_test_picture};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

const TYPES: &[SaveType] = &[
    SaveType {
        name: "JPEG",
        extensions: &["jpg", "jpeg"],
    },
    SaveType {
        name: "PNG",
        extensions: &["png"],
    },
];

fn with_windows_dialogs<T>(action: impl FnOnce() -> T) -> T {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.unwrap();
    use_windows_file_dialogs();
    let result = action();
    unsafe { CoUninitialize() };
    result
}

#[test]
fn open_dialog_can_be_cancelled() {
    let mut shown = 0;
    let show = |owner| with_windows_dialogs(|| open_image_dialog(owner));
    let chosen = on_hidden_desktop("open", show, |dialog| {
        shown += 1;
        assert!(
            dialog
                .texts
                .iter()
                .any(|text| text.starts_with("All pictures"))
        );
        dialog.cancel();
    });
    assert_eq!((chosen, shown), (Ok(None), 1));
}

#[test]
fn save_dialog_starts_with_the_suggested_name() {
    let folder = scratch("save");
    let suggested = folder.join("photo.v2.png");
    let save = |answer: &str| {
        on_hidden_desktop(
            "save",
            |owner| with_windows_dialogs(|| save_image_dialog(owner, &suggested, TYPES)),
            |dialog| dialog.click(answer),
        )
    };
    assert_eq!(save("&Save"), Ok(Some(suggested.clone())));
    assert_eq!(save("Cancel"), Ok(None));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn save_dialog_keeps_to_the_offered_extensions() {
    let folder = scratch("extension");
    let save_as = |typed: &str| {
        on_hidden_desktop(
            "extension",
            |owner| with_windows_dialogs(|| save_image_dialog(owner, &folder.join("a.png"), TYPES)),
            |dialog| {
                dialog.type_over("a.png", typed);
                dialog.click("&Save");
            },
        )
    };
    assert_eq!(save_as("typed"), Ok(Some(folder.join("typed.png"))));
    assert_eq!(save_as("typed.xyz"), Ok(Some(folder.join("typed.xyz.png"))));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn save_dialog_asks_before_replacing_a_file() {
    let folder = scratch("replace");
    let existing = folder.join("photo.png");
    write_test_picture(&existing);
    let mut titles = Vec::new();
    let chosen = on_hidden_desktop(
        "replace",
        |owner| with_windows_dialogs(|| save_image_dialog(owner, &existing, TYPES)),
        |dialog| {
            titles.push(dialog.title.clone());
            dialog.click(if titles.len() == 1 { "&Save" } else { "&Yes" });
        },
    );
    assert_eq!(chosen, Ok(Some(existing)));
    assert_eq!(titles.len(), 2, "{titles:?}");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn print_dialog_can_be_cancelled() {
    let image = Pixels {
        width: 300,
        height: 200,
        data: vec![255; 300 * 200 * 4],
    };
    let mut shown = 0;
    let outcome = on_hidden_desktop(
        "print",
        |owner| print_image(owner, &image, "SnapView test"),
        |dialog| {
            shown += 1;
            dialog.cancel();
        },
    );
    assert_eq!((outcome, shown), (Ok(PrintOutcome::Cancelled), 1));
}

#[test]
fn lists_applications_with_icons() {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.unwrap();
    for extension in ["png", "jpg", "webp"] {
        let apps = apps_for(format!("picture.{extension}").as_ref()).unwrap();
        assert!(!apps.is_empty());
        for app in &apps {
            let icon = app.icon(32);
            println!(
                "{extension}: {} {:?}",
                app.name(),
                icon.as_ref().map(|i| (i.width, i.height))
            );
            assert!(!app.name().is_empty());
            let icon = icon.expect("an icon");
            assert!(
                icon.data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| pixel[3] != 0),
                "blank icon"
            );
        }
    }
    assert!(apps_for("no extension".as_ref()).unwrap().is_empty());
    unsafe { CoUninitialize() };
}
