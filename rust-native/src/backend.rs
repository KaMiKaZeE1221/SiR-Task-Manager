//! Everything the Electron main process did for the renderer: live telemetry,
//! static hardware information, processes, services, users, scheduling rules,
//! Task Manager replacement and the System Monitor companion. Every call here
//! blocks, so the UI runs them on worker threads through [`Backend::spawn`].

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::icons::{Icon, IconStore};
use crate::model::{
    DiskLive, GpuAdapterLive, GpuEngine, GpuMetric, MemoryStats, NetworkPolicy, NetworkRate, Process, ProcessDetail,
    Scheduling, Service, Snapshot, StaticInfo, TaskManagerReplacement, TrafficItem, User, as_array, flag, num, text,
};
use crate::platform;
use crate::ps::{self, ps_json, ps_json_default, ps_quote, powershell};
use crate::settings::{Behavior, UiSettings};

pub const SYSTEM_MONITOR_REPOSITORY: &str = "https://github.com/KaMiKaZeE1221/SiR-System-Monitor";
pub const TASK_MANAGER_FLAG: &str = "--task-manager-replacement";
const TASK_MANAGER_IFEO_KEY: &str =
    "Registry::HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Image File Execution Options\\taskmgr.exe";
pub const ALLOWED_PRIORITIES: [&str; 5] = ["Idle", "BelowNormal", "Normal", "AboveNormal", "High"];

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

// ---------------------------------------------------------------------------
// Persistent scheduling rules (process-affinity.json / process-priority.json)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct AffinityPolicy {
    pub id: String,
    pub path: String,
    pub name: String,
    pub mask: u64,
    pub cores: Vec<usize>,
}

#[derive(Clone, Debug)]
pub struct PriorityPolicy {
    pub id: String,
    pub path: String,
    pub name: String,
    pub priority: String,
}

pub fn affinity_policy_id(path: &str) -> String {
    Sha256::digest(platform::resolve_path(path).to_lowercase().as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()[..24]
        .to_owned()
}

pub fn affinity_core_count() -> usize {
    platform::logical_processors().clamp(1, 64)
}

pub fn affinity_mask_from_cores(values: &[usize]) -> Result<(Vec<usize>, u64), String> {
    let count = affinity_core_count();
    let mut cores: Vec<usize> = values.iter().copied().filter(|core| *core < count).collect();
    cores.sort_unstable();
    cores.dedup();
    if cores.is_empty() {
        return Err("Select at least one logical processor.".into());
    }
    let mask = cores.iter().fold(0u64, |mask, core| mask | (1u64 << core));
    Ok((cores, mask))
}

pub fn affinity_cores_from_mask(mask: u64) -> Vec<usize> {
    (0..affinity_core_count()).filter(|core| mask & (1u64 << core) != 0).collect()
}

fn parse_mask_value(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::String(text) => text
            .trim()
            .parse::<u64>()
            .ok()
            .or_else(|| text.trim().parse::<i64>().ok().map(|value| value as u64)),
        Value::Number(number) => number.as_u64().or_else(|| number.as_i64().map(|value| value as u64)),
        _ => None,
    }
}

fn read_object(path: &Path) -> serde_json::Map<String, Value> {
    match std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).ok())
    {
        Some(Value::Object(map)) => map,
        _ => Default::default(),
    }
}

fn write_value(path: &Path, value: &Value) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(value) {
        let _ = std::fs::write(path, text);
    }
}

fn sanitize_affinity(value: serde_json::Map<String, Value>) -> BTreeMap<String, AffinityPolicy> {
    let mut result = BTreeMap::new();
    let limit = if affinity_core_count() >= 64 { u64::MAX } else { (1u64 << affinity_core_count()) - 1 };
    for policy in value.values() {
        let path = text(policy, "path");
        if path.is_empty() || !Path::new(&path).exists() {
            continue;
        }
        let Some(mask) = parse_mask_value(policy.get("mask")) else { continue };
        if mask == 0 || mask > limit {
            continue;
        }
        let path = platform::resolve_path(&path);
        let id = affinity_policy_id(&path);
        result.insert(
            id.clone(),
            AffinityPolicy { id, name: platform::file_name(&path), path, mask, cores: affinity_cores_from_mask(mask) },
        );
    }
    result
}

fn sanitize_priority(value: serde_json::Map<String, Value>) -> BTreeMap<String, PriorityPolicy> {
    let mut result = BTreeMap::new();
    for policy in value.values() {
        let path = text(policy, "path");
        let priority = text(policy, "priority");
        if path.is_empty() || !Path::new(&path).exists() || !ALLOWED_PRIORITIES.contains(&priority.as_str()) {
            continue;
        }
        let path = platform::resolve_path(&path);
        let id = affinity_policy_id(&path);
        result.insert(id.clone(), PriorityPolicy { id, name: platform::file_name(&path), path, priority });
    }
    result
}

impl AffinityPolicy {
    fn to_value(&self) -> Value {
        json!({ "id": self.id, "path": self.path, "name": self.name, "mask": self.mask.to_string(), "cores": self.cores })
    }
}

impl PriorityPolicy {
    fn to_value(&self) -> Value {
        json!({ "id": self.id, "path": self.path, "name": self.name, "priority": self.priority })
    }
}

// ---------------------------------------------------------------------------
// Shared state
// ---------------------------------------------------------------------------

#[derive(Default)]
struct TelemetryState {
    last_network: Option<(f64, f64, Instant)>,
    cached_processes: Arc<Vec<Process>>,
    cached_at: Option<Instant>,
    last_cpu: Option<(u64, u64)>,
}

pub struct Shared {
    pub config_dir: PathBuf,
    collector: Mutex<crate::telemetry::Collector>,
    pub icons: IconStore,
    pub quitting: AtomicBool,
    network_flags: Mutex<(bool, String)>,
    policies: Mutex<BTreeMap<String, NetworkPolicy>>,
    affinity: Mutex<BTreeMap<String, AffinityPolicy>>,
    priority: Mutex<BTreeMap<String, PriorityPolicy>>,
    telemetry: Mutex<TelemetryState>,
    static_info: Mutex<Option<StaticInfo>>,
    external_ip: Mutex<Option<String>>,
    scheduling_cache: Mutex<HashMap<u32, (Instant, Scheduling)>>,
    enforcement_running: AtomicBool,
}

