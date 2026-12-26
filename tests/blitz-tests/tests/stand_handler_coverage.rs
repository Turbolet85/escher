//! Handler coverage on the stand: `escher_driver::handler_coverage` replays kept checks, each on a
//! fresh session of its task, and lists the handlers the UI graph showed that no replay reached.
//! In both layout modes, each check recorded in process through `Session::recording_into` into an
//! owner-only directory under the target's temporary directory, read back by `Check::from_bytes`
//! and removed. *A check of one `snapshot`* lists exactly `HANDLERS_AT_BOOT` on each of the seven
//! served tasks — the handlers `DioxusDocument::graph` reads on a fresh boot, `mounted` left out.
//! *A check of a task's `GRAPH_DRIVES`* lists exactly its `UNEXERCISED_AFTER_DRIVES` row. *Two
//! Counter checks* list only what neither exercised. *The load page*, which registers no state,
//! reads its button's click exercised. *A `click` refused `disabled`* exercises nothing, and
//! *`enter` on a Tab-focused button* exercises the click it dispatches. *Cells' editor*, left by
//! Enter, reads its `keydown` exercised though the step removes it, and *an Enter the editor
//! stops* leaves the grid's `keydown` unexercised, the stop read. *A typed sentinel* never
//! reaches the line, and *a check of another app* contributes nothing and does not hold. A
//! failure message names the layout mode, the task and a row index, never an id or a reading.

#[cfg(unix)]
use std::fs;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use accesskit::Role;
use blitz_dom::{BoundingRect, VirtualNodeDeclaration, Widget};
use blitz_test_harness::Harness;
use dioxus::prelude::*;
use dioxus_native_dom::{CustomWidgetAttr, DioxusDocument};
use escher_driver::{
    ArgValue, CHECK_FORMAT, Call, Check, Coverage, HandlerRef, Session, answer_digest,
    handler_coverage,
};
use seven_guis::stand;
#[cfg(unix)]
use seven_guis::stand::LeanTask;
#[cfg(unix)]
use seven_guis::tasks::timer::TimerTicks;

mod common;
mod session_common;
#[cfg(unix)]
use common::{
    CELLS_CLICKED_BY_DRIVES, CELLS_TAB_ORDER, Drive, GRAPH_DRIVES, HANDLERS_AT_BOOT,
    UNEXERCISED_AFTER_DRIVES, grid_cells, tab_order,
};
#[cfg(unix)]
use session_common::{advance, hold, press, slug, state_dir, type_into};
use session_common::{click, snapshot};

/// The text typed into CRUD's name field: synthetic, and no part of any id or name.
#[cfg(unix)]
const SENTINEL: &str = "coverage-sentinel-Kp3";

fn mode_name(incremental: bool) -> &'static str {
    if incremental { "incremental" } else { "full" }
}

#[cfg(unix)]
fn app_root() -> Element {
    use_hook(|| provide_context(TimerTicks::default()));
    seven_guis::app::app()
}

/// Home booted, then the task behind `card` opened by a click on its card.
#[cfg(unix)]
fn open(card: &str, incremental: bool) -> Harness<DioxusDocument> {
    let mut harness = Harness::from_vdom(VirtualDom::new(app_root), stand::options(incremental));
    let card_node = harness.node(&format!("#{card}"));
    harness.scroll_into_view(card_node);
    harness.click(&format!("#{card}"));
    harness
}

/// A fresh session on the task `task` names, labelled `task`: the lean four through the stand's
/// own hold, Cells and the load page as the binary serves them, the other two opened from Home.
#[cfg(unix)]
fn boot(task: &str, incremental: bool) -> Session {
    if let Some(lean) = LeanTask::ALL.into_iter().find(|lean| slug(*lean) == task) {
        return hold(lean, incremental).0;
    }
    let harness = match task {
        "cells" => stand::boot_cells(stand::options(incremental)),
        "load" => stand::boot_load(stand::options(incremental)),
        "order" => stand::boot_order(stand::options(incremental)),
        "temp-converter" => open("task-card-temp-converter", incremental),
        "circle-drawer" => open("task-card-circle-drawer", incremental),
        _ => panic!("a stand task"),
    };
    Session::start(task, || harness).expect("a stand task's name is a label")
}

