//! The map of a live game as the protocol describes it: the scene this
//! client looks at, with its grid, background and tokens, and how events
//! change it. Drawing and input live in `ui::map`.

use std::collections::HashMap;
use std::time::Instant;

use eframe::egui::{Pos2, pos2};
use serde::Deserialize;
use serde_json::Value;

/// The grid of a scene.
#[derive(Debug, Clone, PartialEq, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Grid {
    #[serde(rename = "type")]
    pub kind: String,
    pub size_px: u32,
    #[serde(default)]
    pub unit_ft: u32,
    #[serde(default)]
    pub offset_x: f32,
    #[serde(default)]
    pub offset_y: f32,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub visible: bool,
}

impl Grid {
    /// `x` snapped so a token `cells` wide sits on whole cells: odd sizes on
    /// cell centres, even sizes on grid lines.
    pub fn snap(&self, x: f32, offset: f32, cells: f32) -> f32 {
        let size = self.size_px.max(1) as f32;
        let half = cells * size / 2.0;
        offset + ((x - offset - half) / size).round() * size + half
    }

    pub fn snap_point(&self, p: Pos2, w: f32, h: f32) -> Pos2 {
        pos2(
            self.snap(p.x, self.offset_x, w),
            self.snap(p.y, self.offset_y, h),
        )
    }
}

/// An uploaded file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetRef {
    pub asset_id: String,
    pub url: String,
}

/// A token as this client sees it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Token {
    pub id: String,
    pub scene_id: String,
    #[serde(default)]
    pub layer: String,
    /// Centre in scene pixels.
    pub x: f32,
    pub y: f32,
    /// Size in cells.
    pub w: f32,
    pub h: f32,
    #[serde(default)]
    pub z: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub image: Option<AssetRef>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub owners: Vec<String>,
    /// The character the token stands for: its initiative is rolled by the
    /// game system with the character's fields.
    #[serde(default)]
    pub character_id: Option<String>,
    /// The light it carries, in cells.
    #[serde(default)]
    pub light: Glow,
    /// How far it sees with no light, in cells.
    #[serde(default)]
    pub darkvision: f32,
}

/// How far a light reaches, in cells: bright, then dim up to `dim`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize, serde::Serialize)]
pub struct Glow {
    #[serde(default)]
    pub bright: f32,
    #[serde(default)]
    pub dim: f32,
}

/// A light of a scene, placed in the map builder.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Light {
    pub id: String,
    pub scene_id: String,
    /// Where it shines from, in scene pixels.
    pub x: f32,
    pub y: f32,
    /// Radii in cells.
    #[serde(default)]
    pub bright: f32,
    #[serde(default)]
    pub dim: f32,
}

impl Light {
    pub fn at(&self) -> Pos2 {
        pos2(self.x, self.y)
    }
}

/// A participant of a fight, as this client sees it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Combatant {
    pub id: String,
    pub token_id: String,
    /// Empty when the GM keeps the name back.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub initiative: Option<i32>,
    #[serde(default)]
    pub hidden: bool,
}

/// The initiative tracker of a scene; combatants are in turn order.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Combat {
    pub scene_id: String,
    pub round: u32,
    /// `None` before the first turn, or while a hidden participant acts.
    #[serde(default)]
    pub turn_combatant_id: Option<String>,
    #[serde(default)]
    pub combatants: Vec<Combatant>,
}

impl Combat {
    pub fn turn(&self) -> Option<&Combatant> {
        let id = self.turn_combatant_id.as_ref()?;
        self.combatants.iter().find(|c| &c.id == id)
    }

    /// Whether `token_id` takes part.
    pub fn has_token(&self, token_id: &str) -> bool {
        self.combatants.iter().any(|c| c.token_id == token_id)
    }
}

/// A figure of the fog of war, in scene pixels.
#[derive(Debug, Clone, PartialEq, Deserialize, serde::Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Shape {
    /// `x`, `y` is the top-left corner.
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    Circle {
        x: f32,
        y: f32,
        r: f32,
    },
    Polygon {
        points: Vec<[f32; 2]>,
    },
}

