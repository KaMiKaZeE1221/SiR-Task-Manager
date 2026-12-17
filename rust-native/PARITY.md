# Parity with Pulse (Electron, v0.9.22)

Everything below was ported from `src/main.js`, `src/renderer/app.js`,
`src/renderer/index.html` and `src/renderer/styles.css`. Sizes, colours, spacing,
radii, labels and messages were copied from the stylesheet and scripts.

## Ported

| Area | Status |
| --- | --- |
| Custom title bar, window controls, drag to move, double-click to maximise | Same |
| Sidebar with badges, account card, collapse below 1180 px (narrow layout rules) | Same |
| Search (Ctrl+K), Run new task, refresh button | Same |
| Processes: summary cards, All/Apps/Background, grouping, expand/collapse, pagination | Same |
| Tables: sort, resize, drag to reorder, right-click column manager, reset | Same, saved to the same settings keys |
| Process icons (extracted, cached, custom override) and icon size setting | Same |
| Context menu: Properties, End task, End process tree, Open file location, Search online, Processor scheduling | Same |
| Properties dialog, Processor scheduling dialog (priority, affinity, remember both) | Same |
| Performance: CPU (overall and per core), Memory, Disks, GPUs (engine charts with saved selections), Ethernet/Wi-Fi | Same |
| Network: feature gate, WinDivert prompt, engine telemetry, traffic list, sort, endpoints, Close connection, policy dialog (block, priority, upload/download caps) | Same, uses the same engine and policy files |
| App history with insight banner and Clear history | Same |
| Users, Details, Services (start/stop on double click, Open Windows Services) | Same |
| Settings: theme, accent colour (presets, picker, hex), font sizes, refresh speed, behaviour switches, start with Windows, Task Manager replacement, AQM profile, connection refresh, Network Control, About | Same |
| Tray icon and menu, minimise to tray, start minimised, single instance | Same |
| Toasts and confirmation prompts | Same (Electron also used native `confirm()` boxes) |

## Differences

- **Font.** The stylesheet asks for *Segoe UI Variable* first. egui cannot render
  variable-font axes, so the native app uses the static *Segoe UI* faces
  (regular, semibold, bold), which the stylesheet lists as its fallback. Letter
  shapes are the same family; very small text can look slightly heavier.
- **Backdrop blur.** The dialog backdrop uses CSS `backdrop-filter: blur(5px)`.
  egui has no blur, so the backdrop keeps the same dark tint without blurring the
  page behind it.
- **Animations.** CSS transitions (hover fades, switch slide) are instant or use
  egui's short built-in animation.
- **Name.** The app is now SiR Task Manager: window, tray, sidebar, messages,
  executable (`sir-task-manager.exe`) and settings folder. Pulse's settings are
  copied across on first start. Windows Firewall rules keep the
  `Pulse Network Control` group and the engine keeps its `PulseNetworkEngine.exe`
  name, so policies created by Pulse are still recognised and removable.
- **Updates.** Pulse 0.9.22 only reported that it was the latest local preview.
  SiR Task Manager checks GitHub releases and can download, verify and run the
  installer (see README). The About card shows "Version" instead of "Preview".
- **GPU readings.** Pulse took VRAM, power and clocks only from SiR System
  Monitor's LibreHardwareMonitor library, so they were blank without it. VRAM
  now comes from Windows for every GPU, and power and clocks come from NVML on
  NVIDIA. LibreHardwareMonitor is still used for other vendors when it's installed.
- **Packet engine start.** After the first approval, an installed copy starts the
  engine through a scheduled task, so there's no prompt on each launch.
- **Telemetry.** Pulse kept a PowerShell worker running (~110 MB, 30+ threads)
  and spawned PowerShell every 2.5 s for Network Control's connection list. Both
  now use Windows APIs directly: `NtQuerySystemInformation` for processes, PDH for
  CPU/disk/GPU engines, `GetExtendedTcpTable`/`GetExtendedUdpTable` for connections.
  Process names no longer carry the `#2` suffixes from performance counters.
- **Resource use.** No Chromium renderer, GPU or utility processes are started.
