//! The live game: hosting controls for the GM, the join dialog and the
//! player's table, and the live state both of them share.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use eframe::egui::{self, CornerRadius, Frame, Margin, Rect, RichText, Stroke, Ui, vec2};

use crate::api::{Character, ChatMessage};
use crate::backend::Hosting;
use crate::i18n::{Key, Lang, tr};
use crate::invite::Invite;
use crate::live::{Ended, Live, LiveEvent, Player, RulesOutcome, RulesRun, Sheet};
use crate::map::{Map, MapEvent};
use crate::remote::{JoinError, MAX_DISPLAY_NAME};
use crate::system::dice::DiceSource;
use crate::system::engine::Engine;
use crate::theme::{color, family, size};
use crate::ui::sheet::{self, caption};
use crate::ui::table::Roster;
use crate::ui::{table, widgets};

const MAX_CHAT: usize = 200;
/// What the GM's client answers for a character of a system it does not
/// have; the player's client shows it in its own language.
pub const NO_SYSTEM: &str = "no_system";
/// How long a player waits for the GM's client to run an action.
const ACT_TIMEOUT: Duration = Duration::from_secs(15);

/// Connection state shown to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Connecting,
    Online,
    Reconnecting,
    Ended(Ended),
}

/// What a live connection knows: the players, the chat and, for a player,
/// their own characters and the sheet to draw them with.
pub struct LiveState {
    pub live: Live,
    pub link: Link,
    pub campaign_name: Option<String>,
    pub players: Vec<Player>,
    pub chat: Vec<ChatMessage>,
    pub input: String,
    /// The last rejected command, until the next message goes through.
    pub notice: Option<String>,
    /// This participant, once the snapshot says.
    pub me: Option<String>,
    pub roster: Roster,
    pub sheet: Option<Sheet>,
    pub new_name: String,
    confirm_delete: bool,
    /// When the last action went to the GM's client, until its outcome.
    acting: Option<Instant>,
    /// A character this client asked for; it gets selected when it comes.
    creating: bool,
    pub map: Map,
    /// Pictures of the map.
    pub images: crate::images::Images,
    /// The scene the GM chose to look at, if not the active one.
    pub viewing: Option<String>,
    /// The `scene.view` waiting for its ack.
    view_request: Option<String>,
    /// The GM's client: combatants whose initiative the GM asked to roll;
    /// the app rolls them with the game system.
    pub initiative_rolls: Vec<String>,
}

