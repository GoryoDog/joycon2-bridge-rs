import ael
import ael.impl
import ael.ref

# Canonical schema: 0xff-ai/ael v0.2.0. Hardware evidence lives in docs/ael/.
# Greenfield intent is authored before implementation; live bindings are added as code lands.

ael.Requirement("native_desktop_bridge") {
    title = "Native desktop bridge"
    statement = "Rust owns the desktop interface, controller processing, configuration, and application lifecycle without requiring Python on the user's Windows machine."
}

ael.Requirement("independent_controller_input") {
    title = "Independent controller input"
    statement = "The bridge models left and right Joy-Con 2 devices separately and exposes each device's connection and input state."
}

ael.Requirement("keyboard_mouse_output") {
    title = "Steam Input gamepad and configurable desktop output"
    statement = "Fresh settings expose two complementary first-generation Joy-Con HID devices. The user can select optical mouse or custom keyboard and mouse presets. The two Joy-Con endpoints and both VIIPER desktop devices use the same explicitly selected USBIP controller."
}

ael.Requirement("bounded_failure_recovery") {
    title = "Bounded failure recovery"
    statement = "Transport loss, output loss, and application shutdown retire held input state and expose actionable failures instead of claiming success."
}

ael.Requirement("reviewable_release_evidence") {
    title = "Reviewable release evidence"
    statement = "Release documentation distinguishes implemented behavior, automated verification, and pending Windows hardware validation with reproducible commands and versioned dependencies."
}

ael.Constraint("no_vr_scope") {
    title = "Desktop scope only"
    statement = "The initial product contains no VR integration, OpenVR dependency, SteamVR driver, or VR-specific controller routing."
    category = "policy"
    scope = [ref.component("core"), ref.component("codec"), ref.component("transport"), ref.component("output"), ref.component("app")]
}

ael.Constraint("signed_driver_boundary") {
    title = "Existing signed driver boundary"
    statement = "Driver provisioning preserves upstream signed packages and binaries without editing signed INF files, importing private certificates, or enabling test signing."
    category = "security"
    scope = [ref.component("output")]
}

ael.Constraint("owned_hub_scope") {
    title = "Owned virtual hub scope"
    statement = "Filter registration and device restarts target recorded application-owned virtual hardware instances while preserving unrelated devices and shared driver infrastructure."
    category = "compatibility"
    scope = [ref.component("output")]
    description = "A compatible hardware ID alone does not prove application ownership. Provisioning must retain concrete instance ownership and refuse ambiguous or shared targets."
}

ael.Constraint("no_global_installer_fallback") {
    title = "No global installation fallback"
    statement = "Normal application startup never runs the vendor installer, installs a broad USB root-hub filter, or repairs unknown driver state automatically."
    category = "policy"
    scope = [ref.component("output"), ref.component("app")]
}

ael.Constraint("local_control_endpoints") {
    title = "Local control endpoints"
    statement = "VIIPER control and USBIP transport bind to loopback, and automatic attachment remains disabled when the bridge manages controller ownership."
    category = "security"
    scope = [ref.component("output"), ref.component("app")]
}

ael.Constraint("honest_hardware_evidence") {
    title = "Honest hardware evidence"
    statement = "Mock and static test results never establish physical UB500 compatibility, real controller timing, driver coexistence, Secure Boot, or HVCI compatibility."
    category = "policy"
    scope = [ref.component("transport"), ref.component("output"), ref.component("app")]
}

ael.Constraint("gpl_distribution") {
    title = "GPL source distribution"
    statement = "The project distributes its source under GPL-3.0-only and retains attribution and license obligations for incorporated protocol references and bundled dependencies."
    category = "policy"
    scope = [ref.component("core"), ref.component("codec"), ref.component("transport"), ref.component("output"), ref.component("app")]
}

ael.Constraint("native_accessible_visuals") {
    title = "Native accessible visual design"
    statement = "The native egui interface uses white and light-gray surfaces, keyboard-accessible controls, and reduced motion without coupling visual updates to input timing."
    category = "policy"
    scope = [ref.component("app")]
    description = "The approved visual direction uses #ffffff and #efeff4, restrained liquid-like accents, native rendering without a WebView, and screenshot review; review evidence is recorded separately."
}

ael.Interface("canonical_controller_events") {
    title = "Canonical controller events"
    statement = "Typed Rust events carry device identity, connection state, and decoded controller values without exposing transport handles to mapping code."
    mechanism = "api"
    compatibility = "Workspace crates evolve together in the initial 0.x release; persisted configuration carries an explicit schema version."
}

ael.Interface("joycon_report_format") {
    title = "Joy-Con report format"
    statement = "The codec validates the selected versioned report layout before decoding button, stick, motion, and optical fields into canonical values."
    mechanism = "format"
    compatibility = "Unknown report versions and insufficient lengths return explicit errors; fixtures identify their format provenance."
}

ael.Interface("controller_transport") {
    title = "Controller transport boundary"
    statement = "Native and mock transports expose controller observations and explicit connection failures through a common interface owned by the transport crate."
    mechanism = "stream"
    delivery = "Connection state is explicit; mock observations carry no claim of physical Bluetooth or USB verification."
}

ael.Interface("mapped_hid_actions") {
    title = "Mapped HID actions"
    statement = "Mapping produces typed gamepad, keyboard and mouse actions that output implementations consume without invoking GUI or Bluetooth functions."
    mechanism = "api"
    compatibility = "Workspace-internal Rust types are changed together with their mapping and output tests."
}

ael.Interface("viiper_local_api") {
    title = "VIIPER local API"
    statement = "The Rust output client creates virtual HID devices through null-terminated TCP commands and sends persistent binary report streams on loopback."
    mechanism = "wire"
    compatibility = "The release records compatible VIIPER server and official Rust client versions."
}

ael.Interface("usbip_owned_controller") {
    title = "Owned USBIP controller"
    statement = "The Windows output adapter selects a recorded controller instance and validates ownership before attachment, detachment, filter registration, or restart."
    mechanism = "api"
    compatibility = "Upstream signed usbip-win2 binaries remain unchanged; undocumented ownership assumptions do not authorize a controller mutation."
}

ael.Component("core") {
    title = "Core model and mapping"
    statement = "The core crate defines canonical identities, configuration, input events, and deterministic mappings without platform, transport, or presentation dependencies."
    runtime = "in_process_rust_crate"
    implements = [ref.interface("canonical_controller_events"), ref.interface("mapped_hid_actions")]
    forbids = [ref.component("codec"), ref.component("transport"), ref.component("output"), ref.component("app"), ref.component("viiper"), ref.component("usbip_win2")]
    satisfies = [ref.requirement("native_desktop_bridge"), ref.requirement("independent_controller_input")]
}

ael.Component("codec") {
    title = "Versioned report codec"
    statement = "The experimental raw 05 decoder isolates side-specific controls and nominal IMU ranges from packed history. The codec crate validates controller payloads and decodes known report layouts using versioned constants and attributable protocol fixtures, distinguishing a zero-length motion envelope from a valid zero-duration motion block."
    runtime = "in_process_rust_crate"
    uses = [ael.Use(ref.component("core")) { purpose = "Returns canonical input values and device identities." }]
    forbids = [ref.component("transport"), ref.component("output"), ref.component("app")]
    implements = [ref.interface("joycon_report_format")]
    satisfies = [ref.requirement("independent_controller_input")]
}

