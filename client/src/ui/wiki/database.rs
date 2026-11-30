//! A database page as a table, and a record's values above its text.

use eframe::egui::{
    self, Align, Color32, CornerRadius, Id, Layout, Margin, PopupCloseBehavior, RichText,
    ScrollArea, Sense, Stroke, Ui, vec2,
};
use serde_json::{Map, Value, json};

use crate::i18n::{Key, Lang, tr};
use crate::theme::color;
use crate::wiki::db::{self, Database, Property, Record, Variant};

const TITLE_WIDTH: f32 = 240.0;
const CELL_WIDTH: f32 = 170.0;
const ROW: f32 = 30.0;

/// What the GM did to a database.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    AddProperty(String),
    Rename(String, String),
    Variants(String, Vec<Variant>),
    Move(String, usize),
    DeleteProperty(String),
    Set {
        record: String,
        property: String,
        value: Option<Value>,
    },
    AddRecord,
    Open(String),
    DeleteRecord(String),
    /// A typed value that is not one of its kind.
    Invalid,
}

/// The name of a property type.
pub fn kind_name(lang: Lang, kind: &str) -> &'static str {
    tr(
        lang,
        match kind {
            "number" => Key::DbNumber,
            "select" => Key::DbSelect,
            "multi_select" => Key::DbMultiSelect,
            "checkbox" => Key::DbCheckbox,
            "date" => Key::DbDate,
            "url" => Key::DbUrl,
            "relation" => Key::DbRelation,
            "game_link" => Key::DbGameLink,
            _ => Key::DbText,
        },
    )
}

fn kind_icon(kind: &str) -> &'static str {
    match kind {
        "number" => "#",
        "select" => "◉",
        "multi_select" => "☰",
        "checkbox" => "☑",
        "date" => "📅",
        "url" => "🔗",
        "relation" => "↗",
        "game_link" => "🗺",
        _ => "Aa",
    }
}

/// A select variant's chip colour on the dark theme.
pub fn chip_color(name: &str) -> Color32 {
    match name {
        "brown" => Color32::from_rgb(0x4A, 0x37, 0x2B),
        "orange" => Color32::from_rgb(0x5C, 0x3B, 0x1E),
        "yellow" => Color32::from_rgb(0x58, 0x4C, 0x1C),
        "green" => Color32::from_rgb(0x1F, 0x46, 0x30),
        "blue" => Color32::from_rgb(0x1E, 0x3A, 0x5A),
        "purple" => Color32::from_rgb(0x3D, 0x2C, 0x5A),
        "red" => Color32::from_rgb(0x5A, 0x24, 0x24),
        _ => Color32::from_rgb(0x34, 0x34, 0x34),
    }
}

fn chip(ui: &mut Ui, v: &Variant) {
    egui::Frame::NONE
        .fill(chip_color(&v.color))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(&v.name).size(13.0).color(color::TEXT));
        });
}

/// The whole table: a header of properties, a row per record, and a row to
/// add one.
pub fn table(ui: &mut Ui, lang: Lang, db_id: &str, db: Option<&Database>, acts: &mut Vec<Act>) {
    let Some(db) = db else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(RichText::new(tr(lang, Key::WikiLoading)).color(color::TEXT_MUTED));
        });
        return;
    };
    let width =
        (TITLE_WIDTH + CELL_WIDTH * db.properties.len() as f32 + 48.0).max(ui.available_width());
    ScrollArea::horizontal()
        .id_salt(("db-table", db_id))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_min_width(width);
            header(ui, lang, db, acts);
            line(ui, width);
            for r in &db.records {
                row(ui, lang, db, r, acts);
                line(ui, width);
            }
            let add = ui.add(
                egui::Button::new(
                    RichText::new(format!("+  {}", tr(lang, Key::DbNewRecord)))
                        .color(color::TEXT_MUTED),
                )
                .frame(false)
                .min_size(vec2(TITLE_WIDTH, ROW)),
            );
            if add.clicked() && db.records.len() < db::MAX_RECORDS {
                acts.push(Act::AddRecord);
            }
        });
}

