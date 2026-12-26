//! Every 0.4.5 requirement in reach (`v045-01` through `v045-10`; `v045-11` belongs to
//! capability documentation and `v045-12` belongs to the cold-agent bar and live run) is pinned in
//! [`WITNESSES_045`]. Every row carries at least one witness executed inside
//! `.github/scripts/ci-leg.sh`'s `stand-repeat)` arm alongside its dedicated `Harness` or `Unit`
//! witnesses, and every witness function is verified at compile time to exist verbatim in its
//! source file.
//!
//! This file also checks the `ci-leg.sh` contracts (`stand-repeat` named and `seven_guis` counts
//! and 3 rounds, `a11y` 26 targets including `stand_wgpu_scene`, `coverage` per-crate floors, and
//! `wgpu-ci` Lavapipe witnesses), executes compact in-file `stand-repeat` WGPU checks for
//! `v045-01` through `v045-05` across both layout modes (`incremental = false | true`), and
//! verifies 0.4.0 plus 0.4.5 baseline preservation across all nine prior stand apps, `wgpu-scene`,
//! and the closed 17-verb / 9-cause driver schema. A screen's text is content: this file prints
//! none, and every failure message cites only layout mode, row index, witness index, or app index.

use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use blitz_dom::Document;
use blitz_test_harness::{
    AdapterClass, AdapterPolicy, AdapterSummary, BackendKind, BackendMask, Clock as _,
    DEFAULT_DEVICE_TIMEOUT, HeadlessWgpuContext, HeadlessWgpuError, HeadlessWgpuOptions,
    MAX_OFFSCREEN_DIMENSION, MAX_READBACK_BYTES, OffscreenFormat, OffscreenReadbackError,
    OffscreenRenderTarget, OffscreenTargetOptions, PixelTolerance, Raster, RasterViewportSource,
    RenderPassStats, ViewportStateHandle, WGPU_DIAGNOSTIC_MAX_BYTES, WgpuDiagnostic,
    WgpuViewportOptions, WgpuViewportWidget, compute_offscreen_layout,
    compute_scaled_offscreen_layout, enumerate_headless_adapters, raster_has_non_blank_pixels,
    record_wgpu_diagnostic, verify_bounded_tolerance, verify_pinned_exact, wgpu,
};
use dioxus::prelude::*;
use dioxus_native_dom::{CustomWidgetAttr, DioxusDocument, MASKED_VALUE};
use escher_driver::{CAUSES, Cause, CausedKind, CausedLevel, Outcome, Session, VERBS};
use escher_telemetry::Source;
use seven_guis::stand::{self, LeanTask};

mod session_common;
use session_common::{
    act, actioned, actions, canvas, click, lint, linted, refused_unchanged, screenshot,
    screenshot_of, shot, type_into,
};

/// What a 0.4.5 witness check proves its requirement on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Subject {
    /// The interactive DOM-plus-WGPU stand app (`stand_wgpu_scene`, `stand_keyboard`, `stand_contrast`).
    WgpuStand,
    /// A served `seven_guis` CLI, host, or MCP test run by `stand-repeat`.
    Served,
    /// An in-file or sibling `stand_` fixture run by `stand-repeat`.
    Fixture,
    /// A dedicated `harness_wgpu_*` integration suite run by workspace `test` / `wgpu-ci`.
    Harness,
    /// A crate unit test run by workspace `test`, outside `stand-repeat` by construction.
    Unit,
}

use Subject::{Fixture, Harness, Served, Unit, WgpuStand};

/// One check that witnesses a requirement: its subject, repo-relative test file, and `#[test]` name.
type Witness = (Subject, &'static str, &'static str);

const SWEEP_045: &str = "tests/blitz-tests/tests/stand_requirement_sweep_045.rs";
const CI_LEG: &str = ".github/scripts/ci-leg.sh";
const MAX_ANSWER_BYTES: usize = 1_048_576;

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