ael.Component("transport") {
    title = "Controller transport adapters"
    statement = "The transport crate owns USB and Bluetooth communication, cancellable discovery, independent saved-peer recovery scans with bounded connection attempts, and deterministic mock observations. After a stall, refresh notifications once. For established 05 trial input, retire a silent session after the bounded refresh and grace period. Keep packed link supervision unchanged. Recovery quickly targets the saved address. Only an explicit idle host registration with fresh open SYNC evidence may write the selected adapter address to one Joy-Con. Default physical Joy-Con 2 input selects report 0x07 on the left and 0x08 on the right. Normal streaming and player light requests require a 63-byte notification on the matching side characteristic. Only the explicit dual-radio trial or idle protocol diagnostic may activate the pinned v26 volatile selector. Only the explicit short 400 Hz diagnostic and 05 soak may use v28. In the soak only, disable the side CCCD and require 60 or 63 raw bytes on common for controls, liveness and player lights. For the initial scan only, follow an unsuccessful button window with one bounded Find Controller advertisement for the selected peer, stop it and prompt for SYNC if needed. Both require payload and readback checks and restoration on shutdown. The isolated protocol diagnostic never opens output. Observe same-side mismatches without retargeting. Separate button attempts from prompted SYNC fallback. Inspect pairing count and host addresses without reading keys. Registration runs the Joy-Con identity prelude, verifies the AES challenge, commits once, checks storage and observes first side input. Only a later live button test verifies wake. Avoid redundant updates on established v28 links and bound early recovery. Bound per-side vibration feedback and record delivery counters in the common soak with a 60-second magnetic sweep with one optional ten-second extension inside the same test. Preserve samples across same-peer reconnects. Check all collected samples first. Report a robust candidate separately with excluded counts and full validation error. Never apply trial candidates. Trace saved-peer advertisements, redacted target classification, host connection request, link and first valid-length notifications in one session. Button wake also runs alone without registration. A guided motion capture waits for both radios, timestamps raw input before analysis and switches subscriptions on a shared 90-second schedule without applying candidates. Compare notification order, skip redundant stages on sustained overlap, separate ATT reads and restore temporary changes. Compare keepalive by side, separate concurrent common notifications from fallback reads, and evaluate calibration without changing input modes or saved coefficients."
    runtime = "in_process_rust_crate"
    uses = [
        ael.Use(ref.component("core")) { purpose = "Uses canonical device identities and connection events." }
    ]
    forbids = [ref.component("codec"), ref.component("output"), ref.component("app")]
    implements = [ref.interface("controller_transport")]
    satisfies = [ref.requirement("independent_controller_input"), ref.requirement("bounded_failure_recovery")]
}

ael.Component("output") {
    title = "Virtual HID output"
    statement = "The explicit 05 soak uses a shared absolute 2500 microsecond clock with a high resolution Windows timer. Coalesce missed deadlines. Distinguish host requests, idle slots, missed slots and complete USB/IP input responses per side. The output crate manages independent loopback Joy-Con HID endpoints, VIIPER reports, owned USBIP attachment, and scoped provisioning while keeping ordinary input processing unprivileged. Paired gamepad reports go directly to bounded HID sample queues without a control thread round trip."
    runtime = "in_process_rust_crate"
    uses = [
        ael.Use(ref.component("core")) { purpose = "Consumes mapped actions and reports output status." }
        ael.Use(ref.component("viiper")) { purpose = "Creates and updates virtual HID keyboard and mouse devices." via = [ref.interface("viiper_local_api")] }
        ael.Use(ref.component("usbip_win2")) { purpose = "Attaches virtual USB devices to the explicitly owned Windows controller." via = [ref.interface("usbip_owned_controller")] }
    ]
    forbids = [ref.component("codec"), ref.component("transport"), ref.component("app")]
    consumes = [ref.interface("mapped_hid_actions"), ref.interface("viiper_local_api"), ref.interface("usbip_owned_controller")]
    satisfies = [ref.requirement("keyboard_mouse_output"), ref.requirement("bounded_failure_recovery")]
}

ael.Component("app") {
    title = "Desktop application runtime"
    statement = "The application crate composes the engine, command interface, local lifecycle control, and native egui desktop interface around shared Rust services. An explicit one-hour dual-radio 05 soak uses common input exclusively, counts USB/IP input replies separately from radio notifications, and evaluates stationary and magnetic candidates without persistence. Local capture can be armed once before starting and preserves common notifications and side input during trials."
    runtime = "native_windows_executable"
    uses = [
        ael.Use(ref.component("core")) { purpose = "Loads configuration and maps controller input." }
        ael.Use(ref.component("codec")) { purpose = "Displays protocol diagnostics and validated report information." }
        ael.Use(ref.component("transport")) { purpose = "Discovers and operates native or mock controller sources." }
        ael.Use(ref.component("output")) { purpose = "Starts and stops virtual HID output through explicit lifecycle operations." }
    ]
    consumes = [ref.interface("canonical_controller_events"), ref.interface("controller_transport"), ref.interface("mapped_hid_actions")]
    implements = [ref.interface("engine_control_protocol")]
    satisfies = [ref.requirement("native_desktop_bridge"), ref.requirement("bounded_failure_recovery"), ref.requirement("reviewable_release_evidence")]
}

ael.Component("viiper") {
    title = "VIIPER native sidecar"
    statement = "The upstream Go executable serves virtual USB HID devices through local control and USBIP endpoints without a Python runtime."
    external = True
    runtime = "native_go_subprocess"
    implements = [ref.interface("viiper_local_api")]
}

ael.Component("usbip_win2") {
    title = "Signed USBIP host driver"
    statement = "Upstream signed usbip-win2 components provide Windows virtual USB attachment while application ownership controls the selection of managed virtual hardware."
    external = True
    runtime = "windows_signed_driver"
    implements = [ref.interface("usbip_owned_controller")]
}

impl.Bind(ref.component("core")) { owns = [impl.glob("crates/jc2-core/**")] }
impl.Bind(ref.component("codec")) { owns = [impl.glob("crates/jc2-codec/**")] }
impl.Bind(ref.component("transport")) { owns = [impl.glob("crates/jc2-transport/**")] }
impl.Bind(ref.component("output")) { owns = [impl.glob("crates/jc2-output/**")] }
impl.Bind(ref.component("app")) { owns = [impl.glob("crates/jc2-app/**")] }
impl.Bind(ref.component("viiper")) { packages = ["viiper-client", "viiper_client"] }

ael.Decision("rust_application_go_sidecar") {
    title = "Rust application with VIIPER"
    statement = "The product keeps the established native VIIPER sidecar while replacing Python application logic with Rust components and a native GUI."
    rationale = "A Python-free deployment does not require rewriting an existing native USBIP server or creating a new kernel driver."
    motivated_by = [ref.requirement("native_desktop_bridge"), ref.requirement("keyboard_mouse_output")]
    governs = [ref.component("core"), ref.component("app"), ref.component("output"), ref.component("viiper")]
    rejected_alternatives = {
        "new_kernel_driver" = "Adds a new signing and deployment obligation without resolving the application migration requirement."
        "python_runtime" = "Retains the deployment dependency that motivates this project."
        "rewrite_viiper_immediately" = "Expands the initial scope before controller and output behavior are validated."
    }
}

