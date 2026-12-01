//! The map of a live game: the scene with its background, grid and tokens
//! under a pannable camera, token dragging with grid snapping, pictures
//! dropped onto the window, and the GM's scene and token panels.

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use crate::i18n::{Key, Lang, tr};
use crate::images::Purpose;
use crate::map::{Grid, Scene, Token};
use crate::theme::color;
use crate::ui::canvas::Camera;
use crate::ui::files::{Picked, Picker};
use crate::ui::play::{Link, LiveState};
use crate::ui::screens::{Mode, Tool};
use crate::ui::sheet::caption;
use crate::ui::tools::{self, parse_hex};
use crate::ui::widgets;

/// How often a drag in progress is shown to the others (≤ 20 per second).
const DRAG_EVERY: Duration = Duration::from_millis(60);
/// Width of the GM's floating panels.
pub const PANEL_WIDTH: f32 = 260.0;
/// Token sizes the GM can pick, in cells.
const SIZES: [f32; 4] = [1.0, 2.0, 3.0, 4.0];

/// Map state kept between frames.
#[derive(Debug, Default)]
pub struct MapView {
    pub camera: Camera,
    /// The ruler, pings, drawings, templates and fog.
    pub tools: crate::ui::tools::ToolState,
    /// The scene the camera was last fitted to.
    fitted: Option<String>,
    /// The token the GM works with in the token panel.
    pub selected: Option<String>,
    drag: Option<Drag>,
    /// The world point at the centre of the visible map.
    pub centre: Pos2,
    new_scene: String,
    /// Edits of the panels, kept until they are sent.
    scene_name: Edit,
    /// Scene id, the stored cell size and the one in the field.
    grid_size: Option<(String, u32, u32)>,
    /// A dropped token shown where it landed until the server answers.
    landed: Option<Landed>,
    token_name: Edit,
    confirm_delete: bool,
    /// The initiative tracker card.
    pub tracker: crate::ui::combat::TrackerView,
    /// A drawing or template picked with the Select tool, to remove it.
    picked_drawing: Option<String>,
    /// A wall or door picked in the builder, to remove it.
    picked_wall: Option<String>,
    /// Scene id, the stored grid offset and the one in the fields.
    grid_offset: Option<(String, [f32; 2], [f32; 2])>,
    /// What the right-click menu is about.
    menu: Option<Menu>,
    /// The character whose sheet the map asked to show.
    pub open_sheet: Option<String>,
    /// A world point the camera should centre on next frame.
    pub look_at: Option<Pos2>,
    /// Choosing a picture for a token or the background.
    picker: Option<(Purpose, Picker)>,
    /// The folder pictures were last chosen from.
    last_dir: Option<std::path::PathBuf>,
}

/// Where the right-click menu was opened.
#[derive(Debug, Clone)]
struct Menu {
    /// World point under the pointer.
    at: Pos2,
    token: Option<String>,
    /// A wall or door under the pointer, for the GM.
    wall: Option<String>,
    confirm_delete: bool,
}

/// A text field bound to one scene or token.
#[derive(Debug, Default)]
struct Edit {
    id: String,
    /// The stored value the text started from.
    seen: String,
    text: String,
}

impl Edit {
    /// The field's text for `id`, reloaded from `value` when the object or
    /// its stored value changes.
    fn of(&mut self, id: &str, value: &str) -> &mut String {
        if self.id != id || self.seen != value {
            self.id = id.to_owned();
            self.seen = value.to_owned();
            self.text = value.to_owned();
        }
        &mut self.text
    }

    /// Puts the stored value back, after a refused edit.
    fn reset(&mut self) {
        self.text.clone_from(&self.seen);
    }
}

/// How long a position nobody confirms is trusted: an own drop waiting for
/// the server, or someone else's drag.
pub const UNCONFIRMED: Duration = Duration::from_secs(3);

#[derive(Debug)]
struct Landed {
    id: String,
    at: Pos2,
    since: Instant,
}

#[derive(Debug)]
struct Drag {
    id: String,
    /// From the pointer to the token's centre, in world pixels.
    grab: Vec2,
    at: Pos2,
    sent: Option<Instant>,
}

/// Draws the map of a live game into `rect`. `free` is the part no side
/// panel covers; the camera fits the scene into it.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    lang: Lang,
    view: &mut MapView,
    state: &mut LiveState,
    rect: Rect,
    free: Rect,
    gm: bool,
    tool: Tool,
    mode: Mode,
) {
    finish_uploads(lang, state);
    let building = gm && mode == Mode::Build;
    view.tools.notes = building;
    if gm {
        take_dropped(ui, view, state);
    }

    let response = ui.interact(free, ui.make_persistent_id("map"), Sense::click_and_drag());
    let painter = ui.painter_at(rect);

    let Some(scene) = state.map.scene.clone() else {
        view.fitted = None;
        view.selected = None;
        let key = if gm {
            Key::MapNoScenes
        } else {
            Key::MapNotShown
        };
        if state.link == Link::Online {
            widgets::empty_state(ui, free, tr(lang, key));
        }
        camera_input(ui, view, &response, rect, true);
        return;
    };
    if view.fitted.as_deref() != Some(scene.id.as_str()) {
        fit(&mut view.camera, rect, free, &scene);
        view.fitted = Some(scene.id.clone());
        view.selected = None;
        view.drag = None;
        view.landed = None;
        view.tools.reset();
    }
    // A GM's ping with focus moves the players' cameras.
    if let Some(at) = state.map.focus.take()
        && !gm
    {
        view.camera.origin = at - (free.center() - rect.min) / view.camera.zoom;
    }

    if let Some(at) = view.look_at.take() {
        view.camera.origin = at - (free.center() - rect.min) / view.camera.zoom;
    }

    // Space held: the hand pans with the left button, as in Figma.
    let typing = ui.ctx().memory(|m| m.focused().is_some());
    let hand = !typing && ui.input(|i| i.key_down(egui::Key::Space));
    if hand && response.hovered() {
        let grabbing = response.dragged_by(egui::PointerButton::Primary);
        ui.ctx().set_cursor_icon(if grabbing {
            egui::CursorIcon::Grabbing
        } else {
            egui::CursorIcon::Grab
        });
    }
    if !typing && !view.picking() && !egui::Popup::is_any_open(ui.ctx()) {
        keys(ui, view, rect, free, &scene);
    }

    // Tokens first: a press on a token starts its drag, not a pan.
    let select = tool == Tool::Select;
    // A right click that ends a wall opens no menu.
    let chaining = view.tools.chaining();
    if hand {
        view.drag = None;
    } else if select {
        tokens_input(ui, lang, view, state, &response, rect, &scene, gm, mode);
    } else {
        view.drag = None;
        tools::input(
            ui,
            &mut view.tools,
            state,
            &response,
            view.camera,
            rect,
            &scene,
            tool,
            gm,
        );
    }
    camera_input(ui, view, &response, rect, select || hand);
    if !chaining {
        context_menu(
            ui,
            lang,
            view,
            state,
            &response,
            (rect, free),
            &scene,
            gm,
            mode,
        );
    }
    view.centre = view.camera.to_world(rect, free.center());
    draw_scene(ui, &painter, view, state, rect, &scene);
    tools::draw_drawings(&painter, view.camera, rect, &scene, building);
    let picked = view.picked_wall.as_deref().filter(|_| building);
    crate::ui::walls::draw(&painter, view.camera, rect, &scene, mode, gm, picked);
    if building {
        crate::ui::lights::draw(&painter, view.camera, rect, &scene, &view.tools);
    }
    let rev = state.map.fog_rev;
    // The builder shows the whole map, without the fog.
    if !building {
        tools::draw_fog(
            ui,
            &painter,
            &mut view.tools,
            view.camera,
            rect,
            &scene,
            rev,
            gm,
            state.me.as_deref(),
            state.memory.as_deref(),
        );
    }
    draw_tokens(ui, &painter, view, state, (rect, free), &scene, gm);
    tools::draw_overlay(
        ui,
        &painter,
        lang,
        &view.tools,
        state,
        view.camera,
        rect,
        &scene,
        tool,
    );
    crate::ui::walls::overlay(
        &painter,
        &view.tools,
        view.camera,
        rect,
        tool,
        response.hovered() && !hand,
    );
    tools::text_entry(ui, lang, &mut view.tools, state, view.camera, rect, &scene);

    if select {
        picked_drawing(ui, lang, view, state, rect, &scene);
        picked_wall(ui, lang, view, state, rect, &scene);
    } else {
        view.picked_drawing = None;
        view.picked_wall = None;
    }
    let mut top = free.top();
    if building {
        top = builder_card(ui, lang, view, state, free, &scene).bottom();
    }
    if gm && let Some(token) = view.selected.as_ref().and_then(|id| scene.token(id)) {
        let token = token.clone();
        token_panel(ui, lang, view, state, free, top, &token);
    }
    pick_picture(ui, lang, view, state);
}

