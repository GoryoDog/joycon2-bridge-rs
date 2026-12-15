# Initial architecture

The canonical contract is [`.ael/system.k`](../.ael/system.k), authored with
Agentic Engineering Language 0.2.0. This document explains that contract. Changes
to ownership, interfaces, invariants or scope start in AEL and are reviewed with
their implementation and meaningful test bindings.

## Process and component boundaries

```mermaid
flowchart TD
    UI["Native Rust GUI"] -->|"authenticated local control"| Engine["Rust engine process"]
    USB["Selected USB adapters"] --> Transport["jc2-transport: independent workers"]
    Transport -->|"timestamped raw reports"| Engine
    Engine --> Codec["jc2-codec: decoder per controller"]
    Codec --> Core["jc2-core: source-aware mapping"]
    Core --> Output["jc2-output: virtual HID session"]
    Output --> VIIPER["VIIPER native sidecar"]
    VIIPER -->|"loopback USB/IP"| Owned["Owned virtual controller and hub"]
    Output -->|"two loopback USB/IP endpoints"| Owned
    Owned --> HID["Joy-Con L, Joy-Con R, keyboard and mouse"]
    Setup["Explicit elevated setup helper"] --> Owned
```

The GUI is not in the input data path. It makes bounded control requests from a
background job, displays snapshots, and can exit without taking down acquisition.
The engine holds the state-directory lock, starts one acquisition worker per
configured controller, owns decoder and mapping state, and owns the output
session. It requests worker cancellation, releases and neutralizes generated
input, joins the workers, then retires its control endpoint. The VIIPER child is
separately contained in a Windows job so
the owned sidecar terminates if its engine process is lost.

The normal engine never installs drivers. The user starts the setup helper
explicitly. Its elevation, inventory, immutable package verification, ownership
ledger and exact device plan are separate from ordinary report handling.

## Crate contracts

| Crate | Owns | Boundary |
| --- | --- | --- |
| `jc2-core` | IDs, configuration, canonical controls, operating modes and source-aware input mapping | Pure deterministic code; no USB, UI or Windows API dependencies |
| `jc2-codec` | Raw framing, control extraction, packed motion, provenance, per-controller motion history | Decodes supplied bytes; never enumerates hardware or emits input |
| `jc2-transport` | Device enumeration, normal HCI initialization, GATT profiles, scans, link lifecycle and mock adapters | Produces raw reports and link events; no application decoding dependency |
| `jc2-output` | VIIPER session, USB/IP attachment, signed material validation, owned-hub planning and Windows executor | Emits canonical events and performs explicitly requested setup only |
| `jc2-app` | Process lifecycle, local control, persistence, calibration policy, CLI and native GUI | Composes the other crates; GUI redraw performs no acquisition/output work |

## Identities and expansion

Adapters and controllers have separate stable logical IDs. Each adapter also has
an exact discovery selector, and each controller has an explicit Bluetooth peer
address and address kind. Enumeration position is never identity. Configuration
uses collections, not two-element arrays; a test validates twelve logical
adapter/controller pairs.

The initial transport policy is **one controller per adapter**. The default
configuration contains L/R and two adapters, but the worker registry, decoder
registry, snapshots and source ownership all use IDs. Future support for several
controllers on one radio changes the transport allocation policy; it does not
require combining unrelated decoder states. Future non-Realtek adapters add
initialization profiles with their own evidence rather than inheriting an
unverified UB500 claim.

## Raw HCI and changing report interpretations

Windows acquisition uses an explicitly selected WinUSB-accessible adapter through
`nusb`, `bt-hci-usb` and Trouble. Normal RTL8761BU initialization reads the matching
vendor epatch variant and configuration; no controller firmware modification is
part of this architecture. UUID discovery and versioned GATT profiles keep ATT
handles separate from stable protocol identifiers. Link interval and negotiated
MTU are observations, not promises of sensor/report frequency.

Each decoder receives `RawReport` with logical adapter/controller IDs, side,
explicit framing and a monotonic host timestamp. It keeps the raw bytes and
unknown fields. Valid button releases survive a malformed motion section.
Motion history commits only when the full motion section validates.

