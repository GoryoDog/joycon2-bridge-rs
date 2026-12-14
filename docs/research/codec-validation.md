# Codec execution evidence

Date: 2026-12-15 JST. Environment: Linux development host, Rust 1.100.1.
These results apply to the initial implementation worktree. The release's
source revision and CI evidence are recorded by the integrator at publication;
this file does not invent an uncreated commit or CI URL.

## Local automated verification

| Command / check | Result | Evidence meaning |
| --- | --- | --- |
| cargo fmt --package jc2-codec --check | PASS | Codec Rust sources and tests are formatted. |
| cargo test -p jc2-codec | PASS, 16 integration tests | Synthetic contracts and four public upstream vectors pass. |
| cargo clippy -p jc2-codec --all-targets --no-deps -- -D warnings | PASS | No codec lint warnings; shared dependency diagnostics are owned by their authors. |
| cargo build -p jc2-codec --example decode_motion | PASS | Standalone Rust offline conformance probe builds. |
| AEL v0.2.0 check --no-daemon | PASS at initial check | 30 entities, 0 errors, 0 warnings; component ownership resolved. |

The Cargo commands used an isolated development target directory to avoid
competing build-output writes. No live USB, BLE, Windows driver, or controller
was accessed. These checks are MOCK_VERIFIED/local verification, not
HARDWARE_VERIFIED. AEL verifier bindings do not replace executing the tests.

The tests cover explicit GATT/prefixed framing, every framing truncation,
both sides' button and stick fields, signed optical values, corrected density
selectors, analytic quaternion rotations across selector/tick boundaries,
duplicate/reordered reports, loss recovery, long/backwards host gaps, fixed
bias without learning, zero-motion packets, configuration validation, raw
unknown fields, sparse history subdivision, spare bits, host-time origin,
and conservative alias-risk reporting.

## Private local differential evidence

The owner supplied a private Phase2 context corpus. Its contents, personal
source names, device addresses, raw log records, and pairing material are not
part of the repository or release. Public CI uses synthetic and already public
fixtures, so it does not depend on this corpus.

The offline Rust probe was compared against stored outputs of the reviewed C++
reference at an explicitly assumed 800 Hz:

| Quantity | Result |
| --- | ---: |
| Context frames compared | 347 |
| Numeric values compared | 13,380 |
| Comparison absolute tolerance | 1e-10 |
| Differences beyond tolerance | 0 |
| Header / tick / sample-count / validity differences | 0 |
| Maximum acceleration difference | 0 m/s² |
| Maximum quaternion component difference | 0 |
| Maximum angular-rate difference | 1.7763568394002505e-15 rad/s |

The reference source is the pinned upstream revision in codec.md with two
reviewed mask changes: angular density selects mask 2 and acceleration density
selects mask 1. The derived C++ source SHA-256 was
cdd715e9ed5155d4866088ff34ca721497ab20aa07802e3ccda2ded6d1ba0d1e.
The compiled reference itself first reproduced all 347 stored context outputs
exactly. The Rust adaptation's remaining floating-point difference comes from
equivalent quaternion-to-rate arithmetic.

This validates conformance to the reviewed interpretation. It is not external
motion truth, independent validation of every firmware, or a latency benchmark.
The additional host-clock metadata uses floating-point microseconds and is
covered by synthetic timing tests; it is not part of the original reference
wrapper's numeric comparison.

## Explicitly not run by this worker

- Windows target build and Windows CI: integrator-owned verification.
- Physical left/right Joy-Con 2 with two UB500 adapters: NOT_RUN.
- Firmware/configuration diversity and left-side mixed-density captures: NOT_RUN.
- Optical surface behavior and physical reference-angle accuracy: NOT_RUN.
- Real radio loss, long-term clock error, or end-to-end input latency: NOT_RUN.
- Signed driver loading, physical G600 coexistence, Secure Boot, HVCI: NOT_RUN.
