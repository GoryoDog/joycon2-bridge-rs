# Initial release acceptance register

This is the acceptance contract for the initial prerelease. The table identifies
the required evidence; a source implementation or test name is not an execution
result. Automated software results do not establish driver loading, physical input
delivery, or device coexistence.

## Current target: v0.1.0-rc.2

The current release target is **v0.1.0-rc.2**. Its fresh CI, archive verification,
and publication are **`NOT_RUN`** until evidence for its own source revision is
recorded. The earlier **v0.1.0-rc.1 draft was not published**; its execution
results below are retained as historical evidence and do not qualify RC2.

RC2 incorporates the reviewed motion boundary correction: raw GATT motion length
zero resets only motion/clock history and advances the motion epoch; a valid
four-byte duration-zero motion block retains that history. The next first
quaternion after a length-zero boundary seeds orientation without inventing a
cross-boundary gyro delta. Independent regressions cover both cases while keeping
valid controls, report provenance, and controller-session identity intact.
The AEL invariant is `motion_history_boundary`; its verifier bindings do not
substitute for executing those regressions.

## Historical RC1 execution evidence

Revision: [`74ae284dd75b461ee0e4982459c133623c8984a3`][revision].
Observed on 2026-12-15 JST in [workflow run `49369440874`][run].

| Evidence | Observed result |
| --- | --- |
| [Linux job `151937963381`][linux] | Passed formatting, Clippy with warnings denied, 85 workspace Rust tests, 2 driver-extractor tests, 11 Node packaging tests, deterministic CLI smoke, and byte-verified upstream driver extraction. |
| [Windows job `151937964094`][windows] | Passed formatting, Clippy with warnings denied, 89 workspace Rust tests, 2 driver-extractor tests, 11 Node packaging tests, the actual native GUI release build, deterministic CLI smoke, signed-file verification, and allowlisted runtime packaging. |
| [AEL 0.2.0 strict locked check in the Linux job][linux] | 48 entities; 0 active changes; 0 errors and 0 warnings; ownership/anchor coverage 189/189; 47/47 verifier anchors resolved. The ordinary check did not use `--yes`. Anchor resolution does not execute the tests; their execution is recorded separately above. |
| [Actual release PE dependency inspection][pe] | `dumpbin /DEPENDENTS` inspected the built `joycon2-bridge.exe`. No external MSVC or debug CRT DLL dependency was present. The build used `-C target-feature=+crt-static`; the conclusion comes from the resulting PE inspection, not the flag alone. |
| [Windows signature verification][windows] | `Get-AuthenticodeSignature` returned `Valid` for both `usbip2_ude.cat` and `usbip2_filter.sys`, with signer `Microsoft Windows Hardware Compatibility Publisher`. No driver was installed or loaded in this check. |
| [Native interface capture review](../design/verification.md) | Seven actual Linux egui/OpenGL captures and their metadata were reviewed. The 12 UI regression tests also passed within both workspace suites. Each capture identifies its simulated state. |

The Windows workspace count includes three real temporary-directory DACL tests
and one real owned-child job-lifecycle test that are absent from the Linux
workspace count. Both fragmented/nonblocking TCP regressions passed on Windows:
`fragmented_control_request_survives_inherited_nonblocking_socket` and
`accepted_nonblocking_socket_waits_for_delayed_and_fragmented_hid_input`.
The VIIPER lifecycle test used the official Rust client against a local mock
server and mock attachment inventory; it did not prove Windows HID delivery.

The PE report contains Windows system imports, including WinUSB, SetupAPI,
WinTrust and OpenGL32. It is evidence about direct imports in the built
application, not a clean-machine launch or physical-controller acceptance test.
The upstream catalog/filter trust result likewise does not establish Secure Boot
or HVCI loading, which remains HW-04.

`MOCK_VERIFIED` below means deterministic synthetic fixtures, a mock endpoint,
or a mock device inventory were exercised successfully in CI. `CI_VERIFIED`
identifies an actual build/tooling or Windows user-mode operation. Neither status
is `HARDWARE_VERIFIED`.

## Automated and mock acceptance — historical RC1 results

The following results apply only to the historical revision above. Every RC2
release gate requires a fresh result tied to the eventual RC2 revision.

