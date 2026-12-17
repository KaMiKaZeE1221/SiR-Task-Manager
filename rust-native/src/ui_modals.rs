//! Floating layers: process context menu, column manager and the modal dialogs.

use eframe::egui::{self, Align2, Color32, CursorIcon, Id, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use crate::app::{Confirm, PulseApp};
use crate::model::friendly_name;
use crate::settings::Table;
use crate::theme::{self, Theme, alpha, font};
use crate::widgets::{self as w, FieldStyle, Kind};

const BACKDROP: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 161);

/// What the shared modal chrome reports back.
struct ModalResult {
    close: bool,
}

/// Paint the backdrop and a centred `.modal` card and run `body` inside it.
fn modal(ctx: &egui::Context, theme: &Theme, id: &str, width: f32, body: impl FnOnce(&mut Ui)) -> ModalResult {
    let screen = ctx.content_rect();
    let mut close = false;
    egui::Area::new(Id::unique(("pulse-modal-backdrop", id))).order(Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
        let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click());
        ui.painter().rect_filled(rect, 0.0, BACKDROP);
    });
    let width = width.min(screen.width() - 40.0);
    let max_height = screen.height() - 32.0;
    let area = egui::Area::new(Id::unique(("pulse-modal", id)))
        .order(Order::Foreground)
        .pivot(Align2::CENTER_CENTER)
        .fixed_pos(screen.center())
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme.surface)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(14)
                .inner_margin(25)
                .shadow(egui::epaint::Shadow { offset: [0, 24], blur: 70, spread: 0, color: theme.shadow_color() })
                .show(ui, |ui| {
                    ui.set_width(width - 50.0);
                    egui::ScrollArea::vertical().id_salt(("pulse-modal-scroll", id)).max_height(max_height - 50.0).min_scrolled_height(max_height - 50.0).show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        ui.set_width(width - 50.0);
                        body(ui);
                    });
                });
        });
    // `.modal-close` in the top-right corner.
    let card = area.response.rect;
    let close_rect = Rect::from_min_size(Pos2::new(card.right() - 12.0 - 22.0, card.top() + 10.0), Vec2::new(22.0, 26.0));
    egui::Area::new(Id::unique(("pulse-modal-close", id))).order(Order::Tooltip).fixed_pos(close_rect.min).show(ctx, |ui| {
        let (rect, response) = ui.allocate_exact_size(close_rect.size(), Sense::click());
        let color = if response.hovered() { theme.text } else { theme.muted };
        w::text(ui.painter(), rect.center(), Align2::CENTER_CENTER, "×", font(20.0, 400), color, 30.0);
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            close = true;
        }
    });
    ModalResult { close }
}

fn modal_icon(ui: &mut Ui, theme: &Theme, glyph: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::hover());
    ui.painter().rect_filled(rect, 10.0, theme.accent_a(0.12));
    if !w::paint_glyph(ui.painter(), rect.center(), 20.0, theme.accent, glyph) {
        w::text(ui.painter(), rect.center(), Align2::CENTER_CENTER, glyph, font(20.0, 400), theme.accent, 38.0);
    }
}

fn modal_title(ui: &mut Ui, theme: &Theme, title: &str, size: f32) {
    ui.add_space(14.0);
    let width = ui.available_width();
    w::paragraph(ui, title, font(size, 700), theme.text, width, size * 1.25);
    ui.add_space(5.0);
}

fn modal_text(ui: &mut Ui, theme: &Theme, text: &str) {
    let width = ui.available_width();
    w::paragraph(ui, text, font(theme.overall, 400), theme.muted, width, theme.overall * 1.25);
    ui.add_space(18.0);
}

/// `.modal-actions`: right-aligned buttons; returns the index that was clicked.
fn modal_actions(ui: &mut Ui, theme: &Theme, buttons: &[(&str, Kind, bool, bool)], narrow: bool) -> Option<usize> {
    ui.add_space(21.0);
    let width = ui.available_width();
    let height = w::button_height(theme.overall);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter().clone();
    let mut right = rect.right();
    let mut clicked = None;
    for (index, (label, kind, visible, enabled)) in buttons.iter().enumerate().rev() {
        // `.button.secondary` is hidden in windows narrower than 1180px.
        if !visible || (narrow && matches!(kind, Kind::Secondary)) {
            continue;
        }
        let bw = w::button_width(&painter, label, theme.overall);
        let button = Rect::from_min_size(Pos2::new(right - bw, rect.top()), Vec2::new(bw, height));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(button));
        let response = w::button(&mut child, theme, label, *kind, *enabled);
        if !enabled {
            painter.rect_filled(button, 8.0, alpha(theme.surface, 0.45));
        }
        if response.clicked() && *enabled {
            clicked = Some(index);
        }
        right = button.left() - 7.0;
    }
    clicked
}

/// `.process-hero`: avatar, title and subtitle.
fn process_hero(ui: &mut Ui, theme: &Theme, avatar: Option<&egui::TextureHandle>, initial: &str, initial_size: f32, title: &str, subtitle: &str) {
    let width = ui.available_width();
    let f = theme.overall;
    let block = (18.0 * 1.25 + 3.0 + f * 1.25).max(44.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, block), Sense::hover());
    let painter = ui.painter();
    let icon = Rect::from_min_size(Pos2::new(rect.left(), rect.center().y - 22.0), Vec2::splat(44.0));
    painter.rect_filled(icon, 11.0, theme.accent_a(0.13));
    match avatar {
        Some(texture) => w::image_contain(painter, icon, texture),
        None => {
            w::spaced(painter, icon.center(), Align2::CENTER_CENTER, initial, font(initial_size, 700), theme.accent, if initial_size < 12.0 { 0.4 } else { 0.0 }, 44.0);
        }
    }
    let left = icon.right() + 13.0;
    let text_width = rect.right() - left - 24.0;
    let top = rect.center().y - (18.0 * 1.25 + 3.0 + f * 1.25) / 2.0;
    w::text(painter, Pos2::new(left, top), Align2::LEFT_TOP, title, font(18.0, 700), theme.text, text_width);
    w::text(painter, Pos2::new(left, top + 18.0 * 1.25 + 3.0), Align2::LEFT_TOP, subtitle, font(f, 400), theme.muted, text_width);
}