impl MapView {
    /// Forgets the picked token, drawing and wall.
    pub fn unpick(&mut self) {
        self.selected = None;
        self.picked_drawing = None;
        self.picked_wall = None;
        self.menu = None;
    }

    /// Whether the picture picker is open.
    pub fn picking(&self) -> bool {
        self.picker.is_some()
    }
}

/// Opens the picture picker for a token or the background.
fn choose_picture(view: &mut MapView, purpose: Purpose) {
    view.picker = Some((purpose, Picker::new(view.last_dir.clone())));
}

/// The open picture picker; a chosen file is uploaded.
fn pick_picture(ui: &Ui, lang: Lang, view: &mut MapView, state: &mut LiveState) {
    let Some((purpose, picker)) = &mut view.picker else {
        return;
    };
    let Some(picked) = picker.show(ui.ctx(), lang) else {
        return;
    };
    view.last_dir = Some(picker.dir().to_path_buf());
    if let Picked::File(path) = picked {
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        match std::fs::read(&path) {
            Ok(bytes) if state.images.can_upload() => {
                state.images.upload(ui.ctx(), purpose.clone(), name, bytes);
            }
            Ok(_) => {}
            Err(e) => state.notice = Some(format!("{} {e}", tr(lang, Key::MapUploadFailed))),
        }
    }
    view.picker = None;
}

/// How much one zoom step changes the scale.
const ZOOM_STEP: f32 = 1.25;

/// Figma's view keys: Ctrl+= and Ctrl+- zoom, Shift+0 is 100 %, Shift+1
/// fits the scene, Shift+2 the selected token.
fn keys(ui: &Ui, view: &mut MapView, rect: Rect, free: Rect, scene: &Scene) {
    use egui::{Key as K, Modifiers as M};
    let (zoom_in, zoom_out, actual, fit_all, fit_one) = ui.input_mut(|i| {
        (
            i.consume_key(M::COMMAND, K::Equals) | i.consume_key(M::COMMAND, K::Plus),
            i.consume_key(M::COMMAND, K::Minus),
            i.consume_key(M::SHIFT, K::Num0),
            i.consume_key(M::SHIFT, K::Num1),
            i.consume_key(M::SHIFT, K::Num2),
        )
    });
    let centre = free.center();
    if zoom_in {
        view.camera.zoom_at(rect, centre, ZOOM_STEP);
    }
    if zoom_out {
        view.camera.zoom_at(rect, centre, 1.0 / ZOOM_STEP);
    }
    if actual {
        let factor = 1.0 / view.camera.zoom;
        view.camera.zoom_at(rect, centre, factor);
    }
    if fit_all {
        fit(&mut view.camera, rect, free, scene);
    }
    if fit_one && let Some(t) = view.selected.as_ref().and_then(|id| scene.token(id)) {
        let cell = scene.grid.size_px as f32;
        // The token with three cells around it.
        let size = (t.w.max(t.h) + 6.0) * cell;
        view.camera.zoom = (free.width().min(free.height()) / size)
            .clamp(crate::ui::canvas::MIN_ZOOM, crate::ui::canvas::MAX_ZOOM);
        view.camera.origin = pos2(t.x, t.y) - (free.center() - rect.min) / view.camera.zoom;
    }
}

