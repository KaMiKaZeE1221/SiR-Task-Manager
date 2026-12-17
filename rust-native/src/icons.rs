//! Application icons: window icons, executable icons, packaged-app logos, the
//! on-disk icon cache and custom overrides. Ports the `icons:*` and
//! `process:icon-*` handlers of the Electron main process using Win32 directly.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use image::{RgbaImage, imageops::FilterType};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::model::{num, text};
use crate::platform;

pub type Icon = RgbaImage;

const OVERRIDE_MAX: u32 = 256;
const CACHE_MAX_AGE_MS: f64 = 90.0 * 24.0 * 60.0 * 60.0 * 1000.0;
const CACHE_MAX_ENTRIES: usize = 512;
const CACHE_MAX_BYTES: u64 = 32 * 1024 * 1024;

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_millis() as f64)
        .unwrap_or(0.0)
}

fn sha_prefix(value: &str, length: usize) -> String {
    Sha256::digest(value.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()[..length]
        .to_owned()
}

pub fn fingerprint(image: &Icon) -> String {
    let normalized = image::imageops::resize(image, 32, 32, FilterType::Triangle);
    Sha256::digest(normalized.as_raw())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn pulse_mark() -> Icon {
    static MARK: OnceLock<Icon> = OnceLock::new();
    MARK.get_or_init(|| {
        image::load_from_memory(include_bytes!("../assets/pulse-mark.png"))
            .map(|image| image.to_rgba8())
            .unwrap_or_else(|_| RgbaImage::new(1, 1))
    })
    .clone()
}

fn limit_size(image: Icon, max: u32) -> Icon {
    let largest = image.width().max(image.height());
    if largest == 0 || largest <= max {
        return image;
    }
    let scale = max as f32 / largest as f32;
    let width = ((image.width() as f32 * scale).round() as u32).max(1);
    let height = ((image.height() as f32 * scale).round() as u32).max(1);
    image::imageops::resize(&image, width, height, FilterType::Lanczos3)
}

fn save_png(image: &Icon, path: &Path) -> bool {
    let temporary = path.with_extension(format!("png.{}.tmp", platform::current_pid()));
    if image.save_with_format(&temporary, image::ImageFormat::Png).is_err() {
        let _ = std::fs::remove_file(&temporary);
        return false;
    }
    let _ = std::fs::remove_file(path);
    std::fs::rename(&temporary, path).is_ok()
}

fn load_image(path: &Path) -> Option<Icon> {
    image::open(path).ok().map(|image| image.to_rgba8()).filter(|image| image.width() > 0)
}

fn is_image_file(path: &str) -> bool {
    let lower = path.to_lowercase();
    [".png", ".jpg", ".jpeg", ".bmp", ".webp"].iter().any(|ext| lower.ends_with(ext))
}

// ---------------------------------------------------------------------------
// Win32 icon extraction
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod win {
    use super::Icon;
    use image::RgbaImage;
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits, GetObjectW, HBITMAP,
    };
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows_sys::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, EnumWindows, GW_OWNER, GetIconInfo, GetWindow, GetWindowThreadProcessId, HICON,
        ICONINFO, IsWindowVisible, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
    };

    pub fn init_com() {
        unsafe {
            CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        }
    }

    unsafe fn bitmap_pixels(bitmap: HBITMAP, width: i32, height: i32) -> Option<Vec<u8>> {
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return None;
            }
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut buffer = vec![0u8; (width * height * 4) as usize];
            let lines = GetDIBits(
                dc,
                bitmap,
                0,
                height as u32,
                buffer.as_mut_ptr() as *mut _,
                &mut info,
                DIB_RGB_COLORS,
            );
            DeleteDC(dc);
            (lines != 0).then_some(buffer)
        }
    }

    pub fn hicon_to_image(icon: HICON) -> Option<Icon> {
        if icon.is_null() {
            return None;
        }
        unsafe {
            let mut info: ICONINFO = std::mem::zeroed();
            if GetIconInfo(icon, &mut info) == 0 {
                return None;
            }
            let color = info.hbmColor;
            let mask = info.hbmMask;
            let result = (|| {
                if color.is_null() {
                    return None;
                }
                let mut bitmap: BITMAP = std::mem::zeroed();
                if GetObjectW(color, std::mem::size_of::<BITMAP>() as i32, &mut bitmap as *mut _ as *mut _) == 0 {
                    return None;
                }
                let (width, height) = (bitmap.bmWidth, bitmap.bmHeight);
                if width <= 0 || height <= 0 || width > 1024 || height > 1024 {
                    return None;
                }
                let mut pixels = bitmap_pixels(color, width, height)?;
                let has_alpha = pixels.chunks_exact(4).any(|pixel| pixel[3] != 0);
                if !has_alpha {
                    let mask_pixels = if mask.is_null() { None } else { bitmap_pixels(mask, width, height) };
                    for (index, pixel) in pixels.chunks_exact_mut(4).enumerate() {
                        let transparent = mask_pixels
                            .as_ref()
                            .map(|mask| mask[index * 4] != 0)
                            .unwrap_or(false);
                        pixel[3] = if transparent { 0 } else { 255 };
                    }
                }
                for pixel in pixels.chunks_exact_mut(4) {
                    pixel.swap(0, 2);
                }
                RgbaImage::from_raw(width as u32, height as u32, pixels)
            })();
            if !color.is_null() {
                DeleteObject(color);
            }
            if !mask.is_null() {
                DeleteObject(mask);
            }
            result
        }
    }

    pub fn file_icon(path: &str) -> Option<Icon> {
        unsafe {
            let wide = crate::platform::wide(path);
            let mut info: SHFILEINFOW = std::mem::zeroed();
            let ok = SHGetFileInfoW(
                wide.as_ptr(),
                FILE_ATTRIBUTE_NORMAL,
                &mut info,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            );
            if ok == 0 || info.hIcon.is_null() {
                return None;
            }
            let image = hicon_to_image(info.hIcon);
            DestroyIcon(info.hIcon);
            image
        }
    }

    struct Search {
        pid: u32,
        found: HWND,
    }

    unsafe extern "system" fn find_window(window: HWND, data: LPARAM) -> i32 {
        unsafe {
            let search = &mut *(data as *mut Search);
            let mut pid = 0u32;
            GetWindowThreadProcessId(window, &mut pid);
            if pid == search.pid && IsWindowVisible(window) != 0 && GetWindow(window, GW_OWNER).is_null() {
                search.found = window;
                return 0;
            }
            1
        }
    }

    /// `Process.MainWindowHandle`: the first visible, unowned top-level window.
    pub fn main_window(pid: u32) -> HWND {
        let mut search = Search { pid, found: std::ptr::null_mut() };
        unsafe {
            EnumWindows(Some(find_window), &mut search as *mut Search as LPARAM);
        }
        search.found
    }

    pub fn window_icon(pid: u32) -> Option<Icon> {
        let window = main_window(pid);
        if window.is_null() {
            return None;
        }
        unsafe {
            let mut icon: HICON = std::ptr::null_mut();
            for kind in [0usize, 2, 1] {
                let mut answer: usize = 0;
                SendMessageTimeoutW(window, 0x7F, kind, 0, SMTO_ABORTIFHUNG, 200, &mut answer);
                if answer != 0 {
                    icon = answer as HICON;
                    break;
                }
            }
            #[cfg(target_pointer_width = "64")]
            {
                use windows_sys::Win32::UI::WindowsAndMessaging::GetClassLongPtrW;
                if icon.is_null() {
                    icon = GetClassLongPtrW(window, -14) as HICON;
                }
                if icon.is_null() {
                    icon = GetClassLongPtrW(window, -34) as HICON;
                }
            }
            hicon_to_image(icon)
        }
    }

    pub fn parent_map() -> std::collections::HashMap<u32, u32> {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
        };
        let mut map = std::collections::HashMap::new();
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return map;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snapshot, &mut entry) != 0 {
                loop {
                    map.insert(entry.th32ProcessID, entry.th32ParentProcessID);
                    if Process32NextW(snapshot, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snapshot);
        }
        map
    }
}