ael.Decision("scope_filter_to_owned_hub") {
    title = "Scope filter to owned hub"
    statement = "Provisioning registers unchanged signed filter code only against a recorded application-owned virtual hub and rejects ambiguous existing installations."
    rationale = "The project requires a narrow mutation boundary and cannot treat unrelated physical or shared virtual devices as application-owned."
    motivated_by = [ref.constraint("owned_hub_scope"), ref.constraint("signed_driver_boundary"), ref.constraint("no_global_installer_fallback")]
    governs = [ref.component("output"), ref.interface("usbip_owned_controller")]
    assumes = [ref.assumption("scoped_signed_driver_compatibility")]
    rejected_alternatives = {
        "stock_root_hub_extension_install" = "Applies a broader installation boundary than the application-owned virtual hub."
        "first_matching_controller" = "A matching driver interface does not identify this application's controller."
        "modify_signed_inf" = "Changes the signed package and violates the existing-signature requirement."
    }
}

ael.Decision("evidence_before_hardware_claims") {
    title = "Evidence before hardware claims"
    statement = "Initial releases publish exact automated results and retain hardware acceptance as NOT_RUN until observations from the specified Windows environment exist."
    rationale = "Linux mock success and Windows compilation cannot establish physical radio timing, driver compatibility, or correct device recovery."
    motivated_by = [ref.requirement("reviewable_release_evidence"), ref.constraint("honest_hardware_evidence")]
    governs = [ref.component("transport"), ref.component("output"), ref.component("app")]
}

ael.Assumption("scoped_signed_driver_compatibility") {
    title = "Scoped signed driver compatibility"
    statement = "Unchanged upstream signed driver binaries support the intended owned-hub registration on the target Windows configuration without certificate or security-policy changes."
    if_broken = "The bridge must report provisioning as unsupported or blocked; it must not broaden filters or weaken Windows security settings."
    description = "NOT_RUN on physical Windows hardware. Upstream signing evidence and a third-party scoped-install reference do not prove this project's installed behavior."
}

ael.Assumption("physical_ub500_transport") {
    title = "Physical UB500 transport"
    statement = "The selected UB500 firmware and Joy-Con 2 revision support the native transport sequence on the user's intended Windows hardware."
    if_broken = "Native discovery or input fails and the release must retain explicit hardware limitations without converting mock observations into compatibility claims."
    description = "NOT_RUN until device-specific USB binding, radio initialization, connection, input, reconnect, and sustained timing observations are collected."
}

ael.Component("release_tools") {
    title = "Release and validation tools"
    statement = "Repository workflows, scripts, and a development-only Rust extractor validate contracts, unpack pinned dependencies, and package explicit allowlists with checksums and evidence."
    runtime = "development_and_ci_only"
    satisfies = [ref.requirement("reviewable_release_evidence")]
}

impl.Bind(ref.component("release_tools")) {
    owns = [impl.glob("scripts/**"), impl.glob("release/extractor/**")]
    code = [impl.file("scripts/check-ael.sh"), impl.file(".github/workflows/ci.yml"), impl.symbol("extract", "release/extractor/src/main.rs")]
    verified_by = [
        impl.file("scripts/package-release.test.mjs")
        impl.file("scripts/prepare-driver-bundle.test.mjs")
        impl.symbol("excludes_the_global_filter_inf_and_non_tmp_entries", "release/extractor/src/main.rs")
        impl.symbol("rejects_wrong_size_or_wrong_content_before_archive_parsing", "release/extractor/src/main.rs")
    ]
}

ael.Constraint("authenticated_local_ui_control") {
    title = "Authenticated local UI control"
    statement = "The engine accepts GUI commands only through a bounded loopback protocol authenticated with a per-user session token and an explicit schema version."
    category = "security"
    scope = [ref.component("app")]
    description = "Windows state uses a verified private DACL for the current user, SYSTEM, and Administrators in a dedicated directory below LocalAppData or the process temporary directory. Unsupported paths and unrelated nonempty directories are rejected before writing session tokens."
}

ael.Interface("engine_control_protocol") {
    title = "Engine control protocol"
    statement = "Newline-delimited JSON requests authenticate the session before reading status or enqueuing control operations without carrying controller reports through the GUI."
    mechanism = "wire"
    compatibility = "Endpoint schema version 1; unknown endpoint versions and oversized or unauthenticated requests fail explicitly."
}

ael.State(ref.component("core"), "held_sources") {
    title = "Source-owned held inputs"
    statement = "The mapper retains per-controller button state and fractional motion while deriving aggregate held keys and mouse buttons from active sources."
    form = "model"
    persistence = "memory"
    access = "owner_only"
    concurrency = "single_owner"
}

ael.Invariant("source_owned_key_release") {
    title = "Source-owned key release"
    statement = "Retiring one controller releases an aggregate key only when no other included controller still contributes that key to the mapping."
    category = "safety"
    scope = [ref.component("core")]
}

ael.Operation(ref.component("core"), "map_input") {
    title = "Map canonical input observations"
    statement = "The mapper consumes caller-timestamped controller observations and emits button transitions plus additive motion without reading a clock or performing I/O."
    effects = { has = ["allocates"], forbids = ["io", "unsafe"] }
    reads = [ref.component("core").state("held_sources")]
    writes = [ref.component("core").state("held_sources")]
    pre = ["Configuration has passed validation and each observation carries a stable controller identity."]
    post = ["Older observations cannot resurrect retired input state; status inspection does not replay relative deltas."]
}

ael.Operation(ref.component("core"), "retire_source") {
    title = "Retire a controller source"
    statement = "Disconnect and expiry remove a controller's mapping contribution before recomputing aggregate key and mouse-button transitions for the remaining sources."
    effects = { has = ["allocates"], forbids = ["io", "unsafe"] }
    writes = [ref.component("core").state("held_sources")]
    preserves = [ref.invariant("source_owned_key_release")]
    post = ["Other active controllers retain their contributions to shared keys and buttons."]
}

ael.Operation(ref.component("app"), "process_report") {
    title = "Process a controller report"
    statement = "The processor decodes each controller's raw report, maps valid controls despite isolated motion errors, and forwards typed actions to its selected sink."
    effects = ["io", "blocking", "allocates"]
    calls = [ref.component("codec").operation("decode_report"), ref.component("core").operation("map_input"), ref.component("output").operation("send")]
    pre = ["The selected transport supplies explicit framing, stable controller identity, ordered connection transitions, and receive timestamps."]
    post = ["The measured input rate uses accepted side reports per active time window independently of the BLE interval. Motion diagnostics remain visible and malformed motion alone does not discard an otherwise valid button release."]
    errors = { OutputFailure = "The processor exposes output failure and requests neutralization rather than incrementing a successful output count." }
}

