//! A database page as a table or cards, and a record's values above its text.

use std::collections::HashMap;

use eframe::egui::{
    self, Align, Color32, CornerRadius, Id, Layout, Margin, PopupCloseBehavior, RichText,
    ScrollArea, Sense, Stroke, Ui, vec2,
};
use serde_json::{Map, Value, json};

use crate::i18n::{Key, Lang, tr};
use crate::theme::color;
use crate::wiki::db::{
    self, Column, Database, Filter, Operand, Property, Record, Sort, Variant, View, ViewConfig,
};
use crate::wiki::net::{MentionHit, TreeNode};

const TITLE_WIDTH: f32 = 240.0;
const CELL_WIDTH: f32 = 170.0;
const CARD_WIDTH: f32 = 230.0;
const ROW: f32 = 30.0;

/// What the GM did to a database.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// A property of a kind; `name` is a base for its name.
    AddProperty {
        kind: String,
        options: Option<Value>,
        name: Option<String>,
    },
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
    AddView(String),
    RenameView(String, String),
    DeleteView(String),
    /// A view's filters, sorts or shown properties changed.
    Config(String, ViewConfig),
    /// Another database is needed: a relation's records.
    Need(String),
    /// A game link picker searches scenes and tokens: its key and query.
    Search(String, String),
    /// What a link just picked is called: "kind:id" and its name.
    Name(String, String),
    /// Show a scene or a token on the table.
    Follow(String, String),
}

/// What a database draws from besides itself.
pub struct Around<'a> {
    pub databases: &'a HashMap<String, Option<Database>>,
    pub tree: &'a [TreeNode],
    /// The answers of the scene and token search, and whose they are.
    pub search: Option<(&'a str, &'a [MentionHit])>,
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
        "multi_select" => "🏷",
        "checkbox" => "☑",
        "date" => "📅",
        "url" => "🔗",
        "relation" => "↗",
        "game_link" => "🗺",
        _ => "Aa",
    }
}

fn view_icon(kind: &str) -> &'static str {
    if kind == "cards" { "▦" } else { "📋" }
}

/// The name of a view kind, also a new view's name.
pub fn view_name(lang: Lang, kind: &str) -> &'static str {
    tr(
        lang,
        if kind == "cards" {
            Key::DbCards
        } else {
            Key::DbTable
        },
    )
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

fn chip_of(ui: &mut Ui, text: &str, fill: Color32) {
    egui::Frame::NONE
        .fill(fill)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(RichText::new(text).size(13.0).color(color::TEXT))
                    .selectable(false)
                    .truncate(),
            );
        });
}

fn chip(ui: &mut Ui, v: &Variant) {
    chip_of(ui, &v.name, chip_color(&v.color));
}

fn muted(ui: &mut Ui, text: &str) {
    ui.add(
        egui::Label::new(RichText::new(text).color(color::TEXT_MUTED))
            .selectable(false)
            .truncate(),
    );
}

/// The view shown now: the one the GM chose, else the first.
fn active<'a>(ui: &Ui, db_id: &str, db: &'a Database) -> Option<&'a View> {
    let chosen: Option<String> = ui.data(|d| d.get_temp(view_key(db_id)));
    chosen
        .and_then(|id| db.views.iter().find(|v| v.id == id))
        .or_else(|| db.views.first())
}

fn view_key(db_id: &str) -> Id {
    Id::unique(("db-view", db_id))
}

/// A database: its views, the active view's controls, and its records as
/// a table or as cards.
pub fn table(
    ui: &mut Ui,
    lang: Lang,
    db_id: &str,
    db: Option<&Database>,
    around: &Around,
    acts: &mut Vec<Act>,
) {
    let Some(db) = db else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(RichText::new(tr(lang, Key::WikiLoading)).color(color::TEXT_MUTED));
        });
        return;
    };
    let Some(view) = active(ui, db_id, db) else {
        return;
    };
    let cfg = view.config();
    toolbar(ui, lang, db_id, db, view, &cfg, acts);
    ui.add_space(6.0);
    let shown = db::shown(db, &cfg);
    if shown.len() < db.records.len() {
        ui.label(
            RichText::new(format!(
                "{} {} / {}",
                tr(lang, Key::DbShown),
                shown.len(),
                db.records.len()
            ))
            .size(12.0)
            .color(color::TEXT_MUTED),
        );
    }
    let columns: Vec<&Property> = db.properties.iter().filter(|p| cfg.shows(&p.id)).collect();
    if view.kind == "cards" {
        cards(ui, lang, db, &shown, &columns, around, acts);
    } else {
        grid(
            ui, lang, db_id, db, view, &cfg, &shown, &columns, around, acts,
        );
    }
}

