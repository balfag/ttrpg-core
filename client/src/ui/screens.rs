//! Screens inside the main panel.

use eframe::egui::{self, Rect, Ui, pos2, vec2};

use crate::i18n::{Key, Lang, tr};
use crate::theme::{color, size};
use crate::ui::canvas::Canvas;
use crate::ui::widgets;

/// A campaign as listed on the home screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CampaignSummary {
    pub id: String,
    pub name: String,
    pub system_id: Option<String>,
}

/// What the campaigns screen asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CampaignsAction {
    Open(String),
    CreateNew,
    /// Join another GM's game with an invite.
    Join,
}

/// Where the campaign list comes from.
pub enum CampaignsState<'a> {
    /// The embedded server is starting.
    Starting,
    /// It failed to start; `log` is where the details are.
    Failed {
        log: &'a std::path::Path,
    },
    Ready(&'a [CampaignSummary]),
}

/// Grid of campaign cards with the primary "new" button at the bottom.
pub fn campaigns(ui: &mut Ui, lang: Lang, state: CampaignsState<'_>) -> Option<CampaignsAction> {
    let area = ui.max_rect();
    let list = match state {
        CampaignsState::Starting => {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
            widgets::status(ui, area, tr(lang, Key::StatusStarting), None);
            return None;
        }
        CampaignsState::Failed { log } => {
            let detail = format!("{}: {}", tr(lang, Key::StatusLogHint), log.display());
            widgets::status(ui, area, tr(lang, Key::StatusFailed), Some(&detail));
            return None;
        }
        CampaignsState::Ready(list) => list,
    };

    let mut action = None;
    if list.is_empty() {
        widgets::status(
            ui,
            area,
            tr(lang, Key::CampaignsEmpty),
            Some(tr(lang, Key::CampaignsEmptyHint)),
        );
    } else {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(size::GUTTER, size::GUTTER);
                ui.horizontal_wrapped(|ui| {
                    for campaign in list {
                        if widgets::campaign_card(ui, &campaign.name).clicked() {
                            action = Some(CampaignsAction::Open(campaign.id.clone()));
                        }
                    }
                });
                // Room for the floating button so the last row stays reachable.
                ui.add_space(size::PILL_HEIGHT + size::GUTTER);
            });
    }

    let y = area.bottom() - size::PILL_HEIGHT / 2.0;
    if widgets::pill_button(
        ui,
        pos2(area.center().x - 90.0, y),
        tr(lang, Key::CampaignsNew),
    )
    .clicked()
    {
        action = Some(CampaignsAction::CreateNew);
    }
    if widgets::pill_button(
        ui,
        pos2(area.center().x + 90.0, y),
        tr(lang, Key::CampaignsJoin),
    )
    .clicked()
    {
        action = Some(CampaignsAction::Join);
    }
    action
}

/// State of the "new campaign" dialog.
#[derive(Debug, Default)]
pub struct NewCampaignDialog {
    pub name: String,
    /// The game system; the first usable one until the GM picks another.
    pub system: Option<String>,
    /// Waiting for the server.
    pub busy: bool,
    pub error: Option<Key>,
}

/// What the dialog asks the app to do this frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogAction {
    Submit {
        name: String,
        system_id: Option<String>,
    },
    Close,
}

/// Longest campaign name the server accepts, in characters.
pub const MAX_CAMPAIGN_NAME: usize = 200;

/// Trimmed name if the server would accept it.
pub fn valid_campaign_name(name: &str) -> Option<String> {
    let name = name.trim();
    let len = name.chars().count();
    (1..=MAX_CAMPAIGN_NAME)
        .contains(&len)
        .then(|| name.to_owned())
}

