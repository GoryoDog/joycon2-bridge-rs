# Initial release acceptance register

This is the acceptance contract for the initial prerelease. The table identifies
the required evidence; a source implementation or test name is not an execution
result. Automated software results do not establish driver loading, physical input
delivery, or device coexistence.

## RC3 additions

The [RC3 validation record](../validation.md) records CI_VERIFIED software
and installer results. Every physical check remains NOT_RUN.

Motion provenance requires endpoint comparison, unchanged HID events,
rejection of late 0x11/01 replies for 0x11/03, and replay of configuration
and session boundaries. Explicit adapter setup requires a single verified
inbox target, no changes during preview or concurrent engine operation,
and a result tied to the chosen adapter. CI must install the actual runtime,
compare payload hashes, run the installed mock and uninstall without
driver changes. HW09 remains NOT_RUN for the actual Bluetooth to WinUSB
transition, ordinary-user scan, restoration, and checking the untouched
second adapter and G600 at each step.

## Historical prerelease v0.1.0-rc.2

[v0.1.0-rc.2][release] is a published prerelease. Its fresh Linux/Windows software
gates, uploaded-asset receipts, and exact published tag are **`CI_VERIFIED`** at
the revision below. Independent inspection of the actual runtime/source archives
and receipt verification against those downloaded bytes also passed. All
physical-hardware cases remain **`NOT_RUN`**. The earlier **v0.1.0-rc.1 draft was
not published**; its separate historical record does not qualify RC2.

RC2 incorporates the reviewed motion boundary correction: raw GATT motion length
zero resets only motion/clock history and advances the motion epoch; a valid
four-byte duration-zero motion block retains that history. The next first
quaternion after a length-zero boundary seeds orientation without inventing a
cross-boundary gyro delta. Independent regressions cover both cases while keeping
valid controls, report provenance, and controller-session identity intact.
The AEL invariant is `motion_history_boundary`. Both regressions were executed
successfully in the fresh Linux and Windows jobs; binding resolution alone is
not the evidence of that execution.

## RC2 execution evidence

Revision: [`91165cc167bf3b8b840ad9cc14985d762f3be93f`][revision].
Observed on 2026-12-15 JST in [workflow run `49376372561`][run].

| Evidence | Observed result |
| --- | --- |
| [Linux job `151962749897`][linux] | Passed formatting, Clippy with warnings denied, 86 workspace Rust tests, 2 driver-extractor tests, 16 Node packaging tests, deterministic CLI smoke, and byte-verified upstream driver extraction. |
| [Windows job `151962748672`][windows] | Passed formatting, Clippy with warnings denied, 90 workspace Rust tests, 2 driver-extractor tests, 16 Node packaging tests, the actual native GUI release build, deterministic CLI smoke, signed-file verification, and allowlisted runtime packaging. |
| [AEL 0.2.0 strict locked check in the Linux job][linux] | 50 entities; 0 active changes; 0 errors and 0 warnings; ownership/anchor coverage 193/193; 49/49 verifier anchors resolved. The ordinary check did not use `--yes`. Anchor resolution does not execute the tests; their execution is recorded separately above. |
| [Actual release PE dependency inspection][pe] | `dumpbin /DEPENDENTS` inspected the built `joycon2-bridge.exe`. No external MSVC or debug CRT DLL dependency was present. The build used `-C target-feature=+crt-static`; the conclusion comes from the resulting PE inspection, not the flag alone. |
| [Windows signature verification][windows] | `Get-AuthenticodeSignature` returned `Valid` for both `usbip2_ude.cat` and `usbip2_filter.sys`, with signer `Microsoft Windows Hardware Compatibility Publisher`. No driver was installed or loaded in this check. |
| [Native interface capture review](../design/verification.md) | Seven actual Linux egui/OpenGL captures and their metadata were reviewed. The 12 UI regression tests also passed within both workspace suites. Each capture identifies its simulated state. |
| [Corresponding-source job `151966325953`][sources] | Generated the source archive for the exact committed release revision with vendored dependencies and retained license/provenance files; the publication job checked its archive checksum. Independent inspection of the actual archive also passed, as recorded below. |
| [Publication job `151967163820`][publication] | Passed both draft receipt checks, published release `482209348` by ID, and passed the published receipt and actual Git tag checks. All three uploaded asset names, sizes and SHA-256 digests matched the local files. The public release is `draft=false`, `prerelease=true`, and its direct Git tag points to the exact revision above. |

### Published asset identities

These are the public release files, not the outer GitHub Actions artifact ZIPs.
The [preserved publication receipts][receipts] and [published prerelease][release]
identify the same release and asset digests.

