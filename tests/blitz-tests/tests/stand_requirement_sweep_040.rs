//! Every 0.4.0 requirement in reach (`v040-01` through `v040-14`; `v040-15` belongs to the
//! cold-agent bar and live run) is pinned in [`WITNESSES_040`]: the five requirements that are no
//! behaviour of a screen name no witness, and every screen requirement names at least one check
//! verified at compile time to exist in its source file and to run inside `.github/scripts/ci-leg.sh`'s
//! `stand-repeat)` arm — a `stand_` file, one of the seventeen named blitz-tests targets, or one
//! of the eight seven_guis targets.
//!
//! This file also carries the `stand-repeat`-executed screen checks for `v040-06` (a focused
//! control hidden via `hidden` or `display: none` drops focus across engine, snapshot, and
//! accessibility tree with no `blur`, and a Dioxus task calling `MountedData::set_focus(true)` on
//! a newly revealed keyed button agrees across engine, snapshot, and accessibility tree) and the
//! 0.4.0 stand-layout checks across Circle Drawer, Pan/Zoom, and Node-Graph in both layout modes
//! (`incremental = false | true`). A screen's text is content: this file prints none, and a
//! failure message carries only the layout mode, app or row index, never screen text, ids, or
//! values.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use accesskit::NodeId as TreeNodeId;
use blitz_dom::Document;
use blitz_test_harness::Harness;
use dioxus::prelude::*;
use dioxus_native_dom::DioxusDocument;
use escher_driver::Session;
use seven_guis::stand::{self, LeanTask};

mod fixtures;
mod session_common;
use session_common::{
    act, actioned, actions, click, focused, lint, linted, press, screenshot, shot,
};

/// What a 0.4.0 witness check proves its requirement on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Subject {
    /// One lean task holding the requirement's case.
    Task(LeanTask),
    /// A served screen outside the lean four (Cells, Load, Order).
    Served,
    /// A 0.4.0 in-process canvas/transform stand app (Circle Drawer, Pan/Zoom, Node-Graph).
    CanvasStand,
    /// A minimal fixture beside the stand, booted with the stand's options.
    Fixture,
    /// A crate unit test run by the workspace `test` leg, outside `stand-repeat` by construction.
    Unit,
}

use Subject::{CanvasStand, Fixture, Served, Task, Unit};

/// One check that witnesses a requirement: what it proves it on, its test file relative to the
/// project root, and the name of its `#[test]` function.
type Witness = (Subject, &'static str, &'static str);

const SWEEP_040: &str = "tests/blitz-tests/tests/stand_requirement_sweep_040.rs";

/// The five 0.4.0 requirements that are no behaviour of a screen: build-directory sweep, upstream
/// sync, README heading, dependency/CI audit, and boundary code-metrics audit.
const NO_SCREEN_WITNESS_040: [&str; 5] = ["v040-01", "v040-02", "v040-03", "v040-07", "v040-08"];

/// The seventeen blitz-tests targets outside the `stand_` prefix that `stand-repeat` names one by
/// one, in the leg's order.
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

/// The eight seven_guis targets `stand-repeat` runs.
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

const CI_LEG: &str = ".github/scripts/ci-leg.sh";

