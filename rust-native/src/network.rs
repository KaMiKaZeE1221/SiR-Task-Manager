//! Network Control: endpoint listing, firewall/QoS policies, and the WinDivert
//! packet engine (`PulseNetworkEngine.exe`) driven over its named pipe. Ports the
//! network section of the Electron main process.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::backend::Shared;
use crate::model::{
    DriverStatus, NetworkConnection, NetworkPolicy, TrafficItem, as_array, flag, num, text,
};
use crate::platform;
use crate::ps::{self, ps_quote};

const PIPE_NAME: &str = r"\\.\pipe\PulseNetworkControl";
const WINDIVERT_SHA256: &str = "8DA085332782708D8767BCACE5327A6EC7283C17CFB85E40B03CD2323A90DDC2";

const ENGINE_FILES: [&str; 3] = ["PulseNetworkEngine.exe", "WinDivert.dll", "WinDivert64.sys"];

pub fn engine_package_path(name: &str) -> PathBuf {
    engine_directory(platform::executable_dir()).join(name)
}

/// Installed and portable builds keep the engine in `network-engine\` beside the
/// executable (the build script and installer put it there). A development build run
/// from `rust-native\target\<profile>` falls back to the repository's
/// `native\network-engine\build\x64\Release`. The first folder holding the whole
/// package wins, so files are never mixed between copies.
fn engine_directory(executable_dir: Option<PathBuf>) -> PathBuf {
    let release = |root: &std::path::Path| root.join("native").join("network-engine").join("build").join("x64").join("Release");
    let mut candidates = Vec::new();
    if let Some(directory) = &executable_dir {
        candidates.push(directory.join("network-engine"));
        candidates.push(directory.join("resources").join("network-engine"));
        candidates.extend(directory.ancestors().skip(1).take(4).map(release));
    }
    candidates.push(release(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")));
    candidates
        .iter()
        .find(|directory| ENGINE_FILES.iter().all(|file| directory.join(file).is_file()))
        .map(|directory| PathBuf::from(platform::resolve_path(&directory.to_string_lossy())))
        .unwrap_or_else(|| candidates[0].clone())
}

fn policy_file(shared: &Shared) -> PathBuf {
    shared.config_dir.join("network-engine-policies.tsv")
}

fn hex(value: &str) -> String {
    value.bytes().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(value: &str) -> String {
    let bytes: Vec<u8> = (0..value.len() / 2)
        .filter_map(|index| u8::from_str_radix(value.get(index * 2..index * 2 + 2)?, 16).ok())
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

pub fn policy_id(path: &str) -> String {
    let digest = Sha256::digest(path.to_lowercase().as_bytes());
    digest.iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}

fn policy_names(id: &str) -> (String, String, String) {
    (
        format!("PulseNet-{id}"),
        format!("PulseNet-{id}-Upload"),
        format!("PulseNet-{id}-Priority"),
    )
}

pub fn write_engine_policies(shared: &Shared, policies: &BTreeMap<String, NetworkPolicy>) -> usize {
    let _ = std::fs::create_dir_all(&shared.config_dir);
    let lines: Vec<String> = policies
        .values()
        .filter(|policy| policy.upload_bps > 0.0 || policy.download_bps > 0.0)
        .map(|policy| {
            format!(
                "{}\t{}\t{}",
                hex(&policy.path.to_lowercase()),
                policy.upload_bps.round().max(0.0) as u64,
                policy.download_bps.round().max(0.0) as u64
            )
        })
        .collect();
    let mut body = lines.join("\n");
    if !lines.is_empty() {
        body.push('\n');
    }
    let _ = std::fs::write(policy_file(shared), body);
    lines.len()
}

#[derive(Debug)]
enum PipeError {
    Retry(String),
    Fatal(String),
}

fn send_command_once(command: &str, timeout: Duration) -> Result<Value, PipeError> {
    let mut pipe = match std::fs::OpenOptions::new().read(true).write(true).open(PIPE_NAME) {
        Ok(pipe) => pipe,
        Err(error) => {
            // ERROR_FILE_NOT_FOUND (2), ERROR_PIPE_BUSY (231), ERROR_BROKEN_PIPE (109)
            let code = error.raw_os_error().unwrap_or(0);
            return Err(if [2, 109, 231, 232].contains(&code) {
                PipeError::Retry(error.to_string())
            } else {
                PipeError::Fatal(error.to_string())
            });
        }
    };
    if let Err(error) = pipe.write_all(format!("{command}\n").as_bytes()) {
        let code = error.raw_os_error().unwrap_or(0);
        return Err(if [109, 232].contains(&code) {
            PipeError::Retry(error.to_string())
        } else {
            PipeError::Fatal(error.to_string())
        });
    }
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut response = Vec::new();
        let _ = pipe.read_to_end(&mut response);
        let _ = sender.send(response);
    });
    let response = receiver
        .recv_timeout(timeout)
        .map_err(|_| PipeError::Fatal("The WinDivert packet engine did not respond.".into()))?;
    let text = String::from_utf8_lossy(&response);
    let value: Value = serde_json::from_str(text.trim())
        .map_err(|_| PipeError::Fatal("The WinDivert packet engine returned an invalid response.".into()))?;
    if !flag(&value, "ok") {
        let message = text_or(&value, "error", "The WinDivert packet engine rejected the command.");
        return Err(PipeError::Fatal(message));
    }
    Ok(value)
}

fn text_or(value: &Value, key: &str, fallback: &str) -> String {
    let found = text(value, key);
    if found.is_empty() { fallback.into() } else { found }
}

pub fn send_command(command: &str, timeout: Duration) -> Result<Value, String> {
    let mut last = String::new();
    for attempt in 0..6u64 {
        match send_command_once(command, timeout) {
            Ok(value) => return Ok(value),
            Err(PipeError::Fatal(error)) => return Err(error),
            Err(PipeError::Retry(error)) => {
                last = error;
                if attempt == 5 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20 * (attempt + 1)));
            }
        }
    }
    Err(last)
}

