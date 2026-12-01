//! Walls and doors: laying them in the map builder, drawing them, and
//! opening doors in play.

use eframe::egui::{self, Color32, Pos2, Rect, Response, Stroke, Ui, Vec2};

use crate::i18n::{Key, Lang, tr};
use crate::map::{Scene, Wall};
use crate::theme::color;
use crate::ui::canvas::Camera;
use crate::ui::play::{Link, LiveState};
use crate::ui::screens::{Mode, Tool};
use crate::ui::tools::ToolState;

/// How far a wall end reaches for another wall's end, in screen pixels.
const SNAP_SLOP: f32 = 12.0;
/// How far from a wall a click still hits it, in screen pixels.
pub const HIT_SLOP: f32 = 8.0;

const WALL: Color32 = Color32::from_rgb(0xed, 0xed, 0xed);
const DOOR: Color32 = Color32::from_rgb(0xf5, 0x9e, 0x0b);
const OPEN: Color32 = Color32::from_rgb(0x4a, 0xde, 0x80);
const LOCKED: Color32 = Color32::from_rgb(0xe5, 0x48, 0x4d);

/// Where a wall end goes: onto the end of a wall nearby, else onto a grid
/// corner; `free` (Ctrl held) leaves it where it is. `slop` is in scene pixels.
pub fn snap(scene: &Scene, p: Pos2, slop: f32, free: bool) -> Pos2 {
    let near = scene
        .walls
        .iter()
        .flat_map(|w| [w.a(), w.b()])
        .map(|e| (e, (e - p).length()))
        .filter(|(_, d)| *d <= slop)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    match near {
        Some((e, _)) => e,
        None if free => p,
        // Two cells wide falls on the grid lines.
        None => scene.grid.snap_point(p, 2.0, 2.0),
    }
}

/// The wall nearest to `p` within `slop` scene pixels; only doors when
/// `doors` is set.
pub fn wall_at(scene: &Scene, p: Pos2, slop: f32, doors: bool) -> Option<&Wall> {
    scene
        .walls
        .iter()
        .filter(|w| !doors || w.is_door())
        .map(|w| (w, distance(p, w.a(), w.b())))
        .filter(|(_, d)| *d <= slop)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(w, _)| w)
}

fn distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() > 0.0 {
        ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + ab * t)).length()
}

/// What a click on a door asks for: open it or close it. A locked door
/// does not move; `None` for it.
pub fn toggled(door: &str) -> Option<&'static str> {
    match door {
        "closed" => Some("open"),
        "open" => Some("closed"),
        _ => None,
    }
}

/// Opens or closes a door clicked in play, or says it is locked.
pub fn use_door(lang: Lang, state: &mut LiveState, wall: &Wall) {
    match toggled(&wall.door) {
        Some(to) => state.live.set_door(&wall.id, to),
        None => state.notice = Some(tr(lang, Key::DoorLocked).to_owned()),
    }
}

/// The Wall and Door tools of the builder. Walls go one click after
/// another until a double click, Escape or a right click; a door is
/// dragged, or made of a wall by clicking it.
#[allow(clippy::too_many_arguments)]
pub fn input(
    ui: &Ui,
    tools: &mut ToolState,
    state: &mut LiveState,
    response: &Response,
    camera: Camera,
    rect: Rect,
    scene: &Scene,
    tool: Tool,
) {
    if state.link != Link::Online {
        tools.reset();
        return;
    }
    let free = ui.input(|i| i.modifiers.command);
    let slop = SNAP_SLOP / camera.zoom;
    let pointer = ui
        .input(|i| i.pointer.interact_pos())
        .map(|p| snap(scene, camera.to_world(rect, p), slop, free));
    if let Some(p) = pointer {
        tools.to = p;
    }
    match tool {
        Tool::Wall => {
            if response.double_clicked() || response.secondary_clicked() {
                tools.chain = None;
            } else if response.clicked()
                && let Some(p) = pointer
            {
                if let Some(a) = tools.chain
                    && a != p
                {
                    state
                        .live
                        .create_walls(&scene.id, &[([a.x, a.y, p.x, p.y], "none")]);
                }
                tools.chain = Some(p);
            }
        }
        Tool::Door => {
            if response.drag_started_by(egui::PointerButton::Primary)
                && let Some(press) = ui.input(|i| i.pointer.press_origin())
            {
                tools.from = Some(snap(scene, camera.to_world(rect, press), slop, free));
            }
            if response.drag_stopped()
                && let Some(a) = tools.from.take()
                && let Some(b) = pointer
                && a != b
            {
                state
                    .live
                    .create_walls(&scene.id, &[([a.x, a.y, b.x, b.y], "closed")]);
            }
            // A click on a wall makes it a door, and a door a wall again.
            if response.clicked()
                && let Some(p) = ui.input(|i| i.pointer.interact_pos())
            {
                let at = camera.to_world(rect, p);
                if let Some(w) = wall_at(scene, at, HIT_SLOP / camera.zoom, false) {
                    let to = if w.is_door() { "none" } else { "closed" };
                    state.live.set_door(&w.id, to);
                }
            }
        }
        _ => {}
    }
    if tools.chain.is_some() || tools.from.is_some() {
        ui.ctx().request_repaint();
    }
}