/// Every `escher-0.4.0` capability in reach (`v040-01`..`v040-14`), in order, with its pinned
/// witnesses. `v040-15` belongs to the cold-agent bar and live run and stays outside this table.
const WITNESSES_040: [(&str, &[Witness]); 14] = [
    ("v040-01", &[]),
    ("v040-02", &[]),
    ("v040-03", &[]),
    (
        "v040-04",
        &[
            (
                Task(LeanTask::FlightBooker),
                "tests/blitz-tests/tests/stand_lint.rs",
                "an_open_lists_highlighted_row_reads_its_painted_pair_and_plain_rows_their_own",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/select_popup_painted.rs",
                "the_highlight_shares_the_default_sheets_chosen_row_pair",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/select_popup_painted.rs",
                "the_highlight_reader_answers_the_painted_pair_on_the_highlighted_row_alone",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/select_popup_painted.rs",
                "a_larger_fonts_glyphs_paint_wholly_inside_their_row",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/select_popup.rs",
                "every_row_takes_the_tallest_rows_line_so_a_larger_font_is_not_cut",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/select_popup.rs",
                "an_open_list_names_its_highlighted_option_as_the_selects_active_descendant",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/select_popup.rs",
                "the_keys_move_the_highlight_over_enabled_rows_and_choose_nothing",
            ),
            (
                Task(LeanTask::FlightBooker),
                "tests/blitz-tests/tests/stand_act_popup.rs",
                "a_press_in_an_open_list_returns_the_highlight_move_in_its_diff",
            ),
            (
                Served,
                "tests/blitz-tests/tests/stand_cells_served.rs",
                "the_current_cell_alone_reads_selected_and_an_arrow_moves_it",
            ),
        ],
    ),
    (
        "v040-05",
        &[
            (
                Task(LeanTask::Crud),
                "tests/blitz-tests/tests/stand_act_select.rs",
                "a_press_with_ctrl_builds_a_set_of_rows_that_are_not_adjacent",
            ),
            (
                Task(LeanTask::Crud),
                "tests/blitz-tests/tests/stand_mcp_tools.rs",
                "press_tool_calls_with_ctrl_build_a_set_of_rows_that_are_not_adjacent",
            ),
            (
                Served,
                "tests/blitz-tests/tests/stand_mcp_tools.rs",
                "a_graph_part_and_a_press_with_ctrl_round_trip_over_mcp_as_the_run_answers_them",
            ),
            (
                Served,
                "tests/blitz-tests/tests/stand_graph.rs",
                "cells_reads_in_parts_each_within_the_budget_and_together_the_whole_graph",
            ),
            (
                Served,
                "tests/blitz-tests/tests/stand_replay.rs",
                "a_kept_graph_part_step_replays_and_a_changed_one_stops_naming_parts",
            ),
            (
                Served,
                "examples/seven_guis/tests/cli_commands.rs",
                "graph_reads_cells_in_parts_and_press_takes_ctrl",
            ),
            (
                Served,
                "examples/seven_guis/tests/cli_commands.rs",
                "an_enter_the_cell_editor_stops_leaves_the_grids_keydown_unexercised_through_the_coverage_role",
            ),
            (
                Served,
                "tests/blitz-tests/tests/stand_handler_coverage.rs",
                "an_enter_the_cell_editor_stops_leaves_the_grids_keydown_unexercised",
            ),
        ],
    ),
    (
        "v040-06",
        &[
            (
                Fixture,
                SWEEP_040,
                "v040_06_hidden_focused_control_drops_focus_with_no_blur",
            ),
            (
                Fixture,
                SWEEP_040,
                "v040_06_task_focusing_newly_shown_control_agrees_across_readings",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/stand_seeded_randomness.rs",
                "one_seed_two_runs_read_the_same_state_at_every_step",
            ),
            (
                Unit,
                "packages/dioxus-native-dom/src/boundary.rs",
                "twenty_remounts_keep_the_registry_bounded",
            ),
        ],
    ),
    ("v040-07", &[]),
    ("v040-08", &[]),
    (
        "v040-09",
        &[
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_circle_drawer_canvas.rs",
                "circle_drawer_boots_with_a_named_keyed_canvas_and_no_lint_finding",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_circle_drawer_canvas.rs",
                "a_click_paints_a_circle_and_its_diameter_on_the_canvas",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_canvas_cross_os.rs",
                "circle_drawers_canvas_reads_its_digest",
            ),
        ],
    ),
    (
        "v040-10",
        &[
            (
                Fixture,
                "tests/blitz-tests/tests/stand_canvas_commands.rs",
                "every_answer_reads_its_table_and_two_reads_read_the_same_bytes",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_circle_nodes.rs",
                "each_circle_s_commands_carry_its_own_index",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_canvas_carriers.rs",
                "every_mcp_canvas_call_answers_the_runs_line",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_canvas_carriers.rs",
                "every_socket_canvas_call_answers_the_runs_line",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/stand_canvas_lint.rs",
                "a_label_past_its_region_reads_truncated_on_the_planted_page",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_canvas_lint.rs",
                "circle_drawer_reads_no_canvas_finding_at_every_state",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/stand_masks_on_new_answers.rs",
                "a_canvas_answer_holds_neither_the_typed_sentinel_nor_the_mask",
            ),
            (
                Unit,
                "packages/escher-driver/src/json_tests.rs",
                "no_canvas_line_holds_a_key_twice",
            ),
        ],
    ),
    (
        "v040-11",
        &[
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_circle_nodes.rs",
                "one_click_reads_a_circle_node_in_the_tree_and_the_snapshot",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_circle_nodes.rs",
                "an_undone_circle_reads_stale_and_its_redo_keeps_its_id",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_circle_nodes.rs",
                "a_circle_under_a_later_one_is_refused_covered",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_circle_nodes.rs",
                "an_open_dialog_disables_every_other_circle",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_circle_nodes.rs",
                "the_keys_move_the_selection_in_declared_order",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_circle_nodes.rs",
                "the_graph_actions_layout_and_exploration_read_each_circle_by_id",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_circle_nodes.rs",
                "a_kept_check_lists_the_unclicked_circle_s_click",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_pan_zoom.rs",
                "panned_canvas_virtual_node_refused_off_screen",
            ),
        ],
    ),
    (
        "v040-12",
        &[
            (
                Fixture,
                "tests/blitz-tests/tests/stand_act_drag.rs",
                "drag_to_and_by_offset_interpolates_pointer_events_and_buttons",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/stand_act_drag.rs",
                "drag_on_canvas_virtual_nodes_resolves_source_destination_and_offset",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/stand_act_drag.rs",
                "preflight_refusals_dispatch_zero_events_and_leave_screen_unchanged",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/stand_act_drag.rs",
                "drag_round_trips_over_mcp_and_replays_from_recording",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/stand_act_drag.rs",
                "drag_crosses_the_unix_socket",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/stand_select_thumb_drag.rs",
                "dragging_thumb_scrolls_across_offsets_targets_steps_clamping_drift_and_noop",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/stand_select_thumb_drag.rs",
                "thumb_drag_round_trips_over_recording_and_mcp",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/stand_select_thumb_drag.rs",
                "thumb_drag_crosses_the_unix_socket",
            ),
        ],
    ),
    (
        "v040-13",
        &[
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_pan_zoom.rs",
                "pan_zoom_dom_targets_transformed_read_click_layout_and_off_screen",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_pan_zoom.rs",
                "pan_zoom_canvas_virtual_nodes_transformed_click_drag_layout_and_refusals",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_pan_zoom.rs",
                "pan_zoom_200_nodes_deterministic_work_and_hits",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_pan_zoom.rs",
                "pan_zoom_200_nodes_release_speed_budget",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_pan_zoom.rs",
                "pan_zoom_200_nodes_release_speed_budget_red_control",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_pan_zoom.rs",
                "pan_zoom_crosses_the_unix_socket",
            ),
            (
                Fixture,
                "tests/blitz-tests/tests/stand_canvas_pointer_frame.rs",
                "a_scrolled_ancestor_widget_hears_scrolled_content_box_coordinates",
            ),
        ],
    ),
    (
        "v040-14",
        &[
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_node_graph.rs",
                "node_graph_boots_keyed_lint_clean_with_four_nodes_ports_and_bezier_wires",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_node_graph.rs",
                "node_graph_drag_node_wire_pan_and_zoom_read_in_snapshot_and_canvas",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_node_graph.rs",
                "node_graph_keyboard_path_and_focus_agreement",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_node_graph.rs",
                "node_graph_virtual_node_lint_f6b_contract",
            ),
            (
                CanvasStand,
                "tests/blitz-tests/tests/stand_node_graph.rs",
                "node_graph_unix_socket_round_trip",
            ),
            (
                Unit,
                "examples/seven_guis/src/stand.rs",
                "node_graph_boots_in_the_shell",
            ),
        ],
    ),
];

