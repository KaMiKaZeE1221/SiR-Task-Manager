//! UI settings (`ui-settings.json`) and app behaviour (`behavior.json`), stored in
//! the same files and shape as the Electron build, plus table column definitions.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::model::{flag, num, text};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Table {
    Processes,
    History,
    Details,
}

impl Table {
    pub fn key(self) -> &'static str {
        match self {
            Table::Processes => "processes",
            Table::History => "history",
            Table::Details => "details",
        }
    }

    pub fn definitions(self) -> &'static [ColumnDef] {
        match self {
            Table::Processes => PROCESS_COLUMNS,
            Table::History => HISTORY_COLUMNS,
            Table::Details => DETAIL_COLUMNS,
        }
    }

    pub fn defaults(self) -> &'static [&'static str] {
        match self {
            Table::Processes => &["name", "pid", "cpu", "gpu", "memory", "disk", "network", "status"],
            Table::History => &["name", "cpuSeconds", "peakMemory", "network"],
            Table::Details => &["name", "pid", "cpu", "memory", "threads", "handles", "priority"],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Table::Processes => "Process",
            Table::History => "App history",
            Table::Details => "Details",
        }
    }

    pub fn definition(self, id: &str) -> Option<&'static ColumnDef> {
        self.definitions().iter().find(|column| column.id == id)
    }
}

#[derive(Debug)]
pub struct ColumnDef {
    pub id: &'static str,
    pub label: &'static str,
    pub required: bool,
    pub numeric: bool,
    pub sortable: bool,
    pub width: f32,
}

const fn col(id: &'static str, label: &'static str, numeric: bool, width: f32) -> ColumnDef {
    ColumnDef { id, label, required: false, numeric, sortable: true, width }
}

pub static PROCESS_COLUMNS: &[ColumnDef] = &[
    ColumnDef { id: "name", label: "Name", required: true, numeric: false, sortable: true, width: 320.0 },
    col("pid", "PID", false, 90.0),
    col("cpu", "CPU", true, 88.0),
    col("gpu", "GPU", true, 88.0),
    col("vram", "VRAM", true, 104.0),
    col("memory", "Memory", true, 112.0),
    col("disk", "Disk", true, 122.0),
    col("read", "Disk read", true, 104.0),
    col("write", "Disk write", true, 104.0),
    col("network", "Network", true, 122.0),
    col("threads", "Threads", true, 92.0),
    col("handles", "Handles", true, 92.0),
    col("priority", "Priority", false, 108.0),
    col("affinity", "CPU affinity", false, 150.0),
    ColumnDef { id: "status", label: "Status", required: false, numeric: false, sortable: false, width: 90.0 },
];

pub static HISTORY_COLUMNS: &[ColumnDef] = &[
    ColumnDef { id: "name", label: "Name", required: true, numeric: false, sortable: true, width: 320.0 },
    col("cpuSeconds", "CPU time", true, 130.0),
    col("peakMemory", "Peak memory", true, 140.0),
    col("network", "Network", true, 130.0),
    col("pid", "Latest PID", true, 100.0),
    col("memory", "Current memory", true, 140.0),
    col("peakGpu", "Peak GPU", true, 110.0),
    col("disk", "Disk total", true, 130.0),
    col("read", "Disk read", true, 125.0),
    col("write", "Disk write", true, 125.0),
];

pub static DETAIL_COLUMNS: &[ColumnDef] = &[
    ColumnDef { id: "name", label: "Name", required: true, numeric: false, sortable: true, width: 300.0 },
    col("pid", "PID", true, 90.0),
    col("cpu", "CPU", true, 90.0),
    col("gpu", "GPU", true, 90.0),
    col("vram", "VRAM", true, 110.0),
    col("memory", "Memory", true, 120.0),
    col("disk", "Disk", true, 125.0),
    col("read", "Disk read", true, 110.0),
    col("write", "Disk write", true, 110.0),
    col("network", "Network", true, 125.0),
    col("threads", "Threads", true, 95.0),
    col("handles", "Handles", true, 95.0),
    col("priority", "Priority", false, 108.0),
    col("affinity", "CPU affinity", false, 150.0),
    ColumnDef { id: "status", label: "Status", required: false, numeric: false, sortable: false, width: 90.0 },
];

#[derive(Clone, Debug, PartialEq)]
pub struct Sort {
    pub key: String,
    pub direction: i32,
}

impl Sort {
    pub fn new(key: &str, direction: i32) -> Self {
        Self { key: key.into(), direction }
    }

    fn to_value(&self) -> Value {
        json!({ "key": self.key, "direction": self.direction })
    }