/// Every `escher-0.4.5` capability in reach (`v045-01`..`v045-10`), in order, with its pinned
/// witnesses. `v045-11` (capability docs) and `v045-12` (cold-agent bar) stay outside this table.
const WITNESSES_045: [(&str, &[Witness]); 10] = [
    (
        "v045-01",
        &[
            (
                Fixture,
                SWEEP_045,
                "v045_01_adapter_selection_and_readback_preflight_in_stand_repeat",
            ),
            (
                WgpuStand,
                "tests/blitz-tests/tests/stand_wgpu_scene.rs",
                "wgpu_scene_live_wgpu_render_metadata_pixels_or_honest_no_adapter_refusal",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_adapter.rs",
                "empty_backend_mask_returns_host_sterile_no_adapter",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_adapter.rs",
                "headless_adapter_selection_without_display_server_and_zero_stderr",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_readback.rs",
                "preflight_layout_rejects_degenerate_oversized_and_invalid_options",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_readback.rs",
                "headless_offscreen_wgpu_render_and_readback_without_display_server_and_zero_stderr",
            ),
        ],
    ),
    (
        "v045-02",
        &[
            (
                Fixture,
                SWEEP_045,
                "v045_02_viewport_composition_stacking_and_masking_in_both_layout_modes",
            ),
            (
                WgpuStand,
                "tests/blitz-tests/tests/stand_wgpu_scene.rs",
                "wgpu_scene_live_wgpu_render_metadata_pixels_or_honest_no_adapter_refusal",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_composition.rs",
                "content_box_placement_and_driver_shots_match_across_layout_modes",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_composition.rs",
                "dom_overlay_and_open_select_paint_above_wgpu_viewport_and_answer_hits_first",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_composition.rs",
                "password_masking_and_offscreen_and_fonts_unavailable_refusals_hold_with_wgpu_viewport",
            ),
        ],
    ),
    (
        "v045-03",
        &[
            (
                Fixture,
                SWEEP_045,
                "v045_03_structured_wgpu_errors_refuse_cleanly_and_scrub_caused",
            ),
            (
                WgpuStand,
                "tests/blitz-tests/tests/stand_wgpu_scene.rs",
                "wgpu_scene_live_wgpu_render_metadata_pixels_or_honest_no_adapter_refusal",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_errors.rs",
                "wgpu_failures_surface_cleanly_without_silent_black_frames",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_errors.rs",
                "wgpu_render_failed_and_caused_match_across_cli_unix_socket_mcp_and_replay",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_errors.rs",
                "wgpu_zero_driver_logs_empty_default_stderr_and_dual_build_trace_scrub",
            ),
        ],
    ),
    (
        "v045-04",
        &[
            (
                Fixture,
                SWEEP_045,
                "v045_04_deterministic_pixel_verification_bounds_and_pixel_free_debug",
            ),
            (
                WgpuStand,
                "tests/blitz-tests/tests/stand_wgpu_scene.rs",
                "wgpu_scene_live_wgpu_render_metadata_pixels_or_honest_no_adapter_refusal",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_determinism.rs",
                "repeated_wgpu_renders_match_across_layout_modes_and_virtual_clock",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_determinism.rs",
                "pinned_exact_vs_bounded_tolerance_modes_and_regressions",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_determinism.rs",
                "extreme_dimensions_and_dpr_reject_safely_with_zero_allocations",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_determinism.rs",
                "pixel_free_debug_logs_kept_checks_replay_and_dual_build_trace_scrub",
            ),
        ],
    ),
    (
        "v045-05",
        &[
            (
                Fixture,
                SWEEP_045,
                "v045_05_read_only_host_sterile_wgpu_metadata_across_layout_modes",
            ),
            (
                WgpuStand,
                "tests/blitz-tests/tests/stand_wgpu_scene.rs",
                "wgpu_scene_live_wgpu_render_metadata_pixels_or_honest_no_adapter_refusal",
            ),
            (
                Served,
                "examples/seven_guis/tests/cli_commands.rs",
                "wgpu_scene_runs_through_the_binary",
            ),
            (
                Served,
                "examples/seven_guis/tests/mcp_server.rs",
                "the_mcp_role_drives_wgpu_scene",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_metadata.rs",
                "wgpu_viewport_metadata_read_only_across_carriers_and_modes",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_metadata.rs",
                "mcp_carrier_and_tracing_spans_hold_with_zero_driver_logs",
            ),
        ],
    ),
    (
        "v045-06",
        &[
            (
                WgpuStand,
                "tests/blitz-tests/tests/stand_wgpu_scene.rs",
                "wgpu_scene_boots_keyed_lint_clean_with_three_virtual_nodes_and_graph_writers",
            ),
            (
                WgpuStand,
                "tests/blitz-tests/tests/stand_wgpu_scene.rs",
                "wgpu_scene_pointer_click_drag_pan_zoom_wheel_and_palette_update_state",
            ),
            (
                WgpuStand,
                "tests/blitz-tests/tests/stand_wgpu_scene.rs",
                "wgpu_scene_keyboard_controls_and_tab_focus_agreement",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_interaction.rs",
                "wgpu_virtual_nodes_a11y_focus_snapshot_diff_across_modes",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_interaction.rs",
                "wgpu_click_dblclick_drag_and_refusals_across_modes",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_interaction.rs",
                "wgpu_pan_zoom_css_transforms_and_camera_wheel_across_modes",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_interaction.rs",
                "wgpu_keyboard_tab_passthrough_and_activation_across_modes",
            ),
        ],
    ),
    (
        "v045-07",
        &[
            (
                WgpuStand,
                "tests/blitz-tests/tests/stand_wgpu_scene.rs",
                "wgpu_scene_recording_and_handler_coverage_replay",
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
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_recording.rs",
                "wgpu_recorded_session_keeps_owner_only_bounded_sterile_checks_and_replays",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_recording.rs",
                "wgpu_cross_os_portable_check_excludes_non_portable_fields_and_replays",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_recording.rs",
                "off_unix_wgpu_recording_is_refused_as_unsupported",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_recording.rs",
                "wgpu_dual_build_trace_stderr_scrub_and_zero_wgpu_needles",
            ),
            (
                Unit,
                "packages/escher-telemetry/src/format.rs",
                "wgpu_and_naga_spans_write_no_byte_alongside_escher_and_engine_allowlist",
            ),
        ],
    ),
    (
        "v045-08",
        &[
            (
                WgpuStand,
                "tests/blitz-tests/tests/stand_wgpu_scene.rs",
                "wgpu_scene_boots_keyed_lint_clean_with_three_virtual_nodes_and_graph_writers",
            ),
            (
                WgpuStand,
                "tests/blitz-tests/tests/stand_wgpu_scene.rs",
                "wgpu_scene_pointer_click_drag_pan_zoom_wheel_and_palette_update_state",
            ),
            (
                WgpuStand,
                "tests/blitz-tests/tests/stand_wgpu_scene.rs",
                "wgpu_scene_keyboard_controls_and_tab_focus_agreement",
            ),
            (
                WgpuStand,
                "tests/blitz-tests/tests/stand_wgpu_scene.rs",
                "wgpu_scene_unix_socket_round_trip",
            ),
            (
                WgpuStand,
                "tests/blitz-tests/tests/stand_wgpu_scene.rs",
                "wgpu_scene_recording_and_handler_coverage_replay",
            ),
            (
                Served,
                "examples/seven_guis/tests/cli_commands.rs",
                "wgpu_scene_runs_through_the_binary",
            ),
            (
                Served,
                "examples/seven_guis/tests/mcp_server.rs",
                "the_mcp_role_drives_wgpu_scene",
            ),
            (
                Unit,
                "examples/seven_guis/src/stand.rs",
                "wgpu_scene_boots_in_the_shell",
            ),
        ],
    ),
    (
        "v045-09",
        &[
            (
                WgpuStand,
                "tests/blitz-tests/tests/stand_keyboard.rs",
                "wgpu_scene_walks_its_stated_sequence_and_buttons_activate",
            ),
            (
                WgpuStand,
                "tests/blitz-tests/tests/stand_contrast.rs",
                "wgpu_scene_meets_its_ratios",
            ),
            (
                WgpuStand,
                "tests/blitz-tests/tests/stand_wgpu_scene.rs",
                "wgpu_scene_controls_and_virtual_nodes_carry_names_and_roles",
            ),
        ],
    ),
    (
        "v045-10",
        &[
            (
                Fixture,
                SWEEP_045,
                "every_0_4_5_requirement_names_its_witness_inside_stand_repeat",
            ),
            (
                WgpuStand,
                SWEEP_045,
                "baseline_0_4_0_and_0_4_5_stand_apps_and_17_verbs_hold_in_both_layout_modes",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/stand_requirement_sweep_040.rs",
                "every_0_4_0_requirement_names_its_witness_inside_stand_repeat",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/stand_requirement_sweep_040.rs",
                "stand_layout_holds_on_0_4_0_apps_in_both_layout_modes",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_cross_os.rs",
                "forced_unavailable_backend_and_wgpu_scene_refuse_honestly_without_panic",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_cross_os.rs",
                "available_host_adapter_renders_deterministic_offscreen_frame_and_wgpu_scene",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_cross_os.rs",
                "ci_provisioned_wgpu_adapter_renders_without_silent_skip",
            ),
            (
                Harness,
                "tests/blitz-tests/tests/harness_wgpu_cross_os.rs",
                "ci_linux_software_adapter_lavapipe_strict",
            ),
        ],
    ),
];

