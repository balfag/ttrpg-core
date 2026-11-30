//! The initiative tracker: a card at the top right of the map while the
//! scene players see is shown. The GM runs the fight; a player sees the
//! order, rolls or types their own initiative and ends their turn.

use eframe::egui::{self, Align2, CornerRadius, FontId, Margin, Rect, RichText, Sense, Ui, vec2};

use crate::i18n::{Key, Lang, tr};
use crate::map::{Combat, Combatant, Scene};
use crate::system::engine::INITIATIVE_RANGE;
use crate::theme::{color, size};
use crate::ui::play::{Link, LiveState};
use crate::ui::sheet::caption;
use crate::ui::widgets;

const ROW_HEIGHT: f32 = 26.0;

/// What the tracker card keeps between frames.
#[derive(Debug, Default)]
pub struct TrackerView {
    /// The combatant whose controls are open.
    picked: Option<String>,
    /// The initiative typed for `picked`: combatant id, the stored value the
    /// text started from, and the text.
    value: Option<(String, Option<i32>, String)>,
    confirm_end: bool,
}

/// Who may roll or set a combatant's initiative here.
fn controls(c: &Combatant, scene: &Scene, me: Option<&String>, gm: bool) -> bool {
    gm || me.is_some_and(|me| {
        scene
            .token(&c.token_id)
            .is_some_and(|t| t.owners.contains(me))
    })
}

/// Parses a typed initiative: empty clears it, otherwise a whole number in range.
pub fn parse_value(text: &str) -> Option<Option<i32>> {
    let text = text.trim();
    if text.is_empty() {
        return Some(None);
    }
    let n: i32 = text.parse().ok()?;
    INITIATIVE_RANGE.contains(&n).then_some(Some(n))
}

/// Asks for a combatant's initiative. The GM's client rolls it itself (the
/// app does it with the game system, see `play::roll_initiative`); a player
/// asks the GM's rules for a token that stands for one of their characters
/// (if the rules are not up, the player is told so), and the server's 1d20
/// otherwise.
pub fn roll(state: &mut LiveState, scene: &Scene, c: &Combatant, gm: bool) {
    if gm {
        state.initiative_rolls.push(c.id.clone());
        return;
    }
    let character = scene
        .token(&c.token_id)
        .and_then(|t| t.character_id.clone())
        .filter(|id| state.roster.characters.iter().any(|x| &x.id == id));
    match character {
        Some(id) => state.live.roll_initiative_by_rules(&id, &c.id),
        None => state.live.roll_initiative(std::slice::from_ref(&c.id)),
    }
}

/// Draws the tracker for the active scene shown; `selected` is the GM's
/// selected token, which a picked row selects too.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    lang: Lang,
    view: &mut TrackerView,
    state: &mut LiveState,
    free: Rect,
    scene: &Scene,
    gm: bool,
    selected: &mut Option<String>,
) {
    let combat = state.map.combat().cloned();
    if combat.is_none() && !gm {
        return;
    }
    let width = crate::ui::map::PANEL_WIDTH;
    let top_left = egui::pos2(
        free.right() - size::GUTTER - width,
        free.top() + size::GUTTER,
    );
    crate::ui::map::floating(ui, "combat_tracker", top_left, |ui| {
        let Some(combat) = combat else {
            ui.label(caption(tr(lang, Key::CombatTitle)));
            ui.add_space(6.0);
            let online = state.link == Link::Online;
            if ui
                .add_enabled(online, widgets::primary_button(tr(lang, Key::CombatStart)))
                .clicked()
            {
                state.live.start_combat(&scene.id);
            }
            return;
        };
        tracker(ui, lang, view, state, scene, &combat, gm, selected);
    });
}

