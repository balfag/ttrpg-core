//! The "Systems" screen: installed game system packages, a live character
//! sheet built from the selected one, its actions and a log of results.
//! Packages are re-read when their files change, so edits made by hand or by
//! an AI agent over MCP show up at once.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, RichText, Stroke, Ui, vec2};

use crate::i18n::{Key, Lang, tr};
use crate::system::dice::RandomDice;
use crate::system::engine::{self, Engine, TestResult, Values};
use crate::system::package::{self, Package, Problem};
use crate::theme::{color, family};
use crate::ui::sheet::{self, caption};
use crate::ui::widgets;

const RESCAN: Duration = Duration::from_secs(1);
const LIST_WIDTH: f32 = 248.0;
const LOG_WIDTH: f32 = 300.0;
const MAX_LOG: usize = 200;

/// One package as the screen shows it.
pub struct Entry {
    pub dir: PathBuf,
    pub title: String,
    pub subtitle: String,
    pub description: String,
    pub engine: Option<Engine>,
    pub problems: Vec<Problem>,
    pub tests: Vec<TestResult>,
    /// Tests still running on a worker thread; they can take seconds.
    running: Option<Receiver<Vec<TestResult>>>,
    stamp: Option<SystemTime>,
}

impl Entry {
    fn load(dir: &Path) -> Self {
        let stamp = newest_change(dir);
        let fallback = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match Package::load(dir) {
            Ok(package) => {
                let m = &package.manifest;
                let (title, subtitle, description) = (
                    m.name.clone(),
                    format!("{} · {}", m.id, m.version),
                    m.description.clone(),
                );
                let (engine, problems) = engine::check(package);
                let running = (engine.is_some() && problems.is_empty()).then(|| run_tests(dir));
                Self {
                    dir: dir.to_owned(),
                    title,
                    subtitle,
                    description,
                    engine,
                    problems,
                    tests: Vec::new(),
                    running,
                    stamp,
                }
            }
            Err(problem) => Self {
                dir: dir.to_owned(),
                title: fallback.clone(),
                subtitle: fallback,
                description: String::new(),
                engine: None,
                problems: vec![problem],
                tests: Vec::new(),
                running: None,
                stamp,
            },
        }
    }

    /// Takes the test results once the worker is done.
    fn poll_tests(&mut self) {
        let Some(rx) = &self.running else { return };
        match rx.try_recv() {
            Ok(tests) => {
                self.tests = tests;
                self.running = None;
            }
            Err(TryRecvError::Disconnected) => self.running = None,
            Err(TryRecvError::Empty) => {}
        }
    }

    /// The package id; it matches the folder name.
    pub fn id(&self) -> Option<&str> {
        self.engine
            .as_ref()
            .map(|e| e.package().manifest.id.as_str())
    }

    pub fn usable(&self) -> bool {
        self.engine.is_some() && self.problems.is_empty()
    }

    fn failed_tests(&self) -> usize {
        self.tests.iter().filter(|t| t.error.is_some()).count()
    }
}

/// Runs the package tests on a worker thread with an engine of its own:
/// a Lua state cannot leave the thread that made it.
fn run_tests(dir: &Path) -> Receiver<Vec<TestResult>> {
    let (tx, rx) = mpsc::channel();
    let dir = dir.to_owned();
    std::thread::spawn(move || {
        let tests = Package::load(&dir)
            .map_err(|p| vec![p])
            .and_then(Engine::new)
            .map(|e| e.run_tests())
            .unwrap_or_default();
        let _ = tx.send(tests);
    });
    rx
}

/// A line group in the log.
pub struct LogEntry {
    pub title: String,
    pub lines: Vec<String>,
    pub error: bool,
}

/// State of the screen.
pub struct SystemsView {
    root: PathBuf,
    pub entries: Vec<Entry>,
    pub selected: usize,
    /// Values typed into the sheet of the selected system.
    pub values: Values,
    pub log: Vec<LogEntry>,
    last_scan: Option<Instant>,
    copied_at: Option<Instant>,
}

