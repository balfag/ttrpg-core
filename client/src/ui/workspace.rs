//! The game screen's workspace: panels in tiles and tabs that the user drags
//! around, and any panel can move into its own OS window.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Frame, Id, Margin, RichText, Ui, ViewportBuilder, ViewportId, WidgetText,
};
use egui_dock::{DockArea, DockState, Node, NodeIndex, NodePath, Split, Style, TabViewer};
use serde::{Deserialize, Serialize};

use crate::i18n::{Key, Lang, tr};
use crate::theme::color;

/// A part of a screen with its own tab.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Panel {
    Map,
    Scenes,
    Game,
    Characters,
    Combat,
    Chat,
    /// The wiki's page tree with search and the trash.
    Wiki,
    /// A wiki page, by its id.
    Page(String),
}

/// Whose workspace it is: the GM's table, a player's, or the GM's wiki.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Gm,
    Player,
    Wiki,
}

impl Role {
    /// The panel the workspace is about, which cannot be closed.
    fn anchor(self) -> Panel {
        match self {
            Role::Wiki => Panel::Wiki,
            Role::Gm | Role::Player => Panel::Map,
        }
    }
}

impl Panel {
    /// The panels of a role, pages aside: those open one by one.
    pub fn all(role: Role) -> Vec<Panel> {
        use Panel::*;
        match role {
            Role::Gm => vec![Map, Scenes, Wiki, Game, Characters, Combat, Chat],
            Role::Player => vec![Map, Game, Characters, Combat, Chat],
            Role::Wiki => vec![Wiki],
        }
    }

    pub fn title(&self, lang: Lang) -> String {
        let key = match self {
            Panel::Map => Key::PanelMap,
            Panel::Scenes => Key::MapScenes,
            Panel::Game => Key::PanelGame,
            Panel::Characters => Key::PanelCharacters,
            Panel::Combat => Key::CombatTitle,
            Panel::Chat => Key::TableChat,
            Panel::Wiki => Key::WikiTitle,
            Panel::Page(_) => Key::WikiUntitled,
        };
        tr(lang, key).to_owned()
    }

    /// Panels that lay out and scroll their own content.
    fn own_scroll(&self) -> bool {
        matches!(self, Panel::Map | Panel::Characters | Panel::Chat)
    }
}

/// What draws the panels of a workspace.
pub trait Panels {
    fn ui(&mut self, ui: &mut Ui, panel: &Panel);
    /// Where the panels are from, for a window title: the campaign's name.
    fn place(&self) -> Option<String>;
    /// A tab's title: pages have their own.
    fn title(&self, lang: Lang, panel: &Panel) -> String {
        panel.title(lang)
    }
}

/// A muted line in a panel that has nothing to show yet.
pub fn hint(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(color::TEXT_MUTED)).wrap());
}

/// The layout file's content.
#[derive(Serialize, Deserialize)]
struct Saved {
    v: u32,
    dock: DockState<Panel>,
}

const VERSION: u32 = 1;
const SAVE_EVERY: Duration = Duration::from_secs(1);

pub struct Workspace {
    role: Role,
    dock: DockState<Panel>,
    /// Panels in their own windows, each with where to go back.
    popped: Vec<(Panel, Home)>,
    file: Option<PathBuf>,
    saved: String,
    checked: Option<Instant>,
    last_pass: u64,
}

impl Workspace {
    /// The workspace laid out as saved in `file`, or by default.
    pub fn load(role: Role, file: Option<PathBuf>) -> Self {
        let text = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .unwrap_or_default();
        let dock = restore(role, &text).unwrap_or_else(|| default_dock(role));
        Self {
            role,
            dock,
            popped: Vec::new(),
            file,
            saved: text,
            checked: None,
            last_pass: 0,
        }
    }

    /// The panels shown in the main window's tiles.
    pub fn docked(&self) -> Vec<Panel> {
        self.dock.iter_all_tabs().map(|(_, p)| p.clone()).collect()
    }

    /// The panels in their own windows.
    pub fn popped(&self) -> Vec<Panel> {
        self.popped.iter().map(|(p, _)| p.clone()).collect()
    }

    /// Panels that are neither in a tile nor in a window.
    pub fn closed(&self) -> Vec<Panel> {
        let open: Vec<Panel> = self.docked().into_iter().chain(self.popped()).collect();
        Panel::all(self.role)
            .into_iter()
            .filter(|p| !open.contains(p))
            .collect()
    }

