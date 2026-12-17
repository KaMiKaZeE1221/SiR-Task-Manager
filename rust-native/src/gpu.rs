//! GPU memory, power and clocks without SiR System Monitor.
//!
//! - Every adapter (any vendor): names, LUIDs and dedicated VRAM size from the
//!   Windows display kernel (`D3DKMT*`), and dedicated VRAM in use from the
//!   `GPU Adapter Memory` performance counters, the same source Task Manager uses.
//! - NVIDIA: power draw, core and memory clocks (and exact VRAM) from NVML, which
//!   ships with the NVIDIA driver.
//! - Other vendors: power and clocks come from LibreHardwareMonitor when SiR System
//!   Monitor is installed, as Pulse did.

use crate::model::GpuMetric;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Adapter {
    pub name: String,
    /// `luid_0x{high:08X}_0x{low:08X}`, the prefix of its performance-counter instances.
    pub luid: String,
    pub dedicated_total: f64,
}

/// Sums `Dedicated Usage` per LUID from counter instances such as
/// `luid_0x00000000_0x0000D1A2_phys_0`.
pub fn usage_by_luid(instances: &[(String, f64)]) -> std::collections::HashMap<String, f64> {
    let mut usage = std::collections::HashMap::new();
    for (name, value) in instances {
        let lower = name.to_ascii_lowercase();
        let Some(end) = lower.find("_phys") else { continue };
        *usage.entry(lower[..end].to_owned()).or_insert(0.0) += value.max(0.0);
    }
    usage
}

fn same_gpu(a: &str, b: &str) -> bool {
    let a = a.trim().to_lowercase();
    let b = b.trim().to_lowercase();
    !a.is_empty() && !b.is_empty() && (a.contains(&b) || b.contains(&a))
}

/// Merges the native readings into one metric per adapter. `sensors` are the
/// LibreHardwareMonitor readings, used only where NVML has nothing.
pub fn merge(
    adapters: &[Adapter],
    usage: &std::collections::HashMap<String, f64>,
    nvidia: &[GpuMetric],
    sensors: &[GpuMetric],
) -> Vec<GpuMetric> {
    let mut result: Vec<GpuMetric> = Vec::new();
    for adapter in adapters {
        // Software adapters (Microsoft Basic Render Driver) have no dedicated VRAM.
        if adapter.dedicated_total <= 0.0 {
            continue;
        }
        let mut metric = GpuMetric { name: adapter.name.clone(), total: adapter.dedicated_total, has_total: true, ..Default::default() };
        if let Some(used) = usage.get(&adapter.luid.to_ascii_lowercase()) {
            metric.used = *used;
        }
        if let Some(nv) = nvidia.iter().find(|nv| same_gpu(&nv.name, &adapter.name)) {
            if nv.total > 0.0 {
                metric.total = nv.total;
                metric.used = nv.used;
            }
            metric.power = nv.power;
            metric.core_clock = nv.core_clock;
            metric.memory_clock = nv.memory_clock;
        } else if let Some(sensor) = sensors.iter().find(|sensor| same_gpu(&sensor.name, &adapter.name)) {
            metric.power = sensor.power;
            metric.core_clock = sensor.core_clock;
            metric.memory_clock = sensor.memory_clock;
            metric.engines = sensor.engines.clone();
            if metric.used <= 0.0 && sensor.used > 0.0 {
                metric.used = sensor.used;
            }
        }
        metric.free = (metric.total - metric.used).max(0.0);
        result.push(metric);
    }
    // Keep sensor-only GPUs (for example when the display kernel query failed).
    for sensor in sensors.iter().chain(nvidia) {
        if !result.iter().any(|metric| same_gpu(&metric.name, &sensor.name)) {
            result.push(sensor.clone());
        }
    }
    result
}

