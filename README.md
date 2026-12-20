# SiR Task Manager

A fast, native Windows task manager and system monitor with per-app network control. SiR Task Manager shows what every app and background process is doing (CPU, memory, disk, network and GPU), lets you end, prioritise and pin processes, manages Windows services, and can cap or block any app's network traffic with a bundled WinDivert packet engine.

SiR Task Manager is written in Rust with a native UI (egui drawn with Direct3D 11, with OpenGL as a fallback). There is no Electron, browser engine or WebView2 inside, and no PowerShell running in the background: live data comes straight from Windows APIs. It uses around 85 MB of memory with the window open, less than half of the old Electron version.

![Processes page: apps and background processes grouped like Windows Task Manager, with CPU, GPU, memory, network and disk](docs/screenshots/processes.png)

## Screenshots

| Performance | Network |
| --- | --- |
| ![Performance page with the GPU selected: engine graphs, VRAM, clocks and power](docs/screenshots/performance.png) | ![Network page: packet engine status and traffic grouped by application](docs/screenshots/network.png) |

| App history | Details |
| --- | --- |
| ![App history: CPU time, peak memory, network, GPU and disk per app for this session](docs/screenshots/app-history.png) | ![Details: every process with CPU, memory, GPU, disk and network rates](docs/screenshots/details.png) |

![Services: every Windows service with status, startup type, PID and account](docs/screenshots/services.png)

## Download

