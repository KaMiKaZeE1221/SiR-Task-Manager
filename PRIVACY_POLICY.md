# SiR Task Manager Privacy Policy

**Effective date:** 18 December 2026  
**Last updated:** 18 December 2026

This Privacy Policy explains how the official SiR Task Manager desktop application, its network engine (`PulseNetworkEngine.exe` with the WinDivert driver), its installer and its built-in updater (together, the "Application") handle information. SiR Task Manager is maintained by **SiR_KaMiKaZeE** ("we", "us", or "the maintainer"). SiR Task Manager was previously called Pulse; this Policy also covers Pulse releases.

## Privacy at a glance

- The Application has no user accounts, advertising, analytics or maintainer-operated telemetry service.
- Everything it shows (processes, performance, connections, services, users) is read from Windows on your computer and stays there.
- The maintainer does not receive your process list, network connections, IP addresses, settings or usage history.
- On its own, the Application makes only two kinds of outside request: the optional GitHub update check and a public IP address lookup, both described below.
- The network engine inspects packet headers on your computer only, and only for apps you have given a bandwidth cap. It does not record, store or send packet contents anywhere.

Because the Application does not report launches to the maintainer, the maintainer cannot identify or count its users.

## 1. Information processed locally

To work as a task manager, the Application reads the following from Windows on your computer:

- running processes: names, executable paths, icons, CPU, memory, disk, GPU and network use, priority and affinity;
- system information: Windows version, processor, memory, disks, GPUs (including VRAM, clocks and power), network adapters (names, local and gateway addresses, DNS servers, MAC address, link speed) and uptime;
- TCP and UDP connections with local and remote addresses and ports, and the app that owns each one (only while Network Control is turned on);
- Windows services and their status, startup type and account;
- signed-in Windows user accounts, their full names and account pictures; and
- your settings: appearance, columns, sort order, refresh speed, window options, network policies, processor scheduling rules and icon choices.

Settings are stored in `%APPDATA%\SiR Task Manager\`. App history is kept in memory and is cleared when you quit or press **Clear history**. None of this is uploaded to the maintainer.

On first launch, the Application copies settings from `%APPDATA%\Pulse` (or `%APPDATA%\pulse-task-manager`) into `%APPDATA%\SiR Task Manager` on your computer so your preferences carry over. The old folder is left in place.

## 2. Network-connected features and third parties

| Feature | When it is used | Information sent or exposed | Recipient |
|---|---|---|---|
| **Update checks and downloads** | On startup when **Automatically check for updates** is on, when you click **Check for updates**, and when you install an update | Ordinary request data such as your IP address, the time and a user agent naming SiR Task Manager | GitHub |
| **Public IP address lookup** | Once per session, when system information first loads (shown as "WAN address" on the Performance page) | Ordinary request data such as your IP address, the time and a user agent naming SiR Task Manager | ipify (`api.ipify.org`) |
| **Search online** | Only when you choose **Search online** for a process | The process name as a search query, plus ordinary browser request data | Bing, through your default browser |
| **External links** | Only when you open the release page, the repository or another link | Ordinary browser request data | The destination website |

These services control the information they receive under their own policies, including the [GitHub General Privacy Statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).

The Application does not sell personal information and does not use it for advertising.

## 3. Network Control and the packet engine

Network Control is off by default. While it is off, no connection scanning runs.

When you turn it on, the Application lists your connections and, if you create policies, may add Windows Firewall rules and Windows QoS policies for the apps you choose. These are stored by Windows and removed when you remove the policy.

Bandwidth caps use the bundled packet engine with the WinDivert driver. The engine runs on your computer with administrator rights, captures only traffic to and from ports owned by apps you have capped, delays or drops packets to keep each app under its cap, and passes everything else straight through. It reads packet headers (addresses, ports, protocol and length) to do this, keeps per-app byte counters in memory, and does not log, store or transmit packet contents. It exits when SiR Task Manager closes.

For an installed copy, the first start of the engine registers a scheduled task (`\SiR Task Manager\Network Engine`) so later starts don't need another administrator prompt. Uninstalling removes it.

## 4. Process and system actions

Actions such as ending a process, changing priority or affinity, starting or stopping a service, running a new task or replacing Windows Task Manager are carried out only when you choose them, on your computer. Nothing about them is sent to the maintainer.

## 5. Retention and deletion

Settings remain until you change them or delete `%APPDATA%\SiR Task Manager`. Uninstalling the Application keeps your settings and removes the Task Manager replacement, the engine's scheduled task and its driver service. App history and engine counters are cleared when the Application quits.

The maintainer has no server-side record about you to delete, because the Application does not upload one. Third parties such as GitHub and ipify may keep request data under their own policies.

## 6. Security

The Application runs locally and requests administrator rights only for actions that need them (the packet engine, firewall and QoS changes, protected processes and services, and the installer). No software is completely secure. Take care when sharing screenshots, which can show process names, file paths, addresses and account names.

If you find a security or privacy issue, contact the maintainer through the repository without posting sensitive details publicly.

## 7. Children's privacy

The Application is not directed to children and does not knowingly collect children's personal information.

## 8. Your choices

You can:

- turn off automatic update checks in Settings > Updates;
- keep Network Control off, or remove any network policy at any time;
- clear app history at any time; and
- delete your settings folder at any time.

## 9. Changes to this Policy

We may update this Policy when the Application or legal requirements change. The date at the top identifies the current version. Material changes will be published in this repository.

## 10. Contact

For privacy questions, open an issue in the [SiR Task Manager GitHub repository](https://github.com/KaMiKaZeE1221/SiR-Task-Manager/issues). Do not post private or sensitive information in a public issue.
