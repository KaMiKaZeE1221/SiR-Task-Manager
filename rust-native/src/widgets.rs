//! Painter-based widgets that reproduce the Electron renderer's controls.

use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Galley, Id, Mesh, Pos2, Rect, Response, Sense, Shape,
    Stroke, StrokeKind, TextFormat, Ui, Vec2, epaint, text::LayoutJob,
};

use crate::theme::{self, Theme, alpha, brighten, font};

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

/// One line of text, optionally letter-spaced and cut with an ellipsis at `max_width`.
pub fn line_job(text: &str, font: FontId, color: Color32, spacing: f32, max_width: f32) -> LayoutJob {
    let mut job = LayoutJob::single_section(
        text.to_owned(),
        TextFormat { font_id: font, color, extra_letter_spacing: spacing, ..Default::default() },
    );
    job.wrap.max_width = if max_width.is_finite() { max_width.max(1.0) } else { f32::INFINITY };
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    job
}

pub fn galley(painter: &egui::Painter, text: &str, font: FontId, color: Color32) -> Arc<Galley> {
    painter.layout_job(line_job(text, font, color, 0.0, f32::INFINITY))
}

pub fn text_width(painter: &egui::Painter, text: &str, font: FontId) -> f32 {
    galley(painter, text, font, Color32::WHITE).size().x
}

pub fn spaced_width(painter: &egui::Painter, text: &str, font: FontId, spacing: f32) -> f32 {
    painter.layout_job(line_job(text, font, Color32::WHITE, spacing, f32::INFINITY)).size().x
}

/// Paint one line of text anchored at `pos`; returns the painted rectangle.
pub fn text(
    painter: &egui::Painter,
    pos: Pos2,
    align: Align2,
    value: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> Rect {
    spaced(painter, pos, align, value, font, color, 0.0, max_width)
}

#[allow(clippy::too_many_arguments)]
pub fn spaced(
    painter: &egui::Painter,
    pos: Pos2,
    align: Align2,
    value: &str,
    font: FontId,
    color: Color32,
    spacing: f32,
    max_width: f32,
) -> Rect {
    let galley = painter.layout_job(line_job(value, font, color, spacing, max_width));
    let rect = align.anchor_size(pos, galley.size());
    painter.galley(rect.min, galley, color);
    rect
}

/// Wrapped paragraph allocated in the current layout.
pub fn paragraph(ui: &mut Ui, value: &str, font: FontId, color: Color32, width: f32, line_height: f32) -> Rect {
    let mut job = LayoutJob::single_section(
        value.to_owned(),
        TextFormat { font_id: font, color, line_height: Some(line_height), ..Default::default() },
    );
    job.wrap.max_width = width.max(10.0);
    let galley = ui.painter().layout_job(job);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, galley.size().y), Sense::hover());
    ui.painter().galley(rect.min, galley, color);
    rect
}

/// A paragraph built from several styled runs (`<strong>` inside `<p>`).
pub fn rich_paragraph(
    ui: &mut Ui,
    runs: &[(&str, FontId, Color32)],
    width: f32,
    line_height: f32,
) -> Rect {
    let mut job = LayoutJob::default();
    for (value, font, color) in runs {
        job.append(
            value,
            0.0,
            TextFormat { font_id: font.clone(), color: *color, line_height: Some(line_height), ..Default::default() },
        );
    }
    job.wrap.max_width = width.max(10.0);
    let galley = ui.painter().layout_job(job);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, galley.size().y), Sense::hover());
    ui.painter().galley(rect.min, galley, Color32::WHITE);
    rect
}

pub fn wrapped_height(painter: &egui::Painter, value: &str, font: FontId, width: f32, line_height: f32) -> f32 {
    let mut job = LayoutJob::single_section(
        value.to_owned(),
        TextFormat { font_id: font, line_height: Some(line_height), ..Default::default() },
    );
    job.wrap.max_width = width.max(10.0);
    painter.layout_job(job).size().y
}