    /// Shows a panel: brings its tab forward, or opens it beside the open
    /// pages, or in a new group beside the anchor.
    pub fn open(&mut self, panel: Panel) {
        if self.popped.iter().any(|(p, _)| *p == panel) {
            return;
        }
        if let Some(path) = self.dock.find_tab(&panel) {
            self.dock.set_focused_node_and_surface(path.node_path());
            let _ = self.dock.set_active_tab(path);
            return;
        }
        let page = self
            .dock
            .iter_all_tabs()
            .find(|(_, p)| matches!(p, Panel::Page(_)))
            .map(|(path, _)| path.node_path());
        if let Some(group) = page {
            self.dock.set_focused_node_and_surface(group);
            self.dock.push_to_focused_leaf(panel);
            return;
        }
        let anchor = self.role.anchor();
        let Some(path) = self.dock.find_tab(&anchor) else {
            put_back(&mut self.dock, panel, &Home::Anywhere);
            return;
        };
        // The wiki's tree keeps a narrow column; the map, more than half.
        let fraction = if anchor == Panel::Wiki { 0.24 } else { 0.55 };
        let tree = self.dock.main_surface_mut();
        let [_, new] = tree.split_right(path.node_path().node, fraction, vec![panel]);
        tree.set_focused_node(new);
    }

    /// Takes a panel away, from its tile or its window.
    pub fn close(&mut self, panel: &Panel) {
        self.popped.retain(|(p, _)| p != panel);
        if let Some(path) = self.dock.find_tab(panel) {
            self.dock.remove_tab(path);
        }
    }

    /// Takes every page away: another campaign is open.
    pub fn close_pages(&mut self) {
        self.popped.retain(|(p, _)| !matches!(p, Panel::Page(_)));
        self.dock.retain_tabs(|p| !matches!(p, Panel::Page(_)));
    }

    /// The pages shown, in tiles or windows.
    pub fn pages(&self) -> Vec<String> {
        self.docked()
            .into_iter()
            .chain(self.popped())
            .filter_map(|p| match p {
                Panel::Page(id) => Some(id),
                _ => None,
            })
            .collect()
    }

    /// Moves a panel into its own window.
    pub fn pop_out(&mut self, panel: Panel) {
        let Some(path) = self.dock.find_tab(&panel) else {
            return;
        };
        let home = home_of(&self.dock, &panel, path.node_path());
        self.dock.remove_tab(path);
        self.popped.push((panel, home));
    }

    /// Brings a panel from its window back into the tiles.
    pub fn dock_back(&mut self, panel: &Panel) {
        let Some(i) = self.popped.iter().position(|(p, _)| p == panel) else {
            return;
        };
        let (panel, home) = self.popped.remove(i);
        put_back(&mut self.dock, panel, &home);
    }

    /// The default layout again; windows close.
    pub fn reset(&mut self) {
        self.popped.clear();
        self.dock = default_dock(self.role);
    }

