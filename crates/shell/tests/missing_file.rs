//! Every function that takes a file refuses one that is gone, without showing or changing anything.

mod support;

use pixels::Pixels;
use support::on_hidden_desktop;

#[test]
fn a_missing_file_is_reported() {
    let file = std::env::temp_dir().join("snapview test, not there.png");
    let image = Pixels {
        width: 1,
        height: 1,
        data: vec![255; 4],
    };
    let mut windows = 0;
    let results = on_hidden_desktop(
        "missing",
        |owner| {
            [
                shell::show_in_explorer(&file),
                shell::show_properties(owner, &file),
                shell::show_open_with_dialog(owner, &file),
                shell::share_file(owner, &file),
                shell::set_desktop_background(&file),
                shell::set_lock_screen(&file),
                shell::copy_image(owner, &image, Some(&file)),
            ]
        },
        |dialog| {
            windows += 1;
            dialog.cancel();
        },
    );
    for result in results {
        let message = result.unwrap_err();
        println!("{message}");
        assert!(message.contains("cannot find the file"), "{message}");
    }
    assert_eq!(windows, 0);
}
