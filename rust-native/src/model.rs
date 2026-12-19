//! Data the backend collects, parsed leniently from PowerShell JSON, and the
//! formatting helpers shared by every page (ports of `app.js` helpers).

use std::sync::Arc;

use serde_json::Value;

// ---------------------------------------------------------------------------
// JSON helpers (PowerShell emits single items as objects and numbers as text)
// ---------------------------------------------------------------------------

pub fn as_array(value: Option<&Value>) -> Vec<Value> {
    match value {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items.iter().filter(|item| !item.is_null()).cloned().collect(),
        Some(other) => vec![other.clone()],
    }
}

pub fn num(value: &Value, key: &str) -> f64 {
    number(value.get(key))
}

pub fn number(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
        Some(Value::String(text)) => text.trim().parse().unwrap_or(0.0),
        Some(Value::Bool(flag)) => f64::from(u8::from(*flag)),
        _ => 0.0,
    }
    .pipe_finite()
}

trait Finite {
    fn pipe_finite(self) -> f64;
}
impl Finite for f64 {
    fn pipe_finite(self) -> f64 {
        if self.is_finite() { self } else { 0.0 }
    }
}

pub fn text(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

pub fn flag(value: &Value, key: &str) -> bool {
    match value.get(key) {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0) != 0.0,
        Some(Value::String(text)) => !text.is_empty() && text != "false" && text != "0",
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Live snapshot
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct Process {
    pub pid: u32,
    pub parent_pid: u32,
    pub name: String,
    pub cpu: f64,
    pub memory: f64,
    pub read: f64,
    pub write: f64,
    pub threads: f64,
    pub handles: f64,
    pub is_app: bool,
    pub priority: Option<String>,
    pub affinity_mask: Option<String>,
    pub gpu: f64,
    /// Dedicated GPU memory in use, in bytes.
    pub vram: f64,
    pub network_received: f64,
    pub network_sent: f64,
    pub network: f64,
    /// Set on grouped app rows: number of processes that make up the row.
    pub process_count: usize,
}

impl Process {
    pub fn from_value(value: &Value) -> Option<Self> {
        let pid = num(value, "pid") as u32;
        if pid == 0 {
            return None;
        }
        let optional = |key: &str| {
            let text = text(value, key);
            (!text.is_empty()).then_some(text)
        };
        Some(Self {
            pid,
            parent_pid: num(value, "parentPid") as u32,
            name: text(value, "name"),
            cpu: num(value, "cpu"),
            memory: num(value, "memory"),
            read: num(value, "read"),
            write: num(value, "write"),
            threads: num(value, "threads"),
            handles: num(value, "handles"),
            is_app: flag(value, "isApp"),
            priority: optional("priority"),
            affinity_mask: optional("affinityMask"),
            gpu: 0.0,
            vram: 0.0,
            network_received: 0.0,
            network_sent: 0.0,
            network: 0.0,
            process_count: 1,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct MemoryStats {
    pub total: f64,
    pub used: f64,
    pub free: f64,
    pub cached: f64,
    pub committed: f64,
    pub commit_limit: f64,
    pub paged_pool: f64,
    pub non_paged_pool: f64,
}

#[derive(Clone, Debug, Default)]
pub struct NetworkRate {
    pub received: f64,
    pub sent: f64,
}

#[derive(Clone, Debug, Default)]
pub struct DiskLive {
    pub name: String,
    pub activity: f64,
    pub read: f64,
    pub write: f64,
    pub queue: f64,
}

#[derive(Clone, Debug, Default)]
pub struct GpuEngine {
    pub name: String,
    pub value: f64,
}

#[derive(Clone, Debug, Default)]
pub struct GpuAdapterLive {
    pub index: usize,
    pub utilization: f64,
    pub engines: Vec<GpuEngine>,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// Local clock time the snapshot was taken, formatted for "Updated …".
    pub time_label: String,
    pub cpu: f64,
    pub cpu_cores: Vec<f64>,
    pub cpu_clock: f64,
    pub memory: MemoryStats,
    pub network: NetworkRate,
    pub disks: Vec<DiskLive>,
    pub gpu_engines: Vec<GpuAdapterLive>,
    pub uptime: f64,
    pub processes: Arc<Vec<Process>>,
}

// ---------------------------------------------------------------------------
// Static hardware information
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct Adapter {
    pub name: String,
    pub description: String,
    pub speed: f64,
    pub kind: String,
    pub mac: String,
    pub ipv4: String,
    pub gateway: String,
}

#[derive(Clone, Debug, Default)]
pub struct GpuInfo {
    pub name: String,
    pub memory: f64,
    pub driver: String,
    pub resolution: String,
    pub refresh_rate: f64,
}

#[derive(Clone, Debug, Default)]
pub struct DiskInfo {
    pub name: String,
    pub label: String,
    pub size: f64,
    pub free: f64,
    pub filesystem: String,
    pub model: String,
}

#[derive(Clone, Debug, Default)]
pub struct StaticInfo {
    pub os: String,
    pub cpu: String,
    pub cores: f64,
    pub logical: f64,
    pub max_clock: f64,
    pub memory_speed: f64,
    pub adapters: Vec<Adapter>,
    pub gpu: Vec<GpuInfo>,
    pub disks: Vec<DiskInfo>,
    pub lan_ip: Option<String>,
    pub wan_ip: Option<String>,
    pub loaded: bool,
}

impl StaticInfo {
    pub fn apply_info(&mut self, info: &Value) {
        self.os = text(info, "os");
        self.cpu = text(info, "cpu");
        self.cores = num(info, "cores");
        self.logical = num(info, "logical");
        self.max_clock = num(info, "maxClock");
        self.memory_speed = info.get("memory").map(|memory| num(memory, "speed")).unwrap_or(0.0);
        self.adapters = as_array(info.get("adapters"))
            .iter()
            .map(|adapter| Adapter {
                name: text(adapter, "name"),
                description: text(adapter, "description"),
                speed: num(adapter, "speed"),
                kind: text(adapter, "type"),
                mac: text(adapter, "mac"),
                ipv4: text(adapter, "ipv4"),
                gateway: text(adapter, "gateway"),
            })
            .collect();
    }

    pub fn parse_gpus(value: Option<&Value>) -> Vec<GpuInfo> {
        as_array(value)
            .iter()
            .map(|gpu| GpuInfo {
                name: text(gpu, "name"),
                memory: num(gpu, "memory"),
                driver: text(gpu, "driver"),
                resolution: text(gpu, "resolution"),
                refresh_rate: num(gpu, "refreshRate"),
            })
            .collect()
    }

    pub fn parse_disks(value: Option<&Value>) -> Vec<DiskInfo> {
        as_array(value)
            .iter()
            .map(|disk| DiskInfo {
                name: text(disk, "name"),
                label: text(disk, "label"),
                size: num(disk, "size"),
                free: num(disk, "free"),
                filesystem: text(disk, "filesystem"),
                model: text(disk, "model"),
            })
            .collect()
    }

    pub fn logical_or_default(&self) -> usize {
        if self.logical > 0.0 {
            self.logical as usize
        } else {
            crate::platform::logical_processors()
        }
    }
}

/// One entry from the LibreHardwareMonitor GPU query (`system:gpu-metrics`).
#[derive(Clone, Debug, Default)]
pub struct GpuMetric {
    pub name: String,
    pub total: f64,
    pub used: f64,
    pub free: f64,
    pub utilization: f64,
    pub power: f64,
    pub core_clock: f64,
    pub memory_clock: f64,
    pub engines: Vec<GpuEngine>,
    pub has_total: bool,
}

impl GpuMetric {
    pub fn from_value(value: &Value) -> Self {
        Self {
            name: text(value, "name"),
            total: num(value, "total"),
            used: num(value, "used"),
            free: num(value, "free"),
            utilization: num(value, "utilization"),
            power: num(value, "power"),
            core_clock: num(value, "coreClock"),
            memory_clock: num(value, "memoryClock"),
            engines: as_array(value.get("engines"))
                .iter()
                .map(|engine| GpuEngine {
                    name: {
                        let name = text(engine, "name");
                        if name.is_empty() { "GPU engine".into() } else { name }
                    },
                    value: num(engine, "value"),
                })
                .collect(),
            has_total: true,
        }
    }
}

// ---------------------------------------------------------------------------
// Other pages
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct User {
    pub name: String,
    pub full_name: String,
    pub domain: String,
    pub status: String,
    pub kind: String,
    pub image_path: String,
    pub is_current: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Service {
    pub name: String,
    pub display_name: String,
    pub status: String,
    pub start_type: String,
    pub pid: u32,
    pub description: String,
    pub account: String,
}

#[derive(Clone, Debug, Default)]
pub struct ProcessDetail {
    pub pid: u32,
    pub parent_pid: u32,
    pub name: String,
    pub path: String,
    pub command_line: String,
    pub user: String,
    pub priority: String,
    pub mask: String,
    pub start_time: String,
    pub description: String,
    pub logical_processors: usize,
    pub icon_override: bool,
    pub icon_override_source: String,
}

#[derive(Clone, Debug, Default)]
pub struct Scheduling {
    pub pid: u32,
    pub name: String,
    pub path: String,
    pub priority: String,
    pub logical_processors: usize,
    pub system_logical_processors: usize,
    pub cores: Vec<usize>,
    pub mask: String,
    pub affinity_persistent: bool,
    pub priority_persistent: bool,
}

#[derive(Clone, Debug, Default)]
pub struct NetworkConnection {
    pub protocol: String,
    pub pid: u32,
    pub process_name: String,
    pub path: String,
    pub is_app: bool,
    pub root_pid: u32,
    pub root_name: String,
    pub root_path: String,
    pub root_is_app: bool,
    pub local_address: String,
    pub local_port: u32,
    pub remote_address: String,
    pub remote_port: u32,
    pub state: String,
}

impl NetworkConnection {
    pub fn from_value(value: &Value) -> Self {
        Self {
            protocol: text(value, "protocol"),
            pid: num(value, "pid") as u32,
            process_name: text(value, "processName"),
            path: text(value, "path"),
            is_app: flag(value, "isApp"),
            root_pid: num(value, "rootPid") as u32,
            root_name: text(value, "rootName"),
            root_path: text(value, "rootPath"),
            root_is_app: flag(value, "rootIsApp"),
            local_address: text(value, "localAddress"),
            local_port: num(value, "localPort") as u32,
            remote_address: text(value, "remoteAddress"),
            remote_port: num(value, "remotePort") as u32,
            state: text(value, "state"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetworkPolicy {
    pub id: String,
    pub path: String,
    pub name: String,
    pub block: String,
    pub priority: String,
    pub upload_bps: f64,
    pub download_bps: f64,
}

impl NetworkPolicy {
    pub fn from_value(value: &Value) -> Self {
        let block = text(value, "block");
        let priority = text(value, "priority");
        Self {
            id: text(value, "id"),
            path: text(value, "path"),
            name: text(value, "name"),
            block: if block.is_empty() { "none".into() } else { block },
            priority: if priority.is_empty() { "normal".into() } else { priority },
            upload_bps: num(value, "uploadBps"),
            download_bps: num(value, "downloadBps"),
        }
    }

    pub fn to_value(&self) -> Value {
        serde_json::json!({
            "id": self.id,
            "path": self.path,
            "name": self.name,
            "block": self.block,
            "priority": self.priority,
            "uploadBps": self.upload_bps,
            "downloadBps": self.download_bps,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct TrafficItem {
    pub path: String,
    pub upload_bps: f64,
    pub download_bps: f64,
    pub upload_bytes: f64,
    pub download_bytes: f64,
}

#[derive(Clone, Debug, Default)]
pub struct DriverStatus {
    pub installed: bool,
    pub running: bool,
    pub package_present: bool,
    pub package_ready: bool,
    pub signature: String,
    pub version: String,
    pub policies: f64,
    pub queued_bytes: f64,
    pub queue_mode: String,
    pub capture_mode: String,
    pub unmanaged_bypass: bool,
    pub capture_ports: f64,
    pub capture_rebuild_failures: f64,
    pub active_flows: f64,
    pub dropped_packets: f64,
    pub aqm_dropped_packets: f64,
    pub route_cache_hits: f64,
    pub route_cache_misses: f64,
    pub send_failures: f64,
    pub observed_flows: f64,
    pub mapped_packets: f64,
    pub policy_matched_packets: f64,
    pub fast_path_packets: f64,
    pub queued_policy_packets: f64,
    pub receive_workers: f64,
    pub scheduler_workers: f64,
    pub average_batch_size: f64,
    pub average_scheduler_batch_size: f64,
    pub codel_target_ms: f64,
    pub aqm_profile: String,
    pub download_shaping: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TaskManagerReplacement {
    pub available: bool,
    pub enabled: bool,
    pub conflict: bool,
    pub message: String,
}

// ---------------------------------------------------------------------------
// Formatting (ports of the `app.js` helpers)
// ---------------------------------------------------------------------------

/// `formatBytes(bytes, 1)`.
pub fn format_bytes(bytes: f64) -> String {
    format_bytes_decimals(bytes, 1)
}

pub fn format_bytes_decimals(bytes: f64, decimals: usize) -> String {
    let value = if bytes.is_finite() { bytes } else { 0.0 };
    if value == 0.0 {
        return "0 B".into();
    }
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let index = ((value.abs().ln() / 1024f64.ln()).floor()).clamp(0.0, 4.0) as usize;
    let scaled = value / 1024f64.powi(index as i32);
    let decimals = if index > 1 { decimals } else { 0 };
    format!("{} {}", to_fixed(scaled, decimals), UNITS[index])
}

pub fn format_rate(bytes: f64) -> String {
    format!("{}/s", format_bytes(bytes))
}

/// JavaScript `Number.prototype.toFixed` (round half away from zero on the decimal text).
pub fn to_fixed(value: f64, decimals: usize) -> String {
    if !value.is_finite() {
        return "0".into();
    }
    let factor = 10f64.powi(decimals as i32);
    let rounded = (value * factor).round() / factor;
    let text = format!("{rounded:.decimals$}");
    if text.starts_with('-') && text.trim_start_matches(['-', '0', '.']).is_empty() {
        text.trim_start_matches('-').to_owned()
    } else {
        text
    }
}

pub fn format_link_speed(bits: f64) -> String {
    if bits == 0.0 || !bits.is_finite() {
        return "—".into();
    }
    if bits >= 1e9 {
        return format!("{} Gbps", to_fixed(bits / 1e9, if bits >= 10e9 { 0 } else { 1 }));
    }
    if bits >= 1e6 {
        return format!("{} Mbps", to_fixed(bits / 1e6, 0));
    }
    format!("{} Kbps", to_fixed(bits / 1e3, 0))
}

pub fn format_duration(seconds: f64) -> String {
    let value = seconds.max(0.0);
    let days = (value / 86_400.0).floor();
    let hours = ((value % 86_400.0) / 3600.0).floor();
    let minutes = ((value % 3600.0) / 60.0).floor();
    if days > 0.0 {
        format!("{days}d {hours}h")
    } else if hours > 0.0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

/// `Number.prototype.toLocaleString()` for integers (en-US grouping).
pub fn locale_number(value: f64) -> String {
    let rounded = value.round();
    let negative = rounded < 0.0;
    let digits = format!("{}", rounded.abs() as u64);
    let mut out = String::new();
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(character);
    }
    if negative { format!("-{out}") } else { out }
}

/// `toLocaleString()` for possibly fractional numbers (up to three decimals).
pub fn locale_decimal(value: f64) -> String {
    let whole = value.trunc();
    let fraction = ((value - whole).abs() * 1000.0).round() as u64;
    let mut text = locale_number(whole);
    if fraction > 0 {
        let digits = format!("{fraction:03}");
        text.push('.');
        text.push_str(digits.trim_end_matches('0'));
    }
    text
}

/// `friendlyName`: drops `#n` and `.exe`, turns `_`/`-` into spaces, capitalises words.
pub fn friendly_name(name: &str) -> String {
    let mut value = name.to_owned();
    if let Some(position) = value.rfind('#')
        && value[position + 1..].chars().all(|c| c.is_ascii_digit())
        && position + 1 < value.len()
    {
        value.truncate(position);
    }
    if value.to_ascii_lowercase().ends_with(".exe") {
        value.truncate(value.len() - 4);
    }
    let mut out = String::with_capacity(value.len());
    let mut previous_separator = false;
    for character in value.chars() {
        if character == '_' || character == '-' {
            if !previous_separator {
                out.push(' ');
            }
            previous_separator = true;
        } else {
            out.push(character);
            previous_separator = false;
        }
    }
    // `\b\w` uppercases the first word character after a non-word character.
    let mut result = String::with_capacity(out.len());
    let mut previous_word = false;
    for character in out.chars() {
        let word = character.is_ascii_alphanumeric() || character == '_';
        if word && !previous_word {
            result.extend(character.to_uppercase());
        } else {
            result.push(character);
        }
        previous_word = word;
    }
    result
}

pub fn process_initial(name: &str) -> String {
    friendly_name(name)
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_else(|| "?".into())
}

/// Process name without `#n`, lower-cased: the identity used for icon families.
pub fn process_identity(name: &str) -> String {
    let mut value = name.to_owned();
    if let Some(position) = value.rfind('#')
        && position + 1 < value.len()
        && value[position + 1..].chars().all(|c| c.is_ascii_digit())
    {
        value.truncate(position);
    }
    value.to_lowercase()
}

pub fn format_priority(value: Option<&str>) -> String {
    match value {
        Some("BelowNormal") => "Below normal".into(),
        Some("AboveNormal") => "Above normal".into(),
        Some(other) if !other.is_empty() => other.into(),
        _ => "Unavailable".into(),
    }
}

pub fn parse_mask(mask: &str) -> Option<u64> {
    let trimmed = mask.trim();
    trimmed
        .parse::<u64>()
        .ok()
        .or_else(|| trimmed.parse::<i64>().ok().map(|value| value as u64))
}

pub fn format_affinity(mask: Option<&str>, logical_processors: usize) -> String {
    let Some(value) = mask.and_then(parse_mask) else {
        return "Unavailable".into();
    };
    let count = logical_processors.clamp(1, 64);
    let cores: Vec<usize> = (0..count).filter(|core| value & (1u64 << core) != 0).collect();
    if cores.is_empty() {
        return "Unavailable".into();
    }
    if cores.len() == count {
        return format!("All {count} cores");
    }
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for core in cores {
        match ranges.last_mut() {
            Some(last) if core == last.1 + 1 => last.1 = core,
            _ => ranges.push((core, core)),
        }
    }
    ranges
        .iter()
        .map(|(start, end)| {
            if start == end {
                format!("CPU {start}")
            } else {
                format!("CPU {start}–{end}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn network_endpoint(address: &str, port: u32) -> String {
    let value = if address.is_empty() { "—" } else { address };
    if port == 0 {
        return value.into();
    }
    if value.contains(':') {
        format!("[{value}]:{port}")
    } else {
        format!("{value}:{port}")
    }
}

pub fn network_rate_value(bits: f64) -> String {
    if bits == 0.0 {
        return "Unlimited".into();
    }
    if bits >= 1e6 {
        let decimals = if bits % 1e6 != 0.0 { 1 } else { 0 };
        format!("{} Mbps", to_fixed(bits / 1e6, decimals))
    } else {
        let decimals = if bits % 1e3 != 0.0 { 1 } else { 0 };
        format!("{} Kbps", to_fixed(bits / 1e3, decimals))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_match_javascript() {
        assert_eq!(format_bytes(0.0), "0 B");
        assert_eq!(format_bytes(512.0), "512 B");
        assert_eq!(format_bytes(2048.0), "2 KB");
        assert_eq!(format_bytes(5.5 * 1024.0 * 1024.0), "5.5 MB");
        assert_eq!(format_rate(1536.0), "2 KB/s");
    }

    #[test]
    fn friendly_names() {
        assert_eq!(friendly_name("chrome#3"), "Chrome");
        assert_eq!(friendly_name("ms-teams.exe"), "Ms Teams");
        assert_eq!(friendly_name("svchost"), "Svchost");
        assert_eq!(friendly_name("System"), "System");
        assert_eq!(process_identity("Chrome#12"), "chrome");
    }

    #[test]
    fn affinity_ranges() {
        assert_eq!(format_affinity(Some("255"), 8), "All 8 cores");
        assert_eq!(format_affinity(Some("13"), 8), "CPU 0, CPU 2–3");
        assert_eq!(format_affinity(None, 8), "Unavailable");
        assert_eq!(format_affinity(Some("-1"), 4), "All 4 cores");
    }

    #[test]
    fn durations_and_numbers() {
        assert_eq!(format_duration(90_061.0), "1d 1h");
        assert_eq!(format_duration(3_720.0), "1h 2m");
        assert_eq!(locale_number(1_234_567.0), "1,234,567");
        assert_eq!(network_rate_value(1_500_000.0), "1.5 Mbps");
        assert_eq!(network_rate_value(0.0), "Unlimited");
        assert_eq!(network_endpoint("::1", 80), "[::1]:80");
        assert_eq!(format_link_speed(1e9), "1.0 Gbps");
    }
}
