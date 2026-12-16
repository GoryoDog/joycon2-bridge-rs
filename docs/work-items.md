# Initial release work items

Owner authorization: 2026-12-15, initial Windows bridge, CI and release deployment.

| ID | Work | Owner | Status |
| --- | --- | --- | --- |
| JC2-001 | AEL specification and acceptance contracts | Output/spec | CI_VERIFIED |
| JC2-002 | Reviewed Phase2 numerical codec, Phase3 boundaries and regression fixtures | Protocol + Transport | CI_VERIFIED (mocks) |
| JC2-003 | Dual-adapter raw USB HCI/BLE transport | Transport | CI_VERIFIED (mocks and native Windows build) |
| JC2-004 | Canonical model, configuration and source-aware mapping | Integrator | CI_VERIFIED (mocks) |
| JC2-005 | VIIPER output and scoped Windows installation | Output/spec | CI_VERIFIED (mocks and native Windows build) |
| JC2-006 | Background runtime, IPC and CLI | Integrator | CI_VERIFIED (mocks) |
| JC2-006-UI | Native liquid GUI, English skill, rendered review | Transport/UI + Integrator | CI_VERIFIED / NATIVE_RENDER_REVIEWED |
| JC2-007 | Deterministic integration tests and Windows CI | Protocol/release + Integrator | CI_VERIFIED (RC2 `91165cc`) |
| JC2-008 | Review, package and publish prerelease | Protocol/release + Integrator | PUBLISHED_PRERELEASE (RC2 `91165cc`) |
| JC2-HW | Two UB500 + L/R + physical G600 acceptance | Owner hardware | NOT_RUN |

Workers do not change another owner's files without a handoff. The integrator alone
updates this record, shared APIs, manifests, the dependency lock and publication.

## Follow-up research

