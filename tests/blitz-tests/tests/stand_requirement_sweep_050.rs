//! Every `escher-0.5.0` requirement in reach (`v050-01` through `v050-19`; `v050-20` belongs to
//! code-audit/mutation remediation, `v050-21` belongs to capability documentation, and `v050-22`
//! belongs to the cold-agent bar and live run) is pinned in [`WITNESSES_050`]. Every row carries
//! at least one witness executed inside `.github/scripts/ci-leg.sh`'s `stand-repeat)` arm alongside
//! its dedicated integration or unit witnesses, and every witness function is verified at compile
//! time to exist verbatim in its source file.
//!
//! This file also checks `.github/scripts/ci-leg.sh` contracts (`stand-repeat` named and
//! `seven_guis` counts and 3 rounds, `a11y` exact 31 targets including the five new `0.5.0`
//! targets and `stand_wgpu_scene`, `coverage` per-crate floors, and `wgpu-ci` Lavapipe witnesses),
//! executes compact cross-layout (`incremental = false | true`) in-file checks covering
//! `v050-01`..`v050-12`, verifies `docs/linux-atspi2-harness.md` coverage and hygiene, and runs a
//! positive-control dual-build (`default` + `--features blitz-dom/tracing`) trace-scrubbing sweep
//! across all new `0.5.0` surfaces.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::io::{self, Write};
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use accesskit::{Live, NodeId as TreeNodeId, Role};
use blitz_dom::{Document, DocumentConfig, EventDriver, EventHandler, NodeData, NodeId};
use blitz_html::{HtmlDocument, HtmlProvider};
#[cfg(unix)]
use blitz_test_harness::{
    AdapterClass, AdapterSummary, BackendKind, PixelTolerance, Raster, RasterViewportSource,
    RenderPassStats,
};
use blitz_test_harness::{
    Harness, HarnessOptions, OffscreenReadbackError, WgpuDiagnostic, WgpuViewportOptions,
    WgpuViewportWidget, key_event, record_wgpu_diagnostic,
};
use blitz_traits::events::{
    BlitzKeyEvent, Code as EventCode, DomEvent, EventState, Key as EventKey, KeyState,
    Location as EventLocation, Modifiers as EventModifiers, NamedKey as EventNamedKey,
    PointerId as EventPointerId, UiEvent, UiEventData,
};
use blitz_traits::shell::{ColorScheme, Viewport};
use blitz_traits::{BlitzPointerId, Code, Key, Location, Modifiers, NamedKey, PointerId};
use dioxus::prelude::*;
use dioxus_native_dom::{CustomWidgetAttr, DetachedFocusTargetError, DioxusDocument, MASKED_VALUE};
use escher_driver::{
    CAUSES, Call, Cause, MAX_CHECK_BYTES, MAX_CHECK_STEPS, RecordingStop, RecordingStopReason,
    Session, VERBS,
};
#[cfg(unix)]
use escher_driver::{Check, CrossAdapterReplayOptions, Outcome, handler_coverage};
use seven_guis::stand::{self, LeanTask};

mod session_common;
use session_common::{
    act, canvas, click, press, press_with_mods, refused, screenshot, serve_lines, snapshot,
    tool_call, type_into, wheel,
};

#[cfg(unix)]
use std::fs;
#[cfg(unix)]
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(unix)]
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Stdio;
#[cfg(unix)]
use std::time::Duration;

#[cfg(unix)]
use escher_driver::{IDLE_EXPIRY, call as socket_call, serve, start, stop};
#[cfg(unix)]
use session_common::{Host, READY, SOCKET_FILE, clear, host_command};

/// What a 0.5.0 witness check proves its requirement on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Subject {
    /// An in-file fixture run inside `stand-repeat`.
    Fixture,
    /// A sibling `stand_*.rs` target auto-discovered by `stand-repeat`.
    Stand,
    /// A served `seven_guis` test run by `stand-repeat`.
    Served,
    /// A dedicated `blitz-tests` integration suite outside `stand_*`.
    Integration,
    /// A crate unit test run by workspace `test`.
    Unit,
}

use Subject::{Fixture, Integration, Served, Stand, Unit};

/// One check that witnesses a requirement: its subject, repo-relative test file, and `#[test]` name.
type Witness = (Subject, &'static str, &'static str);

const SWEEP_050: &str = "tests/blitz-tests/tests/stand_requirement_sweep_050.rs";
const CI_LEG: &str = ".github/scripts/ci-leg.sh";
const ATSPI2_GUIDE: &str = include_str!("../../../docs/linux-atspi2-harness.md");
const BLITZ_SHELL_TOML: &str = include_str!("../../../packages/blitz-shell/Cargo.toml");
const TELEMETRY_TOML: &str = include_str!("../../../packages/escher-telemetry/Cargo.toml");
const DRIVER_TOML: &str = include_str!("../../../packages/escher-driver/Cargo.toml");

#[cfg(unix)]
const SOCKET_DIR: &str = "st-050";

/// The seventeen `blitz-tests` targets outside the `stand_` prefix that `stand-repeat` names one
/// by one, in the leg's order.
const STAND_REPEAT_NAMED: [&str; 17] = [
    "inert_subtree",
    "accessibility_states",
    "scrolled_box_absolute_position",
    "hit_clipped_at_scrolling_box",
    "password_caret_click",
    "transformed_client_rect",
    "accessibility_active_descendant_unread",
    "virtual_clock_engine",
    "select_interaction",
    "text_extent",
    "visible_region_transformed",
    "hit_non_invertible_transform",
    "open_state",
    "checkable_change_event",
    "text_range_no_change_event",
    "select_popup",
    "select_popup_painted",
];

/// The eight `seven_guis` targets `stand-repeat` runs.
const STAND_REPEAT_SEVEN_GUIS: [&str; 8] = [
    "cli_commands",
    "cli_flow",
    "host_binary",
    "host_log",
    "host_timer",
    "mcp_server",
    "mcp_log",
    "recording",
];

/// The five `0.5.0` targets added to `.github/scripts/ci-leg.sh`'s `a11y)` leg.
const NEW_A11Y_TARGETS: [&str; 5] = [
    "prefers_reduced_motion",
    "accessibility_bounds_and_virtual_nodes",
    "accessibility_aria_live_ranges_landmarks",
    "programmatic_focus_and_unfocused_keys",
    "stand_press_and_wheel",
];