#[cfg(not(windows))]
mod win {
    use super::Icon;
    pub fn init_com() {}
    pub fn file_icon(_path: &str) -> Option<Icon> {
        None
    }
    pub fn window_icon(_pid: u32) -> Option<Icon> {
        None
    }
    pub fn parent_map() -> std::collections::HashMap<u32, u32> {
        Default::default()
    }
}

pub use win::init_com;

// ---------------------------------------------------------------------------
// Icon store: cache index and overrides
// ---------------------------------------------------------------------------

pub struct IconStore {
    config_dir: PathBuf,
    cache: Mutex<Option<BTreeMap<String, Value>>>,
    overrides: Mutex<BTreeMap<String, Value>>,
    generic: OnceLock<Option<String>>,
}

pub struct OverrideInfo {
    pub source_path: String,
}

impl IconStore {
    pub fn new(config_dir: &Path) -> Self {
        let overrides = read_json_object(&config_dir.join("process-icon-overrides.json"));
        Self {
            config_dir: config_dir.to_path_buf(),
            cache: Mutex::new(None),
            overrides: Mutex::new(overrides),
            generic: OnceLock::new(),
        }
    }

    fn cache_dir(&self) -> PathBuf {
        self.config_dir.join("process-icon-cache")
    }

    fn override_dir(&self) -> PathBuf {
        self.config_dir.join("process-icon-overrides")
    }