    /// Draws the tiles into `ui` and the popped panels in their windows.
    pub fn show(&mut self, ui: &mut Ui, lang: Lang, panels: &mut impl Panels) {
        // Not drawn last frame (another screen): the windows came back.
        let pass = ui.ctx().cumulative_pass_nr();
        if pass > self.last_pass + 1 {
            for p in self.popped() {
                self.dock_back(&p);
            }
        }
        self.last_pass = pass;

        let closed = self.closed();
        let mut viewer = Viewer {
            panels,
            lang,
            anchor: self.role.anchor(),
            closed,
            pop: Vec::new(),
            add: Vec::new(),
            reset: false,
        };
        let mut style = Style::from_egui(ui.style());
        style.main_surface_border_stroke = egui::Stroke::NONE;
        style.tab_bar.bg_fill = color::SURFACE;
        style.tab_bar.hline_color = color::BORDER;
        style.tab.active.bg_fill = color::BG;
        style.tab.focused.bg_fill = color::BG;
        style.tab.tab_body.bg_fill = color::BG;
        style.tab.tab_body.stroke = egui::Stroke::new(1.0, color::BORDER);
        style.separator.color_idle = color::BORDER;
        // Drop targets while a tab is dragged.
        style.overlay.button_color = color::SURFACE;
        style.overlay.button_border_stroke = egui::Stroke::new(1.0, color::BORDER_STRONG);
        style.overlay.selection_color = color::TEXT.gamma_multiply(0.12);
        self.dock.translations.tab_context_menu.close_button = tr(lang, Key::PanelClose).to_owned();
        if self.dock.main_surface().is_empty() {
            crate::ui::widgets::empty_state(ui, ui.max_rect(), tr(lang, Key::PanelAllOut));
        } else {
            DockArea::new(&mut self.dock)
                .id(Id::unique("workspace"))
                .style(style)
                .show_add_buttons(true)
                .show_add_popup(true)
                .show_leaf_collapse_buttons(false)
                .show_leaf_close_all_buttons(false)
                .show_inside(ui, &mut viewer);
        }
        let Viewer {
            panels,
            pop,
            add,
            reset,
            ..
        } = viewer;
        for p in pop {
            self.pop_out(p);
        }
        for (p, path) in add {
            if self.dock.leaf(path).is_ok() {
                self.dock.set_focused_node_and_surface(path);
                self.dock.push_to_focused_leaf(p);
            } else {
                put_back(&mut self.dock, p, &Home::Anywhere);
            }
        }
        if reset {
            self.reset();
        }

        let place = panels.place();
        let mut back = Vec::new();
        for panel in self.popped() {
            let name = panels.title(lang, &panel);
            let title = match &place {
                Some(place) => format!("{name} — {place}"),
                None => name,
            };
            let closing = ui.ctx().show_viewport_immediate(
                ViewportId::from_hash_of(("panel_window", &panel)),
                ViewportBuilder::default()
                    .with_title(title)
                    .with_inner_size([460.0, 640.0])
                    .with_min_inner_size([240.0, 160.0]),
                |ui, _| {
                    egui::CentralPanel::default()
                        .frame(Frame::NONE.fill(color::BG))
                        .show(ui, |ui| panel_body(ui, panels, &panel));
                    ui.ctx().input(|i| i.viewport().close_requested())
                },
            );
            if closing {
                back.push(panel);
            }
        }
        for p in back {
            self.dock_back(&p);
        }
        self.save(false);
    }

    /// Writes the layout once it changed, at most every second unless `now`.
    fn save(&mut self, now: bool) {
        let Some(file) = &self.file else {
            return;
        };
        if !now && self.checked.is_some_and(|t| t.elapsed() < SAVE_EVERY) {
            return;
        }
        self.checked = Some(Instant::now());
        // Popped panels are saved in their place: windows are not restored.
        let mut dock = self.dock.clone();
        for (p, home) in &self.popped {
            put_back(&mut dock, p.clone(), home);
        }
        let Some(text) = to_text(dock) else {
            return;
        };
        if text != self.saved {
            match std::fs::write(file, &text) {
                Ok(()) => self.saved = text,
                Err(err) => eprintln!("layout: {err}"),
            }
        }
    }
}

impl Drop for Workspace {
    /// The last second's changes too, when the app closes.
    fn drop(&mut self) {
        self.save(true);
    }
}

/// The layout as saved. Sizes are left out: they are laid out anew each
/// frame, and a group not drawn yet has infinite ones that JSON cannot hold.
fn to_text(mut dock: DockState<Panel>) -> Option<String> {
    for (_, node) in dock.iter_all_nodes_mut() {
        match node {
            Node::Leaf(leaf) => {
                leaf.rect = egui::Rect::ZERO;
                leaf.viewport = egui::Rect::ZERO;
            }
            Node::Vertical(split) | Node::Horizontal(split) => split.rect = egui::Rect::ZERO,
            Node::Empty => {}
        }
    }
    serde_json::to_string(&Saved { v: VERSION, dock }).ok()
}

/// Where a panel in a window goes back to.
#[derive(Clone, Debug, PartialEq)]
enum Home {
    /// Into the group that holds this panel.
    Beside(Panel),
    /// Its own group again: the panel was alone in its group, which shared
    /// the node `at` with the groups that hold `anchor`.
    Split {
        at: NodeIndex,
        anchor: Panel,
        split: Split,
        fraction: f32,
    },
    Anywhere,
}