pub fn runtime_status() -> Option<Value> {
    send_command("STATUS", Duration::from_millis(500)).ok()
}

struct EngineConfig {
    profile: &'static str,
    target: u32,
    interval: u32,
    drop_spacing: u32,
    burst: u32,
    buffer: u32,
}

fn engine_config(profile: &str) -> EngineConfig {
    match profile {
        "latency" => EngineConfig { profile: "latency", target: 5, interval: 2000, drop_spacing: 1000, burst: 2, buffer: 500 },
        "throughput" => EngineConfig { profile: "throughput", target: 10, interval: 10000, drop_spacing: 5000, burst: 10, buffer: 4000 },
        _ => EngineConfig { profile: "balanced", target: 5, interval: 5000, drop_spacing: 2500, burst: 5, buffer: 2000 },
    }
}

pub fn sync_engine_config(shared: &Shared) -> bool {
    let config = engine_config(&shared.network_flags().1);
    send_command(
        &format!(
            "CONFIG\t{}\t{}\t{}\t{}\t{}",
            config.target, config.interval, config.drop_spacing, config.burst, config.buffer
        ),
        Duration::from_millis(1500),
    )
    .is_ok()
}

pub fn traffic(shared: &Shared) -> Vec<TrafficItem> {
    if !shared.network_flags().0 {
        return Vec::new();
    }
    let Ok(result) = send_command("TRAFFIC", Duration::from_millis(1500)) else {
        return Vec::new();
    };
    as_array(result.get("items"))
        .iter()
        .map(|item| TrafficItem {
            path: unhex(&text(item, "pathHex")),
            upload_bps: num(item, "uploadBps"),
            download_bps: num(item, "downloadBps"),
            upload_bytes: num(item, "uploadBytes"),
            download_bytes: num(item, "downloadBytes"),
        })
        .filter(|item| !item.path.is_empty())
        .collect()
}

/// Per-app rates for the process table: a single quick pipe call that gives up
/// at once when the engine is not running, so it never delays a refresh.
pub fn traffic_now() -> Vec<TrafficItem> {
    let Ok(result) = send_command_once("TRAFFIC", Duration::from_millis(400)) else {
        return Vec::new();
    };
    as_array(result.get("items"))
        .iter()
        .map(|item| TrafficItem {
            path: unhex(&text(item, "pathHex")),
            upload_bps: num(item, "uploadBps"),
            download_bps: num(item, "downloadBps"),
            upload_bytes: num(item, "uploadBytes"),
            download_bytes: num(item, "downloadBytes"),
        })
        .filter(|item| !item.path.is_empty())
        .collect()
}

fn engine_start_command(shared: &Shared) -> String {
    let executable = engine_package_path("PulseNetworkEngine.exe");
    // Start-Process joins -ArgumentList with spaces without quoting, so the policy
    // path (under `%APPDATA%\SiR Task Manager`) carries its own quotes.
    format!(
        "Start-Process -FilePath {} -ArgumentList @('--policies',{},'--parent-pid','{}') -WindowStyle Hidden",
        ps_quote(&executable.to_string_lossy()),
        ps_quote(&format!("\"{}\"", policy_file(shared).to_string_lossy())),
        platform::current_pid()
    )
}

// ---------------------------------------------------------------------------
// Starting the engine without a UAC prompt every time
// ---------------------------------------------------------------------------
//
// The first start asks for administrator approval once and, for an installed copy,
// also registers a scheduled task that runs `sir-task-manager.exe
// --start-network-engine "<settings folder>"` with highest privileges. Later starts
// run that task (`schtasks /run`), which Windows allows without a prompt. The task
// process reads which window asked (`engine-start-request.txt`), checks that it is
// this same executable, and starts the engine for it. Portable copies keep using the
// prompt, because a task pointing at a user-writable executable would let anything
// replace it and run elevated.

pub const ENGINE_TASK_FOLDER: &str = r"\SiR Task Manager\";
pub const ENGINE_TASK_NAME: &str = "Network Engine";
pub const START_ENGINE_FLAG: &str = "--start-network-engine";

fn engine_task_path() -> String {
    format!("{ENGINE_TASK_FOLDER}{ENGINE_TASK_NAME}")
}

fn request_file(config_dir: &std::path::Path) -> PathBuf {
    config_dir.join("engine-start-request.txt")
}