/// The right-click menu: on a token, what can be done with it; elsewhere, a
/// ping and the view.
#[allow(clippy::too_many_arguments)]
fn context_menu(
    ui: &Ui,
    lang: Lang,
    view: &mut MapView,
    state: &mut LiveState,
    response: &egui::Response,
    (rect, free): (Rect, Rect),
    scene: &Scene,
    gm: bool,
    mode: Mode,
) {
    let building = gm && mode == Mode::Build;
    if response.secondary_clicked()
        && let Some(p) = ui.input(|i| i.pointer.interact_pos())
    {
        let at = view.camera.to_world(rect, p);
        let token = token_at(view, state, scene, at).map(|t| t.id.clone());
        if gm && token.is_some() {
            view.selected.clone_from(&token);
        }
        // In play the GM reaches the doors; in the builder every wall.
        let slop = crate::ui::walls::HIT_SLOP / view.camera.zoom;
        let wall = if gm && token.is_none() {
            crate::ui::walls::wall_at(scene, at, slop, !building).map(|w| w.id.clone())
        } else {
            None
        };
        if building {
            view.picked_wall.clone_from(&wall);
        }
        view.menu = Some(Menu {
            at,
            token,
            wall,
            confirm_delete: false,
        });
    }
    let online = state.link == Link::Online;
    let mut close = false;
    response.context_menu(|ui| {
        let Some(menu) = view.menu.clone() else {
            ui.close();
            return;
        };
        ui.set_min_width(220.0);
        let token = menu.token.as_ref().and_then(|id| scene.token(id)).cloned();
        if let Some(t) = &token {
            let mine = state.me.as_ref().is_some_and(|me| t.owners.contains(me));
            ui.label(
                RichText::new(token_title(lang, t))
                    .small()
                    .color(color::TEXT_MUTED),
            );
            if let Some(cid) = &t.character_id
                && (gm || mine)
                && ui.button(tr(lang, Key::MenuOpenSheet)).clicked()
            {
                view.open_sheet = Some(cid.clone());
                close = true;
            }
            if gm {
                ui.add_enabled_ui(online, |ui| {
                    if ui
                        .add_enabled(
                            state.images.can_upload(),
                            egui::Button::new(tr(lang, Key::MapPickImage)),
                        )
                        .clicked()
                    {
                        choose_picture(
                            view,
                            Purpose::Token {
                                token_id: t.id.clone(),
                            },
                        );
                        close = true;
                    }
                    let hide = if t.hidden {
                        Key::MenuShow
                    } else {
                        Key::MenuHide
                    };
                    if ui.button(tr(lang, hide)).clicked() {
                        state
                            .live
                            .update_token(&t.id, serde_json::json!({ "hidden": !t.hidden }));
                        close = true;
                    }
                    let lock = if t.locked {
                        Key::MenuUnlock
                    } else {
                        Key::MenuLock
                    };
                    if ui.button(tr(lang, lock)).clicked() {
                        state
                            .live
                            .update_token(&t.id, serde_json::json!({ "locked": !t.locked }));
                        close = true;
                    }
                    ui.menu_button(tr(lang, Key::MapSize), |ui| {
                        for size in SIZES {
                            let on = t.w == size && t.h == size;
                            if ui
                                .add(egui::Button::selectable(on, format!("{size}×{size}")))
                                .clicked()
                            {
                                if !on {
                                    let resized = Token {
                                        w: size,
                                        h: size,
                                        ..t.clone()
                                    };
                                    let at =
                                        drop_point(&scene.grid, scene, &resized, pos2(t.x, t.y));
                                    state.live.update_token(
                                        &t.id,
                                        serde_json::json!({
                                            "w": size, "h": size, "x": at.x, "y": at.y
                                        }),
                                    );
                                }
                                close = true;
                            }
                        }
                    });
                    let combat = state
                        .map
                        .combat()
                        .filter(|c| c.scene_id == scene.id)
                        .cloned();
                    if let Some(c) = combat {
                        match c.combatants.iter().find(|x| x.token_id == t.id) {
                            Some(x) => {
                                if ui.button(tr(lang, Key::MenuRemoveCombat)).clicked() {
                                    state.live.remove_combatant(&x.id);
                                    close = true;
                                }
                            }
                            None => {
                                if ui.button(tr(lang, Key::MenuAddCombat)).clicked() {
                                    state
                                        .live
                                        .add_combatants(&scene.id, std::slice::from_ref(&t.id));
                                    close = true;
                                }
                            }
                        }
                    }
                });
            }
            ui.separator();
        }
        if let Some(w) = menu
            .wall
            .as_ref()
            .and_then(|id| scene.walls.iter().find(|w| &w.id == id))
        {
            wall_menu(ui, lang, state, scene, w, building, &mut close);
            ui.separator();
        }
        if ui
            .add_enabled(online, egui::Button::new(tr(lang, Key::MenuPingHere)))
            .clicked()
        {
            state.live.ping(&scene.id, menu.at.x, menu.at.y, false);
            close = true;
        }
        if ui
            .add(egui::Button::new(tr(lang, Key::MenuFit)).shortcut_text("Shift+1"))
            .clicked()
        {
            fit(&mut view.camera, rect, free, scene);
            close = true;
        }
        if ui
            .add(egui::Button::new(tr(lang, Key::MenuZoom100)).shortcut_text("Shift+0"))
            .clicked()
        {
            let factor = 1.0 / view.camera.zoom;
            let anchor = view.camera.to_screen(rect, menu.at);
            view.camera.zoom_at(rect, anchor, factor);
            close = true;
        }
        if gm
            && token.is_none()
            && ui
                .add_enabled(
                    online && state.images.can_upload(),
                    egui::Button::new(tr(lang, Key::MapPickBackground)),
                )
                .clicked()
        {
            choose_picture(
                view,
                Purpose::Background {
                    scene_id: scene.id.clone(),
                },
            );
            close = true;
        }
        if gm && let Some(t) = &token {
            ui.separator();
            // A second click deletes; the menu stays open between them.
            let key = if menu.confirm_delete {
                Key::MenuDeleteConfirm
            } else {
                Key::MenuDelete
            };
            if ui
                .add_enabled(
                    online,
                    egui::Button::new(RichText::new(tr(lang, key)).color(color::DANGER)),
                )
                .clicked()
            {
                if menu.confirm_delete {
                    state.live.delete_token(&t.id);
                    if view.selected.as_deref() == Some(t.id.as_str()) {
                        view.selected = None;
                    }
                    close = true;
                } else if let Some(m) = &mut view.menu {
                    m.confirm_delete = true;
                }
            }
        }
        if close {
            ui.close();
        }
    });
    if close {
        view.menu = None;
    }
}

/// What the GM can do with a wall or door: open, close and lock a door,
/// and in the builder turn a wall into a door and back, or remove it.
fn wall_menu(
    ui: &mut Ui,
    lang: Lang,
    state: &mut LiveState,
    scene: &Scene,
    w: &crate::map::Wall,
    building: bool,
    close: &mut bool,
) {
    let online = state.link == Link::Online;
    let title = if w.is_door() {
        Key::MapDoor
    } else {
        Key::MapWall
    };
    ui.label(
        RichText::new(tr(lang, title))
            .small()
            .color(color::TEXT_MUTED),
    );
    ui.add_enabled_ui(online, |ui| {
        let mut set = |ui: &mut Ui, key: Key, door: &str| {
            if ui.button(tr(lang, key)).clicked() {
                state.live.set_door(&w.id, door);
                *close = true;
            }
        };
        match w.door.as_str() {
            "closed" => {
                set(ui, Key::MenuOpenDoor, "open");
                set(ui, Key::MenuLockDoor, "locked");
            }
            "open" => set(ui, Key::MenuCloseDoor, "closed"),
            "locked" => set(ui, Key::MenuUnlockDoor, "closed"),
            _ => {}
        }
        if building {
            if w.is_door() {
                set(ui, Key::MenuMakeWall, "none");
            } else {
                set(ui, Key::MenuMakeDoor, "closed");
            }
            if ui
                .button(RichText::new(tr(lang, Key::MenuDelete)).color(color::DANGER))
                .clicked()
            {
                state
                    .live
                    .delete_walls(&scene.id, std::slice::from_ref(&w.id));
                *close = true;
            }
        }
    });
}

/// A token's name for the head of its menu.
fn token_title(lang: Lang, t: &Token) -> String {
    if t.name.trim().is_empty() {
        tr(lang, Key::MapToken).to_owned()
    } else {
        t.name.clone()
    }
}

/// The initiative tracker panel: it follows the scene the players see.
pub fn combat_panel(
    ui: &mut Ui,
    lang: Lang,
    view: &mut MapView,
    live: Option<&mut LiveState>,
    gm: bool,
) {
    let Some(state) = live else {
        crate::ui::workspace::hint(ui, tr(lang, Key::MapNeedsGame));
        return;
    };
    let scene = state
        .map
        .scene
        .clone()
        .filter(|_| state.map.showing_active());
    let Some(scene) = scene else {
        let key = if gm {
            Key::CombatOtherScene
        } else {
            Key::MapNotShown
        };
        crate::ui::workspace::hint(ui, tr(lang, key));
        return;
    };
    crate::ui::combat::show(
        ui,
        lang,
        &mut view.tracker,
        state,
        &scene,
        gm,
        &mut view.selected,
    );
}

