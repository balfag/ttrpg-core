//! A character sheet built from a game system package: its sections, fields
//! and action buttons. Used by the "Systems" screen and by the campaign table.

use eframe::egui::{self, CornerRadius, Frame, Margin, RichText, Stroke, Ui, vec2};

use crate::i18n::{Key, Lang, tr};
use crate::system::engine::{Engine, Outcome, Values};
use crate::system::package::{self, FieldType, Problem, Value};
use crate::theme::{color, family};

/// What the user did on the sheet this frame.
#[derive(Debug, Default)]
pub struct SheetEvent {
    /// An editable field changed; the new value is already in `inputs`.
    pub changed: bool,
    /// An action button was pressed: `(id, label)`.
    pub action: Option<(String, String)>,
}

/// Draws the sections of the sheet for `inputs`; edits go into `inputs`.
/// `salt` keeps widget ids apart when several sheets exist.
pub fn sections(
    ui: &mut Ui,
    lang: Lang,
    engine: &Engine,
    inputs: &mut Values,
    salt: &str,
) -> SheetEvent {
    match engine.evaluate(inputs) {
        Ok(values) => sections_of(ui, &engine.package().manifest, &values, inputs, salt),
        Err(p) => {
            problems(ui, lang, &p);
            SheetEvent::default()
        }
    }
}

/// Draws a sheet from the manifest alone: `values` are all fields as they
/// should show, edits go into `inputs`. A player's client has no scripts and
/// shows computed fields as the GM's client reported them.
pub fn sections_of(
    ui: &mut Ui,
    manifest: &package::Manifest,
    values: &Values,
    inputs: &mut Values,
    salt: &str,
) -> SheetEvent {
    let mut event = SheetEvent::default();
    let package = manifest;
    for section in package.sheet_sections() {
        card(ui, &section.title, |ui| {
            let columns = usize::from(section.columns.max(1));
            egui::Grid::new((salt, "section", &section.title))
                .num_columns(columns)
                .spacing(vec2(16.0, 12.0))
                .min_col_width(
                    (ui.available_width() - 16.0 * (columns as f32 - 1.0)) / columns as f32,
                )
                .show(ui, |ui| {
                    for (i, id) in section.fields.iter().enumerate() {
                        if let Some(field) = package.field(id) {
                            event.changed |= field_cell(ui, field, values, inputs);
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
                        let Some(a) = package.actions.iter().find(|a| &a.id == id) else {
                            continue;
                        };
                        let mut button = ui.add(egui::Button::new(
                            RichText::new(&a.label).color(color::TEXT),
                        ));
                        if !a.hint.is_empty() {
                            button = button.on_hover_text(&a.hint);
                        }
                        if button.clicked() {
                            event.action = Some((a.id.clone(), a.label.clone()));
                        }
                    }
                });
            }
        });
        ui.add_space(10.0);
    }
    event
}

/// Small upper-case heading.
pub fn caption(text: &str) -> RichText {
    RichText::new(text.to_uppercase())
        .size(11.0)
        .color(color::TEXT_MUTED)
        .family(egui::FontFamily::Name(family::MEDIUM.into()))
}

pub fn problems(ui: &mut Ui, lang: Lang, list: &[Problem]) {
    card(ui, tr(lang, Key::SystemsProblems), |ui| {
        for p in list {
            ui.label(RichText::new(p.to_string()).color(color::DANGER));
        }
    });
}

/// A titled card around part of a sheet.
pub fn card(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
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

/// One field; returns whether the user changed it.
fn field_cell(ui: &mut Ui, field: &package::Field, sheet: &Values, inputs: &mut Values) -> bool {
    let mut changed = false;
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
        let new = match (field.kind, current) {
            (FieldType::Number, Value::Number(mut n)) => {
                let mut drag = egui::DragValue::new(&mut n).speed(0.1).fixed_decimals(0);
                if let Some(min) = field.min {
                    drag = drag.range(min..=field.max.unwrap_or(f64::INFINITY));
                } else if let Some(max) = field.max {
                    drag = drag.range(f64::NEG_INFINITY..=max);
                }
                ui.add_sized([96.0, 28.0], drag)
                    .changed()
                    .then(|| Value::Number(n.round()))
            }
            (FieldType::Text, Value::Text(mut t)) => {
                let edit = egui::TextEdit::singleline(&mut t)
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(8, 6));
                ui.add(edit).changed().then_some(Value::Text(t))
            }
            (FieldType::Bool, Value::Bool(mut b)) => {
                ui.checkbox(&mut b, "").changed().then_some(Value::Bool(b))
            }
            (_, other) => {
                ui.label(other.display());
                None
            }
        };
        if let Some(v) = new {
            inputs.insert(field.id.clone(), v);
            changed = true;
        }
    });
    changed
}

/// Lines for a log or chat: what the action said, then the dice.
pub fn describe(outcome: &Outcome) -> Vec<String> {
    let mut lines = outcome.say.clone();
    lines.extend(outcome.rolls.iter().map(roll_line));
    lines
}

/// "🎲 1d20+3 = 17  [14]"; dropped dice are in parentheses.
pub fn roll_line(roll: &crate::system::dice::Roll) -> String {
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
    format!("🎲 {} = {}  [{}]", roll.expr, roll.total, dice.join(", "))
}

/// A line of text in a log: dice lines are smaller and muted.
pub fn log_line(ui: &mut Ui, line: &str, error: bool) {
    let dice = line.starts_with('🎲');
    let c = if error {
        color::DANGER
    } else if dice {
        color::TEXT_MUTED
    } else {
        color::TEXT
    };
    let mut text = RichText::new(line).color(c);
    if dice {
        text = text.small();
    }
    ui.add(egui::Label::new(text).wrap());
}