impl.Bind(ref.component("core")) {
    code = [impl.symbol("MappingEngine", "crates/jc2-core/src/mapping.rs")]
    verified_by = [impl.symbol("short_tap_keeps_both_edges_without_a_gui_tick", "crates/jc2-core/src/mapping.rs"), impl.symbol("relative_deltas_are_additive_and_not_replayed_by_status_updates", "crates/jc2-core/src/mapping.rs")]
}
impl.Bind(ref.component("core").state("held_sources")) { code = [impl.symbol("MappingEngine", "crates/jc2-core/src/mapping.rs")] }
impl.Bind(ref.component("core").operation("map_input")) {
    code = [impl.symbol("MappingEngine::apply", "crates/jc2-core/src/mapping.rs"), impl.symbol("MappingEngine::apply_sample", "crates/jc2-core/src/mapping.rs")]
    verified_by = [impl.symbol("retired_sources_reject_old_and_duplicate_observations", "crates/jc2-core/src/mapping.rs"), impl.symbol("duplicate_optical_observation_is_consumed_once", "crates/jc2-core/src/mapping.rs")]
}
impl.Bind(ref.component("core").operation("retire_source")) { code = [impl.symbol("MappingEngine::release_controller", "crates/jc2-core/src/mapping.rs"), impl.symbol("MappingEngine::expire", "crates/jc2-core/src/mapping.rs")] }
impl.Bind(ref.invariant("source_owned_key_release")) { verified_by = [impl.symbol("last_source_owns_release_of_shared_key", "crates/jc2-core/src/mapping.rs")] }
impl.Bind(ref.component("app")) {
    code = [impl.symbol("Processor", "crates/jc2-app/src/runtime.rs"), impl.symbol("ensure_private_directory", "crates/jc2-app/src/windows_privacy.rs")]
    verified_by = [impl.symbol("muted_verdict_requires_motion_and_active_hid", "crates/jc2-app/src/runtime/trial.rs"), impl.symbol("incomplete_rotation_extends_once_without_polluting_rest", "crates/jc2-app/src/runtime/trial.rs"), impl.symbol("reconnect_keeps_sweep_but_clears_gyro_reference", "crates/jc2-app/src/runtime/trial.rs"), impl.symbol("robust_blocks_handle_transient_disturbance_but_reject_widespread_errors", "crates/jc2-app/src/runtime/magnetic.rs"), impl.symbol("late_sweep_counts_motion_until_seventy_seconds", "crates/jc2-app/src/runtime/trial.rs"), impl.symbol("targeted_search_is_not_a_button_wake", "crates/jc2-app/src/protocol.rs"), impl.symbol("common_soak_is_exclusive_measures_output_and_releases_on_loss", "crates/jc2-app/src/runtime.rs"), impl.symbol("soak_uses_a_stationary_tail_and_never_enables_reads", "crates/jc2-app/src/runtime/trial.rs"), impl.symbol("sync_input_cannot_pass_button_wake", "crates/jc2-app/src/protocol.rs"), impl.symbol("rate_requires_both_link_and_advancing_reports", "crates/jc2-app/src/protocol.rs"), impl.symbol("wake_evidence_keeps_missing_advertisements_separate_from_link_failure", "crates/jc2-app/src/protocol.rs"), impl.symbol("motion_capture_separates_streams_and_rejects_missing_rest", "crates/jc2-app/src/runtime/study.rs"), impl.symbol("order_inference_needs_both_controls_and_both_orders", "crates/jc2-app/src/protocol.rs"), impl.symbol("recording_in_trial_preserves_first_common_and_side_reports", "crates/jc2-app/src/runtime.rs"), impl.symbol("heavy_input_preserves_both_streams_and_measures_queue_delay", "crates/jc2-app/src/runtime.rs"), impl.symbol("integrated_trial_crosses_all_phases_without_changing_profile", "crates/jc2-app/src/runtime.rs"), impl.symbol("link_parameters_do_not_imply_input_and_recovery_clears_the_old_error", "crates/jc2-app/src/runtime.rs"), impl.symbol("full_mock_pipeline_decodes_both_controllers_and_releases_output", "crates/jc2-app/src/runtime.rs"), impl.symbol("command_output_failure_latches_terminal_state", "crates/jc2-app/src/runtime.rs"), impl.symbol("recording_flush_failure_still_finalizes_lifecycle", "crates/jc2-app/src/runtime.rs"), impl.symbol("failed_save_stays_dirty_and_shutdown_persists_last_command", "crates/jc2-app/src/runtime.rs")]
}
impl.Bind(ref.component("app").operation("process_report")) {
    code = [impl.symbol("Processor::report", "crates/jc2-app/src/runtime.rs")]
    verified_by = [impl.symbol("report_rate_counts_only_accepted_intervals_and_resets_at_boundaries", "crates/jc2-app/src/runtime.rs"), impl.symbol("malformed_motion_does_not_drop_a_valid_key_release", "crates/jc2-app/src/runtime.rs"), impl.symbol("delayed_queue_cannot_replay_old_presses_or_relative_motion", "crates/jc2-app/src/runtime.rs")]
}
impl.Bind(ref.interface("engine_control_protocol")) { code = [impl.symbol("Request", "crates/jc2-app/src/ipc.rs"), impl.symbol("Endpoint", "crates/jc2-app/src/ipc.rs")] }
impl.Bind(ref.constraint("authenticated_local_ui_control")) {
    verified_by = [impl.symbol("authenticated_status_survives_client_disconnect_and_rejects_wrong_token", "crates/jc2-app/src/ipc.rs"), impl.symbol("fragmented_control_request_survives_inherited_nonblocking_socket", "crates/jc2-app/src/ipc.rs"), impl.symbol("private_state_directory_reopens_and_nested_capture_inherits_private_access", "crates/jc2-app/src/windows_privacy.rs"), impl.symbol("unrelated_nonempty_directory_is_not_adopted_or_rewritten", "crates/jc2-app/src/windows_privacy.rs"), impl.symbol("protected_state_acl_rejects_an_added_broad_principal", "crates/jc2-app/src/windows_privacy.rs")]
}

impl.Bind(ref.constraint("native_accessible_visuals")) {
    verified_by = [
        impl.symbol("workspace_layout_preserves_primary_mode_and_controller_controls_at_required_sizes", "crates/jc2-app/src/ui/tests.rs")
        impl.symbol("native_capture_events_drive_mode_press_and_slider_without_engine_work", "crates/jc2-app/src/ui/tests.rs")
        impl.symbol("compact_diagnostics_shows_05_soak", "crates/jc2-app/src/ui/tests.rs")
        impl.symbol("wake_prompt_remains_visible_in_compact_diagnostics", "crates/jc2-app/src/ui/tests.rs")
        impl.symbol("stopped_recording_switch_arms_without_starting_engine", "crates/jc2-app/src/ui/tests.rs")
        impl.symbol("wake_review_expires_when_peer_changes_without_launching_a_job", "crates/jc2-app/src/ui/tests.rs")
        impl.symbol("diagnostics_distinguishes_actual_input_rate_from_connection_interval", "crates/jc2-app/src/ui/tests.rs")
        impl.symbol("opening_native_gui_does_not_claim_connected_hardware", "crates/jc2-app/src/ui/tests.rs")
        impl.symbol("keyboard_mode_moves_one_segment_per_key_and_switch_and_slider_are_operable", "crates/jc2-app/src/ui/widgets.rs")
        impl.symbol("foreground_and_primary_action_meet_normal_text_contrast", "crates/jc2-app/src/ui/widgets.rs")
        impl.symbol("specified_press_spring_settles_and_does_not_keep_repainting", "crates/jc2-app/src/ui/motion.rs")
        impl.symbol("reduced_motion_snaps_without_velocity", "crates/jc2-app/src/ui/motion.rs")
        impl.symbol("explicit_preferences_override_system_without_changing_device_config", "crates/jc2-app/src/ui/jobs.rs")
    ]
}

ael.State(ref.component("output"), "session") {
    title = "Owned output session"
    statement = "The output worker owns its VIIPER bus, Joy-Con endpoints, keyboard and mouse streams, attachment records, and native sidecar for one session."
    form = "model"
    persistence = "memory"
    access = "owner_only"
    concurrency = "single_owner"
    phases = ["connecting", "active", "closing", "closed"]
    transitions = [
        ael.Transition { from = "connecting", to = "active", via = [ref.component("output").operation("connect")] }
        ael.Transition { from = "connecting", to = "closing", via = [ref.component("output").operation("close")] }
        ael.Transition { from = "active", to = "closing", via = [ref.component("output").operation("close")] }
        ael.Transition { from = "closing", to = "closed", via = [ref.component("output").operation("close")] }
    ]
}

