//! Processes, Details and App history: the summary strip and the customizable
//! tables (`.data-table.customizable-table`) with sorting, resizing, reordering
//! and the right-click column manager.

use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Color32, CursorIcon, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use crate::app::{HeaderGesture, HistoryEntry, MenuAnchor, Page, PulseApp, PAGE_SIZE, UNLIMITED};
use crate::model::{
    Process, format_bytes, format_duration, format_priority, format_rate, friendly_name, locale_number, process_initial,
    to_fixed,
};
use crate::settings::{ColumnDef, Table};
use crate::theme::{self, Theme, alpha, font};
use crate::widgets::{self as w, Kind};

/// One painted row of a customizable table.
#[derive(Clone)]
pub enum RowModel {
    Group { label: String, count: String },
    Process { process: Process, children: usize, expanded: bool, child: bool, details: bool },
    History(HistoryEntry),
    Empty(String),
}

#[derive(Default)]
struct RowActions {
    click: Option<u32>,
    double: Option<u32>,
    context: Option<(u32, Pos2)>,
    toggle: Option<u32>,
}

pub fn row_height(theme: &Theme) -> f32 {
    (theme.table * 3.0 + 10.0).round()
}

pub fn header_height(theme: &Theme) -> f32 {
    (theme.table * 2.0 + 12.0).round()
}

pub fn panel(painter: &egui::Painter, theme: &Theme, rect: Rect) {
    w::shadow(painter, rect, 11.0, 4.0, 20.0, w::lerp_color(Color32::TRANSPARENT, Color32::from_black_alpha(15), 1.0));
    w::boxed(painter, rect, 11.0, theme.surface, theme.border);
}

/// `.panel-title-row` heading; returns the area right of the heading for tools.
pub fn title_row(painter: &egui::Painter, theme: &Theme, rect: Rect, title: &str, subtitle: &str) -> Rect {
    let row = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 71.0));
    w::hline(painter, row.left(), row.right(), row.bottom(), theme.border);
    let title_size = theme.overall;
    let sub_size = theme.secondary;
    let block = title_size * 1.25 + 3.0 + sub_size * 1.25;
    let top = row.center().y - block / 2.0;
    let available = row.width() - 36.0;
    let title_rect = w::text(painter, Pos2::new(row.left() + 18.0, top), Align2::LEFT_TOP, title, font(title_size, 700), theme.text, available);
    let sub_rect = w::text(painter, Pos2::new(row.left() + 18.0, top + title_size * 1.25 + 3.0), Align2::LEFT_TOP, subtitle, font(sub_size, 400), theme.muted, available);
    let used = title_rect.right().max(sub_rect.right());
    Rect::from_min_max(Pos2::new(used + 12.0, row.top()), Pos2::new(row.right() - 18.0, row.bottom()))
}

/// `.pagination-bar`; returns which button was pressed (0 = first, 1 = second).
pub fn pagination(ui: &mut Ui, theme: &Theme, rect_width: f32, label: &str, buttons: &[(&str, bool)]) -> Option<usize> {
    let has_buttons = buttons.iter().any(|(_, visible)| *visible);
    let height = if has_buttons { (w::button_height(theme.overall) + 16.0).max(52.0) } else { 52.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(rect_width, height), Sense::hover());
    let painter = ui.painter().clone();
    w::hline(&painter, rect.left(), rect.right(), rect.top(), theme.border);
    w::text(&painter, Pos2::new(rect.left() + 18.0, rect.center().y), Align2::LEFT_CENTER, label, font(9.0, 400), theme.muted, rect.width() / 2.0);
    let mut right = rect.right() - 18.0;
    let mut pressed = None;
    for (index, (label, visible)) in buttons.iter().enumerate().rev() {
        if !visible {
            continue;
        }
        let width = w::button_width(&painter, label, theme.overall);
        let button = Rect::from_min_size(Pos2::new(right - width, rect.center().y - w::button_height(theme.overall) / 2.0), Vec2::new(width, w::button_height(theme.overall)));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(button));
        if w::button(&mut child, theme, label, Kind::Secondary, true).clicked() {
            pressed = Some(index);
        }
        right = button.left() - 7.0;
    }
    pressed
}

impl PulseApp {
    // -- Processes ---------------------------------------------------------------

