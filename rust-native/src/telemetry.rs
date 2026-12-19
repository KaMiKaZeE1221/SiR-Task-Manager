//! Native live telemetry. This replaces the long-lived PowerShell worker
//! (`telemetry-worker.ps1`) that Pulse used, which cost a ~110 MB powershell.exe
//! with 30+ threads. It returns the same JSON shape the worker sent, so the
//! snapshot code above it is unchanged.
//!
//! - Processes: `NtQuerySystemInformation(SystemProcessInformation)`, which is what
//!   Task Manager reads. CPU and I/O rates are deltas between snapshots.
//! - CPU, per-core load and clock, logical disks and GPU engines: one PDH query
//!   that stays open, so every rate counter has its previous sample.
//! - Memory: `GlobalMemoryStatusEx` and `GetPerformanceInfo`.
//! - Network totals: `GetAdaptersAddresses` + `GetIfEntry2` (same as .NET's
//!   `NetworkInterface.GetIPv4Statistics`).

use serde_json::{Value, json};

pub struct Request {
    pub include_processes: bool,
    pub include_process_gpu: bool,
    pub include_process_scheduling: bool,
    pub include_gpu_engines: bool,
    pub include_disks: bool,
}

/// Live CPU clock in MHz from the nominal frequency and `% Processor Performance`.
pub fn live_clock(nominal_mhz: f64, performance: f64) -> f64 {
    if nominal_mhz <= 0.0 {
        return 0.0;
    }
    if performance > 0.0 && performance.is_finite() { nominal_mhz * performance / 100.0 } else { nominal_mhz }
}

/// `pid_1234_luid_0x0_0xD1A2_phys_0_eng_3_engtype_3D` → (pid, phys, engine type).
pub fn parse_gpu_engine_instance(name: &str) -> Option<(u32, u32, String)> {
    let rest = name.strip_prefix("pid_")?;
    let (pid, rest) = rest.split_once('_')?;
    let phys_at = rest.find("_phys_")?;
    let after_phys = &rest[phys_at + 6..];
    let (phys, rest) = after_phys.split_once('_')?;
    let kind = rest.split_once("engtype_")?.1;
    Some((pid.parse().ok()?, phys.parse().ok()?, kind.to_owned()))
}

/// Dedicated GPU memory per process, summed over adapters, from
/// `\GPU Process Memory(pid_1234_luid_0x0_0xD1A2_phys_0)\Dedicated Usage`.
pub fn vram_by_pid(instances: &[(String, f64)]) -> Value {
    use std::collections::BTreeMap;
    let mut per_pid: BTreeMap<u32, f64> = BTreeMap::new();
    for (name, value) in instances {
        let Some(pid) = name.strip_prefix("pid_").and_then(|rest| rest.split('_').next()).and_then(|pid| pid.parse::<u32>().ok()) else {
            continue;
        };
        if pid != 0 && value.is_finite() && *value > 0.0 {
            *per_pid.entry(pid).or_insert(0.0) += value;
        }
    }
    Value::Array(per_pid.into_iter().map(|(pid, bytes)| json!({ "pid": pid, "vram": bytes })).collect())
}

/// Per-process GPU (highest engine) and per-adapter engine usage, as the worker built them.
pub fn gpu_from_engines(instances: &[(String, f64)]) -> (Value, Value) {
    use std::collections::BTreeMap;
    let mut per_pid: BTreeMap<u32, f64> = BTreeMap::new();
    let mut per_engine: BTreeMap<(u32, String), f64> = BTreeMap::new();
    for (name, value) in instances {
        let Some((pid, phys, kind)) = parse_gpu_engine_instance(name) else { continue };
        let value = value.max(0.0);
        let entry = per_pid.entry(pid).or_insert(0.0);
        *entry = entry.max(value);
        *per_engine.entry((phys, kind)).or_insert(0.0) += value;
    }
    let usage: Vec<Value> = per_pid.iter().map(|(pid, gpu)| json!({ "pid": pid, "gpu": gpu.clamp(0.0, 100.0) })).collect();
    let mut adapters: BTreeMap<u32, Vec<(String, f64)>> = BTreeMap::new();
    for ((phys, kind), value) in per_engine {
        adapters.entry(phys).or_default().push((kind, value.clamp(0.0, 100.0)));
    }
    let adapters: Vec<Value> = adapters
        .into_iter()
        .map(|(index, engines)| {
            let utilization = engines.iter().map(|(_, value)| *value).fold(0.0, f64::max);
            json!({
                "index": index,
                "utilization": utilization,
                "engines": engines.iter().map(|(name, value)| json!({ "name": name, "value": value })).collect::<Vec<_>>(),
            })
        })
        .collect();
    (Value::Array(usage), Value::Array(adapters))
}

