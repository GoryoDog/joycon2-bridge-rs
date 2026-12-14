# Shared development contract

## Product and authority

Build a Python-free native Windows Joy-Con 2 bridge. The first release supports one
left and one right Joy-Con 2 using two dedicated UB500 adapters. Model adapters and
controllers as collections with stable identities so additional adapters and
controllers do not require redesign. VR, OSC, DSU, SteamVR and virtual HMD features
are outside this release.

The owner authorized design, implementation, appropriate mock-based CI, public
repository changes, release packaging and deployment. Continue authorized work
without repeatedly requesting approval. Do not change security policy, driver
signatures, unrelated devices, credentials, or other applications' installations.

## Specification and evidence

Use Agentic Engineering Language (AEL), pinned to the release in the development
tool manifest. Read `.ael/` and use the matching `ael doc` and `ael contract` before
changing a bound implementation. Do not mix schemas or commands from AEL main with
a released CLI. Update intent, behavior, bindings and acceptance evidence together
when an authorized requirement changes. Never disable a failed gate to claim a pass.

`IMPLEMENTED`, `MOCK_VERIFIED`, `CI_VERIFIED`, `HARDWARE_VERIFIED`, `NOT_RUN` and
`BLOCKED` are distinct. AEL `verified_by` points at verifiers; it does not execute
them. Record actual commands, source revisions and CI URLs. Do not fabricate
hardware measurements, output screenshots, driver loading, or successful releases.

## Ownership and coordination

The integrator owns shared manifests, dependency locks, core public APIs, GUI/runtime,
CI, final review, Git commits and publication. Workers edit only assigned paths.
Announce API changes before changing consumers. One writer per file; at most four
active agents. Do not commit, push, tag, publish or rewrite history from a worker.

| Area | Initial owner |
| --- | --- |
| `crates/jc2-core`, app CLI/runtime/IPC/storage, root files | Integrator |
| `crates/jc2-codec`, `docs/research/`, codec fixtures | Protocol worker |
| `crates/jc2-transport`, `crates/jc2-app/src/ui*`, `docs/design/` | Transport/UI worker |
| `.ael/`, `docs/ael/`, `scripts/check-ael*`, `crates/jc2-output` | Output/spec worker |
| `.github/`, release/extractor, packaging scripts, release manifests | Protocol/release worker |

Keep the ownership record in `docs/work-items.md` current. Run broad workspace
verification only under the integrator's coordination. Targeted tests may run in
parallel when they do not mutate shared state or access hardware.

## Implementation boundaries

- Keep transport, framing/codec, canonical input, mapping, output, UI and installation
  separate. GUI redraw must never drive input acquisition or output timing.
- Distinguish raw GATT payloads from report-ID-prefixed packets explicitly.
- Preserve raw unknown fields, timestamps, decoder revision and uncertainty. Use the
  latest reviewed research and add regression vectors before changing algorithms.
- Never silently enable experimental gyro bias learning, temperature compensation,
  causal clock reconstruction or assumed sensor units as measured facts.
- Preserve button transitions and additive mouse deltas. Track source ownership of
  pressed keys. Release only this bridge's inputs on disconnect/mode change/stop.
- Keep per-adapter connection state independent. Do not identify identical dongles
  by enumeration order alone. Reopen fresh handles after reconnect.
- Bind VIIPER control and USB/IP sockets to loopback. Attach to the recorded virtual
  controller, not the first interface returned by enumeration.
- Use unchanged signed driver components. Limit filter registration to the recorded
  managed virtual hub. Treat owned devnodes and shared driver packages separately.
- Never silently fall back to global root-hub filters, generic driver installers,
  test signing, Secure Boot changes, HVCI disablement or physical HID interception.

## Testing and release

Use deterministic mocks for clocks, transport loss/reconnect, report fragmentation,
VIIPER protocol, driver inventory and install plans. Tests must exercise observable
contracts and independent expected values rather than merely repeat implementation.
Run formatting, lint, unit/integration tests, Windows compile/tests, AEL checks and
packaging checks. Document hardware-only acceptance separately.

Do not publish private capture archives, pairing keys, device addresses, credentials
or personal logs. Use synthetic or sanitized fixtures and preserve license and
algorithm provenance. The project is GPL-3.0-only; retain third-party notices.

Package only an explicit file allowlist. Generate checksums and include the source
revision and validation status. Publish a prerelease while hardware validation is
outstanding. A successful build alone is not proof of a working Bluetooth or driver
installation path.
