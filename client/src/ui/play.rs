//! The live game: hosting controls for the GM, the join dialog and the
//! player's table, and the live state both of them share.

use std::collections::BTreeMap;

use eframe::egui::{self, CornerRadius, Frame, Margin, Rect, RichText, Stroke, Ui};

use crate::api::ChatMessage;
use crate::backend::Hosting;
use crate::i18n::{Key, Lang, tr};
use crate::invite::Invite;
use crate::live::{Ended, Live, LiveEvent, Player};
use crate::remote::{JoinError, MAX_DISPLAY_NAME};
use crate::theme::{color, family, size};
use crate::ui::sheet::caption;
use crate::ui::{table, widgets};

const MAX_CHAT: usize = 200;

/// Connection state shown to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Connecting,
    Online,
    Reconnecting,
    Ended(Ended),
}

/// What a live connection knows: the players and the chat.
pub struct LiveState {
    pub live: Live,
    pub link: Link,
    pub campaign_name: Option<String>,
    pub players: Vec<Player>,
    pub chat: Vec<ChatMessage>,
    pub input: String,
    /// The last rejected command, until the next message goes through.
    pub notice: Option<String>,
}

impl LiveState {
    pub fn new(live: Live) -> Self {
        Self {
            live,
            link: Link::Connecting,
            campaign_name: None,
            players: Vec::new(),
            chat: Vec::new(),
            input: String::new(),
            notice: None,
        }
    }

    /// Applies what arrived since the last frame; returns new chat messages.
    pub fn update(&mut self) -> Vec<ChatMessage> {
        let mut new = Vec::new();
        for event in self.live.poll() {
            match event {
                LiveEvent::Snapshot(s) => {
                    self.link = Link::Online;
                    self.campaign_name = s.campaign_name;
                    self.players = s.players;
                    self.chat = s.chat;
                }
                LiveEvent::Chat(m) => {
                    self.notice = None;
                    new.push((*m).clone());
                    push_chat(&mut self.chat, *m);
                }
                LiveEvent::Presence {
                    player_id,
                    online,
                    player,
                } => match self.players.iter_mut().find(|p| p.id == player_id) {
                    Some(p) => p.online = online,
                    None => {
                        if let Some(mut p) = player {
                            p.online = online;
                            self.players.push(p);
                        }
                    }
                },
                LiveEvent::Error { code, message } => {
                    self.notice = Some(if message.is_empty() { code } else { message });
                }
                LiveEvent::Reconnecting => self.link = Link::Reconnecting,
                LiveEvent::Ended(e) => self.link = Link::Ended(e),
            }
        }
        new
    }

    /// Display names by player id, for chat authors.
    pub fn names(&self) -> BTreeMap<String, String> {
        self.players
            .iter()
            .map(|p| (p.id.clone(), p.display_name.clone()))
            .collect()
    }

    /// Sends the typed line, if any.
    pub fn send_input(&mut self) {
        let line = std::mem::take(&mut self.input);
        self.live.say(&line);
    }
}

/// Adds a message unless it is already there (the GM gets their own action
/// both as the REST reply and as the live event).
pub fn push_chat(chat: &mut Vec<ChatMessage>, m: ChatMessage) {
    if chat.iter().any(|c| c.id == m.id) {
        return;
    }
    chat.push(m);
    if chat.len() > MAX_CHAT {
        chat.remove(0);
    }
}

fn link_notice(lang: Lang, link: Link) -> Option<&'static str> {
    Some(tr(
        lang,
        match link {
            Link::Online => return None,
            Link::Connecting => Key::LiveConnecting,
            Link::Reconnecting => Key::LiveReconnecting,
            Link::Ended(Ended::GameOver) => Key::LiveGameOver,
            Link::Ended(Ended::Removed) => Key::JoinRemoved,
            Link::Ended(Ended::SignedOut) => Key::LiveSignedOut,
        },
    ))
}