/// Puts the whole scene in view, centred in the free area.
fn fit(camera: &mut Camera, rect: Rect, free: Rect, scene: &Scene) {
    let room = (free.size() - vec2(80.0, 120.0)).max(vec2(100.0, 100.0));
    let zoom = (room.x / scene.width)
        .min(room.y / scene.height)
        .clamp(crate::ui::canvas::MIN_ZOOM, 1.0);
    camera.zoom = zoom;
    let centre = pos2(scene.width / 2.0, scene.height / 2.0);
    camera.origin = centre - (free.center() - rect.min) / zoom;
}

/// Pan with the middle or right button (or the left one on empty space) and
/// zoom with the wheel.
/// `left` lets the left button pan too, as the Select tool does on empty space.
fn camera_input(ui: &Ui, view: &mut MapView, response: &egui::Response, rect: Rect, left: bool) {
    let left_pan = left && response.dragged_by(egui::PointerButton::Primary) && view.drag.is_none();
    if response.dragged_by(egui::PointerButton::Middle)
        || response.dragged_by(egui::PointerButton::Secondary)
        || left_pan
    {
        view.camera.pan(response.drag_delta());
    }
    if response.hovered() {
        let (scroll, zoom, pointer) =
            ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
        let anchor = pointer.unwrap_or(rect.center());
        let factor = zoom * (scroll.y / 400.0).exp();
        if (factor - 1.0).abs() > f32::EPSILON {
            view.camera.zoom_at(rect, anchor, factor);
        }
    }
}

/// Whether this client may move the token.
fn movable(token: &Token, me: Option<&String>, gm: bool) -> bool {
    gm || (!token.locked && me.is_some_and(|me| token.owners.contains(me)))
}

/// Where a token is drawn: dragged here, dragged by someone else, or stored.
fn position(view: &MapView, state: &LiveState, token: &Token) -> Pos2 {
    if let Some(d) = view.drag.as_ref().filter(|d| d.id == token.id) {
        return d.at;
    }
    if let Some(l) = view.landed.as_ref().filter(|l| l.id == token.id) {
        return l.at;
    }
    state
        .map
        .dragging
        .get(&token.id)
        .filter(|(_, since)| since.elapsed() < UNCONFIRMED)
        .map_or(pos2(token.x, token.y), |(at, _)| *at)
}

/// The token under a world point, topmost first.
fn token_at<'a>(
    view: &MapView,
    state: &LiveState,
    scene: &'a Scene,
    world: Pos2,
) -> Option<&'a Token> {
    let cell = scene.grid.size_px as f32;
    scene.tokens.iter().rev().find(|t| {
        let c = position(view, state, t);
        let half = vec2(t.w, t.h) * cell / 2.0;
        Rect::from_center_size(c, half * 2.0).contains(world)
    })
}

#[allow(clippy::too_many_arguments)]
fn tokens_input(
    ui: &Ui,
    lang: Lang,
    view: &mut MapView,
    state: &mut LiveState,
    response: &egui::Response,
    rect: Rect,
    scene: &Scene,
    gm: bool,
    mode: Mode,
) {
    let building = gm && mode == Mode::Build;
    let slop = crate::ui::walls::HIT_SLOP / view.camera.zoom;
    let online = state.link == Link::Online;
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let world = pointer.map(|p| view.camera.to_world(rect, p));
    // The drop is confirmed once the stored token is there, or forgotten.
    if let Some(l) = &view.landed {
        let confirmed = scene.token(&l.id).is_none_or(|t| pos2(t.x, t.y) == l.at);
        if confirmed || l.since.elapsed() >= UNCONFIRMED {
            view.landed = None;
        } else {
            ui.ctx().request_repaint_after(UNCONFIRMED);
        }
    }

    if response.drag_started_by(egui::PointerButton::Primary)
        && online
        && let Some(press) = ui.input(|i| i.pointer.press_origin())
    {
        let at = view.camera.to_world(rect, press);
        if let Some(t) = token_at(view, state, scene, at)
            && movable(t, state.me.as_ref(), gm)
        {
            let centre = position(view, state, t);
            view.drag = Some(Drag {
                id: t.id.clone(),
                grab: centre - at,
                at: centre,
                sent: None,
            });
            if gm {
                view.selected = Some(t.id.clone());
            }
        }
    }
    if let Some(drag) = &mut view.drag {
        if let Some(world) = world {
            drag.at = world + drag.grab;
        }
        if drag.sent.is_none_or(|t| t.elapsed() >= DRAG_EVERY) {
            state.live.drag_token(&drag.id, drag.at.x, drag.at.y);
            drag.sent = Some(Instant::now());
        }
        ui.ctx().request_repaint_after(DRAG_EVERY);
    }
    if response.drag_stopped()
        && let Some(drag) = view.drag.take()
        && let Some(t) = scene.token(&drag.id)
    {
        let to = drop_point(&scene.grid, scene, t, drag.at);
        state.live.move_token(&drag.id, to.x, to.y);
        // Shown where it was dropped until the server confirms or refuses it.
        view.landed = Some(Landed {
            id: drag.id,
            at: to,
            since: Instant::now(),
        });
    }
    // In play a door under the pointer can be opened; not under the fog
    // for a player, who must not find the doors there.
    let door = world
        .filter(|w| !building && response.hovered() && token_at(view, state, scene, *w).is_none())
        .filter(|w| gm || view.tools.sight.sees_near(scene, *w, slop))
        .and_then(|w| crate::ui::walls::wall_at(scene, w, slop, true))
        .cloned();
    if door.is_some() && view.drag.is_none() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if response.clicked()
        && let Some(world) = world
    {
        let token = token_at(view, state, scene, world).map(|t| t.id.clone());
        view.picked_wall = None;
        view.picked_drawing = None;
        if token.is_none() {
            if let Some(d) = &door {
                if online {
                    crate::ui::walls::use_door(lang, state, d);
                }
            } else if let Some(w) =
                crate::ui::walls::wall_at(scene, world, slop, false).filter(|_| building)
            {
                view.picked_wall = Some(w.id.clone());
            } else {
                // A drawing or template one may remove: notes in the builder.
                let me = state.me.as_ref();
                view.picked_drawing =
                    tools::drawing_at(scene, world, slop, |d| view.tools.may_erase(d, me, gm))
                        .map(|d| d.id.clone());
            }
        }
        view.selected = token.filter(|_| gm);
        view.confirm_delete = false;
    }
}

/// The wall or door picked in the builder: Delete or a button removes it.
fn picked_wall(
    ui: &mut Ui,
    lang: Lang,
    view: &mut MapView,
    state: &mut LiveState,
    rect: Rect,
    scene: &Scene,
) {
    let Some(w) = view
        .picked_wall
        .as_ref()
        .and_then(|id| scene.walls.iter().find(|w| &w.id == id))
    else {
        view.picked_wall = None;
        return;
    };
    let id = w.id.clone();
    let a = view.camera.to_screen(rect, w.a());
    let b = view.camera.to_screen(rect, w.b());
    let typing = ui.ctx().memory(|m| m.focused().is_some());
    let mut remove = !typing
        && ui.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace));
    egui::Area::new(egui::Id::unique("picked_wall"))
        .order(egui::Order::Middle)
        .fixed_pos(pos2(a.x.max(b.x) + 10.0, a.y.min(b.y) - 10.0))
        .show(ui.ctx(), |ui| {
            if ui
                .add_enabled(
                    state.link == Link::Online,
                    egui::Button::new(tr(lang, Key::MapRemoveWall)),
                )
                .on_hover_text(tr(lang, Key::MapRemoveDrawingHint))
                .clicked()
            {
                remove = true;
            }
        });
    if remove && state.link == Link::Online {
        state
            .live
            .delete_walls(&scene.id, std::slice::from_ref(&id));
        view.picked_wall = None;
    }
}

