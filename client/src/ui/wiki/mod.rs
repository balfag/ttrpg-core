//! The GM's wiki in workspace panels: the page tree with search and the
//! trash, and a page with its editor.

pub mod editor;

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontFamily, FontId, Frame, Layout, Margin, Rect, RichText,
    Sense, Stroke, TextEdit, Ui, pos2, vec2,
};

use crate::i18n::{Key, Lang, tr};
use crate::theme::{color, family};
use crate::ui::workspace::hint;
use crate::wiki::net::TreeNode;
use crate::wiki::state::{Loading, MAX_TITLE, SaveState, Wiki};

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
    Create(Option<String>),
    Delete(String),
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
        if add.clicked() {
            acts.push(TreeAct::Create(None));
        }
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
            acts.push(TreeAct::Create(None));
        }
    } else {
        rows(ui, lang, wiki, None, 0, shown, &mut acts);
    }

    ui.add_space(16.0);
    trash(ui, lang, wiki);

    for act in acts {
        match act {
            TreeAct::Open(id) => wiki.open(&id),
            TreeAct::Toggle(id) => {
                if !wiki.expanded.remove(&id) {
                    wiki.expanded.insert(id);
                }
            }
            TreeAct::Create(parent) => wiki.create(parent.as_deref()),
            TreeAct::Delete(id) => wiki.delete(&id),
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
        let (button, row_resp) = row(ui, lang, node, depth, has_children, open, shown, acts);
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
    if hovered {
        let add = Rect::from_min_size(pos2(rect.right() - 24.0, rect.top()), vec2(22.0, ROW));
        let b = ui
            .put(
                add,
                egui::Button::new(RichText::new("+").color(color::TEXT_MUTED)).frame(false),
            )
            .on_hover_text(tr(lang, Key::WikiSubpage));
        if b.clicked() {
            acts.push(TreeAct::Create(Some(node.id.clone())));
        }
    }
    if resp.clicked() {
        acts.push(TreeAct::Open(node.id.clone()));
    }
    // The row's menu: on its "⋯" button or a right click.
    let dots = Rect::from_min_size(pos2(rect.right() - 48.0, rect.top()), vec2(22.0, ROW));
    let tint = if hovered {
        color::TEXT_MUTED
    } else {
        Color32::TRANSPARENT
    };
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
        if ui.button(tr(lang, Key::WikiSubpage)).clicked() {
            acts.push(TreeAct::Create(Some(node.id.clone())));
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

/// Search results with their snippets.
fn hits(ui: &mut Ui, lang: Lang, wiki: &Wiki, acts: &mut Vec<TreeAct>) {
    let s = &wiki.search;
    if s.hits.is_empty() {
        if s.shown == s.query.trim() {
            hint(ui, tr(lang, Key::WikiNoResults));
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
    let Some(p) = wiki.pages.get_mut(id) else {
        hint(ui, tr(lang, Key::WikiGone));
        return;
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

    // A centred column.
    let full = ui.available_width();
    let width = full.min(COLUMN);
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
            ui.add_space(14.0);
            if editor::show(ui, lang, id, &mut p.blocks) {
                changed = true;
            }
        },
    );

    if changed {
        wiki.edited(id);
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