/// What the events of a frame changed, for the GM's table.
#[derive(Debug, Default)]
pub struct LiveChanges {
    pub chat: Vec<ChatMessage>,
    /// A snapshot came: `characters` is the whole list.
    pub snapshot: bool,
    pub characters: Vec<Character>,
    pub removed: Vec<String>,
    pub runs: Vec<RulesRun>,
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
            me: None,
            roster: Roster::default(),
            sheet: None,
            new_name: String::new(),
            confirm_delete: false,
            acting: None,
            creating: false,
            map: Map::default(),
            images: crate::images::Images::default(),
            viewing: None,
            view_request: None,
            initiative_rolls: Vec::new(),
        }
    }

    /// Applies what arrived since the last frame.
    pub fn update(&mut self, lang: Lang) -> LiveChanges {
        let mut out = LiveChanges::default();
        if self.acting.is_some_and(|t| t.elapsed() > ACT_TIMEOUT) {
            self.acting = None;
            self.notice = Some(tr(lang, Key::PlayNoAnswer).to_owned());
        }
        for event in self.live.poll() {
            match event {
                LiveEvent::Snapshot(s) => {
                    self.link = Link::Online;
                    self.campaign_name = s.campaign_name;
                    self.players = s.players;
                    self.chat = s.chat;
                    self.me = s.player_id;
                    self.sheet = s.sheet;
                    self.roster.loaded(s.characters.clone());
                    self.map
                        .loaded(s.active_scene_id, s.scenes, s.scene, s.combat);
                    // A GM looking at another scene asks for it again.
                    if let Some(id) = self.viewing.clone()
                        && self.map.active_id.as_ref() != Some(&id)
                        && self.map.scenes.iter().any(|s| s.id == id)
                    {
                        self.view_request = Some(self.live.view_scene(&id));
                    }
                    out.snapshot = true;
                    out.characters = s.characters;
                }
                LiveEvent::Chat(m) => {
                    self.notice = None;
                    if m.action.is_some()
                        && m.author_player_id.is_some()
                        && m.author_player_id == self.me
                    {
                        self.acting = None;
                    }
                    out.chat.push((*m).clone());
                    push_chat(&mut self.chat, *m);
                }
                LiveEvent::CharacterChanged(c) => {
                    let known = self.roster.characters.iter().any(|x| x.id == c.id);
                    self.roster.merge((*c).clone(), self.creating && !known);
                    if !known {
                        self.creating = false;
                    }
                    out.characters.push(*c);
                }
                LiveEvent::CharacterRemoved(id) => {
                    self.roster.deleted(&id);
                    out.removed.push(id);
                }
                LiveEvent::Sheet(s) => self.sheet = Some(*s),
                LiveEvent::Map(e) => {
                    if matches!(e, MapEvent::SceneActivated(_)) {
                        self.viewing = None;
                        self.view_request = None;
                    }
                    self.map.apply(e);
                }
                LiveEvent::Ack { re, d } => {
                    if self.view_request.as_ref() == Some(&re) {
                        self.view_request = None;
                        if let Some(scene) = crate::map::parse_view(d) {
                            self.map.show(scene);
                        }
                    }
                }
                LiveEvent::RulesRun(r) => out.runs.push(*r),
                LiveEvent::RulesFailed(message) => {
                    self.acting = None;
                    let message = if message == NO_SYSTEM {
                        tr(lang, Key::PlayNoSystem)
                    } else {
                        message.as_str()
                    };
                    self.notice = Some(format!("{} {message}", tr(lang, Key::PlayActionFailed)));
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
                    self.acting = None;
                    self.creating = false;
                    self.notice = Some(if code == "unavailable" {
                        tr(lang, Key::PlayRulesOffline).to_owned()
                    } else if message.is_empty() {
                        code
                    } else {
                        message
                    });
                }
                LiveEvent::Reconnecting => self.link = Link::Reconnecting,
                LiveEvent::Ended(e) => self.link = Link::Ended(e),
            }
        }
        out
    }

    /// The GM: look at a scene; the active one is already here.
    pub fn view(&mut self, scene_id: &str) {
        if self.map.active_id.as_deref() == Some(scene_id) {
            self.viewing = None;
            self.view_request = Some(self.live.view_scene(scene_id));
        } else {
            self.viewing = Some(scene_id.to_owned());
            self.view_request = Some(self.live.view_scene(scene_id));
        }
    }

    /// Sends the player's edited characters once the pause is over, or now.
    pub fn flush(&mut self, force: bool) {
        for c in self.roster.due_saves(force) {
            self.live.update_character(&c);
        }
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

/// The GM's client as the rules host: works out the computed fields of
/// characters whose values changed, and runs players' actions with the
/// engine of their game system.
pub fn serve_rules<'a>(
    live: &mut Live,
    engine_of: impl Fn(&str) -> Option<&'a Engine>,
    changed: &[Character],
    runs: Vec<RulesRun>,
    dice: &mut dyn DiceSource,
) {
    for c in changed {
        let Some(engine) = engine_of(&c.system_id) else {
            continue;
        };
        if let Ok(all) = engine.evaluate(&c.values) {
            let computed = engine.package().manifest.computed_of(&all);
            if computed != c.computed {
                live.computed(c, &computed);
            }
        }
    }
    for run in runs {
        let engine = engine_of(&run.character.system_id);
        // A player's initiative: the server checked the combatant stands for
        // the character; the outcome goes to the tracker, not the chat.
        if let Some(combatant_id) = &run.combatant_id {
            let outcome = match engine.map(|e| e.initiative(&run.character.values, dice)) {
                None => RulesOutcome::Failed(NO_SYSTEM.to_owned()),
                Some(Err(e)) => RulesOutcome::Failed(e),
                Some(Ok((value, o))) => {
                    live.set_initiative(combatant_id, Some(value));
                    RulesOutcome::Done {
                        label: String::new(),
                        lines: Vec::new(),
                        rolls: o.rolls,
                        values: None,
                    }
                }
            };
            live.rules_result(&run.request_id, &outcome);
            continue;
        }
        let outcome = match engine {
            None => RulesOutcome::Failed(NO_SYSTEM.to_owned()),
            Some(engine) => run_action(engine, &run, dice),
        };
        live.rules_result(&run.request_id, &outcome);
    }
}

