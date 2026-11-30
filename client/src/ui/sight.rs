//! Sight past the walls: on a scene with vision a player sees what their
//! tokens see, the rest is dark, and the places they saw stay grey when the
//! GM keeps the memory on. The memory lives in this client's data folder.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use eframe::egui::{
    self, Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, Ui, pos2,
};

use crate::map::{Scene, Wall};
use crate::ui::canvas::Camera;

/// The longest side of the sight picture, in its pixels.
const SIDE: f32 = 1024.0;
/// How far to either side of a wall end the extra rays go, in radians.
const NUDGE: f32 = 1e-4;

/// The dark where nobody of the player's sees, and the grey of the explored.
const DARK: Color32 = Color32::from_rgb(6, 6, 6);
const GREY: Color32 = Color32::from_black_alpha(185);
/// For the GM: where no player's token sees.
const UNSEEN: Color32 = Color32::from_black_alpha(120);

/// The eyes a client draws the sight of: a player's own tokens, or for the GM
/// every token some player owns; never a token on layer gm.
pub fn eyes(scene: &Scene, me: Option<&str>, gm: bool) -> Vec<Pos2> {
    scene
        .tokens
        .iter()
        .filter(|t| t.layer != "gm")
        .filter(|t| {
            if gm {
                !t.owners.is_empty()
            } else {
                me.is_some_and(|me| t.owners.iter().any(|o| o == me))
            }
        })
        .map(|t| pos2(t.x, t.y))
        .collect()
}

/// Whether a wall stops sight: any but an open door.
fn blocks(w: &Wall) -> bool {
    w.door != "open"
}

/// What `eye` sees in a `width` by `height` scene: a polygon around it,
/// bounded by the walls and the edges of the scene.
pub fn polygon(eye: Pos2, walls: &[Wall], width: f32, height: f32) -> Vec<Pos2> {
    let mut segments: Vec<(Pos2, Pos2)> = walls
        .iter()
        .filter(|w| blocks(w))
        .map(|w| (w.a(), w.b()))
        .collect();
    let corners = [
        pos2(0.0, 0.0),
        pos2(width, 0.0),
        pos2(width, height),
        pos2(0.0, height),
    ];
    for i in 0..4 {
        segments.push((corners[i], corners[(i + 1) % 4]));
    }
    let mut angles: Vec<f32> = segments
        .iter()
        .flat_map(|(a, b)| [*a, *b])
        .flat_map(|p| {
            let a = (p.y - eye.y).atan2(p.x - eye.x);
            [a - NUDGE, a, a + NUDGE]
        })
        .collect();
    angles.sort_by(f32::total_cmp);
    angles.dedup();
    angles
        .into_iter()
        .filter_map(|a| {
            let dir = egui::vec2(a.cos(), a.sin());
            segments
                .iter()
                .filter_map(|(p, q)| hit(eye, dir, *p, *q))
                .min_by(f32::total_cmp)
                .map(|t| eye + dir * t)
        })
        .collect()
}

/// How far along the ray from `eye` in `dir` the segment pq is, if it is hit.
fn hit(eye: Pos2, dir: egui::Vec2, p: Pos2, q: Pos2) -> Option<f32> {
    let s = q - p;
    let denom = dir.x * s.y - dir.y * s.x;
    if denom.abs() < 1e-9 {
        return None;
    }
    let d = p - eye;
    let t = (d.x * s.y - d.y * s.x) / denom;
    let u = (d.x * dir.y - d.y * dir.x) / denom;
    (t >= 0.0 && (-1e-6..=1.0 + 1e-6).contains(&u)).then_some(t)
}

/// Marks in `mask` (`w` by `h`, `scale` of its pixels per scene pixel) the
/// pixels whose centre is inside `poly`.
fn fill(mask: &mut [bool], w: usize, h: usize, scale: f32, poly: &[Pos2]) {
    if poly.len() < 3 {
        return;
    }
    let mut xs = Vec::new();
    for j in 0..h {
        let y = (j as f32 + 0.5) / scale;
        xs.clear();
        for (i, a) in poly.iter().enumerate() {
            let b = poly[(i + 1) % poly.len()];
            if (a.y > y) != (b.y > y) {
                xs.push(a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x));
            }
        }
        xs.sort_by(f32::total_cmp);
        for pair in xs.as_chunks::<2>().0 {
            // Pixel i is inside when its centre (i + 0.5) / scale is.
            let from = (pair[0] * scale - 0.5).ceil().max(0.0) as usize;
            let to = ((pair[1] * scale - 0.5).floor() + 1.0).clamp(0.0, w as f32) as usize;
            for x in from.min(w)..to {
                mask[j * w + x] = true;
            }
        }
    }
}

