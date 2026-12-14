# Native interface verification

Date: 2026-12-15

The implemented workspace is native Rust with egui/eframe 0.33. The evidence below
comes from the application's own `preview` command, using the same widgets as the
normal GUI. No browser, HTML recreation or generated illustration is involved.

## Rendered captures

These are actual eframe/egui_glow frame-buffer captures produced on Linux under
Xvfb with software OpenGL. Every image visibly identifies its simulated preview
state. Each adjacent JSON file records the actual pixel dimensions, logical
dimensions, scale, renderer, capture path and absence of hardware access.

| Capture | Logical viewport | Pixels | Scale | Reviewed interaction |
| --- | --- | --- | --- | --- |
| [Setup](screenshots/setup.png) | 1120 × 780 | 1120 × 780 | 100% | Empty adapter/controller selectors and setup disclosure |
| [Connected](screenshots/connected.png) | 1120 × 780 | 1120 × 780 | 100% | Explicit simulated connection and normal workspace |
| [Mode](screenshots/mode.png) | 1120 × 780 | 1120 × 780 | 100% | Pointer click selects Left only and moves the segment lens |
| [Pressed](screenshots/pressed.png) | 1120 × 780 | 1120 × 780 | 100% | Held pointer compresses the primary control |
| [Slider](screenshots/slider.png) | 1120 × 780 | 1120 × 780 | 100% | Pointer drag changes speed and enlarges the slider lens |
| [Compact](screenshots/compact.png) | 900 × 660 | 900 × 660 | 100% | Primary action, mode and both controller summaries remain visible |
| [Scaled](screenshots/scaled.png) | 1120 × 780 | 1680 × 1170 | 150% | Native scaling preserves the same logical layout |

The review checks title and navigation hierarchy, readable labels, actual control
states, unobstructed primary and mode controls, restrained edges/shadows and
horizontal layout bounds. Lower setup and mapping content remains available in
the vertical scroll area; it is not squeezed into the opening viewport.

The initial mode capture exposed an input-harness defect: the external display
cursor's starting position could impart kinetic scrolling when the synthetic
click began. A regression reproduced it with an initial pointer at `(1280, 800)`.
The harness now filters unrelated pointer/key/wheel events and positions its
pointer before pressing. Renderer screenshot events remain intact.

## Automated checks

All 12 UI tests passed with:

```sh
cargo test -p jc2-app ui:: --target-dir target/gui-worker
```

The tests exercise analytical spring settling and reversal, frame partition
independence, immediate reduced-motion targets, preference overrides, contrast,
pointer mode selection, keyboard operation of modes/switches/sliders, editable
HID choices, the complete workspace at required sizes, and actual capture input
for mode/press/drag. Rendering a preview queues no engine or USB work. An unopened
GUI does not invent connected hardware.

The keyboard regression verifies that one Right Arrow advances exactly one mode;
changing focus during the same frame cannot consume the key again in a later
segment. The native-capture regression also requires the selected mode to remain
visible after the click.

Static validation passed with:

```sh
cargo clippy -p jc2-app --all-targets --no-deps --target-dir target/gui-worker -- -D warnings
cargo check -p jc2-app --target x86_64-pc-windows-msvc --target-dir target/gui-worker-windows
```

The Windows check includes the read-only system accessibility queries and the
UI's handling of the elevated setup helper's actual completion report.

## Practical limits

The captured images validate native rendering on Linux. They do not establish
Windows screen-reader behavior, Windows display-driver rendering, successful
elevation or driver installation, physical UB500/Joy-Con communication, G HUB
coexistence, Secure Boot, HVCI, or controller report timing. Those require the
separate Windows and physical-hardware acceptance checks.

Closing the normal GUI leaves the engine running. Screenshot scenarios run only
the presentation client and close after saving the frame buffer and metadata.