impl Shared {
    pub fn new(config_dir: PathBuf, settings: &UiSettings) -> Arc<Self> {
        let shared = Arc::new(Self {
            collector: Mutex::new(crate::telemetry::Collector::new()),
            icons: IconStore::new(&config_dir),
            quitting: AtomicBool::new(false),
            network_flags: Mutex::new((settings.network_tools_enabled, settings.network_aqm_profile.clone())),
            policies: Mutex::new(crate::network::load_policies(&config_dir)),
            affinity: Mutex::new(sanitize_affinity(read_object(&config_dir.join("process-affinity.json")))),
            priority: Mutex::new(sanitize_priority(read_object(&config_dir.join("process-priority.json")))),
            telemetry: Mutex::new(TelemetryState::default()),
            static_info: Mutex::new(None),
            external_ip: Mutex::new(None),
            scheduling_cache: Mutex::new(HashMap::new()),
            enforcement_running: AtomicBool::new(false),
            config_dir,
        });
        start_scheduling_enforcement(&shared);
        shared
    }

    pub fn network_flags(&self) -> (bool, String) {
        lock(&self.network_flags).clone()
    }

    pub fn set_network_flags(&self, enabled: bool, profile: &str) {
        *lock(&self.network_flags) = (enabled, profile.to_owned());
    }

    pub fn policies(&self) -> BTreeMap<String, NetworkPolicy> {
        lock(&self.policies).clone()
    }

    pub fn set_policies(&self, policies: BTreeMap<String, NetworkPolicy>) {
        *lock(&self.policies) = policies;
    }

    fn has_scheduling_policies(&self) -> bool {
        !lock(&self.affinity).is_empty() || !lock(&self.priority).is_empty()
    }

    fn save_scheduling_policies(&self) {
        let affinity: serde_json::Map<String, Value> =
            lock(&self.affinity).iter().map(|(key, policy)| (key.clone(), policy.to_value())).collect();
        let priority: serde_json::Map<String, Value> =
            lock(&self.priority).iter().map(|(key, policy)| (key.clone(), policy.to_value())).collect();
        write_value(&self.config_dir.join("process-affinity.json"), &Value::Object(affinity));
        write_value(&self.config_dir.join("process-priority.json"), &Value::Object(priority));
    }

    pub fn shutdown(&self) {
        self.quitting.store(true, Ordering::SeqCst);
        self.icons.save_cache();
    }
}

/// `syncSchedulingEnforcementTimer`: re-apply saved affinity and priority every 5 seconds.
fn start_scheduling_enforcement(shared: &Arc<Shared>) {
    if !shared.has_scheduling_policies() || shared.enforcement_running.swap(true, Ordering::SeqCst) {
        return;
    }
    let shared = Arc::clone(shared);
    std::thread::spawn(move || {
        loop {
            if shared.quitting.load(Ordering::SeqCst) || !shared.has_scheduling_policies() {
                break;
            }
            let affinity: HashMap<String, u64> =
                lock(&shared.affinity).values().map(|policy| (policy.path.to_lowercase(), policy.mask)).collect();
            let priority: HashMap<String, String> =
                lock(&shared.priority).values().map(|policy| (policy.path.to_lowercase(), policy.priority.clone())).collect();
            crate::telemetry::apply_scheduling(&affinity, &priority);
            for _ in 0..50 {
                std::thread::sleep(Duration::from_millis(100));
                if shared.quitting.load(Ordering::SeqCst) {
                    break;
                }
            }
        }
        shared.enforcement_running.store(false, Ordering::SeqCst);
    });
}

// ---------------------------------------------------------------------------
// Background jobs
// ---------------------------------------------------------------------------

pub type Job<E> = Box<dyn FnOnce(&Arc<Shared>) -> E + Send + 'static>;

pub struct Backend<E: Send + 'static> {
    pub shared: Arc<Shared>,
    sender: Sender<E>,
    receiver: Receiver<E>,
    repaint: Arc<Mutex<Option<eframe::egui::Context>>>,
}

impl<E: Send + 'static> Backend<E> {
    pub fn new(shared: Arc<Shared>) -> Self {
        let (sender, receiver) = channel();
        Self { shared, sender, receiver, repaint: Arc::new(Mutex::new(None)) }
    }

    pub fn set_context(&self, context: eframe::egui::Context) {
        *lock(&self.repaint) = Some(context);
    }

    pub fn sender(&self) -> Sender<E> {
        self.sender.clone()
    }

    pub fn wake(&self) {
        if let Some(context) = lock(&self.repaint).as_ref() {
            context.request_repaint();
        }
    }

    /// Run `job` on its own thread and deliver its event to the UI thread.
    pub fn spawn(&self, job: impl FnOnce(&Arc<Shared>) -> E + Send + 'static) {
        let shared = Arc::clone(&self.shared);
        let sender = self.sender.clone();
        let repaint = Arc::clone(&self.repaint);
        std::thread::spawn(move || {
            let event = job(&shared);
            if sender.send(event).is_ok()
                && let Some(context) = lock(&repaint).as_ref()
            {
                context.request_repaint();
            }
        });
    }

    pub fn try_recv(&self) -> Option<E> {
        self.receiver.try_recv().ok()
    }
}

// ---------------------------------------------------------------------------
// Live snapshot (`system:snapshot`)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
pub struct SnapshotOptions {
    pub page: &'static str,
    pub include_process_gpu: bool,
    pub include_process_scheduling: bool,
    pub include_gpu_engines: bool,
}

