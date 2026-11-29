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
}

impl Map {
    /// The map from a snapshot: the active scene, and the GM's list.
    pub fn loaded(
        &mut self,
        active_id: Option<String>,
        scenes: Vec<SceneItem>,
        scene: Option<Scene>,
    ) {
        self.active_id = active_id;
        self.scenes = scenes;
        self.scene = scene.map(|mut s| {
            s.sort();
            s
        });
        self.dragging.clear();
    }

    /// A whole scene to show (a `scene.view` ack).
    pub fn show(&mut self, mut scene: Scene) {
        scene.sort();
        self.scene = Some(scene);
        self.dragging.clear();
    }

    pub fn apply(&mut self, event: MapEvent) {
        match event {
            MapEvent::Scenes(list) => self.scenes = list,
            MapEvent::SceneChanged(s) => {
                if let Some(item) = self.scenes.iter_mut().find(|i| i.id == s.id) {
                    item.name.clone_from(&s.name);
                }
                if let Some(cur) = self.scene.as_mut().filter(|c| c.id == s.id) {
                    let tokens = std::mem::take(&mut cur.tokens);
                    *cur = *s;
                    cur.tokens = tokens;
                }
            }
            MapEvent::SceneActivated(s) => {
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
        }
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
}
