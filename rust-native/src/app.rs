//! Application state and behaviour: a port of the renderer state machine in
//! `app.js` (refresh loop, series, grouping, history, icons, modals and actions).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{self, Pos2, TextureHandle};

use crate::backend::{self, Backend, IconChoice, SchedulingUpdate, Shared, SnapshotOptions};
use crate::icons::{Icon, IconStore};
use crate::model::{
    DriverStatus, GpuEngine, GpuMetric, NetworkConnection, NetworkPolicy, Process, ProcessDetail, Scheduling,
    Service, Snapshot, StaticInfo, TaskManagerReplacement, TrafficItem, User, format_affinity, format_priority,
    friendly_name, network_endpoint, parse_mask, process_identity,
};
use crate::network;
use crate::platform::{self, InstanceGuard};
use crate::settings::{Behavior, Sort, Table, UiSettings};
use crate::theme::Theme;

pub const PAGE_SIZE: usize = 20;
pub const UNLIMITED: usize = usize::MAX;
const SERIES_LENGTH: usize = 60;

// ---------------------------------------------------------------------------
// Pages
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Processes,
    Performance,
    Network,
    History,
    Users,
    Details,
    Services,
    Settings,
}

impl Page {
    pub const NAVIGATION: [Page; 7] = [
        Page::Processes,
        Page::Performance,
        Page::Network,
        Page::History,
        Page::Users,
        Page::Details,
        Page::Services,
    ];

    pub fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "processes" => Self::Processes,
            "performance" => Self::Performance,
            "network" => Self::Network,
            "history" => Self::History,
            "users" => Self::Users,
            "details" => Self::Details,
            "services" => Self::Services,
            "settings" => Self::Settings,
            _ => return None,
        })
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Processes => "processes",
            Self::Performance => "performance",
            Self::Network => "network",
            Self::History => "history",
            Self::Users => "users",
            Self::Details => "details",
            Self::Services => "services",
            Self::Settings => "settings",
        }
    }

    /// `pageMeta`: eyebrow, title and search placeholder.
    pub fn meta(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Processes => ("SYSTEM ACTIVITY", "Processes", "Search processes"),
            Self::Performance => ("LIVE TELEMETRY", "Performance", "Search resources"),
            Self::Network => ("CONNECTION INTELLIGENCE", "Network", "Search applications, addresses, or ports"),
            Self::History => ("SESSION INSIGHTS", "App history", "Search history"),
            Self::Users => ("ACTIVE SESSIONS", "Users", "Search users"),
            Self::Details => ("ADVANCED VIEW", "Details", "Search details"),
            Self::Services => ("WINDOWS SERVICES", "Services", "Search services"),
            Self::Settings => ("PREFERENCES", "Settings", "Search settings"),
        }
    }

    /// Navigation glyph and label.
    pub fn nav(self) -> (&'static str, &'static str) {
        match self {
            Self::Processes => ("◫", "Processes"),
            Self::Performance => ("⌁", "Performance"),
            Self::Network => ("⇄", "Network"),
            Self::History => ("◴", "App history"),
            Self::Users => ("♙", "Users"),
            Self::Details => ("≡", "Details"),
            Self::Services => ("◇", "Services"),
            Self::Settings => ("⚙", "Settings"),
        }
    }

    pub fn is_live(self) -> bool {
        matches!(self, Self::Processes | Self::Performance | Self::Network | Self::History | Self::Details)
    }

    pub fn is_searchable(self) -> bool {
        matches!(self, Self::Processes | Self::Network | Self::History | Self::Details | Self::Services)
    }
}

// ---------------------------------------------------------------------------
// View models
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct HistoryEntry {
    pub name: String,
    pub cpu_seconds: f64,
    pub peak_memory: f64,
    pub memory: f64,
    pub peak_gpu: f64,
    pub network: f64,
    pub read: f64,
    pub write: f64,
    pub disk: f64,
    pub pid: u32,
}

impl HistoryEntry {
    pub fn value(&self, key: &str) -> f64 {
        match key {
            "cpuSeconds" => self.cpu_seconds,
            "peakMemory" => self.peak_memory,
            "memory" => self.memory,
            "peakGpu" => self.peak_gpu,
            "network" => self.network,
            "read" => self.read,
            "write" => self.write,
            "disk" => self.disk,
            "pid" => self.pid as f64,
            _ => 0.0,
        }
    }
}

/// A row of the Processes table: an app with its children, a child, or a background process.
#[derive(Clone, Debug)]
pub struct ProcessRow {
    pub process: Process,
    pub children: Vec<Process>,
    pub is_child: bool,
}

#[derive(Clone, Debug)]
pub struct NetworkGroup {
    pub key: String,
    pub name: String,
    pub path: String,
    pub pid: u32,
    pub is_app: bool,
    pub paths: Vec<String>,
    pub pids: Vec<u32>,
    pub connections: Vec<(usize, NetworkConnection)>,
    pub download: f64,
    pub upload: f64,
    pub network: f64,
    pub policies: Vec<NetworkPolicy>,
}

#[derive(Default)]
pub struct Series {
    pub cpu: Vec<f64>,
    pub cpu_cores: Vec<Vec<f64>>,
    pub memory: Vec<f64>,
    pub network: Vec<f64>,
    pub network_down: Vec<f64>,
    pub network_up: Vec<f64>,
    pub disks: HashMap<String, Vec<f64>>,
    pub gpu: HashMap<usize, Vec<f64>>,
    pub gpu_engines: HashMap<usize, HashMap<String, Vec<f64>>>,
}

fn push(series: &mut Vec<f64>, value: f64) {
    series.push(value);
    while series.len() > SERIES_LENGTH {
        series.remove(0);
    }
}

pub struct ToastItem {
    pub message: String,
    pub error: bool,
    pub created: Instant,
}

impl ToastItem {
    pub fn lifetime(&self) -> Duration {
        Duration::from_millis(if self.error { 12000 } else { 3600 })
    }
}

#[derive(Default)]
pub struct RunModal {
    pub command: String,
    pub admin: bool,
    pub focus: bool,
}

pub struct DetailModal {
    pub pid: u32,
    pub name: String,
    pub description: String,
    pub icon_name: String,
    pub entries: Vec<(String, String, bool)>,
    pub path: Option<String>,
    pub icon_available: bool,
    pub icon_override: bool,
    pub icon_source: String,
    pub icon_status: String,
    pub choosing: bool,
    pub resetting: bool,
}

pub struct AffinityModal {
    pub target: Scheduling,
    pub selected: Vec<bool>,
    pub priority: String,
    pub persistent_affinity: bool,
    pub persistent_priority: bool,
    pub applying: bool,
}

pub struct PolicyModal {
    pub name: String,
    pub pid: u32,
    pub paths: Vec<String>,
    pub block: String,
    pub priority: String,
    pub upload: String,
    pub upload_unit: String,
    pub download: String,
    pub download_unit: String,
    pub has_policy: bool,
    pub saving: bool,
    pub removing: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct MenuAnchor {
    pub pos: Pos2,
}

#[derive(Clone, Debug)]
pub enum Confirm {
    EndProcess { pid: u32, tree: bool },
    StopEngine,
    DisableNetwork,
    ReplaceTaskManager,
    CloseConnection(NetworkConnection),
}

/// Column drag or resize in progress on a customizable table header.
#[derive(Clone, Debug)]
pub enum HeaderGesture {
    Resize { table: Table, column: String, start_x: f32, start_width: f32, widths: Vec<(String, f32)>, width: f32 },
    Drag { table: Table, column: String },
}

// ---------------------------------------------------------------------------
// Events from worker threads
// ---------------------------------------------------------------------------

pub enum Event {
    Snapshot { page: Page, scheduled: bool, result: Result<Snapshot, String> },
    StaticInfo { info: StaticInfo, attempt: u32 },
    GpuMetrics(Vec<GpuMetric>),
    ProcessIcons(HashMap<u32, Icon>),
    DetailIcon { pid: u32, icon: Option<Icon> },
    FileIcons(HashMap<String, Icon>),
    Users(Vec<User>),
    Services { list: Vec<Service>, reset: bool },
    ServiceControlled { name: String, action: String, result: Result<(), String> },
    Network {
        connections: Vec<NetworkConnection>,
        policies: Vec<NetworkPolicy>,
        driver: DriverStatus,
        traffic: Vec<TrafficItem>,
        snapshot: Option<Snapshot>,
    },
    DriverStatus(DriverStatus),
    EngineAutostart(Result<(DriverStatus, bool), String>),
    NetworkEnabled { with_driver: bool, result: Result<Option<DriverStatus>, String> },
    EngineStopped(Result<DriverStatus, String>),
    NetworkDisabled(Result<(), String>),
    PoliciesApplied { count: usize, result: Result<Vec<NetworkPolicy>, String> },
    PoliciesRemoved { paths: Vec<String>, result: Result<(), String> },
    ConnectionClosed(Result<(), String>),
    AqmChanged { label: String, driver: DriverStatus },
    Behavior { replacement: TaskManagerReplacement },
    TaskManagerSet(Result<TaskManagerReplacement, TaskManagerReplacement>, String, bool),
    UpdateChecked { result: Result<Option<crate::updater::UpdateInfo>, String>, manual: bool },
    UpdateDownloaded(Result<std::path::PathBuf, String>),
    Detail { pid: u32, result: Result<ProcessDetail, String> },
    Scheduling { pid: u32, result: Result<Scheduling, String> },
    SchedulingApplied(Result<Scheduling, String>),
    ProcessEnded { pid: u32, result: Result<(), String> },
    IconChosen { pid: u32, result: Result<IconChoice, String> },
    IconReset { pid: u32, result: Result<String, String> },
    Companion(bool),
    TaskRun(Result<(), String>),
    Confirmed { confirm: Confirm, accepted: bool },
    Toast { message: String, error: bool },
}

pub enum UiEvent {
    Show,
    Quit,
}

// ---------------------------------------------------------------------------
// Application
// ---------------------------------------------------------------------------

pub struct PulseApp {
    pub backend: Backend<Event>,
    pub settings: UiSettings,
    pub behavior: Behavior,
    pub theme: Theme,
    pub version: String,

    pub page: Page,
    pub search_input: String,
    pub search: String,
    pub search_focus: bool,
    pub snapshot: Option<Snapshot>,
    pub static_info: StaticInfo,
    pub selected_pid: Option<u32>,
    pub series: Series,
    pub history: Vec<HistoryEntry>,
    history_index: HashMap<String, usize>,

    pub interval: u64,
    refreshing: bool,
    refresh_pending: bool,
    scheduled_at: Option<Instant>,
    scheduled_started: Option<Instant>,

    pub process_filter: String,
    pub background_limit: usize,
    pub history_limit: usize,
    pub detail_limit: usize,
    pub service_limit: usize,
    pub network_limit: usize,
    pub expanded_groups: HashSet<u32>,
    pub performance_resource: String,
    pub cpu_graph_mode: String,

    pub process_icons: HashMap<u32, TextureHandle>,
    process_icon_names: HashMap<u32, String>,
    icon_attempts: HashMap<u32, u32>,
    icon_refreshes: u32,
    pub file_icons: HashMap<String, TextureHandle>,
    pub brand_icon: Option<TextureHandle>,

