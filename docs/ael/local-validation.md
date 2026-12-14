# Architecture and output: local preflight evidence

Recorded **2026-12-15 (Asia/Tokyo)** while preparing `0.1.0-rc.1`. These observations
refer to the initial working tree before its final integration commit. They are
preflight evidence, not an assertion that the final release revision, Windows
driver installation, or physical controller operation has passed. The release CI
run and committed lock are the authoritative revision-specific gates.

## Executed checks

Environment: Linux 6.18.64 x86_64; Rust 1.100.1; AEL 0.2.0. Windows code was
cross-checked for `x86_64-pc-windows-gnu`; Windows tests were compiled without
executing them on Linux.

| Check | Observed result | Interpretation |
| --- | --- | --- |
| `cargo test -p jc2-output` | 11 unit tests and 3 local TCP integration tests passed. | `MOCK_VERIFIED`: ownership plans, wire framing, lifecycle and injected failure handling. |
| `cargo clippy -p jc2-output --all-targets --no-deps -- -D warnings` | Passed during output integration. | Static Linux lint check, not driver execution. |
| `cargo check -p jc2-app --no-default-features --tests --target x86_64-pc-windows-gnu` | Passed with the Windows privacy module and output executor. | Windows source/test compilation, with the GUI excluded from this particular check. |
| `cargo clippy -p jc2-app -p jc2-output --no-default-features --all-targets --no-deps --target x86_64-pc-windows-gnu -- -D warnings` | Passed after the final output/removal and privacy edits. | Static Windows target lint check; no Windows processes or device nodes were created. |
| `ael lock` followed by `ael check --strict --depth --no-daemon` | Passed: 48 entities; 0 errors/warnings; 189/189 public symbols covered by source ownership or anchors; 45/45 verifier anchors resolved. | Initial lock changes were reviewed against the implemented signatures and verifiers. This is structural ownership coverage, not test coverage; AEL does not execute verifiers. |

The output regression set includes independently specified keyboard modifiers and
ordinary usages, additive split mouse deltas, normal TCP lifecycle, partial
attachment failure, a nonresponsive management socket, exact instance ownership,
refusal to upgrade another controller's shared package, and bookkeeping-only
finalization of an absent owned device.

The USBIP ABI fixture covers two details checked against the pinned upstream
source: `GET_IMPORTED_DEVICES.size` is the 1,136-byte one-row structure size even
when the buffer has capacity for more rows; a successful one-shot plugin returns
only eight bytes, so the port's location hash is read from a subsequently matched
inventory entry. These fixtures do not establish a successful driver IOCTL on
Windows. The relevant primary definitions are
[the v0.9.8.1 ABI](https://github.com/vadimgrn/usbip-win2/blob/v.0.9.8.1/include/usbip/vhci.h)
and [the IOCTL handler](https://github.com/vadimgrn/usbip-win2/blob/v.0.9.8.1/drivers/ude/vhci_ioctl.cpp).

## Windows execution gates

The following tests are compiled and bound in AEL but their execution remains
`NOT_RUN` in this Linux preflight:

- The Windows job test starts its own temporary child process and verifies that
  closing its job terminates that child. It does not kill processes by name and
  does not establish physical HID release timing.
- Windows privacy tests create temporary state directories, reopen a marked
  private directory, create a nested captures directory, reject an unrelated
  nonempty directory, and reject a deliberately broadened DACL on their own
  temporary directory. They do not alter global or system directory ACLs.
- Scoped provisioning, restart, rollback, and removal require the separate
  hardware acceptance cases. Removal preserves its ownership ledger when Windows
  reports a required restart; later finalization must prove both recorded device
  instances absent before deleting only the ledger.

The Windows privacy boundary is intentionally explicit: a dedicated absolute
directory below LocalAppData or the process temporary directory, a protected DACL
for the current user/SYSTEM/Administrators, and no traversal through reparse or
network paths. Existing unrelated nonempty directories are refused rather than
adopted. The API basis is Microsoft's
[CreateDirectoryW security-descriptor contract](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createdirectoryw)
and [handle-based SetSecurityInfo](https://learn.microsoft.com/en-us/windows/win32/api/aclapi/nf-aclapi-setsecurityinfo).

All physical UB500/Joy-Con 2, driver loading, Secure Boot, HVCI, third-party
coexistence, sustained rate, and end-to-end latency criteria remain **NOT_RUN**.
See [the acceptance register](acceptance.md). Release-tool extraction, packaging,
and checksum observations are recorded separately in
[release/VALIDATION.md](../../release/VALIDATION.md).
