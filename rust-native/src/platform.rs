//! Windows integration: folders, single instance, shell helpers and small Win32 queries.

use std::path::{Path, PathBuf};
use std::process::Command;

pub const APP_NAME: &str = "SiR Task Manager";
const INSTANCE_MUTEX: &str = "Local\\SiR.TaskManager.Instance";
const SHOW_EVENT: &str = "Local\\SiR.TaskManager.Show";
const QUIT_EVENT: &str = "Local\\SiR.TaskManager.Quit";

/// Files kept by the Electron build, copied once so settings, policies and icon
/// choices carry over to the native app.
const MIGRATED_FILES: &[&str] = &[
    "ui-settings.json",
    "behavior.json",
    "network-policies.json",
    "network-engine-policies.tsv",
    "process-affinity.json",
    "process-priority.json",
    "process-icon-overrides.json",
    "process-icon-cache.json",
];

/// `SIR_TASK_MANAGER_USER_DATA` points a side-by-side test copy at its own
/// settings folder and instance names, so it can run beside the installed app.
pub fn test_profile_dir() -> Option<PathBuf> {
    std::env::var_os("SIR_TASK_MANAGER_USER_DATA").filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// `%APPDATA%\SiR Task Manager`.
pub fn config_dir() -> PathBuf {
    if let Some(dir) = test_profile_dir() {
        return dir;
    }
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_NAME)
}

/// Earlier builds were called Pulse: the packaged Electron app kept its data in
/// `%APPDATA%\Pulse` and the development build in `%APPDATA%\pulse-task-manager`.
/// When this app has no settings yet, copy the newest of those across once.
pub fn migrate_development_profile() {
    if test_profile_dir().is_some() {
        return;
    }
    let target = config_dir();
    if target.join("ui-settings.json").is_file() {
        return;
    }
    let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) else {
        return;
    };
    let Some(source) = ["Pulse", "pulse-task-manager"]
        .iter()
        .map(|name| appdata.join(name))
        .find(|folder| folder.join("ui-settings.json").is_file())
    else {
        return;
    };
    let _ = std::fs::create_dir_all(&target);
    for name in MIGRATED_FILES {
        let from = source.join(name);
        if from.is_file() && !target.join(name).exists() {
            let _ = std::fs::copy(&from, target.join(name));
        }
    }
    for folder in ["process-icon-cache", "process-icon-overrides"] {
        let from = source.join(folder);
        let to = target.join(folder);
        if let Ok(entries) = std::fs::read_dir(&from) {
            let _ = std::fs::create_dir_all(&to);
            for entry in entries.flatten() {
                let destination = to.join(entry.file_name());
                if !destination.exists() {
                    let _ = std::fs::copy(entry.path(), destination);
                }
            }
        }
    }
}

pub fn executable_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("sir-task-manager.exe"))
}

pub fn executable_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(PathBuf::from))
}

/// `app.isPackaged`: release builds count as installed; debug builds behave like `npm start`.
pub fn is_packaged() -> bool {
    !cfg!(debug_assertions)
}

pub fn current_pid() -> u32 {
    std::process::id()
}

/// `path.resolve(value)` for Windows paths: absolute, normalised separators.
pub fn resolve_path(value: &str) -> String {
    let path = Path::new(value);
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|dir| dir.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let mut parts: Vec<String> = Vec::new();
    let text = absolute.to_string_lossy().replace('/', "\\");
    let (prefix, rest) = if let Some(rest) = text.strip_prefix("\\\\") {
        ("\\\\".to_owned(), rest.to_owned())
    } else {
        (String::new(), text.clone())
    };
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.len() > 1 {
                    parts.pop();
                }
            }
            other => parts.push(other.to_owned()),
        }
    }
    let joined = parts.join("\\");
    if prefix.is_empty() && joined.len() == 2 && joined.ends_with(':') {
        format!("{joined}\\")
    } else {
        format!("{prefix}{joined}")
    }
}