#[cfg(windows)]
mod imp {
    use super::{Request, gpu_from_engines};
    use serde_json::{Value, json};
    use std::collections::{HashMap, HashSet};
    use std::time::Instant;
    use windows_sys::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_FRIENDLY_NAME, GAA_FLAG_SKIP_MULTICAST,
        GAA_FLAG_SKIP_UNICAST, GetAdaptersAddresses, GetIfEntry2, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
        PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
        PdhGetFormattedCounterValue, PdhOpenQueryW,
    };
    use windows_sys::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::{
        GetPriorityClass, GetProcessAffinityMask, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GetWindow, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    };

    const PDH_FMT_NOCAP100: u32 = 0x0000_8000;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    // -- PDH --------------------------------------------------------------------

    struct Pdh {
        query: PDH_HQUERY,
        counters: HashMap<&'static str, PDH_HCOUNTER>,
    }

    unsafe impl Send for Pdh {}

    const COUNTERS: &[(&str, &str)] = &[
        // Task Manager's CPU figures are processor *time*. "% Processor Utility"
        // also scales by turbo frequency, which made a 60% load read as 97%.
        ("cores", r"\Processor Information(*)\% Processor Time"),
        // "Processor Frequency" is the nominal (base) clock; the live clock is
        // that times "% Processor Performance", which goes past 100 when boosting.
        ("frequency", r"\Processor Information(_Total)\Processor Frequency"),
        ("performance", r"\Processor Information(_Total)\% Processor Performance"),
        ("diskTime", r"\LogicalDisk(*)\% Disk Time"),
        ("diskRead", r"\LogicalDisk(*)\Disk Read Bytes/sec"),
        ("diskWrite", r"\LogicalDisk(*)\Disk Write Bytes/sec"),
        ("diskQueue", r"\LogicalDisk(*)\Current Disk Queue Length"),
        ("gpu", r"\GPU Engine(*)\Utilization Percentage"),
        ("vram", r"\GPU Process Memory(*)\Dedicated Usage"),
    ];

    impl Pdh {
        fn open() -> Option<Self> {
            unsafe {
                let mut query: PDH_HQUERY = std::ptr::null_mut();
                if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 {
                    return None;
                }
                let mut counters = HashMap::new();
                for (key, path) in COUNTERS {
                    let mut counter: PDH_HCOUNTER = std::ptr::null_mut();
                    if PdhAddEnglishCounterW(query, wide(path).as_ptr(), 0, &mut counter) == 0 {
                        counters.insert(*key, counter);
                    }
                }
                PdhCollectQueryData(query);
                Some(Self { query, counters })
            }
        }

        fn collect(&self) {
            unsafe {
                PdhCollectQueryData(self.query);
            }
        }

        fn array(&self, key: &str) -> Vec<(String, f64)> {
            let Some(&counter) = self.counters.get(key) else { return Vec::new() };
            let format = PDH_FMT_DOUBLE | PDH_FMT_NOCAP100;
            let mut result = Vec::new();
            unsafe {
                let mut size = 0u32;
                let mut count = 0u32;
                if PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, std::ptr::null_mut()) != PDH_MORE_DATA {
                    return result;
                }
                let items = (size as usize).div_ceil(std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>()) + 1;
                let mut buffer = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); items];
                if PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, buffer.as_mut_ptr()) != 0 {
                    return result;
                }
                for item in buffer.iter().take(count as usize) {
                    if item.FmtValue.CStatus > 1 || item.szName.is_null() {
                        continue;
                    }
                    let mut length = 0;
                    while *item.szName.add(length) != 0 {
                        length += 1;
                    }
                    let name = String::from_utf16_lossy(std::slice::from_raw_parts(item.szName, length));
                    result.push((name, item.FmtValue.Anonymous.doubleValue));
                }
            }
            result
        }

        fn single(&self, key: &str) -> f64 {
            let Some(&counter) = self.counters.get(key) else { return 0.0 };
            unsafe {
                let mut value = PDH_FMT_COUNTERVALUE::default();
                if PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100, std::ptr::null_mut(), &mut value) == 0 {
                    value.Anonymous.doubleValue
                } else {
                    0.0
                }
            }
        }
    }

    impl Drop for Pdh {
        fn drop(&mut self) {
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
    }

    // -- processes ----------------------------------------------------------------

    #[repr(C)]
    struct UnicodeString {
        length: u16,
        maximum_length: u16,
        buffer: *const u16,
    }

    /// `SYSTEM_PROCESS_INFORMATION` with the fields Windows has had since Vista.
    #[repr(C)]
    struct ProcessInfo {
        next_entry_offset: u32,
        number_of_threads: u32,
        working_set_private_size: i64,
        hard_fault_count: u32,
        number_of_threads_high_watermark: u32,
        cycle_time: u64,
        create_time: i64,
        user_time: i64,
        kernel_time: i64,
        image_name: UnicodeString,
        base_priority: i32,
        unique_process_id: usize,
        inherited_from_unique_process_id: usize,
        handle_count: u32,
        session_id: u32,
        unique_process_key: usize,
        peak_virtual_size: usize,
        virtual_size: usize,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_page_count: usize,
        read_operation_count: i64,
        write_operation_count: i64,
        other_operation_count: i64,
        read_transfer_count: i64,
        write_transfer_count: i64,
        other_transfer_count: i64,
    }

    #[derive(Clone, Copy)]
    struct Sample {
        create_time: i64,
        cpu_time: i64,
        read: i64,
        write: i64,
        other: i64,
    }

    struct RawProcess {
        pid: u32,
        parent: u32,
        name: String,
        threads: u32,
        handles: u32,
        private: f64,
        sample: Sample,
    }

    fn system_processes(buffer: &mut Vec<u8>) -> Vec<RawProcess> {
        unsafe {
            loop {
                let mut needed = 0u32;
                let status = NtQuerySystemInformation(
                    SystemProcessInformation,
                    buffer.as_mut_ptr() as *mut _,
                    buffer.len() as u32,
                    &mut needed,
                );
                // STATUS_INFO_LENGTH_MISMATCH: grow with headroom for new processes.
                if status == 0xC000_0004_u32 as i32 {
                    buffer.resize((needed as usize).max(buffer.len()) + 256 * 1024, 0);
                    continue;
                }
                if status < 0 {
                    return Vec::new();
                }
                break;
            }
            let mut result = Vec::new();
            let mut offset = 0usize;
            loop {
                let info = &*(buffer.as_ptr().add(offset) as *const ProcessInfo);
                let pid = info.unique_process_id as u32;
                if pid != 0 {
                    let name = if info.image_name.buffer.is_null() {
                        String::new()
                    } else {
                        String::from_utf16_lossy(std::slice::from_raw_parts(
                            info.image_name.buffer,
                            info.image_name.length as usize / 2,
                        ))
                    };
                    // Performance-counter style: no `.exe`, like the worker's `Name`.
                    let name = match name.len().checked_sub(4) {
                        Some(cut) if name[cut..].eq_ignore_ascii_case(".exe") => name[..cut].to_owned(),
                        _ => name,
                    };
                    result.push(RawProcess {
                        pid,
                        parent: info.inherited_from_unique_process_id as u32,
                        name,
                        threads: info.number_of_threads,
                        handles: info.handle_count,
                        private: info.working_set_private_size as f64,
                        sample: Sample {
                            create_time: info.create_time,
                            cpu_time: info.user_time + info.kernel_time,
                            read: info.read_transfer_count,
                            write: info.write_transfer_count,
                            other: info.other_transfer_count,
                        },
                    });
                }
                if info.next_entry_offset == 0 {
                    break;
                }
                offset += info.next_entry_offset as usize;
            }
            result
        }
    }

    /// (pid, parent pid, name without `.exe`) for every running process.
    pub fn process_list() -> Vec<(u32, u32, String)> {
        let mut buffer = vec![0u8; 1024 * 1024];
        system_processes(&mut buffer).into_iter().map(|process| (process.pid, process.parent, process.name)).collect()
    }

    /// Processes with a main window (`Get-Process | Where MainWindowHandle -ne 0`).
    pub fn window_pids() -> HashSet<u32> {
        windows(false)
    }

    fn app_pids() -> HashSet<u32> {
        windows(true)
    }

    /// `Process.MainWindowHandle` is the first visible, unowned top-level window.
    /// With `titled`, untitled and overlay windows don't count, as in the worker.
    fn windows(titled: bool) -> HashSet<u32> {
        unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> i32 {
            unsafe {
                let (pids, titled) = &mut *(lparam as *mut (HashSet<u32>, bool));
                if IsWindowVisible(hwnd) == 0 || !GetWindow(hwnd, GW_OWNER).is_null() {
                    return 1;
                }
                if !*titled {
                    let mut pid = 0u32;
                    GetWindowThreadProcessId(hwnd, &mut pid);
                    if pid != 0 {
                        pids.insert(pid);
                    }
                    return 1;
                }
                let length = GetWindowTextLengthW(hwnd);
                if length <= 0 {
                    return 1;
                }
                let mut title = vec![0u16; length as usize + 1];
                let copied = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
                let title = String::from_utf16_lossy(&title[..copied.max(0) as usize]);
                if title.trim().is_empty() || title.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|word| word == "overlay") {
                    return 1;
                }
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, &mut pid);
                if pid != 0 {
                    pids.insert(pid);
                }
                1
            }
        }
        let mut state = (HashSet::new(), titled);
        unsafe {
            EnumWindows(Some(visit), &mut state as *mut _ as LPARAM);
        }
        state.0
    }

    fn scheduling(pid: u32) -> (Option<String>, Option<String>) {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return (None, None);
            }
            let priority = match GetPriorityClass(handle) {
                0x40 => Some("Idle"),
                0x4000 => Some("BelowNormal"),
                0x20 => Some("Normal"),
                0x8000 => Some("AboveNormal"),
                0x80 => Some("High"),
                0x100 => Some("RealTime"),
                _ => None,
            }
            .map(str::to_owned);
            let mut process_mask = 0usize;
            let mut system_mask = 0usize;
            let affinity = (GetProcessAffinityMask(handle, &mut process_mask, &mut system_mask) != 0)
                .then(|| (process_mask as i64).to_string());
            CloseHandle(handle);
            (priority, affinity)
        }
    }

    // -- network and memory ---------------------------------------------------------

    fn network_totals() -> (u64, u64) {
        unsafe {
            let flags = GAA_FLAG_SKIP_UNICAST
                | GAA_FLAG_SKIP_ANYCAST
                | GAA_FLAG_SKIP_MULTICAST
                | GAA_FLAG_SKIP_DNS_SERVER
                | GAA_FLAG_SKIP_FRIENDLY_NAME;
            let mut size = 16 * 1024u32;
            let mut buffer: Vec<u64> = Vec::new();
            for _ in 0..3 {
                buffer = vec![0u64; size as usize / 8 + 1];
                let status = GetAdaptersAddresses(0, flags, std::ptr::null(), buffer.as_mut_ptr() as *mut _, &mut size);
                if status == 0 {
                    break;
                }
                if status != 111 {
                    // Anything but ERROR_BUFFER_OVERFLOW.
                    return (0, 0);
                }
            }
            let (mut received, mut sent) = (0u64, 0u64);
            let mut adapter = buffer.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
            while !adapter.is_null() {
                let current = &*adapter;
                // IF_TYPE_SOFTWARE_LOOPBACK = 24.
                if current.OperStatus == IfOperStatusUp && current.IfType != 24 {
                    let index = current.Anonymous1.Anonymous.IfIndex;
                    let index = if index != 0 { index } else { current.Ipv6IfIndex };
                    let mut row: MIB_IF_ROW2 = std::mem::zeroed();
                    row.InterfaceIndex = index;
                    if GetIfEntry2(&mut row) == 0 {
                        received += row.InOctets;
                        sent += row.OutOctets;
                    }
                }
                adapter = current.Next;
            }
            (received, sent)
        }
    }

    fn memory() -> Value {
        unsafe {
            let mut status: MEMORYSTATUSEX = std::mem::zeroed();
            status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
            GlobalMemoryStatusEx(&mut status);
            let mut info: PERFORMANCE_INFORMATION = std::mem::zeroed();
            info.cb = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
            GetPerformanceInfo(&mut info, info.cb);
            let page = info.PageSize as f64;
            json!({
                "available": status.ullAvailPhys as f64,
                "cached": info.SystemCache as f64 * page,
                "committed": info.CommitTotal as f64 * page,
                "commitLimit": info.CommitLimit as f64 * page,
                "pagedPool": info.KernelPaged as f64 * page,
                "nonPagedPool": info.KernelNonpaged as f64 * page,
            })
        }
    }

    // -- collector --------------------------------------------------------------------

    pub struct Collector {
        pdh: Option<Pdh>,
        buffer: Vec<u8>,
        previous: HashMap<u32, Sample>,
        previous_at: Option<Instant>,
        cores: usize,
    }

    impl Collector {
        pub fn new() -> Self {
            Self {
                pdh: Pdh::open(),
                buffer: vec![0; 1024 * 1024],
                previous: HashMap::new(),
                previous_at: None,
                cores: std::thread::available_parallelism().map(|count| count.get()).unwrap_or(1),
            }
        }

        pub fn collect(&mut self, request: &Request) -> Value {
            if let Some(pdh) = &self.pdh {
                pdh.collect();
            }
            let processes = if request.include_processes { self.processes(request.include_process_scheduling) } else { Vec::new() };
            let (process_gpu, gpu_engines) = match (&self.pdh, request.include_process_gpu || request.include_gpu_engines) {
                (Some(pdh), true) => gpu_from_engines(&pdh.array("gpu")),
                _ => (json!([]), json!([])),
            };
            let process_vram = match (&self.pdh, request.include_process_gpu) {
                (Some(pdh), true) => super::vram_by_pid(&pdh.array("vram")),
                _ => json!([]),
            };
            let (received, sent) = network_totals();
            let (cpu, cores, clock) = match &self.pdh {
                Some(pdh) => {
                    let mut entries: Vec<((u32, u32), f64)> = Vec::new();
                    let mut total = None;
                    for (name, value) in pdh.array("cores") {
                        if name == "_Total" {
                            total = Some(value);
                        } else if let Some((group, core)) = name.split_once(',')
                            && let (Ok(group), Ok(core)) = (group.parse::<u32>(), core.parse::<u32>())
                        {
                            entries.push(((group, core), value.clamp(0.0, 100.0)));
                        }
                    }
                    entries.sort_by_key(|(key, _)| *key);
                    (
                        total.map(|value| value.clamp(0.0, 100.0)),
                        entries.into_iter().map(|(_, value)| value).collect::<Vec<_>>(),
                        super::live_clock(pdh.single("frequency"), pdh.single("performance")),
                    )
                }
                None => (None, Vec::new(), 0.0),
            };
            let disks: Vec<Value> = match (&self.pdh, request.include_disks) {
                (Some(pdh), true) => {
                    let lookup = |key: &str| -> HashMap<String, f64> { pdh.array(key).into_iter().collect() };
                    let (read, write, queue) = (lookup("diskRead"), lookup("diskWrite"), lookup("diskQueue"));
                    pdh.array("diskTime")
                        .into_iter()
                        .filter(|(name, _)| name.len() == 2 && name.ends_with(':') && name.as_bytes()[0].is_ascii_uppercase())
                        .map(|(name, time)| {
                            json!({
                                "name": name,
                                "activity": time.clamp(0.0, 100.0),
                                "read": read.get(&name).copied().unwrap_or(0.0),
                                "write": write.get(&name).copied().unwrap_or(0.0),
                                "queue": queue.get(&name).copied().unwrap_or(0.0),
                            })
                        })
                        .collect()
                }
                _ => Vec::new(),
            };
            let mut data = json!({
                "processes": processes,
                "disks": disks,
                "processGpu": process_gpu,
                "processVram": process_vram,
                "gpuEngines": gpu_engines,
                "receivedTotal": received,
                "sentTotal": sent,
                "cpuClock": clock,
                "cpuCores": cores,
                "memory": memory(),
            });
            if let Some(cpu) = cpu {
                data["cpu"] = json!(cpu);
            }
            data
        }

        fn processes(&mut self, include_scheduling: bool) -> Vec<Value> {
            let now = Instant::now();
            let raw = system_processes(&mut self.buffer);
            let seconds = self.previous_at.map(|time| now.duration_since(time).as_secs_f64()).filter(|value| *value > 0.05);
            let apps = app_pids();
            let mut next = HashMap::with_capacity(raw.len());
            let mut result = Vec::with_capacity(raw.len());
            for process in raw {
                let previous = self.previous.get(&process.pid).filter(|sample| sample.create_time == process.sample.create_time);
                let rate = |now: i64, before: i64| match seconds {
                    Some(seconds) => ((now - before).max(0) as f64 / seconds).max(0.0),
                    None => 0.0,
                };
                let (cpu, read, write, other) = match previous {
                    Some(before) => {
                        // CPU times are in 100 ns units.
                        let busy = rate(process.sample.cpu_time, before.cpu_time) / 10_000_000.0;
                        (
                            (busy * 100.0 / self.cores as f64).clamp(0.0, 100.0),
                            rate(process.sample.read, before.read),
                            rate(process.sample.write, before.write),
                            rate(process.sample.other, before.other),
                        )
                    }
                    None => (0.0, 0.0, 0.0, 0.0),
                };
                next.insert(process.pid, process.sample);
                let mut value = json!({
                    "pid": process.pid,
                    "parentPid": process.parent,
                    "name": process.name,
                    "cpu": (cpu * 10.0).round() / 10.0,
                    "memory": process.private,
                    "read": read,
                    "write": write,
                    "networkWeight": other,
                    "threads": process.threads,
                    "handles": process.handles,
                    "isApp": apps.contains(&process.pid),
                });
                if include_scheduling {
                    let (priority, affinity) = scheduling(process.pid);
                    if let Some(priority) = priority {
                        value["priority"] = json!(priority);
                    }
                    if let Some(affinity) = affinity {
                        value["affinityMask"] = json!(affinity);
                    }
                }
                result.push(value);
            }
            self.previous = next;
            self.previous_at = Some(now);
            result
        }
    }
}