/// Every `escher-0.5.0` capability in reach (`v050-01`..`v050-19`), in order, with its pinned
/// witnesses. `v050-20` (code audit/mutation), `v050-21` (capability docs), and `v050-22`
/// (cold-agent bar) stay outside this table.
const WITNESSES_050: [(&str, &[Witness]); 19] = [
    (
        "v050-01",
        &[
            (
                Fixture,
                SWEEP_050,
                "v050_01_02_upstream_sync_events_and_zoom_parity_in_stand_repeat",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/text_offset_map.rs",
                "list_marker_text_comes_first",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/text_offset_map.rs",
                "stylo_text_transform_conversion",
            ),
        ],
    ),
    (
        "v050-02",
        &[
            (
                Fixture,
                SWEEP_050,
                "v050_01_02_upstream_sync_events_and_zoom_parity_in_stand_repeat",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/upstream_events_layout_parity.rs",
                "password_clipboard_blocking_and_paste_masking_hold_in_both_layout_modes",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/upstream_events_layout_parity.rs",
                "input_and_textarea_change_commit_order_holds_across_layout_modes",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/upstream_events_layout_parity.rs",
                "inline_measure_clobber_scenarios_match_between_full_and_incremental_layout",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/select_popup_visual_zoom.rs",
                "open_select_overlay_scales_and_aligns_with_visual_zoom",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/outline_offset_painted.rs",
                "positive_outline_offset_shifts_ring_outward_across_scales_and_layout_modes",
            ),
        ],
    ),
    (
        "v050-03",
        &[
            (
                Fixture,
                SWEEP_050,
                "v050_03_04_socket_host_and_telemetry_contract_in_stand_repeat",
            ),
            (
                Stand,
                "tests/blitz-tests/tests/stand_session_lifecycle.rs",
                "start_attach_stop_and_each_edge",
            ),
            (
                Unit,
                "packages/escher-driver/src/host_tests.rs",
                "staged_bind_publishes_owner_only_socket_with_no_staging_residue",
            ),
            (
                Unit,
                "packages/escher-driver/src/host_tests.rs",
                "verify_peer_uid_checks_exact_match_and_fails_closed",
            ),
            (
                Unit,
                "packages/escher-driver/src/host_tests.rs",
                "stop_holds_stream_open_until_socket_and_state_dir_are_removed",
            ),
        ],
    ),
    (
        "v050-04",
        &[
            (
                Fixture,
                SWEEP_050,
                "v050_03_04_socket_host_and_telemetry_contract_in_stand_repeat",
            ),
            (
                Stand,
                "tests/blitz-tests/tests/stand_session_quiet.rs",
                "a_host_writes_nothing_of_the_screen_to_its_streams_or_its_state_directory",
            ),
            (
                Unit,
                "packages/escher-telemetry/src/lib.rs",
                "default_build_ignores_rust_log_trace_and_keeps_scrubbing_and_capture",
            ),
            (
                Unit,
                "packages/escher-telemetry/src/lib.rs",
                "env_filter_build_honors_rust_log_trace_while_preserving_scrubbing",
            ),
            (
                Unit,
                "packages/escher-telemetry/src/lib.rs",
                "env_filter_build_falls_back_to_warn_when_rust_log_unset_or_invalid",
            ),
        ],
    ),
    (
        "v050-05",
        &[
            (
                Fixture,
                SWEEP_050,
                "v050_05_06_textarea_sync_and_engine_api_ergonomics_in_stand_repeat",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/textarea_sync.rs",
                "html_parsed_textarea_hydration_and_form_reset_parity",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/textarea_sync.rs",
                "dioxus_reactive_textarea_value_and_child_text_sync",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/textarea_sync.rs",
                "escher_driver_session_replay_and_snapshot_parity_for_textarea",
            ),
        ],
    ),
    (
        "v050-06",
        &[
            (
                Fixture,
                SWEEP_050,
                "v050_05_06_textarea_sync_and_engine_api_ergonomics_in_stand_repeat",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/engine_api_ergonomics.rs",
                "blitz_traits_reexports_keyboard_and_pointer_event_types",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/engine_api_ergonomics.rs",
                "try_final_layout_handles_mixed_nodes_during_document_visit_without_panicking",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/engine_api_ergonomics.rs",
                "element_data_attr_str_matches_exact_local_names_and_attr_parity",
            ),
        ],
    ),
    (
        "v050-07",
        &[
            (
                Fixture,
                SWEEP_050,
                "v050_07_08_atspi2_guide_hygiene_and_reduced_motion_in_stand_repeat",
            ),
            (
                Unit,
                "packages/blitz-shell/src/accessibility.rs",
                "unix_accessibility_adapter_is_non_noop",
            ),
        ],
    ),
    (
        "v050-08",
        &[
            (
                Fixture,
                SWEEP_050,
                "v050_07_08_atspi2_guide_hygiene_and_reduced_motion_in_stand_repeat",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/prefers_reduced_motion.rs",
                "default_prefers_reduced_motion_is_false_and_matches_no_preference",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/prefers_reduced_motion.rs",
                "runtime_toggle_recascades_coalesces_and_flushes_on_stylist_device",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/prefers_reduced_motion.rs",
                "smooth_scroll_animation_is_unchanged_under_prefers_reduced_motion",
            ),
        ],
    ),
    (
        "v050-09",
        &[
            (
                Fixture,
                SWEEP_050,
                "v050_09_10_11_12_a11y_bounds_aria_landmarks_and_focus_in_stand_repeat",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/accessibility_bounds_and_virtual_nodes.rs",
                "visible_dom_bounds_match_client_rect_across_flow_scroll_and_fixed",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/accessibility_bounds_and_virtual_nodes.rs",
                "plain_base_document_merges_virtual_nodes_once_with_zero_author_id_and_dom_only_focus",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/accessibility_bounds_and_virtual_nodes.rs",
                "dioxus_document_single_path_merges_canvas_and_wgpu_virtual_nodes_without_duplication",
            ),
        ],
    ),
    (
        "v050-10",
        &[
            (
                Fixture,
                SWEEP_050,
                "v050_09_10_11_12_a11y_bounds_aria_landmarks_and_focus_in_stand_repeat",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/accessibility_aria_live_ranges_landmarks.rs",
                "aria_live_reads_closed_set_and_ignores_invalid_or_long_values",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/accessibility_aria_live_ranges_landmarks.rs",
                "aria_busy_sets_flag_strictly_for_trimmed_lowercase_true",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/accessibility_aria_live_ranges_landmarks.rs",
                "spinbutton_and_range_roles_expose_finite_numeric_values_and_omit_invalid",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/accessibility_aria_live_ranges_landmarks.rs",
                "aria_activedescendant_resolves_valid_descendant_and_external_controlled_targets",
            ),
        ],
    ),
    (
        "v050-11",
        &[
            (
                Fixture,
                SWEEP_050,
                "v050_09_10_11_12_a11y_bounds_aria_landmarks_and_focus_in_stand_repeat",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/accessibility_aria_live_ranges_landmarks.rs",
                "header_and_footer_map_to_banner_and_contentinfo_only_outside_scoping_ancestors",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/accessibility_aria_live_ranges_landmarks.rs",
                "section_promotes_to_region_only_with_author_supplied_accessible_name",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/accessibility_aria_live_ranges_landmarks.rs",
                "explicit_role_attribute_takes_precedence_over_landmark_and_section_mapping",
            ),
        ],
    ),
    (
        "v050-12",
        &[
            (
                Fixture,
                SWEEP_050,
                "v050_09_10_11_12_a11y_bounds_aria_landmarks_and_focus_in_stand_repeat",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/programmatic_focus_and_unfocused_keys.rs",
                "programmatic_focus_transitions_fire_deferred_events_in_order_with_three_way_agreement",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/programmatic_focus_and_unfocused_keys.rs",
                "detached_and_unmounted_mounted_handle_set_focus_returns_typed_error",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/programmatic_focus_and_unfocused_keys.rs",
                "html_document_unfocused_keys_route_to_body_respect_inert_and_preserve_tab",
            ),
            (
                Integration,
                "tests/blitz-tests/tests/programmatic_focus_and_unfocused_keys.rs",
                "dioxus_unfocused_keys_route_to_root_skip_descendants_respect_inert_and_preserve_tab",
            ),
        ],
    ),
    (
        "v050-13",
        &[
            (
                Stand,
                "tests/blitz-tests/tests/stand_press_and_wheel.rs",
                "extended_press_single_chars_alt_chords_control_rejection_and_select_non_typeahead",
            ),
            (
                Stand,
                "tests/blitz-tests/tests/stand_press_and_wheel.rs",
                "extended_press_masked_password_recording_replay_and_zero_secret_bytes",
            ),
            (
                Stand,
                "tests/blitz-tests/tests/stand_press_and_wheel.rs",
                "wheel_verb_scroll_onwheel_modifiers_select_smooth_scroll_inert_and_clock_invariance",
            ),
            (
                Stand,
                "tests/blitz-tests/tests/stand_press_and_wheel.rs",
                "wheel_and_extended_press_carrier_parity_cli_socket_and_mcp",
            ),
            (
                Stand,
                "tests/blitz-tests/tests/stand_press_and_wheel.rs",
                "extended_press_and_wheel_zero_key_or_coordinate_leak_in_trace_spans_and_stderr",
            ),
        ],
    ),
    (
        "v050-14",
        &[
            (
                Stand,
                "tests/blitz-tests/tests/stand_handler_coverage.rs",
                "handler_coverage_memoizes_virtual_node_owner_lookups_linearly",
            ),
            (
                Stand,
                "tests/blitz-tests/tests/stand_handler_coverage.rs",
                "owner_scoped_canvas_coverage_cli_and_zero_trace_leakage",
            ),
            (
                Stand,
                "tests/blitz-tests/tests/stand_handler_coverage.rs",
                "handler_coverage_200_virtual_nodes_speed_budget",
            ),
        ],
    ),
    (
        "v050-15",
        &[
            (
                Stand,
                "tests/blitz-tests/tests/stand_recording_diagnostics_and_timings.rs",
                "public_recording_cap_constants_and_stop_display_are_accessible_and_host_sterile",
            ),
            (
                Stand,
                "tests/blitz-tests/tests/stand_recording_diagnostics_and_timings.rs",
                "recording_stop_diagnostics_cover_step_byte_and_write_limits_with_clean_cleanup_and_zero_logs",
            ),
            (
                Stand,
                "tests/blitz-tests/tests/stand_recording_diagnostics_and_timings.rs",
                "recording_failed_wire_contracts_hold_across_socket_cli_and_mcp",
            ),
        ],
    ),
    (
        "v050-16",
        &[
            (
                Stand,
                "tests/blitz-tests/tests/stand_recording_diagnostics_and_timings.rs",
                "step_timings_measure_all_phases_and_exact_virtual_nodes_across_stand_apps_in_both_modes",
            ),
            (
                Stand,
                "tests/blitz-tests/tests/stand_recording_diagnostics_and_timings.rs",
                "step_timings_preserve_committed_checks_recorded_bytes_digests_clock_and_zero_logs",
            ),
            (
                Stand,
                "tests/blitz-tests/tests/stand_recording_diagnostics_and_timings.rs",
                "step_timings_add_zero_command_span_fields_and_zero_driver_events",
            ),
        ],
    ),
    (
        "v050-17",
        &[
            (
                Stand,
                "tests/blitz-tests/tests/stand_render_failed_and_cross_adapter_replay.rs",
                "render_failed_inline_scrubbed_diagnostics_match_across_all_carriers_and_replay",
            ),
            (
                Stand,
                "tests/blitz-tests/tests/stand_render_failed_and_cross_adapter_replay.rs",
                "render_failed_span_sterility_and_trace_scrubbing",
            ),
            (
                Stand,
                "tests/blitz-tests/tests/stand_render_failed_and_cross_adapter_replay.rs",
                "live_headless_wgpu_render_failed_emits_single_scrubbed_diagnostic_per_scope",
            ),
        ],
    ),
    (
        "v050-18",
        &[
            (
                Stand,
                "tests/blitz-tests/tests/stand_render_failed_and_cross_adapter_replay.rs",
                "cross_adapter_replay_is_pixel_free_tolerates_only_adapter_and_rejects_divergences",
            ),
            (
                Stand,
                "tests/blitz-tests/tests/stand_render_failed_and_cross_adapter_replay.rs",
                "live_software_wgpu_cross_adapter_replay_handles_within_and_out_of_tolerance_perturbations",
            ),
        ],
    ),
    (
        "v050-19",
        &[
            (
                Fixture,
                SWEEP_050,
                "every_0_5_0_requirement_names_its_witness_inside_stand_repeat",
            ),
            (
                Fixture,
                SWEEP_050,
                "v050_19_positive_control_dual_build_trace_scrub_across_050_surfaces",
            ),
            (
                Served,
                "examples/seven_guis/tests/host_log.rs",
                "served_wgpu_scene_logs_no_virtual_node_or_wgpu_chatter_at_trace_and_quiet_default",
            ),
            (
                Served,
                "examples/seven_guis/tests/mcp_log.rs",
                "wgpu_scene_driven_through_mcp_logs_no_virtual_node_or_wgpu_chatter_at_trace",
            ),
        ],
    ),
];