/// The views as tabs, a new view, and the active view's filter, sort and
/// shown properties.
fn toolbar(
    ui: &mut Ui,
    lang: Lang,
    db_id: &str,
    db: &Database,
    view: &View,
    cfg: &ViewConfig,
    acts: &mut Vec<Act>,
) {
    ui.horizontal(|ui| {
        for v in &db.views {
            let b = ui.add(egui::Button::selectable(
                v.id == view.id,
                format!("{}  {}", view_icon(&v.kind), v.name),
            ));
            if b.clicked() {
                ui.data_mut(|d| d.insert_temp(view_key(db_id), v.id.clone()));
            }
            b.context_menu(|ui| {
                ui.set_min_width(200.0);
                let id = Id::unique(("db-view-name", &v.id));
                let mut name: String = ui
                    .data(|d| d.get_temp(id))
                    .unwrap_or_else(|| v.name.clone());
                let field = ui.add(
                    egui::TextEdit::singleline(&mut name)
                        .char_limit(db::MAX_NAME)
                        .desired_width(f32::INFINITY),
                );
                ui.data_mut(|d| d.insert_temp(id, name.clone()));
                if field.lost_focus() {
                    ui.data_mut(|d| d.remove::<String>(id));
                    if !name.trim().is_empty() && name.trim() != v.name {
                        acts.push(Act::RenameView(v.id.clone(), name.trim().to_owned()));
                    }
                }
                if db.views.len() > 1
                    && ui
                        .button(RichText::new(tr(lang, Key::DbDeleteView)).color(color::DANGER))
                        .clicked()
                {
                    acts.push(Act::DeleteView(v.id.clone()));
                    ui.close();
                }
            });
        }
        if db.views.len() < db::MAX_VIEWS {
            let add = ui
                .add(egui::Button::new(RichText::new("+").color(color::TEXT_MUTED)).frame(false))
                .on_hover_text(tr(lang, Key::DbAddView));
            egui::Popup::menu(&add)
                .close_behavior(PopupCloseBehavior::CloseOnClick)
                .show(|ui| {
                    for kind in ["table", "cards"] {
                        let label = format!("{}  {}", view_icon(kind), view_name(lang, kind));
                        if ui.button(label).clicked() {
                            acts.push(Act::AddView(kind.to_owned()));
                        }
                    }
                });
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut next = cfg.clone();
            let b = tool_button(ui, "👁", tr(lang, Key::DbProperties), 0);
            egui::Popup::menu(&b)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| shown_menu(ui, db, &mut next));
            let b = tool_button(ui, "⇅", tr(lang, Key::DbSort), next.sorts.len());
            egui::Popup::menu(&b)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| sorts_menu(ui, lang, db, &mut next));
            let b = tool_button(ui, "🔍", tr(lang, Key::DbFilter), next.filters.len());
            egui::Popup::menu(&b)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| filters_menu(ui, lang, db, &view.id, &mut next, acts));
            if next != *cfg {
                acts.push(Act::Config(view.id.clone(), next));
            }
        });
    });
}

/// A toolbar button, lit while it has something set.
fn tool_button(ui: &mut Ui, icon: &str, label: &str, count: usize) -> egui::Response {
    let text = if count > 0 {
        format!("{icon}  {label} · {count}")
    } else {
        format!("{icon}  {label}")
    };
    let tint = if count > 0 {
        color::TEXT
    } else {
        color::TEXT_MUTED
    };
    ui.add(egui::Button::new(RichText::new(text).size(13.0).color(tint)).frame(false))
}

/// What a column of a view is called.
fn column_name(lang: Lang, db: &Database, c: &Column) -> String {
    match c {
        Column::Property(id) => db
            .properties
            .iter()
            .find(|p| &p.id == id)
            .map(|p| format!("{}  {}", kind_icon(&p.kind), p.name))
            .unwrap_or_default(),
        Column::Field(f) => tr(
            lang,
            match f.as_str() {
                "createdAt" => Key::DbCreated,
                "updatedAt" => Key::DbUpdated,
                _ => Key::DbTitle,
            },
        )
        .to_owned(),
    }
}

fn column_kind<'a>(db: &'a Database, c: &'a Column) -> &'a str {
    match c {
        Column::Property(id) => db
            .properties
            .iter()
            .find(|p| &p.id == id)
            .map_or("", |p| p.kind.as_str()),
        Column::Field(f) => f.as_str(),
    }
}

