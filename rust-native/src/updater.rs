//! In-app updates from GitHub releases, the same way SiR System Monitor does it:
//! `latest.yml` on the newest release names the installer, its size and its SHA-512.
//! The installer is downloaded to %TEMP%, checked against that hash, and then run.

use std::{
    fs::File,
    io::{Read, Write},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use base64::Engine as _;
use sha2::{Digest, Sha512};

pub const REPOSITORY: &str = "KaMiKaZeE1221/SiR-Task-Manager";
const USER_AGENT: &str = concat!("SiR-Task-Manager/", env!("CARGO_PKG_VERSION"));

/// The fields of electron-builder's `latest.yml` the updater needs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LatestYml {
    pub version: String,
    pub path: String,
    pub sha512: String,
    pub size: u64,
    pub release_date: String,
}

/// A release newer than the running build.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpdateInfo {
    pub version: String,
    pub installer_name: String,
    pub installer_url: String,
    pub sha512: String,
    pub size: u64,
    pub release_url: String,
}

/// Reads electron-builder's `latest.yml`. Only the flat keys and the first `files` entry are used.
pub fn parse_latest_yml(text: &str) -> Option<LatestYml> {
    let mut latest = LatestYml::default();
    let mut file_url = String::new();
    let mut file_sha = String::new();
    for line in text.lines() {
        let nested = line.starts_with(' ') || line.starts_with('-');
        let trimmed = line.trim().trim_start_matches("- ").trim();
        let Some((key, value)) = trimmed.split_once(':') else {
            continue;
        };
        let value = value.trim().trim_matches(['\'', '"']).to_owned();
        match (nested, key.trim()) {
            (false, "version") => latest.version = value,
            (false, "path") => latest.path = value,
            (false, "sha512") => latest.sha512 = value,
            (false, "releaseDate") => latest.release_date = value,
            (true, "url") if file_url.is_empty() => file_url = value,
            (true, "sha512") if file_sha.is_empty() => file_sha = value,
            (true, "size") if latest.size == 0 => latest.size = value.parse().unwrap_or(0),
            _ => {}
        }
    }
    if latest.path.is_empty() {
        latest.path = file_url;
    }
    if latest.sha512.is_empty() {
        latest.sha512 = file_sha;
    }
    (!latest.version.is_empty() && !latest.path.is_empty() && !latest.sha512.is_empty()).then_some(latest)
}

/// True when `latest` is newer than `current`; a pre-release sorts before its release.
pub fn is_newer(current: &str, latest: &str) -> bool {
    let parse = |text: &str| semver::Version::parse(text.trim().trim_start_matches(['v', 'V'])).ok();
    match (parse(current), parse(latest)) {
        (Some(current), Some(latest)) => latest > current,
        _ => false,
    }
}

fn release_url(path: &str) -> String {
    format!("https://github.com/{REPOSITORY}/releases/latest/download/{path}")
}

/// Checks the newest GitHub release. `Ok(None)` means this build is current.
pub fn check() -> Result<Option<UpdateInfo>, String> {
    let response = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .get(&release_url("latest.yml"))
        .set("User-Agent", USER_AGENT)
        .call();
    let text = match response {
        Ok(response) => response.into_string().map_err(|_| "Update check failed: the release feed could not be read.".to_owned())?,
        Err(ureq::Error::Status(404, _)) => return Err("No release with an installer has been published yet.".into()),
        Err(ureq::Error::Status(code, _)) => return Err(format!("Update check failed: GitHub answered {code}.")),
        Err(_) => return Err("Update check failed: GitHub could not be reached.".into()),
    };
    let latest = parse_latest_yml(&text).ok_or("The latest release's latest.yml could not be read.")?;
    if !is_newer(env!("CARGO_PKG_VERSION"), &latest.version) {
        return Ok(None);
    }
    Ok(Some(UpdateInfo {
        installer_url: release_url(&latest.path),
        installer_name: latest.path,
        version: latest.version,
        sha512: latest.sha512,
        size: latest.size,
        release_url: format!("https://github.com/{REPOSITORY}/releases/latest"),
    }))
}

