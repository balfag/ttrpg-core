//! The GM's wiki in workspace panels: the page tree with search and the
//! trash, and a page with its editor.

pub mod database;
pub mod editor;
pub mod view;

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontFamily, FontId, Frame, Layout, Margin, Rect, RichText,
    Sense, Stroke, TextEdit, Ui, pos2, vec2,
};

use crate::i18n::{Key, Lang, tr};
use crate::theme::{color, family};
use crate::ui::workspace::hint;
use crate::wiki::doc;
use crate::wiki::net::{Start, Template, TreeNode};
use crate::wiki::state::{
    Loading, MAX_TAG, MAX_TAGS, MAX_TEMPLATE, MAX_TITLE, SaveState, Wiki, parse_query,
};
use crate::wiki::templates::Builtin;

const ROW: f32 = 26.0;
const INDENT: f32 = 14.0;
/// The page column: wide enough to read, narrow enough to follow.
const COLUMN: f32 = 760.0;

/// A tab's title for a page: its icon and title.
pub fn tab_title(lang: Lang, wiki: Option<&Wiki>, id: &str) -> String {
    let (title, icon) = wiki.map(|w| w.title(id)).unwrap_or_default();
    let title = if title.trim().is_empty() {
        tr(lang, Key::WikiUntitled).to_owned()
    } else {
        title
    };
    if icon.is_empty() {
        title
    } else {
        format!("{icon} {title}")
    }
}

/// What a tree row asked for.
enum TreeAct {
    Open(String),
    Toggle(String),
    Create(Option<String>, Start),
    Delete(String),
    SaveTemplate(String),
    Move {
        id: String,
        parent: Option<String>,
        index: usize,
    },
}

/// The page tree, search and the trash. `shown` are the pages open in tabs.
pub fn tree(ui: &mut Ui, lang: Lang, wiki: &mut Wiki, shown: &[String]) {
    wiki.ensure_loaded();
    let mut acts = Vec::new();
    ui.horizontal(|ui| {
        let width = ui.available_width() - 34.0;
        let search = ui.add(
            TextEdit::singleline(&mut wiki.search.query)
                .hint_text(tr(lang, Key::WikiSearch))
                .desired_width(width.max(60.0)),
        );
        if search.changed() {
            wiki.typed();
        }
        let add = ui
            .add(egui::Button::new(RichText::new("+").size(16.0)).min_size(vec2(26.0, 24.0)))
            .on_hover_text(tr(lang, Key::WikiNewPage));
        new_page_popup(lang, &wiki.templates, &add, None, &mut acts);
    });
    ui.add_space(6.0);
    if let Some(code) = &wiki.error {
        let key = if code == "network" {
            Key::WikiFailed
        } else {
            Key::ErrorRejected
        };
        ui.label(RichText::new(tr(lang, key)).color(color::DANGER));
        if ui.button(tr(lang, Key::WikiRetry)).clicked() {
            wiki.error = None;
            wiki.ensure_loaded();
        }
        ui.add_space(4.0);
    }

    if !wiki.search.query.trim().is_empty() {
        hits(ui, lang, wiki, &mut acts);
    } else if !wiki.loaded {
        hint(ui, tr(lang, Key::WikiLoading));
    } else if wiki.tree.is_empty() {
        hint(ui, tr(lang, Key::WikiEmpty));
        ui.add_space(8.0);
        if ui.button(tr(lang, Key::WikiCreateFirst)).clicked() {
            acts.push(TreeAct::Create(None, Start::Blank));
        }
    } else {
        rows(ui, lang, wiki, None, 0, shown, &mut acts);
    }

    ui.add_space(16.0);
    tags(ui, lang, wiki);
    templates(ui, lang, wiki);
    trash(ui, lang, wiki);

    for act in acts {
        match act {
            TreeAct::Open(id) => wiki.open(&id),
            TreeAct::Toggle(id) => {
                if !wiki.expanded.remove(&id) {
                    wiki.expanded.insert(id);
                }
            }
            TreeAct::Create(parent, start) => wiki.create(parent.as_deref(), start),
            TreeAct::Delete(id) => wiki.delete(&id),
            TreeAct::SaveTemplate(id) => wiki.save_template(&id, tr(lang, Key::WikiUntitled)),
            TreeAct::Move { id, parent, index } => wiki.move_page(&id, parent.as_deref(), index),
        }
    }
}