The current decoder is
`unified04-2026-12-15-rest-v1`. It retains the reviewed density mapping
(acceleration bit 0, gyro bit 1). A zero-length motion envelope resets only motion
history; a valid four-byte zero-duration block retains that history. The first
quaternion after a zero-length boundary seeds a new motion epoch without deriving
a rotation from the preceding epoch. These distinct behaviors are covered by
left/right regressions. The correction, source revision,
configuration response, intervals and unconfirmed meanings are described in
[the codec contract](research/codec.md). The engine uses reported codec sample
intervals for gyro displacement and does not replace them with GUI frame time.
Three-second [rest calibration](research/accuracy.md) uses interval weights.
A manual reference is persistent. Optional automatic refinement lasts one connection.
[Magnetic calibration](research/calibration.md) isolates common 0x05 reports from
the packed decoder. Only the selected worker switches reports during a sweep.
The fit is diagnostic and never changes aiming, pose or virtual IMU data. The engine does not fuse interval-start acceleration with an assumed
end-orientation reference; no such reference is asserted by the current model.

The [report analysis guide](research/joycon2-reports.md) connects the wire
layout to the Rust implementation. The [evidence register](research/report-evidence.md)
tracks which sensor interpretations still require independent observations.

To revise the interpretation, change the versioned codec/profile, add independent
expected vectors, run the conformance and replay tests, and record the new
evidence in AEL. Private captures remain local. Public CI uses synthetic and
attributable public vectors.

## Timing and input ownership

The [virtual Joy-Con pair](research/pad.md) preserves physical ownership of sticks,
rail buttons and other controls. Paired mode mirrors the selected motion source
(right by default) with fallback after source retirement. Independent mode
keeps motion separate. A missing or invalid gyro
interval sends zero angular velocity. Optical mode retains the left gamepad
and routes right optical deltas and clicks. Custom presets reuse the desktop
mapping, leaving per-peer calibration and sampling permissions untouched.
All streams stay attached to the owned controller. A change of profile retires
cached inputs before accepting new data. A legacy mapping defaults to desktop output.

Key and mouse-button state is aggregated across active sources. Releasing one
source cannot release a key still owned by another. Relative movement is consumed
once and accumulated with fractional remainders. Duplicate and older observations
are rejected using retained watermarks, including after source retirement.

The runtime checks queued report age before decoding/mapping it. A stalled sink
cannot produce a delayed burst of old button presses or mouse motion. The default
input timeout is 500 ms, independently of the GUI polling interval. Disconnect,
reconnect, timeout, pause and shutdown explicitly retire appropriate state.
An output failure latches the session terminally; it cannot continue silently
with a retired sink. Cleanup records its actual success even when capture flush
or configuration persistence fails.

## Local control and persistence

The engine publishes an ephemeral loopback endpoint and a fresh random token in
its private application state directory. Requests and responses are bounded and
timed. Windows directory ACLs and Unix permissions protect that endpoint.
The UI sends mode, mapping, calibration, recording and stop commands; raw input
does not travel through the GUI control connection.

Configuration writes use a unique, exclusively created temporary file, a flushed
complete serialization and atomic replacement. Dirty state is cleared only on
successful persistence and is flushed during shutdown. Recording is opt-in and
written locally. Replay uses an in-memory sink and never emits OS input.

## Virtual HID and the filter boundary

VIIPER is the existing native Go server, using its official Rust client and binary
streams. Both server endpoints are loopback-only. Automatic attachment is
disabled. Rust attaches the virtual devices through the exact interface of the
recorded managed USB/IP controller rather than choosing the first enumerated
controller.

The build/release path extracts four hash-pinned upstream driver files without
executing the installer. Runtime setup verifies those bundled files and their
Windows trust/catalog relationships, then registers only owned device instances.
Filter configuration is scoped to the owned virtual
root hub. No USB class filter, physical root-hub filter, INF modification, test
certificate or boot-policy change is part of provisioning. Foreign or ambiguous
inventory and shared-driver version mismatches block the operation. Ownership
evidence survives a removal that requires a restart.

The scoped design reduces the set of devices this installer changes. It does not
diagnose the historical G600 incident or establish physical coexistence. Those
claims require the acceptance cases in [the register](ael/acceptance.md).

## Native visual design

The English `joycon2-native-liquid-design` skill adapts the requested Google
Gemini frontend workflow to Rust/egui. Its implementation contract is
[native-ui.md](design/native-ui.md): measured white/light-gray surfaces, restrained
glass, real controls, one principal motion per control, exact spring parameters,
keyboard access, and motion/transparency preferences. Review images are rendered
by the actual native app using explicitly simulated display state. They are not
claims that devices were connected during capture.

## RC3 adapter setup and motion evidence