impl SystemsView {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            entries: Vec::new(),
            selected: 0,
            values: Values::new(),
            log: Vec::new(),
            last_scan: None,
            copied_at: None,
        }
    }

    /// Re-reads packages that appeared, vanished or changed on disk.
    pub fn refresh(&mut self) {
        for entry in &mut self.entries {
            entry.poll_tests();
        }
        if self.last_scan.is_some_and(|t| t.elapsed() < RESCAN) {
            return;
        }
        self.last_scan = Some(Instant::now());
        let selected_dir = self.entries.get(self.selected).map(|e| e.dir.clone());
        let dirs = package::list(&self.root);
        let mut old: Vec<Entry> = std::mem::take(&mut self.entries);
        for dir in dirs {
            let stamp = newest_change(&dir);
            let entry = match old.iter().position(|e| e.dir == dir) {
                Some(i) if old[i].stamp == stamp => old.swap_remove(i),
                _ => Entry::load(&dir),
            };
            self.entries.push(entry);
        }
        let new_index = selected_dir
            .and_then(|d| self.entries.iter().position(|e| e.dir == d))
            .unwrap_or(0);
        if new_index != self.selected {
            self.values.clear();
        }
        self.selected = new_index;
    }

    /// Whether test results are still on their way.
    pub fn testing(&self) -> bool {
        self.entries.iter().any(|e| e.running.is_some())
    }

    /// The usable package with this id.
    pub fn engine(&self, id: &str) -> Option<&Engine> {
        self.entries
            .iter()
            .find(|e| e.usable() && e.id() == Some(id))
            .and_then(|e| e.engine.as_ref())
    }

    /// Usable packages as `(id, name)`, for choosing a campaign's system.
    pub fn choices(&self) -> Vec<(String, String)> {
        self.entries
            .iter()
            .filter(|e| e.usable())
            .filter_map(|e| Some((e.id()?.to_owned(), e.title.clone())))
            .collect()
    }

    fn select(&mut self, index: usize) {
        if index != self.selected {
            self.selected = index;
            self.values.clear();
            self.log.clear();
        }
    }

    fn run_action(&mut self, id: &str, label: &str) {
        let Some(engine) = self
            .entries
            .get(self.selected)
            .and_then(|e| e.engine.as_ref())
        else {
            return;
        };
        let entry = match engine.run(id, &self.values, &mut RandomDice) {
            Ok(outcome) => {
                let lines = sheet::describe(&outcome);
                for (k, v) in outcome.changes {
                    self.values.insert(k, v);
                }
                LogEntry {
                    title: label.to_owned(),
                    lines,
                    error: false,
                }
            }
            Err(message) => LogEntry {
                title: label.to_owned(),
                lines: vec![message],
                error: true,
            },
        };
        self.log.push(entry);
        if self.log.len() > MAX_LOG {
            self.log.remove(0);
        }
    }
}

/// Latest modification time of any file in the package folder.
fn newest_change(dir: &Path) -> Option<SystemTime> {
    let mut newest = None;
    let mut stack = vec![dir.to_owned()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(entry.path());
            } else if let Ok(t) = meta.modified() {
                newest = newest.max(Some(t));
            }
        }
    }
    newest
}

pub fn show(ui: &mut Ui, lang: Lang, view: &mut SystemsView) {
    view.refresh();
    ui.ctx().request_repaint_after(if view.testing() {
        Duration::from_millis(100)
    } else {
        RESCAN
    });
    if view.entries.is_empty() {
        widgets::empty_state(ui, ui.max_rect(), tr(lang, Key::SystemsEmpty));
        return;
    }

    let full = ui.max_rect();
    let list_rect = egui::Rect::from_min_size(full.min, vec2(LIST_WIDTH, full.height()));
    let log_rect =
        egui::Rect::from_min_max(egui::pos2(full.right() - LOG_WIDTH, full.top()), full.max);
    let gap = 16.0;
    let sheet_rect = egui::Rect::from_min_max(
        egui::pos2(list_rect.right() + gap, full.top()),
        egui::pos2(log_rect.left() - gap, full.bottom()),
    );

    let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list_rect));
    system_list(&mut list_ui, lang, view);

    let mut sheet_ui = ui.new_child(egui::UiBuilder::new().max_rect(sheet_rect));
    sheet_column(&mut sheet_ui, lang, view);

    let mut log_ui = ui.new_child(egui::UiBuilder::new().max_rect(log_rect));
    log(&mut log_ui, lang, view);
}

fn system_list(ui: &mut Ui, lang: Lang, view: &mut SystemsView) {
    ui.label(caption(tr(lang, Key::NavSystems)));
    let mut clicked = None;
    for (i, entry) in view.entries.iter().enumerate() {
        let selected = i == view.selected;
        let fill = if selected {
            color::HOVER
        } else {
            Color32::TRANSPARENT
        };
        let response = Frame::NONE
            .fill(fill)
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&entry.title).color(color::TEXT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !entry.problems.is_empty() || entry.failed_tests() > 0 {
                            ui.label(RichText::new("●").color(color::DANGER));
                        }
                    });
                });
                ui.label(
                    RichText::new(&entry.subtitle)
                        .small()
                        .color(color::TEXT_MUTED),
                );
            })
            .response
            .interact(egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.hovered() && !selected {
            ui.painter().rect_stroke(
                response.rect,
                CornerRadius::same(8),
                Stroke::new(1.0, color::BORDER),
                egui::StrokeKind::Inside,
            );
        }
        if response.clicked() {
            clicked = Some(i);
        }
    }
    if let Some(i) = clicked {
        view.select(i);
    }

    // How to connect an AI agent, at the bottom of the column.
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        let command = std::env::current_exe()
            .map(|p| format!("\"{}\" mcp", p.display()))
            .unwrap_or_else(|_| "ttrpg-core.exe mcp".to_owned());
        let copied = view
            .copied_at
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2));
        let label = if copied {
            tr(lang, Key::Copied)
        } else {
            tr(lang, Key::Copy)
        };
        if ui.button(label).clicked() {
            ui.ctx().copy_text(command.clone());
            view.copied_at = Some(Instant::now());
        }
        Frame::NONE
            .fill(color::BG)
            .stroke(Stroke::new(1.0, color::BORDER))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(
                    egui::Label::new(
                        RichText::new(&command)
                            .monospace()
                            .size(11.0)
                            .color(color::TEXT),
                    )
                    .wrap(),
                );
            });
        ui.label(
            RichText::new(tr(lang, Key::SystemsAgentHint))
                .small()
                .color(color::TEXT_MUTED),
        );
        ui.label(caption(tr(lang, Key::SystemsAgent)));
    });
}