/// CSS `line-height: 1.25` box height for a font size.
pub fn line(size: f32) -> f32 {
    (size * 1.25).round()
}

// ---------------------------------------------------------------------------
// Boxes
// ---------------------------------------------------------------------------

pub fn boxed(painter: &egui::Painter, rect: Rect, radius: f32, fill: Color32, border: Color32) {
    painter.rect(rect, radius, fill, Stroke::new(1.0, border), StrokeKind::Inside);
}

pub fn shadow(painter: &egui::Painter, rect: Rect, radius: f32, offset_y: f32, blur: f32, color: Color32) {
    let shadow = epaint::Shadow {
        offset: [0, offset_y.round() as i8],
        blur: blur.min(255.0) as u8,
        spread: 0,
        color,
    };
    painter.add(shadow.as_shape(rect, CornerRadius::same(radius.round() as u8)));
}

/// Horizontal gradient for rectangles with square corners.
pub fn horizontal_gradient(painter: &egui::Painter, rect: Rect, left: Color32, right: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), left);
    mesh.colored_vertex(rect.right_top(), right);
    mesh.colored_vertex(rect.right_bottom(), right);
    mesh.colored_vertex(rect.left_bottom(), left);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

/// Diagonal (135deg) gradient for square-cornered rectangles.
pub fn diagonal_gradient(painter: &egui::Painter, rect: Rect, start: Color32, end: Color32) {
    let middle = lerp_color(start, end, 0.5);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), start);
    mesh.colored_vertex(rect.right_top(), middle);
    mesh.colored_vertex(rect.right_bottom(), end);
    mesh.colored_vertex(rect.left_bottom(), middle);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let channel = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(channel(a.r(), b.r()), channel(a.g(), b.g()), channel(a.b(), b.b()), channel(a.a(), b.a()))
}

/// `radial-gradient(circle, color, transparent radius)`.
pub fn radial_glow(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    let steps = 64;
    for index in 0..=steps {
        let angle = index as f32 / steps as f32 * std::f32::consts::TAU;
        mesh.colored_vertex(center + Vec2::angled(angle) * radius, Color32::TRANSPARENT);
    }
    for index in 1..=steps as u32 {
        mesh.add_triangle(0, index, index + 1);
    }
    painter.add(Shape::mesh(mesh));
}

// ---------------------------------------------------------------------------
// Charts
// ---------------------------------------------------------------------------

/// `makePath` drawn as an area and a line inside `rect`.
pub fn chart(
    painter: &egui::Painter,
    rect: Rect,
    values: &[f64],
    max: f64,
    line: Color32,
    area: Color32,
    stroke: f32,
) {
    if values.is_empty() || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let max = if max > 0.0 { max } else { 1.0 };
    let points: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let x = if values.len() == 1 {
                rect.right()
            } else {
                rect.left() + index as f32 * rect.width() / (values.len() - 1) as f32
            };
            let y = rect.bottom() - (value.clamp(0.0, max) / max) as f32 * rect.height();
            Pos2::new(x, y)
        })
        .collect();
    if area.a() > 0 {
        let mut mesh = Mesh::default();
        let bottom = rect.bottom();
        let mut previous = Pos2::new(rect.left(), bottom);
        let mut column = |from: Pos2, to: Pos2, mesh: &mut Mesh| {
            let base = mesh.vertices.len() as u32;
            mesh.colored_vertex(from, area);
            mesh.colored_vertex(to, area);
            mesh.colored_vertex(Pos2::new(to.x, bottom), area);
            mesh.colored_vertex(Pos2::new(from.x, bottom), area);
            mesh.add_triangle(base, base + 1, base + 2);
            mesh.add_triangle(base, base + 2, base + 3);
        };
        // The SVG area starts at the bottom-left corner and walks the points.
        for point in &points {
            column(previous, *point, &mut mesh);
            previous = *point;
        }
        column(previous, Pos2::new(rect.right(), bottom), &mut mesh);
        painter.add(Shape::mesh(mesh));
    }
    if points.len() == 1 {
        painter.circle_filled(points[0], stroke / 2.0, line);
    } else {
        painter.add(Shape::line(points, Stroke::new(stroke, line)));
    }
}

