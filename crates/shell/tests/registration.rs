//! Runs against a throwaway key, never the real registration.

use std::path::Path;
use std::process::Command;

use shell::{FORMATS, Registration};

const EXE: &str = r"C:\Program Files\Snap View\snapview.exe";

struct ThrowawayKey(String);

impl ThrowawayKey {
    fn new(name: &str) -> Self {
        Self(format!(
            r"Software\SnapViewTest-{}-{name}",
            std::process::id()
        ))
    }

    fn reg(&self, arguments: &[&str]) -> (bool, String) {
        let output = Command::new("reg.exe").args(arguments).output().unwrap();
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
        )
    }

    fn full(&self, path: &str) -> String {
        format!(r"HKCU\{}\{path}", self.0)
    }

    fn value(&self, path: &str, name: &str) -> Option<String> {
        let key = self.full(path);
        let (found, text) = if name.is_empty() {
            self.reg(&["query", &key, "/ve"])
        } else {
            self.reg(&["query", &key, "/v", name])
        };
        let line = text.lines().find(|line| line.contains("REG_SZ"))?;
        found.then(|| line.split_once("REG_SZ").unwrap().1.trim().to_owned())
    }

    fn set(&self, path: &str, name: &str, value: &str) {
        assert!(
            self.reg(&["add", &self.full(path), "/v", name, "/d", value, "/f"])
                .0
        );
    }

    fn dump(&self) -> String {
        self.reg(&["query", &format!(r"HKCU\{}", self.0), "/s"]).1
    }
}

impl Drop for ThrowawayKey {
    fn drop(&mut self) {
        self.reg(&["delete", &format!(r"HKCU\{}", self.0), "/f"]);
    }
}

#[test]
fn registers_every_format() {
    let key = ThrowawayKey::new("register");
    let registration = Registration::under(&key.0);
    assert!(!registration.is_registered(Path::new(EXE)));
    registration.register(Path::new(EXE)).unwrap();
    assert!(registration.is_registered(Path::new(EXE)));
    assert!(!registration.is_registered(Path::new(r"C:\Elsewhere\snapview.exe")));

    let command = format!("\"{EXE}\" \"%1\"");
    let icon = format!("{EXE},0");
    let application = r"Software\Classes\Applications\snapview.exe";
    let capabilities = key
        .value(r"Software\RegisteredApplications", "SnapView")
        .unwrap();
    assert_eq!(
        key.value(&capabilities, "ApplicationName").as_deref(),
        Some("SnapView")
    );
    assert_eq!(
        key.value(&capabilities, "ApplicationIcon"),
        Some(icon.clone())
    );
    assert_eq!(
        key.value(&format!(r"{application}\shell\open\command"), ""),
        Some(command.clone())
    );

    // One extension of each group; the loop in the code is the same for the others.
    for (format, extension) in FORMATS.iter().map(|format| (format, format.extensions[0])) {
        let dotted = format!(".{extension}");
        let class = key
            .value(&format!(r"{capabilities}\FileAssociations"), &dotted)
            .unwrap();
        let class_path = format!(r"Software\Classes\{class}");
        assert_eq!(key.value(&class_path, "").as_deref(), Some(format.name));
        assert_eq!(
            key.value(&format!(r"{class_path}\DefaultIcon"), ""),
            Some(icon.clone())
        );
        assert_eq!(
            key.value(&format!(r"{class_path}\shell\open\command"), ""),
            Some(command.clone())
        );
        let list = format!(r"Software\Classes\{dotted}\OpenWithProgids");
        assert!(key.value(&list, &class).is_some(), "{dotted}");
        assert!(
            key.value(&format!(r"{application}\SupportedTypes"), &dotted)
                .is_some()
        );
    }
    let dump = key.dump();
    for extension in FORMATS.iter().flat_map(|format| format.extensions) {
        assert!(
            dump.contains(&format!(r"\Classes\.{extension}\OpenWithProgids")),
            "{extension}"
        );
    }
}