/// The text of a witness file, read at compile time: `None` for a file this check does not carry.
fn source(file: &str) -> Option<&'static str> {
    Some(match file {
        SWEEP_045 => include_str!("stand_requirement_sweep_045.rs"),
        "tests/blitz-tests/tests/stand_requirement_sweep_040.rs" => {
            include_str!("stand_requirement_sweep_040.rs")
        }
        "tests/blitz-tests/tests/stand_wgpu_scene.rs" => include_str!("stand_wgpu_scene.rs"),
        "tests/blitz-tests/tests/stand_keyboard.rs" => include_str!("stand_keyboard.rs"),
        "tests/blitz-tests/tests/stand_contrast.rs" => include_str!("stand_contrast.rs"),
        "tests/blitz-tests/tests/harness_wgpu_adapter.rs" => {
            include_str!("harness_wgpu_adapter.rs")
        }
        "tests/blitz-tests/tests/harness_wgpu_readback.rs" => {
            include_str!("harness_wgpu_readback.rs")
        }
        "tests/blitz-tests/tests/harness_wgpu_composition.rs" => {
            include_str!("harness_wgpu_composition.rs")
        }
        "tests/blitz-tests/tests/harness_wgpu_errors.rs" => include_str!("harness_wgpu_errors.rs"),
        "tests/blitz-tests/tests/harness_wgpu_determinism.rs" => {
            include_str!("harness_wgpu_determinism.rs")
        }
        "tests/blitz-tests/tests/harness_wgpu_metadata.rs" => {
            include_str!("harness_wgpu_metadata.rs")
        }
        "tests/blitz-tests/tests/harness_wgpu_interaction.rs" => {
            include_str!("harness_wgpu_interaction.rs")
        }
        "tests/blitz-tests/tests/harness_wgpu_recording.rs" => {
            include_str!("harness_wgpu_recording.rs")
        }
        "tests/blitz-tests/tests/harness_wgpu_cross_os.rs" => {
            include_str!("harness_wgpu_cross_os.rs")
        }
        "examples/seven_guis/tests/cli_commands.rs" => {
            include_str!("../../../examples/seven_guis/tests/cli_commands.rs")
        }
        "examples/seven_guis/tests/mcp_server.rs" => {
            include_str!("../../../examples/seven_guis/tests/mcp_server.rs")
        }
        "examples/seven_guis/tests/host_log.rs" => {
            include_str!("../../../examples/seven_guis/tests/host_log.rs")
        }
        "examples/seven_guis/tests/mcp_log.rs" => {
            include_str!("../../../examples/seven_guis/tests/mcp_log.rs")
        }
        "examples/seven_guis/src/stand.rs" => {
            include_str!("../../../examples/seven_guis/src/stand.rs")
        }
        "packages/escher-telemetry/src/format.rs" => {
            include_str!("../../../packages/escher-telemetry/src/format.rs")
        }
        CI_LEG => include_str!("../../../.github/scripts/ci-leg.sh"),
        _ => return None,
    })
}

/// Extract a named `case` arm from `.github/scripts/ci-leg.sh` (from its opening header to `;;`).
#[track_caller]
fn leg_arm(header: &str) -> &'static str {
    let Some(leg) = source(CI_LEG) else {
        panic!("leg script is carried");
    };
    let mut start = None;
    let mut offset = 0;
    for line in leg.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed == header || trimmed.starts_with(header) {
            start = Some(offset);
            break;
        }
        offset += line.len();
    }
    let Some(start) = start else {
        panic!("leg script opens requested arm");
    };
    let Some(length) = leg[start..].find(";;") else {
        panic!("leg script closes requested arm");
    };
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
    let Some(line) = arm.lines().find(|line| line.contains("-p seven_guis")) else {
        panic!("stand-repeat arm runs seven_guis targets");
    };
    line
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