pub fn file_name(value: &str) -> String {
    value
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(value)
        .to_owned()
}

/// A command whose console window stays hidden (`windowsHide: true`).
pub fn hidden_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// `child_process.spawn(value, { shell: true, detached: true })`.
pub fn spawn_shell_detached(value: &str) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        Command::new("cmd.exe")
            .raw_arg(format!("/d /s /c \"{value}\""))
            .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
    }
    #[cfg(not(windows))]
    {
        Command::new("sh").arg("-c").arg(value).spawn().map(|_| ())
    }
}

/// Starts a hidden background process that outlives this one: it breaks away from a
/// Task Scheduler job where Windows allows it.
pub fn spawn_background(program: &Path, args: &[&std::ffi::OsStr]) -> std::io::Result<()> {
    let start = |flags: u32| {
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(flags);
        }
        #[cfg(not(windows))]
        let _ = flags;
        command.spawn().map(|_| ())
    };
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    start(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB).or_else(|_| start(CREATE_NO_WINDOW))
}

pub fn spawn_detached(program: &Path) -> std::io::Result<()> {
    Command::new(program)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
}

/// `shell.showItemInFolder(path)`.
pub fn show_item_in_folder(path: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{path}\""))
            .spawn();
    }
    #[cfg(not(windows))]
    let _ = path;
}

/// `shell.openExternal(url)`.
pub fn open_external(target: &str) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let operation = wide("open");
        let file = wide(target);
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
    #[cfg(not(windows))]
    let _ = target;
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// `encodeURIComponent`.
pub fn encode_uri_component(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => out.push(byte as char),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Total and available physical memory in bytes (`os.totalmem()`, `os.freemem()`).
pub fn memory_status() -> (f64, f64) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::SystemInformation::{
            GlobalMemoryStatusEx, MEMORYSTATUSEX,
        };
        let mut status: MEMORYSTATUSEX = std::mem::zeroed();
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut status) != 0 {
            return (status.ullTotalPhys as f64, status.ullAvailPhys as f64);
        }
        (0.0, 0.0)
    }
    #[cfg(not(windows))]
    {
        (16.0 * 1024.0 * 1024.0 * 1024.0, 8.0 * 1024.0 * 1024.0 * 1024.0)
    }
}

/// `os.uptime()` in seconds.
pub fn uptime_seconds() -> f64 {
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::SystemInformation::GetTickCount64() as f64 / 1000.0
    }
    #[cfg(not(windows))]
    {
        0.0
    }
}

/// `os.cpus().length`.
pub fn logical_processors() -> usize {
    std::thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(1)
}

/// Idle and total CPU time across all processors, for the CPU-time fallback.
pub fn system_cpu_times() -> Option<(u64, u64)> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::GetSystemTimes;
        let mut idle: FILETIME = std::mem::zeroed();
        let mut kernel: FILETIME = std::mem::zeroed();
        let mut user: FILETIME = std::mem::zeroed();
        if GetSystemTimes(&mut idle, &mut kernel, &mut user) == 0 {
            return None;
        }
        let value = |time: FILETIME| ((time.dwHighDateTime as u64) << 32) | time.dwLowDateTime as u64;
        Some((value(idle), value(kernel) + value(user)))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Full executable path of a running process (`QueryFullProcessImageNameW`).
pub fn process_image_path(pid: u32) -> Option<String> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        };
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buffer = vec![0u16; 32768];
        let mut size = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buffer.as_mut_ptr(), &mut size);
        CloseHandle(handle);
        (ok != 0 && size > 0).then(|| String::from_utf16_lossy(&buffer[..size as usize]))
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        None
    }
}

