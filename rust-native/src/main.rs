#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Pulse — native Rust (eframe/egui) port of the Electron task manager.

mod app;
mod backend;
mod gpu;
mod icons;
mod model;
mod network;
mod platform;
mod ps;
mod settings;
mod telemetry;
mod theme;
mod ui_modals;
mod ui_network;
mod ui_pages;
mod ui_performance;
mod ui_shell;
mod ui_tables;
mod updater;
mod widgets;

use std::sync::Arc;

use eframe::egui;

use crate::app::PulseApp;
use crate::backend::Shared;
use crate::platform::InstanceGuard;
use crate::settings::{Behavior, UiSettings};

const START_MINIMIZED_FLAG: &str = "--start-minimized";
const TASK_MANAGER_FLAG: &str = "--task-manager-replacement";
const QUIT_FLAG: &str = "--sir-quit";

fn window_icon() -> Option<egui::IconData> {
    let image = icons::pulse_mark();
    Some(egui::IconData { rgba: image.as_raw().clone(), width: image.width(), height: image.height() })
}

fn main() -> eframe::Result {
    // Single instance: a second launch asks the running window to show itself.
    // Elevated scheduled task: start the WinDivert engine for the window that asked.
    let args: Vec<String> = std::env::args().collect();
    if let Some(position) = args.iter().position(|arg| arg == network::START_ENGINE_FLAG) {
        if let Some(folder) = args.get(position + 1) {
            let _ = network::launch_engine_for_request(std::path::Path::new(folder));
        }
        return Ok(());
    }
    // The installer and uninstaller pass `--sir-quit` to close a running copy cleanly.
    if std::env::args().any(|arg| arg == QUIT_FLAG) {
        platform::signal_existing_quit();
        return Ok(());
    }
    let Some(instance) = InstanceGuard::acquire() else {
        platform::signal_existing_show();
        return Ok(());
    };
    let instance = Arc::new(instance);

    platform::migrate_development_profile();
    let config_dir = platform::config_dir();
    let _ = std::fs::create_dir_all(&config_dir);
    let settings = UiSettings::load(&config_dir);
    let behavior = Behavior::load(&config_dir);
    let shared = Shared::new(config_dir, &settings);
    backend::apply_login_settings(&behavior);

    let args: Vec<String> = std::env::args().collect();
    let task_manager_launch = args.iter().any(|arg| arg == TASK_MANAGER_FLAG);
    let starts_minimized = !task_manager_launch && (behavior.start_minimized || args.iter().any(|arg| arg == START_MINIMIZED_FLAG));
    // `ready-to-show`: hidden in the tray when minimize-to-tray is on, otherwise shown minimized.
    let start_hidden = starts_minimized && behavior.minimize_to_tray;
    let start_minimized = starts_minimized && !behavior.minimize_to_tray;

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("SiR Task Manager")
        .with_app_id("com.sir.pulse.native")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([1040.0, 680.0])
        .with_decorations(false)
        .with_visible(!start_hidden);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, renderer: eframe::Renderer::Glow, persist_window: true, ..Default::default() };
    eframe::run_native(
        "SiR Task Manager",
        options,
        Box::new(move |context| {
            if start_minimized {
                context.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
            Ok(Box::new(PulseApp::new(context, shared, settings, behavior, instance, start_hidden)))
        }),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_window_icon_decodes() {
        assert!(super::window_icon().is_some());
    }
}