fn rows(
    ui: &mut Ui,
    lang: Lang,
    wiki: &Wiki,
    parent: Option<&str>,
    depth: usize,
    shown: &[String],
    acts: &mut Vec<TreeAct>,
) {
    let children: Vec<TreeNode> = wiki.children(parent).into_iter().cloned().collect();
    for (i, node) in children.iter().enumerate() {
        let has_children = !wiki.children(Some(&node.id)).is_empty();
        let open = wiki.expanded.contains(&node.id);
        let (button, row_resp) = row(
            ui,
            lang,
            &wiki.templates,
            node,
            depth,
            has_children,
            open,
            shown,
            acts,
        );
        // The row's menu moves it among its siblings and levels.
        menu_acts(lang, wiki, node, &children, i, (&button, &row_resp), acts);
        if has_children && open {
            rows(ui, lang, wiki, Some(&node.id), depth + 1, shown, acts);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut Ui,
    lang: Lang,
    templates: &[Template],
    node: &TreeNode,
    depth: usize,
    has_children: bool,
    open: bool,
    shown: &[String],
    acts: &mut Vec<TreeAct>,
) -> (egui::Response, egui::Response) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    let hovered = ui.rect_contains_pointer(rect);
    let painter = ui.painter();
    let fill = if shown.contains(&node.id) {
        color::HOVER
    } else if hovered {
        color::CARD
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect, CornerRadius::same(4), fill);
    let x = rect.left() + 4.0 + depth as f32 * INDENT;
    let arrow = Rect::from_min_size(pos2(x, rect.top()), vec2(16.0, ROW));
    if has_children {
        let a = ui.put(
            arrow,
            egui::Button::new(RichText::new(if open { "▾" } else { "▸" }).color(color::TEXT_MUTED))
                .frame(false),
        );
        if a.clicked() {
            acts.push(TreeAct::Toggle(node.id.clone()));
        }
    }
    let icon = if node.icon.is_empty() {
        "📄"
    } else {
        &node.icon
    };
    let title_empty = node.title.trim().is_empty();
    let title = if title_empty {
        tr(lang, Key::WikiUntitled)
    } else {
        &node.title
    };
    let text_left = x + 18.0;
    let buttons = if hovered { 48.0 } else { 0.0 };
    let painter = ui.painter_at(Rect::from_min_max(
        pos2(text_left, rect.top()),
        pos2(rect.right() - buttons, rect.bottom()),
    ));
    let font = FontId::new(14.0, FontFamily::Proportional);
    painter.text(
        pos2(text_left, rect.center().y),
        egui::Align2::LEFT_CENTER,
        format!("{icon}  {title}"),
        font,
        if title_empty {
            color::TEXT_MUTED
        } else {
            color::TEXT
        },
    );
    if resp.clicked() {
        acts.push(TreeAct::Open(node.id.clone()));
    }
    // The buttons stay (unseen) off hover so their menus stay open.
    let tint = if hovered {
        color::TEXT_MUTED
    } else {
        Color32::TRANSPARENT
    };
    let add = Rect::from_min_size(pos2(rect.right() - 24.0, rect.top()), vec2(22.0, ROW));
    let b = ui
        .put(
            add,
            egui::Button::new(RichText::new("+").color(tint)).frame(false),
        )
        .on_hover_text(tr(lang, Key::WikiSubpage));
    new_page_popup(lang, templates, &b, Some(&node.id), acts);
    // The row's menu: on its "⋯" button or a right click.
    let dots = Rect::from_min_size(pos2(rect.right() - 48.0, rect.top()), vec2(22.0, ROW));
    let m = ui
        .put(
            dots,
            egui::Button::new(RichText::new("⋯").color(tint)).frame(false),
        )
        .on_hover_text(tr(lang, Key::WikiPageMenu));
    (m, resp)
}

#[allow(clippy::too_many_arguments)]
fn menu_acts(
    lang: Lang,
    wiki: &Wiki,
    node: &TreeNode,
    siblings: &[TreeNode],
    i: usize,
    (button, row): (&egui::Response, &egui::Response),
    acts: &mut Vec<TreeAct>,
) {
    let items = |ui: &mut Ui, acts: &mut Vec<TreeAct>| {
        let parent = node.parent_id.clone();
        // A database holds records, made in its table.
        if node.kind == "page" {
            ui.menu_button(tr(lang, Key::WikiSubpage), |ui| {
                new_page_items(ui, lang, &wiki.templates, Some(&node.id), acts);
            });
        }
        if node.kind == "page" && ui.button(tr(lang, Key::WikiSaveAsTemplate)).clicked() {
            acts.push(TreeAct::SaveTemplate(node.id.clone()));
        }
        ui.separator();
        if i > 0 && ui.button(tr(lang, Key::WikiMoveUp)).clicked() {
            acts.push(TreeAct::Move {
                id: node.id.clone(),
                parent: parent.clone(),
                index: i - 1,
            });
        }
        if i + 1 < siblings.len() && ui.button(tr(lang, Key::WikiMoveDown)).clicked() {
            acts.push(TreeAct::Move {
                id: node.id.clone(),
                parent: parent.clone(),
                index: i + 1,
            });
        }
        if i > 0 && ui.button(tr(lang, Key::WikiIndent)).clicked() {
            let above = &siblings[i - 1];
            acts.push(TreeAct::Move {
                id: node.id.clone(),
                parent: Some(above.id.clone()),
                index: wiki.children(Some(&above.id)).len(),
            });
        }
        if let Some(p) = &parent
            && ui.button(tr(lang, Key::WikiOutdent)).clicked()
        {
            let grand = wiki
                .tree
                .iter()
                .find(|n| n.id == *p)
                .and_then(|n| n.parent_id.clone());
            let index = wiki
                .children(grand.as_deref())
                .iter()
                .position(|n| n.id == *p)
                .map_or(0, |at| at + 1);
            acts.push(TreeAct::Move {
                id: node.id.clone(),
                parent: grand,
                index,
            });
        }
        ui.separator();
        if ui
            .button(RichText::new(tr(lang, Key::WikiDelete)).color(color::DANGER))
            .clicked()
        {
            acts.push(TreeAct::Delete(node.id.clone()));
        }
    };
    let before = acts.len();
    egui::Popup::menu(button).show(|ui| {
        ui.set_min_width(220.0);
        items(ui, acts);
        if acts.len() > before {
            ui.close();
        }
    });
    row.context_menu(|ui| {
        ui.set_min_width(220.0);
        let before = acts.len();
        items(ui, acts);
        if acts.len() > before {
            ui.close();
        }
    });
}

/// The menu of a "+" button: a blank page or one from a template.
fn new_page_popup(
    lang: Lang,
    templates: &[Template],
    button: &egui::Response,
    parent: Option<&str>,
    acts: &mut Vec<TreeAct>,
) {
    egui::Popup::menu(button).show(|ui| {
        let before = acts.len();
        new_page_items(ui, lang, templates, parent, acts);
        if acts.len() > before {
            ui.close();
        }
    });
}

/// Applies what the GM did in a table or a record's values.
fn database_act(
    wiki: &mut Wiki,
    lang: Lang,
    db_id: &str,
    act: database::Act,
    open: &mut Option<String>,
) {
    use database::Act;
    match act {
        Act::AddProperty {
            kind,
            options,
            name,
        } => {
            let base = name.unwrap_or_else(|| database::kind_name(lang, &kind).to_owned());
            let name = match wiki.databases.get(db_id) {
                Some(Some(db)) => db.fresh_name(&base),
                _ => base,
            };
            wiki.add_property(db_id, &name, &kind, options);
        }
        Act::Rename(p, name) => wiki.patch_property(db_id, &p, Some(name), None, None),
        Act::Variants(p, list) => wiki.patch_property(
            db_id,
            &p,
            None,
            Some(crate::wiki::db::variants_json(&list)),
            None,
        ),
        Act::Move(p, to) => wiki.patch_property(db_id, &p, None, None, Some(to)),
        Act::DeleteProperty(p) => wiki.delete_property(db_id, &p),
        Act::Set {
            record,
            property,
            value,
        } => wiki.set_value(db_id, &record, &property, value),
        Act::AddRecord => wiki.add_record(db_id),
        Act::Open(r) => *open = Some(r),
        Act::DeleteRecord(r) => wiki.delete(&r),
        Act::Invalid => wiki.note(Key::DbInvalid),
        Act::AddView(kind) => wiki.add_view(db_id, database::view_name(lang, &kind), &kind),
        Act::RenameView(v, name) => wiki.patch_view(db_id, &v, Some(name), None),
        Act::DeleteView(v) => wiki.delete_view(db_id, &v),
        Act::Config(v, cfg) => wiki.patch_view(db_id, &v, None, Some(cfg)),
        Act::Need(other) => wiki.open_database(&other),
        Act::Search(key, q) => wiki.ask_mentions(&key, &q),
        Act::Name(key, label) => wiki.name_ref(db_id, &key, &label),
        Act::Follow(kind, target) => wiki.follow(&kind, &target),
    }
}

fn new_page_items(
    ui: &mut Ui,
    lang: Lang,
    templates: &[Template],
    parent: Option<&str>,
    acts: &mut Vec<TreeAct>,
) {
    ui.set_min_width(220.0);
    let parent = parent.map(str::to_owned);
    if ui
        .button(format!("📄  {}", tr(lang, Key::WikiBlankPage)))
        .clicked()
    {
        acts.push(TreeAct::Create(parent.clone(), Start::Blank));
    }
    if ui
        .button(format!("🗃  {}", tr(lang, Key::WikiNewDatabase)))
        .clicked()
    {
        acts.push(TreeAct::Create(parent.clone(), Start::Database));
    }
    ui.separator();
    for t in Builtin::ALL {
        if ui
            .button(format!("{}  {}", t.icon(), tr(lang, t.name())))
            .clicked()
        {
            acts.push(TreeAct::Create(
                parent.clone(),
                Start::Content {
                    icon: t.icon().to_owned(),
                    content: doc::to_json(&t.blocks(lang)),
                },
            ));
        }
    }
    if !templates.is_empty() {
        ui.separator();
        ui.label(
            RichText::new(tr(lang, Key::WikiOwnTemplates))
                .size(12.0)
                .color(color::TEXT_MUTED),
        );
        for t in templates {
            let icon = if t.icon.is_empty() { "📄" } else { &t.icon };
            if ui.button(format!("{icon}  {}", t.name)).clicked() {
                acts.push(TreeAct::Create(
                    parent.clone(),
                    Start::Template(t.id.clone()),
                ));
            }
        }
    }
}

/// Search results with their snippets.
fn hits(ui: &mut Ui, lang: Lang, wiki: &Wiki, acts: &mut Vec<TreeAct>) {
    let s = &wiki.search;
    if s.hits.is_empty() {
        if s.shown == s.query.trim() {
            let unknown = matches!(parse_query(&s.shown, &wiki.tags).0, Some(None));
            let key = if unknown {
                Key::WikiUnknownTag
            } else {
                Key::WikiNoResults
            };
            hint(ui, tr(lang, key));
        } else {
            hint(ui, tr(lang, Key::WikiLoading));
        }
        return;
    }
    for hit in &s.hits {
        let r = Frame::NONE
            .inner_margin(Margin::symmetric(6, 6))
            .corner_radius(CornerRadius::same(4))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let icon = if hit.icon.is_empty() {
                    "📄"
                } else {
                    &hit.icon
                };
                let title = if hit.title.trim().is_empty() {
                    tr(lang, Key::WikiUntitled)
                } else {
                    &hit.title
                };
                ui.label(RichText::new(format!("{icon}  {title}")).color(color::TEXT));
                if !hit.path.is_empty() {
                    ui.label(
                        RichText::new(hit.path.join(" / "))
                            .size(12.0)
                            .color(color::TEXT_MUTED),
                    );
                }
                if !hit.snippet.is_empty() {
                    let mut job = egui::text::LayoutJob::default();
                    for seg in &hit.snippet {
                        let format = egui::TextFormat {
                            font_id: FontId::new(12.0, FontFamily::Proportional),
                            color: if seg.matched {
                                color::TEXT
                            } else {
                                color::TEXT_MUTED
                            },
                            background: if seg.matched {
                                color::HOVER
                            } else {
                                Color32::TRANSPARENT
                            },
                            ..Default::default()
                        };
                        job.append(&seg.text, 0.0, format);
                    }
                    ui.add(egui::Label::new(job).wrap());
                }
            });
        let resp = ui.interact(
            r.response.rect,
            egui::Id::unique(("wiki-hit", &hit.id)),
            Sense::click(),
        );
        if resp.hovered() {
            ui.painter().rect_stroke(
                r.response.rect,
                CornerRadius::same(4),
                Stroke::new(1.0, color::BORDER),
                egui::StrokeKind::Inside,
            );
        }
        if resp.clicked() {
            acts.push(TreeAct::Open(hit.id.clone()));
        }
    }
}