#[cfg(windows)]
mod imp {
    use super::Adapter;
    use crate::model::GpuMetric;
    use std::sync::{Mutex, OnceLock};
    use windows_sys::Wdk::Graphics::Direct3D::{
        D3DKMT_ADAPTERINFO, D3DKMT_ADAPTERREGISTRYINFO, D3DKMT_CLOSEADAPTER, D3DKMT_ENUMADAPTERS2,
        D3DKMT_QUERYADAPTERINFO, D3DKMT_SEGMENTSIZEINFO, D3DKMTCloseAdapter, D3DKMTEnumAdapters2,
        D3DKMTQueryAdapterInfo, KMTQAITYPE_ADAPTERREGISTRYINFO, KMTQAITYPE_GETSEGMENTSIZE,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows_sys::Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_LARGE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW,
        PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    fn from_wide(buffer: &[u16]) -> String {
        let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        String::from_utf16_lossy(&buffer[..end]).trim().to_owned()
    }

    unsafe fn query<T: Default>(adapter: u32, kind: i32) -> Option<T> {
        let mut data = T::default();
        let mut request = D3DKMT_QUERYADAPTERINFO {
            hAdapter: adapter,
            Type: kind,
            pPrivateDriverData: &mut data as *mut T as *mut _,
            PrivateDriverDataSize: std::mem::size_of::<T>() as u32,
        };
        (unsafe { D3DKMTQueryAdapterInfo(&mut request) } == 0).then_some(data)
    }

    pub fn adapters() -> Vec<Adapter> {
        unsafe {
            let mut enumerate = D3DKMT_ENUMADAPTERS2::default();
            if D3DKMTEnumAdapters2(&mut enumerate) != 0 || enumerate.NumAdapters == 0 {
                return Vec::new();
            }
            let mut list = vec![D3DKMT_ADAPTERINFO::default(); enumerate.NumAdapters as usize];
            enumerate.pAdapters = list.as_mut_ptr();
            if D3DKMTEnumAdapters2(&mut enumerate) != 0 {
                return Vec::new();
            }
            list.truncate(enumerate.NumAdapters as usize);
            let mut result = Vec::new();
            for info in &list {
                let name = query::<D3DKMT_ADAPTERREGISTRYINFO>(info.hAdapter, KMTQAITYPE_ADAPTERREGISTRYINFO)
                    .map(|registry| from_wide(&registry.AdapterString))
                    .unwrap_or_default();
                let total = query::<D3DKMT_SEGMENTSIZEINFO>(info.hAdapter, KMTQAITYPE_GETSEGMENTSIZE)
                    .map(|size| size.DedicatedVideoMemorySize as f64)
                    .unwrap_or(0.0);
                let close = D3DKMT_CLOSEADAPTER { hAdapter: info.hAdapter };
                D3DKMTCloseAdapter(&close);
                let luid = format!("luid_0x{:08x}_0x{:08x}", info.AdapterLuid.HighPart as u32, info.AdapterLuid.LowPart);
                // One physical GPU can be listed more than once (render and display nodes).
                if !name.is_empty() && !result.iter().any(|adapter: &Adapter| adapter.luid == luid) {
                    result.push(Adapter { name, luid, dedicated_total: total });
                }
            }
            result
        }
    }

    /// `\GPU Adapter Memory(*)\Dedicated Usage` instances, in bytes.
    pub fn dedicated_usage() -> Vec<(String, f64)> {
        unsafe {
            let mut query: PDH_HQUERY = std::ptr::null_mut();
            if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 {
                return Vec::new();
            }
            let mut counter: PDH_HCOUNTER = std::ptr::null_mut();
            let path = wide(r"\GPU Adapter Memory(*)\Dedicated Usage");
            let mut result = Vec::new();
            if PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) == 0 && PdhCollectQueryData(query) == 0 {
                let mut size = 0u32;
                let mut count = 0u32;
                if PdhGetFormattedCounterArrayW(counter, PDH_FMT_LARGE, &mut size, &mut count, std::ptr::null_mut()) == PDH_MORE_DATA {
                    // The buffer holds the items followed by their names.
                    let words = (size as usize).div_ceil(std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>()) + 1;
                    let mut buffer = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); words];
                    if PdhGetFormattedCounterArrayW(counter, PDH_FMT_LARGE, &mut size, &mut count, buffer.as_mut_ptr()) == 0 {
                        for item in buffer.iter().take(count as usize) {
                            if item.FmtValue.CStatus != 0 || item.szName.is_null() {
                                continue;
                            }
                            let mut length = 0;
                            while *item.szName.add(length) != 0 {
                                length += 1;
                            }
                            let name = String::from_utf16_lossy(std::slice::from_raw_parts(item.szName, length));
                            result.push((name, item.FmtValue.Anonymous.largeValue as f64));
                        }
                    }
                }
            }
            PdhCloseQuery(query);
            result
        }
    }

    // NVML ---------------------------------------------------------------------

    type Device = *mut core::ffi::c_void;

    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        total: u64,
        free: u64,
        used: u64,
    }

    struct Nvml {
        device_count: unsafe extern "C" fn(*mut u32) -> i32,
        handle_by_index: unsafe extern "C" fn(u32, *mut Device) -> i32,
        name: unsafe extern "C" fn(Device, *mut u8, u32) -> i32,
        power: unsafe extern "C" fn(Device, *mut u32) -> i32,
        clock: unsafe extern "C" fn(Device, u32, *mut u32) -> i32,
        memory: unsafe extern "C" fn(Device, *mut Memory) -> i32,
    }

    unsafe impl Send for Nvml {}

    fn nvml() -> &'static Mutex<Option<Nvml>> {
        static NVML: OnceLock<Mutex<Option<Nvml>>> = OnceLock::new();
        NVML.get_or_init(|| Mutex::new(unsafe { load_nvml() }))
    }

    unsafe fn load_nvml() -> Option<Nvml> {
        unsafe {
            // nvml.dll is installed into System32 by the NVIDIA driver.
            let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
            let candidates = [
                format!(r"{system}\System32\nvml.dll"),
                r"C:\Program Files\NVIDIA Corporation\NVSMI\nvml.dll".to_owned(),
            ];
            let module = candidates.iter().map(|path| LoadLibraryW(wide(path).as_ptr())).find(|module| !module.is_null())?;
            macro_rules! symbol {
                ($name:literal) => {
                    std::mem::transmute(GetProcAddress(module, concat!($name, "\0").as_ptr())?)
                };
            }
            let init: unsafe extern "C" fn() -> i32 = symbol!("nvmlInit_v2");
            if init() != 0 {
                return None;
            }
            Some(Nvml {
                device_count: symbol!("nvmlDeviceGetCount_v2"),
                handle_by_index: symbol!("nvmlDeviceGetHandleByIndex_v2"),
                name: symbol!("nvmlDeviceGetName"),
                power: symbol!("nvmlDeviceGetPowerUsage"),
                clock: symbol!("nvmlDeviceGetClockInfo"),
                memory: symbol!("nvmlDeviceGetMemoryInfo"),
            })
        }
    }

    pub fn nvidia() -> Vec<GpuMetric> {
        let guard = nvml().lock().unwrap_or_else(|error| error.into_inner());
        let Some(nvml) = guard.as_ref() else { return Vec::new() };
        let mut result = Vec::new();
        unsafe {
            let mut count = 0u32;
            if (nvml.device_count)(&mut count) != 0 {
                return result;
            }
            for index in 0..count {
                let mut device: Device = std::ptr::null_mut();
                if (nvml.handle_by_index)(index, &mut device) != 0 {
                    continue;
                }
                let mut name = [0u8; 96];
                if (nvml.name)(device, name.as_mut_ptr(), name.len() as u32) != 0 {
                    continue;
                }
                let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
                let mut metric = GpuMetric { name: String::from_utf8_lossy(&name[..end]).into_owned(), has_total: true, ..Default::default() };
                let mut milliwatts = 0u32;
                if (nvml.power)(device, &mut milliwatts) == 0 {
                    metric.power = milliwatts as f64 / 1000.0;
                }
                // NVML_CLOCK_GRAPHICS = 0, NVML_CLOCK_MEM = 2.
                let mut megahertz = 0u32;
                if (nvml.clock)(device, 0, &mut megahertz) == 0 {
                    metric.core_clock = megahertz as f64;
                }
                if (nvml.clock)(device, 2, &mut megahertz) == 0 {
                    metric.memory_clock = megahertz as f64;
                }
                let mut memory = Memory::default();
                if (nvml.memory)(device, &mut memory) == 0 {
                    metric.total = memory.total as f64;
                    metric.used = memory.used as f64;
                    metric.free = memory.free as f64;
                }
                result.push(metric);
            }
        }
        result
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Adapter;
    use crate::model::GpuMetric;
    pub fn adapters() -> Vec<Adapter> {
        Vec::new()
    }
    pub fn dedicated_usage() -> Vec<(String, f64)> {
        Vec::new()
    }
    pub fn nvidia() -> Vec<GpuMetric> {
        Vec::new()
    }
}

