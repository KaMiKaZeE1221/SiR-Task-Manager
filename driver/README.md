# PulseNet

PulseNet is the optional Windows Filtering Platform (WFP) callout driver for
Pulse Network Control. Network Control remains off by default. Pulse works in a
driverless tier using documented Windows networking, firewall, and QoS APIs.

The `0.9.0` driver establishes the production driver boundary: an
administrator-only control device, dynamic WFP provider/sublayer, IPv4/IPv6 ALE
connect callouts, deterministic cleanup, an INF, and a versioned capability
query. Its classify path is deliberately observe-only. It does **not** claim
packet shaping capabilities until the policy channel and asynchronous
clone/queue/reinject path have passed Driver Verifier and stress testing.

## Build

The project uses Visual Studio 2022 Build Tools plus Microsoft WDK
`10.0.26100.6584`. Run `tools/build-driver.ps1` from an ordinary PowerShell
window. It places unsigned development output under `driver/build`.

## Release signing

An unsigned or locally test-signed kernel driver is never copied into the app's
installable package. Production Windows 10/11 kernel drivers require a
Microsoft signing workflow. After signing, place `PulseNet.sys`, `PulseNet.inf`,
and `PulseNet.cat` in `driver/package`; update `driver.json` only for
capabilities that the signed binary actually exposes.

## Partner Center submission package

Run `tools/package-driver-submission.ps1` to rebuild PulseNet, validate the INF,
generate its catalog, and create `driver/submission/PulseNet-0.9.0-attestation.cab`.
The CAB contains the SYS, INF, PDB, and CAT in a `PulseNet` subfolder as required
by Microsoft's attestation workflow.

Once the publisher certificate is available in the current user's certificate
store, pass its thumbprint with `-CertificateThumbprint`. The script SHA-256
signs and timestamps the CAB, but it does not upload anything or handle Partner
Center credentials.