/// A name being changed in a tree section: whose, and the text so far.
type Renaming = Option<(String, String)>;

/// The campaign's tags: a click shows their pages; rename, merge, delete.
fn tags(ui: &mut Ui, lang: Lang, wiki: &mut Wiki) {
    let rename_id = egui::Id::unique(("wiki-tag-rename", &wiki.campaign_id));
    let confirm_id = egui::Id::unique(("wiki-tag-delete", &wiki.campaign_id));
    let mut renaming: Renaming = ui.data(|d| d.get_temp(rename_id)).flatten();
    let mut confirm: Option<String> = ui.data(|d| d.get_temp(confirm_id)).flatten();
    let mut filter = None;
    let mut rename = None;
    let mut delete = None;
    let mut merge = None;
    let title = if wiki.tags.is_empty() {
        tr(lang, Key::WikiTags).to_owned()
    } else {
        format!("{} · {}", tr(lang, Key::WikiTags), wiki.tags.len())
    };
    egui::CollapsingHeader::new(RichText::new(title).color(color::TEXT_MUTED))
        .id_salt(("wiki-tags", &wiki.campaign_id))
        .default_open(false)
        .show(ui, |ui| {
            if wiki.tags.is_empty() {
                hint(ui, tr(lang, Key::WikiTagsEmpty));
                return;
            }
            for tag in &wiki.tags {
                if let Some((id, text)) = &mut renaming
                    && *id == tag.id
                {
                    if let Some(done) = name_field(ui, text, MAX_TAG) {
                        if done {
                            rename = Some((tag.id.clone(), text.clone()));
                        }
                        renaming = None;
                    }
                } else {
                    ui.horizontal(|ui| {
                        let name = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(format!("# {}", tag.name)).color(color::TEXT),
                                )
                                .truncate()
                                .sense(Sense::click()),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(tr(lang, Key::WikiShowTagged));
                        if name.clicked() {
                            filter = Some(tag.name.clone());
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let m = ui.small_button("⋯");
                            egui::Popup::menu(&m).show(|ui| {
                                ui.set_min_width(180.0);
                                if ui.button(tr(lang, Key::WikiShowTagged)).clicked() {
                                    filter = Some(tag.name.clone());
                                }
                                if ui.button(tr(lang, Key::WikiRename)).clicked() {
                                    renaming = Some((tag.id.clone(), tag.name.clone()));
                                }
                                if ui
                                    .button(
                                        RichText::new(tr(lang, Key::WikiDelete))
                                            .color(color::DANGER),
                                    )
                                    .clicked()
                                {
                                    confirm = Some(tag.id.clone());
                                }
                            });
                            ui.label(
                                RichText::new(tag.page_count.to_string())
                                    .size(12.0)
                                    .color(color::TEXT_MUTED),
                            );
                        });
                    });
                }
                if wiki.tag_taken.as_ref().is_some_and(|(id, _)| *id == tag.id) {
                    ui.label(RichText::new(tr(lang, Key::WikiTagMergeConfirm)).color(color::TEXT));
                    ui.horizontal(|ui| {
                        if ui.button(tr(lang, Key::WikiMerge)).clicked() {
                            merge = Some(true);
                        }
                        if ui.button(tr(lang, Key::WikiNo)).clicked() {
                            merge = Some(false);
                        }
                    });
                }
                if confirm.as_deref() == Some(tag.id.as_str()) {
                    ui.label(
                        RichText::new(tr(lang, Key::WikiTagDeleteConfirm)).color(color::DANGER),
                    );
                    ui.horizontal(|ui| {
                        if ui
                            .button(RichText::new(tr(lang, Key::WikiYes)).color(color::DANGER))
                            .clicked()
                        {
                            delete = Some(tag.id.clone());
                        }
                        if ui.button(tr(lang, Key::WikiNo)).clicked() {
                            confirm = None;
                        }
                    });
                }
            }
        });
    if delete.is_some() {
        confirm = None;
    }
    ui.data_mut(|d| {
        d.insert_temp(rename_id, renaming);
        d.insert_temp(confirm_id, confirm);
    });
    if let Some(name) = filter {
        wiki.filter_tag(&name);
    }
    if let Some((id, name)) = rename {
        wiki.rename_tag(&id, &name, false);
    }
    match merge {
        Some(true) => {
            if let Some((id, name)) = wiki.tag_taken.clone() {
                wiki.rename_tag(&id, &name, true);
            }
        }
        Some(false) => wiki.tag_taken = None,
        None => {}
    }
    if let Some(id) = delete {
        wiki.delete_tag(&id);
    }
}