/// `<pattern id="grid">` and the `background-size: 45px 45px` grids.
pub fn grid(painter: &egui::Painter, rect: Rect, step: f32, color: Color32) {
    let mut x = rect.left();
    while x <= rect.right() {
        painter.vline(x, rect.y_range(), Stroke::new(1.0, color));
        x += step;
    }
    let mut y = rect.top();
    while y <= rect.bottom() {
        painter.hline(rect.x_range(), y, Stroke::new(1.0, color));
        y += step;
    }
}

pub fn spinner(ui: &Ui, painter: &egui::Painter, center: Pos2, theme: &Theme) {
    let radius = 6.5;
    painter.circle_stroke(center, radius, Stroke::new(2.0, theme.surface3));
    let time = ui.input(|input| input.time) as f32;
    let start = time * std::f32::consts::TAU / 0.7;
    let points: Vec<Pos2> = (0..=16)
        .map(|index| {
            let angle = start + index as f32 / 16.0 * std::f32::consts::FRAC_PI_2;
            center + Vec2::angled(angle - std::f32::consts::FRAC_PI_2) * radius
        })
        .collect();
    painter.add(Shape::line(points, Stroke::new(2.0, theme.accent)));
    ui.ctx().request_repaint();
}

// ---------------------------------------------------------------------------
// Buttons
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `.button` without modifier.
    Default,
    Primary,
    Secondary,
    Danger,
}

pub fn button_colors(theme: &Theme, kind: Kind) -> (Color32, Color32, Color32) {
    match kind {
        Kind::Default => (theme.surface2, theme.border_strong, theme.text),
        Kind::Primary => (theme.accent, theme.accent, theme::PRIMARY_TEXT),
        Kind::Secondary => (theme.surface, theme.border_strong, theme.text),
        Kind::Danger => (theme::DANGER_FILL, theme::DANGER_BORDER, Color32::WHITE),
    }
}

/// `.button` sized for the overall font size (`min-height: 34px; height: auto`).
pub fn button_height(size: f32) -> f32 {
    (size * 1.25 + 2.0).max(34.0).round()
}

pub fn button_width(painter: &egui::Painter, label: &str, size: f32) -> f32 {
    (text_width(painter, label, font(size, 600)) + 28.0).ceil()
}

pub fn button(ui: &mut Ui, theme: &Theme, label: &str, kind: Kind, enabled: bool) -> Response {
    button_sized(ui, theme, label, kind, enabled, theme.overall, None)
}

pub fn button_sized(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    kind: Kind,
    enabled: bool,
    size: f32,
    width: Option<f32>,
) -> Response {
    let width = width.unwrap_or_else(|| button_width(ui.painter(), label, size));
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(width, button_height(size)),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    paint_button(ui, theme, rect, label, kind, enabled && response.hovered(), size);
    if enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response }
}

pub fn paint_button(ui: &Ui, theme: &Theme, rect: Rect, label: &str, kind: Kind, hovered: bool, size: f32) {
    let (mut fill, mut border, mut color) = button_colors(theme, kind);
    if hovered {
        fill = brighten(fill, 1.11);
        border = brighten(border, 1.11);
        color = brighten(color, 1.11);
    }
    boxed(ui.painter(), rect, 8.0, fill, border);
    text(ui.painter(), rect.center(), Align2::CENTER_CENTER, label, font(size, 600), color, rect.width() - 8.0);
}

