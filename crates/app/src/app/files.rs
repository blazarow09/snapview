//! What can be done with the file on screen: Windows' own actions, and writing new files.

use super::jobs::Then;
use super::{App, Content, Shown};
use crate::command::Command;
use crate::decode;
use crate::folder::{Folder, is_same_file, same_path};
use crate::gfx::Image;
use crate::gpu::Device;
use crate::orient::Orient;
use crate::original::{Original, extra_in};
use crate::picture::Picture;
use crate::ui::control::Action;
use crate::ui::menu::{Anchor, Item};
use edit::Edits;
use pixels::Pixels;
use shell::{ClipboardImage, DeleteOutcome, PrintOutcome, SaveType};
use std::borrow::Cow;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

const JPEG_QUALITY: f32 = 0.95;
/// What is on screen meanwhile.
pub(super) const SAVING: &str = "Saving\u{2026}";

const JPEG: SaveType = SaveType {
    name: "JPEG image",
    extensions: &["jpg", "jpeg", "jpe", "jfif"],
};
const PNG: SaveType = SaveType {
    name: "PNG image",
    extensions: &["png"],
};
const OTHERS: [SaveType; 4] = [
    SaveType {
        name: "WebP image",
        extensions: &["webp"],
    },
    SaveType {
        name: "TIFF image",
        extensions: &["tif", "tiff"],
    },
    SaveType {
        name: "Bitmap image",
        extensions: &["bmp", "dib"],
    },
    SaveType {
        name: "GIF image",
        extensions: &["gif"],
    },
];
/// What Windows takes as desktop background and lock screen.
const BACKGROUNDS: [&str; 5] = ["jpg", "jpeg", "png", "bmp", "dib"];

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(OsStr::to_str)
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub(super) fn can_write(path: &Path) -> bool {
    let extension = extension(path);
    [JPEG, PNG]
        .iter()
        .chain(&OTHERS)
        .any(|t| t.extensions.contains(&extension.as_str()))
}

pub(super) fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// `path` with something added to the name, before the extension.
fn renamed(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_stem().unwrap_or_default().to_os_string();
    name.push(suffix);
    if let Some(extension) = path.extension() {
        name.push(".");
        name.push(extension);
    }
    path.with_file_name(name)
}

/// A picture as something else should see it.
#[derive(Clone)]
pub(super) struct Source {
    pub path: PathBuf,
    pub picture: Arc<Picture>,
    pub edits: Edits,
}

impl Source {
    fn pixels(&self) -> Cow<'_, Pixels> {
        let stored = &self.picture.levels[0];
        if self.edits == Edits::default() {
            Cow::Borrowed(stored)
        } else {
            Cow::Owned(edit::apply(stored, &self.edits))
        }
    }

    /// Writes the picture, and returns it as the file now holds it.
    fn write(
        &self,
        size: Option<(u32, u32)>,
        to: &Path,
        device: Option<Arc<Device>>,
    ) -> Result<Arc<Picture>, String> {
        let mut pixels = self.pixels();
        if let Some((width, height)) = size {
            pixels = Cow::Owned(edit::resize(&pixels, width, height));
        }
        edit::save(&pixels, to, JPEG_QUALITY, Some(&self.path))
            .map_err(|why| why.replace(&to.display().to_string(), &name_of(to)))?;
        // Some formats cannot hold every colour or see-through part.
        let is_exact = !self.picture.has_alpha && extension(to) != "gif";
        let read_back = if is_exact {
            None
        } else {
            decode::load(to).ok()
        };
        let mut picture = read_back.unwrap_or_else(|| {
            Picture::new(
                pixels.width,
                pixels.height,
                pixels.into_owned(),
                self.picture.has_alpha,
                Orient::default(),
            )
        });
        picture.file_size = std::fs::metadata(to).map_or(0, |m| m.len());
        // Already in video memory, it takes the old picture's place without a gap.
        if let Some(textures) = device.and_then(|d| d.upload(&picture).ok()) {
            picture.textures = std::sync::Mutex::new(Some(Arc::new(textures)));
        }
        Ok(Arc::new(picture))
    }
}

