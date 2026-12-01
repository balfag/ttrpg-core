//! The map tools besides selecting tokens: the ruler, pings, drawings, area
//! templates and the GM's fog of war, with the bar of their options.

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, ColorImage, CornerRadius, FontId, Frame, Margin, Pos2, Rect, Response,
    RichText, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2,
};
use serde_json::{Value, json};

use crate::i18n::{Key, Lang, tr};
use crate::map::{Drawing, Grid, Scene, Shape};
use crate::theme::color;
use crate::ui::canvas::Camera;
use crate::ui::play::{Link, LiveState};
use crate::ui::screens::Tool;
use crate::ui::widgets;

/// Colours to draw with; the server takes lower-case `#rrggbb`.
pub const PALETTE: [&str; 6] = [
    "#ededed", "#e5484d", "#f59e0b", "#4ade80", "#3b82f6", "#a855f7",
];
/// How often the ruler is shown to the others (≤ 20 per second).
const RULER_EVERY: Duration = Duration::from_millis(60);
/// How long a ping is drawn.
const PING_FOR: Duration = Duration::from_millis(1600);
/// Someone's ruler that has not moved for this long is gone.
const RULER_STALE: Duration = Duration::from_secs(10);
/// Points of a freehand line at most: whole pixels keep it well under the
/// server's 16 KiB of drawing data.
const MAX_STROKE: usize = 800;
/// Text size of a note on the map, in scene pixels.
const TEXT_SIZE: f32 = 28.0;
/// The longest side of the fog picture, in pixels.
const FOG_SIDE: f32 = 1024.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DrawKind {
    #[default]
    Freehand,
    Rect,
    Circle,
    Text,
    Erase,
}

impl DrawKind {
    const ALL: [DrawKind; 5] = [
        DrawKind::Freehand,
        DrawKind::Rect,
        DrawKind::Circle,
        DrawKind::Text,
        DrawKind::Erase,
    ];

    fn label(self) -> Key {
        match self {
            DrawKind::Freehand => Key::DrawFreehand,
            DrawKind::Rect => Key::DrawRect,
            DrawKind::Circle => Key::DrawCircle,
            DrawKind::Text => Key::DrawText,
            DrawKind::Erase => Key::DrawErase,
        }
    }
}

/// Area template shapes, as the protocol names them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TemplateShape {
    #[default]
    Cone,
    Sphere,
    Line,
    Cube,
}

impl TemplateShape {
    const ALL: [TemplateShape; 4] = [
        TemplateShape::Cone,
        TemplateShape::Sphere,
        TemplateShape::Line,
        TemplateShape::Cube,
    ];

    fn name(self) -> &'static str {
        match self {
            TemplateShape::Cone => "cone",
            TemplateShape::Sphere => "sphere",
            TemplateShape::Line => "line",
            TemplateShape::Cube => "cube",
        }
    }

    fn label(self) -> Key {
        match self {
            TemplateShape::Cone => Key::TemplateCone,
            TemplateShape::Sphere => Key::TemplateSphere,
            TemplateShape::Line => Key::TemplateLine,
            TemplateShape::Cube => Key::TemplateCube,
        }
    }
}

/// Options of the tools and what is being drawn right now.
#[derive(Default)]
pub struct ToolState {
    pub draw: DrawKind,
    /// Index into `PALETTE`.
    pub color: usize,
    pub template: TemplateShape,
    /// The template tool removes templates instead of placing them.
    pub erase_template: bool,
    /// The fog tool hides again instead of revealing.
    pub fog_hide: bool,
    /// The fog tool takes circles instead of rectangles.
    pub fog_circle: bool,
    /// Drawings and templates are the GM's notes, as in the map builder.
    pub notes: bool,
    /// Where the drag of the current tool started and where it is now.
    pub(crate) from: Option<Pos2>,
    pub(crate) to: Pos2,
    /// The end of the last wall laid; the next click goes on from here.
    pub(crate) chain: Option<Pos2>,
    stroke: Vec<Pos2>,
    ruler_sent: Option<Instant>,
    /// A note being typed and where it goes.
    text: Option<(Pos2, String)>,
    /// The fog picture: scene id, fog revision, for the GM, texture.
    fog: Option<(String, u64, bool, TextureHandle)>,
    /// The fog of a scene with vision.
    pub(crate) sight: crate::ui::sight::Sight,
    /// The radii of the picked light, or of the next one placed.
    pub(crate) glow: Option<crate::map::Glow>,
    /// The light picked with the Light tool, and the one being dragged.
    pub(crate) light: Option<String>,
    pub(crate) moving: Option<String>,
}

impl std::fmt::Debug for ToolState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolState")
            .field("draw", &self.draw)
            .field("template", &self.template)
            .finish_non_exhaustive()
    }
}

impl ToolState {
    /// Forgets what was half done, as when the scene or the tool changes.
    pub fn reset(&mut self) {
        self.from = None;
        self.chain = None;
        self.stroke.clear();
        self.text = None;
        self.light = None;
        self.moving = None;
    }

    /// Whether walls are being laid one after another.
    pub fn chaining(&self) -> bool {
        self.chain.is_some()
    }

    /// Whether this client may remove `d` with the tools of its mode: in the
    /// builder the GM's notes, in play the rest.
    pub fn may_erase(&self, d: &Drawing, me: Option<&String>, gm: bool) -> bool {
        d.note() == self.notes && erasable(d, me, gm)
    }

    fn color(&self) -> &'static str {
        PALETTE[self.color.min(PALETTE.len() - 1)]
    }
}

