//! Handouts: the GM shows a part of a wiki page to players, and players
//! read it in a window that the chat reopens.

use eframe::egui::{self, Id, RichText, ScrollArea, vec2};
use serde_json::Value;

use crate::api::ChatHandout;
use crate::i18n::{Key, Lang, tr};
use crate::live::Player;
use crate::theme::color;
use crate::ui::wiki::view;
use crate::wiki::doc::{self, Block, Node};
use crate::wiki::inline;

/// The raw JSON a handout may take, as the server allows.
pub const MAX_BYTES: usize = 48 << 10;
pub const MAX_IMAGES: usize = 20;
pub const MAX_TITLE: usize = 200;

/// What the GM is about to show, and to whom.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub title: String,
    pub blocks: Vec<Node>,
    pub everyone: bool,
    pub to: Vec<String>,
}

impl Draft {
    /// Mentions and rolls become plain text: players can follow neither.
    pub fn new(title: &str, mut blocks: Vec<Node>) -> Self {
        doc::each_text(&mut blocks, &mut |t| *t = inline::flatten(t));
        Self {
            title: title.chars().take(MAX_TITLE).collect(),
            blocks,
            everyone: true,
            to: Vec::new(),
        }
    }

    /// The document to send, or why it cannot go.
    pub fn content(&self) -> Result<Value, Key> {
        if images(&self.blocks) > MAX_IMAGES {
            return Err(Key::HandoutTooManyImages);
        }
        let json = doc::to_json(&self.blocks);
        if serde_json::to_vec(&json).map_or(usize::MAX, |b| b.len()) > MAX_BYTES {
            return Err(Key::HandoutTooBig);
        }
        Ok(json)
    }
}

fn images(nodes: &[Node]) -> usize {
    nodes
        .iter()
        .map(|n| match &n.block {
            Block::Image { .. } => 1,
            Block::Quote(b)
            | Block::Callout { blocks: b, .. }
            | Block::Details { blocks: b, .. } => images(b),
            Block::List { items, .. } => items.iter().map(|i| images(&i.blocks)).sum(),
            Block::Table(rows) => rows.iter().flatten().map(|c| images(&c.blocks)).sum(),
            _ => 0,
        })
        .sum()
}

/// A handout ready to go: `to` empty means everyone.
#[derive(Debug, Clone, PartialEq)]
pub struct Send {
    pub title: String,
    pub content: Value,
    pub to: Vec<String>,
}

/// The players a handout can go to: everyone but the GM.
pub fn recipients(players: &[Player]) -> Vec<&Player> {
    players.iter().filter(|p| p.role != "gm").collect()
}

/// The GM's dialog: title, recipients and a preview. Closes on send or
/// cancel; returns what to send.
pub fn dialog(
    ctx: &egui::Context,
    lang: Lang,
    draft: &mut Option<Draft>,
    players: &[Player],
) -> Option<Send> {
    let d = draft.as_mut()?;
    let mut close = false;
    let mut send = None;
    let content = d.content();
    let who = recipients(players);
    let shown = modal("handout-dialog").show(ctx, |ui| {
        ui.set_width(520.0);
        ui.label(
            RichText::new(tr(lang, Key::HandoutShow))
                .size(18.0)
                .color(color::TEXT),
        );
        ui.add_space(10.0);
        ui.add(
            egui::TextEdit::singleline(&mut d.title)
                .hint_text(tr(lang, Key::HandoutTitle))
                .char_limit(MAX_TITLE)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.radio_value(&mut d.everyone, true, tr(lang, Key::HandoutEveryone));
            ui.radio_value(&mut d.everyone, false, tr(lang, Key::HandoutChosen));
        });
        if who.is_empty() {
            ui.label(RichText::new(tr(lang, Key::HandoutNoPlayers)).color(color::TEXT_MUTED));
        } else if !d.everyone {
            ui.horizontal_wrapped(|ui| {
                for p in &who {
                    let mut on = d.to.contains(&p.id);
                    // Offline players get it when they come back.
                    let name = RichText::new(&p.display_name).color(if p.online {
                        color::TEXT
                    } else {
                        color::TEXT_MUTED
                    });
                    if ui.checkbox(&mut on, name).changed() {
                        if on {
                            d.to.push(p.id.clone());
                        } else {
                            d.to.retain(|x| *x != p.id);
                        }
                    }
                }
            });
        }
        ui.add_space(10.0);
        ui.label(
            RichText::new(tr(lang, Key::HandoutPreview))
                .size(12.0)
                .color(color::TEXT_MUTED),
        );
        egui::Frame::NONE
            .fill(color::SURFACE)
            .corner_radius(8)
            .inner_margin(12)
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .max_height(320.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let title = d.title.trim();
                        if !title.is_empty() {
                            ui.label(RichText::new(title).size(18.0).color(color::TEXT));
                            ui.add_space(6.0);
                        }
                        view::blocks(ui, &d.blocks);
                    });
            });
        if let Err(key) = &content {
            ui.add_space(6.0);
            ui.label(RichText::new(tr(lang, *key)).color(color::DANGER));
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let to: Vec<String> = if d.everyone {
                Vec::new()
            } else {
                // Only players still in the campaign.
                d.to.iter()
                    .filter(|id| who.iter().any(|p| &p.id == *id))
                    .cloned()
                    .collect()
            };
            let ready = content.is_ok() && !who.is_empty() && (d.everyone || !to.is_empty());
            let show = ui.add_enabled(
                ready,
                egui::Button::new(tr(lang, Key::HandoutSend)).min_size(vec2(96.0, 28.0)),
            );
            if show.clicked()
                && let Ok(content) = &content
            {
                send = Some(Send {
                    title: d.title.trim().to_owned(),
                    content: content.clone(),
                    to,
                });
                close = true;
            }
            if ui.button(tr(lang, Key::Cancel)).clicked() {
                close = true;
            }
        });
    });
    if close || shown.should_close() {
        *draft = None;
    }
    send
}