    fn with_cache<R>(&self, apply: impl FnOnce(&mut BTreeMap<String, Value>) -> R) -> R {
        let mut guard = self.cache.lock().unwrap_or_else(|poison| poison.into_inner());
        if guard.is_none() {
            *guard = Some(read_json_object(&self.config_dir.join("process-icon-cache.json")));
            let _ = std::fs::create_dir_all(self.cache_dir());
        }
        apply(guard.as_mut().expect("cache index loaded"))
    }

    pub fn save_cache(&self) {
        let guard = self.cache.lock().unwrap_or_else(|poison| poison.into_inner());
        if let Some(index) = guard.as_ref() {
            write_json_object(&self.config_dir.join("process-icon-cache.json"), index);
        }
    }

    fn save_overrides(&self, overrides: &BTreeMap<String, Value>) {
        write_json_object(&self.config_dir.join("process-icon-overrides.json"), overrides);
    }

    /// Fingerprint of the shell's generic executable icon, used to reject it.
    pub fn generic_fingerprint(&self) -> Option<String> {
        self.generic
            .get_or_init(|| {
                let stub = std::env::temp_dir().join(format!("pulse-generic-icon-{}.exe", platform::current_pid()));
                let _ = std::fs::write(&stub, []);
                let result = win::file_icon(&stub.to_string_lossy()).map(|icon| fingerprint(&icon));
                let _ = std::fs::remove_file(&stub);
                result
            })
            .clone()
    }

    fn is_generic(&self, image: &Icon) -> bool {
        self.generic_fingerprint().is_some_and(|generic| fingerprint(image) == generic)
    }

    // -- overrides ---------------------------------------------------------

    pub fn read_override(&self, file_path: &str) -> Option<(Icon, OverrideInfo)> {
        if file_path.is_empty() {
            return None;
        }
        let target = platform::resolve_path(file_path).to_lowercase();
        let key = sha_prefix(&target, 32);
        let mut overrides = self.overrides.lock().unwrap_or_else(|poison| poison.into_inner());
        let entry = overrides.get(&key)?.clone();
        let file = text(&entry, "file");
        if text(&entry, "targetPath") != target || file.is_empty() {
            return None;
        }
        let stored = self.override_dir().join(platform::file_name(&file));
        match load_image(&stored) {
            Some(image) => {
                let largest = image.width().max(image.height());
                let image = limit_size(image, OVERRIDE_MAX);
                if largest > OVERRIDE_MAX {
                    save_png(&image, &stored);
                }
                Some((image, OverrideInfo { source_path: text(&entry, "sourcePath") }))
            }
            None => {
                overrides.remove(&key);
                self.save_overrides(&overrides);
                None
            }
        }
    }

    pub fn store_override(&self, target_path: &str, source_path: &str, image: Icon) -> Result<Icon, String> {
        let image = limit_size(image, OVERRIDE_MAX);
        let target = platform::resolve_path(target_path).to_lowercase();
        let key = sha_prefix(&target, 32);
        let directory = self.override_dir();
        std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let file = format!("{key}.png");
        if !save_png(&image, &directory.join(&file)) {
            return Err("SiR Task Manager could not save the custom icon.".into());
        }
        let mut overrides = self.overrides.lock().unwrap_or_else(|poison| poison.into_inner());
        overrides.insert(
            key,
            json!({
                "targetPath": target,
                "sourcePath": platform::resolve_path(source_path),
                "file": file,
                "updatedAt": now_ms(),
            }),
        );
        self.save_overrides(&overrides);
        Ok(image)
    }