pub fn new_campaign_dialog(
    ctx: &egui::Context,
    lang: Lang,
    dialog: &mut NewCampaignDialog,
    systems: &[(String, String)],
) -> Option<DialogAction> {
    let mut action = None;
    if dialog
        .system
        .as_ref()
        .is_none_or(|id| !systems.iter().any(|(s, _)| s == id))
    {
        dialog.system = systems.first().map(|(id, _)| id.clone());
    }
    let frame = widgets::main_panel_frame().inner_margin(egui::Margin::same(20));
    let modal = egui::Modal::new(egui::Id::unique("new_campaign"))
        .frame(frame)
        .backdrop_color(egui::Color32::from_black_alpha(160))
        .show(ctx, |ui| {
            ui.set_width(360.0);
            ui.label(
                egui::RichText::new(tr(lang, Key::NewCampaignTitle))
                    .heading()
                    .color(color::TEXT),
            );
            ui.add_space(4.0);
            ui.label(egui::RichText::new(tr(lang, Key::NewCampaignName)).color(color::TEXT_MUTED));
            let edit = ui.add_enabled(
                !dialog.busy,
                egui::TextEdit::singleline(&mut dialog.name)
                    .hint_text(tr(lang, Key::NewCampaignHint))
                    .char_limit(MAX_CAMPAIGN_NAME)
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(10, 8)),
            );
            if !edit.has_focus() && !dialog.busy && dialog.name.is_empty() {
                edit.request_focus();
            }
            if edit.changed() {
                dialog.error = None;
            }
            ui.add_space(6.0);
            ui.label(egui::RichText::new(tr(lang, Key::TableSystem)).color(color::TEXT_MUTED));
            let shown = dialog
                .system
                .as_ref()
                .and_then(|id| systems.iter().find(|(s, _)| s == id))
                .map_or_else(
                    || tr(lang, Key::TableSystemNone).to_owned(),
                    |(_, name)| name.clone(),
                );
            ui.add_enabled_ui(!dialog.busy && !systems.is_empty(), |ui| {
                egui::ComboBox::from_id_salt("new_campaign_system")
                    .selected_text(shown)
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for (id, name) in systems {
                            let on = dialog.system.as_deref() == Some(id.as_str());
                            if ui.selectable_label(on, name).clicked() {
                                dialog.system = Some(id.clone());
                            }
                        }
                    });
            });
            ui.label(
                egui::RichText::new(tr(lang, Key::NewCampaignSystemHint))
                    .small()
                    .color(color::TEXT_MUTED),
            );
            if let Some(error) = dialog.error {
                ui.label(egui::RichText::new(tr(lang, error)).color(color::DANGER));
            }
            ui.add_space(6.0);
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let create =
                    ui.add_enabled(!dialog.busy, widgets::primary_button(tr(lang, Key::Create)));
                if (create.clicked() || enter) && !dialog.busy {
                    match valid_campaign_name(&dialog.name) {
                        Some(name) => {
                            action = Some(DialogAction::Submit {
                                name,
                                system_id: dialog.system.clone(),
                            });
                        }
                        None => dialog.error = Some(Key::ErrorCampaignName),
                    }
                }
                if ui
                    .add_enabled(!dialog.busy, egui::Button::new(tr(lang, Key::Cancel)))
                    .clicked()
                {
                    action = Some(DialogAction::Close);
                }
            });
        });
    if modal.should_close() && !dialog.busy && action.is_none() {
        action = Some(DialogAction::Close);
    }
    action
}

/// Settings form; returns the newly chosen language, if any.
pub fn settings(ui: &mut Ui, lang: Lang, data_dir: &std::path::Path) -> Option<Lang> {
    let mut chosen = None;
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(tr(lang, Key::SettingsLanguage)).color(color::TEXT_MUTED));
            ui.horizontal(|ui| {
                for option in Lang::ALL {
                    if widgets::bar_toggle(ui, option.native_name(), option == lang).clicked()
                        && option != lang
                    {
                        chosen = Some(option);
                    }
                }
            });
            ui.add_space(12.0);
            ui.label(
                egui::RichText::new(tr(lang, Key::SettingsDataFolder)).color(color::TEXT_MUTED),
            );
            ui.label(
                egui::RichText::new(data_dir.display().to_string())
                    .monospace()
                    .color(color::TEXT),
            );
        });
    });
    chosen
}

/// What the GM does with a scene: plays it, or builds the map in advance.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Play,
    /// Walls, doors, the background and grid, and notes only the GM sees.
    Build,
}

/// Key that switches the GM between playing and building.
pub const MODE_KEY: egui::Key = egui::Key::B;

/// Tool chosen in the in-game toolbar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Select,
    Ruler,
    Ping,
    Draw,
    Template,
    Fog,
    Wall,
    Door,
    Light,
}

