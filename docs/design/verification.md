# Native interface verification

Date: 2026-12-15

The implemented workspace is native Rust with egui/eframe 0.33. The evidence below
comes from the application's own `preview` command, using the same widgets as the
normal GUI. No browser, HTML recreation or generated illustration is involved.

## Native capture method

These are actual eframe/egui_glow frame-buffer captures produced on Linux under
Xvfb with software OpenGL. Every image visibly identifies its simulated preview
state. Each adjacent JSON file records the actual pixel dimensions, logical
dimensions, scale, renderer, capture path and absence of hardware access.

## Output and motion review for rc.5

**MOCK_VERIFIED** on Linux with the rc.5 working tree based on
`267ca803901996a919673c55c81cd04810517423`. All 23 native UI tests passed with
`cargo test --locked -p jc2-app ui::`. The checks include named preset storage
and deletion, retained sensor policy on load, imported gains outside the slider
range, switching a profile without changing the active sides, per-peer reset
and simulation guards. The renderer was built with `cargo build --locked -p jc2-app`.

| Current capture | Logical viewport | Pixels | Scale | Reviewed interaction |
| --- | --- | --- | --- | --- |
| [Default output](rc5/output-normal.png) | 1120 × 780 | 1120 × 780 | 100% | Both controller roles under Switch 2 Pro |
| [Optical mouse](rc5/optical-compact.png) | 900 × 660 | 900 × 660 | 100% | Pointer click selects optical mode, with right-side button bindings and gain |
| [Preset editor](rc5/presets-normal.png) | 1120 × 780 | 1120 × 780 | 100% | Pointer click opens the binding editor below the named preset |
| [Motion controls](rc5/sensors-normal.png) | 1120 × 780 | 1120 × 780 | 100% | Scrolled view of per-side actions and automatic calibration options in simulation |
| [Slider](rc5/slider-scaled.png) | 1120 × 780 | 1680 × 1170 | 150% | Drag changes pointer speed and enlarges the lens |

The review covered these five states plus connected, mode, pressed, setup and
WinUSB confirmation at all three sizes. The preset name was vertically centered,
movement controls gained a 32 pt column gap and the slider value now clears the
floating scrollbar. Each saved PNG's dimensions match its JSON metadata. To
reproduce the selected frames, run the following with an active display.

```sh
joycon2-bridge preview --state output --output output-normal.png
joycon2-bridge preview --state optical --width 900 --height 660 --output optical-compact.png
joycon2-bridge preview --state presets --output presets-normal.png
joycon2-bridge preview --state sensors --output sensors-normal.png
joycon2-bridge preview --state slider --scale 1.5 --output slider-scaled.png
```

Steam detection, virtual device routing, physical gyro accuracy and availability
of the magnetic report remain outside this rendering check.

## Earlier captures through rc.3

| Capture | Logical viewport | Pixels | Scale | Reviewed interaction |
| --- | --- | --- | --- | --- |
| [Setup](screenshots/setup.png) | 1120 × 780 | 1120 × 780 | 100% | Separate simulated BTHUSB and WinUSB services, bind and restore actions |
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

## UB500 setup review for rc.3

The setup capture uses synthetic adapters on ports 2 and 3 with no paired peers.
The left side requires WinUSB and the right already reports that service. Both
actions fit at 900 × 660. At 150% the 1120 × 780 logical viewport produces a
1680 × 1170 image. The selected side, USB identity, warning about Bluetooth
disconnection and confirmation controls were reviewed at all three sizes.
The preview harness can reproduce the confirmation without administrator access.

```sh
joycon2-bridge preview --state winusb --output winusb-review.png
joycon2-bridge preview --state setup --width 900 --height 660 --output compact-setup.png
joycon2-bridge preview --state winusb --scale 1.5 --output scaled-review.png
```

No setup command runs during these previews. The hardware-free review cannot
verify Windows device changes, the UAC prompt or the result of a driver restart.

## Automated checks

All 16 UI tests passed locally on Linux for the rc.3 changes with these checks.