| ID | Acceptance criterion | Required evidence | Historical RC1 execution evidence |
| --- | --- | --- | --- |
| AEL-01 | The canonical v0.2.0 schema compiles, owners do not overlap ambiguously, declared boundaries hold, and live bindings resolve. | Exact AEL version; strict check output; reviewed lock changes. | `CI_VERIFIED`: ordinary locked AEL gate passed in [Linux CI][linux]. |
| CORE-01 | Mappings preserve button transitions and accumulated mouse deltas under deterministic event sequences. | Targeted tests with independently specified expected actions. | `MOCK_VERIFIED`: 12 core tests and the engine pipeline tests passed in [Linux][linux] and [Windows][windows] CI. |
| CORE-02 | Disconnect, stop, and mapping changes release only inputs owned by the affected bridge sources. | Multi-source held-key and mouse-button regression tests. | `MOCK_VERIFIED`: core source-ownership/release regressions and engine stop tests passed in [Linux][linux] and [Windows][windows] CI. |
| CORE-03 | Expired, duplicate, or reordered observations cannot resurrect retired keys or replay relative motion after a queue delay. | Retired-source watermark and delayed-queue regression tests with caller-supplied timestamps. | `MOCK_VERIFIED`: core watermark and `delayed_queue_cannot_replay_old_presses_or_relative_motion` regressions passed in [Linux][linux] and [Windows][windows] CI. |
| CODEC-01 | Known report formats decode fixed expected values; unknown versions and truncated payloads return errors. | Synthetic or sanitized attributable fixtures and parser tests. | `MOCK_VERIFIED`: 16 codec tests passed in [Linux][linux] and [Windows][windows] CI, including malformed motion preserving valid control releases. |
| CODEC-02 | Raw GATT payload framing is distinct from report-ID-prefixed packets, and uncertain sensor values retain explicit provenance. | Framing and metadata regression tests. | `MOCK_VERIFIED`: explicit framing and configuration/provenance tests passed in [Linux][linux] and [Windows][windows] CI. |
| TRANS-01 | Each adapter has independent identity, lifecycle, and reconnect behavior; enumeration order cannot silently swap logical sides. | Mock inventory and interleaved reconnect tests. | `MOCK_VERIFIED`: physical-selector lease and interleaved reconnect tests passed within the 20 transport tests in [Linux][linux] and [Windows][windows] CI. Real adapters remain HW-01/HW-02. |
| TRANS-02 | Transport errors are propagated, stale handles are retired, and mocks cannot silently select real hardware. | Deterministic transport-failure tests and backend selection tests. | `MOCK_VERIFIED`: scripted HCI status/firmware failure, cancellation and explicit backend checks passed in [Linux][linux] and [Windows][windows] CI. Actual USB handle recovery remains HW-03. |
| OUT-01 | VIIPER endpoints are loopback-only; automatic first-interface attachment is disabled in managed mode. | Configuration validation and mocked API/attachment tests. | `MOCK_VERIFIED`: output configuration and four mock TCP protocol tests passed in [Linux][linux] and [Windows][windows] CI; the managed process arguments were reviewed. |
| OUT-02 | Attachment and filter plans require a recorded owned virtual controller/hub and reject physical or ambiguous targets. | Mock inventories covering foreign controllers, foreign hubs, missing ownership, and existing global installations. | `MOCK_VERIFIED`: exact-instance, ownership, foreign-device and global-installation rejection tests passed in [Linux][linux] and [Windows][windows] CI. Actual provisioning remains HW-04/HW-05. |
| OUT-03 | Provisioning never edits signed INF files, imports certificates, enables test signing, or falls back to the global vendor installer. | Install-plan tests and release source review. | `MOCK_VERIFIED` for plan restrictions; `CI_VERIFIED` for four unchanged extracted file hashes and Windows catalog/filter trust. [Linux][linux] and [Windows][windows] passed. The provisioning executor was not run; HW-04 remains `NOT_RUN`. |
| OUT-04 | Upgrade, removal, and rollback affect only owned resources while preserving shared driver packages in use. | Ownership/rollback regression tests; explicit unsupported-operation results. | `MOCK_VERIFIED` for ownership/removal plans, absent-device ledger finalization, and refusal to upgrade foreign shared drivers in [Linux][linux] and [Windows][windows] CI. Actual install/upgrade/removal and rollback execution remain `NOT_RUN` under HW-05. |
| OUT-05 | Abrupt disposal of the application-owned Windows job terminates only its child sidecar; normal cleanup reports uncertainty if HID delivery cannot be established. | Windows subprocess job-lifecycle test plus mock TCP cleanup tests; actual HID release remains HW-03/HW-06. | `CI_VERIFIED` for the owned-child Windows job test; `MOCK_VERIFIED` for normal and partial-failure TCP cleanup in [Windows CI][windows]. Actual held-input release remains `NOT_RUN` under HW-03/HW-06. |
| APP-01 | GUI actions control the engine through explicit lifecycle state, and GUI redraw does not run input acquisition. | Engine mock integration tests and Windows build. | `MOCK_VERIFIED` for engine/UI separation and lifecycle; `CI_VERIFIED` for the native Windows executable build. [Linux][linux] and [Windows][windows] passed. |
| APP-02 | Local control rejects unauthenticated messages; Windows state permits only the user, SYSTEM, and Administrators and refuses unsupported or unrelated directories. | Local TCP authentication test and Windows temporary-directory DACL tests, including a deliberately broadened ACL. | `CI_VERIFIED`: real loopback authentication/fragmentation tests and all three Windows temporary-directory DACL tests passed in [Windows CI][windows]. |
| APP-03 | Output errors become terminal; recording-flush failures still finalize lifecycle; failed saves remain dirty and final settings persist on normal shutdown. | Injected output/disk-failure tests and separate-process stop/persistence integration test. | `MOCK_VERIFIED` for injected failures; `CI_VERIFIED` for separate-process stop/settings persistence in [Linux][linux] and [Windows][windows] CI. |
| UI-01 | The native interface follows the approved white/light-gray direction, supports keyboard operation and reduced motion, and clearly labels simulated previews. | UI regression tests and rendered screenshots from actual egui windows at recorded sizes/scales; hardware state remains distinct. | `CI_VERIFIED` for 12 UI tests on both platforms; seven actual Linux native captures reviewed in the [UI evidence record](../design/verification.md). Windows interactive accessibility/display behavior and connected hardware remain unverified. |
| REL-01 | Formatting, lint, Rust tests, Windows build/tests, and AEL gates pass for the release revision. | CI logs and source revision. | `CI_VERIFIED`: all listed gates passed at [revision 74ae284][revision] in [Linux][linux] and [Windows][windows] CI. |
| REL-02 | Package contents follow an explicit allowlist, include licenses/provenance, and have reproducible checksums. | Package inventory, checksum artifact, release notes, source revision. | RC1 runtime/source archive checks, 11 packaging tests, and its original draft's three-asset receipt verification passed. RC1 was not published and is superseded by RC2. RC2 archive, receipt, and publication checks remain `NOT_RUN`. |