impl Tool {
    /// The tools of a mode; players only play, without the fog.
    pub fn of(mode: Mode, gm: bool) -> Vec<Tool> {
        match mode {
            Mode::Build if gm => vec![
                Tool::Select,
                Tool::Wall,
                Tool::Door,
                Tool::Light,
                Tool::Draw,
                Tool::Template,
            ],
            _ => {
                let mut tools = vec![
                    Tool::Select,
                    Tool::Ruler,
                    Tool::Ping,
                    Tool::Draw,
                    Tool::Template,
                ];
                if gm {
                    tools.push(Tool::Fog);
                }
                tools
            }
        }
    }

    /// Its key, as in Figma where one fits.
    pub fn hotkey(self) -> egui::Key {
        match self {
            Tool::Select => egui::Key::V,
            Tool::Ruler => egui::Key::R,
            Tool::Ping => egui::Key::P,
            Tool::Draw => egui::Key::D,
            Tool::Template => egui::Key::T,
            Tool::Fog => egui::Key::F,
            Tool::Wall => egui::Key::W,
            Tool::Door => egui::Key::O,
            Tool::Light => egui::Key::L,
        }
    }

    fn label(self) -> Key {
        match self {
            Tool::Select => Key::ToolSelect,
            Tool::Ruler => Key::ToolRuler,
            Tool::Ping => Key::ToolPing,
            Tool::Draw => Key::ToolDraw,
            Tool::Template => Key::ToolTemplate,
            Tool::Fog => Key::ToolFog,
            Tool::Wall => Key::ToolWall,
            Tool::Door => Key::ToolDoor,
            Tool::Light => Key::ToolLight,
        }
    }
}

impl Mode {
    fn label(self) -> Key {
        match self {
            Mode::Play => Key::ModePlay,
            Mode::Build => Key::ModeBuild,
        }
    }
}

/// State of the in-game screen.
#[derive(Debug, Default)]
pub struct GameView {
    pub canvas: Canvas,
    pub map: crate::ui::map::MapView,
    pub tool: Tool,
    /// The GM's mode; a player always plays.
    pub mode: Mode,
}

/// Canvas filling the main panel with the tool bar floating at the bottom of
/// `free`, the part of the panel no side panel covers.
/// `live` is the game's live state, `gm` whether this client runs it;
/// without a live game the canvas is empty.
pub fn game(
    ui: &mut Ui,
    lang: Lang,
    view: &mut GameView,
    panel: Rect,
    free: Rect,
    live: Option<&mut crate::ui::play::LiveState>,
    gm: bool,
) {
    if !gm {
        view.mode = Mode::Play;
    }
    // Tool keys, B for the other mode, and Escape back to Select; not
    // while typing. An open menu or picker takes the keys itself.
    let busy = ui.ctx().memory(|m| m.focused().is_some()) || egui::Popup::is_any_open(ui.ctx());
    if !busy && live.is_some() && !view.map.picking() {
        if gm && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, MODE_KEY)) {
            switch_mode(view);
        }
        let tools = Tool::of(view.mode, gm);
        let pressed = ui.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
                return Some(Tool::Select);
            }
            tools
                .iter()
                .copied()
                .find(|t| i.consume_key(egui::Modifiers::NONE, t.hotkey()))
        });
        if pressed == Some(Tool::Select) && view.map.tools.chaining() {
            // Escape ends a wall being laid; the tool stays.
            view.map.tools.reset();
        } else if let Some(t) = pressed {
            if t == Tool::Select && view.tool == Tool::Select {
                view.map.selected = None;
            }
            view.tool = t;
            view.map.tools.reset();
        }
    }
    let tools = Tool::of(view.mode, gm);
    if !tools.contains(&view.tool) {
        view.tool = Tool::Select;
    }
    let mut live = live;
    match live.as_deref_mut() {
        Some(state) => {
            let (tool, mode) = (view.tool, view.mode);
            crate::ui::map::show(ui, lang, &mut view.map, state, panel, free, gm, tool, mode);
        }
        None => {
            view.canvas.show(ui, panel);
            if gm {
                widgets::empty_state(ui, free, tr(lang, Key::MapNeedsGame));
            }
        }
    }

    // Lay the tools out once off-screen to learn their width, then centre the bar.
    let font = egui::TextStyle::Body.resolve(ui.style());
    let modes: &[Mode] = if gm && live.is_some() {
        &[Mode::Play, Mode::Build]
    } else {
        &[]
    };
    let mut labels: Vec<Key> = modes.iter().map(|m| m.label()).collect();
    labels.extend(tools.iter().map(|t| t.label()));
    let content: f32 = labels
        .iter()
        .map(|k| {
            ui.painter()
                .layout_no_wrap(tr(lang, *k).to_owned(), font.clone(), color::TEXT)
                .size()
                .x
                + 20.0
        })
        .sum::<f32>()
        + 2.0 * (labels.len() as f32 - 1.0)
        + if modes.is_empty() { 0.0 } else { MODE_GAP }
        + 12.0;
    // On whole screen pixels, so the toggles inside are too.
    let ppp = ui.ctx().pixels_per_point();
    let pixel = |v: f32| (v * ppp).round() / ppp;
    let width = pixel(content.max(size::TOOLBAR_MIN_WIDTH));
    let bar = Rect::from_min_size(
        pos2(
            pixel(free.center().x - width / 2.0),
            pixel(free.bottom() - size::GUTTER - size::TOOLBAR_HEIGHT),
        ),
        vec2(width, size::TOOLBAR_HEIGHT),
    );
    widgets::floating_bar(ui, bar, |ui| {
        ui.add_space(pixel(((width - content) / 2.0).max(0.0)));
        for mode in modes {
            let tip = format!("{} ({})", tr(lang, mode.label()), MODE_KEY.name());
            if widgets::bar_toggle(ui, tr(lang, mode.label()), view.mode == *mode)
                .on_hover_text(tip)
                .clicked()
                && view.mode != *mode
            {
                switch_mode(view);
            }
        }
        if !modes.is_empty() {
            // A thin line between the modes and the tools.
            let (r, _) = ui.allocate_exact_size(vec2(MODE_GAP - 4.0, 29.0), egui::Sense::hover());
            ui.painter().vline(
                r.center().x,
                r.y_range().shrink(6.0),
                egui::Stroke::new(1.0, color::BORDER),
            );
        }
        for tool in tools {
            let tip = format!("{} ({})", tr(lang, tool.label()), tool.hotkey().name());
            if widgets::bar_toggle(ui, tr(lang, tool.label()), view.tool == tool)
                .on_hover_text(tip)
                .clicked()
            {
                view.tool = tool;
                view.map.tools.reset();
            }
        }
    });
    if let Some(state) = live
        && view.tool != Tool::Select
        && state.map.scene.is_some()
    {
        let above = pos2(bar.center().x, bar.top() - 8.0);
        crate::ui::tools::options(ui, lang, &mut view.map.tools, state, view.tool, above, gm);
    }
}