/// Small square-ish buttons drawn with explicit geometry (`.hex-colour-control button` etc.).
#[allow(clippy::too_many_arguments)]
pub fn plain_button(
    ui: &mut Ui,
    theme: &Theme,
    size: Vec2,
    label: &str,
    label_font: FontId,
    radius: f32,
    fill: Color32,
    border: Color32,
    color: Color32,
    hover_border: Option<Color32>,
    enabled: bool,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let hovered = enabled && response.hovered();
    let border = if hovered { hover_border.unwrap_or(border) } else { border };
    let color = if hovered { hover_border.unwrap_or(color) } else { color };
    boxed(ui.painter(), rect, radius, fill, border);
    let color = if enabled { color } else { alpha(color, 0.28 * color.a() as f32 / 255.0) };
    text(ui.painter(), rect.center(), Align2::CENTER_CENTER, label, label_font, color, rect.width());
    let _ = theme;
    if enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response }
}

// ---------------------------------------------------------------------------
// Toggles
// ---------------------------------------------------------------------------

/// `.switch`: 34×18 track with a 14px knob.
pub fn switch(ui: &mut Ui, theme: &Theme, id: Id, on: bool, enabled: bool) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(34.0, 18.0), if enabled { Sense::click() } else { Sense::hover() });
    let t = ui.ctx().animate_bool_with_time(id, on, 0.2);
    let track = lerp_color(theme.surface3, theme.accent, t);
    let knob = lerp_color(Color32::from_rgb(0x9c, 0xa4, 0xaa), Color32::from_rgb(0x0b, 0x15, 0x11), t);
    let painter = ui.painter();
    let mut track = track;
    let mut knob = knob;
    if !enabled {
        track = alpha(track, 0.5);
        knob = alpha(knob, 0.5);
    }
    painter.rect_filled(rect, 10.0, track);
    let x = rect.left() + 2.0 + 16.0 * t + 7.0;
    painter.circle_filled(Pos2::new(x, rect.center().y), 7.0, knob);
    if enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response }
}

/// Native checkbox with `accent-color: var(--accent)`.
pub fn paint_checkbox(painter: &egui::Painter, theme: &Theme, rect: Rect, checked: bool, enabled: bool, hovered: bool) {
    let opacity = if enabled { 1.0 } else { 0.5 };
    if checked {
        painter.rect_filled(rect, 2.5, alpha(theme.accent, opacity));
        let tick = if theme.accent.r() as u32 + theme.accent.g() as u32 + theme.accent.b() as u32 > 380 {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
        let a = Pos2::new(rect.left() + rect.width() * 0.22, rect.center().y + 0.2);
        let b = Pos2::new(rect.left() + rect.width() * 0.42, rect.bottom() - rect.height() * 0.27);
        let c = Pos2::new(rect.right() - rect.width() * 0.2, rect.top() + rect.height() * 0.28);
        painter.add(Shape::line(vec![a, b, c], Stroke::new(1.8, alpha(tick, opacity))));
    } else {
        let fill = if theme.dark { Color32::from_rgb(0x3b, 0x3b, 0x3b) } else { Color32::WHITE };
        let border = if hovered {
            if theme.dark { Color32::from_gray(0xb0) } else { Color32::from_gray(0x50) }
        } else if theme.dark {
            Color32::from_gray(0x85)
        } else {
            Color32::from_gray(0x76)
        };
        painter.rect(rect, 2.5, alpha(fill, opacity), Stroke::new(1.0, alpha(border, opacity)), StrokeKind::Inside);
    }
}

pub fn checkbox(ui: &mut Ui, theme: &Theme, checked: bool, enabled: bool) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::splat(13.0), if enabled { Sense::click() } else { Sense::hover() });
    paint_checkbox(ui.painter(), theme, rect, checked, enabled, response.hovered());
    response
}

// ---------------------------------------------------------------------------
// Fields
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct FieldStyle {
    pub fill: Color32,
    pub border: Color32,
    pub radius: f32,
    pub padding: f32,
    pub font_size: f32,
}