impl Shape {
    /// Whether a point is inside; the edge counts as inside.
    pub fn contains(&self, p: Pos2) -> bool {
        match self {
            Shape::Rect { x, y, w, h } => p.x >= *x && p.x <= x + w && p.y >= *y && p.y <= y + h,
            Shape::Circle { x, y, r } => (p - pos2(*x, *y)).length_sq() <= r * r,
            Shape::Polygon { points } => in_polygon(points, p),
        }
    }

    /// The smallest rectangle around the figure: min and max corners.
    pub fn bounds(&self) -> (Pos2, Pos2) {
        match self {
            Shape::Rect { x, y, w, h } => (pos2(*x, *y), pos2(x + w, y + h)),
            Shape::Circle { x, y, r } => (pos2(x - r, y - r), pos2(x + r, y + r)),
            Shape::Polygon { points } => points.iter().fold(
                (pos2(f32::MAX, f32::MAX), pos2(f32::MIN, f32::MIN)),
                |(lo, hi), [x, y]| {
                    (
                        pos2(lo.x.min(*x), lo.y.min(*y)),
                        pos2(hi.x.max(*x), hi.y.max(*y)),
                    )
                },
            ),
        }
    }
}

/// Even-odd rule, like the server.
pub fn in_polygon(points: &[[f32; 2]], p: Pos2) -> bool {
    let mut inside = false;
    let n = points.len();
    for i in 0..n {
        let [xi, yi] = points[i];
        let [xj, yj] = points[(i + n - 1) % n];
        if (yi > p.y) != (yj > p.y) && p.x < (xj - xi) * (p.y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
    }
    inside
}

/// One step of the fog: a figure revealed or hidden again.
#[derive(Debug, Clone, PartialEq, Deserialize, serde::Serialize)]
pub struct FogOp {
    /// `reveal` or `hide`.
    pub op: String,
    pub shape: Shape,
}

/// The fog of war of a scene: with it on, everything is hidden except what
/// the steps, in order, reveal.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Fog {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub ops: Vec<FogOp>,
    /// With `enabled`: players see what their tokens see past the walls,
    /// and the steps do not count.
    #[serde(default)]
    pub vision: bool,
    /// With vision: players keep, greyed, the places they saw.
    #[serde(default)]
    pub explored: bool,
    /// Grows when the GM makes the players forget what they explored.
    #[serde(default)]
    pub epoch: i64,
    /// With vision: night, players see only what is lit or within darkvision.
    #[serde(default)]
    pub dark: bool,
}

impl Fog {
    /// Whether players see by the sight of their tokens.
    pub fn vision(&self) -> bool {
        self.enabled && self.vision
    }

    /// Whether a point is covered by the steps: the last step containing it
    /// decides. With vision the sight decides instead (`ui::sight`).
    pub fn hides(&self, p: Pos2) -> bool {
        self.enabled
            && self
                .ops
                .iter()
                .rev()
                .find(|o| o.shape.contains(p))
                .is_none_or(|o| o.op != "reveal")
    }
}

/// A drawing or an area template on a scene; `data` depends on `kind`
/// (`freehand`, `rect`, `circle`, `text`, `template`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Drawing {
    pub id: String,
    pub scene_id: String,
    pub kind: String,
    pub data: Value,
    pub color: String,
    #[serde(default)]
    pub author_player_id: Option<String>,
    /// `gm` for a note only the GM sees, `play` otherwise.
    #[serde(default)]
    pub layer: String,
}

impl Drawing {
    /// A GM's note, drawn in the map builder; players never get it.
    pub fn note(&self) -> bool {
        self.layer == "gm"
    }
}

/// A straight piece of wall; a door when `door` is not `none`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wall {
    pub id: String,
    pub scene_id: String,
    /// x1, y1, x2, y2 in scene pixels.
    pub c: [f32; 4],
    /// none | closed | open | locked
    #[serde(default)]
    pub door: String,
}

impl Wall {
    pub fn a(&self) -> Pos2 {
        pos2(self.c[0], self.c[1])
    }

    pub fn b(&self) -> Pos2 {
        pos2(self.c[2], self.c[3])
    }

    pub fn is_door(&self) -> bool {
        !self.door.is_empty() && self.door != "none"
    }
}

/// Someone pointed at the map.
#[derive(Debug, Clone, PartialEq)]
pub struct Ping {
    pub player_id: String,
    pub at: Pos2,
    pub since: Instant,
}