    pub gpu_metrics: Vec<GpuMetric>,
    gpu_refreshing: bool,
    last_gpu_refresh: Option<Instant>,
    native_gpu_engine_names: HashMap<usize, Vec<String>>,
    pub gpu_engine_selections: std::collections::BTreeMap<String, Vec<String>>,

    pub users: Option<Vec<User>>,
    pub users_loading: bool,
    pub account_name: String,
    pub account_initial: String,
    pub account_image: Option<String>,
    pub services: Vec<Service>,
    pub services_loaded: bool,
    pub services_loading: bool,

    pub network_connections: Vec<NetworkConnection>,
    pub network_traffic: Vec<TrafficItem>,
    pub network_policies: Vec<NetworkPolicy>,
    pub network_driver: DriverStatus,
    pub network_loading: bool,
    pub network_last_refresh: Option<(Instant, String)>,
    pub network_expanded: Option<String>,
    pub network_sort: String,
    pub network_rendered: Vec<NetworkGroup>,
    pub network_engine_open: bool,
    pub network_toggle_busy: bool,
    pub closing_connection: Option<usize>,

    pub task_manager: TaskManagerReplacement,
    pub task_manager_busy: Option<String>,
    pub update_status: String,
    pub update_info: Option<crate::updater::UpdateInfo>,
    pub update_progress: Option<std::sync::Arc<std::sync::atomic::AtomicU64>>,
    pub accent_hex: String,
    pub background_hex: String,

    pub alert: Option<String>,
    pub toasts: Vec<ToastItem>,
    pub context_menu: Option<MenuAnchor>,
    pub column_manager: Option<(Table, MenuAnchor)>,
    pub header_gesture: Option<HeaderGesture>,
    pub header_gesture_finished: Option<Instant>,
    pub run_modal: Option<RunModal>,
    pub detail_modal: Option<DetailModal>,
    pub affinity_modal: Option<AffinityModal>,
    pub policy_modal: Option<PolicyModal>,
    pub driver_modal: bool,
    pub system_monitor_modal: bool,
    pub confirm_open: bool,

    pub window_hidden: bool,
    pub minimized: bool,
    pub maximized: bool,
    pub width: f32,
    exiting: bool,
    tray: Option<tray_icon::TrayIcon>,
    ui_sender: Sender<UiEvent>,
    ui_events: Receiver<UiEvent>,
    started_at: Instant,
    start_hidden: bool,
    always_on_top_applied: Option<bool>,
    _instance: Arc<InstanceGuard>,
}

impl PulseApp {
    pub fn new(
        context: &eframe::CreationContext<'_>,
        shared: Arc<Shared>,
        settings: UiSettings,
        behavior: Behavior,
        instance: Arc<InstanceGuard>,
        start_hidden: bool,
    ) -> Self {
        crate::theme::install_fonts(&context.egui_ctx);
        let backend = Backend::new(shared);
        backend.set_context(context.egui_ctx.clone());
        let (ui_sender, ui_events) = std::sync::mpsc::channel();
        {
            let sender = ui_sender.clone();
            let ctx = context.egui_ctx.clone();
            let guard = Arc::clone(&instance);
            std::thread::spawn(move || {
                loop {
                    if guard.wait_for_show(250) {
                        if sender.send(UiEvent::Show).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                    }
                    if guard.quit_requested() {
                        let _ = sender.send(UiEvent::Quit);
                        ctx.request_repaint();
                    }
                }
            });
        }
        let theme = Theme::from_settings(&settings);
        let brand_icon = Some(crate::widgets::texture(&context.egui_ctx, "pulse-mark", &crate::icons::pulse_mark()));
        let page = Page::from_key(&settings.last_page).unwrap_or(Page::Processes);
        let mut app = Self {
            theme,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            page,
            search_input: String::new(),
            search: String::new(),
            search_focus: false,
            snapshot: None,
            static_info: StaticInfo::default(),
            selected_pid: None,
            series: Series::default(),
            history: Vec::new(),
            history_index: HashMap::new(),
            interval: settings.interval,
            refreshing: false,
            refresh_pending: false,
            scheduled_at: None,
            scheduled_started: None,
            process_filter: settings.process_filter.clone(),
            background_limit: PAGE_SIZE,
            history_limit: PAGE_SIZE,
            detail_limit: PAGE_SIZE,
            service_limit: PAGE_SIZE,
            network_limit: PAGE_SIZE,
            expanded_groups: HashSet::new(),
            performance_resource: settings.performance_resource.clone(),
            cpu_graph_mode: settings.cpu_graph_mode.clone(),
            process_icons: HashMap::new(),
            process_icon_names: HashMap::new(),
            icon_attempts: HashMap::new(),
            icon_refreshes: 0,
            file_icons: HashMap::new(),
            brand_icon,
            gpu_metrics: Vec::new(),
            gpu_refreshing: false,
            last_gpu_refresh: None,
            native_gpu_engine_names: HashMap::new(),
            gpu_engine_selections: settings.gpu_engine_selections.clone(),
            users: None,
            users_loading: false,
            account_name: "This PC".into(),
            account_initial: "U".into(),
            account_image: None,
            services: Vec::new(),
            services_loaded: false,
            services_loading: false,
            network_connections: Vec::new(),
            network_traffic: Vec::new(),
            network_policies: Vec::new(),
            network_driver: DriverStatus::default(),
            network_loading: false,
            network_last_refresh: None,
            network_expanded: None,
            network_sort: settings.network_sort.key.clone(),
            network_rendered: Vec::new(),
            network_engine_open: false,
            network_toggle_busy: false,
            closing_connection: None,
            task_manager: TaskManagerReplacement {
                message: "Checking Windows configuration…".into(),
                ..Default::default()
            },
            task_manager_busy: None,
            update_status: "Loading installed version…".into(),
            update_info: None,
            update_progress: None,
            accent_hex: settings.accent.to_uppercase(),
            background_hex: settings.background_color.to_uppercase(),
            alert: None,
            toasts: Vec::new(),
            context_menu: None,
            column_manager: None,
            header_gesture: None,
            header_gesture_finished: None,
            run_modal: None,
            detail_modal: None,
            affinity_modal: None,
            policy_modal: None,
            driver_modal: false,
            system_monitor_modal: false,
            confirm_open: false,
            window_hidden: start_hidden,
            minimized: false,
            maximized: false,
            width: 1440.0,
            exiting: false,
            tray: None,
            ui_sender,
            ui_events,
            started_at: Instant::now(),
            start_hidden,
            always_on_top_applied: None,
            _instance: instance,
            backend,
            settings,
            behavior,
        };
        if start_hidden || app.behavior.minimize_to_tray {
            app.create_tray(&context.egui_ctx);
        }
        app.init();
        app
    }

    pub fn shared(&self) -> &Arc<Shared> {
        &self.backend.shared
    }

    // -- init ---------------------------------------------------------------

    fn init(&mut self) {
        self.navigate(self.page);
        self.schedule_refresh();
        self.start_packet_engine_on_launch();
        self.load_behavior();
        self.load_static_info(0);
        self.load_users();
        self.refresh_snapshot(true, false);
    }

    fn load_behavior(&mut self) {
        self.update_status = format!("SiR Task Manager {} is installed", self.version);
        self.backend.spawn(move |_| Event::Behavior { replacement: backend::task_manager_status() });
        if self.behavior.auto_check_updates {
            self.backend.spawn(|_| Event::UpdateChecked { result: crate::updater::check(), manual: false });
        }
    }

    fn start_packet_engine_on_launch(&mut self) {
        if !self.settings.network_tools_enabled || !self.settings.network_start_engine_on_launch {
            return;
        }
        self.backend.spawn(|shared| {
            let status = network::driver_status(shared);
            if status.running {
                return Event::EngineAutostart(Ok((status, false)));
            }
            Event::EngineAutostart(network::install_driver(shared).map(|status| (status, true)))
        });
    }

    // -- settings -------------------------------------------------------------

    /// `saveSettings`.
    pub fn save_settings(&mut self) {
        self.settings.interval = self.interval;
        self.settings.cpu_graph_mode = self.cpu_graph_mode.clone();
        self.settings.gpu_engine_selections = self.gpu_engine_selections.clone();
        self.settings.last_page = self.page.key().into();
        self.settings.performance_resource = self.performance_resource.clone();
        self.settings.process_filter = self.process_filter.clone();
        self.settings.network_sort = Sort::new(&self.network_sort, if self.network_sort == "name" { 1 } else { -1 });
        self.settings.save(&self.shared().config_dir);
        self.shared().set_network_flags(self.settings.network_tools_enabled, &self.settings.network_aqm_profile);
        self.theme = Theme::from_settings(&self.settings);
    }

    pub fn toast(&mut self, message: impl Into<String>, error: bool) {
        let mut message: String = message.into();
        for prefix in ["Error: "] {
            if let Some(rest) = message.strip_prefix(prefix) {
                message = rest.to_owned();
            }
        }
        message = message.trim().to_owned();
        if message.starts_with("Command failed:") && message.contains("-EncodedCommand") {
            message =
                "The Windows administrator operation failed. The full diagnostic was saved to pulse-diagnostics.log."
                    .into();
        }
        self.toasts.push(ToastItem { message, error, created: Instant::now() });
    }

    pub fn apply_accent(&mut self, value: &str, persist: bool) -> bool {
        let Some(normalized) = crate::settings::normalize_hex_color(value) else {
            if persist {
                self.toast("Enter a valid hex colour, for example #6FE4B5.", true);
            }
            return false;
        };
        self.settings.accent = normalized.clone();
        self.accent_hex = normalized.to_uppercase();
        if persist {
            self.save_settings();
        }
        true
    }

    pub fn apply_background(&mut self, value: &str, persist: bool) -> bool {
        let Some(normalized) = crate::settings::normalize_hex_color(value) else {
            if persist {
                self.toast("Enter a valid hex colour, for example #090B0E.", true);
            }
            return false;
        };
        self.settings.background_color = normalized.clone();
        self.background_hex = normalized.to_uppercase();
        if persist {
            self.save_settings();
        }
        true
    }

    pub fn apply_theme(&mut self, theme: &str) {
        self.settings.theme = if theme == "light" { "light".into() } else { "dark".into() };
        self.save_settings();
    }

    // -- navigation ---------------------------------------------------------

    pub fn navigate(&mut self, page: Page) {
        self.page = page;
        self.search.clear();
        self.search_input.clear();
        self.save_settings();
        match page {
            Page::Services => self.service_limit = PAGE_SIZE,
            Page::History => self.history_limit = PAGE_SIZE,
            Page::Details => self.detail_limit = PAGE_SIZE,
            Page::Processes => self.background_limit = PAGE_SIZE,
            Page::Network => self.network_limit = PAGE_SIZE,
            _ => {}
        }
        match page {
            Page::Network => {
                self.refresh_driver_status();
                if self.settings.network_tools_enabled {
                    self.load_network(true);
                }
            }
            Page::Settings => self.refresh_driver_status(),
            Page::Users => self.load_users(),
            Page::Services if !self.services_loaded => self.load_services(true),
            _ if page.is_live() => {
                self.refresh_snapshot(true, false);
            }
            _ => {}
        }
    }

    pub fn set_search(&mut self, value: String) {
        self.search = value.trim().to_owned();
        match self.page {
            Page::Processes => self.background_limit = PAGE_SIZE,
            Page::Details => self.detail_limit = PAGE_SIZE,
            Page::History => self.history_limit = PAGE_SIZE,
            Page::Network => self.network_limit = PAGE_SIZE,
            Page::Services => self.service_limit = PAGE_SIZE,
            _ => {}
        }
    }