#[test]
fn every_0_4_5_requirement_names_its_witness_inside_stand_repeat() {
    let requirements: Vec<String> = (1..=10).map(|n| format!("v045-{n:02}")).collect();
    assert_eq!(
        WITNESSES_045.len(),
        10,
        "witness table covers ten 0.4.5 requirements"
    );
    assert!(
        WITNESSES_045
            .iter()
            .map(|(req, _)| *req)
            .eq(requirements.iter().map(String::as_str)),
        "rows name 0.4.5 requirements in order"
    );

    let stand_arm = leg_arm("stand-repeat)");
    assert!(
        stand_arm.contains("tests/blitz-tests/tests/stand_*.rs"),
        "stand-repeat selects every stand_ file"
    );
    assert!(
        stand_arm.contains("for round in 1 2 3;")
            && stand_arm.contains("stand-repeat: 3 of 3 rounds green"),
        "stand-repeat enforces 3 rounds"
    );
    for (index, name) in STAND_REPEAT_NAMED.iter().enumerate() {
        assert!(
            runs_test(stand_arm, name),
            "named target {index}: stand-repeat runs it"
        );
    }
    let sg_line = seven_guis_line(stand_arm);
    for (index, name) in STAND_REPEAT_SEVEN_GUIS.iter().enumerate() {
        assert!(
            runs_test(sg_line, name),
            "seven_guis target {index}: stand-repeat runs it"
        );
    }
    assert_eq!(
        test_flag_count(sg_line),
        STAND_REPEAT_SEVEN_GUIS.len(),
        "stand-repeat seven_guis target count stays at 8"
    );
    let total_stand_test_flags = test_flag_count(stand_arm);
    // 1 `--test` in the `stand_*.rs` loop + 17 explicit named targets + 8 seven_guis targets = 26.
    assert_eq!(
        total_stand_test_flags,
        1 + STAND_REPEAT_NAMED.len() + STAND_REPEAT_SEVEN_GUIS.len(),
        "stand-repeat explicit named target count stays at 17"
    );

    let a11y_arm = leg_arm("a11y)");
    assert_eq!(
        test_flag_count(a11y_arm),
        31,
        "a11y leg target count stays at 31"
    );
    assert!(
        runs_test(a11y_arm, "stand_wgpu_scene"),
        "a11y leg includes stand_wgpu_scene"
    );

    let coverage_arm = leg_arm("coverage)");
    for (index, floor) in [
        "packages/escher-driver=97",
        "packages/dioxus-native-dom=83",
        "packages/blitz-test-harness=90",
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            coverage_arm.contains(floor),
            "coverage floor {index}: preserved in leg script"
        );
    }

    let wgpu_ci_arm = leg_arm("wgpu-ci)");
    assert!(
        runs_test(wgpu_ci_arm, "harness_wgpu_cross_os")
            && wgpu_ci_arm.contains("ci_provisioned_wgpu_adapter_renders_without_silent_skip")
            && wgpu_ci_arm.contains("ci_linux_software_adapter_lavapipe_strict"),
        "wgpu-ci leg preserves Lavapipe strict witnesses"
    );

    for (row, (_, witnesses)) in WITNESSES_045.iter().enumerate() {
        assert!(
            witnesses
                .iter()
                .any(|(subject, _, _)| matches!(subject, WgpuStand | Served | Fixture)),
            "row {row}: carries at least one stand-repeat witness"
        );
        for (index, &(subject, file, test)) in witnesses.iter().enumerate() {
            let Some(text) = source(file) else {
                panic!("row {row}, witness {index}: file is carried");
            };
            assert!(
                text.contains(&format!("fn {test}(")),
                "row {row}, witness {index}: test exists verbatim in its file"
            );
            if !matches!(subject, Harness | Unit) {
                assert!(
                    inside_stand_repeat(file),
                    "row {row}, witness {index}: target runs inside stand-repeat"
                );
            }
        }
    }
}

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

#[track_caller]
fn decode_png_to_raster(png_bytes: &[u8], mode: &str) -> Raster {
    let decoder = png::Decoder::new(Cursor::new(png_bytes));
    let mut reader = decoder
        .read_info()
        .unwrap_or_else(|_| panic!("{mode}: PNG info decodes"));
    let buf_size = reader
        .output_buffer_size()
        .unwrap_or_else(|| panic!("{mode}: PNG buffer size bounded"));
    let mut rgba = vec![0u8; buf_size];
    let info = reader
        .next_frame(&mut rgba)
        .unwrap_or_else(|_| panic!("{mode}: PNG frame decodes"));
    assert!(
        info.color_type == png::ColorType::Rgba && info.bit_depth == png::BitDepth::Eight,
        "{mode}: PNG uses 8-bit RGBA"
    );
    rgba.truncate(info.buffer_size());
    Raster {
        width: info.width,
        height: info.height,
        rgba,
    }
}

#[test]
fn v045_01_adapter_selection_and_readback_preflight_in_stand_repeat() {
    let empty_list = enumerate_headless_adapters(BackendMask::EMPTY, DEFAULT_DEVICE_TIMEOUT)
        .unwrap_or_else(|_| panic!("row 0: empty backend mask enumeration succeeds"));
    assert!(
        empty_list.is_empty(),
        "row 0: empty backend mask yields zero candidates"
    );

    let no_adapter = HeadlessWgpuContext::select(HeadlessWgpuOptions {
        backends: BackendMask::EMPTY,
        ..Default::default()
    })
    .err()
    .unwrap_or_else(|| panic!("row 0: empty backend mask refuses selection"));
    assert_eq!(
        no_adapter,
        HeadlessWgpuError::NoAdapter,
        "row 0: empty backend mask returns NoAdapter"
    );
    let meaning = no_adapter.meaning();
    let remedy = no_adapter.remedy();
    let display = no_adapter.to_string();
    assert!(
        !meaning.is_empty()
            && !remedy.is_empty()
            && meaning != remedy
            && display.contains(meaning)
            && display.contains(remedy)
            && !display.contains('/')
            && !display.contains('\\'),
        "row 0: NoAdapter error is host-sterile"
    );

    let opts = OffscreenTargetOptions::default();
    for (index, (w, h, expected)) in [
        (0, 16, OffscreenReadbackError::EmptyDimensions),
        (16, 0, OffscreenReadbackError::EmptyDimensions),
        (
            MAX_OFFSCREEN_DIMENSION + 1,
            16,
            OffscreenReadbackError::DimensionsTooLarge,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let err = compute_offscreen_layout(w, h, &opts, 4096, MAX_READBACK_BYTES)
            .err()
            .unwrap_or_else(|| panic!("row 0, case {index}: preflight rejects invalid dimensions"));
        assert_eq!(
            err, expected,
            "row 0, case {index}: preflight returns expected error"
        );
        let text = err.to_string();
        assert!(
            !err.meaning().is_empty()
                && !err.remedy().is_empty()
                && !text.contains('/')
                && !text.contains('\\'),
            "row 0, case {index}: readback preflight error is host-sterile"
        );
    }

    let adapters = enumerate_headless_adapters(BackendMask::PRIMARY, DEFAULT_DEVICE_TIMEOUT)
        .unwrap_or_else(|_| panic!("row 0: primary backend enumeration succeeds"));
    if !adapters.is_empty() {
        let ctx = HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy: AdapterPolicy::PreferSoftware,
            ..Default::default()
        })
        .unwrap_or_else(|_| panic!("row 0: live adapter context selects"));
        let target = OffscreenRenderTarget::new(&ctx, 16, 12, OffscreenTargetOptions::default())
            .unwrap_or_else(|_| panic!("row 0: offscreen render target allocates"));
        let raster = target
            .clear_and_readback(
                &ctx,
                wgpu::Color {
                    r: 0.25,
                    g: 0.5,
                    b: 0.75,
                    a: 1.0,
                },
            )
            .unwrap_or_else(|_| panic!("row 0: clear_and_readback succeeds"));
        assert!(
            raster.width == 16
                && raster.height == 12
                && raster.rgba.len() == (16 * 12 * 4)
                && raster_has_non_blank_pixels(&raster),
            "row 0: live offscreen readback returns non-blank RGBA8 pixels"
        );
    } else {
        for incremental in [false, true] {
            let mode = format!("incremental={incremental}");
            let mut session = Session::start("wgpu-scene", || {
                stand::boot_wgpu_scene(stand::options(incremental))
            })
            .unwrap_or_else(|_| panic!("{mode}: wgpu-scene boots"));
            for (index, call) in [
                screenshot(),
                screenshot_of("ws-viewport"),
                canvas("ws-viewport"),
            ]
            .into_iter()
            .enumerate()
            {
                let (cause, unchanged) = refused_unchanged(&mut session, &call);
                assert!(
                    cause == Some(Cause::RenderFailed) && unchanged,
                    "{mode}, call {index}: adapter-less refusal returns RenderFailed unchanged"
                );
            }
        }
    }
}