/// The GM's client rolls the initiative of `ids` in the fight on the active
/// scene. A token that stands for a character rolls by the character's game
/// system with its fields; any other by the campaign's system (`system`)
/// with the default fields; the core's 1d20 when there is no system. The
/// first error is returned for the GM to see.
#[allow(clippy::too_many_arguments)]
pub fn roll_initiative<'a>(
    live: &mut Live,
    map: &Map,
    characters: &[Character],
    engine_of: impl Fn(&str) -> Option<&'a Engine>,
    system: Option<&str>,
    ids: Vec<String>,
    dice: &mut dyn DiceSource,
) -> Option<String> {
    let combat = map.combat()?;
    let scene = map
        .scene
        .as_ref()
        .filter(|s| map.active_id.as_ref() == Some(&s.id));
    let mut error = None;
    for id in ids {
        let Some(c) = combat.combatants.iter().find(|c| c.id == id) else {
            continue;
        };
        let character = scene
            .and_then(|s| s.token(&c.token_id))
            .and_then(|t| t.character_id.as_ref())
            .and_then(|cid| characters.iter().find(|x| &x.id == cid));
        let (engine, values) = match character {
            Some(ch) => (engine_of(&ch.system_id), ch.values.clone()),
            None => (system.and_then(&engine_of), Default::default()),
        };
        let rolled = match engine {
            Some(e) => e.initiative(&values, dice),
            None => crate::system::engine::core_initiative(dice),
        };
        match rolled {
            Ok((value, _)) => live.set_initiative(&c.id, Some(value)),
            Err(e) => {
                error.get_or_insert(e);
            }
        }
    }
    error
}

fn run_action(engine: &Engine, run: &RulesRun, dice: &mut dyn DiceSource) -> RulesOutcome {
    let values = &run.character.values;
    match engine.run(&run.action_id, values, dice) {
        Ok(o) => {
            let label = engine
                .package()
                .manifest
                .actions
                .iter()
                .find(|a| a.id == run.action_id)
                .map_or_else(|| run.action_id.clone(), |a| a.label.clone());
            let changed = (!o.changes.is_empty()).then_some(o.changes);
            RulesOutcome::Done {
                label,
                lines: o.say,
                rolls: o.rolls,
                values: changed,
            }
        }
        Err(e) => RulesOutcome::Failed(e),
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
    if let Some(wait) = state.roster.save_wait() {
        ui.ctx().request_repaint_after(wait);
    }
    if state.acting.is_some() {
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }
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
            let inner = ui.max_rect();
            let chat_rect = Rect::from_min_max(
                egui::pos2(inner.left(), inner.bottom() - table::CHAT_HEIGHT),
                inner.max,
            );
            let top_rect =
                Rect::from_min_max(inner.min, egui::pos2(inner.right(), chat_rect.top() - 12.0));
            let mut top = ui.new_child(egui::UiBuilder::new().max_rect(top_rect));
            top.set_clip_rect(top_rect.intersect(ui.clip_rect()));
            header(&mut top, lang, state);
            top.add_space(10.0);
            my_characters(&mut top, lang, state);

            let mut chat_ui = ui.new_child(egui::UiBuilder::new().max_rect(chat_rect));
            let names = state.names();
            let online = state.link == Link::Online;
            let input = online.then_some(&mut state.input);
            if table::chat(&mut chat_ui, lang, &state.chat, &names, input) {
                state.send_input();
            }
        });
}