#[allow(clippy::too_many_arguments)]
fn tracker(
    ui: &mut Ui,
    lang: Lang,
    view: &mut TrackerView,
    state: &mut LiveState,
    scene: &Scene,
    combat: &Combat,
    gm: bool,
    selected: &mut Option<String>,
) {
    let online = state.link == Link::Online;
    let me = state.me.clone();
    ui.horizontal(|ui| {
        ui.label(caption(tr(lang, Key::CombatTitle)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{} {}", tr(lang, Key::CombatRound), combat.round))
                    .small()
                    .color(color::TEXT_MUTED),
            );
        });
    });
    ui.add_space(4.0);
    if view
        .picked
        .as_ref()
        .is_some_and(|id| !combat.combatants.iter().any(|c| &c.id == id))
    {
        view.picked = None;
    }

    if combat.combatants.is_empty() {
        ui.add(
            egui::Label::new(
                RichText::new(tr(lang, Key::CombatEmpty))
                    .small()
                    .color(color::TEXT_MUTED),
            )
            .wrap(),
        );
    }
    let turn = combat.turn_combatant_id.as_deref();
    for c in &combat.combatants {
        let mine = controls(c, scene, me.as_ref(), gm);
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
        let picked = view.picked.as_deref() == Some(c.id.as_str());
        let fill = if Some(c.id.as_str()) == turn {
            Some(color::BORDER_STRONG)
        } else if picked || (mine && response.hovered()) {
            Some(color::HOVER)
        } else {
            None
        };
        if let Some(fill) = fill {
            ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
        }
        if Some(c.id.as_str()) == turn {
            ui.painter().rect_filled(
                Rect::from_min_size(rect.min + vec2(0.0, 5.0), vec2(3.0, ROW_HEIGHT - 10.0)),
                CornerRadius::same(2),
                color::SUCCESS,
            );
        }
        let value = c
            .initiative
            .map_or_else(|| "—".to_owned(), |n| n.to_string());
        ui.painter().text(
            rect.left_center() + vec2(34.0, 0.0),
            Align2::RIGHT_CENTER,
            value,
            FontId::monospace(13.0),
            color::TEXT,
        );
        let mut name = if c.name.is_empty() {
            tr(lang, Key::CombatUnknown).to_owned()
        } else {
            c.name.clone()
        };
        if c.hidden {
            name = format!("{name} · {}", tr(lang, Key::CombatHidden));
        }
        let name_color = if c.hidden {
            color::TEXT_MUTED
        } else {
            color::TEXT
        };
        let name_rect = Rect::from_min_max(rect.min + vec2(44.0, 0.0), rect.max - vec2(6.0, 0.0));
        let galley = ui.painter().layout(
            name,
            FontId::proportional(13.0),
            name_color,
            name_rect.width(),
        );
        let at = egui::pos2(name_rect.left(), rect.center().y - galley.size().y / 2.0);
        ui.painter()
            .with_clip_rect(name_rect)
            .galley(at, galley, name_color);
        if mine && response.clicked() {
            if picked {
                view.picked = None;
            } else {
                view.picked = Some(c.id.clone());
                view.value = None;
                if gm {
                    *selected = Some(c.token_id.clone());
                }
            }
        }
        if mine {
            response.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
    }

    if let Some(c) = view
        .picked
        .as_ref()
        .and_then(|id| combat.combatants.iter().find(|c| &c.id == id))
        .cloned()
    {
        ui.add_space(6.0);
        picked_controls(ui, lang, view, state, scene, &c, gm, online);
    }

    ui.add_space(8.0);
    let my_turn = combat
        .turn()
        .is_some_and(|c| controls(c, scene, me.as_ref(), false));
    if gm {
        gm_controls(ui, lang, view, state, scene, combat, online, selected);
    } else if my_turn {
        ui.label(
            RichText::new(tr(lang, Key::CombatYourTurn))
                .small()
                .color(color::SUCCESS),
        );
        if ui
            .add_enabled(
                online,
                widgets::primary_button(tr(lang, Key::CombatEndTurn)),
            )
            .clicked()
        {
            state.live.next_turn(&scene.id);
        }
    }
}

