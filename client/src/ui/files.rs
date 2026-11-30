//! A picture picker drawn by the client. The system's file dialog is not
//! used: on Windows it records recent files in the registry, and the app
//! writes nothing outside its folder.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Frame, Margin, RichText, vec2};

use crate::i18n::{Key, Lang, tr};
use crate::theme::color;

/// Pictures the map can show.
const EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub dir: bool,
}

/// The picker's state while it is open.
#[derive(Debug)]
pub struct Picker {
    dir: PathBuf,
    entries: Vec<Entry>,
    /// The path field, which can be typed into.
    typed: String,
    error: Option<String>,
}

/// What the picker ended with this frame.
#[derive(Debug, PartialEq, Eq)]
pub enum Picked {
    File(PathBuf),
    Cancel,
}

/// Folders first, then pictures, by name; hidden ones left out.
pub fn list(dir: &Path) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let Ok(e) = e else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = e.path();
        let dir = path.is_dir();
        if dir || is_picture(&path) {
            out.push(Entry { name, path, dir });
        }
    }
    out.sort_by(|a, b| {
        b.dir
            .cmp(&a.dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(out)
}

pub fn is_picture(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.contains(&e.to_lowercase().as_str()))
}

/// The disks to start from on Windows; the root elsewhere.
fn roots() -> Vec<PathBuf> {
    if cfg!(windows) {
        (b'A'..=b'Z')
            .map(|l| PathBuf::from(format!("{}:\\", l as char)))
            .filter(|p| p.exists())
            .collect()
    } else {
        vec![PathBuf::from("/")]
    }
}

/// Where the picker opens first: the user's pictures, home, or a root.
fn start() -> PathBuf {
    let home =
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    home.as_ref()
        .map(|h| h.join("Pictures"))
        .filter(|p| p.is_dir())
        .or(home)
        .or_else(|| roots().into_iter().next())
        .unwrap_or_else(|| PathBuf::from("."))
}

impl Picker {
    /// Opens at `dir` (the last folder used) or a sensible start.
    pub fn new(dir: Option<PathBuf>) -> Self {
        let mut p = Self {
            dir: PathBuf::new(),
            entries: Vec::new(),
            typed: String::new(),
            error: None,
        };
        p.go(dir.filter(|d| d.is_dir()).unwrap_or_else(start));
        p
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn go(&mut self, dir: PathBuf) {
        match list(&dir) {
            Ok(entries) => {
                self.entries = entries;
                self.error = None;
                self.typed = dir.display().to_string();
                self.dir = dir;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    /// Draws the picker over the window.
    pub fn show(&mut self, ctx: &egui::Context, lang: Lang) -> Option<Picked> {
        let mut out = None;
        let mut go = None;
        let modal = egui::Modal::new(egui::Id::unique("picture_picker"))
            .frame(Frame::popup(&ctx.global_style()).inner_margin(Margin::same(14)))
            .show(ctx, |ui| {
                ui.set_width(520.0);
                ui.label(RichText::new(tr(lang, Key::PickPicture)).strong());
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let up = self.dir.parent().map(Path::to_path_buf);
                    if ui
                        .add_enabled(up.is_some(), egui::Button::new("↑"))
                        .on_hover_text(tr(lang, Key::PickUp))
                        .clicked()
                    {
                        go = up;
                    }
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.typed).desired_width(f32::INFINITY),
                    );
                    if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        let path = PathBuf::from(self.typed.trim());
                        if path.is_dir() {
                            go = Some(path);
                        } else if path.is_file() && is_picture(&path) {
                            out = Some(Picked::File(path));
                        } else {
                            self.error = Some(tr(lang, Key::PickNotFound).to_owned());
                        }
                    }
                });
                if cfg!(windows) {
                    ui.horizontal_wrapped(|ui| {
                        for r in roots() {
                            let on = self.dir.starts_with(&r);
                            if ui.selectable_label(on, r.display().to_string()).clicked() {
                                go = Some(r);
                            }
                        }
                    });
                }
                if let Some(e) = &self.error {
                    ui.label(RichText::new(e).small().color(color::DANGER));
                }
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .max_height(340.0)
                    .min_scrolled_height(340.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.entries.is_empty() {
                            ui.label(
                                RichText::new(tr(lang, Key::PickEmpty)).color(color::TEXT_MUTED),
                            );
                        }
                        for e in &self.entries {
                            let icon = if e.dir { "📁" } else { "🖼" };
                            let b = ui.add(
                                egui::Button::new(format!("{icon}  {}", e.name))
                                    .frame(false)
                                    .min_size(vec2(ui.available_width(), 24.0)),
                            );
                            if b.clicked() {
                                if e.dir {
                                    go = Some(e.path.clone());
                                } else {
                                    out = Some(Picked::File(e.path.clone()));
                                }
                            }
                        }
                    });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr(lang, Key::PickKinds))
                            .small()
                            .color(color::TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(tr(lang, Key::PickCancel)).clicked() {
                            out = Some(Picked::Cancel);
                        }
                    });
                });
            });
        if out.is_none() && modal.should_close() {
            out = Some(Picked::Cancel);
        }
        if let Some(dir) = go {
            self.go(dir);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_come_first_and_only_pictures_show() {
        let base = std::env::temp_dir().join(format!("ttrpg-core-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("Карты")).unwrap();
        std::fs::create_dir_all(base.join(".hidden")).unwrap();
        for f in ["b.PNG", "a.webp", "notes.txt", "c.jpeg"] {
            std::fs::write(base.join(f), b"x").unwrap();
        }
        let names: Vec<String> = list(&base).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["Карты", "a.webp", "b.PNG", "c.jpeg"]);
        let mut p = Picker::new(Some(base.clone()));
        assert_eq!(p.dir(), base);
        p.go(base.join("Карты"));
        assert!(p.entries.is_empty());
        std::fs::remove_dir_all(&base).unwrap();
    }
}
