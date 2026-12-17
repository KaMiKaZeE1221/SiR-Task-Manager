# SiR Task Manager Terms of Service

**Effective date:** 18 December 2026  
**Last updated:** 18 December 2026

These Terms of Service ("Terms") cover the official SiR Task Manager desktop application, its network engine (`PulseNetworkEngine.exe` with the WinDivert driver), its installer and its built-in updater (together, the "Application"). SiR Task Manager is maintained by **SiR_KaMiKaZeE** ("we", "us", or "the maintainer"). SiR Task Manager was previously called Pulse; these Terms also cover Pulse releases.

## 1. Open-source licence

SiR Task Manager is free and open-source software distributed under the [GNU General Public License version 3](./LICENSE.txt) ("GPLv3"). Your rights to receive, run, study, modify, and redistribute GPL-covered code are governed by GPLv3. You do not need to accept these Terms merely to receive or run a GPL-covered copy, and these Terms do not reduce or replace rights granted by GPLv3.

These Terms describe the official Application, its documentation, its update channel and its support resources. Third-party components, including WinDivert (LGPLv3), remain subject to their own licences, listed in [THIRD_PARTY_NOTICES.md](./THIRD_PARTY_NOTICES.md).

## 2. What the Application does

The Application monitors and controls a Windows computer. Depending on the features you use, it may:

- read processes, performance counters, disks, GPUs, network adapters, connections, services and user accounts from Windows;
- end processes and process trees, change process priority and CPU affinity, and re-apply saved scheduling rules when apps start;
- start and stop Windows services and run new tasks, optionally as administrator;
- register itself in place of Windows Task Manager, start when you sign in, or stay in the notification area;
- create Windows Firewall rules and Windows QoS policies for apps you choose;
- install and run the WinDivert packet driver and a packet engine with administrator rights to cap apps' bandwidth, and register a scheduled task so it can start without another prompt;
- close TCP connections you select; and
- check GitHub for new releases and download and run an update at your request.

Readings depend on Windows, drivers and other software, and may not match other tools.

## 3. System changes and administrator rights

Some features change how Windows behaves. You are responsible for:

- having permission to monitor and control the computer you use the Application on, including any processes, services and network traffic you act on;
- understanding that ending processes, stopping services or changing priority, affinity, firewall or QoS settings can close programs without saving, make Windows unstable, or cut off network access;
- using bandwidth caps, firewall blocks and connection closing only on traffic you are allowed to manage; and
- complying with the rules of your organisation, network and internet provider.

Administrator actions are only taken after Windows asks you for approval or after you approved the engine's scheduled task. Remove policies, turn off the Task Manager replacement, or uninstall the Application to undo its changes.

## 4. Your responsibilities

You are responsible for protecting your computer and the information the Application shows, including in screenshots you share, and for independently verifying readings before relying on them for commercial, contractual, safety-critical or other consequential decisions.

You must not use the Application or its support resources unlawfully, to interfere with systems or networks you are not allowed to manage, to interfere with third-party services, or to misrepresent an affiliation with the maintainer.

## 5. Third-party services and components

Network features interact with services the maintainer does not operate, including GitHub (update checks and downloads), ipify (public IP address lookup) and Bing (Search online). The packet engine relies on the WinDivert driver by basil00. Those services and components may change, fail, restrict access or process request data under their own terms and privacy policies. We are not responsible for third-party services.

## 6. Updates, changes and availability

We may add, change or remove features. We may publish security, compatibility or maintenance updates, but do not promise a particular update schedule or perpetual availability. Automatic update checks can be turned off, and an update is only downloaded and installed when you choose to.

## 7. No warranty

To the fullest extent permitted by law, the Application and related resources are provided **"as is" and "as available"**, without warranties of any kind. Readings may be delayed, incomplete or incorrect, and bandwidth caps may not be exact. The Application is a general-purpose system tool and is not designed as a safety system, security product or certified measurement instrument.

The warranty disclaimer in GPLv3 also applies to GPL-covered software. Nothing in these Terms excludes warranties, guarantees or remedies that cannot lawfully be excluded, including applicable rights under the Australian Consumer Law.

## 8. Limitation of liability

To the fullest extent permitted by law, the maintainer and contributors are not liable for indirect, incidental, special, consequential or punitive loss arising from the Application, including loss caused by ending processes, stopping services, network policies or caps, inaccurate readings, data loss, downtime or third-party services.

Where liability cannot lawfully be excluded, it is limited only to the extent permitted by applicable law. Nothing in this section limits a non-excludable statutory right or remedy.

## 9. Ending use

You can stop using the Application at any time by quitting it, turning off start with Windows and the Task Manager replacement, or uninstalling it. Uninstalling removes the engine's scheduled task and driver service and keeps your settings in `%APPDATA%\SiR Task Manager`; delete that folder yourself if you no longer want it.

## 10. Changes to these Terms

We may update these Terms when the Application or legal requirements change. The date at the top identifies the current version. Material changes will be published in this repository.

## 11. Governing law

These Terms are governed by the laws of South Australia, Australia, subject to any mandatory laws and consumer protections that apply where you live.

## 12. Contact

For questions about these Terms, open an issue in the [SiR Task Manager GitHub repository](https://github.com/KaMiKaZeE1221/SiR-Task-Manager/issues). Do not post private or sensitive information in a public issue.
