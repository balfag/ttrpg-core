//! Application shell: top bar with window controls, main panel and screen routing.

use std::path::PathBuf;

use anyhow::{Result, bail};
use eframe::egui::{
    self, Align2, CornerRadius, Frame, Margin, Rect, Stroke, StrokeKind, pos2, vec2,
};

use crate::api::{Character, ChatAction, ChatMessage};
use crate::backend::{self as backend_mod, Backend, Request, Update};
use crate::i18n::{Key, Lang, tr};
use crate::identity::Identity;
use crate::live::{Live, Target};
use crate::paths::DataDirs;
use crate::remote::{JoinError, Joined};
use crate::settings::Settings;
use crate::theme::{self, color, size};
use crate::ui::play::{self, HostAction, HostView, JoinAction, JoinDialog, LiveState};
use crate::ui::screens::{
    self, CampaignSummary, CampaignsAction, CampaignsState, DialogAction, GameView,
    NewCampaignDialog,
};
use crate::ui::systems::SystemsView;
use crate::ui::table::{self, Table, TableAction};
use crate::ui::{chrome, systems, widgets};

/// Screen shown in the main panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Campaigns,
    Systems,
    Settings,
    Game,
    /// A game on another GM's computer.
    Play,
}

impl Screen {
    fn parse(name: &str) -> Result<Self> {
        Ok(match name {
            "campaigns" => Screen::Campaigns,
            "systems" => Screen::Systems,
            "settings" => Screen::Settings,
            "game" => Screen::Game,
            "play" => Screen::Play,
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
    /// Characters and chat of the open campaign.
    table: Option<Table>,
    /// The GM's game open to players, and the GM's live view of it.
    host: HostView,
    gm_live: Option<LiveState>,
    /// The game system the GM's client last offered players as the rules host.
    rules_hosted: Option<String>,
    /// A game the user joined as a player.
    play: Option<LiveState>,
    play_view: GameView,
    join: Option<JoinDialog>,
    joining: Option<std::sync::mpsc::Receiver<Result<Joined, JoinError>>>,
    ctx: egui::Context,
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
        let table = match (&source, &open_campaign) {
            (Source::Preview, Some(c)) => Some(preview_table(c)),
            _ => None,
        };
        let preview = matches!(source, Source::Preview);
        let (host, gm_live) = match &open_campaign {
            Some(c) if preview => (preview_hosting(&c.id), Some(preview_live(true))),
            _ => (HostView::default(), None),
        };
        let play = (preview && opts.screen == Some(Screen::Play)).then(|| preview_live(false));
        Self {
            table,
            host,
            gm_live,
            rules_hosted: None,
            play,
            play_view: GameView::default(),
            join: None,
            joining: None,
            ctx: cc.egui_ctx.clone(),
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
        let lang = self.lang();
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
                Update::CampaignOpened {
                    campaign_id,
                    characters,
                    chat,
                } => {
                    if let Some(t) = self.table.as_mut().filter(|t| t.campaign_id == campaign_id) {
                        t.loaded(characters, chat);
                    }
                }
                Update::CampaignChanged(campaign) => {
                    let s = summary(campaign);
                    for c in self.campaigns.iter_mut().chain(&mut self.open_campaign) {
                        if c.id == s.id {
                            *c = s.clone();
                        }
                    }
                    if let Some(t) = self.table.as_mut().filter(|t| t.campaign_id == s.id) {
                        t.system_id = s.system_id;
                        t.notice = None;
                    }
                }
                Update::CharacterSaved(c) => {
                    if let Some(t) = &mut self.table {
                        t.notice = None;
                        t.roster.saved(c);
                    }
                }
                Update::CharacterDeleted(id) => {
                    if let Some(t) = &mut self.table {
                        t.roster.deleted(&id);
                    }
                }
                Update::ChatPosted(m) => {
                    if let Some(t) = &mut self.table {
                        t.posted(*m);
                    }
                }
                Update::TableFailed { code } => {
                    if let Some(t) = &mut self.table {
                        t.loading = false;
                        let key = if code == "network" {
                            Key::ErrorNetwork
                        } else {
                            Key::ErrorRejected
                        };
                        t.notice = Some(tr(lang, key).to_owned());
                    }
                }
                Update::Hosting(hosting) => {
                    self.host.busy = false;
                    self.host.error = None;
                    let target = Target::Local {
                        authority: hosting.local.authority.clone(),
                        cookie: hosting.local.cookie.clone(),
                    };
                    self.gm_live = Some(LiveState::new(Live::connect(target, self.ctx.clone())));
                    self.host.hosting = Some(*hosting);
                }
                Update::HostFailed { code } => {
                    self.host.busy = false;
                    self.host.error = Some(if code == "no_lan" {
                        Key::HostNoLan
                    } else {
                        Key::HostFailed
                    });
                }
                Update::GameEnded => {
                    self.host = HostView::default();
                    self.gm_live = None;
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

                if matches!(self.screen, Screen::Game | Screen::Play) {
                    let title = match self.screen {
                        Screen::Play => self.play.as_ref().and_then(|p| p.campaign_name.clone()),
                        _ => self.open_campaign.as_ref().map(|c| c.name.clone()),
                    };
                    if let Some(title) = title {
                        ui.painter().text(
                            bar.center(),
                            Align2::CENTER_CENTER,
                            title,
                            egui::TextStyle::Body.resolve(ui.style()),
                            color::TEXT,
                        );
                    }
                    let back = if self.screen == Screen::Play {
                        tr(lang, Key::PlayLeave)
                    } else {
                        tr(lang, Key::GameBack)
                    };
                    let width = text_width(ui, back);
                    let rect = Rect::from_min_size(
                        pos2(content.right() - width, content.top()),
                        vec2(width, content.height()),
                    );
                    if widgets::nav_link(&mut row(ui, rect), back, false).clicked() {
                        if self.screen == Screen::Play {
                            self.play = None;
                        }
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
            let in_game = (self.screen == Screen::Game && self.open_campaign.is_some())
                || (self.screen == Screen::Play && self.play.is_some());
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
                    Screen::Game if in_game => {
                        self.systems.refresh();
                        let free = Rect::from_min_max(
                            rect.min,
                            pos2(
                                rect.right() - table::PANEL_WIDTH - size::GUTTER,
                                rect.bottom(),
                            ),
                        );
                        screens::game(ui, lang, &mut self.game, rect, free);
                        let out = self.table.as_mut().map(|t| {
                            table::show(
                                ui,
                                lang,
                                t,
                                &self.systems,
                                rect,
                                &mut self.host,
                                self.gm_live.as_mut(),
                            )
                        });
                        if let Some(out) = out {
                            if let Some(action) = out.table {
                                self.table_action(action);
                            }
                            if let Some(action) = out.host {
                                self.host_action(action);
                            }
                        }
                    }
                    Screen::Play if in_game => {
                        let free = Rect::from_min_max(
                            rect.min,
                            pos2(
                                rect.right() - table::PANEL_WIDTH - size::GUTTER,
                                rect.bottom(),
                            ),
                        );
                        screens::game(ui, lang, &mut self.play_view, rect, free);
                        if let Some(state) = &mut self.play {
                            play::player_panel(ui, lang, state, rect);
                        }
                    }
                    Screen::Game | Screen::Play => self.screen = Screen::Campaigns,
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
                self.flush_saves(true);
                self.open_campaign = self.campaigns.iter().find(|c| c.id == id).cloned();
                self.game = GameView::default();
                self.screen = Screen::Game;
                self.table = self.open_campaign.as_ref().map(|c| match &self.source {
                    Source::Preview => preview_table(c),
                    Source::Server { backend, .. } => {
                        backend.send(Request::OpenCampaign(c.id.clone()));
                        Table::new(c.id.clone(), c.system_id.clone())
                    }
                });
            }
            Some(CampaignsAction::Join) => {
                self.join = Some(JoinDialog {
                    name: self.settings.player_name.clone(),
                    ..JoinDialog::default()
                });
            }
            Some(CampaignsAction::CreateNew) => {
                self.dialog = Some(NewCampaignDialog::default());
            }
            None => {}
        }
    }

    /// Sends what the table panel asked for; the preview applies it at once.
    fn table_action(&mut self, action: TableAction) {
        let Some(table) = &mut self.table else { return };
        let campaign_id = table.campaign_id.clone();
        match &self.source {
            Source::Server { backend, .. } => backend.send(match action {
                TableAction::SetSystem(system_id) => Request::SetSystem {
                    campaign_id,
                    system_id,
                },
                TableAction::Create { name, values } => Request::CreateCharacter {
                    campaign_id,
                    system_id: table.system_id.clone().unwrap_or_default(),
                    name,
                    values,
                },
                TableAction::Delete(id) => Request::DeleteCharacter(id),
                TableAction::Post(action) => Request::PostAction {
                    campaign_id,
                    action,
                },
            }),
            Source::Preview => match action {
                TableAction::SetSystem(id) => table.system_id = Some(id),
                TableAction::Create { name, values } => {
                    let id = format!("preview-character-{}", table.roster.characters.len());
                    let system_id = table.system_id.clone().unwrap_or_default();
                    table.roster.saved(Character {
                        id,
                        system_id,
                        name,
                        values,
                        ..Character::default()
                    });
                }
                TableAction::Delete(id) => table.roster.deleted(&id),
                TableAction::Post(action) => {
                    let id = format!("preview-message-{}", table.chat.len());
                    table.posted(action_message(id, action));
                }
            },
        }
    }

    /// Saves edited characters once their pause is over, or all of them now.
    fn flush_saves(&mut self, force: bool) {
        let Some(table) = &mut self.table else { return };
        let saves = table.roster.due_saves(force);
        if let Source::Server { backend, .. } = &self.source {
            for c in saves {
                backend.send(Request::SaveCharacter {
                    id: c.id,
                    name: c.name,
                    values: c.values,
                });
            }
        }
    }

    fn host_action(&mut self, action: HostAction) {
        let Source::Server { backend, .. } = &self.source else {
            return;
        };
        self.host.busy = true;
        self.host.error = None;
        match action {
            HostAction::Open => {
                if let Some(t) = &self.table {
                    backend.send(Request::HostGame {
                        campaign_id: t.campaign_id.clone(),
                    });
                }
            }
            HostAction::End => {
                self.gm_live = None;
                backend.send(Request::EndGame);
            }
        }
    }

    /// Live events of the GM's game and of a joined game.
    fn update_live(&mut self) {
        let lang = self.lang();
        if let Some(live) = &mut self.gm_live {
            let hosted = self.host.hosting.as_ref().map(|h| h.campaign_id.clone());
            let changes = live.update(lang);
            let mut table = self
                .table
                .as_mut()
                .filter(|t| Some(&t.campaign_id) == hosted.as_ref());
            if let Some(t) = table.as_deref_mut() {
                for m in changes.chat {
                    t.posted(m);
                }
                for c in &changes.characters {
                    t.roster.merge(c.clone(), false);
                }
                for id in &changes.removed {
                    t.roster.deleted(id);
                }
            }
            // The GM's client is the rules host: it shows players the sheet,
            // computes their characters' fields and runs their actions.
            if changes.snapshot {
                self.rules_hosted = None;
            }
            let system = table.as_ref().and_then(|t| t.system_id.clone());
            if live.link == play::Link::Online
                && let Some(system) = system
                && self.rules_hosted.as_deref() != Some(system.as_str())
                && let Some(engine) = self.systems.engine(&system)
            {
                live.live.host_rules(&system, &engine.package().manifest);
                self.rules_hosted = Some(system);
            }
            for c in &changes.characters {
                let Some(engine) = self.systems.engine(&c.system_id) else {
                    continue;
                };
                if let Ok(all) = engine.evaluate(&c.values) {
                    let computed = engine.package().manifest.computed_of(&all);
                    if computed != c.computed {
                        live.live.computed(c, &computed);
                    }
                }
            }
            for run in changes.runs {
                let outcome = match self.systems.engine(&run.character.system_id) {
                    None => crate::live::RulesOutcome::Failed(format!(
                        "the GM has no game system {}",
                        run.character.system_id
                    )),
                    Some(engine) => match engine.run(
                        &run.action_id,
                        &run.character.values,
                        &mut crate::system::dice::RandomDice,
                    ) {
                        Ok(o) => {
                            let label = engine
                                .package()
                                .manifest
                                .actions
                                .iter()
                                .find(|a| a.id == run.action_id)
                                .map_or(run.action_id.clone(), |a| a.label.clone());
                            let values = (!o.changes.is_empty()).then(|| {
                                let mut v = run.character.values.clone();
                                v.extend(o.changes);
                                v
                            });
                            crate::live::RulesOutcome::Done {
                                label,
                                lines: o.say,
                                rolls: o.rolls,
                                values,
                            }
                        }
                        Err(e) => crate::live::RulesOutcome::Failed(e),
                    },
                };
                live.live.rules_result(&run.request_id, &outcome);
            }
            // A rejected line or roll shows where the GM is looking.
            if let Some(notice) = live.notice.take()
                && let Some(t) = &mut self.table
            {
                t.notice = Some(notice);
            }
        }
        if let Some(play) = &mut self.play {
            play.update(lang);
            play.flush(false);
        }
    }

    fn join_dialog(&mut self, ctx: &egui::Context) {
        let lang = self.lang();
        if let Some(rx) = &self.joining
            && let Ok(result) = rx.try_recv()
        {
            self.joining = None;
            match result {
                Ok(joined) => {
                    let mut state = LiveState::new(Live::connect(
                        Target::Remote(Box::new(joined.remote)),
                        ctx.clone(),
                    ));
                    state.campaign_name = Some(joined.campaign_name);
                    self.play = Some(state);
                    self.play_view = GameView::default();
                    self.join = None;
                    self.screen = Screen::Play;
                }
                Err(err) => {
                    if let Some(d) = &mut self.join {
                        d.busy = false;
                        d.error = Some(play::join_error(lang, &err));
                    }
                }
            }
        }
        let Some(dialog) = &mut self.join else { return };
        match play::join_dialog(ctx, lang, dialog) {
            Some(JoinAction::Close) => self.join = None,
            Some(JoinAction::Submit { invite, name }) => {
                let identity =
                    match Identity::load_or_create(&self.dirs.client.join("identity.json")) {
                        Ok(identity) => identity,
                        Err(err) => {
                            dialog.error = Some(format!("{err:#}"));
                            return;
                        }
                    };
                if self.settings.player_name != name {
                    self.settings.player_name = name.clone();
                    if let Err(err) = self.settings.save(&self.dirs.settings_file()) {
                        eprintln!("settings: {err:#}");
                    }
                }
                dialog.busy = true;
                self.joining = Some(backend_mod::join_game(identity, invite, name, ctx.clone()));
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
                    self.campaigns.push(CampaignSummary {
                        id,
                        name,
                        system_id: None,
                    });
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
        self.update_live();
        self.top_bar(ui);
        self.main_panel(ui);
        self.flush_saves(self.screen != Screen::Game);
        self.dialog(&ctx);
        self.join_dialog(&ctx);
        chrome::handle_resize(&ctx);
        self.handle_screenshot(&ctx);
    }
}

fn summary(campaign: crate::api::Campaign) -> CampaignSummary {
    CampaignSummary {
        id: campaign.id,
        name: campaign.name,
        system_id: campaign.system_id,
    }
}

fn action_message(id: String, action: ChatAction) -> ChatMessage {
    ChatMessage {
        id,
        kind: "action".to_owned(),
        author_player_id: None,
        text: None,
        roll: None,
        action: Some(action),
        handout: None,
    }
}

/// A game open to players, for checking the layout.
fn preview_hosting(campaign_id: &str) -> HostView {
    let invite = crate::invite::Invite::from_link(
        "https://26.14.2.7:7777/play/q8Hc2LmN0pZr",
        &"ab".repeat(32),
    );
    let mut view = HostView::default();
    view.hosting = invite.map(|invite| backend_mod::Hosting {
        campaign_id: campaign_id.to_owned(),
        invite,
        hosts: vec!["26.14.2.7".into(), "192.168.1.5".into()],
        local: backend_mod::LocalAccess {
            authority: String::new(),
            cookie: String::new(),
        },
    });
    view
}

/// Live players and chat, for checking the layout.
fn preview_live(gm: bool) -> LiveState {
    use crate::live::Player;
    let mut state = LiveState::new(Live::idle());
    state.link = play::Link::Online;
    state.campaign_name = Some("Тени над Вельдом".into());
    let player = |id: &str, name: &str, role: &str, online| Player {
        id: id.into(),
        display_name: name.into(),
        color: String::new(),
        role: role.into(),
        online,
    };
    state.players = vec![
        player("gm", "Мастер", "gm", true),
        player("p1", "Арвен", "player", true),
        player("p2", "Борин", "player", false),
    ];
    let text = |id: &str, author: &str, text: &str| ChatMessage {
        id: id.into(),
        kind: "text".into(),
        author_player_id: Some(author.into()),
        text: Some(text.into()),
        roll: None,
        action: None,
        handout: None,
    };
    state.chat = vec![
        text("m1", "p1", "Всем привет! Я на месте."),
        text("m2", "gm", "Начинаем через минуту."),
    ];
    if !gm {
        state.input = "/r 1d20+3".into();
    }
    state
}

/// A table with sample characters and chat, for checking the layout.
fn preview_table(campaign: &CampaignSummary) -> Table {
    use crate::system::dice::{Die, Roll};
    use crate::system::package::Value;
    let mut table = Table::new(campaign.id.clone(), campaign.system_id.clone());
    let Some(system_id) = campaign.system_id.clone() else {
        table.loaded(Vec::new(), Vec::new());
        return table;
    };
    let character = |id: &str, name: &str, values: &[(&str, Value)]| Character {
        owner_player_id: (id == "c1").then(|| "p1".to_owned()),
        id: id.to_owned(),
        system_id: system_id.clone(),
        name: name.to_owned(),
        values: values
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
        ..Character::default()
    };
    let die = |sides, value| Die {
        sides,
        value,
        kept: true,
    };
    let roll = |expr: &str, total, dice| Roll {
        expr: expr.to_owned(),
        total,
        dice,
    };
    let chat = vec![action_message(
        "preview-message-0".to_owned(),
        ChatAction {
            system_id: system_id.clone(),
            action_id: "attack".to_owned(),
            label: "Удар".to_owned(),
            character: "Ия".to_owned(),
            lines: vec!["Ия бьёт: попадание 18, урон 7".to_owned()],
            rolls: vec![
                roll("1d20+4", 18, vec![die(20, 14)]),
                roll("1d6+3", 7, vec![die(6, 4)]),
            ],
        },
    )];
    let characters = vec![
        character(
            "preview-character-0",
            "Ия",
            &[
                ("name", Value::Text("Ия".into())),
                ("body", Value::Number(3.0)),
                ("agility", Value::Number(4.0)),
                ("hp", Value::Number(11.0)),
            ],
        ),
        character(
            "preview-character-1",
            "Арн",
            &[("name", Value::Text("Арн".into()))],
        ),
    ];
    table.loaded(characters, chat);
    table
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
            system_id: (i == 0).then(|| "example".to_owned()),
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