/// Players as chips with an online dot.
pub fn players(ui: &mut Ui, list: &[Player]) {
    ui.horizontal_wrapped(|ui| {
        for p in list {
            let dot = if p.online {
                color::SUCCESS
            } else {
                color::TEXT_MUTED
            };
            ui.label(RichText::new("●").small().color(dot));
            let mut name = RichText::new(&p.display_name).color(color::TEXT);
            if p.role == "gm" {
                name = name.family(egui::FontFamily::Name(family::MEDIUM.into()));
            }
            ui.label(name);
            ui.add_space(6.0);
        }
    });
}

/// The GM's controls for opening the campaign to players.
#[derive(Debug, Default)]
pub struct HostView {
    pub hosting: Option<Hosting>,
    /// Waiting for the server to restart or end the game.
    pub busy: bool,
    pub error: Option<Key>,
    copied_at: Option<std::time::Instant>,
    /// The card is folded to one line.
    collapsed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostAction {
    Open,
    End,
}

/// The hosting card at the top of the GM's panel.
pub fn host_card(
    ui: &mut Ui,
    lang: Lang,
    view: &mut HostView,
    campaign_id: &str,
    live: Option<&LiveState>,
) -> Option<HostAction> {
    let mut action = None;
    let here = view
        .hosting
        .as_ref()
        .is_some_and(|h| h.campaign_id == campaign_id);
    let Some(hosting) = view.hosting.as_mut().filter(|_| here) else {
        ui.horizontal(|ui| {
            let label = if view.busy {
                tr(lang, Key::HostOpening)
            } else {
                tr(lang, Key::HostOpen)
            };
            if ui
                .add_enabled(!view.busy, widgets::primary_button(label))
                .on_hover_text(tr(lang, Key::HostHint))
                .clicked()
            {
                action = Some(HostAction::Open);
            }
            if view.hosting.is_some() {
                ui.label(
                    RichText::new(tr(lang, Key::HostElsewhere))
                        .small()
                        .color(color::TEXT_MUTED),
                );
            }
        });
        if let Some(e) = view.error {
            ui.label(RichText::new(tr(lang, e)).small().color(color::DANGER));
        }
        return action;
    };

    let collapsed = &mut view.collapsed;
    let online = live.map(|l| {
        let on = l.players.iter().filter(|p| p.online).count();
        format!("{on} / {}", l.players.len())
    });
    table_card(ui, tr(lang, Key::HostOpened), collapsed, online, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tr(lang, Key::HostAddress))
                    .small()
                    .color(color::TEXT_MUTED),
            );
            egui::ComboBox::from_id_salt("host_address")
                .selected_text(&hosting.invite.host)
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for h in &hosting.hosts {
                        let selected = *h == hosting.invite.host;
                        if ui.selectable_label(selected, h).clicked() && !selected {
                            hosting.invite = hosting.invite.with_host(h);
                        }
                    }
                });
        });
        let text = hosting.invite.to_text();
        Frame::NONE
            .fill(color::BG)
            .stroke(Stroke::new(1.0, color::BORDER))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(
                    egui::Label::new(
                        RichText::new(&text)
                            .monospace()
                            .size(11.0)
                            .color(color::TEXT),
                    )
                    .truncate(),
                );
            })
            .response
            .on_hover_text(&text);
        ui.label(
            RichText::new(tr(lang, Key::HostHint))
                .small()
                .color(color::TEXT_MUTED),
        );
        ui.horizontal(|ui| {
            let copied = view
                .copied_at
                .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(2));
            let label = if copied {
                tr(lang, Key::Copied)
            } else {
                tr(lang, Key::HostCopy)
            };
            if ui.add(widgets::primary_button(label)).clicked() {
                ui.ctx().copy_text(text.clone());
                view.copied_at = Some(std::time::Instant::now());
            }
            if ui
                .add_enabled(!view.busy, egui::Button::new(tr(lang, Key::HostEnd)))
                .clicked()
            {
                action = Some(HostAction::End);
            }
        });
        if let Some(live) = live {
            ui.add_space(4.0);
            ui.label(caption(tr(lang, Key::Players)));
            if let Some(n) = link_notice(lang, live.link) {
                ui.label(RichText::new(n).small().color(color::TEXT_MUTED));
            }
            players(ui, &live.players);
        }
    });
    action
}