    /// `normalizeSort`.
    fn normalize(value: Option<&Value>, table: Table, fallback: Sort) -> Sort {
        let key = value.map(|value| text(value, "key")).unwrap_or_default();
        let allowed = table
            .definitions()
            .iter()
            .any(|column| column.sortable && column.id == key);
        let direction = value.map(|value| num(value, "direction")).unwrap_or(0.0);
        Sort {
            key: if allowed { key } else { fallback.key },
            direction: if direction == 1.0 { 1 } else { -1 },
        }
    }
}

pub const FONT_STEPS: [&str; 7] = ["4", "6", "8", "10", "12", "14", "16"];

/// `normalizeFontSize`.
pub fn normalize_font_size(value: &str) -> String {
    if FONT_STEPS.contains(&value) {
        return value.into();
    }
    match value {
        "compact" => "4",
        "large" | "xlarge" | "22" | "30" | "38" | "46" => "16",
        _ => "12",
    }
    .into()
}

/// `normalizeHexColor`.
pub fn normalize_hex_color(value: &str) -> Option<String> {
    let mut colour = value.trim().to_owned();
    if !colour.starts_with('#') {
        colour = format!("#{colour}");
    }
    let digits = &colour[1..];
    if digits.len() == 3 && digits.chars().all(|c| c.is_ascii_hexdigit()) {
        colour = format!("#{}", digits.chars().flat_map(|c| [c, c]).collect::<String>());
    }
    let digits = &colour[1..];
    (digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit())).then(|| colour.to_lowercase())
}

#[derive(Clone, Debug)]
pub struct UiSettings {
    pub theme: String,
    pub accent: String,
    pub background_color: String,
    pub font_size: String,
    pub table_text_size: String,
    pub navigation_text_size: String,
    pub secondary_text_size: String,
    pub sidebar_collapsed: bool,
    pub interval: u64,
    pub confirm_end: bool,
    pub pause_when_hidden: bool,
    pub always_on_top: bool,
    pub cpu_graph_mode: String,
    pub gpu_engine_selections: BTreeMap<String, Vec<String>>,
    pub process_columns: Vec<String>,
    pub history_columns: Vec<String>,
    pub detail_columns: Vec<String>,
    pub table_column_widths: BTreeMap<String, BTreeMap<String, f32>>,
    pub last_page: String,
    pub performance_resource: String,
    pub process_filter: String,
    pub process_sort: Sort,
    pub history_sort: Sort,
    pub detail_sort: Sort,
    pub network_tools_enabled: bool,
    pub network_aqm_profile: String,
    pub network_refresh_interval: u64,
    pub network_sort: Sort,
    pub network_start_engine_on_launch: bool,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            accent: "#6fe4b5".into(),
            background_color: "#090b0e".into(),
            font_size: "12".into(),
            table_text_size: "12".into(),
            navigation_text_size: "12".into(),
            secondary_text_size: "12".into(),
            sidebar_collapsed: false,
            interval: 2000,
            confirm_end: true,
            pause_when_hidden: true,
            always_on_top: false,
            cpu_graph_mode: "overall".into(),
            gpu_engine_selections: BTreeMap::new(),
            process_columns: strings(Table::Processes.defaults()),
            history_columns: strings(Table::History.defaults()),
            detail_columns: strings(Table::Details.defaults()),
            table_column_widths: empty_widths(),
            last_page: "processes".into(),
            performance_resource: "cpu".into(),
            process_filter: "all".into(),
            process_sort: Sort::new("cpu", -1),
            history_sort: Sort::new("cpuSeconds", -1),
            detail_sort: Sort::new("name", 1),
            network_tools_enabled: false,
            network_aqm_profile: "balanced".into(),
            network_refresh_interval: 2500,
            network_sort: Sort::new("network", -1),
            network_start_engine_on_launch: false,
        }
    }
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

fn empty_widths() -> BTreeMap<String, BTreeMap<String, f32>> {
    ["processes", "history", "details"]
        .into_iter()
        .map(|table| (table.to_owned(), BTreeMap::new()))
        .collect()
}

/// `normalizeTableColumns`.
pub fn normalize_table_columns(columns: Option<&[String]>, table: Table) -> Vec<String> {
    let defaults = strings(table.defaults());
    let mut normalized: Vec<String> = Vec::new();
    match columns {
        Some(columns) => {
            for id in columns {
                if table.definition(id).is_some() && !normalized.contains(id) {
                    normalized.push(id.clone());
                }
            }
        }
        None => normalized = defaults.clone(),
    }
    if !normalized.iter().any(|id| id == "name") {
        normalized.insert(0, "name".into());
    }
    if normalized.len() > 1 { normalized } else { defaults }
}

