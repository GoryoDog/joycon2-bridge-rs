# Native controller acquisition

This crate implements an actual USB HCI and BLE/GATT path. It is not a wrapper
around Python or the Windows Bluetooth GATT service. Physical validation of this
Rust path remains **NOT_RUN** until it is exercised with the target Windows PC,
two UB500 adapters and the left/right controllers.

## Ownership and startup

`enumerate_adapters` lists the established UB500 USB ID `2357:0604`.
`spawn_adapter` opens only the exact recorded USB instance identity. Windows must
already expose that dedicated adapter through WinUSB. This crate does not install
or replace drivers. Moving an adapter without a USB serial number to another
port may require assigning its new identity in configuration.

`AdapterBinding.device_id` holds this physical selector; `adapter_id` remains the
application's logical identity in all controller events when a port is remapped.

Each adapter runs on its own thread with a current-thread Tokio runtime and a
separate Trouble host. A process ownership lease prevents duplicate opens. USB
handles are reopened after connection failure. Shutdown schedules disconnect and
allows a short drain before dropping handles. The event consumer must release a
source's held input on `Disconnected`, `Failed` and `Stopped`.

The host uses the physical adapter's public Bluetooth address. A bounded scan is
available through `spawn_scan`. The GUI uses cancellable `spawn_discovery` on
an idle adapter. It parses [Nintendo manufacturer data](https://github.com/ndeadly/switch2_controller_research/blob/master/bluetooth_interface.md#bluetooth-le-advertisements)
to distinguish left (2067) and right (2066) without a local name. For a new
automatic selection, host targeting and wake fields must be clear.
After link loss, a 150 ms passive observation is followed by targeted LE Create
Connection using the same saved peer and address kind. This lets the initiator catch
brief directed advertising. Input expiry still releases controls independently of
radio supervision. A stalled stream refreshes the CCCD once without disabling it.

Only an explicit idle registration starts the 0x15 exchange. Require a fresh open
SYNC advertisement matching address, address kind and side. Read the public address
from this USB controller. Validate replies in sequence including the returned peer.
Do not retry a partial registration. No keys are logged or saved by the app.
Registration changes the controller's remembered host. Physical acceptance is pending.
Protocol references include [joy2-input](https://docs.rs/crate/joy2-input/0.2.1),
joy2-protocol 0.2.1 command framing and libjoy2 0.2.1 bonding responses.

## Realtek initialization

The USB RTL8761BU entry in [Linux btrtl.c](https://linux.googlesource.com/linux/kernel/git/torvalds/linux/+/f1e50b1bcc2377f16574f891c8650def928647ee/drivers/bluetooth/btrtl.c)
lists HCI revision before version. The cold Read Local Version response carries
version 0x0a first, then revision 0x000b, with LMP subversion 0x8761.

For a cold RTL8761BU, configure a directory containing unmodified vendor files:

- `rtl8761bu_fw.bin` is required.
- `rtl8761bu_config.bin` is optional for this established chip profile.

The loader validates the known ROM/HCI identity, Realtek epatch container, project
ID, variant and all ranges before issuing the normal firmware download commands.
It never rewrites the supplied files. An already running controller is not forced
back into ROM. Other Realtek families are deliberately rejected until a separate
reviewed adapter profile is added. No firmware binary is bundled or downloaded by
this crate.

The upstream linux-firmware WHENCE identifies these binaries under Realtek's
`LICENCE.rtlwifi_firmware.txt`. That license has copyright redistribution conditions
and a limited patent clause. Firmware packaging is a separate release decision;
the application's GPL license does not relicense vendor firmware.

## GATT framing and timing

The initial profile registry contains versioned left/right definitions. The right
uses the established 17-byte zero prefix on its combined command characteristic.
The left uses the generic command characteristic established in Switch2Native; a
left combined-command UUID or prefix is not assumed.

Both request an ordinary 7.5 ms connection interval by default and expose the
actual negotiated interval in events. A per-thread bounded packet pool uses 521
bytes so Trouble requests ATT MTU 517 **before** discovery/startup. Only packed
left/right characteristics are emitted as `RawReport` with `RawGatt` framing.
The common input characteristic is not mislabeled as a packed report.

For the v2 left and v13 right profiles, [Select Input Report](https://github.com/ndeadly/switch2_controller_research/blob/a3306b473acff0d6844fb1e288883a3940df0baf/commands.md#subcommand-0x0a---select-input-report)
uses the physical [report IDs](https://github.com/ndeadly/switch2_controller_research/blob/a3306b473acff0d6844fb1e288883a3940df0baf/hid_reports.md#input-report-0x07)
0x07 (L) or 0x08 (R). The old 0x09 payload selects a Pro Controller 2 format.
The same side ID restores packed input after opt-in calibration. The 0x09/07
player LED command belongs to a separate command namespace.

`received_micros` is the host timestamp when this process consumes the GATT
notification, using one monotonic epoch shared by adapter threads. It is not a
sensor sample time or a measured radio latency. No 200 Hz or dual-controller rate
is promised. A full consumer queue ends acquisition explicitly instead of silently
dropping button reports. Underlying radio loss and host-stack notification loss
still require hardware characterization.

## Source provenance

- Trouble stable tag `trouble-host-v0.8.0`, commit
  `42e3e04de00db3951b126741e1f3602bfdf5df47` (MIT OR Apache-2.0):
  <https://github.com/embassy-rs/trouble/tree/trouble-host-v0.8.0>
- `bt-hci` 0.10.1 and `bt-hci-usb` 0.2.0 (MIT OR Apache-2.0):
  <https://github.com/embassy-rs/bt-hci>
- Realtek container format reference, Google Bumble (Apache-2.0), source blob
  `24bb78b3a911ebcd7d8474bef79ce605b029f035`:
  <https://github.com/google/bumble/blob/main/bumble/drivers/rtk.py>
- Normal transfer boundary/index behavior, Linux `btrtl.c` (GPL-2.0):
  <https://github.com/torvalds/linux/blob/master/drivers/bluetooth/btrtl.c>
- The user-supplied normal `12_Bumble_JoyCon2_7p5ms_MTU.py` baseline establishes the
  right MTU and framing baseline. RC9 corrects the physical input selector. Private device addresses and captures are not included.
- Public Switch2Native sources establish left generic-command UUID and the normal
  motion-configuration command; the repository's research provenance pins that
  GPL-3.0-only reference. No later firmware experiment is incorporated.

Pure tests cover container validation, fragment boundaries, address/UUID byte
order, command framing, ACK matching, ownership and deterministic reconnect/stop.
They establish software behavior only. Windows build results and hardware
acceptance are tracked separately in the repository's release evidence.

### Established stream recovery in RC10

Only opt-in magnetic collection needs the common input subscription. After the first valid packed report, three seconds of silence outside magnetic collection trigger a single side CCCD disable/enable with a one-second deadline. A fresh packed notification resets the guard. Failure or another three seconds of silence enters the existing per-adapter recovery loop. When the saved peer's connectable advertisements are not observed for 12 seconds, the same address and kind remain the only allowed target for a bounded connection attempt. The engine's independent input expiry remains 500 ms by default.