    // -- refresh loop -------------------------------------------------------

    pub fn schedule_refresh(&mut self) {
        self.scheduled_started = None;
        self.scheduled_at = (self.interval > 0).then(Instant::now);
    }

    pub fn document_hidden(&self) -> bool {
        self.window_hidden || self.minimized
    }

    /// `refreshSnapshot`; returns whether a request was started.
    pub fn refresh_snapshot(&mut self, force: bool, scheduled: bool) -> bool {
        if self.refreshing {
            if force {
                self.refresh_pending = true;
            }
            return false;
        }
        if !force
            && (self.interval == 0
                || !self.page.is_live()
                || (self.settings.pause_when_hidden && self.document_hidden()))
        {
            return false;
        }
        let page = self.page;
        if page == Page::Network {
            if self.settings.network_tools_enabled {
                return self.load_network(false);
            }
            return false;
        }
        self.refreshing = true;
        let include_gpu_engines = page == Page::Performance && self.performance_resource.starts_with("gpu-");
        let columns = |table: Table| self.settings.columns(table).clone();
        let gpu_column = |table: Table| columns(table).iter().any(|id| id == "gpu" || id == "vram");
        let include_process_gpu = (page == Page::Processes && gpu_column(Table::Processes))
            || (page == Page::Details && gpu_column(Table::Details))
            || (page == Page::History && columns(Table::History).iter().any(|id| id == "peakGpu"));
        let scheduling = |table: Table| columns(table).iter().any(|id| id == "priority" || id == "affinity");
        let include_process_scheduling =
            (page == Page::Processes && scheduling(Table::Processes)) || (page == Page::Details && scheduling(Table::Details));
        let options = SnapshotOptions {
            page: page.key(),
            include_process_gpu,
            include_process_scheduling,
            include_gpu_engines,
        };
        self.backend.spawn(move |shared| Event::Snapshot {
            page,
            scheduled,
            result: backend::snapshot(shared, options),
        });
        true
    }

    fn drive_schedule(&mut self, ctx: &egui::Context) {
        if self.interval == 0 {
            self.scheduled_at = None;
            return;
        }
        let Some(at) = self.scheduled_at else {
            if self.scheduled_started.is_none() {
                self.scheduled_at = Some(Instant::now());
            }
            return;
        };
        let now = Instant::now();
        if now >= at {
            self.scheduled_at = None;
            if self.refresh_snapshot(false, true) {
                self.scheduled_started = Some(now);
                if self.page == Page::Network {
                    // Network loads resolve through their own event; schedule the next tick now.
                    self.scheduled_started = None;
                    self.scheduled_at = Some(now + Duration::from_millis(self.interval));
                }
            } else {
                self.scheduled_at = Some(now + Duration::from_millis(self.interval));
            }
        } else {
            ctx.request_repaint_after(at - now);
        }
    }

    fn finish_scheduled(&mut self) {
        if let Some(started) = self.scheduled_started.take()
            && self.interval > 0
        {
            self.scheduled_at = Some(started + Duration::from_millis(self.interval));
        }
    }

    fn on_snapshot(&mut self, page: Page, scheduled: bool, result: Result<Snapshot, String>) {
        self.refreshing = false;
        if scheduled {
            self.finish_scheduled();
        }
        match result {
            Ok(snapshot) => {
                if self.page == page && self.page.is_live() {
                    if matches!(page, Page::Processes | Page::Details | Page::History) {
                        self.reconcile_icons(&snapshot.processes);
                    }
                    if !snapshot.gpu_engines.is_empty() {
                        let adapters = snapshot.gpu_engines.clone();
                        self.apply_native_gpu_metrics(&adapters);
                    }
                    self.update_series(&snapshot);
                    if page == Page::History {
                        self.update_history(&snapshot);
                    }
                    self.snapshot = Some(snapshot);
                    if matches!(page, Page::Processes | Page::Details | Page::History) {
                        let visible = self.visible_processes_for_icons();
                        self.refresh_process_icons(visible);
                    }
                    if matches!(page, Page::Processes | Page::Performance)
                        && self.last_gpu_refresh.is_none_or(|time| time.elapsed() >= Duration::from_secs(60))
                    {
                        self.refresh_gpu_metrics();
                    }
                    self.alert = None;
                }
            }
            Err(error) => self.alert = Some(format!("Live data could not be refreshed: {error}")),
        }
        if self.refresh_pending {
            self.refresh_pending = false;
            self.refresh_snapshot(true, false);
        }
    }

    fn update_series(&mut self, snapshot: &Snapshot) {
        let memory_percent =
            if snapshot.memory.total > 0.0 { snapshot.memory.used / snapshot.memory.total * 100.0 } else { 0.0 };
        let series = &mut self.series;
        push(&mut series.cpu, snapshot.cpu);
        push(&mut series.memory, memory_percent);
        push(&mut series.network, snapshot.network.received + snapshot.network.sent);
        push(&mut series.network_down, snapshot.network.received);
        push(&mut series.network_up, snapshot.network.sent);
        for (index, value) in snapshot.cpu_cores.iter().enumerate() {
            if series.cpu_cores.len() <= index {
                series.cpu_cores.resize_with(index + 1, Vec::new);
            }
            push(&mut series.cpu_cores[index], *value);
        }
        for disk in &snapshot.disks {
            push(series.disks.entry(disk.name.clone()).or_default(), disk.activity);
        }
    }

    fn update_history(&mut self, snapshot: &Snapshot) {
        let seconds = (self.interval as f64 / 1000.0).max(1.0);
        for process in snapshot.processes.iter() {
            let key = friendly_name(&process.name);
            let index = *self.history_index.entry(key.clone()).or_insert_with(|| {
                self.history.push(HistoryEntry { name: key.clone(), ..Default::default() });
                self.history.len() - 1
            });
            let entry = &mut self.history[index];
            entry.cpu_seconds += process.cpu / 100.0 * seconds;
            entry.peak_memory = entry.peak_memory.max(process.memory);
            entry.memory = process.memory;
            entry.peak_gpu = entry.peak_gpu.max(process.gpu);
            entry.network += process.network * seconds;
            entry.read += process.read * seconds;
            entry.write += process.write * seconds;
            entry.disk = entry.read + entry.write;
            entry.pid = process.pid;
        }
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.history_index.clear();
        self.toast("App history cleared", false);
    }

    // -- process views --------------------------------------------------------

    fn matches_search(&self, process: &Process) -> bool {
        let query = self.search.to_lowercase();
        query.is_empty()
            || friendly_name(&process.name).to_lowercase().contains(&query)
            || process.pid.to_string().contains(&query)
    }

    pub fn searched_processes(&self) -> Vec<Process> {
        let Some(snapshot) = &self.snapshot else { return Vec::new() };
        snapshot.processes.iter().filter(|process| self.matches_search(process)).cloned().collect()
    }

    pub fn sort_processes(processes: &mut [Process], sort: &Sort) {
        let key = sort.key.as_str();
        let direction = sort.direction;
        if key == "name" {
            processes.sort_by_cached_key(|process| friendly_name(&process.name).to_lowercase());
            if direction < 0 {
                stable_reverse(processes, |process| friendly_name(&process.name).to_lowercase());
            }
            return;
        }
        let value = |process: &Process| -> f64 {
            match key {
                "disk" => process.read + process.write,
                "network" => process.network_received + process.network_sent,
                "priority" => match process.priority.as_deref() {
                    Some("Idle") => 0.0,
                    Some("BelowNormal") => 1.0,
                    Some("Normal") => 2.0,
                    Some("AboveNormal") => 3.0,
                    Some("High") => 4.0,
                    _ => -1.0,
                },
                "affinity" => process
                    .affinity_mask
                    .as_deref()
                    .and_then(parse_mask)
                    .map(|mask| mask.count_ones() as f64)
                    .unwrap_or(0.0),
                "pid" => process.pid as f64,
                "cpu" => process.cpu,
                "gpu" => process.gpu,
                "vram" => process.vram,
                "memory" => process.memory,
                "read" => process.read,
                "write" => process.write,
                "threads" => process.threads,
                "handles" => process.handles,
                _ => 0.0,
            }
        };
        processes.sort_by(|a, b| {
            let ordering = value(a).partial_cmp(&value(b)).unwrap_or(std::cmp::Ordering::Equal);
            if direction < 0 { ordering.reverse() } else { ordering }
        });
    }

    /// `groupedProcessView`: apps (with child processes) and background processes.
    pub fn grouped_processes(&self) -> (Vec<ProcessRow>, Vec<Process>) {
        let Some(snapshot) = &self.snapshot else { return (Vec::new(), Vec::new()) };
        let processes = &snapshot.processes;
        let by_pid: HashMap<u32, &Process> = processes.iter().map(|process| (process.pid, process)).collect();
        let mut children_by_app: HashMap<u32, Vec<Process>> = HashMap::new();
        let mut grouped_children = HashSet::new();
        for process in processes.iter() {
            if process.is_app {
                continue;
            }
            let mut parent_pid = process.parent_pid;
            let mut visited = HashSet::from([process.pid]);
            let mut depth = 0;
            while parent_pid > 0 && depth < 12 && !visited.contains(&parent_pid) {
                visited.insert(parent_pid);
                let Some(parent) = by_pid.get(&parent_pid) else { break };
                if parent.is_app {
                    children_by_app.entry(parent_pid).or_default().push(process.clone());
                    grouped_children.insert(process.pid);
                    break;
                }
                parent_pid = parent.parent_pid;
                depth += 1;
            }
        }
        let sort = self.settings.sort(Table::Processes).clone();
        let mut apps: Vec<ProcessRow> = processes
            .iter()
            .filter(|process| process.is_app)
            .filter_map(|process| {
                let mut children = children_by_app.get(&process.pid).cloned().unwrap_or_default();
                let mut row = process.clone();
                let members: Vec<&Process> = std::iter::once(process).chain(children.iter()).collect();
                row.cpu = members.iter().map(|item| item.cpu).sum::<f64>().min(100.0);
                row.gpu = members.iter().map(|item| item.gpu).fold(0.0, f64::max);
                row.vram = members.iter().map(|item| item.vram).sum();
                row.memory = members.iter().map(|item| item.memory).sum();
                row.read = members.iter().map(|item| item.read).sum();
                row.write = members.iter().map(|item| item.write).sum();
                row.network_received = members.iter().map(|item| item.network_received).sum();
                row.network_sent = members.iter().map(|item| item.network_sent).sum();
                row.threads = members.iter().map(|item| item.threads).sum();
                row.handles = members.iter().map(|item| item.handles).sum();
                row.process_count = members.len();
                let visible = self.matches_search(process) || children.iter().any(|child| self.matches_search(child));
                Self::sort_processes(&mut children, &sort);
                visible.then_some(ProcessRow { process: row, children, is_child: false })
            })
            .collect();
        let mut background: Vec<Process> = processes
            .iter()
            .filter(|process| !process.is_app && !grouped_children.contains(&process.pid) && self.matches_search(process))
            .cloned()
            .collect();
        if self.process_filter == "background" {
            apps.clear();
        } else {
            let mut ordered: Vec<Process> = apps.iter().map(|row| row.process.clone()).collect();
            Self::sort_processes(&mut ordered, &sort);
            let mut by_pid: HashMap<u32, ProcessRow> = apps.drain(..).map(|row| (row.process.pid, row)).collect();
            apps = ordered.iter().filter_map(|process| by_pid.remove(&process.pid)).collect();
        }
        if self.process_filter == "apps" {
            background.clear();
        } else {
            Self::sort_processes(&mut background, &sort);
        }
        (apps, background)
    }