/// The GM's own templates: rename and delete.
fn templates(ui: &mut Ui, lang: Lang, wiki: &mut Wiki) {
    let rename_id = egui::Id::unique(("wiki-template-rename", &wiki.campaign_id));
    let confirm_id = egui::Id::unique(("wiki-template-delete", &wiki.campaign_id));
    let mut renaming: Renaming = ui.data(|d| d.get_temp(rename_id)).flatten();
    let mut confirm: Option<String> = ui.data(|d| d.get_temp(confirm_id)).flatten();
    let mut rename = None;
    let mut delete = None;
    let title = if wiki.templates.is_empty() {
        tr(lang, Key::WikiTemplates).to_owned()
    } else {
        format!(
            "{} · {}",
            tr(lang, Key::WikiTemplates),
            wiki.templates.len()
        )
    };
    egui::CollapsingHeader::new(RichText::new(title).color(color::TEXT_MUTED))
        .id_salt(("wiki-templates", &wiki.campaign_id))
        .default_open(false)
        .show(ui, |ui| {
            if wiki.templates.is_empty() {
                ui.label(
                    RichText::new(tr(lang, Key::WikiTemplatesEmpty))
                        .size(12.0)
                        .color(color::TEXT_MUTED),
                );
                return;
            }
            for t in &wiki.templates {
                if let Some((id, text)) = &mut renaming
                    && *id == t.id
                {
                    if let Some(done) = name_field(ui, text, MAX_TEMPLATE) {
                        if done {
                            rename = Some((t.id.clone(), text.clone()));
                        }
                        renaming = None;
                    }
                } else {
                    ui.horizontal(|ui| {
                        let icon = if t.icon.is_empty() { "📄" } else { &t.icon };
                        ui.add(
                            egui::Label::new(format!("{icon}  {}", t.name))
                                .truncate()
                                .selectable(false),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .small_button("✕")
                                .on_hover_text(tr(lang, Key::WikiDelete))
                                .clicked()
                            {
                                confirm = Some(t.id.clone());
                            }
                            if ui
                                .small_button("✎")
                                .on_hover_text(tr(lang, Key::WikiRename))
                                .clicked()
                            {
                                renaming = Some((t.id.clone(), t.name.clone()));
                            }
                        });
                    });
                }
                if confirm.as_deref() == Some(t.id.as_str()) {
                    ui.label(
                        RichText::new(tr(lang, Key::WikiTemplateDeleteConfirm))
                            .color(color::DANGER),
                    );
                    ui.horizontal(|ui| {
                        if ui
                            .button(RichText::new(tr(lang, Key::WikiYes)).color(color::DANGER))
                            .clicked()
                        {
                            delete = Some(t.id.clone());
                        }
                        if ui.button(tr(lang, Key::WikiNo)).clicked() {
                            confirm = None;
                        }
                    });
                }
            }
        });
    if delete.is_some() {
        confirm = None;
    }
    ui.data_mut(|d| {
        d.insert_temp(rename_id, renaming);
        d.insert_temp(confirm_id, confirm);
    });
    if let Some((id, name)) = rename {
        wiki.rename_template(&id, &name);
    }
    if let Some(id) = delete {
        wiki.delete_template(&id);
    }
}

