//! The campaign table panel: the campaign's game system, its characters, the
//! sheet of the selected one and the chat with action results. Field edits
//! are saved after a short pause; actions run here, on the GM's machine, and
//! only their outcome goes to the server.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use eframe::egui::{self, CornerRadius, Frame, Margin, Rect, RichText, Stroke, Ui, vec2};

use crate::api::{Character, ChatAction, ChatMessage};
use crate::i18n::{Key, Lang, tr};
use crate::live::Player;
use crate::system::dice::DiceSource;
use crate::system::engine::{Engine, Values};
use crate::system::package::{FieldType, Manifest, Value};
use crate::theme::{color, family, size};
use crate::ui::play::{self, HostAction, HostView, Link, LiveState};
use crate::ui::sheet::{self, caption};
use crate::ui::systems::SystemsView;
use crate::ui::widgets;

/// Pause after the last edit before a character is saved.
const SAVE_DELAY: Duration = Duration::from_millis(700);
pub const PANEL_WIDTH: f32 = 420.0;
pub const CHAT_HEIGHT: f32 = 260.0;
/// The field that names a character, if a package has it.
const NAME_FIELD: &str = "name";
const MAX_NAME: usize = 100;

/// What the panel asks the app to send to the server.
#[derive(Debug, Clone, PartialEq)]
pub enum TableAction {
    SetSystem(String),
    Create {
        name: String,
        values: Values,
    },
    Delete(String),
    /// Give a character to a participant; `None` gives it back to the GM.
    SetOwner {
        id: String,
        player_id: Option<String>,
    },
    Post(ChatAction),
    /// Put a token of the character on the scene the GM looks at.
    PlaceToken {
        name: String,
        owner: Option<String>,
        character_id: String,
    },
}

/// Characters being edited, saved after a short pause. The GM's table and a
/// player's panel both keep one.
#[derive(Debug, Default)]
pub struct Roster {
    pub characters: Vec<Character>,
    pub selected: Option<String>,
    dirty: BTreeSet<String>,
    edited_at: Option<Instant>,
}

impl Roster {
    /// The whole list from the server. Unsaved edits are kept; a character
    /// edited here but gone from the list is dropped with its edits.
    pub fn loaded(&mut self, characters: Vec<Character>) {
        let mut edited: Vec<Character> = std::mem::take(&mut self.characters)
            .into_iter()
            .filter(|c| self.dirty.contains(&c.id))
            .collect();
        self.characters = characters;
        for mine in edited.drain(..) {
            if let Some(c) = self.characters.iter_mut().find(|c| c.id == mine.id) {
                c.name = mine.name;
                c.values = mine.values;
            }
        }
        self.dirty
            .retain(|id| self.characters.iter().any(|c| &c.id == id));
        if self.dirty.is_empty() {
            self.edited_at = None;
        }
        if !self
            .selected
            .as_ref()
            .is_some_and(|id| self.characters.iter().any(|c| &c.id == id))
        {
            self.selected = self.characters.first().map(|c| c.id.clone());
        }
    }

    /// A character the server stored; a new one becomes selected.
    pub fn saved(&mut self, character: Character) {
        self.merge(character, true);
    }

    /// A character the server stored. Local edits made since win, but what
    /// only the server knows is taken. A new character is selected when
    /// `select_new` or when nothing is.
    pub fn merge(&mut self, character: Character, select_new: bool) {
        if self.dirty.contains(&character.id) {
            if let Some(c) = self.characters.iter_mut().find(|c| c.id == character.id) {
                c.computed = character.computed;
                c.owner_player_id = character.owner_player_id;
                c.updated_at = character.updated_at;
            }
            return;
        }
        match self.characters.iter_mut().find(|c| c.id == character.id) {
            Some(c) => *c = character,
            None => {
                if select_new || self.selected.is_none() {
                    self.selected = Some(character.id.clone());
                }
                self.characters.push(character);
            }
        }
    }

    pub fn deleted(&mut self, id: &str) {
        self.characters.retain(|c| c.id != id);
        self.dirty.remove(id);
        if self.selected.as_deref() == Some(id) {
            self.selected = self.characters.first().map(|c| c.id.clone());
        }
    }

    pub fn selected(&self) -> Option<&Character> {
        let id = self.selected.as_deref()?;
        self.characters.iter().find(|c| c.id == id)
    }

