# Joy-Con 2 Bridge v0.1.0-rc.2

Initial public candidate for the Python-free Windows x64 bridge.
**Physical hardware acceptance remains NOT_RUN.** This prerelease supports
review and controlled hardware validation. Its generated manifest identifies
the exact source commit and automated workflow run.

## Included

- Native Rust desktop application and background processing, with independent
  adapter/controller identities and an initial two-UB500 left/right setup.
- Versioned packed-motion decoding, explicit raw GATT/report-ID framing,
  uncertain-field preservation and deterministic controls/state-cleanup tests.
- Configurable keyboard/mouse mappings and VIIPER 0.10.0 output integration.
- Unchanged usbip-win2 0.9.8.1 signed components, pinned hashes and an explicit
  provisioning path limited to an application-owned virtual hub.
- A deterministic mock demonstration, read-only prerequisite diagnostics,
  original licenses and exact corresponding source with vendored Rust and
  VIIPER module dependencies.

There are no VR features in this release. The portable package excludes the
stock usbip installer and global root-hub filter INF. Driver provisioning uses
the application's scoped setup path.

## Changes before this public candidate

The decoder revision is `phase3-2026-12-15-zero-length-reset`. It adopts the
reviewed Phase3 distinction: a valid report envelope with motion length zero
clears motion orientation, tick and clock history and reseeds the next
quaternion. A nonempty four-byte motion block with duration zero produces no
samples and retains that history. Controller identity, session, report
sequencing, controls and raw bytes remain intact. The existing Phase2 density,
ratio and nominal 800 Hz calculations are unchanged.

This is an adopted decoder contract backed by regression tests. Historical
primary zero-length records occur at session starts; the change does not claim
a new controlled observation of a mid-session reset on hardware. Valid controls
remain usable when motion is unsupported or malformed, with motion diagnostics
preserved. Private capture corpora are not distributed.

The earlier rc.1 remains an unpublished historical draft. Its release job failed
while looking up the draft by tag. The rc.2 workflow creates a fresh draft,
selects its unique numeric release ID, verifies its exact commit and uploaded
hashes before publication, then checks the public receipt and actual Git tag.
It refuses existing candidate tags/releases and never reuses rc.1 assets.

## Automated evidence

Publication requires Linux and Windows formatting, Clippy, unit/integration
tests, deterministic two-controller mock smoke, AEL 0.2.0 checks, native Windows
GUI compilation, hash-verified extraction and Windows catalog/filter signature
checks. The release build uses an explicit Windows MSVC target and a static CRT.
CI inspects its actual PE imports and rejects unbundled MSVC/debug CRT DLLs.
This inspection does not remove the dependency on Windows system components.

The portable archive's `release-manifest.json` contains the source commit,
workflow URL, component hashes and hardware status. Read that workflow for
executed results; old rc.1 results do not establish rc.2 success. Publication
receipts and PE dependency output are retained as CI artifacts.

The mock smoke checks 30 reports from each controller, keyboard and mouse press
events, final releases, zero held keys and an explicit `hardware_verified:false`
state. It does not emit operating-system input.

## Hardware acceptance still required

The following remain **NOT_RUN**: UB500 USB binding and firmware initialization,
left/right Bluetooth initialization and pairing, sustained report timing,
disconnect/reconnect with live controllers, Windows driver installation/loading,
VIIPER USB/IP attachment to the owned controller, actual keyboard/mouse output,
and coexistence/recovery with physical input devices. Automated checks do not
establish 7.5 ms latency or hardware compatibility.

Keep Windows security policy unchanged. If provisioning is blocked, retain the
diagnostic and stop that setup attempt. Setup does not fall back to a broader
filter installation. See the main README for configuration and validation steps.

## Downloads

- `joycon2-bridge-v0.1.0-rc.2-windows-x64.zip`: application, native sidecar, four
  unchanged signed driver files, notices, review documentation and manifest.
- `joycon2-bridge-v0.1.0-rc.2-corresponding-source.tar.gz`: exact committed project
  source, vendored Rust and VIIPER module sources, pinned upstream source and
  build instructions matching the static CRT build.
- `SHA256SUMS`: checksums for both archives.

The application executable itself is not Authenticode-signed by this project.
Upstream driver signature checks do not imply a signature on the application.
