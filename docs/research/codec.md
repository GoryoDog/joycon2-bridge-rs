# Reviewed Joy-Con 2 codec contract

See the [Japanese decoding guide and synthetic replay](joycon2-reports.md),
[33 research findings and counterexamples](report-evidence.md), and
[tracking issue #1](https://github.com/GoryoDog/joycon2-bridge-rs/issues/1).
These research notes leave the runtime revision and hardware acceptance unchanged.

## Revision and attribution

The runtime implements revision `phase3-2026-12-15-zero-length-reset`.
It retains the reviewed Phase2 numeric codec and density-selector correction,
and adopts the zero-length motion boundary from the owner's Phase3 integrated
analysis dated 2026-12-15, sections 3.2 and 9. The Phase3 research inspector is
a separate implementation; its full-corpus results are not Rust-port results.

The motion decoder, history subdivision, and minimum-arrival clock are Rust
adaptations of work by SmokeyMcGames and Switch2NativeControllerDriver
contributors. The reference is pinned to
[commit 1e5f843955d80189565dc36b73a53c99efe1f1d5](https://github.com/SmokeyMcGames/Switch2NativeControllerDriver/tree/1e5f843955d80189565dc36b73a53c99efe1f1d5).
Relevant source files are:

- [packed_motion.cpp](https://github.com/SmokeyMcGames/Switch2NativeControllerDriver/blob/1e5f843955d80189565dc36b73a53c99efe1f1d5/src/packed_motion.cpp)
- [packed_motion.hpp](https://github.com/SmokeyMcGames/Switch2NativeControllerDriver/blob/1e5f843955d80189565dc36b73a53c99efe1f1d5/src/packed_motion.hpp)
- [packed_motion_processor.hpp](https://github.com/SmokeyMcGames/Switch2NativeControllerDriver/blob/1e5f843955d80189565dc36b73a53c99efe1f1d5/src/packed_motion_processor.hpp)
- [protocol.cpp](https://github.com/SmokeyMcGames/Switch2NativeControllerDriver/blob/1e5f843955d80189565dc36b73a53c99efe1f1d5/src/protocol.cpp)
- [joy_mouse.cpp](https://github.com/SmokeyMcGames/Switch2NativeControllerDriver/blob/1e5f843955d80189565dc36b73a53c99efe1f1d5/src/joy_mouse.cpp)
- [packed_motion_tests.cpp](https://github.com/SmokeyMcGames/Switch2NativeControllerDriver/blob/1e5f843955d80189565dc36b73a53c99efe1f1d5/tests/packed_motion_tests.cpp)

The upstream distribution and this adaptation are GPL-3.0-only. The root license
contains the full text. This is a changed implementation, not an upstream
release. Referenced protocol observations and mathematical techniques are
credited to their sources; the compression format is not claimed as a new
invention. Preserved upstream notices are recorded separately.

## Selected report framing

The transport must route the side-specific packed input characteristic.
Raw GATT values have 63 bytes and no report ID. Explicitly prefixed input has
64 bytes and starts with 0x07 for left or 0x08 for right. The common 0x05
characteristic is a different format and must not be routed into this decoder.

| Field, relative to raw GATT | Left | Right |
| --- | --- | --- |
| Packet counter | 0 | 0 |
| Main buttons | 2 | 2 |
| Extra buttons | 3 | 3 |
| Packed 12-bit stick X and Y | 5–7 | 5–7 |
| Optical relative X, signed LE16 | 9–10 | 9–10 |
| Optical relative Y, signed LE16 | 11–12 | 11–12 |
| Uninterpreted surface observation | 13 | 13 |
| Motion byte count | 14 | 15 |
| Motion bytes | 15 onward | 16 onward |

The report stores original bytes, the entire prefix including unknown fields,
and the bytes after motion. Optical data being present does not establish that
the sensor is enabled or a universal surface threshold. Mapping policy owns
activation and sensitivity.

Framing and identity errors reject a report. A malformed, unsupported, duplicate,
or reordered motion section produces an explicit motion_error while preserving
valid controls. In particular, a motion failure must not hide a button release.
Motion state commits only after the whole motion section succeeds.

## Packed motion fields

The bitstream is least significant bit first. The first 32 bits contain end tick
(12), duration (12), pattern (2), and preserved flags (6).

| Format | Bytes | Samples | Orientation/rotation budgets | Acceleration bits per axis |
| --- | --- | --- | --- | --- |
| Motion envelope boundary | 0 | 0 | — | — |
| No new motion, duration 0 | 4 | 0 | — | — |
| Pattern 0 | 30 | 1 | 96 | 32 |
| Pattern 1 | 40 | 2 | 72, 66 | 22, 22 |
| Pattern 2 | 40 | 3 | 66, 39, 42 | 14, 13, 14 |
| Pattern 3 | 40 | 3 | 66, 48, 48 | 14, 13, 14 |

Each sample has its orientation/rotation field followed by acceleration X/Y/Z.
Patterns 1–3 begin with a two-bit density selector. The reviewed correction
uses bit 0 for dense acceleration and bit 1 for dense angular range. The pinned
upstream source used the reverse mapping. The correction is strongly supported
by mixed-selector observations in the owner's historical right-controller
corpus; other firmware and left-controller hardware remain unverified.

The first orientation is a ratio-coded quaternion: a two-bit omitted-largest
selector, three unsigned ratio fields, then normalization with the selected
component set to 1. The output order is w/x/y/z. It is internal accumulated
orientation, not independently verified absolute or magnetic heading.

Later samples encode signed rotation vectors, with each axis receiving one
third of that sample's rotation budget. The component scale is the smaller of
the angular range times encoded interval and 2 pi. Acceleration uses signed
fractions multiplied by its selected range. These values are interval averages.

Patterns 0–2 contain a final 16-bit scalar candidate. It is preserved without
temperature units or compensation. Pattern 3's remaining bit is also retained.
No undocumented flags or currently unused bytes are silently promoted into
magnetic observations.

## State, gaps, and clocks

Each controller uses its own Decoder. Sharing one decoder across controller or
adapter identities is rejected until reset. Create a new decoder for a different
physical controller rather than reusing another device's captured configuration
or calibration. Reset on every disconnect/reconnect.

A valid side-specific envelope declaring motion length zero resets only motion
orientation, tick, and host-clock history, and advances the motion epoch. It
preserves controller identity, session ID, report sequencing, controls, raw bytes,
configuration, and fixed bias. The first subsequent encoded quaternion seeds
history without inventing a gyro value; later directly encoded rotations remain
usable. In contrast, a complete four-byte motion header with duration zero
produces no samples and retains history and the current epoch.

This distinction adopts the explicit Phase3 decoder contract. The primary
research corpus's zero-length records occurred at session starts, while its
four-byte duration-zero records repeated the prior end tick. This is not a
controlled observation proving that every firmware emits a reset marker during
an established connection. The boundary rule prevents an unproven rotation from
being derived across an absent motion section.

The 12-bit tick wraps modulo 4096. While host history is usable, elapsed ticks
of zero or above 2048 reject motion. A backwards host timestamp or a gap of at
least two seconds starts a new motion epoch. A seed quaternion has no derived
gyro value; directly encoded later samples in that packet remain valid.

Subdivision preserves the device's dense recent and sparse older history.
It does not invent evenly spaced samples. A recovered first interval uses its
actual duration since the previous retained orientation. Acceleration keeps
its shorter encoded support interval. A recovered shortest rotation cannot
recover winding count or a missing trajectory.

The output distinguishes encoded gyro interval, effective gyro interval,
acceleration support interval, raw orientation, rotation increment, and decoded
angular velocity. A conservative range-times-duration bound marks potential
rotation aliasing; it is not evidence that aliasing occurred.

The public model reviewed in Phase3 assigns average acceleration to the encoded
interval's start frame, whereas the transmitted quaternion is its end state.
Physical sensor acquisition phase remains unverified. This API retains the
separate support intervals but does not yet expose a known start-reference
orientation. Consumers must not unconditionally rotate acceleration with the
same sample's end quaternion, especially after a gap. The current runtime does
not perform that transform or acceleration-based orientation fusion.

The host clock retains the pinned approach: a half-second minimum-arrival
window with at most 2 percent slew per elapsed device interval. This port uses
floating-point microseconds internally to avoid unsigned underflow when early
batch samples precede host time zero. Such times are unavailable rather than
wrapped into huge timestamps. Mapped times are estimates, not measurements of
radio latency or physical sample-time accuracy.

Codec frequency and observed device ticks per host second are different
quantities. The current implementation does not adopt the experimental causal
slope estimator. Its observed_ticks_per_host_second field remains unavailable.
Changing the codec frequency changes decoded direct rotation angles, so a
measured arrival slope must not silently overwrite it.
Angular velocity is reconstructed with the codec frequency. A host-seconds
change rate of the internal quaternion is a different quantity, and physical
angle accuracy requires independent hardware evidence.

## Configuration and calibration provenance

The default 800 Hz and normal/dense physical ranges are explicitly Assumed.
The parser separately accepts the normal 0x11/0x03 response's 29-byte version-1
data section. It reads LE32 frequency at byte 1 and LE float32 ranges at
13, 17, 21, 25, preserving the entire response including unknown bytes 5–12.
Invalid versions, nonfinite ranges, or incompatible scales are rejected.

The fixed-bias API records its origin and subtracts once. Both the original
decoded angular rate and the corrected rate remain available. It performs no
automatic bias learning, temperature compensation, gravity fusion, or magnetic
fusion. Explicit rest calibration can supply a new bias through the API.
The Phase2 research found that ordinary low-speed yaw could be absorbed by
always-on bias learning, so that behavior is absent.

No application orientation or magnetic vector is inferred from 0x08 alone.
Future sensor/fusion support must add separate timed observations and evidence.

The Phase3 review strengthens the 800 Hz interpretation, the existing density
correction, and retaining unknown flags and scalar values without physical
labels. It also reports common 0x05 notifications during historical shutdown
transitions. Those belong to a separate format and acquisition mode, which this
packed-input implementation does not claim to decode. Candidate temperature
scales, magnetic observations, and firmware-specific sensor timing are not
promoted into defaults. Optical deltas are retained even when their scalar is
255; that scalar has no established universal discard threshold.

## Verification and remaining work

The crate has deterministic tests for analytic axis rotations, quaternion
selector changes, tick wrap, gaps, stale ticks, framing, control releases during
motion errors, unknown-byte retention, all four density selectors, configuration
validation, and fixed-bias provenance. Public upstream vectors check all four
patterns. See the fixture README for origin and limits.

The offline decode_motion example allows local numeric comparison with the
pinned C++ reference. It has no device I/O and requires no Python runtime.
Private historical captures used for development are excluded from the
repository and from public CI.

Recorded execution evidence lives in codec-validation.md. Implemented parsing
and passing mock tests do not establish controller timing, left-controller
compatibility, firmware coverage, optical behavior, or physical motion accuracy.
Those require hardware acceptance.