#[test]
fn unregister_restores_the_previous_state() {
    let key = ThrowawayKey::new("unregister");
    // What other applications left there.
    key.set(
        r"Software\RegisteredApplications",
        "Other",
        r"Software\Other\Capabilities",
    );
    key.set(r"Software\Classes\.jpg\OpenWithProgids", "Other.jpg", "");
    key.set(r"Software\Classes\.png", "PerceivedType", "image");
    key.set(r"Software\Classes\Other.jpg", "Name", "Other");
    key.set(
        r"Software\SnapView",
        "WindowPosition",
        "kept by the app itself",
    );
    let before = key.dump();

    let registration = Registration::under(&key.0);
    registration.register(Path::new(EXE)).unwrap();
    registration
        .register(Path::new(r"D:\Moved\snapview.exe"))
        .unwrap();
    assert_ne!(key.dump(), before);
    registration.unregister().unwrap();
    assert_eq!(key.dump(), before);
    assert!(!registration.is_registered(Path::new(r"D:\Moved\snapview.exe")));

    registration
        .unregister()
        .expect("removing a registration that is not there is fine");
    assert_eq!(key.dump(), before);
}

#[test]
fn unregister_leaves_nothing_when_there_was_nothing() {
    let key = ThrowawayKey::new("empty");
    let registration = Registration::under(&key.0);
    registration.register(Path::new(EXE)).unwrap();
    registration.unregister().unwrap();
    let dump = key.dump();
    assert!(!dump.contains("SnapView."), "{dump}");
    assert!(!dump.contains(r"\."), "{dump}");
    assert!(!dump.contains("snapview.exe"), "{dump}");
}

#[test]
fn makes_itself_the_default_only_where_the_user_has_not_chosen() {
    const CHOICES: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts";
    let key = ThrowawayKey::new("default");
    let class = |extension: &str| key.value(&format!(r"Software\Classes\.{extension}"), "");
    let set_class = |extension: &str, value: &str| {
        let path = key.full(&format!(r"Software\Classes\.{extension}"));
        assert!(key.reg(&["add", &path, "/ve", "/d", value, "/f"]).0);
    };
    key.set(
        r"Software\RegisteredApplications",
        "Other",
        r"Software\Other\Capabilities",
    );
    // Chosen in the new place, which wins over the old one.
    key.set(
        &format!(r"{CHOICES}\.jpg\UserChoiceLatest\ProgId"),
        "ProgId",
        "Photos",
    );
    key.set(
        &format!(r"{CHOICES}\.jpg\UserChoice"),
        "ProgId",
        "SnapView.jpeg",
    );
    // Chosen in the old place only.
    key.set(&format!(r"{CHOICES}\.gif\UserChoice"), "ProgId", "Photos");
    // SnapView already.
    key.set(
        &format!(r"{CHOICES}\.png\UserChoice"),
        "ProgId",
        "SnapView.png",
    );
    // No choice, but another application is there.
    set_class("dng", "Other.raw");
    set_class("nef", "Other.raw");
    let before = key.dump();

    let registration = Registration::under(&key.0);
    assert_eq!(registration.make_default(Path::new(EXE)).unwrap(), 2);
    // A second time must not forget what was there first.
    assert_eq!(registration.make_default(Path::new(EXE)).unwrap(), 2);
    for chosen in ["jpg", "gif", "png"] {
        assert!(
            !class(chosen).is_some_and(|class| class.starts_with("SnapView")),
            "{chosen}"
        );
    }
    assert_eq!(class("dng").as_deref(), Some("SnapView.raw"));
    assert_eq!(class("jxl").as_deref(), Some("SnapView.jxl"));

    registration.unregister().unwrap();
    assert_eq!(key.dump(), before);

    registration.make_default(Path::new(EXE)).unwrap();
    set_class("nef", "Newer.raw");
    registration.unregister().unwrap();
    assert_eq!(class("nef").as_deref(), Some("Newer.raw"));
    assert_eq!(class("dng").as_deref(), Some("Other.raw"));
}