| Public asset | Bytes | SHA-256 |
| --- | ---: | --- |
| `joycon2-bridge-v0.1.0-rc.2-windows-x64.zip` | 10,323,943 | `73fdaffbe0346ac07d0c122aa52d6bc2ee40e7947ce99f7e6e91e07e27cfa96b` |
| `joycon2-bridge-v0.1.0-rc.2-corresponding-source.tar.gz` | 82,510,463 | `33422035a3493dbbe0c915720aec88c6829edb0840bb8494bf255659e79a6682` |
| `SHA256SUMS` | 230 | `b33b4dfdd35903b2c510aa3736a5d8269942eef2dd09dc379a4e0e285de89ff5` |

### Independent archive and receipt review

The [public artifact audit][artifact-audit] records checks against the actual
downloaded RC2 artifacts and the public release, rather than reconstructing
packages from the working tree.

| Review | Observed result |
| --- | --- |
| Runtime archive | PASS: 43 ZIP members, valid CRCs, expected manifest and pinned sidecar/driver content, 20 committed text files, seven native PNG/metadata pairs, and no broken operator-document links. The actual application PE imports matched the CI `dumpbin` report. |
| Corresponding source | PASS: all 104 project files matched the exact release Git blobs; 485 Rust package checksums and 24,703 vendored Rust file checksums matched. Static-CRT/MSVC build instructions, vendor configuration, and the Phase3 decoder revision were present. |
| Upstream provenance and licenses | PASS: 467 VIIPER and 314 usbip-win2 original files matched the pinned upstream archives; 1,129 vendored Go files were present with the original `go.mod`/`go.sum` retained. The archive contained 818 license/copying files. |
| Release receipts | PASS: downloaded draft/publication receipts, the independent live API response, and the Git tag agreed on release ID, exact commit, asset IDs, sizes, and digests. The committed draft and published receipt CLI verifiers both passed against the audited runtime/source bytes. RC1 remained unchanged and unpublished. |

The archive inspections did not execute Windows binaries, load drivers, access
controllers, or perform a new source build. They verify distribution contents
and identity; the Windows CI above supplies the separate build/test evidence.

### Limits of the software evidence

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

## Automated and mock acceptance

The following results apply to RC2 revision `91165cc167bf3b8b840ad9cc14985d762f3be93f`.