/// A picture to be written to some file. It keeps hold of what the user saw when asking for that,
/// whatever is on screen later.
struct Draft {
    source: Source,
    /// If it is not to be written as large as it is.
    size: Option<(u32, u32)>,
    /// The turn in the viewer that it includes.
    turn: Option<(PathBuf, i32)>,
    /// Whether to show the new file.
    follow: bool,
    /// The user knows what goes missing from the original.
    sure: bool,
}

enum Outcome {
    Written {
        path: PathBuf,
        picture: Arc<Picture>,
        is_original: bool,
    },
    /// Nothing was written, since the original would lose this.
    WouldLose(&'static str),
}

impl Draft {
    fn write(&self, to: &Path, device: Option<Arc<Device>>) -> Result<Outcome, String> {
        // For reading the file back.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let original = &self.source.path;
        let is_original = is_same_file(original, to);
        if is_original
            && !self.sure
            && let Some(extra) = extra_in(original)
        {
            return Ok(Outcome::WouldLose(extra));
        }
        let path = if is_original { original.as_path() } else { to };
        Ok(Outcome::Written {
            picture: self.source.write(self.size, path, device)?,
            path: path.to_path_buf(),
            is_original,
        })
    }
}

/// Copies by way of a temporary file, so that a failure leaves an existing file alone.
fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    let folder = to.parent().ok_or("This is not a place for a file.")?;
    let part = folder.join(format!(".snapview-{}.tmp", std::process::id()));
    std::fs::copy(from, &part)
        .and_then(|_| std::fs::rename(&part, to))
        .map_err(|error| {
            let _ = std::fs::remove_file(&part);
            format!("{} could not be saved: {error}", name_of(to))
        })
}

/// Files that Windows keeps using after we are gone, such as the desktop background.
fn kept_folder() -> Result<PathBuf, String> {
    let folder = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or("Windows has no folder for app data.")?;
    let folder = folder.join("SnapView");
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("{} could not be created: {e}", folder.display()))?;
    Ok(folder)
}

/// The file itself if it shows the same picture in a format that is understood, or else a copy
/// that does.
fn on_disk(
    source: &Source,
    formats: Option<&[&str]>,
    turned: bool,
    name: &OsStr,
) -> Result<PathBuf, String> {
    let fits = formats.is_none_or(|known| known.contains(&extension(&source.path).as_str()));
    if fits && !turned {
        return Ok(source.path.clone());
    }
    let mut file = name.to_os_string();
    file.push(if source.picture.has_alpha {
        ".png"
    } else {
        ".jpg"
    });
    let path = kept_folder()?.join(file);
    edit::save(&source.pixels(), &path, JPEG_QUALITY, Some(&source.path))?;
    Ok(path)
}

impl App {
    /// The picture on screen if it is the current file's, so that nothing happens to one file
    /// while another is still showing.
    pub(super) fn current(&self) -> Option<&Shown> {
        self.shown()
            .filter(|s| Some(s.path.as_path()) == self.folder.current())
    }

    /// The current file, once it is known what is in it.
    pub(super) fn current_file(&self) -> Option<PathBuf> {
        match &self.content {
            Content::Shown(_) => self.current().map(|s| s.path.clone()),
            Content::Failed(path, _) => {
                Some(path.clone()).filter(|p| self.folder.current() == Some(p))
            }
            Content::Empty | Content::Loading => None,
        }
    }

    /// The picture as it is on screen.
    fn source(&self) -> Option<Source> {
        if let Some(editor) = self.editor() {
            return Some(editor.source());
        }
        let shown = self.current()?;
        Some(Source {
            path: shown.path.clone(),
            picture: shown.picture.clone(),
            edits: shown.orient.as_edits(),
        })
    }

    /// Whether the user turned the picture away from how the file has it.
    pub(super) fn is_turned(&self) -> bool {
        self.current().is_some_and(|s| {
            self.turns
                .get(&s.path)
                .is_some_and(|t| t.rem_euclid(4) != 0)
        })
    }

    pub(super) fn has_unsaved_turn(&self) -> bool {
        self.is_turned() && self.copied_turn != self.turn() && self.original().is_some()
    }

    fn turn(&self) -> Option<(PathBuf, i32)> {
        let path = &self.current()?.path;
        self.turns
            .get(path)
            .map(|t| (path.clone(), t.rem_euclid(4)))
    }