// ---------------------------------------------------------------------------
// Local time formatting (en-US, as Chromium formats it for `toLocale*String`)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
pub struct LocalTime {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

pub fn local_now() -> LocalTime {
    #[cfg(windows)]
    unsafe {
        let mut time: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut time);
        LocalTime {
            year: time.wYear,
            month: time.wMonth,
            day: time.wDay,
            hour: time.wHour,
            minute: time.wMinute,
            second: time.wSecond,
        }
    }
    #[cfg(not(windows))]
    {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_secs())
            .unwrap_or(0);
        LocalTime {
            year: 1970,
            month: 1,
            day: 1,
            hour: ((seconds / 3600) % 24) as u16,
            minute: ((seconds / 60) % 60) as u16,
            second: (seconds % 60) as u16,
        }
    }
}

impl LocalTime {
    fn twelve_hour(&self) -> (u16, &'static str) {
        let suffix = if self.hour >= 12 { "PM" } else { "AM" };
        let hour = match self.hour % 12 {
            0 => 12,
            other => other,
        };
        (hour, suffix)
    }

    /// `toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' })`.
    pub fn time_two_digit(&self) -> String {
        let (hour, suffix) = self.twelve_hour();
        format!("{hour:02}:{:02}:{:02} {suffix}", self.minute, self.second)
    }

    /// `toLocaleTimeString()`.
    pub fn time(&self) -> String {
        let (hour, suffix) = self.twelve_hour();
        format!("{hour}:{:02}:{:02} {suffix}", self.minute, self.second)
    }

    /// `toLocaleString()`.
    pub fn date_time(&self) -> String {
        format!("{}/{}/{}, {}", self.month, self.day, self.year, self.time())
    }

    /// Parses the local part of a .NET round-trip (`'o'`) timestamp.
    pub fn parse_round_trip(value: &str) -> Option<Self> {
        let date = value.get(0..10)?;
        let time = value.get(11..19)?;
        let mut date_parts = date.split('-').map(|part| part.parse::<u16>().ok());
        let mut time_parts = time.split(':').map(|part| part.parse::<u16>().ok());
        Some(Self {
            year: date_parts.next()??,
            month: date_parts.next()??,
            day: date_parts.next()??,
            hour: time_parts.next()??,
            minute: time_parts.next()??,
            second: time_parts.next()??,
        })
    }
}

/// A string value from `HKEY_LOCAL_MACHINE` (64-bit view) or, failing that,
/// `HKEY_CURRENT_USER`, e.g. an installer's `InstallDir`.
pub fn registry_string(subkey: &str, value: &str) -> Option<String> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Registry::{
            HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY, RegGetValueW,
        };
        let subkey = wide(subkey);
        let value = wide(value);
        for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
            let mut buffer = vec![0u16; 1024];
            let mut size = (buffer.len() * 2) as u32;
            let status = RegGetValueW(
                root,
                subkey.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
                std::ptr::null_mut(),
                buffer.as_mut_ptr() as *mut _,
                &mut size,
            );
            if status == 0 {
                let length = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
                let text = String::from_utf16_lossy(&buffer[..length]);
                if !text.trim().is_empty() {
                    return Some(text);
                }
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        let _ = (subkey, value);
        None
    }
}

// ---------------------------------------------------------------------------
// Start with Windows (`app.setLoginItemSettings`)
// ---------------------------------------------------------------------------

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

pub fn set_login_item(enabled: bool, start_minimized: bool) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
            RegOpenKeyExW, RegSetValueExW,
        };
        let mut key: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), 0, KEY_SET_VALUE, &mut key) != 0 {
            return;
        }
        let name = wide(APP_NAME);
        if enabled {
            let mut command = format!("\"{}\"", executable_path().display());
            if start_minimized {
                command.push_str(" --start-minimized");
            }
            let data = wide(&command);
            RegSetValueExW(
                key,
                name.as_ptr(),
                0,
                REG_SZ,
                data.as_ptr() as *const u8,
                (data.len() * 2) as u32,
            );
        } else {
            RegDeleteValueW(key, name.as_ptr());
        }
        RegCloseKey(key);
    }
    #[cfg(not(windows))]
    let _ = (enabled, start_minimized);
}