Get the latest installer from the [Releases page](https://github.com/KaMiKaZeE1221/SiR-Task-Manager/releases/latest) (`SiR-Task-Manager-Setup-<version>.exe`).

- Installs to `Program Files\SiR Task Manager` together with the network engine. Windows asks for administrator approval once, during setup.
- Start menu and desktop shortcuts are optional.
- Updates install from inside the app (Settings > Updates).
- The installer is not code-signed, so SmartScreen may say "Windows protected your PC" the first time. Choose **More info > Run anyway**.

Uninstall from **Settings > Apps > Installed apps > SiR Task Manager**. Uninstalling also removes the Task Manager replacement (if you turned it on), the network engine's scheduled task and its WinDivert driver service. Your settings in `%APPDATA%\SiR Task Manager` are kept.

Upgrading from Pulse (the Electron app, 0.9.x): install SiR Task Manager and start it once. Your settings, network policies, processor scheduling rules and icon choices are copied over from `%APPDATA%\Pulse`.

## Features

### Processes
- Apps and background processes grouped like Windows Task Manager, with expandable process trees and real application icons.
- CPU, GPU, VRAM, memory, disk and network per app, with heat-map shading, sorting, search (`Ctrl+K`) and a column manager.
- End task, end process tree (with optional confirmation), open file location, search online, properties.
- Priority and CPU affinity per process, plus saved **processor scheduling** rules that are applied again whenever the app starts.
- Apps the packet engine is shaping show the speed they actually receive after the cap, and the engine itself never shows up as using that bandwidth.

### Performance
- Live 60-second charts for CPU (overall or per core), memory, every disk, every network adapter and every GPU.
- CPU usage matches Windows Task Manager (processor time) and the clock shows the live boosted speed.
- Memory breakdown: in use, cached, committed, paged and non-paged pool, speed.
- Disks: active time, read and write rates, queue length, model, capacity and file system.
- GPUs: utilisation per engine (3D, copy, video encode/decode and more) with selectable engine graphs and dedicated VRAM in use. NVIDIA cards also show core and memory clocks and power draw (through NVML). Other GPUs can read power and clocks through SiR System Monitor's sensor library when it is installed.
- Network adapters: download and upload rates, link speed, IPv4, gateway, DNS and MAC.

### Network Control (optional)
- Off by default. While it is off, no connection scanning runs at all.
- Every TCP and UDP endpoint, grouped by application, with live download and upload per app, sorting and search. Close individual TCP connections.
- Per-app policies: block LAN and/or internet access (Windows Firewall rules), traffic priority (Windows QoS), and **download and upload caps** enforced by the bundled WinDivert packet engine.
- Three queue profiles for the engine: Low latency, Balanced and Maximum throughput. Shaped traffic is fair-queued per connection with CoDel-style queue management, so one big download can't starve a game or call inside the same app.
- Engine telemetry: queued bytes, dropped packets, mapped flows, fast-path and queued packets.

### App history, Users, Details and Services
- **App history** totals CPU time, peak memory, network, peak GPU and disk for each app while SiR Task Manager is open.
- **Users** lists the signed-in Windows accounts with their pictures.
- **Details** shows every process individually with technical columns.
- **Services** lists every Windows service with status, startup type, PID and account. Double-click a service to start or stop it, or open Windows Services.

### Everything else
- Run new task, optionally as administrator.
- Replace Windows Task Manager: `Ctrl+Shift+Esc` and "Task Manager" open SiR Task Manager instead (Settings, reversible).
- Dark and light themes, four accents, custom background colour, adjustable text sizes for tables, navigation and secondary text, collapsible sidebar.
- Refresh speed, pause updates while hidden, always on top, start with Windows, start minimized, minimize to tray.
- Built-in updater that checks GitHub releases, verifies the installer's SHA-512 and installs it.

## The network engine

Bandwidth caps need a packet engine that runs as administrator: `PulseNetworkEngine.exe` (source in [`native/network-engine`](native/network-engine)) with the signed [WinDivert](https://github.com/basil00/WinDivert) 2.2.2 driver. It only captures traffic on ports owned by apps that have a cap, so everything else bypasses it completely, and it exits on its own when SiR Task Manager closes.

The first time you turn the engine on, Windows asks for approval once. For an installed copy that approval also registers a scheduled task (`\SiR Task Manager\Network Engine`) with highest privileges, so later starts don't prompt again. The task only starts the engine for a running SiR Task Manager window from the same install folder. Portable copies keep the prompt, because a task pointing at a user-writable program would be an elevation hole.

Without the engine, Network Control still lists connections, blocks apps through the firewall and sets QoS priority; only the caps need the engine.

## Where things live

| Data | Location |
| --- | --- |
| Settings, network policies, scheduling rules, icon choices | `%APPDATA%\SiR Task Manager\` |
| Installed app and network engine | `Program Files\SiR Task Manager\` |
| Network engine scheduled task | Task Scheduler > `SiR Task Manager` > `Network Engine` |

## Building from source

Requirements: Windows 10 or 11 (x64), the Rust toolchain (1.95 or newer, MSVC), NSIS 3 for the installer, and the Visual C++ build tools for the network engine.

```powershell
# Network engine (only after changing native\network-engine)
.\tools\build-network-engine.ps1

# App: rust-native\target\release\sir-task-manager.exe plus network-engine\
.\scripts\build-rust-native.ps1

# Installer: V<version>\SiR-Task-Manager-Setup-<version>.exe and latest.yml
.\scripts\build-rust-native-installer.ps1

# Build, then publish a GitHub release with both files (needs gh)
.\scripts\publish-release.ps1
```

`publish-release.ps1` tags the release `V<version>_Release`, uses this version's section of [CHANGELOG.md](CHANGELOG.md) as the notes, and uploads the installer and `latest.yml`. Every release must include `latest.yml`, because that is what the in-app updater reads. Bump `version` in `rust-native/Cargo.toml` and add a CHANGELOG entry first.

More detail on the app's internals, command-line flags and source layout is in [rust-native/README.md](rust-native/README.md). [rust-native/PARITY.md](rust-native/PARITY.md) lists the few differences from the Electron version.

The Electron app this replaces (Pulse 0.9.x) is still in `src/` and `package.json` for reference. It is no longer released.

## Licence and legal

- SiR Task Manager is free software released under the [GNU General Public License version 3](LICENSE.txt). You may use, study, change and share it; if you distribute a modified version, it must also be released under GPLv3 with its source code.
- [Terms of Service](TERMS_OF_SERVICE.md) and [Privacy Policy](PRIVACY_POLICY.md) describe the official app, its network engine and its update channel. In short: no accounts and no telemetry. On its own the app only checks GitHub for updates (optional) and looks up your public IP address once per session for the Performance page.
- [Third-party notices](THIRD_PARTY_NOTICES.md) lists every open-source crate built into SiR Task Manager, and WinDivert (LGPLv3), with their licence texts. Regenerate it with `.\scripts\generate-third-party-notices.ps1` after changing dependencies.
- The installer shows the licence and installs these files next to `sir-task-manager.exe`.