/// A scene as this client sees it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scene {
    pub id: String,
    pub name: String,
    pub width: f32,
    pub height: f32,
    pub grid: Grid,
    #[serde(default)]
    pub background: Option<AssetRef>,
    #[serde(default)]
    pub tokens: Vec<Token>,
    #[serde(default)]
    pub fog: Fog,
    #[serde(default)]
    pub drawings: Vec<Drawing>,
    #[serde(default)]
    pub walls: Vec<Wall>,
    #[serde(default)]
    pub lights: Vec<Light>,
}

impl Scene {
    pub fn token(&self, id: &str) -> Option<&Token> {
        self.tokens.iter().find(|t| t.id == id)
    }

    /// Keeps the tokens in drawing order: by z, then id.
    fn sort(&mut self) {
        self.tokens
            .sort_by(|a, b| a.z.cmp(&b.z).then_with(|| a.id.cmp(&b.id)));
    }
}

/// A scene in the GM's list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SceneItem {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub sort: i64,
}

/// What the map events say.
#[derive(Debug, Clone, PartialEq)]
pub enum MapEvent {
    /// The GM's scene list.
    Scenes(Vec<SceneItem>),
    /// A scene without its tokens changed.
    SceneChanged(Box<Scene>),
    /// A scene became the one players see; it comes whole.
    SceneActivated(Box<Scene>),
    TokenChanged(Box<Token>),
    TokenRemoved(String),
    /// Someone is dragging a token; nothing is stored yet.
    TokenDragging {
        id: String,
        x: f32,
        y: f32,
    },
    /// The fog of a scene changed; a player also gets the tokens they see now.
    FogChanged {
        scene_id: String,
        fog: Fog,
        tokens: Option<Vec<Token>>,
    },
    DrawingChanged(Box<Drawing>),
    DrawingRemoved(String),
    /// Walls added or changed.
    WallsChanged {
        scene_id: String,
        walls: Vec<Wall>,
    },
    WallsRemoved {
        scene_id: String,
        ids: Vec<String>,
    },
    /// Lights added or changed.
    LightsChanged {
        scene_id: String,
        lights: Vec<Light>,
    },
    LightsRemoved {
        scene_id: String,
        ids: Vec<String>,
    },
    PingShown {
        player_id: String,
        scene_id: String,
        at: Pos2,
        focus: bool,
    },
    /// Someone's ruler; empty when they put it away.
    RulerShown {
        player_id: String,
        scene_id: String,
        points: Vec<Pos2>,
    },
    /// The tracker of a scene; `None` when the fight is over.
    CombatChanged {
        scene_id: String,
        combat: Option<Box<Combat>>,
    },
    /// An event that came, on a scene with vision, with every token the
    /// player sees now: their list becomes that.
    Seen(Box<MapEvent>, Vec<Token>),
}