// ---------------------------------------------------------------------------
// Single instance (`app.requestSingleInstanceLock`)
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod imp {
    use super::*;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0},
        System::Threading::{
            CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, SetEvent,
            WaitForSingleObject,
        },
    };

    fn name(text: &str) -> Vec<u16> {
        // Debug builds use their own names so they can run beside an installed copy.
        if super::test_profile_dir().is_some() {
            wide(&format!("{text}.Test"))
        } else if cfg!(debug_assertions) {
            wide(&format!("{text}.Dev"))
        } else {
            wide(text)
        }
    }

    pub struct InstanceGuard {
        mutex: HANDLE,
        show: HANDLE,
        quit: HANDLE,
    }

    unsafe impl Send for InstanceGuard {}
    unsafe impl Sync for InstanceGuard {}

    impl InstanceGuard {
        pub fn acquire() -> Option<Self> {
            unsafe {
                let mutex = CreateMutexW(std::ptr::null(), 0, name(INSTANCE_MUTEX).as_ptr());
                if mutex.is_null() {
                    return None;
                }
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    CloseHandle(mutex);
                    return None;
                }
                let show = CreateEventW(std::ptr::null(), 0, 0, name(SHOW_EVENT).as_ptr());
                let quit = CreateEventW(std::ptr::null(), 0, 0, name(QUIT_EVENT).as_ptr());
                Some(Self { mutex, show, quit })
            }
        }

        pub fn show_requested(&self) -> bool {
            !self.show.is_null() && unsafe { WaitForSingleObject(self.show, 0) } == WAIT_OBJECT_0
        }

        /// True once the installer (`--sir-quit`) asked this copy to exit.
        pub fn quit_requested(&self) -> bool {
            !self.quit.is_null() && unsafe { WaitForSingleObject(self.quit, 0) } == WAIT_OBJECT_0
        }

        /// Blocks until a second instance asks this one to show itself.
        pub fn wait_for_show(&self, timeout_ms: u32) -> bool {
            !self.show.is_null()
                && unsafe { WaitForSingleObject(self.show, timeout_ms) } == WAIT_OBJECT_0
        }
    }

    impl Drop for InstanceGuard {
        fn drop(&mut self) {
            unsafe {
                for handle in [self.show, self.quit, self.mutex] {
                    if !handle.is_null() {
                        CloseHandle(handle);
                    }
                }
            }
        }
    }

    pub fn signal_existing_show() -> bool {
        signal(SHOW_EVENT)
    }

    pub fn signal_existing_quit() -> bool {
        signal(QUIT_EVENT)
    }

    fn signal(event: &str) -> bool {
        unsafe {
            let handle = OpenEventW(EVENT_MODIFY_STATE, 0, name(event).as_ptr());
            if handle.is_null() {
                return false;
            }
            let ok = SetEvent(handle) != 0;
            CloseHandle(handle);
            ok
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub struct InstanceGuard;
    impl InstanceGuard {
        pub fn acquire() -> Option<Self> {
            Some(Self)
        }
        pub fn show_requested(&self) -> bool {
            false
        }
        pub fn wait_for_show(&self, timeout_ms: u32) -> bool {
            std::thread::sleep(std::time::Duration::from_millis(timeout_ms as u64));
            false
        }
        pub fn quit_requested(&self) -> bool {
            false
        }
    }
    pub fn signal_existing_show() -> bool {
        false
    }
    pub fn signal_existing_quit() -> bool {
        false
    }
}

pub use imp::{InstanceGuard, signal_existing_quit, signal_existing_show};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_like_javascript() {
        assert_eq!(encode_uri_component("chrome Windows process"), "chrome%20Windows%20process");
        assert_eq!(encode_uri_component("a&b"), "a%26b");
    }

    #[test]
    fn parses_round_trip_time() {
        let time = LocalTime::parse_round_trip("2026-12-17T14:05:09.1234567+01:00").unwrap();
        assert_eq!(time.date_time(), "12/17/2026, 2:05:09 PM");
        assert_eq!(time.time_two_digit(), "02:05:09 PM");
    }
}