pub fn snapshot(shared: &Shared, options: SnapshotOptions) -> Result<Snapshot, String> {
    let page = match options.page {
        "processes" | "performance" | "history" | "details" => options.page,
        _ => "processes",
    };
    let process_page = matches!(page, "processes" | "details" | "history");
    let include_processes = {
        let state = lock(&shared.telemetry);
        process_page
            || state.cached_processes.is_empty()
            || state.cached_at.is_none_or(|time| time.elapsed() >= Duration::from_secs(5))
    };
    let raw = lock(&shared.collector).collect(&crate::telemetry::Request {
        include_processes,
        include_process_gpu: include_processes && options.include_process_gpu,
        include_process_scheduling: include_processes && options.include_process_scheduling,
        include_gpu_engines: options.include_gpu_engines,
        include_disks: page == "performance",
    });
    let now = Instant::now();
    let received_total = num(&raw, "receivedTotal");
    let sent_total = num(&raw, "sentTotal");
    let mut state = lock(&shared.telemetry);
    let network = match state.last_network {
        Some((received, sent, time)) => {
            let seconds = now.duration_since(time).as_secs_f64().max(0.1);
            NetworkRate {
                received: ((received_total - received) / seconds).max(0.0),
                sent: ((sent_total - sent) / seconds).max(0.0),
            }
        }
        None => NetworkRate::default(),
    };
    state.last_network = Some((received_total, sent_total, now));

    if include_processes {
        let gpu_by_pid: HashMap<u32, f64> = as_array(raw.get("processGpu"))
            .iter()
            .filter(|entry| !entry.is_null())
            .map(|entry| (num(entry, "pid") as u32, num(entry, "gpu")))
            .collect();
        let vram_by_pid: HashMap<u32, f64> = as_array(raw.get("processVram"))
            .iter()
            .filter(|entry| !entry.is_null())
            .map(|entry| (num(entry, "pid") as u32, num(entry, "vram")))
            .collect();
        let raw_processes = as_array(raw.get("processes"));
        let mut weighted: Vec<(Process, f64)> = raw_processes
            .iter()
            .filter_map(|value| {
                let mut process = Process::from_value(value)?;
                if is_steam(&process.name) {
                    process.is_app = true;
                }
                process.gpu = gpu_by_pid.get(&process.pid).copied().unwrap_or(0.0);
                process.vram = vram_by_pid.get(&process.pid).copied().unwrap_or(0.0);
                Some((process, num(value, "networkWeight").max(0.0)))
            })
            .collect();
        let traffic = if shared.network_flags().0 { crate::network::traffic_now() } else { Vec::new() };
        attribute_network(&mut weighted, network.received, network.sent, &traffic, |pid| {
            crate::platform::process_image_path(pid)
        });
        let processes: Vec<Process> = weighted.into_iter().map(|(process, _)| process).collect();
        state.cached_processes = Arc::new(processes);
        state.cached_at = Some(now);
    }

    let (total_memory, os_free) = platform::memory_status();
    let memory_raw = raw.get("memory").cloned().unwrap_or(Value::Null);
    let available = num(&memory_raw, "available");
    let free = if available > 0.0 { available } else { os_free };
    let fallback = {
        let times = platform::system_cpu_times();
        let total = match (state.last_cpu, times) {
            (Some((idle0, total0)), Some((idle1, total1))) if total1 > total0 => {
                ((1.0 - (idle1 - idle0) as f64 / (total1 - total0) as f64) * 100.0).clamp(0.0, 100.0)
            }
            _ => 0.0,
        };
        if times.is_some() {
            state.last_cpu = times;
        }
        total
    };
    let cpu_value = raw.get("cpu").and_then(Value::as_f64);
    let cpu_cores: Vec<f64> = as_array(raw.get("cpuCores"))
        .iter()
        .filter_map(Value::as_f64)
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(0.0, 100.0))
        .collect();
    let cpu_cores = if cpu_cores.is_empty() { vec![fallback; platform::logical_processors()] } else { cpu_cores };
    let disks = as_array(raw.get("disks"))
        .iter()
        .filter(|disk| !disk.is_null())
        .map(|disk| DiskLive {
            name: text(disk, "name"),
            activity: num(disk, "activity"),
            read: num(disk, "read"),
            write: num(disk, "write"),
            queue: num(disk, "queue"),
        })
        .collect();
    let gpu_engines = as_array(raw.get("gpuEngines"))
        .iter()
        .filter(|adapter| !adapter.is_null())
        .map(|adapter| GpuAdapterLive {
            index: num(adapter, "index") as usize,
            utilization: num(adapter, "utilization"),
            engines: as_array(adapter.get("engines"))
                .iter()
                .map(|engine| GpuEngine { name: text(engine, "name"), value: num(engine, "value") })
                .collect(),
        })
        .collect();
    Ok(Snapshot {
        time_label: platform::local_now().time_two_digit(),
        cpu: cpu_value.map(|value| value.clamp(0.0, 100.0)).unwrap_or(fallback),
        cpu_cores,
        cpu_clock: num(&raw, "cpuClock"),
        memory: MemoryStats {
            total: total_memory,
            used: total_memory - free,
            free,
            cached: num(&memory_raw, "cached"),
            committed: num(&memory_raw, "committed"),
            commit_limit: num(&memory_raw, "commitLimit"),
            paged_pool: num(&memory_raw, "pagedPool"),
            non_paged_pool: num(&memory_raw, "nonPagedPool"),
        },
        network,
        disks,
        gpu_engines,
        uptime: platform::uptime_seconds(),
        processes: Arc::clone(&state.cached_processes),
    })
}

/// File name of the WinDivert packet engine, without `.exe`.
const ENGINE_PROCESS: &str = "pulsenetworkengine";

fn process_stem(name: &str) -> String {
    let lower = name.to_lowercase();
    let file = lower.rsplit(['\\', '/']).next().unwrap_or(&lower).to_owned();
    file.strip_suffix(".exe").map(str::to_owned).unwrap_or(file)
}

/// Splits the adapter-wide network rate across processes.
///
/// Apps the packet engine shapes get the rate the engine actually delivered to
/// them, so a capped app shows its capped speed. The engine relays those
/// packets but is never shown as using the bandwidth itself. Whatever is left
/// of the adapter rate is shared among the other processes by their I/O.
fn attribute_network(
    processes: &mut [(Process, f64)],
    received: f64,
    sent: f64,
    traffic: &[TrafficItem],
    image_path: impl Fn(u32) -> Option<String>,
) {
    let mut engine_owned = vec![false; processes.len()];
    let (mut engine_down, mut engine_up) = (0.0, 0.0);
    for item in traffic {
        if item.download_bps <= 0.0 && item.upload_bps <= 0.0 {
            continue;
        }
        let path = item.path.to_lowercase();
        let stem = process_stem(&path);
        let owners: Vec<usize> = processes
            .iter()
            .enumerate()
            .filter(|(index, (process, _))| {
                !engine_owned[*index]
                    && process_stem(&process.name) == stem
                    && image_path(process.pid).is_none_or(|actual| actual.to_lowercase() == path)
            })
            .map(|(index, _)| index)
            .collect();
        if owners.is_empty() {
            continue;
        }
        let weight: f64 = owners.iter().map(|&index| processes[index].1).sum();
        for &index in &owners {
            let share = if weight > 0.0 { processes[index].1 / weight } else { 1.0 / owners.len() as f64 };
            let process = &mut processes[index].0;
            process.network_received = item.download_bps * share;
            process.network_sent = item.upload_bps * share;
            engine_owned[index] = true;
        }
        engine_down += item.download_bps;
        engine_up += item.upload_bps;
    }
    let shared_weight = |index: usize, process: &Process, weight: f64| {
        if engine_owned[index] || process_stem(&process.name) == ENGINE_PROCESS { 0.0 } else { weight }
    };
    let total: f64 = processes.iter().enumerate().map(|(index, (process, weight))| shared_weight(index, process, *weight)).sum();
    let (rest_down, rest_up) = ((received - engine_down).max(0.0), (sent - engine_up).max(0.0));
    for index in 0..processes.len() {
        let weight = shared_weight(index, &processes[index].0, processes[index].1);
        let process = &mut processes[index].0;
        if !engine_owned[index] {
            let share = if total > 0.0 { weight / total } else { 0.0 };
            process.network_received = rest_down * share;
            process.network_sent = rest_up * share;
        }
        process.network = process.network_received + process.network_sent;
    }
}