#[derive(Props, Clone)]
struct CompositionProps {
    overlay_clicks: Arc<AtomicU64>,
}

impl PartialEq for CompositionProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.overlay_clicks, &other.overlay_clicks)
    }
}

fn composition_page(props: CompositionProps) -> Element {
    let clicks = Arc::clone(&props.overlay_clicks);
    let vp_attr = use_hook(|| {
        let source =
            RasterViewportSource::new(|w, h, _, _| Ok(solid_raster(w, h, [32, 160, 210, 255])));
        CustomWidgetAttr::new(WgpuViewportWidget::new(
            source,
            WgpuViewportOptions::default(),
        ))
    });
    let singular_attr = use_hook(|| {
        let source =
            RasterViewportSource::new(|w, h, _, _| Ok(solid_raster(w, h, [210, 60, 40, 255])));
        CustomWidgetAttr::new(WgpuViewportWidget::new(
            source,
            WgpuViewportOptions::default(),
        ))
    });
    rsx! {
        div {
            id: "v045-comp-root",
            style: "position: fixed; left: 0; top: 0; width: 800px; height: 600px;",
            object {
                id: "v045-vp",
                style: "position: absolute; left: 20px; top: 20px; display: block; width: 160px; height: 100px; z-index: 1;",
                "data": vp_attr,
            }
            button {
                id: "v045-overlay",
                style: "position: absolute; left: 100px; top: 40px; width: 70px; height: 40px; z-index: 10;",
                onclick: move |_| {
                    clicks.fetch_add(1, Ordering::SeqCst);
                },
                "Overlay"
            }
            input {
                id: "v045-secret",
                r#type: "password",
                aria_label: "Secret",
                style: "position: absolute; left: 20px; top: 150px; width: 160px; height: 28px;",
            }
            object {
                id: "v045-singular",
                style: "position: absolute; left: 220px; top: 20px; display: block; width: 80px; height: 60px; transform: scale(0);",
                "data": singular_attr,
            }
        }
    }
}

#[test]
fn v045_02_viewport_composition_stacking_and_masking_in_both_layout_modes() {
    const SENTINEL: &str = "Sweep-Secret-045-qZ7";
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let clicks = Arc::new(AtomicU64::new(0));
        let clicks_boot = Arc::clone(&clicks);
        let mut session = Session::start("v045-comp", move || {
            stand::boot_alone(
                composition_page,
                move || CompositionProps {
                    overlay_clicks: Arc::clone(&clicks_boot),
                },
                stand::options(incremental),
            )
        })
        .unwrap_or_else(|_| panic!("{mode}: composition fixture boots"));

        let full = shot(&mut session, &screenshot())
            .unwrap_or_else(|| panic!("{mode}: full screenshot succeeds"));
        assert!(
            full.width == stand::VIEWPORT_WIDTH
                && full.height == stand::VIEWPORT_HEIGHT
                && full.png.starts_with(b"\x89PNG\r\n\x1a\n"),
            "{mode}: full screenshot is 800x600 PNG"
        );
        let full_raster = decode_png_to_raster(&full.png, &mode);
        assert!(
            raster_has_non_blank_pixels(&full_raster),
            "{mode}: full screenshot carries non-blank pixels"
        );

        let elem = shot(&mut session, &screenshot_of("v045-vp"))
            .unwrap_or_else(|| panic!("{mode}: element screenshot succeeds"));
        assert!(
            elem.width == 160 && elem.height == 100 && elem.png.starts_with(b"\x89PNG\r\n\x1a\n"),
            "{mode}: element screenshot matches viewport box"
        );
        let elem_raster = decode_png_to_raster(&elem.png, &mode);
        assert!(
            raster_has_non_blank_pixels(&elem_raster),
            "{mode}: element screenshot carries non-blank pixels"
        );

        let acted = act(&mut session, &click("v045-overlay"))
            .unwrap_or_else(|| panic!("{mode}: overlay click succeeds"));
        assert!(
            acted.settled && clicks.load(Ordering::SeqCst) == 1,
            "{mode}: DOM overlay answers click above viewport"
        );

        let typed = act(&mut session, &type_into("v045-secret", SENTINEL))
            .unwrap_or_else(|| panic!("{mode}: typing into password input succeeds"));
        assert!(typed.settled, "{mode}: password typing settles");

        let snap = session.harness().doc.snapshot();
        let secret_node = snap
            .get("v045-secret")
            .unwrap_or_else(|| panic!("{mode}: password input present in snapshot"));
        assert!(
            secret_node.state.value.as_deref() == Some(MASKED_VALUE),
            "{mode}: password input reads masked value in snapshot"
        );
        let snap_text = snap.to_text();
        assert!(
            !snap_text.contains(SENTINEL),
            "{mode}: snapshot text holds no secret sentinel"
        );
        let canvas_json = session
            .run(&canvas("v045-vp"))
            .unwrap_or_else(|_| panic!("{mode}: canvas succeeds"))
            .to_json();
        assert!(
            !canvas_json.contains(SENTINEL),
            "{mode}: canvas JSON holds no secret sentinel"
        );

        let (cause, unchanged) = refused_unchanged(&mut session, &screenshot_of("v045-singular"));
        assert!(
            cause == Some(Cause::OffScreen) && unchanged,
            "{mode}: scale(0) target refuses OffScreen unchanged"
        );
    }
}