    /// Whether the picture can be written back to its file.
    pub(super) fn can_overwrite(&self) -> bool {
        self.original().is_some_and(|o| o.frames <= 1)
            && self
                .current()
                .is_some_and(|s| can_write(&s.path) && !s.picture.animated && s.picture.is_full())
    }

    /// About the current file, once `examine_original` is done with it.
    fn original(&self) -> Option<&Original> {
        let path = &self.current()?.path;
        self.original.as_ref().filter(|o| o.path == *path)
    }

    /// Finds out in time what saving over the current file would lose.
    pub(super) fn examine_original(&mut self) {
        if self.original().is_some() {
            return;
        }
        let Some(path) = self.current().map(|s| s.path.clone()) else {
            return;
        };
        self.in_background(
            move || Original::read(path),
            |app, original| {
                // Another file may be on screen by now.
                if app.current().is_some_and(|s| s.path == original.path) {
                    app.original = Some(original);
                    app.invalidate();
                }
            },
        );
    }

    pub(super) fn run_file_command(&mut self, command: Command) {
        let Some(path) = self.current_file() else {
            return;
        };
        match command {
            Command::Delete => self.delete(path),
            Command::Print => self.print(),
            Command::Share => self.share(),
            Command::OpenWith => self.list_apps(path),
            Command::ChooseApp => self.ask(
                move |window| shell::show_open_with_dialog(window, &path),
                |app, result| {
                    app.complain_about(result);
                },
            ),
            Command::CopyPath => self.ask(
                move |window| shell::copy_path(window, &path),
                |app, result| {
                    if app.complain_about(result).is_some() {
                        app.say("Path copied");
                    }
                },
            ),
            Command::ShowInExplorer => self.in_background(
                move || shell::show_in_explorer(&path),
                |app, result| {
                    app.complain_about(result);
                },
            ),
            Command::Properties => self.ask(
                move |window| shell::show_properties(window, &path),
                |app, result| {
                    app.complain_about(result);
                },
            ),
            Command::SetBackground => self.set_as(
                "Setting the background\u{2026}",
                "Background",
                "Desktop background set",
                shell::set_desktop_background,
            ),
            Command::SetLockScreen => self.set_as(
                "Setting the lock screen\u{2026}",
                "Lock screen",
                "Lock screen picture set",
                shell::set_lock_screen,
            ),
            Command::Resize => self.resize_image(),
            Command::SaveTurn => self.overwrite(),
            _ => {}
        }
    }

    fn delete(&mut self, path: PathBuf) {
        let file = path.clone();
        self.ask(
            move |window| shell::delete_file(window, &file),
            move |app, result| match app.complain_about(result) {
                None | Some(DeleteOutcome::Cancelled) => {}
                Some(outcome) => {
                    app.forget(&path);
                    app.say(match outcome {
                        DeleteOutcome::Recycled => "Moved to the Recycle Bin",
                        _ => "Deleted",
                    });
                }
            },
        );
    }

    /// Takes a file out of the list and shows the next one.
    fn forget(&mut self, path: &Path) {
        let Some(index) = self.folder.entries.iter().position(|e| e.path == path) else {
            return;
        };
        self.folder.entries.remove(index);
        self.cache.retain(|p, _| p != path);
        self.thumbs.retain(|p| p != path);
        self.turns.remove(path);
        if self.folder.entries.is_empty() {
            return self.show_nothing();
        }
        if index < self.folder.index || self.folder.index == self.folder.entries.len() {
            self.folder.index -= 1;
        }
        self.show_current();
    }

    fn print(&mut self) {
        let Some(source) = self.source() else { return };
        let title = name_of(&source.path);
        self.wait_for(
            "Preparing to print\u{2026}",
            move || source.pixels().into_owned(),
            move |app, pixels| {
                app.ask(
                    move |window| shell::print_image(window, &pixels, &title),
                    |app, result| {
                        if let Some(PrintOutcome::Printed) = app.complain_about(result) {
                            app.say("Sent to the printer");
                        }
                    },
                );
            },
        );
    }