/// `Apply-SchedulingPolicies`: re-applies saved affinity masks and priority classes
/// (keyed by lower-case executable path) to running processes.
#[cfg(windows)]
pub fn apply_scheduling(affinity: &std::collections::HashMap<String, u64>, priority: &std::collections::HashMap<String, String>) {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetPriorityClass, GetProcessAffinityMask, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION,
        SetPriorityClass, SetProcessAffinityMask,
    };
    if affinity.is_empty() && priority.is_empty() {
        return;
    }
    let mut pids = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                if entry.th32ProcessID > 0 {
                    pids.push(entry.th32ProcessID);
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }
    for pid in pids {
        let Some(path) = crate::platform::process_image_path(pid).map(|path| path.to_lowercase()) else { continue };
        let mask = affinity.get(&path).copied();
        let class = priority.get(&path).and_then(|name| match name.as_str() {
            "Idle" => Some(0x40u32),
            "BelowNormal" => Some(0x4000),
            "Normal" => Some(0x20),
            "AboveNormal" => Some(0x8000),
            "High" => Some(0x80),
            "RealTime" => Some(0x100),
            _ => None,
        });
        if mask.is_none() && class.is_none() {
            continue;
        }
        unsafe {
            let handle = OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                continue;
            }
            if let Some(mask) = mask {
                let (mut current, mut system) = (0usize, 0usize);
                if GetProcessAffinityMask(handle, &mut current, &mut system) != 0 && current as u64 != mask {
                    SetProcessAffinityMask(handle, mask as usize);
                }
            }
            if let Some(class) = class
                && GetPriorityClass(handle) != class
            {
                SetPriorityClass(handle, class);
            }
            CloseHandle(handle);
        }
    }
}