/// The picked drawing: an outline and a button that removes it; Delete does too.
fn picked_drawing(
    ui: &mut Ui,
    lang: Lang,
    view: &mut MapView,
    state: &mut LiveState,
    rect: Rect,
    scene: &Scene,
) {
    let Some(d) = view
        .picked_drawing
        .as_ref()
        .and_then(|id| scene.drawings.iter().find(|d| &d.id == id))
    else {
        view.picked_drawing = None;
        return;
    };
    let Some(bounds) = tools::drawing_bounds(&scene.grid, d) else {
        return;
    };
    let id = d.id.clone();
    let screen = Rect::from_min_max(
        view.camera.to_screen(rect, bounds.min),
        view.camera.to_screen(rect, bounds.max),
    )
    .expand(6.0);
    ui.painter_at(rect).rect_stroke(
        screen,
        CornerRadius::same(4),
        Stroke::new(1.5, color::TEXT),
        StrokeKind::Outside,
    );
    let typing = ui.ctx().memory(|m| m.focused().is_some());
    let key = !typing
        && ui.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace));
    let mut remove = key;
    egui::Area::new(egui::Id::unique("picked_drawing"))
        .order(egui::Order::Middle)
        .fixed_pos(pos2(screen.right() + 6.0, screen.top()))
        .show(ui.ctx(), |ui| {
            if ui
                .add_enabled(
                    state.link == Link::Online,
                    egui::Button::new(tr(lang, Key::MapRemoveDrawing)),
                )
                .on_hover_text(tr(lang, Key::MapRemoveDrawingHint))
                .clicked()
            {
                remove = true;
            }
        });
    if remove {
        state.live.delete_drawing(&id);
        view.picked_drawing = None;
    }
}

/// Where a dropped token lands: on whole cells, inside the scene.
pub fn drop_point(grid: &Grid, scene: &Scene, token: &Token, at: Pos2) -> Pos2 {
    let p = grid.snap_point(at, token.w, token.h);
    let cell = grid.size_px as f32;
    let half = vec2(token.w, token.h) * cell / 2.0;
    let clamp = |v: f32, half: f32, max: f32| {
        if 2.0 * half >= max {
            max / 2.0
        } else {
            v.clamp(half, max - half)
        }
    };
    pos2(
        clamp(p.x, half.x, scene.width),
        clamp(p.y, half.y, scene.height),
    )
}

fn draw_scene(
    ui: &Ui,
    painter: &egui::Painter,
    view: &MapView,
    state: &mut LiveState,
    rect: Rect,
    scene: &Scene,
) {
    let cam = view.camera;
    let area = Rect::from_min_max(
        cam.to_screen(rect, Pos2::ZERO),
        cam.to_screen(rect, pos2(scene.width, scene.height)),
    );
    painter.rect_filled(area, CornerRadius::ZERO, Color32::from_gray(18));
    if let Some(bg) = &scene.background
        && let Some(texture) = state.images.get(ui.ctx(), &bg.asset_id, &bg.url)
    {
        painter.image(
            texture.id(),
            area,
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    let grid = &scene.grid;
    if grid.visible {
        let cell = grid.size_px.max(1) as f32;
        let stroke = Stroke::new(1.0, grid_color(&grid.color));
        let visible = area.intersect(rect);
        let mut x = grid.offset_x;
        while x <= scene.width {
            let sx = cam.to_screen(rect, pos2(x, 0.0)).x;
            if (visible.left()..=visible.right()).contains(&sx) {
                painter.vline(sx, visible.y_range(), stroke);
            }
            x += cell;
        }
        let mut y = grid.offset_y;
        while y <= scene.height {
            let sy = cam.to_screen(rect, pos2(0.0, y)).y;
            if (visible.top()..=visible.bottom()).contains(&sy) {
                painter.hline(visible.x_range(), sy, stroke);
            }
            y += cell;
        }
    }
    painter.rect_stroke(
        area,
        CornerRadius::ZERO,
        Stroke::new(1.0, color::BORDER_STRONG),
        StrokeKind::Outside,
    );
}

/// The grid colour of a scene, see-through so the map shows.
fn grid_color(hex: &str) -> Color32 {
    let c = parse_hex(hex).unwrap_or(Color32::from_gray(200));
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 90)
}

fn draw_tokens(
    ui: &Ui,
    painter: &egui::Painter,
    view: &MapView,
    state: &mut LiveState,
    (rect, free): (Rect, Rect),
    scene: &Scene,
    gm: bool,
) {
    // The token whose turn it is in the fight on this scene.
    let turn = state
        .map
        .combats
        .get(&scene.id)
        .and_then(|c| c.turn())
        .map(|c| c.token_id.clone());
    let turn = turn.as_deref();
    let cam = view.camera;
    let cell = scene.grid.size_px as f32;
    let hover = ui
        .input(|i| i.pointer.hover_pos())
        .filter(|p| free.contains(*p))
        .map(|p| cam.to_world(rect, p));
    let hovered = hover
        .and_then(|w| token_at(view, state, scene, w))
        .map(|t| t.id.clone());
    for t in &scene.tokens {
        let centre = cam.to_screen(rect, position(view, state, t));
        let size = vec2(t.w, t.h) * cell * cam.zoom;
        let r = Rect::from_center_size(centre, size).shrink(size.min_elem() * 0.04);
        if !r.intersects(rect) {
            continue;
        }
        let alpha = if t.hidden { 0.45 } else { 1.0 };
        let owner = t
            .owners
            .first()
            .and_then(|o| state.players.iter().find(|p| &p.id == o))
            .and_then(|p| parse_hex(&p.color))
            .unwrap_or(Color32::from_gray(110));
        let texture = t
            .image
            .as_ref()
            .and_then(|img| state.images.get(ui.ctx(), &img.asset_id, &img.url));
        let round = CornerRadius::same((r.width().min(r.height()) / 2.0).min(255.0) as u8);
        match &texture {
            Some(tex) => {
                painter.image(
                    tex.id(),
                    r,
                    Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                    Color32::WHITE.gamma_multiply(alpha),
                );
            }
            None => {
                painter.rect_filled(r, round, owner.gamma_multiply(alpha));
                let initial: String = t.name.chars().take(1).collect();
                painter.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    initial.to_uppercase(),
                    FontId::proportional((r.height() * 0.45).clamp(8.0, 64.0)),
                    Color32::WHITE.gamma_multiply(alpha),
                );
            }
        }
        let selected = view.selected.as_deref() == Some(t.id.as_str());
        let ring = if turn == Some(t.id.as_str()) {
            Stroke::new(3.0, color::SUCCESS)
        } else if selected {
            Stroke::new(2.0, color::TEXT)
        } else if hovered.as_deref() == Some(t.id.as_str()) && movable(t, state.me.as_ref(), gm) {
            Stroke::new(1.5, color::TEXT_MUTED)
        } else {
            Stroke::new(1.0, Color32::from_black_alpha(160))
        };
        let ring_round = if texture.is_some() {
            CornerRadius::same(4)
        } else {
            round
        };
        painter.rect_stroke(r, ring_round, ring, StrokeKind::Outside);
        if !t.name.is_empty() && cam.zoom > 0.3 {
            let galley = painter.layout_no_wrap(
                t.name.clone(),
                FontId::proportional(12.0),
                color::TEXT.gamma_multiply(alpha),
            );
            let at = pos2(r.center().x - galley.size().x / 2.0, r.bottom() + 3.0);
            let back = Rect::from_min_size(at, galley.size()).expand2(vec2(4.0, 1.0));
            painter.rect_filled(back, CornerRadius::same(3), Color32::from_black_alpha(170));
            painter.galley(at, galley, color::TEXT);
        }
    }
}