fn field_label(ui: &mut Ui, theme: &Theme, label: &str) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 9.0 * 1.25), Sense::hover());
    w::spaced(ui.painter(), rect.left_top(), Align2::LEFT_TOP, &label.to_uppercase(), font(9.0, 400), theme.muted, 0.5, width);
}

/// Checkbox box + label pair used by `.check-row` and `.affinity-persistent`.
fn checkbox_at(ui: &mut Ui, theme: &Theme, rect: Rect, id: Id, checked: bool, enabled: bool) -> bool {
    let _ = (theme, checked);
    let response = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    if enabled {
        response.clone().on_hover_cursor(CursorIcon::PointingHand);
    }
    enabled && response.clicked()
}

impl PulseApp {
    pub fn overlays(&mut self, ctx: &egui::Context) {
        let theme = self.theme.clone();
        self.context_menu_layer(ctx, &theme);
        self.column_manager_layer(ctx, &theme);
        if self.run_modal.is_some() {
            self.run_modal_layer(ctx, &theme);
        }
        if self.detail_modal.is_some() {
            self.detail_modal_layer(ctx, &theme);
        }
        if self.affinity_modal.is_some() {
            self.affinity_modal_layer(ctx, &theme);
        }
        if self.system_monitor_modal {
            self.system_monitor_layer(ctx, &theme);
        }
        if self.driver_modal {
            self.driver_modal_layer(ctx, &theme);
        }
        if self.policy_modal.is_some() {
            self.policy_modal_layer(ctx, &theme);
        }
    }

    // -- Context menu -------------------------------------------------------------