fn failing_error_page() -> Element {
    let vp_attr = use_hook(|| {
        let widget =
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |_, _, _, _| {
                Err(OffscreenReadbackError::GpuInternalError)
            });
        CustomWidgetAttr::new(widget)
    });
    let mut count = use_signal(|| 0u32);
    rsx! {
        div {
            id: "v045-err-root",
            style: "position: fixed; left: 0; top: 0; width: 800px; height: 600px;",
            button {
                id: "v045-err-trigger",
                style: "position: absolute; left: 10px; top: 10px; width: 120px; height: 32px;",
                onclick: move |_| {
                    count += 1;
                    record_wgpu_diagnostic(WgpuDiagnostic::from_validation_text(
                        "In Device::create_shader_module with label 'secret-shader-lbl' at \
                         /home/alice/dev/app.rs:42:9 using /usr/lib/libvulkan_mesa.so.1 \
                         Id(7, 2) VkShaderModule(0xdeadbeef)\n\
                         3 | @fragment fn fs_secret() { let leaked_wgsl = 1; }\n\
                         Reason: WGSL type mismatch",
                    ));
                },
                "Trigger {count}"
            }
            object {
                id: "v045-err-vp",
                style: "position: absolute; left: 20px; top: 60px; display: block; width: 80px; height: 60px;",
                "data": vp_attr,
            }
        }
    }
}

#[test]
fn v045_03_structured_wgpu_errors_refuse_cleanly_and_scrub_caused() {
    const FORBIDDEN: [&str; 10] = [
        "/home/alice",
        "/usr/lib",
        "libvulkan_mesa",
        "secret-shader-lbl",
        "Id(7",
        "VkShaderModule",
        "0xdeadbeef",
        "@fragment",
        "fs_secret",
        "leaked_wgsl",
    ];

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = Session::start("v045-err", move || {
            stand::boot_alone(failing_error_page, || (), stand::options(incremental))
        })
        .unwrap_or_else(|_| panic!("{mode}: failing error fixture boots"));

        for (index, call) in [
            screenshot(),
            screenshot_of("v045-err-vp"),
            canvas("v045-err-vp"),
        ]
        .into_iter()
        .enumerate()
        {
            let (cause, unchanged) = refused_unchanged(&mut session, &call);
            assert!(
                cause == Some(Cause::RenderFailed) && unchanged,
                "{mode}, call {index}: fatal WGPU error refuses RenderFailed unchanged"
            );
        }

        let outcome = session
            .run(&click("v045-err-trigger"))
            .unwrap_or_else(|_| panic!("{mode}: diagnostic trigger click succeeds"));
        let Outcome::Acted {
            settled,
            caused,
            caused_past,
            ..
        } = outcome
        else {
            panic!("{mode}: trigger click returns Acted outcome");
        };
        assert!(
            settled && caused.len() == 1 && caused_past.is_empty(),
            "{mode}: trigger produces one scrubbed caused item"
        );
        let item = &caused[0];
        assert!(
            item.kind == CausedKind::Log
                && item.level == CausedLevel::Error
                && item.source == Some(Source::Engine)
                && item.target.as_deref() == Some("wgpu")
                && item.file.is_none()
                && item.line.is_none()
                && !item.message.text.is_empty()
                && item.message.text.len() <= WGPU_DIAGNOSTIC_MAX_BYTES,
            "{mode}: caused item matches closed WGPU diagnostic schema"
        );
        for (token_idx, token) in FORBIDDEN.into_iter().enumerate() {
            assert!(
                !item.message.text.contains(token),
                "{mode}, token {token_idx}: scrubbed diagnostic omits forbidden token"
            );
        }
    }
}

const PIXEL_SENTINEL: [u8; 4] = [173, 211, 241, 255];

fn deterministic_viewport_page() -> Element {
    let vp_attr = use_hook(|| {
        let source = RasterViewportSource::new(|w, h, _, _| Ok(solid_raster(w, h, PIXEL_SENTINEL)));
        CustomWidgetAttr::new(WgpuViewportWidget::new(
            source,
            WgpuViewportOptions::default(),
        ))
    });
    rsx! {
        div {
            id: "v045-det-root",
            style: "position: fixed; left: 0; top: 0; width: 800px; height: 600px;",
            object {
                id: "v045-det-vp",
                style: "position: absolute; left: 24px; top: 24px; display: block; width: 96px; height: 64px;",
                "data": vp_attr,
            }
        }
    }
}