fn is_steam(name: &str) -> bool {
    let lower = name.to_lowercase();
    let Some(rest) = lower.strip_prefix("steam") else { return false };
    rest.is_empty() || rest.strip_prefix('#').is_some_and(|digits| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
}

// ---------------------------------------------------------------------------
// Static information (`system:static-info`) and GPU sensors
// ---------------------------------------------------------------------------

const STATIC_INFO_SCRIPT: &str = r#"
    $os = Get-CimInstance Win32_OperatingSystem
    $cs = Get-CimInstance Win32_ComputerSystem
    $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
    $memoryModules = @(Get-CimInstance Win32_PhysicalMemory -ErrorAction SilentlyContinue)
    $adapters = @([System.Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces() |
      Where-Object { $_.OperationalStatus -eq 'Up' -and $_.NetworkInterfaceType -ne 'Loopback' } |
      ForEach-Object {
        $adapter=$_; $properties=$adapter.GetIPProperties()
        $ipv4=$properties.UnicastAddresses | Where-Object { $_.Address.AddressFamily -eq [System.Net.Sockets.AddressFamily]::InterNetwork -and -not [System.Net.IPAddress]::IsLoopback($_.Address) } | Select-Object -First 1
        $gateway=$properties.GatewayAddresses | Where-Object { $_.Address.AddressFamily -eq [System.Net.Sockets.AddressFamily]::InterNetwork } | Select-Object -First 1
        [pscustomobject]@{ name=$adapter.Name; description=$adapter.Description; speed=[double]$adapter.Speed; type=$adapter.NetworkInterfaceType.ToString(); mac=$adapter.GetPhysicalAddress().ToString(); ipv4=$(if($ipv4){$ipv4.Address.ToString()}else{''}); gateway=$(if($gateway){$gateway.Address.ToString()}else{''}); dns=@($properties.DnsAddresses | ForEach-Object ToString) }
      })
    [pscustomobject]@{
      machine=$env:COMPUTERNAME
      os=$os.Caption
      osVersion=$os.Version
      cpu=$cpu.Name
      cores=[int]$cpu.NumberOfCores
      logical=[int]$cpu.NumberOfLogicalProcessors
      maxClock=[int]$cpu.MaxClockSpeed
      memory=[pscustomobject]@{ speed=[int](($memoryModules | Measure-Object ConfiguredClockSpeed -Maximum).Maximum); slotsUsed=$memoryModules.Count; manufacturer=($memoryModules | Select-Object -First 1 -ExpandProperty Manufacturer) }
      manufacturer=$cs.Manufacturer
      model=$cs.Model
      adapters=$adapters
    }
"#;

const GPU_INFO_SCRIPT: &str = r#"
    $videoRegistry = @(Get-ChildItem 'HKLM:\SYSTEM\CurrentControlSet\Control\Video\*\0000' -ErrorAction SilentlyContinue | ForEach-Object { Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue })
    $gpu = @(Get-CimInstance Win32_VideoController -ErrorAction SilentlyContinue | ForEach-Object {
      $controller=$_; $registry=$videoRegistry | Where-Object DriverDesc -eq $controller.Name | Select-Object -First 1
      $memory=[double]$registry.'HardwareInformation.qwMemorySize'; if($memory -le 0){$memory=[double]$controller.AdapterRAM}
      [pscustomobject]@{ name=$controller.Name; memory=$memory; driver=$controller.DriverVersion; resolution=$(if($controller.CurrentHorizontalResolution){"$($controller.CurrentHorizontalResolution) x $($controller.CurrentVerticalResolution)"}else{''}); refreshRate=[int]$controller.CurrentRefreshRate }
    })
    if(-not $gpu.Count){
      $gpu = @($videoRegistry | Where-Object DriverDesc | ForEach-Object {
        [pscustomobject]@{ name=$_.DriverDesc; memory=[double]$_.'HardwareInformation.qwMemorySize'; driver=$_.DriverVersion; resolution=''; refreshRate=0 }
      })
    }
    $gpu
"#;

const DISK_INFO_SCRIPT: &str = r#"
    $disks = @(Get-CimInstance Win32_LogicalDisk -Filter "DriveType=3" -ErrorAction SilentlyContinue | ForEach-Object {
      $logical=$_
      $partition=Get-CimAssociatedInstance -InputObject $logical -Association Win32_LogicalDiskToPartition -ErrorAction SilentlyContinue | Select-Object -First 1
      $physical=if($partition){Get-CimAssociatedInstance -InputObject $partition -Association Win32_DiskDriveToDiskPartition -ErrorAction SilentlyContinue | Select-Object -First 1}else{$null}
      [pscustomobject]@{ name=$logical.DeviceID; label=$logical.VolumeName; size=[double]$logical.Size; free=[double]$logical.FreeSpace; filesystem=$logical.FileSystem; model=$physical.Model; diskNumber=$physical.Index }
    })
    if(-not $disks.Count){
      $disks = @([System.IO.DriveInfo]::GetDrives() | Where-Object { $_.DriveType -eq [System.IO.DriveType]::Fixed } | ForEach-Object {
        $drive=$_
        [pscustomobject]@{ name=$drive.Name.TrimEnd('\'); label=$(if($drive.IsReady){$drive.VolumeLabel}else{''}); size=$(if($drive.IsReady){[double]$drive.TotalSize}else{0}); free=$(if($drive.IsReady){[double]$drive.AvailableFreeSpace}else{0}); filesystem=$(if($drive.IsReady){$drive.DriveFormat}else{''}); model=''; diskNumber=$null }
      })
    }
    $disks
"#;

fn external_ip(shared: &Shared) -> Option<String> {
    if let Some(ip) = lock(&shared.external_ip).clone() {
        return Some(ip);
    }
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_millis(4500)).build();
    let response = agent
        .get("https://api.ipify.org?format=json")
        .set("User-Agent", "SiR-Task-Manager")
        .call()
        .ok()?;
    let value: Value = response.into_json().ok()?;
    let ip = text(&value, "ip");
    if ip.is_empty() {
        return None;
    }
    *lock(&shared.external_ip) = Some(ip.clone());
    Some(ip)
}

pub fn static_info(shared: &Arc<Shared>) -> StaticInfo {
    if let Some(cached) = lock(&shared.static_info).clone()
        && !cached.gpu.is_empty()
        && !cached.disks.is_empty()
    {
        return cached;
    }
    let timeout = Duration::from_secs(8);
    let info = std::thread::spawn(move || ps_json(STATIC_INFO_SCRIPT, timeout));
    let gpu = std::thread::spawn(move || ps_json(GPU_INFO_SCRIPT, timeout));
    let disks = std::thread::spawn(move || ps_json(DISK_INFO_SCRIPT, timeout));
    let ip_shared = Arc::clone(shared);
    let ip = std::thread::spawn(move || external_ip(&ip_shared));
    let info = info.join().ok().flatten();
    let gpu = gpu.join().ok().flatten();
    let disks = disks.join().ok().flatten();
    let ip = ip.join().ok().flatten();

    let mut result = lock(&shared.static_info).clone().unwrap_or_default();
    if let Some(info) = info.as_ref().filter(|value| value.is_object()) {
        result.apply_info(info);
    }
    let fresh_gpu = StaticInfo::parse_gpus(gpu.as_ref());
    if !fresh_gpu.is_empty() {
        result.gpu = fresh_gpu;
    }
    let fresh_disks = StaticInfo::parse_disks(disks.as_ref());
    if !fresh_disks.is_empty() {
        result.disks = fresh_disks;
    }
    result.lan_ip = result
        .adapters
        .iter()
        .find(|adapter| !adapter.ipv4.is_empty())
        .map(|adapter| adapter.ipv4.clone())
        .or_else(local_ipv4);
    result.wan_ip = ip.or(result.wan_ip.take());
    result.loaded = true;
    *lock(&shared.static_info) = Some(result.clone());
    result
}

/// `os.networkInterfaces()` fallback: the address the OS would route from.
fn local_ipv4() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip.to_string()),
        _ => None,
    }
}