/// A solid card over a dimmed app, like the other dialogs.
fn modal(id: &str) -> egui::Modal {
    egui::Modal::new(Id::unique(id))
        .frame(crate::ui::widgets::main_panel_frame().inner_margin(egui::Margin::same(20)))
        .backdrop_color(egui::Color32::from_black_alpha(160))
}

fn shown_id() -> Id {
    Id::unique("handout-shown")
}

/// Opens a handout in its window.
pub fn open(ctx: &egui::Context, handout: &ChatHandout) {
    ctx.data_mut(|d| d.insert_temp(shown_id(), handout.clone()));
}

/// The open handout's window, if any.
pub fn window(ctx: &egui::Context, lang: Lang) {
    let Some(h) = ctx.data(|d| d.get_temp::<ChatHandout>(shown_id())) else {
        return;
    };
    let blocks = doc::from_json(&h.content).unwrap_or_default();
    let mut close = false;
    let shown = modal("handout-window").show(ctx, |ui| {
        ui.set_width(560.0);
        let title = if h.title.trim().is_empty() {
            tr(lang, Key::HandoutUntitled)
        } else {
            h.title.trim()
        };
        ui.label(
            RichText::new(format!("📜  {title}"))
                .size(20.0)
                .color(color::TEXT),
        );
        ui.add_space(10.0);
        ScrollArea::vertical()
            .max_height(ctx.content_rect().height() * 0.7)
            .auto_shrink([false, true])
            .show(ui, |ui| view::blocks(ui, &blocks));
        ui.add_space(12.0);
        if ui.button(tr(lang, Key::HandoutClose)).clicked() {
            close = true;
        }
    });
    if close || shown.should_close() {
        ctx.data_mut(|d| d.remove::<ChatHandout>(shown_id()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wiki::doc::Item;

    #[test]
    fn a_draft_flattens_mentions_and_checks_limits() {
        let id = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let text = format!(
            "Иди к {} и брось [[1d20]]",
            inline::mention("Барон", "token", id)
        );
        let d = Draft::new("Письмо", vec![Node::new(Block::Paragraph(text))]);
        let json = d.content().unwrap();
        let s = json.to_string();
        assert!(!s.contains("mention") && !s.contains("inlineRoll"), "{s}");
        assert!(s.contains("Барон") && s.contains("1d20"));

        let image = || {
            Node::new(Block::Image {
                asset_id: id.into(),
                alt: String::new(),
            })
        };
        let many = Draft::new(
            "",
            vec![Node::new(Block::List {
                kind: crate::wiki::doc::ListKind::Bullet,
                items: (0..=MAX_IMAGES)
                    .map(|_| Item {
                        checked: false,
                        blocks: vec![image()],
                    })
                    .collect(),
            })],
        );
        assert_eq!(many.content(), Err(Key::HandoutTooManyImages));
        let long = Draft::new("", vec![Node::new(Block::Paragraph("а".repeat(MAX_BYTES)))]);
        assert_eq!(long.content(), Err(Key::HandoutTooBig));
    }
}
