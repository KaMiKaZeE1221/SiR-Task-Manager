# Pulse

Pulse is a modern Windows 11 task manager and system monitor focused on fast scanning, clear resource data, and safe process control.

## Included in this preview

- Live process list with CPU, private memory, disk I/O, thread, and handle data
- Native application icons in process, history, network, and user views
- Sort, search, process details, end task, end process tree, priority controls, file location, and online lookup
- CPU, memory, disk, network, and GPU overview with 60-second live charts
- Session-based application resource history
- Optional Network Control with TCP/UDP endpoints grouped by application, connection termination, LAN/WAN firewall policies, outbound limits, and QoS priority
- Optional PulseNet WFP callout driver boundary for future packet-level enforcement; the feature is disabled by default and unsigned development drivers are never bundled
- Signed-in Windows accounts
- Detailed process view
- Paginated Windows service list with start/stop controls (double-click a service)
- Run-new-task dialog, including an administrator option
- Collapsible navigation, account imagery, font sizes, dark/light themes, four accents, and refresh-speed control
- Always-on-top, start-with-Windows, start-minimized, minimize-to-tray, update checking, and end-task confirmation

Some protected processes, services, executable paths, and administrative actions require Pulse to be run as administrator. The App history view begins collecting while its page is active; Windows' historical SRUM database is deliberately not modified or queried in this preview. Network Control performs no endpoint scan while disabled.

## Run from source

Requires Node.js 20 or later on Windows 11.

```powershell
npm install
npm start
```

Or double-click `Start Pulse.cmd` after dependencies are installed.

## Build installers

```powershell
npm run dist
```

Build output is written to `release/`.

## Safety

Pulse requests no elevation at startup. Windows will enforce access controls when you act on a protected process or service. End-task and service controls are always initiated explicitly by the user.

Network Control remains disabled until the user explicitly enables it. Driverless policies use Windows Firewall and QoS. Installing PulseNet requires a valid signed package, a separate warning/consent step, and Windows administrator approval.