/// Downloads the installer named by a successful [`check`] and verifies its SHA-512.
/// `progress` receives the bytes written so far.
pub fn download(update: &UpdateInfo, progress: Arc<AtomicU64>) -> Result<PathBuf, String> {
    let name = update.installer_name.as_str();
    // Only a plain installer file name is accepted, never a path.
    if name.is_empty() || name.contains(['/', '\\', ':']) || !name.to_ascii_lowercase().ends_with(".exe") {
        return Err("The release names an invalid installer file.".into());
    }
    let directory = std::env::temp_dir().join("SiR-Task-Manager-Update");
    std::fs::create_dir_all(&directory).map_err(|error| format!("Couldn't create the download folder: {error}"))?;
    let target = directory.join(name);
    let partial = directory.join(format!("{name}.part"));
    let response = ureq::get(&update.installer_url)
        .set("User-Agent", USER_AGENT)
        .call()
        .map_err(|_| "Download failed: GitHub could not be reached.".to_owned())?;
    let mut reader = response.into_reader();
    let mut file = File::create(&partial).map_err(|error| format!("Couldn't save the installer: {error}"))?;
    let mut hasher = Sha512::new();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut written = 0u64;
    loop {
        let read = reader.read(&mut buffer).map_err(|error| format!("Download failed: {error}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read]).map_err(|error| format!("Couldn't save the installer: {error}"))?;
        written += read as u64;
        progress.store(written, Ordering::Relaxed);
    }
    drop(file);
    let actual = base64::engine::general_purpose::STANDARD.encode(hasher.finalize());
    if (update.size > 0 && written != update.size) || actual != update.sha512 {
        let _ = std::fs::remove_file(&partial);
        return Err("The downloaded installer didn't match the release's checksum, so it was deleted.".into());
    }
    let _ = std::fs::remove_file(&target);
    std::fs::rename(&partial, &target).map_err(|error| format!("Couldn't save the installer: {error}"))?;
    Ok(target)
}

/// Starts the downloaded installer (Windows asks for administrator rights).
#[cfg(windows)]
pub fn launch_installer(path: &std::path::Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let wide = |text: &std::ffi::OsStr| text.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let verb = wide("open".as_ref());
    let file = wide(path.as_os_str());
    let result = unsafe {
        ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL)
    };
    if result as isize > 32 { Ok(()) } else { Err(format!("Windows couldn't start the installer (code {}).", result as isize)) }
}

#[cfg(not(windows))]
pub fn launch_installer(_path: &std::path::Path) -> Result<(), String> {
    Err("Updates can only be installed on Windows.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_latest_yml() {
        let text = "version: 1.0.1\nfiles:\n  - url: SiR-Task-Manager-Setup-1.0.1.exe\n    sha512: abc==\n    size: 4096\npath: SiR-Task-Manager-Setup-1.0.1.exe\nsha512: abc==\nreleaseDate: '2026-12-17T10:20:34.472Z'\n";
        let latest = parse_latest_yml(text).unwrap();
        assert_eq!(latest.version, "1.0.1");
        assert_eq!(latest.path, "SiR-Task-Manager-Setup-1.0.1.exe");
        assert_eq!(latest.sha512, "abc==");
        assert_eq!(latest.size, 4096);
        assert_eq!(latest.release_date, "2026-12-17T10:20:34.472Z");
    }

    #[test]
    fn compares_versions() {
        assert!(is_newer("1.0.0-beta.1", "1.0.0"));
        assert!(is_newer("1.0.0", "1.0.1"));
        assert!(!is_newer("1.0.0", "0.9.22"));
        assert!(!is_newer("1.0.0", "v1.0.0"));
    }

    #[test]
    fn hashes_like_electron_builder() {
        assert_eq!(
            base64::engine::general_purpose::STANDARD.encode(Sha512::digest(b"abc")),
            "3a81oZNherrMQXNJriBBMRLm+k6JqX6iCp7u5ktV05ohkpkqJ0/BqDa6PCOj/uu9RU1EI2Q86A4qmslPpUyknw=="
        );
    }
}