    pub fn detail_processes(&self) -> Vec<Process> {
        let mut processes = self.searched_processes();
        Self::sort_processes(&mut processes, self.settings.sort(Table::Details));
        processes
    }

    pub fn history_rows(&self) -> Vec<HistoryEntry> {
        let query = self.search.to_lowercase();
        let sort = self.settings.sort(Table::History);
        let mut rows: Vec<HistoryEntry> =
            self.history.iter().filter(|entry| entry.name.to_lowercase().contains(&query)).cloned().collect();
        if sort.key == "name" {
            rows.sort_by_cached_key(|entry| entry.name.to_lowercase());
            if sort.direction < 0 {
                stable_reverse(&mut rows, |entry| entry.name.to_lowercase());
            }
        } else {
            let key = sort.key.clone();
            rows.sort_by(|a, b| {
                let ordering = a.value(&key).partial_cmp(&b.value(&key)).unwrap_or(std::cmp::Ordering::Equal);
                if sort.direction < 0 { ordering.reverse() } else { ordering }
            });
        }
        rows
    }

    pub fn find_process(&self, pid: u32) -> Option<Process> {
        self.snapshot.as_ref()?.processes.iter().find(|process| process.pid == pid).cloned()
    }

    pub fn logical_processors(&self) -> usize {
        self.static_info.logical_or_default()
    }

    pub fn affinity_text(&self, mask: Option<&str>) -> String {
        format_affinity(mask, self.logical_processors())
    }

    // -- icons ----------------------------------------------------------------

    fn reconcile_icons(&mut self, processes: &[Process]) {
        let live: HashSet<u32> = processes.iter().map(|process| process.pid).collect();
        let stale: Vec<u32> = self.process_icon_names.keys().copied().filter(|pid| !live.contains(pid)).collect();
        for pid in stale {
            self.process_icon_names.remove(&pid);
            self.process_icons.remove(&pid);
            self.icon_attempts.remove(&pid);
        }
    }

    fn visible_processes_for_icons(&self) -> Vec<(u32, String, bool)> {
        let entry = |process: &Process| (process.pid, process.name.clone(), process.is_app);
        match self.page {
            Page::Processes => {
                let (apps, background) = self.grouped_processes();
                let mut result = Vec::new();
                for row in &apps {
                    result.push(entry(&row.process));
                    if self.expanded_groups.contains(&row.process.pid) {
                        result.extend(row.children.iter().map(entry));
                    }
                }
                result.extend(background.iter().take(self.background_limit).map(entry));
                result
            }
            Page::Details => self.detail_processes().iter().take(self.detail_limit).map(entry).collect(),
            Page::History => {
                let mut sorted = self.history.clone();
                sorted.sort_by(|a, b| b.cpu_seconds.partial_cmp(&a.cpu_seconds).unwrap_or(std::cmp::Ordering::Equal));
                let pids: HashSet<u32> = sorted.iter().take(self.history_limit).map(|entry| entry.pid).collect();
                self.snapshot
                    .as_ref()
                    .map(|snapshot| snapshot.processes.iter().filter(|p| pids.contains(&p.pid)).map(entry).collect())
                    .unwrap_or_default()
            }
            _ => Vec::new(),
        }
    }

    /// `refreshProcessIcons`.
    pub fn refresh_process_icons(&mut self, processes: Vec<(u32, String, bool)>) {
        if self.icon_refreshes > 0 {
            return;
        }
        let mut candidates = Vec::new();
        for (pid, name, is_app) in processes {
            let identity = process_identity(&name);
            if self.process_icon_names.get(&pid).is_some_and(|known| *known != identity) {
                self.process_icons.remove(&pid);
                self.icon_attempts.remove(&pid);
            }
            self.process_icon_names.insert(pid, identity);
            let attempts = self.icon_attempts.get(&pid).copied().unwrap_or(0);
            if !self.process_icons.contains_key(&pid) && attempts < if is_app { 3 } else { 1 } {
                candidates.push((pid, attempts, is_app));
            }
        }
        candidates.sort_by_key(|(_, attempts, _)| *attempts);
        let mut seen = HashSet::new();
        let batch: Vec<(u32, bool)> = candidates
            .into_iter()
            .filter(|(pid, _, _)| seen.insert(*pid))
            .take(24)
            .map(|(pid, _, is_app)| (pid, is_app))
            .collect();
        for (pid, _) in &batch {
            *self.icon_attempts.entry(*pid).or_insert(0) += 1;
        }
        if batch.is_empty() {
            return;
        }
        self.icon_refreshes += 1;
        self.backend.spawn(move |shared| {
            crate::icons::init_com();
            Event::ProcessIcons(shared.icons.process_icons(&batch))
        });
    }

    fn set_icon(&mut self, ctx: &egui::Context, pid: u32, icon: &Icon) {
        let texture = crate::widgets::texture(ctx, &format!("process-icon-{pid}"), icon);
        self.process_icons.insert(pid, texture);
    }

    fn icon_family(&self, pid: u32) -> Vec<Process> {
        let Some(snapshot) = &self.snapshot else { return Vec::new() };
        let Some(selected) = snapshot.processes.iter().find(|process| process.pid == pid) else {
            return Vec::new();
        };
        let identity = process_identity(&selected.name);
        if identity.is_empty() {
            return vec![selected.clone()];
        }
        snapshot.processes.iter().filter(|process| process_identity(&process.name) == identity).cloned().collect()
    }

    fn refresh_icon_family(&mut self, ctx: &egui::Context, pid: u32, icon: Option<&Icon>) {
        let family = self.icon_family(pid);
        for process in &family {
            match icon {
                Some(icon) => self.set_icon(ctx, process.pid, icon),
                None => {
                    self.process_icons.remove(&process.pid);
                }
            }
            self.icon_attempts.remove(&process.pid);
        }
        if icon.is_none() {
            self.icon_refreshes = 0;
            self.refresh_process_icons(family.iter().map(|p| (p.pid, p.name.clone(), p.is_app)).collect());
        }
    }

    // -- GPU ------------------------------------------------------------------

    pub fn refresh_gpu_metrics(&mut self) {
        if self.gpu_refreshing {
            return;
        }
        self.gpu_refreshing = true;
        self.last_gpu_refresh = Some(Instant::now());
        self.backend.spawn(|_| Event::GpuMetrics(backend::gpu_metrics()));
    }

    fn on_gpu_metrics(&mut self, sensors: Vec<GpuMetric>) {
        self.gpu_refreshing = false;
        let native = if self.page == Page::Performance {
            self.snapshot.as_ref().map(|snapshot| snapshot.gpu_engines.clone()).unwrap_or_default()
        } else {
            Vec::new()
        };
        let previous = std::mem::take(&mut self.gpu_metrics);
        let count = sensors.len().max(previous.len()).max(native.len());
        let mut metrics = Vec::with_capacity(count);
        for index in 0..count {
            let mut metric = sensors.get(index).cloned().or_else(|| previous.get(index).cloned()).unwrap_or_else(|| {
                GpuMetric {
                    name: self
                        .static_info
                        .gpu
                        .get(index)
                        .map(|gpu| gpu.name.clone())
                        .filter(|name| !name.is_empty())
                        .unwrap_or_else(|| format!("GPU {index}")),
                    has_total: false,
                    ..Default::default()
                }
            });
            if let Some(adapter) = native.get(index) {
                let engines = self.native_gpu_engines(index, &adapter.engines, adapter.utilization);
                metric.utilization = engines.first().map(|engine| engine.value).unwrap_or(adapter.utilization);
                metric.engines = engines;
            }
            metrics.push(metric);
        }
        self.gpu_metrics = metrics;
        if native.is_empty() {
            for index in 0..self.static_info.gpu.len() {
                let gpu = self.gpu_view(index);
                self.record_gpu_sample(index, &gpu);
            }
        }
    }

    fn record_gpu_sample(&mut self, index: usize, metrics: &GpuView) {
        push(self.series.gpu.entry(index).or_default(), metrics.utilization);
        let engines = self.series.gpu_engines.entry(index).or_default();
        for engine in &metrics.engines {
            push(engines.entry(engine.name.clone()).or_default(), engine.value);
        }
    }

    /// `nativeGpuEngines`: "GPU Core" first, then every engine seen so far.
    fn native_gpu_engines(&mut self, index: usize, latest: &[GpuEngine], utilization: f64) -> Vec<GpuEngine> {
        let known = self.native_gpu_engine_names.entry(index).or_default();
        for engine in latest {
            let name = if engine.name.is_empty() { "GPU engine".to_owned() } else { engine.name.clone() };
            if !known.contains(&name) {
                known.push(name);
            }
        }
        let current: HashMap<&str, f64> = latest.iter().map(|engine| (engine.name.as_str(), engine.value)).collect();
        let core = latest
            .iter()
            .find(|engine| engine.name.eq_ignore_ascii_case("3D"))
            .or_else(|| {
                latest.iter().find(|engine| {
                    let words: Vec<&str> = engine.name.split_whitespace().collect();
                    words.contains(&"3D") || engine.name.to_lowercase().contains("graphics")
                })
            });
        let mut engines = vec![GpuEngine { name: "GPU Core".into(), value: core.map(|engine| engine.value).unwrap_or(utilization) }];
        engines.extend(
            known
                .iter()
                .filter(|name| !name.eq_ignore_ascii_case("GPU Core"))
                .map(|name| GpuEngine { name: name.clone(), value: current.get(name.as_str()).copied().unwrap_or(0.0) }),
        );
        engines
    }

    fn apply_native_gpu_metrics(&mut self, adapters: &[crate::model::GpuAdapterLive]) {
        for adapter in adapters {
            let index = adapter.index;
            let engines = self.native_gpu_engines(index, &adapter.engines, adapter.utilization);
            if self.gpu_metrics.len() <= index {
                let static_names: Vec<String> = self.static_info.gpu.iter().map(|gpu| gpu.name.clone()).collect();
                for position in self.gpu_metrics.len()..=index {
                    self.gpu_metrics.push(GpuMetric {
                        name: static_names
                            .get(position)
                            .filter(|name| !name.is_empty())
                            .cloned()
                            .unwrap_or_else(|| format!("GPU {position}")),
                        has_total: false,
                        ..Default::default()
                    });
                }
            }
            let metric = &mut self.gpu_metrics[index];
            metric.utilization = engines.first().map(|engine| engine.value).unwrap_or(adapter.utilization);
            metric.engines = engines;
            let view = GpuView {
                utilization: metric.utilization,
                engines: metric.engines.clone(),
                ..Default::default()
            };
            self.record_gpu_sample(index, &view);
        }
    }