/// True when the executable lives somewhere only administrators can change.
pub fn task_launch_allowed() -> bool {
    let exe = platform::executable_path().to_string_lossy().to_lowercase();
    ["ProgramW6432", "ProgramFiles"].iter().filter_map(|key| std::env::var(key).ok()).any(|root| {
        let root = root.trim_end_matches('\\').to_lowercase();
        !root.is_empty() && exe.starts_with(&format!("{root}\\"))
    })
}

fn engine_task_registration(shared: &Shared) -> String {
    let exe = platform::executable_path().to_string_lossy().into_owned();
    let argument = format!("{START_ENGINE_FLAG} \"{}\"", shared.config_dir.to_string_lossy());
    format!(
        "try {{ $sirAction=New-ScheduledTaskAction -Execute {exe} -Argument {argument}; \
         $sirPrincipal=New-ScheduledTaskPrincipal -UserId ([Security.Principal.WindowsIdentity]::GetCurrent().Name) -LogonType Interactive -RunLevel Highest; \
         $sirSettings=New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew; \
         Register-ScheduledTask -TaskPath {folder} -TaskName {name} -Action $sirAction -Principal $sirPrincipal -Settings $sirSettings -Description 'Starts the SiR Task Manager WinDivert packet engine without a prompt.' -Force | Out-Null }} catch {{ }}",
        exe = ps_quote(&exe),
        argument = ps_quote(&argument),
        folder = ps_quote(ENGINE_TASK_FOLDER),
        name = ps_quote(ENGINE_TASK_NAME),
    )
}