/// Turns a map message into an event; `None` for other messages.
pub fn parse(t: &str, d: Value) -> Option<MapEvent> {
    #[derive(Deserialize)]
    struct WithScene {
        scene: Scene,
    }
    #[derive(Deserialize)]
    struct Scenes {
        scenes: Vec<SceneItem>,
    }
    #[derive(Deserialize)]
    struct WithToken {
        token: Token,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Move {
        token_id: String,
        #[serde(default)]
        x: f32,
        #[serde(default)]
        y: f32,
    }
    // On a scene with vision a player's list of tokens follows the sight.
    if matches!(
        t,
        "token.changed"
            | "token.removed"
            | "walls.changed"
            | "walls.removed"
            | "lights.changed"
            | "lights.removed"
    ) && let Some(seen) = d.get("tokens").cloned()
    {
        let seen: Vec<Token> = serde_json::from_value(seen).ok()?;
        let mut d = d;
        if let Some(o) = d.as_object_mut() {
            o.remove("tokens");
        }
        return Some(MapEvent::Seen(Box::new(parse(t, d)?), seen));
    }
    Some(match t {
        "scenes.changed" => MapEvent::Scenes(serde_json::from_value::<Scenes>(d).ok()?.scenes),
        "scene.changed" => {
            MapEvent::SceneChanged(Box::new(serde_json::from_value::<WithScene>(d).ok()?.scene))
        }
        "scene.activated" => {
            MapEvent::SceneActivated(Box::new(serde_json::from_value::<WithScene>(d).ok()?.scene))
        }
        "token.changed" => {
            MapEvent::TokenChanged(Box::new(serde_json::from_value::<WithToken>(d).ok()?.token))
        }
        "token.removed" => MapEvent::TokenRemoved(serde_json::from_value::<Move>(d).ok()?.token_id),
        "token.dragging" => {
            let m: Move = serde_json::from_value(d).ok()?;
            MapEvent::TokenDragging {
                id: m.token_id,
                x: m.x,
                y: m.y,
            }
        }
        "fog.changed" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct F {
                scene_id: String,
                fog: Fog,
                #[serde(default)]
                tokens: Option<Vec<Token>>,
            }
            let f: F = serde_json::from_value(d).ok()?;
            MapEvent::FogChanged {
                scene_id: f.scene_id,
                fog: f.fog,
                tokens: f.tokens,
            }
        }
        "drawing.changed" => {
            #[derive(Deserialize)]
            struct D {
                drawing: Drawing,
            }
            MapEvent::DrawingChanged(Box::new(serde_json::from_value::<D>(d).ok()?.drawing))
        }
        "drawing.removed" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct R {
                drawing_id: String,
            }
            MapEvent::DrawingRemoved(serde_json::from_value::<R>(d).ok()?.drawing_id)
        }
        "walls.changed" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct W {
                scene_id: String,
                walls: Vec<Wall>,
            }
            let w: W = serde_json::from_value(d).ok()?;
            MapEvent::WallsChanged {
                scene_id: w.scene_id,
                walls: w.walls,
            }
        }
        "walls.removed" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct W {
                scene_id: String,
                wall_ids: Vec<String>,
            }
            let w: W = serde_json::from_value(d).ok()?;
            MapEvent::WallsRemoved {
                scene_id: w.scene_id,
                ids: w.wall_ids,
            }
        }
        "lights.changed" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct L {
                scene_id: String,
                lights: Vec<Light>,
            }
            let l: L = serde_json::from_value(d).ok()?;
            MapEvent::LightsChanged {
                scene_id: l.scene_id,
                lights: l.lights,
            }
        }
        "lights.removed" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct L {
                scene_id: String,
                light_ids: Vec<String>,
            }
            let l: L = serde_json::from_value(d).ok()?;
            MapEvent::LightsRemoved {
                scene_id: l.scene_id,
                ids: l.light_ids,
            }
        }
        "ping.shown" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct P {
                player_id: String,
                scene_id: String,
                x: f32,
                y: f32,
                #[serde(default)]
                focus: bool,
            }
            let p: P = serde_json::from_value(d).ok()?;
            MapEvent::PingShown {
                player_id: p.player_id,
                scene_id: p.scene_id,
                at: pos2(p.x, p.y),
                focus: p.focus,
            }
        }
        "ruler.shown" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct R {
                player_id: String,
                scene_id: String,
                #[serde(default)]
                points: Vec<[f32; 2]>,
            }
            let r: R = serde_json::from_value(d).ok()?;
            MapEvent::RulerShown {
                player_id: r.player_id,
                scene_id: r.scene_id,
                points: r.points.into_iter().map(|[x, y]| pos2(x, y)).collect(),
            }
        }
        "combat.changed" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct C {
                scene_id: String,
                #[serde(default)]
                combat: Option<Combat>,
            }
            let c: C = serde_json::from_value(d).ok()?;
            MapEvent::CombatChanged {
                scene_id: c.scene_id,
                combat: c.combat.map(Box::new),
            }
        }
        _ => return None,
    })
}

/// The scene of a `scene.view` ack.
pub fn parse_view(d: Value) -> Option<Scene> {
    #[derive(Deserialize)]
    struct WithScene {
        scene: Scene,
    }
    serde_json::from_value::<WithScene>(d).ok().map(|w| w.scene)
}