/// The size of the sight picture of a scene and its pixels per scene pixel.
fn size(scene: &Scene) -> (usize, usize, f32) {
    let scale = (SIDE / scene.width.max(scene.height).max(1.0)).min(0.25);
    let w = ((scene.width * scale).ceil() as usize).max(1);
    let h = ((scene.height * scale).ceil() as usize).max(1);
    (w, h, scale)
}

/// What the eyes see on a scene, as a picture `size` gives.
pub fn seen(scene: &Scene, eyes: &[Pos2]) -> Vec<bool> {
    let (w, h, scale) = size(scene);
    let mut mask = vec![false; w * h];
    for eye in eyes {
        let poly = polygon(*eye, &scene.walls, scene.width, scene.height);
        fill(&mut mask, w, h, scale, &poly);
    }
    mask
}

/// The sight of the scene on screen, kept until something it rests on moves.
#[derive(Default)]
pub struct Sight {
    key: u64,
    /// Scene and epoch the memory is for.
    memory_of: Option<(String, i64)>,
    seen: Vec<bool>,
    explored: Vec<bool>,
    texture: Option<TextureHandle>,
}

impl Sight {
    /// Whether a player cannot see the point now; with no vision, the fog's own say.
    pub fn hides(&self, scene: &Scene, p: Pos2) -> bool {
        if !scene.fog.vision() {
            return scene.fog.hides(p);
        }
        let (w, h, scale) = size(scene);
        let (i, j) = ((p.x * scale) as isize, (p.y * scale) as isize);
        if i < 0 || j < 0 || i as usize >= w || j as usize >= h {
            return true;
        }
        !self
            .seen
            .get(j as usize * w + i as usize)
            .copied()
            .unwrap_or(false)
    }

    /// Whether a player sees something within `r` of the point: a door is
    /// the edge of what they see, so its own line may fall just outside.
    pub fn sees_near(&self, scene: &Scene, p: Pos2, r: f32) -> bool {
        [
            p,
            p + egui::vec2(r, 0.0),
            p - egui::vec2(r, 0.0),
            p + egui::vec2(0.0, r),
            p - egui::vec2(0.0, r),
        ]
        .into_iter()
        .any(|q| !self.hides(scene, q))
    }

    /// Paints the dark, and the grey of the explored, over the scene. `dir` is
    /// where a player keeps what they explored.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        ui: &Ui,
        painter: &egui::Painter,
        camera: Camera,
        rect: Rect,
        scene: &Scene,
        me: Option<&str>,
        gm: bool,
        dir: Option<&Path>,
    ) {
        let eyes = eyes(scene, me, gm);
        let key = key(scene, &eyes, gm);
        if key != self.key || self.texture.is_none() {
            self.key = key;
            self.update(ui, scene, &eyes, me, gm, dir);
        }
        if let Some(texture) = &self.texture {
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

    fn update(
        &mut self,
        ui: &Ui,
        scene: &Scene,
        eyes: &[Pos2],
        me: Option<&str>,
        gm: bool,
        dir: Option<&Path>,
    ) {
        let (w, h, _) = size(scene);
        self.seen = seen(scene, eyes);
        let memory = scene.fog.explored && !gm;
        let file = dir
            .zip(me)
            .and_then(|(d, me)| memory_file(d, &scene.id, me));
        if memory {
            let of = (scene.id.clone(), scene.fog.epoch);
            if self.memory_of.as_ref() != Some(&of) || self.explored.len() != w * h {
                self.explored = file
                    .as_deref()
                    .and_then(|f| load(f, scene.fog.epoch, w, h))
                    .unwrap_or_else(|| vec![false; w * h]);
                self.memory_of = Some(of);
            }
            let mut grew = false;
            for (e, s) in self.explored.iter_mut().zip(&self.seen) {
                if *s && !*e {
                    *e = true;
                    grew = true;
                }
            }
            if grew && let Some(f) = &file {
                // Losing the memory is no harm: it only greys the map.
                let _ = save(f, scene.fog.epoch, w, h, &self.explored);
            }
        }
        let pixels = self
            .seen
            .iter()
            .enumerate()
            .map(|(i, s)| match (*s, gm) {
                (true, _) => Color32::TRANSPARENT,
                (false, true) => UNSEEN,
                (false, false) if memory && self.explored[i] => GREY,
                (false, false) => DARK,
            })
            .collect();
        let image = ColorImage::new([w, h], pixels);
        self.texture = Some(ui.ctx().load_texture(
            format!("sight-{}", scene.id),
            image,
            TextureOptions::LINEAR,
        ));
    }
}

/// What the sight picture rests on.
fn key(scene: &Scene, eyes: &[Pos2], gm: bool) -> u64 {
    let mut h = DefaultHasher::new();
    scene.id.hash(&mut h);
    scene.width.to_bits().hash(&mut h);
    scene.height.to_bits().hash(&mut h);
    (scene.fog.explored, scene.fog.epoch, gm).hash(&mut h);
    for e in eyes {
        (e.x.to_bits(), e.y.to_bits()).hash(&mut h);
    }
    for w in &scene.walls {
        w.c.map(f32::to_bits).hash(&mut h);
        w.door.hash(&mut h);
    }
    h.finish()
}

/// `<dir>/<scene>-<player>.bin`, for ids that are safe in a file name.
fn memory_file(dir: &Path, scene: &str, me: &str) -> Option<PathBuf> {
    let safe = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric());
    (safe(scene) && safe(me)).then(|| dir.join(format!("{scene}-{me}.bin")))
}

