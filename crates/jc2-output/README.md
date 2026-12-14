# jc2-output

This crate implements the bridge's virtual keyboard/mouse output and explicit
Windows provisioning. Its ordinary `Sink` API is synchronous and runs on a
dedicated worker; it does not acquire input or use GUI redraw for timing.

## Runtime

`ViiperSink::connect` requires a pinned VIIPER 0.10.0 Windows x64 executable and a
valid ownership ledger from provisioning. It starts a separate native process with
both listeners on loopback and automatic local attachment disabled. The executable
must match SHA-256
`e9e534de9884f1db265970ad7ae9acbc972fb7974bac7d011ddd428da8ff75be`.
The worker uses the official `viiper-client = 0.10.0` async API with bounded socket
operations behind the synchronous engine interface.

Each session creates its own VIIPER bus, keyboard stream and mouse stream. USB
keyboard modifier usages are separated from ordinary key usages. Large mouse
deltas are split into additive signed 16-bit reports, with each wheel delta sent
once. Successful TCP writes establish socket acceptance, not observed HID delivery.

Windows attachment enumerates the usbip-win2 interface class and compares its
device instance against the ledger. It never selects the first interface. The
0.9.8.1 `PLUGIN_HARDWARE_ONCE` ABI prevents persistent automatic attachment;
detach is limited to ports successfully returned to this session and checks their
location hashes before removal. No all-port detach call exists.

Stop and failure cleanup attempt neutral reports, drop streams, detach recorded
attachments, and remove only the session's own VIIPER bus. The child process is
assigned to a Windows job with `KILL_ON_JOB_CLOSE`; failure to assign it aborts
startup and terminates that exact child. Normal cleanup also uses the owned child
handle, never a process-name kill. Real crash-to-HID-release timing remains a
hardware acceptance case.

`RecordingSink` is an explicit in-memory test backend. `connect_with_attacher`
allows mock TCP and attachment tests without driver access. It must not be used
to disguise a mock or an unmanaged external server as successful production output.

## Scoped provisioning

The public installation boundary is:

```rust,ignore
let inventory = jc2_output::installer::inspect()?;
let plan = jc2_output::installer::plan(
    &inventory,
    existing_ownership.as_ref(),
    jc2_output::installer::InstallIntent::Provision,
)?;
// Run only in an explicitly elevated helper, after presenting the plan.
let report = jc2_output::installer::apply(&plan, bundle_directory, ledger_path)?;
```

The plan is pure data. The executor rechecks inventory and recomputes the plan;
it rejects stale or modified plans. Existing targets require the application's
ledger, a matching marker in the device's hardware registry key, the expected
hardware ID and service, and the recorded controller-to-hub parent relationship.
An empty owned hub is required for provisioning or removal. Other existing USBIP
controllers must use the same pinned version and unchanged INF hash; a private
devnode does not make the shared kernel service private. Broad upstream filter
registrations and missing ownership produce a blocked result.

The initial executor supports the upstream **usbip-win2 0.9.8.1 x64** package. A
flat bundle directory must contain the four required named assets listed
by `installer::bundle_manifest()`; unrelated files are never executed or staged:

- `usbip2_ude.inf`
- `usbip2_ude.sys`
- `usbip2_ude.cat`
- `usbip2_filter.sys`

All four bytestrings are checked against compiled-in SHA-256 pins. Open read
handles prevent their replacement during provisioning. Windows verifies the CAT
and embedded filter signature, and `SetupVerifyInfFileW` verifies the INF's
catalogue relationship. The UDE package is staged unchanged. A single newly
created owned devnode selects only that INF and is installed through
`DiInstallDevice`; the code does not call a matching-hardware-wide update function.

The unchanged embedded-signed filter image is copied under an immutable hash-based
filename. A separate `JoyCon2BridgeUsbipFilter` kernel service points to that exact
file. Only the recorded owned hub's `UpperFilters` list is extended, preserving
other entries. The executor restarts only that empty hub. If the restart fails,
it attempts to restore the captured filter list and reports the rollback result.

The ledger is written before filter activation. A separate creation journal
retains the exact identity if initial devnode creation fails before a complete
ledger can be written. Recovery from an incomplete journal is an explicit repair
task, not automatic adoption of another matching controller. This initial version
blocks upgrades from unknown driver versions. Removal deletes only the recorded
owned controller; shared driver-store packages and potentially shared filter
resources are retained. Successful Windows removal still checks restart flags.
When Windows requires a restart, the result retains the ownership ledger and
reports `restart_required`. After that restart, another explicit `driver remove`
can finalize the ledger only: an exact Windows lookup must prove that both
recorded instances no longer exist, including disabled or phantom nodes. A
missing device never authorizes adopting or removing a different controller.

Normal startup does not run provisioning. There is no fallback to the stock
installer, the broad root-hub extension INF, certificate installation, test signing,
security-policy changes, physical HID interception, or driver-store cleanup.

## Evidence and remaining limits

The fixture and local TCP tests verify ownership policy, report encoding, normal
lifecycle, partial startup cleanup, and bounded management-socket failures. They
do not prove the upstream drivers load on a target machine. Windows compilation
also does not establish driver loading, HVCI/Secure Boot compatibility, coexistence,
or physical controller input.

Native PnP and driver IOCTL calls execute on the output/provisioning worker and can
outlast a caller's response deadline if Windows or the driver stops responding.
A timeout therefore reports uncertainty rather than authorizing a concurrent
repair or a different controller. Do not retry provisioning until its live state
has been inspected. The hardware acceptance register is
[`docs/ael/acceptance.md`](../../docs/ael/acceptance.md).

## Protocol and package provenance

- [VIIPER 0.10.0 Rust client](https://github.com/Alia5/VIIPER/tree/v0.10.0/clients/rust)
- [VIIPER server options](https://github.com/Alia5/VIIPER/blob/v0.10.0/docs/cli/server.md)
- [usbip-win2 0.9.8.1 driver ABI](https://github.com/vadimgrn/usbip-win2/blob/v.0.9.8.1/include/usbip/vhci.h)
- [usbip-win2 signed release](https://github.com/vadimgrn/usbip-win2/releases/tag/v.0.9.8.1)
- [HIDMaestro scoped-filter design reference](https://github.com/hifihedgehog/HIDMaestro/blob/master/sdk/HIDMaestro.Core/Internal/Usbip/UsbipDriverInstaller.HubFilter.cs)
- [Cross-published per-file hashes](https://github.com/hifihedgehog/HIDMaestro/blob/master/sdk/HIDMaestro.Core/UsbipPackage.json)
- [Windows class-installer completion and restart requirements](https://learn.microsoft.com/en-us/windows/win32/api/setupapi/nf-setupapi-setupdicallclassinstaller)

The scoped-filter design is a reference, not proof of this implementation's
runtime compatibility. Native driver binaries and their signatures are unchanged.