/// Walls and doors. Players see only the doors; the GM sees the walls
/// faintly in play and plainly in the builder, with `picked` outlined.
pub fn draw(
    painter: &egui::Painter,
    camera: Camera,
    rect: Rect,
    scene: &Scene,
    mode: Mode,
    gm: bool,
    picked: Option<&str>,
) {
    let to_screen = |p: Pos2| camera.to_screen(rect, p);
    let building = gm && mode == Mode::Build;
    for w in &scene.walls {
        let (a, b) = (to_screen(w.a()), to_screen(w.b()));
        if picked == Some(w.id.as_str()) {
            painter.line_segment([a, b], Stroke::new(9.0, color::TEXT.gamma_multiply(0.35)));
        }
        if w.is_door() {
            door(painter, a, b, &w.door, gm);
        } else if building {
            painter.line_segment([a, b], Stroke::new(3.0, WALL));
            painter.circle_filled(a, 3.0, WALL);
            painter.circle_filled(b, 3.0, WALL);
        } else if gm {
            painter.line_segment([a, b], Stroke::new(2.0, WALL.gamma_multiply(0.35)));
        }
    }
}

/// A door between screen points: a thick bar when shut, its two jambs when
/// open; a locked one is red for the GM and looks shut to players.
fn door(painter: &egui::Painter, a: Pos2, b: Pos2, state: &str, gm: bool) {
    let along = (b - a).normalized();
    let across = Vec2::new(-along.y, along.x) * 5.0;
    let jamb = |p: Pos2, c: Color32| {
        painter.line_segment([p - across, p + across], Stroke::new(2.5, c));
    };
    match state {
        "open" => {
            painter.line_segment([a, b], Stroke::new(1.0, OPEN.gamma_multiply(0.5)));
            jamb(a, OPEN);
            jamb(b, OPEN);
            let len = (b - a).length();
            let stub = along * (len * 0.2).min(12.0);
            painter.line_segment([a, a + stub], Stroke::new(2.0, OPEN));
            painter.line_segment([b, b - stub], Stroke::new(2.0, OPEN));
        }
        _ => {
            let c = if state == "locked" && gm {
                LOCKED
            } else {
                DOOR
            };
            painter.line_segment([a, b], Stroke::new(6.0, c));
            jamb(a, c);
            jamb(b, c);
        }
    }
}

/// What the Wall and Door tools show while they work: the next wall, the
/// door being dragged, and where a click would land.
pub fn overlay(
    painter: &egui::Painter,
    tools: &ToolState,
    camera: Camera,
    rect: Rect,
    tool: Tool,
    hovered: bool,
) {
    let to_screen = |p: Pos2| camera.to_screen(rect, p);
    let at = to_screen(tools.to);
    match tool {
        Tool::Wall => {
            if let Some(a) = tools.chain {
                painter.line_segment(
                    [to_screen(a), at],
                    Stroke::new(3.0, WALL.gamma_multiply(0.7)),
                );
                painter.circle_filled(to_screen(a), 3.0, WALL);
            }
        }
        Tool::Door => {
            if let Some(a) = tools.from {
                painter.line_segment(
                    [to_screen(a), at],
                    Stroke::new(6.0, DOOR.gamma_multiply(0.7)),
                );
            }
        }
        _ => return,
    }
    if hovered {
        painter.circle_stroke(at, 5.0, Stroke::new(1.5, color::TEXT));
    }
}

/// The hint of the Wall and Door tools.
pub fn hint(lang: Lang, tool: Tool) -> &'static str {
    match tool {
        Tool::Door => tr(lang, Key::DoorHint),
        _ => tr(lang, Key::WallHint),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::Grid;
    use eframe::egui::pos2;

    fn scene(walls: Vec<Wall>) -> Scene {
        Scene {
            id: "s".into(),
            name: "Склеп".into(),
            width: 700.0,
            height: 700.0,
            grid: serde_json::from_value::<Grid>(
                serde_json::json!({ "type": "square", "sizePx": 70, "unitFt": 5 }),
            )
            .unwrap(),
            background: None,
            tokens: Vec::new(),
            fog: Default::default(),
            drawings: Vec::new(),
            walls,
            lights: Vec::new(),
        }
    }

    fn wall(id: &str, c: [f32; 4], door: &str) -> Wall {
        Wall {
            id: id.into(),
            scene_id: "s".into(),
            c,
            door: door.into(),
        }
    }

    #[test]
    fn wall_ends_snap_to_walls_then_to_the_grid() {
        let s = scene(vec![wall("w", [10.0, 10.0, 140.0, 10.0], "none")]);
        // A wall end nearby wins over the grid.
        assert_eq!(snap(&s, pos2(14.0, 6.0), 8.0, false), pos2(10.0, 10.0));
        // Elsewhere the nearest grid corner, unless placed freely.
        assert_eq!(snap(&s, pos2(80.0, 200.0), 8.0, false), pos2(70.0, 210.0));
        assert_eq!(snap(&s, pos2(80.0, 200.0), 8.0, true), pos2(80.0, 200.0));
    }

    #[test]
    fn clicks_find_the_nearest_wall_or_door() {
        let s = scene(vec![
            wall("w", [0.0, 0.0, 140.0, 0.0], "none"),
            wall("d", [0.0, 10.0, 140.0, 10.0], "closed"),
        ]);
        assert_eq!(wall_at(&s, pos2(70.0, 3.0), 8.0, false).unwrap().id, "w");
        assert_eq!(wall_at(&s, pos2(70.0, 3.0), 8.0, true).unwrap().id, "d");
        assert!(wall_at(&s, pos2(70.0, 40.0), 8.0, false).is_none());
        // Past its end a wall is out of reach.
        assert!(wall_at(&s, pos2(160.0, 0.0), 8.0, false).is_none());
    }

    #[test]
    fn doors_open_and_close_but_not_when_locked() {
        assert_eq!(toggled("closed"), Some("open"));
        assert_eq!(toggled("open"), Some("closed"));
        assert_eq!(toggled("locked"), None);
        assert_eq!(toggled("none"), None);
    }
}
