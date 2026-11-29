//! Window chrome for the borderless window: dragging by the top bar,
//! minimise / maximise / close buttons and resizing from the edges.

use eframe::egui::{
    self, Color32, CursorIcon, Pos2, Rect, ResizeDirection, Sense, Stroke, Ui, ViewportCommand,
    pos2, vec2,
};

use crate::theme::color;

/// Width of one window button.
pub const BUTTON_WIDTH: f32 = 46.0;
/// How far from the window edge the pointer may be to resize.
const RESIZE_MARGIN: f32 = 5.0;
/// Hover fill of the close button, the system "danger" red.
const CLOSE_HOVER: Color32 = Color32::from_rgb(0xC4, 0x2B, 0x1C);

/// Makes `rect` move the window when dragged and toggle maximise on double
/// click. Call it before adding the widgets on the bar, so they win clicks.
pub fn drag_area(ui: &mut Ui, rect: Rect) {
    let response = ui.interact(
        rect,
        ui.make_persistent_id("title_drag"),
        Sense::click_and_drag(),
    );
    if response.double_clicked() {
        let maximized = is_maximized(ui.ctx());
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if response.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

fn is_maximized(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false))
}

#[derive(Clone, Copy)]
enum Button {
    Minimize,
    Maximize,
    Close,
}

/// Draws the three window buttons at the right end of `bar` and returns
/// the rect they take.
pub fn window_buttons(ui: &mut Ui, bar: Rect) -> Rect {
    let area = Rect::from_min_max(pos2(bar.right() - 3.0 * BUTTON_WIDTH, bar.top()), bar.max);
    for (i, button) in [Button::Minimize, Button::Maximize, Button::Close]
        .into_iter()
        .enumerate()
    {
        let rect = Rect::from_min_size(
            pos2(area.left() + i as f32 * BUTTON_WIDTH, area.top()),
            vec2(BUTTON_WIDTH, area.height()),
        );
        let response = ui.interact(
            rect,
            ui.make_persistent_id(("window_button", i)),
            Sense::click(),
        );
        let hovered = response.hovered();
        let fill = match (button, hovered) {
            (Button::Close, true) => CLOSE_HOVER,
            (_, true) => color::HOVER,
            _ => Color32::TRANSPARENT,
        };
        ui.painter().rect_filled(rect, 0, fill);
        let ink = if hovered {
            color::TEXT
        } else {
            color::TEXT_MUTED
        };
        paint_glyph(ui, button, rect.center(), ink, is_maximized(ui.ctx()));

        if response.clicked() {
            let ctx = ui.ctx();
            match button {
                Button::Minimize => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                Button::Maximize => {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_maximized(ctx)))
                }
                Button::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
            }
        }
    }
    area
}

fn paint_glyph(ui: &Ui, button: Button, c: Pos2, ink: Color32, maximized: bool) {
    let painter = ui.painter();
    let stroke = Stroke::new(1.0, ink);
    let h = 5.0; // half size of a 10 px glyph
    match button {
        Button::Minimize => {
            painter.hline(c.x - h..=c.x + h, c.y, stroke);
        }
        Button::Maximize if maximized => {
            // Two overlapping squares: "restore down".
            let front = Rect::from_center_size(c + vec2(-1.0, 1.0), vec2(8.0, 8.0));
            painter.rect_stroke(front, 1, stroke, egui::StrokeKind::Middle);
            painter.line_segment(
                [
                    pos2(front.left() + 2.0, front.top() - 2.0),
                    pos2(front.right() + 2.0, front.top() - 2.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(front.right() + 2.0, front.top() - 2.0),
                    pos2(front.right() + 2.0, front.bottom() - 2.0),
                ],
                stroke,
            );
        }
        Button::Maximize => {
            let square = Rect::from_center_size(c, vec2(2.0 * h, 2.0 * h));
            painter.rect_stroke(square, 1, stroke, egui::StrokeKind::Middle);
        }
        Button::Close => {
            painter.line_segment([c + vec2(-h, -h), c + vec2(h, h)], stroke);
            painter.line_segment([c + vec2(-h, h), c + vec2(h, -h)], stroke);
        }
    }
}

/// Which edge or corner `pos` is on, if the window can be resized there.
pub fn resize_direction(window: Rect, pos: Pos2) -> Option<ResizeDirection> {
    if !window.contains(pos) {
        return None;
    }
    let left = pos.x - window.left() <= RESIZE_MARGIN;
    let right = window.right() - pos.x <= RESIZE_MARGIN;
    let top = pos.y - window.top() <= RESIZE_MARGIN;
    let bottom = window.bottom() - pos.y <= RESIZE_MARGIN;
    Some(match (top, bottom, left, right) {
        (true, _, true, _) => ResizeDirection::NorthWest,
        (true, _, _, true) => ResizeDirection::NorthEast,
        (_, true, true, _) => ResizeDirection::SouthWest,
        (_, true, _, true) => ResizeDirection::SouthEast,
        (true, ..) => ResizeDirection::North,
        (_, true, ..) => ResizeDirection::South,
        (_, _, true, _) => ResizeDirection::West,
        (_, _, _, true) => ResizeDirection::East,
        _ => return None,
    })
}

fn cursor_for(direction: ResizeDirection) -> CursorIcon {
    match direction {
        ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
        ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
    }
}

/// Lets the user resize the borderless window from its edges. Call it after
/// the rest of the UI so the resize cursor wins near the edge.
pub fn handle_resize(ctx: &egui::Context) {
    if is_maximized(ctx) {
        return;
    }
    let window = ctx.viewport_rect();
    let (pos, pressed) = ctx.input(|i| (i.pointer.hover_pos(), i.pointer.primary_pressed()));
    let Some(direction) = pos.and_then(|p| resize_direction(window, p)) else {
        return;
    };
    ctx.set_cursor_icon(cursor_for(direction));
    if pressed {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window() -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))
    }

    #[test]
    fn edges_and_corners() {
        let w = window();
        assert_eq!(
            resize_direction(w, pos2(2.0, 2.0)),
            Some(ResizeDirection::NorthWest)
        );
        assert_eq!(
            resize_direction(w, pos2(798.0, 598.0)),
            Some(ResizeDirection::SouthEast)
        );
        assert_eq!(
            resize_direction(w, pos2(400.0, 1.0)),
            Some(ResizeDirection::North)
        );
        assert_eq!(
            resize_direction(w, pos2(799.0, 300.0)),
            Some(ResizeDirection::East)
        );
        assert_eq!(
            resize_direction(w, pos2(0.0, 300.0)),
            Some(ResizeDirection::West)
        );
        assert_eq!(
            resize_direction(w, pos2(400.0, 599.0)),
            Some(ResizeDirection::South)
        );
    }

    #[test]
    fn interior_and_outside_do_not_resize() {
        assert_eq!(resize_direction(window(), pos2(400.0, 300.0)), None);
        assert_eq!(resize_direction(window(), pos2(-10.0, 300.0)), None);
    }
}
