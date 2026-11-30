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
}

impl Tool {
    pub const ALL: [Tool; 6] = [
        Tool::Select,
        Tool::Ruler,
        Tool::Ping,
        Tool::Draw,
        Tool::Template,
        Tool::Fog,
    ];

    /// Its key, as in Figma where one fits.
    pub fn hotkey(self) -> egui::Key {
        match self {
            Tool::Select => egui::Key::V,
            Tool::Ruler => egui::Key::R,
            Tool::Ping => egui::Key::P,
            Tool::Draw => egui::Key::D,
            Tool::Template => egui::Key::T,
            Tool::Fog => egui::Key::F,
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
        }
    }
}

/// State of the in-game screen.
#[derive(Debug, Default)]
pub struct GameView {
    pub canvas: Canvas,
    pub map: crate::ui::map::MapView,
    pub tool: Tool,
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
    // The fog is the GM's.
    let tools: Vec<Tool> = Tool::ALL
        .into_iter()
        .filter(|t| gm || *t != Tool::Fog)
        .collect();
    if !tools.contains(&view.tool) {
        view.tool = Tool::Select;
    }
    // Tool keys, and Escape back to Select; not while typing.
    // An open menu or picker takes the keys itself.
    let busy = ui.ctx().memory(|m| m.focused().is_some()) || egui::Popup::is_any_open(ui.ctx());
    if !busy && live.is_some() && !view.map.picking() {
        let pressed = ui.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
                return Some(Tool::Select);
            }
            tools
                .iter()
                .copied()
                .find(|t| i.consume_key(egui::Modifiers::NONE, t.hotkey()))
        });
        if let Some(t) = pressed {
            if t == Tool::Select && view.tool == Tool::Select {
                view.map.selected = None;
            }
            view.tool = t;
            view.map.tools.reset();
        }
    }
    let mut live = live;
    match live.as_deref_mut() {
        Some(state) => {
            crate::ui::map::show(ui, lang, &mut view.map, state, panel, free, gm, view.tool);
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
    let content: f32 = tools
        .iter()
        .map(|t| {
            ui.painter()
                .layout_no_wrap(tr(lang, t.label()).to_owned(), font.clone(), color::TEXT)
                .size()
                .x
                + 20.0
        })
        .sum::<f32>()
        + 2.0 * (tools.len() as f32 - 1.0)
        + 12.0;
    let width = content.max(size::TOOLBAR_MIN_WIDTH);
    let bar = Rect::from_center_size(
        pos2(
            free.center().x,
            free.bottom() - size::GUTTER - size::TOOLBAR_HEIGHT / 2.0,
        ),
        vec2(width, size::TOOLBAR_HEIGHT),
    );
    widgets::floating_bar(ui, bar, |ui| {
        ui.add_space(((width - content) / 2.0).max(0.0));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn campaign_names_are_trimmed_and_bounded() {
        assert_eq!(valid_campaign_name("  Башня  "), Some("Башня".to_owned()));
        assert_eq!(valid_campaign_name("   "), None);
        assert!(valid_campaign_name(&"я".repeat(MAX_CAMPAIGN_NAME)).is_some());
        assert!(valid_campaign_name(&"я".repeat(MAX_CAMPAIGN_NAME + 1)).is_none());
    }
}