    /// `gpuMetrics(index, gpu)`.
    pub fn gpu_view(&self, index: usize) -> GpuView {
        let gpu = self.static_info.gpu.get(index);
        let metric = self
            .gpu_metrics
            .iter()
            .find(|item| {
                gpu.is_some_and(|gpu| !gpu.name.is_empty() && (item.name.contains(&gpu.name) || gpu.name.contains(&item.name)))
            })
            .or_else(|| (self.gpu_metrics.len() == 1).then(|| &self.gpu_metrics[0]));
        let total = metric.map(|m| m.total).filter(|value| *value != 0.0).unwrap_or_else(|| gpu.map(|g| g.memory).unwrap_or(0.0));
        let used = metric.map(|m| m.used).unwrap_or(0.0);
        let free = match metric {
            Some(m) if m.free != 0.0 => m.free,
            Some(_) => (total - used).max(0.0),
            None => 0.0,
        };
        GpuView {
            available: metric.is_some(),
            utilization: metric.map(|m| m.utilization).unwrap_or(0.0),
            total,
            used,
            free,
            power: metric.map(|m| m.power).unwrap_or(0.0),
            core_clock: metric.map(|m| m.core_clock).unwrap_or(0.0),
            memory_clock: metric.map(|m| m.memory_clock).unwrap_or(0.0),
            engines: metric.map(|m| m.engines.clone()).unwrap_or_default(),
        }
    }

    // -- static info, users, services ---------------------------------------

    fn load_static_info(&mut self, attempt: u32) {
        self.backend.spawn(move |shared| Event::StaticInfo { info: backend::static_info(shared), attempt });
    }

    pub fn load_users(&mut self) {
        self.users_loading = true;
        self.backend.spawn(|_| Event::Users(backend::users()));
    }

    pub fn load_services(&mut self, reset: bool) {
        self.services_loading = true;
        self.backend.spawn(move |_| Event::Services { list: backend::services(), reset });
    }

    pub fn filtered_services(&self) -> Vec<Service> {
        let query = self.search.to_lowercase();
        self.services
            .iter()
            .filter(|service| {
                query.is_empty()
                    || service.name.to_lowercase().contains(&query)
                    || service.display_name.to_lowercase().contains(&query)
            })
            .cloned()
            .collect()
    }

    pub fn control_service(&mut self, name: String, action: &str) {
        let action = action.to_owned();
        self.backend.spawn(move |_| {
            let result = backend::control_service(&name, &action);
            Event::ServiceControlled { name, action, result }
        });
    }

    // -- network --------------------------------------------------------------

    pub fn refresh_driver_status(&mut self) {
        self.backend.spawn(|shared| Event::DriverStatus(network::driver_status(shared)));
    }

    /// `loadNetworkConnections`; returns whether a request was started.
    pub fn load_network(&mut self, force: bool) -> bool {
        if !self.settings.network_tools_enabled || self.network_loading {
            return false;
        }
        let interval = Duration::from_millis(self.settings.network_refresh_interval);
        if !force && self.network_last_refresh.as_ref().is_some_and(|(time, _)| time.elapsed() < interval) {
            return false;
        }
        self.network_loading = true;
        self.refreshing = true;
        self.backend.spawn(|shared| {
            let connections_shared = Arc::clone(shared);
            let connections = std::thread::spawn(move || network::connections(&connections_shared));
            let driver_shared = Arc::clone(shared);
            let driver = std::thread::spawn(move || network::driver_status(&driver_shared));
            let traffic_shared = Arc::clone(shared);
            let traffic = std::thread::spawn(move || network::traffic(&traffic_shared));
            let snapshot = backend::snapshot(
                shared,
                SnapshotOptions { page: "processes", ..Default::default() },
            )
            .ok();
            Event::Network {
                connections: connections.join().unwrap_or_default(),
                policies: shared.policies().into_values().collect(),
                driver: driver.join().unwrap_or_default(),
                traffic: traffic.join().unwrap_or_default(),
                snapshot,
            }
        });
        true
    }

    /// The grouping half of `renderNetworkConnections`.
    pub fn network_groups(&self) -> (Vec<NetworkGroup>, usize, usize) {
        let query = self.search.to_lowercase();
        let policy_map: HashMap<String, &NetworkPolicy> =
            self.network_policies.iter().map(|policy| (policy.path.to_lowercase(), policy)).collect();
        let traffic_map: HashMap<String, &TrafficItem> =
            self.network_traffic.iter().map(|item| (item.path.to_lowercase(), item)).collect();
        let process_map: HashMap<u32, &Process> = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.processes.iter().map(|process| (process.pid, process)).collect())
            .unwrap_or_default();
        let mut groups: Vec<NetworkGroup> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        for (connection_index, connection) in self.network_connections.iter().enumerate() {
            let haystack = format!(
                "{} {} {} {} {} {} {} {} {} {}",
                connection.root_name,
                connection.root_path,
                connection.process_name,
                connection.path,
                connection.local_address,
                connection.local_port,
                connection.remote_address,
                connection.remote_port,
                connection.protocol,
                connection.state
            )
            .to_lowercase();
            if !query.is_empty() && !haystack.contains(&query) {
                continue;
            }
            let root_path = if connection.root_path.is_empty() { connection.path.clone() } else { connection.root_path.clone() };
            let root_pid = if connection.root_pid > 0 { connection.root_pid } else { connection.pid };
            let key = if root_path.is_empty() {
                format!(
                    "{}|{}",
                    if connection.root_name.is_empty() { &connection.process_name } else { &connection.root_name },
                    root_pid
                )
            } else {
                root_path.to_lowercase()
            };
            let position = *index.entry(key.clone()).or_insert_with(|| {
                let name = [&connection.root_name, &connection.process_name]
                    .into_iter()
                    .find(|name| !name.is_empty())
                    .cloned()
                    .unwrap_or_else(|| "System".into());
                groups.push(NetworkGroup {
                    key: key.clone(),
                    name,
                    path: root_path.clone(),
                    pid: root_pid,
                    is_app: connection.root_is_app || connection.is_app,
                    paths: Vec::new(),
                    pids: Vec::new(),
                    connections: Vec::new(),
                    download: 0.0,
                    upload: 0.0,
                    network: 0.0,
                    policies: Vec::new(),
                });
                groups.len() - 1
            });
            let group = &mut groups[position];
            for path in [&connection.path, &root_path] {
                if !path.is_empty() && !group.paths.contains(path) {
                    group.paths.push(path.clone());
                }
            }
            if !group.pids.contains(&connection.pid) {
                group.pids.push(connection.pid);
            }
            group.connections.push((connection_index, connection.clone()));
        }
        for group in &mut groups {
            let mut engine = false;
            for path in &group.paths {
                if let Some(traffic) = traffic_map.get(&path.to_lowercase()) {
                    engine = true;
                    group.download += traffic.download_bps;
                    group.upload += traffic.upload_bps;
                }
            }
            if !engine {
                for pid in &group.pids {
                    if let Some(process) = process_map.get(pid) {
                        group.download += process.network_received;
                        group.upload += process.network_sent;
                    }
                }
            }
            group.network = group.download + group.upload;
            group.policies =
                group.paths.iter().filter_map(|path| policy_map.get(&path.to_lowercase()).map(|p| (*p).clone())).collect();
        }
        let sort = self.network_sort.clone();
        let compare = |a: &NetworkGroup, b: &NetworkGroup| {
            let by_name = a.name.to_lowercase().cmp(&b.name.to_lowercase());
            match sort.as_str() {
                "name" => by_name,
                "endpoints" => b.connections.len().cmp(&a.connections.len()).then(by_name),
                _ => b.network.partial_cmp(&a.network).unwrap_or(std::cmp::Ordering::Equal).then(by_name),
            }
        };
        let mut apps: Vec<NetworkGroup> = groups.iter().filter(|group| group.is_app).cloned().collect();
        let mut background: Vec<NetworkGroup> = groups.iter().filter(|group| !group.is_app).cloned().collect();
        apps.sort_by(compare);
        background.sort_by(compare);
        let (app_count, background_count) = (apps.len(), background.len());
        apps.extend(background);
        (apps, app_count, background_count)
    }

    pub fn open_driver_prompt(&mut self) {
        self.refresh_driver_status();
        self.driver_modal = true;
    }

    pub fn enable_network(&mut self, with_driver: bool) {
        self.backend.spawn(move |shared| Event::NetworkEnabled {
            with_driver,
            result: if with_driver { network::install_driver(shared).map(Some) } else { Ok(None) },
        });
    }

    pub fn open_policy(&mut self, group: &NetworkGroup) {
        let paths: Vec<String> = group.paths.iter().filter(|path| !path.is_empty()).cloned().collect();
        if paths.is_empty() {
            return;
        }
        let existing = self
            .network_policies
            .iter()
            .find(|policy| paths.iter().any(|path| policy.path.eq_ignore_ascii_case(path)))
            .cloned();
        let policy = existing.clone().unwrap_or(NetworkPolicy {
            block: "none".into(),
            priority: "normal".into(),
            ..Default::default()
        });
        let unit = |bps: f64| if bps >= 1e6 { 1e6 } else { 1e3 };
        let value = |bps: f64| -> String {
            if bps == 0.0 {
                return String::new();
            }
            let unit = unit(bps);
            crate::model::to_fixed(bps / unit, if bps % unit != 0.0 { 1 } else { 0 })
        };
        let unit_text = |bps: f64| if unit(bps) == 1e6 { "1000000".to_owned() } else { "1000".to_owned() };
        self.policy_modal = Some(PolicyModal {
            name: group.name.clone(),
            pid: group.pid,
            paths,
            block: if policy.block.is_empty() { "none".into() } else { policy.block.clone() },
            priority: if policy.priority.is_empty() { "normal".into() } else { policy.priority.clone() },
            upload: value(policy.upload_bps),
            upload_unit: unit_text(policy.upload_bps),
            download: value(policy.download_bps),
            download_unit: unit_text(policy.download_bps),
            has_policy: existing.is_some(),
            saving: false,
            removing: false,
        });
    }

    pub fn save_policy(&mut self) {
        let Some(modal) = &mut self.policy_modal else { return };
        if modal.paths.is_empty() {
            return;
        }
        let parse = |value: &str, unit: &str| -> f64 {
            (value.trim().parse::<f64>().unwrap_or(0.0) * unit.parse::<f64>().unwrap_or(1000.0)).round()
        };
        let upload = parse(&modal.upload, &modal.upload_unit);
        let download = parse(&modal.download, &modal.download_unit);
        let policies: Vec<NetworkPolicy> = modal
            .paths
            .iter()
            .map(|path| NetworkPolicy {
                path: path.clone(),
                block: modal.block.clone(),
                priority: modal.priority.clone(),
                upload_bps: upload,
                download_bps: download,
                ..Default::default()
            })
            .collect();
        modal.saving = true;
        let count = policies.len();
        self.backend.spawn(move |shared| Event::PoliciesApplied { count, result: network::apply_policies(shared, &policies) });
    }

    pub fn remove_policy(&mut self) {
        let Some(modal) = &mut self.policy_modal else { return };
        if modal.paths.is_empty() {
            return;
        }
        modal.removing = true;
        let paths = modal.paths.clone();
        self.backend.spawn(move |shared| {
            let result = network::remove_policies(shared, &paths);
            Event::PoliciesRemoved { paths, result }
        });
    }

    // -- process actions ------------------------------------------------------

    pub fn select_process(&mut self, pid: u32) {
        self.selected_pid = Some(pid);
    }