    pub fn remove_override(&self, target_path: &str) -> bool {
        if target_path.is_empty() {
            return false;
        }
        let key = sha_prefix(&platform::resolve_path(target_path).to_lowercase(), 32);
        let mut overrides = self.overrides.lock().unwrap_or_else(|poison| poison.into_inner());
        let Some(entry) = overrides.remove(&key) else {
            return false;
        };
        let _ = std::fs::remove_file(self.override_dir().join(platform::file_name(&text(&entry, "file"))));
        self.save_overrides(&overrides);
        true
    }

    // -- cache -------------------------------------------------------------

    fn cache_key(path: &str) -> (String, String) {
        let normalized = platform::resolve_path(path).to_lowercase();
        let key = sha_prefix(&normalized, 32);
        (normalized, key)
    }

    fn file_fingerprint(path: &str) -> Option<String> {
        let metadata = std::fs::metadata(path).ok()?;
        let modified = metadata
            .modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_millis();
        Some(format!("{}:{}", metadata.len(), modified))
    }

    fn read_cached(&self, path: &str) -> Option<Icon> {
        let (normalized, key) = Self::cache_key(path);
        let fingerprint = Self::file_fingerprint(path)?;
        let cache_dir = self.cache_dir();
        self.with_cache(|index| {
            let entry = index.get(&key)?.clone();
            let file = text(&entry, "file");
            if text(&entry, "path") != normalized || text(&entry, "fingerprint") != fingerprint {
                let _ = std::fs::remove_file(cache_dir.join(platform::file_name(&file)));
                index.remove(&key);
                return None;
            }
            match load_image(&cache_dir.join(platform::file_name(&file))) {
                Some(image) => {
                    if let Some(Value::Object(map)) = index.get_mut(&key) {
                        map.insert("lastAccess".into(), Value::from(now_ms()));
                    }
                    Some(image)
                }
                None => {
                    let _ = std::fs::remove_file(cache_dir.join(platform::file_name(&file)));
                    index.remove(&key);
                    None
                }
            }
        })
    }

    fn store_cached(&self, path: &str, image: &Icon) {
        let Some(fingerprint) = Self::file_fingerprint(path) else {
            return;
        };
        let (normalized, key) = Self::cache_key(path);
        let file = format!("{key}.png");
        let cache_dir = self.cache_dir();
        let _ = std::fs::create_dir_all(&cache_dir);
        if !save_png(image, &cache_dir.join(&file)) {
            return;
        }
        self.with_cache(|index| {
            index.insert(
                key,
                json!({ "path": normalized, "fingerprint": fingerprint, "file": file, "lastAccess": now_ms() }),
            );
        });
    }

    fn discard_cached(&self, path: &str) {
        let (_, key) = Self::cache_key(path);
        let cache_dir = self.cache_dir();
        self.with_cache(|index| {
            if let Some(entry) = index.remove(&key) {
                let _ = std::fs::remove_file(cache_dir.join(platform::file_name(&text(&entry, "file"))));
            }
        });
    }

    pub fn prune(&self) {
        let cache_dir = self.cache_dir();
        let now = now_ms();
        self.with_cache(|index| {
            let mut entries: Vec<(String, f64, u64, String)> = Vec::new();
            let mut total = 0u64;
            let keys: Vec<String> = index.keys().cloned().collect();
            for key in keys {
                let entry = index[&key].clone();
                let file = platform::file_name(&text(&entry, "file"));
                let Ok(metadata) = std::fs::metadata(cache_dir.join(&file)) else {
                    index.remove(&key);
                    continue;
                };
                let last = num(&entry, "lastAccess");
                if now - last > CACHE_MAX_AGE_MS {
                    let _ = std::fs::remove_file(cache_dir.join(&file));
                    index.remove(&key);
                    continue;
                }
                total += metadata.len();
                entries.push((key, last, metadata.len(), file));
            }
            entries.sort_by(|a, b| a.1.total_cmp(&b.1));
            let mut entries = std::collections::VecDeque::from(entries);
            while entries.len() > CACHE_MAX_ENTRIES || total > CACHE_MAX_BYTES {
                let Some((key, _, size, file)) = entries.pop_front() else { break };
                let _ = std::fs::remove_file(cache_dir.join(file));
                index.remove(&key);
                total = total.saturating_sub(size);
            }
            let referenced: HashSet<String> = index
                .values()
                .map(|entry| platform::file_name(&text(entry, "file")))
                .filter(|name| !name.is_empty())
                .collect();
            if let Ok(listing) = std::fs::read_dir(&cache_dir) {
                for file in listing.flatten() {
                    let name = file.file_name().to_string_lossy().into_owned();
                    if file.file_type().map(|kind| kind.is_file()).unwrap_or(false) && !referenced.contains(&name) {
                        let _ = std::fs::remove_file(file.path());
                    }
                }
            }
        });
        self.save_cache();
    }