fn schtasks(args: &[&str]) -> bool {
    platform::hidden_command("schtasks.exe")
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

pub fn engine_task_installed() -> bool {
    cfg!(windows) && schtasks(&["/query", "/tn", &engine_task_path()])
}

/// Starts the engine through the scheduled task. `Ok(None)` means the task could not
/// be used, and the caller should fall back to the administrator prompt.
fn start_engine_through_task(shared: &Shared) -> Option<Value> {
    if !task_launch_allowed() || !engine_task_installed() {
        return None;
    }
    std::fs::write(request_file(&shared.config_dir), platform::current_pid().to_string()).ok()?;
    if !schtasks(&["/run", "/tn", &engine_task_path()]) {
        return None;
    }
    wait_for_engine(Duration::from_secs(8)).ok()
}

/// Runs in the elevated scheduled-task process: starts the engine for the window
/// that asked, if that window is this same executable.
pub fn launch_engine_for_request(config_dir: &std::path::Path) -> Result<(), String> {
    let request = request_file(config_dir);
    let pid: u32 = std::fs::read_to_string(&request)
        .map_err(|error| error.to_string())?
        .trim()
        .parse()
        .map_err(|_| "Invalid engine request.".to_owned())?;
    let _ = std::fs::remove_file(&request);
    let own = platform::executable_path();
    let requester = platform::process_image_path(pid).ok_or("The requesting window is no longer running.")?;
    if !requester.eq_ignore_ascii_case(&own.to_string_lossy()) {
        return Err("The engine was requested by a different program.".into());
    }
    if runtime_status().is_some() {
        return Ok(());
    }
    let executable = engine_package_path("PulseNetworkEngine.exe");
    let policies = config_dir.join("network-engine-policies.tsv");
    platform::spawn_background(
        &executable,
        &["--policies".as_ref(), policies.as_os_str(), "--parent-pid".as_ref(), pid.to_string().as_ref()],
    )
    .map_err(|error| error.to_string())
}

fn engine_unload_command() -> String {
    let driver = engine_package_path("WinDivert64.sys");
    format!(
        "$pulseExpected={}; $pulseDriver=Get-CimInstance Win32_SystemDriver -Filter \"Name='WinDivert'\" -ErrorAction SilentlyContinue; if($pulseDriver -and ([string]$pulseDriver.PathName).EndsWith($pulseExpected,[StringComparison]::OrdinalIgnoreCase)){{ & sc.exe stop WinDivert | Out-Null; Start-Sleep -Milliseconds 500; & sc.exe delete WinDivert | Out-Null }}",
        ps_quote(&driver.to_string_lossy())
    )
}

fn wait_for_engine(timeout: Duration) -> Result<Value, String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(status) = runtime_status()
            && flag(&status, "running")
        {
            return Ok(status);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err("The WinDivert packet engine did not start. Windows may have blocked the driver or administrator approval was cancelled.".into())
}

fn sync_engine(
    shared: &Shared,
    start: bool,
    elevated_commands: &[String],
    policies: &BTreeMap<String, NetworkPolicy>,
) -> Result<(Option<Value>, usize), String> {
    let count = write_engine_policies(shared, policies);
    let mut runtime = runtime_status();
    if runtime.is_none() && start && elevated_commands.is_empty() {
        runtime = start_engine_through_task(shared);
    }
    if runtime.is_none() && start {
        let mut commands = elevated_commands.to_vec();
        if task_launch_allowed() {
            commands.push(engine_task_registration(shared));
        }
        commands.push(engine_start_command(shared));
        ps::run_elevated(&shared.config_dir, &commands.join("; "), "Applying network controls")?;
        runtime = Some(wait_for_engine(Duration::from_secs(10))?);
    } else if !elevated_commands.is_empty() {
        ps::run_elevated(&shared.config_dir, &elevated_commands.join("; "), "Applying network controls")?;
    }
    if runtime.is_some() {
        sync_engine_config(shared);
        send_command(
            &format!("SYNC\t{}", policy_file(shared).to_string_lossy()),
            Duration::from_millis(1500),
        )?;
    }
    Ok((runtime, count))
}

fn stop_engine() -> Result<(), String> {
    let _ = send_command("STOP", Duration::from_millis(1500));
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if runtime_status().is_none() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("The WinDivert packet engine did not stop cleanly.".into())
}

pub fn driver_status(shared: &Shared) -> DriverStatus {
    let executable = engine_package_path("PulseNetworkEngine.exe");
    let dll = engine_package_path("WinDivert.dll");
    let driver = engine_package_path("WinDivert64.sys");
    let mut signature = "Missing".to_owned();
    if driver.is_file() {
        signature = match std::fs::read(&driver) {
            Ok(bytes) => {
                let digest: String = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02X}")).collect();
                if digest == WINDIVERT_SHA256 { "Valid".into() } else { "Hash mismatch".into() }
            }
            Err(_) => "Unknown".into(),
        };
    }
    let package_present = executable.is_file() && dll.is_file() && driver.is_file();
    let package_ready = package_present && signature == "Valid";
    let runtime = runtime_status().unwrap_or(Value::Null);
    let running = flag(&runtime, "running");
    let service = ps::ps_json(
        r#"
    $driver=Get-CimInstance Win32_SystemDriver -Filter "Name='WinDivert'" -ErrorAction SilentlyContinue
    if($driver){[pscustomobject]@{state=[string]$driver.State;path=[string]$driver.PathName}}
  "#,
        Duration::from_secs(5),
    );
    let service_path = service.as_ref().map(|value| text(value, "path")).unwrap_or_default();
    let installed = !service_path.is_empty()
        && service_path
            .to_lowercase()
            .ends_with(&driver.to_string_lossy().to_lowercase());
    let r = |key: &str| num(&runtime, key);
    let queue_mode = text(&runtime, "queueMode");
    let capture_mode = text(&runtime, "captureMode");
    DriverStatus {
        installed,
        running,
        package_present,
        package_ready,
        signature,
        version: "2.2.2".into(),
        policies: r("policies"),
        queued_bytes: r("queuedBytes"),
        queue_mode: if queue_mode.is_empty() { "FQ-CoDel".into() } else { queue_mode },
        capture_mode: if capture_mode.is_empty() { "idle".into() } else { capture_mode },
        unmanaged_bypass: runtime.get("unmanagedBypass") != Some(&Value::Bool(false)),
        capture_ports: r("capturePorts"),
        capture_rebuild_failures: r("captureRebuildFailures"),
        active_flows: r("activeFlows"),
        dropped_packets: r("droppedPackets"),
        aqm_dropped_packets: r("aqmDroppedPackets"),
        route_cache_hits: r("routeCacheHits"),
        route_cache_misses: r("routeCacheMisses"),
        send_failures: r("sendFailures"),
        observed_flows: r("observedFlows"),
        mapped_packets: r("mappedPackets"),
        policy_matched_packets: r("policyMatchedPackets"),
        fast_path_packets: r("fastPathPackets"),
        queued_policy_packets: r("queuedPolicyPackets"),
        receive_workers: r("receiveWorkers"),
        scheduler_workers: r("schedulerWorkers"),
        average_batch_size: r("averageBatchSize"),
        average_scheduler_batch_size: r("averageSchedulerBatchSize"),
        codel_target_ms: r("coDelTargetMs"),
        aqm_profile: engine_config(&shared.network_flags().1).profile.into(),
        download_shaping: package_ready,
    }
}

pub fn install_driver(shared: &Shared) -> Result<DriverStatus, String> {
    let status = driver_status(shared);
    if !status.package_present {
        return Err("This SiR Task Manager build does not contain the WinDivert packet engine.".into());
    }
    if !status.package_ready {
        return Err(format!(
            "Windows cannot load the bundled WinDivert driver because its signature is {}.",
            status.signature.to_lowercase()
        ));
    }
    if !status.running {
        let policies = shared.policies();
        sync_engine(shared, true, &[], &policies)?;
    }
    let updated = driver_status(shared);
    if !updated.running {
        return Err("The WinDivert packet engine did not start.".into());
    }
    Ok(updated)
}

pub fn uninstall_driver(shared: &Shared) -> Result<DriverStatus, String> {
    stop_engine()?;
    let mut status = driver_status(shared);
    if status.installed {
        ps::run_elevated(&shared.config_dir, &engine_unload_command(), "Administrator operation")?;
        status = driver_status(shared);
    }
    Ok(status)
}