/// Feet per grid cell, five when the scene does not say.
fn unit_ft(grid: &Grid) -> f32 {
    if grid.unit_ft == 0 {
        5.0
    } else {
        grid.unit_ft as f32
    }
}

/// The distance between two points in feet, every diagonal step counting
/// as one cell, from cell to cell.
pub fn ruler_feet(grid: &Grid, from: Pos2, to: Pos2) -> f32 {
    let cell = grid.size_px.max(1) as f32;
    let a = grid.snap_point(from, 1.0, 1.0);
    let b = grid.snap_point(to, 1.0, 1.0);
    let cells = ((b.x - a.x).abs().max((b.y - a.y).abs()) / cell).round();
    cells * unit_ft(grid)
}

/// The size of a template dragged over `dist` scene pixels: whole cells in
/// feet, at least one cell.
pub fn template_feet(grid: &Grid, dist: f32) -> f32 {
    let cell = grid.size_px.max(1) as f32;
    let unit = unit_ft(grid);
    ((dist / cell).round().max(1.0) * unit).clamp(5.0, 1000.0)
}

/// What a template covers, in scene pixels.
#[derive(Debug, Clone, PartialEq)]
pub enum Outline {
    Circle(Pos2, f32),
    Polygon(Vec<Pos2>),
}

impl Outline {
    fn contains(&self, p: Pos2) -> bool {
        match self {
            Outline::Circle(c, r) => (p - *c).length() <= *r,
            Outline::Polygon(pts) => {
                let raw: Vec<[f32; 2]> = pts.iter().map(|p| [p.x, p.y]).collect();
                crate::map::in_polygon(&raw, p)
            }
        }
    }
}

/// The area of a template: a cone as wide as it is long, a line one cell
/// wide, a cube around its centre, a sphere or cylinder as a circle.
pub fn template_outline(grid: &Grid, data: &Value) -> Option<Outline> {
    let num = |k: &str| data.get(k).and_then(Value::as_f64).map(|v| v as f32);
    let (x, y, size, dir) = (
        num("x")?,
        num("y")?,
        num("size")?,
        num("direction").unwrap_or(0.0),
    );
    let px = size * grid.size_px.max(1) as f32 / unit_ft(grid);
    let o = pos2(x, y);
    let u = Vec2::angled(dir.to_radians());
    let n = vec2(-u.y, u.x);
    Some(match data.get("shape").and_then(Value::as_str)? {
        "cone" => Outline::Polygon(vec![
            o,
            o + u * px + n * px / 2.0,
            o + u * px - n * px / 2.0,
        ]),
        "line" => {
            let half = n * grid.size_px.max(1) as f32 / 2.0;
            Outline::Polygon(vec![
                o + half,
                o + u * px + half,
                o + u * px - half,
                o - half,
            ])
        }
        "cube" => {
            let (a, b) = (u * px / 2.0, n * px / 2.0);
            Outline::Polygon(vec![o - a - b, o + a - b, o + a + b, o - a + b])
        }
        "sphere" | "cylinder" => Outline::Circle(o, px),
        _ => return None,
    })
}

/// The data of a template dragged from `from` to `to`.
pub fn template_data(grid: &Grid, shape: TemplateShape, from: Pos2, to: Pos2) -> Value {
    let d = to - from;
    let size = template_feet(grid, d.length());
    let direction = d.y.atan2(d.x).to_degrees().rem_euclid(360.0);
    let at = match shape {
        // A cube grows from the point it was started at.
        TemplateShape::Cube => {
            let px = size * grid.size_px.max(1) as f32 / unit_ft(grid);
            from + Vec2::angled(direction.to_radians()) * px / 2.0
        }
        _ => from,
    };
    json!({
        "shape": shape.name(), "x": at.x, "y": at.y, "size": size, "direction": direction,
    })
}

/// Who may delete a drawing: its author and the GM.
/// Whether this client may remove a drawing: the GM any, a player their own.
pub fn erasable(d: &Drawing, me: Option<&String>, gm: bool) -> bool {
    gm || (d.author_player_id.is_some() && d.author_player_id.as_ref() == me)
}

/// The topmost drawing under a point; `slop` is the reach in scene pixels.
pub fn drawing_at(
    scene: &Scene,
    p: Pos2,
    slop: f32,
    allow: impl Fn(&Drawing) -> bool,
) -> Option<&Drawing> {
    let num = |d: &Value, k: &str| d.get(k).and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let hit = |d: &&Drawing| match d.kind.as_str() {
        "freehand" => points(&d.data)
            .windows(2)
            .any(|w| segment_distance(p, w[0], w[1]) <= slop),
        "rect" => Rect::from_min_size(
            pos2(num(&d.data, "x"), num(&d.data, "y")),
            vec2(num(&d.data, "w"), num(&d.data, "h")),
        )
        .expand(slop)
        .contains(p),
        "circle" => {
            (p - pos2(num(&d.data, "x"), num(&d.data, "y"))).length() <= num(&d.data, "r") + slop
        }
        "text" => {
            let size = num(&d.data, "size");
            let len = d
                .data
                .get("text")
                .and_then(Value::as_str)
                .map_or(0, |t| t.chars().count());
            Rect::from_min_size(
                pos2(num(&d.data, "x"), num(&d.data, "y")),
                vec2(len as f32 * size * 0.6, size * 1.2),
            )
            .expand(slop)
            .contains(p)
        }
        "template" => template_outline(&scene.grid, &d.data).is_some_and(|o| o.contains(p)),
        _ => false,
    };
    scene.drawings.iter().rev().filter(|d| allow(d)).find(hit)
}