/// The text of a witness file, read at compile time: `None` for a file this check does not carry.
fn source(file: &str) -> Option<&'static str> {
    Some(match file {
        SWEEP_040 => include_str!("stand_requirement_sweep_040.rs"),
        "tests/blitz-tests/tests/stand_lint.rs" => include_str!("stand_lint.rs"),
        "tests/blitz-tests/tests/select_popup_painted.rs" => {
            include_str!("select_popup_painted.rs")
        }
        "tests/blitz-tests/tests/select_popup.rs" => include_str!("select_popup.rs"),
        "tests/blitz-tests/tests/stand_act_popup.rs" => include_str!("stand_act_popup.rs"),
        "tests/blitz-tests/tests/stand_cells_served.rs" => include_str!("stand_cells_served.rs"),
        "tests/blitz-tests/tests/stand_act_select.rs" => include_str!("stand_act_select.rs"),
        "tests/blitz-tests/tests/stand_mcp_tools.rs" => include_str!("stand_mcp_tools.rs"),
        "tests/blitz-tests/tests/stand_graph.rs" => include_str!("stand_graph.rs"),
        "tests/blitz-tests/tests/stand_replay.rs" => include_str!("stand_replay.rs"),
        "examples/seven_guis/tests/cli_commands.rs" => {
            include_str!("../../../examples/seven_guis/tests/cli_commands.rs")
        }
        "tests/blitz-tests/tests/stand_handler_coverage.rs" => {
            include_str!("stand_handler_coverage.rs")
        }
        "tests/blitz-tests/tests/stand_seeded_randomness.rs" => {
            include_str!("stand_seeded_randomness.rs")
        }
        "packages/dioxus-native-dom/src/boundary.rs" => {
            include_str!("../../../packages/dioxus-native-dom/src/boundary.rs")
        }
        "tests/blitz-tests/tests/stand_circle_drawer_canvas.rs" => {
            include_str!("stand_circle_drawer_canvas.rs")
        }
        "tests/blitz-tests/tests/stand_canvas_cross_os.rs" => {
            include_str!("stand_canvas_cross_os.rs")
        }
        "tests/blitz-tests/tests/stand_canvas_commands.rs" => {
            include_str!("stand_canvas_commands.rs")
        }
        "tests/blitz-tests/tests/stand_circle_nodes.rs" => include_str!("stand_circle_nodes.rs"),
        "tests/blitz-tests/tests/stand_canvas_carriers.rs" => {
            include_str!("stand_canvas_carriers.rs")
        }
        "tests/blitz-tests/tests/stand_canvas_lint.rs" => include_str!("stand_canvas_lint.rs"),
        "tests/blitz-tests/tests/stand_masks_on_new_answers.rs" => {
            include_str!("stand_masks_on_new_answers.rs")
        }
        "packages/escher-driver/src/json_tests.rs" => {
            include_str!("../../../packages/escher-driver/src/json_tests.rs")
        }
        "tests/blitz-tests/tests/stand_pan_zoom.rs" => include_str!("stand_pan_zoom.rs"),
        "tests/blitz-tests/tests/stand_act_drag.rs" => include_str!("stand_act_drag.rs"),
        "tests/blitz-tests/tests/stand_select_thumb_drag.rs" => {
            include_str!("stand_select_thumb_drag.rs")
        }
        "tests/blitz-tests/tests/stand_canvas_pointer_frame.rs" => {
            include_str!("stand_canvas_pointer_frame.rs")
        }
        "tests/blitz-tests/tests/stand_node_graph.rs" => include_str!("stand_node_graph.rs"),
        "examples/seven_guis/src/stand.rs" => {
            include_str!("../../../examples/seven_guis/src/stand.rs")
        }
        CI_LEG => include_str!("../../../.github/scripts/ci-leg.sh"),
        _ => return None,
    })
}