const GPU_METRICS_SCRIPT: &str = r#"
  $libraryPaths = @(
    (Join-Path $env:ProgramFiles 'SiR System Monitor Native\sensor-host\LibreHardwareMonitorLib.dll'),
    (Join-Path $env:ProgramFiles 'SiR System Monitor\resources\sensor-host\LibreHardwareMonitorLib.dll'),
    (Join-Path ${env:ProgramFiles(x86)} 'SiR System Monitor\resources\sensor-host\LibreHardwareMonitorLib.dll')
  )
  $libraryPath = $libraryPaths | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
  $result=@()
  if($libraryPath) {
    $computer=$null
    try {
      [Environment]::CurrentDirectory=Split-Path $libraryPath
      Add-Type -Path $libraryPath -ErrorAction Stop
      $computer=New-Object LibreHardwareMonitor.Hardware.Computer
      $computer.IsGpuEnabled=$true; $computer.Open()
      foreach($gpu in $computer.Hardware | Where-Object { $_.HardwareType.ToString() -match '^Gpu' }) {
        $gpu.Update(); $sensors=@($gpu.Sensors)
        function Value-Of($sensorType,$patterns) {
          $match=$sensors | Where-Object { $_.SensorType.ToString() -eq $sensorType -and $_.Name -match $patterns } | Select-Object -First 1
          if($match){[double]$match.Value}else{0}
        }
        $total=Value-Of 'SmallData' 'GPU Memory Total|Dedicated Memory Total'
        $used=Value-Of 'SmallData' 'D3D Dedicated Memory Used|GPU Memory Used'
        $free=Value-Of 'SmallData' 'D3D Dedicated Memory Free|GPU Memory Free'
        $engines=@($sensors |
          Where-Object { $_.SensorType.ToString() -eq 'Load' -and $null -ne $_.Value } |
          Group-Object Name |
          ForEach-Object {
            [pscustomobject]@{
              name=[string]$_.Name
              value=[double](($_.Group | Measure-Object Value -Maximum).Maximum)
            }
          } |
          Sort-Object Name)
        $loads=@($engines | Where-Object { $_.name -match 'GPU Core|D3D 3D' } | ForEach-Object { [double]$_.value })
        $result += [pscustomobject]@{
          name=$gpu.Name; total=$total*1MB; used=$used*1MB; free=$free*1MB
          utilization=$(if($loads.Count){[double](($loads | Measure-Object -Maximum).Maximum)}else{0})
          engines=$engines
          power=(Value-Of 'Power' 'GPU Package|GPU Power'); coreClock=(Value-Of 'Clock' '^GPU Core$|GPU Core Clock'); memoryClock=(Value-Of 'Clock' '^GPU Memory$|GPU Memory Clock')
        }
      }
    } catch {} finally { if($computer){$computer.Close()} }
  }
  $result"#;

/// VRAM from Windows for every GPU, power and clocks from NVML for NVIDIA, and
/// LibreHardwareMonitor (from SiR System Monitor, when installed) for the rest.
pub fn gpu_metrics() -> Vec<GpuMetric> {
    let adapters = crate::gpu::adapters();
    let usage = crate::gpu::usage_by_luid(&crate::gpu::dedicated_usage());
    let nvidia = crate::gpu::nvidia();
    let needs_sensors = adapters.is_empty()
        || adapters.iter().any(|adapter| {
            adapter.dedicated_total > 0.0
                && !nvidia.iter().any(|nv| {
                    let (a, b) = (nv.name.to_lowercase(), adapter.name.to_lowercase());
                    a.contains(&b) || b.contains(&a)
                })
        });
    let sensors: Vec<GpuMetric> = if needs_sensors {
        as_array(ps_json_default(GPU_METRICS_SCRIPT).as_ref()).iter().map(GpuMetric::from_value).collect()
    } else {
        Vec::new()
    };
    crate::gpu::merge(&adapters, &usage, &nvidia, &sensors)
}

// ---------------------------------------------------------------------------
// Process actions
// ---------------------------------------------------------------------------

fn safe_pid(pid: u32) -> Result<u32, String> {
    if pid == 0 { Err("Invalid process identifier.".into()) } else { Ok(pid) }
}

fn enrich_scheduling(shared: &Shared, result: &Value, pid: u32) -> Result<Scheduling, String> {
    let mask = parse_mask_value(result.get("mask"))
        .filter(|_| !text(result, "mask").is_empty() || result.get("mask").is_some_and(Value::is_number))
        .ok_or("Windows did not expose processor affinity for this process. It may require administrator access.")?;
    let path = text(result, "path");
    let id = (!path.is_empty()).then(|| affinity_policy_id(&path));
    let affinity_persistent = id.as_ref().is_some_and(|id| lock(&shared.affinity).contains_key(id));
    let priority_persistent = id.as_ref().is_some_and(|id| lock(&shared.priority).contains_key(id));
    let priority = text(result, "priority");
    let name = text(result, "name");
    Ok(Scheduling {
        pid,
        name: if name.is_empty() { format!("Process {pid}") } else { name },
        path,
        priority: if ALLOWED_PRIORITIES.contains(&priority.as_str()) { priority } else { "Normal".into() },
        logical_processors: affinity_core_count(),
        system_logical_processors: platform::logical_processors(),
        cores: affinity_cores_from_mask(mask),
        mask: mask.to_string(),
        affinity_persistent,
        priority_persistent,
    })
}