    /// `resolveProcessFileIcon`.
    fn resolve_file_icon(&self, file_path: &str) -> Option<Icon> {
        if file_path.is_empty() || !Path::new(file_path).exists() {
            return None;
        }
        if platform::file_name(file_path).to_lowercase() == "pulse.exe" {
            let mark = pulse_mark();
            let cached = self.read_cached(file_path);
            if cached.as_ref().map(fingerprint) != Some(fingerprint(&mark)) {
                self.store_cached(file_path, &mark);
            }
            return Some(mark);
        }
        if let Some(cached) = self.read_cached(file_path) {
            if !self.is_generic(&cached) {
                return Some(cached);
            }
            self.discard_cached(file_path);
        }
        let mut image = win::file_icon(file_path).filter(|icon| !self.is_generic(icon));
        if image.is_none() {
            image = packaged_application_icon(file_path).filter(|icon| !self.is_generic(icon));
        }
        let image = image?;
        self.store_cached(file_path, &image);
        Some(image)
    }

    /// `icons:processes`.
    pub fn process_icons(&self, requests: &[(u32, bool)]) -> HashMap<u32, Icon> {
        let mut seen = HashSet::new();
        let requests: Vec<(u32, bool)> = requests
            .iter()
            .copied()
            .filter(|(pid, _)| *pid > 0 && seen.insert(*pid))
            .take(300)
            .collect();
        let mut result = HashMap::new();
        if requests.is_empty() {
            return result;
        }
        let app_pids: Vec<u32> = requests.iter().filter(|(_, app)| *app).map(|(pid, _)| *pid).collect();
        let window_icons: HashMap<u32, Icon> = app_pids
            .iter()
            .take(100)
            .filter_map(|pid| win::window_icon(*pid).map(|icon| (*pid, icon)))
            .collect();
        let parents = win::parent_map();
        let rows: Vec<(u32, Vec<String>)> = requests
            .iter()
            .map(|(pid, _)| {
                let mut paths: Vec<String> = Vec::new();
                let mut current = *pid;
                let mut visited = HashSet::new();
                for _ in 0..6 {
                    if current == 0 || !visited.insert(current) {
                        break;
                    }
                    if let Some(path) = platform::process_image_path(current)
                        && !paths.contains(&path)
                    {
                        paths.push(path);
                    }
                    match parents.get(&current) {
                        Some(parent) if *parent > 0 => current = *parent,
                        _ => break,
                    }
                }
                (*pid, paths)
            })
            .collect();
        let mut shared_window_icons: HashMap<String, Icon> = HashMap::new();
        for (pid, paths) in &rows {
            if let (Some(path), Some(icon)) = (paths.first(), window_icons.get(pid))
                && !self.is_generic(icon)
            {
                shared_window_icons.insert(platform::resolve_path(path).to_lowercase(), icon.clone());
            }
        }
        for (pid, paths) in &rows {
            if let Some((image, _)) = paths.iter().find_map(|path| self.read_override(path)) {
                result.insert(*pid, image);
                continue;
            }
            let window = window_icons.get(pid).cloned().or_else(|| {
                paths
                    .first()
                    .and_then(|path| shared_window_icons.get(&platform::resolve_path(path).to_lowercase()).cloned())
            });
            if let Some(icon) = window.filter(|icon| !self.is_generic(icon)) {
                if let Some(path) = paths.first() {
                    let cached = self.read_cached(path);
                    if cached.as_ref().map(fingerprint) != Some(fingerprint(&icon)) {
                        self.store_cached(path, &icon);
                    }
                }
                result.insert(*pid, icon);
                continue;
            }
            if let Some(icon) = paths.iter().find_map(|path| self.resolve_file_icon(path)) {
                result.insert(*pid, icon);
            }
        }
        self.prune();
        let missing: Vec<u32> = app_pids.iter().copied().filter(|pid| !result.contains_key(pid)).take(100).collect();
        for pid in &missing {
            if let Some(icon) = win::window_icon(*pid).filter(|icon| !self.is_generic(icon)) {
                result.insert(*pid, icon);
            }
        }
        result
    }