[revision]: https://github.com/GoryoDog/joycon2-bridge-rs/commit/74ae284dd75b461ee0e4982459c133623c8984a3
[run]: https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49369440874
[linux]: https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49369440874/job/151937963381
[windows]: https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49369440874/job/151937964094
[pe]: https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49369440874/artifacts/16798603849

## Hardware acceptance

All cases below are **NOT_RUN** in the build environment. A prerelease must retain
this limitation until the individual case is performed and evidence is recorded.

| ID | Acceptance criterion | Required environment and observations | Status |
| --- | --- | --- | --- |
| HW-01 | Two intended UB500 adapters initialize and bind to stable, separately identifiable transport endpoints. | Windows build; adapter hardware/firmware revisions; binding inventory before and after; no unrelated binding changes. | `NOT_RUN` |
| HW-02 | One left and one right Joy-Con 2 connect independently and produce validated buttons, sticks, and configured mouse input. | Controller revisions; captured sanitized reports; observed input checks per side. | `NOT_RUN` |
| HW-03 | Repeated disconnect/reconnect and application restart restore fresh handles without cross-routing or stuck input. | Scenario counts; lifecycle log; observable held-input release and recovery. | `NOT_RUN` |
| HW-04 | Owned-hub provisioning loads unchanged signed upstream drivers without test certificates or security-policy changes. | Exact package hashes; driver signer/load state; owned instance IDs; Secure Boot and HVCI states as observed. | `NOT_RUN` |
| HW-05 | Scoped filter install, upgrade, and removal preserve unrelated physical and virtual USB devices. | Device inventory before/after; shared-client scenarios; ordinary keyboard/mouse operation; rollback observation. | `NOT_RUN` |
| HW-06 | VIIPER keyboard and mouse reports arrive through the intended owned virtual controller. | Explicit controller identity; endpoint configuration; observed key, button, wheel, and motion behavior. | `NOT_RUN` |
| HW-07 | Sustained acquisition and output remain stable under GUI activity and reconnects. | Sample rates, dropped/invalid reports, queue bounds, latency distribution, CPU/memory, test duration. | `NOT_RUN` |
| HW-08 | A clean supported Windows machine runs the packaged native application without a Python installation. | Package hash; native dependency inventory; application launch and connected input observation. | `NOT_RUN` |

No particular controller report rate or end-to-end latency is asserted by this
register. Record workload and measurement methodology before comparing with any
earlier implementation. The earlier G600 incident is not diagnosed or declared
fixed by this release; general device coexistence remains a hardware acceptance
case, and the deferred investigation is outside implementation scope.

## Result record template

```text
Acceptance ID:
Status: IMPLEMENTED | MOCK_VERIFIED | CI_VERIFIED | HARDWARE_VERIFIED | NOT_RUN | BLOCKED | FAIL
Source revision:
Date and time with timezone:
Operating system and tool versions:
Device and firmware revisions, if applicable:
Command or reproducible procedure:
Expected result:
Observed result:
Evidence file, hash, or CI URL:
Remaining limitation or concrete blocker:
```

Do not publish pairing keys, device addresses, private captures, credentials, or
personal logs as evidence. Use synthetic or reviewed sanitized fixtures and
publish enough environment detail to interpret the result without personal data.