/// Single-line text input painted like the stylesheet's fields.
#[allow(clippy::too_many_arguments)]
pub fn text_input(
    ui: &mut Ui,
    theme: &Theme,
    id: Id,
    value: &mut String,
    placeholder: &str,
    rect: Rect,
    style: FieldStyle,
    text_font: FontId,
    focus_ring: bool,
    enabled: bool,
) -> Response {
    let frame = ui.painter().add(Shape::Noop);
    let inner = rect.shrink2(Vec2::new(style.padding, 0.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().interact_size.y = inner.height().min(child.spacing().interact_size.y);
    let edit = egui::TextEdit::singleline(value)
        .id(id)
        .frame(egui::Frame::NONE)
        .font(text_font.clone())
        .text_color(theme.text)
        .hint_text(egui::RichText::new(placeholder).font(text_font).color(theme.muted))
        .margin(egui::Margin::ZERO)
        .interactive(enabled)
        .desired_width(inner.width());
    let response = child.add(edit);
    let border = if response.has_focus() && focus_ring { theme.accent_a(0.5) } else { style.border };
    ui.painter().set(
        frame,
        epaint::RectShape::new(rect, style.radius, style.fill, Stroke::new(1.0, border), StrokeKind::Inside),
    );
    if response.has_focus() && focus_ring {
        ui.painter().rect_stroke(rect.expand(3.0), style.radius + 3.0, Stroke::new(3.0, theme.accent_a(0.08)), StrokeKind::Inside);
    }
    ui.advance_cursor_after_rect(rect);
    response
}

/// Native `<select>` with a styled popup list.
#[allow(clippy::too_many_arguments)]
pub fn select(
    ui: &mut Ui,
    theme: &Theme,
    id: impl std::hash::Hash + std::fmt::Debug,
    rect: Rect,
    style: FieldStyle,
    options: &[(&str, &str)],
    current: &str,
    enabled: bool,
) -> Option<String> {
    let id = ui.scope_id().with(("pulse-select", id));
    let response = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let label = options
        .iter()
        .find(|(value, _)| *value == current)
        .map(|(_, label)| *label)
        .unwrap_or_else(|| options.first().map(|(_, label)| *label).unwrap_or(""));
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    let border = if open { theme.accent_a(0.75) } else { style.border };
    let opacity = if enabled { 1.0 } else { 0.5 };
    boxed(ui.painter(), rect, style.radius, alpha(style.fill, opacity), alpha(border, opacity));
    let text_font = font(style.font_size, 400);
    let arrow_space = 18.0;
    text(
        ui.painter(),
        Pos2::new(rect.left() + style.padding, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        text_font.clone(),
        alpha(theme.text, opacity),
        rect.width() - style.padding - arrow_space,
    );
    // Chromium's dropdown chevron.
    let center = Pos2::new(rect.right() - 11.0, rect.center().y);
    let chevron = vec![center + Vec2::new(-3.5, -1.8), center + Vec2::new(0.0, 1.8), center + Vec2::new(3.5, -1.8)];
    ui.painter().add(Shape::line(chevron, Stroke::new(1.3, alpha(theme.text, opacity))));
    let mut changed = None;
    if enabled {
        let width = rect.width().max(120.0);
        let popup_frame = egui::Frame::new()
            .fill(theme.surface2)
            .stroke(Stroke::new(1.0, theme.border_strong))
            .corner_radius(6)
            .inner_margin(egui::Margin::same(3));
        egui::Popup::menu(&response)
            .width(width)
            .frame(popup_frame)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
            .show(|ui| {
                ui.set_min_width(width - 6.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    for (value, label) in options {
                        let height = (style.font_size * 1.25 + 10.0).round().max(24.0);
                        let (item, item_response) =
                            ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
                        let selected = *value == current;
                        if item_response.hovered() || selected {
                            ui.painter().rect_filled(
                                item,
                                4.0,
                                if item_response.hovered() { theme.accent_a(0.22) } else { theme.surface3 },
                            );
                        }
                        text(
                            ui.painter(),
                            Pos2::new(item.left() + 8.0, item.center().y),
                            Align2::LEFT_CENTER,
                            label,
                            text_font.clone(),
                            theme.text,
                            item.width() - 12.0,
                        );
                        if item_response.clicked() && !selected {
                            changed = Some((*value).to_owned());
                        }
                    }
                });
            });
        response.on_hover_cursor(CursorIcon::PointingHand);
    }
    changed
}

// ---------------------------------------------------------------------------
// Small decorations
// ---------------------------------------------------------------------------

/// `.status-pill` / `.network-chip`: returns the painted rectangle.
#[allow(clippy::too_many_arguments)]
pub fn pill(
    painter: &egui::Painter,
    left_center: Pos2,
    label: &str,
    label_font: FontId,
    fill: Color32,
    color: Color32,
    padding: Vec2,
    max_width: f32,
) -> Rect {
    let galley = painter.layout_job(line_job(label, label_font, color, 0.0, max_width - padding.x * 2.0));
    let size = galley.size() + padding * 2.0;
    let rect = Rect::from_min_size(Pos2::new(left_center.x, left_center.y - size.y / 2.0), size);
    painter.rect_filled(rect, 10.0, fill);
    painter.galley(rect.min + padding, galley, color);
    rect
}

pub fn pill_width(painter: &egui::Painter, label: &str, label_font: FontId, padding_x: f32) -> f32 {
    text_width(painter, label, label_font) + padding_x * 2.0
}

/// Thin chevron used by `›` toggles and `⌄` disclosure indicators.
pub fn chevron(painter: &egui::Painter, center: Pos2, size: f32, rotation: f32, color: Color32) {
    let base = [Vec2::new(-0.25, -0.5), Vec2::new(0.25, 0.0), Vec2::new(-0.25, 0.5)];
    let (sin, cos) = rotation.sin_cos();
    let points = base
        .iter()
        .map(|point| {
            let rotated = Vec2::new(point.x * cos - point.y * sin, point.x * sin + point.y * cos);
            center + rotated * size
        })
        .collect();
    painter.add(Shape::line(points, Stroke::new(1.5, color)));
}

/// Longest side, in pixels, of any picture kept on the GPU. The largest image the
/// UI draws is 44 points, so this stays sharp up to 290% scaling while an account
/// picture (often 1080x1080, 4.7 MB) shrinks to about 64 KB.
const TEXTURE_MAX_SIDE: u32 = 128;

/// A texture for an RGBA icon, cached by key.
pub fn texture(ctx: &egui::Context, key: &str, image: &image::RgbaImage) -> egui::TextureHandle {
    let largest = image.width().max(image.height());
    let scaled;
    let image = if largest > TEXTURE_MAX_SIDE {
        let scale = TEXTURE_MAX_SIDE as f32 / largest as f32;
        let width = ((image.width() as f32 * scale).round() as u32).max(1);
        let height = ((image.height() as f32 * scale).round() as u32).max(1);
        scaled = image::imageops::resize(image, width, height, image::imageops::FilterType::Lanczos3);
        &scaled
    } else {
        image
    };
    let size = [image.width() as usize, image.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
    ctx.load_texture(key, color, egui::TextureOptions::LINEAR)
}

/// Paint `texture` inside `rect` keeping its aspect ratio (`object-fit: contain`).
pub fn image_contain(painter: &egui::Painter, rect: Rect, texture: &egui::TextureHandle) {
    let size = texture.resolution_vec2();
    if size.x <= 0.0 || size.y <= 0.0 {
        return;
    }
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    let drawn = Rect::from_center_size(rect.center(), size * scale);
    painter.image(texture.id(), drawn, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
}

/// Paint `texture` covering `rect` (`object-fit: cover`), clipped to a circle when `round`.
pub fn image_cover(painter: &egui::Painter, rect: Rect, texture: &egui::TextureHandle, round: bool) {
    let size = texture.resolution_vec2();
    if size.x <= 0.0 || size.y <= 0.0 {
        return;
    }
    let scale = (rect.width() / size.x).max(rect.height() / size.y);
    let drawn = size * scale;
    let uv_size = Vec2::new(rect.width() / drawn.x, rect.height() / drawn.y);
    let uv_min = Pos2::new((1.0 - uv_size.x) / 2.0, (1.0 - uv_size.y) / 2.0);
    let uv = Rect::from_min_size(uv_min, uv_size);
    if round {
        // Approximate the circular mask with a textured fan.
        let mut mesh = Mesh::with_texture(texture.id());
        let center = rect.center();
        let radius = rect.width().min(rect.height()) / 2.0;
        let to_uv = |point: Pos2| {
            let t = (point - rect.min) / rect.size();
            Pos2::new(uv.min.x + t.x * uv.width(), uv.min.y + t.y * uv.height())
        };
        mesh.vertices.push(epaint::Vertex { pos: center, uv: to_uv(center), color: Color32::WHITE });
        let steps = 48;
        for index in 0..=steps {
            let point = center + Vec2::angled(index as f32 / steps as f32 * std::f32::consts::TAU) * radius;
            mesh.vertices.push(epaint::Vertex { pos: point, uv: to_uv(point), color: Color32::WHITE });
        }
        for index in 1..=steps as u32 {
            mesh.add_triangle(0, index, index + 1);
        }
        painter.add(Shape::mesh(mesh));
    } else {
        painter.image(texture.id(), rect, uv, Color32::WHITE);
    }
}

/// Vertical separator / hairline helpers.
pub fn hline(painter: &egui::Painter, left: f32, right: f32, y: f32, color: Color32) {
    painter.hline(left..=right, y.round() - 0.5, Stroke::new(1.0, color));
}

pub fn vline(painter: &egui::Painter, x: f32, top: f32, bottom: f32, color: Color32) {
    painter.vline(x.round() - 0.5, top..=bottom, Stroke::new(1.0, color));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_height_follows_font_size() {
        assert_eq!(button_height(12.0), 34.0);
        assert_eq!(button_height(16.0), 34.0);
    }

    #[test]
    fn lerp_endpoints() {
        let a = Color32::from_rgb(0, 0, 0);
        let b = Color32::from_rgb(200, 100, 50);
        assert_eq!(lerp_color(a, b, 1.0), b);
        assert_eq!(lerp_color(a, b, 0.0), a);
    }
}

/// Line-art icons for the two emoji Pulse used (🌡 and 🛡), so the ~12 MB Segoe UI
/// Emoji font never has to be loaded. `size` is the glyph's font size.
pub fn paint_glyph(painter: &egui::Painter, center: Pos2, size: f32, color: Color32, glyph: &str) -> bool {
    let stroke = egui::Stroke::new((size * 0.09).max(1.2), color);
    let u = size / 16.0;
    match glyph {
        "🌡" => {
            // Thermometer: a rounded stem with a bulb and its mercury.
            let stem = Rect::from_center_size(center + Vec2::new(0.0, -2.5 * u), Vec2::new(4.0 * u, 10.0 * u));
            let bulb = center + Vec2::new(0.0, 4.5 * u);
            painter.rect_stroke(stem, 2.0 * u, stroke, egui::StrokeKind::Middle);
            painter.circle_filled(bulb, 3.2 * u, color);
            painter.line_segment([bulb, center + Vec2::new(0.0, -3.0 * u)], egui::Stroke::new(1.6 * u, color));
            true
        }
        "🛡" => {
            // Shield outline.
            let points = vec![
                center + Vec2::new(0.0, -7.0 * u),
                center + Vec2::new(6.0 * u, -4.5 * u),
                center + Vec2::new(5.5 * u, 1.5 * u),
                center + Vec2::new(0.0, 7.0 * u),
                center + Vec2::new(-5.5 * u, 1.5 * u),
                center + Vec2::new(-6.0 * u, -4.5 * u),
            ];
            painter.add(egui::Shape::closed_line(points, stroke));
            true
        }
        _ => false,
    }
}
