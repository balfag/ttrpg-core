//! Lights in the map builder: placing, moving, sizing and removing them.

use eframe::egui::{self, Color32, Pos2, Rect, Response, Stroke, Ui};

use crate::i18n::{Key, Lang, tr};
use crate::map::{Glow, Light, Scene};
use crate::theme::color;
use crate::ui::canvas::Camera;
use crate::ui::play::{Link, LiveState};
use crate::ui::tools::ToolState;
use crate::ui::widgets;

/// How far from a light a click still hits it, in screen pixels.
const HIT_SLOP: f32 = 14.0;
/// A new light: a torch, as most games have it.
pub const TORCH: Glow = Glow {
    bright: 4.0,
    dim: 8.0,
};
/// The farthest a light reaches, in cells, as the server allows.
const MAX_REACH: f32 = 100.0;

const LAMP: Color32 = Color32::from_rgb(0xf5, 0xc5, 0x42);

/// The light nearest to `p` within `slop` scene pixels.
pub fn light_at(scene: &Scene, p: Pos2, slop: f32) -> Option<&Light> {
    scene
        .lights
        .iter()
        .map(|l| (l, (l.at() - p).length()))
        .filter(|(_, d)| *d <= slop)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(l, _)| l)
}

/// Where a light goes: the centre of a cell, or where it is with Ctrl; never
/// off the scene, which the server refuses.
fn snap(scene: &Scene, p: Pos2, free: bool) -> Pos2 {
    let p = if free {
        p
    } else {
        scene.grid.snap_point(p, 1.0, 1.0)
    };
    p.clamp(Pos2::ZERO, Pos2::new(scene.width, scene.height))
}

/// A glow kept sound after one of its radii changed: dim never below bright.
pub fn fixed(mut g: Glow, bright_changed: bool) -> Glow {
    g.bright = g.bright.clamp(0.0, MAX_REACH);
    g.dim = g.dim.clamp(0.0, MAX_REACH);
    if g.dim < g.bright {
        if bright_changed {
            g.dim = g.bright;
        } else {
            g.bright = g.dim;
        }
    }
    g
}

/// The Light tool: a click on the map places a light, a click on a light
/// picks it, a drag moves it, Delete removes the picked one.
pub fn input(
    ui: &Ui,
    tools: &mut ToolState,
    state: &mut LiveState,
    response: &Response,
    camera: Camera,
    rect: Rect,
    scene: &Scene,
) {
    if state.link != Link::Online {
        tools.moving = None;
        return;
    }
    let free = ui.input(|i| i.modifiers.command);
    let slop = HIT_SLOP / camera.zoom;
    let world = |p: Pos2| camera.to_world(rect, p);
    if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
        tools.to = snap(scene, world(p), free);
    }
    // The picked light may be gone.
    if let Some(id) = &tools.light
        && !scene.lights.iter().any(|l| &l.id == id)
    {
        tools.light = None;
    }
    if response.drag_started_by(egui::PointerButton::Primary)
        && let Some(press) = ui.input(|i| i.pointer.press_origin())
        && let Some(l) = light_at(scene, world(press), slop)
    {
        tools.moving = Some(l.id.clone());
        tools.light = Some(l.id.clone());
        tools.glow = Some(Glow {
            bright: l.bright,
            dim: l.dim,
        });
    }
    if response.drag_stopped()
        && let Some(id) = tools.moving.take()
    {
        state
            .live
            .update_light(&id, Some([tools.to.x, tools.to.y]), None);
    }
    if response.clicked()
        && let Some(p) = ui.input(|i| i.pointer.interact_pos())
    {
        match light_at(scene, world(p), slop) {
            Some(l) => {
                tools.light = Some(l.id.clone());
                tools.glow = Some(Glow {
                    bright: l.bright,
                    dim: l.dim,
                });
            }
            None if tools.light.is_some() => tools.light = None,
            None => {
                let glow = tools.glow.unwrap_or(TORCH);
                state
                    .live
                    .create_light(&scene.id, [tools.to.x, tools.to.y], glow);
            }
        }
    }
    if response.secondary_clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        tools.light = None;
    }
    let typing = ui.ctx().memory(|m| m.focused().is_some());
    if !typing
        && ui.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace))
        && let Some(id) = tools.light.take()
    {
        state.live.delete_light(&id);
    }
    if tools.moving.is_some() {
        ui.ctx().request_repaint();
    }
}