pub fn connections(shared: &Shared) -> Vec<NetworkConnection> {
    if !shared.network_flags().0 {
        return Vec::new();
    }
    let processes = crate::telemetry::process_list();
    let windows = crate::telemetry::window_pids();
    let table: std::collections::HashMap<u32, Owner> = processes
        .into_iter()
        .map(|(pid, parent, name)| {
            let path = platform::process_image_path(pid).unwrap_or_default();
            (pid, Owner { pid, parent, name, path, is_app: windows.contains(&pid) })
        })
        .collect();
    let mut roots = std::collections::HashMap::new();
    let mut rows: Vec<NetworkConnection> = endpoints()
        .into_iter()
        .filter(|endpoint| endpoint.pid > 0)
        .map(|endpoint| {
            let owner = table.get(&endpoint.pid);
            let root = resolve_app_root(&table, endpoint.pid, &mut roots).and_then(|pid| table.get(&pid));
            let name = owner.map(|owner| owner.name.clone()).unwrap_or_else(|| "System".into());
            let path = owner.map(|owner| owner.path.clone()).unwrap_or_default();
            NetworkConnection {
                protocol: endpoint.protocol.into(),
                pid: endpoint.pid,
                is_app: owner.is_some_and(|owner| owner.is_app),
                root_pid: root.map(|root| root.pid).unwrap_or(endpoint.pid),
                root_name: root.map(|root| root.name.clone()).unwrap_or_else(|| name.clone()),
                root_path: root.map(|root| root.path.clone()).unwrap_or_else(|| path.clone()),
                root_is_app: root.is_some_and(|root| root.is_app),
                process_name: name,
                path,
                local_address: endpoint.local_address,
                local_port: endpoint.local_port,
                remote_address: endpoint.remote_address,
                remote_port: endpoint.remote_port,
                state: endpoint.state.into(),
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        a.process_name
            .to_lowercase()
            .cmp(&b.process_name.to_lowercase())
            .then_with(|| a.protocol.cmp(&b.protocol))
            .then_with(|| a.local_port.cmp(&b.local_port))
    });
    rows.truncate(2500);
    rows
}

pub struct Owner {
    pub pid: u32,
    pub parent: u32,
    pub name: String,
    pub path: String,
    pub is_app: bool,
}

/// `Resolve-AppRoot`: walks up the parent chain to the process that owns the
/// window (skipping helper/renderer processes), stopping at shells and services.
pub fn resolve_app_root(
    table: &std::collections::HashMap<u32, Owner>,
    pid: u32,
    cache: &mut std::collections::HashMap<u32, Option<u32>>,
) -> Option<u32> {
    if let Some(cached) = cache.get(&pid) {
        return *cached;
    }
    const BOUNDARIES: [&str; 10] =
        ["explorer", "services", "svchost", "wininit", "winlogon", "taskhostw", "sihost", "cmd", "powershell", "pwsh"];
    let helper = |name: &str| {
        let lower = name.to_lowercase();
        ["helper", "renderer", "webview", "crashpad"].iter().any(|word| lower.contains(word))
    };
    let result = table.get(&pid).map(|owner| {
        let mut root = owner;
        let mut current = owner;
        let mut visited = std::collections::HashSet::new();
        while visited.insert(current.pid) {
            if current.is_app && !helper(&current.name) {
                root = current;
                break;
            }
            let Some(parent) = table.get(&current.parent) else { break };
            if BOUNDARIES.iter().any(|boundary| boundary.eq_ignore_ascii_case(&parent.name)) {
                break;
            }
            root = parent;
            current = parent;
        }
        root.pid
    });
    cache.insert(pid, result);
    result
}

struct Endpoint {
    protocol: &'static str,
    pid: u32,
    local_address: String,
    local_port: u32,
    remote_address: String,
    remote_port: u32,
    state: &'static str,
}

/// `MIB_TCP_STATE` names as `Get-NetTCPConnection` prints them.
fn tcp_state(state: u32) -> &'static str {
    match state {
        1 => "Closed",
        2 => "Listen",
        3 => "SynSent",
        4 => "SynReceived",
        5 => "Established",
        6 => "FinWait1",
        7 => "FinWait2",
        8 => "CloseWait",
        9 => "Closing",
        10 => "LastAck",
        11 => "TimeWait",
        12 => "DeleteTCB",
        _ => "Bound",
    }
}