    pub fn end_selected(&mut self, tree: bool) {
        let Some(pid) = self.selected_pid else {
            self.toast("Select a process first.", true);
            return;
        };
        if self.settings.confirm_end {
            let name = self
                .find_process(pid)
                .map(|process| friendly_name(&process.name))
                .unwrap_or_else(|| friendly_name(&format!("process {pid}")));
            let message = format!(
                "End {name}{}?\n\nUnsaved work in this process will be lost.",
                if tree { " and its child processes" } else { "" }
            );
            self.confirm(Confirm::EndProcess { pid, tree }, message);
        } else {
            self.end_process(pid, tree);
        }
    }

    fn end_process(&mut self, pid: u32, tree: bool) {
        self.backend.spawn(move |_| Event::ProcessEnded { pid, result: backend::end_process(pid, tree) });
    }

    pub fn show_details(&mut self, pid: u32) {
        let process = self.find_process(pid);
        self.selected_pid = Some(pid);
        let name = process.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| format!("Process {pid}"));
        let logical = self.logical_processors();
        let entries = vec![
            ("Process ID".into(), pid.to_string(), false),
            ("Parent PID".into(), "Loading…".into(), false),
            ("User".into(), "Loading…".into(), false),
            ("Priority".into(), format_priority(process.as_ref().and_then(|p| p.priority.as_deref())), false),
            ("CPU affinity".into(), format_affinity(process.as_ref().and_then(|p| p.affinity_mask.as_deref()), logical), false),
            ("Started".into(), "Loading…".into(), false),
            ("Executable".into(), "Loading…".into(), true),
            ("Command line".into(), "Loading…".into(), true),
        ];
        self.detail_modal = Some(DetailModal {
            pid,
            name: friendly_name(&name),
            description: process.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| "Loading process details…".into()),
            icon_name: name,
            entries,
            path: None,
            icon_available: false,
            icon_override: false,
            icon_source: String::new(),
            icon_status: "Loading icon settings…".into(),
            choosing: false,
            resetting: false,
        });
        if !self.process_icons.contains_key(&pid) {
            let is_app = process.as_ref().is_some_and(|p| p.is_app);
            self.backend.spawn(move |shared| {
                crate::icons::init_com();
                let mut icons = shared.icons.process_icons(&[(pid, is_app)]);
                Event::DetailIcon { pid, icon: icons.remove(&pid) }
            });
        }
        self.backend.spawn(move |shared| Event::Detail { pid, result: backend::process_details(shared, pid) });
    }

    pub fn choose_icon(&mut self) {
        let Some(modal) = &mut self.detail_modal else { return };
        modal.choosing = true;
        let pid = modal.pid;
        self.backend.spawn(move |shared| {
            crate::icons::init_com();
            Event::IconChosen { pid, result: backend::choose_icon(shared, pid) }
        });
    }

    pub fn reset_icon(&mut self) {
        let Some(modal) = &mut self.detail_modal else { return };
        modal.resetting = true;
        let pid = modal.pid;
        self.backend.spawn(move |shared| Event::IconReset { pid, result: backend::reset_icon(shared, pid) });
    }

    pub fn open_affinity(&mut self, pid: u32) {
        let process = self.find_process(pid);
        let logical = self.logical_processors().clamp(1, 64);
        let full = if logical >= 64 { u64::MAX } else { (1u64 << logical) - 1 };
        let mask = process.as_ref().and_then(|p| p.affinity_mask.as_deref()).and_then(parse_mask).unwrap_or(full);
        let mut cores: Vec<usize> = (0..logical).filter(|core| mask & (1u64 << core) != 0).collect();
        if cores.is_empty() {
            cores = (0..logical).collect();
        }
        let target = Scheduling {
            pid,
            name: process.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| format!("Process {pid}")),
            path: String::new(),
            priority: process.as_ref().and_then(|p| p.priority.clone()).unwrap_or_else(|| "Normal".into()),
            logical_processors: logical,
            system_logical_processors: if self.static_info.logical > 0.0 { self.static_info.logical as usize } else { logical },
            cores,
            mask: mask.to_string(),
            affinity_persistent: false,
            priority_persistent: false,
        };
        self.render_scheduling(target);
        self.backend.spawn(move |shared| Event::Scheduling { pid, result: backend::get_scheduling(shared, pid, false) });
    }

    fn render_scheduling(&mut self, target: Scheduling) {
        let selected = (0..target.logical_processors).map(|core| target.cores.contains(&core)).collect();
        self.affinity_modal = Some(AffinityModal {
            priority: if target.priority.is_empty() { "Normal".into() } else { target.priority.clone() },
            persistent_affinity: target.affinity_persistent,
            persistent_priority: target.priority_persistent,
            selected,
            applying: false,
            target,
        });
    }

    pub fn apply_affinity(&mut self) {
        let Some(modal) = &mut self.affinity_modal else { return };
        let cores: Vec<usize> =
            modal.selected.iter().enumerate().filter(|(_, selected)| **selected).map(|(core, _)| core).collect();
        if cores.is_empty() {
            self.toast("Select at least one logical processor.", true);
            return;
        }
        modal.applying = true;
        let update = SchedulingUpdate {
            pid: modal.target.pid,
            cores,
            priority: modal.priority.clone(),
            persistent_affinity: modal.persistent_affinity,
            persistent_priority: modal.persistent_priority,
        };
        self.backend.spawn(move |shared| Event::SchedulingApplied(backend::set_scheduling(shared, update)));
    }

    pub fn open_location(&mut self, pid: u32) {
        self.backend.spawn(move |_| match backend::open_location(pid) {
            Ok(()) => Event::Toast { message: String::new(), error: false },
            Err(error) => Event::Toast { message: error, error: true },
        });
    }

    pub fn search_online(&mut self, pid: u32) {
        let name = self.find_process(pid).map(|process| process.name).unwrap_or_else(|| "Windows process".into());
        backend::search_online(&name);
    }

    pub fn run_task(&mut self) {
        let Some(modal) = &self.run_modal else { return };
        let command = modal.command.clone();
        let admin = modal.admin;
        self.backend.spawn(move |_| Event::TaskRun(backend::run_task(&command, admin)));
    }

    pub fn open_system_monitor(&mut self) {
        self.backend.spawn(|_| Event::Companion(backend::open_system_monitor()));
    }

    pub fn set_task_manager(&mut self, enabled: bool) {
        if enabled {
            self.confirm(
                Confirm::ReplaceTaskManager,
                "Open SiR Task Manager whenever Windows would normally open Task Manager?\n\nThis changes a system-wide Windows setting and requires administrator approval. If you use the portable build, turn this option off before moving or deleting SiR Task Manager.".into(),
            );
        } else {
            self.apply_task_manager(false);
        }
    }

    fn apply_task_manager(&mut self, enabled: bool) {
        self.task_manager_busy =
            Some(if enabled { "Waiting for administrator approval…" } else { "Restoring Windows Task Manager…" }.into());
        self.backend.spawn(move |shared| {
            let result = backend::set_task_manager_replacement(shared, enabled).map_err(|error| {
                let status = backend::task_manager_status();
                (status, error)
            });
            match result {
                Ok(status) => Event::TaskManagerSet(Ok(status), String::new(), enabled),
                Err((status, error)) => Event::TaskManagerSet(Err(status), error, enabled),
            }
        });
    }

    pub fn update_behavior(&mut self, change: impl FnOnce(&mut Behavior)) {
        change(&mut self.behavior);
        self.behavior.save(&self.shared().config_dir);
        backend::apply_login_settings(&self.behavior);
    }

    pub fn check_updates(&mut self) {
        if self.update_progress.is_some() {
            return;
        }
        if self.update_info.is_some() {
            self.install_update();
            return;
        }
        self.update_status = "Checking for updates…".into();
        self.backend.spawn(|_| Event::UpdateChecked { result: crate::updater::check(), manual: true });
    }

    /// Downloads the newer release's installer, verifies it, then runs it and exits.
    pub fn install_update(&mut self) {
        let Some(update) = self.update_info.clone() else {
            return;
        };
        let progress = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        self.update_progress = Some(std::sync::Arc::clone(&progress));
        self.update_status = format!("Downloading SiR Task Manager {}…", update.version);
        self.backend.spawn(move |_| Event::UpdateDownloaded(crate::updater::download(&update, progress)));
    }

    /// Settings status line, with live download progress.
    pub fn update_status_text(&self) -> String {
        match (&self.update_progress, &self.update_info) {
            (Some(progress), Some(update)) if update.size > 0 => {
                let done = progress.load(std::sync::atomic::Ordering::Relaxed) as f64;
                format!(
                    "Downloading SiR Task Manager {}… {:.0}%",
                    update.version,
                    (done / update.size as f64 * 100.0).min(100.0)
                )
            }
            _ => self.update_status.clone(),
        }
    }

    pub fn update_button_label(&self) -> &'static str {
        if self.update_progress.is_some() {
            "Downloading…"
        } else if self.update_info.is_some() {
            "Install update"
        } else {
            "Check now"
        }
    }

    pub fn set_aqm_profile(&mut self, value: String, label: String) {
        self.settings.network_aqm_profile = value;
        self.save_settings();
        self.backend.spawn(move |shared| {
            network::sync_engine_config(shared);
            Event::AqmChanged { label, driver: network::driver_status(shared) }
        });
    }

    pub fn network_toggle(&mut self, enabled: bool) {
        if enabled {
            self.open_driver_prompt();
        } else {
            self.confirm(
                Confirm::DisableNetwork,
                "Turn off Network Control and remove every firewall and QoS policy created by SiR Task Manager?\n\nThe WinDivert packet engine will also stop.".into(),
            );
        }
    }

    pub fn close_connection(&mut self, index: usize) {
        let Some(connection) = self.network_connections.get(index).cloned() else { return };
        let message = format!(
            "Close this TCP connection?\n\n{} → {}",
            network_endpoint(&connection.local_address, connection.local_port),
            network_endpoint(&connection.remote_address, connection.remote_port)
        );
        self.closing_connection = Some(index);
        self.confirm(Confirm::CloseConnection(connection), message);
    }

    /// `confirm()`: a native Windows dialog on a worker thread.
    pub fn confirm(&mut self, confirm: Confirm, message: String) {
        self.confirm_open = true;
        self.backend.spawn(move |_| {
            let accepted = rfd::MessageDialog::new()
                .set_title("SiR Task Manager")
                .set_description(message)
                .set_buttons(rfd::MessageButtons::OkCancel)
                .set_level(rfd::MessageLevel::Info)
                .show()
                == rfd::MessageDialogResult::Ok;
            Event::Confirmed { confirm, accepted }
        });
    }

    fn on_confirmed(&mut self, confirm: Confirm, accepted: bool) {
        self.confirm_open = false;
        match confirm {
            Confirm::EndProcess { pid, tree } if accepted => self.end_process(pid, tree),
            Confirm::StopEngine if accepted => {
                self.backend.spawn(|shared| Event::EngineStopped(network::uninstall_driver(shared)));
            }
            Confirm::DisableNetwork if accepted => {
                self.network_toggle_busy = true;
                self.backend.spawn(|shared| Event::NetworkDisabled(network::clear_policies(shared)));
            }
            Confirm::ReplaceTaskManager if accepted => self.apply_task_manager(true),
            Confirm::CloseConnection(connection) if accepted => {
                self.backend.spawn(move |shared| Event::ConnectionClosed(network::close_tcp_connection(shared, &connection)));
            }
            Confirm::CloseConnection(_) => self.closing_connection = None,
            _ => {}
        }
    }

    // -- events -----------------------------------------------------------------

    fn handle_event(&mut self, ctx: &egui::Context, event: Event) {
        match event {
            Event::Snapshot { page, scheduled, result } => self.on_snapshot(page, scheduled, result),
            Event::StaticInfo { info, attempt } => {
                let incomplete = info.disks.is_empty() || info.gpu.is_empty();
                self.static_info = info;
                if attempt < 2 && incomplete {
                    let delay = Duration::from_millis(1500 * (attempt as u64 + 1));
                    self.backend.spawn(move |shared| {
                        std::thread::sleep(delay);
                        Event::StaticInfo { info: backend::static_info(shared), attempt: attempt + 1 }
                    });
                }
            }
            Event::GpuMetrics(metrics) => self.on_gpu_metrics(metrics),
            Event::ProcessIcons(icons) => {
                self.icon_refreshes = self.icon_refreshes.saturating_sub(1);
                for (pid, icon) in icons {
                    self.set_icon(ctx, pid, &icon);
                }
            }
            Event::DetailIcon { pid, icon } => {
                if let Some(icon) = icon {
                    self.set_icon(ctx, pid, &icon);
                }
            }
            Event::FileIcons(icons) => {
                for (path, icon) in icons {
                    let texture = crate::widgets::texture(ctx, &format!("file-icon-{path}"), &icon);
                    self.file_icons.insert(path, texture);
                }
                self.update_account_image();
            }
            Event::Users(users) => {
                self.users_loading = false;
                let missing: Vec<String> = users
                    .iter()
                    .map(|user| user.image_path.clone())
                    .filter(|path| !path.is_empty() && !self.file_icons.contains_key(path))
                    .collect();
                if let Some(primary) = users.iter().find(|user| user.is_current).or_else(|| users.first()) {
                    self.account_name =
                        if primary.full_name.is_empty() { primary.name.clone() } else { primary.full_name.clone() };
                    self.account_initial = crate::model::process_initial(&primary.name);
                    self.account_image = (!primary.image_path.is_empty()).then(|| primary.image_path.clone());
                }
                self.users = Some(users);
                if !missing.is_empty() {
                    self.backend.spawn(move |_| {
                        crate::icons::init_com();
                        Event::FileIcons(IconStore::file_icons(&missing))
                    });
                }
            }
            Event::Services { list, reset } => {
                self.services_loading = false;
                self.services = list;
                self.services_loaded = true;
                if reset {
                    self.service_limit = PAGE_SIZE;
                }
            }
            Event::ServiceControlled { name, action, result } => match result {
                Ok(()) => {
                    self.toast(format!("{name}: {action} command completed"), false);
                    self.load_services(true);
                }
                Err(error) => self.toast(format!("{name}: {error}"), true),
            },
            Event::Network { connections, policies, driver, traffic, snapshot } => {
                self.network_loading = false;
                self.refreshing = false;
                self.network_connections = connections;
                self.network_policies = policies;
                self.network_driver = driver;
                self.network_traffic = traffic;
                if let Some(snapshot) = snapshot {
                    self.snapshot = Some(snapshot);
                }
                self.network_last_refresh = Some((Instant::now(), platform::local_now().time()));
                let mut processes: Vec<(u32, String, bool)> = Vec::new();
                let mut seen = HashSet::new();
                for connection in &self.network_connections {
                    let root_pid = if connection.root_pid > 0 { connection.root_pid } else { connection.pid };
                    let root_name =
                        if connection.root_name.is_empty() { &connection.process_name } else { &connection.root_name };
                    for (pid, name, is_app) in [
                        (connection.pid, connection.process_name.clone(), connection.is_app),
                        (root_pid, root_name.clone(), connection.root_is_app || connection.is_app),
                    ] {
                        if seen.insert(pid) {
                            processes.push((pid, name, is_app));
                        }
                    }
                }
                self.refresh_process_icons(processes);
                if self.refresh_pending {
                    self.refresh_pending = false;
                    self.refresh_snapshot(true, false);
                }
            }
            Event::DriverStatus(status) => self.network_driver = status,
            Event::EngineAutostart(result) => match result {
                Ok((status, started)) => {
                    self.network_driver = status;
                    if started {
                        self.toast("WinDivert packet engine started automatically", false);
                    }
                }
                Err(error) => {
                    self.toast(format!("Could not start the packet engine automatically: {error}"), true);
                    self.refresh_driver_status();
                }
            },
            Event::NetworkEnabled { with_driver, result } => match result {
                Ok(driver) => {
                    if let Some(driver) = driver {
                        self.network_driver = driver;
                    }
                    self.settings.network_tools_enabled = true;
                    self.save_settings();
                    self.driver_modal = false;
                    self.load_network(true);
                    self.toast(
                        if with_driver {
                            "Network Control enabled with WinDivert"
                        } else {
                            "Network Control enabled in monitoring-only mode"
                        },
                        false,
                    );
                }
                Err(error) => {
                    self.toast(error, true);
                    self.refresh_driver_status();
                }
            },
            Event::EngineStopped(result) => match result {
                Ok(status) => {
                    self.network_driver = status;
                    self.toast("WinDivert stopped; Network Control is using monitoring-only mode", false);
                }
                Err(error) => self.toast(error, true),
            },
            Event::NetworkDisabled(result) => {
                self.network_toggle_busy = false;
                match result {
                    Ok(()) => {
                        self.network_policies.clear();
                        self.settings.network_tools_enabled = false;
                        self.settings.network_start_engine_on_launch = false;
                        self.save_settings();
                        self.toast("Network Control disabled and SiR Task Manager policies removed", false);
                    }
                    Err(error) => self.toast(error, true),
                }
            }
            Event::PoliciesApplied { count, result } => {
                if let Some(modal) = &mut self.policy_modal {
                    modal.saving = false;
                }
                match result {
                    Ok(applied) => {
                        for policy in applied {
                            self.network_policies.retain(|item| !item.path.eq_ignore_ascii_case(&policy.path));
                            self.network_policies.push(policy);
                        }
                        self.policy_modal = None;
                        self.toast(
                            format!("Network policy applied to {count} executable{}", if count == 1 { "" } else { "s" }),
                            false,
                        );
                        self.load_network(true);
                    }
                    Err(error) => self.toast(error, true),
                }
            }
            Event::PoliciesRemoved { paths, result } => {
                if let Some(modal) = &mut self.policy_modal {
                    modal.removing = false;
                }
                match result {
                    Ok(()) => {
                        self.network_policies
                            .retain(|policy| !paths.iter().any(|path| path.eq_ignore_ascii_case(&policy.path)));
                        self.policy_modal = None;
                        self.toast("Network policy removed", false);
                        self.load_network(true);
                    }
                    Err(error) => self.toast(error, true),
                }
            }
            Event::ConnectionClosed(result) => {
                self.closing_connection = None;
                match result {
                    Ok(()) => {
                        self.toast("TCP connection closed", false);
                        self.load_network(true);
                    }
                    Err(error) => self.toast(error, true),
                }
            }
            Event::AqmChanged { label, driver } => {
                self.network_driver = driver;
                self.toast(format!("Packet queue profile changed to {label}"), false);
            }
            Event::Behavior { replacement } => {
                self.task_manager = replacement;
            }
            Event::TaskManagerSet(result, error, requested) => {
                self.task_manager_busy = None;
                match result {
                    Ok(status) => {
                        self.task_manager = status;
                        self.toast(
                            if requested { "SiR Task Manager now replaces Windows Task Manager" } else { "Windows Task Manager restored" },
                            false,
                        );
                    }
                    Err(status) => {
                        self.task_manager = status;
                        self.toast(error, true);
                    }
                }
            }
            Event::UpdateChecked { result, manual } => match result {
                Ok(Some(update)) => {
                    let message = format!("SiR Task Manager {} is available.", update.version);
                    self.update_status = format!("SiR Task Manager {} · {message}", self.version);
                    self.toast(format!("{message} Open Settings to install it."), false);
                    self.update_info = Some(update);
                }
                Ok(None) => {
                    let message = "You are running the latest version.";
                    self.update_status = format!("SiR Task Manager {} · {message}", self.version);
                    if manual {
                        self.toast(message, false);
                    }
                }
                Err(error) => {
                    self.update_status = format!("SiR Task Manager {} · {error}", self.version);
                    if manual {
                        self.toast(error, true);
                    }
                }
            },
            Event::UpdateDownloaded(result) => {
                self.update_progress = None;
                match result.and_then(|path| crate::updater::launch_installer(&path)) {
                    Ok(()) => {
                        self.update_status = "Installing the update…".into();
                        // The installer replaces the executable, so this copy must exit.
                        let _ = self.ui_sender.send(UiEvent::Quit);
                    }
                    Err(error) => {
                        self.update_status = format!("SiR Task Manager {} · {error}", self.version);
                        self.toast(error, true);
                    }
                }
            }
            Event::Detail { pid, result } => match result {
                Ok(detail) => {
                    let logical = detail.logical_processors;
                    let started = if detail.start_time.is_empty() {
                        "Unavailable".to_owned()
                    } else {
                        platform::LocalTime::parse_round_trip(&detail.start_time)
                            .map(|time| time.date_time())
                            .unwrap_or_else(|| "Unavailable".into())
                    };
                    if let Some(modal) = self.detail_modal.as_mut().filter(|modal| modal.pid == pid) {
                        modal.path = (!detail.path.is_empty()).then(|| detail.path.clone());
                        modal.icon_available = !detail.path.is_empty();
                        modal.icon_override = detail.icon_override;
                        modal.icon_source = detail.icon_override_source.clone();
                        modal.icon_status = icon_status(modal.icon_available, modal.icon_override, &modal.icon_source);
                        modal.name = friendly_name(&detail.name);
                        modal.icon_name = detail.name.clone();
                        modal.description =
                            if detail.description.is_empty() { detail.name.clone() } else { detail.description.clone() };
                        modal.entries = vec![
                            ("Process ID".into(), detail.pid.to_string(), false),
                            ("Parent PID".into(), detail.parent_pid.to_string(), false),
                            (
                                "User".into(),
                                if detail.user.is_empty() { "Unavailable".into() } else { detail.user.clone() },
                                false,
                            ),
                            ("Priority".into(), format_priority(Some(&detail.priority)), false),
                            ("CPU affinity".into(), format_affinity(Some(&detail.mask), logical), false),
                            ("Started".into(), started, false),
                            (
                                "Executable".into(),
                                if detail.path.is_empty() { "Access denied".into() } else { detail.path.clone() },
                                true,
                            ),
                            (
                                "Command line".into(),
                                if detail.command_line.is_empty() {
                                    "Unavailable".into()
                                } else {
                                    detail.command_line.clone()
                                },
                                true,
                            ),
                        ];
                    }
                }
                Err(error) => {
                    if let Some(modal) = self.detail_modal.as_mut().filter(|modal| modal.pid == pid) {
                        modal.icon_status = icon_status(false, false, "");
                    }
                    self.toast(error, true)
                }
            },
            Event::Scheduling { pid, result } => match result {
                Ok(scheduling) => {
                    if self.affinity_modal.as_ref().is_some_and(|modal| modal.target.pid == pid) {
                        self.render_scheduling(scheduling);
                    }
                }
                Err(error) => self.toast(error, true),
            },
            Event::SchedulingApplied(result) => {
                if let Some(modal) = &mut self.affinity_modal {
                    modal.applying = false;
                }
                match result {
                    Ok(result) => {
                        if let Some(snapshot) = &mut self.snapshot {
                            let mut processes = (*snapshot.processes).clone();
                            if let Some(process) = processes.iter_mut().find(|process| process.pid == result.pid) {
                                process.priority = Some(result.priority.clone());
                                process.affinity_mask = Some(result.mask.clone());
                            }
                            snapshot.processes = Arc::new(processes);
                        }
                        self.affinity_modal = None;
                        let saved = result.affinity_persistent || result.priority_persistent;
                        self.toast(format!("Scheduling updated{}", if saved { " and saved for this app" } else { "" }), false);
                    }
                    Err(error) => self.toast(error, true),
                }
            }
            Event::ProcessEnded { pid, result } => match result {
                Ok(()) => {
                    self.toast(format!("Process {pid} ended"), false);
                    self.detail_modal = None;
                    self.refresh_snapshot(true, false);
                }
                Err(error) => self.toast(
                    if error.is_empty() {
                        "Windows denied the request. Try running SiR Task Manager as administrator.".into()
                    } else {
                        error
                    },
                    true,
                ),
            },
            Event::IconChosen { pid, result } => {
                if let Some(modal) = self.detail_modal.as_mut().filter(|modal| modal.pid == pid) {
                    modal.choosing = false;
                }
                match result {
                    Ok(IconChoice::Canceled) => {}
                    Ok(IconChoice::Chosen { icon, .. }) => {
                        self.refresh_icon_family(ctx, pid, Some(&icon));
                        if !self.process_icons.contains_key(&pid) {
                            self.set_icon(ctx, pid, &icon);
                        }
                        let source = self.shared().icons.read_override(
                            &self.detail_modal.as_ref().and_then(|modal| modal.path.clone()).unwrap_or_default(),
                        );
                        if let Some(modal) = self.detail_modal.as_mut().filter(|modal| modal.pid == pid) {
                            modal.icon_available = true;
                            modal.icon_override = true;
                            modal.icon_source = source.map(|(_, info)| info.source_path).unwrap_or_default();
                            modal.icon_status = icon_status(true, true, &modal.icon_source);
                        }
                        self.toast("Custom application icon saved", false);
                    }
                    Err(error) => self.toast(error, true),
                }
            }
            Event::IconReset { pid, result } => {
                if let Some(modal) = self.detail_modal.as_mut().filter(|modal| modal.pid == pid) {
                    modal.resetting = false;
                }
                match result {
                    Ok(_) => {
                        if let Some(modal) = self.detail_modal.as_mut().filter(|modal| modal.pid == pid) {
                            modal.icon_available = true;
                            modal.icon_override = false;
                            modal.icon_source.clear();
                            modal.icon_status = icon_status(true, false, "");
                        }
                        self.refresh_icon_family(ctx, pid, None);
                        self.toast("Automatic icon detection restored", false);
                    }
                    Err(error) => self.toast(error, true),
                }
            }
            Event::Companion(installed) => {
                if installed {
                    self.toast("SiR System Monitor opened", false);
                } else {
                    self.system_monitor_modal = true;
                }
            }
            Event::TaskRun(result) => match result {
                Ok(()) => {
                    self.run_modal = None;
                    self.toast("Task started", false);
                    self.backend.spawn(|_| {
                        std::thread::sleep(Duration::from_millis(700));
                        Event::Toast { message: "\u{0}refresh".into(), error: false }
                    });
                }
                Err(error) => self.toast(error, true),
            },
            Event::Confirmed { confirm, accepted } => self.on_confirmed(confirm, accepted),
            Event::Toast { message, error } => {
                if message == "\u{0}refresh" {
                    self.refresh_snapshot(true, false);
                } else if !message.is_empty() {
                    self.toast(message, error);
                }
            }
        }
    }

    fn update_account_image(&mut self) {}

    // -- window -----------------------------------------------------------------

    fn create_tray(&mut self, ctx: &egui::Context) {
        if self.tray.is_some() {
            return;
        }
        use tray_icon::{
            Icon, MouseButton, TrayIconBuilder, TrayIconEvent,
            menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
        };
        let open = MenuItem::new("Open SiR Task Manager", true, None);
        let quit = MenuItem::new("Quit", true, None);
        let menu = Menu::new();
        if menu.append(&open).is_err()
            || menu.append(&PredefinedMenuItem::separator()).is_err()
            || menu.append(&quit).is_err()
        {
            return;
        }
        let mark = image::imageops::resize(&crate::icons::pulse_mark(), 18, 18, image::imageops::FilterType::Lanczos3);
        let icon = Icon::from_rgba(mark.into_raw(), 18, 18).ok();
        // Right click opens the menu; a single left click does nothing and a
        // double left click opens the window (handled below).
        let mut builder = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("SiR Task Manager system intelligence");
        if let Some(icon) = icon {
            builder = builder.with_icon(icon);
        }
        let Ok(tray) = builder.build() else { return };
        let (open_id, quit_id) = (open.id().clone(), quit.id().clone());
        let sender = self.ui_sender.clone();
        let menu_ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            let message = if event.id == open_id {
                Some(UiEvent::Show)
            } else if event.id == quit_id {
                Some(UiEvent::Quit)
            } else {
                None
            };
            if let Some(message) = message {
                let _ = sender.send(message);
                menu_ctx.request_repaint();
            }
        })));
        let sender = self.ui_sender.clone();
        let tray_ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } = event {
                let _ = sender.send(UiEvent::Show);
                tray_ctx.request_repaint();
            }
        }));
        self.tray = Some(tray);
    }

    pub fn ensure_tray(&mut self, ctx: &egui::Context) {
        if self.behavior.minimize_to_tray {
            self.create_tray(ctx);
        }
    }

    pub fn show_window(&mut self, ctx: &egui::Context) {
        self.window_hidden = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        if self.page.is_live() {
            self.refresh_snapshot(true, false);
        }
    }

    pub fn hide_window(&mut self, ctx: &egui::Context) {
        self.create_tray(ctx);
        self.window_hidden = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }

    pub fn window_action(&mut self, ctx: &egui::Context, action: &str) {
        match action {
            "minimize" => {
                if self.behavior.minimize_to_tray {
                    self.hide_window(ctx);
                } else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
            }
            "maximize" => ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!self.maximized)),
            "close" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            _ => {}
        }
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.exiting = true;
        self.shared().shutdown();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn handle_window_state(&mut self, ctx: &egui::Context) {
        if self.update_progress.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        while let Ok(event) = self.ui_events.try_recv() {
            match event {
                UiEvent::Show => self.show_window(ctx),
                UiEvent::Quit => self.quit(ctx),
            }
        }
        let (close_requested, minimized, maximized, width) = ctx.input(|input| {
            let viewport = input.viewport();
            (
                viewport.close_requested(),
                viewport.minimized.unwrap_or(false),
                viewport.maximized.unwrap_or(false),
                input.content_rect().width(),
            )
        });
        self.maximized = maximized;
        self.width = width;
        if close_requested && !self.exiting {
            if self.behavior.minimize_to_tray {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.hide_window(ctx);
            } else {
                self.exiting = true;
                self.shared().shutdown();
            }
        }
        if self.window_hidden && self.start_hidden && self.started_at.elapsed() < Duration::from_secs(3) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            ctx.request_repaint_after(Duration::from_millis(100));
        } else if self.started_at.elapsed() >= Duration::from_secs(3) {
            self.start_hidden = false;
        }
        if minimized && !self.window_hidden && self.behavior.minimize_to_tray {
            self.hide_window(ctx);
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        }
        let was_hidden = self.document_hidden();
        self.minimized = minimized;
        if was_hidden && !self.document_hidden() && self.page.is_live() {
            self.refresh_snapshot(true, false);
        }
        if self.always_on_top_applied != Some(self.settings.always_on_top) {
            self.always_on_top_applied = Some(self.settings.always_on_top);
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(if self.settings.always_on_top {
                egui::WindowLevel::AlwaysOnTop
            } else {
                egui::WindowLevel::Normal
            }));
        }
    }

    pub fn narrow(&self) -> bool {
        self.width <= 1180.0
    }
}

