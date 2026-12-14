# Release tooling: local preflight evidence

Recorded 2026-12-15. The original table below records **historical rc.1 local
preparation**, not rc.2 CI success or a published release. The rc.1 draft remains
unpublished and is superseded by a fresh rc.2 candidate with the Phase3 motion
boundary correction. Windows hardware has not been tested. Each candidate's
workflow run and archive manifest identify its own release evidence.

## Historical rc.1 local preparation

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

## Rc.2 publication correction: local checks

Recorded 2026-12-15 against the pending rc.2 implementation. These are local
checks; the fresh rc.2 workflow and publication were still pending at this point.

| Check | Local result |
| --- | --- |
| `node --test scripts/package-release.test.mjs scripts/prepare-driver-bundle.test.mjs` | 16 passed; the original 11 checks remain, with five new publication-contract tests |
| `node --check scripts/package-release.mjs` and its test file | Passed |
| `actionlint` 1.7.12 against `.github/workflows/ci.yml` | Passed |
| Synthetic CLI checksums, paginated draft discovery and draft/public receipt verification | Passed, including refusal of public verification without the numeric release ID |
| `git diff --check` for release tooling changes | Passed |
| Physical UB500, Joy-Con 2 and scoped-driver behavior | NOT_RUN |

The new tests reject ambiguous matching drafts, wrong source commits, already
published candidates, malformed API lists, invalid release IDs, exact existing
tag/release collisions, incomplete or changed uploaded assets, and a published
Git reference that does not point to the verified source commit. They also prove
that the historical rc.1 draft is not selected for rc.2. Test metadata and CLI
archive contents are synthetic; these checks do not create or publish a release.

Read-only GitHub API checks confirmed that `git/matching-refs/tags/<candidate>`
returns an empty list for the absent rc.1 and rc.2 tags, including while rc.1
exists as an unpublished draft. The workflow uses that list for its absence
guard, authenticates draft discovery through the release list, and addresses the
selected draft by immutable ID. It does not depend on a public tag lookup for an
unpublished draft.