/// The `stand-repeat)` arm of the leg script: from the line that opens it to the first `;;`.
#[track_caller]
fn stand_repeat_arm() -> &'static str {
    let Some(leg) = source(CI_LEG) else {
        panic!("the leg script is carried");
    };
    let mut start = None;
    let mut offset = 0;
    for line in leg.split_inclusive('\n') {
        if line.trim() == "stand-repeat)" {
            start = Some(offset);
            break;
        }
        offset += line.len();
    }
    let Some(start) = start else {
        panic!("the leg script opens a stand-repeat arm");
    };
    let Some(length) = leg[start..].find(";;") else {
        panic!("the stand-repeat arm closes");
    };
    &leg[start..start + length]
}

/// Whether `text` holds `--test {name}` as two whole words, a `(` or `)` beside a word read as
/// a break.
fn runs_test(text: &str, name: &str) -> bool {
    let words: Vec<&str> = text
        .split(|character: char| character.is_whitespace() || character == '(' || character == ')')
        .filter(|word| !word.is_empty())
        .collect();
    words
        .windows(2)
        .any(|pair| pair[0] == "--test" && pair[1] == name)
}

/// The line of the `stand-repeat)` arm that runs the seven_guis targets.
#[track_caller]
fn seven_guis_line(arm: &str) -> &str {
    let Some(line) = arm.lines().find(|line| line.contains("-p seven_guis")) else {
        panic!("the stand-repeat arm runs the seven_guis targets");
    };
    line
}