/// Where `panel`, at `path`, would go back to after it leaves.
fn home_of(dock: &DockState<Panel>, panel: &Panel, path: NodePath) -> Home {
    let tree = dock.main_surface();
    if let Ok(leaf) = dock.leaf(path)
        && let Some(other) = leaf.tabs.iter().find(|p| *p != panel).cloned()
    {
        return Home::Beside(other);
    }
    let node = path.node;
    let Some(parent) = node.parent() else {
        return Home::Anywhere;
    };
    let (horizontal, f) = match &tree[parent] {
        Node::Horizontal(s) => (true, s.fraction),
        Node::Vertical(s) => (false, s.fraction),
        _ => return Home::Anywhere,
    };
    let split = match (horizontal, node.is_left()) {
        (true, true) => Split::Left,
        (true, false) => Split::Right,
        (false, true) => Split::Above,
        (false, false) => Split::Below,
    };
    // A split keeps its fraction for the left or upper child, whichever is new.
    let fraction = f;
    let other = if node.is_left() {
        parent.right()
    } else {
        parent.left()
    };
    let anchor = tree.iter().enumerate().find_map(|(i, n)| match n {
        Node::Leaf(leaf) if within(NodeIndex(i), other) => leaf.tabs.first().cloned(),
        _ => None,
    });
    match anchor {
        // Once this group leaves, the rest moves up into `parent`.
        Some(anchor) => Home::Split {
            at: parent,
            anchor,
            split,
            fraction: fraction.clamp(0.05, 0.95),
        },
        None => Home::Anywhere,
    }
}

/// Whether `node` is `top` or below it.
fn within(node: NodeIndex, top: NodeIndex) -> bool {
    let mut n = Some(node);
    while let Some(i) = n {
        if i == top {
            return true;
        }
        n = i.parent();
    }
    false
}

/// Puts a panel back home, or into the first group.
fn put_back(dock: &mut DockState<Panel>, panel: Panel, home: &Home) {
    if dock.find_tab(&panel).is_some() {
        return;
    }
    if dock.main_surface().is_empty() {
        *dock = DockState::new(vec![panel]);
        return;
    }
    match home {
        Home::Beside(other) => {
            if let Some(path) = dock.find_tab(other) {
                dock.set_focused_node_and_surface(path.node_path());
                dock.push_to_focused_leaf(panel);
                return;
            }
        }
        Home::Split {
            at,
            anchor,
            split,
            fraction,
        } => {
            let tree = dock.main_surface_mut();
            let fits = tree
                .find_tab(anchor)
                .is_some_and(|(node, _)| within(node, *at));
            if fits {
                tree.split(*at, *split, *fraction, Node::leaf(panel));
                return;
            }
        }
        Home::Anywhere => {}
    }
    dock.push_to_first_leaf(panel);
}

/// The map in the middle; the GM's scenes and wiki on the left; the game,
/// characters and combat on the right with the chat under them. The wiki's
/// tree alone: pages open beside it.
pub fn default_dock(role: Role) -> DockState<Panel> {
    if role == Role::Wiki {
        return DockState::new(vec![Panel::Wiki]);
    }
    let gm = role == Role::Gm;
    let mut dock = DockState::new(vec![Panel::Map]);
    let tree = dock.main_surface_mut();
    let mut map = NodeIndex::root();
    if gm {
        let [old, _] = tree.split_left(map, 0.2, vec![Panel::Scenes, Panel::Wiki]);
        map = old;
    }
    // The GM starts from the game to open; a player from their characters.
    let (fraction, tabs) = if gm {
        (0.66, vec![Panel::Game, Panel::Characters, Panel::Combat])
    } else {
        (0.7, vec![Panel::Characters, Panel::Game, Panel::Combat])
    };
    let [_, right] = tree.split_right(map, fraction, tabs);
    tree.split_below(right, 0.55, vec![Panel::Chat]);
    dock
}

/// A saved layout, if it is sound for this role: its anchor in it, no panel
/// twice, only the role's panels, no floating windows. Pages are not kept:
/// they are a campaign's.
fn restore(role: Role, text: &str) -> Option<DockState<Panel>> {
    let saved: Saved = serde_json::from_str(text).ok()?;
    if saved.v != VERSION || saved.dock.surfaces_count() != 1 {
        return None;
    }
    let mut dock = saved.dock;
    let mut seen = Vec::new();
    let all = Panel::all(role);
    dock.retain_tabs(|p| {
        let keep = all.contains(p) && !seen.contains(p);
        seen.push(p.clone());
        keep
    });
    dock.find_tab(&role.anchor())?;
    Some(dock)
}

