//! Network page: feature gate, summary, packet engine telemetry and the
//! per-application traffic cards with their endpoint tables.

use eframe::egui::{self, Align2, Color32, CursorIcon, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use crate::app::{NetworkGroup, PAGE_SIZE, PulseApp, UNLIMITED};
use crate::model::{format_bytes, format_rate, friendly_name, locale_number, network_endpoint, network_rate_value};
use crate::theme::{Theme, alpha, font};
use crate::ui_tables::{pagination, panel, title_row};
use crate::widgets::{self as w, FieldStyle, Kind};

/// Frame painted like `.panel` around content laid out top-to-bottom.
pub fn panel_frame(theme: &Theme) -> egui::Frame {
    egui::Frame::new()
        .fill(theme.surface)
        .stroke(Stroke::new(1.0, theme.border))
        .corner_radius(11)
        .shadow(egui::epaint::Shadow { offset: [0, 4], blur: 20, spread: 0, color: Color32::from_black_alpha(15) })
}

pub fn engine_stats(app: &PulseApp) -> Vec<(String, String)> {
    let engine = &app.network_driver;
    let lookups = engine.route_cache_hits + engine.route_cache_misses;
    let hit_rate = if lookups > 0.0 { (engine.route_cache_hits / lookups * 100.0).round() } else { 0.0 };
    let queue_mode = if engine.queue_mode.is_empty() { "FQ-CoDel".to_owned() } else { engine.queue_mode.clone() };
    let profile = if !engine.aqm_profile.is_empty() {
        engine.aqm_profile.clone()
    } else if !app.settings.network_aqm_profile.is_empty() {
        app.settings.network_aqm_profile.clone()
    } else {
        "balanced".into()
    };
    let n = locale_number;
    vec![
        ("Queue mode".into(), if engine.running { queue_mode } else { "Off".into() }),
        (
            "Capture scope".into(),
            match engine.capture_mode.as_str() {
                "policy-flows" => "Policy flows only".into(),
                "fallback-all" => "All traffic (fallback)".into(),
                _ => "Idle".into(),
            },
        ),
        ("Unmanaged apps".into(), if engine.unmanaged_bypass { "Kernel bypass".into() } else { "User-mode fallback".into() }),
        ("Managed ports".into(), n(engine.capture_ports)),
        ("Filter rebuilds failed".into(), n(engine.capture_rebuild_failures)),
        ("Active flows".into(), n(engine.active_flows)),
        ("Buffered".into(), format_bytes(engine.queued_bytes)),
        ("AQM drops".into(), n(engine.aqm_dropped_packets)),
        ("Overflow drops".into(), n((engine.dropped_packets - engine.aqm_dropped_packets).max(0.0))),
        ("Route cache".into(), if lookups > 0.0 { format!("{hit_rate}% hit") } else { "Waiting".into() }),
        ("Send failures".into(), n(engine.send_failures)),
        ("Observed flows".into(), n(engine.observed_flows)),
        ("Mapped packets".into(), n(engine.mapped_packets)),
        ("Policy packets".into(), n(engine.policy_matched_packets)),
        ("Fast-path packets".into(), n(engine.fast_path_packets)),
        ("Queued policy packets".into(), n(engine.queued_policy_packets)),
        ("Receive workers".into(), n(engine.receive_workers)),
        ("Shaper workers".into(), n(engine.scheduler_workers)),
        ("Average batch".into(), format!("{} packets", crate::model::locale_decimal(engine.average_batch_size))),
        ("Shaper batch".into(), format!("{} packets", crate::model::locale_decimal(engine.average_scheduler_batch_size))),
        ("CoDel target".into(), if engine.codel_target_ms != 0.0 { format!("{} ms", engine.codel_target_ms) } else { "—".into() }),
        ("Queue profile".into(), friendly_name(&profile)),
    ]
}

pub fn engine_summary(app: &PulseApp) -> String {
    let engine = &app.network_driver;
    if !engine.running {
        return "Packet interception is off; endpoint monitoring remains available".into();
    }
    if engine.capture_mode == "idle" {
        return "Ready · packet interception idle · unmanaged traffic stays in Windows".into();
    }
    format!(
        "{} active · {} queued flows · {} buffered",
        if engine.queue_mode.is_empty() { "FQ-CoDel" } else { &engine.queue_mode },
        engine.active_flows,
        format_bytes(engine.queued_bytes)
    )
}

fn policy_text(group: &NetworkGroup) -> String {
    let Some(policy) = group.policies.first() else { return String::new() };
    let parts: Vec<String> = [
        if group.policies.len() > 1 { format!("{} executables", group.policies.len()) } else { String::new() },
        if policy.block != "none" { format!("Block {}", policy.block.to_uppercase()) } else { String::new() },
        if policy.upload_bps != 0.0 { format!("↑ {}", network_rate_value(policy.upload_bps)) } else { String::new() },
        if policy.download_bps != 0.0 { format!("↓ {}", network_rate_value(policy.download_bps)) } else { String::new() },
        if policy.priority != "normal" { format!("{} priority", friendly_name(&policy.priority)) } else { String::new() },
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect();
    if parts.is_empty() { "Managed".into() } else { parts.join(" · ") }
}

/// `.network-chip`; returns its width.
fn chip(painter: &egui::Painter, theme: &Theme, right_center: Pos2, label: &str, policy: bool, max_width: f32) -> Rect {
    let chip_font = font(theme.overall, 600);
    let width = (w::text_width(painter, label, chip_font.clone()) + 14.0).min(max_width);
    let left = Pos2::new(right_center.x - width, right_center.y);
    let (fill, color) = if policy { (theme.accent_a(0.1), theme.accent) } else { (theme.surface3, theme.muted) };
    w::pill(painter, left, label, chip_font, fill, color, Vec2::new(7.0, 4.0), width)
}

impl PulseApp {
    pub fn network_page(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        if !self.settings.network_tools_enabled {
            self.feature_gate(ui, &theme);
            return;
        }
        ui.spacing_mut().item_spacing.y = 12.0;
        self.network_summary(ui, &theme);
        self.network_notice(ui, &theme);
        self.engine_telemetry(ui, &theme);
        self.traffic_panel(ui, &theme);
    }

    fn feature_gate(&mut self, ui: &mut Ui, theme: &Theme) {
        let width = ui.available_width();
        let body_width = (width - 100.0).min(660.0);
        let painter = ui.painter().clone();
        let body = "Enable it to inspect TCP and UDP endpoints by application and manage app-specific network policies. No connection scanning runs while this feature is off.";
        let body_height = w::wrapped_height(&painter, body, font(11.0, 400), body_width, 11.0 * 1.65);
        let content = 68.0 + 16.0 + 12.0 + 4.0 + 24.0 * 1.25 + 8.0 + body_height + 16.0 + w::button_height(theme.overall);
        let height = (content + 100.0).max(430.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        painter.rect_filled(rect, 14.0, theme.surface);
        let clip = painter.with_clip_rect(rect.shrink(1.0).intersect(painter.clip_rect()));
        w::diagonal_gradient(&clip, rect, theme.accent_a(0.07), Color32::TRANSPARENT);
        painter.rect_stroke(rect, 14.0, Stroke::new(1.0, theme.border), StrokeKind::Inside);
        let mut y = rect.center().y - content / 2.0;
        let icon = Rect::from_center_size(Pos2::new(rect.center().x, y + 34.0), Vec2::splat(68.0));
        painter.rect(icon, 18.0, theme.accent_a(0.12), Stroke::new(1.0, theme.accent_a(0.22)), StrokeKind::Inside);
        w::text(&painter, icon.center(), Align2::CENTER_CENTER, "⇄", font(31.0, 400), theme.accent, 68.0);
        y += 68.0 + 16.0;
        w::spaced(&painter, Pos2::new(rect.center().x, y), Align2::CENTER_TOP, "OPTIONAL NETWORK CONTROL", font(9.0, 700), theme.accent, 1.8, width);
        y += 12.0 + 4.0;
        w::text(&painter, Pos2::new(rect.center().x, y), Align2::CENTER_TOP, "Network Control is turned off", font(24.0, 700), theme.text, width);
        y += 24.0 * 1.25 + 8.0;
        let galley = {
            let mut job = egui::text::LayoutJob::simple(body.to_owned(), font(11.0, 400), theme.muted, body_width);
            job.halign = egui::Align::Center;
            job.sections.iter_mut().for_each(|section| section.format.line_height = Some(11.0 * 1.65));
            painter.layout_job(job)
        };
        painter.galley(Pos2::new(rect.center().x, y), galley, theme.muted);
        y += body_height + 16.0;
        let label = "Enable Network Control";
        let button_width = w::button_width(&painter, label, theme.overall);
        let button = Rect::from_min_size(Pos2::new(rect.center().x - button_width / 2.0, y), Vec2::new(button_width, w::button_height(theme.overall)));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(button));
        if w::button(&mut child, theme, label, Kind::Primary, true).clicked() {
            self.open_driver_prompt();
        }
    }

    fn network_summary(&mut self, ui: &mut Ui, theme: &Theme) {
        let width = ui.available_width();
        let label_size = 10.0;
        let height = 14.0 + label_size * 1.25 + 5.0 + 23.0 * 1.25 + 14.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let painter = ui.painter().clone();
        let tcp = self.network_connections.iter().filter(|c| c.protocol == "TCP").count();
        let udp = self.network_connections.iter().filter(|c| c.protocol == "UDP").count();
        let items = [
            ("CONNECTIONS", locale_number(self.network_connections.len() as f64)),
            ("TCP", locale_number(tcp as f64)),
            ("UDP", locale_number(udp as f64)),
            ("MANAGED APPS", locale_number(self.network_policies.len() as f64)),
            ("PACKET ENGINE", if self.network_driver.running { "Active".into() } else { "Off".into() }),
        ];
        let card_width = (width - 40.0) / 5.0;
        for (index, (label, value)) in items.iter().enumerate() {
            let card = Rect::from_min_size(Pos2::new(rect.left() + index as f32 * (card_width + 10.0), rect.top()), Vec2::new(card_width, height));
            w::boxed(&painter, card, 10.0, theme.surface, theme.border);
            w::spaced(&painter, Pos2::new(card.left() + 16.0, card.top() + 14.0), Align2::LEFT_TOP, label, font(label_size, 650), theme.text_a(0.72), 0.7, card_width - 32.0);
            w::text(&painter, Pos2::new(card.left() + 16.0, card.top() + 14.0 + label_size * 1.25 + 5.0), Align2::LEFT_TOP, value, font(23.0, 700), theme.text, card_width - 32.0);
        }
    }

    fn network_notice(&mut self, ui: &mut Ui, theme: &Theme) {
        let width = ui.available_width();
        let painter = ui.painter().clone();
        let text = if self.network_driver.running {
            "WinDivert is active. Per-app upload/download caps, priorities, blocking, and connection control are available."
        } else {
            "Monitoring, IPv4 TCP termination, firewall rules, and QoS priority work without interception. Per-app bandwidth caps start the signed WinDivert packet engine."
        };
        let show_button = !self.narrow();
        let label = "Packet engine";
        let button_width = if show_button { w::button_width(&painter, label, theme.overall) + 11.0 } else { 0.0 };
        let text_width = width - 24.0 - 22.0 - 11.0 - button_width;
        let size = theme.overall;
        let text_height = w::wrapped_height(&painter, text, font(size, 400), text_width, size * 1.55);
        let height = (text_height + 16.0).max(52.0).max(w::button_height(size) + 16.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        painter.rect(rect, 10.0, theme.accent_a(0.055), Stroke::new(1.0, theme.accent_a(0.2)), StrokeKind::Inside);
        let circle = Pos2::new(rect.left() + 12.0 + 11.0, rect.center().y);
        painter.circle_filled(circle, 11.0, theme.accent_a(0.16));
        w::text(&painter, circle, Align2::CENTER_CENTER, "i", font(11.0, 700), theme.accent, 22.0);
        let text_rect = Rect::from_min_size(Pos2::new(rect.left() + 12.0 + 22.0 + 11.0, rect.center().y - text_height / 2.0), Vec2::new(text_width, text_height));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(text_rect));
        w::paragraph(&mut child, text, font(size, 400), theme.text_a(0.78), text_width, size * 1.55);
        if show_button {
            let button = Rect::from_min_size(Pos2::new(rect.right() - 12.0 - (button_width - 11.0), rect.center().y - w::button_height(size) / 2.0), Vec2::new(button_width - 11.0, w::button_height(size)));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(button));
            if w::button(&mut child, theme, label, Kind::Secondary, true).clicked() {
                self.open_driver_prompt();
            }
        }
    }

    fn engine_telemetry(&mut self, ui: &mut Ui, theme: &Theme) {
        let width = ui.available_width();
        let stats = engine_stats(self);
        let columns = 5;
        let stat_height = 9.0 + 7.0 * 1.25 + 3.0 + 12.0 * 1.25 + 9.0;
        let rows = stats.len().div_ceil(columns);
        let body_height = if self.network_engine_open { 1.0 + 11.0 * 2.0 + rows as f32 * stat_height + (rows as f32 - 1.0) * 8.0 } else { 0.0 };
        let summary_height = 12.0 + 13.0 * 1.25 + 3.0 + 9.0 * 1.25 + 12.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, summary_height + body_height), Sense::hover());
        let painter = ui.painter().clone();
        panel(&painter, theme, rect);
        let summary = Rect::from_min_size(rect.min, Vec2::new(width, summary_height));
        let response = ui.interact(summary, Id::unique("pulse-engine-telemetry"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if response.clicked() {
            self.network_engine_open = !self.network_engine_open;
        }
        w::text(&painter, Pos2::new(rect.left() + 15.0, rect.top() + 12.0), Align2::LEFT_TOP, "Packet engine & FQ-CoDel", font(13.0, 700), theme.text, width - 60.0);
        w::text(&painter, Pos2::new(rect.left() + 15.0, rect.top() + 12.0 + 13.0 * 1.25 + 3.0), Align2::LEFT_TOP, &engine_summary(self), font(9.0, 400), theme.muted, width - 60.0);
        let chevron_center = Pos2::new(rect.right() - 15.0 - 6.0, summary.center().y);
        let open = self.network_engine_open;
        w::chevron(&painter, chevron_center, 10.0, if open { -std::f32::consts::FRAC_PI_2 } else { std::f32::consts::FRAC_PI_2 }, if open { theme.accent } else { theme.muted });
        if !open {
            return;
        }
        w::hline(&painter, rect.left(), rect.right(), summary.bottom(), theme.border);
        let grid_left = rect.left() + 15.0;
        let grid_width = width - 30.0;
        let card_width = (grid_width - 8.0 * (columns as f32 - 1.0)) / columns as f32;
        for (index, (label, value)) in stats.iter().enumerate() {
            let column = index % columns;
            let row = index / columns;
            let card = Rect::from_min_size(
                Pos2::new(grid_left + column as f32 * (card_width + 8.0), summary.bottom() + 1.0 + 11.0 + row as f32 * (stat_height + 8.0)),
                Vec2::new(card_width, stat_height),
            );
            w::boxed(&painter, card, 8.0, theme.surface2, theme.border);
            w::spaced(&painter, Pos2::new(card.left() + 10.0, card.top() + 9.0), Align2::LEFT_TOP, &label.to_uppercase(), font(7.0, 400), theme.muted, 0.55, card_width - 20.0);
            w::text(&painter, Pos2::new(card.left() + 10.0, card.top() + 9.0 + 7.0 * 1.25 + 3.0), Align2::LEFT_TOP, value, font(12.0, 700), theme.text, card_width - 20.0);
        }
    }

    fn traffic_panel(&mut self, ui: &mut Ui, theme: &Theme) {
        let (ordered, app_count, background_count) = self.network_groups();
        let visible: Vec<NetworkGroup> = ordered.iter().take(self.network_limit).cloned().collect();
        self.network_rendered = visible.clone();
        let width = ui.available_width();
        let groups_max = (self.viewport_height(ui) - 470.0).max(150.0);
        let frame = panel_frame(theme);
        frame.show(ui, |ui| {
            ui.set_width(width - 2.0);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            // Title row with actions.
            let (row, _) = ui.allocate_exact_size(Vec2::new(width - 2.0, 71.0), Sense::hover());
            let painter = ui.painter().clone();
            let tools = title_row(&painter, theme, row, "Application traffic", "Current endpoints and packet traffic grouped into apps and background processes");
            let mut right = tools.right();
            if !self.narrow() {
                let label = "Refresh";
                let bw = w::button_width(&painter, label, theme.overall);
                let button = Rect::from_min_size(Pos2::new(right - bw, tools.center().y - w::button_height(theme.overall) / 2.0), Vec2::new(bw, w::button_height(theme.overall)));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(button));
                if w::button(&mut child, theme, label, Kind::Secondary, true).clicked() {
                    self.load_network(true);
                }
                right = button.left() - 10.0;
            }
            let updated = self.network_last_refresh.as_ref().map(|(_, label)| format!("Updated {label}")).unwrap_or_else(|| "Waiting for data".into());
            let updated_rect = w::text(&painter, Pos2::new(right, tools.center().y), Align2::RIGHT_CENTER, &updated, font(theme.overall, 400), theme.muted, 200.0);
            right = updated_rect.left() - 10.0;
            let options = [("network", "Current usage"), ("endpoints", "Endpoints"), ("name", "Name")];
            let select_width = options.iter().map(|(_, l)| w::text_width(&painter, l, font(theme.overall, 400))).fold(0.0, f32::max) + 32.0;
            let select_rect = Rect::from_min_size(Pos2::new(right - select_width, tools.center().y - 15.0), Vec2::new(select_width, 30.0));
            let style = FieldStyle { fill: theme.surface2, border: theme.border, radius: 7.0, padding: 8.0, font_size: theme.overall };
            if let Some(value) = w::select(ui, theme, "network-sort", select_rect, style, &options, &self.network_sort.clone(), true) {
                self.network_sort = value;
                self.network_limit = PAGE_SIZE;
                self.save_settings();
            }
            w::text(&painter, Pos2::new(select_rect.left() - 7.0, tools.center().y), Align2::RIGHT_CENTER, "Sort", font(9.0, 400), theme.muted, 60.0);

            // Groups.
            egui::Frame::new().inner_margin(10).show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("pulse-network-groups").max_height(groups_max - 20.0).auto_shrink([false, true]).show(ui, |ui| {
                    ui.set_width(width - 22.0);
                    ui.spacing_mut().item_spacing.y = 8.0;
                    if visible.is_empty() {
                        let (empty, _) = ui.allocate_exact_size(Vec2::new(width - 22.0, 150.0), Sense::hover());
                        let painter = ui.painter();
                        if self.network_connections.is_empty() && self.network_loading {
                            let label = "Reading Windows network endpoints…";
                            let label_width = w::text_width(painter, label, font(11.0, 400));
                            let start = empty.center().x - (label_width + 25.0) / 2.0;
                            w::spinner(ui, painter, Pos2::new(start + 7.5, empty.center().y), theme);
                            w::text(painter, Pos2::new(start + 25.0, empty.center().y), Align2::LEFT_CENTER, label, font(11.0, 400), theme.muted, f32::INFINITY);
                        } else if self.network_last_refresh.is_none() {
                            w::text(painter, empty.center(), Align2::CENTER_CENTER, "Enable Network Control to load connections", font(11.0, 400), theme.muted, empty.width());
                        } else {
                            w::text(painter, empty.center(), Align2::CENTER_CENTER, "No matching TCP or UDP endpoints were found.", font(11.0, 400), theme.muted, empty.width());
                        }
                        return;
                    }
                    let visible_apps: Vec<(usize, &NetworkGroup)> = visible.iter().enumerate().filter(|(_, g)| g.is_app).collect();
                    let visible_background: Vec<(usize, &NetworkGroup)> = visible.iter().enumerate().filter(|(_, g)| !g.is_app).collect();
                    for (label, count, groups) in [("Apps", app_count, visible_apps), ("Background processes", background_count, visible_background)] {
                        if groups.is_empty() {
                            continue;
                        }
                        let (heading, _) = ui.allocate_exact_size(Vec2::new(width - 22.0, 8.0 + 10.0 * 1.25 + 2.0), Sense::hover());
                        let painter = ui.painter();
                        let title = w::text(painter, Pos2::new(heading.left() + 4.0, heading.top() + 8.0), Align2::LEFT_TOP, label, font(10.0, 750), theme.text, 300.0);
                        w::text(painter, Pos2::new(title.right() + 8.0, title.center().y), Align2::LEFT_CENTER, &count.to_string(), font(8.0, 600), theme.muted, 80.0);
                        for (index, group) in groups {
                            self.network_card(ui, theme, index, group, width - 22.0);
                        }
                    }
                });
            });

            // Pagination.
            let has_more = visible.len() < ordered.len();
            let label = format!("Showing {} of {} applications", locale_number(visible.len() as f64), locale_number(ordered.len() as f64));
            match pagination(ui, theme, width - 2.0, &label, &[("Show 20 more", has_more), ("Show all", has_more && self.network_limit != UNLIMITED)]) {
                Some(0) => self.network_limit = self.network_limit.saturating_add(PAGE_SIZE),
                Some(1) => self.network_limit = UNLIMITED,
                _ => {}
            }
        });
    }

    fn network_card(&mut self, ui: &mut Ui, theme: &Theme, index: usize, group: &NetworkGroup, width: f32) {
        let open = self.network_expanded.as_deref() == Some(group.key.as_str());
        let size = theme.overall;
        let summary_height = (9.0 * 2.0 + 32.0_f32.max(size * 1.25 * 2.0 + 2.0 + if group.pids.len() > 1 { 8.0 * 1.25 + 2.0 } else { 0.0 })).max(62.0);
        let table_size = theme.table;
        let header_height = 29.0_f32.max(table_size * 1.25 + 10.0);
        let row_height = 34.0_f32.max(table_size * 1.25 + 12.0);
        let table_max = 360.0_f32.min(self.viewport_height(ui) * 0.45);
        let table_height = if open { (header_height + group.connections.len() as f32 * row_height).min(table_max) + 1.0 } else { 0.0 };
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, summary_height + table_height), Sense::hover());
        let painter = ui.painter().clone();
        painter.rect(rect, 10.0, theme.surface2, Stroke::new(1.0, if open { theme.border_strong } else { theme.border }), StrokeKind::Inside);
        let summary = Rect::from_min_size(rect.min, Vec2::new(width, summary_height));
        let id = Id::unique(("pulse-network-card", group.key.as_str()));
        let response = ui.interact(summary, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        // Disclosure marker.
        let marker = Pos2::new(summary.left() + 12.0 + 7.0, summary.center().y);
        w::chevron(&painter, marker, 10.0, if open { std::f32::consts::FRAC_PI_2 } else { 0.0 }, if open { theme.accent } else { theme.muted });
        // Manage button.
        let narrow = self.narrow();
        let mut right = summary.right() - 12.0;
        let mut manage_clicked = false;
        if !narrow {
            let label = "Manage";
            let bw = w::button_width(&painter, label, size);
            let bh = 29.0_f32.max(w::button_height(size) - 5.0);
            let button = Rect::from_min_size(Pos2::new(right - bw, summary.center().y - bh / 2.0), Vec2::new(bw, bh));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(button));
            let enabled = !group.paths.is_empty();
            if w::button_sized(&mut child, theme, label, Kind::Secondary, enabled, size, Some(bw)).clicked() {
                manage_clicked = true;
            }
            right = button.left() - 12.0;
        }
        // Chips.
        let traffic = if self.network_driver.running || !self.network_traffic.is_empty() {
            format!("↓ {} · ↑ {}", format_rate(group.download), format_rate(group.upload))
        } else {
            "Packet engine off".into()
        };
        let endpoints = format!("{} endpoint{}", group.connections.len(), if group.connections.len() == 1 { "" } else { "s" });
        let identity_left = summary.left() + 12.0 + 14.0 + 12.0;
        let available = right - identity_left - 120.0;
        let mut chips_left = right;
        let mut chip_right = right;
        let policy = policy_text(group);
        let chips: Vec<(&str, bool)> = {
            let mut list = vec![(endpoints.as_str(), false), (traffic.as_str(), false)];
            if !group.policies.is_empty() {
                list.push((policy.as_str(), true));
            }
            list
        };
        for (label, is_policy) in chips.iter().rev() {
            let chip_rect = chip(&painter, theme, Pos2::new(chip_right, summary.center().y), label, *is_policy, available.max(60.0));
            chip_right = chip_rect.left() - 6.0;
            chips_left = chip_rect.left();
        }
        if !group.policies.is_empty() {
            // Tooltip with the full policy text.
            let policy_rect = Rect::from_min_max(Pos2::new(chips_left, summary.top()), Pos2::new(chips_left + 1.0, summary.bottom()));
            let _ = policy_rect;
        }
        // Identity.
        let icon = Rect::from_min_size(Pos2::new(identity_left, summary.center().y - 16.0), Vec2::splat(32.0));
        self.paint_process_icon(&painter, icon, &group.name, self.process_icons.get(&group.pid), 1.0);
        let text_left = icon.right() + 11.0;
        let text_width = (chips_left - 12.0 - text_left).max(20.0);
        let child_line = group.pids.len() > 1;
        let block = size * 1.25 * 2.0 + 2.0 + if child_line { 8.0 * 1.25 + 2.0 } else { 0.0 };
        let mut y = summary.center().y - block / 2.0;
        w::text(&painter, Pos2::new(text_left, y), Align2::LEFT_TOP, &friendly_name(&group.name), font(size, 700), theme.text, text_width);
        y += size * 1.25 + 2.0;
        let path = if group.path.is_empty() { format!("PID {} · protected path", group.pid) } else { group.path.clone() };
        let path_rect = w::text(&painter, Pos2::new(text_left, y), Align2::LEFT_TOP, &path, font(size, 400), theme.text_a(0.67), text_width);
        y += size * 1.25 + 2.0;
        if child_line {
            w::text(&painter, Pos2::new(text_left, y), Align2::LEFT_TOP, &format!("{} processes", group.pids.len()), font(8.0, 400), theme.muted, text_width);
        }
        let hover_path = if group.path.is_empty() { format!("PID {}", group.pid) } else { group.path.clone() };
        ui.interact(path_rect, id.with("path"), Sense::hover()).on_hover_text(hover_path);
        if manage_clicked {
            self.open_policy(&self.network_rendered[index].clone());
        } else if response.clicked() {
            self.network_expanded = if open { None } else { Some(group.key.clone()) };
        }
        if !open {
            return;
        }
        // Endpoint table.
        let table = Rect::from_min_max(Pos2::new(rect.left() + 1.0, summary.bottom()), Pos2::new(rect.right() - 1.0, rect.bottom() - 1.0));
        w::hline(&painter, table.left(), table.right(), table.top(), theme.border);
        let fractions = [0.08, 0.27, 0.27, 0.13, 0.13, 0.12];
        let headers = ["PROTOCOL", "LOCAL ENDPOINT", "REMOTE ENDPOINT", "STATE", "PID", "ACTION"];
        let table_width = table.width();
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(Pos2::new(table.left(), table.top() + 1.0), table.max)));
        egui::ScrollArea::vertical().id_salt(("pulse-network-table", group.key.as_str())).max_height(table.height() - 1.0).auto_shrink([false, true]).show(&mut child, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let (header, _) = ui.allocate_exact_size(Vec2::new(table_width, header_height), Sense::hover());
            let painter = ui.painter().clone();
            painter.rect_filled(header, 0.0, theme.surface);
            let mut x = header.left();
            for (column, label) in headers.iter().enumerate() {
                let cell_width = table_width * fractions[column];
                w::spaced(&painter, Pos2::new(x + 10.0, header.center().y), Align2::LEFT_CENTER, label, font(table_size, 750), theme.text_a(0.72), 0.55, cell_width - 20.0);
                x += cell_width;
            }
            for (connection_index, connection) in &group.connections {
                let (row, _) = ui.allocate_exact_size(Vec2::new(table_width, row_height), Sense::hover());
                if !ui.is_rect_visible(row) {
                    continue;
                }
                w::hline(&painter, row.left(), row.right(), row.top(), theme.border);
                let closable = connection.protocol == "TCP"
                    && connection.remote_port > 0
                    && !connection.local_address.contains(':')
                    && !connection.remote_address.contains(':');
                let local = network_endpoint(&connection.local_address, connection.local_port);
                let remote_address = if connection.remote_address.is_empty() { "—" } else { connection.remote_address.as_str() };
                let remote = network_endpoint(remote_address, connection.remote_port);
                let values = [
                    String::new(),
                    local,
                    remote,
                    if connection.state.is_empty() { "—".into() } else { connection.state.clone() },
                    connection.pid.to_string(),
                ];
                let mut x = row.left();
                let cell_font = font(table_size, 400);
                for (column, value) in values.iter().enumerate() {
                    let cell_width = table_width * fractions[column];
                    let cell = Rect::from_min_size(Pos2::new(x, row.top()), Vec2::new(cell_width, row_height));
                    if column == 0 {
                        w::pill(&painter, Pos2::new(cell.left() + 10.0, cell.center().y), &connection.protocol, font(theme.overall, 600), theme.surface3, theme.muted, Vec2::new(7.0, 4.0), cell_width - 20.0);
                    } else {
                        let painted = w::text(&painter, Pos2::new(cell.left() + 10.0, cell.center().y), Align2::LEFT_CENTER, value, cell_font.clone(), theme.text, cell_width - 20.0);
                        if column <= 2 {
                            ui.interact(painted, Id::unique(("pulse-endpoint", *connection_index, column)), Sense::hover()).on_hover_text(value);
                        }
                    }
                    x += cell_width;
                }
                // Action button.
                let action_width = table_width * fractions[5];
                let label = if closable { "Close" } else { "—" };
                let button_font = font(theme.overall, 400);
                let bw = w::text_width(&painter, label, button_font.clone()) + 16.0;
                let button = Rect::from_min_size(Pos2::new(x + 10.0, row.center().y - 12.0), Vec2::new(bw.min(action_width - 20.0), 24.0));
                let enabled = closable && self.closing_connection != Some(*connection_index);
                let response = ui.interact(button, Id::unique(("pulse-close-connection", *connection_index)), if enabled { Sense::click() } else { Sense::hover() });
                let hovered = enabled && response.hovered();
                let opacity = if closable && enabled { 1.0 } else { 0.35 };
                let (border, color) = if hovered { (alpha(crate::theme::DANGER, 0.35), crate::theme::DANGER) } else { (theme.border, theme.muted) };
                painter.rect(button, 6.0, Color32::TRANSPARENT, Stroke::new(1.0, alpha(border, opacity * border.a() as f32 / 255.0)), StrokeKind::Inside);
                w::text(&painter, button.center(), Align2::CENTER_CENTER, label, button_font, alpha(color, opacity), button.width());
                if enabled && response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.close_connection(*connection_index);
                }
            }
        });
    }
}
