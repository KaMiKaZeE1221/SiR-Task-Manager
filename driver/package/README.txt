PulseNet production package staging folder

Pulse intentionally ships no installable kernel binary from an unverified local
build. A release package must contain all three files before Pulse will offer
installation:

  PulseNet.sys   Microsoft-signed x64 kernel driver
  PulseNet.inf   matching installation manifest
  PulseNet.cat   Microsoft-signed catalog

The source and build instructions live in driver/PulseNet and driver/README.md.
Do not copy a test-signed or unsigned binary into a public Pulse release.