    /// Icon for a user-chosen file: images are used as-is, other files give their shell icon.
    pub fn icon_from_file(path: &str) -> Option<Icon> {
        let lower = path.to_lowercase();
        if is_image_file(path) || lower.ends_with(".ico") {
            load_image(Path::new(path))
        } else {
            win::file_icon(path)
        }
    }

    /// `icons:files` (account pictures and other files).
    pub fn file_icons(paths: &[String]) -> HashMap<String, Icon> {
        let mut result = HashMap::new();
        for path in paths.iter().take(150) {
            if path.len() >= 2048 || !Path::new(path).exists() {
                continue;
            }
            let image = if is_image_file(path) {
                load_image(Path::new(path))
            } else {
                win::file_icon(path)
            };
            if let Some(image) = image {
                result.insert(path.clone(), image);
            }
        }
        result
    }
}

fn read_json_object(path: &Path) -> BTreeMap<String, Value> {
    match std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).ok())
    {
        Some(Value::Object(map)) => map.into_iter().collect(),
        _ => BTreeMap::new(),
    }
}

fn write_json_object(path: &Path, value: &BTreeMap<String, Value>) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let map: serde_json::Map<String, Value> = value.clone().into_iter().collect();
    if let Ok(text) = serde_json::to_string_pretty(&Value::Object(map)) {
        let _ = std::fs::write(path, text);
    }
}

/// `packagedApplicationIcon`: Store apps keep their logos beside `AppxManifest.xml`.
fn packaged_application_icon(file_path: &str) -> Option<Icon> {
    let normalized = platform::resolve_path(file_path);
    let marker = "\\windowsapps\\";
    let marker_index = normalized.to_lowercase().find(marker)?;
    let remainder = &normalized[marker_index + marker.len()..];
    let package = remainder.split('\\').next().filter(|name| !name.is_empty())?;
    let root = PathBuf::from(&normalized[..marker_index + marker.len() + package.len()]);
    let manifest = std::fs::read_to_string(root.join("AppxManifest.xml")).ok()?;
    let mut logos = Vec::new();
    for attribute in ["Square44x44Logo", "Square150x150Logo", "Logo"] {
        let mut search = manifest.as_str();
        while let Some(position) = search.find(attribute) {
            let after = &search[position + attribute.len()..];
            let trimmed = after.trim_start();
            if let Some(rest) = trimmed.strip_prefix('=') {
                let rest = rest.trim_start();
                if let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'')
                    && let Some(end) = rest[1..].find(quote)
                {
                    logos.push(rest[1..1 + end].to_owned());
                }
            }
            search = after;
        }
    }
    for logo in logos {
        let direct = root.join(logo.replace('/', "\\"));
        let directory = direct.parent().map(Path::to_path_buf).unwrap_or_else(|| root.clone());
        let stem = direct
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let mut candidates = vec![direct.clone()];
        if let Ok(listing) = std::fs::read_dir(&directory) {
            let mut names: Vec<String> = listing
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| {
                    let lower = name.to_lowercase();
                    lower.starts_with(&format!("{stem}."))
                        && [".png", ".jpg", ".jpeg", ".ico"].iter().any(|ext| lower.ends_with(ext))
                })
                .collect();
            let size = |name: &str| -> u32 {
                let lower = name.to_lowercase();
                for tag in ["targetsize-", "scale-"] {
                    if let Some(position) = lower.find(tag) {
                        let digits: String = lower[position + tag.len()..]
                            .chars()
                            .take_while(|c| c.is_ascii_digit())
                            .collect();
                        if let Ok(value) = digits.parse() {
                            return value;
                        }
                    }
                }
                0
            };
            names.sort_by_key(|name| std::cmp::Reverse(size(name)));
            candidates.extend(names.into_iter().map(|name| directory.join(name)));
        }
        for candidate in candidates {
            if let Some(image) = load_image(&candidate) {
                return Some(image);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulse_mark_decodes() {
        let mark = pulse_mark();
        assert_eq!(mark.width(), 256);
    }

    #[test]
    fn limits_override_size() {
        let image = RgbaImage::new(512, 256);
        let limited = limit_size(image, 256);
        assert_eq!((limited.width(), limited.height()), (256, 128));
    }
}