ael.State(ref.component("output"), "ownership_ledger") {
    title = "Driver ownership ledger"
    statement = "The installation ledger records the application identity, owner token, exact controller and hub instances, and pinned driver version and filter hash."
    form = "store"
    persistence = "disk"
    access = "owner_only"
    concurrency = "single_owner"
    consistency = "An elevated explicit provisioning operation writes the ledger; every mutation rechecks live identity and parent relationships."
}

ael.Operation(ref.component("output"), "connect") {
    title = "Connect owned HID session"
    statement = "The output worker starts the controlled sidecar, creates its own bus and streams, and attaches both Joy-Con devices, keyboard and mouse to the recorded controller."
    effects = ["io", "blocking", "allocates"]
    writes = [ref.component("output").state("session")]
    reads = [ref.component("output").state("ownership_ledger")]
    pre = ["Real output requires an explicitly provisioned owned Windows controller and a pinned native VIIPER executable."]
    post = ["Only devices created for this session are recorded as owned attachments."]
    errors = { StartupFailure = "The worker closes created streams, attempts to detach successful owned attachments, removes its bus, and reports the failure." }
}

ael.Operation(ref.component("output"), "send") {
    title = "Send mapped HID state"
    statement = "The output worker converts canonical actions into independent Joy-Con HID reports and VIIPER keyboard and mouse wire records with bounded socket operations and explicit error propagation."
    interface = ref.interface("mapped_hid_actions")
    effects = ["io", "blocking", "allocates"]
    reads = [ref.component("output").state("session")]
    pre = ["The session is active; keyboard usages and mouse button bits are valid."]
    post = ["Successful writes preserve keyboard modifiers and additive mouse deltas; socket acceptance does not prove Windows HID delivery."]
    errors = { OutputFailure = "The worker retires the session and attempts owned cleanup rather than continuing after a partial stream failure." }
}

ael.Operation(ref.component("output"), "close") {
    title = "Retire owned output state"
    statement = "Closing attempts neutral gamepad, keyboard and mouse reports, drops streams, detaches recorded attachments, removes its VIIPER bus, and stops its owned sidecar."
    effects = ["io", "blocking"]
    writes = [ref.component("output").state("session")]
    post = ["Cleanup errors are reported and never authorize detaching another application's USBIP ports."]
    errors = { CleanupFailure = "Remaining cleanup operations are attempted; callers retain an explicit error instead of a hardware release guarantee." }
}

ael.Operation(ref.component("output"), "plan_install") {
    title = "Plan scoped driver changes"
    statement = "The pure planner validates the ownership ledger and live inventory before naming scoped actions or refusing ambiguous, global, or occupied targets."
    effects = { forbids = ["io", "unsafe"] }
    reads = [ref.component("output").state("ownership_ledger")]
    pre = ["The caller supplies an observed inventory and the existing ledger when available."]
    post = ["No plan removes shared driver-store packages or adopts an unowned matching controller."]
    errors = { Blocked = "The inventory or ownership does not establish a narrow safe target; no fallback action is created." }
    preserves = [ref.invariant("owned_install_plans")]
}

ael.Operation(ref.component("output"), "apply_install") {
    title = "Apply explicit scoped provisioning"
    statement = "The elevated Windows executor revalidates plans, verifies pinned signed assets, and changes only the recorded owned controller and virtual hub."
    effects = ["io", "blocking", "unsafe", "allocates"]
    calls = [ref.component("output").operation("plan_install")]
    reads = [ref.component("output").state("ownership_ledger")]
    writes = [ref.component("output").state("ownership_ledger")]
    pre = ["The user selected provisioning or removal, the process is elevated, and live inventory still matches the reviewed plan."]
    post = ["Broad filter installation and shared package removal never serve as fallback paths.", "A removal requiring a Windows restart retains its ownership ledger; later bookkeeping-only finalization proves both exact recorded instances are absent before erasing the ledger."]
    errors = { StalePlan = "Inventory drift prevents mutation." DriverFailure = "Owned filter registration is rolled back where possible and the ledger remains available for explicit recovery." }
}

ael.Flow("output_failure_cleanup") {
    title = "Output failure cleanup"
    statement = "A failed connection or report write retires the session through the same owned-resource cleanup path used by explicit stop."
    mode = "recovery"
    recovers = [ref.component("output").state("session")]
    steps = [ref.component("output").operation("close")]
    satisfies = [ref.requirement("bounded_failure_recovery")]
}

ael.Invariant("owned_install_plans") {
    title = "Owned install plans"
    statement = "Install plans require matching application ownership and controller ancestry before proposing changes to an existing virtual hub or controller. Inventory never creates missing markers. Only a newly registered controller receives a new marker. Windows DriverVer and upstream package release are checked separately."
    category = "safety"
    scope = [ref.component("output")]
}

impl.Bind(ref.component("output")) {
    code = [impl.symbol("ViiperSink", "crates/jc2-output/src/viiper.rs")]
    verified_by = [impl.symbol("high_rate_joycon_output_does_not_wait_for_control_rpc", "crates/jc2-output/src/viiper.rs"), impl.symbol("tcp_lifecycle_preserves_reports_and_detaches_only_owned_devices", "crates/jc2-output/tests/viiper_protocol.rs"), impl.symbol("accepted_nonblocking_socket_waits_for_delayed_and_fragmented_hid_input", "crates/jc2-output/tests/viiper_protocol.rs")]
}
impl.Bind(ref.component("output").state("session")) { code = [impl.symbol("Session", "crates/jc2-output/src/viiper.rs")] }
impl.Bind(ref.component("output").state("ownership_ledger")) { code = [impl.symbol("OwnershipLedger", "crates/jc2-output/src/installer.rs")] }
impl.Bind(ref.component("output").operation("connect")) { code = [impl.symbol("Session::connect", "crates/jc2-output/src/viiper.rs")] }
impl.Bind(ref.component("output").operation("send")) {
    code = [impl.symbol("ViiperSink::send", "crates/jc2-output/src/viiper.rs"), impl.symbol("Session::send", "crates/jc2-output/src/viiper.rs")]
    verified_by = [impl.symbol("modifier_usages_and_keys_use_separate_fields", "crates/jc2-output/src/viiper.rs"), impl.symbol("large_mouse_deltas_are_additive_without_repeating_wheels", "crates/jc2-output/src/viiper.rs")]
}
impl.Bind(ref.component("output").operation("close")) {
    code = [impl.symbol("Session::close", "crates/jc2-output/src/viiper.rs")]
    verified_by = [impl.symbol("partial_connect_failure_releases_first_attachment_and_owned_bus", "crates/jc2-output/tests/viiper_protocol.rs"), impl.symbol("closing_job_terminates_the_owned_child_without_process_name_matching", "crates/jc2-output/src/windows.rs")]
}
impl.Bind(ref.component("output").operation("plan_install")) { code = [impl.symbol("plan", "crates/jc2-output/src/installer.rs")] }
impl.Bind(ref.component("output").operation("apply_install")) { code = [impl.symbol("apply", "crates/jc2-output/src/windows.rs")] }
impl.Bind(ref.invariant("owned_install_plans")) {
    verified_by = [impl.symbol("missing_controller_key_is_unowned_and_marker_is_write_once", "crates/jc2-output/src/windows.rs"), impl.symbol("windows_driver_version_is_distinct_from_release_version", "crates/jc2-output/src/installer.rs"), impl.symbol("physical_or_foreign_matching_devices_are_not_adopted", "crates/jc2-output/src/installer.rs"), impl.symbol("busy_or_global_installations_fail_without_broader_fallback", "crates/jc2-output/src/installer.rs"), impl.symbol("creating_a_scoped_controller_cannot_upgrade_a_foreign_shared_driver", "crates/jc2-output/src/installer.rs"), impl.symbol("absent_owned_device_allows_only_ledger_finalization_and_never_adoption", "crates/jc2-output/src/installer.rs")]
}