#[cfg(not(windows))]
pub fn apply_scheduling(_affinity: &std::collections::HashMap<String, u64>, _priority: &std::collections::HashMap<String, String>) {}

#[cfg(not(windows))]
mod imp {
    use super::Request;
    use serde_json::{Value, json};
    pub fn process_list() -> Vec<(u32, u32, String)> {
        Vec::new()
    }
    pub fn window_pids() -> std::collections::HashSet<u32> {
        Default::default()
    }
    pub struct Collector;
    impl Collector {
        pub fn new() -> Self {
            Self
        }
        pub fn collect(&mut self, _request: &Request) -> Value {
            json!({ "processes": [], "disks": [], "processGpu": [], "gpuEngines": [], "receivedTotal": 0, "sentTotal": 0, "cpuClock": 0, "cpuCores": [], "memory": {} })
        }
    }
}

pub use imp::{Collector, process_list, window_pids};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_vram_per_process_over_adapters() {
        let instances = vec![
            ("pid_42_luid_0x00000000_0x0000D1A2_phys_0".to_owned(), 1_000.0),
            ("pid_42_luid_0x00000000_0x0000E3B4_phys_0".to_owned(), 500.0),
            ("pid_7_luid_0x00000000_0x0000D1A2_phys_0".to_owned(), 0.0),
            ("_Total".to_owned(), 9_999.0),
        ];
        let vram = vram_by_pid(&instances);
        assert_eq!(vram.as_array().unwrap().len(), 1);
        assert_eq!(vram[0]["pid"], 42);
        assert_eq!(vram[0]["vram"], 1_500.0);
    }

    #[test]
    fn live_clock_scales_the_base_clock() {
        assert_eq!(live_clock(3000.0, 160.0), 4800.0);
        assert_eq!(live_clock(3000.0, 0.0), 3000.0);
        assert_eq!(live_clock(0.0, 120.0), 0.0);
    }

    #[test]
    fn parses_gpu_engine_instances() {
        assert_eq!(
            parse_gpu_engine_instance("pid_1234_luid_0x00000000_0x0000D1A2_phys_0_eng_3_engtype_VideoDecode"),
            Some((1234, 0, "VideoDecode".into()))
        );
        assert_eq!(parse_gpu_engine_instance("luid_0x0_phys_0"), None);
    }

    #[test]
    fn groups_gpu_engines_like_the_worker() {
        let (usage, adapters) = gpu_from_engines(&[
            ("pid_10_luid_0x0_0x1_phys_0_eng_0_engtype_3D".into(), 30.0),
            ("pid_10_luid_0x0_0x1_phys_0_eng_1_engtype_Copy".into(), 5.0),
            ("pid_20_luid_0x0_0x1_phys_0_eng_0_engtype_3D".into(), 20.0),
        ]);
        assert_eq!(usage[0]["pid"], 10);
        assert_eq!(usage[0]["gpu"], 30.0);
        assert_eq!(adapters[0]["index"], 0);
        assert_eq!(adapters[0]["utilization"], 50.0);
        assert_eq!(adapters[0]["engines"][0]["name"], "3D");
        assert_eq!(adapters[0]["engines"][0]["value"], 50.0);
    }
}