/// Asserts that `arm` selects every `stand_` file, runs each of [`STAND_REPEAT_NAMED`], and runs
/// each of [`STAND_REPEAT_SEVEN_GUIS`] on its seven_guis line.
#[track_caller]
fn assert_the_arm_runs_every_named_target(arm: &str) {
    assert!(
        arm.contains("tests/blitz-tests/tests/stand_*.rs"),
        "stand-repeat selects every stand_ file"
    );
    for (index, name) in STAND_REPEAT_NAMED.iter().enumerate() {
        assert!(
            runs_test(arm, name),
            "named target {index}: the arm runs it"
        );
    }
    let seven_guis = seven_guis_line(arm);
    for (index, name) in STAND_REPEAT_SEVEN_GUIS.iter().enumerate() {
        assert!(
            runs_test(seven_guis, name),
            "seven_guis target {index}: the arm runs it"
        );
    }
}

/// Whether `stand-repeat` runs the target of `file`, read from `.github/scripts/ci-leg.sh`'s
/// `stand-repeat)` arm.
#[track_caller]
fn inside_stand_repeat(file: &str) -> bool {
    const BLITZ_TESTS: &str = "tests/blitz-tests/tests/";
    const SEVEN_GUIS: &str = "examples/seven_guis/tests/";
    let arm = stand_repeat_arm();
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

/// Asserts row `row` of [`WITNESSES_040`]: a non-screen requirement names no witness; every
/// screen requirement names at least one non-`Unit` witness running inside `stand-repeat`, and
/// every witness's function exists in its source file.
#[track_caller]
fn assert_0_4_0_row(row: usize, requirement: &str, witnesses: &[Witness]) {
    if NO_SCREEN_WITNESS_040.contains(&requirement) {
        assert!(witnesses.is_empty(), "row {row}: names no witness");
        return;
    }
    assert!(
        witnesses.iter().any(|(subject, _, _)| *subject != Unit),
        "row {row}: names a witness stand-repeat runs"
    );
    for (index, &(subject, file, test)) in witnesses.iter().enumerate() {
        let Some(text) = source(file) else {
            panic!("row {row}, witness {index}: the file is carried");
        };
        assert!(
            text.contains(&format!("fn {test}(")),
            "row {row}, witness {index}: the test exists in its file"
        );
        if subject != Unit {
            assert!(
                inside_stand_repeat(file),
                "row {row}, witness {index}: stand-repeat runs its target"
            );
        }
    }
}

#[test]
fn every_0_4_0_requirement_names_its_witness_inside_stand_repeat() {
    let requirements: Vec<String> = (1..=14).map(|n| format!("v040-{n:02}")).collect();
    assert_eq!(WITNESSES_040.len(), 14);
    assert!(
        WITNESSES_040
            .iter()
            .map(|(requirement, _)| *requirement)
            .eq(requirements.iter().map(String::as_str)),
        "the rows name the 0.4.0 requirements in order"
    );

    assert_the_arm_runs_every_named_target(stand_repeat_arm());

    for (row, (requirement, witnesses)) in WITNESSES_040.iter().enumerate() {
        assert_0_4_0_row(row, requirement, witnesses);
    }
}

/// Fixture whose focusable button hides itself on activation via the `hidden` attribute.
fn hide_by_attr_page() -> Element {
    let mut hidden = use_signal(|| false);
    let mut blurs = use_signal(|| 0u32);
    rsx! {
        div { id: "fx-root",
            button {
                id: "fx-control",
                hidden: hidden(),
                onclick: move |_| hidden.set(true),
                onblur: move |_| blurs += 1,
                "Hide attr"
            }
            p { id: "fx-blurs", "{blurs}" }
        }
    }
}

/// Fixture whose focusable button hides itself on activation via `display: none`.
fn hide_by_display_page() -> Element {
    let mut hidden = use_signal(|| false);
    let mut blurs = use_signal(|| 0u32);
    let style = if hidden() { "display: none;" } else { "" };
    rsx! {
        div { id: "fx-root",
            button {
                id: "fx-control",
                style: "{style}",
                onclick: move |_| hidden.set(true),
                onblur: move |_| blurs += 1,
                "Hide display"
            }
            p { id: "fx-blurs", "{blurs}" }
        }
    }
}

#[test]
fn v040_06_hidden_focused_control_drops_focus_with_no_blur() {
    const CASES: [fn() -> Element; 2] = [hide_by_attr_page, hide_by_display_page];
    let window = TreeNodeId(u64::MAX);
    for incremental in [false, true] {
        for (case, page) in CASES.into_iter().enumerate() {
            let mode = format!("incremental={incremental}: case {case}");
            let mut session = fixtures::hold("sweep-040-hide", page, incremental);
            let control = session.harness().node("#fx-control");

            let tabbed = act(&mut session, &press("tab", false))
                .unwrap_or_else(|| panic!("{mode}: Tab focuses the control"));
            assert!(tabbed.settled, "{mode}: Tab settles");
            assert!(
                session.harness().base().get_focussed_node_id() == Some(control),
                "{mode}: engine reads the control focused before hiding"
            );
            let (in_snap, in_tree) = focused(&session);
            assert!(
                in_snap.len() == 1 && in_tree == in_snap,
                "{mode}: snapshot and accessibility tree agree on focus before hiding"
            );
            assert!(
                session.harness().text_content("#fx-blurs") == "0",
                "{mode}: blur count starts at zero"
            );

            let hid = act(&mut session, &press("enter", false))
                .unwrap_or_else(|| panic!("{mode}: Enter triggers hiding"));
            assert!(hid.settled, "{mode}: hiding settles");
            let root = session.harness().base().try_root_element().map(|el| el.id);
            assert!(
                session
                    .harness()
                    .base()
                    .get_focussed_node_id()
                    .filter(|node| Some(*node) != root)
                    .is_none(),
                "{mode}: engine focus clears once the focused control is hidden"
            );
            let (in_snap, in_tree) = focused(&session);
            assert!(
                in_snap.is_empty() && in_tree.is_empty(),
                "{mode}: snapshot and accessibility tree read no focused control"
            );
            assert!(
                session.harness().doc.accessibility_tree().focus == window,
                "{mode}: accessibility tree focus returns to the window root"
            );
            assert!(
                session.harness().text_content("#fx-blurs") == "0",
                "{mode}: hiding a focused control fires no blur"
            );
        }
    }
}

type WakerSlot = Rc<RefCell<Option<Waker>>>;

/// Waits for `onmounted` to write the newly revealed button's handle without self-waking during
/// Dioxus's `render_immediate`.
struct HandleArrives(Signal<Option<Rc<MountedData>>>, WakerSlot);

impl Future for HandleArrives {
    type Output = Rc<MountedData>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Rc<MountedData>> {
        if let Some(handle) = self.0.peek().clone() {
            return Poll::Ready(handle);
        }
        *self.1.borrow_mut() = Some(cx.waker().clone());
        Poll::Pending
    }
}

/// Fixture whose click handler reveals a keyed button and spawns a task focusing it via
/// `MountedData::set_focus(true)`.
fn reveal_and_focus_page() -> Element {
    let mut shown = use_signal(|| false);
    let mut handle: Signal<Option<Rc<MountedData>>> = use_signal(|| None);
    let waker: WakerSlot = use_hook(|| Rc::new(RefCell::new(None)));
    let task_waker = waker.clone();
    rsx! {
        div { id: "fx-root",
            button {
                id: "fx-reveal",
                onclick: move |_| {
                    shown.set(true);
                    let waker = task_waker.clone();
                    spawn(async move {
                        let target = HandleArrives(handle, waker).await;
                        _ = target.set_focus(true).await;
                    });
                },
                "Reveal"
            }
            if shown() {
                button {
                    id: "fx-revealed",
                    onmounted: move |evt: MountedEvent| {
                        handle.set(Some(evt.data()));
                        if let Some(waker) = waker.borrow_mut().take() {
                            waker.wake();
                        }
                    },
                    "Revealed"
                }
            }
        }
    }
}

#[test]
fn v040_06_task_focusing_newly_shown_control_agrees_across_readings() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = fixtures::hold("sweep-040-focus", reveal_and_focus_page, incremental);
        assert!(
            session.harness().query("#fx-revealed").is_none(),
            "{mode}: revealed button is absent before the click"
        );

        let clicked = act(&mut session, &click("fx-reveal"))
            .unwrap_or_else(|| panic!("{mode}: reveal click runs"));
        assert!(clicked.settled, "{mode}: reveal click settles");

        let revealed = session.harness().node("#fx-revealed");
        assert!(
            session.harness().base().get_focussed_node_id() == Some(revealed),
            "{mode}: engine reads the newly revealed button focused"
        );
        let (in_snap, in_tree) = focused(&session);
        assert!(
            in_snap == ["fx-revealed"] && in_tree == ["fx-revealed"],
            "{mode}: snapshot and accessibility tree agree on the newly revealed button"
        );
        assert!(
            session.harness().doc.accessibility_tree().focus == TreeNodeId(revealed.as_u64()),
            "{mode}: accessibility tree focus node matches engine node"
        );
    }
}