impl.Bind(ref.constraint("local_control_endpoints")) {
    verified_by = [impl.symbol("managed_sidecar_disables_automatic_attach_and_broad_listeners", "crates/jc2-output/src/viiper.rs")]
}

impl.Bind(ref.interface("usbip_owned_controller")) {
    code = [impl.symbol("PluginRequest", "crates/jc2-output/src/usbip.rs"), impl.symbol("parse_imported_locations", "crates/jc2-output/src/usbip.rs")]
    verified_by = [impl.symbol("pinned_abi_has_correct_offsets_and_rejects_remote_hosts", "crates/jc2-output/src/usbip.rs"), impl.symbol("import_inventory_uses_single_row_size_and_attach_returns_only_port", "crates/jc2-output/src/usbip.rs")]
}

ael.Invariant("motion_history_boundary") {
    title = "Distinct motion history boundaries"
    statement = "A zero-length motion envelope resets orientation and sample-clock history without resetting controller identity, session, configuration, bias, or control decoding; a valid four-byte zero-duration block retains motion history and its epoch."
    category = "safety"
    scope = [ref.component("codec")]
    description = "The envelope length is raw GATT byte 14 for the left controller and byte 15 for the right. Zero length advances the motion tick epoch and makes the next first quaternion a fresh orientation seed, with no cross-boundary angular velocity. Duration zero inside a valid four-byte block means no new samples and must not create the same reset."
}

ael.Operation(ref.component("codec"), "decode_report") {
    title = "Decode a framed controller report"
    statement = "The decoder returns valid controls and preserved raw bytes while applying the explicit motion-envelope history boundary and transactionally decoding nonempty motion blocks."
    interface = ref.interface("joycon_report_format")
    effects = { has = ["allocates"], forbids = ["io", "unsafe"] }
    pre = ["The caller supplies an explicit report format and an unchanged controller identity for the decoder session."]
    post = [
        "A valid zero-length envelope clears only motion history, advances its epoch, and leaves the report sequence and control processing active."
        "The first quaternion after that boundary reseeds orientation without manufacturing angular velocity from the preceding epoch."
        "A valid four-byte zero-duration block produces no samples and preserves orientation, sample-clock history, and the motion epoch."
        "Malformed motion alone preserves usable controls and does not commit partial motion history."
    ]
    errors = { FramingOrIdentity = "Invalid outer framing or a changed controller identity rejects the report before motion history is changed." }
    preserves = [ref.invariant("motion_history_boundary")]
}

impl.Bind(ref.component("codec").operation("decode_report")) {
    code = [impl.symbol("Decoder::decode", "crates/jc2-codec/src/lib.rs")]
}

impl.Bind(ref.invariant("motion_history_boundary")) {
    verified_by = [
        impl.symbol("common_controls_are_side_scoped_and_keep_raw_imu", "crates/jc2-codec/src/common.rs")
        impl.symbol("zero_length_motion_resets_only_motion_history_and_reseeds_gyro", "crates/jc2-codec/tests/codec_contract.rs")
        impl.symbol("zero_duration_motion_retains_history_epoch_and_rate", "crates/jc2-codec/tests/codec_contract.rs")
    ]
}

impl.Bind(ref.component("codec")) {
    code = [impl.symbol("Decoder::decode", "crates/jc2-codec/src/lib.rs")]
    verified_by = [
        impl.symbol("raw_gatt_and_prefixed_reports_have_explicit_equivalent_framing", "crates/jc2-codec/tests/codec_contract.rs")
        impl.symbol("malformed_motion_preserves_button_release_and_does_not_commit_history", "crates/jc2-codec/tests/codec_contract.rs")
        impl.symbol("duplicate_reordered_and_long_gap_samples_do_not_invent_motion", "crates/jc2-codec/tests/codec_contract.rs")
    ]
}

impl.Bind(ref.component("transport")) {
    code = [impl.symbol("spawn_adapter", "crates/jc2-transport/src/lib.rs"), impl.symbol("open_adapter", "crates/jc2-transport/src/native.rs")]
    verified_by = [
        impl.symbol("search_advertisement_has_one_saved_target", "crates/jc2-transport/src/native/wake.rs")
        impl.symbol("wake_initializes_before_exchange_and_never_rewrites_the_committed_key", "crates/jc2-transport/src/native/wake.rs")
        impl.symbol("ble_feedback_is_bounded_repeated_and_silent_on_stop", "crates/jc2-transport/src/native/rumble.rs")
        impl.symbol("common_recovery_bounds_only_established_05_gaps", "crates/jc2-transport/src/native.rs")
        impl.symbol("v28_skips_only_matching_links_and_limits_fast_recovery", "crates/jc2-transport/src/native.rs")
        impl.symbol("wake_trace_matches_saved_peer_and_redacts_target", "crates/jc2-transport/src/native.rs")
        impl.symbol("first_input_requires_expected_length_and_is_recorded_once", "crates/jc2-transport/src/native/protocol.rs")
        impl.symbol("study_switches_only_at_three_boundaries_then_stops", "crates/jc2-transport/src/native/study.rs")
        impl.symbol("interleaved_counters_survive_wrap_and_invalid_lengths", "crates/jc2-transport/src/native/protocol.rs")
        impl.symbol("startup_bursts_and_repeated_frames_do_not_prove_overlap", "crates/jc2-transport/src/native/protocol.rs")
        impl.symbol("a_stalled_stream_rearms_once_per_gap_and_only_on_the_affected_side", "crates/jc2-transport/src/native.rs")
        impl.symbol("right_startup_preserves_framing_and_selects_the_right_input", "crates/jc2-transport/src/profile.rs")
        impl.symbol("side_input_matches_its_characteristic_at_startup_and_after_calibration", "crates/jc2-transport/src/profile.rs")
        impl.symbol("negative_selector_waits_for_real_input_without_masking_other_failures", "crates/jc2-transport/src/native.rs")
        impl.symbol("v28_matches_owner_return2_and_restores_selector", "crates/jc2-transport/src/hci.rs")
        impl.symbol("pairing_fields_validate_echo_and_exclude_key_bytes", "crates/jc2-transport/src/native/wake.rs")
        impl.symbol("registration_requires_bluetooth_ack_not_just_direction", "crates/jc2-transport/src/profile.rs")
        impl.symbol("native_rate_tracks_wrap_missing_and_duplicates_after_settling", "crates/jc2-transport/src/native/protocol.rs")
        impl.symbol("v26_matches_owner_wire_layout_and_restores_selector", "crates/jc2-transport/src/hci.rs")
        impl.symbol("mismatch_never_writes_a_selector", "crates/jc2-transport/src/hci.rs")
        impl.symbol("ub500_cold_boot_and_warm_reopen_use_the_wire_order", "crates/jc2-transport/src/hci.rs")
        impl.symbol("reversed_or_unrecognized_rom_never_receives_vendor_commands", "crates/jc2-transport/src/hci.rs")
        impl.symbol("unnamed_advertisements_distinguish_side_and_host_target", "crates/jc2-transport/src/native.rs")
        impl.symbol("continuous_scan_waits_past_cli_limit_and_stops_on_request", "crates/jc2-transport/src/native.rs")
        impl.symbol("wake_registration_uses_the_selected_public_address_and_strict_replies", "crates/jc2-transport/src/native.rs")
        impl.symbol("registration_requires_a_saved_open_sync_advertisement", "crates/jc2-transport/src/native.rs")
        impl.symbol("recovery_waits_for_the_recorded_connectable_address_and_kind", "crates/jc2-transport/src/native.rs")
        impl.symbol("lease_prevents_duplicate_owners_but_allows_independent_adapters", "crates/jc2-transport/src/lib.rs")
        impl.symbol("disconnect_precedes_reconnected_reports_with_preserved_timestamps", "crates/jc2-transport/src/mock.rs")
        impl.symbol("rejects_malformed_firmware_before_any_download", "crates/jc2-transport/src/firmware.rs")
    ]
}