    pub fn selected_mut(&mut self) -> Option<&mut Character> {
        let id = self.selected.as_deref()?;
        self.characters.iter_mut().find(|c| c.id == id)
    }

    /// Marks the selected character as edited and keeps its name in step
    /// with the `name` field of the sheet.
    pub fn edited(&mut self) {
        let Some(c) = self.selected_mut() else { return };
        if let Some(Value::Text(name)) = c.values.get(NAME_FIELD)
            && let Some(name) = valid_name(name)
        {
            c.name = name;
        }
        let id = c.id.clone();
        self.dirty.insert(id);
        self.edited_at = Some(Instant::now());
    }

    /// Characters to save now: all edited ones once the pause is over, or at
    /// once with `force` (leaving the table).
    pub fn due_saves(&mut self, force: bool) -> Vec<Character> {
        let due = self
            .edited_at
            .is_some_and(|t| force || t.elapsed() >= SAVE_DELAY);
        if !due {
            return Vec::new();
        }
        self.edited_at = None;
        let dirty = std::mem::take(&mut self.dirty);
        self.characters
            .iter()
            .filter(|c| dirty.contains(&c.id))
            .cloned()
            .collect()
    }

    /// How long until the next save is due, to wake the UI for it.
    pub fn save_wait(&self) -> Option<Duration> {
        self.edited_at
            .map(|t| SAVE_DELAY.saturating_sub(t.elapsed()))
    }
}

/// State of the table of one campaign.
pub struct Table {
    pub campaign_id: String,
    pub system_id: Option<String>,
    pub roster: Roster,
    pub chat: Vec<ChatMessage>,
    pub loading: bool,
    /// The last error, shown until the next one or a success.
    pub notice: Option<String>,
    new_name: String,
    confirm_delete: bool,
}

impl Table {
    pub fn new(campaign_id: String, system_id: Option<String>) -> Self {
        Self {
            campaign_id,
            system_id,
            roster: Roster::default(),
            chat: Vec::new(),
            loading: true,
            notice: None,
            new_name: String::new(),
            confirm_delete: false,
        }
    }

    pub fn loaded(&mut self, characters: Vec<Character>, chat: Vec<ChatMessage>) {
        self.roster.loaded(characters);
        self.chat = chat;
        self.loading = false;
    }

    pub fn posted(&mut self, message: ChatMessage) {
        self.notice = None;
        play::push_chat(&mut self.chat, message);
    }

    /// Runs an action of the selected character. Changed fields are applied
    /// and saved; the outcome is returned for the chat.
    pub fn run(
        &mut self,
        engine: &Engine,
        action_id: &str,
        label: &str,
        dice: &mut dyn DiceSource,
    ) -> Result<ChatAction, String> {
        let Some(c) = self.roster.selected_mut() else {
            return Err("no character".to_owned());
        };
        let outcome = engine.run(action_id, &c.values, dice)?;
        let changed = !outcome.changes.is_empty();
        c.values.extend(outcome.changes);
        let action = ChatAction {
            system_id: c.system_id.clone(),
            action_id: action_id.to_owned(),
            label: label.to_owned(),
            character: c.name.clone(),
            lines: outcome.say,
            rolls: outcome.rolls,
        };
        if changed {
            self.roster.edited();
        }
        Ok(action)
    }
}

/// Starting values of a new character: its name goes into the `name` field
/// when the package has a text field with that id.
pub fn new_values(manifest: Option<&Manifest>, name: &str) -> Values {
    let mut values = Values::new();
    let has_name = manifest
        .and_then(|m| m.field(NAME_FIELD))
        .is_some_and(|f| f.kind == FieldType::Text && !f.is_computed());
    if has_name {
        values.insert(NAME_FIELD.to_owned(), Value::Text(name.to_owned()));
    }
    values
}

pub fn valid_name(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty() && name.chars().count() <= MAX_NAME).then(|| name.to_owned())
}

/// Draws the panel along the right edge of `area`.
/// What the panel asked for this frame.
#[derive(Debug, Default)]
pub struct PanelOut {
    pub table: Option<TableAction>,
    pub host: Option<HostAction>,
}