fn source(file: &str) -> Option<&'static str> {
    Some(match file {
        SWEEP_050 => include_str!("stand_requirement_sweep_050.rs"),
        "tests/blitz-tests/tests/text_offset_map.rs" => include_str!("text_offset_map.rs"),
        "tests/blitz-tests/tests/upstream_events_layout_parity.rs" => {
            include_str!("upstream_events_layout_parity.rs")
        }
        "tests/blitz-tests/tests/select_popup_visual_zoom.rs" => {
            include_str!("select_popup_visual_zoom.rs")
        }
        "tests/blitz-tests/tests/outline_offset_painted.rs" => {
            include_str!("outline_offset_painted.rs")
        }
        "tests/blitz-tests/tests/stand_session_lifecycle.rs" => {
            include_str!("stand_session_lifecycle.rs")
        }
        "tests/blitz-tests/tests/stand_session_quiet.rs" => include_str!("stand_session_quiet.rs"),
        "tests/blitz-tests/tests/textarea_sync.rs" => include_str!("textarea_sync.rs"),
        "tests/blitz-tests/tests/engine_api_ergonomics.rs" => {
            include_str!("engine_api_ergonomics.rs")
        }
        "tests/blitz-tests/tests/prefers_reduced_motion.rs" => {
            include_str!("prefers_reduced_motion.rs")
        }
        "tests/blitz-tests/tests/accessibility_bounds_and_virtual_nodes.rs" => {
            include_str!("accessibility_bounds_and_virtual_nodes.rs")
        }
        "tests/blitz-tests/tests/accessibility_aria_live_ranges_landmarks.rs" => {
            include_str!("accessibility_aria_live_ranges_landmarks.rs")
        }
        "tests/blitz-tests/tests/programmatic_focus_and_unfocused_keys.rs" => {
            include_str!("programmatic_focus_and_unfocused_keys.rs")
        }
        "tests/blitz-tests/tests/stand_press_and_wheel.rs" => {
            include_str!("stand_press_and_wheel.rs")
        }
        "tests/blitz-tests/tests/stand_handler_coverage.rs" => {
            include_str!("stand_handler_coverage.rs")
        }
        "tests/blitz-tests/tests/stand_recording_diagnostics_and_timings.rs" => {
            include_str!("stand_recording_diagnostics_and_timings.rs")
        }
        "tests/blitz-tests/tests/stand_render_failed_and_cross_adapter_replay.rs" => {
            include_str!("stand_render_failed_and_cross_adapter_replay.rs")
        }
        "packages/escher-driver/src/host_tests.rs" => {
            include_str!("../../../packages/escher-driver/src/host_tests.rs")
        }
        "packages/escher-telemetry/src/lib.rs" => {
            include_str!("../../../packages/escher-telemetry/src/lib.rs")
        }
        "packages/blitz-shell/src/accessibility.rs" => {
            include_str!("../../../packages/blitz-shell/src/accessibility.rs")
        }
        "examples/seven_guis/tests/host_log.rs" => {
            include_str!("../../../examples/seven_guis/tests/host_log.rs")
        }
        "examples/seven_guis/tests/mcp_log.rs" => {
            include_str!("../../../examples/seven_guis/tests/mcp_log.rs")
        }
        CI_LEG => include_str!("../../../.github/scripts/ci-leg.sh"),
        _ => return None,
    })
}

#[track_caller]
fn leg_arm(header: &str) -> &'static str {
    let leg = source(CI_LEG).expect("ci-leg.sh is carried");
    let mut offset = 0;
    let mut start = None;
    for line in leg.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed == header || trimmed.starts_with(header) {
            start = Some(offset);
            break;
        }
        offset += line.len();
    }
    let start = start.expect("leg arm header exists");
    let length = leg[start..].find(";;").expect("leg arm closes");
    &leg[start..start + length]
}

fn words(text: &str) -> Vec<&str> {
    text.split(|c: char| c.is_whitespace() || c == '(' || c == ')')
        .filter(|w| !w.is_empty())
        .collect()
}

fn runs_test(text: &str, name: &str) -> bool {
    words(text)
        .windows(2)
        .any(|pair| pair[0] == "--test" && pair[1] == name)
}

fn test_flag_count(text: &str) -> usize {
    words(text).iter().filter(|&&w| w == "--test").count()
}

#[track_caller]
fn seven_guis_line(arm: &str) -> &str {
    arm.lines()
        .find(|line| line.contains("-p seven_guis"))
        .expect("stand-repeat arm runs seven_guis targets")
}

#[track_caller]
fn inside_stand_repeat(file: &str) -> bool {
    const BLITZ_TESTS: &str = "tests/blitz-tests/tests/";
    const SEVEN_GUIS: &str = "examples/seven_guis/tests/";
    let arm = leg_arm("stand-repeat)");
    if let Some(name) = file.strip_prefix(BLITZ_TESTS) {
        let target = name.strip_suffix(".rs").unwrap_or(name);
        let by_glob =
            target.starts_with("stand_") && arm.contains("tests/blitz-tests/tests/stand_*.rs");
        by_glob || (STAND_REPEAT_NAMED.contains(&target) && runs_test(arm, target))
    } else if let Some(name) = file.strip_prefix(SEVEN_GUIS) {
        let target = name.strip_suffix(".rs").unwrap_or(name);
        STAND_REPEAT_SEVEN_GUIS.contains(&target) && runs_test(seven_guis_line(arm), target)
    } else {
        false
    }
}

