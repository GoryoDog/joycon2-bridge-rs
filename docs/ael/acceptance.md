# Initial release acceptance register

This is the acceptance contract for the initial prerelease. The table identifies
the required evidence; a source implementation or test name is not an execution
result. Integrators record actual validation results in the release validation
record with its source revision and CI run URL. Until such evidence is linked,
each entry remains `NOT_RUN`.

## Automated and mock acceptance

| ID | Acceptance criterion | Required evidence | Initial status |
| --- | --- | --- | --- |
| AEL-01 | The canonical v0.2.0 schema compiles, owners do not overlap ambiguously, declared boundaries hold, and live bindings resolve. | Exact AEL version; strict check output; reviewed lock changes. | Local strict locked preflight passed; final release CI `NOT_RUN`. |
| CORE-01 | Mappings preserve button transitions and accumulated mouse deltas under deterministic event sequences. | Targeted tests with independently specified expected actions. | `NOT_RUN` |
| CORE-02 | Disconnect, stop, and mapping changes release only inputs owned by the affected bridge sources. | Multi-source held-key and mouse-button regression tests. | `NOT_RUN` |
| CORE-03 | Expired, duplicate, or reordered observations cannot resurrect retired keys or replay relative motion after a queue delay. | Retired-source watermark and delayed-queue regression tests with caller-supplied timestamps. | `NOT_RUN` |
| CODEC-01 | Known report formats decode fixed expected values; unknown versions and truncated payloads return errors. | Synthetic or sanitized attributable fixtures and parser tests. | `NOT_RUN` |
| CODEC-02 | Raw GATT payload framing is distinct from report-ID-prefixed packets, and uncertain sensor values retain explicit provenance. | Framing and metadata regression tests. | `NOT_RUN` |
| TRANS-01 | Each adapter has independent identity, lifecycle, and reconnect behavior; enumeration order cannot silently swap logical sides. | Mock inventory and interleaved reconnect tests. | `NOT_RUN` |
| TRANS-02 | Transport errors are propagated, stale handles are retired, and mocks cannot silently select real hardware. | Deterministic transport-failure tests and backend selection tests. | `NOT_RUN` |
| OUT-01 | VIIPER endpoints are loopback-only; automatic first-interface attachment is disabled in managed mode. | Configuration validation and mocked API/attachment tests. | `NOT_RUN` |
| OUT-02 | Attachment and filter plans require a recorded owned virtual controller/hub and reject physical or ambiguous targets. | Mock inventories covering foreign controllers, foreign hubs, missing ownership, and existing global installations. | `NOT_RUN` |
| OUT-03 | Provisioning never edits signed INF files, imports certificates, enables test signing, or falls back to the global vendor installer. | Install-plan tests and release source review. | `NOT_RUN` |
| OUT-04 | Upgrade, removal, and rollback affect only owned resources while preserving shared driver packages in use. | Ownership/rollback regression tests; explicit unsupported-operation results. | `NOT_RUN` |
| OUT-05 | Abrupt disposal of the application-owned Windows job terminates only its child sidecar; normal cleanup reports uncertainty if HID delivery cannot be established. | Windows subprocess job-lifecycle test plus mock TCP cleanup tests; actual HID release remains HW-03/HW-06. | `NOT_RUN` |
| APP-01 | GUI actions control the engine through explicit lifecycle state, and GUI redraw does not run input acquisition. | Engine mock integration tests and Windows build. | `NOT_RUN` |
| APP-02 | Local control rejects unauthenticated messages; Windows state permits only the user, SYSTEM, and Administrators and refuses unsupported or unrelated directories. | Local TCP authentication test and Windows temporary-directory DACL tests, including a deliberately broadened ACL. | `NOT_RUN` |
| APP-03 | Output errors become terminal; recording-flush failures still finalize lifecycle; failed saves remain dirty and final settings persist on normal shutdown. | Injected output/disk-failure tests and separate-process stop/persistence integration test. | `NOT_RUN` |
| UI-01 | The native interface follows the approved white/light-gray direction, supports keyboard operation and reduced motion, and clearly labels simulated previews. | UI regression tests and rendered screenshots from actual egui windows at recorded sizes/scales; hardware state remains distinct. | `NOT_RUN` |
| REL-01 | Formatting, lint, Rust tests, Windows build/tests, and AEL gates pass for the release revision. | CI logs and source revision. | `NOT_RUN` |
| REL-02 | Package contents follow an explicit allowlist, include licenses/provenance, and have reproducible checksums. | Package inventory, checksum artifact, release notes, source revision. | `NOT_RUN` |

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
