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
| Output | 15 tests: ABI vectors, loopback and timeout contracts, owned-device provisioning plans and unchanged bundle hashes | PASS |
| Distribution | Node package contract tests, Rust extractor tests and actual four-file extraction from the pinned upstream installer | PASS; no installer was executed |
| CLI smoke | Real built executable: init-config, doctor, 30 reports per side, key/button release and final neutral state | PASS; no OS input emitted |

The initial Linux workspace execution passed 83 tests: app 20, process lifecycle
1, codec 16, core 12, output 14, transport 20. Two additional meaningful TCP
regressions were added after the first Windows CI execution; their targeted
local checks passed, and the full final Linux workspace suite passed all 85 tests (app 21,
process lifecycle 1, codec 16, core 12, output 15, transport 20). Full-workspace Clippy with
`-D warnings` and formatting also pass. Windows MSVC compilation of the full
GUI and helper path passed locally; execution of Windows-only tests is a CI
gate. Native GUI review includes seven actual egui/Glow PNGs across setup,
connected, mode, pressed, slider, compact (900 x 660), and 150% scale
(1680 x 1170 physical pixels). The mode capture revealed a synthetic-pointer
scroll artifact; a failing-before regression and corrected capture verified
the fix. See [the native design record](design/native-ui.md).

AEL 0.2.0 final strict gate passed: 48 entities, zero errors/warnings,
189/189 public symbols covered, 47/47 verifier anchors resolved. The reviewed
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


## First committed CI and Windows correction

[Run 49365908008](https://github.com/GoryoDog/joycon2-bridge-rs/actions/runs/49365908008)
checked source `04963e620b5e11b2ec65a788105fbfaa6961e4c9`.

- Linux completed successfully, including AEL, formatting, lint, tests, CLI smoke
  and verification of the four unchanged extracted driver files.
- Windows formatting and lint passed. All three private-directory ACL tests,
  the separate-process engine lifecycle test and the owned-child Windows job
  test also passed. The virtual HID TCP lifecycle test then failed with socket
  error 10053. The workflow correctly stopped before release packaging.
- The cause was the local mock server's accepted socket inheriting the Windows
  listener's nonblocking mode while its handler used blocking reads. Explicit
  accepted-socket mode and bounded read/write deadlines fix that mismatch.
- The production local-control handler used the same pattern, so it received
  the corresponding correction. Delayed/fragmented-input regressions reproduce
  both failures with explicitly nonblocking accepted sockets on Linux too;
  both fail before their fixes and pass afterward. Original HID delivery,
  accumulated movement, owned detach and error assertions remain in place.

These are software transport findings, unrelated to a diagnosis of the earlier
G600 incident. The new release revision must pass Windows CI before publication.

## Corresponding-source preflight

The exact first committed revision above produced an 82,499,169-byte archive
with SHA-256 `7c2dae8b6a61bf8b400006e4e4f888c37fa08269d3fbb61eea976d24a5ad8ebc`.
Independent archive verification checked gzip CRC, all 103 project Git blobs,
all 781 original upstream files, 485 Rust packages against both Cargo locks,
Go vendoring with unchanged go.mod/go.sum, and 818 license/copying files. No
archive path escape or link was present. This is preflight evidence for that
revision; the public release generates a new archive for its exact release SHA.