#[test]
fn v045_04_deterministic_pixel_verification_bounds_and_pixel_free_debug() {
    let opts = OffscreenTargetOptions::default();
    for (index, (w, h, dpr, expected)) in [
        (0.0, 64.0, 1.0, OffscreenReadbackError::EmptyDimensions),
        (64.0, 64.0, f64::NAN, OffscreenReadbackError::InvalidConfig),
        (
            2000.0,
            1000.0,
            4.0,
            OffscreenReadbackError::DimensionsTooLarge,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let err = compute_scaled_offscreen_layout(
            w,
            h,
            dpr,
            &opts,
            MAX_OFFSCREEN_DIMENSION,
            MAX_READBACK_BYTES,
        )
        .err()
        .unwrap_or_else(|| panic!("row 3, case {index}: extreme scaled layout fails preflight"));
        assert_eq!(
            err, expected,
            "row 3, case {index}: scaled preflight returns expected error"
        );
    }

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = Session::start("v045-det", move || {
            stand::boot_alone(
                deterministic_viewport_page,
                || (),
                stand::options(incremental),
            )
        })
        .unwrap_or_else(|_| panic!("{mode}: determinism fixture boots"));

        let s1 = shot(&mut session, &screenshot_of("v045-det-vp"))
            .unwrap_or_else(|| panic!("{mode}: first viewport shot succeeds"));
        let s2 = shot(&mut session, &screenshot_of("v045-det-vp"))
            .unwrap_or_else(|| panic!("{mode}: second viewport shot succeeds"));
        let r1 = decode_png_to_raster(&s1.png, &mode);
        let r2 = decode_png_to_raster(&s2.png, &mode);
        assert!(
            r1.width == 96 && r1.height == 64,
            "{mode}: viewport raster matches expected size"
        );

        let exact = verify_pinned_exact(&r1, &r2, None)
            .unwrap_or_else(|_| panic!("{mode}: pinned exact verification runs"));
        assert!(
            exact.passed
                && exact.metrics.max_channel_diff == 0
                && exact.metrics.mismatched_pixels == 0
                && exact.metrics.rmse == 0.0,
            "{mode}: repeated renders with no advance match exactly"
        );

        let mut one_lsb = r1.clone();
        one_lsb.rgba[0] = one_lsb.rgba[0].saturating_add(1);
        let exact_mismatch = verify_pinned_exact(&r1, &one_lsb, None)
            .unwrap_or_else(|_| panic!("{mode}: 1-LSB exact check runs"));
        assert!(
            !exact_mismatch.passed && exact_mismatch.metrics.max_channel_diff == 1,
            "{mode}: 1-LSB drift fails pinned exact"
        );
        let bounded_ok =
            verify_bounded_tolerance(&r1, &one_lsb, PixelTolerance::cross_adapter_default(), None)
                .unwrap_or_else(|_| panic!("{mode}: bounded tolerance check runs"));
        assert!(
            bounded_ok.passed,
            "{mode}: 1-LSB drift passes bounded cross-adapter tolerance"
        );

        let drifted = solid_raster(r1.width, r1.height, [20, 40, 60, 255]);
        let bounded_fail =
            verify_bounded_tolerance(&r1, &drifted, PixelTolerance::cross_adapter_default(), None)
                .unwrap_or_else(|_| panic!("{mode}: out-of-tolerance check runs"));
        assert!(
            !bounded_fail.passed,
            "{mode}: large pixel drift fails bounded tolerance"
        );

        let sentinel_raster = solid_raster(4, 4, PIXEL_SENTINEL);
        let sentinel_report = verify_pinned_exact(&sentinel_raster, &sentinel_raster, None)
            .unwrap_or_else(|_| panic!("{mode}: sentinel verification runs"));
        for (fmt_idx, text) in [
            format!("{sentinel_raster:?}"),
            format!("{sentinel_report:?}"),
            format!("{sentinel_report}"),
            format!("{bounded_ok:?}"),
            format!("{bounded_ok}"),
        ]
        .into_iter()
        .enumerate()
        {
            for (ch_idx, needle) in ["173", "211", "241"].into_iter().enumerate() {
                assert!(
                    !text.contains(needle),
                    "{mode}, format {fmt_idx}, channel {ch_idx}: formatted output stays pixel-free"
                );
            }
        }
    }
}

type StateSlot = Arc<Mutex<Option<ViewportStateHandle>>>;

#[derive(Props, Clone)]
struct MetadataProps {
    slot: StateSlot,
}

impl PartialEq for MetadataProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.slot, &other.slot)
    }
}

fn metadata_viewport_page(props: MetadataProps) -> Element {
    let slot = Arc::clone(&props.slot);
    let vp_attr = use_hook(move || {
        let source =
            RasterViewportSource::new(|w, h, _, _| Ok(solid_raster(w, h, [40, 140, 220, 255])))
                .with_adapter_summary(AdapterSummary {
                    class: AdapterClass::Software,
                    backend: BackendKind::Vulkan,
                })
                .with_pass_stats(RenderPassStats::new(2, 5));
        let widget = WgpuViewportWidget::new(source, WgpuViewportOptions::default());
        *slot
            .lock()
            .unwrap_or_else(|_| panic!("row 4: state slot lock acquired")) =
            Some(widget.state_handle());
        CustomWidgetAttr::new(widget)
    });
    rsx! {
        div {
            id: "v045-meta-root",
            style: "position: fixed; left: 0; top: 0; width: 800px; height: 600px;",
            button {
                id: "v045-meta-btn",
                style: "position: absolute; left: 10px; top: 10px; width: 90px; height: 30px;",
                "Ready"
            }
            object {
                id: "v045-meta-vp",
                style: "position: absolute; left: 10px; top: 50px; display: block; width: 120px; height: 80px;",
                "data": vp_attr,
            }
        }
    }
}

#[test]
fn v045_05_read_only_host_sterile_wgpu_metadata_across_layout_modes() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let slot: StateSlot = Arc::new(Mutex::new(None));
        let slot_boot = Arc::clone(&slot);
        let mut session = Session::start("v045-meta", move || {
            stand::boot_alone(
                metadata_viewport_page,
                move || MetadataProps {
                    slot: Arc::clone(&slot_boot),
                },
                stand::options(incremental),
            )
        })
        .unwrap_or_else(|_| panic!("{mode}: metadata fixture boots"));

        let handle = slot
            .lock()
            .unwrap_or_else(|_| panic!("{mode}: state slot lock acquired"))
            .clone()
            .unwrap_or_else(|| panic!("{mode}: viewport state handle recorded"));

        let before_snap = session.harness().doc.snapshot();
        let before_dom_focus = session.harness().base().get_focussed_node_id();
        let before_a11y = session.harness().doc.accessibility_tree();
        let before_clock = session.harness().clock().now();
        let before_state = handle.get();

        let json_1 = session
            .run(&canvas("v045-meta-vp"))
            .unwrap_or_else(|_| panic!("{mode}: first canvas read succeeds"))
            .to_json();
        let json_2 = session
            .run(&canvas("v045-meta-vp"))
            .unwrap_or_else(|_| panic!("{mode}: second canvas read succeeds"))
            .to_json();

        assert!(
            json_1 == json_2
                && !json_1.is_empty()
                && !json_1.contains('\n')
                && !json_1.contains('\u{1b}')
                && json_1.len() <= MAX_ANSWER_BYTES,
            "{mode}: canvas returns bounded single-line uncoloured repeatable JSON"
        );
        for (field_idx, needle) in [
            r#""wgpu":{"#,
            r#""adapter":"software""#,
            r#""backend":"vulkan""#,
            r#""width":120"#,
            r#""height":80"#,
            r#""frames":0"#,
            r#""passes":2"#,
            r#""draws":5"#,
            r#""non_blank":true"#,
        ]
        .into_iter()
        .enumerate()
        {
            assert!(
                json_1.contains(needle),
                "{mode}, field {field_idx}: canvas JSON carries expected closed wgpu metadata"
            );
        }

        let reading = session
            .canvas("v045-meta-vp")
            .unwrap_or_else(|_| panic!("{mode}: typed canvas reading succeeds"));
        let meta = reading
            .wgpu
            .unwrap_or_else(|| panic!("{mode}: typed reading carries wgpu metadata"));
        assert!(
            meta.adapter == AdapterClass::Software
                && meta.backend == BackendKind::Vulkan
                && meta.format == OffscreenFormat::Rgba8Unorm
                && meta.width == 120
                && meta.height == 80
                && meta.frames == 0
                && meta.passes == 2
                && meta.draws == 5
                && meta.non_blank,
            "{mode}: typed wgpu metadata matches closed contract"
        );

        let after_snap = session.harness().doc.snapshot();
        let after_a11y = session.harness().doc.accessibility_tree();
        assert!(
            after_snap == before_snap
                && session.harness().base().get_focussed_node_id() == before_dom_focus
                && after_a11y.focus == before_a11y.focus
                && after_a11y.nodes.len() == before_a11y.nodes.len()
                && session.harness().clock().now() == before_clock
                && handle.get() == before_state,
            "{mode}: repeated canvas reads stay strictly read-only"
        );
    }
}