pub fn show(
    ui: &mut Ui,
    lang: Lang,
    table: &mut Table,
    systems: &SystemsView,
    area: Rect,
    host: &mut HostView,
    mut live: Option<&mut LiveState>,
) -> PanelOut {
    let rect = Rect::from_min_max(
        egui::pos2(
            area.right() - size::GUTTER - PANEL_WIDTH,
            area.top() + size::GUTTER,
        ),
        egui::pos2(area.right() - size::GUTTER, area.bottom() - size::GUTTER),
    );
    let mut out = PanelOut::default();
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
                egui::pos2(inner.left(), inner.bottom() - CHAT_HEIGHT),
                inner.max,
            );
            let top_rect =
                Rect::from_min_max(inner.min, egui::pos2(inner.right(), chat_rect.top() - 12.0));
            let mut top = ui.new_child(egui::UiBuilder::new().max_rect(top_rect));
            top.set_clip_rect(top_rect.intersect(ui.clip_rect()));
            out.host = play::host_card(&mut top, lang, host, &table.campaign_id, live.as_deref());
            top.add_space(10.0);
            let players: Vec<Player> = live
                .as_deref()
                .map(|l| {
                    l.players
                        .iter()
                        .filter(|p| p.role != "gm")
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            let hosted_here = host
                .hosting
                .as_ref()
                .is_some_and(|h| h.campaign_id == table.campaign_id);
            let can_place = hosted_here
                && live
                    .as_deref()
                    .is_some_and(|l| l.link == Link::Online && l.map.scene.is_some());
            out.table = characters(&mut top, lang, table, systems, &players, can_place);
            let mut chat_ui = ui.new_child(egui::UiBuilder::new().max_rect(chat_rect));
            let names = live.as_ref().map(|l| l.names()).unwrap_or_default();
            let input = live
                .as_deref_mut()
                .filter(|l| l.link == Link::Online)
                .map(|l| &mut l.input);
            if chat(&mut chat_ui, lang, &table.chat, &names, input)
                && let Some(l) = live
            {
                l.send_input();
            }
        });
    if let Some(wait) = table.roster.save_wait() {
        ui.ctx().request_repaint_after(wait);
    }
    out
}