fn op_name(lang: Lang, op: &str) -> &'static str {
    tr(
        lang,
        match op {
            "contains" => Key::DbOpContains,
            "not_contains" => Key::DbOpNotContains,
            "empty" => Key::DbOpEmpty,
            "not_empty" => Key::DbOpNotEmpty,
            "neq" => Key::DbOpNeq,
            "lt" => Key::DbOpLt,
            "lte" => Key::DbOpLte,
            "gt" => Key::DbOpGt,
            "gte" => Key::DbOpGte,
            "checked" => Key::DbOpChecked,
            "unchecked" => Key::DbOpUnchecked,
            "before" => Key::DbOpBefore,
            "after" => Key::DbOpAfter,
            _ => Key::DbOpEq,
        },
    )
}

/// The view's filters; every record must pass them all.
fn filters_menu(
    ui: &mut Ui,
    lang: Lang,
    db: &Database,
    view_id: &str,
    cfg: &mut ViewConfig,
    acts: &mut Vec<Act>,
) {
    ui.set_min_width(420.0);
    let mut remove = None;
    for (i, f) in cfg.filters.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.add_sized(
                vec2(130.0, 22.0),
                egui::Label::new(RichText::new(column_name(lang, db, &f.on)).color(color::TEXT))
                    .truncate(),
            );
            let kind = column_kind(db, &f.on).to_owned();
            ui.menu_button(op_name(lang, &f.op), |ui| {
                for (op, _) in db::ops(&kind) {
                    if ui
                        .selectable_label(f.op == *op, op_name(lang, op))
                        .clicked()
                    {
                        let same = db::ops(&kind)
                            .iter()
                            .find(|(o, _)| *o == f.op)
                            .map(|(_, v)| *v);
                        let now = db::ops(&kind)
                            .iter()
                            .find(|(o, _)| o == op)
                            .map(|(_, v)| *v);
                        if same != now {
                            f.value = None;
                        }
                        f.op = (*op).to_owned();
                    }
                }
            });
            let operand = db::ops(&kind)
                .iter()
                .find(|(o, _)| *o == f.op)
                .map_or(Operand::None, |(_, v)| *v);
            filter_value(
                ui,
                lang,
                db,
                (view_id, i),
                &f.on,
                operand,
                &mut f.value,
                acts,
            );
            if ui
                .add(egui::Button::new(RichText::new("✕").color(color::TEXT_MUTED)).frame(false))
                .clicked()
            {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        cfg.filters.remove(i);
    }
    if cfg.filters.len() < db::MAX_FILTERS {
        ui.menu_button(format!("+  {}", tr(lang, Key::DbAddFilter)), |ui| {
            let title = Column::Field("title".into());
            let mut add = |ui: &mut Ui, c: Column, kind: &str| {
                if ui.button(column_name(lang, db, &c)).clicked()
                    && let Some((op, _)) = db::ops(kind).first()
                {
                    cfg.filters.push(Filter {
                        on: c,
                        op: (*op).to_owned(),
                        value: None,
                    });
                }
            };
            add(ui, title, "title");
            for p in &db.properties {
                add(ui, Column::Property(p.id.clone()), &p.kind);
            }
        });
    }
}

/// The value a filter compares with, by what its operator needs.
#[allow(clippy::too_many_arguments)]
fn filter_value(
    ui: &mut Ui,
    lang: Lang,
    db: &Database,
    at: (&str, usize),
    on: &Column,
    operand: Operand,
    value: &mut Option<Value>,
    acts: &mut Vec<Act>,
) {
    match operand {
        Operand::None => {}
        Operand::Variant => {
            let variants = match on {
                Column::Property(id) => db
                    .properties
                    .iter()
                    .find(|p| &p.id == id)
                    .map(Property::variants)
                    .unwrap_or_default(),
                Column::Field(_) => Vec::new(),
            };
            let chosen = value
                .as_ref()
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let label = variants.iter().find(|v| v.id == chosen).map_or_else(
                || tr(lang, Key::DbChooseValue).to_owned(),
                |v| v.name.clone(),
            );
            ui.menu_button(label, |ui| {
                if variants.is_empty() {
                    ui.label(RichText::new(tr(lang, Key::DbNoVariants)).color(color::TEXT_MUTED));
                }
                for v in &variants {
                    if ui.selectable_label(v.id == chosen, &v.name).clicked() {
                        *value = Some(json!(v.id));
                    }
                }
            });
        }
        Operand::Text | Operand::Number | Operand::Date => {
            let id = Id::unique(("db-filter", at.0, at.1));
            let shown = match value {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Number(n)) => match n.as_f64() {
                    Some(f) if f.fract() == 0.0 && f.abs() < 9.0e15 => format!("{}", f as i64),
                    _ => n.to_string(),
                },
                _ => String::new(),
            };
            let mut text: String = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| shown.clone());
            let hint = match operand {
                Operand::Date => "2026-11-30",
                Operand::Number => "0",
                _ => tr(lang, Key::DbChooseValue),
            };
            let field = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .hint_text(hint)
                    .char_limit(db::MAX_FILTER_TEXT)
                    .desired_width(130.0),
            );
            if field.lost_focus() {
                ui.data_mut(|d| d.remove::<String>(id));
                let t = text.trim();
                let next = if t.is_empty() {
                    Ok(None)
                } else {
                    match operand {
                        Operand::Number => t
                            .replace(',', ".")
                            .parse::<f64>()
                            .ok()
                            .filter(|n| n.is_finite())
                            .map(|n| Some(json!(n)))
                            .ok_or(()),
                        Operand::Date => db::date(t).map(|d| Some(json!(d))).ok_or(()),
                        _ => Ok(Some(json!(t))),
                    }
                };
                match next {
                    Ok(v) if v != *value => *value = v,
                    Ok(_) => {}
                    Err(()) => acts.push(Act::Invalid),
                }
            } else {
                ui.data_mut(|d| d.insert_temp(id, text));
            }
        }
    }
}

