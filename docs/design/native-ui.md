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
Explicit setup controls are the only UI entry points for elevated driver changes.
Selecting a mode, changing appearance or opening Diagnostics never installs drivers.
The background output setup job waits for the elevated helper to finish, reads its
nonce-bound result, reloads the saved configuration on success, and reports any
restart requirement. A helper error remains available in full under Details and
Diagnostics. Merely opening the Windows consent dialog does not indicate success.

Device selection uses exact enumerated identities. Scanning requires an idle,
selected adapter; discovered peers retain public/random address kind. Configuration
changes are validated and saved explicitly. While running, mapping and mode changes
use the authenticated local engine API. Errors remain readable inline.

## Output profiles and named presets

**Controllers** selects the active sides. **Output** selects what those sides
send. Both selectors use the same 48 pt track, a maximum width of 672 pt and a
sliding lens. Tab moves focus and the arrow keys move one selection at a time.
The 152 × 40 pt **Apply changes** action submits the edited mapping, including
automatic sensor options, to the live engine. Offline it saves the configuration.
Starting the bridge also saves the current configuration.

| Output selection | Behavior with both controllers active |
| --- | --- |
| Joy-Con pair | New default and migration destination for the Pro profile. Two virtual Joy-Con devices. Paired gyro offers Prefer left, Prefer right (default) and Independent. Apply commits the draft. |
| Optical mouse | Left side feeds the gamepad. The right optical sensor moves the pointer. Right-side mouse button assignments and optical sensitivity are shared with Keys & mouse. |
| Keys & mouse | Keyboard and mouse assignments, pointer sources and movement controls are editable. Existing mappings without a profile retain this mode. |

**Button mappings** expands above the movement controls. A row pairs the
controller side and button with a keyboard usage or mouse click. The slider
readout has a 16 pt right inset to clear the scrollbar. Opening a preset
preserves valid imported values outside the slider's editing range.

Enter a name in the 220 × 40 pt field, then choose **Save preset**. Existing
names show **Update preset**. Names are trimmed and limited to 32 characters.
**Load preset** replaces the working copy. **Delete** requires confirmation
and keeps the current bindings. Presets share `ui-preferences.json` with
appearance preferences. Writes are serialized. Preset storage and recall
exclude device identities, calibration data and sensor permissions. Loading a
preset preserves the current automatic calibration policy.

## Motion calibration

Hide connection setup to expose 32 pt actions for each controller. During real
streaming, choose **Calibrate gyro** and keep the controller still for 3 seconds.
The automatic check uses a saved manual reference once per connection.

Enable experimental **Magnetic input** while stopped and apply the change before
starting the bridge. **Magnetometer** requests a sweep on that side. Rotate
through all axes while that controller's output is suspended for up to 60 seconds.
Automatic magnetic calibration is separately opt-in while stopped. With no stored
fit it listens for concurrent common data on the first stream after startup.
It never switches the input mode. Firmware support remains unverified.
The six-column Diagnostics grid separates measured Input rate in Hz from
BLE interval in ms. An em dash marks a rate window still collecting data.
Diagnostics can display raw XYZ and an accepted corrected vector. These values
do not steer the pointer or supply a heading.

**Clear** opens a confirmation that cancels collection and removes both stored
calibrations for the selected controller. A change of Bluetooth address or address
kind also invalidates both records for that side. Simulation disables the manual
calibration and clear actions.

## Dedicated UB500 workflow

The 224 × 32 pt **Connection setup · WinUSB** action opens the group.
Each side has its own 40 pt adapter picker. Its label includes USB port and driver
service. The list exposes the full location and exact transport identity on hover
and disables identities assigned elsewhere. Refresh is a 32 pt action in the group
header. Each 164 × 32 pt driver action stays visible while setup is open.
A 13 pt hint explains unavailable actions. A present UB500 can be selected
without a USB interface. Its Windows problem code precedes its port and
service. Scanning requires a started WinUSB device visible to transport.
No adapter is assigned by enumeration order.

A selected Windows Bluetooth service offers **Set up WinUSB**. A selected WinUSB
service offers **Restore Bluetooth**. The 32 pt action opens a centered confirmation
with 24 pt padding, a 20 pt radius, a maximum content width of 460 pt and a black
backdrop at alpha 62/255. The dialog shows the side, location, full device ID and
the consequence of switching drivers. Its single primary 48 pt button confirms
the direction. Cancel, Escape or backdrop dismissal leaves the device untouched.

The bridge saves the selected configuration before requesting a bind. The GUI
invokes the same executable's elevated CLI on a background thread. The helper
checks the exact USB instance, current INF and signed target. An OEM BTHUSB
source requires explicit confirmation and a unique signed reverse model matching
the UB500. OEM WinUSB remains unsupported. The Bluetooth controller combo opens
even before discovery, with separate results per side and manual entry under
Connection details. After completion, including failures, the
UI discards cached inventory and scan results and requests fresh enumeration.
A reported restart blocks physical setup, scanning and native start in that
window. The reminder lasts only for the current GUI session.

On Windows, **Scan & auto-connect** waits for a matching Joy-Con 2 on each side.
Both switches can be active. A manual stop disarms automatic startup for the group.
The picker remains available during discovery. Engine recovery appears as
**Scanning to reconnect** and ends on Stop. Each setup switch requires a uniquely selected
WinUSB radio while the engine is idle. A blank firmware field uses the firmware
shipped beside the executable. Virtual output setup stays separate
from radio selection. Simulation disables hardware setup actions.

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

## RC12 diagnostics

While idle, Diagnostics offers Start 200 Hz trial with the two-radio RAM disclosure
and result path. The engine owns the clock and updates the phase and motion prompt.
Stop remains the toolbar action. Preview state trial cannot launch an engine.

## RC13 button wake

An idle configured tile offers a 200-point Set up button wake action. Review uses
24-point padding, 20-point corners and a maximum width of 460 points. Show the
side, peer, USB identity, console pairing consequence and physical SYNC step.
Dismiss the review if the binding changes. Registration runs off the UI thread.

## RC14 recording

Diagnostics shows the local capture switch and destination above the trial
action while stopped. The armed caption describes the next launch. During
operation the switch reflects the engine snapshot. No persistent preference.

## Button wake diagnostics

Use the existing 40-point secondary button (210 points wide) and 10-point
horizontal gaps. The two side prompts share the fixed header above the scroller
and update at 200 ms intervals while the diagnostic process runs.

## RC16

Diagnostics adds a separate experimental 400 Hz action below the original tests. The fixed header prompts each side for a button first and SYNC only on timeout. Registration review warns about replacing the console pairing.

## RC17

Diagnostics offers a 60-minute 05-only Joy-Con trial alongside the 200 Hz trial. Explain the address broadcast before launch. Keep the output-free comparison separate. Engine status gives side-specific wake prompts and a common clock for the guided first 90 seconds.

## RC18

Optical mouse exposes both sticks and their four directions. Keep the Register action explicit and distinguish stored host plus first input from a verified button wake. The 05 trial prompts for a full minute of rotation and finishes the guided part with Steam rumble.