/// A card whose title row folds it; `summary` shows next to the title.
fn table_card(
    ui: &mut Ui,
    title: &str,
    collapsed: &mut bool,
    summary: Option<String>,
    add: impl FnOnce(&mut Ui),
) {
    Frame::NONE
        .fill(color::CARD)
        .stroke(Stroke::new(1.0, color::BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let header = ui
                .horizontal(|ui| {
                    ui.label(caption(title));
                    if let Some(s) = &summary {
                        ui.label(
                            RichText::new(format!("· {s}"))
                                .small()
                                .color(color::TEXT_MUTED),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let arrow = if *collapsed { "▸" } else { "▾" };
                        ui.label(RichText::new(arrow).color(color::TEXT_MUTED));
                    });
                })
                .response
                .interact(egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if header.clicked() {
                *collapsed = !*collapsed;
            }
            if !*collapsed {
                add(ui);
            }
        });
}

/// State of the "join a game" dialog.
#[derive(Debug, Default)]
pub struct JoinDialog {
    pub invite: String,
    pub name: String,
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinAction {
    Submit { invite: Invite, name: String },
    Close,
}

/// The player's name if the server would accept it.
pub fn valid_display_name(name: &str) -> Option<String> {
    let name = name.trim();
    let n = name.chars().count();
    (1..=MAX_DISPLAY_NAME).contains(&n).then(|| name.to_owned())
}

/// What to tell the player about a failed join.
pub fn join_error(lang: Lang, err: &JoinError) -> String {
    match err {
        JoinError::Unreachable => tr(lang, Key::JoinUnreachable).to_owned(),
        JoinError::Certificate => tr(lang, Key::JoinCertificate).to_owned(),
        JoinError::NoActiveGame => tr(lang, Key::JoinNoGame).to_owned(),
        JoinError::Removed => tr(lang, Key::JoinRemoved).to_owned(),
        JoinError::BadName => tr(lang, Key::JoinBadName).to_owned(),
        JoinError::Other(code) => format!("{} {code}", tr(lang, Key::JoinOther)),
    }
}

pub fn join_dialog(ctx: &egui::Context, lang: Lang, dialog: &mut JoinDialog) -> Option<JoinAction> {
    let mut action = None;
    let frame = widgets::main_panel_frame().inner_margin(Margin::same(20));
    let modal = egui::Modal::new(egui::Id::unique("join_game"))
        .frame(frame)
        .backdrop_color(egui::Color32::from_black_alpha(160))
        .show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(
                RichText::new(tr(lang, Key::JoinTitle))
                    .heading()
                    .color(color::TEXT),
            );
            ui.add_space(4.0);
            ui.label(RichText::new(tr(lang, Key::JoinInvite)).color(color::TEXT_MUTED));
            let invite = ui.add_enabled(
                !dialog.busy,
                egui::TextEdit::multiline(&mut dialog.invite)
                    .hint_text("https://…/play/…#sha256=…")
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace)
                    .margin(Margin::symmetric(10, 8)),
            );
            if !invite.has_focus() && !dialog.busy && dialog.invite.is_empty() {
                invite.request_focus();
            }
            ui.label(RichText::new(tr(lang, Key::JoinName)).color(color::TEXT_MUTED));
            let name = ui.add_enabled(
                !dialog.busy,
                egui::TextEdit::singleline(&mut dialog.name)
                    .char_limit(MAX_DISPLAY_NAME)
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10, 8)),
            );
            if invite.changed() || name.changed() {
                dialog.error = None;
            }
            if dialog.busy {
                ui.label(RichText::new(tr(lang, Key::LiveConnecting)).color(color::TEXT_MUTED));
            }
            if let Some(e) = &dialog.error {
                ui.add(egui::Label::new(RichText::new(e).color(color::DANGER)).wrap());
            }
            ui.add_space(6.0);
            let enter = name.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let submit = ui.add_enabled(
                    !dialog.busy,
                    widgets::primary_button(tr(lang, Key::JoinSubmit)),
                );
                if (submit.clicked() || enter) && !dialog.busy {
                    match (
                        Invite::parse(&dialog.invite),
                        valid_display_name(&dialog.name),
                    ) {
                        (None, _) => dialog.error = Some(tr(lang, Key::JoinBadInvite).to_owned()),
                        (_, None) => dialog.error = Some(tr(lang, Key::JoinBadName).to_owned()),
                        (Some(invite), Some(name)) => {
                            action = Some(JoinAction::Submit { invite, name });
                        }
                    }
                }
                if ui
                    .add_enabled(!dialog.busy, egui::Button::new(tr(lang, Key::Cancel)))
                    .clicked()
                {
                    action = Some(JoinAction::Close);
                }
            });
        });
    if modal.should_close() && !dialog.busy && action.is_none() {
        action = Some(JoinAction::Close);
    }
    action
}

