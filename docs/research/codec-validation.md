# Codec execution evidence

Date: 2026-12-15 JST. Environment: Linux development host, Rust 1.100.1.
These results cover the initial implementation and the Phase3 boundary correction
described below. The release's source revision and CI evidence are recorded by
the integrator at publication;
this file does not invent an uncreated commit or CI URL.

## Local automated verification

| Command / check | Result | Evidence meaning |
| --- | --- | --- |
| cargo fmt --package jc2-codec --check | PASS | Codec Rust sources and tests are formatted. |
| cargo test --locked --offline -p jc2-codec | PASS, 17 integration tests | Synthetic contracts, distinct zero-length/duration-zero boundaries, and four public upstream vectors pass. |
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

## Phase3 boundary correction

The owner's Phase3 integrated analysis dated 2026-12-15, sections 3.2 and 9,
distinguishes a zero-length motion section from a four-byte header whose duration
is zero. The former resets decoder history; the latter retains it without
creating samples. This is an adopted decoder contract. The primary historical
corpus placed zero-length records at session starts, and this work adds no
controlled hardware observation of a reset during an established connection.

Before changing the codec, the two new focused regressions were run with:

```text
cargo test --locked --offline -p jc2-codec --test codec_contract zero_ --target-dir target/codec-phase3
```

`zero_length_motion_resets_only_motion_history_and_reseeds_gyro` failed at the
independent expectation that the first post-boundary quaternion has no derived
gyro. `zero_duration_motion_retains_history_epoch_and_rate` passed. The previous
combined test had incorrectly required both cases to retain history.

After the fix, the full 17-test codec suite, formatting, and warnings-as-errors
Clippy check passed:

```text
cargo fmt --check -p jc2-codec
cargo test --locked --offline -p jc2-codec --target-dir target/codec-phase3
cargo clippy --locked --offline -p jc2-codec --all-targets --no-deps --target-dir target/codec-phase3 -- -D warnings
```

Both boundary regressions run for left and right framing. The zero-length case
preserves raw bytes, button release, controller identity, session ID, and report
sequence. A subsequent unrelated orientation seeds a new motion epoch and a
fresh 300,000 us clock anchor without a rotation or rate; the following analytic
0.004 rad rotation over 4 ticks at 800 Hz restores 0.8 rad/s. The duration-zero
case instead preserves the epoch, four-tick support interval, and old clock:
an arrival at 107,000 us remains mapped to 105,000 us.

The decoder revision is `phase3-2026-12-15-zero-length-reset`. The numeric
quaternion/density codec and its documented Phase2 differential evidence below
are unchanged. The much larger C++/Python comparison reported by the Phase3
research is not claimed as a replay of this Rust implementation. The AEL
decode operation and both regression symbols have dedicated bindings; final
architectural acceptance and lock evidence are recorded by the integrator.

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

## Integrated 03 implementation and checks

Revision `unified03-2026-12-15-p0-cyclic-v1` adds an offline reproduction
of the candidate equation, a start-frame reference when available and
configuration isolation across link resets. The earlier sections describe
the previous release. The primary study's 71,317 pairs and 128 sequences
were not run through the Rust implementation. Hardware remains `NOT_RUN`.

On the Linux development host with Rust 1.100.1 the previous 17 tests passed
before editing. The new tests initially failed to compile because the model,
analysis fields and reset boundary were absent. After implementation all
24 integration tests passed in both debug and release builds, including the
seven new checks.

| Check | Observed result |
| --- | --- |
| Documented 96-bit code, 4095→0 | Exact match with candidate [1370, −2541, 487]. All ordinary sample fields equal with analysis on and off. |
| Session and configuration | Left, non-800 Hz, missing tick, long host gap and reseed skip the comparison. A 960 Hz response survives history-only reset and clears at a new session. |
| Configuration provenance | The same pair at assumed and reported 800 Hz preserves its corresponding origin. |
| Acceleration | The start orientation is absent for a seed or gap and available on a consecutive interval and within a frame. |
| Negative cases | A nonrepresentable target stops at 4,096 candidates. A nonrepresentable initial code exhausts the search with zero candidates. Neither invalidates the ordinary decoded motion. |
| State propagation | A four-step synthetic sequence and changes from all four selectors agree with independently calculated codes. |
| Additional evidence | Optical deltas at scalars 254 and 255 survive. P3 lengths 29 and 30 at end phases 2 and 3 give [10,10,9] and [11,10,9]. |

```text
cargo fmt --check -p jc2-codec
cargo test --locked --offline -p jc2-codec --target-dir target/codec03
cargo test --release --locked --offline -p jc2-codec --target-dir target/codec03
cargo clippy --locked --offline -p jc2-codec --all-targets --no-deps --target-dir target/codec03 -- -D warnings
```

The [offline example](codec.md#integrated-03-p0-reproduction) also returned
the expected witness after four inspected tuples. An independent local
generator used explicit binary32 rounding and libm `fmaf` for the candidate
recurrence. On 1,000 development pairs, a sequential search hit the budget
on six pairs. Distributing the same budget over the three axes matched all
1,000. A fresh synthetic set then yielded 10,000/10,000 matching 96-bit
endpoints and candidate counts with at most 1,211 tuples tested per pair.
The latter used CPython `random.Random(0xC004)`, four uniform values in
[−1,1] normalized by `math.hypot` and rounded to binary32, followed by three
uniform integer draws in [−30000,30000]. Each pair started a fresh session
at ticks 125 and 126. This local experiment checks synthetic arithmetic,
independently of device behavior. The fixed selector-change and four-step
examples are retained in the CI tests. The generator is outside the runtime.