#[track_caller]
fn assert_stand_repeat_leg_contract() {
    let stand_arm = leg_arm("stand-repeat)");
    assert!(
        stand_arm.contains("tests/blitz-tests/tests/stand_*.rs"),
        "stand-repeat auto-discovers stand_*.rs"
    );
    assert!(
        stand_arm.contains("for round in 1 2 3;")
            && stand_arm.contains("stand-repeat: 3 of 3 rounds green"),
        "stand-repeat runs 3 rounds"
    );
    for (idx, name) in STAND_REPEAT_NAMED.iter().enumerate() {
        assert!(runs_test(stand_arm, name), "named target {idx} missing");
    }
    let sg_line = seven_guis_line(stand_arm);
    for (idx, name) in STAND_REPEAT_SEVEN_GUIS.iter().enumerate() {
        assert!(runs_test(sg_line, name), "seven_guis target {idx} missing");
    }
    assert_eq!(test_flag_count(sg_line), STAND_REPEAT_SEVEN_GUIS.len());
    assert_eq!(
        test_flag_count(stand_arm),
        1 + STAND_REPEAT_NAMED.len() + STAND_REPEAT_SEVEN_GUIS.len()
    );
}

#[track_caller]
fn assert_a11y_coverage_and_wgpu_leg_contracts() {
    let a11y_arm = leg_arm("a11y)");
    assert_eq!(
        test_flag_count(a11y_arm),
        31,
        "a11y leg runs exact 31 targets"
    );
    assert!(runs_test(a11y_arm, "stand_wgpu_scene"));
    for (idx, target) in NEW_A11Y_TARGETS.iter().enumerate() {
        assert!(
            runs_test(a11y_arm, target),
            "a11y leg missing 0.5.0 target {idx}"
        );
    }

    let coverage_arm = leg_arm("coverage)");
    for floor in [
        "packages/escher-driver=97",
        "packages/dioxus-native-dom=83",
        "packages/blitz-test-harness=90",
    ] {
        assert!(coverage_arm.contains(floor), "coverage floor preserved");
    }

    let wgpu_ci_arm = leg_arm("wgpu-ci)");
    assert!(
        runs_test(wgpu_ci_arm, "harness_wgpu_cross_os")
            && wgpu_ci_arm.contains("ci_provisioned_wgpu_adapter_renders_without_silent_skip")
            && wgpu_ci_arm.contains("ci_linux_software_adapter_lavapipe_strict"),
        "wgpu-ci leg preserves Lavapipe strict witnesses"
    );
}

#[test]
fn every_0_5_0_requirement_names_its_witness_inside_stand_repeat() {
    let expected_ids: Vec<String> = (1..=19).map(|n| format!("v050-{n:02}")).collect();
    assert_eq!(WITNESSES_050.len(), 19);
    assert!(
        WITNESSES_050
            .iter()
            .map(|(req, _)| *req)
            .eq(expected_ids.iter().map(String::as_str)),
        "WITNESSES_050 covers v050-01..v050-19 in order"
    );

    assert_stand_repeat_leg_contract();
    assert_a11y_coverage_and_wgpu_leg_contracts();

    for (row, (_, witnesses)) in WITNESSES_050.iter().enumerate() {
        assert!(
            witnesses
                .iter()
                .any(|(subject, _, _)| matches!(subject, Fixture | Stand | Served)),
            "row {row}: must carry at least one stand-repeat witness"
        );
        for (idx, &(subject, file, test)) in witnesses.iter().enumerate() {
            let text = source(file)
                .unwrap_or_else(|| panic!("row {row}, witness {idx}: file must be carried"));
            assert!(
                text.contains(&format!("fn {test}(")),
                "row {row}, witness {idx}: witness fn must exist verbatim"
            );
            if !matches!(subject, Integration | Unit) {
                assert!(
                    inside_stand_repeat(file),
                    "row {row}, witness {idx}: target must run inside stand-repeat"
                );
            }
        }
    }
}

fn make_html_doc(html: &str, incremental: bool, reduced_motion: bool) -> HtmlDocument {
    let mut viewport = Viewport::new(800, 600, 1.0, ColorScheme::Light);
    viewport.prefers_reduced_motion = reduced_motion;
    let mut doc = HtmlDocument::from_html(
        html,
        DocumentConfig {
            viewport: Some(viewport),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            incremental: Some(incremental),
            ..Default::default()
        },
    );
    doc.resolve_at_frame_time();
    doc
}

fn find_dom_id(doc: &blitz_dom::BaseDocument, id: &str) -> NodeId {
    doc.query_selector(&format!("#{id}"))
        .expect("selector parses")
        .expect("element exists")
}

fn find_tree_node<'a>(
    doc: &blitz_dom::BaseDocument,
    tree: &'a accesskit::TreeUpdate,
    id: &str,
) -> &'a accesskit::Node {
    let node_id = find_dom_id(doc, id);
    tree.nodes
        .iter()
        .find(|(tid, _)| *tid == TreeNodeId(node_id.as_u64()))
        .map(|(_, node)| node)
        .expect("node exists in accessibility tree")
}

