# Release contents and verification

The current candidate is **v0.1.0-rc.13**, a Windows x64 prerelease. Hardware
acceptance is **NOT_RUN**. Automated
tests and a successful native Windows build do not establish radio timing,
controller interoperability, successful driver loading, or coexistence with a
physical mouse. Read `RELEASE_NOTES.md` and the main README before setup.

## Portable layout

Keep the archive's directory structure intact:

| Path | Purpose |
| --- | --- |
| `joycon2-bridge.exe` | Rust desktop application and command-line tools |
| `viiper.exe` | Pinned native VIIPER 0.10.0 sidecar |
| `drivers/usbip-win2/usbip2_ude.inf` | Unchanged upstream virtual-controller package |
| `drivers/usbip-win2/usbip2_ude.sys` | Unchanged virtual-controller driver |
| `drivers/usbip-win2/usbip2_ude.cat` | Upstream signature catalog |
| `drivers/usbip-win2/usbip2_filter.sys` | Unchanged signed filter binary |
| `release-manifest.json` | Source revision, per-file hashes, pinned components and evidence status |
| `licenses/` | Original upstream license texts |
| `docs/` | Allowlisted setup, architecture, validation, design and research text |
| `docs/design/screenshots/` | Seven native preview images with matching metadata; simulated display state |
| `docs/design/ub500/` | Simulated warning and unassigned adapter with capture metadata |
| `.ael/system.k` | Readable architecture contract referenced by the documentation |

The stock usbip installer and its root-hub filter INF are absent. The Windows installer provisions VIIPER output by default after verifying
the installed application and sidecar hashes and checking the user profile.
Only the recorded managed virtual hub receives the scoped filter.
The installer never switches a physical radio. Exit 11 reports incomplete
output setup and 13 requests a restart. The hosted smoke tests use
`/SKIPOUTPUT=1` for both installations to avoid driver changes.
Provisioning may be unsupported on a particular Windows configuration; the
application must stop with a diagnostic in that case. The archive itself does
not install a driver or modify the machine.

Use `SHA256SUMS` from the release to verify both downloadable archives. The
embedded manifest covers every runtime file except the manifest itself. It
records upstream signed-file hashes without rewriting the INF, catalog or
binaries. Windows CI checks the catalog and embedded filter signature without
loading either driver. Runtime setup also checks Windows trust and catalog
association before provisioning. These checks are distinct from hardware
acceptance.

## Build and package

Development requires Rust 1.100.1 and Node 24. The application has no Python
runtime dependency. Node, Cargo, the Inno parser and AEL are development tools.

The standalone extractor uses `innospect =0.3.0` from the committed Cargo lock.
It accepts only the exact SHA-256-pinned public usbip installer, reads it as an
archive, selects four exact `{tmp}` entries and never executes setup code. A
second hash check in the JavaScript orchestration verifies all extracted files.

In Windows PowerShell:

```powershell
node --test scripts/package-release.test.mjs scripts/prepare-driver-bundle.test.mjs
node scripts/prepare-driver-bundle.mjs --cache dist/cache --output dist/driver-bundle
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --release --locked -p jc2-app --target x86_64-pc-windows-msvc
node scripts/package-release-smoke.mjs --app target/x86_64-pc-windows-msvc/release/joycon2-bridge.exe
node scripts/package-release.mjs binary --app target/x86_64-pc-windows-msvc/release/joycon2-bridge.exe --drivers dist/driver-bundle --commit FULL_COMMIT_SHA --output dist/windows-release
```

The release build links the CRT statically and names the Windows MSVC target
explicitly. CI locates `dumpbin.exe` through the installed `vswhere.exe`, inspects
the actual PE dependencies, and rejects MSVC redistributable or debug CRT DLL
imports absent from the bundle. Windows system DLLs remain operating-system
prerequisites. The raw inspection output is retained in the
`windows-pe-dependencies` CI artifact, including when the dependency gate fails.
Dependency inspection is a build gate, not a claim about an unbuilt executable.

