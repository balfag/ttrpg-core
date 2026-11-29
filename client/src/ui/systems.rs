//! The "Systems" screen: installed game system packages, a live character
//! sheet built from the selected one, its actions and a log of results.
//! Packages are re-read when their files change, so edits made by hand or by
//! an AI agent over MCP show up at once.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, RichText, Stroke, Ui, vec2};

use crate::i18n::{Key, Lang, tr};
use crate::system::dice::RandomDice;
use crate::system::engine::{self, Engine, Outcome, TestResult, Values};
use crate::system::package::{self, FieldType, Package, Problem, Value};
use crate::theme::{color, family};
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
                let tests = match (&engine, problems.is_empty()) {
                    (Some(e), true) => e.run_tests(),
                    _ => Vec::new(),
                };
                Self {
                    dir: dir.to_owned(),
                    title,
                    subtitle,
                    description,
                    engine,
                    problems,
                    tests,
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
                stamp,
            },
        }
    }

    fn usable(&self) -> bool {
        self.engine.is_some() && self.problems.is_empty()
    }

    fn failed_tests(&self) -> usize {
        self.tests.iter().filter(|t| t.error.is_some()).count()
    }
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
                let lines = describe(&outcome);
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

/// Lines for the log: what the action said, then the dice.
fn describe(outcome: &Outcome) -> Vec<String> {
    let mut lines = outcome.say.clone();
    for roll in &outcome.rolls {
        let dice: Vec<String> = roll
            .dice
            .iter()
            .map(|d| {
                if d.kept {
                    d.value.to_string()
                } else {
                    format!("({})", d.value)
                }
            })
            .collect();
        lines.push(format!(
            "🎲 {} = {}  [{}]",
            roll.expr,
            roll.total,
            dice.join(", ")
        ));
    }
    lines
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
    ui.ctx().request_repaint_after(RESCAN);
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
    sheet(&mut sheet_ui, lang, view);

    let mut log_ui = ui.new_child(egui::UiBuilder::new().max_rect(log_rect));
    log(&mut log_ui, lang, view);
}

fn caption(text: &str) -> RichText {
    RichText::new(text.to_uppercase())
        .size(11.0)
        .color(color::TEXT_MUTED)
        .family(egui::FontFamily::Name(family::MEDIUM.into()))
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

fn sheet(ui: &mut Ui, lang: Lang, view: &mut SystemsView) {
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
                problems(ui, lang, &entry.problems);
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
            let computed = engine.evaluate(&view.values);
            let sheet_values = match &computed {
                Ok(v) => v.clone(),
                Err(p) => {
                    problems(ui, lang, p);
                    return;
                }
            };
            let package = engine.package();
            for section in package.sheet_sections() {
                section_card(ui, &section.title, |ui| {
                    let columns = usize::from(section.columns.max(1));
                    egui::Grid::new(("section", &section.title))
                        .num_columns(columns)
                        .spacing(vec2(16.0, 12.0))
                        .min_col_width(
                            (ui.available_width() - 16.0 * (columns as f32 - 1.0)) / columns as f32,
                        )
                        .show(ui, |ui| {
                            for (i, id) in section.fields.iter().enumerate() {
                                if let Some(field) = package.field(id) {
                                    field_cell(ui, field, &sheet_values, &mut view.values);
                                }
                                if (i + 1) % columns == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                    if !section.actions.is_empty() {
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            for id in &section.actions {
                                let Some(a) = package.manifest.actions.iter().find(|a| &a.id == id)
                                else {
                                    continue;
                                };
                                let mut button = ui.add(egui::Button::new(
                                    RichText::new(&a.label).color(color::TEXT),
                                ));
                                if !a.hint.is_empty() {
                                    button = button.on_hover_text(&a.hint);
                                }
                                if button.clicked() {
                                    action = Some((a.id.clone(), a.label.clone()));
                                }
                            }
                        });
                    }
                });
                ui.add_space(10.0);
            }
        });
    if reset {
        view.values.clear();
    }
    if let Some((id, label)) = action {
        view.run_action(&id, &label);
    }
}

fn problems(ui: &mut Ui, lang: Lang, list: &[Problem]) {
    section_card(ui, tr(lang, Key::SystemsProblems), |ui| {
        for p in list {
            ui.label(RichText::new(p.to_string()).color(color::DANGER));
        }
    });
}

fn section_card(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    Frame::NONE
        .fill(color::CARD)
        .stroke(Stroke::new(1.0, color::BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(caption(title));
            ui.add_space(2.0);
            add(ui);
        });
}

fn field_cell(ui: &mut Ui, field: &package::Field, sheet: &Values, inputs: &mut Values) {
    ui.vertical(|ui| {
        let label = ui.label(RichText::new(&field.label).small().color(color::TEXT_MUTED));
        if !field.hint.is_empty() {
            label.on_hover_text(&field.hint);
        }
        let current = sheet
            .get(&field.id)
            .cloned()
            .unwrap_or_else(|| field.kind.zero());
        if field.is_computed() {
            ui.label(
                RichText::new(current.display())
                    .size(18.0)
                    .color(color::TEXT)
                    .family(egui::FontFamily::Name(family::MEDIUM.into())),
            )
            .on_hover_text(field.formula.as_deref().unwrap_or_default());
            return;
        }
        match (field.kind, current) {
            (FieldType::Number, Value::Number(mut n)) => {
                let mut drag = egui::DragValue::new(&mut n).speed(0.1).fixed_decimals(0);
                if let Some(min) = field.min {
                    drag = drag.range(min..=field.max.unwrap_or(f64::INFINITY));
                } else if let Some(max) = field.max {
                    drag = drag.range(f64::NEG_INFINITY..=max);
                }
                if ui.add_sized([96.0, 28.0], drag).changed() {
                    inputs.insert(field.id.clone(), Value::Number(n.round()));
                }
            }
            (FieldType::Text, Value::Text(mut t)) => {
                let edit = egui::TextEdit::singleline(&mut t)
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(8, 6));
                if ui.add(edit).changed() {
                    inputs.insert(field.id.clone(), Value::Text(t));
                }
            }
            (FieldType::Bool, Value::Bool(mut b)) => {
                if ui.checkbox(&mut b, "").changed() {
                    inputs.insert(field.id.clone(), Value::Bool(b));
                }
            }
            (_, other) => {
                ui.label(other.display());
            }
        }
    });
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
                            let c = if entry.error {
                                color::DANGER
                            } else if line.starts_with('🎲') {
                                color::TEXT_MUTED
                            } else {
                                color::TEXT
                            };
                            let text = RichText::new(line).color(c);
                            let text = if line.starts_with('🎲') {
                                text.small()
                            } else {
                                text
                            };
                            ui.add(egui::Label::new(text).wrap());
                        }
                        ui.add_space(6.0);
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::template;

    #[test]
    fn picks_up_packages_and_their_changes() {
        let root = std::env::temp_dir().join(format!("ttrpg-core-sysview-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        template::install_example_if_empty(&root).unwrap();

        let mut view = SystemsView::new(root.clone());
        view.refresh();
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