/// The session label of the stand task titled `title`.
#[cfg(unix)]
fn title_slug(title: &str) -> &'static str {
    match title {
        "Counter" => "counter",
        "Flight Booker" => "flight-booker",
        "Timer" => "timer",
        "CRUD" => "crud",
        "Temperature Converter" => "temp-converter",
        "Circle Drawer" => "circle-drawer",
        "Cells" => "cells",
        "Order" => "order",
        _ => panic!("a stand task's title"),
    }
}

#[cfg(unix)]
fn call_of(drive: Drive) -> Call {
    match drive {
        Drive::Click(id) => click(id),
        Drive::Type(id, text) => type_into(id, text),
        Drive::Press(key) => press(key, false),
        Drive::Advance(ms) => advance(ms),
    }
}

/// `calls` run on a fresh session of `task`, recorded into `name`'s directory and read back as
/// the check it keeps; the directory is removed.
#[cfg(unix)]
#[track_caller]
fn record(task: &str, incremental: bool, calls: &[Call], name: &str) -> Check {
    let at = format!("{} {task} {name}", mode_name(incremental));
    let dir = state_dir(&format!("cov-{name}-{}", mode_name(incremental)));
    let _ = fs::remove_dir_all(&dir);
    {
        let mut session = boot(task, incremental)
            .recording_into(&dir)
            .unwrap_or_else(|_| panic!("{at}: the recording starts"));
        for call in calls {
            let _ = session.run(call);
        }
        assert!(!session.recording_failed(), "{at}: the recording stands");
    }
    let bytes = fs::read(dir.join("check-1.json")).unwrap_or_else(|_| panic!("{at}: one check"));
    let _ = fs::remove_dir_all(&dir);
    Check::from_bytes(&bytes).unwrap_or_else(|_| panic!("{at}: the check reads"))
}

/// What `checks` leave unexercised on fresh sessions of `task`.
#[cfg(unix)]
#[track_caller]
fn coverage(task: &str, incremental: bool, checks: &[Check]) -> Coverage {
    handler_coverage(checks, || Ok(boot(task, incremental)))
        .unwrap_or_else(|_| panic!("{} {task}: the boots start", mode_name(incremental)))
}

/// A coverage's unexercised handlers as (id, event).
#[cfg(unix)]
fn pairs(coverage: &Coverage) -> Vec<(String, String)> {
    coverage
        .unexercised
        .iter()
        .map(|handler| (handler.id.clone(), handler.event.clone()))
        .collect()
}

#[cfg(unix)]
fn owned(rows: &[(&str, &str)]) -> Vec<(String, String)> {
    rows.iter()
        .map(|(id, event)| (id.to_string(), event.to_string()))
        .collect()
}

/// `HANDLERS_AT_BOOT`'s row for `task`, Cells' grid cells after its stated rows.
#[cfg(unix)]
fn handlers_at_boot(task: &str) -> Vec<(String, String)> {
    let (_, rows) = HANDLERS_AT_BOOT
        .iter()
        .find(|(served, _)| *served == task)
        .expect("a served task's row");
    let mut handlers = owned(rows);
    if task == "cells" {
        handlers.extend(grid_cells().into_iter().map(|id| (id, "click".to_string())));
    }
    handlers
}

/// `UNEXERCISED_AFTER_DRIVES`'s row for `title`, Cells' unclicked grid cells after its rows.
#[cfg(unix)]
fn unexercised_after_drives(title: &str) -> Vec<(String, String)> {
    let (_, rows) = UNEXERCISED_AFTER_DRIVES
        .iter()
        .find(|(task, _)| *task == title)
        .expect("a driven task's row");
    let mut handlers = owned(rows);
    if title == "Cells" {
        handlers.extend(
            grid_cells()
                .into_iter()
                .filter(|id| !CELLS_CLICKED_BY_DRIVES.contains(&id.as_str()))
                .map(|id| (id, "click".to_string())),
        );
    }
    handlers
}

/// The handlers the graph of a fresh boot of `task` shows, `mounted` left out, as (id, event).
#[cfg(unix)]
fn graph_at_boot(task: &str, incremental: bool) -> Vec<(String, String)> {
    boot(task, incremental)
        .harness()
        .doc
        .graph()
        .nodes
        .into_iter()
        .flat_map(|node| {
            node.handlers
                .into_iter()
                .filter(|handler| handler.event != "mounted")
                .map(move |handler| (node.id.clone(), handler.event))
        })
        .collect()
}