The binary packaging command is intended for a Windows build. It refuses a
non-PE application, missing notices, a dirty tracked worktree, a source revision
other than HEAD, changed driver bytes, extra driver files, and unsafe archive
names. The ZIP uses the commit timestamp, sorted entries and deterministic
compression; this does not claim that independently compiled Rust or upstream
executables are bit-for-bit reproducible.

On Linux, the `sources` command packages only explicitly allowed committed
project files and vendors the Rust runtime/build dependencies plus VIIPER's Go
modules. It includes pinned upstream source and license texts. Use Go 1.27.2 for
the source packaging step. All source URLs, release bytes and four driver hashes
are recorded in `upstream-assets.json`; cached assets with a mismatch are rejected
without replacement. The corresponding-source archive contains its own build
instructions and source manifest.

## CI and publication

Every main-branch push and pull request runs Linux/Windows formatting, Clippy,
tests, packaging contract tests and deterministic mock smoke. Windows builds the
actual eframe GUI executable, verifies its PE runtime dependencies, and creates a
reviewable artifact. Linux also checks
the locked AEL 0.2.0 contract. Neither job pairs a controller or installs a driver.

Only a successful push to `main` whose head commit message contains `[release]`
can reach the source and publication jobs. Publication uses that exact
`GITHUB_SHA`. Before creation, it refuses an existing exact tag or any release
using the candidate's tag. It creates a new draft prerelease and uploads the
runtime ZIP, corresponding source archive and checksums without replacing assets.

The workflow discovers the draft from the authenticated, paginated release list.
Exactly one matching tag must exist; its target must be the full source commit,
and its draft/prerelease flags must match. All further operations address that
numeric release ID, because an unpublished draft is not reliably available
through the public tag endpoint. Immediately before publication, the workflow
checks tag absence again and verifies the draft ID, target and server-reported
SHA-256/size of every uploaded asset. It then publishes only that verified draft
by ID. The returned public receipt must preserve the same identity, source and
asset bytes, and the actual Git tag must point directly to the source commit.
Selected draft/public receipts and the final Git reference are retained as a CI
artifact.

A failed upload or pre-publication receipt check leaves a draft unpublished for
review. A post-publication mismatch fails the job without altering tags or
replacing assets. A rerun stops at the existing-tag/release guard. Ordinary
pushes and manual workflow runs do not publish releases.

The earlier **v0.1.0-rc.1 remains an unpublished historical draft**. Its automated
builds passed, but draft lookup by tag failed before publication. The subsequent
Phase3 motion-history correction is included in rc.2, with fresh build and source
artifacts. The rc.2 workflow does not publish, delete, replace or reuse the rc.1
draft or its assets. Historical rc.1 evidence is not evidence of rc.2 CI success;
consult each archive's exact source commit and workflow URL.

## RC3 offline installer

The runtime adds firmware/ with the two unmodified RTL8761BU files and Realtek
licence. On Windows, run scripts/build-installer.ps1 after the binary packaging
step with Inno Setup 6, PowerShell 7 and the CI source SHA and runner temp
variables. Use a disposable CI runner. The script builds the installer from
the same ZIP, checks payload hashes before and after installation, runs the
installed mock and uninstalls. That historical release required manual provisioning.

## RC4 uninstall

Compile with the pinned runtime hash provided by scripts/build-installer.ps1.
The Windows test runner requires a clean account on a disposable GitHub-hosted
machine. The installer smoke suite stops on a malformed ledger, verifies
retention, reinstalls and requests a purge while protecting an unrelated file.
Silent uninstall restores managed devices and keeps the current account's
data unless /PURGEDATA=1 is passed. Interactive program-only uninstall
retains devices, ownership records and data. A failed or pending cleanup
leaves the application installed for recovery. No Windows device is provisioned in CI.