fn icon_status(available: bool, override_icon: bool, source: &str) -> String {
    let name = source.rsplit(['\\', '/']).next().unwrap_or("");
    if !available {
        "Executable path unavailable".into()
    } else if override_icon {
        if name.is_empty() { "Custom icon".into() } else { format!("Custom icon · {name}") }
    } else {
        "Automatic detection".into()
    }
}

/// Reverse a sorted slice while keeping equal keys in their original order (JS stable sort).
fn stable_reverse<T, K: Ord>(items: &mut [T], key: impl Fn(&T) -> K) {
    items.reverse();
    let mut start = 0;
    while start < items.len() {
        let mut end = start + 1;
        while end < items.len() && key(&items[end]) == key(&items[start]) {
            end += 1;
        }
        items[start..end].reverse();
        start = end;
    }
}

#[derive(Clone, Debug, Default)]
pub struct GpuView {
    pub available: bool,
    pub utilization: f64,
    pub total: f64,
    pub used: f64,
    pub free: f64,
    pub power: f64,
    pub core_clock: f64,
    pub memory_clock: f64,
    pub engines: Vec<GpuEngine>,
}

impl eframe::App for PulseApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Some(event) = self.backend.try_recv() {
            self.handle_event(ctx, event);
        }
        self.handle_window_state(ctx);
        self.drive_schedule(ctx);
        let before = self.toasts.len();
        self.toasts.retain(|toast| toast.created.elapsed() < toast.lifetime());
        if let Some(next) = self.toasts.iter().map(|toast| toast.lifetime().saturating_sub(toast.created.elapsed())).min() {
            ctx.request_repaint_after(next);
        }
        if before != self.toasts.len() {
            ctx.request_repaint();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let bg = self.theme.bg;
        [bg.r() as f32 / 255.0, bg.g() as f32 / 255.0, bg.b() as f32 / 255.0, 1.0]
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shared().shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, name: &str, cpu: f64) -> Process {
        Process { pid, name: name.into(), cpu, process_count: 1, ..Default::default() }
    }

    #[test]
    fn sorts_like_javascript() {
        let mut list = vec![process(1, "b", 5.0), process(2, "a", 5.0), process(3, "c", 9.0)];
        PulseApp::sort_processes(&mut list, &Sort::new("cpu", -1));
        assert_eq!(list.iter().map(|p| p.pid).collect::<Vec<_>>(), vec![3, 1, 2]);
        PulseApp::sort_processes(&mut list, &Sort::new("name", 1));
        assert_eq!(list.iter().map(|p| p.pid).collect::<Vec<_>>(), vec![2, 1, 3]);
    }

    #[test]
    fn stable_reverse_keeps_ties() {
        let mut items = vec![(1, 'a'), (1, 'b'), (2, 'c')];
        stable_reverse(&mut items, |item| item.0);
        assert_eq!(items, vec![(2, 'c'), (1, 'a'), (1, 'b')]);
    }

    #[test]
    fn page_keys_round_trip() {
        for page in Page::NAVIGATION {
            assert_eq!(Page::from_key(page.key()), Some(page));
        }
    }
}