    pub fn processes_page(&mut self, ui: &mut Ui) {
        self.summary_strip(ui);
        let theme = self.theme.clone();
        let (apps, background) = self.grouped_processes();
        let live: std::collections::HashSet<u32> = apps.iter().map(|row| row.process.pid).collect();
        self.expanded_groups.retain(|pid| live.contains(pid));
        let mut rows = Vec::new();
        let visible_background: Vec<Process> = background.iter().take(self.background_limit).cloned().collect();
        if apps.is_empty() && background.is_empty() {
            rows.push(RowModel::Empty(if self.snapshot.is_none() { String::new() } else { "No processes match your search.".into() }));
        } else {
            if !apps.is_empty() {
                rows.push(RowModel::Group { label: "Apps".into(), count: apps.len().to_string() });
                for row in &apps {
                    let expanded = self.expanded_groups.contains(&row.process.pid);
                    rows.push(RowModel::Process { process: row.process.clone(), children: row.children.len(), expanded, child: false, details: false });
                    if expanded {
                        for child in &row.children {
                            rows.push(RowModel::Process { process: child.clone(), children: 0, expanded: false, child: true, details: false });
                        }
                    }
                }
            }
            if !visible_background.is_empty() {
                let count = if background.len() > visible_background.len() {
                    format!("{} of {}", visible_background.len(), background.len())
                } else {
                    visible_background.len().to_string()
                };
                rows.push(RowModel::Group { label: "Background processes".into(), count });
                for process in &visible_background {
                    rows.push(RowModel::Process { process: process.clone(), children: 0, expanded: false, child: false, details: false });
                }
            }
        }
        let width = ui.available_width();
        let viewport = self.viewport_height(ui);
        let table_max = (viewport - 319.0).max(120.0);
        let pagination_visible = !background.is_empty();
        let has_more = visible_background.len() < background.len();
        let pagination_height = if pagination_visible { if has_more { (w::button_height(theme.overall) + 16.0).max(52.0) } else { 52.0 } } else { 0.0 };
        let table_height = self.table_height(&rows, table_max);
        let total = 71.0 + table_height + pagination_height;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, total), Sense::hover());
        let painter = ui.painter().clone();
        panel(&painter, &theme, rect);
        let tools = title_row(&painter, &theme, rect, "Running processes", "Apps and background processes, grouped like Windows Task Manager");
        // Table tools: last updated + segmented filter.
        let mut right = tools.right();
        let mut filter_clicked = None;
        let segment_font = font(theme.overall, 400);
        let filters = [("all", "All"), ("apps", "Apps"), ("background", "Background")];
        let widths: Vec<f32> = filters.iter().map(|(_, label)| w::text_width(&painter, label, segment_font.clone()) + 22.0).collect();
        let total_width: f32 = widths.iter().sum();
        let mut x = right - total_width;
        for (index, (key, label)) in filters.iter().enumerate() {
            let segment = Rect::from_min_size(Pos2::new(x, tools.center().y - 13.5), Vec2::new(widths[index], 27.0));
            let radius = match index {
                0 => egui::CornerRadius { nw: 6, sw: 6, ne: 0, se: 0 },
                2 => egui::CornerRadius { nw: 0, sw: 0, ne: 6, se: 6 },
                _ => egui::CornerRadius::ZERO,
            };
            let active = self.process_filter == *key;
            painter.rect(segment, radius, if active { theme.surface3 } else { Color32::TRANSPARENT }, Stroke::new(1.0, theme.border), StrokeKind::Inside);
            w::text(&painter, segment.center(), Align2::CENTER_CENTER, label, segment_font.clone(), if active { theme.text } else { theme.muted }, segment.width());
            if ui.interact(segment, Id::unique(("pulse-filter", *key)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                filter_clicked = Some(*key);
            }
            x += widths[index];
        }
        right -= total_width + 13.0;
        let updated = self.snapshot.as_ref().map(|snapshot| format!("Updated {}", snapshot.time_label)).unwrap_or_else(|| "Waiting for data".into());
        w::text(&painter, Pos2::new(right, tools.center().y), Align2::RIGHT_CENTER, &updated, font(9.0, 400), theme.muted, right - tools.left());
        if let Some(filter) = filter_clicked {
            self.process_filter = filter.to_owned();
            self.background_limit = PAGE_SIZE;
            self.save_settings();
        }
        let table_rect = Rect::from_min_size(Pos2::new(rect.left() + 1.0, rect.top() + 72.0), Vec2::new(rect.width() - 2.0, table_height - 1.0));
        let actions = self.custom_table(ui, Table::Processes, table_rect, &rows);
        self.apply_row_actions(actions);
        if pagination_visible {
            let bar = Rect::from_min_size(Pos2::new(rect.left(), rect.top() + 71.0 + table_height), Vec2::new(rect.width(), pagination_height));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bar));
            let label = format!("Showing {} of {} background processes", visible_background.len(), background.len());
            match pagination(&mut child, &theme, bar.width(), &label, &[("Show 20 more", has_more), ("Show all", has_more)]) {
                Some(0) => self.background_limit = self.background_limit.saturating_add(PAGE_SIZE),
                Some(1) => self.background_limit = UNLIMITED,
                _ => {}
            }
        }
    }

    fn apply_row_actions(&mut self, actions: RowActions) {
        if let Some(pid) = actions.toggle {
            if !self.expanded_groups.remove(&pid) {
                self.expanded_groups.insert(pid);
                let (apps, _) = self.grouped_processes();
                if let Some(row) = apps.iter().find(|row| row.process.pid == pid) {
                    let children = row.children.iter().map(|p| (p.pid, p.name.clone(), p.is_app)).collect();
                    self.refresh_process_icons(children);
                }
            }
            return;
        }
        if let Some(pid) = actions.click {
            self.select_process(pid);
        }
        if let Some(pid) = actions.double {
            self.show_details(pid);
        }
        if let Some((pid, pos)) = actions.context {
            self.select_process(pid);
            self.context_menu = Some(MenuAnchor { pos });
        }
    }

    fn summary_strip(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let width = ui.available_width();
        let columns = if self.narrow() { 2 } else { 4 };
        let gap = 11.0;
        let card_width = (width - gap * (columns as f32 - 1.0)) / columns as f32;
        let card_height = 88.0 + theme.secondary * 2.0;
        let rows = 4 / columns;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, card_height * rows as f32 + gap * (rows as f32 - 1.0)), Sense::hover());
        let painter = ui.painter().clone();
        let snapshot = self.snapshot.clone();
        let gpu = self.gpu_view(0);
        let memory_percent = snapshot.as_ref().map(|s| if s.memory.total > 0.0 { s.memory.used / s.memory.total * 100.0 } else { 0.0 });
        let network_max = self.series.network.iter().copied().fold(1024.0, f64::max);
        let gpu_series = self.series.gpu.get(&0).cloned().unwrap_or_else(|| if snapshot.is_some() { vec![gpu.utilization] } else { Vec::new() });
        let cards: [(&str, String, String, Color32, Vec<f64>, f64); 3] = [
            (
                "CPU",
                snapshot.as_ref().map(|s| format!("{}%", to_fixed(s.cpu, 0))).unwrap_or_else(|| "—".into()),
                snapshot
                    .as_ref()
                    .filter(|s| s.cpu_clock > 0.0)
                    .map(|s| format!("{} GHz current clock", to_fixed(s.cpu_clock / 1000.0, 2)))
                    .unwrap_or_else(|| "Clock unavailable".into()),
                theme.accent,
                self.series.cpu.clone(),
                100.0,
            ),
            (
                "MEMORY",
                memory_percent.map(|v| format!("{}%", to_fixed(v, 0))).unwrap_or_else(|| "—".into()),
                snapshot
                    .as_ref()
                    .map(|s| format!("Used {} · Free {}", format_bytes(s.memory.used), format_bytes(s.memory.free)))
                    .unwrap_or_else(|| "Used — · Free —".into()),
                theme::PURPLE,
                self.series.memory.clone(),
                100.0,
            ),
            (
                "GPU",
                if snapshot.is_some() && gpu.available { format!("{}%", to_fixed(gpu.utilization.clamp(0.0, 100.0), 0)) } else { "—".into() },
                if snapshot.is_some() && gpu.available {
                    format!("Used {} · Free {}", format_bytes(gpu.used), format_bytes(gpu.free))
                } else {
                    "VRAM usage unavailable".into()
                },
                theme::ORANGE,
                gpu_series,
                100.0,
            ),
        ];
        for index in 0..4 {
            let column = index % columns;
            let row = index / columns;
            let card = Rect::from_min_size(
                Pos2::new(rect.left() + column as f32 * (card_width + gap), rect.top() + row as f32 * (card_height + gap)),
                Vec2::new(card_width, card_height),
            );
            w::boxed(&painter, card, 11.0, theme.surface, theme.border);
            let clip = painter.with_clip_rect(card.shrink(1.0));
            let inner_left = card.left() + 16.0;
            let inner_right = card.right() - 16.0;
            let head_center = card.top() + 15.0 + 12.0;
            if index < 3 {
                let (label, value, detail, color, series, max) = &cards[index];
                w::spaced(&clip, Pos2::new(inner_left, head_center), Align2::LEFT_CENTER, label, font(12.0, 750), theme.text, 0.65, card_width / 2.0);
                w::text(&clip, Pos2::new(inner_right, head_center), Align2::RIGHT_CENTER, value, font(18.0, 700), theme.text, card_width / 2.0);
                let detail_top = card.top() + 15.0 + 24.0 + 5.0;
                let detail_height = (theme.secondary * 1.25).max(theme.secondary + 6.0);
                w::text(&clip, Pos2::new(inner_left, detail_top + detail_height / 2.0), Align2::LEFT_CENTER, detail, font(theme.secondary, 600), theme.text_a(0.82), inner_right - inner_left);
                let chart = Rect::from_min_size(Pos2::new(card.left() + 16.0 - 3.0, detail_top + detail_height + 4.0), Vec2::new(card_width - 32.0 + 6.0, 40.0));
                let chart = Rect::from_min_max(chart.min, Pos2::new(chart.right(), chart.top() + 38.0 / 38.0 * 40.0));
                w::chart(&clip, chart, series, *max, *color, alpha(*color, 0.09), 2.0);
            } else {
                w::spaced(&clip, Pos2::new(inner_left, head_center), Align2::LEFT_CENTER, "NETWORK", font(12.0, 750), theme.text, 0.65, card_width / 2.0);
                let down = snapshot.as_ref().map(|s| format!("↓ {}", format_rate(s.network.received))).unwrap_or_else(|| "↓ —".into());
                let up = snapshot.as_ref().map(|s| format!("↑ {}", format_rate(s.network.sent))).unwrap_or_else(|| "↑ —".into());
                let up_rect = w::text(&clip, Pos2::new(inner_right, head_center), Align2::RIGHT_CENTER, &up, font(18.0, 700), theme::UPLOAD, card_width / 2.0);
                w::text(&clip, Pos2::new(up_rect.left() - 13.0, head_center), Align2::RIGHT_CENTER, &down, font(18.0, 700), theme::DOWNLOAD, card_width / 2.0);
                let chart = Rect::from_min_size(Pos2::new(card.left() + 16.0 - 3.0, card.top() + 15.0 + 24.0 + 27.0), Vec2::new(card_width - 32.0 + 6.0, 40.0));
                w::chart(&clip, chart, &self.series.network, network_max, theme::BLUE, alpha(theme::BLUE, 0.09), 2.0);
            }
        }
        ui.add_space(13.0);
    }

    // -- Details -----------------------------------------------------------------

    pub fn details_page(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let processes = self.detail_processes();
        let visible: Vec<Process> = processes.iter().take(self.detail_limit).cloned().collect();
        let rows: Vec<RowModel> = if visible.is_empty() {
            vec![RowModel::Empty(if self.snapshot.is_none() { String::new() } else { "No processes match your search.".into() })]
        } else {
            visible.iter().map(|process| RowModel::Process { process: process.clone(), children: 0, expanded: false, child: false, details: true }).collect()
        };
        let has_more = visible.len() < processes.len();
        let width = ui.available_width();
        let table_max = (self.viewport_height(ui) - 319.0).max(120.0);
        let table_height = self.table_height(&rows, table_max);
        let pagination_height = if has_more { (w::button_height(theme.overall) + 16.0).max(52.0) } else { 52.0 };
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 71.0 + table_height + pagination_height), Sense::hover());
        let painter = ui.painter().clone();
        panel(&painter, &theme, rect);
        title_row(&painter, &theme, rect, "Process details", "Technical process data and priority controls");
        let table_rect = Rect::from_min_size(Pos2::new(rect.left() + 1.0, rect.top() + 72.0), Vec2::new(rect.width() - 2.0, table_height - 1.0));
        let actions = self.custom_table(ui, Table::Details, table_rect, &rows);
        self.apply_row_actions(actions);
        let bar = Rect::from_min_size(Pos2::new(rect.left(), rect.top() + 71.0 + table_height), Vec2::new(rect.width(), pagination_height));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bar));
        let label = format!("Showing {} of {} processes", visible.len(), processes.len());
        if pagination(&mut child, &theme, bar.width(), &label, &[("Show 20 more", has_more)]) == Some(0) {
            self.detail_limit = self.detail_limit.saturating_add(PAGE_SIZE);
        }
    }

    // -- History -----------------------------------------------------------------

    pub fn history_page(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let width = ui.available_width();
        // Insight banner.
        let banner_height = 35.0_f32.max(12.0 * 1.33 + 3.0 + 9.0 * 1.33).max(w::button_height(theme.overall)) + 32.0;
        let (banner, _) = ui.allocate_exact_size(Vec2::new(width, banner_height), Sense::hover());
        let painter = ui.painter().clone();
        let clip = painter.with_clip_rect(banner);
        w::horizontal_gradient(&clip, banner.shrink(1.0), w::lerp_color(theme.surface, theme.accent, 0.08), w::lerp_color(theme.surface, theme::BLUE, 0.04));
        painter.rect(banner, 11.0, Color32::TRANSPARENT, Stroke::new(1.0, theme.accent_a(0.19)), StrokeKind::Inside);
        // Repaint the corners so the gradient keeps the rounded border.
        let icon = Rect::from_min_size(Pos2::new(banner.left() + 18.0, banner.center().y - 17.5), Vec2::splat(35.0));
        painter.rect_filled(icon, 9.0, theme.accent_a(0.14));
        w::text(&painter, icon.center(), Align2::CENTER_CENTER, "✦", font(16.0, 400), theme.accent, 35.0);
        let clear_label = "Clear history";
        let clear_width = w::button_width(&painter, clear_label, theme.overall);
        let clear = Rect::from_min_size(Pos2::new(banner.right() - 18.0 - clear_width, banner.center().y - w::button_height(theme.overall) / 2.0), Vec2::new(clear_width, w::button_height(theme.overall)));
        let text_left = icon.right() + 15.0;
        let text_width = clear.left() - 15.0 - text_left;
        let block = 12.0 * 1.33 + 3.0 + 9.0 * 1.33;
        let top = banner.center().y - block / 2.0;
        w::text(&painter, Pos2::new(text_left, top), Align2::LEFT_TOP, "Resource history that starts with SiR Task Manager", font(12.0, 700), theme.text, text_width);
        w::text(&painter, Pos2::new(text_left, top + 12.0 * 1.33 + 3.0), Align2::LEFT_TOP, "SiR Task Manager tracks cumulative CPU, memory, network, disk, and GPU activity for applications while it is open.", font(9.0, 400), theme.muted, text_width);
        if !self.narrow() {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(clear));
            if w::button(&mut child, &theme, clear_label, Kind::Secondary, true).clicked() {
                self.clear_history();
            }
        }
        ui.add_space(13.0);

        let entries = self.history_rows();
        let visible: Vec<HistoryEntry> = entries.iter().take(self.history_limit).cloned().collect();
        let rows: Vec<RowModel> = if visible.is_empty() {
            vec![RowModel::Empty("No application history has been recorded yet.".into())]
        } else {
            visible.iter().cloned().map(RowModel::History).collect()
        };
        let has_more = visible.len() < entries.len();
        let table_max = (self.viewport_height(ui) - 319.0).max(120.0);
        let table_height = self.table_height(&rows, table_max);
        let pagination_height = if has_more { (w::button_height(theme.overall) + 16.0).max(52.0) } else { 52.0 };
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 71.0 + table_height + pagination_height), Sense::hover());
        let painter = ui.painter().clone();
        panel(&painter, &theme, rect);
        title_row(&painter, &theme, rect, "Usage history", "Application activity recorded during this session");
        let table_rect = Rect::from_min_size(Pos2::new(rect.left() + 1.0, rect.top() + 72.0), Vec2::new(rect.width() - 2.0, table_height - 1.0));
        let actions = self.custom_table(ui, Table::History, table_rect, &rows);
        let _ = actions;
        let bar = Rect::from_min_size(Pos2::new(rect.left(), rect.top() + 71.0 + table_height), Vec2::new(rect.width(), pagination_height));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bar));
        let label = format!("Showing {} of {} applications", visible.len(), entries.len());
        match pagination(&mut child, &theme, bar.width(), &label, &[("Show 20 more", has_more), ("Show all", has_more)]) {
            Some(0) => self.history_limit = self.history_limit.saturating_add(PAGE_SIZE),
            Some(1) => self.history_limit = UNLIMITED,
            _ => {}
        }
    }

    // -- Generic table -----------------------------------------------------------

    fn table_height(&self, rows: &[RowModel], max: f32) -> f32 {
        let theme = &self.theme;
        let body: f32 = rows
            .iter()
            .map(|row| if matches!(row, RowModel::Empty(_)) { 150.0_f32.max(row_height(theme)) } else { row_height(theme) })
            .sum();
        (header_height(theme) + body).min(max) + 1.0
    }

    fn table_columns(&self, table: Table, available: f32) -> (Vec<(&'static ColumnDef, f32)>, f32) {
        let columns: Vec<&'static ColumnDef> = self.settings.columns(table).iter().filter_map(|id| table.definition(id)).collect();
        let widths: Vec<f32> = columns.iter().map(|column| self.settings.column_width(table, column)).collect();
        let total: f32 = widths.iter().sum();
        let customized = self.settings.widths(table).is_some_and(|widths| !widths.is_empty());
        let width = if customized { total } else { total.max(available) };
        let scale = if total > 0.0 { width / total } else { 1.0 };
        let resolved = columns.into_iter().zip(widths).map(|(column, width)| (column, width * scale)).collect();
        (resolved, width)
    }

    fn custom_table(&mut self, ui: &mut Ui, table: Table, rect: Rect, rows: &[RowModel]) -> RowActions {
        let theme = self.theme.clone();
        let (columns, table_width) = self.table_columns(table, rect.width());
        let header_h = header_height(&theme);
        let row_h = row_height(&theme);
        let mut actions = RowActions::default();
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        egui::ScrollArea::horizontal()
            .id_salt(("pulse-table-x", table.key()))
            .auto_shrink([false, true])
            .show(&mut child, |ui| {
                let (header, _) = ui.allocate_exact_size(Vec2::new(table_width, header_h), Sense::hover());
                self.table_header(ui, table, header, &columns);
                let body_height = rect.height() - header_h;
                egui::ScrollArea::vertical()
                    .id_salt(("pulse-table-y", table.key()))
                    .max_height(body_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(table_width);
                        for (index, row) in rows.iter().enumerate() {
                            let height = if matches!(row, RowModel::Empty(_)) { 150.0_f32.max(row_h) } else { row_h };
                            let (row_rect, _) = ui.allocate_exact_size(Vec2::new(table_width, height), Sense::hover());
                            if !ui.is_rect_visible(row_rect) {
                                continue;
                            }
                            self.paint_row(ui, table, index, row_rect, row, &columns, &mut actions);
                        }
                    });
            });
        actions
    }

    fn table_header(&mut self, ui: &mut Ui, table: Table, rect: Rect, columns: &[(&'static ColumnDef, f32)]) {
        let theme = self.theme.clone();
        let painter = ui.painter().clone();
        painter.rect_filled(rect, 0.0, theme.surface2);
        w::hline(&painter, rect.left(), rect.right(), rect.bottom(), theme.border);
        let sort = self.settings.sort(table).clone();
        let size = theme.table;
        let header_font = font(size, 750);
        let pointer = ui.ctx().input(|input| input.pointer.hover_pos());
        let mut x = rect.left();
        let mut cells = Vec::new();
        for (index, (column, width)) in columns.iter().enumerate() {
            let cell = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(*width, rect.height()));
            cells.push((column.id, cell));
            x += width;
            let pad_left = if index == 0 { 18.0 } else { 13.0 };
            let inner = Rect::from_min_max(Pos2::new(cell.left() + pad_left, cell.top()), Pos2::new(cell.right() - 13.0, cell.bottom()));
            let dragging = matches!(&self.header_gesture, Some(HeaderGesture::Drag { table: t, column: c }) if *t == table && c == column.id);
            let opacity = if dragging { 0.42 } else { 1.0 };
            let response = ui.interact(cell, Id::unique(("pulse-th", table.key(), column.id)), Sense::click_and_drag());
            let hovered_text = column.sortable && response.hovered();
            let color = alpha(theme.text, opacity);
            let _ = hovered_text;
            let sorted = sort.key == column.id;
            let mut parts: Vec<(String, egui::FontId, Color32)> = Vec::new();
            let io_heading = table != Table::History && (column.id == "network" || column.id == "disk");
            if io_heading {
                parts.push(("↓".into(), font(15.0, 900), alpha(theme::DOWNLOAD, opacity)));
                parts.push(("↑".into(), font(15.0, 900), alpha(theme::UPLOAD, opacity)));
                parts.push((" ".into(), header_font.clone(), color));
            }
            parts.push((column.label.to_uppercase(), header_font.clone(), color));
            if sorted {
                parts.push((if sort.direction == 1 { " ↑" } else { " ↓" }.into(), header_font.clone(), alpha(theme.accent, opacity)));
            }
            let mut job = egui::text::LayoutJob::default();
            for (text, part_font, part_color) in &parts {
                job.append(text, 0.0, egui::TextFormat { font_id: part_font.clone(), color: *part_color, extra_letter_spacing: 0.55, valign: egui::Align::Center, ..Default::default() });
            }
            job.wrap.max_width = (inner.width() - 7.0).max(4.0);
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            job.wrap.overflow_character = Some('…');
            let galley = painter.layout_job(job);
            let pos = if column.numeric {
                Pos2::new(inner.right() - galley.size().x, cell.center().y - galley.size().y / 2.0)
            } else {
                Pos2::new(inner.left(), cell.center().y - galley.size().y / 2.0)
            };
            painter.galley(pos, galley, color);

            // Resizer handle: 9px wide, centred on the right edge.
            let handle = Rect::from_min_max(Pos2::new(cell.right() - 4.0, cell.top()), Pos2::new(cell.right() + 5.0, cell.bottom()));
            let handle_response = ui.interact(handle, Id::unique(("pulse-th-resize", table.key(), column.id)), Sense::drag());
            let resizing = matches!(&self.header_gesture, Some(HeaderGesture::Resize { .. }));
            if response.hovered() || handle_response.hovered() || resizing {
                painter.vline(cell.right() + 0.5, (cell.top() + 7.0)..=(cell.bottom() - 7.0), Stroke::new(1.0, theme.accent));
            }
            if handle_response.hovered() || handle_response.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeColumn);
            }
            if handle_response.drag_started() {
                let widths = columns.iter().map(|(column, width)| (column.id.to_owned(), width.round())).collect();
                self.header_gesture = Some(HeaderGesture::Resize {
                    table,
                    column: column.id.to_owned(),
                    start_x: pointer.map(|p| p.x).unwrap_or(cell.right()),
                    start_width: *width,
                    widths,
                    width: width.round(),
                });
            }
            if handle_response.dragged()
                && let Some(HeaderGesture::Resize { start_x, start_width, width: current, column: id, .. }) = &mut self.header_gesture
                && let Some(pointer) = ui.ctx().input(|input| input.pointer.hover_pos())
            {
                let minimum = if id == "name" { 150.0 } else { 70.0 };
                *current = (*start_width + pointer.x - *start_x).round().clamp(minimum, 480.0);
                let (table_key, column_id, value) = (table, id.clone(), *current);
                let _ = (table_key, column_id, value);
            }
            if handle_response.drag_stopped()
                && let Some(HeaderGesture::Resize { widths, column: id, width: value, .. }) = self.header_gesture.take()
            {
                let target = self.settings.widths_mut(table);
                for (key, measured) in widths {
                    target.insert(key, measured);
                }
                target.insert(id, value);
                self.header_gesture_finished = Some(Instant::now());
                self.save_settings();
            }
            if handle_response.hovered() || handle_response.dragged() {
                continue;
            }
            // Header drag to reorder.
            if response.drag_started() {
                self.header_gesture = Some(HeaderGesture::Drag { table, column: column.id.to_owned() });
            }
            if response.secondary_clicked() {
                if let Some(pos) = pointer {
                    self.column_manager = Some((table, MenuAnchor { pos }));
                }
            }
            let recently = self.header_gesture_finished.is_some_and(|time| time.elapsed() < Duration::from_millis(180));
            if response.clicked() && column.sortable && !recently {
                let sort = self.settings.sort_mut(table);
                sort.direction = if sort.key == column.id { -sort.direction } else if column.id == "name" { 1 } else { -1 };
                sort.key = column.id.to_owned();
                self.save_settings();
            }
            if column.sortable && response.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
        }
        // Live resize preview.
        if let Some(HeaderGesture::Resize { table: gesture_table, column, width, .. }) = &self.header_gesture
            && *gesture_table == table
        {
            let preview = self.settings.widths_mut(table);
            let previous = preview.get(column).copied();
            if previous != Some(*width) {
                // Apply live so the table re-lays out while dragging; saved on release.
                preview.insert(column.clone(), *width);
            }
        }
        // Reorder drop indicator and drop.
        if let Some(HeaderGesture::Drag { table: gesture_table, column: source }) = self.header_gesture.clone()
            && gesture_table == table
        {
            let released = ui.ctx().input(|input| input.pointer.any_released());
            if let Some(pointer) = pointer
                && let Some((target, cell)) = cells.iter().find(|(_, cell)| cell.x_range().contains(pointer.x))
                && *target != source
            {
                let after = pointer.x >= cell.center().x;
                let line_x = if after { cell.right() - 1.5 } else { cell.left() + 1.5 };
                painter.vline(line_x, cell.y_range(), Stroke::new(3.0, theme.accent));
                if released {
                    let mut order = self.settings.columns(table).clone();
                    if let Some(source_index) = order.iter().position(|id| *id == source) {
                        order.remove(source_index);
                        let mut target_index = order.iter().position(|id| id == target).unwrap_or(order.len());
                        if after {
                            target_index += 1;
                        }
                        order.insert(target_index.min(order.len()), source.clone());
                        self.apply_table_columns(table, order);
                    }
                    self.header_gesture_finished = Some(Instant::now());
                }
            }
            if released {
                self.header_gesture = None;
            } else {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_row(
        &mut self,
        ui: &mut Ui,
        table: Table,
        index: usize,
        rect: Rect,
        row: &RowModel,
        columns: &[(&'static ColumnDef, f32)],
        actions: &mut RowActions,
    ) {
        let theme = self.theme.clone();
        let painter = ui.painter().clone();
        let size = theme.table;
        match row {
            RowModel::Empty(message) => {
                w::hline(&painter, rect.left(), rect.right(), rect.bottom(), theme.border);
                let visible = Rect::from_min_size(rect.min, Vec2::new(ui.clip_rect().width().min(rect.width()), rect.height()));
                if message.is_empty() {
                    let label = "Reading live process data…";
                    let label_width = w::text_width(&painter, label, font(11.0, 400));
                    let start = visible.center().x - (label_width + 25.0) / 2.0;
                    w::spinner(ui, &painter, Pos2::new(start + 7.5, visible.center().y), &theme);
                    w::text(&painter, Pos2::new(start + 25.0, visible.center().y), Align2::LEFT_CENTER, label, font(11.0, 400), theme.muted, f32::INFINITY);
                } else {
                    w::text(&painter, visible.center(), Align2::CENTER_CENTER, message, font(11.0, 400), theme.muted, visible.width());
                }
            }
            RowModel::Group { label, count } => {
                let response = ui.interact(rect, Id::unique(("pulse-group", table.key(), index)), Sense::hover());
                let _ = response;
                painter.rect_filled(rect, 0.0, theme.surface2);
                w::hline(&painter, rect.left(), rect.right(), rect.bottom(), theme.border);
                let title = w::spaced(&painter, Pos2::new(rect.left() + 18.0, rect.center().y), Align2::LEFT_CENTER, label, font(size, 700), theme.text, 0.2, f32::INFINITY);
                w::spaced(&painter, Pos2::new(title.right() + 7.0, rect.center().y), Align2::LEFT_CENTER, count, font(size, 400), theme.muted, 0.2, f32::INFINITY);
            }
            RowModel::Process { process, children, expanded, child, details } => {
                let id = Id::unique(("pulse-row", table.key(), process.pid, *child));
                let response = ui.interact(rect, id, Sense::click());
                let selected = self.selected_pid == Some(process.pid);
                if *child {
                    painter.rect_filled(rect, 0.0, theme.accent_a(0.018));
                }
                if response.hovered() || selected {
                    painter.rect_filled(rect, 0.0, theme.accent_a(0.055));
                }
                if selected {
                    painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(2.0, rect.height())), 0.0, theme.accent);
                }
                w::hline(&painter, rect.left(), rect.right(), rect.bottom(), theme.border);
                let mut x = rect.left();
                let mut toggle_clicked = false;
                for (column_index, (column, width)) in columns.iter().enumerate() {
                    let cell = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(*width, rect.height()));
                    x += width;
                    let pad_left = if column_index == 0 { if *child { 38.0 } else { 18.0 } } else { 13.0 };
                    let inner = Rect::from_min_max(Pos2::new(cell.left() + pad_left, cell.top()), Pos2::new(cell.right() - 13.0, cell.bottom()));
                    let clip = painter.with_clip_rect(cell.intersect(painter.clip_rect()));
                    if column.id == "name" {
                        if *details {
                            self.paint_name_cell(&clip, inner, process, &process.name, None, false, false);
                        } else {
                            let can_expand = *children > 0 && !*child;
                            let toggle = Rect::from_min_size(Pos2::new(inner.left(), inner.center().y - 10.0), Vec2::splat(20.0));
                            if can_expand {
                                let toggle_response = ui.interact(toggle, id.with("toggle"), Sense::click());
                                if toggle_response.hovered() {
                                    clip.rect_filled(toggle, 5.0, theme.surface3);
                                }
                                let color = if *expanded { theme.accent } else if toggle_response.hovered() { theme.text } else { theme.muted };
                                w::chevron(&clip, toggle.center(), 9.0, if *expanded { std::f32::consts::FRAC_PI_2 } else { 0.0 }, color);
                                let label = format!("{} {} child process{}", if *expanded { "Hide" } else { "Show" }, children, if *children == 1 { "" } else { "es" });
                                if toggle_response.on_hover_text(label).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                    toggle_clicked = true;
                                }
                            }
                            let text_left = Rect::from_min_max(Pos2::new(toggle.right() + 10.0, inner.top()), inner.max);
                            let threads = process.threads as u64;
                            let secondary = if *child {
                                format!("{} · child process · {} threads", process.name, threads)
                            } else if *children > 0 {
                                format!("{} processes · {} threads", process.process_count, threads)
                            } else {
                                format!("{} · {} threads", process.name, threads)
                            };
                            let display = friendly_name(&process.name);
                            self.paint_name_cell(&clip, text_left, process, &display, Some(&secondary), true, *child);
                        }
                        continue;
                    }
                    self.paint_process_cell(&clip, inner, column, process);
                }
                if toggle_clicked {
                    actions.toggle = Some(process.pid);
                } else {
                    if response.clicked() {
                        actions.click = Some(process.pid);
                    }
                    if response.double_clicked() {
                        actions.double = Some(process.pid);
                    }
                    if response.secondary_clicked()
                        && let Some(pos) = ui.ctx().input(|input| input.pointer.interact_pos())
                    {
                        actions.context = Some((process.pid, pos));
                    }
                }
            }
            RowModel::History(entry) => {
                let response = ui.interact(rect, Id::unique(("pulse-history", index)), Sense::hover());
                if response.hovered() {
                    painter.rect_filled(rect, 0.0, theme.accent_a(0.055));
                }
                w::hline(&painter, rect.left(), rect.right(), rect.bottom(), theme.border);
                let mut x = rect.left();
                for (column_index, (column, width)) in columns.iter().enumerate() {
                    let cell = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(*width, rect.height()));
                    x += width;
                    let pad_left = if column_index == 0 { 18.0 } else { 13.0 };
                    let inner = Rect::from_min_max(Pos2::new(cell.left() + pad_left, cell.top()), Pos2::new(cell.right() - 13.0, cell.bottom()));
                    let clip = painter.with_clip_rect(cell.intersect(painter.clip_rect()));
                    if column.id == "name" {
                        let icon_size = icon_size(&theme);
                        let icon = Rect::from_min_size(Pos2::new(inner.left(), inner.center().y - icon_size / 2.0), Vec2::splat(icon_size));
                        self.paint_process_icon(&clip, icon, &entry.name, self.process_icons.get(&entry.pid), 1.0);
                        w::text(&clip, Pos2::new(icon.right() + 10.0, inner.center().y), Align2::LEFT_CENTER, &entry.name, font(size, 700), theme.text, inner.right() - icon.right() - 10.0);
                        continue;
                    }
                    let value = match column.id {
                        "cpuSeconds" => format_duration(entry.cpu_seconds),
                        "peakMemory" => format_bytes(entry.peak_memory),
                        "network" => format_bytes(entry.network),
                        "pid" => entry.pid.to_string(),
                        "memory" => format_bytes(entry.memory),
                        "peakGpu" => format!("{}%", to_fixed(entry.peak_gpu, 1)),
                        "disk" => format_bytes(entry.disk),
                        "read" => format_bytes(entry.read),
                        "write" => format_bytes(entry.write),
                        _ => "—".into(),
                    };
                    cell_text(&clip, inner, &value, font(size, 400), theme.text, column.numeric);
                }
            }
        }
    }

    pub fn paint_process_icon(&self, painter: &egui::Painter, rect: Rect, name: &str, texture: Option<&egui::TextureHandle>, scale: f32) {
        let theme = &self.theme;
        let rect = Rect::from_center_size(rect.center(), rect.size() * scale);
        let fill = w::lerp_color(theme.accent_a(0.22), alpha(theme::BLUE, 0.13), 0.5);
        painter.rect(rect, 7.0, w::lerp_color(theme.surface, fill, 1.0), Stroke::new(1.0, theme.accent_a(0.14)), StrokeKind::Inside);
        match texture {
            Some(texture) => w::image_contain(painter, rect.shrink(rect.width() * 0.11), texture),
            None => {
                w::text(painter, rect.center(), Align2::CENTER_CENTER, &process_initial(name), font(10.0, 800), theme.accent, rect.width());
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_name_cell(
        &self,
        painter: &egui::Painter,
        inner: Rect,
        process: &Process,
        title: &str,
        secondary: Option<&str>,
        processes_table: bool,
        child: bool,
    ) {
        let theme = &self.theme;
        let size = theme.table;
        let icon_size = icon_size(theme);
        let icon = Rect::from_min_size(Pos2::new(inner.left(), inner.center().y - icon_size / 2.0), Vec2::splat(icon_size));
        let opacity = if child { 0.9 } else { 1.0 };
        self.paint_process_icon(painter, icon, &process.name, self.process_icons.get(&process.pid), if child { 0.86 } else { 1.0 });
        let left = icon.right() + 10.0;
        let width = inner.right() - left;
        let weight = if processes_table { 680 } else { 580 };
        match secondary {
            Some(secondary) => {
                let line = size * 1.25;
                let top = inner.center().y - line;
                w::text(painter, Pos2::new(left, top), Align2::LEFT_TOP, title, font(size, weight), alpha(theme.text, opacity), width);
                w::text(painter, Pos2::new(left, top + line), Align2::LEFT_TOP, secondary, font(size, 400), alpha(theme.text, 0.65 * opacity), width);
            }
            None => {
                w::text(painter, Pos2::new(left, inner.center().y), Align2::LEFT_CENTER, title, font(size, weight), alpha(theme.text, opacity), width);
            }
        }
    }

    fn paint_process_cell(&self, painter: &egui::Painter, inner: Rect, column: &ColumnDef, process: &Process) {
        let theme = &self.theme;
        let size = theme.table;
        let regular = font(size, 400);
        let numeric_cells = ["pid", "cpu", "gpu", "vram", "memory", "disk", "read", "write", "threads", "handles"];
        let numeric = numeric_cells.contains(&column.id);
        let value = match column.id {
            "pid" => process.pid.to_string(),
            "cpu" => format!("{}%", to_fixed(process.cpu, 1)),
            "gpu" => format!("{}%", to_fixed(process.gpu, 1)),
            "vram" => format_bytes(process.vram),
            "memory" => format_bytes(process.memory),
            "read" => format_rate(process.read),
            "write" => format_rate(process.write),
            "threads" => locale_number(process.threads),
            "handles" => locale_number(process.handles),
            "priority" => format_priority(process.priority.as_deref()),
            "affinity" => self.affinity_text(process.affinity_mask.as_deref()),
            "status" => {
                w::pill(painter, Pos2::new(inner.left(), inner.center().y), "Running", font(size, 400), theme.accent_a(0.09), theme.accent, Vec2::new(7.0, 3.0), inner.width());
                return;
            }
            "disk" | "network" => {
                let (down, up) = if column.id == "disk" {
                    (format_rate(process.read), format_rate(process.write))
                } else {
                    (format_rate(process.network_received), format_rate(process.network_sent))
                };
                io_cell(painter, inner, &down, &up, size);
                return;
            }
            _ => "Normal".into(),
        };
        cell_text(painter, inner, &value, regular, theme.text, numeric || column.numeric);
    }

    pub fn apply_table_columns(&mut self, table: Table, columns: Vec<String>) {
        *self.settings.columns_mut(table) = crate::settings::normalize_table_columns(Some(&columns), table);
        self.save_settings();
        let needs_scheduling = self.settings.columns(table).iter().any(|id| id == "priority" || id == "affinity");
        let page = match table {
            Table::Processes => Page::Processes,
            Table::History => Page::History,
            Table::Details => Page::Details,
        };
        if self.page == page && needs_scheduling {
            self.refresh_snapshot(true, false);
        }
    }

    pub fn reset_table_columns(&mut self, table: Table) {
        self.settings.widths_mut(table).clear();
        let defaults = table.defaults().iter().map(|id| (*id).to_owned()).collect();
        self.apply_table_columns(table, defaults);
    }
}

pub fn icon_size(theme: &Theme) -> f32 {
    (theme.table + 12.0).clamp(25.0, 68.0)
}

fn cell_text(painter: &egui::Painter, inner: Rect, value: &str, text_font: egui::FontId, color: Color32, numeric: bool) {
    if numeric {
        w::text(painter, Pos2::new(inner.right(), inner.center().y), Align2::RIGHT_CENTER, value, text_font, color, inner.width());
    } else {
        w::text(painter, Pos2::new(inner.left(), inner.center().y), Align2::LEFT_CENTER, value, text_font, color, inner.width());
    }
}

/// `.io-cell`: stacked download/read and upload/write values with coloured arrows.
fn io_cell(painter: &egui::Painter, inner: Rect, down: &str, up: &str, size: f32) {
    let line = size * 1.25;
    let top = inner.center().y - line;
    for (offset, (arrow, value, color)) in [("↓", down, theme::DOWNLOAD), ("↑", up, theme::UPLOAD)].into_iter().enumerate() {
        let center_y = top + line * offset as f32 + line / 2.0;
        let value_rect = w::text(painter, Pos2::new(inner.right(), center_y), Align2::RIGHT_CENTER, value, font(size, 750), color, inner.width() - 16.0);
        w::text(painter, Pos2::new(value_rect.left() - 5.0, center_y), Align2::RIGHT_CENTER, arrow, font(16.0, 900), color, 16.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::UiSettings;

    #[test]
    fn row_sizes_follow_table_text() {
        let theme = Theme::from_settings(&UiSettings::default());
        assert_eq!(row_height(&theme), 46.0);
        assert_eq!(header_height(&theme), 36.0);
        assert_eq!(icon_size(&theme), 25.0);
    }
}
