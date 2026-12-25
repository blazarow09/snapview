//! What happens when things come at a bad time. The state is driven as the window does it, on a
//! window that is never shown.

use super::*;
use crate::folder::Entry;
use pixels::Pixels;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_OVERLAPPED,
};
use windows::core::w;

const RED: [u8; 4] = [0, 0, 255, 255];
const BLUE: [u8; 4] = [255, 0, 0, 255];

struct Bench {
    app: App,
    dir: PathBuf,
    window: HWND,
}

impl Bench {
    fn new(name: &str) -> Self {
        let name = format!("snapview-app-{}-{name}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let window = unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let (class, title) = (w!("STATIC"), w!("SnapView test"));
            let style = WINDOW_EX_STYLE(0);
            CreateWindowExW(
                style,
                class,
                title,
                WS_OVERLAPPED,
                0,
                0,
                900,
                700,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let (notifier, events) = Notifier::new();
        let loader = Loader::new(notifier.clone(), None);
        let mut app = App::new(window, Theme::system(), None, loader, notifier, events);
        app.resized(900, 700, false);
        Self { app, dir, window }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn write(&self, name: &str, width: u32, height: u32, color: [u8; 4]) {
        let data = color.repeat((width * height) as usize);
        let pixels = Pixels {
            width,
            height,
            data,
        };
        edit::save(&pixels, &self.path(name), 0.95, None).unwrap();
    }

    /// Red, 60 x 40, with the note that a video follows.
    fn write_motion_photo(&self, name: &str) {
        self.write(name, 60, 40, RED);
        let mut file = std::fs::read(self.path(name)).unwrap();
        let note = b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><r GCamera:MotionPhoto=\"1\"/></x:xmpmeta>";
        let mut segment = vec![0xff, 0xe1];
        segment.extend(((note.len() + 2) as u16).to_be_bytes());
        segment.extend(note);
        file.splice(2..2, segment);
        std::fs::write(self.path(name), file).unwrap();
    }

    /// Does what the window would do, and tells whether that includes closing.
    fn carry_out(&mut self) -> bool {
        let mut closes = false;
        for effect in self.app.take_effects() {
            match effect {
                Effect::Ask(work) => {
                    let then = work(self.window);
                    then(&mut self.app);
                }
                Effect::Close => closes = true,
                _ => {}
            }
        }
        closes
    }

    #[track_caller]
    fn wait(&mut self, until: impl Fn(&App) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !until(&self.app) {
            assert!(Instant::now() < end, "this never happens");
            self.app.handle_events();
            self.carry_out();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Lets what is under way arrive, without anything to tell when it has.
    fn settle(&mut self) {
        let end = Instant::now() + Duration::from_millis(400);
        self.wait(|_| Instant::now() > end);
    }

    #[track_caller]
    fn open(&mut self, name: &str) {
        let files = std::fs::read_dir(&self.dir).unwrap().count();
        self.app.open(self.path(name));
        self.wait(|a| a.current().is_some() && a.folder.entries.len() == files);
    }

    /// Turns the picture and waits until it can be saved.
    #[track_caller]
    fn turn(&mut self) {
        self.app.run(Command::RotateRight);
        self.wait(App::has_unsaved_turn);
    }

    #[track_caller]
    fn edit(&mut self, name: &str) {
        self.open(name);
        self.app.run(Command::Edit);
        // Which painting does.
        let stage = self.app.layout().stage;
        self.app.refresh_preview(stage);
        self.wait(|a| a.can_overwrite() && a.edit_place().is_some());
    }

    #[track_caller]
    fn finish(&mut self) {
        self.wait(|a| a.busy.is_none());
    }

    fn save_to(&mut self, name: &str, command: Command) {
        crate::debug::SAVE_TO.set(Some(self.path(name)));
        self.app.run(command);
        self.carry_out();
    }

    fn size_of(&self, name: &str) -> (u32, u32) {
        let picture = crate::decode::load(&self.path(name)).unwrap();
        (picture.width, picture.height)
    }

    fn size_on_screen(&self) -> (u32, u32) {
        let shown = self.app.current().unwrap();
        shown.orient.size(shown.picture.width, shown.picture.height)
    }

    fn names(&self) -> Vec<String> {
        let name = |e: &Entry| files::name_of(&e.path);
        self.app.folder.entries.iter().map(name).collect()
    }

    fn toast(&self) -> &str {
        self.app.toast.as_ref().map_or("", |t| &t.text)
    }

    fn question(&self) -> &str {
        self.app.question.as_ref().map_or("", |q| &q.dialog.title)
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.window) };
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

// --- Data loss ------------------------------------------------------------------------------------

#[test]
fn the_answer_to_replace_is_about_the_picture_it_was_asked_for() {
    for by_slideshow in [false, true] {
        let mut b = Bench::new("replace");
        b.write_motion_photo("1 motion.jpg");
        b.write("2 other.jpg", 80, 20, BLUE);
        b.open("1 motion.jpg");
        let other = std::fs::read(b.path("2 other.jpg")).unwrap();
        b.turn();
        b.app.run(Command::SaveTurn);
        b.wait(|a| a.question.is_some());
        assert_eq!(b.question(), "Replace the original?");

        if by_slideshow {
            b.app.slideshow = true;
            b.app.timer(Timer::Slide as usize);
        } else {
            b.app.open(b.path("2 other.jpg"));
        }
        b.settle();
        assert_eq!(b.app.folder.index, 0, "nothing moves while it asks");

        b.app.answer(1);
        b.finish();
        assert_eq!(b.size_of("1 motion.jpg"), (40, 60));
        assert!(std::fs::read(b.path("2 other.jpg")).unwrap() == other);
    }
}

#[test]
fn a_draft_is_written_to_its_own_file_whatever_is_on_screen() {
    let mut b = Bench::new("draft");
    b.write_motion_photo("1 motion.jpg");
    b.write("2 other.jpg", 80, 20, BLUE);
    b.open("1 motion.jpg");
    b.turn();
    b.app.run(Command::SaveTurn);
    b.wait(|a| a.question.is_some());
    // Past every guard, as if some way to move on had been forgotten.
    b.app.folder.index = 1;
    b.app.show_current();
    b.wait(|a| a.current().is_some());
    b.app.answer(1);
    b.finish();
    assert_eq!(b.size_of("1 motion.jpg"), (40, 60));
    assert_eq!(b.size_of("2 other.jpg"), (80, 20));
}

#[test]
fn edits_wait_while_the_picture_is_saved() {
    let mut b = Bench::new("busy-edit");
    b.write("p.jpg", 3000, 2000, RED);
    b.edit("p.jpg");
    b.app.run(Command::RotateRight);
    b.app.run(Command::TabMarkup);
    b.app.run(Command::SaveEdits);
    assert_eq!(b.app.busy, Some(files::SAVING));

    let before = b.app.editor().unwrap().source().edits;
    b.app.run(Command::RotateRight);
    b.app.run(Command::Undo);
    b.app.run(Command::ResetEdits);
    b.app.pointer_down(400, 300);
    b.app.pointer_moved(500, 360);
    b.app.pointer_up(500, 360);
    b.app.key(VK_ESCAPE, false, false, false, false);
    assert!(b.app.editor().unwrap().source().edits == before);
    assert!(b.app.question.is_none());

    b.finish();
    assert!(b.app.editor().is_none());
    assert_eq!(b.size_of("p.jpg"), (2000, 3000));
    assert_eq!(b.size_on_screen(), (2000, 3000));
}

#[test]
fn turns_and_the_filmstrip_wait_while_the_picture_is_saved() {
    let mut b = Bench::new("busy-turn");
    b.write("1.jpg", 3000, 2000, RED);
    b.write("2.jpg", 60, 40, RED);
    b.open("1.jpg");
    b.turn();
    b.app.run(Command::SaveTurn);
    b.app.run(Command::RotateRight);
    b.app.run(Command::ResetTurn);
    b.app.go_to(1);
    assert_eq!(b.app.folder.index, 0);
    b.finish();
    assert_eq!(b.size_of("1.jpg"), (2000, 3000));
    assert_eq!(b.size_on_screen(), (2000, 3000));
    assert!(!b.app.is_turned());
}

#[test]
fn windows_is_told_about_unsaved_edits_and_running_saves() {
    let mut b = Bench::new("sign-out");
    b.write("p.jpg", 60, 40, RED);
    b.edit("p.jpg");
    assert_eq!(b.app.unfinished(), None);
    b.app.run(Command::RotateRight);
    let reason = b.app.unfinished().unwrap();
    assert!(reason.contains("p.jpg"), "{reason}");
    b.app.run(Command::SaveEdits);
    assert!(b.app.unfinished().unwrap().contains("being saved"));
    b.finish();
    assert_eq!(b.app.unfinished(), None);
    // A turn in the viewer is only a way of looking at it.
    b.app.run(Command::RotateRight);
    assert_eq!(b.app.unfinished(), None);
}

#[test]
fn a_failed_save_keeps_the_window_open() {
    let mut b = Bench::new("closing");
    b.write("p.jpg", 60, 40, RED);
    b.open("p.jpg");
    b.turn();
    let set_read_only = |b: &Bench, on: bool| {
        let mut permissions = std::fs::metadata(b.path("p.jpg")).unwrap().permissions();
        permissions.set_readonly(on);
        std::fs::set_permissions(b.path("p.jpg"), permissions).unwrap();
    };
    let close_while_saving = |b: &mut Bench| {
        b.app.run(Command::SaveTurn);
        assert!(!b.app.may_close());
        let end = Instant::now() + Duration::from_secs(20);
        let mut closes = false;
        while b.app.busy.is_some() && Instant::now() < end {
            b.app.handle_events();
            closes |= b.carry_out();
            std::thread::sleep(Duration::from_millis(2));
        }
        closes
    };
    set_read_only(&b, true);
    let closes = close_while_saving(&mut b);
    set_read_only(&b, false);
    assert!(!closes);
    assert!(b.toast().contains("p.jpg"), "{}", b.toast());
    assert!(
        close_while_saving(&mut b),
        "a save that works lets it close"
    );
    assert_eq!(b.size_of("p.jpg"), (40, 60));
}

#[test]
fn delete_waits_until_the_next_file_is_on_screen() {
    let mut b = Bench::new("delete");
    std::fs::write(b.path("1 broken.jpg"), "not a picture").unwrap();
    b.write("2 good.jpg", 60, 40, RED);
    b.app.open(b.path("1 broken.jpg"));
    b.wait(|a| matches!(a.content, Content::Failed(..)) && a.folder.entries.len() == 2);
    assert_eq!(b.app.current_file(), Some(b.path("1 broken.jpg")));
    // The neighbour is not decoded yet, as when paging quickly or from a slow drive.
    b.app.cache.retain(|_, _| false);
    b.app.run(Command::Next);
    assert!(matches!(b.app.content, Content::Failed(..)));
    assert_eq!(b.app.current_file(), None);
    assert!(!b.app.is_enabled(Command::Delete));
    b.wait(|a| a.current_file().is_some());
    assert_eq!(b.app.current_file(), Some(b.path("2 good.jpg")));
}

#[test]
fn every_way_of_saving_over_an_original_warns_about_its_video() {
    let mut b = Bench::new("warning");
    b.write_motion_photo("p.jpg");
    let before = std::fs::read(b.path("p.jpg")).unwrap();
    b.open("p.jpg");
    b.turn();
    b.save_to("p.jpg", Command::SaveAs);
    b.wait(|a| a.question.is_some());
    assert_eq!(b.question(), "Replace the original?");
    b.app.answer(2);

    b.app.run(Command::Resize);
    assert_eq!(b.question(), "Resize image");
    crate::debug::SAVE_TO.set(Some(b.path("P.JPG")));
    b.app.answer(0);
    b.wait(|a| a.question.is_some());
    assert_eq!(b.question(), "Replace the original?");
    b.app.answer(2);

    b.edit("p.jpg");
    b.app.run(Command::FlipH);
    b.save_to("p.jpg", Command::SaveCopy);
    b.wait(|a| a.question.is_some());
    assert_eq!(b.question(), "Replace the original?");
    assert!(std::fs::read(b.path("p.jpg")).unwrap() == before);

    crate::debug::SAVE_TO.set(Some(b.path("copy.jpg")));
    b.app.answer(0);
    b.wait(|a| a.editor().is_none());
    assert_eq!(b.names(), ["copy.jpg", "p.jpg"]);
    assert!(std::fs::read(b.path("p.jpg")).unwrap() == before);
}

// --- Stuck screens --------------------------------------------------------------------------------

#[test]
fn a_folder_without_pictures_shows_the_start_page() {
    let mut b = Bench::new("empty");
    let empty = b.path("empty");
    std::fs::create_dir_all(&empty).unwrap();
    b.app.open(empty);
    b.wait(|a| matches!(a.content, Content::Empty));
    assert_eq!(b.toast(), "There are no pictures in this folder.");
    b.app.timer(Timer::Loading as usize);
    assert!(!b.app.is_loading());
}

#[test]
fn an_unreadable_folder_says_so() {
    let mut b = Bench::new("no-access");
    let folder = b.path("folder");
    std::fs::create_dir_all(&folder).unwrap();
    b.app.open(folder.clone());
    let entries = Err(io::Error::from(io::ErrorKind::PermissionDenied));
    b.app.notifier.send(Event::Scanned {
        id: b.app.scans,
        directory: folder,
        entries,
    });
    b.wait(|a| !a.is_loading());
    b.app.timer(Timer::Loading as usize);
    assert!(matches!(
        b.app.content,
        Content::Failed(_, LoadError::Unreadable(_)) | Content::Empty
    ));
}

#[test]
fn the_controls_survive_a_failing_graphics_card() {
    let mut b = Bench::new("graphics");
    b.write("p.jpg", 60, 40, RED);
    b.open("p.jpg");
    b.app
        .notifier
        .send(Event::SoftReady(crate::soft::create_kit()));
    b.wait(|a| a.kit.is_some());
    b.app.start_background_work();
    b.wait(|a| a.screen.is_some());
    for round in 1..=background::MAX_FAILURES + 1 {
        // About a device that is already gone.
        b.app.notifier.send(Event::UploadFailed { device: 9999 });
        b.app.handle_events();
        assert!(b.app.screen.is_some());

        let device = b.app.device.as_ref().unwrap().id;
        b.app.notifier.send(Event::UploadFailed { device });
        b.wait(|a| a.screen.is_none());
        // The kit is not kept if the new device is ready before it.
        b.wait(|a| !a.awaits_kit && a.fonts.is_some());
        b.wait(|a| a.screen.is_some());
        let is_in_software = b.app.device.as_ref().unwrap().is_in_software();
        assert!(is_in_software || round <= background::MAX_FAILURES);
    }
    assert!(b.app.current().is_some());
}

#[test]
fn a_file_that_was_locked_for_a_moment_is_read_again() {
    for by_scan in [true, false] {
        let mut b = Bench::new("locked");
        b.write("1.jpg", 60, 40, RED);
        b.write("2.jpg", 60, 40, RED);
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(b.path("1.jpg"))
            .unwrap();
        b.app.open(b.path("1.jpg"));
        b.wait(|a| matches!(a.content, Content::Failed(..)) && a.folder.entries.len() == 2);
        // The scan has it read once more, which has to fail as well.
        b.settle();
        drop(lock);
        if by_scan {
            b.app.last_scan = Some(Instant::now() - Duration::from_secs(3));
            b.app.activated();
        } else {
            b.app.run(Command::Next);
            b.app.run(Command::Previous);
        }
        b.wait(|a| {
            a.current()
                .is_some_and(|s| s.path == a.folder.entries[0].path)
        });
    }
}

// --- Wrong picture or list ------------------------------------------------------------------------

#[test]
fn a_file_is_the_same_in_other_upper_and_lower_case() {
    let mut b = Bench::new("case");
    b.write("photo.jpg", 60, 40, RED);
    b.open("photo.jpg");
    b.turn();
    b.save_to("PHOTO.jpg", Command::SaveAs);
    b.finish();
    b.settle();
    assert_eq!(b.size_of("photo.jpg"), (40, 60));
    assert_eq!(b.size_on_screen(), (40, 60));
    assert_eq!(b.names(), ["photo.jpg"]);
    assert_eq!(b.toast(), "Saved");
}

#[test]
fn a_file_saved_onto_itself_unchanged_is_left_alone() {
    let mut b = Bench::new("itself");
    b.write("photo.jpg", 60, 40, RED);
    let before = std::fs::read(b.path("photo.jpg")).unwrap();
    b.open("photo.jpg");
    b.save_to("PHOTO.jpg", Command::SaveAs);
    b.finish();
    assert!(std::fs::read(b.path("photo.jpg")).unwrap() == before);
    assert_eq!(b.toast(), "");
    b.save_to("copy.jpg", Command::SaveAs);
    b.wait(|a| a.folder.entries.len() == 2);
    assert_eq!(b.toast(), "Saved as copy.jpg");
    assert!(std::fs::read(b.path("copy.jpg")).unwrap() == before);
}

#[test]
fn only_the_last_scan_counts_and_a_failed_one_changes_nothing() {
    let mut b = Bench::new("scans");
    b.write("1.jpg", 60, 40, RED);
    b.write("2.jpg", 60, 40, RED);
    b.open("1.jpg");
    let ghost = vec![Entry {
        path: b.path("ghost.jpg"),
        modified: None,
    }];
    let results = [
        (b.app.scans - 1, Ok(ghost)),
        (b.app.scans, Err(io::Error::from(io::ErrorKind::NotFound))),
    ];
    for (id, entries) in results {
        b.app.notifier.send(Event::Scanned {
            id,
            directory: b.dir.clone(),
            entries,
        });
        b.app.handle_events();
        assert_eq!(b.names(), ["1.jpg", "2.jpg"]);
    }
}

#[test]
fn what_is_found_out_about_another_file_is_ignored() {
    let mut b = Bench::new("late");
    b.write("1.jpg", 60, 40, RED);
    b.write("2.jpg", 60, 40, RED);
    b.open("1.jpg");
    b.app.run(Command::RotateRight);
    b.app.run(Command::Next);
    b.settle();
    assert_eq!(b.app.folder.index, 1);
    assert!(b.app.original.is_none());
    b.app.run(Command::Previous);
    b.wait(App::has_unsaved_turn);
}

#[test]
fn a_see_through_picture_saved_as_jpeg_is_shown_as_it_is_now() {
    let mut b = Bench::new("alpha");
    b.write("p.png", 60, 40, [0, 0, 0, 0]);
    b.edit("p.png");
    assert!(b.app.editor().unwrap().source().picture.has_alpha);
    b.app.run(Command::RotateRight);
    b.save_to("p.jpg", Command::SaveCopy);
    b.finish();
    b.wait(|a| a.current().is_some());
    let shown = b.app.current().unwrap();
    assert_eq!(files::name_of(&shown.path), "p.jpg");
    assert!(!shown.picture.has_alpha);
    assert_eq!(shown.picture.levels[0].data[..4], [255; 4]);
}

#[test]
fn undo_ends_a_drag() {
    let mut b = Bench::new("undo");
    b.write("p.jpg", 600, 400, RED);
    b.edit("p.jpg");
    b.app.run(Command::TabMarkup);
    let strokes = |b: &Bench| b.app.editor().unwrap().source().edits.strokes;
    b.app.pointer_down(400, 300);
    b.app.pointer_moved(450, 330);
    b.app.pointer_up(450, 330);
    let first = strokes(&b);
    assert_eq!(first.len(), 1);

    b.app.pointer_down(300, 300);
    b.app.pointer_moved(350, 330);
    assert!(b.app.drag == Drag::Stroke);
    b.app.run(Command::Undo);
    // The button is still down; the first stroke must not grow by this.
    b.app.pointer_moved(500, 360);
    b.app.pointer_up(500, 360);
    assert!(strokes(&b) == first);
    b.app.run(Command::Redo);
    assert_eq!(strokes(&b).len(), 2);
}