type AppBooter = (
    &'static str,
    bool,
    usize,
    fn(blitz_test_harness::HarnessOptions) -> blitz_test_harness::Harness<DioxusDocument>,
);

fn boot_counter(
    opts: blitz_test_harness::HarnessOptions,
) -> blitz_test_harness::Harness<DioxusDocument> {
    stand::boot(LeanTask::Counter, opts)
}

fn boot_flight_booker(
    opts: blitz_test_harness::HarnessOptions,
) -> blitz_test_harness::Harness<DioxusDocument> {
    stand::boot(LeanTask::FlightBooker, opts)
}

fn boot_timer_app(
    opts: blitz_test_harness::HarnessOptions,
) -> blitz_test_harness::Harness<DioxusDocument> {
    stand::boot(LeanTask::Timer, opts)
}

fn boot_crud(
    opts: blitz_test_harness::HarnessOptions,
) -> blitz_test_harness::Harness<DioxusDocument> {
    stand::boot(LeanTask::Crud, opts)
}

#[test]
fn baseline_0_4_0_and_0_4_5_stand_apps_and_17_verbs_hold_in_both_layout_modes() {
    assert_eq!(VERBS.len(), 18, "driver keeps 18 closed verbs");
    assert_eq!(VERBS[17].name, "help", "help stays last in verb table");
    assert_eq!(CAUSES.len(), 9, "driver keeps 9 closed refusal causes");
    assert_eq!(
        CAUSES[8],
        Cause::RenderFailed,
        "RenderFailed stays last in cause table"
    );

    let has_adapter = !enumerate_headless_adapters(BackendMask::PRIMARY, DEFAULT_DEVICE_TIMEOUT)
        .unwrap_or_else(|_| panic!("baseline: adapter enumeration succeeds"))
        .is_empty();

    // Cells' clipping spreadsheet grid has 490 measured boot findings (`stand_cells_served.rs`);
    // every other stand app boots with zero visual-lint findings.
    const APPS: [AppBooter; 10] = [
        ("counter", false, 0, boot_counter),
        ("flight-booker", false, 0, boot_flight_booker),
        ("timer", false, 0, boot_timer_app),
        ("crud", false, 0, boot_crud),
        ("cells", false, 490, stand::boot_cells),
        ("load", false, 0, stand::boot_load),
        ("order", false, 0, stand::boot_order),
        ("circle-drawer", false, 0, stand::boot_circle_drawer),
        ("node-graph", false, 0, stand::boot_node_graph),
        ("wgpu-scene", true, 0, stand::boot_wgpu_scene),
    ];

    for incremental in [false, true] {
        for (index, (label, is_wgpu, expected_findings, boot)) in APPS.into_iter().enumerate() {
            let mode = format!("incremental={incremental}: app {index}");
            let mut session = Session::start(label, || boot(stand::options(incremental)))
                .unwrap_or_else(|_| panic!("{mode}: stand app boots"));

            let snapshot = session.harness().doc.snapshot();
            let title = snapshot
                .get("task-title")
                .unwrap_or_else(|| panic!("{mode}: title node present"));
            assert!(
                title.bounds.width > 0.0 && title.bounds.height > 0.0,
                "{mode}: bundled-font title geometry is non-zero"
            );
            let back = snapshot
                .get("back-btn")
                .unwrap_or_else(|| panic!("{mode}: back button present"));
            assert!(
                back.bounds.width > 0.0 && back.bounds.height > 0.0,
                "{mode}: shell back button geometry is non-zero"
            );

            assert!(
                session.harness().doc.unkeyed_actionable().is_empty(),
                "{mode}: every actionable element carries an author key"
            );
            let listed = actioned(&mut session, &actions())
                .unwrap_or_else(|| panic!("{mode}: actions succeeds"));
            assert!(
                !listed.is_empty() && listed.iter().all(|node| !node.id.starts_with('/')),
                "{mode}: app exposes author-keyed actionable nodes"
            );

            let findings =
                linted(&mut session, &lint()).unwrap_or_else(|| panic!("{mode}: lint succeeds"));
            assert_eq!(
                findings.len(),
                expected_findings,
                "{mode}: boot visual-lint finding count matches baseline"
            );

            if is_wgpu && !has_adapter {
                let (cause, unchanged) = refused_unchanged(&mut session, &screenshot());
                assert!(
                    cause == Some(Cause::RenderFailed) && unchanged,
                    "{mode}: adapter-less wgpu screenshot refuses RenderFailed unchanged"
                );
            } else {
                let image = shot(&mut session, &screenshot())
                    .unwrap_or_else(|| panic!("{mode}: screenshot succeeds"));
                assert!(
                    image.width == stand::VIEWPORT_WIDTH
                        && image.height == stand::VIEWPORT_HEIGHT
                        && image.png.starts_with(b"\x89PNG\r\n\x1a\n"),
                    "{mode}: fixed 800x600 viewport PNG holds"
                );
            }
        }
    }
}