/// The view's sorts: the first one decides, the next ones break ties.
fn sorts_menu(ui: &mut Ui, lang: Lang, db: &Database, cfg: &mut ViewConfig) {
    ui.set_min_width(300.0);
    let mut remove = None;
    for (i, s) in cfg.sorts.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.add_sized(
                vec2(150.0, 22.0),
                egui::Label::new(RichText::new(column_name(lang, db, &s.on)).color(color::TEXT))
                    .truncate(),
            );
            let (key, flip) = if s.dir == "desc" {
                (Key::DbDescending, "asc")
            } else {
                (Key::DbAscending, "desc")
            };
            if ui.button(tr(lang, key)).clicked() {
                s.dir = flip.to_owned();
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
        cfg.sorts.remove(i);
    }
    if cfg.sorts.len() < db::MAX_SORTS {
        ui.menu_button(format!("+  {}", tr(lang, Key::DbAddSort)), |ui| {
            let taken: Vec<Column> = cfg.sorts.iter().map(|s| s.on.clone()).collect();
            let columns = db::SORT_FIELDS
                .iter()
                .map(|f| Column::Field((*f).to_owned()))
                .chain(db.properties.iter().map(|p| Column::Property(p.id.clone())));
            for c in columns.filter(|c| !taken.contains(c)) {
                if ui.button(column_name(lang, db, &c)).clicked() {
                    cfg.sorts.push(Sort {
                        on: c,
                        dir: "asc".into(),
                    });
                }
            }
        });
    }
}

/// Which properties the view shows.
fn shown_menu(ui: &mut Ui, db: &Database, cfg: &mut ViewConfig) {
    ui.set_min_width(220.0);
    for p in &db.properties {
        let mut on = cfg.shows(&p.id);
        if ui
            .checkbox(&mut on, format!("{}  {}", kind_icon(&p.kind), p.name))
            .changed()
        {
            set_shown(db, cfg, &p.id, on);
        }
    }
}

/// Shows or hides a property; shown ones keep the database's order.
fn set_shown(db: &Database, cfg: &mut ViewConfig, id: &str, on: bool) {
    let was = cfg.visible.clone();
    cfg.visible = db
        .properties
        .iter()
        .filter(|p| if p.id == id { on } else { was.contains(&p.id) })
        .map(|p| p.id.clone())
        .collect();
}

/// The records as rows under a header of the shown properties.
#[allow(clippy::too_many_arguments)]
fn grid(
    ui: &mut Ui,
    lang: Lang,
    db_id: &str,
    db: &Database,
    view: &View,
    cfg: &ViewConfig,
    shown: &[usize],
    columns: &[&Property],
    around: &Around,
    acts: &mut Vec<Act>,
) {
    let mut widths = vec![TITLE_WIDTH];
    widths.extend(columns.iter().map(|_| CELL_WIDTH));
    let width = (widths.iter().sum::<f32>() + 48.0).max(ui.available_width());
    ScrollArea::horizontal()
        .id_salt(("db-table", db_id))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_min_width(width);
            header(ui, lang, db, view, cfg, columns, &widths, around, acts);
            line(ui, width);
            for &i in shown {
                let r = &db.records[i];
                cells(ui, &widths, |ui, c| {
                    if c == 0 {
                        title_cell(ui, lang, r, acts);
                    } else {
                        cell(ui, lang, db, columns[c - 1], &r.id, &r.props, around, acts);
                    }
                });
                line(ui, width);
            }
            new_record(ui, lang, db, acts);
        });
}