/// The box around a drawing, in scene pixels.
pub fn drawing_bounds(grid: &Grid, d: &Drawing) -> Option<Rect> {
    let num = |k: &str| d.data.get(k).and_then(Value::as_f64).map(|v| v as f32);
    let around = |pts: &[Pos2]| {
        let first = *pts.first()?;
        Some(pts.iter().fold(Rect::from_min_max(first, first), |r, p| {
            r.union(Rect::from_min_max(*p, *p))
        }))
    };
    match d.kind.as_str() {
        "freehand" => around(&points(&d.data)),
        "rect" => Some(Rect::from_min_size(
            pos2(num("x")?, num("y")?),
            vec2(num("w")?, num("h")?),
        )),
        "circle" => Some(Rect::from_center_size(
            pos2(num("x")?, num("y")?),
            Vec2::splat(2.0 * num("r")?),
        )),
        "text" => {
            let size = num("size")?;
            let len = d
                .data
                .get("text")
                .and_then(Value::as_str)
                .map_or(0, |t| t.chars().count());
            Some(Rect::from_min_size(
                pos2(num("x")?, num("y")?),
                vec2(len as f32 * size * 0.6, size * 1.2),
            ))
        }
        "template" => match template_outline(grid, &d.data)? {
            Outline::Circle(c, r) => Some(Rect::from_center_size(c, Vec2::splat(2.0 * r))),
            Outline::Polygon(pts) => around(&pts),
        },
        _ => None,
    }
}

fn points(data: &Value) -> Vec<Pos2> {
    data.get("points")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|p| Some(pos2(p.get(0)?.as_f64()? as f32, p.get(1)?.as_f64()? as f32)))
                .collect()
        })
        .unwrap_or_default()
}

fn segment_distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() > 0.0 {
        ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + ab * t)).length()
}

/// A colour from `#rrggbb`.
pub fn parse_hex(hex: &str) -> Option<Color32> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    Some(Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

fn player_color(state: &LiveState, player_id: &str) -> Color32 {
    state
        .players
        .iter()
        .find(|p| p.id == player_id)
        .and_then(|p| parse_hex(&p.color))
        .unwrap_or(color::TEXT)
}

/// Handles the press, drag and click of every tool but Select.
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
    gm: bool,
) {
    if state.link != Link::Online || tool == Tool::Select {
        tools.reset();
        return;
    }
    if matches!(tool, Tool::Wall | Tool::Door) {
        crate::ui::walls::input(ui, tools, state, response, camera, rect, scene, tool);
        return;
    }
    if tool == Tool::Light {
        crate::ui::lights::input(ui, tools, state, response, camera, rect, scene);
        return;
    }
    // With vision there is nothing to paint the fog with.
    if tool == Tool::Fog && scene.fog.vision() {
        tools.reset();
        return;
    }
    let world = |p: Pos2| camera.to_world(rect, p);
    let pointer = ui.input(|i| i.pointer.interact_pos()).map(world);
    let drawing_text = tool == Tool::Draw && tools.draw == DrawKind::Text;
    let erasing = (tool == Tool::Draw && tools.draw == DrawKind::Erase)
        || (tool == Tool::Template && tools.erase_template);

    if response.drag_started_by(egui::PointerButton::Primary)
        && !drawing_text
        && !erasing
        && tool != Tool::Ping
        && let Some(press) = ui.input(|i| i.pointer.press_origin())
    {
        let at = world(press);
        tools.from = Some(at);
        tools.to = at;
        tools.stroke = vec![at];
        tools.ruler_sent = None;
    }
    if let Some(from) = tools.from {
        if let Some(p) = pointer {
            tools.to = p;
            let step = 4.0 / camera.zoom;
            if tools
                .stroke
                .last()
                .is_none_or(|l| (p - *l).length() >= step)
                && tools.stroke.len() < MAX_STROKE
            {
                tools.stroke.push(p);
            }
        }
        if tool == Tool::Ruler && tools.ruler_sent.is_none_or(|t| t.elapsed() >= RULER_EVERY) {
            let a = scene.grid.snap_point(from, 1.0, 1.0);
            let b = scene.grid.snap_point(tools.to, 1.0, 1.0);
            state.live.ruler(&scene.id, &[[a.x, a.y], [b.x, b.y]]);
            tools.ruler_sent = Some(Instant::now());
        }
        ui.ctx().request_repaint_after(RULER_EVERY);
    }
    if response.drag_stopped()
        && let Some(from) = tools.from.take()
    {
        let to = tools.to;
        finish(tools, state, scene, tool, from, to);
        tools.stroke.clear();
    }
    if response.clicked()
        && let Some(at) = pointer
    {
        match tool {
            Tool::Ping => {
                let focus = gm && ui.input(|i| i.modifiers.shift);
                state.live.ping(&scene.id, at.x, at.y, focus);
            }
            Tool::Draw | Tool::Template if erasing => {
                let slop = 8.0 / camera.zoom;
                if let Some(d) = drawing_at(scene, at, slop, |d| {
                    tools.may_erase(d, state.me.as_ref(), gm)
                }) {
                    let id = d.id.clone();
                    state.live.delete_drawing(&id);
                }
            }
            Tool::Draw if drawing_text => {
                // A note being typed goes onto the map before the next one starts.
                if let Some((was, text)) = tools.text.take() {
                    place_text(state, scene, tools.color(), tools.notes, was, &text);
                }
                tools.text = Some((at, String::new()));
            }
            _ => {}
        }
    }
}

