//! PowerShell helpers for one-off jobs: one-shot scripts, JSON results and
//! elevated scripts. These mirror `powershell`, `psJson` and
//! `runElevatedPowerShell` from the Electron main process. Live telemetry is
//! native (see `telemetry.rs`); no PowerShell process stays running.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::platform;

const POWERSHELL_ARGS: &[&str] = &[
    "-NoLogo",
    "-NoProfile",
    "-NonInteractive",
    "-ExecutionPolicy",
    "Bypass",
];

pub fn ps_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Runs a script with `powershell.exe -Command` and returns trimmed stdout.
pub fn powershell(script: &str, timeout: Duration) -> Result<String, String> {
    let mut command = platform::hidden_command("powershell.exe");
    command
        .args(POWERSHELL_ARGS)
        .arg("-Command")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("PowerShell could not start: {error}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_thread = std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(mut stream) = stdout {
            let _ = stream.read_to_end(&mut text);
        }
        text
    });
    let err_thread = std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(mut stream) = stderr {
            let _ = stream.read_to_end(&mut text);
        }
        text
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(_) => break None,
        }
    };
    let stdout = String::from_utf8_lossy(&out_thread.join().unwrap_or_default()).into_owned();
    let stderr = String::from_utf8_lossy(&err_thread.join().unwrap_or_default()).into_owned();
    match status {
        Some(status) if status.success() => Ok(stdout.trim().to_owned()),
        Some(_) => Err(if stderr.trim().is_empty() {
            "PowerShell command failed".to_owned()
        } else {
            stderr.trim().to_owned()
        }),
        None => Err("PowerShell command timed out (killed)".to_owned()),
    }
}

/// `psJson`: wraps the script in `ConvertTo-Json` and parses the result.
pub fn ps_json(script: &str, timeout: Duration) -> Option<Value> {
    let wrapped = format!("& {{ {} }} | ConvertTo-Json -Depth 5 -Compress", script.trim());
    match powershell(&wrapped, timeout) {
        Ok(output) if output.is_empty() => None,
        Ok(output) => serde_json::from_str(output.trim_start_matches('\u{feff}')).ok(),
        Err(error) => {
            eprintln!("{error}");
            None
        }
    }
}

pub fn ps_json_default(script: &str) -> Option<Value> {
    ps_json(script, Duration::from_secs(12))
}

/// `runElevatedPowerShell`: runs a script through a UAC prompt and reports its result.
pub fn run_elevated(config_dir: &Path, script: &str, operation: &str) -> Result<(), String> {
    let id = unique_id();
    let script_path = config_dir.join(format!("elevated-{id}.ps1"));
    let result_path = config_dir.join(format!("elevated-result-{id}.txt"));
    let error_path = config_dir.join(format!("elevated-error-{id}.txt"));
    let wrapped = format!(
        r#"
    $ErrorActionPreference='Stop'
    try {{
      {script}
      [IO.File]::WriteAllText({result},'0',[Text.Encoding]::UTF8)
      exit 0
    }} catch {{
      $detail=[string]$_.Exception.Message
      if($_.InvocationInfo.PositionMessage){{$detail += [Environment]::NewLine + [string]$_.InvocationInfo.PositionMessage}}
      [IO.File]::WriteAllText({error},$detail,[Text.Encoding]::UTF8)
      [IO.File]::WriteAllText({result},'1',[Text.Encoding]::UTF8)
      exit 1
    }}
  "#,
        result = ps_quote(&result_path.to_string_lossy()),
        error = ps_quote(&error_path.to_string_lossy()),
    );
    let _ = std::fs::create_dir_all(config_dir);
    let cleanup = || {
        let _ = std::fs::remove_file(&script_path);
        let _ = std::fs::remove_file(&result_path);
        let _ = std::fs::remove_file(&error_path);
    };
    if let Err(error) = std::fs::write(&script_path, format!("\u{feff}{wrapped}")) {
        cleanup();
        return Err(error.to_string());
    }
    let launcher = format!(
        "Start-Process -FilePath (Join-Path $PSHOME 'powershell.exe') -Verb RunAs -ArgumentList @('-NoLogo','-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-File',{}) -WindowStyle Hidden | Out-Null",
        // Start-Process joins -ArgumentList with spaces and does not quote, so a path
        // with spaces (`%APPDATA%\SiR Task Manager`) must carry its own quotes.
        ps_quote(&format!("\"{}\"", script_path.to_string_lossy()))
    );
    let read = |path: &PathBuf| {
        std::fs::read_to_string(path)
            .map(|text| text.trim_start_matches('\u{feff}').trim().to_owned())
            .unwrap_or_default()
    };
    let outcome: Result<(), (String, bool)> = (|| {
        powershell(&launcher, Duration::from_secs(30)).map_err(|error| {
            let killed = error.contains("killed");
            (error, killed)
        })?;
        let deadline = Instant::now() + Duration::from_secs(120);
        while !result_path.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        if !result_path.exists() {
            return Err((
                format!("{operation} timed out while waiting for Windows administrator completion."),
                true,
            ));
        }
        if read(&result_path) != "0" {
            let detail = read(&error_path);
            return Err((
                if detail.is_empty() {
                    format!("{operation} failed in the elevated process.")
                } else {
                    detail
                },
                false,
            ));
        }
        Ok(())
    })();
    let result = match outcome {
        Ok(()) => Ok(()),
        Err((message, killed)) => {
            let detail = read(&error_path);
            let raw = if detail.is_empty() { message } else { detail.clone() };
            let raw = if raw.trim().is_empty() {
                "Unknown elevation error".to_owned()
            } else {
                raw.trim().to_owned()
            };
            if let Ok(mut log) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(config_dir.join("pulse-diagnostics.log"))
            {
                let _ = write!(log, "[{}] {operation}\n{raw}\n\n", iso_timestamp());
            }
            let lower = raw.to_lowercase();
            if lower.contains("canceled")
                || lower.contains("cancelled")
                || lower.contains("operation was canceled by the user")
            {
                Err(format!("{operation} was cancelled at the Windows administrator prompt."))
            } else if killed
                || lower.contains("timed out")
                || lower.contains("etimedout")
                || lower.contains("killed")
            {
                Err(format!(
                    "{operation} timed out. Please try again and approve the Windows administrator prompt."
                ))
            } else if detail.is_empty()
                && (lower.contains("command failed:") || lower.contains("-encodedcommand"))
            {
                Err(format!(
                    "{operation} failed before Windows returned a useful error. The full diagnostic was saved to pulse-diagnostics.log."
                ))
            } else {
                Err(raw)
            }
        }
    };
    cleanup();
    result
}

fn unique_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or(0);
    format!(
        "{:x}-{:x}-{:x}",
        nanos,
        platform::current_pid(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

pub fn iso_timestamp() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_millis() as i64)
        .unwrap_or(0);
    let seconds = millis.div_euclid(1000);
    let days = seconds.div_euclid(86_400);
    let rem = seconds.rem_euclid(86_400);
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        (rem / 60) % 60,
        rem % 60,
        millis.rem_euclid(1000)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_like_electron() {
        assert_eq!(ps_quote("C:\\It's"), "'C:\\It''s'");
    }

    #[test]
    fn iso_timestamp_shape() {
        let stamp = iso_timestamp();
        assert_eq!(stamp.len(), 24);
        assert!(stamp.ends_with('Z'));
    }
}
