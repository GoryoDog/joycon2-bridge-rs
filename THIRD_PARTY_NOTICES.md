# Third-party components and attribution

Joy-Con 2 Bridge is a changed, independent project. Its Rust application is
GPL-3.0-only; see `LICENSE`. Upstream names identify the source of work and do
not imply endorsement. Nintendo, TP-Link and Logitech names identify devices.

## Codec and protocol observations

The motion codec, history subdivision and arrival-clock adaptation derive from
SmokeyMcGames and Switch2NativeControllerDriver contributors, pinned at
`1e5f843955d80189565dc36b73a53c99efe1f1d5` (GPL-3.0). This implementation changes
the language, framing boundaries, state ownership, validation and density masks.
Detailed file provenance and the owner's Phase2 correction are in
`docs/research/codec.md`. Original upstream notices are preserved in
`docs/research/native-upstream-notices.md`. That archive describes its own
upstream distribution; its drivers, installer and every credited ancestor are
not automatically components of this application.

Source: https://github.com/SmokeyMcGames/Switch2NativeControllerDriver/tree/1e5f843955d80189565dc36b73a53c99efe1f1d5

Public test vectors retain their provenance in `crates/jc2-codec/fixtures`.
The owner's private captures and prior experiment scripts are not distributed.
Normal GATT initialization follows the reviewed successful owner experiment and
corroborating public protocol sources; no proprietary key material is included.

## Realtek loader format

The normal firmware container loader adapts the format handling in Google Bumble
`bumble/drivers/rtk.py`, blob `24bb78b3a911ebcd7d8474bef79ce605b029f035`,
Copyright 2021–2023 Google LLC, Apache-2.0. Original license and attribution are
in `crates/jc2-transport/LICENSE-BUMBLE-APACHE` and `crates/jc2-transport/NOTICE`.
Fragment indexing also references Linux `drivers/bluetooth/btrtl.c`.

Source: https://github.com/google/bumble

The distribution includes the unchanged RTL8761BU firmware and config from
[linux-firmware 20251021](https://gitlab.com/kernel-firmware/linux-firmware/-/tree/20251021/rtl_bt).
Copyright (c) 2010 Realtek Semiconductor Corporation. These separate binary
files are governed by LICENCE.rtlwifi_firmware.txt, reproduced next to them
in firmware/ (release/firmware/ in source). Its limited patent grant covers
the software alone or combined with an OSI-licensed operating system.
No additional patent grant for Windows combinations is implied. The files
are hash pinned and never rewritten on disk.

## Runtime sidecar and Windows driver files

| Component | Pinned revision | License / distribution |
| --- | --- | --- |
| VIIPER server 0.10.0 | `84adecba3a7e109a02a76a8c4ba63192adb9080a` | GPL-3.0; unchanged native Windows upstream executable |
| `viiper-client` 0.10.0 | Cargo.lock registry version/checksum | MIT; official Rust client linked into the application |
| usbip-win2 0.9.8.1 | `55e1fa7f0c2157017b02dc1f3236e98169a535e4` | BSD 2-Clause; four unchanged INF/SYS/CAT files, original notices in the release |

Sources:

- https://github.com/Alia5/VIIPER/tree/84adecba3a7e109a02a76a8c4ba63192adb9080a
- https://github.com/vadimgrn/usbip-win2/tree/55e1fa7f0c2157017b02dc1f3236e98169a535e4

The original usbip installer is used only as a hash-pinned archive during builds.
It is never executed and is not part of the runtime package. No original filter INF is included in the runtime driver bundle or applied by
setup; original upstream source files remain in the corresponding-source archive. The corresponding-source release includes
upstream source archives, their original licenses and vendored dependencies as
described in `release/README.md`. Every downloaded asset and driver file has a
fixed checksum in `release/upstream-assets.json`.

## Rust dependencies and build tools

The full resolved dependency graph and registry checksums are in `Cargo.lock`
and the extractor's separate lock. Native GUI components include egui/eframe;
transport uses nusb, bt-hci-usb and Trouble. Original dependency license files
remain in the vendored corresponding-source archive.

Agentic Engineering Language 0.2.0 is a pinned development tool from
https://github.com/0xff-ai/ael. Its generated schema is used without forking the
official contract language. Node and Go are used in CI/build packaging only.

The development-only `innospect` 0.3.0 archive parser is Apache-2.0, from
https://github.com/ATRAPSLLC/innospect/tree/2e286a43d30cc4a350e02cf45713552b771b56d4.
The parser and its dependency source are included with corresponding source.

## Design workflow

The English `joycon2-native-liquid-design` skill adapts the design workflow of
Google Gemini Demolab's `gemini-frontend-design` skill (Apache-2.0), reviewed at
blob `a9dbdc92e08e7ba7dfba3f5cc00b077bf662e357`:

https://github.com/google-gemini/demolab/tree/main/skills/gemini-frontend-design

The numerical liquid-control guidance was supplied by the project owner. The
native Rust implementation and project design document use that guidance; they
do not embed a WebView, third-party animation library, Apple asset, or video
renderer. Motion constants are project choices rather than official Apple API
requirements. The installed skill separately preserves the upstream Apache-2.0
license and provenance.