pub fn get_scheduling(shared: &Shared, pid: u32, force: bool) -> Result<Scheduling, String> {
    let pid = safe_pid(pid)?;
    if !force
        && let Some((time, value)) = lock(&shared.scheduling_cache).get(&pid)
        && time.elapsed() < Duration::from_secs(2)
    {
        return Ok(value.clone());
    }
    let script = format!(
        r#"
    $process=Get-Process -Id {pid} -ErrorAction Stop
    $cim=Get-CimInstance Win32_Process -Filter "ProcessId={pid}" -ErrorAction SilentlyContinue
    [pscustomobject]@{{
      pid={pid}; name=[string]$process.ProcessName
      path=$(if($cim.ExecutablePath){{[string]$cim.ExecutablePath}}else{{try{{[string]$process.Path}}catch{{''}}}})
      priority=[string]$process.PriorityClass
      mask=$process.ProcessorAffinity.ToInt64().ToString()
    }}"#
    );
    let result = ps_json_default(&script).unwrap_or(Value::Null);
    let value = enrich_scheduling(shared, &result, pid)?;
    lock(&shared.scheduling_cache).insert(pid, (Instant::now(), value.clone()));
    Ok(value)
}

pub struct SchedulingUpdate {
    pub pid: u32,
    pub cores: Vec<usize>,
    pub priority: String,
    pub persistent_affinity: bool,
    pub persistent_priority: bool,
}

pub fn set_scheduling(shared: &Arc<Shared>, update: SchedulingUpdate) -> Result<Scheduling, String> {
    let pid = safe_pid(update.pid)?;
    let (cores, mask) = affinity_mask_from_cores(&update.cores)?;
    if !ALLOWED_PRIORITIES.contains(&update.priority.as_str()) {
        return Err("Unsupported priority level.".into());
    }
    let detail = get_scheduling(shared, pid, true)?;
    if (update.persistent_affinity || update.persistent_priority) && detail.path.is_empty() {
        return Err(
            "Windows did not expose this executable path, so SiR Task Manager cannot save persistent scheduling rules for it."
                .into(),
        );
    }
    powershell(
        &format!(
            "$process=Get-Process -Id {pid} -ErrorAction Stop; $process.ProcessorAffinity=[IntPtr]::new([long]{}); $process.PriorityClass={}",
            mask as i64,
            ps_quote(&update.priority)
        ),
        Duration::from_secs(12),
    )?;
    if !detail.path.is_empty() {
        let id = affinity_policy_id(&detail.path);
        let name = platform::file_name(&detail.path);
        if update.persistent_affinity {
            lock(&shared.affinity).insert(
                id.clone(),
                AffinityPolicy { id: id.clone(), path: detail.path.clone(), name: name.clone(), mask, cores },
            );
        } else {
            lock(&shared.affinity).remove(&id);
        }
        if update.persistent_priority {
            lock(&shared.priority).insert(
                id.clone(),
                PriorityPolicy { id: id.clone(), path: detail.path.clone(), name, priority: update.priority.clone() },
            );
        } else {
            lock(&shared.priority).remove(&id);
        }
    }
    shared.save_scheduling_policies();
    lock(&shared.scheduling_cache).remove(&pid);
    start_scheduling_enforcement(shared);
    get_scheduling(shared, pid, true)
}

/// `process:priority`.
pub fn set_priority(shared: &Arc<Shared>, pid: u32, priority: &str) -> Result<(), String> {
    let detail = get_scheduling(shared, pid, false)?;
    set_scheduling(
        shared,
        SchedulingUpdate {
            pid,
            cores: detail.cores,
            priority: priority.to_owned(),
            persistent_affinity: detail.affinity_persistent,
            persistent_priority: false,
        },
    )
    .map(|_| ())
}

pub fn process_details(shared: &Shared, pid: u32) -> Result<ProcessDetail, String> {
    let pid = safe_pid(pid)?;
    let script = format!(
        r#"
    $p = Get-CimInstance Win32_Process -Filter "ProcessId={pid}" -ErrorAction SilentlyContinue
    $gp = Get-Process -Id {pid} -ErrorAction SilentlyContinue
    if ($gp) {{
      $owner = if($p){{Invoke-CimMethod -InputObject $p -MethodName GetOwner -ErrorAction SilentlyContinue}}else{{$null}}
      [pscustomobject]@{{
        pid={pid}; parentPid=$(if($p){{[int]$p.ParentProcessId}}else{{0}}); name=$(if($p.Name){{$p.Name}}else{{$gp.ProcessName}})
        path=$(if($p.ExecutablePath){{$p.ExecutablePath}}else{{try{{$gp.Path}}catch{{''}}}}); commandLine=$(if($p){{$p.CommandLine}}else{{''}})
        user=$(if($owner.User){{"$($owner.Domain)\$($owner.User)"}}else{{''}})
        priority=[string]$gp.PriorityClass
        mask=$gp.ProcessorAffinity.ToInt64().ToString()
        startTime=$(try{{$gp.StartTime.ToString('o')}}catch{{$null}})
        description=$(try{{$gp.Description}}catch{{''}})
      }}
    }}"#
    );
    let result = ps_json_default(&script)
        .filter(Value::is_object)
        .ok_or("The process is no longer running or access was denied.")?;
    let scheduling = enrich_scheduling(shared, &result, pid)?;
    let override_info = (!scheduling.path.is_empty())
        .then(|| shared.icons.read_override(&scheduling.path))
        .flatten();
    lock(&shared.scheduling_cache).insert(pid, (Instant::now(), scheduling.clone()));
    Ok(ProcessDetail {
        pid,
        parent_pid: num(&result, "parentPid") as u32,
        name: scheduling.name.clone(),
        path: scheduling.path.clone(),
        command_line: text(&result, "commandLine"),
        user: text(&result, "user"),
        priority: scheduling.priority.clone(),
        mask: scheduling.mask.clone(),
        start_time: text(&result, "startTime"),
        description: text(&result, "description"),
        logical_processors: scheduling.logical_processors,
        icon_override: override_info.is_some(),
        icon_override_source: override_info.map(|(_, info)| info.source_path).unwrap_or_default(),
    })
}

pub enum IconChoice {
    Canceled,
    Chosen { target_path: String, icon: Icon },
}

/// `process:icon-choose`: the file picker runs on this worker thread.
pub fn choose_icon(shared: &Shared, pid: u32) -> Result<IconChoice, String> {
    let detail = process_details(shared, pid)?;
    if detail.path.is_empty() {
        return Err(
            "Windows did not expose this executable path, so SiR Task Manager cannot save a custom icon for it.".into(),
        );
    }
    let Some(source) = rfd::FileDialog::new()
        .set_title(format!("Choose an icon for {}", platform::file_name(&detail.path)))
        .add_filter("Icons and applications", &["png", "jpg", "jpeg", "bmp", "webp", "ico", "exe", "dll", "lnk"])
        .add_filter("All files", &["*"])
        .pick_file()
    else {
        return Ok(IconChoice::Canceled);
    };
    let source = source.to_string_lossy().into_owned();
    let image = IconStore::icon_from_file(&source).ok_or("SiR Task Manager could not extract an icon from that file.")?;
    let icon = shared.icons.store_override(&detail.path, &source, image)?;
    Ok(IconChoice::Chosen { target_path: detail.path, icon })
}