/// The lights, in the builder: where each shines from, its bright reach
/// filled and its dim reach outlined; the picked one ringed and drawn with
/// the radii being set.
pub fn draw(painter: &egui::Painter, camera: Camera, rect: Rect, scene: &Scene, tools: &ToolState) {
    let cell = scene.grid.size_px as f32 * camera.zoom;
    for l in &scene.lights {
        let moving = tools.moving.as_deref() == Some(l.id.as_str());
        let picked = tools.light.as_deref() == Some(l.id.as_str());
        let at = camera.to_screen(rect, if moving { tools.to } else { l.at() });
        let glow = match tools.glow {
            Some(g) if picked => g,
            _ => Glow {
                bright: l.bright,
                dim: l.dim,
            },
        };
        painter.circle_filled(at, glow.bright * cell, LAMP.gamma_multiply(0.10));
        painter.circle_stroke(
            at,
            glow.dim * cell,
            Stroke::new(1.0, LAMP.gamma_multiply(0.45)),
        );
        if picked {
            painter.circle_stroke(at, 11.0, Stroke::new(2.0, color::TEXT));
        }
        painter.circle_filled(at, 7.0, LAMP);
        painter.circle_stroke(at, 7.0, Stroke::new(1.5, Color32::from_black_alpha(160)));
    }
}

/// The options of the Light tool: the radii of the picked light, or of the
/// next one placed, and a button that removes the picked light.
pub fn options(ui: &mut Ui, lang: Lang, tools: &mut ToolState, state: &mut LiveState) {
    let online = state.link == Link::Online;
    let mut glow = tools.glow.unwrap_or(TORCH);
    let mut send = false;
    let mut bright_changed = false;
    for (key, value, bright) in [
        (Key::LightBright, &mut glow.bright, true),
        (Key::LightDim, &mut glow.dim, false),
    ] {
        ui.add_space(6.0);
        ui.label(egui::RichText::new(tr(lang, key)).color(color::TEXT_MUTED));
        let r = ui.add(
            egui::DragValue::new(value)
                .speed(0.1)
                .range(0.0..=MAX_REACH)
                .max_decimals(1),
        );
        if r.changed() {
            bright_changed = bright;
            send |= !r.dragged();
        }
        send |= r.drag_stopped();
    }
    let glow = fixed(glow, bright_changed);
    tools.glow = Some(glow);
    ui.add_space(6.0);
    match tools.light.clone() {
        Some(id) => {
            if send && online {
                state.live.update_light(&id, None, Some(glow));
            }
            if widgets::bar_toggle(ui, tr(lang, Key::LightRemove), false).clicked() && online {
                state.live.delete_light(&id);
                tools.light = None;
            }
        }
        None => {
            ui.label(egui::RichText::new(tr(lang, Key::LightHint)).color(color::TEXT_MUTED));
            ui.add_space(6.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    #[test]
    fn dim_light_never_falls_short_of_bright() {
        let g = |bright, dim| Glow { bright, dim };
        // Raising bright drags dim along; lowering dim drags bright.
        assert_eq!(fixed(g(9.0, 8.0), true), g(9.0, 9.0));
        assert_eq!(fixed(g(4.0, 3.0), false), g(3.0, 3.0));
        assert_eq!(fixed(g(-1.0, 200.0), true), g(0.0, 100.0));
    }

    #[test]
    fn clicks_find_the_nearest_light() {
        let mut s: Scene = serde_json::from_value(serde_json::json!({
            "id": "s", "name": "Crypt", "width": 700, "height": 700,
            "grid": { "type": "square", "sizePx": 70, "unitFt": 5 },
            "fog": { "enabled": true }
        }))
        .unwrap();
        for (id, x) in [("a", 100.0), ("b", 120.0)] {
            s.lights.push(Light {
                id: id.into(),
                scene_id: "s".into(),
                x,
                y: 100.0,
                bright: 4.0,
                dim: 8.0,
            });
        }
        assert_eq!(light_at(&s, pos2(113.0, 100.0), 14.0).unwrap().id, "b");
        assert!(light_at(&s, pos2(100.0, 130.0), 14.0).is_none());
    }
}