#[cfg(windows)]
fn endpoints() -> Vec<Endpoint> {
    use std::net::{Ipv4Addr, Ipv6Addr};
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, GetExtendedUdpTable};

    #[repr(C)]
    struct Tcp4 { state: u32, local: u32, local_port: u32, remote: u32, remote_port: u32, pid: u32 }
    #[repr(C)]
    struct Tcp6 { local: [u8; 16], local_scope: u32, local_port: u32, remote: [u8; 16], remote_scope: u32, remote_port: u32, state: u32, pid: u32 }
    #[repr(C)]
    struct Udp4 { local: u32, local_port: u32, pid: u32 }
    #[repr(C)]
    struct Udp6 { local: [u8; 16], local_scope: u32, local_port: u32, pid: u32 }

    const AF_INET: u32 = 2;
    const AF_INET6: u32 = 23;
    const TCP_TABLE_OWNER_PID_ALL: i32 = 5;
    const UDP_TABLE_OWNER_PID: i32 = 1;

    /// Reads a `{ DWORD dwNumEntries; ROW table[]; }` table into rows.
    unsafe fn table<T>(read: impl Fn(*mut core::ffi::c_void, *mut u32) -> u32) -> Vec<T> {
        let mut size = 0u32;
        read(std::ptr::null_mut(), &mut size);
        for _ in 0..4 {
            let mut buffer = vec![0u64; size as usize / 8 + 1];
            match read(buffer.as_mut_ptr() as *mut _, &mut size) {
                0 => unsafe {
                    let count = *(buffer.as_ptr() as *const u32) as usize;
                    let rows = (buffer.as_ptr() as *const u8).add(std::mem::align_of::<T>().max(4)) as *const T;
                    return (0..count).map(|index| std::ptr::read_unaligned(rows.add(index))).collect();
                },
                122 => continue, // ERROR_INSUFFICIENT_BUFFER
                _ => break,
            }
        }
        Vec::new()
    }
    let port = |value: u32| u16::from_be(value as u16) as u32;
    let v4 = |value: u32| Ipv4Addr::from(u32::from_be(value)).to_string();
    let v6 = |value: [u8; 16]| Ipv6Addr::from(value).to_string();
    let mut result = Vec::new();
    unsafe {
        for row in table::<Tcp4>(|buffer, size| GetExtendedTcpTable(buffer, size, 0, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0)) {
            result.push(Endpoint {
                protocol: "TCP", pid: row.pid, local_address: v4(row.local), local_port: port(row.local_port),
                remote_address: v4(row.remote), remote_port: port(row.remote_port), state: tcp_state(row.state),
            });
        }
        for row in table::<Tcp6>(|buffer, size| GetExtendedTcpTable(buffer, size, 0, AF_INET6, TCP_TABLE_OWNER_PID_ALL, 0)) {
            result.push(Endpoint {
                protocol: "TCP", pid: row.pid, local_address: v6(row.local), local_port: port(row.local_port),
                remote_address: v6(row.remote), remote_port: port(row.remote_port), state: tcp_state(row.state),
            });
        }
        for row in table::<Udp4>(|buffer, size| GetExtendedUdpTable(buffer, size, 0, AF_INET, UDP_TABLE_OWNER_PID, 0)) {
            result.push(Endpoint {
                protocol: "UDP", pid: row.pid, local_address: v4(row.local), local_port: port(row.local_port),
                remote_address: String::new(), remote_port: 0, state: "Endpoint",
            });
        }
        for row in table::<Udp6>(|buffer, size| GetExtendedUdpTable(buffer, size, 0, AF_INET6, UDP_TABLE_OWNER_PID, 0)) {
            result.push(Endpoint {
                protocol: "UDP", pid: row.pid, local_address: v6(row.local), local_port: port(row.local_port),
                remote_address: String::new(), remote_port: 0, state: "Endpoint",
            });
        }
    }
    result
}

#[cfg(not(windows))]
fn endpoints() -> Vec<Endpoint> {
    Vec::new()
}

fn normalize_policy(value: &NetworkPolicy) -> Result<NetworkPolicy, String> {
    let path = platform::resolve_path(&value.path);
    if value.path.trim().is_empty()
        || !path.to_lowercase().ends_with(".exe")
        || !std::path::Path::new(&path).exists()
    {
        return Err("Select a running application with an accessible executable path.".into());
    }
    let block = if ["none", "lan", "wan", "both"].contains(&value.block.as_str()) {
        value.block.clone()
    } else {
        "none".into()
    };
    let priority = if ["low", "normal", "high"].contains(&value.priority.as_str()) {
        value.priority.clone()
    } else {
        "normal".into()
    };
    Ok(NetworkPolicy {
        id: policy_id(&path),
        name: platform::file_name(&path),
        path,
        block,
        priority,
        upload_bps: value.upload_bps.round().clamp(0.0, 10_000_000_000.0),
        download_bps: value.download_bps.round().clamp(0.0, 10_000_000_000.0),
    })
}

fn policy_rule_commands(policy: &NetworkPolicy) -> Vec<String> {
    let (firewall, upload, priority) = policy_names(&policy.id);
    let address = match policy.block.as_str() {
        "lan" => Some("LocalSubnet"),
        "wan" => Some("Internet"),
        "both" => Some("Any"),
        _ => None,
    };
    let dscp = match policy.priority.as_str() {
        "high" => 46,
        "low" => 8,
        _ => 0,
    };
    let mut commands = vec![
        format!(
            "Get-NetFirewallRule -Group 'Pulse Network Control' -ErrorAction SilentlyContinue | Where-Object DisplayName -Like {} | Remove-NetFirewallRule -ErrorAction SilentlyContinue",
            ps_quote(&format!("{firewall}-*"))
        ),
        format!("Remove-NetQosPolicy -Name {} -Confirm:$false -ErrorAction SilentlyContinue", ps_quote(&upload)),
        format!("Remove-NetQosPolicy -Name {} -Confirm:$false -ErrorAction SilentlyContinue", ps_quote(&priority)),
    ];
    if let Some(address) = address {
        for direction in ["Outbound", "Inbound"] {
            commands.push(format!(
                "New-NetFirewallRule -DisplayName {} -Group 'Pulse Network Control' -Direction {direction} -Action Block -Program {} -RemoteAddress {} -Profile Any -ErrorAction Stop | Out-Null",
                ps_quote(&format!("{firewall}-{direction}")),
                ps_quote(&policy.path),
                ps_quote(address)
            ));
        }
    }
    if dscp != 0 {
        commands.push(format!(
            "New-NetQosPolicy -Name {} -AppPathNameMatchCondition {} -DSCPAction {dscp} -PolicyStore ActiveStore -ErrorAction Stop | Out-Null",
            ps_quote(&priority),
            ps_quote(&policy.path)
        ));
    }
    commands
}

