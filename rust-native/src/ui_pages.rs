//! Users, Services and Settings pages.

use eframe::egui::{self, Align2, Color32, CursorIcon, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use crate::app::{PAGE_SIZE, PulseApp};
use crate::model::process_initial;
use crate::settings::FONT_STEPS;
use crate::theme::{self, Theme, alpha, font, hex, mono};
use crate::ui_tables::{pagination, panel, title_row};
use crate::widgets::{self as w, FieldStyle, Kind};

const BACKGROUND_PRESETS: [(&str, &str); 5] =
    [("#090b0e", "Graphite"), ("#07111b", "Midnight"), ("#0d0a16", "Plum"), ("#07130f", "Forest"), ("#15100a", "Umber")];
const ACCENT_PRESETS: [(&str, &str); 4] = [("#6fe4b5", "Mint"), ("#5db5ff", "Blue"), ("#b69cff", "Violet"), ("#ff9e78", "Coral")];

/// One `.setting-row` control.
enum Control {
    Theme,
    Colour { background: bool },
    Select { key: &'static str, options: Vec<(String, String)>, current: String, enabled: bool },
    Switch { key: &'static str, on: bool, enabled: bool },
    Button { key: &'static str, label: &'static str, primary: bool },
}

struct Row {
    title: &'static str,
    description: String,
    control: Control,
}

struct Card {
    title: &'static str,
    description: &'static str,
    rows: Vec<Row>,
    footnote: Option<&'static str>,
}

enum Action {
    Theme(String),
    Background(String, bool),
    Accent(String, bool),
    BackgroundHex,
    AccentHex,
    Select(&'static str, String),
    Switch(&'static str, bool),
    Button(&'static str),
}

fn size_options() -> Vec<(String, String)> {
    FONT_STEPS.iter().map(|value| ((*value).to_owned(), format!("{value} px"))).collect()
}

fn owned(options: &[(&str, &str)]) -> Vec<(String, String)> {
    options.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect()
}

/// `.status-pill`; `good` uses the accent colours.
pub fn status_pill(painter: &egui::Painter, theme: &Theme, left_center: Pos2, label: &str, good: bool, size: f32, max_width: f32) -> Rect {
    let (fill, color) = if good { (theme.accent_a(0.09), theme.accent) } else { (theme.surface3, theme.muted) };
    w::pill(painter, left_center, label, font(size, 400), fill, color, Vec2::new(7.0, 3.0), max_width)
}

impl PulseApp {
    // -- Users -------------------------------------------------------------------

    pub fn users_page(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let width = ui.available_width();
        let message = match &self.users {
            _ if self.users_loading => Some(("Loading active Windows accounts…", true)),
            None => Some(("Open this page to load signed-in users", false)),
            Some(users) if users.is_empty() => Some(("No interactive user sessions were found.", false)),
            Some(_) => None,
        };
        if let Some((text, spinner)) = message {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 150.0), Sense::hover());
            let painter = ui.painter();
            let label_width = w::text_width(painter, text, font(11.0, 400));
            let total = label_width + if spinner { 25.0 } else { 0.0 };
            let start = rect.center().x - total / 2.0;
            if spinner {
                w::spinner(ui, painter, Pos2::new(start + 7.5, rect.center().y), &theme);
            }
            w::text(painter, Pos2::new(start + total - label_width, rect.center().y), Align2::LEFT_CENTER, text, font(11.0, 400), theme.muted, f32::INFINITY);
            return;
        }
        let users = self.users.clone().unwrap_or_default();
        let columns = (((width + 12.0) / (280.0 + 12.0)).floor() as usize).max(1);
        let card_width = (width - 12.0 * (columns as f32 - 1.0)) / columns as f32;
        let card_height = 19.0 * 2.0 + (12.0_f32 * 1.25 + 9.0 * 1.25 + 8.0 + 8.0 * 1.25 + 6.0).max(42.0);
        let rows = users.len().div_ceil(columns);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, rows as f32 * card_height + (rows as f32 - 1.0).max(0.0) * 12.0), Sense::hover());
        let painter = ui.painter().clone();
        for (index, user) in users.iter().enumerate() {
            let card = Rect::from_min_size(
                Pos2::new(rect.left() + (index % columns) as f32 * (card_width + 12.0), rect.top() + (index / columns) as f32 * (card_height + 12.0)),
                Vec2::new(card_width, card_height),
            );
            w::boxed(&painter, card, 11.0, theme.surface, theme.border);
            let avatar = Rect::from_min_size(Pos2::new(card.left() + 19.0, card.center().y - 21.0), Vec2::splat(42.0));
            match self.file_icons.get(&user.image_path).filter(|_| !user.image_path.is_empty()) {
                Some(texture) => w::image_cover(&painter, avatar, texture, true),
                None => {
                    let clip = painter.with_clip_rect(avatar);
                    w::diagonal_gradient(&clip, avatar, theme.accent, theme::BLUE);
                    // Round the gradient square into a circle by masking the corners.
                    painter.circle_stroke(avatar.center(), 21.0 + 6.0, Stroke::new(12.0, theme.surface));
                    w::text(&painter, avatar.center(), Align2::CENTER_CENTER, &process_initial(&user.name), font(12.0, 700), Color32::from_rgb(0x0d, 0x18, 0x15), 42.0);
                }
            }
            let left = avatar.right() + 13.0;
            let text_width = card.right() - 19.0 - left;
            let block = 12.0 * 1.25 + 4.0 + 9.0 * 1.25 + 4.0 + 8.0 * 1.25 + 6.0;
            let mut y = card.center().y - block / 2.0;
            let title = if user.full_name.is_empty() { &user.name } else { &user.full_name };
            w::text(&painter, Pos2::new(left, y), Align2::LEFT_TOP, title, font(12.0, 700), theme.text, text_width);
            y += 12.0 * 1.25 + 4.0;
            w::text(&painter, Pos2::new(left, y), Align2::LEFT_TOP, &format!("{}\\{} · {}", user.domain, user.name, user.kind), font(9.0, 400), theme.muted, text_width);
            y += 9.0 * 1.25 + 4.0;
            status_pill(&painter, &theme, Pos2::new(left, y + (8.0 * 1.25 + 6.0) / 2.0), &user.status, true, 8.0, text_width);
        }
    }

    // -- Services ----------------------------------------------------------------

    pub fn services_page(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let width = ui.available_width();
        let filtered = self.filtered_services();
        let visible: Vec<_> = filtered.iter().take(self.service_limit).cloned().collect();
        let table_size = theme.table;
        let header_height = (table_size * 2.0 + 12.0).round();
        let row_height = (table_size * 3.0 + 10.0).round();
        let empty = self.services_loading || !self.services_loaded;
        let body = if empty { 150.0_f32.max(row_height) } else { visible.len() as f32 * row_height };
        let table_max = (self.viewport_height(ui) - 319.0).max(120.0);
        let table_height = (header_height + body).min(table_max) + 1.0;
        let has_more = visible.len() < filtered.len();
        let pagination_height = if has_more { (w::button_height(theme.overall) + 16.0).max(52.0) } else { 52.0 };
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 71.0 + table_height + pagination_height), Sense::hover());
        let painter = ui.painter().clone();
        panel(&painter, &theme, rect);
        let tools = title_row(&painter, &theme, rect, "Windows services", "Inspect and control registered background services");
        // Panel actions: legend + Open Windows Services.
        let label = "Open Windows Services";
        let bw = w::button_width(&painter, label, theme.overall);
        let button = Rect::from_min_size(Pos2::new(tools.right() - bw, tools.center().y - w::button_height(theme.overall) / 2.0), Vec2::new(bw, w::button_height(theme.overall)));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(button));
        if w::button(&mut child, &theme, label, Kind::Secondary, true).clicked() {
            self.backend.spawn(|_| crate::app::Event::TaskRun(crate::backend::run_task("services.msc", false).map(|_| ())));
        }
        let mut x = button.left() - 16.0;
        for (label, color) in [("Stopped", theme.muted2), ("Running", theme.accent)].iter() {
            let text_rect = w::text(&painter, Pos2::new(x, tools.center().y), Align2::RIGHT_CENTER, label, font(9.0, 400), theme.muted, 100.0);
            painter.circle_filled(Pos2::new(text_rect.left() - 5.0 - 3.0, tools.center().y), 3.0, *color);
            x = text_rect.left() - 5.0 - 6.0 - 14.0;
        }

        // Table.
        let table = Rect::from_min_size(Pos2::new(rect.left() + 1.0, rect.top() + 72.0), Vec2::new(rect.width() - 2.0, table_height - 1.0));
        let total = table.width();
        let fractions = [0.31, 0.08, 0.1525, 0.1525, 0.1525, 0.1525];
        let headers = ["NAME", "DISPLAY NAME", "STATUS", "STARTUP TYPE", "PID", "ACCOUNT"];
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(table));
        child.set_clip_rect(table.intersect(ui.clip_rect()));
        let header = Rect::from_min_size(table.min, Vec2::new(total, header_height));
        painter.rect_filled(header, 0.0, theme.surface2);
        w::hline(&painter, header.left(), header.right(), header.bottom(), theme.border);
        let mut hx = header.left();
        for (index, label) in headers.iter().enumerate() {
            let width = total * fractions[index];
            let pad = if index == 0 { 18.0 } else { 13.0 };
            w::spaced(&painter, Pos2::new(hx + pad, header.center().y), Align2::LEFT_CENTER, label, font(table_size, 650), theme.muted, 0.55, width - pad - 13.0);
            hx += width;
        }
        let body_rect = Rect::from_min_max(Pos2::new(table.left(), header.bottom() + 1.0), table.max);
        let mut body_ui = child.new_child(egui::UiBuilder::new().max_rect(body_rect));
        let mut control = None;
        egui::ScrollArea::vertical().id_salt("pulse-services").max_height(body_rect.height()).auto_shrink([false, false]).show(&mut body_ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            if empty {
                let (area, _) = ui.allocate_exact_size(Vec2::new(total, 150.0_f32.max(row_height)), Sense::hover());
                let painter = ui.painter();
                w::hline(painter, area.left(), area.right(), area.bottom(), theme.border);
                if self.services_loading {
                    let text = "Reading Windows services…";
                    let label_width = w::text_width(painter, text, font(11.0, 400));
                    let start = area.center().x - (label_width + 25.0) / 2.0;
                    w::spinner(ui, painter, Pos2::new(start + 7.5, area.center().y), &theme);
                    w::text(painter, Pos2::new(start + 25.0, area.center().y), Align2::LEFT_CENTER, text, font(11.0, 400), theme.muted, f32::INFINITY);
                } else {
                    w::text(painter, area.center(), Align2::CENTER_CENTER, "Open this page to load services", font(11.0, 400), theme.muted, area.width());
                }
                return;
            }
            for service in &visible {
                let (row, response) = ui.allocate_exact_size(Vec2::new(total, row_height), Sense::click());
                if !ui.is_rect_visible(row) {
                    continue;
                }
                let painter = ui.painter();
                if response.hovered() {
                    painter.rect_filled(row, 0.0, theme.accent_a(0.055));
                }
                w::hline(painter, row.left(), row.right(), row.bottom(), theme.border);
                let mut x = row.left();
                let cell_font = font(table_size, 400);
                let pid = if service.pid > 0 { service.pid.to_string() } else { "—".into() };
                let account = if service.account.is_empty() { "—".to_owned() } else { service.account.clone() };
                let values = [service.name.clone(), service.display_name.clone(), String::new(), service.start_type.clone(), pid, account];
                for (index, value) in values.iter().enumerate() {
                    let width = total * fractions[index];
                    let pad = if index == 0 { 18.0 } else { 13.0 };
                    let inner_width = width - pad - 13.0;
                    let pos = Pos2::new(x + pad, row.center().y);
                    if index == 2 {
                        status_pill(painter, &theme, pos, &service.status, service.status == "Running", table_size, inner_width);
                    } else {
                        let painted = w::text(painter, pos, Align2::LEFT_CENTER, value, cell_font.clone(), theme.text, inner_width);
                        if index == 1 && !service.description.is_empty() {
                            ui.interact(painted, Id::unique(("pulse-service-desc", &service.name)), Sense::hover()).on_hover_text(&service.description);
                        } else if index == 5 && !service.account.is_empty() {
                            ui.interact(painted, Id::unique(("pulse-service-account", &service.name)), Sense::hover()).on_hover_text(&service.account);
                        }
                    }
                    x += width;
                }
                if response.double_clicked() {
                    control = Some((service.name.clone(), if service.status == "Running" { "stop" } else { "start" }));
                }
            }
        });
        if let Some((name, action)) = control {
            self.control_service(name, action);
        }
        let bar = Rect::from_min_size(Pos2::new(rect.left(), rect.top() + 71.0 + table_height), Vec2::new(rect.width(), pagination_height));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bar));
        let label = format!("Showing {} of {} services", visible.len(), filtered.len());
        if pagination(&mut child, &theme, bar.width(), &label, &[("Show 20 more", has_more)]) == Some(0) {
            self.service_limit = self.service_limit.saturating_add(PAGE_SIZE);
        }
    }

    // -- Settings ----------------------------------------------------------------

    fn driver_status_label(&self) -> String {
        let driver = &self.network_driver;
        if driver.running {
            format!("Active · WinDivert {}", if driver.version.is_empty() { "2.2.2" } else { &driver.version })
        } else if driver.package_ready {
            "Ready · signed WinDivert 2.2.2".into()
        } else if driver.package_present {
            format!("Package signature: {}", driver.signature)
        } else {
            "WinDivert package not included".into()
        }
    }

    fn task_manager_text(&self) -> String {
        if let Some(busy) = &self.task_manager_busy {
            return busy.clone();
        }
        let status = &self.task_manager;
        if status.conflict || !status.available {
            status.message.clone()
        } else if status.enabled {
            "Ctrl+Shift+Esc and Windows Task Manager launch actions now open SiR Task Manager.".into()
        } else {
            "Use SiR Task Manager for Task Manager shortcuts and launch actions. Administrator approval is required.".into()
        }
    }

    fn settings_cards(&self) -> Vec<Card> {
        let s = &self.settings;
        let b = &self.behavior;
        let tm = &self.task_manager;
        let network_status = if s.network_tools_enabled {
            if self.network_driver.running { "On · WinDivert active" } else { "On · monitoring only" }
        } else {
            "Off — no connection scanning"
        };
        let select = |key, options: Vec<(String, String)>, current: &str| Control::Select { key, options, current: current.to_owned(), enabled: true };
        let switch = |key, on| Control::Switch { key, on, enabled: true };
        vec![
            Card {
                title: "Appearance",
                description: "Choose how SiR Task Manager looks on this PC.",
                rows: vec![
                    Row { title: "App theme", description: "Switch between a dark or light workspace".into(), control: Control::Theme },
                    Row { title: "Background colour", description: "Choose a preset or enter any six-digit hex colour".into(), control: Control::Colour { background: true } },
                    Row { title: "Accent colour", description: "Used for charts and selected controls".into(), control: Control::Colour { background: false } },
                    Row { title: "Overall font size", description: "Adjust text throughout the interface".into(), control: select("fontSize", size_options(), &s.font_size) },
                    Row { title: "Table text", description: "Increase process, service, network, and details rows".into(), control: select("tableTextSize", size_options(), &s.table_text_size) },
                    Row { title: "Navigation text", description: "Increase labels in the sidebar and toolbar".into(), control: select("navigationTextSize", size_options(), &s.navigation_text_size) },
                    Row { title: "Secondary labels", description: "Increase subtitles, metadata, and muted text".into(), control: select("secondaryTextSize", size_options(), &s.secondary_text_size) },
                    Row { title: "Collapse navigation", description: "Use icons only in the left column".into(), control: switch("collapseSidebar", s.sidebar_collapsed) },
                ],
                footnote: None,
            },
            Card {
                title: "Behaviour",
                description: "Control how SiR Task Manager refreshes and stays available.",
                rows: vec![
                    Row {
                        title: "Update speed",
                        description: "How often live information is refreshed".into(),
                        control: select(
                            "refreshSpeed",
                            owned(&[("1000", "Every second"), ("2000", "Every 2 seconds"), ("4000", "Every 4 seconds"), ("0", "Paused")]),
                            &self.interval.to_string(),
                        ),
                    },
                    Row { title: "Always on top", description: "Keep SiR Task Manager above your other windows".into(), control: switch("alwaysOnTop", s.always_on_top) },
                    Row { title: "Confirm before ending tasks", description: "Prevents accidental process termination".into(), control: switch("confirmEnd", s.confirm_end) },
                    Row { title: "Pause while hidden", description: "Stops hardware polling while SiR Task Manager is minimized or in the tray".into(), control: switch("pauseWhenHidden", s.pause_when_hidden) },
                    Row { title: "Minimize to tray", description: "Keep SiR Task Manager running quietly in the notification area".into(), control: switch("minimizeToTray", b.minimize_to_tray) },
                ],
                footnote: None,
            },
            Card {
                title: "Windows & startup",
                description: "Choose when and how SiR Task Manager starts.",
                rows: vec![
                    Row { title: "Start with Windows", description: "Launch SiR Task Manager after you sign in".into(), control: switch("startWithWindows", b.start_with_windows) },
                    Row { title: "Start minimized", description: "Open SiR Task Manager quietly when Windows starts".into(), control: switch("startMinimized", b.start_minimized) },
                    Row {
                        title: "Replace Windows Task Manager",
                        description: self.task_manager_text(),
                        control: Control::Switch {
                            key: "replaceTaskManager",
                            on: tm.enabled,
                            enabled: self.task_manager_busy.is_none() && !tm.conflict && (tm.available || tm.enabled),
                        },
                    },
                    Row { title: "Automatically check for updates", description: "Check for new SiR Task Manager versions when the app starts".into(), control: switch("autoCheckUpdates", b.auto_check_updates) },
                    Row { title: "Updates", description: self.update_status_text(), control: Control::Button { key: "checkUpdates", label: self.update_button_label(), primary: self.update_info.is_some() && self.update_progress.is_none() } },
                ],
                footnote: None,
            },
            Card {
                title: "Network Control",
                description: "Optional connection inspection and application network policies.",
                rows: vec![
                    Row {
                        title: "Enable Network Control",
                        description: network_status.into(),
                        control: Control::Switch { key: "networkToolsEnabled", on: s.network_tools_enabled, enabled: !self.network_toggle_busy },
                    },
                    Row { title: "WinDivert packet engine", description: self.driver_status_label(), control: Control::Button { key: "manageNetworkDriver", label: "Packet engine", primary: false } },
                    Row {
                        title: "Start packet engine with SiR Task Manager",
                        description: "Start WinDivert when SiR Task Manager opens; administrator approval may be required".into(),
                        control: Control::Switch { key: "networkStartEngineOnLaunch", on: s.network_start_engine_on_launch, enabled: s.network_tools_enabled },
                    },
                    Row {
                        title: "Queue profile",
                        description: "Balance latency, throughput, and buffering for capped applications".into(),
                        control: select(
                            "networkAqmProfile",
                            owned(&[("latency", "Low latency"), ("balanced", "Balanced"), ("throughput", "Maximum throughput")]),
                            &s.network_aqm_profile,
                        ),
                    },
                    Row {
                        title: "Connection refresh",
                        description: "How often endpoints and packet-engine statistics are refreshed".into(),
                        control: select(
                            "networkRefreshInterval",
                            owned(&[("1000", "Every second"), ("2500", "Every 2.5 seconds"), ("5000", "Every 5 seconds")]),
                            &s.network_refresh_interval.to_string(),
                        ),
                    },
                ],
                footnote: Some(
                    "Bandwidth-only policy changes are sent directly to the running packet engine without another administrator prompt. Firewall blocking or Windows QoS changes still require Windows approval.",
                ),
            },
        ]
    }

    /// Width the control of a row takes on the right.
    fn control_size(&self, painter: &egui::Painter, control: &Control) -> Vec2 {
        let theme = &self.theme;
        let f = theme.overall;
        match control {
            Control::Theme => {
                let width: f32 = ["Dark", "Light"].iter().map(|l| w::text_width(painter, l, font(9.0, 400)) + 22.0).sum::<f32>() + 4.0;
                Vec2::new(width, 9.0 * 1.25 + 14.0)
            }
            Control::Colour { .. } => {
                let presets = if matches!(control, Control::Colour { background: true }) { 5.0 } else { 4.0 };
                let swatches: f32 = presets * 22.0 + (presets - 1.0) * 9.0 + 4.0;
                let hex = 29.0 + 6.0 + 82.0_f32.max(w::text_width(painter, "#FFFFFF", mono(f)) + 18.0) + 6.0 + w::text_width(painter, "Apply", font(9.0, 400)) + 22.0;
                Vec2::new(swatches.max(hex), 26.0 + 10.0 + 34.0_f32.max(f * 1.25 + 4.0))
            }
            Control::Select { options, .. } => {
                let widest = options.iter().map(|(_, label)| w::text_width(painter, label, font(f, 400))).fold(0.0, f32::max);
                Vec2::new(widest + 16.0 + 22.0, 34.0_f32.max(f * 1.25 + 12.0))
            }
            Control::Switch { .. } => Vec2::new(34.0, 18.0),
            Control::Button { label, primary, .. } => {
                if self.narrow() && !*primary { Vec2::ZERO } else { Vec2::new(w::button_width(painter, label, f), w::button_height(f)) }
            }
        }
    }

    fn row_height(&self, painter: &egui::Painter, row: &Row, width: f32) -> f32 {
        let theme = &self.theme;
        let control = self.control_size(painter, &row.control);
        let text_width = (width - control.x - 20.0).max(40.0);
        let title = w::wrapped_height(painter, row.title, font(theme.overall, 700), text_width, theme.overall * 1.25);
        let description = w::wrapped_height(painter, &row.description, font(theme.secondary, 400), text_width, theme.secondary * 1.25);
        let content = (title + 3.0 + description).max(control.y);
        let padding = if matches!(row.control, Control::Colour { .. }) { 10.0 } else { 4.2 };
        (content + padding * 2.0).max(61.0_f32.max(theme.overall * 3.0 + 14.0))
    }

    fn card_height(&self, painter: &egui::Painter, card: &Card, width: f32) -> f32 {
        let theme = &self.theme;
        let inner = width - 40.0;
        let f = theme.overall;
        let mut height = 20.0 + w::wrapped_height(painter, card.title, font(f, 700), inner, f * 1.25) + 3.0;
        height += w::wrapped_height(painter, card.description, font(f, 400), inner, f * 1.25) + 17.0;
        for row in &card.rows {
            height += 1.0 + self.row_height(painter, row, inner);
        }
        if let Some(note) = card.footnote {
            height += 12.0 + w::wrapped_height(painter, note, font(f, 400), inner, f * 1.25) + 17.0;
        }
        height + 20.0
    }

    pub fn settings_page(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let width = ui.available_width();
        let painter = ui.painter().clone();
        let cards = self.settings_cards();
        let columns = if self.narrow() { 1 } else { 2 };
        let card_width = if columns == 2 { (width - 13.0) / 2.0 } else { width };
        let heights: Vec<f32> = cards.iter().map(|card| self.card_height(&painter, card, card_width)).collect();
        let mut row_heights = Vec::new();
        for chunk in heights.chunks(columns) {
            row_heights.push(chunk.iter().copied().fold(0.0, f32::max));
        }
        let about_height = 20.0 * 2.0 + (13.0_f32 * 1.25 + 4.0 + 9.0 * 1.25).max(44.0);
        let total: f32 = row_heights.iter().sum::<f32>() + 13.0 * row_heights.len() as f32 + about_height;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, total), Sense::hover());
        let mut actions = Vec::new();
        let mut y = rect.top();
        for (row_index, chunk) in cards.iter().enumerate().collect::<Vec<_>>().chunks(columns).enumerate() {
            for (column, (_, card)) in chunk.iter().enumerate() {
                let card_rect = Rect::from_min_size(Pos2::new(rect.left() + column as f32 * (card_width + 13.0), y), Vec2::new(card_width, row_heights[row_index]));
                self.settings_card(ui, &theme, card_rect, card, &mut actions);
            }
            y += row_heights[row_index] + 13.0;
        }
        // About card.
        let about = Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(width, about_height));
        w::boxed(&painter, about, 11.0, theme.surface, theme.border);
        let mark = Rect::from_min_size(Pos2::new(about.left() + 20.0, about.center().y - 22.0), Vec2::splat(44.0));
        if let Some(texture) = &self.brand_icon {
            w::image_contain(&painter, mark, texture);
        }
        let pill_label = if self.update_info.is_some() { "Update available" } else { "Up to date" };
        let pill_width = w::pill_width(&painter, pill_label, font(8.0, 400), 7.0);
        status_pill(&painter, &theme, Pos2::new(about.right() - 20.0 - pill_width, about.center().y), pill_label, self.update_info.is_none(), 8.0, pill_width + 2.0);
        let left = mark.right() + 14.0;
        let text_width = about.right() - 20.0 - pill_width - 14.0 - left;
        let top = about.center().y - (13.0 * 1.25 + 4.0 + 9.0 * 1.25) / 2.0;
        let title = w::text(&painter, Pos2::new(left, top), Align2::LEFT_TOP, "SiR Task Manager ", font(13.0, 700), theme.text, text_width);
        let version = format!("Version {}", self.version);
        w::pill(&painter, Pos2::new(title.right(), title.center().y), &version, font(8.0, 400), theme.surface3, theme.muted, Vec2::new(6.0, 3.0), text_width);
        w::text(&painter, Pos2::new(left, top + 13.0 * 1.25 + 4.0), Align2::LEFT_TOP, "A focused Windows system monitor built for clarity, speed, and control.", font(9.0, 400), theme.muted, text_width);
        self.apply_settings_actions(actions);
    }

    fn settings_card(&mut self, ui: &mut Ui, theme: &Theme, rect: Rect, card: &Card, actions: &mut Vec<Action>) {
        let painter = ui.painter().clone();
        w::boxed(&painter, rect, 11.0, theme.surface, theme.border);
        let inner_left = rect.left() + 20.0;
        let inner = rect.width() - 40.0;
        let f = theme.overall;
        let mut y = rect.top() + 20.0;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(Pos2::new(inner_left, y), Vec2::new(inner, rect.height()))));
        let title = w::paragraph(&mut child, card.title, font(f, 700), theme.text, inner, f * 1.25);
        y = title.bottom() + 3.0;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(Pos2::new(inner_left, y), Vec2::new(inner, rect.height()))));
        let description = w::paragraph(&mut child, card.description, font(f, 400), theme.muted, inner, f * 1.25);
        y = description.bottom() + 17.0;
        for row in &card.rows {
            let height = self.row_height(&painter, row, inner);
            let row_rect = Rect::from_min_size(Pos2::new(inner_left, y + 1.0), Vec2::new(inner, height));
            w::hline(&painter, row_rect.left(), row_rect.right(), y + 0.5, theme.border);
            self.setting_row(ui, theme, row_rect, row, actions);
            y += 1.0 + height;
        }
        if let Some(note) = card.footnote {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(Pos2::new(inner_left, y + 12.0), Vec2::new(inner, rect.height()))));
            w::paragraph(&mut child, note, font(f, 400), theme.muted, inner, f * 1.25);
        }
    }

    fn setting_row(&mut self, ui: &mut Ui, theme: &Theme, rect: Rect, row: &Row, actions: &mut Vec<Action>) {
        let painter = ui.painter().clone();
        let control_size = self.control_size(&painter, &row.control);
        let text_width = (rect.width() - control_size.x - 20.0).max(40.0);
        let title_height = w::wrapped_height(&painter, row.title, font(theme.overall, 700), text_width, theme.overall * 1.25);
        let description_height = w::wrapped_height(&painter, &row.description, font(theme.secondary, 400), text_width, theme.secondary * 1.25);
        let block = title_height + 3.0 + description_height;
        let top = rect.center().y - block / 2.0;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(Pos2::new(rect.left(), top), Vec2::new(text_width, block))));
        child.spacing_mut().item_spacing.y = 3.0;
        w::paragraph(&mut child, row.title, font(theme.overall, 700), theme.text, text_width, theme.overall * 1.25);
        w::paragraph(&mut child, &row.description, font(theme.secondary, 400), theme.muted, text_width, theme.secondary * 1.25);
        let control = Rect::from_min_size(Pos2::new(rect.right() - control_size.x, rect.center().y - control_size.y / 2.0), control_size);
        // The whole `<label class="setting-row">` toggles its switch.
        let label_click = matches!(row.control, Control::Switch { enabled: true, .. })
            && ui.interact(rect, Id::unique(("pulse-setting-row", row.title)), Sense::click()).clicked();
        match &row.control {
            Control::Theme => {
                let mut x = control.left();
                for (key, label) in [("dark", "Dark"), ("light", "Light")] {
                    let bw = w::text_width(&painter, label, font(9.0, 400)) + 22.0;
                    let button = Rect::from_min_size(Pos2::new(x, control.top()), Vec2::new(bw, control.height()));
                    let active = self.settings.theme == key;
                    let response = ui.interact(button, Id::unique(("pulse-theme", key)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    painter.rect(button, 6.0, theme.surface2, Stroke::new(1.0, if active { theme.accent } else { theme.border }), StrokeKind::Inside);
                    w::text(&painter, button.center(), Align2::CENTER_CENTER, label, font(9.0, 400), if active { theme.accent } else { theme.text }, bw);
                    if response.clicked() {
                        actions.push(Action::Theme(key.to_owned()));
                    }
                    x += bw + 4.0;
                }
            }
            Control::Colour { background } => self.colour_control(ui, theme, control, *background, actions),
            Control::Select { key, options, current, enabled } => {
                let style = FieldStyle { fill: theme.surface2, border: theme.border, radius: 6.0, padding: 8.0, font_size: theme.overall };
                let refs: Vec<(&str, &str)> = options.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
                if let Some(value) = w::select(ui, theme, *key, control, style, &refs, current, *enabled) {
                    actions.push(Action::Select(key, value));
                }
            }
            Control::Switch { key, on, enabled } => {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(control));
                if w::switch(&mut child, theme, Id::unique(("pulse-switch", *key)), *on, *enabled).clicked() || label_click {
                    actions.push(Action::Switch(key, !*on));
                }
            }
            Control::Button { key, label, primary } => {
                if !self.narrow() || *primary {
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(control));
                    let kind = if *primary { Kind::Primary } else { Kind::Secondary };
                    let enabled = !(*key == "checkUpdates" && self.update_progress.is_some());
                    if w::button(&mut child, theme, label, kind, enabled).clicked() {
                        actions.push(Action::Button(key));
                    }
                }
            }
        }
    }

    fn colour_control(&mut self, ui: &mut Ui, theme: &Theme, rect: Rect, background: bool, actions: &mut Vec<Action>) {
        let painter = ui.painter().clone();
        let presets: &[(&str, &str)] = if background { &BACKGROUND_PRESETS } else { &ACCENT_PRESETS };
        let current = if background { self.settings.background_color.clone() } else { self.settings.accent.clone() };
        let swatch_count = presets.len() as f32;
        let swatches_width = swatch_count * 22.0 + (swatch_count - 1.0) * 9.0;
        let mut x = rect.right() - 2.0 - swatches_width;
        let swatch_y = rect.top() + 2.0 + 11.0;
        for (value, name) in presets {
            let center = Pos2::new(x + 11.0, swatch_y);
            let active = current.eq_ignore_ascii_case(value);
            let response = ui
                .interact(Rect::from_center_size(center, Vec2::splat(22.0)), Id::unique(("pulse-swatch", background, *value)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(*name);
            let scale = if active { 1.08 } else { 1.0 };
            let radius = 11.0 * scale;
            painter.circle_filled(center, radius, hex(value));
            painter.circle_stroke(center, radius - 1.5, Stroke::new(3.0, theme.surface));
            if active {
                painter.circle_stroke(center, radius + 3.0, Stroke::new(2.0, theme.accent));
            } else {
                painter.circle_stroke(center, radius + 0.5, Stroke::new(1.0, theme.border_strong));
            }
            if response.clicked() {
                actions.push(if background { Action::Background((*value).to_owned(), true) } else { Action::Accent((*value).to_owned(), true) });
            }
            x += 22.0 + 9.0;
        }
        // Hex row: colour picker, text field, Apply.
        let row_top = rect.top() + 26.0 + 10.0;
        let row_height = rect.bottom() - row_top;
        let apply_width = w::text_width(&painter, "Apply", font(9.0, 400)) + 22.0;
        let apply = Rect::from_min_size(Pos2::new(rect.right() - apply_width, row_top + (row_height - 29.0) / 2.0), Vec2::new(apply_width, 29.0));
        let field_width = 82.0_f32.max(w::text_width(&painter, "#FFFFFF", mono(theme.overall)) + 18.0);
        let field = Rect::from_min_size(Pos2::new(apply.left() - 6.0 - field_width, row_top), Vec2::new(field_width, row_height));
        let picker = Rect::from_min_size(Pos2::new(field.left() - 6.0 - 29.0, row_top), Vec2::new(29.0, row_height));
        // Native `<input type="color">`.
        let picker_response = ui.interact(picker, Id::unique(("pulse-colour-picker", background)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        painter.rect(picker, 7.0, theme.surface2, Stroke::new(1.0, theme.border_strong), StrokeKind::Inside);
        painter.rect_filled(picker.shrink(3.0), 4.0, hex(&current));
        let popup_id = Id::unique(("pulse-colour-popup", background));
        let mut picked = hex(&current);
        let mut changed = false;
        egui::Popup::from_response(&picker_response)
            .id(popup_id)
            .open_memory(if picker_response.clicked() { Some(egui::SetOpenCommand::Toggle) } else { None })
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                changed = egui::color_picker::color_picker_color32(ui, &mut picked, egui::color_picker::Alpha::Opaque);
            });
        if changed {
            let value = format!("#{:02x}{:02x}{:02x}", picked.r(), picked.g(), picked.b());
            actions.push(if background { Action::Background(value, true) } else { Action::Accent(value, true) });
        }
        // Hex text input.
        let style = FieldStyle { fill: theme.surface2, border: theme.border, radius: 6.0, padding: 8.0, font_size: theme.overall };
        let mut text = if background { self.background_hex.clone() } else { self.accent_hex.clone() };
        let response = w::text_input(ui, theme, Id::unique(("pulse-hex", background)), &mut text, "", field, style, egui::FontId::new(theme.overall, egui::FontFamily::Name("mono".into())), false, true);
        if text.len() > 7 {
            text.truncate(7);
        }
        let upper = text.to_uppercase();
        if background {
            self.background_hex = upper;
        } else {
            self.accent_hex = upper;
        }
        let submitted = response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        // Apply button.
        let apply_response = ui.interact(apply, Id::unique(("pulse-hex-apply", background)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let hovered = apply_response.hovered();
        painter.rect(apply, 6.0, theme.surface2, Stroke::new(1.0, if hovered { theme.accent } else { theme.border_strong }), StrokeKind::Inside);
        w::text(&painter, apply.center(), Align2::CENTER_CENTER, "Apply", font(9.0, 400), if hovered { theme.accent } else { theme.text }, apply.width());
        if apply_response.clicked() || submitted {
            actions.push(if background { Action::BackgroundHex } else { Action::AccentHex });
        }
        let _ = alpha;
    }

    fn apply_settings_actions(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Theme(value) => self.apply_theme(&value),
                Action::Background(value, persist) => {
                    self.apply_background(&value, persist);
                }
                Action::Accent(value, persist) => {
                    self.apply_accent(&value, persist);
                }
                Action::BackgroundHex => {
                    let value = self.background_hex.clone();
                    self.apply_background(&value, true);
                }
                Action::AccentHex => {
                    let value = self.accent_hex.clone();
                    self.apply_accent(&value, true);
                }
                Action::Select(key, value) => match key {
                    "fontSize" => {
                        self.settings.font_size = value;
                        self.save_settings();
                    }
                    "tableTextSize" => {
                        self.settings.table_text_size = value;
                        self.save_settings();
                    }
                    "navigationTextSize" => {
                        self.settings.navigation_text_size = value;
                        self.save_settings();
                    }
                    "secondaryTextSize" => {
                        self.settings.secondary_text_size = value;
                        self.save_settings();
                    }
                    "refreshSpeed" => {
                        self.interval = value.parse().unwrap_or(2000);
                        self.save_settings();
                        self.schedule_refresh();
                    }
                    "networkAqmProfile" => {
                        let label = match value.as_str() {
                            "latency" => "Low latency",
                            "throughput" => "Maximum throughput",
                            _ => "Balanced",
                        }
                        .to_owned();
                        self.set_aqm_profile(value, label);
                    }
                    "networkRefreshInterval" => {
                        self.settings.network_refresh_interval = value.parse().unwrap_or(2500);
                        self.network_last_refresh = None;
                        self.save_settings();
                        if self.page == crate::app::Page::Network {
                            self.load_network(true);
                        }
                    }
                    _ => {}
                },
                Action::Switch(key, on) => match key {
                    "collapseSidebar" => {
                        self.settings.sidebar_collapsed = on;
                        self.save_settings();
                    }
                    "alwaysOnTop" => {
                        self.settings.always_on_top = on;
                        self.save_settings();
                    }
                    "confirmEnd" => {
                        self.settings.confirm_end = on;
                        self.save_settings();
                    }
                    "pauseWhenHidden" => {
                        self.settings.pause_when_hidden = on;
                        self.save_settings();
                    }
                    "minimizeToTray" => self.update_behavior(|b| b.minimize_to_tray = on),
                    "startWithWindows" => self.update_behavior(|b| b.start_with_windows = on),
                    "startMinimized" => self.update_behavior(|b| b.start_minimized = on),
                    "autoCheckUpdates" => self.update_behavior(|b| b.auto_check_updates = on),
                    "replaceTaskManager" => self.set_task_manager(on),
                    "networkToolsEnabled" => self.network_toggle(on),
                    "networkStartEngineOnLaunch" => {
                        if on && !self.settings.network_tools_enabled {
                            self.toast("Enable Network Control before enabling packet-engine startup.", true);
                        } else {
                            self.settings.network_start_engine_on_launch = on;
                            self.save_settings();
                            self.toast(if on { "Packet engine will start when SiR Task Manager opens" } else { "Automatic packet-engine startup disabled" }, false);
                        }
                    }
                    _ => {}
                },
                Action::Button(key) => match key {
                    "checkUpdates" => self.check_updates(),
                    "manageNetworkDriver" => self.open_driver_prompt(),
                    _ => {}
                },
            }
        }
    }
}