pub fn reset_icon(shared: &Shared, pid: u32) -> Result<String, String> {
    let detail = process_details(shared, pid)?;
    if detail.path.is_empty() {
        return Err("Windows did not expose this executable path.".into());
    }
    shared.icons.remove_override(&detail.path);
    Ok(detail.path)
}

pub fn end_process(pid: u32, tree: bool) -> Result<(), String> {
    let pid = safe_pid(pid)?;
    if pid == platform::current_pid() {
        return Err("SiR Task Manager cannot end itself from this view.".into());
    }
    let mut command = platform::hidden_command("taskkill.exe");
    command.args(["/PID", &pid.to_string(), "/F"]);
    if tree {
        command.arg("/T");
    }
    let output = command.output().map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    Err(if !stderr.is_empty() {
        stderr
    } else if !stdout.is_empty() {
        stdout
    } else {
        format!("Command failed: taskkill.exe /PID {pid} /F")
    })
}

pub fn open_location(pid: u32) -> Result<(), String> {
    let pid = safe_pid(pid)?;
    let result = ps_json_default(&format!(
        "$p=Get-CimInstance Win32_Process -Filter \"ProcessId={pid}\"; [pscustomobject]@{{path=$p.ExecutablePath}}"
    ));
    let path = result.as_ref().map(|value| text(value, "path")).unwrap_or_default();
    if path.is_empty() {
        return Err("Windows did not expose this process path. Try running SiR Task Manager as administrator.".into());
    }
    platform::show_item_in_folder(&path);
    Ok(())
}

pub fn search_online(name: &str) {
    platform::open_external(&format!(
        "https://www.bing.com/search?q={}",
        platform::encode_uri_component(&format!("{name} Windows process"))
    ));
}

