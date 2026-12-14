# Joy-Con 2 Bridge v0.1.0-rc.1

Initial Python-free Windows x64 implementation, published as a prerelease.
**Physical hardware acceptance remains NOT_RUN.** This release is for review and
controlled hardware validation, with exact automated results attached to its
source commit and workflow run.

## Included

- Native Rust desktop application and background processing, with independent
  adapter/controller identities and an initial two-UB500 left/right setup.
- Latest reviewed packed-motion decoding, explicit framing and uncertain-field
  preservation, plus deterministic controls and state cleanup tests.
- Configurable keyboard/mouse mappings and VIIPER 0.10.0 output integration.
- Unchanged usbip-win2 0.9.8.1 signed components with hash checks and an explicit
  provisioning path limited to an application-owned virtual hub.
- A mock demonstration, read-only prerequisite diagnostics, source provenance,
  original licenses and a corresponding-source archive with vendored runtime
  dependencies.

The application does not include VR features. The stock usbip installer and
global root-hub filter INF are not included in the portable package.

## Automated evidence

Publication is gated on Linux and Windows formatting, Clippy, tests, deterministic
two-controller mock smoke, AEL 0.2.0 checks, native Windows GUI compilation,
hash-verified driver extraction and Windows catalog/filter signature checks.
The portable archive's `release-manifest.json` contains the exact source commit,
workflow URL and component hashes. Consult that workflow for the executed test
results; this document does not substitute for them.

The mock smoke checks 30 reports from each controller, keyboard and mouse press
events, final releases, zero held keys, and an explicit `hardware_verified:false`
state. It does not emit operating-system input.

## Hardware acceptance still required

The following remain **NOT_RUN**: UB500 USB binding and firmware initialization,
left/right Bluetooth initialization and pairing, sustained report timing,
disconnect/reconnect with live controllers, Windows driver installation/loading,
VIIPER USB/IP attachment to the owned controller, actual keyboard/mouse output,
and coexistence/recovery with physical input devices. No 7.5 ms latency or
compatibility claim is made from these automated checks.

Keep Windows security policy unchanged. If provisioning is blocked, retain the
diagnostic and stop that setup attempt. Setup does not fall back to a broader
filter installation. See the main README for configuration and validation steps.

## Downloads

- `joycon2-bridge-v0.1.0-rc.1-windows-x64.zip`: application, native sidecar, four
  unchanged signed driver files, notices and manifest.
- `joycon2-bridge-v0.1.0-rc.1-corresponding-source.tar.gz`: exact committed project
  source, vendored Rust and VIIPER module sources, pinned upstream source and
  build instructions.
- `SHA256SUMS`: checksums for both archives.

The application executable itself is not Authenticode-signed by this project.
Upstream driver signature checks do not imply a signature on the application.