/// Pictures dropped onto the window: the selected token's image, or the
/// background of the scene shown.
fn take_dropped(ui: &Ui, view: &MapView, state: &mut LiveState) {
    let dropped = ui.input(|i| i.raw.dropped_files.clone());
    if dropped.is_empty() || !state.images.can_upload() {
        return;
    }
    let Some(scene) = &state.map.scene else {
        return;
    };
    let purpose = match view
        .selected
        .as_ref()
        .filter(|id| scene.token(id).is_some())
    {
        Some(token_id) => Purpose::Token {
            token_id: token_id.clone(),
        },
        None => Purpose::Background {
            scene_id: scene.id.clone(),
        },
    };
    // One picture per drop: the first that can be read.
    for file in dropped {
        let name = file
            .path()
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let bytes = file
            .bytes()
            .map_err(|e| eprintln!("read {}: {e}", file.path().display()))
            .ok();
        if let Some(bytes) = bytes {
            state.images.upload(ui.ctx(), purpose, name, bytes);
            return;
        }
    }
}

/// Turns finished uploads into scene and token changes.
fn finish_uploads(lang: Lang, state: &mut LiveState) {
    for done in state.images.uploads() {
        let asset = match done.result {
            Ok(asset) => asset,
            Err(e) => {
                state.notice = Some(format!("{} {e:#}", tr(lang, Key::MapUploadFailed)));
                continue;
            }
        };
        match done.purpose {
            Purpose::Background { scene_id } => {
                let mut fields = serde_json::json!({ "backgroundAssetId": asset.id });
                // The scene takes the picture's size, so the grid lies over all of it.
                if let (Some(w), Some(h)) = (asset.width, asset.height) {
                    fields["width"] = serde_json::json!(w.clamp(100, 20000));
                    fields["height"] = serde_json::json!(h.clamp(100, 20000));
                }
                state.live.update_scene(&scene_id, fields);
            }
            Purpose::Token { token_id } => {
                state
                    .live
                    .update_token(&token_id, serde_json::json!({ "imageAssetId": asset.id }));
            }
        }
    }
}

/// A floating card at the top-left of the free area; returns its rect.
pub fn floating(ui: &mut Ui, id: &str, top_left: Pos2, add: impl FnOnce(&mut Ui)) -> Rect {
    let area = egui::Area::new(egui::Id::unique(id))
        .order(egui::Order::Middle)
        .fixed_pos(top_left)
        .constrain_to(ui.max_rect())
        .show(ui.ctx(), |ui| {
            Frame::NONE
                .fill(color::BG)
                .stroke(Stroke::new(1.0, color::BORDER))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(PANEL_WIDTH - 24.0);
                    add(ui);
                });
        });
    area.response.rect
}

/// The GM's scenes: the list, a new one, the one shown and its grid.
pub fn scenes(ui: &mut Ui, lang: Lang, view: &mut MapView, state: &mut LiveState) {
    let online = state.link == Link::Online;
    (|ui: &mut Ui| {
        let shown = state.map.scene.as_ref().map(|s| s.id.clone());
        let mut view_id = None;
        for s in &state.map.scenes {
            let active = state.map.active_id.as_deref() == Some(s.id.as_str());
            let label = if active {
                format!("● {}", s.name)
            } else {
                s.name.clone()
            };
            let here = shown.as_deref() == Some(s.id.as_str());
            let mut resp = ui.add_sized(
                vec2(ui.available_width(), 26.0),
                egui::Button::selectable(here, label),
            );
            if active {
                resp = resp.on_hover_text(tr(lang, Key::MapActive));
            }
            if resp.clicked() && !here {
                view_id = Some(s.id.clone());
            }
        }
        if let Some(id) = view_id {
            state.view(&id);
        }
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 30.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let name = crate::ui::table::valid_name(&view.new_scene);
                let button = ui.add_enabled(
                    online && name.is_some(),
                    egui::Button::new(tr(lang, Key::Create)),
                );
                let field = ui.add_enabled(
                    online,
                    egui::TextEdit::singleline(&mut view.new_scene)
                        .hint_text(tr(lang, Key::MapSceneName))
                        .desired_width(ui.available_width())
                        .margin(Margin::symmetric(8, 5)),
                );
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if let Some(name) = name
                    && (button.clicked() || enter)
                {
                    state.live.create_scene(&name);
                    view.new_scene.clear();
                }
            },
        );
        let Some(scene) = state.map.scene.clone() else {
            return;
        };
        ui.add_space(10.0);
        ui.label(caption(tr(lang, Key::MapThisScene)));
        let name = view.scene_name.of(&scene.id, &scene.name);
        let field = ui.add_enabled(
            online,
            egui::TextEdit::singleline(name)
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(8, 5)),
        );
        if field.lost_focus() {
            match crate::ui::table::valid_name(&view.scene_name.text) {
                Some(n) if n != scene.name => state
                    .live
                    .update_scene(&scene.id, serde_json::json!({ "name": n })),
                Some(_) => {}
                None => view.scene_name.reset(),
            }
        }
        if state.map.showing_active() {
            ui.label(
                RichText::new(tr(lang, Key::MapPlayersSee))
                    .small()
                    .color(color::SUCCESS),
            );
        } else if ui
            .add_enabled(online, widgets::primary_button(tr(lang, Key::MapShow)))
            .clicked()
        {
            state.live.activate_scene(&scene.id);
        }
        ui.add(
            egui::Label::new(
                RichText::new(tr(lang, Key::MapBuildHint))
                    .small()
                    .color(color::TEXT_MUTED),
            )
            .wrap(),
        );
    })(ui);
}