fn characters(
    ui: &mut Ui,
    lang: Lang,
    table: &mut Table,
    systems: &SystemsView,
    players: &[Player],
    can_place: bool,
) -> Option<TableAction> {
    let mut out = None;

    // The campaign's system.
    ui.horizontal(|ui| {
        ui.label(caption(tr(lang, Key::TableSystem)));
        let choices = systems.choices();
        let current = table
            .system_id
            .as_deref()
            .map(|id| {
                choices
                    .iter()
                    .find(|(c, _)| c == id)
                    .map_or(id.to_owned(), |(_, name)| name.clone())
            })
            .unwrap_or_else(|| tr(lang, Key::TableSystemNone).to_owned());
        egui::ComboBox::from_id_salt("table_system")
            .selected_text(current)
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for (id, name) in &choices {
                    let selected = table.system_id.as_deref() == Some(id.as_str());
                    if ui.selectable_label(selected, name).clicked() && !selected {
                        out = Some(TableAction::SetSystem(id.clone()));
                    }
                }
            });
    });
    if let Some(notice) = &table.notice {
        ui.label(RichText::new(notice).small().color(color::DANGER));
    }
    ui.add_space(8.0);

    // The list and a field for a new character.
    ui.label(caption(tr(lang, Key::TableCharacters)));
    let mut select = None;
    ui.horizontal_wrapped(|ui| {
        for c in &table.roster.characters {
            let active = table.roster.selected.as_deref() == Some(c.id.as_str());
            if widgets::bar_toggle(ui, &c.name, active).clicked() {
                select = Some(c.id.clone());
            }
        }
    });
    if let Some(id) = select {
        table.roster.selected = Some(id);
        table.confirm_delete = false;
    }
    let engine = table.system_id.as_deref().and_then(|id| systems.engine(id));
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 30.0),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let can = engine.is_some() && !table.loading;
            let name = valid_name(&table.new_name);
            let button = ui.add_enabled(
                can && name.is_some(),
                egui::Button::new(tr(lang, Key::Create)),
            );
            let edit = egui::TextEdit::singleline(&mut table.new_name)
                .hint_text(tr(lang, Key::TableCharacterName))
                .desired_width(ui.available_width())
                .margin(Margin::symmetric(8, 5));
            let field = ui.add_enabled(can, edit);
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if let Some(name) = name
                && can
                && (button.clicked() || enter)
            {
                out = Some(TableAction::Create {
                    values: new_values(engine.map(|e| &e.package().manifest), &name),
                    name,
                });
                table.new_name.clear();
            }
        },
    );
    ui.add_space(10.0);

    if table.loading {
        return out;
    }
    if table.system_id.is_none() && table.roster.characters.is_empty() {
        hint(ui, tr(lang, Key::TablePickSystem));
        return out;
    }
    let Some(character) = table.roster.selected() else {
        hint(ui, tr(lang, Key::TableNoCharacters));
        return out;
    };
    let Some(engine) = systems.engine(&character.system_id) else {
        hint(
            ui,
            &format!(
                "{} {}",
                tr(lang, Key::TableSystemMissing),
                character.system_id
            ),
        );
        return out;
    };

    // The sheet of the selected character.
    let id = character.id.clone();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(&character.name)
                .size(16.0)
                .color(color::TEXT)
                .family(egui::FontFamily::Name(family::MEDIUM.into())),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let key = if table.confirm_delete {
                Key::TableDeleteConfirm
            } else {
                Key::TableDelete
            };
            let text = RichText::new(tr(lang, key))
                .small()
                .color(if table.confirm_delete {
                    color::DANGER
                } else {
                    color::TEXT_MUTED
                });
            if ui.add(egui::Button::new(text).frame(false)).clicked() {
                if table.confirm_delete {
                    out = Some(TableAction::Delete(id.clone()));
                }
                table.confirm_delete = !table.confirm_delete;
            }
            if can_place && ui.button(tr(lang, Key::TablePlaceToken)).clicked() {
                out = Some(TableAction::PlaceToken {
                    name: character.name.clone(),
                    owner: character.owner_player_id.clone(),
                    character_id: character.id.clone(),
                });
            }
        });
    });
    if let Some(action) = owner_row(ui, lang, character, players) {
        out = Some(action);
    }
    ui.add_space(6.0);
    let mut event = sheet::SheetEvent::default();
    egui::ScrollArea::vertical()
        .id_salt("table_sheet")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if let Some(c) = table.roster.selected_mut() {
                event = sheet::sections(ui, lang, engine, &mut c.values, &id);
            }
        });
    if event.changed {
        table.roster.edited();
    }
    if let Some((action_id, label)) = event.action {
        match table.run(
            engine,
            &action_id,
            &label,
            &mut crate::system::dice::RandomDice,
        ) {
            Ok(action) => out = Some(TableAction::Post(action)),
            Err(message) => table.notice = Some(format!("{label}: {message}")),
        }
    }
    out
}

/// Whose the character is: the GM's or a participant's. Shown while the
/// game is open to players, or when the character already has an owner.
fn owner_row(
    ui: &mut Ui,
    lang: Lang,
    character: &Character,
    players: &[Player],
) -> Option<TableAction> {
    if players.is_empty() && character.owner_player_id.is_none() {
        return None;
    }
    let mut out = None;
    let none = tr(lang, Key::TableOwnerNone);
    let current = match &character.owner_player_id {
        None => none.to_owned(),
        Some(id) => players
            .iter()
            .find(|p| &p.id == id)
            .map_or_else(|| "…".to_owned(), |p| p.display_name.clone()),
    };
    ui.horizontal(|ui| {
        ui.label(caption(tr(lang, Key::TableOwner)));
        egui::ComboBox::from_id_salt(("table_owner", &character.id))
            .selected_text(current)
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                let mut pick = |ui: &mut Ui, id: Option<&String>, name: &str| {
                    let selected = character.owner_player_id.as_ref() == id;
                    if ui.selectable_label(selected, name).clicked() && !selected {
                        out = Some(TableAction::SetOwner {
                            id: character.id.clone(),
                            player_id: id.cloned(),
                        });
                    }
                };
                pick(ui, None, none);
                for p in players {
                    pick(ui, Some(&p.id), &p.display_name);
                }
            });
    });
    out
}

fn hint(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(color::TEXT_MUTED)).wrap());
}