fn new_record(ui: &mut Ui, lang: Lang, db: &Database, acts: &mut Vec<Act>) {
    let add = ui.add(
        egui::Button::new(
            RichText::new(format!("+  {}", tr(lang, Key::DbNewRecord))).color(color::TEXT_MUTED),
        )
        .frame(false)
        .min_size(vec2(TITLE_WIDTH, ROW)),
    );
    if add.clicked() && db.records.len() < db::MAX_RECORDS {
        acts.push(Act::AddRecord);
    }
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

fn line(ui: &mut Ui, width: f32) {
    let y = ui.cursor().top();
    let x = ui.cursor().left();
    ui.painter()
        .hline(x..=x + width, y, Stroke::new(1.0, color::BORDER));
}

#[allow(clippy::too_many_arguments)]
fn header(
    ui: &mut Ui,
    lang: Lang,
    db: &Database,
    view: &View,
    cfg: &ViewConfig,
    columns: &[&Property],
    widths: &[f32],
    around: &Around,
    acts: &mut Vec<Act>,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        cells(ui, widths, |ui, i| match i {
            0 => muted(ui, tr(lang, Key::DbTitle)),
            _ => column_header(ui, lang, db, view, cfg, columns, i - 1, around, acts),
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
                .show(|ui| new_property_menu(ui, lang, around, acts));
        }
    });
}

/// The kinds of a new property; a relation picks its database.
fn new_property_menu(ui: &mut Ui, lang: Lang, around: &Around, acts: &mut Vec<Act>) {
    ui.set_min_width(200.0);
    for kind in db::KINDS {
        let label = format!("{}   {}", kind_icon(kind), kind_name(lang, kind));
        if ui.button(label).clicked() {
            acts.push(Act::AddProperty {
                kind: kind.to_owned(),
                options: None,
                name: None,
            });
        }
    }
    ui.separator();
    ui.menu_button(
        format!(
            "{}   {}",
            kind_icon("relation"),
            kind_name(lang, "relation")
        ),
        |ui| {
            let targets: Vec<&TreeNode> = around
                .tree
                .iter()
                .filter(|n| n.kind == "database")
                .collect();
            for n in targets {
                let title = if n.title.trim().is_empty() {
                    tr(lang, Key::WikiUntitled)
                } else {
                    &n.title
                };
                if ui.button(format!("🗃  {title}")).clicked() {
                    acts.push(Act::AddProperty {
                        kind: "relation".into(),
                        options: Some(json!({ "targetDatabaseId": n.id })),
                        name: Some(title.to_owned()),
                    });
                    ui.close();
                }
            }
        },
    );
    let label = format!(
        "{}   {}",
        kind_icon("game_link"),
        kind_name(lang, "game_link")
    );
    if ui.button(label).clicked() {
        acts.push(Act::AddProperty {
            kind: "game_link".into(),
            options: None,
            name: None,
        });
    }
}