pub use imp::{adapters, dedicated_usage, nvidia};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_usage_per_luid() {
        let usage = usage_by_luid(&[
            ("luid_0x00000000_0x0000D1A2_phys_0".into(), 100.0),
            ("luid_0x00000000_0x0000d1a2_phys_1".into(), 50.0),
            ("luid_0x00000000_0x0000E000_phys_0".into(), 7.0),
        ]);
        assert_eq!(usage["luid_0x00000000_0x0000d1a2"], 150.0);
        assert_eq!(usage["luid_0x00000000_0x0000e000"], 7.0);
    }

    #[test]
    fn nvml_fills_power_and_skips_software_adapters() {
        let adapters = vec![
            Adapter { name: "NVIDIA GeForce RTX 4080".into(), luid: "luid_0x00000000_0x0000d1a2".into(), dedicated_total: 16.0e9 },
            Adapter { name: "Microsoft Basic Render Driver".into(), luid: "luid_0x00000000_0x00001111".into(), dedicated_total: 0.0 },
        ];
        let usage = usage_by_luid(&[("luid_0x00000000_0x0000D1A2_phys_0".into(), 4.0e9)]);
        let nvidia = vec![GpuMetric { name: "NVIDIA GeForce RTX 4080".into(), power: 61.5, core_clock: 2505.0, ..Default::default() }];
        let merged = merge(&adapters, &usage, &nvidia, &[]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].used, 4.0e9);
        assert_eq!(merged[0].free, 12.0e9);
        assert_eq!(merged[0].power, 61.5);
        assert_eq!(merged[0].core_clock, 2505.0);
    }
}