/// The builder's card of the scene shown: its grid and background.
fn builder_card(
    ui: &mut Ui,
    lang: Lang,
    view: &mut MapView,
    state: &mut LiveState,
    free: Rect,
    scene: &Scene,
) -> Rect {
    let online = state.link == Link::Online;
    let top_left = pos2(
        free.left() + crate::theme::size::GUTTER,
        free.top() + crate::theme::size::GUTTER,
    );
    floating(ui, "map_builder", top_left, |ui| {
        ui.label(caption(tr(lang, Key::MapThisScene)));
        ui.label(RichText::new(&scene.name).strong().color(color::TEXT));
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr(lang, Key::MapCell)).color(color::TEXT_MUTED));
            let stored = scene.grid.size_px;
            if view
                .grid_size
                .as_ref()
                .is_none_or(|(id, seen, _)| *id != scene.id || *seen != stored)
            {
                view.grid_size = Some((scene.id.clone(), stored, stored));
            }
            if let Some((_, _, px)) = &mut view.grid_size {
                let drag = ui.add_enabled(online, egui::DragValue::new(px).range(10..=500));
                let done = drag.drag_stopped() || (drag.changed() && !drag.dragged());
                if done && *px != scene.grid.size_px {
                    let mut grid = scene.grid.clone();
                    grid.size_px = *px;
                    grid.offset_x = grid.offset_x.min(*px as f32);
                    grid.offset_y = grid.offset_y.min(*px as f32);
                    state
                        .live
                        .update_scene(&scene.id, serde_json::json!({ "grid": grid }));
                }
            }
            let mut visible = scene.grid.visible;
            if ui
                .add_enabled(
                    online,
                    egui::Checkbox::new(&mut visible, tr(lang, Key::MapGrid)),
                )
                .changed()
            {
                let mut grid = scene.grid.clone();
                grid.visible = visible;
                state
                    .live
                    .update_scene(&scene.id, serde_json::json!({ "grid": grid }));
            }
        });
        // Moves the grid so its lines fall on the picture's.
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr(lang, Key::MapOffset)).color(color::TEXT_MUTED));
            let stored = [scene.grid.offset_x, scene.grid.offset_y];
            if view
                .grid_offset
                .as_ref()
                .is_none_or(|(id, seen, _)| *id != scene.id || *seen != stored)
            {
                view.grid_offset = Some((scene.id.clone(), stored, stored));
            }
            if let Some((_, _, xy)) = &mut view.grid_offset {
                let max = scene.grid.size_px as f32;
                let mut done = false;
                for (v, axis) in xy.iter_mut().zip(["X", "Y"]) {
                    let drag = ui.add_enabled(
                        online,
                        egui::DragValue::new(v)
                            .range(0.0..=max)
                            .speed(0.5)
                            .max_decimals(1)
                            .prefix(format!("{axis} ")),
                    );
                    done |= drag.drag_stopped() || (drag.changed() && !drag.dragged());
                }
                if done && *xy != stored {
                    let mut grid = scene.grid.clone();
                    grid.offset_x = xy[0];
                    grid.offset_y = xy[1];
                    state
                        .live
                        .update_scene(&scene.id, serde_json::json!({ "grid": grid }));
                }
            }
        });
        if ui
            .add_enabled(
                online && state.images.can_upload(),
                egui::Button::new(tr(lang, Key::MapPickBackground)),
            )
            .clicked()
        {
            choose_picture(
                view,
                Purpose::Background {
                    scene_id: scene.id.clone(),
                },
            );
        }
        let hint = if state.images.uploading > 0 {
            tr(lang, Key::MapUploading)
        } else {
            tr(lang, Key::MapDropBackground)
        };
        ui.add(egui::Label::new(RichText::new(hint).small().color(color::TEXT_MUTED)).wrap());
    })
}

/// A radius in cells: what it was set to, once the drag or the typing ends.
/// While it is dragged its value lives here, not in the token.
fn cells(
    ui: &mut Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    current: f32,
    enabled: bool,
) -> Option<f32> {
    let id = egui::Id::unique(("token_cells", salt));
    let mut v = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(current);
    let r = ui.add_enabled(
        enabled,
        egui::DragValue::new(&mut v)
            .speed(0.1)
            .range(0.0..=100.0)
            .max_decimals(1),
    );
    if r.dragged() || r.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, v));
    } else {
        ui.data_mut(|d| d.remove::<f32>(id));
    }
    ((r.changed() && !r.dragged()) || r.drag_stopped()).then_some(v)
}

/// The GM's selected token: name, size, visibility, delete.
fn token_panel(
    ui: &mut Ui,
    lang: Lang,
    view: &mut MapView,
    state: &mut LiveState,
    free: Rect,
    top: f32,
    token: &Token,
) {
    let online = state.link == Link::Online;
    let top_left = pos2(free.left() + crate::theme::size::GUTTER, top + 8.0);
    floating(ui, "map_token", top_left, |ui| {
        ui.label(caption(tr(lang, Key::MapToken)));
        let name = view.token_name.of(&token.id, &token.name);
        let field = ui.add_enabled(
            online,
            egui::TextEdit::singleline(name)
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(8, 5)),
        );
        if field.lost_focus() {
            let n: String = view.token_name.text.trim().chars().take(100).collect();
            if n.is_empty() {
                view.token_name.reset();
            } else if n != token.name {
                state
                    .live
                    .update_token(&token.id, serde_json::json!({ "name": n }));
            }
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr(lang, Key::MapSize)).color(color::TEXT_MUTED));
            for s in SIZES {
                let on = token.w == s && token.h == s;
                if ui
                    .add_enabled(online, egui::Button::selectable(on, format!("{s}×{s}")))
                    .clicked()
                    && !on
                    && let Some(scene) = &state.map.scene
                {
                    let resized = Token {
                        w: s,
                        h: s,
                        ..token.clone()
                    };
                    let at = drop_point(&scene.grid, scene, &resized, pos2(token.x, token.y));
                    state.live.update_token(
                        &token.id,
                        serde_json::json!({ "w": s, "h": s, "x": at.x, "y": at.y }),
                    );
                }
            }
        });
        let mut hidden = token.hidden;
        if ui
            .add_enabled(
                online,
                egui::Checkbox::new(&mut hidden, tr(lang, Key::MapHidden)),
            )
            .changed()
        {
            state
                .live
                .update_token(&token.id, serde_json::json!({ "hidden": hidden }));
        }
        let mut locked = token.locked;
        if ui
            .add_enabled(
                online,
                egui::Checkbox::new(&mut locked, tr(lang, Key::MapLocked)),
            )
            .changed()
        {
            state
                .live
                .update_token(&token.id, serde_json::json!({ "locked": locked }));
        }
        // The light it carries and how far it sees in the dark, in cells.
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr(lang, Key::ToolLight)).color(color::TEXT_MUTED));
            let bright = cells(ui, (&token.id, "bright"), token.light.bright, online);
            let dim = cells(ui, (&token.id, "dim"), token.light.dim, online);
            if bright.is_some() || dim.is_some() {
                let glow = crate::ui::lights::fixed(
                    crate::map::Glow {
                        bright: bright.unwrap_or(token.light.bright),
                        dim: dim.unwrap_or(token.light.dim),
                    },
                    bright.is_some(),
                );
                state
                    .live
                    .update_token(&token.id, serde_json::json!({ "light": glow }));
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr(lang, Key::MapDarkvision)).color(color::TEXT_MUTED));
            if let Some(d) = cells(ui, (&token.id, "dark"), token.darkvision, online) {
                state
                    .live
                    .update_token(&token.id, serde_json::json!({ "darkvision": d }));
            }
        });
        // The character the token stands for: its initiative uses its fields.
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr(lang, Key::MapCharacter)).color(color::TEXT_MUTED));
            let characters = &state.roster.characters;
            let current = token
                .character_id
                .as_ref()
                .and_then(|id| characters.iter().find(|c| &c.id == id));
            let none = tr(lang, Key::MapNoCharacter);
            let mut chosen = None;
            ui.add_enabled_ui(online, |ui| {
                egui::ComboBox::from_id_salt(("token_character", &token.id))
                    .width(ui.available_width())
                    .selected_text(current.map_or(none, |c| c.name.as_str()))
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(current.is_none(), none).clicked() {
                            chosen = Some(None);
                        }
                        for c in characters {
                            let on = current.is_some_and(|x| x.id == c.id);
                            if ui.selectable_label(on, &c.name).clicked() {
                                chosen = Some(Some(c.id.clone()));
                            }
                        }
                    });
            });
            if let Some(id) = chosen
                && id != token.character_id
            {
                state
                    .live
                    .update_token(&token.id, serde_json::json!({ "characterId": id }));
            }
        });
        if ui
            .add_enabled(
                online && state.images.can_upload(),
                egui::Button::new(tr(lang, Key::MapPickImage)),
            )
            .clicked()
        {
            choose_picture(
                view,
                Purpose::Token {
                    token_id: token.id.clone(),
                },
            );
        }
        ui.add(
            egui::Label::new(
                RichText::new(tr(lang, Key::MapDropToken))
                    .small()
                    .color(color::TEXT_MUTED),
            )
            .wrap(),
        );
        let key = if view.confirm_delete {
            Key::TableDeleteConfirm
        } else {
            Key::TableDelete
        };
        let text = RichText::new(tr(lang, key))
            .small()
            .color(if view.confirm_delete {
                color::DANGER
            } else {
                color::TEXT_MUTED
            });
        if ui
            .add_enabled(online, egui::Button::new(text).frame(false))
            .clicked()
        {
            if view.confirm_delete {
                state.live.delete_token(&token.id);
                view.selected = None;
            }
            view.confirm_delete = !view.confirm_delete;
        }
    });
}