    fn share(&mut self) {
        let Some(source) = self.source() else { return };
        let turned = self.is_turned();
        self.wait_for(
            "Preparing to share\u{2026}",
            move || {
                on_disk(
                    &source,
                    None,
                    turned,
                    source.path.file_stem().unwrap_or_default(),
                )
            },
            |app, result| {
                if let Some(path) = app.complain_about(result) {
                    app.ask(
                        move |window| shell::share_file(window, &path),
                        |app, result| {
                            app.complain_about(result);
                        },
                    );
                }
            },
        );
    }

    fn set_as(
        &mut self,
        what: &'static str,
        name: &'static str,
        done: &'static str,
        set: fn(&Path) -> Result<(), String>,
    ) {
        let Some(source) = self.source() else { return };
        let turned = self.is_turned();
        self.wait_for(
            what,
            move || {
                set(&on_disk(
                    &source,
                    Some(&BACKGROUNDS),
                    turned,
                    name.as_ref(),
                )?)
            },
            move |app, result| {
                if app.complain_about(result).is_some() {
                    app.say(done);
                }
            },
        );
    }

    fn list_apps(&mut self, path: PathBuf) {
        let icon_size = (16.0 * self.scale()).round() as u32;
        self.ask(
            move |_| {
                shell::apps_for(&path).map(|apps| {
                    let icons: Vec<_> = apps.iter().map(|a| a.icon(icon_size)).collect();
                    (apps, icons)
                })
            },
            |app, result| {
                let Some((apps, icons)) = app.complain_about(result) else {
                    return;
                };
                let mut items: Vec<Item> = apps
                    .iter()
                    .zip(icons)
                    .enumerate()
                    .map(|(i, (a, icon))| Item {
                        icon: icon.map(Image::new),
                        ..Item::new(Action::OpenWith(i), a.name())
                    })
                    .collect();
                if !items.is_empty() {
                    items.push(Item::LINE);
                }
                items.push(Command::ChooseApp.into());
                app.apps = apps;
                app.open_menu(items, Action::Do(Command::OpenWith), Anchor::Below);
            },
        );
    }

    pub(super) fn open_with(&mut self, index: usize) {
        if let Some(path) = self.current_file()
            && index < self.apps.len()
        {
            let app = self.apps.swap_remove(index);
            self.ask(
                move |_| app.open(&path),
                |app, result| {
                    app.complain_about(result);
                },
            );
        }
    }

    pub(super) fn copy_picture(&mut self) {
        let Some(source) = self.source() else { return };
        // Pasting the file is only right while it shows the same thing.
        let same = !self.is_turned() && self.editor().is_none_or(|e| !e.is_changed());
        self.wait_for(
            "Copying\u{2026}",
            move || ClipboardImage::new(&source.pixels(), same.then_some(source.path.as_path())),
            |app, result| {
                if let Some(image) = app.complain_about(result) {
                    app.ask(
                        move |window| image.copy(window),
                        |app, result| {
                            if app.complain_about(result).is_some() {
                                app.say("Image copied");
                            }
                        },
                    );
                }
            },
        );
    }

    pub(super) fn set_default(&mut self) {
        self.ask(
            |_| {
                let exe = std::env::current_exe()
                    .map_err(|e| format!("SnapView's own file was not found: {e}"))?;
                crate::registration().register(&exe)?;
                shell::open_default_apps_settings()
            },
            |app, result| {
                if app.complain_about(result).is_some() {
                    app.say("Choose SnapView in the Settings window");
                }
            },
        );
    }

    // --- Saving -------------------------------------------------------------------------------