/// The player's table: the canvas with a panel of players and the chat.
pub fn player_panel(ui: &mut Ui, lang: Lang, state: &mut LiveState, area: Rect) {
    let rect = Rect::from_min_max(
        egui::pos2(
            area.right() - size::GUTTER - table::PANEL_WIDTH,
            area.top() + size::GUTTER,
        ),
        egui::pos2(area.right() - size::GUTTER, area.bottom() - size::GUTTER),
    );
    let mut panel = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    Frame::NONE
        .fill(color::BG)
        .stroke(Stroke::new(1.0, color::BORDER))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(12))
        .show(&mut panel, |ui| {
            ui.set_min_size(ui.available_size());
            if let Some(name) = &state.campaign_name {
                ui.label(
                    RichText::new(name)
                        .size(16.0)
                        .color(color::TEXT)
                        .family(egui::FontFamily::Name(family::MEDIUM.into())),
                );
            }
            if let Some(n) = link_notice(lang, state.link) {
                let c = if matches!(state.link, Link::Ended(_)) {
                    color::DANGER
                } else {
                    color::TEXT_MUTED
                };
                ui.label(RichText::new(n).color(c));
            }
            ui.add_space(6.0);
            ui.label(caption(tr(lang, Key::Players)));
            players(ui, &state.players);
            ui.add_space(10.0);
            let names = state.names();
            let online = state.link == Link::Online;
            let input = online.then_some(&mut state.input);
            if table::chat(ui, lang, &state.chat, &names, input) {
                state.send_input();
            }
            if let Some(n) = &state.notice {
                ui.label(RichText::new(n).small().color(color::DANGER));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: &str) -> ChatMessage {
        ChatMessage {
            id: id.into(),
            kind: "text".into(),
            author_player_id: None,
            text: Some("x".into()),
            roll: None,
            action: None,
            handout: None,
        }
    }

    #[test]
    fn chat_skips_messages_it_already_has() {
        let mut chat = Vec::new();
        push_chat(&mut chat, message("a"));
        push_chat(&mut chat, message("a"));
        push_chat(&mut chat, message("b"));
        assert_eq!(chat.len(), 2);
    }

    #[test]
    fn display_names_are_trimmed_and_bounded() {
        assert_eq!(valid_display_name("  Арвен "), Some("Арвен".into()));
        assert_eq!(valid_display_name("  "), None);
        assert!(valid_display_name(&"я".repeat(MAX_DISPLAY_NAME + 1)).is_none());
    }
}
