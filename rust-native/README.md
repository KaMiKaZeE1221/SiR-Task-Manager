# SiR Task Manager (native Rust)

SiR Task Manager (formerly Pulse) is a Windows task manager and system monitor.
This is the native version: the UI is drawn by `eframe`/`egui` instead of
Electron/Chromium, in the same layout as SiR System Monitor's `rust-native` app.
It is one executable plus the WinDivert network engine. There's no WebView2, no Node,
and no PowerShell process running in the background.

Every page and dialog of Pulse 0.9.22 is ported: Processes, Performance,
Network (Network Control, WinDivert packet engine, per-app policies and bandwidth
caps), App history, Users, Details, Services and Settings. It also ports the title bar,
tray icon, context menu, column manager, Run new task, Properties, Processor scheduling,
Network policy and Network Control dialogs. [`PARITY.md`](./PARITY.md) lists the
few places where it differs.

Settings are kept in `%APPDATA%\SiR Task Manager`. On first start, settings,
network policies, scheduling rules and icon choices are copied from Pulse
(`%APPDATA%\Pulse`, or `%APPDATA%\pulse-task-manager` from a development build).

## Build

Requires Rust 1.95 or newer (edition 2024) and the prebuilt network engine in
`..\native\network-engine\build\x64\Release`. From the repository root:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build-rust-native.ps1
```

This builds `rust-native\target\release\sir-task-manager.exe` and copies the network
engine (`PulseNetworkEngine.exe`, `WinDivert.dll`, `WinDivert64.sys` and the WinDivert
licence) into `target\release\network-engine\`. The script stops if the driver isn't
the official signed WinDivert 2.2.2 build. Add `-Debug` for a debug build.

To link the C runtime statically with the MSVC toolchain (no VC++ redistributable
needed), create `rust-native\.cargo\config.toml` with:

```toml
[target.x86_64-pc-windows-msvc]
rustflags = ["-C", "target-feature=+crt-static"]
```

The GNU toolchain also works: `cargo build --release --target x86_64-pc-windows-gnu`.
In that case, copy the network engine files into `network-engine\` beside the exe yourself.

## Network engine (WinDivert)

Per-app upload and download caps go through the bundled WinDivert packet engine,
the same one the Electron build used. The app looks for the whole package
(`PulseNetworkEngine.exe`, `WinDivert.dll`, `WinDivert64.sys`) in:

1. `network-engine\` beside the executable (installed and portable builds)
2. `resources\network-engine\` beside the executable
3. `native\network-engine\build\x64\Release` in a parent folder (a development build
   run from `rust-native\target\<profile>`)

It checks the driver's SHA-256 before it offers to start it. The engine exits on
its own when the app closes.

The engine needs administrator rights. The first start shows one Windows prompt.
For an installed copy (under `Program Files`), that prompt also registers the
scheduled task `\SiR Task Manager\Network Engine` with highest privileges. Later starts
run that task, so Windows doesn't ask again. The task runs
`sir-task-manager.exe --start-network-engine "<settings folder>"`. It only starts the
engine for a running window of the same executable. Portable copies keep the prompt,
because a task pointing at a user-writable exe would be an elevation hole. Changing
firewall blocks or QoS priority still asks for approval, as before. Uninstalling
removes the task. Without the package, Network Control runs in monitoring-only
mode: connections, firewall blocks and QoS priority still work, but bandwidth caps don't.

## Release

Install [NSIS 3](https://nsis.sourceforge.io), set the version in `Cargo.toml`, then run:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build-rust-native-installer.ps1
```

This writes `V<version>\SiR-Task-Manager-Setup-<version>.exe` and `V<version>\latest.yml`.
Attach both files to the GitHub release. The installer:

- installs to `Program Files\SiR Task Manager` with the network engine and the licences
- closes a running copy first (`sir-task-manager.exe --sir-quit`)
- adds optional Start menu and desktop shortcuts
- on uninstall, removes the Task Manager replacement, the engine's scheduled task and
  the WinDivert driver service if they belong to this install. Settings are kept.

### Updates

Settings › Updates checks
`https://github.com/KaMiKaZeE1221/SiR-Task-Manager/releases/latest/download/latest.yml`.
If you turn on "Automatically check for updates", it also checks when the app starts.
When a newer version is out, the button changes to **Install update**. The app then
downloads the installer, checks it against the SHA-512 in `latest.yml`, runs it and
exits. Only the newest non-pre-release is offered. If the repository has a different
name, change `REPOSITORY` in `src/updater.rs`.

### Command-line flags

- `--start-minimized` starts minimized (to the tray when "Minimize to tray" is on).
- `--task-manager-replacement` is passed when Windows opens the app in place of Task Manager.
- `--sir-quit` asks a running copy to exit (used by the installer).

A second launch brings the running window to the front instead of starting a new copy.

## Tests

```powershell
cargo test
```

## Layout

| File | What it holds |
| --- | --- |
| `src/main.rs` | Entry point, single instance, window setup |
| `src/app.rs` | App state, events from the background worker, actions |
| `src/telemetry.rs` | Live processes, CPU, memory, disks, network and GPU engines from Windows APIs (no PowerShell) |
| `src/backend.rs`, `src/ps.rs` | Snapshots, services, users, one-off PowerShell jobs |
| `src/network.rs` | Endpoints, firewall/QoS policies, WinDivert engine control and its scheduled task |
| `src/gpu.rs` | VRAM (display kernel + performance counters), NVIDIA power/clocks (NVML) |
| `src/updater.rs` | GitHub release check, verified download, installer launch |
| `src/settings.rs`, `src/model.rs` | Saved settings and data types (same JSON as Pulse) |
| `src/theme.rs`, `src/widgets.rs` | Colours, fonts, sizes and shared controls from `styles.css` |
| `src/ui_shell.rs` | Title bar, sidebar, page header, search |
| `src/ui_tables.rs` | Processes, Details and App history tables |
| `src/ui_performance.rs` | Performance page and charts |
| `src/ui_network.rs` | Network page |
| `src/ui_pages.rs` | Users, Services and Settings |
| `src/ui_modals.rs` | Dialogs, context menu, column manager, toasts |
| `../scripts/build-rust-native*.ps1`, `../installer/` | Build, installer and `latest.yml` |