    fn context_menu_layer(&mut self, ctx: &egui::Context, theme: &Theme) {
        let Some(anchor) = self.context_menu else { return };
        let screen = ctx.content_rect();
        let pos = Pos2::new(anchor.pos.x.min(screen.width() - 218.0), anchor.pos.y.min(screen.height() - 310.0));
        let items: [(&str, &str, &str); 6] = [
            ("details", "ⓘ", "Properties"),
            ("end", "×", "End task"),
            ("tree", "⌘", "End process tree"),
            ("location", "▣", "Open file location"),
            ("search", "⌕", "Search online"),
            ("affinity", "▦", "Processor scheduling"),
        ];
        let mut chosen = None;
        let area = egui::Area::new(Id::unique("pulse-context-menu")).order(Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme.surface2)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(9)
                .inner_margin(5)
                .shadow(egui::epaint::Shadow { offset: [0, 24], blur: 70, spread: 0, color: theme.shadow_color() })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    for (index, (key, icon, label)) in items.iter().enumerate() {
                        if index == 3 {
                            let (rule, _) = ui.allocate_exact_size(Vec2::new(193.0, 9.0), Sense::hover());
                            w::hline(ui.painter(), rule.left() + 4.0, rule.right() - 4.0, rule.center().y, theme.border);
                        }
                        let (rect, response) = ui.allocate_exact_size(Vec2::new(193.0, 31.0_f32.max(theme.overall * 1.25 + 8.0)), Sense::click());
                        if response.hovered() {
                            ui.painter().rect_filled(rect, 5.0, theme.surface3);
                        }
                        w::text(ui.painter(), Pos2::new(rect.left() + 9.0 + 6.5, rect.center().y), Align2::CENTER_CENTER, icon, font(theme.overall, 400), theme.muted, 13.0);
                        w::text(ui.painter(), Pos2::new(rect.left() + 9.0 + 13.0 + 9.0, rect.center().y), Align2::LEFT_CENTER, label, font(theme.overall, 400), theme.text, rect.width() - 40.0);
                        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            chosen = Some(*key);
                        }
                    }
                });
        });
        let clicked_elsewhere = ctx.input(|input| input.pointer.any_pressed()) && !area.response.rect.contains(ctx.input(|i| i.pointer.interact_pos().unwrap_or_default()));
        if let Some(action) = chosen {
            self.context_menu = None;
            let Some(pid) = self.selected_pid else { return };
            match action {
                "details" => self.show_details(pid),
                "end" => self.end_selected(false),
                "tree" => self.end_selected(true),
                "affinity" => self.open_affinity(pid),
                "location" => self.open_location(pid),
                "search" => self.search_online(pid),
                _ => {}
            }
        } else if clicked_elsewhere && anchor_age_ok(ctx) {
            self.context_menu = None;
        }
    }

    // -- Column manager -----------------------------------------------------------

    fn column_manager_layer(&mut self, ctx: &egui::Context, theme: &Theme) {
        let Some((table, anchor)) = self.column_manager else { return };
        let screen = ctx.content_rect();
        let pos = Pos2::new(anchor.pos.x.min(screen.width() - 336.0).max(8.0), anchor.pos.y.min(screen.height() - 510.0).max(8.0));
        let label = match table {
            Table::Processes => "Process",
            Table::History => "App history",
            Table::Details => "Details",
        };
        let selected = self.settings.columns(table).clone();
        let definitions = table.definitions();
        let mut ordered: Vec<&crate::settings::ColumnDef> = selected.iter().filter_map(|id| table.definition(id)).collect();
        ordered.extend(definitions.iter().filter(|column| !selected.iter().any(|id| id == column.id)));
        let mut toggle: Option<(&'static str, bool)> = None;
        let mut moved: Option<(usize, isize)> = None;
        let mut reset = false;
        let area = egui::Area::new(Id::unique("pulse-column-manager")).order(Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme.surface2)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(11)
                .inner_margin(10)
                .shadow(egui::epaint::Shadow { offset: [0, 24], blur: 70, spread: 0, color: theme.shadow_color() })
                .show(ui, |ui| {
                    ui.set_width(306.0);
                    egui::ScrollArea::vertical().max_height(480.0).min_scrolled_height(480.0).show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        // Head.
                        let head_height = 5.0 + 13.0 * 1.25 + 3.0 + 10.0 * 1.25 + 10.0;
                        let (head, _) = ui.allocate_exact_size(Vec2::new(306.0, head_height), Sense::hover());
                        let painter = ui.painter().clone();
                        w::hline(&painter, head.left(), head.right(), head.bottom(), theme.border);
                        let reset_width = w::text_width(&painter, "Reset", font(10.0, 400)) + 18.0;
                        let reset_rect = Rect::from_min_size(Pos2::new(head.right() - 5.0 - reset_width, head.top() + 5.0), Vec2::new(reset_width, 27.0));
                        let text_width = reset_rect.left() - 12.0 - head.left() - 5.0;
                        w::text(&painter, Pos2::new(head.left() + 5.0, head.top() + 5.0), Align2::LEFT_TOP, &format!("{label} columns"), font(13.0, 700), theme.text, text_width);
                        w::text(&painter, Pos2::new(head.left() + 5.0, head.top() + 5.0 + 13.0 * 1.25 + 3.0), Align2::LEFT_TOP, "Show, hide, reorder, and resize categories", font(10.0, 400), theme.muted, text_width);
                        let response = ui.interact(reset_rect, Id::unique("pulse-columns-reset"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                        w::boxed(&painter, reset_rect, 6.0, theme.surface, theme.border);
                        w::text(&painter, reset_rect.center(), Align2::CENTER_CENTER, "Reset", font(10.0, 400), theme.text, reset_width);
                        if response.clicked() {
                            reset = true;
                        }
                        // Options.
                        for column in &ordered {
                            let index = selected.iter().position(|id| id == column.id);
                            let checked = index.is_some();
                            let (row, _) = ui.allocate_exact_size(Vec2::new(306.0, 38.0), Sense::hover());
                            let painter = ui.painter().clone();
                            w::hline(&painter, row.left(), row.right(), row.bottom(), theme.border);
                            let check_rect = Rect::from_min_size(Pos2::new(row.left() + 5.0, row.center().y - 8.0), Vec2::splat(16.0));
                            let label_rect = w::text(&painter, Pos2::new(check_rect.right() + 9.0, row.center().y), Align2::LEFT_CENTER, column.label, font(11.0, 600), theme.text, 180.0);
                            let hit = check_rect.union(label_rect);
                            if checkbox_at(ui, theme, hit, Id::unique(("pulse-column-option", column.id)), checked, !column.required) {
                                toggle = Some((column.id, !checked));
                            }
                            if column.required {
                                // Repaint the disabled checkbox where the box sits (hit rect is wider).
                                w::paint_checkbox(&painter, theme, Rect::from_center_size(check_rect.center(), Vec2::splat(13.0)), checked, false, false);
                            } else {
                                w::paint_checkbox(&painter, theme, Rect::from_center_size(check_rect.center(), Vec2::splat(13.0)), checked, true, false);
                            }
                            for (offset, (glyph, delta)) in [("←", -1isize), ("→", 1isize)].iter().enumerate() {
                                let button = Rect::from_min_size(Pos2::new(row.right() - 5.0 - 28.0 * (2 - offset) as f32 - 4.0 * (1 - offset) as f32, row.center().y - 12.5), Vec2::new(28.0, 25.0));
                                let enabled = match index {
                                    Some(position) => if *delta < 0 { position > 0 } else { position + 1 < selected.len() },
                                    None => false,
                                };
                                let response = ui.interact(button, Id::unique(("pulse-column-move", column.id, offset)), if enabled { Sense::click() } else { Sense::hover() });
                                let hovered = enabled && response.hovered();
                                let opacity = if enabled { 1.0 } else { 0.28 };
                                let border = if hovered { theme.accent } else { theme.border };
                                painter.rect(button, 5.0, alpha(theme.surface, opacity), Stroke::new(1.0, alpha(border, opacity * border.a() as f32 / 255.0)), StrokeKind::Inside);
                                w::text(&painter, button.center(), Align2::CENTER_CENTER, glyph, font(12.0, 400), alpha(if hovered { theme.accent } else { theme.text }, opacity), 28.0);
                                if enabled && response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                    moved = Some((index.unwrap_or(0), *delta));
                                }
                            }
                        }
                        ui.add_space(10.0);
                        let hint = format!("Right-click any {} heading to reopen this menu. Drag a heading edge to resize it.", label.to_lowercase());
                        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(ui.cursor().min + Vec2::new(5.0, 0.0), Vec2::new(296.0, 200.0))));
                        let painted = w::paragraph(&mut child, &hint, font(9.0, 400), theme.muted, 296.0, 9.0 * 1.25);
                        ui.allocate_exact_size(Vec2::new(306.0, painted.height() + 3.0), Sense::hover());
                    });
                });
        });
        if reset {
            self.reset_table_columns(table);
        }
        if let Some((id, on)) = toggle {
            let mut columns = selected.clone();
            if on {
                columns.push(id.to_owned());
            } else {
                columns.retain(|column| column != id);
            }
            self.apply_table_columns(table, columns);
        }
        if let Some((index, delta)) = moved {
            let mut columns = selected.clone();
            let target = index as isize + delta;
            if target >= 0 && (target as usize) < columns.len() {
                columns.swap(index, target as usize);
                self.apply_table_columns(table, columns);
            }
        }
        // Close when clicking anywhere except the menu or a customizable header.
        let pressed = ctx.input(|input| input.pointer.primary_pressed() || input.pointer.secondary_pressed());
        if pressed && anchor_age_ok(ctx) {
            let pointer = ctx.input(|input| input.pointer.interact_pos()).unwrap_or_default();
            let over_header = ctx.input(|input| input.pointer.secondary_pressed());
            if !area.response.rect.contains(pointer) && !over_header {
                self.column_manager = None;
            }
        }
    }

    // -- Run new task -------------------------------------------------------------

    fn run_modal_layer(&mut self, ctx: &egui::Context, theme: &Theme) {
        let narrow = self.narrow();
        let mut run = false;
        let mut cancel = false;
        let Some(state) = &mut self.run_modal else { return };
        let result = modal(ctx, theme, "run", 430.0, |ui| {
            modal_icon(ui, theme, "＋");
            modal_title(ui, theme, "Run new task", 18.0);
            modal_text(ui, theme, "Enter the name of a program, folder, document, or internet resource.");
            field_label(ui, theme, "Command");
            ui.add_space(6.0);
            let width = ui.available_width();
            let height = 38.0_f32.max(theme.overall * 1.25 + 8.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
            let style = FieldStyle { fill: theme.surface2, border: theme.border, radius: 7.0, padding: 11.0, font_size: theme.overall };
            let response = w::text_input(ui, theme, Id::unique("pulse-run-command"), &mut state.command, "e.g. powershell, notepad, ms-settings:", rect, style, font(theme.overall, 400), true, true);
            if state.focus {
                response.request_focus();
                state.focus = false;
            }
            if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                run = true;
            }
            ui.add_space(13.0);
            let (row, _) = ui.allocate_exact_size(Vec2::new(width, 10.0 * 1.25 + 4.0), Sense::hover());
            let label_rect = w::text(ui.painter(), Pos2::new(row.left() + 13.0 + 8.0, row.center().y), Align2::LEFT_CENTER, "Run this task with administrative privileges", font(10.0, 400), theme.muted, width - 30.0);
            let check = Rect::from_min_size(Pos2::new(row.left(), row.center().y - 6.5), Vec2::splat(13.0));
            if checkbox_at(ui, theme, check.union(label_rect), Id::unique("pulse-run-admin"), state.admin, true) {
                state.admin = !state.admin;
            }
            w::paint_checkbox(ui.painter(), theme, check, state.admin, true, false);
            ui.add_space(13.0 - 21.0 + 21.0);
            match modal_actions(ui, theme, &[("Cancel", Kind::Secondary, true, true), ("Run task", Kind::Primary, true, true)], narrow) {
                Some(0) => cancel = true,
                Some(1) => run = true,
                _ => {}
            }
        });
        if result.close || cancel {
            self.run_modal = None;
        } else if run {
            self.run_task();
        }
    }

    // -- Process details ----------------------------------------------------------

    fn detail_modal_layer(&mut self, ctx: &egui::Context, theme: &Theme) {
        let narrow = self.narrow();
        let Some(state) = &self.detail_modal else { return };
        let avatar = self.process_icons.get(&state.pid).cloned();
        let mut action = None;
        let result = modal(ctx, theme, "detail", 540.0, |ui| {
            process_hero(ui, theme, avatar.as_ref(), &crate::model::process_initial(&state.icon_name), 18.0, &state.name, &state.description);
            // `.process-icon-setting`.
            ui.add_space(18.0);
            let width = ui.available_width();
            let f = theme.overall;
            let height = (11.0 * 2.0 + (f * 1.25 * 2.0 + 3.0).max(w::button_height(f))).round();
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
            let painter = ui.painter().clone();
            w::boxed(&painter, rect, 8.0, theme.surface2, theme.border);
            let choose_label = "Change icon";
            let reset_label = "Restore automatic";
            let choose_width = w::button_width(&painter, choose_label, f);
            let reset_width = w::button_width(&painter, reset_label, f);
            let choose = Rect::from_min_size(Pos2::new(rect.right() - 12.0 - choose_width, rect.center().y - w::button_height(f) / 2.0), Vec2::new(choose_width, w::button_height(f)));
            let reset = Rect::from_min_size(Pos2::new(choose.left() - 7.0 - reset_width, choose.top()), Vec2::new(reset_width, w::button_height(f)));
            let text_width = reset.left() - 14.0 - rect.left() - 12.0;
            let top = rect.center().y - (f * 1.25 * 2.0 + 3.0) / 2.0;
            w::text(&painter, Pos2::new(rect.left() + 12.0, top), Align2::LEFT_TOP, "Application icon", font(f, 700), theme.text, text_width);
            let status = w::text(&painter, Pos2::new(rect.left() + 12.0, top + f * 1.25 + 3.0), Align2::LEFT_TOP, &state.icon_status, font(f, 400), theme.muted, text_width);
            let tooltip = if state.icon_source.is_empty() { state.icon_status.clone() } else { state.icon_source.clone() };
            ui.interact(status, Id::unique("pulse-icon-status"), Sense::hover()).on_hover_text(tooltip);
            let reset_enabled = state.icon_available && state.icon_override && !state.resetting && !state.choosing;
            let choose_enabled = state.icon_available && !state.choosing && !state.resetting;
            for (button, label, enabled, key) in [(reset, reset_label, reset_enabled, "reset"), (choose, choose_label, choose_enabled, "choose")] {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(button));
                let response = w::button(&mut child, theme, label, Kind::Secondary, enabled);
                if !enabled {
                    painter.rect_filled(button, 8.0, alpha(theme.surface2, 0.45));
                }
                if enabled && response.clicked() {
                    action = Some(key);
                }
            }
            ui.add_space(-5.0 + 22.0);
            // `.detail-list`.
            let column_width = (width - 11.0) / 2.0;
            let cell_height = 9.0 * 2.0 + f * 1.25 + 4.0 + f * 1.25;
            let mut column = 0;
            let mut row_top = ui.cursor().top();
            let mut bottom = row_top;
            for (label, value, wide) in &state.entries {
                if *wide && column == 1 {
                    row_top += cell_height + 11.0;
                    column = 0;
                }
                let cell_width = if *wide { width } else { column_width };
                let cell = Rect::from_min_size(Pos2::new(ui.cursor().left() + column as f32 * (column_width + 11.0), row_top), Vec2::new(cell_width, cell_height));
                w::boxed(&painter, cell, 7.0, theme.surface2, theme.border);
                w::spaced(&painter, Pos2::new(cell.left() + 9.0, cell.top() + 9.0), Align2::LEFT_TOP, &label.to_uppercase(), font(f, 400), theme.muted, 0.5, cell_width - 18.0);
                let value_rect = w::text(&painter, Pos2::new(cell.left() + 9.0, cell.top() + 9.0 + f * 1.25 + 4.0), Align2::LEFT_TOP, value, font(f, 400), theme.text, cell_width - 18.0);
                ui.interact(value_rect, Id::unique(("pulse-detail-value", label.as_str())), Sense::hover()).on_hover_text(value.as_str());
                bottom = cell.bottom();
                if *wide || column == 1 {
                    row_top += cell_height + 11.0;
                    column = 0;
                } else {
                    column = 1;
                }
            }
            let used = bottom - ui.cursor().top();
            ui.allocate_exact_size(Vec2::new(width, used), Sense::hover());
            ui.add_space(22.0 - 21.0);
            match modal_actions(ui, theme, &[("Close", Kind::Secondary, true, true), ("End task", Kind::Danger, true, true)], narrow) {
                Some(0) => action = Some("close"),
                Some(1) => action = Some("end"),
                _ => {}
            }
        });
        if result.close {
            action = Some("close");
        }
        match action {
            Some("close") => self.detail_modal = None,
            Some("end") => self.end_selected(false),
            Some("reset") => self.reset_icon(),
            Some("choose") => self.choose_icon(),
            _ => {}
        }
    }

    // -- Processor scheduling -----------------------------------------------------

    fn affinity_modal_layer(&mut self, ctx: &egui::Context, theme: &Theme) {
        let narrow = self.narrow();
        let Some(state) = &mut self.affinity_modal else { return };
        let mut apply = false;
        let mut cancel = false;
        let result = modal(ctx, theme, "affinity", 620.0, |ui| {
            let description = format!("{} · PID {}", friendly_name(&state.target.name), state.target.pid);
            process_hero(ui, theme, None, "CPU", 10.0, "Processor scheduling", &description);
            ui.add_space(20.0);
            let width = ui.available_width();
            let half = (width - 9.0) / 2.0;
            let has_path = !state.target.path.is_empty();
            let priority_hint = if has_path {
                "Reapply this priority when SiR Task Manager sees this executable again."
            } else {
                "Persistent priority is unavailable because Windows did not expose the executable path."
            };
            let affinity_hint = if has_path {
                "Reapply these processors when SiR Task Manager sees this executable again."
            } else {
                "Persistent affinity is unavailable because Windows did not expose the executable path."
            };
            let painter = ui.painter().clone();
            let left_text_width = half - 22.0 - 124.0 - 10.0;
            let small_line = 8.0 * 1.4;
            let left_height = 10.0 * 1.25 + 3.0 + w::wrapped_height(&painter, "Higher levels make Windows favour this app when the CPU is busy.", font(8.0, 400), left_text_width, small_line);
            let right_text_width = half - 22.0 - 13.0 - 10.0;
            let right_height = 10.0 * 1.25 + 3.0 + w::wrapped_height(&painter, priority_hint, font(8.0, 400), right_text_width, 8.0 * 1.5);
            let box_height = (left_height.max(right_height).max(34.0) + 22.0).max(58.0);
            let (row, _) = ui.allocate_exact_size(Vec2::new(width, box_height), Sense::hover());
            // Priority select box.
            let left_box = Rect::from_min_size(row.min, Vec2::new(half, box_height));
            w::boxed(&painter, left_box, 8.0, theme.surface2, theme.border);
            let top = left_box.center().y - left_height / 2.0;
            w::text(&painter, Pos2::new(left_box.left() + 11.0, top), Align2::LEFT_TOP, "Process priority", font(10.0, 700), theme.text, left_text_width);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(Pos2::new(left_box.left() + 11.0, top + 10.0 * 1.25 + 3.0), Vec2::new(left_text_width, 60.0))));
            w::paragraph(&mut child, "Higher levels make Windows favour this app when the CPU is busy.", font(8.0, 400), theme.muted, left_text_width, small_line);
            let select_rect = Rect::from_min_size(Pos2::new(left_box.right() - 11.0 - 124.0, left_box.center().y - 17.0), Vec2::new(124.0, 34.0_f32.max(theme.overall * 1.25 + 8.0)));
            let style = FieldStyle { fill: theme.surface, border: theme.border_strong, radius: 7.0, padding: 8.0, font_size: theme.overall };
            let options = [("High", "High"), ("AboveNormal", "Above normal"), ("Normal", "Normal"), ("BelowNormal", "Below normal"), ("Idle", "Low")];
            if let Some(value) = w::select(ui, theme, "affinity-priority", select_rect, style, &options, &state.priority, true) {
                state.priority = value;
            }
            // Remember priority.
            let right_box = Rect::from_min_size(Pos2::new(row.left() + half + 9.0, row.top()), Vec2::new(half, box_height));
            let opacity = if has_path { 1.0 } else { 0.55 };
            w::boxed(&painter, right_box, 8.0, alpha(theme.surface2, opacity), alpha(theme.border, opacity * theme.border.a() as f32 / 255.0));
            let check = Rect::from_min_size(Pos2::new(right_box.left() + 11.0, right_box.top() + 11.0 + 1.0), Vec2::splat(13.0));
            if checkbox_at(ui, theme, right_box, Id::unique("pulse-persist-priority"), state.persistent_priority, has_path) {
                state.persistent_priority = !state.persistent_priority;
            }
            w::paint_checkbox(&painter, theme, check, state.persistent_priority, has_path, false);
            let text_left = check.right() + 10.0;
            w::text(&painter, Pos2::new(text_left, right_box.top() + 11.0), Align2::LEFT_TOP, "Remember priority", font(10.0, 700), alpha(theme.text, opacity), right_text_width);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(Pos2::new(text_left, right_box.top() + 11.0 + 10.0 * 1.25 + 3.0), Vec2::new(right_text_width, 60.0))));
            w::paragraph(&mut child, priority_hint, font(8.0, 400), alpha(theme.muted, opacity), right_text_width, 8.0 * 1.5);

            // Toolbar.
            ui.add_space(22.0);
            let selected = state.selected.iter().filter(|value| **value).count();
            let total = state.selected.len();
            let f = theme.overall;
            let (toolbar, _) = ui.allocate_exact_size(Vec2::new(width, w::button_height(f)), Sense::hover());
            w::text(&painter, Pos2::new(toolbar.left(), toolbar.center().y), Align2::LEFT_CENTER, &format!("{selected} of {total} logical processors selected"), font(10.0, 400), theme.muted, width / 2.0);
            let clear_width = w::button_width(&painter, "Clear", f);
            let all_width = w::button_width(&painter, "Select all", f);
            let clear = Rect::from_min_size(Pos2::new(toolbar.right() - clear_width, toolbar.top()), Vec2::new(clear_width, toolbar.height()));
            let all = Rect::from_min_size(Pos2::new(clear.left() - 6.0 - all_width, toolbar.top()), Vec2::new(all_width, toolbar.height()));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(all));
            if w::button(&mut child, theme, "Select all", Kind::Secondary, true).clicked() {
                state.selected.iter_mut().for_each(|value| *value = true);
            }
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(clear));
            if w::button(&mut child, theme, "Clear", Kind::Secondary, true).clicked() {
                state.selected.iter_mut().for_each(|value| *value = false);
            }
            ui.add_space(11.0);
            // Core grid.
            let columns = (((width - 4.0 + 7.0) / (82.0 + 7.0)).floor() as usize).max(1);
            let core_width = (width - 4.0 - 7.0 * (columns as f32 - 1.0)) / columns as f32;
            let rows = total.div_ceil(columns);
            let grid_height = rows as f32 * 38.0 + (rows as f32 - 1.0).max(0.0) * 7.0 + 4.0;
            egui::ScrollArea::vertical().id_salt("pulse-affinity-cores").max_height(275.0).auto_shrink([false, true]).show(ui, |ui| {
                let (grid, _) = ui.allocate_exact_size(Vec2::new(width, grid_height), Sense::hover());
                let painter = ui.painter().clone();
                for core in 0..total {
                    let cell = Rect::from_min_size(
                        Pos2::new(grid.left() + 2.0 + (core % columns) as f32 * (core_width + 7.0), grid.top() + 2.0 + (core / columns) as f32 * 45.0),
                        Vec2::new(core_width, 38.0),
                    );
                    let response = ui.interact(cell, Id::unique(("pulse-affinity-core", core)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    let checked = state.selected[core];
                    let (fill, border, color) = if checked {
                        (w::lerp_color(theme.surface2, theme.accent, 0.09), theme.accent, theme.accent)
                    } else {
                        (theme.surface2, if response.hovered() { theme.border_strong } else { theme.border }, theme.text)
                    };
                    painter.rect(cell, 7.0, fill, Stroke::new(1.0, border), StrokeKind::Inside);
                    let check = Rect::from_min_size(Pos2::new(cell.left() + 10.0, cell.center().y - 6.5), Vec2::splat(13.0));
                    w::paint_checkbox(&painter, theme, check, checked, true, response.hovered());
                    w::text(&painter, Pos2::new(check.right() + 8.0, cell.center().y), Align2::LEFT_CENTER, &format!("CPU {core}"), font(10.0, 400), color, core_width - 40.0);
                    if response.clicked() {
                        state.selected[core] = !checked;
                    }
                }
            });
            // Remember CPU affinity.
            ui.add_space(17.0);
            let text_width = width - 26.0 - 13.0 - 10.0;
            let hint_height = w::wrapped_height(&painter, affinity_hint, font(8.0, 400), text_width, 8.0 * 1.5);
            let box_height = 13.0 * 2.0 + 10.0 * 1.25 + 3.0 + hint_height;
            let (persist, _) = ui.allocate_exact_size(Vec2::new(width, box_height), Sense::hover());
            let painter = ui.painter().clone();
            w::boxed(&painter, persist, 8.0, alpha(theme.surface2, opacity), alpha(theme.border, opacity * theme.border.a() as f32 / 255.0));
            let check = Rect::from_min_size(Pos2::new(persist.left() + 13.0, persist.top() + 13.0 + 1.0), Vec2::splat(13.0));
            if checkbox_at(ui, theme, persist, Id::unique("pulse-persist-affinity"), state.persistent_affinity, has_path) {
                state.persistent_affinity = !state.persistent_affinity;
            }
            w::paint_checkbox(&painter, theme, check, state.persistent_affinity, has_path, false);
            w::text(&painter, Pos2::new(check.right() + 10.0, persist.top() + 13.0), Align2::LEFT_TOP, "Remember CPU affinity", font(10.0, 700), alpha(theme.text, opacity), text_width);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(Pos2::new(check.right() + 10.0, persist.top() + 13.0 + 10.0 * 1.25 + 3.0), Vec2::new(text_width, hint_height + 2.0))));
            w::paragraph(&mut child, affinity_hint, font(8.0, 400), alpha(theme.muted, opacity), text_width, 8.0 * 1.5);
            // Note.
            ui.add_space(10.0);
            let limited = state.target.system_logical_processors > state.target.logical_processors;
            let note = if limited {
                format!(
                    "Windows exposes {} logical processors across processor groups. SiR Task Manager can configure the first {} for this process.",
                    state.target.system_logical_processors, state.target.logical_processors
                )
            } else {
                "Scheduling changes take effect immediately. Some protected processes may require administrator access.".into()
            };
            w::paragraph(ui, &note, font(8.0, 400), if limited { theme::ALERT } else { theme.muted }, width, 8.0 * 1.5);
            let apply_label = if state.applying { "Applying…" } else { "Apply scheduling" };
            match modal_actions(ui, theme, &[("Cancel", Kind::Secondary, true, true), (apply_label, Kind::Primary, true, !state.applying)], narrow) {
                Some(0) => cancel = true,
                Some(1) => apply = true,
                _ => {}
            }
        });
        if result.close || cancel {
            self.affinity_modal = None;
        } else if apply {
            self.apply_affinity();
        }
    }

    // -- SiR System Monitor --------------------------------------------------------

    fn system_monitor_layer(&mut self, ctx: &egui::Context, theme: &Theme) {
        let narrow = self.narrow();
        let mut action = None;
        let result = modal(ctx, theme, "system-monitor", 430.0, |ui| {
            modal_icon(ui, theme, "🌡");
            modal_title(ui, theme, "Hardware temperatures", 18.0);
            modal_text(ui, theme, "Temperature monitoring is handled by SiR System Monitor. It is not installed in a location SiR Task Manager can detect on this PC.");
            action = modal_actions(ui, theme, &[("Close", Kind::Secondary, true, true), ("View on GitHub", Kind::Primary, true, true)], narrow);
        });
        if action == Some(1) {
            crate::platform::open_external(crate::backend::SYSTEM_MONITOR_REPOSITORY);
        }
        if result.close || action.is_some() {
            self.system_monitor_modal = false;
        }
    }

    // -- Network driver -------------------------------------------------------------

    fn driver_modal_layer(&mut self, ctx: &egui::Context, theme: &Theme) {
        let narrow = self.narrow();
        let driver = self.network_driver.clone();
        let status = if driver.running {
            format!(
                "The WinDivert packet engine is active with {} bandwidth {}.",
                driver.policies,
                if driver.policies == 1.0 { "policy" } else { "policies" }
            )
        } else if driver.package_ready {
            "The official signed WinDivert runtime is ready. Starting the packet engine requires administrator approval.".into()
        } else if driver.package_present {
            format!(
                "The bundled WinDivert driver cannot be loaded because its signature is {}.",
                if driver.signature.is_empty() { "unknown".to_owned() } else { driver.signature.to_lowercase() }
            )
        } else {
            "No WinDivert runtime is included in this build. You can continue with monitoring-only mode.".into()
        };
        let mut action = None;
        let result = modal(ctx, theme, "driver", 740.0, |ui| {
            let width = ui.available_width();
            let f = theme.overall;
            modal_icon(ui, theme, "🛡");
            modal_title(ui, theme, "Enable Network Control", 21.0);
            // `.driver-warning`.
            let warning_strong = "WinDivert adds a signed packet filter to the Windows networking stack while it is active.";
            let warning_rest = " SiR Task Manager uses it to delay and reinject traffic for per-application upload and download caps. Starting it requires administrator approval; stopping Network Control closes the driver handles again.";
            let height = rich_height(ui, &[(warning_strong, theme.text, 700), (warning_rest, theme.muted, 400)], f, width - 26.0) + 26.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
            ui.painter().rect(rect, 8.0, Color32::from_rgba_unmultiplied(255, 180, 65, 15), Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 180, 65, 61)), StrokeKind::Inside);
            paint_rich(ui, rect.shrink(13.0), &[(warning_strong, theme.text, 700), (warning_rest, theme.muted, 400)], f);
            ui.add_space(18.0 + 10.0);
            // `.driver-boundary-note`.
            let note = [
                ("What is installed?", theme.text_a(0.78), 700),
                (" SiR Task Manager bundles the official signed WinDivert 2.2.2 runtime and a small user-mode packet engine. It does not disable Secure Boot, enable test-signing, or permanently install the old unsigned PulseNet driver.", theme.text_a(0.78), 400),
            ];
            let height = rich_height(ui, &note, f, width - 4.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
            paint_rich(ui, rect.shrink2(Vec2::new(2.0, 0.0)), &note, f);
            // Choice grid.
            ui.add_space(15.0);
            let half = (width - 11.0) / 2.0;
            let choices = [
                ("With WinDivert", "Per-app upload and download caps are enforced at packet level. Monitoring, firewall blocks, priorities, and connection tools remain available."),
                ("Monitoring only", "Connection monitoring, IPv4 TCP termination, Windows Firewall blocking, and QoS priority still work. Bandwidth caps are not enforced."),
            ];
            let painter = ui.painter().clone();
            let heights: Vec<f32> = choices.iter().map(|(_, body)| 14.0 * 2.0 + 12.0 * 1.25 + 7.0 + w::wrapped_height(&painter, body, font(11.0, 400), half - 28.0, 11.0 * 1.6)).collect();
            let grid_height = heights.iter().copied().fold(0.0, f32::max);
            let (grid, _) = ui.allocate_exact_size(Vec2::new(width, grid_height), Sense::hover());
            for (index, (title, body)) in choices.iter().enumerate() {
                let card = Rect::from_min_size(Pos2::new(grid.left() + index as f32 * (half + 11.0), grid.top()), Vec2::new(half, grid_height));
                w::boxed(&painter, card, 8.0, theme.surface2, theme.border);
                w::text(&painter, Pos2::new(card.left() + 14.0, card.top() + 14.0), Align2::LEFT_TOP, title, font(12.0, 700), theme.text, half - 28.0);
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(Pos2::new(card.left() + 14.0, card.top() + 14.0 + 12.0 * 1.25 + 7.0), Vec2::new(half - 28.0, grid_height))));
                w::paragraph(&mut child, body, font(11.0, 400), theme.text_a(0.72), half - 28.0, 11.0 * 1.6);
            }
            ui.add_space(15.0);
            // `.driver-state`.
            let state_height = w::wrapped_height(&painter, &status, font(11.0, 400), width - 26.0, 11.0 * 1.5) + 22.0;
            let (state_rect, _) = ui.allocate_exact_size(Vec2::new(width, state_height), Sense::hover());
            painter.rect_filled(state_rect, 7.0, theme.surface3);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(state_rect.shrink2(Vec2::new(13.0, 11.0))));
            w::paragraph(&mut child, &status, font(11.0, 400), theme.text_a(0.78), width - 26.0, 11.0 * 1.5);
            let install_label = if driver.running { "Packet engine active" } else { "Enable WinDivert & Network Control" };
            let stop_label = if driver.running { "Stop packet engine" } else { "Unload WinDivert driver" };
            action = modal_actions(
                ui,
                theme,
                &[
                    (stop_label, Kind::Danger, driver.running || driver.installed, true),
                    ("Cancel", Kind::Secondary, true, true),
                    ("Use monitoring only", Kind::Secondary, true, true),
                    (install_label, Kind::Primary, true, driver.package_ready && !driver.running),
                ],
                narrow,
            );
        });
        match action {
            Some(0) => self.confirm(
                Confirm::StopEngine,
                "Stop the WinDivert packet engine?\n\nNetwork monitoring will remain enabled, but application upload and download caps will not be enforced until the engine is started again.".into(),
            ),
            Some(1) => self.driver_modal = false,
            Some(2) => self.enable_network(false),
            Some(3) => self.enable_network(true),
            _ => {}
        }
        if result.close {
            self.driver_modal = false;
        }
    }

    // -- Network policy -------------------------------------------------------------

    fn policy_modal_layer(&mut self, ctx: &egui::Context, theme: &Theme) {
        let narrow = self.narrow();
        let download_shaping = self.network_driver.download_shaping;
        let Some(state) = &mut self.policy_modal else { return };
        let avatar = self.process_icons.get(&state.pid).cloned();
        let mut action = None;
        let result = modal(ctx, theme, "policy", 520.0, |ui| {
            let path = if state.paths.len() > 1 { format!("{} executables in this process tree", state.paths.len()) } else { state.paths.first().cloned().unwrap_or_default() };
            process_hero(ui, theme, avatar.as_ref(), &crate::model::process_initial(&state.name), 18.0, &friendly_name(&state.name), &path);
            ui.add_space(16.0);
            let width = ui.available_width();
            let select_height = 36.0_f32.max(theme.overall * 1.25 + 8.0);
            let style = FieldStyle { fill: theme.surface2, border: theme.border_strong, radius: 7.0, padding: 9.0, font_size: theme.overall };
            for (label, key, options, value) in [
                (
                    "Network access",
                    "policy-block",
                    vec![("none", "Allow LAN and WAN"), ("lan", "Block LAN only"), ("wan", "Block WAN only"), ("both", "Block LAN and WAN")],
                    &mut state.block,
                ),
                ("Traffic priority", "policy-priority", vec![("normal", "Normal"), ("high", "High priority"), ("low", "Low priority")], &mut state.priority),
            ] {
                field_label(ui, theme, label);
                ui.add_space(6.0 + 5.0);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(width, select_height), Sense::hover());
                if let Some(chosen) = w::select(ui, theme, key, rect, style, &options, value, true) {
                    *value = chosen;
                }
                ui.add_space(10.0);
            }
            let units = [("1000", "Kbps"), ("1000000", "Mbps")];
            for (label, key, amount, unit, enabled) in [
                ("Upload cap", "upload", &mut state.upload, &mut state.upload_unit, true),
                ("Download cap", "download", &mut state.download, &mut state.download_unit, download_shaping),
            ] {
                let field_width = width - 96.0 - 7.0;
                let input_height = 38.0_f32.max(theme.overall * 1.25 + 8.0);
                let (row, _) = ui.allocate_exact_size(Vec2::new(width, 9.0 * 1.25 + 6.0 + input_height), Sense::hover());
                w::spaced(ui.painter(), row.left_top(), Align2::LEFT_TOP, &label.to_uppercase(), font(9.0, 400), theme.muted, 0.5, field_width);
                let input = Rect::from_min_size(Pos2::new(row.left(), row.bottom() - input_height), Vec2::new(field_width, input_height));
                let input_style = FieldStyle { fill: theme.surface2, border: theme.border, radius: 7.0, padding: 11.0, font_size: theme.overall };
                w::text_input(ui, theme, Id::unique(("pulse-policy-cap", key)), amount, "0 = unlimited", input, input_style, font(theme.overall, 400), true, enabled);
                amount.retain(|c| c.is_ascii_digit() || c == '.');
                let unit_rect = Rect::from_min_size(Pos2::new(row.right() - 96.0, row.bottom() - select_height), Vec2::new(96.0, select_height));
                let unit_style = FieldStyle { padding: 8.0, ..style };
                if let Some(chosen) = w::select(ui, theme, ("policy-unit", key), unit_rect, unit_style, &units, unit, enabled) {
                    *unit = chosen;
                }
                ui.add_space(10.0);
            }
            let capability = if download_shaping {
                "Upload and download caps are enforced by the signed WinDivert packet engine."
            } else {
                "Bandwidth caps require the signed WinDivert packet engine."
            };
            w::paragraph(ui, capability, font(8.0, 400), theme.muted, width, 8.0 * 1.5);
            ui.add_space(16.0 - 21.0 + 21.0);
            action = modal_actions(
                ui,
                theme,
                &[
                    ("Remove policy", Kind::Danger, state.has_policy, !state.removing),
                    ("Cancel", Kind::Secondary, true, true),
                    ("Apply policy", Kind::Primary, true, !state.saving),
                ],
                narrow,
            );
        });
        match action {
            Some(0) => self.remove_policy(),
            Some(1) => self.policy_modal = None,
            Some(2) => self.save_policy(),
            _ => {}
        }
        if result.close {
            self.policy_modal = None;
        }
    }
}

/// Menus open on the press that created them; ignore that same press.
fn anchor_age_ok(ctx: &egui::Context) -> bool {
    !ctx.input(|input| input.pointer.secondary_pressed())
}

fn rich_job(parts: &[(&str, Color32, u32)], size: f32, width: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    for (text, color, weight) in parts {
        job.append(text, 0.0, egui::TextFormat { font_id: font(size, *weight), color: *color, line_height: Some(size * 1.25), ..Default::default() });
    }
    job.wrap.max_width = width;
    job
}

fn rich_height(ui: &Ui, parts: &[(&str, Color32, u32)], size: f32, width: f32) -> f32 {
    ui.painter().layout_job(rich_job(parts, size, width)).size().y
}

fn paint_rich(ui: &Ui, rect: Rect, parts: &[(&str, Color32, u32)], size: f32) {
    let galley = ui.painter().layout_job(rich_job(parts, size, rect.width()));
    ui.painter().galley(rect.min, galley, Color32::WHITE);
}