/// A field for a new name, focused: `Some(true)` on Enter, `Some(false)` on
/// Escape or a click away, `None` while typing.
fn name_field(ui: &mut Ui, text: &mut String, max: usize) -> Option<bool> {
    let r = ui.add(
        TextEdit::singleline(text)
            .char_limit(max)
            .desired_width(f32::INFINITY),
    );
    if !r.has_focus() && !r.lost_focus() {
        r.request_focus();
        return None;
    }
    if r.lost_focus() {
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        return Some(enter && !text.trim().is_empty());
    }
    None
}

/// The trash: pages deleted in the last 30 days.
fn trash(ui: &mut Ui, lang: Lang, wiki: &mut Wiki) {
    let title = if wiki.trash.is_empty() {
        tr(lang, Key::WikiTrash).to_owned()
    } else {
        format!("{} · {}", tr(lang, Key::WikiTrash), wiki.trash.len())
    };
    let confirm_id = egui::Id::unique(("wiki-empty-trash", &wiki.campaign_id));
    let mut confirm = ui.data(|d| d.get_temp::<bool>(confirm_id)).unwrap_or(false);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let mut restore = None;
    let mut purge = None;
    let mut empty = false;
    egui::CollapsingHeader::new(RichText::new(title).color(color::TEXT_MUTED))
        .id_salt(("wiki-trash", &wiki.campaign_id))
        .default_open(false)
        .show(ui, |ui| {
            if wiki.trash.is_empty() {
                hint(ui, tr(lang, Key::WikiTrashEmpty));
                return;
            }
            ui.label(
                RichText::new(tr(lang, Key::WikiTrashNote))
                    .size(12.0)
                    .color(color::TEXT_MUTED),
            );
            ui.add_space(4.0);
            for item in &wiki.trash {
                ui.horizontal(|ui| {
                    let icon = if item.icon.is_empty() {
                        "📄"
                    } else {
                        &item.icon
                    };
                    let name = if item.title.trim().is_empty() {
                        tr(lang, Key::WikiUntitled)
                    } else {
                        &item.title
                    };
                    let days = ((item.purge_at - now) / 86_400_000).max(0);
                    ui.add(
                        egui::Label::new(format!("{icon} {name}"))
                            .truncate()
                            .selectable(false),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .small_button("✕")
                            .on_hover_text(tr(lang, Key::WikiPurge))
                            .clicked()
                        {
                            purge = Some(item.id.clone());
                        }
                        if ui
                            .small_button("↺")
                            .on_hover_text(tr(lang, Key::WikiRestore))
                            .clicked()
                        {
                            restore = Some(item.id.clone());
                        }
                        ui.label(
                            RichText::new(format!("{days} {}", tr(lang, Key::WikiDaysLeft)))
                                .size(12.0)
                                .color(color::TEXT_MUTED),
                        );
                    });
                });
            }
            ui.add_space(6.0);
            if confirm {
                ui.label(RichText::new(tr(lang, Key::WikiEmptyTrashConfirm)).color(color::DANGER));
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new(tr(lang, Key::WikiYes)).color(color::DANGER))
                        .clicked()
                    {
                        empty = true;
                        confirm = false;
                    }
                    if ui.button(tr(lang, Key::WikiNo)).clicked() {
                        confirm = false;
                    }
                });
            } else if ui.button(tr(lang, Key::WikiEmptyTrash)).clicked() {
                confirm = true;
            }
        });
    ui.data_mut(|d| d.insert_temp(confirm_id, confirm));
    if let Some(id) = restore {
        wiki.restore(&id);
    }
    if let Some(id) = purge {
        wiki.purge(&id);
    }
    if empty {
        wiki.empty_trash();
    }
}

