//! Widgets drawn to the mockup: top-bar links, campaign cards, the primary
//! pill button, the main panel frame and floating bars.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Frame, Margin, Rect, Response, Sense, Shadow, Stroke,
    StrokeKind, TextStyle, Ui, Vec2, pos2, vec2,
};

use crate::theme::{button_font, color, size};

/// Frame of the main panel under the top bar.
pub fn main_panel_frame() -> Frame {
    Frame::NONE
        .fill(color::SURFACE)
        .stroke(Stroke::new(1.0, color::BORDER))
        .corner_radius(CornerRadius::same(size::PANEL_RADIUS))
        .shadow(Shadow {
            offset: [0, 1],
            blur: 2,
            spread: 0,
            color: Color32::from_black_alpha(41),
        })
        .inner_margin(Margin::same(size::GUTTER as i8))
}

/// Text link in the top bar; bright when `active` or hovered.
pub fn nav_link(ui: &mut Ui, label: &str, active: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        TextStyle::Body.resolve(ui.style()),
        Color32::PLACEHOLDER,
    );
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::click());
    let text_color = if active || response.hovered() {
        color::TEXT
    } else {
        color::TEXT_MUTED
    };
    ui.painter().galley(rect.min, galley, text_color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Campaign card: 200 × 200 with a cover and a name under it.
pub fn campaign_card(ui: &mut Ui, name: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size::CARD), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter();
    let radius = CornerRadius::same(size::CARD_RADIUS);
    let hovered = response.hovered();
    painter.rect(
        rect,
        radius,
        if hovered { color::HOVER } else { color::CARD },
        Stroke::new(
            1.0,
            if hovered {
                color::BORDER_STRONG
            } else {
                Color32::TRANSPARENT
            },
        ),
        StrokeKind::Inside,
    );
    let cover = Rect::from_min_size(rect.min + vec2(7.0, 6.0), vec2(186.0, 147.0));
    painter.rect_filled(cover, CornerRadius::ZERO, color::PLACEHOLDER);

    let font = TextStyle::Small.resolve(ui.style());
    let label_rect = Rect::from_min_max(
        pos2(rect.left() + 7.0, cover.bottom() + 8.0),
        rect.max - vec2(7.0, 6.0),
    );
    let galley = painter.layout(name.to_owned(), font, Color32::WHITE, label_rect.width());
    painter
        .with_clip_rect(label_rect)
        .galley(label_rect.min, galley, Color32::WHITE);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Light pill button with a plus sign, centred on `center`.
pub fn pill_button(ui: &mut Ui, center: egui::Pos2, label: &str) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), button_font(), color::ON_PRIMARY);
    let plus = 7.0;
    let gap = 11.0;
    let width = (23.0 + plus + gap + galley.size().x + 14.0).max(91.0);
    let rect = Rect::from_center_size(center, vec2(width, size::PILL_HEIGHT));
    let response = ui.interact(rect, ui.make_persistent_id(("pill", label)), Sense::click());

    let fill = if response.is_pointer_button_down_on() || response.hovered() {
        color::TEXT_PRESSED
    } else {
        color::TEXT
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(24), fill);

    let content_width = plus + gap + galley.size().x;
    let left = rect.center().x - content_width / 2.0;
    let mid = rect.center().y;
    let stroke = Stroke::new(1.1, color::ON_PRIMARY);
    let plus_center = pos2(left + plus / 2.0, mid);
    painter.line_segment(
        [
            plus_center - vec2(plus / 2.0, 0.0),
            plus_center + vec2(plus / 2.0, 0.0),
        ],
        stroke,
    );
    painter.line_segment(
        [
            plus_center - vec2(0.0, plus / 2.0),
            plus_center + vec2(0.0, plus / 2.0),
        ],
        stroke,
    );
    let text_pos = pos2(left + plus + gap, mid - galley.size().y / 2.0);
    painter.galley(text_pos, galley, color::ON_PRIMARY);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Translucent bar floating over the canvas, laid out left to right.
pub fn floating_bar<R>(ui: &mut Ui, rect: Rect, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(12),
        color::SURFACE_FLOAT,
        Stroke::new(1.0, color::BORDER),
        StrokeKind::Outside,
    );
    let inner = rect.shrink2(vec2(6.0, 4.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = 2.0;
    add_contents(&mut child)
}

/// Toggle inside a floating bar: highlighted when selected.
pub fn bar_toggle(ui: &mut Ui, label: &str, selected: bool) -> Response {
    let font = TextStyle::Body.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
    let size = vec2(galley.size().x + 20.0, 29.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, CornerRadius::same(8), color::HOVER);
    } else if response.hovered() {
        painter.rect_filled(rect, CornerRadius::same(8), color::CARD);
    }
    let text_color = if selected || response.hovered() {
        color::TEXT
    } else {
        color::TEXT_MUTED
    };
    painter.galley(rect.center() - galley.size() / 2.0, galley, text_color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Muted text centred in `rect`.
pub fn empty_state(ui: &Ui, rect: Rect, text: &str) {
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        TextStyle::Body.resolve(ui.style()),
        color::TEXT_MUTED,
    );
}

/// Status message centred in `rect`, with an optional muted detail line.
pub fn status(ui: &Ui, rect: Rect, text: &str, detail: Option<&str>) {
    let painter = ui.painter();
    let body = TextStyle::Body.resolve(ui.style());
    let offset = if detail.is_some() { 12.0 } else { 0.0 };
    painter.text(
        rect.center() - vec2(0.0, offset),
        Align2::CENTER_CENTER,
        text,
        body,
        color::TEXT,
    );
    if let Some(detail) = detail {
        painter.text(
            rect.center() + vec2(0.0, offset),
            Align2::CENTER_CENTER,
            detail,
            TextStyle::Small.resolve(ui.style()),
            color::TEXT_MUTED,
        );
    }
}

/// Light filled button for the main action of a dialog.
pub fn primary_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(label).color(color::ON_PRIMARY))
        .fill(color::TEXT)
        .stroke(Stroke::NONE)
}
