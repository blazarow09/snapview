//! Deletes only files made here, and takes them out of the Recycle Bin again.

mod support;

use std::path::{Path, PathBuf};

use shell::{DeleteOutcome, delete_file};
use support::{on_hidden_desktop, scratch, write_test_picture};

#[test]
fn moves_a_file_to_the_recycle_bin_without_asking() {
    let folder = scratch("recycle");
    let file = folder.join("to delete.bmp");
    write_test_picture(&file);
    let content = std::fs::read(&file).unwrap();

    let mut questions = 0;
    let outcome = on_hidden_desktop(
        "recycle",
        |owner| delete_file(owner, &file),
        |dialog| {
            questions += 1;
            dialog.cancel();
        },
    );
    assert_eq!((outcome, questions), (Ok(DeleteOutcome::Recycled), 0));
    assert!(!file.exists());

    let (record, recycled) = find_in_recycle_bin(&file).expect("the file is in the Recycle Bin");
    assert_eq!(std::fs::read(&recycled).unwrap(), content);
    std::fs::remove_file(recycled).unwrap();
    std::fs::remove_file(record).unwrap();
    std::fs::remove_dir_all(folder).unwrap();
}

/// A network path has no Recycle Bin. Uses this PC's own administrative share and
/// does nothing where that is not reachable.
#[test]
fn asks_before_deleting_permanently() {
    let folder = scratch("permanent");
    let file = folder.join("keep me.bmp");
    write_test_picture(&file);
    let text = file.to_str().unwrap();
    let remote = PathBuf::from(format!(r"\\localhost\{}${}", &text[..1], &text[2..]));
    if !remote.exists() {
        println!("skipped: {} is not reachable", remote.display());
        return;
    }

    let answer = |label: &str| {
        let mut questions = 0;
        let outcome = on_hidden_desktop(
            "permanent",
            |owner| delete_file(owner, &remote),
            |dialog| {
                questions += 1;
                dialog.click(label);
            },
        );
        (outcome, questions)
    };
    assert_eq!(answer("&No"), (Ok(DeleteOutcome::Cancelled), 1));
    assert!(file.exists());
    assert_eq!(answer("&Yes"), (Ok(DeleteOutcome::DeletedPermanently), 1));
    assert!(!file.exists());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_missing_file_is_an_error() {
    let folder = scratch("missing");
    let file = folder.join("nothing.png");
    let error = delete_file(Default::default(), &file).unwrap_err();
    println!("{error}");
    assert!(error.contains("nothing.png"));
    std::fs::remove_dir_all(folder).unwrap();
}

/// `Trip.` can only be named with the `\\?\` prefix; without it Windows means `Trip`.
#[test]
fn never_deletes_the_file_of_a_similar_folder() {
    let folder = std::fs::canonicalize(scratch("sibling")).unwrap();
    let pairs = [
        (r"Trip.\photo.bmp", r"Trip\photo.bmp"),
        (r"Sea \photo.bmp", r"Sea\photo.bmp"),
        ("photo.bmp.", "photo.bmp"),
        ("photo.bmp ", "photo.bmp"),
    ];
    for (wanted, sibling) in pairs.map(|(a, b)| (folder.join(a), folder.join(b))) {
        for file in [&wanted, &sibling] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            write_test_picture(file);
        }
        let mut questions = 0;
        let outcome = on_hidden_desktop(
            "sibling",
            |owner| delete_file(owner, &wanted),
            |dialog| {
                questions += 1;
                dialog.cancel();
            },
        );
        let message = outcome.unwrap_err();
        assert!(message.contains("ends with a dot or a space"), "{message}");
        assert_eq!(questions, 0);
        assert!(wanted.exists() && sibling.exists(), "{}", wanted.display());
    }
    std::fs::remove_dir_all(folder).unwrap();
}

/// The Recycle Bin keeps an `$I` record with the original path beside each `$R` file.
fn find_in_recycle_bin(original: &Path) -> Option<(PathBuf, PathBuf)> {
    let wanted: Vec<u8> = original
        .to_str()?
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    let bin = PathBuf::from(format!(r"{}\$Recycle.Bin", &original.to_str()?[..2]));
    std::fs::read_dir(bin)
        .ok()?
        .flatten()
        .filter_map(|user| std::fs::read_dir(user.path()).ok())
        .flatten()
        .flatten()
        .find_map(|entry| {
            let record = entry.path();
            let name = record.file_name()?.to_str()?;
            let rest = name.strip_prefix("$I")?;
            let content = std::fs::read(&record).ok()?;
            content
                .windows(wanted.len())
                .any(|part| part == wanted)
                .then(|| (record.clone(), record.with_file_name(format!("$R{rest}"))))
        })
}
