# Architecture contract and evidence

This project uses **Agentic Engineering Language (AEL) 0.2.0**. The canonical
machine-readable design is [`.ael/system.k`](../../.ael/system.k), using the
unmodified KCL schema distributed with the pinned CLI. It is not a custom YAML
format, and it is not an expansion of a project-specific acronym.

The initial architecture contains five owned crates: canonical models and mapping
(`jc2-core`), report decoding (`jc2-codec`), native/mock acquisition
(`jc2-transport`), virtual HID and provisioning (`jc2-output`), and engine/CLI/native
GUI (`jc2-app`). VIIPER and usbip-win2 are external components. The Rust application
has no Python runtime requirement; the native VIIPER sidecar remains a Go program.

## Canonical references

- [AEL v0.2.0 release](https://github.com/0xff-ai/ael/releases/tag/v0.2.0)
- [Official v0.2.0 agent skill](https://github.com/0xff-ai/ael/blob/v0.2.0/skills/ael/SKILL.md)
- [Core schema](https://github.com/0xff-ai/ael/tree/v0.2.0/ontology/ael)
- [Implementation bindings](https://github.com/0xff-ai/ael/blob/v0.2.0/ontology/ael/impl/bind.k)
- [Authoring guide](https://github.com/0xff-ai/ael/blob/v0.2.0/crates/ael-engine/guides/authoring.md)
- [Workflow and CI guide](https://github.com/0xff-ai/ael/blob/v0.2.0/crates/ael-engine/guides/workflow.md)

Use the pinned release's offline `ael doc` reference. Current upstream `main` has
different commands and schema features. In particular, this version uses
`ael reconcile`, and its `impl.Bind` has no `unverified` field. Generated schema
under `.ael/.gen/` is recreated by the CLI and is not a fork maintained here.

## Edit workflow

Run these commands from the repository root with AEL 0.2.0 on Linux, macOS, or a
supported WSL environment:

```sh
ael --version
ael map
ael contract crates/jc2-output/src/lib.rs
ael inspect component.output
ael doc authoring
```

Before implementation changes, read the file contract and the relevant component,
interface, operation, constraints, and decisions. A specification is not proof that
the implementation exists. Add precise `impl.Bind.code` and `verified_by` anchors
when the corresponding source and meaningful verifier exist. Avoid placeholder
anchors, catch-all owners, and tests that merely restate the implementation.

After authorized design and implementation changes, run the relevant Rust tests,
then run:

```sh
ael check --strict --depth
ael lock
ael check --strict --depth
```

`ael check` performs structural checking; **it does not execute Rust tests**.
`ael lock` hashes anchored signatures, verifiers, and labelled sections. Review
its changes together with the implementation. Initial greenfield design was
explicitly authorized before code was written. For later committed design changes,
follow `AGENTS.md` and the official versioned skill; never rewrite contracts or
weaken verifiers solely to remove a failing check.

The `scripts/check-ael.sh` helper verifies the CLI version and performs the strict
structural check. It does not accept changes to a committed specification. AEL's
official v0.2.0 PR workflow explicitly uses `ael check --yes --strict --base "$BASE"`
to inspect the candidate specification after computing a valid target merge base;
human review and repository policy determine adoption. A missing merge base must
fail the check rather than falling back to comparing a revision with itself.

## Evidence semantics

The acceptance register is [acceptance.md](acceptance.md). The initial
architecture/output preflight is recorded in
[local-validation.md](local-validation.md); it explicitly separates Linux mock
execution, Windows cross-compilation, and Windows/hardware execution still pending.

Record one of the following for each result, plus the source revision,
tool/environment versions, command, and durable evidence location:

| State | Meaning |
| --- | --- |
| `IMPLEMENTED` | Reviewable source exists; this does not assert successful execution. |
| `MOCK_VERIFIED` | A named deterministic mock or synthetic fixture passed. |
| `CI_VERIFIED` | A named job passed in the recorded CI environment. |
| `HARDWARE_VERIFIED` | A named acceptance case passed on the recorded real devices and Windows environment. |
| `NOT_RUN` | No qualifying execution evidence exists. |
| `BLOCKED` | An attempted check could not run or complete; record the concrete blocker. |
| `FAIL` | An executed check contradicted its acceptance criteria. |

Do not turn a hardware case into a mock case to label it passed. The `.ael/`
assumptions `scoped_signed_driver_compatibility` and `physical_ub500_transport`
remain explicit until qualifying observations exist. Driver signing evidence
upstream is useful provenance, but it does not establish this project's
installation, Secure Boot, HVCI, or third-party device coexistence results.

## Design choices requiring review

- The initial release has no VR, OSC, DSU, SteamVR, or virtual-HMD scope.
- Native application code uses Rust; VIIPER remains a separate native sidecar.
- Driver provisioning uses unchanged signed upstream material and a recorded
  owned virtual hub. Hardware ID matching alone does not establish ownership.
- Owned device nodes and shared driver packages are separate resources. Upgrade,
  removal, and rollback must preserve unrelated users of shared infrastructure.
- Normal startup cannot install a global root-hub filter or execute the vendor
  installer as a fallback. Ambiguous inventories produce an explicit blocked
  result.
- Output and acquisition continue independently of GUI redraw; disconnect and
  shutdown release only input held by this bridge.
- Windows control tokens are stored in a dedicated directory with a verified
  protected DACL for the current user, SYSTEM, and Administrators. The initial
  implementation supports descendants of LocalAppData or the process temporary
  directory, rejects reparse/network paths, and refuses to adopt an unrelated
  nonempty directory. Nested capture directories use the same privacy boundary.
- Public prereleases retain outstanding hardware checks rather than presenting
  compilation or mock results as a validated controller installation.

These choices are typed entities in `.ael/system.k`; prose here explains their
review and evidence context without adding a second competing schema.