pub fn run_task(command: &str, as_admin: bool) -> Result<(), String> {
    let value = command.trim();
    if value.is_empty() {
        return Err("Enter a command or application name.".into());
    }
    if as_admin {
        powershell(
            &format!("Start-Process -FilePath 'cmd.exe' -ArgumentList @('/d','/s','/c',{}) -Verb RunAs", ps_quote(value)),
            Duration::from_secs(12),
        )?;
    } else {
        platform::spawn_shell_detached(value).map_err(|error| error.to_string())?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Services and users
// ---------------------------------------------------------------------------

pub fn services() -> Vec<Service> {
    as_array(
        ps_json_default(
            r#"
  Get-CimInstance Win32_Service | ForEach-Object { [pscustomobject]@{
    name=$_.Name; displayName=$_.DisplayName; status=$_.State; startType=$_.StartMode
    pid=[int]$_.ProcessId; description=$_.Description; account=$_.StartName
  }} | Sort-Object displayName"#,
        )
        .as_ref(),
    )
    .iter()
    .map(|service| Service {
        name: text(service, "name"),
        display_name: text(service, "displayName"),
        status: text(service, "status"),
        start_type: text(service, "startType"),
        pid: num(service, "pid") as u32,
        description: text(service, "description"),
        account: text(service, "account"),
    })
    .collect()
}

pub fn control_service(name: &str, action: &str) -> Result<(), String> {
    let quoted = ps_quote(name);
    let script = match action {
        "restart" => format!("Restart-Service -Name {quoted} -Force -ErrorAction Stop"),
        "start" => format!("Start-Service -Name {quoted} -ErrorAction Stop"),
        "stop" => format!("Stop-Service -Name {quoted} -ErrorAction Stop"),
        _ => return Err("Unsupported service action.".into()),
    };
    powershell(&script, Duration::from_secs(30)).map(|_| ())
}

const USERS_SCRIPT: &str = r#"
  $computer=$env:COMPUTERNAME
  $names=@($env:USERNAME)
  try {
    $names += Get-CimInstance Win32_LoggedOnUser -ErrorAction Stop | ForEach-Object { $_.Antecedent.Name }
  } catch {}
  try {
    $names += (& quser.exe 2>$null | Select-Object -Skip 1 | ForEach-Object { (($_ -replace '^>','').Trim() -split '\s+')[0] })
  } catch {}
  $names | Where-Object { $_ -and $_ -notmatch '^(DWM-|UMFD-|SYSTEM$|LOCAL SERVICE$|NETWORK SERVICE$)' } |
    Sort-Object @{Expression={ if($_ -eq $env:USERNAME){0}else{1} }}, @{Expression={$_}} -Unique | ForEach-Object {
      $name=$_
      $account=Get-CimInstance Win32_UserAccount -Filter "Name='$($name.Replace("'","''"))'" -ErrorAction SilentlyContinue | Select-Object -First 1
      $isCurrent=$name -eq $env:USERNAME
      $sid=if($isCurrent){[System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value}else{$account.SID}
      $picture=$null
      if($sid) {
        $pictureKey='Registry::HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users\' + $sid
        $pictureProps=Get-ItemProperty $pictureKey -ErrorAction SilentlyContinue
        $picture=$pictureProps.Image1080; if(!$picture){$picture=$pictureProps.Image448}; if(!$picture){$picture=$pictureProps.Image240}
      }
      [pscustomobject]@{ name=$name; fullName=$account.FullName; domain=$(if($account.Domain){$account.Domain}else{$computer}); status=$(if($isCurrent){'Current user'}else{'Active'}); type=$(if($account.LocalAccount -or !$account){'Local'}else{'Domain'}); imagePath=$picture; isCurrent=$isCurrent; sid=$sid }
    }"#;

pub fn users() -> Vec<User> {
    as_array(ps_json_default(USERS_SCRIPT).as_ref())
        .iter()
        .map(|user| User {
            name: text(user, "name"),
            full_name: text(user, "fullName"),
            domain: text(user, "domain"),
            status: text(user, "status"),
            kind: text(user, "type"),
            image_path: text(user, "imagePath"),
            is_current: flag(user, "isCurrent"),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Task Manager replacement, behavior and companion
// ---------------------------------------------------------------------------

fn pulse_task_manager_command() -> String {
    format!("\"{}\" {TASK_MANAGER_FLAG}", platform::executable_path().display())
}

pub fn task_manager_status() -> TaskManagerReplacement {
    if !cfg!(windows) {
        return TaskManagerReplacement {
            available: false,
            enabled: false,
            conflict: false,
            message: "This option is only available on Windows.".into(),
        };
    }
    let debugger = powershell(
        &format!(
            "$value=(Get-ItemProperty -LiteralPath {} -ErrorAction SilentlyContinue).Debugger; if($value){{[Console]::Out.Write([string]$value)}}",
            ps_quote(TASK_MANAGER_IFEO_KEY)
        ),
        Duration::from_secs(12),
    )
    .unwrap_or_default();
    let enabled = debugger.contains(TASK_MANAGER_FLAG);
    let conflict = !debugger.is_empty() && !enabled;
    let available = platform::is_packaged();
    let message = if conflict {
        "Another Task Manager debugger or replacement is already configured."
    } else if !available {
        "Install or run a packaged SiR Task Manager build to use this option."
    } else if enabled {
        if debugger == pulse_task_manager_command() {
            "SiR Task Manager currently replaces Windows Task Manager."
        } else {
            "A different SiR Task Manager installation currently replaces Windows Task Manager."
        }
    } else {
        "Windows Task Manager is currently the default."
    };
    TaskManagerReplacement { available, enabled, conflict, message: message.into() }
}

pub fn set_task_manager_replacement(shared: &Shared, enabled: bool) -> Result<TaskManagerReplacement, String> {
    if !platform::is_packaged() {
        return Err("Task Manager replacement is only available in a packaged SiR Task Manager build.".into());
    }
    let status = task_manager_status();
    if enabled && status.conflict {
        return Err(status.message);
    }
    let key = ps_quote(TASK_MANAGER_IFEO_KEY);
    let script = if enabled {
        format!(
            "$key={key}; New-Item -Path $key -Force | Out-Null; New-ItemProperty -LiteralPath $key -Name 'Debugger' -PropertyType String -Value {} -Force | Out-Null",
            ps_quote(&pulse_task_manager_command())
        )
    } else {
        format!(
            "$key={key}; $value=(Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue).Debugger; if([string]$value -like '*{TASK_MANAGER_FLAG}*'){{Remove-ItemProperty -LiteralPath $key -Name 'Debugger' -Force -ErrorAction SilentlyContinue}}"
        )
    };
    ps::run_elevated(&shared.config_dir, &script, "Administrator operation")?;
    let updated = task_manager_status();
    if updated.enabled != enabled {
        return Err("Windows did not apply the Task Manager replacement setting.".into());
    }
    Ok(updated)
}

/// `applyLoginSettings`.
pub fn apply_login_settings(behavior: &Behavior) {
    if platform::is_packaged() {
        platform::set_login_item(behavior.start_with_windows, behavior.start_minimized);
    }
}

/// SiR System Monitor's executable: the native Rust build (`SiR System Monitor
/// Native\sir-system-monitor-native.exe`, found through its installer's registry
/// key first) or the older Electron build (`SiR System Monitor.exe`).
pub fn find_system_monitor() -> Option<PathBuf> {
    const NATIVE_DIR: &str = "SiR System Monitor Native";
    const NATIVE_EXE: &str = "sir-system-monitor-native.exe";
    const ELECTRON_DIR: &str = "SiR System Monitor";
    const ELECTRON_EXE: &str = "SiR System Monitor.exe";
    let env_dir = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(dir) = platform::registry_string("Software\\SiR System Monitor Native", "InstallDir") {
        candidates.push(PathBuf::from(dir.trim().trim_matches('"')).join(NATIVE_EXE));
    }
    for base in [env_dir("ProgramFiles"), env_dir("ProgramW6432"), env_dir("ProgramFiles(x86)")].into_iter().flatten() {
        candidates.push(base.join(NATIVE_DIR).join(NATIVE_EXE));
    }
    if let Some(base) = env_dir("LOCALAPPDATA") {
        candidates.push(base.join("Programs").join(NATIVE_DIR).join(NATIVE_EXE));
    }
    for base in [env_dir("ProgramFiles"), env_dir("ProgramFiles(x86)")].into_iter().flatten() {
        candidates.push(base.join(ELECTRON_DIR).join(ELECTRON_EXE));
    }
    if let Some(base) = env_dir("LOCALAPPDATA") {
        candidates.push(base.join("Programs").join(ELECTRON_DIR).join(ELECTRON_EXE));
    }
    candidates.into_iter().find(|candidate| candidate.is_file())
}

/// `companion:open`: returns whether System Monitor is installed.
pub fn open_system_monitor() -> bool {
    match find_system_monitor() {
        Some(path) => {
            let _ = platform::spawn_detached(&path);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, name: &str) -> Process {
        Process { pid, name: name.into(), ..Default::default() }
    }

    #[test]
    fn shaped_apps_get_the_engine_rate_and_the_engine_gets_none() {
        let mut processes = vec![(proc(1, "steam"), 10.0), (proc(2, "PulseNetworkEngine"), 900.0), (proc(3, "chrome"), 30.0), (proc(4, "discord"), 10.0)];
        let traffic = vec![TrafficItem { path: r"C:\Program Files (x86)\Steam\steam.exe".into(), download_bps: 62_500_000.0, upload_bps: 1_000_000.0, ..Default::default() }];
        attribute_network(&mut processes, 70_000_000.0, 1_400_000.0, &traffic, |pid| {
            (pid == 1).then(|| r"c:\program files (x86)\steam\steam.exe".to_owned())
        });
        assert_eq!(processes[0].0.network_received, 62_500_000.0);
        assert_eq!(processes[1].0.network, 0.0);
        assert_eq!(processes[2].0.network_received, 7_500_000.0 * 0.75);
        assert_eq!(processes[3].0.network_sent, 400_000.0 * 0.25);
    }

    #[test]
    fn without_the_engine_rates_follow_io_weight() {
        let mut processes = vec![(proc(1, "a"), 1.0), (proc(2, "b"), 3.0)];
        attribute_network(&mut processes, 400.0, 40.0, &[], |_| None);
        assert_eq!(processes[0].0.network_received, 100.0);
        assert_eq!(processes[1].0.network, 330.0);
    }

    #[test]
    fn masks_round_trip() {
        let (cores, mask) = affinity_mask_from_cores(&[0, 0]).unwrap();
        assert_eq!(cores, vec![0]);
        assert_eq!(mask, 1);
        assert!(affinity_mask_from_cores(&[]).is_err());
        assert_eq!(affinity_cores_from_mask(1), vec![0]);
    }

    #[test]
    fn detects_steam() {
        assert!(is_steam("steam"));
        assert!(is_steam("Steam#2"));
        assert!(!is_steam("steamwebhelper"));
        assert!(!is_steam("steam#"));
    }

    #[test]
    fn parses_negative_masks() {
        assert_eq!(parse_mask_value(Some(&Value::from("-1"))), Some(u64::MAX));
        assert_eq!(parse_mask_value(Some(&Value::from("15"))), Some(15));
    }
}