const MAGIC: &[u8; 4] = b"EXP1";

fn save(file: &Path, epoch: i64, w: usize, h: usize, explored: &[bool]) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(20 + explored.len() / 8 + 1);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&epoch.to_le_bytes());
    out.extend_from_slice(&(w as u32).to_le_bytes());
    out.extend_from_slice(&(h as u32).to_le_bytes());
    for chunk in explored.chunks(8) {
        out.push(
            chunk
                .iter()
                .enumerate()
                .fold(0u8, |b, (i, e)| b | (u8::from(*e) << i)),
        );
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(file, out)
}

/// The memory in `file` if it is of this epoch and size.
fn load(file: &Path, epoch: i64, w: usize, h: usize) -> Option<Vec<bool>> {
    let raw = std::fs::read(file).ok()?;
    let head = raw.get(..20)?;
    let num = |r: std::ops::Range<usize>| head.get(r).map(<[u8]>::to_vec);
    if &head[..4] != MAGIC
        || i64::from_le_bytes(num(4..12)?.try_into().ok()?) != epoch
        || u32::from_le_bytes(num(12..16)?.try_into().ok()?) as usize != w
        || u32::from_le_bytes(num(16..20)?.try_into().ok()?) as usize != h
    {
        return None;
    }
    let bits = raw.get(20..)?;
    (bits.len() == (w * h).div_ceil(8)).then(|| {
        (0..w * h)
            .map(|i| bits[i / 8] >> (i % 8) & 1 == 1)
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall(c: [f32; 4], door: &str) -> Wall {
        Wall {
            id: "w".into(),
            scene_id: "s".into(),
            c,
            door: door.into(),
        }
    }

    fn inside(poly: &[Pos2], p: Pos2) -> bool {
        let mut mask = vec![false; 100 * 100];
        fill(&mut mask, 100, 100, 1.0, poly);
        mask[p.y as usize * 100 + p.x as usize]
    }

    #[test]
    fn a_wall_hides_what_is_behind_it() {
        let walls = [wall([0.0, 50.0, 60.0, 50.0], "none")];
        let poly = polygon(pos2(30.5, 20.5), &walls, 100.0, 100.0);
        assert!(inside(&poly, pos2(30.0, 30.0)));
        assert!(!inside(&poly, pos2(30.0, 80.0)));
        // Past the end of the wall the eye sees down.
        assert!(inside(&poly, pos2(95.0, 80.0)));
    }

    #[test]
    fn an_open_door_lets_sight_through_and_a_closed_one_does_not() {
        for (door, sees) in [("open", true), ("closed", false), ("locked", false)] {
            let walls = [
                wall([0.0, 50.0, 40.0, 50.0], "none"),
                wall([40.0, 50.0, 60.0, 50.0], door),
                wall([60.0, 50.0, 100.0, 50.0], "none"),
            ];
            let poly = polygon(pos2(50.5, 20.5), &walls, 100.0, 100.0);
            assert_eq!(inside(&poly, pos2(50.0, 80.0)), sees, "{door}");
        }
    }

    #[test]
    fn the_memory_survives_a_restart_of_its_epoch_only() {
        let dir = std::env::temp_dir().join(format!("ttrpg-sight-{}", std::process::id()));
        let file = memory_file(&dir, "SC1", "PL1").unwrap();
        let explored: Vec<bool> = (0..30).map(|i| i % 3 == 0).collect();
        save(&file, 2, 6, 5, &explored).unwrap();
        assert_eq!(load(&file, 2, 6, 5), Some(explored));
        assert_eq!(load(&file, 3, 6, 5), None);
        assert_eq!(load(&file, 2, 5, 6), None);
        assert!(memory_file(&dir, "../x", "PL1").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