/// `n` Tab presses, bringing focus to the `n`-th stop of a task's sequence.
#[cfg(unix)]
fn tabs(n: usize) -> Vec<Call> {
    (0..n).map(|_| press("tab", false)).collect()
}

#[cfg(unix)]
#[test]
fn a_snapshot_check_lists_every_handler_the_boot_screen_shows() {
    for incremental in [false, true] {
        for (row, (task, _)) in HANDLERS_AT_BOOT.iter().enumerate() {
            let at = format!("{} {task} row {row}", mode_name(incremental));
            let expected = handlers_at_boot(task);
            assert!(
                graph_at_boot(task, incremental) == expected,
                "{at}: the table is the graph's reading at boot"
            );
            let check = record(task, incremental, &[snapshot()], "boot");
            let read = coverage(task, incremental, &[check]);
            assert!(pairs(&read) == expected, "{at}: every handler unexercised");
            assert!((read.checks, read.held) == (1, 1), "{at}: one check, held");
        }
    }
}

#[cfg(unix)]
#[test]
fn a_check_of_each_tasks_drives_lists_its_unexercised_row() {
    for incremental in [false, true] {
        for (row, (title, drives)) in GRAPH_DRIVES.iter().enumerate() {
            let task = title_slug(title);
            let at = format!("{} {task} row {row}", mode_name(incremental));
            let calls: Vec<Call> = drives.iter().map(|drive| call_of(*drive)).collect();
            let check = record(task, incremental, &calls, "drives");
            for (index, step) in check.steps().iter().enumerate() {
                assert!(step.accepted(), "{at}: step {index} accepted");
            }
            let read = coverage(task, incremental, &[check]);
            assert!(
                pairs(&read) == unexercised_after_drives(title),
                "{at}: the stated row"
            );
            assert!((read.checks, read.held) == (1, 1), "{at}: one check, held");
        }
    }
}

#[cfg(unix)]
#[test]
fn two_checks_list_only_what_neither_exercised() {
    for incremental in [false, true] {
        let at = format!("{} counter", mode_name(incremental));
        let looked = record("counter", incremental, &[snapshot()], "looked");
        let clicked = record(
            "counter",
            incremental,
            &[click("counter-increment")],
            "clicked",
        );
        let read = coverage("counter", incremental, &[looked, clicked]);
        assert!(
            pairs(&read) == owned(&[("back-btn", "click")]),
            "{at}: the back button alone"
        );
        assert!((read.checks, read.held) == (2, 2), "{at}: two checks, held");
    }
}

