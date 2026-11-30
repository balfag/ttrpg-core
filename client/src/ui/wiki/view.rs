//! Blocks drawn read-only: what a player sees of a handout.

use std::collections::HashSet;

use eframe::egui::{
    self, CornerRadius, FontFamily, FontId, Frame, Margin, RichText, Sense, Stroke, Ui, pos2, vec2,
};

use super::editor::styled;
use crate::theme::{color, family};
use crate::wiki::doc::{Block, ListKind, Node};

const BODY: f32 = 15.0;

/// Draws the blocks one under another.
pub fn blocks(ui: &mut Ui, nodes: &[Node]) {
    for node in nodes {
        block(ui, node);
        ui.add_space(6.0);
    }
}

fn text(ui: &mut Ui, markup: &str, font: FontId) {
    let job = styled(markup, &font, false, false, &HashSet::new());
    ui.add(egui::Label::new(job).wrap());
}

fn block(ui: &mut Ui, node: &Node) {
    match &node.block {
        Block::Paragraph(t) => text(ui, t, FontId::new(BODY, FontFamily::Proportional)),
        Block::Heading { level, text: t } => {
            let size = match level {
                1 => 26.0,
                2 => 21.0,
                _ => 18.0,
            };
            text(
                ui,
                t,
                FontId::new(size, FontFamily::Name(family::SEMIBOLD.into())),
            );
        }
        Block::List { kind, items } => {
            for (i, item) in items.iter().enumerate() {
                ui.horizontal_top(|ui| {
                    let marker = match kind {
                        ListKind::Bullet => "•".to_owned(),
                        ListKind::Ordered(start) => format!("{}.", *start as usize + i),
                        ListKind::Task if item.checked => "☑".to_owned(),
                        ListKind::Task => "☐".to_owned(),
                    };
                    ui.add_sized(
                        vec2(20.0, 20.0),
                        egui::Label::new(RichText::new(marker).color(color::TEXT_MUTED)),
                    );
                    ui.vertical(|ui| {
                        for b in &item.blocks {
                            block(ui, b);
                        }
                    });
                });
            }
        }
        Block::Quote(inner) => {
            let shown = Frame::NONE
                .inner_margin(Margin {
                    left: 14,
                    ..Margin::ZERO
                })
                .show(ui, |ui| blocks(ui, inner));
            let r = shown.response.rect;
            ui.painter().line_segment(
                [
                    pos2(r.left() + 1.5, r.top()),
                    pos2(r.left() + 1.5, r.bottom()),
                ],
                Stroke::new(3.0, color::BORDER_STRONG),
            );
        }
        Block::Callout {
            emoji,
            blocks: inner,
        } => {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new(emoji.as_str()).size(18.0));
                    ui.vertical(|ui| blocks(ui, inner));
                });
            });
        }
        Block::Rule => {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 12.0), Sense::hover());
            ui.painter().line_segment(
                [pos2(r.left(), r.center().y), pos2(r.right(), r.center().y)],
                Stroke::new(1.0, color::BORDER_STRONG),
            );
        }
        Block::Code { text: t, .. } => {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(
                    egui::Label::new(
                        RichText::new(t).font(FontId::new(13.0, FontFamily::Monospace)),
                    )
                    .wrap(),
                );
            });
        }
        Block::Table(rows) => {
            egui::Grid::new(("wiki-view-table", node.key))
                .striped(true)
                .spacing(vec2(16.0, 6.0))
                .show(ui, |ui| {
                    for row in rows {
                        for cell in row {
                            ui.vertical(|ui| blocks(ui, &cell.blocks));
                        }
                        ui.end_row();
                    }
                });
        }
        Block::Image { alt, .. } => {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                let name = if alt.is_empty() { "🖼" } else { alt };
                ui.label(RichText::new(format!("🖼  {name}")).color(color::TEXT_MUTED));
            });
        }
        Block::Details {
            summary,
            blocks: inner,
            open,
        } => {
            egui::CollapsingHeader::new(RichText::new(summary).color(color::TEXT))
                .id_salt(node.key)
                .default_open(*open)
                .show(ui, |ui| blocks(ui, inner));
        }
    }
}

fn card() -> Frame {
    Frame::NONE
        .fill(color::CARD)
        .stroke(Stroke::new(1.0, color::BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
}