/// A panel's content with the room panels have around it.
fn panel_body(ui: &mut Ui, panels: &mut impl Panels, panel: &Panel) {
    if *panel == Panel::Map {
        panels.ui(ui, panel);
        return;
    }
    Frame::NONE.inner_margin(Margin::same(12)).show(ui, |ui| {
        if panel.own_scroll() {
            ui.set_min_size(ui.available_size());
        }
        panels.ui(ui, panel);
    });
}

struct Viewer<'a, P: Panels> {
    panels: &'a mut P,
    lang: Lang,
    anchor: Panel,
    closed: Vec<Panel>,
    pop: Vec<Panel>,
    add: Vec<(Panel, NodePath)>,
    reset: bool,
}

impl<P: Panels> TabViewer for Viewer<'_, P> {
    type Tab = Panel;

    fn id(&mut self, tab: &mut Panel) -> Id {
        Id::unique(("panel", &*tab))
    }

    fn title(&mut self, tab: &mut Panel) -> WidgetText {
        self.panels.title(self.lang, tab).into()
    }

    fn ui(&mut self, ui: &mut Ui, tab: &mut Panel) {
        panel_body(ui, self.panels, tab);
    }

    fn context_menu(&mut self, ui: &mut Ui, tab: &mut Panel, _path: NodePath) {
        if ui.button(tr(self.lang, Key::PanelPopOut)).clicked() {
            self.pop.push(tab.clone());
            ui.close();
        }
        if ui.button(tr(self.lang, Key::PanelReset)).clicked() {
            self.reset = true;
            ui.close();
        }
    }

    fn is_closeable(&self, tab: &Panel) -> bool {
        // Without the map there is no table, without the tree no wiki.
        *tab != self.anchor
    }

    fn add_popup(&mut self, ui: &mut Ui, path: NodePath) {
        ui.set_min_width(160.0);
        if self.closed.is_empty() {
            ui.label(RichText::new(tr(self.lang, Key::PanelAllOpen)).color(color::TEXT_MUTED));
        }
        for p in &self.closed {
            if ui.button(p.title(self.lang)).clicked() {
                self.add.push((p.clone(), path));
                ui.close();
            }
        }
    }

    fn allowed_in_windows(&self, _tab: &mut Panel) -> bool {
        // Windows are the OS's: "Pop out" in the tab's menu.
        false
    }

    fn scroll_bars(&self, tab: &Panel) -> [bool; 2] {
        [false, !tab.own_scroll()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_layouts_hold_every_panel_once() {
        for role in [Role::Gm, Role::Player, Role::Wiki] {
            let ws = Workspace::load(role, None);
            let mut docked = ws.docked();
            let mut all = Panel::all(role);
            docked.sort_by_key(|p| format!("{p:?}"));
            all.sort_by_key(|p| format!("{p:?}"));
            assert_eq!(docked, all);
            assert!(ws.closed().is_empty());
        }
    }

    #[test]
    fn a_popped_panel_comes_back_beside_its_group() {
        let mut ws = Workspace::load(Role::Gm, None);
        ws.pop_out(Panel::Combat);
        assert_eq!(ws.popped(), vec![Panel::Combat]);
        assert!(!ws.docked().contains(&Panel::Combat));
        assert!(ws.closed().is_empty());
        ws.dock_back(&Panel::Combat);
        let game = ws.dock.find_tab(&Panel::Game).unwrap();
        let combat = ws.dock.find_tab(&Panel::Combat).unwrap();
        assert_eq!(game.node_path(), combat.node_path());
        assert!(ws.popped().is_empty());
    }

    /// The groups, their panels and splits; not which group has focus.
    fn shape(dock: &DockState<Panel>) -> Vec<String> {
        dock.main_surface()
            .iter()
            .map(|n| match n {
                Node::Leaf(l) => format!("{:?}", l.tabs),
                Node::Horizontal(s) => format!("h {}", s.fraction),
                Node::Vertical(s) => format!("v {}", s.fraction),
                Node::Empty => String::new(),
            })
            .collect()
    }

    #[test]
    fn a_panel_alone_in_its_group_gets_it_back() {
        for role in [Role::Gm, Role::Player] {
            let fresh = default_dock(role);
            let mut ws = Workspace::load(role, None);
            ws.dock = fresh.clone();
            ws.pop_out(Panel::Map);
            assert!(!ws.docked().contains(&Panel::Map));
            ws.dock_back(&Panel::Map);
            // The same tree as before: the map's own group, in its place.
            assert_eq!(shape(&ws.dock), shape(&fresh));
            ws.pop_out(Panel::Chat);
            ws.dock_back(&Panel::Chat);
            assert_eq!(shape(&ws.dock), shape(&fresh));
        }
    }

    #[test]
    fn pages_open_beside_each_other_and_close() {
        let page = |id: &str| Panel::Page(id.to_owned());
        for role in [Role::Wiki, Role::Gm] {
            let mut ws = Workspace::load(role, None);
            ws.open(page("a"));
            ws.open(page("b"));
            ws.open(page("a"));
            assert_eq!(ws.pages(), ["a", "b"]);
            let a = ws.dock.find_tab(&page("a")).unwrap();
            let b = ws.dock.find_tab(&page("b")).unwrap();
            assert_eq!(a.node_path(), b.node_path(), "one group of pages");
            let anchor = ws.dock.find_tab(&role.anchor()).unwrap();
            assert_ne!(anchor.node_path(), a.node_path());
            ws.pop_out(page("b"));
            ws.open(page("b"));
            assert_eq!(ws.popped(), [page("b")], "already in its window");
            ws.close(&page("b"));
            assert_eq!(ws.pages(), ["a"]);
            ws.close_pages();
            assert!(ws.pages().is_empty());
            assert!(ws.closed().is_empty());
        }
    }

    #[test]
    fn the_last_panel_out_and_back() {
        let mut ws = Workspace::load(Role::Player, None);
        for p in Panel::all(Role::Player) {
            ws.pop_out(p);
        }
        assert!(ws.docked().is_empty());
        ws.dock_back(&Panel::Chat);
        assert_eq!(ws.docked(), vec![Panel::Chat]);
    }

    #[test]
    fn saved_layouts_are_checked() {
        let saved = |dock: DockState<Panel>| to_text(dock).unwrap();
        // Sound: restored as is.
        assert!(restore(Role::Gm, &saved(default_dock(Role::Gm))).is_some());
        // The GM's scenes are not a player's.
        let player = restore(Role::Player, &saved(default_dock(Role::Gm))).unwrap();
        assert!(player.find_tab(&Panel::Scenes).is_none());
        assert!(player.find_tab(&Panel::Wiki).is_none());
        // Pages are a campaign's: not restored.
        let mut with_page = default_dock(Role::Wiki);
        with_page.push_to_first_leaf(Panel::Page("p".into()));
        let wiki = restore(Role::Wiki, &saved(with_page)).unwrap();
        assert_eq!(wiki.iter_all_tabs().count(), 1);
        // No map, garbage, another version: the default instead.
        assert!(restore(Role::Gm, &saved(DockState::new(vec![Panel::Chat]))).is_none());
        assert!(restore(Role::Gm, "{").is_none());
        let other = serde_json::to_string(&Saved {
            v: 99,
            dock: default_dock(Role::Gm),
        })
        .unwrap();
        assert!(restore(Role::Gm, &other).is_none());
        // A panel twice is kept once.
        let mut twice = DockState::new(vec![Panel::Map, Panel::Chat]);
        twice
            .main_surface_mut()
            .split_right(NodeIndex::root(), 0.5, vec![Panel::Chat]);
        let restored = restore(Role::Gm, &saved(twice)).unwrap();
        let chats = restored
            .iter_all_tabs()
            .filter(|(_, p)| **p == Panel::Chat)
            .count();
        assert_eq!(chats, 1);
    }

    #[test]
    fn the_layout_is_saved_beside_the_app() {
        let dir = std::env::temp_dir().join(format!("ttrpg-layout-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("layout-gm.json");
        let mut ws = Workspace::load(Role::Gm, Some(file.clone()));
        ws.pop_out(Panel::Chat);
        drop(ws);
        let again = Workspace::load(Role::Gm, Some(file));
        // Windows are not restored: the panel is back in its place.
        assert!(again.docked().contains(&Panel::Chat));
        assert!(again.popped().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
