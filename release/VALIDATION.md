# Release tooling: local preflight evidence

Recorded 2026-12-15. These are local preparation results, not a claim that a
release has been published or that Windows hardware has been tested. The final
workflow run and each archive's generated manifest are the release evidence.

| Check | Local result |
| --- | --- |
| `node --test scripts/package-release.test.mjs scripts/prepare-driver-bundle.test.mjs` | 11 passed |
| Standalone extractor `cargo test --locked` | 2 passed |
| Standalone extractor `cargo fmt -- --check` | Passed |
| Standalone extractor `cargo clippy --all-targets --locked -- -D warnings` | Passed |
| Production `prepare-driver-bundle.mjs` against the pinned public installer | All four extracted file hashes matched the runtime contract |
| ZIP format interoperability with independent `unzip -t` | Passed |
| `actionlint` 1.7.12 against `.github/workflows/ci.yml` | Passed |
| Actual Linux CLI `package-release-smoke.mjs` | Passed: init-config, doctor JSON, 30 reports per controller, observable presses, final release, no held keys |
| Pinned VIIPER source `go mod vendor` with Go 1.27.2 | Passed |
| Full binary/source package from the final committed revision | Deferred to CI after the integrator's reviewed commit |
| Windows catalog/filter trust verification and full GUI build | CI gate; not claimed by these local results |
| Physical UB500, Joy-Con 2 and scoped-driver behavior | NOT_RUN |

The extractor uses the unchanged public usbip-win2 0.9.8.1 x64 installer. Its
SHA-256 is checked before parsing. The exact four `{tmp}` entries are selected;
the broad filter INF and all other archive entries are excluded. The output
hashes are independently checked by the JavaScript orchestration against
`release/upstream-assets.json`, and the packaging test compares those pins with
`crates/jc2-output/src/installer.rs`.

The Node tests exercise cache corruption, a changed download, extra driver files,
modified INF bytes, links/directories, unsafe ZIP names, deterministic ZIP bytes,
source exclusions, offline GUI review links and PNG/metadata consistency, dropped
mock reports, unreleased output and incomplete or incorrect draft-release receipts.
Publication requires exact uploaded sizes and
SHA-256 values before a draft becomes visible as a prerelease.

The local mock smoke uses the real Rust application with a deterministic recording
sink. It observes Shift usage 225, a mouse-button press, final neutral reports,
`neutralized:true`, `held_keys:0` and `hardware_verified:false`. It does not install
drivers or send keyboard/mouse reports to the operating system.

Original upstream release/source pins are in `upstream-assets.json`. Development
tool source references are the official [innospect 0.3.0 source](https://github.com/ATRAPSLLC/innospect/tree/2e286a43d30cc4a350e02cf45713552b771b56d4),
[actionlint 1.7.12 release](https://github.com/rhysd/actionlint/releases/tag/v1.7.12)
and [Go download metadata](https://go.dev/dl/?mode=json&include=all). No private
capture, pairing identity or local configuration is included in this evidence.
