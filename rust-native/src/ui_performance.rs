//! Performance page: resource list, big chart, per-core / GPU engine / network
//! charts and the stat grid.

use eframe::egui::{self, Align2, Color32, CursorIcon, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use crate::app::PulseApp;
use crate::model::{format_bytes, format_duration, format_link_speed, format_rate, locale_number, to_fixed};
use crate::theme::{self, Theme, alpha, font};
use crate::widgets::{self as w, FieldStyle};

struct ResourceEntry {
    key: String,
    title: String,
    subtitle: String,
    value: String,
    swatch: Color32,
}

/// `<pattern id="grid">` scaled like an SVG with `preserveAspectRatio="none"`.
fn scaled_grid(painter: &egui::Painter, rect: Rect, columns: f32, rows: f32, color: Color32) {
    let step_x = rect.width() / columns;
    let step_y = rect.height() / rows;
    let mut x = rect.left();
    while x <= rect.right() + 0.5 {
        painter.vline(x, rect.y_range(), Stroke::new(1.0, color));
        x += step_x.max(1.0);
    }
    let mut y = rect.top();
    while y <= rect.bottom() + 0.5 {
        painter.hline(rect.x_range(), y, Stroke::new(1.0, color));
        y += step_y.max(1.0);
    }
}

/// Vertical gradient area (`perfGradient`) under the big chart line.
fn gradient_chart(painter: &egui::Painter, rect: Rect, values: &[f64], max: f64, color: Color32) {
    if values.is_empty() {
        return;
    }
    let max = if max > 0.0 { max } else { 1.0 };
    let points: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let x = if values.len() == 1 { rect.right() } else { rect.left() + index as f32 * rect.width() / (values.len() - 1) as f32 };
            Pos2::new(x, rect.bottom() - (value.clamp(0.0, max) / max) as f32 * rect.height())
        })
        .collect();
    let top_color = alpha(color, 0.26);
    let bottom_color = alpha(color, 0.02);
    let mut mesh = egui::Mesh::default();
    let mut previous = Pos2::new(rect.left(), rect.bottom());
    let shade = |y: f32| {
        let t = ((y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        w::lerp_color(top_color, bottom_color, t)
    };
    let mut column = |from: Pos2, to: Pos2, mesh: &mut egui::Mesh| {
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(from, shade(from.y));
        mesh.colored_vertex(to, shade(to.y));
        mesh.colored_vertex(Pos2::new(to.x, rect.bottom()), bottom_color);
        mesh.colored_vertex(Pos2::new(from.x, rect.bottom()), bottom_color);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    };
    for point in &points {
        column(previous, *point, &mut mesh);
        previous = *point;
    }
    column(previous, Pos2::new(rect.right(), rect.bottom()), &mut mesh);
    painter.add(egui::Shape::mesh(mesh));
    w::chart(painter, rect, values, max, color, Color32::TRANSPARENT, 2.0);
}

impl PulseApp {
    pub fn performance_page(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let width = ui.available_width();
        let height = (self.viewport_height(ui) - 172.0).max(500.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let list_rect = Rect::from_min_size(rect.min, Vec2::new(235.0, height));
        let main = Rect::from_min_max(Pos2::new(rect.left() + 235.0 + 22.0, rect.top()), rect.max);
        self.resource_list(ui, &theme, list_rect);
        if self.snapshot.is_none() {
            return;
        }
        self.performance_main(ui, &theme, main);
    }

    fn resource_entries(&self) -> Vec<ResourceEntry> {
        let snapshot = self.snapshot.as_ref();
        let info = &self.static_info;
        let mut entries = vec![ResourceEntry {
            key: "cpu".into(),
            title: "CPU".into(),
            subtitle: if info.cpu.is_empty() { "Processor".into() } else { info.cpu.clone() },
            value: snapshot.map(|s| format!("{}%", to_fixed(s.cpu, 0))).unwrap_or_else(|| "—".into()),
            swatch: self.theme.accent,
        }];
        entries.push(ResourceEntry {
            key: "memory".into(),
            title: "Memory".into(),
            subtitle: snapshot
                .map(|s| format!("{} / {}", format_bytes(s.memory.used), format_bytes(s.memory.total)))
                .unwrap_or_else(|| "Physical memory".into()),
            value: snapshot
                .map(|s| format!("{}%", to_fixed(if s.memory.total > 0.0 { s.memory.used / s.memory.total * 100.0 } else { 0.0 }, 0)))
                .unwrap_or_else(|| "—".into()),
            swatch: theme::PURPLE,
        });
        for (index, disk) in info.disks.iter().enumerate() {
            let activity = snapshot.and_then(|s| s.disks.iter().find(|item| item.name == disk.name)).map(|item| item.activity).unwrap_or(0.0);
            entries.push(ResourceEntry {
                key: format!("disk-{index}"),
                title: format!("Disk {}", disk.name),
                subtitle: [&disk.model, &disk.label, &disk.filesystem].iter().find(|value| !value.is_empty()).map(|value| (*value).clone()).unwrap_or_else(|| "Local disk".into()),
                value: format!("{}%", to_fixed(activity, 0)),
                swatch: theme::ORANGE,
            });
        }
        for (index, gpu) in info.gpu.iter().enumerate() {
            entries.push(ResourceEntry {
                key: format!("gpu-{index}"),
                title: format!("GPU {index}"),
                subtitle: if gpu.name.is_empty() { "Graphics adapter".into() } else { gpu.name.clone() },
                value: "Ready".into(),
                swatch: theme::BLUE,
            });
        }
        entries.push(ResourceEntry {
            key: "network".into(),
            title: "Ethernet".into(),
            subtitle: info.adapters.first().map(|adapter| adapter.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| "Network".into()),
            value: snapshot.map(|s| format_rate(s.network.received + s.network.sent)).unwrap_or_else(|| "—".into()),
            swatch: theme::BLUE,
        });
        entries
    }

    fn resource_list(&mut self, ui: &mut Ui, theme: &Theme, rect: Rect) {
        let entries = self.resource_entries();
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let mut clicked = None;
        egui::ScrollArea::vertical().id_salt("pulse-resource-list").auto_shrink([false, true]).max_height(rect.height()).show(&mut child, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = rect.width() - 6.0;
            let title_size = theme.overall;
            let sub_size = theme.secondary;
            let height = (title_size * 1.25 + 2.0 + sub_size * 1.25 + 16.0).max(58.0);
            for entry in &entries {
                let (item, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
                let painter = ui.painter();
                let active = self.performance_resource == entry.key;
                if active {
                    w::shadow(painter, item, 8.0, 7.0, 22.0, Color32::from_black_alpha(23));
                    let clip = painter.with_clip_rect(item.intersect(painter.clip_rect()));
                    painter.rect_filled(item, 8.0, theme.surface);
                    w::horizontal_gradient(&clip, item.shrink(0.5), w::lerp_color(theme.surface, theme.accent, 0.12), theme.surface);
                    painter.rect_filled(Rect::from_min_size(item.min, Vec2::new(3.0, item.height())), egui::CornerRadius { nw: 8, sw: 8, ne: 0, se: 0 }, theme.accent);
                } else if response.hovered() {
                    painter.rect_filled(item, 0.0, theme.surface);
                }
                w::hline(painter, item.left(), item.right(), item.bottom() - 0.5, theme.border);
                let swatch = Rect::from_min_size(Pos2::new(item.left() + 10.0, item.center().y - 13.5), Vec2::new(3.0, 27.0));
                painter.rect_filled(swatch, 3.0, entry.swatch);
                let value_rect = w::text(painter, Pos2::new(item.right() - 10.0, item.center().y), Align2::RIGHT_CENTER, &entry.value, font(12.0, 700), theme.text, 90.0);
                let text_left = swatch.right() + 11.0;
                let text_width = value_rect.left() - 11.0 - text_left;
                let block = title_size * 1.25 + 2.0 + sub_size * 1.25;
                let top = item.center().y - block / 2.0;
                w::text(painter, Pos2::new(text_left, top), Align2::LEFT_TOP, &entry.title, font(title_size, 700), theme.text, text_width);
                w::text(painter, Pos2::new(text_left, top + title_size * 1.25 + 2.0), Align2::LEFT_TOP, &entry.subtitle, font(sub_size, 400), theme.text_a(0.68), text_width);
                if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    clicked = Some(entry.key.clone());
                }
            }
        });
        if let Some(key) = clicked {
            self.performance_resource = key;
            self.save_settings();
            if self.performance_resource.starts_with("gpu-") {
                self.refresh_gpu_metrics();
            }
        }
    }

    fn performance_main(&mut self, ui: &mut Ui, theme: &Theme, rect: Rect) {
        let Some(snapshot) = self.snapshot.clone() else { return };
        let info = self.static_info.clone();
        let resource = self.performance_resource.clone();
        let memory = &snapshot.memory;
        let memory_percent = if memory.total > 0.0 { memory.used / memory.total * 100.0 } else { 0.0 };
        let mut values = self.series.cpu.clone();
        let mut max = 100.0;
        let mut title = "CPU".to_owned();
        let mut subtitle = if info.cpu.is_empty() { "Overall processor utilization".to_owned() } else { info.cpu.clone() };
        let mut value = format!("{}%", to_fixed(snapshot.cpu, 0));
        let mut unit = "utilization".to_owned();
        let mut gpu_selected = None;
        let logical = if info.logical > 0.0 { info.logical.to_string() } else { crate::platform::logical_processors().to_string() };
        let cores = if info.cores > 0.0 { info.cores.to_string() } else { crate::platform::logical_processors().to_string() };
        let mut stats: Vec<(String, String)> = vec![
            ("Processes".into(), snapshot.processes.len().to_string()),
            ("Threads".into(), locale_number(snapshot.processes.iter().map(|p| p.threads).sum())),
            ("Handles".into(), locale_number(snapshot.processes.iter().map(|p| p.handles).sum())),
            ("Up time".into(), format_duration(snapshot.uptime)),
            ("Current speed".into(), if snapshot.cpu_clock > 0.0 { format!("{} GHz", to_fixed(snapshot.cpu_clock / 1000.0, 2)) } else { "—".into() }),
            ("Base speed".into(), format!("{} MHz", if info.max_clock > 0.0 { info.max_clock.to_string() } else { "—".into() })),
            ("Cores".into(), cores),
            ("Logical processors".into(), logical),
        ];
        if resource == "memory" {
            values = self.series.memory.clone();
            title = "Memory".into();
            subtitle = "Physical memory in use".into();
            value = format_bytes(memory.used);
            unit = format!("{}% used", to_fixed(memory_percent, 0));
            stats = vec![
                ("In use".into(), format_bytes(memory.used)),
                ("Available".into(), format_bytes(memory.free)),
                ("Committed".into(), format!("{} / {}", format_bytes(memory.committed), format_bytes(memory.commit_limit))),
                ("Total".into(), format_bytes(memory.total)),
                ("Cached".into(), format_bytes(memory.cached)),
                ("Paged pool".into(), format_bytes(memory.paged_pool)),
                ("Non-paged pool".into(), format_bytes(memory.non_paged_pool)),
                ("Speed".into(), if info.memory_speed > 0.0 { format!("{} MT/s", info.memory_speed) } else { "—".into() }),
            ];
        } else if resource == "network" {
            let adapter = info.adapters.first();
            values = self.series.network_down.clone();
            max = values.iter().copied().fold(1024.0, f64::max);
            title = if adapter.is_some_and(|a| a.kind == "Wireless80211") { "Wi-Fi".into() } else { "Ethernet".into() };
            subtitle = adapter.map(|a| a.description.clone()).filter(|d| !d.is_empty()).unwrap_or_else(|| "Active network adapters".into());
            value = format_rate(snapshot.network.received);
            unit = format!("download · upload {}", format_rate(snapshot.network.sent));
            let mac = adapter
                .map(|a| a.mac.clone())
                .filter(|mac| !mac.is_empty())
                .map(|mac| mac.chars().collect::<Vec<_>>().chunks(2).map(|pair| pair.iter().collect::<String>()).collect::<Vec<_>>().join("-"))
                .unwrap_or_else(|| "—".into());
            stats = vec![
                ("Download".into(), format_rate(snapshot.network.received)),
                ("Upload".into(), format_rate(snapshot.network.sent)),
                (
                    "LAN address".into(),
                    info.lan_ip.clone().or_else(|| adapter.map(|a| a.ipv4.clone()).filter(|ip| !ip.is_empty())).unwrap_or_else(|| "Unavailable".into()),
                ),
                ("WAN address".into(), info.wan_ip.clone().unwrap_or_else(|| "Unavailable".into())),
                ("Adapter".into(), adapter.map(|a| a.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "—".into())),
                ("Link speed".into(), format_link_speed(adapter.map(|a| a.speed).unwrap_or(0.0))),
                ("Gateway".into(), adapter.map(|a| a.gateway.clone()).filter(|g| !g.is_empty()).unwrap_or_else(|| "—".into())),
                ("Physical address".into(), mac),
            ];
        } else if let Some(index) = resource.strip_prefix("disk-").and_then(|i| i.parse::<usize>().ok()) {
            if let Some(disk) = info.disks.get(index) {
                let activity = snapshot.disks.iter().find(|item| item.name == disk.name).cloned().unwrap_or_default();
                let active = activity.activity.min(100.0);
                values = self.series.disks.get(&disk.name).cloned().unwrap_or_else(|| vec![active]);
                title = format!("Disk {}", disk.name);
                subtitle = [&disk.model, &disk.label, &disk.filesystem].iter().find(|v| !v.is_empty()).map(|v| (*v).clone()).unwrap_or_else(|| "Local disk".into());
                value = format!("{}%", to_fixed(active, 0));
                unit = "active time".into();
                stats = vec![
                    ("Active time".into(), format!("{}%", to_fixed(active, 1))),
                    ("Read speed".into(), format_rate(activity.read)),
                    ("Write speed".into(), format_rate(activity.write)),
                    ("Queue length".into(), to_fixed(activity.queue, 2)),
                    ("Capacity".into(), format_bytes(disk.size)),
                    ("Free".into(), format_bytes(disk.free)),
                    ("File system".into(), if disk.filesystem.is_empty() { "—".into() } else { disk.filesystem.clone() }),
                    ("Volume".into(), if disk.label.is_empty() { "—".into() } else { disk.label.clone() }),
                ];
            }
        } else if let Some(index) = resource.strip_prefix("gpu-").and_then(|i| i.parse::<usize>().ok())
            && let Some(gpu) = info.gpu.get(index)
        {
            let metrics = self.gpu_view(index);
            values = self.series.gpu.get(&index).cloned().unwrap_or_else(|| vec![metrics.utilization]);
            title = format!("GPU {index}");
            subtitle = gpu.name.clone();
            value = format!("{}%", to_fixed(metrics.utilization, 0));
            unit = "utilization".into();
            stats = vec![
                ("Utilization".into(), format!("{}%", to_fixed(metrics.utilization, 1))),
                (
                    "Dedicated GPU memory".into(),
                    if metrics.available { format!("{} / {}", format_bytes(metrics.used), format_bytes(metrics.total)) } else { format_bytes(metrics.total) },
                ),
                ("GPU memory free".into(), if metrics.available { format_bytes(metrics.free) } else { "Unavailable".into() }),
                ("Power".into(), if metrics.power != 0.0 { format!("{} W", to_fixed(metrics.power, 1)) } else { "Unavailable".into() }),
                ("Core clock".into(), if metrics.core_clock != 0.0 { format!("{} MHz", to_fixed(metrics.core_clock, 0)) } else { "—".into() }),
                ("Memory clock".into(), if metrics.memory_clock != 0.0 { format!("{} MHz", to_fixed(metrics.memory_clock, 0)) } else { "—".into() }),
                (
                    "Display".into(),
                    if gpu.resolution.is_empty() {
                        "—".into()
                    } else if gpu.refresh_rate > 0.0 {
                        format!("{} @ {} Hz", gpu.resolution, gpu.refresh_rate)
                    } else {
                        gpu.resolution.clone()
                    },
                ),
                ("Driver version".into(), if gpu.driver.is_empty() { "—".into() } else { gpu.driver.clone() }),
            ];
            gpu_selected = Some((index, metrics));
        }

        let painter = ui.painter().clone();
        // Header (80px).
        let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 80.0));
        let number_width = w::text_width(&painter, &value, font(32.0, 450)).max(w::spaced_width(&painter, &unit.to_uppercase(), font(9.0, 400), 1.0)).max(94.0);
        let number_rect = Rect::from_min_size(Pos2::new(header.right() - number_width, header.top()), Vec2::new(number_width, 80.0));
        w::spaced(&painter, Pos2::new(number_rect.right(), header.top()), Align2::RIGHT_TOP, &value, font(32.0, 450), theme.text, -1.5, f32::INFINITY);
        w::spaced(&painter, Pos2::new(number_rect.right(), header.top() + 40.0), Align2::RIGHT_TOP, &unit.to_uppercase(), font(9.0, 400), theme.muted, 1.0, f32::INFINITY);
        let mut actions_left = number_rect.left();
        if resource == "cpu" {
            actions_left = self.cpu_graph_toggle(ui, theme, Pos2::new(number_rect.left() - 18.0, header.top()), snapshot.cpu_cores.len());
        }
        let text_width = actions_left - header.left() - 18.0;
        w::spaced(&painter, Pos2::new(header.left(), header.top()), Align2::LEFT_TOP, "REAL-TIME PERFORMANCE", font(9.0, 700), theme.accent, 1.8, text_width);
        w::text(&painter, Pos2::new(header.left(), header.top() + 12.0 + 3.0), Align2::LEFT_TOP, &title, font(25.0, 700), theme.text, text_width);
        w::text(&painter, Pos2::new(header.left(), header.top() + 12.0 + 3.0 + 31.0 + 3.0), Align2::LEFT_TOP, &subtitle, font(theme.secondary, 400), theme.text_a(0.78), text_width);

        // Stat grid (bottom).
        let stat_label = theme.secondary;
        let stat_height = 12.0 + stat_label * 1.25 + 5.0 + 14.0 * 1.25 + 12.0;
        let rows = stats.len().div_ceil(4).max(1);
        let grid_height = rows as f32 * stat_height + (rows as f32 - 1.0) * 9.0;
        let grid_rect = Rect::from_min_size(Pos2::new(rect.left(), rect.bottom() - grid_height), Vec2::new(rect.width(), grid_height));
        let box_width = (rect.width() - 27.0) / 4.0;
        for (index, (label, stat)) in stats.iter().enumerate() {
            let column = index % 4;
            let row = index / 4;
            let cell = Rect::from_min_size(
                Pos2::new(grid_rect.left() + column as f32 * (box_width + 9.0), grid_rect.top() + row as f32 * (stat_height + 9.0)),
                Vec2::new(box_width, stat_height),
            );
            w::boxed(&painter, cell, 8.0, theme.surface, theme.border);
            w::spaced(&painter, Pos2::new(cell.left() + 12.0, cell.top() + 12.0), Align2::LEFT_TOP, &label.to_uppercase(), font(stat_label, 650), theme.text_a(0.72), 0.6, box_width - 24.0);
            w::text(&painter, Pos2::new(cell.left() + 12.0, cell.top() + 12.0 + stat_label * 1.25 + 5.0), Align2::LEFT_TOP, stat, font(14.0, 600), theme.text, box_width - 24.0);
        }

        // Chart area between header and stats.
        let chart_rect = Rect::from_min_max(Pos2::new(rect.left(), header.bottom()), Pos2::new(rect.right(), grid_rect.top() - 12.0));
        let chart_rect = if chart_rect.height() < 270.0 { Rect::from_min_size(chart_rect.min, Vec2::new(chart_rect.width(), 270.0)) } else { chart_rect };
        if resource == "network" {
            self.network_charts(&painter, theme, chart_rect, &snapshot);
            return;
        }
        painter.rect_filled(chart_rect, 10.0, theme.surface);
        let clip = painter.with_clip_rect(chart_rect.shrink(1.0).intersect(painter.clip_rect()));
        let show_cores = resource == "cpu" && self.cpu_graph_mode == "cores";
        if show_cores {
            self.cpu_core_charts(ui, theme, chart_rect.shrink(10.0), &snapshot.cpu_cores);
        } else if let Some((index, metrics)) = gpu_selected {
            self.gpu_engine_charts(ui, theme, chart_rect.shrink(10.0), index, &metrics.engines);
        } else {
            scaled_grid(&clip, chart_rect, 20.0, 8.0, theme.grid(0.06));
            gradient_chart(&clip, chart_rect, &values, max, theme.accent);
            let label_font = font(theme.secondary, 600);
            let inner = chart_rect.shrink2(Vec2::new(10.0, 8.0));
            w::text(&painter, inner.left_top(), Align2::LEFT_TOP, "100%", label_font.clone(), theme.muted, 80.0);
            w::text(&painter, inner.left_bottom(), Align2::LEFT_BOTTOM, "60 seconds", label_font.clone(), theme.muted, 120.0);
            w::text(&painter, inner.right_bottom(), Align2::RIGHT_BOTTOM, "0", label_font, theme.muted, 40.0);
        }
        painter.rect_stroke(chart_rect, 10.0, Stroke::new(1.0, theme.accent_a(0.18)), StrokeKind::Inside);
    }

    /// `.chart-mode-toggle` anchored at its top-right corner; returns its left edge.
    fn cpu_graph_toggle(&mut self, ui: &mut Ui, theme: &Theme, top_right: Pos2, cores: usize) -> f32 {
        let painter = ui.painter().clone();
        let size = theme.overall;
        let label_font = font(size, 400);
        let count = if cores > 0 { cores } else { self.static_info.logical as usize };
        let options = [("overall", "Overall".to_owned()), ("cores", format!("Individual cores ({count})"))];
        let button_height = (size * 1.25 + 4.0).max(30.0);
        let caption_width = w::spaced_width(&painter, "GRAPH VIEW", label_font.clone(), 0.6) + 18.0;
        let widths: Vec<f32> = options.iter().map(|(_, label)| w::text_width(&painter, label, label_font.clone()) + 22.0).collect();
        let total = 4.0 + caption_width + widths.iter().sum::<f32>() + 4.0;
        let rect = Rect::from_min_size(Pos2::new(top_right.x - total, top_right.y), Vec2::new(total, button_height + 8.0 + 2.0));
        w::boxed(&painter, rect, 8.0, theme.surface, theme.border_strong);
        w::spaced(&painter, Pos2::new(rect.left() + 5.0 + 9.0, rect.center().y), Align2::LEFT_CENTER, "GRAPH VIEW", label_font.clone(), theme.muted, 0.6, caption_width);
        let mut x = rect.left() + 5.0 + caption_width;
        let mut chosen = None;
        for (index, (key, label)) in options.iter().enumerate() {
            let button = Rect::from_min_size(Pos2::new(x, rect.top() + 5.0), Vec2::new(widths[index], button_height));
            let active = self.cpu_graph_mode == *key;
            let response = ui.interact(button, Id::unique(("pulse-cpu-graph", *key)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let radius = if index == 0 { egui::CornerRadius { nw: 5, sw: 5, ne: 0, se: 0 } } else { egui::CornerRadius { nw: 0, sw: 0, ne: 5, se: 5 } };
            let (fill, border, color) = if active {
                (theme.accent, theme.accent, Color32::from_rgb(0x07, 0x13, 0x0f))
            } else {
                (theme.surface2, theme.border, if response.hovered() { theme.text } else { theme.muted })
            };
            painter.rect(button, radius, fill, Stroke::new(1.0, border), StrokeKind::Inside);
            w::text(&painter, button.center(), Align2::CENTER_CENTER, label, label_font.clone(), color, button.width());
            if response.clicked() {
                chosen = Some(*key);
            }
            x += widths[index];
        }
        if let Some(mode) = chosen {
            self.cpu_graph_mode = mode.to_owned();
            self.save_settings();
        }
        rect.left()
    }

    fn cpu_core_charts(&self, ui: &mut Ui, theme: &Theme, rect: Rect, cores: &[f64]) {
        let count = cores.len();
        let columns = ((count.max(1) as f64).sqrt().ceil() as usize).clamp(2, 8);
        let rows = count.div_ceil(columns).max(1);
        let gap = 7.0;
        let available_width = rect.width();
        let card_width = ((available_width - gap * (columns as f32 - 1.0)) / columns as f32).max(110.0);
        let card_height = ((rect.height() - gap * (rows as f32 - 1.0)) / rows as f32).max(72.0);
        let total = Vec2::new(card_width * columns as f32 + gap * (columns as f32 - 1.0), card_height * rows as f32 + gap * (rows as f32 - 1.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        egui::ScrollArea::both().id_salt("pulse-core-grid").auto_shrink([false, false]).show(&mut child, |ui| {
            let (area, _) = ui.allocate_exact_size(total, Sense::hover());
            let painter = ui.painter();
            for (index, value) in cores.iter().enumerate() {
                let column = index % columns;
                let row = index / columns;
                let card = Rect::from_min_size(
                    Pos2::new(area.left() + column as f32 * (card_width + gap), area.top() + row as f32 * (card_height + gap)),
                    Vec2::new(card_width, card_height),
                );
                if !ui.is_rect_visible(card) {
                    continue;
                }
                w::boxed(painter, card, 6.0, theme.surface2, theme.border);
                let series = self.series.cpu_cores.get(index).cloned().unwrap_or_else(|| vec![*value]);
                let chart = Rect::from_min_max(Pos2::new(card.left() + 3.0, card.top() + 20.0), Pos2::new(card.right() - 3.0, card.bottom() - 3.0));
                w::chart(painter, chart, &series, 100.0, theme.accent, theme.accent_a(0.08), 1.5);
                w::text(painter, Pos2::new(card.left() + 7.0, card.top() + 7.0), Align2::LEFT_TOP, &format!("CPU {}", index + 1), font(10.0, 650), theme.text, card_width / 2.0);
                w::text(painter, Pos2::new(card.right() - 7.0, card.top() + 6.0), Align2::RIGHT_TOP, &format!("{}%", to_fixed(*value, 0)), font(12.0, 700), theme.text, card_width / 2.0);
            }
        });
    }

    fn gpu_engine_charts(&mut self, ui: &mut Ui, theme: &Theme, rect: Rect, index: usize, all_engines: &[crate::model::GpuEngine]) {
        let painter = ui.painter().clone();
        let mut engines: Vec<crate::model::GpuEngine> = Vec::new();
        for engine in all_engines {
            if !engine.name.is_empty() && !engines.iter().any(|item| item.name == engine.name) {
                engines.push(engine.clone());
            }
        }
        if engines.is_empty() {
            w::text(&painter, rect.center(), Align2::CENTER_CENTER, "GPU engine counters are not exposed by this driver.", font(10.0, 400), theme.muted, rect.width());
            return;
        }
        let matches = |name: &str, words: &[&str]| {
            let lower = name.to_lowercase();
            words.iter().any(|word| lower.contains(&word.to_lowercase()))
        };
        let core = engines
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case("GPU Core"))
            .or_else(|| engines.iter().find(|e| matches(&e.name, &["GPU Core", "D3D 3D"])))
            .unwrap_or(&engines[0])
            .clone();
        let alternatives: Vec<&crate::model::GpuEngine> = engines.iter().filter(|e| e.name != core.name).collect();
        let mut preferred: Vec<String> = Vec::new();
        for candidate in [
            alternatives.iter().find(|e| matches(&e.name, &["D3D 3D", "Graphics"])),
            alternatives.iter().find(|e| matches(&e.name, &["Video Codec", "Encode", "Decode"])),
            alternatives.iter().find(|e| matches(&e.name, &["GPU Memory", "Memory", "Copy"])),
        ]
        .into_iter()
        .flatten()
        .map(|e| e.name.clone())
        .chain(alternatives.iter().map(|e| e.name.clone()))
        {
            if !preferred.contains(&candidate) {
                preferred.push(candidate);
            }
        }
        let key = index.to_string();
        let selections = self.gpu_engine_selections.entry(key.clone()).or_default();
        let mut resolved = Vec::new();
        for slot in 0..3 {
            let fallback = if preferred.is_empty() { core.name.clone() } else { preferred[slot % preferred.len()].clone() };
            if selections.len() <= slot {
                selections.resize(slot + 1, String::new());
            }
            if selections[slot].is_empty() {
                selections[slot] = fallback.clone();
            }
            resolved.push(if engines.iter().any(|e| e.name == selections[slot]) { selections[slot].clone() } else { fallback });
        }
        let mut cards = vec![core.clone()];
        for name in &resolved {
            cards.push(engines.iter().find(|e| &e.name == name).cloned().unwrap_or_else(|| core.clone()));
        }
        let colors = [(theme::BLUE, alpha(theme::BLUE, 0.09)), (theme.accent, theme.accent_a(0.08)), (theme::PURPLE, alpha(Color32::from_rgb(182, 156, 255), 0.08)), (theme::ORANGE, alpha(theme::ORANGE, 0.08))];
        let gap = 9.0;
        let card_size = Vec2::new((rect.width() - gap) / 2.0, (rect.height() - gap) / 2.0);
        let option_list: Vec<(String, String)> = engines.iter().map(|e| (e.name.clone(), e.name.clone())).collect();
        let options: Vec<(&str, &str)> = option_list.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let mut changed = None;
        for (slot, engine) in cards.iter().enumerate() {
            let card = Rect::from_min_size(
                Pos2::new(rect.left() + (slot % 2) as f32 * (card_size.x + gap), rect.top() + (slot / 2) as f32 * (card_size.y + gap)),
                card_size,
            );
            painter.rect_filled(card, 8.0, theme.surface2);
            let clip = painter.with_clip_rect(card.shrink(1.0).intersect(painter.clip_rect()));
            w::grid(&clip, card, 36.0, theme.grid(0.025));
            let values = self.series.gpu_engines.get(&index).and_then(|map| map.get(&engine.name)).cloned().unwrap_or_else(|| vec![engine.value]);
            let chart = Rect::from_min_max(Pos2::new(card.left() + 5.0, card.top() + 43.0), Pos2::new(card.right() - 5.0, card.bottom() - 5.0));
            w::chart(&clip, chart, &values, 100.0, colors[slot].0, colors[slot].1, 1.7);
            painter.rect_stroke(card, 8.0, Stroke::new(1.0, theme.border), StrokeKind::Inside);
            // Header.
            let label = if slot == 0 { "CORE USAGE".to_owned() } else { engine.name.to_uppercase() };
            let header_font = font(theme.secondary, 650);
            let select_width = if slot == 0 {
                w::spaced_width(&painter, "PRIMARY ENGINE", header_font.clone(), 0.65) + 14.0
            } else {
                (card.width() * 0.58).min(w::text_width(&painter, &engine.name, font(theme.overall, 400)) + 40.0).max(80.0).min(card.width() * 0.58)
            };
            let select_height = if slot == 0 { theme.secondary * 1.25 + 10.0 } else { (theme.overall * 1.25 + 8.0).max(28.0) };
            let select_rect = Rect::from_min_size(Pos2::new(card.right() - 8.0 - select_width, card.top() + 8.0), Vec2::new(select_width, select_height));
            let text_width = select_rect.left() - 10.0 - (card.left() + 10.0);
            w::spaced(&painter, Pos2::new(card.left() + 10.0, card.top() + 8.0), Align2::LEFT_TOP, &label, header_font.clone(), theme.text, 0.65, text_width);
            w::text(&painter, Pos2::new(card.left() + 10.0, card.top() + 8.0 + theme.secondary * 1.25 + 2.0), Align2::LEFT_TOP, &format!("{}%", to_fixed(engine.value, 0)), font(15.0, 600), theme.text, text_width);
            if slot == 0 {
                w::boxed(&painter, select_rect, 5.0, theme.surface, theme.border);
                w::spaced(&painter, select_rect.center(), Align2::CENTER_CENTER, "PRIMARY ENGINE", header_font, theme.text, 0.65, select_width);
            } else {
                let style = FieldStyle { fill: theme.surface, border: theme.border_strong, radius: 5.0, padding: 6.0, font_size: theme.overall };
                if let Some(value) = w::select(ui, theme, ("gpu-engine", index, slot), select_rect, style, &options, &engine.name, true) {
                    changed = Some((slot - 1, value));
                }
            }
        }
        if let Some((slot, value)) = changed {
            let selections = self.gpu_engine_selections.entry(key).or_default();
            if selections.len() <= slot {
                selections.resize(slot + 1, String::new());
            }
            selections[slot] = value;
            self.save_settings();
        }
    }

    fn network_charts(&self, painter: &egui::Painter, theme: &Theme, rect: Rect, snapshot: &crate::model::Snapshot) {
        let gap = 10.0;
        let half = (rect.height() - gap) / 2.0;
        let cards = [
            ("DOWNLOAD", format_rate(snapshot.network.received), &self.series.network_down, theme::DOWNLOAD, alpha(theme::BLUE, 0.2), alpha(theme::DOWNLOAD, 0.1)),
            ("UPLOAD", format_rate(snapshot.network.sent), &self.series.network_up, theme::UPLOAD, alpha(theme::UPLOAD, 0.28), alpha(theme::UPLOAD, 0.1)),
        ];
        for (index, (label, value, series, line, border, area)) in cards.into_iter().enumerate() {
            let card = Rect::from_min_size(Pos2::new(rect.left(), rect.top() + index as f32 * (half + gap)), Vec2::new(rect.width(), half));
            painter.rect_filled(card, 10.0, theme.surface);
            let clip = painter.with_clip_rect(card.shrink(1.0).intersect(painter.clip_rect()));
            w::grid(&clip, card, 45.0, theme.grid(0.035));
            let max = series.iter().copied().fold(1024.0, f64::max);
            let chart = Rect::from_min_max(Pos2::new(card.left() + 7.0, card.top() + 34.0), Pos2::new(card.right() - 7.0, card.bottom() - 7.0));
            w::chart(&clip, chart, series, max, line, area, 2.0);
            painter.rect_stroke(card, 10.0, Stroke::new(1.0, border), StrokeKind::Inside);
            let center_y = card.top() + 9.0 + 9.0;
            w::spaced(painter, Pos2::new(card.left() + 12.0, center_y), Align2::LEFT_CENTER, label, font(theme.secondary, 700), theme.text, 0.8, card.width() / 2.0);
            w::text(painter, Pos2::new(card.right() - 12.0, center_y), Align2::RIGHT_CENTER, &value, font(13.0, 700), theme.text, card.width() / 2.0);
        }
    }
}
