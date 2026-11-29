//! Application shell: top bar, main panel and screen routing.

use std::path::PathBuf;

use anyhow::{Result, bail};
use eframe::egui::{
    self, Align2, CornerRadius, Frame, Margin, Rect, Stroke, StrokeKind, pos2, vec2,
};

use crate::i18n::{Key, Lang, tr};
use crate::paths::DataDirs;
use crate::settings::Settings;
use crate::theme::{self, color, size};
use crate::ui::screens::{self, CampaignSummary, CampaignsAction, GameView};
use crate::ui::widgets;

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
    /// Fill the screens with sample content to check the layout.
    pub preview: bool,
    /// Screen to open first.
    pub screen: Option<Screen>,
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

pub struct App {
    dirs: DataDirs,
    settings: Settings,
    screen: Screen,
    campaigns: Vec<CampaignSummary>,
    open_campaign: Option<CampaignSummary>,
    game: GameView,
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
        let campaigns = if opts.preview {
            preview_campaigns()
        } else {
            Vec::new()
        };
        let open_campaign = match opts.screen {
            Some(Screen::Game) => campaigns.first().cloned(),
            _ => None,
        };
        Self {
            dirs,
            settings,
            screen: opts.screen.unwrap_or(Screen::Campaigns),
            campaigns,
            open_campaign,
            game: GameView::default(),
            screenshot: opts.screenshot,
            frames: 0,
        }
    }

    fn lang(&self) -> Lang {
        self.settings.language
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();
        egui::Panel::top("top_bar")
            .exact_size(size::TOP_BAR)
            .frame(
                Frame::NONE
                    .fill(color::BG)
                    .inner_margin(Margin::symmetric(size::GUTTER as i8, 0)),
            )
            .show_separator_line(false)
            .show(ui, |ui| {
                let bar = ui.max_rect();
                let logo = ui.painter().text(
                    pos2(bar.left(), bar.center().y),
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
                        pos2(bar.right() - width, bar.top()),
                        vec2(width, bar.height()),
                    );
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(rect)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    if widgets::nav_link(&mut child, back, false).clicked() {
                        self.screen = Screen::Campaigns;
                    }
                    return;
                }

                let items = [
                    (Screen::Campaigns, tr(lang, Key::NavCampaigns)),
                    (Screen::Systems, tr(lang, Key::NavSystems)),
                    (Screen::Settings, tr(lang, Key::NavSettings)),
                ];
                let gap = 12.0;
                let total: f32 = items.iter().map(|(_, l)| text_width(ui, l)).sum::<f32>()
                    + gap * (items.len() - 1) as f32;
                let rect = Rect::from_center_size(bar.center(), vec2(total, bar.height()));
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                child.spacing_mut().item_spacing.x = gap;
                for (screen, label) in items {
                    if widgets::nav_link(&mut child, label, self.screen == screen).clicked() {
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
                    Screen::Campaigns => match screens::campaigns(ui, lang, &self.campaigns) {
                        Some(CampaignsAction::Open(id)) => {
                            self.open_campaign =
                                self.campaigns.iter().find(|c| c.id == id).cloned();
                            self.game = GameView::default();
                            self.screen = Screen::Game;
                        }
                        // Creating campaigns needs the embedded server, wired in the next change.
                        Some(CampaignsAction::CreateNew) | None => {}
                    },
                    Screen::Systems => screens::systems(ui, lang),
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

    fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot.clone() else {
            return;
        };
        self.frames += 1;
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
            ctx.request_repaint();
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.top_bar(ui);
        self.main_panel(ui);
        let ctx = ui.ctx().clone();
        self.handle_screenshot(&ctx);
    }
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
            "--screenshot",
            "a.png",
        ]))
        .unwrap();
        assert!(opts.preview);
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