/// The chat card; with `input`, a line to type in at the bottom. Returns
/// whether the line was sent (Enter).
pub fn chat(
    ui: &mut Ui,
    lang: Lang,
    messages: &[ChatMessage],
    names: &BTreeMap<String, String>,
    input: Option<&mut String>,
) -> bool {
    let mut sent = false;
    Frame::NONE
        .fill(color::CARD)
        .stroke(Stroke::new(1.0, color::BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.label(caption(tr(lang, Key::TableChat)));
            if let Some(line) = input {
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    let edit = ui.add(
                        egui::TextEdit::singleline(line)
                            .hint_text(tr(lang, Key::ChatInputHint))
                            .desired_width(f32::INFINITY)
                            .margin(Margin::symmetric(8, 6)),
                    );
                    if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        sent = !line.trim().is_empty();
                        edit.request_focus();
                    }
                    ui.add_space(6.0);
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        messages_list(ui, lang, messages, names);
                    });
                });
            } else {
                messages_list(ui, lang, messages, names);
            }
        });
    sent
}

fn messages_list(
    ui: &mut Ui,
    lang: Lang,
    messages: &[ChatMessage],
    names: &BTreeMap<String, String>,
) {
    if messages.is_empty() {
        hint(ui, tr(lang, Key::TableChatEmpty));
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt("table_chat")
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
            for m in messages {
                let author = m
                    .author_player_id
                    .as_ref()
                    .and_then(|id| names.get(id))
                    .map(String::as_str);
                message(ui, m, author);
                ui.add_space(6.0);
            }
        });
}