/// Room for the line between the modes and the tools.
const MODE_GAP: f32 = 13.0;

/// Goes over to the other mode with its Select tool, forgetting what was
/// half done and picked.
fn switch_mode(view: &mut GameView) {
    view.mode = match view.mode {
        Mode::Play => Mode::Build,
        Mode::Build => Mode::Play,
    };
    view.tool = Tool::Select;
    view.map.tools.reset();
    view.map.unpick();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_builder_has_its_own_tools() {
        let build = Tool::of(Mode::Build, true);
        assert!(build.contains(&Tool::Wall) && build.contains(&Tool::Door));
        assert!(build.contains(&Tool::Light) && !Tool::of(Mode::Play, true).contains(&Tool::Light));
        assert!(!build.contains(&Tool::Fog) && !build.contains(&Tool::Ruler));
        // Players never build, nor clear the fog.
        assert_eq!(Tool::of(Mode::Build, false), Tool::of(Mode::Play, false));
        assert!(!Tool::of(Mode::Play, false).contains(&Tool::Fog));
        assert!(Tool::of(Mode::Play, true).contains(&Tool::Fog));
        let mut keys: Vec<_> = [Tool::of(Mode::Play, true), build]
            .concat()
            .into_iter()
            .map(Tool::hotkey)
            .collect();
        keys.push(MODE_KEY);
        keys.sort_by_key(|k| k.name());
        keys.dedup();
        assert_eq!(
            keys.len(),
            10,
            "every tool and the mode have keys of their own"
        );
    }

    #[test]
    fn campaign_names_are_trimmed_and_bounded() {
        assert_eq!(valid_campaign_name("  Башня  "), Some("Башня".to_owned()));
        assert_eq!(valid_campaign_name("   "), None);
        assert!(valid_campaign_name(&"я".repeat(MAX_CAMPAIGN_NAME)).is_some());
        assert!(valid_campaign_name(&"я".repeat(MAX_CAMPAIGN_NAME + 1)).is_none());
    }
}