    /// Asks for a file that can be written, starting with `suggested`.
    fn choose_target(
        &mut self,
        suggested: PathBuf,
        has_alpha: bool,
        then: impl FnOnce(&mut App, PathBuf) + 'static,
    ) {
        self.ask(
            move |window| {
                let mut types = if has_alpha { vec![PNG, JPEG] } else { vec![JPEG, PNG] };
                types.extend(OTHERS);
                let default = types
                    .iter()
                    .flat_map(|t| t.extensions)
                    .find(|e| **e == extension(&suggested))
                    .unwrap_or(&types[0].extensions[0]);
                let chosen = match crate::debug::save_target() {
                    Some(target) => Some(target),
                    None => shell::save_image_dialog(window, &suggested, &types)?,
                };
                // Not every replacement of Windows' dialog adds the extension.
                Ok(chosen.map(|path| match path.extension() {
                    Some(_) => (path, false),
                    None => (path.with_extension(default), true),
                }))
            },
            |app, result| {
                let Some(Some((path, completed))) = app.complain_about(result) else { return };
                if !can_write(&path) {
                    let kind = extension(&path);
                    return app.complain(format!("SnapView cannot write .{kind} files. Choose a name that ends in .jpg or .png."));
                }
                if !completed {
                    return then(app, path);
                }
                // The dialog has only asked about the name without its extension.
                let name = path.clone();
                app.wait_for(SAVING, move || name.exists(), |app, exists| {
                    if !exists {
                        return then(app, path);
                    }
                    let body = format!("{} is already in this folder.", name_of(&path));
                    app.question("Replace the file?", body, &["Replace", "Cancel"], |app, button| {
                        if button == 0 {
                            then(app, path);
                        }
                    });
                });
            },
        );
    }

    /// Writes a picture and shows it if that is wanted, then goes on with `then`. Asks before it
    /// takes the place of an original that holds more than the picture.
    fn write(&mut self, draft: Draft, to: PathBuf, then: Then) {
        let device = self.device.clone();
        self.wait_for(
            SAVING,
            move || {
                let result = draft.write(&to, device);
                (draft, to, result)
            },
            move |app, (draft, to, result)| match app.complain_about(result) {
                None => {}
                Some(Outcome::WouldLose(extra)) => app.question(
                    "Replace the original?",
                    format!("This photo also holds {extra}. Replacing it removes that."),
                    &["Save as copy", "Replace", "Cancel"],
                    move |app, button| match button {
                        0 => app.write_copy(draft, then),
                        1 => app.write(
                            Draft {
                                sure: true,
                                ..draft
                            },
                            to,
                            then,
                        ),
                        _ => {}
                    },
                ),
                Some(Outcome::Written {
                    path,
                    picture,
                    is_original,
                }) => {
                    if is_original {
                        app.say("Saved");
                    } else {
                        app.told_saved(&path);
                    }
                    if draft.turn.is_some() {
                        app.copied_turn = draft.turn;
                    }
                    if is_original || draft.follow {
                        app.show_saved(path, picture);
                    } else {
                        app.scan();
                    }
                    then(app);
                }
            },
        );
    }

    /// Asks where to put a picture that is not to replace its original.
    fn write_copy(&mut self, draft: Draft, then: Then) {
        let suggested = renamed(&draft.source.path, " (edited)");
        self.choose_target(suggested, draft.source.picture.has_alpha, |app, to| {
            app.write(draft, to, then)
        });
    }

    fn draft(&self) -> Option<Draft> {
        Some(Draft {
            source: self.source()?,
            size: None,
            turn: self.turn(),
            follow: false,
            sure: false,
        })
    }

    fn told_saved(&mut self, path: &Path) {
        let open = self.folder.current().and_then(Path::parent);
        let elsewhere = !matches!((path.parent(), open), (Some(a), Some(b)) if same_path(a, b));
        let folder = path
            .parent()
            .filter(|_| elsewhere)
            .and_then(Path::file_name);
        self.say(match folder {
            Some(folder) => format!("Saved as {} in {}", name_of(path), folder.to_string_lossy()),
            None => format!("Saved as {}", name_of(path)),
        });
    }

    fn too_large(&mut self, source: &Source) -> bool {
        let too_large = !source.picture.is_full();
        if too_large {
            self.complain("This picture is too large to change.");
        }
        too_large
    }

    pub(super) fn save_as(&mut self) {
        let Some(draft) = self.draft() else { return };
        let source = draft.source.clone();
        let turned = self.is_turned();
        self.choose_target(
            source.path.clone(),
            source.picture.has_alpha,
            move |app, to| {
                if !turned && extension(&to) == extension(&source.path) {
                    app.copy_original(source.path, to);
                } else if !app.too_large(&source) {
                    app.write(draft, to, Box::new(|_| {}));
                }
            },
        );
    }