fn string_list(value: Option<&Value>) -> Option<Vec<String>> {
    value?.as_array().map(|items| {
        items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect()
    })
}

impl UiSettings {
    pub fn load(config_dir: &Path) -> Self {
        let value = std::fs::read_to_string(config_dir.join("ui-settings.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).ok())
            .unwrap_or(Value::Object(Map::new()));
        Self::from_value(&value)
    }

    /// `loadSettings`, including every normalisation step.
    pub fn from_value(saved: &Value) -> Self {
        let mut settings = Self::default();
        let get_string = |key: &str| saved.get(key).and_then(Value::as_str).map(str::to_owned);
        let get_bool = |key: &str| saved.get(key).map(|_| flag(saved, key));
        if let Some(theme) = get_string("theme") {
            settings.theme = if theme == "light" { "light".into() } else { "dark".into() };
        }
        if let Some(value) = get_string("accent") {
            settings.accent = value;
        }
        if let Some(value) = get_string("backgroundColor") {
            settings.background_color = value;
        }
        for (key, slot) in [
            ("fontSize", &mut settings.font_size),
            ("tableTextSize", &mut settings.table_text_size),
            ("navigationTextSize", &mut settings.navigation_text_size),
            ("secondaryTextSize", &mut settings.secondary_text_size),
        ] {
            let raw = match saved.get(key) {
                Some(Value::String(text)) => text.clone(),
                Some(Value::Number(number)) => number.to_string(),
                _ => "default".into(),
            };
            *slot = normalize_font_size(&raw);
        }
        settings.sidebar_collapsed = get_bool("sidebarCollapsed").unwrap_or(false);
        if saved.get("interval").is_some() {
            settings.interval = num(saved, "interval").max(0.0) as u64;
        }
        settings.confirm_end = saved.get("confirmEnd").map(|v| v != &Value::Bool(false)).unwrap_or(true);
        settings.pause_when_hidden = saved
            .get("pauseWhenHidden")
            .map(|v| v != &Value::Bool(false))
            .unwrap_or(true);
        settings.always_on_top = get_bool("alwaysOnTop").unwrap_or(false);
        settings.cpu_graph_mode = if get_string("cpuGraphMode").as_deref() == Some("cores") {
            "cores".into()
        } else {
            "overall".into()
        };
        if let Some(Value::Object(map)) = saved.get("gpuEngineSelections") {
            for (index, values) in map {
                if index.chars().all(|c| c.is_ascii_digit())
                    && index.parse::<u32>().is_ok_and(|value| value < 32)
                    && let Some(values) = values.as_array()
                {
                    settings.gpu_engine_selections.insert(
                        index.clone(),
                        values
                            .iter()
                            .take(3)
                            .map(|value| {
                                value.as_str().map(|text| text.chars().take(160).collect()).unwrap_or_default()
                            })
                            .collect(),
                    );
                }
            }
        }
        settings.process_columns =
            normalize_table_columns(string_list(saved.get("processColumns")).as_deref(), Table::Processes);
        settings.history_columns =
            normalize_table_columns(string_list(saved.get("historyColumns")).as_deref(), Table::History);
        settings.detail_columns =
            normalize_table_columns(string_list(saved.get("detailColumns")).as_deref(), Table::Details);
        if let Some(Value::Object(tables)) = saved.get("tableColumnWidths") {
            for table in [Table::Processes, Table::History, Table::Details] {
                if let Some(Value::Object(values)) = tables.get(table.key()) {
                    let entry = settings.table_column_widths.entry(table.key().into()).or_default();
                    for (id, width) in values {
                        let width = crate::model::number(Some(width));
                        if table.definition(id).is_some() && width.is_finite() {
                            entry.insert(id.clone(), width.round().clamp(70.0, 480.0) as f32);
                        }
                    }
                }
            }
        }
        settings.last_page = get_string("lastPage")
            .filter(|page| crate::app::Page::from_key(page).is_some())
            .unwrap_or_else(|| "processes".into());
        settings.performance_resource = get_string("performanceResource")
            .filter(|value| valid_resource(value))
            .unwrap_or_else(|| "cpu".into());
        settings.process_filter = get_string("processFilter")
            .filter(|value| ["all", "apps", "background"].contains(&value.as_str()))
            .unwrap_or_else(|| "all".into());
        settings.process_sort = Sort::normalize(saved.get("processSort"), Table::Processes, Sort::new("cpu", -1));
        settings.history_sort =
            Sort::normalize(saved.get("historySort"), Table::History, Sort::new("cpuSeconds", -1));
        settings.detail_sort = Sort::normalize(saved.get("detailSort"), Table::Details, Sort::new("name", 1));
        settings.network_tools_enabled = get_bool("networkToolsEnabled").unwrap_or(false);
        settings.network_start_engine_on_launch = get_bool("networkStartEngineOnLaunch").unwrap_or(false);
        settings.network_aqm_profile = get_string("networkAqmProfile")
            .filter(|value| ["latency", "balanced", "throughput"].contains(&value.as_str()))
            .unwrap_or_else(|| "balanced".into());
        let refresh = num(saved, "networkRefreshInterval") as u64;
        settings.network_refresh_interval = if [1000, 2500, 5000].contains(&refresh) { refresh } else { 2500 };
        let network_key = saved.get("networkSort").map(|value| text(value, "key")).unwrap_or_default();
        settings.network_sort = if ["network", "endpoints", "name"].contains(&network_key.as_str()) {
            let direction = if network_key == "name" { 1 } else { -1 };
            Sort::new(&network_key, direction)
        } else {
            Sort::new("network", -1)
        };
        settings.accent = normalize_hex_color(&settings.accent).unwrap_or_else(|| "#6fe4b5".into());
        settings.background_color = normalize_hex_color(&settings.background_color).unwrap_or_else(|| {
            if settings.theme == "light" { "#f3f5f6".into() } else { "#090b0e".into() }
        });
        settings
    }

    pub fn to_value(&self) -> Value {
        let widths: Map<String, Value> = self
            .table_column_widths
            .iter()
            .map(|(table, values)| {
                (
                    table.clone(),
                    Value::Object(
                        values
                            .iter()
                            .map(|(id, width)| (id.clone(), Value::from(*width as f64)))
                            .collect(),
                    ),
                )
            })
            .collect();
        json!({
            "theme": self.theme,
            "accent": self.accent,
            "backgroundColor": self.background_color,
            "fontSize": self.font_size,
            "tableTextSize": self.table_text_size,
            "navigationTextSize": self.navigation_text_size,
            "secondaryTextSize": self.secondary_text_size,
            "sidebarCollapsed": self.sidebar_collapsed,
            "interval": self.interval,
            "confirmEnd": self.confirm_end,
            "pauseWhenHidden": self.pause_when_hidden,
            "alwaysOnTop": self.always_on_top,
            "cpuGraphMode": self.cpu_graph_mode,
            "gpuEngineSelections": self.gpu_engine_selections,
            "processColumns": self.process_columns,
            "historyColumns": self.history_columns,
            "detailColumns": self.detail_columns,
            "tableColumnWidths": widths,
            "lastPage": self.last_page,
            "performanceResource": self.performance_resource,
            "processFilter": self.process_filter,
            "processSort": self.process_sort.to_value(),
            "historySort": self.history_sort.to_value(),
            "detailSort": self.detail_sort.to_value(),
            "networkToolsEnabled": self.network_tools_enabled,
            "networkAqmProfile": self.network_aqm_profile,
            "networkRefreshInterval": self.network_refresh_interval,
            "networkSort": self.network_sort.to_value(),
            "networkStartEngineOnLaunch": self.network_start_engine_on_launch,
        })
    }

    pub fn save(&self, config_dir: &Path) {
        let _ = std::fs::create_dir_all(config_dir);
        if let Ok(text) = serde_json::to_string_pretty(&self.to_value()) {
            let _ = std::fs::write(config_dir.join("ui-settings.json"), text);
        }
    }

    pub fn columns(&self, table: Table) -> &Vec<String> {
        match table {
            Table::Processes => &self.process_columns,
            Table::History => &self.history_columns,
            Table::Details => &self.detail_columns,
        }
    }

    pub fn columns_mut(&mut self, table: Table) -> &mut Vec<String> {
        match table {
            Table::Processes => &mut self.process_columns,
            Table::History => &mut self.history_columns,
            Table::Details => &mut self.detail_columns,
        }
    }

    pub fn sort(&self, table: Table) -> &Sort {
        match table {
            Table::Processes => &self.process_sort,
            Table::History => &self.history_sort,
            Table::Details => &self.detail_sort,
        }
    }

    pub fn sort_mut(&mut self, table: Table) -> &mut Sort {
        match table {
            Table::Processes => &mut self.process_sort,
            Table::History => &mut self.history_sort,
            Table::Details => &mut self.detail_sort,
        }
    }

    pub fn widths(&self, table: Table) -> Option<&BTreeMap<String, f32>> {
        self.table_column_widths.get(table.key())
    }

    pub fn widths_mut(&mut self, table: Table) -> &mut BTreeMap<String, f32> {
        self.table_column_widths.entry(table.key().into()).or_default()
    }

    pub fn column_width(&self, table: Table, column: &ColumnDef) -> f32 {
        self.widths(table)
            .and_then(|widths| widths.get(column.id).copied())
            .unwrap_or(column.width)
    }

    pub fn size(&self, value: &str) -> f32 {
        value.parse().unwrap_or(12.0)
    }
}

pub fn valid_resource(value: &str) -> bool {
    if ["cpu", "memory", "network"].contains(&value) {
        return true;
    }
    for prefix in ["disk-", "gpu-"] {
        if let Some(rest) = value.strip_prefix(prefix) {
            return !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit());
        }
    }
    false
}

#[derive(Clone, Debug)]
pub struct Behavior {
    pub minimize_to_tray: bool,
    pub start_minimized: bool,
    pub start_with_windows: bool,
    pub auto_check_updates: bool,
}

impl Default for Behavior {
    fn default() -> Self {
        Self {
            minimize_to_tray: false,
            start_minimized: false,
            start_with_windows: false,
            auto_check_updates: true,
        }
    }
}

impl Behavior {
    pub fn load(config_dir: &Path) -> Self {
        let mut behavior = Self::default();
        if let Some(value) = std::fs::read_to_string(config_dir.join("behavior.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).ok())
        {
            for (key, slot) in [
                ("minimizeToTray", &mut behavior.minimize_to_tray),
                ("startMinimized", &mut behavior.start_minimized),
                ("startWithWindows", &mut behavior.start_with_windows),
                ("autoCheckUpdates", &mut behavior.auto_check_updates),
            ] {
                if value.get(key).is_some() {
                    *slot = flag(&value, key);
                }
            }
        }
        behavior
    }

    pub fn save(&self, config_dir: &Path) {
        let _ = std::fs::create_dir_all(config_dir);
        let value = json!({
            "minimizeToTray": self.minimize_to_tray,
            "startMinimized": self.start_minimized,
            "startWithWindows": self.start_with_windows,
            "autoCheckUpdates": self.auto_check_updates,
        });
        if let Ok(text) = serde_json::to_string_pretty(&value) {
            let _ = std::fs::write(config_dir.join("behavior.json"), text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colours_normalise() {
        assert_eq!(normalize_hex_color("6FE4B5").as_deref(), Some("#6fe4b5"));
        assert_eq!(normalize_hex_color("#abc").as_deref(), Some("#aabbcc"));
        assert_eq!(normalize_hex_color("#12345"), None);
    }

    #[test]
    fn legacy_font_sizes_map() {
        assert_eq!(normalize_font_size("large"), "16");
        assert_eq!(normalize_font_size("default"), "12");
        assert_eq!(normalize_font_size("8"), "8");
    }

    #[test]
    fn columns_keep_name_and_drop_unknown() {
        let columns = normalize_table_columns(Some(&["cpu".into(), "bogus".into(), "cpu".into()]), Table::Processes);
        assert_eq!(columns, vec!["name".to_owned(), "cpu".to_owned()]);
        let only_name = normalize_table_columns(Some(&["name".into()]), Table::Details);
        assert_eq!(only_name.len(), 7);
    }

    #[test]
    fn electron_settings_round_trip() {
        let saved = json!({
            "theme": "light", "accent": "5DB5FF", "fontSize": "large", "interval": 1000,
            "processSort": { "key": "memory", "direction": 1 }, "networkRefreshInterval": 777,
            "tableColumnWidths": { "processes": { "name": 900, "pid": 10 } }, "lastPage": "network"
        });
        let settings = UiSettings::from_value(&saved);
        assert_eq!(settings.theme, "light");
        assert_eq!(settings.accent, "#5db5ff");
        assert_eq!(settings.font_size, "16");
        assert_eq!(settings.interval, 1000);
        assert_eq!(settings.process_sort, Sort::new("memory", 1));
        assert_eq!(settings.network_refresh_interval, 2500);
        assert_eq!(settings.background_color, "#090b0e");
        assert_eq!(settings.widths(Table::Processes).unwrap()["name"], 480.0);
        assert_eq!(settings.widths(Table::Processes).unwrap()["pid"], 70.0);
        assert_eq!(settings.last_page, "network");
        let again = UiSettings::from_value(&settings.to_value());
        assert_eq!(again.process_columns, settings.process_columns);
    }
}
