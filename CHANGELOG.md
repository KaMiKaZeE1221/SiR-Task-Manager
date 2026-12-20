# Changelog

All notable changes to SiR Task Manager (called Pulse up to 0.9.22) are listed here. Versions follow [Semantic Versioning](https://semver.org/).

## [1.0.4] - 2026-12-20

### Fixed
- **"Open SiR System Monitor" finds the native System Monitor again.** The thermometer button in the top bar only looked for the old Electron build (`SiR System Monitor\SiR System Monitor.exe`). It now finds the native Rust build through its installer's registry entry, or in `Program Files\SiR System Monitor Native` (and `%LOCALAPPDATA%\Programs`), and still falls back to the Electron build.

## [1.0.3] - 2026-12-20

### Changed
- **Much less video memory.** SiR Task Manager now draws its window with Direct3D 11 instead of OpenGL. On AMD graphics cards the OpenGL driver alone held about 85 MB of video memory for the window; on an RX 6800 XT the app goes from about 96 MB to 24 MB at 1440x900 (and from 123 MB to 39 MB maximised), and about 10 MB while hidden in the tray. It looks exactly the same: the Direct3D 11 renderer uses the same shader maths, blending and dithering as before. OpenGL stays as an automatic fallback if Direct3D 11 can't start, or set `SIR_TASK_MANAGER_RENDERER=opengl` to force it. The renderer is the one SiR Latency Monitor 1.6.0 uses, shipped as a vendored copy of eframe 0.38.1 (`rust-native/vendor`).
- **Smaller pictures on the GPU.** Account and app pictures are scaled down to the size they are drawn at before upload, so a 1080x1080 account picture takes about 64 KB instead of 4.7 MB.

## [1.0.2] - 2026-12-20

### Added
- **VRAM column** for Processes and Details: the dedicated GPU memory each process is using, read from Windows' "GPU Process Memory" counters and summed across GPUs. App rows add up their child processes. Turn it on from the column manager.

### Fixed
- **Tray icon clicks.** A single left click on the tray icon no longer opens the menu; it does nothing. Double-click opens SiR Task Manager, and right-click still shows the menu.

## [1.0.1] - 2026-12-18

### Fixed
- **CPU usage now matches Windows Task Manager.** The total and per-core figures were read from "% Processor Utility", which also scales with turbo boost, so a 60% load could show as 97%. They now use processor time, the same measure Task Manager and the per-process CPU column use.
- **The CPU clock shows the real, live speed.** It used to show the processor's base clock (for example a flat 3.00 GHz). It now scales the base clock by the processor's current performance level, so boost and idle clocks show up.
- **Capped apps show their real speed.** An app with a download or upload cap now shows the rate the packet engine actually delivers to it, so an app capped at 500 Mbps shows about 500 Mbps instead of everything that arrived at the network card. Packets dropped by the cap are no longer counted as the app's traffic.
- **The packet engine no longer appears to use bandwidth.** `PulseNetworkEngine` relays the packets of capped apps, which made it look like the busiest network user. Its traffic is now credited to the apps it shapes, on the Processes, Details, App history and Network pages.

### Changed
- **Much lower CPU use while capping.** The packet engine reads up to 255 packets per call instead of 64, only wakes its schedulers when an app's queue goes from empty to busy instead of after every batch, and identifies connections with a numeric hash instead of building text keys for every packet. It also asks Windows for 1 ms timer precision while it runs, so paced sending stays accurate without constant wake-ups. Its receive buffer is smaller too (1 MB instead of about 4 MB).
- SiR Task Manager is now licensed under the **GNU General Public License version 3** (it was MIT). The installer shows the GPLv3 and installs the licence, a Terms of Service, a Privacy Policy and third-party notices next to the app.
- New README with screenshots and a full feature list, and this changelog.
- Release tooling: `scripts/publish-release.ps1` builds and publishes a GitHub release with the changelog section as notes, and `scripts/generate-third-party-notices.ps1` writes `THIRD_PARTY_NOTICES.md`.

### Removed
- Leftover build and test files from the repository (`setup.inf`, `setup.rpt` and a smoke-test settings backup).

## [1.0.0] - 2026-12-17

The first release of the native Rust SiR Task Manager. It replaces the Electron app Pulse 0.9.22 with the same pages, look and features in a much lighter program.

### Changed
- **Rewritten in Rust** with a native UI (eframe/egui on OpenGL). There is no Electron, Chromium, Node or WebView2: the app is one small executable plus the network engine.
- **Renamed from Pulse to SiR Task Manager.** The program is `sir-task-manager.exe`, it installs to `Program Files\SiR Task Manager` and keeps its settings in `%APPDATA%\SiR Task Manager`.
- **Much lower memory use**: about 85 MB with the window open, down from over 200 MB for the app plus a 116 MB PowerShell helper in early builds.
- **No background PowerShell.** Live data comes straight from Windows: processes from `NtQuerySystemInformation`, CPU, disk and GPU engine counters from PDH, memory from `GlobalMemoryStatusEx` and `GetPerformanceInfo`, network totals from `GetIfEntry2`, and connections from `GetExtendedTcpTable`/`GetExtendedUdpTable`. PowerShell is only used briefly for one-off jobs such as reading services or user accounts.
- Every page and dialog is ported: Processes, Performance, Network, App history, Users, Details, Services and Settings, plus the title bar, tray icon, context menu, column manager, Run new task, Properties, Processor scheduling, Network policy and Network Control dialogs. See `rust-native/PARITY.md` for the few visual differences (Segoe UI instead of Segoe UI Variable, no backdrop blur, simpler transitions).
- Icons drawn as vectors instead of loading an emoji font, which saves memory.

### Added
- **Bundled WinDivert packet engine** for per-app download and upload caps. The installer ships `PulseNetworkEngine.exe` with the signed WinDivert 2.2.2 driver, and the app checks the driver's SHA-256 before starting it.
- **No more administrator prompt on every launch.** For installed copies, the first engine start registers the scheduled task `\SiR Task Manager\Network Engine`; later starts run that task silently. The task only starts the engine for a running SiR Task Manager from the same install folder.
- **GPU VRAM and power.** Dedicated VRAM in use comes from the Windows display kernel and GPU memory counters for every GPU; NVIDIA cards also report power draw and core and memory clocks through NVML. Other GPUs fall back to SiR System Monitor's LibreHardwareMonitor library when it is installed.
- **Built-in updater** (Settings > Updates): checks the latest GitHub release's `latest.yml`, downloads the installer, verifies its SHA-512 and runs it. An optional check runs at startup.
- NSIS installer with optional Start menu and desktop shortcuts. It closes a running copy before updating, and uninstalling removes the Task Manager replacement, the engine's scheduled task and its driver service while keeping your settings.
- Settings, network policies, processor scheduling rules and icon choices are copied from Pulse (`%APPDATA%\Pulse`) on first launch.
- Single instance: starting the app again brings the open window to the front.

### Fixed
- The network engine failed to start when the install path contained spaces, because the elevated start command did not quote its paths.

## [0.9.22] and earlier (Pulse)

The Electron app, released as **Pulse**. Highlights of the 0.9 series:

- Live process list with CPU, private memory, disk I/O, threads and handles, native app icons, sorting, search, end task, end process tree, priority controls, open file location and online lookup.
- CPU, memory, disk, network and GPU overview with 60-second live charts.
- Session-based App history, signed-in Windows accounts, a Details view and a paginated Services list with start/stop controls.
- Optional Network Control: TCP/UDP endpoints grouped by app, connection closing, LAN/WAN firewall policies, QoS priority, and per-app bandwidth caps with the WinDivert packet engine.
- Run new task (optionally as administrator), Task Manager replacement, collapsible navigation, dark and light themes, four accents, font sizes, refresh speed, always on top, start with Windows, start minimized, minimize to tray and end-task confirmation.