type AppBooter = (
    &'static str,
    fn(blitz_test_harness::HarnessOptions) -> Harness<DioxusDocument>,
);

#[test]
fn stand_layout_holds_on_0_4_0_apps_in_both_layout_modes() {
    const APPS: [AppBooter; 3] = [
        ("circle-drawer", stand::boot_circle_drawer),
        ("pan-zoom", stand::boot_pan_zoom),
        ("node-graph", stand::boot_node_graph),
    ];

    for incremental in [false, true] {
        for (index, (label, boot)) in APPS.into_iter().enumerate() {
            let mode = format!("incremental={incremental}: app {index}");
            let mut session = Session::start(label, || boot(stand::options(incremental)))
                .unwrap_or_else(|_| panic!("{mode}: stand app boots"));

            let image = shot(&mut session, &screenshot())
                .unwrap_or_else(|| panic!("{mode}: screenshot succeeds"));
            assert!(
                image.width == stand::VIEWPORT_WIDTH
                    && image.height == stand::VIEWPORT_HEIGHT
                    && image.png.starts_with(b"\x89PNG\r\n\x1a\n"),
                "{mode}: fixed 800x600 viewport PNG holds"
            );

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
                "{mode}: every actionable DOM element carries an author key"
            );
            let listed = actioned(&mut session, &actions())
                .unwrap_or_else(|| panic!("{mode}: actions succeeds"));
            assert!(!listed.is_empty(), "{mode}: app exposes actionable nodes");
            assert!(
                listed.iter().all(|node| !node.id.starts_with('/')),
                "{mode}: no actionable node carries a path-generated id"
            );

            let findings =
                linted(&mut session, &lint()).unwrap_or_else(|| panic!("{mode}: lint succeeds"));
            assert!(
                findings.is_empty(),
                "{mode}: zero lint findings at boot (found {})",
                findings.len()
            );
        }
    }
}
