//! Window chrome: title bar, navigation, page toolbar, alert, toasts and the
//! frameless-window resize edges (`.app-shell`, `.titlebar`, `.sidebar`, `.content`).

use eframe::egui::{
    self, Align2, Color32, CursorIcon, Id, Order, Pos2, Rect, ResizeDirection, Sense, Stroke, Ui, Vec2,
    ViewportCommand,
};

use crate::app::{Page, PulseApp};
use crate::theme::{self, alpha, font, mono};
use crate::widgets::{self as w, Kind};

pub const TITLEBAR: f32 = 42.0;

impl PulseApp {
    pub fn sidebar_width(&self) -> f32 {
        if self.settings.sidebar_collapsed {
            68.0
        } else if self.narrow() {
            205.0
        } else {
            254.0
        }
    }

    pub fn viewport_height(&self, ui: &Ui) -> f32 {
        ui.ctx().content_rect().height()
    }

    pub fn draw(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.apply_style(&ctx);
        self.keyboard(&ctx);
        let theme = self.theme.clone();
        egui::Panel::top("pulse-titlebar")
            .exact_size(TITLEBAR)
            .resizable(false)
            .frame(egui::Frame::new().fill(theme.sidebar))
            .show_separator_line(false)
            .show(ui, |ui| self.titlebar(ui));
        egui::Panel::left("pulse-sidebar")
            .exact_size(self.sidebar_width())
            .resizable(false)
            .frame(egui::Frame::new().fill(theme.sidebar))
            .show_separator_line(false)
            .show(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme.bg)).show(ui, |ui| self.content(ui));
        self.overlays(&ctx);
        self.toasts_layer(&ctx);
        self.resize_edges(&ctx);
    }

    fn apply_style(&self, ctx: &egui::Context) {
        let theme = &self.theme;
        let mut visuals = if theme.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        visuals.panel_fill = theme.bg;
        visuals.window_fill = theme.surface;
        visuals.extreme_bg_color = theme.surface2;
        visuals.override_text_color = None;
        visuals.selection.bg_fill = theme.accent_a(0.35);
        visuals.selection.stroke = Stroke::new(1.0, theme.text);
        visuals.text_cursor.stroke = Stroke::new(1.5, theme.text);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, theme.border);
        ctx.set_visuals(visuals);
        ctx.global_style_mut(|style| {
            style.spacing.item_spacing = Vec2::ZERO;
            style.spacing.scroll.bar_width = 10.0;
            style.spacing.scroll.floating = true;
            style.interaction.selectable_labels = false;
        });
    }

    /// `document.addEventListener('keydown', …)`.
    fn keyboard(&mut self, ctx: &egui::Context) {
        let (ctrl_k, delete, escape) = ctx.input_mut(|input| {
            (
                input.consume_key(egui::Modifiers::CTRL, egui::Key::K),
                input.key_pressed(egui::Key::Delete),
                input.key_pressed(egui::Key::Escape),
            )
        });
        let typing = ctx.memory(|memory| memory.focused().is_some()) && ctx.egui_wants_keyboard_input();
        if ctrl_k && self.page.is_searchable() {
            self.search_focus = true;
        }
        if delete && !typing && matches!(self.page, Page::Processes | Page::Details) {
            self.end_selected(false);
        }
        if escape {
            self.run_modal = None;
            self.detail_modal = None;
            self.affinity_modal = None;
            self.policy_modal = None;
            self.driver_modal = false;
            self.system_monitor_modal = false;
            self.context_menu = None;
            self.column_manager = None;
        }
    }

    // -- title bar --------------------------------------------------------------

    fn titlebar(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let rect = ui.max_rect();
        let painter = ui.painter().clone();
        w::hline(&painter, rect.left(), rect.right(), rect.bottom(), theme.border);
        let controls_width = 46.0 * 3.0;
        let drag_rect = Rect::from_min_max(rect.min, Pos2::new(rect.right() - controls_width, rect.bottom()));
        let drag = ui.interact(drag_rect, Id::unique("pulse-title-drag"), Sense::click_and_drag());
        if drag.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!self.maximized));
        }
        let mut x = rect.left() + 14.0;
        let center = rect.center().y;
        if let Some(texture) = &self.brand_icon {
            w::image_contain(&painter, Rect::from_center_size(Pos2::new(x + 10.5, center), Vec2::splat(21.0)), texture);
        }
        x += 21.0 + 9.0;
        let name = w::text(&painter, Pos2::new(x, center), Align2::LEFT_CENTER, "SiR Task Manager", font(12.0, 650), theme.text, f32::INFINITY);
        x = name.right() + 9.0 + 3.0;
        painter.vline(x.round() + 0.5, (center - 6.5)..=(center + 6.5), Stroke::new(1.0, theme.border_strong));
        x += 1.0 + 3.0 + 9.0;
        let toggle = Rect::from_min_size(Pos2::new(x, center - 13.0), Vec2::splat(26.0));
        let response = ui.interact(toggle, Id::unique("pulse-sidebar-toggle"), Sense::click());
        let hovered = response.hovered();
        if hovered {
            painter.rect_filled(toggle, 6.0, theme.surface3);
        }
        let glyph = if self.settings.sidebar_collapsed { "☷" } else { "☰" };
        w::text(&painter, toggle.center(), Align2::CENTER_CENTER, glyph, font(13.0, 400), if hovered { theme.text } else { theme.muted }, 26.0);
        let response = response
            .on_hover_text(if self.settings.sidebar_collapsed { "Expand navigation" } else { "Collapse navigation" })
            .on_hover_cursor(CursorIcon::PointingHand);
        if response.clicked() {
            self.settings.sidebar_collapsed = !self.settings.sidebar_collapsed;
            self.save_settings();
        }
        x = toggle.right() + 9.0;
        w::text(&painter, Pos2::new(x, center), Align2::LEFT_CENTER, self.page.meta().1, font(theme.nav, 400), theme.muted, drag_rect.right() - x);

        // Window controls.
        let ctx = ui.ctx().clone();
        for (index, (action, glyph)) in [("minimize", "—"), ("maximize", "□"), ("close", "×")].into_iter().enumerate() {
            let button = Rect::from_min_size(Pos2::new(rect.right() - controls_width + index as f32 * 46.0, rect.top()), Vec2::new(46.0, rect.height() - 1.0));
            let response = ui.interact(button, Id::unique(("pulse-window", action)), Sense::click());
            let close = action == "close";
            let mut color = theme.text;
            if response.hovered() {
                painter.rect_filled(button, 0.0, if close { theme::CLOSE_HOVER } else { theme.surface3 });
                if close {
                    color = Color32::WHITE;
                }
            }
            w::text(&painter, button.center(), Align2::CENTER_CENTER, glyph, font(15.0, 400), color, 46.0);
            if response.clicked() {
                self.window_action(&ctx, action);
            }
        }
    }

    // -- sidebar ----------------------------------------------------------------

    fn sidebar(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let rect = ui.max_rect();
        let painter = ui.painter().clone();
        w::vline(&painter, rect.right(), rect.top(), rect.bottom(), theme.border);
        let collapsed = self.settings.sidebar_collapsed;
        let pad_x = if collapsed { 8.0 } else { 13.0 };
        let inner = Rect::from_min_max(
            Pos2::new(rect.left() + pad_x, rect.top() + 20.0),
            Pos2::new(rect.right() - 1.0 - pad_x, rect.bottom() - 16.0),
        );
        // Brand row.
        let brand_left = inner.left() + if collapsed { 7.0 } else { 11.0 };
        let brand = Rect::from_min_size(Pos2::new(brand_left, inner.top() + 3.0), Vec2::splat(36.0));
        if let Some(texture) = &self.brand_icon {
            w::image_contain(&painter, brand, texture);
        }
        if !collapsed {
            let x = brand.right() + 12.0;
            let title_height = 17.0 * 1.33;
            let total = title_height + 2.0 + 13.0;
            let top = brand.center().y - total / 2.0;
            w::spaced(&painter, Pos2::new(x, top), Align2::LEFT_TOP, "SiR Task Manager", font(17.0, 700), theme.text, 0.1, inner.right() - x);
            w::spaced(&painter, Pos2::new(x, top + title_height + 2.0), Align2::LEFT_TOP, "SYSTEM INTELLIGENCE", font(10.0, 400), theme.muted, 0.5, inner.right() - x);
        }
        let mut y = brand.bottom() + 22.0;

        // Footer is anchored to the bottom.
        let nav_height = (theme.nav * 2.0 + 18.0).max(43.0);
        let identity_height = 14.0 + 30.0 + 2.0;
        let footer_top = inner.bottom() - identity_height - 16.0 - nav_height;
        let nav_clip = Rect::from_min_max(Pos2::new(rect.left(), y), Pos2::new(rect.right(), footer_top - 4.0));
        let count = self.snapshot.as_ref().map(|snapshot| snapshot.processes.len().to_string()).unwrap_or_else(|| "—".into());
        let mut navigate = None;
        let mut nav_ui = ui.new_child(egui::UiBuilder::new().max_rect(nav_clip));
        egui::ScrollArea::vertical().id_salt("pulse-nav").auto_shrink([false, false]).show(&mut nav_ui, |ui| {
            for (index, page) in Page::NAVIGATION.into_iter().enumerate() {
                let item = Rect::from_min_size(Pos2::new(inner.left(), y), Vec2::new(inner.width(), nav_height));
                let (item, _) = ui.allocate_exact_size(item.size(), Sense::hover());
                let badge = (index == 0).then_some(count.as_str());
                if self.nav_item(ui, item, page, badge) {
                    navigate = Some(page);
                }
                ui.add_space(4.0);
                y += nav_height + 4.0;
            }
        });
        let settings_item = Rect::from_min_size(Pos2::new(inner.left(), footer_top), Vec2::new(inner.width(), nav_height));
        let mut settings_ui = ui.new_child(egui::UiBuilder::new().max_rect(settings_item));
        if self.nav_item(&mut settings_ui, settings_item, Page::Settings, None) {
            navigate = Some(Page::Settings);
        }
        // System identity.
        let identity_top = settings_item.bottom() + 16.0;
        w::hline(&painter, inner.left(), inner.right(), identity_top, theme.border);
        let avatar_x = if collapsed { inner.center().x - 15.0 } else { inner.left() + 9.0 };
        let avatar = Rect::from_min_size(Pos2::new(avatar_x, identity_top + 14.0), Vec2::splat(30.0));
        painter.circle_filled(avatar.center(), 15.0, w::lerp_color(theme.accent_a(0.35), alpha(theme::BLUE, 0.3), 0.5));
        let image = self.account_image.as_ref().and_then(|path| self.file_icons.get(path));
        match image {
            Some(texture) => w::image_cover(&painter, avatar, texture, true),
            None => {
                w::text(&painter, avatar.center(), Align2::CENTER_CENTER, &self.account_initial, font(10.0, 700), theme.text, 30.0);
            }
        }
        if !collapsed {
            let x = avatar.right() + 9.0;
            let width = inner.right() - x;
            let line = theme.nav * 1.2;
            let top = avatar.center().y - line;
            w::text(&painter, Pos2::new(x, top), Align2::LEFT_TOP, &self.account_name, font(theme.nav, 700), theme.text, width);
            let os = if self.static_info.os.is_empty() { "Windows" } else { self.static_info.os.as_str() };
            w::text(&painter, Pos2::new(x, top + line), Align2::LEFT_TOP, os, font(theme.nav, 400), theme.muted, width);
            // `.live-dot` at left 34px, bottom 1px of the identity row.
            let dot = Pos2::new(inner.left() + 34.0 + 5.5, avatar.bottom() + 2.0 - 1.0 - 5.5);
            painter.circle_filled(dot, 7.0, theme.accent_a(0.25));
            painter.circle_filled(dot, 5.5, theme.sidebar);
            painter.circle_filled(dot, 3.5, theme.accent);
        }
        if let Some(page) = navigate {
            self.navigate(page);
        }
    }

    fn nav_item(&mut self, ui: &mut Ui, rect: Rect, page: Page, badge: Option<&str>) -> bool {
        let theme = &self.theme;
        let response = ui.interact(rect, Id::unique(("pulse-nav", page.key())), Sense::click());
        let active = self.page == page;
        let painter = ui.painter();
        let collapsed = self.settings.sidebar_collapsed;
        if active {
            w::boxed(painter, rect, 9.0, theme.accent_a(0.09), theme.accent_a(0.16));
            let bar = Rect::from_center_size(Pos2::new(rect.left() + 0.5, rect.center().y), Vec2::new(3.0, 19.0));
            w::shadow(painter, bar, 3.0, 0.0, 14.0, theme.accent_a(0.55));
            painter.rect_filled(bar, 3.0, theme.accent);
        } else if response.hovered() {
            painter.rect_filled(rect, 9.0, theme.surface2);
        }
        let text_color = if active || response.hovered() { theme.text } else { theme.muted };
        let (glyph, label) = page.nav();
        let icon_color = if active { theme.accent } else { theme.muted };
        if collapsed {
            w::text(painter, rect.center(), Align2::CENTER_CENTER, glyph, font(18.0, 400), icon_color, rect.width());
        } else {
            let icon_center = Pos2::new(rect.left() + 12.0 + 9.0, rect.center().y);
            w::text(painter, icon_center, Align2::CENTER_CENTER, glyph, font(18.0, 400), icon_color, 30.0);
            let mut right = rect.right() - 12.0;
            if let Some(badge) = badge {
                let badge_font = font(10.0, 400);
                let width = w::pill_width(painter, badge, badge_font.clone(), 7.0);
                w::pill(painter, Pos2::new(right - width, rect.center().y), badge, badge_font, theme.surface3, theme.muted, Vec2::new(7.0, 2.0), width);
                right -= width + 4.0;
            }
            let x = rect.left() + 12.0 + 30.0;
            w::text(painter, Pos2::new(x, rect.center().y), Align2::LEFT_CENTER, label, font(theme.nav, 400), text_color, right - x);
        }
        response.on_hover_cursor(CursorIcon::PointingHand).clicked()
    }

    // -- content ----------------------------------------------------------------

    fn content(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let rect = ui.max_rect();
        // radial-gradient(circle at 85% -10%, rgba(accent,.055), transparent 30%)
        let center = Pos2::new(rect.left() + rect.width() * 0.85, rect.top() - rect.height() * 0.10);
        let farthest = [rect.left_bottom(), rect.left_top(), rect.right_bottom(), rect.right_top()]
            .iter()
            .map(|corner| corner.distance(center))
            .fold(0.0, f32::max);
        let painter = ui.painter().with_clip_rect(rect);
        w::radial_glow(&painter, center, farthest * 0.30, theme.accent_a(0.055));
        let side = if self.narrow() { 24.0 } else { 34.0 };
        egui::ScrollArea::vertical()
            .id_salt(("pulse-content", self.page.key()))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(egui::Margin { left: side as i8, right: side as i8, top: 29, bottom: 38 })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        self.page_toolbar(ui);
                        self.alert_bar(ui);
                        match self.page {
                            Page::Processes => self.processes_page(ui),
                            Page::Performance => self.performance_page(ui),
                            Page::Network => self.network_page(ui),
                            Page::History => self.history_page(ui),
                            Page::Users => self.users_page(ui),
                            Page::Details => self.details_page(ui),
                            Page::Services => self.services_page(ui),
                            Page::Settings => self.settings_page(ui),
                        }
                    });
            });
    }

    fn page_toolbar(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let (eyebrow, title, placeholder) = self.page.meta();
        let width = ui.available_width();
        let heading_height: f32 = 12.0 + 2.0 + 29.0 * 1.33;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, heading_height.max(36.0)), Sense::hover());
        let painter = ui.painter().clone();
        w::spaced(&painter, rect.left_top(), Align2::LEFT_TOP, eyebrow, font(9.0, 700), theme.accent, 1.8, rect.width());
        w::spaced(&painter, Pos2::new(rect.left(), rect.top() + 14.0), Align2::LEFT_TOP, title, font(29.0, 650), theme.text, -0.8, rect.width());

        // Toolbar actions, aligned to the bottom of the heading.
        let bottom = rect.bottom();
        let run_label = "＋  Run new task";
        let run_width = w::button_width(&painter, run_label, theme.nav);
        let run = Rect::from_min_size(Pos2::new(rect.right() - run_width, bottom - 34.0), Vec2::new(run_width, 34.0));
        let mut run_ui = ui.new_child(egui::UiBuilder::new().max_rect(run));
        if w::button_sized(&mut run_ui, &theme, run_label, Kind::Primary, true, theme.nav, Some(run_width)).clicked() {
            self.run_modal = Some(crate::app::RunModal { focus: true, ..Default::default() });
        }
        let temp = Rect::from_min_size(Pos2::new(run.left() - 8.0 - 36.0, bottom - 34.0), Vec2::new(36.0, 34.0));
        let response = ui.interact(temp, Id::unique("pulse-temperature"), Sense::click());
        let fill = if response.hovered() { theme::brighten(theme.surface2, 1.11) } else { theme.surface2 };
        w::boxed(&painter, temp, 8.0, fill, theme.border_strong);
        w::paint_glyph(&painter, temp.center(), theme.nav * 1.3, theme.text, "🌡");
        if response.on_hover_text("Open SiR System Monitor").on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.open_system_monitor();
        }
        if self.page.is_searchable() {
            let search_width = if self.narrow() { 190.0 } else { 248.0 };
            let search = Rect::from_min_size(Pos2::new(temp.left() - 8.0 - search_width, bottom - 36.0 + 1.0), Vec2::new(search_width, 36.0));
            self.search_box(ui, search, placeholder);
        }
        ui.add_space(27.0);
    }

    fn search_box(&mut self, ui: &mut Ui, rect: Rect, placeholder: &str) {
        let theme = self.theme.clone();
        let painter = ui.painter().clone();
        let id = Id::unique(("pulse-search", self.page.key()));
        let focused = ui.memory(|memory| memory.has_focus(id));
        if focused {
            painter.rect_stroke(rect.expand(3.0), 11.0, Stroke::new(3.0, theme.accent_a(0.08)), egui::StrokeKind::Inside);
        }
        w::boxed(&painter, rect, 8.0, theme.surface, if focused { theme.accent_a(0.5) } else { theme.border });
        let glyph = w::text(&painter, Pos2::new(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, "⌕", font(16.0, 400), theme.muted, 20.0);
        let kbd_font = mono(13.0);
        let kbd_width = w::text_width(&painter, "Ctrl K", kbd_font.clone()) + 12.0;
        let kbd = Rect::from_min_size(Pos2::new(rect.right() - 10.0 - kbd_width, rect.center().y - 10.0), Vec2::new(kbd_width, 20.0));
        w::boxed(&painter, kbd, 4.0, theme.surface3, theme.border);
        w::text(&painter, kbd.center(), Align2::CENTER_CENTER, "Ctrl K", kbd_font, theme.muted, kbd_width);
        let field = Rect::from_min_max(Pos2::new(glyph.right() + 8.0, rect.top() + 1.0), Pos2::new(kbd.left() - 8.0, rect.bottom() - 1.0));
        let style = w::FieldStyle { fill: Color32::TRANSPARENT, border: Color32::TRANSPARENT, radius: 0.0, padding: 0.0, font_size: theme.overall };
        let mut value = self.search_input.clone();
        let response = w::text_input(ui, &theme, id, &mut value, placeholder, field, style, font(theme.overall, 400), false, true);
        if self.search_focus {
            response.request_focus();
            self.search_focus = false;
        }
        if value != self.search_input {
            self.search_input = value.clone();
            self.set_search(value);
        }
    }

    fn alert_bar(&mut self, ui: &mut Ui) {
        let Some(message) = self.alert.clone() else { return };
        let theme = self.theme.clone();
        let width = ui.available_width();
        let size = theme.overall;
        let height = (size * 1.25).max(19.0) + 20.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let painter = ui.painter().clone();
        let amber = Color32::from_rgb(255, 180, 65);
        w::boxed(&painter, rect, 8.0, alpha(amber, 0.08), alpha(amber, 0.28));
        let icon = Pos2::new(rect.left() + 12.0 + 9.5, rect.center().y);
        painter.circle_filled(icon, 9.5, theme::ALERT);
        w::text(&painter, icon, Align2::CENTER_CENTER, "!", font(size.min(12.0), 800), Color32::from_rgb(0x16, 0x11, 0x0a), 19.0);
        let close = Rect::from_center_size(Pos2::new(rect.right() - 12.0 - 6.0, rect.center().y), Vec2::new(16.0, 20.0));
        w::text(&painter, Pos2::new(icon.x + 9.5 + 10.0, rect.center().y), Align2::LEFT_CENTER, &message, font(size, 400), theme.text, close.left() - icon.x - 30.0);
        w::text(&painter, close.center(), Align2::CENTER_CENTER, "×", font(size, 400), theme.text, 16.0);
        if ui.interact(close, Id::unique("pulse-alert-close"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.alert = None;
        }
        ui.add_space(15.0);
    }

    // -- toasts -----------------------------------------------------------------

    fn toasts_layer(&mut self, ctx: &egui::Context) {
        if self.toasts.is_empty() {
            return;
        }
        let theme = self.theme.clone();
        let screen = ctx.content_rect();
        let width = 520.0_f32.min(screen.width() - 44.0);
        let size = theme.overall;
        let line_height = size * 1.45;
        let mut bottom = screen.bottom() - 20.0;
        egui::Area::new(Id::unique("pulse-toasts"))
            .order(Order::Tooltip)
            .fixed_pos(Pos2::ZERO)
            .interactable(false)
            .show(ctx, |ui| {
                let painter = ui.painter().clone();
                for toast in self.toasts.iter().rev() {
                    let text_width = width - 24.0 - 15.0;
                    let height = w::wrapped_height(&painter, &toast.message, font(size, 400), text_width, line_height) + 24.0;
                    let rect = Rect::from_min_size(Pos2::new(screen.right() - 22.0 - width, bottom - height), Vec2::new(width, height));
                    let age = toast.created.elapsed().as_secs_f32();
                    let t = (age / 0.2).min(1.0);
                    let rect = rect.translate(Vec2::new(0.0, 8.0 * (1.0 - t)));
                    let opacity = t;
                    w::shadow(&painter, rect, 9.0, 18.0, 50.0, alpha(theme.shadow, opacity * theme.shadow.a() as f32 / 255.0));
                    w::boxed(&painter, rect, 9.0, alpha(theme.surface2, opacity), alpha(theme.border_strong, opacity * theme.border_strong.a() as f32 / 255.0));
                    let dot_color = if toast.error { theme::DANGER } else { theme.accent };
                    painter.circle_filled(Pos2::new(rect.left() + 12.0 + 3.0, rect.top() + 12.0 + 5.0 + 3.0), 3.0, alpha(dot_color, opacity));
                    let mut job = egui::text::LayoutJob::single_section(
                        toast.message.clone(),
                        egui::TextFormat { font_id: font(size, 400), color: alpha(theme.text, opacity), line_height: Some(line_height), ..Default::default() },
                    );
                    job.wrap.max_width = text_width;
                    job.wrap.break_anywhere = false;
                    let galley = painter.layout_job(job);
                    painter.galley(Pos2::new(rect.left() + 12.0 + 6.0 + 9.0, rect.top() + 12.0), galley, theme.text);
                    if t < 1.0 {
                        ctx.request_repaint();
                    }
                    bottom = rect.top() - 8.0;
                }
            });
    }

    // -- frameless resize ---------------------------------------------------------

    fn resize_edges(&mut self, ctx: &egui::Context) {
        if self.maximized {
            return;
        }
        let screen = ctx.content_rect();
        let margin = 5.0;
        let Some(pointer) = ctx.input(|input| input.pointer.hover_pos()) else { return };
        let left = pointer.x <= screen.left() + margin;
        let right = pointer.x >= screen.right() - margin;
        let top = pointer.y <= screen.top() + margin;
        let bottom = pointer.y >= screen.bottom() - margin;
        let direction = match (left, right, top, bottom) {
            (true, _, true, _) => Some((ResizeDirection::NorthWest, CursorIcon::ResizeNorthWest)),
            (_, true, true, _) => Some((ResizeDirection::NorthEast, CursorIcon::ResizeNorthEast)),
            (true, _, _, true) => Some((ResizeDirection::SouthWest, CursorIcon::ResizeSouthWest)),
            (_, true, _, true) => Some((ResizeDirection::SouthEast, CursorIcon::ResizeSouthEast)),
            (true, _, _, _) => Some((ResizeDirection::West, CursorIcon::ResizeWest)),
            (_, true, _, _) => Some((ResizeDirection::East, CursorIcon::ResizeEast)),
            (_, _, true, _) => Some((ResizeDirection::North, CursorIcon::ResizeNorth)),
            (_, _, _, true) => Some((ResizeDirection::South, CursorIcon::ResizeSouth)),
            _ => None,
        };
        if let Some((direction, cursor)) = direction {
            ctx.set_cursor_icon(cursor);
            if ctx.input(|input| input.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
            }
        }
    }
}