/// The picked combatant: its initiative, a roll and, for the GM, hiding and
/// removing it.
#[allow(clippy::too_many_arguments)]
fn picked_controls(
    ui: &mut Ui,
    lang: Lang,
    view: &mut TrackerView,
    state: &mut LiveState,
    scene: &Scene,
    c: &Combatant,
    gm: bool,
    online: bool,
) {
    ui.horizontal(|ui| {
        let shown = |n: Option<i32>| n.map(|n| n.to_string()).unwrap_or_default();
        let id = ui.make_persistent_id(("combat_value", &c.id));
        let typing = ui.memory(|m| m.has_focus(id));
        let entry = view
            .value
            .get_or_insert_with(|| (c.id.clone(), c.initiative, shown(c.initiative)));
        // Another combatant, or the stored value changed (a roll, someone
        // else's edit) while the field is not in use: show the stored one.
        if entry.0 != c.id || (entry.1 != c.initiative && !typing) {
            *entry = (c.id.clone(), c.initiative, shown(c.initiative));
        }
        let field = ui.add_enabled(
            online,
            egui::TextEdit::singleline(&mut entry.2)
                .id(id)
                .hint_text("—")
                .desired_width(44.0)
                .margin(Margin::symmetric(6, 4)),
        );
        if field.lost_focus() {
            match parse_value(&entry.2) {
                Some(v) if v != c.initiative => state.live.set_initiative(&c.id, v),
                _ => entry.2 = shown(c.initiative),
            }
        }
        if ui
            .add_enabled(online, egui::Button::new(tr(lang, Key::CombatRoll)))
            .on_hover_text(tr(lang, Key::CombatRollHint))
            .clicked()
        {
            roll(state, scene, c, gm);
        }
        if gm {
            let hide = if c.hidden {
                Key::CombatShow
            } else {
                Key::CombatHide
            };
            if ui
                .add_enabled(online, egui::Button::new(tr(lang, hide)))
                .clicked()
            {
                state.live.hide_combatant(&c.id, !c.hidden);
            }
            if ui
                .add_enabled(online, egui::Button::new(tr(lang, Key::CombatRemove)))
                .clicked()
            {
                state.live.remove_combatant(&c.id);
                view.picked = None;
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn gm_controls(
    ui: &mut Ui,
    lang: Lang,
    view: &mut TrackerView,
    state: &mut LiveState,
    scene: &Scene,
    combat: &Combat,
    online: bool,
    selected: &Option<String>,
) {
    let has = !combat.combatants.is_empty();
    ui.horizontal(|ui| {
        if ui
            .add_enabled(online && has, egui::Button::new(tr(lang, Key::CombatPrev)))
            .clicked()
        {
            state.live.prev_turn(&scene.id);
        }
        if ui
            .add_enabled(
                online && has,
                widgets::primary_button(tr(lang, Key::CombatNext)),
            )
            .clicked()
        {
            state.live.next_turn(&scene.id);
        }
    });
    ui.add_space(4.0);
    let free_selected = selected
        .as_ref()
        .filter(|id| scene.token(id).is_some() && !combat.has_token(id));
    let left: Vec<String> = scene
        .tokens
        .iter()
        .filter(|t| t.layer == "tokens" && !combat.has_token(&t.id))
        .map(|t| t.id.clone())
        .collect();
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(
                online && free_selected.is_some(),
                egui::Button::new(tr(lang, Key::CombatAddSelected)),
            )
            .clicked()
            && let Some(id) = free_selected
        {
            state
                .live
                .add_combatants(&scene.id, std::slice::from_ref(id));
        }
        if ui
            .add_enabled(
                online && !left.is_empty(),
                egui::Button::new(tr(lang, Key::CombatAddAll)),
            )
            .on_hover_text(tr(lang, Key::CombatAddAllHint))
            .clicked()
        {
            for chunk in left.chunks(50) {
                state.live.add_combatants(&scene.id, chunk);
            }
        }
        let npcs: Vec<String> = combat
            .combatants
            .iter()
            .filter(|c| c.initiative.is_none())
            .filter(|c| scene.token(&c.token_id).is_none_or(|t| t.owners.is_empty()))
            .map(|c| c.id.clone())
            .collect();
        if ui
            .add_enabled(
                online && !npcs.is_empty(),
                egui::Button::new(tr(lang, Key::CombatRollGm)),
            )
            .on_hover_text(tr(lang, Key::CombatRollGmHint))
            .clicked()
        {
            state.initiative_rolls.extend(npcs);
        }
    });
    ui.add_space(4.0);
    let end = if view.confirm_end {
        Key::CombatEndSure
    } else {
        Key::CombatEnd
    };
    let button = egui::Button::new(RichText::new(tr(lang, end)).color(color::DANGER)).frame(false);
    let resp = ui.add_enabled(online, button);
    if resp.clicked() {
        if view.confirm_end {
            state.live.end_combat(&scene.id);
            view.picked = None;
        }
        view.confirm_end = !view.confirm_end;
    }
    if !resp.hovered() && !resp.clicked() && view.confirm_end && ui.input(|i| i.pointer.any_click())
    {
        view.confirm_end = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_initiative_is_a_whole_number_in_range_or_empty() {
        assert_eq!(parse_value(" 17 "), Some(Some(17)));
        assert_eq!(parse_value("-3"), Some(Some(-3)));
        assert_eq!(parse_value(""), Some(None));
        assert_eq!(parse_value("100"), None);
        assert_eq!(parse_value("1.5"), None);
        assert_eq!(parse_value("x"), None);
    }
}