pub fn save_policies(shared: &Shared, policies: &BTreeMap<String, NetworkPolicy>) {
    let value: serde_json::Map<String, Value> = policies
        .iter()
        .map(|(key, policy)| (key.clone(), policy.to_value()))
        .collect();
    let _ = std::fs::create_dir_all(&shared.config_dir);
    if let Ok(text) = serde_json::to_string_pretty(&Value::Object(value)) {
        let _ = std::fs::write(shared.config_dir.join("network-policies.json"), text);
    }
}

pub fn load_policies(config_dir: &std::path::Path) -> BTreeMap<String, NetworkPolicy> {
    let value = std::fs::read_to_string(config_dir.join("network-policies.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).ok());
    match value {
        Some(Value::Object(map)) => map
            .iter()
            .map(|(key, value)| (key.clone(), NetworkPolicy::from_value(value)))
            .collect(),
        _ => BTreeMap::new(),
    }
}

pub fn apply_policies(shared: &Shared, values: &[NetworkPolicy]) -> Result<Vec<NetworkPolicy>, String> {
    let policies = values.iter().map(normalize_policy).collect::<Result<Vec<_>, _>>()?;
    if policies.is_empty() {
        return Ok(Vec::new());
    }
    let driver = driver_status(shared);
    if policies.iter().any(|policy| policy.upload_bps > 0.0 || policy.download_bps > 0.0) && !driver.package_ready {
        return Err("Bandwidth limiting requires the bundled signed WinDivert packet engine.".into());
    }
    let current = shared.policies();
    let mut updated = current.clone();
    let mut commands = Vec::new();
    for policy in &policies {
        let key = policy.path.to_lowercase();
        let previous = current.get(&key);
        updated.insert(key, policy.clone());
        let rules_changed = previous.map(|p| p.block.as_str()).unwrap_or("none") != policy.block
            || previous.map(|p| p.priority.as_str()).unwrap_or("normal") != policy.priority;
        if rules_changed {
            commands.extend(policy_rule_commands(policy));
        }
    }
    let needs_engine = updated.values().any(|item| item.upload_bps > 0.0 || item.download_bps > 0.0);
    if let Err(error) = sync_engine(shared, needs_engine, &commands, &updated) {
        write_engine_policies(shared, &current);
        return Err(error);
    }
    save_policies(shared, &updated);
    shared.set_policies(updated);
    Ok(policies)
}

pub fn remove_policies(shared: &Shared, paths: &[String]) -> Result<(), String> {
    let mut keys: Vec<String> = paths
        .iter()
        .map(|path| path.to_lowercase())
        .filter(|path| !path.is_empty())
        .collect();
    keys.dedup();
    let current = shared.policies();
    let removed: Vec<NetworkPolicy> = keys.iter().filter_map(|key| current.get(key).cloned()).collect();
    if removed.is_empty() {
        return Ok(());
    }
    let mut updated = current.clone();
    for key in &keys {
        updated.remove(key);
    }
    let commands: Vec<String> = removed
        .iter()
        .filter(|policy| policy.block != "none" || policy.priority != "normal")
        .flat_map(|policy| {
            policy_rule_commands(&NetworkPolicy {
                block: "none".into(),
                priority: "normal".into(),
                ..policy.clone()
            })
        })
        .collect();
    sync_engine(shared, false, &commands, &updated)?;
    save_policies(shared, &updated);
    shared.set_policies(updated);
    Ok(())
}

pub fn clear_policies(shared: &Shared) -> Result<(), String> {
    let policies = shared.policies();
    let driver = driver_status(shared);
    stop_engine()?;
    if !policies.is_empty() || driver.running || driver.installed {
        let script = format!(
            r#"
      Get-NetFirewallRule -Group 'Pulse Network Control' -ErrorAction SilentlyContinue | Remove-NetFirewallRule -ErrorAction SilentlyContinue
      Get-NetQosPolicy -ErrorAction SilentlyContinue | Where-Object Name -Like 'PulseNet-*-Upload' | Remove-NetQosPolicy -Confirm:$false -ErrorAction SilentlyContinue
      Get-NetQosPolicy -ErrorAction SilentlyContinue | Where-Object Name -Like 'PulseNet-*-Priority' | Remove-NetQosPolicy -Confirm:$false -ErrorAction SilentlyContinue
      {}
    "#,
            engine_unload_command()
        );
        ps::run_elevated(&shared.config_dir, &script, "Administrator operation")?;
    }
    let empty = BTreeMap::new();
    save_policies(shared, &empty);
    write_engine_policies(shared, &empty);
    shared.set_policies(empty);
    Ok(())
}

pub fn close_tcp_connection(shared: &Shared, connection: &NetworkConnection) -> Result<(), String> {
    let ipv4 = |value: &str| value.parse::<std::net::Ipv4Addr>().is_ok();
    if connection.protocol != "TCP" || !ipv4(&connection.local_address) || !ipv4(&connection.remote_address) {
        return Err("Only established IPv4 TCP connections can be closed without the driver.".into());
    }
    let valid = |port: u32| (1..=65535).contains(&port);
    if !valid(connection.local_port) || !valid(connection.remote_port) {
        return Err("Invalid TCP connection ports.".into());
    }
    let script = format!(
        r#"
    Add-Type -TypeDefinition @'
using System;
using System.Net;
using System.Runtime.InteropServices;
public static class PulseTcpControl {{
  [StructLayout(LayoutKind.Sequential)] public struct MIB_TCPROW {{ public uint state, localAddress, localPort, remoteAddress, remotePort; }}
  [DllImport("iphlpapi.dll")] static extern uint SetTcpEntry(ref MIB_TCPROW row);
  static uint Address(string value) => BitConverter.ToUInt32(IPAddress.Parse(value).GetAddressBytes(), 0);
  static uint Port(int value) => (uint)IPAddress.HostToNetworkOrder((short)value) & 0xffff;
  public static void Close(string localAddress, int localPort, string remoteAddress, int remotePort) {{
    var row=new MIB_TCPROW {{ state=12, localAddress=Address(localAddress), localPort=Port(localPort), remoteAddress=Address(remoteAddress), remotePort=Port(remotePort) }};
    var result=SetTcpEntry(ref row); if(result!=0) throw new InvalidOperationException("SetTcpEntry failed with code " + result);
  }}
}}
'@
    [PulseTcpControl]::Close({},{},{},{})
  "#,
        ps_quote(&connection.local_address),
        connection.local_port,
        ps_quote(&connection.remote_address),
        connection.remote_port
    );
    ps::run_elevated(&shared.config_dir, &script, "Administrator operation")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        let path = "c:\\program files\\app\\app.exe";
        assert_eq!(unhex(&hex(path)), path);
    }

    #[test]
    fn policy_ids_are_sixteen_hex() {
        let id = policy_id("C:\\App\\app.exe");
        assert_eq!(id.len(), 16);
        assert_eq!(id, policy_id("c:\\app\\APP.exe"));
    }

    #[test]
    fn rule_commands_match_electron() {
        let policy = NetworkPolicy {
            id: "abc".into(),
            path: "C:\\a.exe".into(),
            name: "a.exe".into(),
            block: "lan".into(),
            priority: "high".into(),
            upload_bps: 0.0,
            download_bps: 0.0,
        };
        let commands = policy_rule_commands(&policy);
        assert_eq!(commands.len(), 6);
        assert!(commands[3].contains("-RemoteAddress 'LocalSubnet'"));
        assert!(commands[5].contains("-DSCPAction 46"));
    }

    #[test]
    fn engine_package_is_found_beside_or_above_the_executable() {
        let root = std::env::temp_dir().join(format!("sir-engine-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let exe_dir = root.join("rust-native").join("target").join("release");
        let repo_engine = root.join("native").join("network-engine").join("build").join("x64").join("Release");
        let beside = exe_dir.join("network-engine");
        std::fs::create_dir_all(&repo_engine).unwrap();
        std::fs::create_dir_all(&beside).unwrap();
        for file in ENGINE_FILES {
            std::fs::write(repo_engine.join(file), b"x").unwrap();
        }
        // An incomplete copy beside the executable is skipped.
        std::fs::write(beside.join("WinDivert.dll"), b"x").unwrap();
        let normal = |path: PathBuf| path.to_string_lossy().replace('\\', "/");
        assert!(normal(engine_directory(Some(exe_dir.clone()))).ends_with("native/network-engine/build/x64/Release"));
        for file in ENGINE_FILES {
            std::fs::write(beside.join(file), b"x").unwrap();
        }
        assert!(normal(engine_directory(Some(exe_dir.clone()))).ends_with("release/network-engine"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn app_root_walks_to_the_window_owner() {
        let owner = |pid, parent, name: &str, is_app| (pid, Owner { pid, parent, name: name.into(), path: String::new(), is_app });
        let table: std::collections::HashMap<u32, Owner> = [
            owner(1, 0, "explorer", false),
            owner(10, 1, "chrome", true),
            owner(11, 10, "chrome", false),
            owner(12, 11, "chrome-renderer", true),
            owner(20, 1, "svc-worker", false),
        ]
        .into_iter()
        .collect();
        let mut cache = std::collections::HashMap::new();
        assert_eq!(resolve_app_root(&table, 12, &mut cache), Some(10));
        assert_eq!(resolve_app_root(&table, 20, &mut cache), Some(20));
        assert_eq!(resolve_app_root(&table, 99, &mut cache), None);
        assert_eq!(tcp_state(5), "Established");
    }
}