type AppBooter = (&'static str, fn(HarnessOptions) -> Harness<DioxusDocument>);

fn boot_counter(opts: HarnessOptions) -> Harness<DioxusDocument> {
    stand::boot(LeanTask::Counter, opts)
}

fn boot_flight(opts: HarnessOptions) -> Harness<DioxusDocument> {
    stand::boot(LeanTask::FlightBooker, opts)
}

fn boot_timer(opts: HarnessOptions) -> Harness<DioxusDocument> {
    stand::boot(LeanTask::Timer, opts)
}

fn boot_crud(opts: HarnessOptions) -> Harness<DioxusDocument> {
    stand::boot(LeanTask::Crud, opts)
}

fn upstream_parity_page() -> Element {
    let mut committed = use_signal(String::new);
    rsx! {
        div { id: "up-root",
            input { id: "up-pw", r#type: "password", value: "pw-secret-050" }
            textarea {
                id: "up-ta",
                onchange: move |evt| committed.set(evt.value()),
                "start"
            }
            button { id: "up-next", "Next" }
            p { id: "up-out", "{committed}" }
        }
    }
}

#[test]
fn v050_01_02_upstream_sync_events_and_zoom_parity_in_stand_repeat() {
    assert_eq!(VERBS.len(), 18, "driver schema holds 18 closed verbs");
    assert_eq!(VERBS[13].name, "wheel", "wheel sits at index 13");
    assert_eq!(VERBS[17].name, "help", "help stays last");
    assert_eq!(CAUSES.len(), 9, "driver schema holds 9 closed causes");
    assert_eq!(CAUSES[8], Cause::RenderFailed);

    const APPS: [AppBooter; 10] = [
        ("counter", boot_counter),
        ("flight-booker", boot_flight),
        ("timer", boot_timer),
        ("crud", boot_crud),
        ("cells", stand::boot_cells),
        ("load", stand::boot_load),
        ("order", stand::boot_order),
        ("circle-drawer", stand::boot_circle_drawer),
        ("node-graph", stand::boot_node_graph),
        ("wgpu-scene", stand::boot_wgpu_scene),
    ];

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = Session::start("v050-up", || {
            stand::boot_alone(upstream_parity_page, || (), stand::options(incremental))
        })
        .expect("upstream fixture boots");

        let snap = session.harness().doc.snapshot();
        let pw = snap.get("up-pw").expect("password present");
        assert_eq!(
            pw.state.value.as_deref(),
            Some(MASKED_VALUE),
            "{mode}: masked"
        );

        assert!(act(&mut session, &type_into("up-ta", "line1\nline2")).is_some());
        assert!(act(&mut session, &press("tab", false)).is_some());
        let after = session.harness().doc.snapshot();
        assert_eq!(
            after.get("up-out").map(|n| n.name.as_str()),
            Some("line1\nline2"),
            "{mode}: textarea commit fires onchange on blur"
        );

        let mut zoom_doc = make_html_doc(
            r#"<div id="box" style="width:100px;height:40px;"></div>"#,
            incremental,
            false,
        );
        let box_id = find_dom_id(&zoom_doc, "box");
        let rect_1x = zoom_doc
            .get_client_bounding_rect(box_id)
            .expect("1x rect present");
        zoom_doc.viewport_mut().set_zoom(2.0);
        zoom_doc.resolve_at_frame_time();
        let rect_2x = zoom_doc
            .get_client_bounding_rect(box_id)
            .expect("2x rect present");
        assert!(
            (rect_1x.width - 100.0).abs() < 1.0 && (rect_2x.width - 100.0).abs() < 1.0,
            "{mode}: logical CSS bounding width stays invariant under 2x visual zoom"
        );

        for (idx, (label, boot_fn)) in APPS.into_iter().enumerate() {
            let app_session = Session::start(label, || boot_fn(stand::options(incremental)))
                .unwrap_or_else(|_| panic!("{mode}: app {idx} boots"));
            let app_snap = app_session.harness().doc.snapshot();
            let title = app_snap
                .get("task-title")
                .unwrap_or_else(|| panic!("{mode}: app {idx} title present"));
            assert!(
                title.bounds.width > 0.0 && title.bounds.height > 0.0,
                "{mode}: app {idx} has non-zero title bounds"
            );
            assert!(
                app_session.harness().doc.unkeyed_actionable().is_empty(),
                "{mode}: app {idx} keeps all actionable nodes keyed"
            );
        }
    }
}

#[cfg(unix)]
fn short_socket_dir() -> PathBuf {
    assert!(SOCKET_DIR.len() <= 8, "SOCKET_DIR must stay <= 8 bytes");
    std::env::temp_dir().join(SOCKET_DIR)
}

#[cfg(unix)]
fn unix_mode(path: &Path) -> u32 {
    fs::metadata(path)
        .expect("path exists")
        .permissions()
        .mode()
        & 0o777
}

#[cfg(unix)]
fn raw_socket_exchange(dir: &Path, request: &[u8]) -> String {
    let mut stream = UnixStream::connect(dir.join(SOCKET_FILE)).expect("socket connects");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("read timeout set");
    let _ = stream.write_all(request);
    let mut reply = String::new();
    let _ = stream.read_to_string(&mut reply);
    reply
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by v050_03_04_socket_host_and_telemetry_contract_in_stand_repeat"]
fn child_v050_socket_host() {
    let dir = short_socket_dir();
    let session = Session::start("counter", || {
        stand::boot(LeanTask::Counter, stand::options(false))
    })
    .expect("counter boots");
    serve(&dir, session, IDLE_EXPIRY).expect("socket host serves cleanly");
}

#[derive(Clone, Default)]
struct SinkBuf(Arc<Mutex<Vec<u8>>>);

impl Write for SinkBuf {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("sink lock").extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn assert_telemetry_allowlist_and_manifest_contract() {
    assert!(
        TELEMETRY_TOML.contains("default = []")
            && TELEMETRY_TOML.contains(r#"env-filter = ["tracing-subscriber/env-filter"]"#),
        "escher-telemetry keeps env-filter strictly opt-in"
    );
    assert!(
        !DRIVER_TOML.contains("env-filter"),
        "escher-driver must not enable env-filter"
    );
    for field in [
        "password",
        "value",
        "text",
        "html",
        "url",
        "path",
        "error",
        "panic.payload",
    ] {
        assert!(
            escher_telemetry::CONTENT_FIELDS.contains(&field),
            "content field must stay in scrub list"
        );
    }
    assert!(escher_telemetry::WGPU_TARGET_PREFIXES.contains(&"wgpu"));
    assert!(escher_telemetry::WGPU_TARGET_PREFIXES.contains(&"naga"));

    let sink = SinkBuf::default();
    let writer = sink.clone();
    let sub = escher_telemetry::subscriber(
        escher_telemetry::service_identity!(),
        move || writer.clone(),
        tracing::level_filters::LevelFilter::TRACE,
    );
    let ((), captured) = tracing::subscriber::with_default(sub, || {
        escher_telemetry::capture(|| {
            tracing::warn!(target: "wgpu_core::device", "dropped-wgpu-secret");
            tracing::warn!(target: "sweep_app_probe", "app-captured-warn");
            tracing::warn!(target: "escher_sweep_probe", password = "secret-val-050", "probe");
        })
    });
    let written = String::from_utf8_lossy(&sink.0.lock().expect("sink lock")).into_owned();
    assert!(
        !written.contains("dropped-wgpu-secret")
            && !written.contains("app-captured-warn")
            && !written.contains("secret-val-050"),
        "sink drops unallowlisted targets and scrubs content fields"
    );
    assert!(written.contains("password=[redacted]"));
    assert!(
        !captured.records().is_empty(),
        "CaptureLayer stays unfiltered beside the sink"
    );
}

#[test]
fn v050_03_04_socket_host_and_telemetry_contract_in_stand_repeat() {
    assert_telemetry_allowlist_and_manifest_contract();

    #[cfg(unix)]
    {
        let dir = short_socket_dir();
        clear(&dir);
        let mut cmd = host_command("child_v050_socket_host");
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
        let started = start(&dir, cmd, READY).expect("v050 socket host starts");
        let mut host = Host::new(started.child);
        assert_eq!(started.hello.label, "counter");
        assert_eq!(unix_mode(&dir), 0o700, "state dir is 0700");
        assert_eq!(unix_mode(&dir.join(SOCKET_FILE)), 0o600, "socket is 0600");

        let raw_hello = raw_socket_exchange(&dir, b"hello v4\n");
        assert!(
            raw_hello.starts_with("ok v4 label=counter ")
                && raw_hello.ends_with('\n')
                && !raw_hello.contains("pid="),
            "hello v4 omits host PID"
        );
        let snap = socket_call(&dir, &snapshot()).expect("socket snapshot succeeds");
        assert!(snap.accepted && snap.json.starts_with("{\"text\":\""));

        stop(&dir).expect("socket stop succeeds");
        assert_eq!(host.exit_code(), Some(0), "host exits 0 for clean flush");
        clear(&dir);
    }
}

fn reactive_textarea_page() -> Element {
    let mut text = use_signal(|| String::from("alpha\nbeta"));
    rsx! {
        div { id: "ta-root",
            textarea {
                id: "ta-field",
                value: "{text}",
                oninput: move |evt| text.set(evt.value()),
            }
            button {
                id: "ta-set",
                onclick: move |_| text.set("gamma\ndelta".to_string()),
                "Set"
            }
        }
    }
}

#[test]
fn v050_05_06_textarea_sync_and_engine_api_ergonomics_in_stand_repeat() {
    let key_event_check = BlitzKeyEvent {
        key: Key::Named(NamedKey::Enter),
        code: Code::Enter,
        modifiers: Modifiers::CONTROL | Modifiers::ALT,
        location: Location::Standard,
        is_auto_repeating: false,
        is_composing: false,
        state: KeyState::Pressed,
        text: None,
    };
    assert_eq!(key_event_check.key, EventKey::Named(EventNamedKey::Enter));
    assert_eq!(key_event_check.code, EventCode::Enter);
    assert_eq!(
        key_event_check.modifiers,
        EventModifiers::CONTROL | EventModifiers::ALT
    );
    assert_eq!(key_event_check.location, EventLocation::Standard);
    assert_eq!(PointerId::mouse(), BlitzPointerId::MOUSE);
    assert_eq!(EventPointerId::pen(), BlitzPointerId::PEN);

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let html_doc = make_html_doc(
            r#"<textarea id="ta" data-kind="notes">first&#10;second</textarea>"#,
            incremental,
            false,
        );
        let ta_id = find_dom_id(&html_doc, "ta");
        let ta_node = html_doc.get_node(ta_id).expect("textarea node");
        let elem = ta_node.element_data().expect("element data");
        assert_eq!(elem.attr_str("data-kind"), Some("notes"), "{mode}");
        assert_eq!(elem.attr_str("data-missing"), None, "{mode}");
        let mut saw_layout = false;
        html_doc.visit(|_, node| {
            if let Some(layout) = node.try_final_layout() {
                if layout.size.width > 0.0 {
                    saw_layout = true;
                }
            }
            if let NodeData::Element(el) = &node.data {
                let _ = el.attr_str("id");
            }
        });
        assert!(saw_layout, "{mode}: try_final_layout reads laid-out box");

        let mut session = Session::start("v050-ta", || {
            stand::boot_alone(reactive_textarea_page, || (), stand::options(incremental))
        })
        .expect("reactive textarea boots");
        assert_eq!(
            session
                .harness()
                .doc
                .snapshot()
                .get("ta-field")
                .and_then(|n| n.state.value.as_deref()),
            Some("alpha\nbeta"),
            "{mode}: initial reactive textarea value"
        );
        assert!(act(&mut session, &click("ta-set")).is_some());
        assert_eq!(
            session
                .harness()
                .doc
                .snapshot()
                .get("ta-field")
                .and_then(|n| n.state.value.as_deref()),
            Some("gamma\ndelta"),
            "{mode}: updated reactive textarea value syncs"
        );
    }
}

#[test]
fn v050_07_08_atspi2_guide_hygiene_and_reduced_motion_in_stand_repeat() {
    for required in [
        "accesskit_xplat",
        "accesskit_unix",
        "async-io",
        "tokio",
        "escher-driver",
        "escher-session",
        "blitz-test-harness",
        "atspi",
        "zbus",
        "Xvfb",
        "dbus-run-session",
        "at-spi-bus-launcher",
        "at-spi2-registryd",
        "DBUS_SESSION_BUS_ADDRESS",
        "AT_SPI_BUS_ADDRESS",
        "org.a11y.Status",
        "IsEnabled",
        "ScreenReaderEnabled",
        "seven_guis_native",
        "aria-activedescendant",
        "cleanup",
    ] {
        assert!(
            ATSPI2_GUIDE.contains(required),
            "linux-atspi2-harness.md missing required section/token: {required}"
        );
    }
    let guide_lower = ATSPI2_GUIDE.to_ascii_lowercase();
    for forbidden in ["skill.md", "openrouter", "/users/", "c:\\users\\"] {
        assert!(
            !guide_lower.contains(forbidden),
            "linux-atspi2-harness.md contains forbidden token: {forbidden}"
        );
    }
    let home_prefix = ["/", "home", "/"].concat();
    assert!(
        !guide_lower.contains(&home_prefix),
        "linux-atspi2-harness.md contains host path"
    );

    assert!(
        BLITZ_SHELL_TOML.contains(r#"features = ["accesskit_unix", "async-io"]"#),
        "blitz-shell forwards Unix accesskit_unix + async-io"
    );
    for forbidden_dep in ["accesskit_xplat", "atspi", "zbus"] {
        assert!(
            !DRIVER_TOML.contains(forbidden_dep),
            "escher-driver omits {forbidden_dep}"
        );
    }

    const MEDIA_HTML: &str = r#"<!doctype html><html><head><style>
        #box { width: 100px; height: 20px; }
        @media (prefers-reduced-motion: reduce) { #box { width: 240px; } }
    </style></head><body><div id="box"></div></body></html>"#;

    assert!(!Viewport::default().prefers_reduced_motion);
    assert!(!HarnessOptions::default().prefers_reduced_motion);
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut harness = Harness::from_html_with(
            MEDIA_HTML,
            HarnessOptions {
                incremental: Some(incremental),
                ..HarnessOptions::default()
            },
        );
        let box_id = harness.node("#box");
        assert!(
            !harness.base().viewport().prefers_reduced_motion,
            "{mode}: defaults false"
        );
        let w_default = harness
            .base()
            .get_client_bounding_rect(box_id)
            .expect("default rect")
            .width;
        assert!((w_default - 100.0).abs() < 1.0, "{mode}: no-preference");

        harness.set_prefers_reduced_motion(true);
        let w_reduce = harness
            .base()
            .get_client_bounding_rect(box_id)
            .expect("reduce rect")
            .width;
        assert!((w_reduce - 240.0).abs() < 1.0, "{mode}: reduce recascade");

        harness.set_prefers_reduced_motion(false);
        let w_back = harness
            .base()
            .get_client_bounding_rect(box_id)
            .expect("back rect")
            .width;
        assert!((w_back - 100.0).abs() < 1.0, "{mode}: toggle back");
    }
}

#[track_caller]
fn poll_set_focus(mounted: &MountedData, focus: bool) -> Result<(), MountedError> {
    let mut cx = Context::from_waker(Waker::noop());
    let fut = std::pin::pin!(mounted.set_focus(focus));
    match fut.poll(&mut cx) {
        Poll::Ready(result) => result,
        Poll::Pending => panic!("MountedData::set_focus must resolve immediately"),
    }
}

#[derive(Default)]
struct FocusSweepState {
    show_b: Cell<bool>,
    events: RefCell<Vec<&'static str>>,
    a_handle: RefCell<Option<Rc<MountedData>>>,
    b_handle: RefCell<Option<Rc<MountedData>>>,
}

fn focus_sweep_app() -> Element {
    let state = consume_context::<Rc<FocusSweepState>>();
    let (sa, sb) = (Rc::clone(&state), Rc::clone(&state));
    let (ev1, ev2, ev3, ev4) = (
        Rc::clone(&state),
        Rc::clone(&state),
        Rc::clone(&state),
        Rc::clone(&state),
    );
    rsx! {
        div {
            id: "f-wrap",
            onfocusin: move |_| ev1.events.borrow_mut().push("wrap:focusin"),
            onfocusout: move |_| ev2.events.borrow_mut().push("wrap:focusout"),
            button {
                id: "f-a",
                onmounted: move |e| *sa.a_handle.borrow_mut() = Some(e.data()),
                onfocus: move |_| ev3.events.borrow_mut().push("a:focus"),
                onblur: move |_| ev4.events.borrow_mut().push("a:blur"),
                "A"
            }
            if state.show_b.get() {
                button {
                    id: "f-b",
                    onmounted: move |e| *sb.b_handle.borrow_mut() = Some(e.data()),
                    "B"
                }
            }
        }
    }
}

struct BodyKeyRecorder(Arc<Mutex<Vec<String>>>);

impl EventHandler for BodyKeyRecorder {
    fn handle_event(
        &mut self,
        _chain: &[NodeId],
        event: &mut DomEvent,
        _doc: &mut dyn Document,
        _event_state: &mut EventState,
    ) {
        if let blitz_traits::events::DomEventData::KeyDown(k) = &event.data {
            if let Key::Character(ref ch) = k.key {
                self.0.lock().expect("key lock").push(ch.clone());
            }
        }
    }
}

#[track_caller]
fn assert_bounds_aria_and_landmarks(incremental: bool) {
    let mode = format!("incremental={incremental}");
    const A11Y_HTML: &str = r#"<!doctype html><html><body>
        <header id="top-hdr">Top</header>
        <article id="art">
            <header id="nested-hdr">Sub</header>
            <footer id="nested-ftr">SubFoot</footer>
        </article>
        <section id="named-sec" aria-label="Filters"><p>Body</p></section>
        <section id="unnamed-sec"><p>Plain</p></section>
        <div id="live-box" aria-live="polite" aria-busy="true">Status</div>
        <div id="spin" role="spinbutton" aria-valuenow="42" aria-valuemin="0" aria-valuemax="100"></div>
        <div id="combo" role="listbox" aria-activedescendant="opt-2">
            <div id="opt-1" role="option">One</div>
            <div id="opt-2" role="option">Two</div>
        </div>
        <div id="rect-el" style="width:120px;height:36px;">Box</div>
        <footer id="top-ftr">End</footer>
    </body></html>"#;

    let doc = make_html_doc(A11Y_HTML, incremental, false);
    let tree = doc.build_accessibility_tree();

    let rect_id = find_dom_id(&doc, "rect-el");
    let client_rect = doc
        .get_client_bounding_rect(rect_id)
        .expect("client rect present");
    let ak_bounds = find_tree_node(&doc, &tree, "rect-el")
        .bounds()
        .expect("AccessKit bounds present");
    assert!(
        (ak_bounds.width() - f64::from(client_rect.width)).abs() < 1.0
            && (ak_bounds.height() - f64::from(client_rect.height)).abs() < 1.0,
        "{mode}: AccessKit bounds match logical client rect"
    );

    let live = find_tree_node(&doc, &tree, "live-box");
    assert_eq!(live.live(), Some(Live::Polite), "{mode}: aria-live");
    assert!(live.is_busy(), "{mode}: aria-busy");

    let spin = find_tree_node(&doc, &tree, "spin");
    assert_eq!(spin.numeric_value(), Some(42.0), "{mode}: valuenow");
    assert_eq!(spin.min_numeric_value(), Some(0.0), "{mode}: valuemin");
    assert_eq!(spin.max_numeric_value(), Some(100.0), "{mode}: valuemax");

    let opt2_id = find_dom_id(&doc, "opt-2");
    assert_eq!(
        find_tree_node(&doc, &tree, "combo").active_descendant(),
        Some(TreeNodeId(opt2_id.as_u64())),
        "{mode}: aria-activedescendant resolves built target"
    );

    assert_eq!(find_tree_node(&doc, &tree, "top-hdr").role(), Role::Banner);
    assert_eq!(
        find_tree_node(&doc, &tree, "top-ftr").role(),
        Role::ContentInfo
    );
    assert_eq!(
        find_tree_node(&doc, &tree, "nested-hdr").role(),
        Role::Header
    );
    assert_eq!(
        find_tree_node(&doc, &tree, "nested-ftr").role(),
        Role::Footer
    );
    assert_eq!(
        find_tree_node(&doc, &tree, "named-sec").role(),
        Role::Region
    );
    assert_eq!(
        find_tree_node(&doc, &tree, "unnamed-sec").role(),
        Role::Section
    );

    let graph = stand::boot_node_graph(stand::options(incremental));
    let graph_tree = graph.doc.accessibility_tree();
    let vnodes: Vec<&accesskit::Node> = graph_tree
        .nodes
        .iter()
        .filter(|(_, n)| n.author_id().is_some_and(|id| id.contains("///")))
        .map(|(_, n)| n)
        .collect();
    assert!(
        !vnodes.is_empty() && vnodes.iter().all(|n| n.bounds().is_some()),
        "{mode}: merged virtual nodes carry bounds in single-pass tree"
    );
}

#[track_caller]
fn assert_focus_transitions_detached_and_unfocused_keys(incremental: bool) {
    let mode = format!("incremental={incremental}");
    let state = Rc::new(FocusSweepState::default());
    state.show_b.set(true);
    let vdom = VirtualDom::new(focus_sweep_app).with_root_context(Rc::clone(&state));
    let mut harness = Harness::from_vdom(vdom, stand::options(incremental));
    let a_node = harness.node("#f-a");
    let a_handle = state.a_handle.borrow().clone().expect("a mounted");
    let b_handle = state.b_handle.borrow().clone().expect("b mounted");

    assert!(poll_set_focus(&a_handle, true).is_ok());
    harness.pump();
    assert_eq!(
        *state.events.borrow(),
        ["a:focus", "wrap:focusin"],
        "{mode}: programmatic focus queues deferred focus + focusin"
    );
    assert_eq!(harness.base().focused_node_id(), Some(a_node));
    assert_eq!(
        harness.doc.accessibility_tree().focus,
        TreeNodeId(a_node.as_u64())
    );

    state.events.borrow_mut().clear();
    assert!(poll_set_focus(&a_handle, false).is_ok());
    harness.pump();
    assert_eq!(
        *state.events.borrow(),
        ["a:blur", "wrap:focusout"],
        "{mode}: programmatic blur queues deferred blur + focusout"
    );
    assert_eq!(harness.base().focused_node_id(), None);

    state.show_b.set(false);
    harness.doc.vdom.mark_dirty(ScopeId::APP);
    harness.pump();
    let err = poll_set_focus(&b_handle, true).expect_err("unmounted handle errors");
    match err {
        MountedError::OperationFailed(inner) => {
            assert!(inner.is::<DetachedFocusTargetError>(), "{mode}: typed err");
        }
        other => panic!("{mode}: unexpected error variant {other:?}"),
    }

    let mut html_doc = make_html_doc(
        r#"<!doctype html><html><body id="b"><div id="c">Hi</div></body></html>"#,
        incremental,
        false,
    );
    assert_eq!(html_doc.focused_node_id(), None);
    let keys = Arc::new(Mutex::new(Vec::new()));
    let mut driver = EventDriver::new(&mut html_doc, BodyKeyRecorder(Arc::clone(&keys)));
    driver.handle_ui_event(UiEvent::untimed(UiEventData::KeyDown(key_event(
        Key::Character("z".into()),
        KeyState::Pressed,
        Modifiers::empty(),
    ))));
    assert_eq!(
        *keys.lock().expect("key lock"),
        ["z"],
        "{mode}: unfocused KeyDown routes to active body"
    );
}

#[test]
fn v050_09_10_11_12_a11y_bounds_aria_landmarks_and_focus_in_stand_repeat() {
    for incremental in [false, true] {
        assert_bounds_aria_and_landmarks(incremental);
        assert_focus_transitions_detached_and_unfocused_keys(incremental);
    }
}

const DIRTY_DIAG_050: &str = "\x1b[31;1mIn Device::create_shader_module with label \
    'secret-rf-label' on NVIDIA GeForce RTX Mesa llvmpipe at /opt/secret-shader/app.rs:91:4 using \
    /usr/lib/libvulkan_radv.so.1\x1b[0m\n\x1b]0;secret-osc-title\x07\n\
    Reason: WGSL expected vec4<f32>, found vec3<f32> (leaked_rf_var)";

#[cfg(unix)]
fn solid_raster(width: u32, height: u32, rgba: [u8; 4]) -> Raster {
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..(width * height) {
        out.extend_from_slice(&rgba);
    }
    Raster {
        width,
        height,
        rgba: out,
    }
}

fn trace_surface_page() -> Element {
    let mut text = use_signal(String::new);
    let mut wheel_count = use_signal(|| 0i32);
    let fail_attr = use_hook(|| {
        let widget =
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |_, _, _, _| {
                record_wgpu_diagnostic(WgpuDiagnostic::from_validation_text(DIRTY_DIAG_050));
                Err(OffscreenReadbackError::ShaderCompilation)
            });
        CustomWidgetAttr::new(widget)
    });
    rsx! {
        div {
            id: "tr-root",
            style: "position: fixed; left: 0; top: 0; width: 800px; height: 600px;",
            onwheel: move |_| wheel_count += 1,
            input {
                id: "tr-pw",
                r#type: "password",
                style: "position: absolute; left: 10px; top: 10px; width: 120px; height: 28px;",
            }
            textarea {
                id: "tr-ta",
                style: "position: absolute; left: 140px; top: 10px; width: 140px; height: 48px;",
                value: "{text}",
                oninput: move |evt| text.set(evt.value()),
            }
            button {
                id: "tr-btn",
                style: "position: absolute; left: 300px; top: 10px; width: 80px; height: 28px;",
                "Go {wheel_count}"
            }
            object {
                id: "tr-rf-vp",
                style: "position: absolute; left: 10px; top: 80px; display: block; width: 80px; height: 60px;",
                "data": fail_attr,
            }
        }
    }
}

#[cfg(unix)]
#[derive(Props, Clone, PartialEq)]
struct CrossAdapterProbeProps {
    summary: AdapterSummary,
    rgba: [u8; 4],
}

#[cfg(unix)]
fn cross_adapter_probe_page(props: CrossAdapterProbeProps) -> Element {
    let summary = props.summary;
    let rgba = props.rgba;
    let vp_attr = use_hook(move || {
        let source = RasterViewportSource::new(move |w, h, _, _| Ok(solid_raster(w, h, rgba)))
            .with_adapter_summary(summary)
            .with_pass_stats(RenderPassStats::new(1, 2));
        CustomWidgetAttr::new(WgpuViewportWidget::new(
            source,
            WgpuViewportOptions::default(),
        ))
    });
    rsx! {
        div { id: "ca050-root", style: "position: fixed; left: 0; top: 0; width: 800px; height: 600px;",
            object {
                id: "ca050-vp",
                style: "position: absolute; left: 10px; top: 10px; display: block; width: 64px; height: 48px;",
                "data": vp_attr,
            }
        }
    }
}

fn drive_all_050_surfaces_for_trace_scrub() {
    assert_bounds_aria_and_landmarks(false);
    assert_focus_transitions_detached_and_unfocused_keys(false);

    let mut reduced = Harness::from_html_with(
        r#"<!doctype html><html><head><style>
            #r { width: 50px; height: 20px; }
            @media (prefers-reduced-motion: reduce) { #r { width: 120px; } }
        </style></head><body><div id="r"></div></body></html>"#,
        HarnessOptions::default(),
    );
    reduced.set_prefers_reduced_motion(true);

    let mut session = Session::start("tr-050", || {
        stand::boot_alone(trace_surface_page, || (), stand::options(false))
    })
    .expect("trace surface boots")
    .with_step_timings(true);

    assert!(session.run(&click("tr-pw")).is_ok());
    assert!(session.last_step_timings().is_some());
    assert!(session.run(&type_into("tr-pw", "secret-pw-050")).is_ok());
    assert!(session.run(&press("é", false)).is_ok());
    assert!(
        session
            .run(&press_with_mods("€", false, false, true))
            .is_ok()
    );
    assert_eq!(
        refused(&mut session, &press("\x07", false)),
        Some(Cause::Malformed)
    );
    assert_eq!(
        refused(&mut session, &press("secret-key-050", false)),
        Some(Cause::Malformed)
    );
    assert!(session.run(&type_into("tr-ta", "secret-ta-050")).is_ok());
    assert!(
        session
            .run(&wheel(123, 234, Some(45), Some(-67), true, false, true))
            .is_ok()
    );
    assert_eq!(
        refused(
            &mut session,
            &wheel(-999, 234, None, Some(-67), false, false, false)
        ),
        Some(Cause::OffScreen)
    );
    assert_eq!(
        refused(
            &mut session,
            &Call {
                verb: "wheel".to_string(),
                args: Vec::new(),
            }
        ),
        Some(Cause::Malformed)
    );
    assert_eq!(
        refused(&mut session, &screenshot()),
        Some(Cause::RenderFailed)
    );
    assert_eq!(
        refused(&mut session, &canvas("tr-rf-vp")),
        Some(Cause::RenderFailed)
    );

    let stop_sample = RecordingStop {
        reason: RecordingStopReason::ByteLimitExceeded,
        steps: MAX_CHECK_STEPS,
        bytes: MAX_CHECK_BYTES + 1,
    };
    assert!(!stop_sample.to_string().is_empty());

    let replies = serve_lines(
        &[
            tool_call(1, "snapshot", "{}"),
            tool_call(2, "click", r#"{"id":"counter-increment"}"#),
        ],
        &["counter"],
        |_| {
            Session::start("counter", || {
                stand::boot(LeanTask::Counter, stand::options(false))
            })
        },
    );
    assert_eq!(replies.len(), 2);

    #[cfg(unix)]
    drive_unix_coverage_and_cross_adapter_replay();
}

#[cfg(unix)]
fn drive_unix_coverage_and_cross_adapter_replay() {
    let dir = std::env::temp_dir().join(format!("s050-tr-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);

    let mut rec = Session::start("circle-drawer", || {
        stand::boot_circle_drawer(stand::options(false))
    })
    .expect("circle drawer boots")
    .recording_into(&dir)
    .expect("recording starts");
    assert!(rec.run(&snapshot()).is_ok());
    drop(rec);

    let check_bytes = fs::read(dir.join("check-1.json")).expect("check-1 exists");
    let check = Check::from_bytes(&check_bytes).expect("check parses");
    let cov = handler_coverage(&[check], || {
        Session::start("circle-drawer", || {
            stand::boot_circle_drawer(stand::options(false))
        })
    })
    .expect("handler coverage runs");
    assert_eq!(cov.held, 1);

    let ca_dir = dir.join("ca");
    let sw = AdapterSummary {
        class: AdapterClass::Software,
        backend: BackendKind::Vulkan,
    };
    let hw = AdapterSummary {
        class: AdapterClass::DiscreteGpu,
        backend: BackendKind::Vulkan,
    };
    let mut ca_rec = Session::start("ca050", || {
        stand::boot_alone(
            cross_adapter_probe_page,
            move || CrossAdapterProbeProps {
                summary: sw,
                rgba: [173, 197, 211, 255],
            },
            stand::options(false),
        )
    })
    .expect("ca session boots")
    .recording_into(&ca_dir)
    .expect("ca recording starts");
    assert!(ca_rec.run(&canvas("ca050-vp")).is_ok());
    let Outcome::Shot { png: ref_png, .. } = ca_rec.run(&screenshot()).expect("ca shot") else {
        panic!("expected Shot outcome");
    };
    drop(ca_rec);

    let ca_check = Check::from_bytes(&fs::read(ca_dir.join("check-1.json")).expect("ca check"))
        .expect("ca check parses");
    let ca_opts = CrossAdapterReplayOptions::new(PixelTolerance::cross_adapter_default())
        .with_reference_png(1, &ref_png)
        .expect("ref png valid");
    let mut replay_session = Session::start("ca050", || {
        stand::boot_alone(
            cross_adapter_probe_page,
            move || CrossAdapterProbeProps {
                summary: hw,
                rgba: [174, 196, 212, 255],
            },
            stand::options(false),
        )
    })
    .expect("replay session boots");
    let replay = ca_check
        .replay_cross_adapter(&mut replay_session, &ca_opts)
        .expect("cross adapter replay executes");
    assert!(replay.holds(), "cross-adapter replay holds");
    let _ = fs::remove_dir_all(&dir);
}

fn strip_trace_timings(raw: &str) -> String {
    raw.lines()
        .map(|line| {
            let without_ts = match line.split_once(char::is_whitespace) {
                Some((prefix, rest)) if prefix.ends_with('Z') && prefix.contains('T') => rest,
                _ => line,
            };
            without_ts
                .split_whitespace()
                .filter(|tok| !tok.starts_with("time.busy=") && !tok.starts_with("time.idle="))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[track_caller]
fn assert_positive_control_and_scrub(logged: &str) {
    let driver_lines: Vec<&str> = logged
        .lines()
        .filter(|line| line.split(' ').nth(2) == Some("escher_driver"))
        .collect();
    assert!(!driver_lines.is_empty(), "driver spans emitted under trace");
    for (idx, line) in driver_lines.iter().enumerate() {
        assert!(
            line.contains("span=\"command\"") || line.contains("span=\"tool_call\""),
            "driver line {idx}: ad-hoc log event outside closed spans"
        );
    }

    for required in [
        "verb=\"click\"",
        "verb=\"type\"",
        "verb=\"press\"",
        "verb=\"wheel\"",
        "verb=\"canvas\"",
        "verb=\"screenshot\"",
        "cause=\"render-failed\"",
        "cause=\"malformed\"",
        "span=\"tool_call\"",
    ] {
        assert!(
            driver_lines.iter().any(|l| l.contains(required)),
            "positive control missing expected driver span field: {required}"
        );
    }

    let cleaned = strip_trace_timings(logged);
    for forbidden in [
        "key=",
        "dx=",
        "dy=",
        "settle_ms",
        "paint_ms",
        "readback_ms",
        "virtual_sync_ms",
        "diagnostics",
        "wgpu_core",
        "naga",
        "\x1b",
        "/opt/secret-shader",
        "/usr/lib/libvulkan_radv.so.1",
        "NVIDIA",
        "GeForce",
        "llvmpipe",
        "Mesa",
        "secret-rf-label",
        "secret-osc-title",
        "secret-pw-050",
        "secret-key-050",
        "secret-ta-050",
        "leaked_rf_var",
        "é",
        "€",
        "-999",
        "173, 197, 211",
        "adc5d3",
    ] {
        assert!(
            !cleaned.contains(forbidden),
            "trace output leaked forbidden token: {forbidden:?}"
        );
    }
}

#[test]
#[ignore = "spawned by v050_19_positive_control_dual_build_trace_scrub_across_050_surfaces"]
fn child_v050_trace_scrub_positive() {
    let sink = SinkBuf::default();
    let writer = sink.clone();
    assert_eq!(
        escher_telemetry::init_with_writer(escher_telemetry::service_identity!(), move || {
            writer.clone()
        }),
        Ok(escher_telemetry::InitOutcome::Installed)
    );
    drive_all_050_surfaces_for_trace_scrub();
    let logged = String::from_utf8_lossy(&sink.0.lock().expect("sink lock")).into_owned();
    assert_positive_control_and_scrub(&logged);
}

#[test]
#[ignore = "spawned by v050_19_positive_control_dual_build_trace_scrub_across_050_surfaces"]
fn child_v050_trace_scrub_silent() {
    assert_eq!(
        escher_telemetry::init(escher_telemetry::service_identity!()),
        Ok(escher_telemetry::InitOutcome::Installed)
    );
    drive_all_050_surfaces_for_trace_scrub();
}

#[test]
fn v050_19_positive_control_dual_build_trace_scrub_across_050_surfaces() {
    let exe = std::env::current_exe().expect("test binary path");

    let traced = Command::new(&exe)
        .args([
            "--ignored",
            "--exact",
            "child_v050_trace_scrub_positive",
            "--nocapture",
        ])
        .env("RUST_LOG", "trace")
        .output()
        .expect("positive-control trace child runs");
    assert!(
        traced.status.success(),
        "positive-control trace child failed\nstderr:\n{}",
        String::from_utf8_lossy(&traced.stderr)
    );
    assert!(
        traced.stderr.is_empty(),
        "positive-control child wrote {} bytes to stderr",
        traced.stderr.len()
    );

    let silent = Command::new(&exe)
        .args([
            "--ignored",
            "--exact",
            "child_v050_trace_scrub_silent",
            "--nocapture",
        ])
        .env_remove("RUST_LOG")
        .output()
        .expect("silence-control child runs");
    assert!(
        silent.status.success(),
        "silence-control child failed\nstderr:\n{}",
        String::from_utf8_lossy(&silent.stderr)
    );
    assert!(
        silent.stderr.is_empty(),
        "RUST_LOG-unset child wrote {} bytes to stderr",
        silent.stderr.len()
    );
}