fn message(ui: &mut Ui, m: &ChatMessage, author: Option<&str>) {
    let strong = |text: String| {
        RichText::new(text)
            .color(color::TEXT)
            .family(egui::FontFamily::Name(family::MEDIUM.into()))
    };
    if let Some(a) = &m.action {
        let title = if a.character.is_empty() {
            a.label.clone()
        } else {
            format!("{} · {}", a.character, a.label)
        };
        ui.add(egui::Label::new(strong(title)).wrap());
        for line in &a.lines {
            sheet::log_line(ui, line, false);
        }
        for roll in &a.rolls {
            sheet::log_line(ui, &sheet::roll_line(roll), false);
        }
    } else if let Some(r) = &m.roll {
        let label = if r.label.is_empty() {
            &r.formula
        } else {
            &r.label
        };
        let total = r
            .result
            .as_ref()
            .map_or_else(|| "?".to_owned(), |x| x.total.to_string());
        let who = author.map(|a| format!("{a}: ")).unwrap_or_default();
        sheet::log_line(ui, &format!("🎲 {who}{label} = {total}"), false);
    } else if let Some(h) = &m.handout {
        ui.add(egui::Label::new(strong(format!("📜 {}", h.title))).wrap());
    } else if let Some(text) = &m.text {
        let c = if m.kind == "system" {
            color::TEXT_MUTED
        } else {
            color::TEXT
        };
        let mut job = egui::text::LayoutJob::default();
        if let Some(a) = author {
            RichText::new(format!("{a}: "))
                .color(color::TEXT)
                .family(egui::FontFamily::Name(family::MEDIUM.into()))
                .append_to(
                    &mut job,
                    ui.style(),
                    egui::FontSelection::Default,
                    egui::Align::Min,
                );
        }
        RichText::new(text).color(c).append_to(
            &mut job,
            ui.style(),
            egui::FontSelection::Default,
            egui::Align::Min,
        );
        ui.add(egui::Label::new(job).wrap());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::dice::ScriptedDice;
    use crate::system::package::Package;
    use crate::system::template;

    fn example() -> Engine {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("ttrpg-core-table-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        template::install_example_if_empty(&root).unwrap();
        let engine = Engine::new(Package::load(&root.join("example")).unwrap()).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        engine
    }

    fn table_with(values: Values) -> Table {
        let mut t = Table::new("c1".into(), Some("example".into()));
        t.loaded(
            vec![Character {
                id: "ch1".into(),
                system_id: "example".into(),
                name: "Ия".into(),
                values,
                ..Character::default()
            }],
            Vec::new(),
        );
        t
    }

    #[test]
    fn new_characters_get_their_name_field() {
        let engine = example();
        let values = new_values(Some(&engine.package().manifest), "Ия");
        assert_eq!(values["name"], Value::Text("Ия".into()));
        assert!(new_values(None, "Ия").is_empty());
    }

    #[test]
    fn edits_rename_and_save_after_a_pause() {
        let mut t = table_with(Values::new());
        t.roster
            .selected_mut()
            .unwrap()
            .values
            .insert("name".into(), Value::Text("  Арн ".into()));
        t.roster.edited();
        assert_eq!(t.roster.characters[0].name, "Арн");
        assert!(t.roster.due_saves(false).is_empty());
        let saved = t.roster.due_saves(true);
        assert_eq!(saved.len(), 1);
        assert!(t.roster.due_saves(true).is_empty());

        // An empty name field keeps the old name.
        t.roster
            .selected_mut()
            .unwrap()
            .values
            .insert("name".into(), Value::Text(" ".into()));
        t.roster.edited();
        assert_eq!(t.roster.characters[0].name, "Арн");
    }

    #[test]
    fn manifest_shows_values_without_scripts() {
        let engine = example();
        let m = &engine.package().manifest;
        let inputs = Values::from([("body".into(), Value::Number(4.0))]);
        let computed = Values::from([("hp_max".into(), Value::Number(18.0))]);
        let shown = m.shown_values(&inputs, &computed);
        assert_eq!(shown["body"], Value::Number(4.0));
        assert_eq!(shown["agility"], Value::Number(2.0));
        assert_eq!(shown["hp_max"], Value::Number(18.0));
        // A computed field nobody reported yet shows its zero.
        assert_eq!(shown["defense"], Value::Number(0.0));
        let all = engine.evaluate(&inputs).unwrap();
        let only = m.computed_of(&all);
        assert_eq!(only.len(), 2);
        assert_eq!(only["hp_max"], Value::Number(18.0));
    }

    #[test]
    fn merge_keeps_edits_but_takes_server_fields() {
        let mut t = table_with(Values::new());
        t.roster
            .selected_mut()
            .unwrap()
            .values
            .insert("body".into(), Value::Number(4.0));
        t.roster.edited();
        let mut echo = t.roster.characters[0].clone();
        echo.values = Values::new();
        echo.computed = Values::from([("hp_max".into(), Value::Number(18.0))]);
        echo.owner_player_id = Some("p1".into());
        t.roster.merge(echo, false);
        let c = &t.roster.characters[0];
        assert_eq!(c.values["body"], Value::Number(4.0));
        assert_eq!(c.owner_player_id.as_deref(), Some("p1"));
        assert_eq!(c.computed["hp_max"], Value::Number(18.0));

        // A new full list keeps the unsaved edit too.
        let mut fresh = t.roster.characters[0].clone();
        fresh.values = Values::new();
        t.roster.loaded(vec![fresh]);
        assert_eq!(t.roster.characters[0].values["body"], Value::Number(4.0));
        assert_eq!(t.roster.due_saves(true).len(), 1);

        // Someone else's new character does not take the selection.
        t.roster.merge(
            Character {
                id: "ch2".into(),
                ..Character::default()
            },
            false,
        );
        assert_eq!(t.roster.selected.as_deref(), Some("ch1"));
    }

    #[test]
    fn server_echo_does_not_undo_newer_edits() {
        let mut t = table_with(Values::new());
        let stale = t.roster.characters[0].clone();
        t.roster
            .selected_mut()
            .unwrap()
            .values
            .insert("body".into(), Value::Number(4.0));
        t.roster.edited();
        t.roster.saved(stale);
        assert_eq!(t.roster.characters[0].values["body"], Value::Number(4.0));
    }

    #[test]
    fn actions_apply_changes_and_describe_the_roll() {
        let engine = example();
        let mut t = table_with(Values::from([("hp".into(), Value::Number(3.0))]));
        let action = t
            .run(&engine, "rest", "Отдых", &mut ScriptedDice::new(vec![]))
            .unwrap();
        assert_eq!(t.roster.characters[0].values["hp"], Value::Number(14.0));
        assert_eq!(action.character, "Ия");
        assert_eq!(action.system_id, "example");
        assert_eq!(t.roster.due_saves(true).len(), 1);

        let action = t
            .run(
                &engine,
                "attack",
                "Удар",
                &mut ScriptedDice::new(vec![10, 3]),
            )
            .unwrap();
        assert_eq!(action.rolls.len(), 2);
        assert!(t.roster.due_saves(true).is_empty());
        assert!(
            t.run(&engine, "nope", "?", &mut ScriptedDice::new(vec![]))
                .is_err()
        );
    }
}
