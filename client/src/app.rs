//! Application shell: top bar with window controls, main panel and screen routing.

use std::path::PathBuf;

use anyhow::{Result, bail};
use eframe::egui::{
    self, Align2, CornerRadius, Frame, Margin, Rect, Stroke, StrokeKind, pos2, vec2,
};

use crate::backend::{Backend, Request, Update};
use crate::i18n::{Key, Lang, tr};
use crate::paths::DataDirs;
use crate::settings::Settings;
use crate::theme::{self, color, size};
use crate::ui::screens::{
    self, CampaignSummary, CampaignsAction, CampaignsState, DialogAction, GameView,
    NewCampaignDialog,
};
use crate::ui::systems::SystemsView;
use crate::ui::{chrome, systems, widgets};

/// Screen shown in the main panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Campaigns,
    Systems,
    Settings,
    Game,
}

impl Screen {
    fn parse(name: &str) -> Result<Self> {
        Ok(match name {
            "campaigns" => Screen::Campaigns,
            "systems" => Screen::Systems,
            "settings" => Screen::Settings,
            "game" => Screen::Game,
            other => bail!("unknown screen {other:?}"),
        })
    }
}

/// Command-line options. Everything here is a developer aid.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LaunchOptions {
    /// Sample content instead of the embedded server, to check the layout.
    pub preview: bool,
    /// Screen to open first.
    pub screen: Option<Screen>,
    /// Open the "new campaign" dialog at start.
    pub new_campaign: bool,
    /// Save the first frames as a PNG and exit (needs the `screenshot` feature).
    pub screenshot: Option<PathBuf>,
}

impl LaunchOptions {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self> {
        let mut opts = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--preview" => opts.preview = true,
                "--new-campaign" => opts.new_campaign = true,
                "--screen" => {
                    let Some(name) = args.next() else {
                        bail!("--screen needs a value")
                    };
                    opts.screen = Some(Screen::parse(&name)?);
                }
                "--screenshot" => {
                    let Some(path) = args.next() else {
                        bail!("--screenshot needs a file")
                    };
                    opts.screenshot = Some(PathBuf::from(path));
                }
                other => bail!("unknown argument {other:?}"),
            }
        }
        Ok(opts)
    }
}

/// Where campaigns come from.
enum Source {
    Preview,
    Server {
        backend: Backend,
        state: ServerState,
    },
}

enum ServerState {
    Starting,
    Failed,
    Ready,
}