| ID | Acceptance criterion | Required evidence | Historical RC2 execution evidence |
| --- | --- | --- | --- |
| AEL-01 | The canonical v0.2.0 schema compiles, owners do not overlap ambiguously, declared boundaries hold, and live bindings resolve. | Exact AEL version; strict check output; reviewed lock changes. | `CI_VERIFIED`: ordinary locked AEL gate passed in [Linux CI][linux]. |
| CORE-01 | Mappings preserve button transitions and accumulated mouse deltas under deterministic event sequences. | Targeted tests with independently specified expected actions. | `MOCK_VERIFIED`: 12 core tests and the engine pipeline tests passed in [Linux][linux] and [Windows][windows] CI. |
| CORE-02 | Disconnect, stop, and mapping changes release only inputs owned by the affected bridge sources. | Multi-source held-key and mouse-button regression tests. | `MOCK_VERIFIED`: core source-ownership/release regressions and engine stop tests passed in [Linux][linux] and [Windows][windows] CI. |
| CORE-03 | Expired, duplicate, or reordered observations cannot resurrect retired keys or replay relative motion after a queue delay. | Retired-source watermark and delayed-queue regression tests with caller-supplied timestamps. | `MOCK_VERIFIED`: core watermark and `delayed_queue_cannot_replay_old_presses_or_relative_motion` regressions passed in [Linux][linux] and [Windows][windows] CI. |
| CODEC-01 | Known report formats decode fixed expected values; unknown versions and truncated payloads return errors. | Synthetic or sanitized attributable fixtures and parser tests. | `MOCK_VERIFIED`: 17 codec tests passed in [Linux][linux] and [Windows][windows] CI, including malformed motion preserving valid control releases. |
| CODEC-02 | Raw GATT payload framing is distinct from report-ID-prefixed packets, and uncertain sensor values retain explicit provenance. | Framing and metadata regression tests. | `MOCK_VERIFIED`: explicit framing and configuration/provenance tests passed in [Linux][linux] and [Windows][windows] CI. |
| CODEC-03 | A zero-length motion envelope resets only motion/clock history; a valid four-byte zero-duration block retains history and its epoch. | Independent left/right sequence tests covering gyro reseeding, retained controls/session/provenance, clock origin, and subsequent analytic angular velocity. | `MOCK_VERIFIED`: `zero_length_motion_resets_only_motion_history_and_reseeds_gyro` and `zero_duration_motion_retains_history_epoch_and_rate` passed in [Linux][linux] and [Windows][windows] CI. The [local before/after record](../research/codec-validation.md#phase3-boundary-correction) proves the zero-length regression failed before the fix; clock preservation distinguishes a 107000 µs arrival from its 105000 µs mapped time. |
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
| REL-01 | Formatting, lint, Rust tests, Windows build/tests, and AEL gates pass for the release revision. | CI logs and source revision. | `CI_VERIFIED`: all listed gates passed at [revision 91165cc][revision] in [Linux][linux] and [Windows][windows] CI. |
| REL-02 | Package contents follow an explicit allowlist, include licenses/provenance, and have reproducible checksums. | Package inventory, checksum artifact, release notes, source revision. | `CI_VERIFIED` for 16 packaging tests, fresh runtime/source generation, three matching uploaded-asset receipts, and the exact public release/tag in [publication CI][publication]. Independent actual-byte archive and receipt review also passed in the [public artifact audit][artifact-audit]; no hardware claim follows from publication. |

[revision]: https://github.com/GoryoDog/joycon2-bridge-rs/commit/91165cc167bf3b8b840ad9cc14985d762f3be93f
[run]: https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49376372561
[linux]: https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49376372561/job/151962749897
[windows]: https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49376372561/job/151962748672
[pe]: https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49376372561/artifacts/16802008335
[sources]: https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49376372561/job/151966325953
[publication]: https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49376372561/job/151967163820
[receipts]: https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49376372561/artifacts/16801919164
[release]: https://github.com/GoryoDog/joycon2-bridge-rs/releases/tag/v0.1.0-rc.2
[artifact-audit]: https://github.com/GoryoDog/joycon2-bridge-rs/blob/main/docs/validation/rc2-artifact-audit.json

## Historical RC1 execution evidence

The unpublished RC1 draft used revision
[`74ae284dd75b461ee0e4982459c133623c8984a3`][rc1-revision] and
[workflow run `49369440874`][rc1-run], observed on 2026-12-15 JST.
These results apply only to that older revision, before the motion boundary
correction and publication-discovery fix.

| Historical evidence | Observed result |
| --- | --- |
| [RC1 Linux job `151937963381`][rc1-linux] | 85 workspace Rust tests, 2 extractor tests and 11 Node tests passed, together with formatting, Clippy, CLI smoke and pinned driver extraction. |
| [RC1 Windows job `151937964094`][rc1-windows] | 89 workspace Rust tests, 2 extractor tests and 11 Node tests passed, together with native release build, CLI smoke, signed-file trust and runtime packaging. Its catalog and filter each reported `Valid` with Microsoft Windows Hardware Compatibility Publisher signer. |
| [RC1 AEL gate][rc1-linux] | 48 entities; 0 errors/warnings; 189/189 public symbols covered; 47/47 verifier anchors resolved. |
| [RC1 PE inspection][rc1-pe] | The actual older release executable had no external MSVC/debug CRT dependency. |
| [RC1 publication attempt][rc1-publication] | The workflow stopped at HTTP 404 from draft-by-tag discovery before publication. The original archives and three-asset draft receipt were independently verified after that failure. The draft was not published and is superseded by RC2. |

[rc1-revision]: https://github.com/GoryoDog/joycon2-bridge-rs/commit/74ae284dd75b461ee0e4982459c133623c8984a3
[rc1-run]: https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49369440874
[rc1-linux]: https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49369440874/job/151937963381
[rc1-windows]: https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49369440874/job/151937964094
[rc1-pe]: https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49369440874/artifacts/16798603849
[rc1-publication]: https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49369440874/job/151944073351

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
| HW-09 | Switch the selected inbox UB500 to WinUSB and back, leaving all other adapters and inputs intact. | Confirm one instance at a time, cancel UAC once, test standard-user scan and L/R reconnect, record any reboot, then restore and check Bluetooth, second adapter and G600. | `NOT_RUN` |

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

## RC4 acceptance

The uninstall_recovery constraint covers JC2-015 through JC2-018. Test keep
and purge, links, unknown files, interrupted setup, moved markers, busy
devices, missing adapters, restart and repeat operations. Windows CI exercises
the installed uninstaller against a disposable account and synthetic state.
HW10 remains NOT_RUN. Verify both languages, cancellation, original ports,
parking of the second Bluetooth radio, reboot and retry, exact removal,
untouched third-party devices and G600 / G HUB before and after reboot.

[RC4 validation](../validation.md) records CI_VERIFIED software and registered
silent removal for this constraint. The interactive and physical cases remain NOT_RUN.

## RC5 additions

- `profile_routing` requires a combined pad and neutral transition to desktop,
  left pad with right optical input, unchanged old settings, preset isolation,
  and a real VIIPER server with a synthetic USB/IP host exercising control and IMU.
- `bounded_sensor_calibration` requires a fixed manual reference, expiring
  automatic bias, no learned bias during ordinary play, interrupted-window
  rejection, isolated common input, coverage checks and preservation on failure.
- See [comparison](../research/accuracy.md), [sensor contract](../research/calibration.md)
  and [virtual pad protocol](../research/pad.md). Steam detection, axis signs,
  known-angle integrals, common reports, physical mouse and driver loading require
  separate hardware acceptance. No automatic gate promotes these to verified.

[RC5 validation](../validation.md) records CI_VERIFIED software,
PUBLISHED_PRERELEASE and the artifact audit for `a3ee911`.
Hardware acceptance remains NOT_RUN.