ael.Constraint("explicit_adapter_setup") {
    title = "Explicit one-adapter setup"
    statement = "The installer provisions verified VIIPER output on the owned virtual hub by default. Setup lists present UB500 devices by exact instance even without a working USB interface. The controller picker opens before scanning. Concurrent setup scans release both radios before automatic start. Discovery uses side and saved peer identity. Ambiguous new matches require selection. Binding requires separate confirmation for one selected UB500. OEM BTHUSB requires a unique signed matching model and a machine record of the original package for exact restoration. Restoration requires explicit selection or an uninstall request with a matching machine receipt. Ambiguous or foreign bindings fail closed."
    category = "security"
    scope = [ref.component("app"), ref.component("release_tools")]
}

ael.Constraint("motion_provenance") {
    title = "Preserve measured motion and session boundaries"
    statement = "The Integrated 03 inverse model is an optional offline comparison for eligible right P0 observations. Its candidate counts never replace measured orientation or drive HID. Replay preserves configuration and per-peer bias changes and distinguishes stale history from a new connection. Integrated 04 rotVel scaling feeds the right-side virtual pad IMU and offline diagnostics. Invalid gyro intervals never supply an estimated rate. A changed Bluetooth peer invalidates the previous calibration."
    category = "policy"
    scope = [ref.component("codec"), ref.component("app"), ref.component("transport")]
}

impl.Bind(ref.constraint("explicit_adapter_setup")) {
    verified_by = [
        impl.symbol("confirmed_oem_radio_restores_its_original_package_only", "crates/jc2-app/src/winusb.rs")
        impl.symbol("binding_history_preserves_legacy_dwords_and_oem_identity", "crates/jc2-app/src/winusb/registry.rs")
        impl.symbol("ambiguous_or_targeted_advertisements_require_selection_or_a_saved_match", "crates/jc2-app/src/ui/discovery.rs")
        impl.symbol("discovery_ignores_unrelated_traffic_and_honors_cancellation", "crates/jc2-app/src/ui/discovery.rs")
        impl.symbol("only_the_last_completed_scan_can_start_a_configured_bridge", "crates/jc2-app/src/ui/discovery.rs")
        impl.symbol("rescan_releases_only_the_disconnected_side_until_new_input", "crates/jc2-app/src/runtime.rs")
        impl.symbol("controller_dropdown_opens_before_scan_and_selects_only_its_own_peer", "crates/jc2-app/src/ui/tests.rs")
        impl.symbol("hardware_changes_require_an_idle_engine", "crates/jc2-app/src/storage.rs")
        impl.symbol("present_parked_radio_survives_missing_interface_and_reordered_inventory", "crates/jc2-app/src/winusb/inventory.rs")
        impl.symbol("warning_radio_is_selectable_but_only_verified_setup_can_open_review", "crates/jc2-app/src/ui/tests.rs")
        impl.symbol("read_only_inventory_excludes_children_and_non_ub500_devices", "crates/jc2-app/src/winusb/windows.rs")
        impl.file("scripts/package-release.test.mjs")
        impl.symbol("winusb_review_tracks_exact_identity_and_never_elevates_a_preview", "crates/jc2-app/src/ui/tests.rs")
        impl.symbol("adapter_review_expires_on_ambiguous_inventory_or_changed_service", "crates/jc2-app/src/ui/tests.rs")
        impl.symbol("adapter_change_blocks_start_before_refresh_and_during_pending_restart", "crates/jc2-app/src/ui/tests.rs")
        impl.symbol("only_the_selected_inbox_ub500_can_change_driver", "crates/jc2-app/src/winusb.rs")
        impl.symbol("failed_or_pending_installs_never_claim_a_started_device", "crates/jc2-app/src/winusb.rs")
        impl.symbol("distinct_dongles_are_never_substituted", "crates/jc2-app/src/winusb.rs")
        impl.symbol("reads_inbox_driver_models_without_installing", "crates/jc2-app/src/winusb/windows.rs")
    ]
}

impl.Bind(ref.constraint("motion_provenance")) {
    verified_by = [
        impl.symbol("gyro_calibration_follows_only_the_same_normalized_bluetooth_peer", "crates/jc2-app/src/ui/tests.rs")
        impl.symbol("export_uses_recorded_bias_only_and_preserves_input_files", "crates/jc2-app/src/runtime.rs")
        impl.symbol("steam_scale_preserves_fraction_clips_and_subtracts_bias_once", "crates/jc2-codec/tests/codec_contract.rs")
        impl.symbol("steam_scale_omits_invalid_gap_and_aliased_intervals", "crates/jc2-codec/tests/codec_contract.rs")
        impl.symbol("versioned_capture_replays_config_stale_disconnect_and_legacy", "crates/jc2-app/src/runtime.rs")
        impl.symbol("delayed_startup_ack_cannot_replace_motion_configuration", "crates/jc2-transport/src/profile.rs")
        impl.symbol("p0_cyclic_matches_documented_code_without_overwriting_wire_motion", "crates/jc2-codec/tests/codec_contract.rs")
        impl.symbol("p0_analysis_respects_history_and_configuration_boundaries", "crates/jc2-codec/tests/codec_contract.rs")
        impl.symbol("acceleration_start_orientation_tracks_only_known_intervals", "crates/jc2-codec/tests/codec_contract.rs")
        impl.symbol("p0_search_distinguishes_exhaustion_from_a_budget_limit", "crates/jc2-codec/tests/codec_contract.rs")
        impl.symbol("p0_state_keeps_binary32_history_and_matches_selector_changes", "crates/jc2-codec/tests/codec_contract.rs")
    ]
}

ael.Constraint("uninstall_recovery") {
    title = "Recover owned devices before optional account cleanup"
    category = "security"
    scope = [ref.component("app"), ref.component("output"), ref.component("release_tools")]
    statement = "Installed Apps defaults to restoring recorded UB500 bindings and removing the idle owned virtual controller and hub while keeping settings and recordings. Only an explicit purge after successful recovery deletes recognized files in the current private profile. Ambiguity, incomplete recovery or a pending restart stops removal and retains the recovery program. Program-only removal keeps ownership records and user files."
    description = "A Windows machine receipt plus fresh exact radio identity authorizes automatic Bluetooth restoration. Legacy bindings require manual selection. Virtual removal requires the controller marker and the original ledger. Shared driver packages and unrelated devices are outside cleanup."
}