/// The map state of a live connection.
#[derive(Debug, Default)]
pub struct Map {
    /// The scene players see.
    pub active_id: Option<String>,
    /// The GM's scenes; empty for a player.
    pub scenes: Vec<SceneItem>,
    /// The scene this client shows.
    pub scene: Option<Scene>,
    /// Tokens others are dragging right now: where they are and since when.
    pub dragging: HashMap<String, (Pos2, Instant)>,
    /// Pings on the scene shown, newest last.
    pub pings: Vec<Ping>,
    /// Others' rulers on the scene shown by player id, and when they last moved.
    pub rulers: HashMap<String, (Vec<Pos2>, Instant)>,
    /// A GM's ping asking every camera to look there.
    pub focus: Option<Pos2>,
    /// Grows with every change of the fog shown, so a picture of it can be cached.
    pub fog_rev: u64,
    /// Fights by scene id, as far as this client was told.
    pub combats: HashMap<String, Combat>,
}

impl Map {
    /// The map from a snapshot: the active scene, and the GM's list.
    pub fn loaded(
        &mut self,
        active_id: Option<String>,
        scenes: Vec<SceneItem>,
        scene: Option<Scene>,
        combat: Option<Combat>,
    ) {
        self.combats.clear();
        if let Some(c) = combat {
            self.combats.insert(c.scene_id.clone(), c);
        }
        self.active_id = active_id;
        self.scenes = scenes;
        self.scene = scene.map(|mut s| {
            s.sort();
            s
        });
        self.cleared();
    }

    /// Forgets what belonged to the scene shown before.
    fn cleared(&mut self) {
        self.dragging.clear();
        self.pings.clear();
        self.rulers.clear();
        self.fog_rev += 1;
    }

    fn showing(&self, scene_id: &str) -> bool {
        self.scene.as_ref().is_some_and(|s| s.id == scene_id)
    }

    /// A whole scene to show (a `scene.view` ack).
    pub fn show(&mut self, mut scene: Scene) {
        scene.sort();
        self.scene = Some(scene);
        self.cleared();
    }