The Inno Setup installer stages the hash-checked Windows payload in Program Files.
It creates a Start menu entry. By default the installer requests owned virtual output setup. Physical radios require individual confirmation.
The UI requires a unique selected radio, visible confirmation, and an idle engine.
The helper runs the same executable with an explicit WinUSB subcommand via UAC,
reopens the exact instance and selects the signed inbox WinUSB model or the recorded signed Bluetooth model.
The helper returns a request-specific receipt. A required restart blocks further
work in that GUI session. Subsequent discovery and ordinary-user scanning remain
separate checks. A port-bound ID cannot distinguish identical replacements in
the same physical port. Keep the selected device attached through confirmation.

The active GATT transaction checks command and subcommand per the
[pinned header and 0x11 examples](https://github.com/ndeadly/switch2_controller_research/blob/a3306b473acff0d6844fb1e288883a3940df0baf/commands.md).
Recording v2 emits a header, explicit per-peer bias state and changes, effective raw configuration responses, accepted
reports and source-specific timeout or disconnect boundaries. Replay also
accepts v1 and legacy report-only JSONL. A changed GUI peer clears that side’s bias. The opt-in motion export includes calibrated and uncalibrated values, validity and timing. The Integrated 04 rotVel scale is diagnostic only. A stale stream clears history within the
same connection. Disconnect also discards the previous reported settings.
The optional P0 comparison runs only in offline analysis. The selected
candidate never replaces the received quaternion or generates HID events.

## RC4 uninstall and recovery

The Inno uninstaller checks the application mutex and runs the hash-checked
installed executable at usUninstall, before removing program files. The
uninstall-cleanup entry point rejects profile and path overrides. Its private
state guard and engine lock span inventory, adapter restoration, virtual
device cleanup and optional personal file removal. The exit contract is
0 for completion, 10 for state conflicts, 11 for virtual output, 12 for
adapters, 13 for reboot and 14 for data cleanup. All failures abort uninstall.
Interactive program-only removal skips the helper and preserves all state.

The native HKLM\SOFTWARE\GoryoDog\JoyCon2Bridge\Bindings key records
one value per exact adapter ID. Inbox bindings retain the legacy DWORD. OEM BTHUSB uses a bounded REG_BINARY record containing the phase, published name, hardware model and SHA-256. The CLI can assert a current name but cannot supply a driver path. Binding intent (1) precedes a switch, OS
acceptance (2) permits restoration, and accepted restore (3) awaits Bluetooth
verification. A machine mutex serializes updates. A verified original Bluetooth
binding retires the receipt even for a parked radio. Missing devices, changed
drivers and uncertain mutations preserve recovery evidence. Unrecorded RC3
adapters require manual selection. The same instance ID may be reused if an
identical radio replaces one at the same port.

The per-user output ledger must agree with Windows ownership, identity, driver
pins, ancestry and live imports. A second check guards removal. Only verified
absence of both nodes including phantom devices permits deletion of the pinned
ledger file. Shared services and packages remain. Retained settings cannot
substitute for the ledger. Purge targets known files via checked handles with
no linked paths. Each deletion is final and a partial failure can be retried.

## Continuous discovery and recovery

Setup starts an independent worker per selected radio. A bounded event queue feeds
a watch channel per side with up to 32 candidates. A unique open candidate or
the saved address and type is selected after a 650 ms observation window.
The UI waits for all workers to stop and release their USB leases before saving
and starting the engine. Manual cancellation or an error disarms that start.

While running, link loss or stalled reports retire only that source's held input.
After the retry delay the affected worker opens fresh handles and passively scans
for its configured peer. It disables scanning before initiating the connection,
renegotiating MTU and reinitializing GATT. Recovery runs independently of GUI
polling and the other radio. Engine stop cancels the wait. Unsupported firmware
and configuration errors remain terminal.

## Input startup and player light

Physical report selection (0x03/0x0a) uses the UUID-matched side ID during startup
and on return from common input. The controller may already provide its power-on
default. Only an explicit 0x02 response to that startup selector permits waiting
for this default. The bridge records the response, keeps the first-input timeout,
and requires a 63-byte notification on the configured side handle. An ACK or
a common report cannot mark the side streaming. A timeout restarts recovery.
Other startup failures and calibration selection remain strict.

After the first matching packet the worker schedules one write without response
for player 1 on each half. Polling this write alongside input keeps the reader
active. Neither an LED reply nor a write error can disconnect the input stream.
The virtual controller report format and driver provisioning are unchanged.
