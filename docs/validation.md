# Validation record

Date: 2026-12-15 JST. Release candidate: `0.1.0-rc.1`.

This record separates local execution, CI execution, and physical-device
acceptance. Release source revision and CI links are recorded when the reviewed
implementation is committed. An AEL verifier reference is not a test execution.

## Local evidence during integration

| Area | Executed evidence | Result |
| --- | --- | --- |
| Codec | 16 public/synthetic integration tests; independent corrected-reference comparison of 347 historical frames and 13,380 numeric values | PASS; maximum rate discrepancy 1.7763568394002505e-15 rad/s, within 1e-10 tolerance |
| Core | 12 tests including source ownership, duplicate/retired input, additive movement, mode transitions and collection expansion | PASS |
| Runtime and persistence | 8 unit tests including stale queued input, terminal sink errors, recording flush failure, failed persistence and finalization | PASS |
| Process lifecycle | Separate engine/client processes: continued acquisition after clients exit, mode update, stop, neutral output and saved configuration | PASS |
| Transport | 20 unit/mock/scripted-HCI tests, Linux lint and Windows MSVC compile | PASS; hardware NOT_RUN |
| Output | 14 tests: ABI vectors, loopback and timeout contracts, owned-device provisioning plans and unchanged bundle hashes | PASS |
| Distribution | Node package contract tests, Rust extractor tests and actual four-file extraction from the pinned upstream installer | PASS; no installer was executed |
| CLI smoke | Real built executable: init-config, doctor, 30 reports per side, key/button release and final neutral state | PASS; no OS input emitted |

The final Linux workspace execution passed 83 tests: app 20, process lifecycle
1, codec 16, core 12, output 14, transport 20. Full-workspace Clippy with
`-D warnings` and formatting also pass. Windows MSVC compilation of the full
GUI and helper path passed locally; execution of Windows-only tests is a CI
gate. Native GUI review includes seven actual egui/Glow PNGs across setup,
connected, mode, pressed, slider, compact (900 x 660), and 150% scale
(1680 x 1170 physical pixels). The mode capture revealed a synthetic-pointer
scroll artifact; a failing-before regression and corrected capture verified
the fix. See [the native design record](design/native-ui.md).

AEL 0.2.0 final strict gate passed: 48 entities, zero errors/warnings,
189/189 public symbols covered, 45/45 verifier anchors resolved. The reviewed
lock is committed with the implementation. Windows execution and publication
evidence are recorded below when observed; pending work is not labelled passed.

## Physical acceptance

All hardware cases in [the acceptance register](ael/acceptance.md) remain
**NOT_RUN** in the build environment. In particular, none of the following is
established by a mock or successful Windows build:

- simultaneous physical Joy-Con 2 L/R with two actual UB500 revisions;
- WinUSB binding and normal firmware initialization on the owner's Windows PC;
- actual signed-driver loading and scoped-filter behavior with Secure Boot/HVCI;
- actual VIIPER keyboard/mouse delivery and latency under radio loss;
- G600 / G HUB coexistence or the cause of the earlier incident;
- the correctness of every unconfirmed sensor field or firmware variant.

The first public package is a prerelease with these limitations in its manifest,
notes and download title. Synthetic GUI review images are labelled as mock
display state and do not represent a physical-device session.