/// Sends what a finished drag made.
fn finish(
    tools: &ToolState,
    state: &mut LiveState,
    scene: &Scene,
    tool: Tool,
    from: Pos2,
    to: Pos2,
) {
    let color = tools.color();
    let note = tools.notes;
    let d = to - from;
    match tool {
        Tool::Ruler => state.live.clear_ruler(&scene.id),
        Tool::Draw => match tools.draw {
            DrawKind::Freehand if tools.stroke.len() >= 2 => {
                let pts: Vec<[i32; 2]> = tools
                    .stroke
                    .iter()
                    .map(|p| [p.x.round() as i32, p.y.round() as i32])
                    .collect();
                state.live.create_drawing(
                    &scene.id,
                    "freehand",
                    json!({ "points": pts }),
                    color,
                    note,
                );
            }
            DrawKind::Rect if d.x.abs() >= 1.0 && d.y.abs() >= 1.0 => {
                let r = Rect::from_two_pos(from, to);
                state.live.create_drawing(
                    &scene.id,
                    "rect",
                    json!({ "x": r.min.x, "y": r.min.y, "w": r.width(), "h": r.height() }),
                    color,
                    note,
                );
            }
            DrawKind::Circle if d.length() >= 1.0 => {
                state.live.create_drawing(
                    &scene.id,
                    "circle",
                    json!({ "x": from.x, "y": from.y, "r": d.length() }),
                    color,
                    note,
                );
            }
            _ => {}
        },
        Tool::Template => {
            let data = template_data(&scene.grid, tools.template, from, to);
            state
                .live
                .create_drawing(&scene.id, "template", data, color, note);
        }
        Tool::Fog => {
            let shape = fog_shape(tools.fog_circle, from, to);
            if let Some(shape) = shape {
                state.live.fog_shape(&scene.id, !tools.fog_hide, &shape);
            }
        }
        _ => {}
    }
}

fn fog_shape(circle: bool, from: Pos2, to: Pos2) -> Option<Shape> {
    let d = to - from;
    if circle {
        (d.length() >= 1.0).then(|| Shape::Circle {
            x: from.x,
            y: from.y,
            r: d.length(),
        })
    } else {
        let r = Rect::from_two_pos(from, to);
        (r.width() >= 1.0 && r.height() >= 1.0).then(|| Shape::Rect {
            x: r.min.x,
            y: r.min.y,
            w: r.width(),
            h: r.height(),
        })
    }
}

/// Drawings and templates, under the tokens. Those of the other mode's
/// layer are faint: notes in play, the rest in the builder.
pub fn draw_drawings(
    painter: &egui::Painter,
    camera: Camera,
    rect: Rect,
    scene: &Scene,
    notes: bool,
) {
    let to_screen = |p: Pos2| camera.to_screen(rect, p);
    let width = (4.0 * camera.zoom).max(1.5);
    for d in &scene.drawings {
        let c = parse_hex(&d.color).unwrap_or(color::TEXT);
        let c = if d.note() == notes {
            c
        } else {
            c.gamma_multiply(0.4)
        };
        let num = |k: &str| d.data.get(k).and_then(Value::as_f64).unwrap_or(0.0) as f32;
        match d.kind.as_str() {
            "freehand" => {
                let pts: Vec<Pos2> = points(&d.data).into_iter().map(to_screen).collect();
                painter.add(egui::Shape::line(pts, Stroke::new(width, c)));
            }
            "rect" => {
                let r = Rect::from_min_max(
                    to_screen(pos2(num("x"), num("y"))),
                    to_screen(pos2(num("x") + num("w"), num("y") + num("h"))),
                );
                painter.rect_stroke(
                    r,
                    CornerRadius::ZERO,
                    Stroke::new(width, c),
                    StrokeKind::Middle,
                );
            }
            "circle" => {
                painter.circle_stroke(
                    to_screen(pos2(num("x"), num("y"))),
                    num("r") * camera.zoom,
                    Stroke::new(width, c),
                );
            }
            "text" => {
                let text = d
                    .data
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                painter.text(
                    to_screen(pos2(num("x"), num("y"))),
                    Align2::LEFT_TOP,
                    text,
                    FontId::proportional((num("size") * camera.zoom).max(4.0)),
                    c,
                );
            }
            "template" => {
                if let Some(o) = template_outline(&scene.grid, &d.data) {
                    outline(painter, camera, rect, &o, c);
                }
            }
            _ => {}
        }
    }
}

fn outline(painter: &egui::Painter, camera: Camera, rect: Rect, o: &Outline, c: Color32) {
    let fill = c.gamma_multiply(0.22);
    let stroke = Stroke::new(2.0, c);
    match o {
        Outline::Circle(centre, r) => {
            painter.circle(
                camera.to_screen(rect, *centre),
                r * camera.zoom,
                fill,
                stroke,
            );
        }
        Outline::Polygon(pts) => {
            let pts = pts.iter().map(|p| camera.to_screen(rect, *p)).collect();
            painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
        }
    }
}