/// A page: where it is, whether it is saved, its icon, title and blocks.
pub fn page(ui: &mut Ui, lang: Lang, wiki: &mut Wiki, id: &str) {
    let mut open = None;
    let mut fix = None;
    let mut changed = false;
    // Parents as the tree has them now.
    let path: Vec<(String, String)> = wiki
        .pages
        .get(id)
        .map(|p| {
            p.path
                .iter()
                .map(|r| (r.id.clone(), tab_title(lang, Some(wiki), &r.id)))
                .collect()
        })
        .unwrap_or_default();
    // Tags to suggest for what is typed in the tag field.
    let typed: String = ui
        .data(|d| d.get_temp(tag_field_id(id)))
        .unwrap_or_default();
    let hints = if typed.trim().is_empty() {
        Vec::new()
    } else {
        wiki.tag_hints(id, &typed)
    };
    let mut tag_act = None;
    let mut show_page = false;
    // What the editor needs for mentions: the names and the `@` answers.
    let asking = wiki.mention.page.as_deref() == Some(id);
    let mut env = editor::Env {
        refs: wiki
            .pages
            .get(id)
            .map(|p| p.refs.clone())
            .unwrap_or_default(),
        hits: if asking {
            wiki.mention.hits.clone()
        } else {
            Vec::new()
        },
        hits_for: wiki.mention.shown.clone().filter(|_| asking),
        ..Default::default()
    };
    let notice = wiki.notice_now();
    let backlinks: Vec<(String, String)> = wiki
        .pages
        .get(id)
        .and_then(|p| p.backlinks.clone())
        .unwrap_or_default()
        .into_iter()
        .map(|r| (r.id.clone(), tab_title(lang, Some(wiki), &r.id)))
        .collect();
    let Some(p) = wiki.pages.get_mut(id) else {
        hint(ui, tr(lang, Key::WikiGone));
        return;
    };
    // A scene or token search of a link cell, if one is open.
    let search = wiki
        .mention
        .page
        .as_deref()
        .filter(|k| k.starts_with("cell:"))
        .map(|k| (k, wiki.mention.hits.as_slice()));
    let around = database::Around {
        databases: &wiki.databases,
        tree: &wiki.tree,
        search,
    };
    let databases = &wiki.databases;
    let mut db_acts = Vec::new();
    // The database a table or a record's values belong to.
    let db_id = if p.kind == "database" {
        Some(id.to_owned())
    } else {
        p.database.clone()
    };
    match &p.loading {
        Loading::Pending => {
            ui.horizontal(|ui| {
                ui.spinner();
                hint(ui, tr(lang, Key::WikiLoading));
            });
            return;
        }
        Loading::Broken(_) => {
            ui.label(RichText::new(tr(lang, Key::WikiBroken)).color(color::DANGER));
            return;
        }
        Loading::Ready => {}
    }

    // The path and the save state.
    ui.horizontal(|ui| {
        for (pid, title) in &path {
            let link = ui.add(
                egui::Label::new(RichText::new(title).size(12.0).color(color::TEXT_MUTED))
                    .sense(Sense::click())
                    .truncate(),
            );
            if link
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                open = Some(pid.clone());
            }
            ui.label(RichText::new("/").size(12.0).color(color::TEXT_MUTED));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (key, c) = match p.save_state() {
                SaveState::Saved => (Key::WikiSaved, color::TEXT_MUTED),
                SaveState::Saving => (Key::WikiSaving, color::TEXT_MUTED),
                SaveState::Unsaved => (Key::WikiUnsaved, color::DANGER),
            };
            ui.label(RichText::new(tr(lang, key)).size(12.0).color(c));
            let show = ui
                .add(egui::Button::new(RichText::new("📜").size(14.0)).frame(false))
                .on_hover_text(tr(lang, Key::HandoutShow));
            if show.clicked() {
                show_page = true;
            }
        });
    });
    if p.conflict {
        banner(ui, tr(lang, Key::WikiConflict), |ui| {
            if ui.button(tr(lang, Key::WikiTakeTheirs)).clicked() {
                fix = Some(Fix::Theirs);
            }
            if ui.button(tr(lang, Key::WikiKeepMine)).clicked() {
                fix = Some(Fix::Mine);
            }
        });
    } else if p.save_failed {
        banner(ui, tr(lang, Key::WikiSaveFailed), |ui| {
            if ui.button(tr(lang, Key::WikiRetry)).clicked() {
                fix = Some(Fix::Retry);
            }
        });
    }
    if let Some(key) = notice {
        ui.label(
            RichText::new(tr(lang, key))
                .size(12.0)
                .color(color::TEXT_MUTED),
        );
    }

    // A centred column.
    let full = ui.available_width();
    // A table takes the panel's width.
    let width = if p.kind == "database" {
        (full - 32.0).max(COLUMN.min(full))
    } else {
        full.min(COLUMN)
    };
    let left = ((full - width) / 2.0).max(0.0);
    let top = ui.cursor().min;
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(Rect::from_min_size(
            pos2(top.x + left, top.y),
            vec2(width, f32::INFINITY),
        )),
        |ui| {
            ui.set_width(width);
            ui.add_space(18.0);
            // Icon and title, in line with the blocks' text.
            let inset = 44.0;
            ui.horizontal(|ui| {
                ui.add_space(inset);
                let (label, size) = if p.icon.is_empty() {
                    (format!("☺  {}", tr(lang, Key::WikiAddIcon)), 13.0)
                } else {
                    (p.icon.clone(), 34.0)
                };
                let tint = if p.icon.is_empty() {
                    color::TEXT_MUTED
                } else {
                    color::TEXT
                };
                let b = ui.add(
                    egui::Button::new(RichText::new(label).size(size).color(tint)).frame(false),
                );
                if let Some(icon) = editor::emoji_menu(lang, &b, !p.icon.is_empty()) {
                    p.icon = icon.unwrap_or_default();
                    changed = true;
                }
            });
            ui.horizontal(|ui| {
                ui.add_space(inset);
                let title_id = egui::Id::unique(("wiki-title", id));
                let t = ui.add(
                    TextEdit::singleline(&mut p.title)
                        .id(title_id)
                        .frame(Frame::NONE)
                        .margin(Margin::ZERO)
                        .hint_text(tr(lang, Key::WikiUntitled))
                        .text_color(color::TEXT)
                        .font(FontId::new(30.0, FontFamily::Name(family::SEMIBOLD.into())))
                        .char_limit(MAX_TITLE)
                        .desired_width(f32::INFINITY),
                );
                if t.changed() {
                    changed = true;
                }
                // Enter or Down from the title writes on in the first block.
                let next = t.has_focus()
                    && ui.input(|i| {
                        i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::ArrowDown)
                    })
                    || t.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if next && let Some(first) = p.blocks.first() {
                    editor::focus(
                        ui.ctx(),
                        id,
                        editor::Focus {
                            key: first.key,
                            at: 0,
                        },
                    );
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.set_row_height(22.0);
                ui.add_space(inset);
                tag_row(ui, lang, id, &p.tags, &hints, &mut tag_act);
            });
            ui.add_space(14.0);
            let db = db_id
                .as_ref()
                .and_then(|d| databases.get(d))
                .and_then(Option::as_ref);
            if p.kind == "database" {
                ui.horizontal_top(|ui| {
                    ui.add_space(inset);
                    ui.vertical(|ui| database::table(ui, lang, id, db, &around, &mut db_acts));
                });
            } else {
                if db.is_some() {
                    ui.horizontal_top(|ui| {
                        ui.add_space(inset);
                        ui.vertical(|ui| {
                            database::record(ui, lang, id, db, &p.props, &around, &mut db_acts);
                        });
                    });
                    ui.add_space(12.0);
                }
                if editor::show(ui, lang, id, &mut p.blocks, &mut env) {
                    changed = true;
                }
            }
            // The pages that mention this one.
            if !backlinks.is_empty() {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_space(inset);
                    ui.label(
                        RichText::new(tr(lang, Key::WikiBacklinks))
                            .size(12.0)
                            .color(color::TEXT_MUTED),
                    );
                });
                for (pid, title) in &backlinks {
                    ui.horizontal(|ui| {
                        ui.add_space(inset);
                        let link = ui
                            .add(
                                egui::Label::new(RichText::new(title).color(color::TEXT))
                                    .sense(Sense::click()),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if link.clicked() {
                            open = Some(pid.clone());
                        }
                    });
                }
                ui.add_space(24.0);
            }
        },
    );

    if changed {
        wiki.edited(id);
    }
    if let Some(d) = &db_id {
        wiki.open_database(d);
        // A link cell's search ends when its picker closes.
        let searching = db_acts
            .iter()
            .any(|a| matches!(a, database::Act::Search(..)));
        if !searching && let Some(k) = wiki.mention.page.clone().filter(|k| k.starts_with("cell:"))
        {
            wiki.end_mentions(Some(&k));
        }
        for act in db_acts {
            database_act(wiki, lang, d, act, &mut open);
        }
    }
    match env.search {
        Some(q) => wiki.ask_mentions(id, &q),
        None => wiki.end_mentions(Some(id)),
    }
    if let Some((kind, target)) = env.follow {
        wiki.follow(&kind, &target);
    }
    if let Some((formula, visibility)) = env.roll {
        wiki.roll(id, &formula, &visibility);
    }
    if show_page || env.handout.is_some() {
        wiki.handout(id, env.handout);
    }
    match tag_act {
        Some(TagAct::Add(name)) => {
            wiki.add_tag(id, &name);
        }
        Some(TagAct::Remove(at)) => wiki.remove_tag(id, at),
        Some(TagAct::Filter(name)) => wiki.filter_tag(&name),
        None => {}
    }
    match fix {
        Some(Fix::Theirs) => wiki.take_theirs(id),
        Some(Fix::Mine) => wiki.keep_mine(id),
        Some(Fix::Retry) => wiki.retry(id),
        None => {}
    }
    if let Some(pid) = open {
        wiki.open(&pid);
    }
}