/// A row of cells of fixed widths; `draw` fills the cell `i`.
fn cells(ui: &mut Ui, widths: &[f32], mut draw: impl FnMut(&mut Ui, usize)) {
    let total: f32 = widths.iter().sum();
    let (rect, _) = ui.allocate_exact_size(vec2(total, ROW), Sense::hover());
    let mut x = rect.left();
    for (i, w) in widths.iter().enumerate() {
        let r = egui::Rect::from_min_size(egui::pos2(x, rect.top()), vec2(*w, ROW));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(r.shrink2(vec2(6.0, 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        child.set_clip_rect(r.intersect(ui.clip_rect()));
        draw(&mut child, i);
        x += w;
    }
}

fn widths(db: &Database) -> Vec<f32> {
    let mut w = vec![TITLE_WIDTH];
    w.extend(db.properties.iter().map(|_| CELL_WIDTH));
    w
}

fn line(ui: &mut Ui, width: f32) {
    let y = ui.cursor().top();
    let x = ui.cursor().left();
    ui.painter()
        .hline(x..=x + width, y, Stroke::new(1.0, color::BORDER));
}

fn header(ui: &mut Ui, lang: Lang, db: &Database, acts: &mut Vec<Act>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        cells(ui, &widths(db), |ui, i| match i {
            0 => {
                ui.label(RichText::new(tr(lang, Key::DbTitle)).color(color::TEXT_MUTED));
            }
            _ => column_header(ui, lang, db, i - 1, &db.properties[i - 1], acts),
        });
        if db.properties.len() < db::MAX_PROPERTIES {
            let add = ui
                .add(
                    egui::Button::new(RichText::new("+").size(16.0).color(color::TEXT_MUTED))
                        .frame(false)
                        .min_size(vec2(40.0, ROW)),
                )
                .on_hover_text(tr(lang, Key::DbAddProperty));
            egui::Popup::menu(&add)
                .close_behavior(PopupCloseBehavior::CloseOnClick)
                .show(|ui| {
                    ui.set_min_width(180.0);
                    for kind in db::KINDS {
                        let label = format!("{}   {}", kind_icon(kind), kind_name(lang, kind));
                        if ui.button(label).clicked() {
                            acts.push(Act::AddProperty(kind.to_owned()));
                        }
                    }
                });
        }
    });
}

/// A column's name; its menu renames, sets variants, moves and deletes it.
fn column_header(
    ui: &mut Ui,
    lang: Lang,
    db: &Database,
    i: usize,
    p: &Property,
    acts: &mut Vec<Act>,
) {
    let button = ui.add(
        egui::Button::new(
            RichText::new(format!("{}  {}", kind_icon(&p.kind), p.name)).color(color::TEXT_MUTED),
        )
        .frame(false)
        .truncate(),
    );
    let name_id = Id::unique(("db-prop-name", &p.id));
    egui::Popup::menu(&button)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(240.0);
            let mut name: String = ui
                .data(|d| d.get_temp(name_id))
                .unwrap_or_else(|| p.name.clone());
            let field = ui.add(
                egui::TextEdit::singleline(&mut name)
                    .char_limit(db::MAX_NAME)
                    .desired_width(f32::INFINITY),
            );
            ui.data_mut(|d| d.insert_temp(name_id, name.clone()));
            let done = field.lost_focus();
            let trimmed = name.trim();
            if done && !trimmed.is_empty() && trimmed != p.name {
                acts.push(Act::Rename(p.id.clone(), trimmed.to_owned()));
            }
            if done {
                ui.data_mut(|d| d.remove::<String>(name_id));
            }
            ui.label(
                RichText::new(kind_name(lang, &p.kind))
                    .size(12.0)
                    .color(color::TEXT_MUTED),
            );
            if matches!(p.kind.as_str(), "select" | "multi_select") {
                ui.separator();
                variants_editor(ui, lang, p, acts);
            }
            ui.separator();
            if i > 0 && ui.button(tr(lang, Key::DbMoveLeft)).clicked() {
                acts.push(Act::Move(p.id.clone(), i - 1));
                ui.close();
            }
            if i + 1 < db.properties.len() && ui.button(tr(lang, Key::DbMoveRight)).clicked() {
                acts.push(Act::Move(p.id.clone(), i + 1));
                ui.close();
            }
            if ui
                .button(RichText::new(tr(lang, Key::DbDeleteProperty)).color(color::DANGER))
                .clicked()
            {
                acts.push(Act::DeleteProperty(p.id.clone()));
                ui.close();
            }
        });
}