    /// The same file under another name: nothing is lost, not even an animation.
    fn copy_original(&mut self, from: PathBuf, to: PathBuf) {
        self.wait_for(
            SAVING,
            move || {
                if is_same_file(&from, &to) {
                    return Ok(None);
                }
                copy_file(&from, &to).map(|()| Some(to))
            },
            |app, result| {
                if let Some(Some(to)) = app.complain_about(result) {
                    app.told_saved(&to);
                    app.scan();
                }
            },
        );
    }

    fn resize_image(&mut self) {
        let Some(draft) = self.draft() else { return };
        let source = &draft.source;
        if self.too_large(source) {
            return;
        }
        let (width, height) =
            edit::output_size((source.picture.width, source.picture.height), &source.edits);
        self.ask_for_size(width, height, move |app, width, height| {
            let source = &draft.source;
            let suggested = renamed(&source.path, &format!(" ({width} x {height})"));
            app.choose_target(suggested, source.picture.has_alpha, move |app, to| {
                let draft = Draft {
                    size: Some((width, height)),
                    // The turn is only in the smaller picture.
                    turn: None,
                    ..draft
                };
                app.write(draft, to, Box::new(|_| {}));
            });
        });
    }

    /// Writes the edited picture over its file.
    pub(super) fn save_edits(&mut self) {
        if self.can_overwrite() {
            self.overwrite();
        } else {
            self.save_copy(Box::new(|_| {}));
        }
    }

    fn overwrite(&mut self) {
        if let Some(draft) = self.draft() {
            let to = draft.source.path.clone();
            self.write(
                Draft {
                    follow: true,
                    ..draft
                },
                to,
                Box::new(|_| {}),
            );
        }
    }

    /// Writes the edited picture to another file and shows that, then goes on with `then`.
    pub(super) fn save_copy(&mut self, then: Then) {
        if let Some(draft) = self.draft() {
            self.write_copy(
                Draft {
                    follow: true,
                    ..draft
                },
                then,
            );
        }
    }

    /// Shows a file just written, if it is in the open folder.
    fn show_saved(&mut self, path: PathBuf, picture: Arc<Picture>) {
        let Some(current) = self.folder.current().map(PathBuf::from) else {
            return;
        };
        self.original = None;
        let is_here = match (current.parent(), path.parent()) {
            (Some(open), Some(folder)) => same_path(open, folder),
            _ => false,
        };
        if !is_here {
            self.leave_mode();
            return self.settle_view();
        }
        let entries = std::mem::take(&mut self.folder.entries);
        self.folder = Folder::around(entries, &path);
        // As the list has it, which may be in other upper and lower case.
        let entry = &mut self.folder.entries[self.folder.index];
        entry.modified = None;
        let path = entry.path.clone();
        self.turns.remove(&path);
        self.thumbs.retain(|p| *p != path);
        let bytes = picture.bytes();
        self.cache.insert(path, Ok(picture), bytes);
        self.info_rows = None;
        self.show_current();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_formats_with_an_encoder_can_be_written() {
        assert!(
            can_write(Path::new("a.JPG"))
                && can_write(Path::new("a.b.webp"))
                && can_write(Path::new("a.tiff"))
        );
        assert!(
            !can_write(Path::new("a.heic"))
                && !can_write(Path::new("a"))
                && !can_write(Path::new("a.txt"))
        );
    }

    #[test]
    fn names_are_extended_before_the_extension() {
        assert_eq!(
            renamed(Path::new(r"C:\p\a.b.jpg"), " (edited)"),
            Path::new(r"C:\p\a.b (edited).jpg")
        );
        assert_eq!(renamed(Path::new(r"C:\p\a"), " 2"), Path::new(r"C:\p\a 2"));
    }

    #[test]
    fn a_failed_copy_leaves_the_target_alone() {
        let folder = std::env::temp_dir().join(format!("snapview-copy-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (from, to) = (folder.join("a.gif"), folder.join("b.gif"));
        std::fs::write(&to, "old").unwrap();
        assert!(copy_file(&from, &to).is_err());
        assert_eq!(std::fs::read(&to).unwrap(), b"old");
        std::fs::write(&from, "new").unwrap();
        copy_file(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"new");
        assert_eq!(
            std::fs::read_dir(&folder).unwrap().count(),
            2,
            "no temporary file stays"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
