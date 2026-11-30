//! What each workspace panel shows at the GM's table and at a player's.

use eframe::egui::Ui;

use crate::i18n::{Key, Lang, tr};
use crate::live::Player;
use crate::ui::play::{HostView, Link, LiveState};
use crate::ui::screens::{self, GameView};
use crate::ui::systems::SystemsView;
use crate::ui::table::{self, PanelOut, Table};
use crate::ui::workspace::{Panel, Panels, hint};
use crate::ui::{map, play, wiki};
use crate::wiki::state::Wiki;

/// The GM's table: the campaign's characters and chat, and its live game if
/// one is up.
pub struct GmPanels<'a> {
    pub lang: Lang,
    pub place: Option<String>,
    pub game: &'a mut GameView,
    pub table: &'a mut Table,
    pub systems: &'a SystemsView,
    pub host: &'a mut HostView,
    pub live: Option<&'a mut LiveState>,
    pub wiki: Option<&'a mut Wiki>,
    /// The wiki pages open in tabs.
    pub pages: Vec<String>,
    /// What the panels asked for this frame.
    pub out: PanelOut,
}

impl Panels for GmPanels<'_> {
    fn place(&self) -> Option<String> {
        self.place.clone()
    }

    fn title(&self, lang: Lang, panel: &Panel) -> String {
        match panel {
            Panel::Page(id) => wiki::tab_title(lang, self.wiki.as_deref(), id),
            p => p.title(lang),
        }
    }

    fn ui(&mut self, ui: &mut Ui, panel: &Panel) {
        let lang = self.lang;
        match panel {
            Panel::Wiki => match self.wiki.as_deref_mut() {
                Some(w) => wiki::tree(ui, lang, w, &self.pages),
                None => hint(ui, tr(lang, Key::WikiLoading)),
            },
            Panel::Page(id) => {
                if let Some(w) = self.wiki.as_deref_mut() {
                    wiki::page(ui, lang, w, id);
                }
            }
            Panel::Map => {
                let rect = ui.max_rect();
                let live = self.live.as_deref_mut();
                screens::game(ui, lang, self.game, rect, rect, live, true);
            }
            Panel::Scenes => match self.live.as_deref_mut() {
                Some(state) => map::scenes(ui, lang, &mut self.game.map, state),
                None => hint(ui, tr(lang, Key::MapNeedsGame)),
            },
            Panel::Game => {
                let live = self.live.as_deref();
                let id = &self.table.campaign_id;
                if let Some(action) = play::host_card(ui, lang, self.host, id, live) {
                    self.out.host = Some(action);
                }
            }
            Panel::Characters => {
                let players: Vec<Player> = self
                    .live
                    .as_deref()
                    .map(|l| {
                        l.players
                            .iter()
                            .filter(|p| p.role != "gm")
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                let can_place = self
                    .live
                    .as_deref()
                    .is_some_and(|l| l.link == Link::Online && l.map.scene.is_some());
                let action =
                    table::characters(ui, lang, self.table, self.systems, &players, can_place);
                if action.is_some() {
                    self.out.table = action;
                }
            }
            Panel::Combat => {
                let live = self.live.as_deref_mut();
                map::combat_panel(ui, lang, &mut self.game.map, live, true);
            }
            Panel::Chat => {
                let names = self.live.as_deref().map(|l| l.names()).unwrap_or_default();
                let input = self
                    .live
                    .as_deref_mut()
                    .filter(|l| l.link == Link::Online)
                    .map(|l| &mut l.input);
                if table::chat(ui, lang, &self.table.chat, &names, input)
                    && let Some(l) = self.live.as_deref_mut()
                {
                    l.send_input();
                }
            }
        }
    }
}

/// A player's table: everything comes from the live game.
pub struct PlayerPanels<'a> {
    pub lang: Lang,
    pub view: &'a mut GameView,
    pub state: &'a mut LiveState,
}

impl Panels for PlayerPanels<'_> {
    fn place(&self) -> Option<String> {
        self.state.campaign_name.clone()
    }

    fn ui(&mut self, ui: &mut Ui, panel: &Panel) {
        let lang = self.lang;
        match panel {
            Panel::Map => {
                let rect = ui.max_rect();
                screens::game(ui, lang, self.view, rect, rect, Some(self.state), false);
            }
            // Not a player's panels; a saved layout never has them.
            Panel::Scenes | Panel::Wiki | Panel::Page(_) => {}
            Panel::Game => play::header(ui, lang, self.state),
            Panel::Characters => play::my_characters(ui, lang, self.state),
            Panel::Combat => {
                map::combat_panel(ui, lang, &mut self.view.map, Some(self.state), false);
            }
            Panel::Chat => {
                let names = self.state.names();
                let online = self.state.link == Link::Online;
                let input = online.then_some(&mut self.state.input);
                if table::chat(ui, lang, &self.state.chat, &names, input) {
                    self.state.send_input();
                }
            }
        }
    }
}

/// The GM's wiki screen: the tree and the pages.
pub struct WikiPanels<'a> {
    pub lang: Lang,
    pub place: Option<String>,
    pub wiki: &'a mut Wiki,
    pub pages: Vec<String>,
}

impl Panels for WikiPanels<'_> {
    fn place(&self) -> Option<String> {
        self.place.clone()
    }

    fn title(&self, lang: Lang, panel: &Panel) -> String {
        match panel {
            Panel::Page(id) => wiki::tab_title(lang, Some(self.wiki), id),
            p => p.title(lang),
        }
    }

    fn ui(&mut self, ui: &mut Ui, panel: &Panel) {
        match panel {
            Panel::Wiki => wiki::tree(ui, self.lang, self.wiki, &self.pages),
            Panel::Page(id) => wiki::page(ui, self.lang, self.wiki, id),
            _ => {}
        }
    }
}