/// A column's name; its menu renames, sets variants, moves, hides and
/// deletes it.
#[allow(clippy::too_many_arguments)]
fn column_header(
    ui: &mut Ui,
    lang: Lang,
    db: &Database,
    view: &View,
    cfg: &ViewConfig,
    columns: &[&Property],
    j: usize,
    around: &Around,
    acts: &mut Vec<Act>,
) {
    let p = columns[j];
    let button = ui.add(
        egui::Button::new(
            RichText::new(format!("{}  {}", kind_icon(&p.kind), p.name)).color(color::TEXT_MUTED),
        )
        .frame(false)
        .truncate(),
    );
    // Moves go past the neighbouring shown column.
    let at = |q: &Property| db.properties.iter().position(|x| x.id == q.id);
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
            let what = match p.target().and_then(|t| title_of(lang, around.tree, t)) {
                Some(t) => format!("{} → {t}", kind_name(lang, &p.kind)),
                None => kind_name(lang, &p.kind).to_owned(),
            };
            ui.label(RichText::new(what).size(12.0).color(color::TEXT_MUTED));
            if matches!(p.kind.as_str(), "select" | "multi_select") {
                ui.separator();
                variants_editor(ui, lang, p, acts);
            }
            ui.separator();
            if j > 0
                && let Some(to) = at(columns[j - 1])
                && ui.button(tr(lang, Key::DbMoveLeft)).clicked()
            {
                acts.push(Act::Move(p.id.clone(), to));
                ui.close();
            }
            if j + 1 < columns.len()
                && let Some(to) = at(columns[j + 1])
                && ui.button(tr(lang, Key::DbMoveRight)).clicked()
            {
                acts.push(Act::Move(p.id.clone(), to));
                ui.close();
            }
            if ui.button(tr(lang, Key::DbHideProperty)).clicked() {
                let mut next = cfg.clone();
                set_shown(db, &mut next, &p.id, false);
                acts.push(Act::Config(view.id.clone(), next));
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

fn title_of(lang: Lang, tree: &[TreeNode], id: &str) -> Option<String> {
    tree.iter().find(|n| n.id == id).map(|n| {
        if n.title.trim().is_empty() {
            tr(lang, Key::WikiUntitled).to_owned()
        } else {
            n.title.clone()
        }
    })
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

/// A record's icon and title: a click opens it, the menu deletes it.
fn title_cell(ui: &mut Ui, lang: Lang, r: &Record, acts: &mut Vec<Act>) {
    let title = if r.title.trim().is_empty() {
        RichText::new(tr(lang, Key::WikiUntitled)).color(color::TEXT_MUTED)
    } else {
        RichText::new(&r.title).color(color::TEXT)
    };
    let icon = if r.icon.is_empty() { "📄" } else { &r.icon };
    let link = ui
        .add(egui::Label::new(RichText::new(format!("{icon} ")).size(13.0)).selectable(false))
        .union(ui.add(egui::Label::new(title).truncate().sense(Sense::click())))
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if link.clicked() {
        acts.push(Act::Open(r.id.clone()));
    }
    record_menu(&link, lang, r, acts);
}

fn record_menu(resp: &egui::Response, lang: Lang, r: &Record, acts: &mut Vec<Act>) {
    resp.context_menu(|ui| {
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

/// The records as cards with their shown values.
fn cards(
    ui: &mut Ui,
    lang: Lang,
    db: &Database,
    shown: &[usize],
    columns: &[&Property],
    around: &Around,
    acts: &mut Vec<Act>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
        for &i in shown {
            card(ui, lang, db, &db.records[i], columns, around, acts);
        }
        if db.records.len() < db::MAX_RECORDS {
            let add = ui.add(
                egui::Button::new(
                    RichText::new(format!("+  {}", tr(lang, Key::DbNewRecord)))
                        .color(color::TEXT_MUTED),
                )
                .corner_radius(8)
                .min_size(vec2(CARD_WIDTH, 64.0)),
            );
            if add.clicked() {
                acts.push(Act::AddRecord);
            }
        }
    });
}

fn card(
    ui: &mut Ui,
    lang: Lang,
    db: &Database,
    r: &Record,
    columns: &[&Property],
    around: &Around,
    acts: &mut Vec<Act>,
) {
    let resp = egui::Frame::NONE
        .fill(color::CARD)
        .stroke(Stroke::new(1.0, color::BORDER))
        .corner_radius(8)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(CARD_WIDTH - 24.0);
            ui.vertical(|ui| {
                let icon = if r.icon.is_empty() { "📄" } else { &r.icon };
                let title = if r.title.trim().is_empty() {
                    tr(lang, Key::WikiUntitled)
                } else {
                    &r.title
                };
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("{icon}  {title}"))
                            .size(15.0)
                            .color(color::TEXT),
                    )
                    .selectable(false)
                    .truncate(),
                );
                for p in columns {
                    let Some(v) = r.props.get(&p.id) else {
                        continue;
                    };
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(&p.name).size(11.0).color(color::TEXT_MUTED),
                        )
                        .selectable(false)
                        .truncate(),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                        value_view(ui, db, p, v, around);
                    });
                }
            });
        })
        .response
        .interact(Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        acts.push(Act::Open(r.id.clone()));
    }
    record_menu(&resp, lang, r, acts);
}

/// A value to read, by its kind.
fn value_view(ui: &mut Ui, db: &Database, p: &Property, v: &Value, around: &Around) {
    match p.kind.as_str() {
        "checkbox" => {
            let on = v.as_bool().unwrap_or(false);
            muted(ui, if on { "☑" } else { "☐" });
        }
        "select" | "multi_select" => {
            let chosen = if p.kind == "select" {
                v.as_str().map(|s| vec![s.to_owned()]).unwrap_or_default()
            } else {
                db::ids(v)
            };
            for o in p.variants().iter().filter(|o| chosen.contains(&o.id)) {
                chip(ui, o);
            }
        }
        "relation" | "game_link" => {
            for l in links(db, p, Some(v), around) {
                chip_of(ui, &l.label, color::HOVER);
            }
        }
        _ => {
            ui.add(
                egui::Label::new(RichText::new(db::text(p, Some(v))).color(color::TEXT))
                    .selectable(false)
                    .truncate(),
            );
        }
    }
}