| ID | Work | Owner | Status |
| --- | --- | --- | --- |
| JC2-009 | [Input report algorithms](research/joycon2-reports.md) and [evidence register](research/report-evidence.md) | Integrator | Documented. Open investigations in [#1](https://github.com/GoryoDog/joycon2-bridge-rs/issues/1). Hardware acceptance remains NOT_RUN. |

## Historical RC2 result

[Public prerelease v0.1.0-rc.2](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.2)
uses source `91165cc167bf3b8b840ad9cc14985d762f3be93f`.
[Workflow 49376372561](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49376372561)
completed all four jobs successfully: Linux validation, Windows validation and
runtime packaging, corresponding source, and verified publication. The rc.1
candidate remains unpublished. The later documentation-only completion commit
records these observed results and does not retag or rebuild the release.

Physical acceptance, including G600 / G HUB coexistence, remains `NOT_RUN`; this
release completes software implementation, automated acceptance and distribution.

## RC3

| ID | Scope | Owner | Hardware |
| --- | --- | --- | --- |
| JC2-010 | Integrated 03 P0 model and phase metadata | Codec | NOT_RUN |
| JC2-011 | Exact-instance inbox WinUSB switch and restore | Windows | NOT_RUN |
| JC2-012 | Native confirmation, assignment and verification | UI | NOT_RUN |
| JC2-013 | Capture/replay, transport correlation, elevation, AEL and installer | Integrator | NOT_RUN |
| JC2-014 | Integrated 04 numeric export and per-peer calibration | Codec + UI + Integrator | NOT_RUN |

[RC3](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.3)
is published. Software and installer checks for JC2-010 through JC2-014
passed in [run 49461518077](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49461518077).
See [validation](validation.md) for the hardware boundary.

## RC4

| ID | Scope | Owner | Physical checks |
| --- | --- | --- | --- |
| JC2-015 | Machine binding records and recovery | Adapter worker | NOT_RUN |
| JC2-016 | Virtual device ownership and removal | Output worker | NOT_RUN |
| JC2-017 | Private profile purge | Storage worker | NOT_RUN |
| JC2-018 | Installed Apps choices, orchestration, CI, AEL and release | Integrator | NOT_RUN |

JC2-015 through JC2-018 are published in [RC4](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.4).
See [validation](validation.md) for the tested commit, CI and hardware limits.

## RC5

| ID | Work | Owner | Status |
| --- | --- | --- | --- |
| JC2-R5-1 | Integrated 04 comparison, rest estimator and replay tools | Protocol | MOCK_VERIFIED + offline comparison |
| JC2-R5-2 | Switch 2 Pro stream, feedback and synthetic USB/IP host | Output | MOCK_VERIFIED + native Linux sidecar |
| JC2-R5-3 | Profile and calibration controls, previews and named presets | UI | MOCK_VERIFIED + native render review |
| JC2-R5-4 | Routing, magnetic worker, calibration lifecycle, AEL and packaging | Integrator | IMPLEMENTED |
| JC2-R5-HW | Physical L/R, firmware, optical tracking, Steam Input and G600 | Hardware | NOT_RUN |

[RC5 validation](validation.md) records CI_VERIFIED software,
PUBLISHED_PRERELEASE and the artifact audit for `a3ee911`.
Hardware acceptance remains NOT_RUN.

## UB500 discovery and VIIPER installation

The integrator owns the Windows inventory, setup UI, installer, packaging checks
and documentation for this change. Physical multi-radio and driver checks remain NOT_RUN.

Local checks on the candidate based on `294c3e7` with Rust 1.100.1:

- `cargo test --locked --workspace --all-targets` passed 140 tests. The additional
  ignored `native_viiper_three_stream_smoke` passed separately with the hash-checked
  Linux VIIPER 0.10.0 executable and a synthetic USB/IP host.
- Workspace Clippy with `--all-targets --locked -- -D warnings` passed on Linux
  and with `--target x86_64-pc-windows-msvc`. Formatting, the two extractor tests,
  17 Node packaging checks and the CLI smoke passed.
- [Native UI review](design/verification.md#ub500-warning-and-setup-visibility).
  The Windows installer default path, real UB500 warning state, UAC, binding,
  coexistence and recovery require physical Windows acceptance.

## RC6 release preparation

The integrator owns RC6 packaging and publication. [PR #2](https://github.com/GoryoDog/joycon2-bridge-rs/pull/2)
was merged in `a7a3a16` after [Linux and Windows CI](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49479982270)
passed. The Windows smoke test skips physical and virtual driver changes.
Actual device acceptance remains NOT_RUN.

[RC6](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.6)
is PUBLISHED_PRERELEASE. The [validation record](validation.md) links the four
successful jobs, public asset audit and outstanding hardware checks.

## RC7 setup corrections

The integrator owns the shared Windows executor, radio receipts, GUI, AEL,
verification and prerelease from main f844cca. Linux workspace tests passed
(143) plus the separate VIIPER synthetic host test and both extractor tests.
The signed usbip2_ude.inf from the RC6 runtime reports DriverVer 12.1.30.403.
The release label 0.9.8.1 stays in the bundle and v1 ledger. See the
[native selection check](design/verification.md#rc7-controller-selection).
Physical binding, recovery, virtual device creation and interoperability remain NOT_RUN.

[RC7](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.7)
is PUBLISHED_PRERELEASE. See the [validation record](validation.md) for CI,
published artifact verification and outstanding physical acceptance.

## RC8 · discovery and independent recovery

The integrator owns transport, engine regression tests, native UI, AEL, packaging
and publication on the RC7 validation tree fbb5191. MOCK_VERIFIED on Linux with
152 workspace tests, including cold and warm HCI transactions, simultaneous
scan completion, cancellation, reconnect filtering and single-side input release.
The separate native VIIPER synthetic host test, bundle verification and two
extractor tests passed. [Screen review](design/verification.md#rc8-continuous-discovery).
Hardware acceptance remains NOT_RUN.

[RC8](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.8) is PUBLISHED_PRERELEASE at `e674c41`. Windows and Linux checks and the release artifact audit are CI_VERIFIED. See the [validation record](validation.md) for coverage and outstanding hardware checks.

## RC9 · Joy-Con 2 startup report selection

Integrator owns transport, runtime diagnostics, AEL, docs and release from
caab03c. RC8 could negotiate a link but abort on 0x03/0x0a before any input.
The new profiles use the side-specific input ID and request the first player
light only after receiving packed data. MOCK_VERIFIED on Linux with 155
workspace tests, two extractor tests and the separate VIIPER and driver
bundle checks. No user logs or device identifiers are distributed. Physical
streaming, indicator behavior and recovery remain NOT_RUN for RC9.

[RC9](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.9) is PUBLISHED_PRERELEASE at `f5f10b1`. Windows and Linux checks and the release artifact audit are CI_VERIFIED. See the [validation record](validation.md) for outstanding physical acceptance.

## RC10 connection stability and output

| ID | Work | Owner | Status |
| --- | --- | --- | --- |
| JC2-R10-1 | Per-link notification restart, saved-peer fallback and retained failure detail | Integrator | CI_VERIFIED (mocks) |
| JC2-R10-2 | Two Joy-Con HID endpoints, scoped rollback and simulated USB/IP imports | Integrator | CI_VERIFIED (mocks) + native Linux sidecar |
| JC2-R10-3 | Motion preference, saved profile migration and Output selector | Integrator | CI_VERIFIED (mocks) / NATIVE_RENDER_REVIEWED |
| JC2-R10-HW | Sustained dual radio run, driver enumeration, Steam pairing and motion, G600 | Hardware | NOT_RUN |

[RC10](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.10) is PUBLISHED_PRERELEASE at `9bbc8e2`. The [validation record](validation.md) covers release checks and identifies the physical tests still needed.

## RC11 input continuity

| ID | Work | Owner | Status |
| --- | --- | --- | --- |
| JC2-R11-1 | Isolate passive automatic fitting from manual report mode changes | Integrator | CI_VERIFIED (mocks) |
| JC2-R11-2 | Measure accepted input per side and show BLE interval separately | Integrator | CI_VERIFIED (mocks) / NATIVE_RENDER_REVIEWED |
| JC2-R11-HW | Sustained simultaneous radio input and optional common notifications | Hardware | NOT_RUN |

[RC11](https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.11) is PUBLISHED_PRERELEASE at `4a721ee`. See the [validation record](validation.md) for the simulated comparison and outstanding hardware checks.

## RC12 · 2026-12-16

Integrator owns transport, output, GUI, runtime, AEL, tests and packaging for the
[one-hour P0–P2 session](trial.md). MOCK_VERIFIED for the v26 wire layout and
accelerated phase schedule. Physical dual-radio acceptance remains NOT_RUN.

## RC13 · 2026-12-16

Integrator owns targeted radio recovery, reviewed wake registration, paired HID
publication, pressure diagnostics, AEL and release packaging. Mock checks cover
identity, reply framing, review expiry, button bursts and the output path.
Hardware checks remain NOT_RUN for RC13. Keep private trial data out of Git.

## RC14 · 2026-12-16

Arm local capture before startup, accept recording commands throughout a trial,
and separate startup notifications from those near sustained side traffic.
Keep the 5 ms trial schedule unchanged. Hardware validation remains NOT_RUN.

## Adaptive common-report diagnostic
Integrator owns the isolated dual-radio transport probe, app entry point, tests, AEL and trial documentation. No calibration or normal engine changes.

Base f6011834eaf91a2041c4274372e98edb6540f282. Linux Rust 1.100.1
MOCK_VERIFIED with cargo test --workspace --locked (180 passed, two ignored),
cargo clippy --workspace --all-targets --locked -- -D warnings, and cargo check
--workspace --all-targets --locked --target x86_64-pc-windows-msvc.
Physical report routing, throughput and recovery remain NOT_RUN.

## Guided 90-second 05 comparison
Integrator owns the dual-radio capture, timed notification switching, local analysis,
GUI and CLI, documentation and verification. Isolated from mapping and HID output.

PR 3 base b534a5e3f7c163901dfd6c6814a2284993c3708d. Linux MOCK_VERIFIED
with cargo test --workspace --all-targets --locked (182 passed, two ignored).
Clippy and Windows MSVC cross-check passed. Live 90-second capture NOT_RUN.

## RC15 · Button wake and 05

Integrator owns the protocol worker, native scan and notification timing,
Diagnostics, CLI, evidence and release. Reuse the two experiments from PR #3.
Observe only the saved peer and redact the target. Keep registration separate.
Physical button wake, 05 switching and radio restoration remain NOT_RUN.

Local MOCK_VERIFIED on the PR 3 tree 83bf99a7 with RC15 changes. 186 Rust
workspace tests passed, two ignored. Two extractor and 17 Node tests passed.
Linux and Windows MSVC target Clippy passed with warnings denied. CLI output
smoke and compact wake prompt checks passed. CI is required for publication.

## RC16

Button and SYNC windows, pairing readback, challenge verification and an opt-in v28 rate control before the 05 comparison. Local Linux workspace 192 passed, packaging 17 passed, extractor 2 passed, mock smoke passed. Windows hardware NOT_RUN. See docs/trial.md.

## RC17
Integrator owns the isolated common-input soak, codec, transport, output counters, GUI, contracts, validation and release files. Preserve independent mapping changes.

Local checks passed with cargo test --workspace --all-targets --locked (200), extractor (2), packaging (17), mock smoke, Linux and MSVC clippy. Physical 05 soak, host wake, 400 Hz and Steam acceptance remain NOT_RUN.

## Optical stick controls

Integrator owns core mapping, model and settings, output button conversion,
native binding selectors, AEL and verification for this change on 450438ff.

Optical mouse uses right up/down for scroll, left/right for Back/Forward and
press for middle click unless already customized. Direction bindings on either
side replace that stick's WASD or pointer fallback in Keys & mouse. Optical mode
keeps the left gamepad. Tilt must dominate the other axis for 24 ms at 45% of
nominal range or the configured dead zone if higher. Press cancels pending and
held tilt until release within 25% of center. Wheel repeat starts at 300 ms
and continues every 90 ms on fresh reports.

MOCK_VERIFIED with cargo test --workspace --all-targets --locked (197 passed,
two ignored), cargo fmt --all -- --check and workspace Clippy with warnings
denied on Linux and x86_64-pc-windows-msvc. Node packaging tests passed (17).
Physical stick travel, Windows mouse delivery and click wobble are NOT_RUN.

## RC18

Integrator owns PR #4 integration, wake registration, feedback, common trial calibration timing, contracts and deployment.

## RC18

Integrate PR #4 with the RC17 soak. Check a single pairing commit and first input, bound per-side feedback and distinguish USB requests from BLE delivery. Accept late movement during the full minute of rotation. Local mock and layout checks passed. Hardware NOT_RUN.

## RC19

Integrator owns output pacing, telemetry, transport recovery, magnetic diagnostics and release. RC18 owner confirmed button wake and bilateral vibration. Preserve those paths. RC19 local workspace tests and two-pad loopback are MOCK_VERIFIED. Windows host polling, initial link reliability and physical calibration remain NOT_RUN for this revision.

## RC20

Integrator owns paired angular velocity, 05 rest correction, HID evidence, link recovery, sweep continuity, guidance and release. Synthetic loss, independent controls and dual-loopback checks are local mock evidence. No user captures are distributed. Physical Steam gyro routing, calibration and recovery require RC20 hardware confirmation.