fn header(ui: &mut Ui, lang: Lang, state: &LiveState) {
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
}

/// The player's characters: chips, a field for a new one and the sheet of
/// the selected one, drawn from the GM's manifest.
fn my_characters(ui: &mut Ui, lang: Lang, state: &mut LiveState) {
    let online = state.link == Link::Online;
    ui.label(caption(tr(lang, Key::PlayCharacters)));
    let mut select = None;
    ui.horizontal_wrapped(|ui| {
        for c in &state.roster.characters {
            let active = state.roster.selected.as_deref() == Some(c.id.as_str());
            if widgets::bar_toggle(ui, &c.name, active).clicked() {
                select = Some(c.id.clone());
            }
        }
    });
    if let Some(id) = select {
        state.roster.selected = Some(id);
        state.confirm_delete = false;
    }
    let manifest = state.sheet.as_ref().map(|s| &s.manifest);
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 30.0),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let can = online && manifest.is_some() && !state.creating;
            let name = table::valid_name(&state.new_name);
            let button = ui.add_enabled(
                can && name.is_some(),
                egui::Button::new(tr(lang, Key::Create)),
            );
            let edit = egui::TextEdit::singleline(&mut state.new_name)
                .hint_text(tr(lang, Key::TableCharacterName))
                .desired_width(ui.available_width())
                .margin(Margin::symmetric(8, 5));
            let field = ui.add_enabled(can, edit);
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if let Some(name) = name
                && can
                && (button.clicked() || enter)
            {
                let values = table::new_values(manifest, &name);
                state.live.create_character(&name, &values);
                state.creating = true;
                state.new_name.clear();
            }
        },
    );
    if let Some(n) = &state.notice {
        ui.label(RichText::new(n).small().color(color::DANGER));
    } else if state.acting.is_some() {
        ui.label(
            RichText::new(tr(lang, Key::PlayActing))
                .small()
                .color(color::TEXT_MUTED),
        );
    }
    ui.add_space(8.0);

    let Some(sheet_of) = state.sheet.clone() else {
        hint(ui, tr(lang, Key::PlayNoSheet));
        return;
    };
    let Some(character) = state.roster.selected() else {
        hint(ui, tr(lang, Key::PlayNoCharacters));
        return;
    };
    let id = character.id.clone();
    let mut deleted = false;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(&character.name)
                .size(16.0)
                .color(color::TEXT)
                .family(egui::FontFamily::Name(family::MEDIUM.into())),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let key = if state.confirm_delete {
                Key::TableDeleteConfirm
            } else {
                Key::TableDelete
            };
            let text = RichText::new(tr(lang, key))
                .small()
                .color(if state.confirm_delete {
                    color::DANGER
                } else {
                    color::TEXT_MUTED
                });
            if ui
                .add_enabled(online, egui::Button::new(text).frame(false))
                .clicked()
            {
                if state.confirm_delete {
                    state.live.delete_character(&id);
                    deleted = true;
                }
                state.confirm_delete = !state.confirm_delete;
            }
        });
    });
    if deleted {
        // Unsaved edits of it must not follow the delete.
        state.roster.deleted(&id);
        return;
    }
    if character.system_id != sheet_of.system_id {
        hint(ui, tr(lang, Key::PlayOtherSystem));
        return;
    }
    ui.add_space(6.0);
    let mut event = sheet::SheetEvent::default();
    egui::ScrollArea::vertical()
        .id_salt("play_sheet")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if let Some(c) = state.roster.selected_mut() {
                let values = sheet_of.manifest.shown_values(&c.values, &c.computed);
                event = sheet::sections_of(ui, &sheet_of.manifest, &values, &mut c.values, &id);
            }
        });
    if event.changed {
        state.roster.edited();
    }
    if let Some((action_id, _)) = event.action
        && online
    {
        // The GM's client runs the action on the stored values: save first.
        state.flush(true);
        state.notice = None;
        state.acting = Some(Instant::now());
        state.live.act(&id, &action_id);
    }
}

fn hint(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(color::TEXT_MUTED)).wrap());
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