/// The variants of a select: renamed, recoloured, removed and added.
fn variants_editor(ui: &mut Ui, lang: Lang, p: &Property, acts: &mut Vec<Act>) {
    let mut list = p.variants();
    let mut changed = false;
    let mut remove = None;
    for (i, v) in list.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            // A click gives the next colour.
            let dot = ui
                .add(
                    egui::Button::new("")
                        .fill(chip_color(&v.color))
                        .min_size(vec2(16.0, 16.0))
                        .corner_radius(8),
                )
                .on_hover_text(tr(lang, Key::DbColor));
            if dot.clicked() {
                let at = db::COLORS.iter().position(|c| *c == v.color).unwrap_or(0);
                v.color = db::COLORS[(at + 1) % db::COLORS.len()].to_owned();
                changed = true;
            }
            let id = Id::unique(("db-variant", &p.id, i));
            let mut name: String = ui
                .data(|d| d.get_temp(id))
                .unwrap_or_else(|| v.name.clone());
            let field = ui.add(
                egui::TextEdit::singleline(&mut name)
                    .char_limit(db::MAX_NAME)
                    .desired_width(150.0),
            );
            ui.data_mut(|d| d.insert_temp(id, name.clone()));
            if field.lost_focus() {
                ui.data_mut(|d| d.remove::<String>(id));
                if !name.trim().is_empty() && name.trim() != v.name {
                    v.name = name.trim().to_owned();
                    changed = true;
                }
            }
            if ui
                .add(egui::Button::new(RichText::new("✕").color(color::TEXT_MUTED)).frame(false))
                .clicked()
            {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        list.remove(i);
        changed = true;
    }
    if list.len() < db::MAX_OPTIONS {
        let id = Id::unique(("db-variant-new", &p.id));
        let mut name: String = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        let field = ui.add(
            egui::TextEdit::singleline(&mut name)
                .hint_text(tr(lang, Key::DbNewVariant))
                .char_limit(db::MAX_NAME)
                .desired_width(f32::INFINITY),
        );
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if enter && !name.trim().is_empty() {
            list.push(Variant {
                id: String::new(),
                name: name.trim().to_owned(),
                color: db::COLORS[list.len() % db::COLORS.len()].to_owned(),
            });
            changed = true;
            name.clear();
            field.request_focus();
        }
        ui.data_mut(|d| d.insert_temp(id, name));
    }
    if changed {
        acts.push(Act::Variants(p.id.clone(), list));
    }
}

fn row(ui: &mut Ui, lang: Lang, db: &Database, r: &Record, acts: &mut Vec<Act>) {
    cells(ui, &widths(db), |ui, i| {
        if i > 0 {
            cell(ui, lang, &db.properties[i - 1], &r.id, &r.props, acts);
            return;
        }
        {
            {
                let title = if r.title.trim().is_empty() {
                    RichText::new(tr(lang, Key::WikiUntitled)).color(color::TEXT_MUTED)
                } else {
                    RichText::new(&r.title).color(color::TEXT)
                };
                let icon = if r.icon.is_empty() { "📄" } else { &r.icon };
                let link = ui
                    .add(
                        egui::Label::new(RichText::new(format!("{icon} ")).size(13.0))
                            .selectable(false),
                    )
                    .union(ui.add(egui::Label::new(title).truncate().sense(Sense::click())))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if link.clicked() {
                    acts.push(Act::Open(r.id.clone()));
                }
                link.context_menu(|ui| {
                    if ui.button(tr(lang, Key::DbOpenRecord)).clicked() {
                        acts.push(Act::Open(r.id.clone()));
                    }
                    if ui
                        .button(RichText::new(tr(lang, Key::DbDeleteRecord)).color(color::DANGER))
                        .clicked()
                    {
                        acts.push(Act::DeleteRecord(r.id.clone()));
                    }
                });
            }
        }
    });
}

/// A record's values, one per line: shown above a record's text.
pub fn record(
    ui: &mut Ui,
    lang: Lang,
    record_id: &str,
    db: Option<&Database>,
    props: &Map<String, Value>,
    acts: &mut Vec<Act>,
) {
    let Some(db) = db else {
        return;
    };
    let value = ui.available_width().clamp(120.0, 420.0);
    for p in &db.properties {
        cells(ui, &[170.0, value], |ui, i| {
            if i == 0 {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("{}  {}", kind_icon(&p.kind), p.name))
                            .color(color::TEXT_MUTED),
                    )
                    .truncate(),
                );
            } else {
                cell(ui, lang, p, record_id, props, acts);
            }
        });
    }
}