/// A record's values, one per line: shown above a record's text.
pub fn record(
    ui: &mut Ui,
    lang: Lang,
    record_id: &str,
    db: Option<&Database>,
    props: &Map<String, Value>,
    around: &Around,
    acts: &mut Vec<Act>,
) {
    let Some(db) = db else {
        return;
    };
    let value = ui.available_width().clamp(120.0, 420.0);
    for p in &db.properties {
        cells(ui, &[170.0, value], |ui, i| {
            if i == 0 {
                muted(ui, &format!("{}  {}", kind_icon(&p.kind), p.name));
            } else {
                cell(ui, lang, db, p, record_id, props, around, acts);
            }
        });
    }
}

/// A link a relation or a game link holds.
#[derive(Debug, Clone, PartialEq)]
struct Link {
    kind: String,
    id: String,
    label: String,
}

impl Link {
    fn key(&self) -> String {
        format!("{}:{}", self.kind, self.id)
    }

    fn json(&self, relation: bool) -> Value {
        if relation {
            json!(self.id)
        } else {
            json!({ "kind": self.kind, "id": self.id })
        }
    }
}

/// The links of a value with their names: a related record as its database
/// has it now, else as the server named it.
fn links(db: &Database, p: &Property, v: Option<&Value>, around: &Around) -> Vec<Link> {
    let Some(list) = v.and_then(Value::as_array) else {
        return Vec::new();
    };
    let target = p
        .target()
        .and_then(|t| around.databases.get(t))
        .and_then(Option::as_ref);
    list.iter()
        .filter_map(|x| {
            let (kind, id) = if p.kind == "relation" {
                ("page".to_owned(), x.as_str()?.to_owned())
            } else {
                (x["kind"].as_str()?.to_owned(), x["id"].as_str()?.to_owned())
            };
            let fresh = target
                .filter(|_| kind == "page")
                .and_then(|t| t.records.iter().find(|r| r.id == id))
                .map(|r| r.title.clone());
            let named = db.refs.get(&format!("{kind}:{id}"));
            let label = match (fresh, named) {
                (Some(t), _) if !t.trim().is_empty() => t,
                (Some(_), _) => "…".to_owned(),
                (None, Some(r)) if r.exists => r.label.clone(),
                (None, Some(_)) => "✕".to_owned(),
                (None, None) => "…".to_owned(),
            };
            Some(Link { kind, id, label })
        })
        .collect()
}

/// One value: edited in place by its kind.
#[allow(clippy::too_many_arguments)]
fn cell(
    ui: &mut Ui,
    lang: Lang,
    db: &Database,
    p: &Property,
    record: &str,
    props: &Map<String, Value>,
    around: &Around,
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
            let resp = picker_face(ui, |ui| {
                for v in all.iter().filter(|v| chosen.contains(&v.id)) {
                    chip(ui, v);
                }
            });
            egui::Popup::menu(&resp)
                .close_behavior(if multi {
                    PopupCloseBehavior::CloseOnClickOutside
                } else {
                    PopupCloseBehavior::CloseOnClick
                })
                .show(|ui| {
                    ui.set_min_width(180.0);
                    if all.is_empty() {
                        muted(ui, tr(lang, Key::DbNoVariants));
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
            let now = links(db, p, value, around);
            let resp = picker_face(ui, |ui| {
                for l in &now {
                    chip_of(ui, &l.label, color::HOVER);
                }
            });
            egui::Popup::menu(&resp)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_min_width(280.0);
                    let next = if p.kind == "relation" {
                        relation_picker(ui, lang, p, &now, around, acts)
                    } else {
                        game_picker(ui, lang, (record, &p.id), &now, around, acts)
                    };
                    if let Some(next) = next {
                        let relation = p.kind == "relation";
                        let list: Vec<Value> = next.iter().map(|l| l.json(relation)).collect();
                        for l in next.iter().filter(|l| !now.contains(l)) {
                            acts.push(Act::Name(l.key(), l.label.clone()));
                        }
                        set(acts, (!list.is_empty()).then(|| json!(list)));
                    }
                });
        }
        _ => text_cell(ui, p, record, value, acts),
    }
}

/// A cell that opens a picker: its chips over the whole cell.
fn picker_face(ui: &mut Ui, chips: impl FnOnce(&mut Ui)) -> egui::Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        chips(ui);
        let rest = ui.available_size_before_wrap();
        ui.allocate_exact_size(vec2(rest.x.max(8.0), ROW - 6.0), Sense::hover());
    })
    .response
    .interact(Sense::click())
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A search field kept between frames under `id`.
fn search_field(ui: &mut Ui, lang: Lang, id: Id) -> String {
    let mut q: String = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    ui.add(
        egui::TextEdit::singleline(&mut q)
            .hint_text(tr(lang, Key::DbSearch))
            .desired_width(f32::INFINITY),
    );
    ui.data_mut(|d| d.insert_temp(id, q.clone()));
    q
}

