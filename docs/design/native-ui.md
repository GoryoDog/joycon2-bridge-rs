# Native desktop design contract

Status: implemented and verified on 2026-12-15. Native rendering evidence and
platform limitations are recorded in [verification.md](verification.md).

The application opens into its controller workspace. Connection/setup state,
operation mode and one Start/Stop action appear in the opening viewport. Driver
details, protocol values and capture controls belong in setup or Diagnostics.
Closing the window leaves the separately running engine active.

## Numeric tokens

| Property | Value |
| --- | --- |
| Default / minimum viewport | 1120 × 780 / 880 × 640 logical points |
| Outer padding / section gap / row gap | 32 / 24 / 16 pt |
| Spacing unit / minimum control separation | 8 / 8 pt |
| Background / content surface | `#FFFFFF` / `#EFEFF4` |
| Primary / secondary text | `#1D1D1F` / `#5C5C63` |
| Accent / white-text primary action | `#3291FF` / `#0066CC` |
| Body type scale / title | 13, 15, 19 / 30 pt |
| Control heights | 32, 40, 48 pt |
| Control / content group corner radius | 12 / 20 pt |
| Glass face / edge alpha | white at 86% / white at 92% |
| Edge / focus stroke | 1 / 2 pt; focus offset 2 pt |
| Control shadow | black at 7%, offset `(0, 2)`, blur width 12 pt |

One proportional sans family serves every role. The bundled egui sans is the
portable fallback. Text and content surfaces remain opaque. Interactive controls
use restrained alpha blending, a quiet edge and an actual blurred egui shadow.
This is a native layered material; it does not claim optical refraction or a
backdrop-blur pass. The quiet background does not justify an extra shader pass.

## Motion

`omega` is angular frequency in radians/second; `zeta` is damping ratio.

| Interaction | Omega | Zeta | Target |
| --- | ---: | ---: | --- |
| Button press | 16 | 0.60 | scale 0.97 |
| Hover X | 17 | 0.42 | displacement within ±1.5 pt |
| Hover Y | 12 | 0.34 | displacement within ±1.5 pt |
| Selected segment translation | 16 | 0.60 | selected segment center |
| Switch thumb translation | 16 | 0.60 | on/off position |
| Dragged slider lens | 16 | 0.60 | scale 1.18 |

Springs use the analytical damped solution and snap when displacement is below
0.001 and velocity below 0.01. Only an active/settling interaction requests an
animation repaint. A button presses, a segment slides, a switch moves its thumb,
and a slider grows its lens. No unrelated element animates with these actions.

Reduced motion snaps targets and disables hover displacement. Reduced transparency
uses opaque white controls. Preferences are stored separately from device setup,
and unset overrides follow available operating-system accessibility settings.
Explicit focus strokes and keyboard activation are required for custom controls.

## Native boundaries and failure states

The UI is a client of the engine. USB discovery, BLE scanning, IPC, process launch
and file I/O run on background threads. GUI painting never clocks input or output.
An explicit setup control is the sole UI entry point for elevated driver setup.
Selecting a mode, changing appearance or opening Diagnostics never installs drivers.
The background setup job waits for the elevated helper to finish, reads its
nonce-bound result, reloads the saved configuration on success, and reports any
restart requirement. A helper error remains available in full under Details and
Diagnostics. Merely opening the Windows consent dialog does not indicate success.

Device selection uses exact enumerated identities. Scanning requires an idle,
selected adapter; discovered peers retain public/random address kind. Configuration
changes are validated and saved explicitly. While running, mapping and mode changes
use the authenticated local engine API. Errors remain readable inline.

## Verification contract

Unit tests exercise spring settling/reversal/reduced motion, contrast, connected
mode selection, switch/slider keyboard interaction and layout bounds. Native
captures use eframe's `ViewportCommand::Screenshot` / `Event::Screenshot` path and
save the renderer's pixel buffer. Capture scenarios are visibly marked Preview
with simulated controllers; they never start an engine or access hardware.
The capture harness isolates its pointer events from the display's initial cursor
position and moves to a control before pressing it. This prevents an unintended
kinetic scroll from obscuring the mode-change capture.

Review setup, connected, selected mode, pressed control and dragged slider at
1120 × 780; also review 900 × 660 and 150% scale. Record actual pixel dimensions,
renderer, scale and scenario in capture metadata. A rendered screenshot is UI
evidence, not evidence of a physical controller or installed Windows driver.

## Provenance

The project-specific `joycon2-native-liquid-design` skill adapts Google Gemini
Frontend Design (Apache-2.0), source blob
`a9dbdc92e08e7ba7dfba3f5cc00b077bf662e357`:
<https://github.com/google-gemini/demolab/blob/main/skills/gemini-frontend-design/SKILL.md>.
Its purpose-led opening, restrained chrome, type discipline and rendered-review
workflow are applied to native Rust widgets instead of browser components.

Apple's material guidance informs the separation of interactive controls from
content: <https://developer.apple.com/design/human-interface-guidelines/materials>.
The palette and spring numbers are owner-provided design choices, not measurements
of Apple's private implementation. No Apple assets or private APIs are used.