fn sheet_column(ui: &mut Ui, lang: Lang, view: &mut SystemsView) {
    let Some(entry) = view.entries.get(view.selected) else {
        return;
    };
    let mut action = None;
    let mut reset = false;
    egui::ScrollArea::vertical()
        .id_salt("sheet")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading(RichText::new(&entry.title).color(color::TEXT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if entry.usable() && ui.button(tr(lang, Key::SystemsReset)).clicked() {
                        reset = true;
                    }
                    if !entry.tests.is_empty() {
                        let failed = entry.failed_tests();
                        let text = format!(
                            "{} {}/{}",
                            tr(lang, Key::SystemsTests),
                            entry.tests.len() - failed,
                            entry.tests.len()
                        );
                        let c = if failed == 0 {
                            color::TEXT_MUTED
                        } else {
                            color::DANGER
                        };
                        ui.label(RichText::new(text).small().color(c));
                    }
                });
            });
            if !entry.description.is_empty() {
                ui.label(RichText::new(&entry.description).color(color::TEXT_MUTED));
            }
            ui.label(
                RichText::new(entry.dir.display().to_string())
                    .monospace()
                    .size(11.0)
                    .color(color::TEXT_MUTED),
            );
            ui.add_space(8.0);

            if !entry.problems.is_empty() {
                sheet::problems(ui, lang, &entry.problems);
                return;
            }
            for t in entry.tests.iter().filter(|t| t.error.is_some()) {
                ui.label(
                    RichText::new(format!(
                        "{} · {}: {}",
                        t.file,
                        t.name,
                        t.error.as_deref().unwrap_or_default()
                    ))
                    .small()
                    .color(color::DANGER),
                );
            }
            let Some(engine) = &entry.engine else { return };
            let event = sheet::sections(ui, lang, engine, &mut view.values, "systems");
            action = event.action;
        });
    if reset {
        view.values.clear();
    }
    if let Some((id, label)) = action {
        view.run_action(&id, &label);
    }
}

fn log(ui: &mut Ui, lang: Lang, view: &mut SystemsView) {
    Frame::NONE
        .fill(color::BG)
        .stroke(Stroke::new(1.0, color::BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.label(caption(tr(lang, Key::SystemsLog)));
            if view.log.is_empty() {
                ui.label(
                    RichText::new(tr(lang, Key::SystemsLogEmpty))
                        .small()
                        .color(color::TEXT_MUTED),
                );
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt("log")
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for entry in &view.log {
                        ui.label(
                            RichText::new(&entry.title)
                                .color(color::TEXT)
                                .family(egui::FontFamily::Name(family::MEDIUM.into())),
                        );
                        for line in &entry.lines {
                            sheet::log_line(ui, line, entry.error);
                        }
                        ui.add_space(6.0);
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::package::Value;
    use crate::system::template;

    #[test]
    fn picks_up_packages_and_their_changes() {
        let root = std::env::temp_dir().join(format!("ttrpg-core-sysview-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        template::install_example_if_empty(&root).unwrap();

        let mut view = SystemsView::new(root.clone());
        view.refresh();
        while view.testing() {
            std::thread::sleep(Duration::from_millis(10));
            view.refresh();
        }
        assert_eq!(view.entries.len(), 1);
        assert!(view.entries[0].usable());
        assert_eq!(view.entries[0].failed_tests(), 0);

        view.run_action("rest", "Rest");
        assert_eq!(view.values["hp"], Value::Number(14.0));
        view.run_action("attack", "Attack");
        assert!(!view.log[1].error);
        assert!(view.log[1].lines.iter().any(|l| l.starts_with('🎲')));

        // Break the formula on disk; the next scan reloads the package.
        let manifest = root.join("example").join(package::MANIFEST);
        let text = std::fs::read_to_string(&manifest).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&manifest, text.replace("10 + body * 2", "10 + nope")).unwrap();
        view.last_scan = None;
        view.refresh();
        assert!(!view.entries[0].usable());
        assert!(view.entries[0].problems[0].message.contains("nope"));

        std::fs::remove_dir_all(&root).unwrap();
    }
}