    pub fn apply(&mut self, event: MapEvent) {
        match event {
            MapEvent::Seen(event, tokens) => {
                let scene_id = match event.as_ref() {
                    MapEvent::TokenChanged(t) => Some(t.scene_id.clone()),
                    MapEvent::WallsChanged { scene_id, .. }
                    | MapEvent::WallsRemoved { scene_id, .. }
                    | MapEvent::LightsChanged { scene_id, .. }
                    | MapEvent::LightsRemoved { scene_id, .. } => Some(scene_id.clone()),
                    _ => self.scene.as_ref().map(|s| s.id.clone()),
                };
                self.apply(*event);
                if let Some(scene) = self
                    .scene
                    .as_mut()
                    .filter(|s| Some(&s.id) == scene_id.as_ref())
                {
                    scene.tokens = tokens;
                    scene.sort();
                }
            }
            MapEvent::Scenes(list) => self.scenes = list,
            MapEvent::SceneChanged(s) => {
                if let Some(item) = self.scenes.iter_mut().find(|i| i.id == s.id) {
                    item.name.clone_from(&s.name);
                }
                if let Some(cur) = self.scene.as_mut().filter(|c| c.id == s.id) {
                    let tokens = std::mem::take(&mut cur.tokens);
                    let drawings = std::mem::take(&mut cur.drawings);
                    let walls = std::mem::take(&mut cur.walls);
                    let lights = std::mem::take(&mut cur.lights);
                    *cur = *s;
                    cur.tokens = tokens;
                    cur.drawings = drawings;
                    cur.walls = walls;
                    cur.lights = lights;
                    self.fog_rev += 1;
                }
            }
            MapEvent::SceneActivated(s) => {
                // Its fight, if any, comes right after; what a player kept
                // from before may be stale.
                self.combats.remove(&s.id);
                self.active_id = Some(s.id.clone());
                self.show(*s);
            }
            MapEvent::TokenChanged(t) => {
                self.dragging.remove(&t.id);
                let Some(scene) = self.scene.as_mut().filter(|s| s.id == t.scene_id) else {
                    return;
                };
                match scene.tokens.iter_mut().find(|x| x.id == t.id) {
                    Some(x) => *x = *t,
                    None => scene.tokens.push(*t),
                }
                scene.sort();
            }
            MapEvent::TokenRemoved(id) => {
                self.dragging.remove(&id);
                if let Some(scene) = &mut self.scene {
                    scene.tokens.retain(|t| t.id != id);
                }
            }
            MapEvent::TokenDragging { id, x, y } => {
                let known = self.scene.as_ref().is_some_and(|s| s.token(&id).is_some());
                if known {
                    self.dragging.insert(id, (pos2(x, y), Instant::now()));
                }
            }
            MapEvent::FogChanged {
                scene_id,
                fog,
                tokens,
            } => {
                let Some(scene) = self.scene.as_mut().filter(|s| s.id == scene_id) else {
                    return;
                };
                scene.fog = fog;
                if let Some(tokens) = tokens {
                    scene.tokens = tokens;
                    scene.sort();
                }
                self.fog_rev += 1;
            }
            MapEvent::DrawingChanged(d) => {
                let Some(scene) = self.scene.as_mut().filter(|s| s.id == d.scene_id) else {
                    return;
                };
                match scene.drawings.iter_mut().find(|x| x.id == d.id) {
                    Some(x) => *x = *d,
                    None => scene.drawings.push(*d),
                }
            }
            MapEvent::DrawingRemoved(id) => {
                if let Some(scene) = &mut self.scene {
                    scene.drawings.retain(|d| d.id != id);
                }
            }
            MapEvent::WallsChanged { scene_id, walls } => {
                let Some(scene) = self.scene.as_mut().filter(|s| s.id == scene_id) else {
                    return;
                };
                for w in walls {
                    match scene.walls.iter_mut().find(|x| x.id == w.id) {
                        Some(x) => *x = w,
                        None => scene.walls.push(w),
                    }
                }
            }
            MapEvent::WallsRemoved { scene_id, ids } => {
                if let Some(scene) = self.scene.as_mut().filter(|s| s.id == scene_id) {
                    scene.walls.retain(|w| !ids.contains(&w.id));
                }
            }
            MapEvent::LightsChanged { scene_id, lights } => {
                let Some(scene) = self.scene.as_mut().filter(|s| s.id == scene_id) else {
                    return;
                };
                for l in lights {
                    match scene.lights.iter_mut().find(|x| x.id == l.id) {
                        Some(x) => *x = l,
                        None => scene.lights.push(l),
                    }
                }
            }
            MapEvent::LightsRemoved { scene_id, ids } => {
                if let Some(scene) = self.scene.as_mut().filter(|s| s.id == scene_id) {
                    scene.lights.retain(|l| !ids.contains(&l.id));
                }
            }
            MapEvent::PingShown {
                player_id,
                scene_id,
                at,
                focus,
            } => {
                if !self.showing(&scene_id) {
                    return;
                }
                if focus {
                    self.focus = Some(at);
                }
                self.pings.push(Ping {
                    player_id,
                    at,
                    since: Instant::now(),
                });
                if self.pings.len() > 20 {
                    self.pings.remove(0);
                }
            }
            MapEvent::RulerShown {
                player_id,
                scene_id,
                points,
            } => {
                if !self.showing(&scene_id) {
                    return;
                }
                if points.is_empty() {
                    self.rulers.remove(&player_id);
                } else {
                    self.rulers.insert(player_id, (points, Instant::now()));
                }
            }
            MapEvent::CombatChanged { scene_id, combat } => match combat {
                Some(c) => {
                    self.combats.insert(scene_id, *c);
                }
                None => {
                    self.combats.remove(&scene_id);
                }
            },
        }
    }

    /// The fight on the scene players see.
    pub fn combat(&self) -> Option<&Combat> {
        self.combats.get(self.active_id.as_ref()?)
    }