/// Records of the target database to link or unlink; the new list if
/// changed.
fn relation_picker(
    ui: &mut Ui,
    lang: Lang,
    p: &Property,
    now: &[Link],
    around: &Around,
    acts: &mut Vec<Act>,
) -> Option<Vec<Link>> {
    let target = p.target()?;
    acts.push(Act::Need(target.to_owned()));
    let Some(Some(tdb)) = around.databases.get(target) else {
        ui.spinner();
        return None;
    };
    let q = search_field(ui, lang, Id::unique(("db-rel-search", &p.id))).to_lowercase();
    let mut next = None;
    ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
        let mut found = 0;
        for r in tdb
            .records
            .iter()
            .filter(|r| r.title.to_lowercase().contains(q.trim()))
            .take(50)
        {
            found += 1;
            let on = now.iter().any(|l| l.id == r.id);
            ui.horizontal(|ui| {
                let title = if r.title.trim().is_empty() {
                    tr(lang, Key::WikiUntitled)
                } else {
                    &r.title
                };
                let b = ui.add(egui::Button::selectable(
                    on,
                    format!("{on_mark}  {title}", on_mark = if on { "☑" } else { "☐" }),
                ));
                if b.clicked() {
                    let mut list = now.to_vec();
                    if on {
                        list.retain(|l| l.id != r.id);
                    } else if list.len() < 50 {
                        list.push(Link {
                            kind: "page".into(),
                            id: r.id.clone(),
                            label: r.title.clone(),
                        });
                    }
                    next = Some(list);
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("↗").color(color::TEXT_MUTED)).frame(false),
                    )
                    .on_hover_text(tr(lang, Key::DbOpenRecord))
                    .clicked()
                {
                    acts.push(Act::Open(r.id.clone()));
                }
            });
        }
        if found == 0 {
            muted(ui, tr(lang, Key::DbNothingFound));
        }
    });
    next
}

/// Linked scenes and tokens, and a search for more; the new list if
/// changed.
fn game_picker(
    ui: &mut Ui,
    lang: Lang,
    at: (&str, &str),
    now: &[Link],
    around: &Around,
    acts: &mut Vec<Act>,
) -> Option<Vec<Link>> {
    let mut next = None;
    for l in now {
        ui.horizontal(|ui| {
            let icon = if l.kind == "scene" { "🗺" } else { "♟" };
            ui.add(
                egui::Label::new(RichText::new(format!("{icon}  {}", l.label)).color(color::TEXT))
                    .truncate(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("✕").color(color::TEXT_MUTED)).frame(false),
                    )
                    .clicked()
                {
                    next = Some(now.iter().filter(|x| *x != l).cloned().collect());
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("📍").color(color::TEXT_MUTED))
                            .frame(false),
                    )
                    .on_hover_text(tr(lang, Key::DbGo))
                    .clicked()
                {
                    acts.push(Act::Follow(l.kind.clone(), l.id.clone()));
                }
            });
        });
    }
    if !now.is_empty() {
        ui.separator();
    }
    let key = format!("cell:{}:{}", at.0, at.1);
    let q = search_field(ui, lang, Id::unique(("db-game-search", at.0, at.1)));
    acts.push(Act::Search(key.clone(), q.trim().to_owned()));
    let hits: Vec<&MentionHit> = match around.search {
        Some((k, hits)) if k == key => hits
            .iter()
            .filter(|h| matches!(h.kind.as_str(), "scene" | "token"))
            .filter(|h| !now.iter().any(|l| l.kind == h.kind && l.id == h.id))
            .collect(),
        _ => Vec::new(),
    };
    if hits.is_empty() {
        muted(ui, tr(lang, Key::DbNothingFound));
    }
    for h in hits {
        let icon = if h.kind == "scene" { "🗺" } else { "♟" };
        let b = ui.add(egui::Button::new(format!("{icon}  {}", h.label)).frame(false));
        let b = if h.detail.is_empty() {
            b
        } else {
            b.on_hover_text(&h.detail)
        };
        if b.clicked() && now.len() < db::MAX_LINKS {
            let mut list = now.to_vec();
            list.push(Link {
                kind: h.kind.clone(),
                id: h.id.clone(),
                label: h.label.clone(),
            });
            next = Some(list);
        }
    }
    next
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