#[cfg(test)]
fn token_grid() -> Grid {
    Grid {
        kind: "square".into(),
        size_px: 70,
        unit_ft: 5,
        offset_x: 0.0,
        offset_y: 0.0,
        color: String::new(),
        visible: true,
    }
}

/// The fields of a new token for a character, in the middle of the view.
pub fn character_token(
    scene: &Scene,
    centre: Pos2,
    name: &str,
    owner: Option<&str>,
    character_id: Option<&str>,
) -> serde_json::Value {
    let token = Token {
        id: String::new(),
        scene_id: scene.id.clone(),
        layer: "tokens".into(),
        x: centre.x,
        y: centre.y,
        w: 1.0,
        h: 1.0,
        z: 0,
        name: name.to_owned(),
        image: None,
        hidden: false,
        locked: false,
        owners: Vec::new(),
        character_id: None,
        light: Default::default(),
        darkvision: 0.0,
    };
    let at = drop_point(&scene.grid, scene, &token, centre);
    let owners: Vec<&str> = owner.into_iter().collect();
    serde_json::json!({
        "name": name, "x": at.x, "y": at.y, "w": 1, "h": 1, "owners": owners,
        "characterId": character_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene() -> Scene {
        Scene {
            id: "s1".into(),
            name: "Таверна".into(),
            width: 700.0,
            height: 350.0,
            grid: token_grid(),
            background: None,
            tokens: Vec::new(),
            fog: Default::default(),
            drawings: Vec::new(),
            walls: Vec::new(),
            lights: Vec::new(),
        }
    }

    fn token(w: f32) -> Token {
        Token {
            id: "t1".into(),
            scene_id: "s1".into(),
            layer: "tokens".into(),
            x: 0.0,
            y: 0.0,
            w,
            h: w,
            z: 0,
            name: "Ия".into(),
            image: None,
            hidden: false,
            locked: false,
            owners: vec!["p1".into()],
            character_id: None,
            light: Default::default(),
            darkvision: 0.0,
        }
    }

    #[test]
    fn dropped_tokens_snap_and_stay_inside() {
        let s = scene();
        assert_eq!(
            drop_point(&s.grid, &s, &token(1.0), pos2(100.0, 20.0)),
            pos2(105.0, 35.0)
        );
        assert_eq!(
            drop_point(&s.grid, &s, &token(2.0), pos2(-50.0, 900.0)),
            pos2(70.0, 280.0)
        );
        // Larger than the scene: centred.
        assert_eq!(
            drop_point(&s.grid, &s, &token(6.0), pos2(0.0, 0.0)).y,
            175.0
        );
    }

    #[test]
    fn owners_move_unlocked_tokens_and_the_gm_any() {
        let mut t = token(1.0);
        let me = "p1".to_owned();
        let other = "p2".to_owned();
        assert!(movable(&t, Some(&me), false));
        assert!(!movable(&t, Some(&other), false));
        t.locked = true;
        assert!(!movable(&t, Some(&me), false));
        assert!(movable(&t, None, true));
    }

    #[test]
    fn character_tokens_land_on_a_cell() {
        let v = character_token(&scene(), pos2(100.0, 100.0), "Ия", Some("p1"), Some("c1"));
        assert_eq!(v["characterId"], "c1");
        assert_eq!(v["x"], 105.0);
        assert_eq!(v["y"], 105.0);
        assert_eq!(v["owners"][0], "p1");
        assert_eq!(
            character_token(&scene(), pos2(0.0, 0.0), "Гоблин", None, None)["owners"],
            serde_json::json!([])
        );
    }

    #[test]
    fn view_keys_zoom_and_fit_like_figma() {
        use egui::{Key as K, Modifiers as M};
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let mut scene = scene();
        let mut t = token(1.0);
        t.x = 350.0;
        t.y = 175.0;
        scene.tokens.push(t);
        let mut view = MapView::default();
        let press = |view: &mut MapView, key: K, modifiers: M| {
            let input = egui::RawInput {
                screen_rect: Some(rect),
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| keys(ui, view, rect, rect, &scene));
            out.textures_delta.clear();
        };
        press(&mut view, K::Equals, M::COMMAND);
        assert!((view.camera.zoom - ZOOM_STEP).abs() < 1e-4);
        press(&mut view, K::Minus, M::COMMAND);
        press(&mut view, K::Minus, M::COMMAND);
        assert!((view.camera.zoom - 1.0 / ZOOM_STEP).abs() < 1e-4);
        press(&mut view, K::Num0, M::SHIFT);
        assert!((view.camera.zoom - 1.0).abs() < 1e-4);
        // Fit: the whole 700-wide scene in the 800-wide view, centred.
        press(&mut view, K::Num1, M::SHIFT);
        let centre = view.camera.to_world(rect, rect.center());
        assert!((centre - pos2(350.0, 175.0)).length() < 1.0, "{centre:?}");
        // The selected token, close up and centred.
        view.selected = Some("t1".into());
        press(&mut view, K::Num2, M::SHIFT);
        assert!(view.camera.zoom > 1.0);
        let centre = view.camera.to_world(rect, rect.center());
        assert!((centre - pos2(350.0, 175.0)).length() < 1.0, "{centre:?}");
    }
}