#[cfg(unix)]
#[test]
fn the_load_page_registers_no_state_and_reads_its_click_exercised() {
    for incremental in [false, true] {
        let at = format!("{} load", mode_name(incremental));
        assert!(
            boot("load", incremental)
                .harness()
                .doc
                .graph()
                .states
                .is_empty(),
            "{at}: no registered state"
        );
        let check = record("load", incremental, &[click("load-fetch")], "fetched");
        assert!(check.steps()[0].accepted(), "{at}: the click is accepted");
        let read = coverage("load", incremental, &[check]);
        assert!(
            pairs(&read) == owned(&[("back-btn", "click")]),
            "{at}: the button's click exercised"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_refused_step_exercises_nothing_and_a_keyboard_activation_its_click() {
    for incremental in [false, true] {
        let at = format!("{} flight-booker", mode_name(incremental));
        let check = record(
            "flight-booker",
            incremental,
            &[click("flight-return-date")],
            "refused",
        );
        assert!(!check.steps()[0].accepted(), "{at}: the click is refused");
        let read = coverage("flight-booker", incremental, &[check]);
        assert!(
            pairs(&read) == handlers_at_boot("flight-booker"),
            "{at}: nothing exercised"
        );

        let at = format!("{} counter", mode_name(incremental));
        let stop = tab_order(LeanTask::Counter)
            .iter()
            .position(|id| *id == "counter-increment")
            .expect("the button is a Tab stop");
        let mut calls = tabs(stop + 1);
        calls.push(press("enter", false));
        let check = record("counter", incremental, &calls, "entered");
        let read = coverage("counter", incremental, &[check]);
        assert!(
            pairs(&read) == owned(&[("back-btn", "click")]),
            "{at}: enter exercised the button's click"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_handler_whose_step_removes_its_element_reads_exercised() {
    for incremental in [false, true] {
        let at = format!("{} cells", mode_name(incremental));
        let grid = CELLS_TAB_ORDER
            .iter()
            .position(|id| *id == "cells-grid")
            .expect("the grid is a Tab stop");
        let mut calls = tabs(grid + 1);
        calls.push(press("enter", false));
        calls.push(press("enter", false));

        let shows_editor = |session: &Session| {
            session
                .harness()
                .doc
                .graph()
                .nodes
                .iter()
                .any(|node| node.id == "cell-input")
        };
        let mut session = boot("cells", incremental);
        for (index, call) in calls.iter().enumerate() {
            assert!(session.run(call).is_ok(), "{at}: step {index} accepted");
            let open = index == calls.len() - 2;
            assert!(
                shows_editor(&session) == open,
                "{at}: step {index}'s editor"
            );
        }

        let check = record("cells", incremental, &calls, "editor");
        let read = coverage("cells", incremental, &[check]);
        let unexercised = pairs(&read);
        let editor = |event: &str| ("cell-input".to_string(), event.to_string());
        assert!(
            unexercised.contains(&editor("input")),
            "{at}: the editor was seen"
        );
        assert!(
            !unexercised.contains(&editor("keydown")),
            "{at}: its keydown exercised"
        );
    }
}

#[cfg(unix)]
#[test]
fn an_enter_the_cell_editor_stops_leaves_the_grids_keydown_unexercised() {
    for incremental in [false, true] {
        let at = format!("{} cells", mode_name(incremental));
        // A click opens the cell's editor with no focus in it, a click on the editor focuses it,
        // and Enter there commits, the editor's own keydown stopping the event short of the
        // grid's.
        let calls = [click("cell-A1"), click("cell-input"), press("enter", false)];
        let mut session = boot("cells", incremental);
        for (index, call) in calls.iter().enumerate() {
            assert!(session.run(call).is_ok(), "{at}: step {index} accepted");
        }
        assert!(
            !session
                .harness()
                .doc
                .graph()
                .nodes
                .iter()
                .any(|node| node.id == "cell-input"),
            "{at}: the Enter closed the editor"
        );

        let check = record("cells", incremental, &calls, "stopped");
        let unexercised = pairs(&coverage("cells", incremental, &[check]));
        let handler = |id: &str, event: &str| (id.to_string(), event.to_string());
        assert!(
            unexercised.contains(&handler("cells-grid", "keydown")),
            "{at}: the grid's keydown, which the stop kept the event from, reads unexercised"
        );
        assert!(
            !unexercised.contains(&handler("cell-input", "keydown")),
            "{at}: the editor's own keydown reads exercised"
        );
        assert!(
            !unexercised.contains(&handler("cell-A1", "click")),
            "{at}: the clicked cell reads exercised"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_typed_sentinel_never_reaches_the_coverage_line() {
    for incremental in [false, true] {
        let at = format!("{} crud", mode_name(incremental));
        let check = record(
            "crud",
            incremental,
            &[type_into("crud-name", SENTINEL), snapshot()],
            "typed",
        );
        let line = coverage("crud", incremental, &[check]).to_json();
        assert!(
            line.matches(SENTINEL).count() == 0,
            "{at}: no typed text in the line"
        );
        assert!(line.contains("\"unexercised\":["), "{at}: the line reads");
    }
}

#[cfg(unix)]
#[test]
fn a_check_of_another_app_contributes_nothing_and_does_not_hold() {
    for incremental in [false, true] {
        let at = format!("{} counter", mode_name(incremental));
        let other = record("crud", incremental, &[click("crud-person-0")], "other");
        let read = coverage("counter", incremental, std::slice::from_ref(&other));
        assert!(pairs(&read).is_empty(), "{at}: nothing contributed");
        assert!(
            (read.checks, read.held) == (1, 0),
            "{at}: one check, not held"
        );

        let own = record("counter", incremental, &[snapshot()], "own");
        let read = coverage("counter", incremental, &[other, own]);
        assert!(
            pairs(&read) == handlers_at_boot("counter"),
            "{at}: the Counter's check alone"
        );
        assert!(
            (read.checks, read.held) == (2, 1),
            "{at}: two checks, one held"
        );
    }
}

const VIRTUAL_APP: &str = "virtual-coverage";
const ACTIVE_CANVAS: &str = "vc-canvas";
const SILENT_CANVAS: &str = "vc-silent";
const SELECT_ID: &str = "vc-select";
const ACTIVE_NODE_COUNT: usize = 220;
const SILENT_NODE_COUNT: usize = 12;

/// Canvas widget declaring a fixed grid of valid clickable virtual nodes while counting every
/// `Widget::virtual_nodes` read.
struct CountingCanvas {
    calls: Arc<AtomicUsize>,
    count: usize,
    prefix: &'static str,
    cols: usize,
    cell: (f64, f64),
}

impl Widget for CountingCanvas {
    fn virtual_nodes(&self) -> Vec<VirtualNodeDeclaration> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let (cw, ch) = self.cell;
        (0..self.count)
            .map(|i| VirtualNodeDeclaration {
                key: format!("{}{i:03}", self.prefix),
                role: Role::Button,
                name: format!("Node {i:03}"),
                region: BoundingRect {
                    x: (i % self.cols) as f64 * cw + 1.0,
                    y: (i / self.cols) as f64 * ch + 1.0,
                    width: cw - 2.0,
                    height: ch - 2.0,
                },
                disabled: false,
                selected: None,
            })
            .collect()
    }
}

fn counting_attr(
    calls: Arc<AtomicUsize>,
    count: usize,
    prefix: &'static str,
    cols: usize,
    cell: (f64, f64),
) -> CustomWidgetAttr {
    CustomWidgetAttr::new(CountingCanvas {
        calls,
        count,
        prefix,
        cols,
        cell,
    })
}

fn virtual_coverage_page((active, silent): (Arc<AtomicUsize>, Arc<AtomicUsize>)) -> Element {
    let active_widget =
        use_hook(|| counting_attr(active, ACTIVE_NODE_COUNT, "n", 22, (20.0, 40.0)));
    let silent_widget =
        use_hook(|| counting_attr(silent, SILENT_NODE_COUNT, "s", 12, (36.0, 40.0)));
    let mut canvas_clicks = use_signal(|| 0u32);
    let mut select_clicks = use_signal(|| 0u32);
    rsx! {
        div { id: "vc-stage", style: "position: relative; width: 760px; height: 560px;",
            object {
                id: ACTIVE_CANVAS,
                style: "position: absolute; left: 20px; top: 20px; width: 440px; height: 400px;",
                onclick: move |_| canvas_clicks += 1,
                "data": active_widget,
            }
            object {
                id: SILENT_CANVAS,
                style: "position: absolute; left: 20px; top: 440px; width: 440px; height: 100px;",
                "data": silent_widget,
            }
            select {
                id: SELECT_ID,
                style: "position: absolute; left: 500px; top: 20px; width: 200px;",
                onclick: move |_| select_clicks += 1,
                for row in 0..40 {
                    option { key: "{row}", id: "vc-opt-{row}", value: "{row}", "Row {row}" }
                }
            }
            p { id: "vc-counts", style: "position: absolute; left: 500px; top: 520px;", "{canvas_clicks}:{select_clicks}" }
        }
    }
}

fn boot_virtual_coverage(
    active: Arc<AtomicUsize>,
    silent: Arc<AtomicUsize>,
    incremental: bool,
) -> Session {
    let options = stand::options(incremental);
    Session::start(VIRTUAL_APP, move || {
        let vdom =
            VirtualDom::new_with_props(virtual_coverage_page, (active.clone(), silent.clone()));
        Harness::<DioxusDocument>::from_vdom(vdom, options)
    })
    .expect("virtual-coverage is a valid label")
}

/// Runs `calls` on `session` and encodes a cross-OS `Check` via `Check::from_bytes`.
#[track_caller]
fn build_check(session: &mut Session, calls: &[Call], at: &str) -> Check {
    let mut records = Vec::with_capacity(calls.len() + 1);
    records.push(format!(
        r#"{{"tool":"start","arguments":{{"app":"{VIRTUAL_APP}"}},"format":{CHECK_FORMAT}}}"#
    ));
    for (index, call) in calls.iter().enumerate() {
        let answer = session.run(call);
        assert!(answer.is_ok(), "{at}: step {index} accepted");
        let digest = format!("{:016x}", answer_digest(&answer));
        let kept = match &answer {
            Ok(outcome) => outcome.to_json(),
            Err(refusal) => refusal.to_json(),
        };
        let args = call
            .args
            .iter()
            .map(|(name, value)| match value {
                ArgValue::Text(text) => format!(r#""{name}":"{text}""#),
                ArgValue::Number(number) => format!(r#""{name}":{number}"#),
                ArgValue::Flag(flag) => format!(r#""{name}":{flag}"#),
            })
            .collect::<Vec<_>>()
            .join(",");
        records.push(format!(
            r#"{{"tool":"{}","arguments":{{{args}}},"accepted":true,"digest":"{digest}","answer":{kept}}}"#,
            call.verb,
        ));
    }
    let bytes = format!("[\n{}\n]\n", records.join(",\n"));
    Check::from_bytes(bytes.as_bytes()).unwrap_or_else(|_| panic!("{at}: synthetic check parses"))
}

fn measure_calls<R>(
    active: &AtomicUsize,
    silent: &AtomicUsize,
    run: impl FnOnce() -> R,
) -> (R, usize, usize) {
    active.store(0, Ordering::SeqCst);
    silent.store(0, Ordering::SeqCst);
    (
        run(),
        active.load(Ordering::SeqCst),
        silent.load(Ordering::SeqCst),
    )
}

/// Regression test for owner-scoped canvas handler coverage (`v050-14`):
/// verifies zero extra `DioxusDocument::virtual_nodes` lookups per observation step in
/// `escher_driver::handler_coverage`, attributes `<object onclick>` once to its single owner
/// element regardless of virtual-node count, exercises that owner entry via either an owner click
/// or any `{owner}///{key}` virtual-node click, omits absent `owner` in uncoloured single-line
/// JSON, and produces identical results across full and incremental layout modes.
#[test]
fn handler_coverage_memoizes_virtual_node_owner_lookups_linearly() {
    let clicked_indices = [0usize, 109, 219];
    let calls = vec![
        snapshot(),
        click(&format!("{ACTIVE_CANVAS}///n{:03}", clicked_indices[0])),
        click(&format!("{ACTIVE_CANVAS}///n{:03}", clicked_indices[1])),
        click(&format!("{ACTIVE_CANVAS}///n{:03}", clicked_indices[2])),
        click(SELECT_ID),
        snapshot(),
    ];
    let expected_unclicked = vec![
        HandlerRef {
            id: ACTIVE_CANVAS.to_string(),
            owner: None,
            event: "click".to_string(),
        },
        HandlerRef {
            id: SELECT_ID.to_string(),
            owner: None,
            event: "click".to_string(),
        },
    ];
    let expected_canvas_exercised = vec![HandlerRef {
        id: SELECT_ID.to_string(),
        owner: None,
        event: "click".to_string(),
    }];
    let thumb_id = format!("{SELECT_ID}///thumb");
    let mut full_coverage: Option<Coverage> = None;

    for incremental in [false, true] {
        let at = format!("{} virtual-coverage", mode_name(incremental));
        let (active, silent) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let mut session = boot_virtual_coverage(active.clone(), silent.clone(), incremental);

        let (boot_graph, active_single, silent_single) =
            measure_calls(&active, &silent, || session.harness().doc.graph());
        assert!(
            active_single == 1 && silent_single == 1,
            "{at}: graph reads each canvas once"
        );
        let count_owned = |owner| {
            boot_graph
                .nodes
                .iter()
                .filter(|n| n.owner.as_deref() == Some(owner))
                .count()
        };
        assert!(
            count_owned(ACTIVE_CANVAS) == ACTIVE_NODE_COUNT
                && count_owned(SILENT_CANVAS) == SILENT_NODE_COUNT,
            "{at}: graph exposes 220 active and 12 silent virtual nodes"
        );

        let check = build_check(&mut session, &calls, &at);
        let (post_graph, post_active, post_silent) =
            measure_calls(&active, &silent, || session.harness().doc.graph());
        assert!(
            post_active == active_single && post_silent == silent_single,
            "{at}: post-step graph call count stays constant"
        );
        assert!(
            post_graph
                .nodes
                .iter()
                .any(|n| n.id == thumb_id && n.owner.as_deref() == Some(SELECT_ID)),
            "{at}: open select exposes scroll thumb virtual node"
        );

        let (replay, active_replay, silent_replay) = measure_calls(&active, &silent, || {
            let mut s = boot_virtual_coverage(active.clone(), silent.clone(), incremental);
            check.replay(&mut s)
        });
        assert!(replay.holds(), "{at}: plain replay holds");

        let (read, active_total, silent_total) = measure_calls(&active, &silent, || {
            handler_coverage(std::slice::from_ref(&check), || {
                Ok(boot_virtual_coverage(
                    active.clone(),
                    silent.clone(),
                    incremental,
                ))
            })
            .unwrap_or_else(|_| panic!("{at}: handler coverage boots"))
        });
        assert!((read.checks, read.held) == (1, 1), "{at}: one check, held");

        let observations = 1 + check.steps().len();
        let active_lookups = active_total
            .checked_sub(active_replay + observations * active_single)
            .unwrap_or_else(|| panic!("{at}: active total covers replay and graph reads"));
        let silent_lookups = silent_total
            .checked_sub(silent_replay + observations * silent_single)
            .unwrap_or_else(|| panic!("{at}: silent total covers replay and graph reads"));
        assert!(
            active_lookups == 0 && silent_lookups == 0,
            "{at}: expected 0 extra virtual_nodes lookups, got active={active_lookups} silent={silent_lookups}"
        );
        assert!(
            read.unexercised.is_empty(),
            "{at}: both owner handlers exercised, got {}",
            read.unexercised.len()
        );

        // Unclicked check attributes `<object onclick>` once to the owner element, omitting absent `owner` in JSON.
        let unclicked_check = {
            let mut s = boot_virtual_coverage(Arc::default(), Arc::default(), incremental);
            build_check(&mut s, &[snapshot()], &at)
        };
        let unclicked_cov = handler_coverage(&[unclicked_check], || {
            Ok(boot_virtual_coverage(
                Arc::default(),
                Arc::default(),
                incremental,
            ))
        })
        .unwrap_or_else(|_| panic!("{at}: unclicked coverage boots"));
        assert!(
            unclicked_cov.unexercised == expected_unclicked,
            "{at}: unclicked attributes single owner entry"
        );
        let unclicked_json = unclicked_cov.to_json();
        assert!(
            !unclicked_json.contains('\n')
                && !unclicked_json.contains('\u{1b}')
                && !unclicked_json.contains("\"owner\"")
                && !unclicked_json.contains("///")
                && !unclicked_json.contains("Node 000"),
            "{at}: uncoloured single-line JSON omits absent owner and virtual node details"
        );

        // Owner click and single virtual-node click each exercise the owner `<object onclick>` handler.
        for (case_idx, step) in [
            click(ACTIVE_CANVAS),
            click(&format!("{ACTIVE_CANVAS}///n109")),
        ]
        .into_iter()
        .enumerate()
        {
            let step_check = {
                let mut s = boot_virtual_coverage(Arc::default(), Arc::default(), incremental);
                build_check(&mut s, &[snapshot(), step], &at)
            };
            let step_cov = handler_coverage(&[step_check], || {
                Ok(boot_virtual_coverage(
                    Arc::default(),
                    Arc::default(),
                    incremental,
                ))
            })
            .unwrap_or_else(|_| panic!("{at}: case {case_idx} coverage boots"));
            assert!(
                step_cov.unexercised == expected_canvas_exercised,
                "{at}: case {case_idx} exercises single canvas owner handler"
            );
        }

        match &full_coverage {
            None => full_coverage = Some(unclicked_cov),
            Some(full) => assert!(
                unclicked_cov == *full,
                "{at}: incremental matches full mode"
            ),
        }
    }
}

#[cfg(unix)]
#[test]
fn owner_scoped_canvas_coverage_cli_and_zero_trace_leakage() {
    let out = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--ignored",
            "--exact",
            "child_owner_scoped_canvas_coverage_cli_trace",
            "--nocapture",
        ])
        .env("RUST_LOG", "trace")
        .output()
        .expect("child runs");
    assert!(
        out.status.success(),
        "cli coverage trace child failed\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.is_empty(),
        "coverage CLI must write 0 bytes to stderr, got {}",
        stderr.len()
    );
    let json_lines: Vec<&str> = stdout.lines().filter(|l| l.starts_with('{')).collect();
    assert_eq!(json_lines.len(), 2, "one JSON line per layout mode");
    for (idx, line) in json_lines.iter().enumerate() {
        assert!(
            !line.contains('\u{1b}')
                && !line.contains("\"owner\"")
                && !line.contains("///")
                && line.contains(r#"{"id":"vc-canvas","event":"click"}"#)
                && line.ends_with(r#""checks":1,"held":1}"#),
            "mode {idx}: uncoloured stdout JSON omits absent owner and lists single owner entry"
        );
    }
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by owner_scoped_canvas_coverage_cli_and_zero_trace_leakage"]
fn child_owner_scoped_canvas_coverage_cli_trace() {
    use std::ffi::OsString;
    use std::io;
    use std::process::ExitCode;
    use std::sync::Mutex;

    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);
    impl io::Write for Sink {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let sink = Sink::default();
    let writer = sink.clone();
    assert_eq!(
        escher_telemetry::init_with_writer(escher_telemetry::service_identity!(), move || {
            writer.clone()
        }),
        Ok(escher_telemetry::InitOutcome::Installed)
    );

    let dir = state_dir("cov-v05014-cli");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create parent dir");
    for incremental in [false, true] {
        let mode_dir = dir.join(mode_name(incremental));
        let _ = fs::remove_dir_all(&mode_dir);
        {
            let mut s = boot_virtual_coverage(Arc::default(), Arc::default(), incremental)
                .recording_into(&mode_dir)
                .expect("recording starts");
            assert!(s.run(&snapshot()).is_ok());
        }
        let check_path = mode_dir.join("check-1.json");
        let before_len = sink.0.lock().unwrap().len();
        let code = escher_driver::command_line(
            [
                OsString::from("coverage"),
                OsString::from(VIRTUAL_APP),
                check_path.into_os_string(),
            ],
            &[VIRTUAL_APP],
            |_| {
                Ok(boot_virtual_coverage(
                    Arc::default(),
                    Arc::default(),
                    incremental,
                ))
            },
        );
        assert_eq!(code, ExitCode::SUCCESS);
        let trace_after =
            String::from_utf8_lossy(&sink.0.lock().unwrap()[before_len..]).into_owned();
        assert!(
            !trace_after.contains("///") && !trace_after.contains("Node 000"),
            "trace log leaks zero virtual-node ids or names"
        );
        let _ = fs::remove_dir_all(&mode_dir);
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "on-demand 200+ virtual-node handler coverage speed budget; run with -- --ignored --exact handler_coverage_200_virtual_nodes_speed_budget"]
fn handler_coverage_200_virtual_nodes_speed_budget() {
    use std::time::{Duration, Instant};

    let (checks_per_mode, clicks_per_check) = (4usize, 17usize);
    let expected_unexercised = 1;
    let mut total_elapsed = Duration::ZERO;

    for incremental in [false, true] {
        let at = format!("{} virtual-coverage-speed", mode_name(incremental));
        let checks: Vec<Check> = (0..checks_per_mode)
            .map(|c| {
                let mut calls = vec![snapshot()];
                calls.extend((0..clicks_per_check).map(|i| {
                    click(&format!(
                        "{ACTIVE_CANVAS}///n{:03}",
                        c * clicks_per_check + i
                    ))
                }));
                let mut session =
                    boot_virtual_coverage(Arc::default(), Arc::default(), incremental);
                build_check(&mut session, &calls, &at)
            })
            .collect();

        let started = Instant::now();
        let read = handler_coverage(&checks, || {
            Ok(boot_virtual_coverage(
                Arc::default(),
                Arc::default(),
                incremental,
            ))
        })
        .unwrap_or_else(|_| panic!("{at}: handler coverage boots"));
        total_elapsed += started.elapsed();

        assert!(
            (read.checks, read.held) == (checks_per_mode, checks_per_mode),
            "{at}: all checks held ({}/{})",
            read.held,
            read.checks
        );
        assert!(
            read.unexercised.len() == expected_unexercised,
            "{at}: unexercised count {} expected {expected_unexercised}",
            read.unexercised.len()
        );
    }

    assert!(
        total_elapsed < Duration::from_secs(10),
        "200+ virtual-node handler_coverage exceeded 10s budget: {} ms",
        total_elapsed.as_millis()
    );
}