/// One value: edited in place by its kind.
fn cell(
    ui: &mut Ui,
    lang: Lang,
    p: &Property,
    record: &str,
    props: &Map<String, Value>,
    acts: &mut Vec<Act>,
) {
    let value = props.get(&p.id);
    let set = |acts: &mut Vec<Act>, value: Option<Value>| {
        acts.push(Act::Set {
            record: record.to_owned(),
            property: p.id.clone(),
            value,
        });
    };
    match p.kind.as_str() {
        "checkbox" => {
            let mut on = value.and_then(Value::as_bool).unwrap_or(false);
            if ui.checkbox(&mut on, "").changed() {
                set(acts, Some(json!(on)));
            }
        }
        "select" | "multi_select" => {
            let multi = p.kind == "multi_select";
            let all = p.variants();
            let chosen: Vec<String> = match value {
                Some(v) if multi => db::ids(v),
                Some(v) => v.as_str().map(|s| vec![s.to_owned()]).unwrap_or_default(),
                None => Vec::new(),
            };
            let resp = ui
                .horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for v in all.iter().filter(|v| chosen.contains(&v.id)) {
                        chip(ui, v);
                    }
                    let rest = ui.available_size_before_wrap();
                    ui.allocate_exact_size(vec2(rest.x.max(8.0), ROW - 6.0), Sense::hover());
                })
                .response
                .interact(Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            egui::Popup::menu(&resp)
                .close_behavior(if multi {
                    PopupCloseBehavior::CloseOnClickOutside
                } else {
                    PopupCloseBehavior::CloseOnClick
                })
                .show(|ui| {
                    ui.set_min_width(180.0);
                    if all.is_empty() {
                        ui.label(
                            RichText::new(tr(lang, Key::DbNoVariants)).color(color::TEXT_MUTED),
                        );
                    }
                    for v in &all {
                        let on = chosen.contains(&v.id);
                        let b = ui.add(egui::Button::selectable(on, &v.name));
                        if b.clicked() {
                            let next = if multi {
                                let mut ids = chosen.clone();
                                if on {
                                    ids.retain(|x| *x != v.id);
                                } else {
                                    ids.push(v.id.clone());
                                }
                                (!ids.is_empty()).then(|| json!(ids))
                            } else {
                                (!on).then(|| json!(v.id))
                            };
                            set(acts, next);
                        }
                    }
                });
        }
        "relation" | "game_link" => {
            let n = value.and_then(Value::as_array).map_or(0, Vec::len);
            if n > 0 {
                ui.label(RichText::new(format!("↗ {n}")).color(color::TEXT_MUTED));
            }
        }
        _ => text_cell(ui, p, record, value, acts),
    }
}

/// A value typed as text: shown as a label until clicked.
fn text_cell(ui: &mut Ui, p: &Property, record: &str, value: Option<&Value>, acts: &mut Vec<Act>) {
    let id = Id::unique(("db-cell", record, &p.id));
    let shown = db::text(p, value);
    let editing: Option<String> = ui.data(|d| d.get_temp(id));
    match editing {
        None => {
            let resp = ui
                .add(
                    egui::Label::new(RichText::new(&shown).color(color::TEXT))
                        .truncate()
                        .sense(Sense::click()),
                )
                .union(
                    ui.allocate_exact_size(ui.available_size_before_wrap(), Sense::click())
                        .1,
                );
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }
            if resp.clicked() {
                ui.data_mut(|d| d.insert_temp(id, shown.clone()));
                ui.memory_mut(|m| m.request_focus(id.with("edit")));
            }
            if p.kind == "url" && !shown.is_empty() && resp.hovered() {
                resp.on_hover_text(&shown);
            }
        }
        Some(mut text) => {
            let field = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .id(id.with("edit"))
                    .char_limit(db::MAX_TEXT)
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(4, 2)),
            );
            let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
            if field.lost_focus() || escape {
                ui.data_mut(|d| d.remove::<String>(id));
                if !escape && text != shown {
                    match db::parse(p, &text) {
                        Ok(v) => acts.push(Act::Set {
                            record: record.to_owned(),
                            property: p.id.clone(),
                            value: v,
                        }),
                        Err(()) => acts.push(Act::Invalid),
                    }
                }
            } else {
                ui.data_mut(|d| d.insert_temp(id, text));
            }
        }
    }
}