enum Fix {
    Theirs,
    Mine,
    Retry,
}

/// What the page's tag row asked for.
enum TagAct {
    Add(String),
    Remove(usize),
    /// Show the pages with the tag.
    Filter(String),
}

fn tag_field_id(page_id: &str) -> egui::Id {
    egui::Id::unique(("wiki-tag-field", page_id))
}

/// The page's tags as chips and a field that adds one, with suggestions.
fn tag_row(
    ui: &mut Ui,
    lang: Lang,
    page_id: &str,
    tags: &[crate::wiki::net::Tag],
    hints: &[String],
    act: &mut Option<TagAct>,
) {
    for (i, tag) in tags.iter().enumerate() {
        Frame::NONE
            .fill(color::CARD)
            .stroke(Stroke::new(1.0, color::BORDER))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin {
                left: 8,
                right: 4,
                top: 1,
                bottom: 1,
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                // One line, centred, so every chip sits alike.
                let (name, x) = ui
                    .allocate_ui_with_layout(
                        vec2(0.0, 18.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            let name = ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(format!("# {}", tag.name))
                                            .size(12.0)
                                            .color(color::TEXT),
                                    )
                                    .selectable(false)
                                    .sense(Sense::click()),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(tr(lang, Key::WikiShowTagged));
                            let x = ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("✕").size(10.0).color(color::TEXT_MUTED),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text(tr(lang, Key::WikiRemoveTag));
                            (name, x)
                        },
                    )
                    .inner;
                if name.clicked() {
                    *act = Some(TagAct::Filter(tag.name.clone()));
                }
                if x.clicked() {
                    *act = Some(TagAct::Remove(i));
                }
            });
    }
    if tags.len() >= MAX_TAGS {
        ui.label(
            RichText::new(tr(lang, Key::WikiTagsFull))
                .size(12.0)
                .color(color::TEXT_MUTED),
        );
        return;
    }
    let field_id = tag_field_id(page_id);
    let sel_id = field_id.with("sel");
    let mut text: String = ui.data(|d| d.get_temp(field_id)).unwrap_or_default();
    let mut sel: Option<usize> = ui.data(|d| d.get_temp(sel_id)).flatten();
    // Backspace takes a tag off only from a field already empty.
    let was_empty = text.is_empty();
    let r = ui.add(
        TextEdit::singleline(&mut text)
            .id(field_id.with("edit"))
            .hint_text(format!("+ {}", tr(lang, Key::WikiAddTag)))
            .frame(Frame::NONE)
            .font(FontId::new(12.0, FontFamily::Proportional))
            .char_limit(MAX_TAG)
            .desired_width(140.0),
    );
    if r.changed() {
        sel = None;
    }
    if r.has_focus() && !hints.is_empty() {
        let (down, up) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::ArrowUp),
            )
        });
        if down {
            sel = Some(sel.map_or(0, |s| (s + 1) % hints.len()));
        }
        if up {
            sel = Some(sel.map_or(hints.len() - 1, |s| (s + hints.len() - 1) % hints.len()));
        }
    }
    let sel_hint = sel.and_then(|s| hints.get(s)).cloned();
    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        let name = sel_hint.unwrap_or_else(|| text.trim().to_owned());
        if !name.is_empty() {
            *act = Some(TagAct::Add(name));
        }
        text.clear();
        sel = None;
        // Ready for the next tag.
        r.request_focus();
    } else if r.has_focus()
        && was_empty
        && !tags.is_empty()
        && ui.input(|i| i.key_pressed(egui::Key::Backspace))
    {
        *act = Some(TagAct::Remove(tags.len() - 1));
    }
    // Suggestions below the field; a click on one counts though the field
    // loses focus on the press.
    let area_id = field_id.with("hints");
    let last: Option<Rect> = ui.data(|d| d.get_temp(area_id));
    let over = last.is_some_and(|rect| ui.rect_contains_pointer(rect));
    if !hints.is_empty() && (r.has_focus() || over) {
        let shown = egui::Area::new(area_id)
            .order(egui::Order::Foreground)
            .fixed_pos(r.rect.left_bottom() + vec2(0.0, 4.0))
            .show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_width(160.0);
                    for (i, h) in hints.iter().enumerate() {
                        let b = ui.add(
                            egui::Button::selectable(sel == Some(i), format!("# {h}"))
                                .min_size(vec2(150.0, 0.0)),
                        );
                        if b.clicked() {
                            *act = Some(TagAct::Add(h.clone()));
                            text.clear();
                            sel = None;
                        }
                    }
                });
            });
        ui.data_mut(|d| d.insert_temp(area_id, shown.response.rect));
    } else {
        ui.data_mut(|d| d.remove::<Rect>(area_id));
    }
    ui.data_mut(|d| {
        d.insert_temp(field_id, text);
        d.insert_temp(sel_id, sel);
    });
}

