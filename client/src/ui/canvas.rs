//! Scene canvas: a camera over world coordinates (pixels of the scene at
//! zoom 1) with pan and zoom, and the grid. Tokens, fog and drawings will be
//! layered on the same camera.

use eframe::egui::{self, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2};

use crate::theme::color;

pub const MIN_ZOOM: f32 = 0.25;
pub const MAX_ZOOM: f32 = 4.0;

/// Maps world coordinates to screen coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// World point shown at the top-left corner of the viewport.
    pub origin: Pos2,
    /// Screen pixels per world pixel.
    pub zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            origin: Pos2::ZERO,
            zoom: 1.0,
        }
    }
}

impl Camera {
    pub fn to_screen(self, viewport: Rect, world: Pos2) -> Pos2 {
        viewport.min + (world - self.origin) * self.zoom
    }

    pub fn to_world(self, viewport: Rect, screen: Pos2) -> Pos2 {
        self.origin + (screen - viewport.min) / self.zoom
    }

    /// Moves the view by a screen-space drag delta.
    pub fn pan(&mut self, screen_delta: Vec2) {
        self.origin -= screen_delta / self.zoom;
    }

    /// Multiplies the zoom by `factor`, keeping the world point under `anchor` still.
    pub fn zoom_at(&mut self, viewport: Rect, anchor: Pos2, factor: f32) {
        let before = self.to_world(viewport, anchor);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.origin = before - (anchor - viewport.min) / self.zoom;
    }
}

/// Square grid with a cell size in world pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    pub cell: f32,
}

impl Default for Grid {
    fn default() -> Self {
        Self { cell: 70.0 }
    }
}

impl Grid {
    /// World coordinates of grid lines crossing `[from, to]`.
    pub fn lines(&self, from: f32, to: f32) -> impl Iterator<Item = f32> + use<> {
        let cell = self.cell;
        let first = (from / cell).floor() as i64;
        let last = (to / cell).ceil() as i64;
        (first..=last).map(move |i| i as f32 * cell)
    }
}

/// Canvas state kept between frames.
#[derive(Debug, Default)]
pub struct Canvas {
    pub camera: Camera,
    pub grid: Grid,
}

impl Canvas {
    /// Draws the canvas into `rect` and handles pan (middle or right drag)
    /// and zoom (wheel or pinch). Returns the response for tool handling.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect) -> egui::Response {
        let response = ui.interact(
            rect,
            ui.make_persistent_id("canvas"),
            Sense::click_and_drag(),
        );

        if response.dragged_by(egui::PointerButton::Middle)
            || response.dragged_by(egui::PointerButton::Secondary)
        {
            self.camera.pan(response.drag_delta());
        }
        if response.hovered() {
            let (scroll, zoom, pointer) =
                ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
            let anchor = pointer.unwrap_or(rect.center());
            let factor = zoom * (scroll.y / 400.0).exp();
            if (factor - 1.0).abs() > f32::EPSILON {
                self.camera.zoom_at(rect, anchor, factor);
            }
        }

        let painter = ui.painter_at(rect);
        let top_left = self.camera.to_world(rect, rect.min);
        let bottom_right = self.camera.to_world(rect, rect.max);
        let stroke = Stroke::new(1.0, color::GRID);
        for x in self.grid.lines(top_left.x, bottom_right.x) {
            let sx = self.camera.to_screen(rect, pos2(x, 0.0)).x;
            painter.vline(sx, rect.y_range(), stroke);
        }
        for y in self.grid.lines(top_left.y, bottom_right.y) {
            let sy = self.camera.to_screen(rect, pos2(0.0, y)).y;
            painter.hline(rect.x_range(), sy, stroke);
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::vec2;

    fn viewport() -> Rect {
        Rect::from_min_size(pos2(10.0, 54.0), vec2(800.0, 600.0))
    }

    #[test]
    fn screen_and_world_round_trip() {
        let cam = Camera {
            origin: pos2(-35.0, 120.0),
            zoom: 1.75,
        };
        let p = pos2(321.0, 77.0);
        let back = cam.to_world(viewport(), cam.to_screen(viewport(), p));
        assert!((back - p).length() < 1e-3);
    }

    #[test]
    fn zoom_keeps_the_anchor_still() {
        let mut cam = Camera::default();
        let anchor = pos2(400.0, 300.0);
        let before = cam.to_world(viewport(), anchor);
        cam.zoom_at(viewport(), anchor, 2.0);
        assert_eq!(cam.zoom, 2.0);
        assert!((cam.to_world(viewport(), anchor) - before).length() < 1e-3);
    }

    #[test]
    fn zoom_is_clamped() {
        let mut cam = Camera::default();
        cam.zoom_at(viewport(), pos2(0.0, 0.0), 100.0);
        assert_eq!(cam.zoom, MAX_ZOOM);
        cam.zoom_at(viewport(), pos2(0.0, 0.0), 0.0001);
        assert_eq!(cam.zoom, MIN_ZOOM);
    }

    #[test]
    fn pan_moves_against_the_drag() {
        let mut cam = Camera {
            origin: Pos2::ZERO,
            zoom: 2.0,
        };
        cam.pan(vec2(20.0, -10.0));
        assert_eq!(cam.origin, pos2(-10.0, 5.0));
    }

    #[test]
    fn grid_lines_cover_the_range() {
        let grid = Grid { cell: 70.0 };
        let lines: Vec<f32> = grid.lines(-10.0, 150.0).collect();
        assert_eq!(lines, vec![-70.0, 0.0, 70.0, 140.0, 210.0]);
    }
}