/// The fog over the scene: opaque for a player, see-through for the GM.
#[allow(clippy::too_many_arguments)]
pub fn draw_fog(
    ui: &Ui,
    painter: &egui::Painter,
    tools: &mut ToolState,
    camera: Camera,
    rect: Rect,
    scene: &Scene,
    rev: u64,
    gm: bool,
    me: Option<&str>,
    memory: Option<&std::path::Path>,
) {
    if !scene.fog.enabled {
        return;
    }
    if scene.fog.vision() {
        tools
            .sight
            .draw(ui, painter, camera, rect, scene, me, gm, memory);
        return;
    }
    let fresh = tools
        .fog
        .as_ref()
        .is_some_and(|(id, r, g, _)| *id == scene.id && *r == rev && *g == gm);
    if !fresh {
        let image = fog_mask(scene, gm);
        let texture =
            ui.ctx()
                .load_texture(format!("fog-{}", scene.id), image, TextureOptions::LINEAR);
        tools.fog = Some((scene.id.clone(), rev, gm, texture));
    }
    if let Some((_, _, _, texture)) = &tools.fog {
        let area = Rect::from_min_max(
            camera.to_screen(rect, Pos2::ZERO),
            camera.to_screen(rect, pos2(scene.width, scene.height)),
        );
        painter.image(
            texture.id(),
            area,
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}

/// The fog as a picture: one pixel per few scene pixels, the steps painted
/// in order over their bounds only.
pub fn fog_mask(scene: &Scene, gm: bool) -> ColorImage {
    let scale = (FOG_SIDE / scene.width.max(scene.height)).min(0.25);
    let w = ((scene.width * scale).ceil() as usize).max(1);
    let h = ((scene.height * scale).ceil() as usize).max(1);
    let mut hidden = vec![true; w * h];
    for op in &scene.fog.ops {
        let reveal = op.op == "reveal";
        let (lo, hi) = op.shape.bounds();
        let x0 = ((lo.x * scale).floor().max(0.0) as usize).min(w);
        let x1 = ((hi.x * scale).ceil().max(0.0) as usize).min(w);
        let y0 = ((lo.y * scale).floor().max(0.0) as usize).min(h);
        let y1 = ((hi.y * scale).ceil().max(0.0) as usize).min(h);
        for j in y0..y1 {
            for i in x0..x1 {
                let p = pos2((i as f32 + 0.5) / scale, (j as f32 + 0.5) / scale);
                if op.shape.contains(p) {
                    hidden[j * w + i] = !reveal;
                }
            }
        }
    }
    let cover = if gm {
        Color32::from_black_alpha(150)
    } else {
        Color32::from_rgb(6, 6, 6)
    };
    let pixels = hidden
        .into_iter()
        .map(|h| if h { cover } else { Color32::TRANSPARENT })
        .collect();
    ColorImage::new([w, h], pixels)
}

/// What a tool shows while it works, rulers of the others, and pings.
#[allow(clippy::too_many_arguments)]
pub fn draw_overlay(
    ui: &Ui,
    painter: &egui::Painter,
    lang: Lang,
    tools: &ToolState,
    state: &mut LiveState,
    camera: Camera,
    rect: Rect,
    scene: &Scene,
    tool: Tool,
) {
    let c = parse_hex(tools.color()).unwrap_or(color::TEXT);
    let to_screen = |p: Pos2| camera.to_screen(rect, p);
    if let Some(from) = tools.from {
        let to = tools.to;
        match tool {
            Tool::Ruler => {
                let mine = state
                    .me
                    .as_deref()
                    .map_or(color::TEXT, |me| player_color(state, me));
                ruler(painter, lang, camera, rect, scene, &[from, to], mine);
            }
            Tool::Draw => match tools.draw {
                DrawKind::Freehand => {
                    let pts = tools.stroke.iter().map(|p| to_screen(*p)).collect();
                    painter.add(egui::Shape::line(
                        pts,
                        Stroke::new((4.0 * camera.zoom).max(1.5), c),
                    ));
                }
                DrawKind::Rect => {
                    painter.rect_stroke(
                        Rect::from_two_pos(to_screen(from), to_screen(to)),
                        CornerRadius::ZERO,
                        Stroke::new(2.0, c),
                        StrokeKind::Middle,
                    );
                }
                DrawKind::Circle => {
                    painter.circle_stroke(
                        to_screen(from),
                        (to - from).length() * camera.zoom,
                        Stroke::new(2.0, c),
                    );
                }
                _ => {}
            },
            Tool::Template => {
                let data = template_data(&scene.grid, tools.template, from, to);
                if let Some(o) = template_outline(&scene.grid, &data) {
                    outline(painter, camera, rect, &o, c);
                }
                let feet = data["size"].as_f64().unwrap_or(0.0);
                label(
                    painter,
                    to_screen(to),
                    &format!("{feet} {}", tr(lang, Key::MapFeet)),
                );
            }
            Tool::Fog => {
                let edge = if tools.fog_hide {
                    color::DANGER
                } else {
                    color::SUCCESS
                };
                match fog_shape(tools.fog_circle, from, to) {
                    Some(Shape::Circle { x, y, r }) => {
                        painter.circle_stroke(
                            to_screen(pos2(x, y)),
                            r * camera.zoom,
                            Stroke::new(2.0, edge),
                        );
                    }
                    Some(Shape::Rect { x, y, w, h }) => {
                        painter.rect_stroke(
                            Rect::from_min_size(to_screen(pos2(x, y)), vec2(w, h) * camera.zoom),
                            CornerRadius::ZERO,
                            Stroke::new(2.0, edge),
                            StrokeKind::Middle,
                        );
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    // The others' rulers.
    state
        .map
        .rulers
        .retain(|_, (_, since)| since.elapsed() < RULER_STALE);
    let rulers: Vec<(String, Vec<Pos2>)> = state
        .map
        .rulers
        .iter()
        .filter(|(id, _)| Some(*id) != state.me.as_ref())
        .map(|(id, (pts, _))| (id.clone(), pts.clone()))
        .collect();
    for (id, pts) in rulers {
        let c = player_color(state, &id);
        ruler(painter, lang, camera, rect, scene, &pts, c);
    }

    // Pings fade out as their rings grow.
    state.map.pings.retain(|p| p.since.elapsed() < PING_FOR);
    for p in &state.map.pings {
        let t = p.since.elapsed().as_secs_f32() / PING_FOR.as_secs_f32();
        let c = player_color(state, &p.player_id).gamma_multiply(1.0 - t);
        let at = to_screen(p.at);
        painter.circle_stroke(at, 8.0 + 40.0 * t, Stroke::new(3.0, c));
        painter.circle_filled(at, 5.0, c);
    }
    if !state.map.pings.is_empty() {
        ui.ctx().request_repaint();
    }
}

/// A ruler from cell to cell with its length in feet at the end.
fn ruler(
    painter: &egui::Painter,
    lang: Lang,
    camera: Camera,
    rect: Rect,
    scene: &Scene,
    pts: &[Pos2],
    c: Color32,
) {
    let snapped: Vec<Pos2> = pts
        .iter()
        .map(|p| scene.grid.snap_point(*p, 1.0, 1.0))
        .collect();
    let screen: Vec<Pos2> = snapped.iter().map(|p| camera.to_screen(rect, *p)).collect();
    if screen.len() < 2 {
        return;
    }
    painter.add(egui::Shape::line(screen.clone(), Stroke::new(3.0, c)));
    for p in &screen {
        painter.circle_filled(*p, 4.0, c);
    }
    let feet: f32 = snapped
        .windows(2)
        .map(|w| ruler_feet(&scene.grid, w[0], w[1]))
        .sum();
    if let Some(end) = screen.last() {
        label(painter, *end, &format!("{feet} {}", tr(lang, Key::MapFeet)));
    }
}

fn label(painter: &egui::Painter, at: Pos2, text: &str) {
    let galley = painter.layout_no_wrap(text.to_owned(), FontId::proportional(14.0), color::TEXT);
    let pos = at + vec2(12.0, -galley.size().y - 6.0);
    let back = Rect::from_min_size(pos, galley.size()).expand2(vec2(6.0, 3.0));
    painter.rect_filled(back, CornerRadius::same(4), Color32::from_black_alpha(200));
    painter.galley(pos, galley, color::TEXT);
}

/// The field for a note placed on the map; Enter puts it there.
pub fn text_entry(
    ui: &mut Ui,
    lang: Lang,
    tools: &mut ToolState,
    state: &mut LiveState,
    camera: Camera,
    rect: Rect,
    scene: &Scene,
) {
    let Some((at, text)) = &mut tools.text else {
        return;
    };
    let at = *at;
    let mut done = None;
    egui::Area::new(egui::Id::unique("map_text"))
        .order(egui::Order::Foreground)
        .fixed_pos(camera.to_screen(rect, at))
        .show(ui.ctx(), |ui| {
            Frame::NONE
                .fill(color::BG)
                .stroke(Stroke::new(1.0, color::BORDER_STRONG))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(4))
                .show(ui, |ui| {
                    let field = ui.add(
                        egui::TextEdit::singleline(text)
                            .hint_text(tr(lang, Key::DrawTextHint))
                            .char_limit(500)
                            .desired_width(220.0),
                    );
                    field.request_focus();
                    let (enter, escape) = ui.input(|i| {
                        (
                            i.key_pressed(egui::Key::Enter),
                            i.key_pressed(egui::Key::Escape),
                        )
                    });
                    if enter {
                        done = Some(true);
                    } else if escape {
                        done = Some(false);
                    }
                });
        });
    match done {
        Some(true) => {
            let text = text.clone();
            place_text(state, scene, tools.color(), tools.notes, at, &text);
            tools.text = None;
        }
        Some(false) => tools.text = None,
        None => {}
    }
}

/// Puts a typed note on the map, unless it is empty.
fn place_text(state: &mut LiveState, scene: &Scene, color: &str, note: bool, at: Pos2, text: &str) {
    let t = text.trim();
    if t.is_empty() {
        return;
    }
    state.live.create_drawing(
        &scene.id,
        "text",
        json!({ "x": at.x.round(), "y": at.y.round(), "text": t, "size": TEXT_SIZE }),
        color,
        note,
    );
}

/// The options of the current tool, in a bar above the tool bar.
pub fn options(
    ui: &mut Ui,
    lang: Lang,
    tools: &mut ToolState,
    state: &mut LiveState,
    tool: Tool,
    bottom_centre: Pos2,
    gm: bool,
) {
    let online = state.link == Link::Online;
    let scene = state
        .map
        .scene
        .as_ref()
        .map(|s| (s.id.clone(), s.fog.clone(), s.width, s.height));
    egui::Area::new(egui::Id::unique("map_tool_options"))
        .order(egui::Order::Middle)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(bottom_centre)
        .show(ui.ctx(), |ui| {
            Frame::NONE
                .fill(color::SURFACE_FLOAT)
                .stroke(Stroke::new(1.0, color::BORDER))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        match tool {
                            Tool::Ruler => hint(ui, tr(lang, Key::RulerHint)),
                            Tool::Ping => hint(
                                ui,
                                tr(lang, if gm { Key::PingHintGm } else { Key::PingHint }),
                            ),
                            Tool::Wall | Tool::Door => {
                                hint(ui, crate::ui::walls::hint(lang, tool));
                            }
                            Tool::Light => crate::ui::lights::options(ui, lang, tools, state),
                            Tool::Draw => {
                                for k in DrawKind::ALL {
                                    if widgets::bar_toggle(ui, tr(lang, k.label()), tools.draw == k)
                                        .clicked()
                                    {
                                        tools.draw = k;
                                        tools.reset();
                                    }
                                }
                                swatches(ui, tools);
                                notes_hint(ui, lang, tools);
                            }
                            Tool::Template => {
                                for s in TemplateShape::ALL {
                                    if widgets::bar_toggle(
                                        ui,
                                        tr(lang, s.label()),
                                        tools.template == s,
                                    )
                                    .clicked()
                                    {
                                        tools.template = s;
                                        tools.erase_template = false;
                                    }
                                }
                                if widgets::bar_toggle(
                                    ui,
                                    tr(lang, Key::DrawErase),
                                    tools.erase_template,
                                )
                                .clicked()
                                {
                                    tools.erase_template = !tools.erase_template;
                                }
                                swatches(ui, tools);
                                notes_hint(ui, lang, tools);
                            }
                            Tool::Fog => {
                                let Some((id, fog, w, h)) = scene.clone() else {
                                    return;
                                };
                                // The fog of the scene: none, by hand, or by sight.
                                let mode = |f: &crate::map::Fog| match (f.enabled, f.vision) {
                                    (false, _) => 0,
                                    (true, false) => 1,
                                    (true, true) => 2,
                                };
                                for (i, key) in [Key::FogNone, Key::FogManual, Key::FogVision]
                                    .into_iter()
                                    .enumerate()
                                {
                                    if widgets::bar_toggle(ui, tr(lang, key), mode(&fog) == i)
                                        .clicked()
                                        && online
                                        && mode(&fog) != i
                                    {
                                        state.live.set_fog(&id, i > 0, Some(i == 2), None);
                                    }
                                }
                                ui.add_space(8.0);
                                if fog.vision() {
                                    let mut keep = fog.explored;
                                    if ui
                                        .add_enabled(
                                            online,
                                            egui::Checkbox::new(
                                                &mut keep,
                                                tr(lang, Key::FogExplored),
                                            ),
                                        )
                                        .changed()
                                    {
                                        state.live.set_fog(&id, true, None, Some(keep));
                                    }
                                    if fog.explored
                                        && widgets::bar_toggle(ui, tr(lang, Key::FogForget), false)
                                            .clicked()
                                        && online
                                    {
                                        state.live.forget_fog(&id);
                                    }
                                    let mut night = fog.dark;
                                    if ui
                                        .add_enabled(
                                            online,
                                            egui::Checkbox::new(
                                                &mut night,
                                                tr(lang, Key::FogNight),
                                            ),
                                        )
                                        .changed()
                                    {
                                        state.live.set_night(&id, night);
                                    }
                                    return;
                                }
                                if !fog.enabled {
                                    return;
                                }
                                if widgets::bar_toggle(
                                    ui,
                                    tr(lang, Key::FogReveal),
                                    !tools.fog_hide,
                                )
                                .clicked()
                                {
                                    tools.fog_hide = false;
                                }
                                if widgets::bar_toggle(ui, tr(lang, Key::FogHide), tools.fog_hide)
                                    .clicked()
                                {
                                    tools.fog_hide = true;
                                }
                                ui.add_space(8.0);
                                if widgets::bar_toggle(
                                    ui,
                                    tr(lang, Key::DrawRect),
                                    !tools.fog_circle,
                                )
                                .clicked()
                                {
                                    tools.fog_circle = false;
                                }
                                if widgets::bar_toggle(
                                    ui,
                                    tr(lang, Key::DrawCircle),
                                    tools.fog_circle,
                                )
                                .clicked()
                                {
                                    tools.fog_circle = true;
                                }
                                ui.add_space(8.0);
                                if widgets::bar_toggle(ui, tr(lang, Key::FogRevealAll), false)
                                    .clicked()
                                    && online
                                {
                                    let all = Shape::Rect {
                                        x: 0.0,
                                        y: 0.0,
                                        w,
                                        h,
                                    };
                                    // One step instead of piling reveals up to the server's limit.
                                    state.live.reset_fog(&id);
                                    state.live.fog_shape(&id, true, &all);
                                }
                                if widgets::bar_toggle(ui, tr(lang, Key::FogHideAll), false)
                                    .clicked()
                                    && online
                                {
                                    state.live.reset_fog(&id);
                                }
                            }
                            Tool::Select => {}
                        }
                    });
                });
        });
}

/// In the builder: whom the drawings are for.
fn notes_hint(ui: &mut Ui, lang: Lang, tools: &ToolState) {
    if tools.notes {
        hint(ui, tr(lang, Key::NotesHint));
    }
}

fn hint(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(text).color(color::TEXT_MUTED));
    ui.add_space(6.0);
}

fn swatches(ui: &mut Ui, tools: &mut ToolState) {
    ui.add_space(8.0);
    for (i, hex) in PALETTE.iter().enumerate() {
        let c = parse_hex(hex).unwrap_or(color::TEXT);
        let (r, resp) = ui.allocate_exact_size(vec2(22.0, 29.0), egui::Sense::click());
        let centre = r.center();
        ui.painter().circle_filled(centre, 7.0, c);
        if tools.color == i {
            ui.painter()
                .circle_stroke(centre, 10.0, Stroke::new(1.5, color::TEXT));
        }
        if resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            tools.color = i;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> Grid {
        serde_json::from_value(json!({ "type": "square", "sizePx": 70, "unitFt": 5 })).unwrap()
    }

    #[test]
    fn rulers_count_every_diagonal_as_one_cell() {
        let g = grid();
        assert_eq!(
            ruler_feet(&g, pos2(35.0, 35.0), pos2(35.0 + 70.0 * 3.0, 35.0)),
            15.0
        );
        assert_eq!(
            ruler_feet(
                &g,
                pos2(35.0, 35.0),
                pos2(35.0 + 70.0 * 4.0, 35.0 + 70.0 * 4.0)
            ),
            20.0
        );
        assert_eq!(
            ruler_feet(&g, pos2(10.0, 10.0), pos2(60.0, 60.0)),
            0.0,
            "same cell"
        );
    }

    #[test]
    fn templates_take_whole_cells_and_point_where_dragged() {
        let g = grid();
        let data = template_data(&g, TemplateShape::Cone, pos2(0.0, 0.0), pos2(0.0, 200.0));
        assert_eq!(data["size"], 15.0);
        assert_eq!(data["direction"], 90.0);
        let Some(Outline::Polygon(pts)) = template_outline(&g, &data) else {
            panic!("cone")
        };
        assert!((pts[1].y - 210.0).abs() < 1e-3 && (pts[1].x + 105.0).abs() < 1e-3);
        let cube = template_data(&g, TemplateShape::Cube, pos2(0.0, 0.0), pos2(140.0, 0.0));
        assert_eq!(
            (cube["x"].as_f64(), cube["size"].as_f64()),
            (Some(70.0), Some(10.0))
        );
        let tiny = template_data(&g, TemplateShape::Sphere, pos2(0.0, 0.0), pos2(1.0, 0.0));
        assert_eq!(tiny["size"], 5.0);
    }

    #[test]
    fn fog_hides_all_but_what_is_revealed_last() {
        let mut scene: Scene = serde_json::from_value(json!({
            "id": "s", "name": "s", "width": 400, "height": 400,
            "grid": { "type": "square", "sizePx": 70 },
            "fog": { "enabled": true, "ops": [
                { "op": "reveal", "shape": { "type": "rect", "x": 0, "y": 0, "w": 200, "h": 400 } },
                { "op": "hide", "shape": { "type": "circle", "x": 100, "y": 100, "r": 40 } },
            ] },
        }))
        .unwrap();
        assert!(!scene.fog.hides(pos2(100.0, 300.0)));
        assert!(scene.fog.hides(pos2(100.0, 100.0)));
        assert!(scene.fog.hides(pos2(300.0, 300.0)));
        let mask = fog_mask(&scene, false);
        let at =
            |x: f32, y: f32| mask.pixels[(y * 0.25) as usize * mask.size[0] + (x * 0.25) as usize];
        assert_eq!(at(100.0, 300.0), Color32::TRANSPARENT);
        assert_ne!(at(100.0, 100.0), Color32::TRANSPARENT);
        assert_ne!(at(300.0, 300.0), Color32::TRANSPARENT);
        scene.fog.enabled = false;
        assert!(!scene.fog.hides(pos2(300.0, 300.0)));
    }

    #[test]
    fn the_longest_stroke_fits_the_servers_limit() {
        let pts = vec![[-100_000i32, -100_000i32]; MAX_STROKE];
        let data = json!({ "points": pts }).to_string();
        assert!(data.len() < 16 * 1024, "{} bytes", data.len());
    }

    #[test]
    fn erasing_finds_the_drawing_under_the_pointer() {
        let scene: Scene = serde_json::from_value(json!({
            "id": "s", "name": "s", "width": 400, "height": 400,
            "grid": { "type": "square", "sizePx": 70, "unitFt": 5 },
            "drawings": [
                { "id": "d1", "sceneId": "s", "kind": "freehand", "color": "#ededed",
                  "data": { "points": [[0, 0], [100, 0]] }, "authorPlayerId": "p1" },
                { "id": "d2", "sceneId": "s", "kind": "template", "color": "#ededed",
                  "data": { "shape": "sphere", "x": 200, "y": 200, "size": 10, "direction": 0 } },
            ],
        }))
        .unwrap();
        assert_eq!(
            drawing_at(&scene, pos2(50.0, 3.0), 5.0, |_| true).map(|d| d.id.as_str()),
            Some("d1")
        );
        assert_eq!(
            drawing_at(&scene, pos2(250.0, 200.0), 5.0, |_| true).map(|d| d.id.as_str()),
            Some("d2")
        );
        assert!(drawing_at(&scene, pos2(350.0, 50.0), 5.0, |_| true).is_none());
        let me = "p1".to_owned();
        assert!(erasable(&scene.drawings[0], Some(&me), false));
        assert!(!erasable(&scene.drawings[1], Some(&me), false), "the GM's");
        assert!(erasable(&scene.drawings[1], None, true));
    }

    #[test]
    fn drawings_have_a_box_to_pick_them_by() {
        let grid: Grid = serde_json::from_value(serde_json::json!({
            "type": "square", "sizePx": 70, "unitFt": 5, "offsetX": 0, "offsetY": 0,
            "color": "#9aa8b3", "visible": true
        }))
        .unwrap();
        let d = |kind: &str, data: serde_json::Value| Drawing {
            id: "d".into(),
            scene_id: "s".into(),
            kind: kind.into(),
            data,
            color: "#fff".into(),
            author_player_id: None,
            layer: "play".into(),
        };
        let line = d(
            "freehand",
            serde_json::json!({ "points": [[10, 40], [60, 20]] }),
        );
        assert_eq!(
            drawing_bounds(&grid, &line),
            Some(Rect::from_min_max(pos2(10.0, 20.0), pos2(60.0, 40.0)))
        );
        let sphere = d(
            "template",
            serde_json::json!({ "shape": "sphere", "x": 100, "y": 100, "size": 5 }),
        );
        assert_eq!(
            drawing_bounds(&grid, &sphere),
            Some(Rect::from_center_size(
                pos2(100.0, 100.0),
                vec2(140.0, 140.0)
            ))
        );
        assert_eq!(
            drawing_bounds(&grid, &d("rect", serde_json::json!({}))),
            None
        );
    }
}