/// A line across the page with buttons, for what the GM must decide.
fn banner(ui: &mut Ui, text: &str, buttons: impl FnOnce(&mut Ui)) {
    Frame::NONE
        .fill(color::CARD)
        .stroke(Stroke::new(1.0, color::DANGER.gamma_multiply(0.6)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(text).color(color::TEXT));
                ui.add_space(8.0);
                buttons(ui);
            });
        });
    ui.add_space(6.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wiki::preview::Fake;
    use egui::{Key as K, Modifiers};

    fn settle(wiki: &mut Wiki, fake: &mut Fake) {
        loop {
            let calls = wiki.take_calls();
            if calls.is_empty() {
                break;
            }
            for c in calls {
                for r in fake.answer(c) {
                    wiki.apply(r);
                }
            }
        }
    }

    fn frame(ctx: &egui::Context, wiki: &mut Wiki, id: &str, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 800.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| page(ui, Lang::Ru, wiki, id));
        out.textures_delta.clear();
    }

    fn key(key: K) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn names(wiki: &Wiki, id: &str) -> Vec<String> {
        wiki.pages[id].tags.iter().map(|t| t.name.clone()).collect()
    }

    #[test]
    fn tags_are_typed_under_the_title() {
        let mut fake = Fake::new("c");
        let mut wiki = Wiki::new("c");
        wiki.ensure_loaded();
        settle(&mut wiki, &mut fake);
        let id = wiki.children(None)[0].id.clone();
        wiki.open(&id);
        settle(&mut wiki, &mut fake);
        assert_eq!(names(&wiki, &id), ["Локация", "Побережье"]);

        let ctx = egui::Context::default();
        frame(&ctx, &mut wiki, &id, vec![]);
        ctx.memory_mut(|m| m.request_focus(tag_field_id(&id).with("edit")));
        frame(&ctx, &mut wiki, &id, vec![]);
        // A new name and Enter: a new tag; the field stays for the next.
        frame(
            &ctx,
            &mut wiki,
            &id,
            vec![egui::Event::Text("Нежить".into())],
        );
        frame(&ctx, &mut wiki, &id, vec![key(K::Enter)]);
        settle(&mut wiki, &mut fake);
        assert_eq!(names(&wiki, &id), ["Локация", "Нежить", "Побережье"]);
        frame(&ctx, &mut wiki, &id, vec![]);
        // A suggestion picked with the arrows.
        frame(&ctx, &mut wiki, &id, vec![egui::Event::Text("т".into())]);
        frame(&ctx, &mut wiki, &id, vec![]);
        frame(&ctx, &mut wiki, &id, vec![key(K::ArrowDown)]);
        frame(&ctx, &mut wiki, &id, vec![key(K::Enter)]);
        settle(&mut wiki, &mut fake);
        assert_eq!(
            names(&wiki, &id),
            ["Локация", "Нежить", "Побережье", "Таверна"]
        );
        // Deleting a typed letter keeps the tags; Backspace in the empty
        // field takes the last one off.
        frame(&ctx, &mut wiki, &id, vec![egui::Event::Text("ж".into())]);
        frame(&ctx, &mut wiki, &id, vec![key(K::Backspace)]);
        settle(&mut wiki, &mut fake);
        assert_eq!(names(&wiki, &id).len(), 4);
        frame(&ctx, &mut wiki, &id, vec![]);
        frame(&ctx, &mut wiki, &id, vec![key(K::Backspace)]);
        settle(&mut wiki, &mut fake);
        assert_eq!(names(&wiki, &id), ["Локация", "Нежить", "Побережье"]);
        assert!(wiki.tags.iter().any(|t| t.name == "Нежить"));
    }
}