pub struct App {
    dirs: DataDirs,
    settings: Settings,
    screen: Screen,
    source: Source,
    campaigns: Vec<CampaignSummary>,
    open_campaign: Option<CampaignSummary>,
    game: GameView,
    dialog: Option<NewCampaignDialog>,
    systems: SystemsView,
    screenshot: Option<PathBuf>,
    frames: u32,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, dirs: DataDirs, opts: LaunchOptions) -> Self {
        theme::install(&cc.egui_ctx);
        let settings = Settings::load(&dirs.settings_file()).unwrap_or_else(|err| {
            eprintln!("settings: {err:#}; using defaults");
            Settings::default()
        });
        let (source, campaigns) = if opts.preview {
            (Source::Preview, preview_campaigns())
        } else {
            let backend = Backend::start(dirs.clone(), cc.egui_ctx.clone());
            (
                Source::Server {
                    backend,
                    state: ServerState::Starting,
                },
                Vec::new(),
            )
        };
        let open_campaign = match opts.screen {
            Some(Screen::Game) => campaigns.first().cloned(),
            _ => None,
        };
        Self {
            settings,
            screen: opts.screen.unwrap_or(Screen::Campaigns),
            source,
            campaigns,
            open_campaign,
            game: GameView::default(),
            dialog: opts.new_campaign.then(NewCampaignDialog::default),
            systems: SystemsView::new(dirs.systems.clone()),
            screenshot: opts.screenshot,
            frames: 0,
            dirs,
        }
    }

    fn lang(&self) -> Lang {
        self.settings.language
    }

    fn apply_updates(&mut self) {
        let Source::Server { backend, state } = &mut self.source else {
            return;
        };
        for update in backend.poll() {
            match update {
                Update::Ready(list) => {
                    *state = ServerState::Ready;
                    self.campaigns = list.into_iter().map(summary).collect();
                }
                Update::StartFailed(details) => {
                    eprintln!("server: {details}");
                    *state = ServerState::Failed;
                }
                Update::CampaignCreated(campaign) => {
                    self.campaigns.push(summary(campaign));
                    self.dialog = None;
                }
                Update::RequestFailed { code } => {
                    if let Some(dialog) = &mut self.dialog {
                        dialog.busy = false;
                        dialog.error = Some(match code.as_str() {
                            "network" => Key::ErrorNetwork,
                            "bad_request" => Key::ErrorCampaignName,
                            _ => Key::ErrorRejected,
                        });
                    }
                }
            }
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();
        egui::Panel::top("top_bar")
            .exact_size(size::TOP_BAR)
            .frame(Frame::NONE.fill(color::BG).inner_margin(Margin {
                left: size::GUTTER as i8,
                ..Margin::ZERO
            }))
            .show_separator_line(false)
            .show(ui, |ui| {
                let bar = ui.max_rect();
                // Empty parts of the bar move the window; widgets added later win clicks.
                chrome::drag_area(ui, bar);
                let buttons = chrome::window_buttons(ui, bar);
                let content =
                    Rect::from_min_max(bar.min, pos2(buttons.left() - size::GUTTER, bar.bottom()));

                let logo = ui.painter().text(
                    pos2(content.left(), content.center().y),
                    Align2::LEFT_CENTER,
                    "TTRPG CORE",
                    theme::logo_font(),
                    color::TEXT,
                );
                let logo_hit =
                    ui.interact(logo, ui.make_persistent_id("logo"), egui::Sense::click());
                if logo_hit
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.screen = Screen::Campaigns;
                }

                if self.screen == Screen::Game {
                    if let Some(campaign) = &self.open_campaign {
                        ui.painter().text(
                            bar.center(),
                            Align2::CENTER_CENTER,
                            &campaign.name,
                            egui::TextStyle::Body.resolve(ui.style()),
                            color::TEXT,
                        );
                    }
                    let back = tr(lang, Key::GameBack);
                    let width = text_width(ui, back);
                    let rect = Rect::from_min_size(
                        pos2(content.right() - width, content.top()),
                        vec2(width, content.height()),
                    );
                    if widgets::nav_link(&mut row(ui, rect), back, false).clicked() {
                        self.screen = Screen::Campaigns;
                    }
                    return;
                }

                let items = [
                    (Screen::Campaigns, tr(lang, Key::NavCampaigns)),
                    (Screen::Systems, tr(lang, Key::NavSystems)),
                    (Screen::Settings, tr(lang, Key::NavSettings)),
                ];
                let gap = 16.0;
                let total: f32 = items.iter().map(|(_, l)| text_width(ui, l)).sum::<f32>()
                    + gap * (items.len() - 1) as f32;
                let rect = Rect::from_center_size(bar.center(), vec2(total, bar.height()));
                let mut nav = row(ui, rect);
                nav.spacing_mut().item_spacing.x = gap;
                for (screen, label) in items {
                    if widgets::nav_link(&mut nav, label, self.screen == screen).clicked() {
                        self.screen = screen;
                    }
                }
            });
    }

    fn main_panel(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();
        let outer = Frame::NONE.fill(color::BG).inner_margin(Margin {
            left: size::GUTTER as i8,
            right: size::GUTTER as i8,
            top: size::GUTTER as i8,
            bottom: size::GUTTER as i8,
        });
        egui::CentralPanel::default().frame(outer).show(ui, |ui| {
            let in_game = self.screen == Screen::Game && self.open_campaign.is_some();
            let mut frame = widgets::main_panel_frame();
            if in_game {
                frame = frame.inner_margin(Margin::ZERO);
            }
            let shown = frame.show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                let rect = ui.max_rect();
                match self.screen {
                    Screen::Campaigns => self.campaigns_screen(ui, lang),
                    Screen::Systems => systems::show(ui, lang, &mut self.systems),
                    Screen::Settings => {
                        if let Some(language) = screens::settings(ui, lang, &self.dirs.root) {
                            self.settings.language = language;
                            if let Err(err) = self.settings.save(&self.dirs.settings_file()) {
                                eprintln!("settings: {err:#}");
                            }
                        }
                    }
                    Screen::Game if in_game => screens::game(ui, lang, &mut self.game, rect),
                    Screen::Game => self.screen = Screen::Campaigns,
                }
            });
            if in_game {
                // The canvas paints over the frame edge; draw the border on top again.
                ui.painter().rect_stroke(
                    shown.response.rect,
                    CornerRadius::same(size::PANEL_RADIUS),
                    Stroke::new(1.0, color::BORDER),
                    StrokeKind::Inside,
                );
            }
        });
    }

    fn campaigns_screen(&mut self, ui: &mut egui::Ui, lang: Lang) {
        let log = self.dirs.logs.join("server.log");
        let state = match &self.source {
            Source::Preview
            | Source::Server {
                state: ServerState::Ready,
                ..
            } => CampaignsState::Ready(&self.campaigns),
            Source::Server {
                state: ServerState::Starting,
                ..
            } => CampaignsState::Starting,
            Source::Server {
                state: ServerState::Failed,
                ..
            } => CampaignsState::Failed { log: &log },
        };
        match screens::campaigns(ui, lang, state) {
            Some(CampaignsAction::Open(id)) => {
                self.open_campaign = self.campaigns.iter().find(|c| c.id == id).cloned();
                self.game = GameView::default();
                self.screen = Screen::Game;
            }
            Some(CampaignsAction::CreateNew) => {
                self.dialog = Some(NewCampaignDialog::default());
            }
            None => {}
        }
    }

    fn dialog(&mut self, ctx: &egui::Context) {
        let lang = self.lang();
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        match screens::new_campaign_dialog(ctx, lang, dialog) {
            Some(DialogAction::Close) => self.dialog = None,
            Some(DialogAction::Submit(name)) => match &self.source {
                Source::Server { backend, .. } => {
                    dialog.busy = true;
                    backend.send(Request::CreateCampaign(name));
                }
                Source::Preview => {
                    let id = format!("preview-{}", self.campaigns.len());
                    self.campaigns.push(CampaignSummary { id, name });
                    self.dialog = None;
                }
            },
            None => {}
        }
    }

    fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot.clone() else {
            return;
        };
        let starting = matches!(
            self.source,
            Source::Server {
                state: ServerState::Starting,
                ..
            }
        );
        if !starting {
            self.frames += 1;
        }
        // A few frames let fonts and layout settle before the capture.
        if self.frames == 5 {
            let ctx_for_close = ctx.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                egui::ScreenshotCallback::new(move |image| {
                    if let Err(err) = save_png(&path, &image) {
                        eprintln!("screenshot: {err:#}");
                    }
                    ctx_for_close.send_viewport_cmd(egui::ViewportCommand::Close);
                    ctx_for_close.request_repaint();
                }),
            ));
        }
        if self.frames <= 5 {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.apply_updates();
        self.top_bar(ui);
        self.main_panel(ui);
        self.dialog(&ctx);
        chrome::handle_resize(&ctx);
        self.handle_screenshot(&ctx);
    }
}