impl.Bind(ref.constraint("uninstall_recovery")) {
    verified_by = [
        impl.file("scripts/build-installer.ps1")
        impl.symbol("uninstall_preserves_data_until_explicit_purge_and_completed_recovery", "crates/jc2-app/src/uninstall.rs")
        impl.symbol("failed_output_cleanup_keeps_ledger_settings_and_recovery_tools", "crates/jc2-app/src/uninstall.rs")
        impl.symbol("retained_profile_cannot_claim_a_removed_controller", "crates/jc2-app/src/ui/jobs.rs")
        impl.symbol("purge_only_default_settings_receipts_and_recognized_recordings", "crates/jc2-app/src/purge.rs")
        impl.symbol("purge_refuses_links_before_changing_files", "crates/jc2-app/src/purge.rs")
        impl.symbol("purge_refuses_unowned_capture_directory", "crates/jc2-app/src/purge.rs")
        impl.symbol("uninstall_restores_only_tracked_windows_bindings_and_retries_safely", "crates/jc2-app/src/winusb.rs")
        impl.symbol("successful_adapter_is_retired_while_missing_adapter_remains_retryable", "crates/jc2-app/src/winusb.rs")
        impl.symbol("reboot_and_timeout_preserve_recovery_without_repeating_mutations", "crates/jc2-app/src/winusb.rs")
        impl.symbol("unconfirmed_bind_or_invalid_history_never_authorizes_uninstall", "crates/jc2-app/src/winusb.rs")
        impl.symbol("removal_rejects_changed_or_ambiguous_subtrees_and_moved_markers", "crates/jc2-output/src/installer.rs")
        impl.symbol("ledger_cleanup_holds_and_deletes_only_the_verified_file", "crates/jc2-output/src/windows.rs")
    ]
}

ael.Constraint("profile_routing") {
    title = "Explicit routing and neutral profile transitions"
    statement = "New and saved Pro profiles expose left and right Joy-Con interfaces. In paired mode only the chosen gyro (right by default) sends angular velocity. Mute the other gyro even after link loss. Independent passes both. Accelerometers keep their own side. Expire angular velocity at 50 ms. Buttons and sticks retain physical ownership. Optical mode keeps left pad input and routes the right optical sensor and mouse buttons. Right stick defaults to vertical scrolling, horizontal back/forward and middle click with tilt suppression through recentering. Both sticks support four discrete direction bindings. Legacy mappings retain keyboard and mouse. Applying profiles releases held sources before accepting fresh observations. Named presets do not enable sensor learning."
    category = "policy"
    scope = [ref.component("app"), ref.component("core"), ref.component("output")]
}

impl.Bind(ref.constraint("profile_routing")) {
    verified_by = [
        impl.symbol("gyro_loss_never_selects_the_other_hand_or_releases_fresh_buttons", "crates/jc2-core/src/mapping.rs")
        impl.symbol("saved_pro_migrates_and_motion_priority_never_swaps_controls", "crates/jc2-core/src/mapping.rs")
        impl.symbol("default_pad_merges_both_sides_and_retires_only_the_missing_source", "crates/jc2-core/src/mapping.rs")
        impl.symbol("switching_profiles_neutralizes_before_optical_and_does_not_replay_motion", "crates/jc2-core/src/mapping.rs")
        impl.symbol("optical_stick_scrolls_by_time_and_navigates_once", "crates/jc2-core/src/mapping.rs")
        impl.symbol("stick_click_blocks_wobble_until_neutral", "crates/jc2-core/src/mapping.rs")
        impl.symbol("custom_directions_replace_analog_fallbacks", "crates/jc2-core/src/mapping.rs")
        impl.symbol("legacy_mapping_retains_keyboard_mouse", "crates/jc2-core/src/mapping.rs")
        impl.symbol("soak_counts_completed_inputs_for_each_virtual_pad", "crates/jc2-output/tests/viiper_protocol.rs")
        impl.symbol("grid_skips_late_slots_without_phase_drift", "crates/jc2-output/src/joycon/clock.rs")
        impl.symbol("dual_interrupt_clock_comparison", "crates/jc2-output/tests/viiper_protocol.rs")
        impl.symbol("common_soak_clock_is_opt_in", "crates/jc2-output/src/joycon/usbip.rs")
        impl.symbol("steam_rumble_routes_by_side_and_honors_disable", "crates/jc2-output/src/joycon.rs")
        impl.symbol("stale_feedback_expires_and_disconnect_clears_both_bands", "crates/jc2-core/src/feedback.rs")
        impl.symbol("joycon_pair_imports_distinct_devices_and_routes_input_and_neutral", "crates/jc2-output/tests/viiper_protocol.rs")
        impl.symbol("switch2_pro_stream_preserves_controls_imu_and_neutral_on_close", "crates/jc2-output/tests/viiper_protocol.rs")
        impl.symbol("native_viiper_three_stream_smoke", "crates/jc2-output/tests/viiper_protocol.rs")
        impl.symbol("named_preset_round_trip_preserves_sensor_policy_and_bound_controls", "crates/jc2-app/src/ui/output.rs")
        impl.symbol("paired_gyro_selector_stages_each_choice_without_changing_profile", "crates/jc2-app/src/ui/tests.rs")
        impl.symbol("output_selector_changes_only_the_draft_and_never_posts_preview_work", "crates/jc2-app/src/ui/tests.rs")
    ]
}

ael.Constraint("bounded_sensor_calibration") {
    title = "Per-peer calibration and isolated common reports"
    statement = "Three-second stationary calibration uses physical interval weights. The explicit 05 trial estimates session-only bias in guided still windows and clears it on disconnect. Record physical, corrected and serialized gyro statistics. Normal automatic gyro needs explicit consent and an existing manual reference and expires on disconnect. Magnetic collection requires separate opt-in, checks three-axis coverage and residuals and exits within sixty seconds. During operation only a manual sweep may pause a side and request a report mode change. The separate idle protocol diagnostic has no game output or calibration writes. Automatic fitting uses concurrent common notifications without stopping controls. No magnetic vector alters gyro or controls. Failure preserves prior coefficients. Calibration never writes device firmware."
    category = "policy"
    scope = [ref.component("app"), ref.component("transport"), ref.component("codec"), ref.component("core")]
}

impl.Bind(ref.constraint("bounded_sensor_calibration")) {
    verified_by = [
        impl.symbol("offline_p0_extends_the_budget_without_changing_motion", "crates/jc2-codec/tests/codec_contract.rs")
        impl.symbol("rest_duration_weighting_beats_sample_mean_on_known_variable_intervals", "crates/jc2-codec/tests/codec_contract.rs")
        impl.symbol("automatic_rest_rejects_slow_yaw_and_windows_cannot_bridge_gaps", "crates/jc2-codec/tests/codec_contract.rs")
        impl.symbol("automatic_bias_is_session_only_and_manual_calibration_is_persistent", "crates/jc2-app/src/runtime.rs")
        impl.symbol("automatic_magnetic_fit_never_requests_a_mode_change_or_blocks_either_side", "crates/jc2-app/src/runtime.rs")
        impl.symbol("common_sweep_pauses_only_its_source_and_keeps_prior_fit_on_timeout", "crates/jc2-app/src/runtime.rs")
        impl.symbol("swept_ellipsoid_recovers_offset_and_rejects_partial_or_disturbed_data", "crates/jc2-app/src/runtime/magnetic.rs")
        impl.symbol("common_payload_is_not_an_id_prefixed_control_report", "crates/jc2-app/src/runtime/magnetic.rs")
        impl.symbol("magnetic_reports_require_explicit_flags_and_restore_side_input", "crates/jc2-transport/src/profile.rs")
        impl.symbol("changing_peer_invalidates_only_its_magnetic_fit", "crates/jc2-app/src/ui/tests.rs")
        impl.symbol("confirmed_clear_is_inert_in_simulation_and_resets_only_one_real_peer_offline", "crates/jc2-app/src/ui/output.rs")
    ]
}