    /// Whether the scene shown is the one players see.
    pub fn showing_active(&self) -> bool {
        self.scene.as_ref().map(|s| &s.id) == self.active_id.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scene_json() -> Value {
        json!({
            "id": "s1", "name": "Таверна", "width": 1400, "height": 700,
            "grid": { "type": "square", "sizePx": 70, "unitFt": 5, "offsetX": 0, "offsetY": 0, "color": "#9aa8b3", "visible": true },
            "background": null, "fog": { "enabled": false, "ops": [] },
            "tokens": [
                { "id": "t2", "sceneId": "s1", "layer": "tokens", "x": 105, "y": 35, "w": 1, "h": 1, "z": 2, "name": "Ия",
                  "nameVisibility": "all", "image": null, "hidden": false, "locked": false, "owners": ["p1"], "bars": [], "conditions": [] },
                { "id": "t1", "sceneId": "s1", "layer": "tokens", "x": 35, "y": 35, "w": 1, "h": 1, "z": 1, "name": "Гоблин",
                  "owners": [] }
            ],
            "drawings": []
        })
    }

    #[test]
    fn snaps_odd_sizes_to_centres_and_even_to_lines() {
        let grid: Grid = serde_json::from_value(scene_json()["grid"].clone()).unwrap();
        assert_eq!(grid.snap(100.0, 0.0, 1.0), 105.0);
        assert_eq!(grid.snap(130.0, 0.0, 2.0), 140.0);
        assert_eq!(grid.snap(10.0, 20.0, 1.0), 55.0 - 70.0);
    }

    #[test]
    fn events_change_the_scene_shown() {
        let mut map = Map::default();
        let s = parse("scene.activated", json!({ "scene": scene_json() })).unwrap();
        map.apply(s);
        assert_eq!(map.active_id.as_deref(), Some("s1"));
        let scene = map.scene.as_ref().unwrap();
        assert_eq!(scene.tokens[0].id, "t1", "sorted by z");

        let mut moved = scene_json()["tokens"][1].clone();
        moved["x"] = json!(175);
        map.apply(
            parse(
                "token.dragging",
                json!({ "tokenId": "t1", "x": 140, "y": 35 }),
            )
            .unwrap(),
        );
        assert_eq!(map.dragging["t1"].0, pos2(140.0, 35.0));
        map.apply(parse("token.changed", json!({ "token": moved })).unwrap());
        assert!(map.dragging.is_empty());
        assert_eq!(map.scene.as_ref().unwrap().token("t1").unwrap().x, 175.0);

        // A token of another scene is not shown here.
        let mut other = scene_json()["tokens"][0].clone();
        other["id"] = json!("t9");
        other["sceneId"] = json!("s2");
        map.apply(parse("token.changed", json!({ "token": other })).unwrap());
        assert!(map.scene.as_ref().unwrap().token("t9").is_none());

        map.apply(parse("token.removed", json!({ "tokenId": "t2" })).unwrap());
        assert_eq!(map.scene.as_ref().unwrap().tokens.len(), 1);

        let mut renamed = scene_json();
        renamed["name"] = json!("Подвал");
        map.apply(parse("scene.changed", json!({ "scene": renamed })).unwrap());
        let scene = map.scene.as_ref().unwrap();
        assert_eq!(scene.name, "Подвал");
        assert_eq!(scene.tokens.len(), 1, "scene.changed keeps the tokens");

        map.apply(
            parse(
                "scenes.changed",
                json!({ "scenes": [{ "id": "s1", "name": "Подвал", "sort": 0 }] }),
            )
            .unwrap(),
        );
        assert_eq!(map.scenes.len(), 1);
        assert!(map.showing_active());
        assert_eq!(parse("chat.message", json!({})), None);
    }

    #[test]
    fn combat_follows_the_active_scene() {
        let mut map = Map::default();
        let combat = json!({ "sceneId": "s1", "round": 1, "turnCombatantId": "c2",
            "combatants": [{ "id": "c2", "tokenId": "t2", "name": "Ия", "initiative": 14, "hidden": false }] });
        map.loaded(
            Some("s1".into()),
            Vec::new(),
            None,
            serde_json::from_value(combat.clone()).ok(),
        );
        assert_eq!(map.combat().unwrap().turn().unwrap().initiative, Some(14));
        assert!(map.combat().unwrap().has_token("t2"));

        // Another scene becomes active: its fight, if any, comes after.
        let mut other = scene_json();
        other["id"] = json!("s2");
        map.apply(parse("scene.activated", json!({ "scene": other })).unwrap());
        assert!(map.combat().is_none());
        // Back to the first scene: what was kept of its fight is dropped.
        map.apply(parse("scene.activated", json!({ "scene": scene_json() })).unwrap());
        assert!(map.combat().is_none());
        map.apply(
            parse(
                "combat.changed",
                json!({ "sceneId": "s1", "combat": combat }),
            )
            .unwrap(),
        );
        assert_eq!(map.combat().unwrap().round, 1);
        map.apply(parse("combat.changed", json!({ "sceneId": "s1", "combat": null })).unwrap());
        assert!(map.combat().is_none());
    }
}