fn summary(campaign: crate::api::Campaign) -> CampaignSummary {
    CampaignSummary {
        id: campaign.id,
        name: campaign.name,
    }
}

/// Left-to-right child UI filling `rect`, centred vertically.
fn row(ui: &mut egui::Ui, rect: Rect) -> egui::Ui {
    ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    )
}

fn text_width(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(
            text.to_owned(),
            egui::TextStyle::Body.resolve(ui.style()),
            color::TEXT,
        )
        .size()
        .x
}

fn preview_campaigns() -> Vec<CampaignSummary> {
    ["Тени над Вельдом", "Башня Алого Пламени", "Пробный стенд"]
        .iter()
        .enumerate()
        .map(|(i, name)| CampaignSummary {
            id: format!("preview-{i}"),
            name: (*name).to_owned(),
        })
        .collect()
}

#[cfg(feature = "screenshot")]
fn save_png(path: &std::path::Path, image: &egui::ColorImage) -> Result<()> {
    use anyhow::Context;
    let [w, h] = image.size;
    let file = std::fs::File::create(path).with_context(|| format!("create {}", path.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    let bytes: Vec<u8> = image
        .pixels
        .iter()
        .flat_map(|p| p.to_srgba_unmultiplied())
        .collect();
    writer.write_image_data(&bytes)?;
    Ok(())
}

#[cfg(not(feature = "screenshot"))]
fn save_png(_path: &std::path::Path, _image: &egui::ColorImage) -> Result<()> {
    bail!("built without the `screenshot` feature")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parses_developer_flags() {
        let opts = LaunchOptions::parse(args(&[
            "--preview",
            "--screen",
            "game",
            "--new-campaign",
            "--screenshot",
            "a.png",
        ]))
        .unwrap();
        assert!(opts.preview && opts.new_campaign);
        assert_eq!(opts.screen, Some(Screen::Game));
        assert_eq!(opts.screenshot, Some(PathBuf::from("a.png")));
    }

    #[test]
    fn no_flags_is_the_default() {
        assert_eq!(
            LaunchOptions::parse(args(&[])).unwrap(),
            LaunchOptions::default()
        );
    }

    #[test]
    fn rejects_unknown_input() {
        assert!(LaunchOptions::parse(args(&["--nope"])).is_err());
        assert!(LaunchOptions::parse(args(&["--screen", "lobby"])).is_err());
        assert!(LaunchOptions::parse(args(&["--screen"])).is_err());
    }
}