```sh
cargo test --locked -p jc2-app ui::
cargo clippy --locked -p jc2-app --all-targets --no-deps -- -D warnings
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

The adapter tests reverse inventory order and press both the per-side operation
and its confirmation. They verify the exact ID shown in the modal and that
preview activation spawns no work. Additional cases cover a changed service,
duplicate IDs, a failed refresh, canceled elevation, re-enumeration and a
restart-required outcome.

The earlier rc.2 static validation passed with the following commands.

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

## UB500 warning and setup visibility

MOCK_VERIFIED on the candidate based on `294c3e7`. The native Linux
eframe/egui_glow preview under Xvfb was reviewed at 1120 × 780 and 900 × 660
at 100% and 1120 × 780 at 150%. States included setup, warning, winusb,
connected, mode, pressed and slider. The [compact warning example](ub500/warning-compact.png)
and [capture metadata](ub500/warning-compact.json) show the simulated Code 10
radio and an unassigned side. Reproduce with
`joycon2-bridge preview --state warning --width 900 --height 660 --output warning-compact.png`.
A pointer test selects the warning row, opens the exact device review and
checks that a blocked device cannot proceed. No hardware was accessed.

## RC7 controller selection

[Native OEM setup preview](ub500/oem-normal.png) · [capture metadata](ub500/oem-normal.json)

The simulated left UB500 has Code 31 and the right one has Code 14. Both
controller menus exist before discovery. The pointer regression in
`controller_dropdown_opens_before_scan_and_selects_only_its_own_peer` checks
restart blocking, OEM review expiry, the scan prerequisite, selection of a
random-address peer on the right, and clearing that selection. It never contacts
a physical radio. Capture with `joycon2-bridge preview --state oem --output oem-normal.png`.

## RC8 continuous discovery

[Two active scan switches](ub500/scanning-normal.png) · [capture metadata](ub500/scanning-normal.json)

Run `joycon2-bridge preview --state scanning --output scanning-normal.png`.
The native preview uses simulated radios. Reviewed normal, compact and 150%
layouts. The controller rows show independent switches, a SYNC hint, and
a picker. The compact capture scrolls the controller group into view.
The discovery tests cover cancellation, ambiguous candidates, identity changes,
and the decision to start after the final scanner has released its USB lease.

## RC10 paired motion

[Joy-Con pair and Paired gyro](rc10/output-normal.png) shows the right preference in the simulated 1120 × 780 native preview. Also reviewed compact and scaled output, setup, connected, mode, pressed and slider states. The three motion choices fit on a single row. Pointer tests exercise all three choices before Apply. No physical device or Steam session was used.

## RC11 input rate

The simulated diagnostics preview shows 120.0 Hz and 132.5 Hz alongside equal 7.50 ms BLE intervals. These are layout fixtures. The native rendering test checks those labels and values at normal, compact and 150 percent scale. The sensor view identifies manual collection as the only magnetic calibration that pauses input.

RC12 adds the idle trial preview. Render with `preview --state trial` at default,
900 × 660 and 1.5× scale. Confirm that the RAM notice, action and local log path
remain readable. Follow [trial.md](../trial.md) separately for hardware acceptance.

RC13 preview state wake renders the registration review at normal, compact and
1.5× scale. Verify the console warning, action and cancel button. Synthetic
previews cannot register a host. Automated review expiry changes the selected peer.

RC14 preview states armed, trial and diagnostics cover stopped and active
capture controls at normal, compact and 150% sizes. The compact pointer test
arms and disarms recording without issuing an engine command.

RC15 uses the trial and armed previews at 1120 × 780, 900 × 660 and 150%.
The compact layout test checks visibility of a mixed wake and connecting prompt.

RC16 trial and wake previews rendered at normal, compact and scaled sizes. Verify the independent experimental action, registration warning and accessible results directory.

RC17 trial preview rendered at normal, compact and 150% scale. The compact test checks the separate 05 soak action. Verify connection prompts and live Steam input on hardware.

RC18 optical, wake and trial states were rendered at normal, compact and 150% scale. The narrower output list scrolls. Physical click rejection, vibration and wake after sleep require hardware.
