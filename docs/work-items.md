# Initial release work items

Owner authorization: 2026-12-15, initial Windows bridge, CI and release deployment.

| ID | Work | Owner | Status |
| --- | --- | --- | --- |
| JC2-001 | AEL specification and acceptance contracts | Output/spec | LOCAL_CONTRACT_VERIFIED |
| JC2-002 | Reviewed Phase2 codec and regression fixtures | Protocol | LOCAL_MOCK_VERIFIED |
| JC2-003 | Dual-adapter raw USB HCI/BLE transport | Transport | LOCAL_MOCK_VERIFIED / WINDOWS_COMPILE_VERIFIED |
| JC2-004 | Canonical model, configuration and source-aware mapping | Integrator | LOCAL_MOCK_VERIFIED |
| JC2-005 | VIIPER output and scoped Windows installation | Output/spec | LOCAL_MOCK_VERIFIED / WINDOWS_COMPILE_VERIFIED |
| JC2-006 | Background runtime, IPC and CLI | Integrator | LOCAL_MOCK_VERIFIED |
| JC2-006-UI | Native liquid GUI, English skill, rendered review | Transport/UI + Integrator | LOCAL_MOCK_VERIFIED / NATIVE_RENDER_REVIEWED |
| JC2-007 | Deterministic integration tests and Windows CI | Protocol/release + Integrator | RC1_CI_VERIFIED / RC2_PENDING |
| JC2-008 | Review, package and publish prerelease | Protocol/release + Integrator | RC1_UNPUBLISHED / RC2_IN_PROGRESS |
| JC2-HW | Two UB500 + L/R + physical G600 acceptance | Owner hardware | NOT_RUN |

Workers do not change another owner's files without a handoff. The integrator alone
updates this record, shared APIs, manifests, the dependency lock and publication.
