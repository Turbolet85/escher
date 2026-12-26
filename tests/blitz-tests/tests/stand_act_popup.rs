//! What the driver's verbs do to a select's open list, in both layout modes through `Session::run`.
//! On the stand's `select#flight-type`: a `click` opens it, its diff naming the rows' `bounds`; a
//! `click` on a row is accepted and the next snapshot reads its value; `press enter`, `arrow-down`,
//! `enter` chooses by key; `press escape` closes with the value unchanged, the rows back at the
//! select's client rect, the Tab walk holding. A closed option stays refused `covered`; a row past a
//! long list's scrollport is refused `off-screen` until `scroll` brings it in; a button under the
//! list is refused `covered`. `type` leaves no list open; `screenshot` of a row crops to it and
//! changes nothing; `lint` reads no `overlap` on a row, the planted pair still reading; the open
//! screen stays under the text budget; every actionable element stays keyed; two `click`s on one
//! point open and close, each focusing; the `VirtualClock` stays where it was; and a `press` in the
//! open list returns the highlight's move in its diff, one row reading `highlighted`. A failure
//! message carries the layout mode and a row index, never an id or what a screen reads.

use dioxus::prelude::*;
use dioxus_native_dom::{Reading, SNAPSHOT_TEXT_BUDGET};
use escher_driver::{Cause, Defect, Finding, Outcome, Reason, Session};
use seven_guis::stand::LeanTask;

mod fixtures;
mod session_common;
use session_common::{
    Acted, act, click, focused, hold, lint, linted, press, refused, refused_unchanged,
    screenshot_of, scroll, shot, snapshot, type_into,
};

fn flight(incremental: bool) -> Session {
    hold(LeanTask::FlightBooker, incremental).0
}

fn value(session: &Session, id: &str) -> Option<String> {
    session
        .harness()
        .doc
        .snapshot()
        .get(id)
        .and_then(|node| node.state.value.clone())
}

fn bounds(session: &Session, id: &str) -> Option<(f64, f64, f64, f64)> {
    let snapshot = session.harness().doc.snapshot();
    let node = snapshot.get(id)?;
    let read = node.bounds;
    Some((read.x, read.y, read.width, read.height))
}

fn differs(acted: &Acted, id: &str) -> Vec<Reading> {
    acted
        .diff
        .changed
        .iter()
        .find(|node| node.id == id)
        .map(|node| node.differs.clone())
        .unwrap_or_default()
}

const SELECT: &str = "flight-type";
const ROWS: [&str; 2] = ["flight-type-one-way", "flight-type-return"];

#[test]
fn a_click_opens_the_list_and_a_click_on_a_row_chooses_it() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = flight(incremental);
        let at_boot = bounds(&session, ROWS[1]);
        assert!(
            at_boot == bounds(&session, SELECT),
            "{mode}: a closed option reads its select's box"
        );
        let opened = act(&mut session, &click(SELECT))
            .unwrap_or_else(|| panic!("{mode}: the click is accepted"));
        assert!(opened.settled, "{mode}: the click settles");
        for (row, id) in ROWS.into_iter().enumerate() {
            assert!(
                differs(&opened, id).contains(&Reading::Bounds),
                "{mode}: row {row}: the diff names the row's bounds"
            );
        }
        assert!(
            bounds(&session, ROWS[1]) != bounds(&session, SELECT),
            "{mode}: an open row reads a box of its own"
        );
        let chosen = act(&mut session, &click(ROWS[1]))
            .unwrap_or_else(|| panic!("{mode}: the click on the row is accepted"));
        assert!(chosen.settled, "{mode}: the choice settles");
        assert!(
            differs(&chosen, SELECT).contains(&Reading::Value),
            "{mode}: the diff names the select's value"
        );
        assert!(
            differs(&chosen, ROWS[1]).contains(&Reading::Selected),
            "{mode}: the diff names the row's selection"
        );
        assert!(
            value(&session, SELECT).as_deref() == Some("return"),
            "{mode}: the next snapshot reads the choice"
        );
        assert!(
            focused(&session).0 == [SELECT],
            "{mode}: focus stays on the select"
        );
    }
}

#[test]
fn the_keys_alone_open_move_and_choose() {
    let keys = ["tab", "tab", "enter", "arrow-down", "enter"];
    assert_eq!(keys.len(), 5);
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = flight(incremental);
        for (row, key) in keys.into_iter().enumerate() {
            assert!(
                act(&mut session, &press(key, false)).is_some_and(|acted| acted.settled),
                "{mode}: row {row}: the press is accepted and settled"
            );
        }
        assert!(
            focused(&session).0 == [SELECT],
            "{mode}: the Tab walk reached the select"
        );
        assert!(
            value(&session, SELECT).as_deref() == Some("return"),
            "{mode}: the keys chose the row"
        );
    }
}

#[test]
fn escape_closes_with_the_value_unchanged_and_the_rows_back_at_the_selects_box() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = flight(incremental);
        let closed = session.harness().doc.snapshot();
        assert!(act(&mut session, &click(SELECT)).is_some(), "{mode}: opens");
        let shut = act(&mut session, &press("escape", false))
            .unwrap_or_else(|| panic!("{mode}: the press is accepted"));
        assert!(shut.settled, "{mode}: the press settles");
        assert!(
            value(&session, SELECT).as_deref() == Some("one-way"),
            "{mode}: the value stands"
        );
        for (row, id) in ROWS.into_iter().enumerate() {
            assert!(
                bounds(&session, id) == bounds(&session, SELECT),
                "{mode}: row {row}: back at the select's box"
            );
        }
        let after = session.harness().doc.snapshot();
        let mut diff = closed.diff(&after);
        diff.changed.retain(|node| node.id != SELECT);
        assert!(
            diff.added.is_empty() && diff.removed.is_empty() && diff.changed.is_empty(),
            "{mode}: past the select's focus the screen reads as at boot"
        );
    }
}

#[test]
fn a_closed_option_stays_refused_covered_and_changes_nothing() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = flight(incremental);
        let (cause, unchanged) = refused_unchanged(&mut session, &click(ROWS[1]));
        assert!(cause == Some(Cause::Covered), "{mode}: the cause");
        assert!(unchanged, "{mode}: the refused call changes nothing");
    }
}

/// A select of 40 rows, a button its list opens over, and a planted overlap apart from it.
fn long_page() -> Element {
    rsx! {
        div { id: "fx-root", style: "position: relative; width: 760px; height: 560px;",
            select { id: "fx-long",
                for row in 0..40 {
                    option { key: "{row}", id: "fx-row-{row}", value: "{row}", "Row {row}" }
                }
            }
            button {
                id: "fx-under",
                style: "position: absolute; left: 0; top: 60px;",
                "Under"
            }
            div {
                id: "fx-overlap-a",
                style: "position: absolute; left: 500px; top: 20px; width: 100px; height: 40px;",
            }
            div {
                id: "fx-overlap-b",
                style: "position: absolute; left: 560px; top: 40px; width: 100px; height: 40px;",
            }
        }
    }
}

fn hold_long(incremental: bool) -> Session {
    fixtures::hold("select", long_page, incremental)
}

#[test]
fn a_row_past_the_scrollport_is_off_screen_until_scroll_brings_it_in() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_long(incremental);
        assert!(
            act(&mut session, &click("fx-long")).is_some(),
            "{mode}: opens"
        );
        assert!(
            refused(&mut session, &click("fx-row-39")) == Some(Cause::OffScreen),
            "{mode}: a row past the scrollport is off-screen"
        );
        let scrolled = act(&mut session, &scroll("fx-row-39"))
            .unwrap_or_else(|| panic!("{mode}: the scroll is accepted"));
        assert!(
            scrolled.in_view == Some(true),
            "{mode}: the scroll brings the row in"
        );
        assert!(
            act(&mut session, &click("fx-row-39")).is_some(),
            "{mode}: the row then takes the click"
        );
        assert!(
            value(&session, "fx-long").as_deref() == Some("39"),
            "{mode}: and the select reads it"
        );
    }
}

#[test]
fn a_button_under_the_list_is_refused_covered() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_long(incremental);
        assert!(
            act(&mut session, &click("fx-under")).is_some(),
            "{mode}: the closed page's button takes a click"
        );
        assert!(
            act(&mut session, &click("fx-long")).is_some(),
            "{mode}: opens"
        );
        let (cause, unchanged) = refused_unchanged(&mut session, &click("fx-under"));
        assert!(cause == Some(Cause::Covered), "{mode}: the cause");
        assert!(unchanged, "{mode}: the refused call changes nothing");
    }
}

#[test]
fn type_leaves_no_list_open_and_chooses_by_its_text() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = flight(incremental);
        assert!(
            act(&mut session, &type_into(SELECT, "Return")).is_some(),
            "{mode}: a type on a closed select is accepted"
        );
        assert!(
            session.harness().base().open_select().is_none(),
            "{mode}: it opens nothing"
        );
        assert!(
            value(&session, SELECT).as_deref() == Some("return"),
            "{mode}: the text chose its option"
        );
        assert!(
            act(&mut session, &press("enter", false)).is_some(),
            "{mode}"
        );
        assert!(
            session.harness().base().open_select().is_some(),
            "{mode}: the fixture's list opens"
        );
        assert!(
            act(&mut session, &type_into(SELECT, "One")).is_some(),
            "{mode}: a type on an open select is accepted"
        );
        assert!(
            session.harness().base().open_select().is_none(),
            "{mode}: and closes its list"
        );
        assert!(
            value(&session, SELECT).as_deref() == Some("one-way"),
            "{mode}: the text chose its option"
        );
    }
}

#[test]
fn a_shot_of_a_row_crops_to_it_and_leaves_the_list_open() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = flight(incremental);
        assert!(act(&mut session, &click(SELECT)).is_some(), "{mode}: opens");
        let before = session.harness().doc.snapshot();
        let taken = shot(&mut session, &screenshot_of(ROWS[1]))
            .unwrap_or_else(|| panic!("{mode}: the shot is accepted"));
        let rect = bounds(&session, ROWS[1]).unwrap_or_else(|| panic!("{mode}: the row reads"));
        assert!(
            f64::from(taken.width) >= rect.2 && f64::from(taken.width) <= rect.2 + 2.0,
            "{mode}: the shot is the row's width"
        );
        assert!(
            f64::from(taken.height) >= rect.3 && f64::from(taken.height) <= rect.3 + 2.0,
            "{mode}: the shot is the row's height"
        );
        assert!(
            session.harness().base().open_select().is_some(),
            "{mode}: the list stands"
        );
        let after = session.harness().doc.snapshot();
        let diff = before.diff(&after);
        assert!(
            diff.added.is_empty() && diff.removed.is_empty() && diff.changed.is_empty(),
            "{mode}: the shot changes nothing"
        );
    }
}

#[test]
fn the_lint_reads_no_overlap_on_a_row_and_the_planted_pair_still_reads() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_long(incremental);
        assert!(
            act(&mut session, &click("fx-long")).is_some(),
            "{mode}: opens"
        );
        let findings =
            linted(&mut session, &lint()).unwrap_or_else(|| panic!("{mode}: the lint is accepted"));
        let overlaps: Vec<_> = findings
            .iter()
            .filter(|finding| finding.defect == Defect::Overlap)
            .collect();
        assert!(
            overlaps
                .iter()
                .all(|finding| !finding.id.starts_with("fx-row")),
            "{mode}: no row reads an overlap"
        );
        assert!(
            overlaps.iter().any(|finding| finding.id == "fx-overlap-a"),
            "{mode}: the planted pair still reads"
        );
        assert!(
            findings
                .iter()
                .any(|finding| finding.id == "fx-row-39" && finding.defect == Defect::OffScreen),
            "{mode}: a row past the scrollport keeps its other readings"
        );
    }
}

#[test]
fn the_open_screen_stays_under_its_budget_and_every_actionable_element_keyed() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = flight(incremental);
        let rows = [(false, 0), (true, 1)];
        assert_eq!(rows.len(), 2);
        for (open, row) in rows {
            assert!(
                session.harness().doc.unkeyed_actionable().is_empty(),
                "{mode}: row {row}: every actionable element reads a key"
            );
            assert!(
                session.harness().doc.snapshot().to_text().len() <= SNAPSHOT_TEXT_BUDGET,
                "{mode}: row {row}: the screen is under the budget"
            );
            assert!(
                session.harness().base().open_select().is_some() == open,
                "{mode}: row {row}: the fixture's state"
            );
            if !open {
                assert!(act(&mut session, &click(SELECT)).is_some(), "{mode}: opens");
            }
        }
    }
}

#[test]
fn two_clicks_on_one_point_open_and_close_each_focusing() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = flight(incremental);
        let time = session.harness().time();
        let rows = [(true, 0), (false, 1)];
        assert_eq!(rows.len(), 2);
        for (stands, row) in rows {
            assert!(
                act(&mut session, &click(SELECT)).is_some(),
                "{mode}: row {row}: the click is accepted"
            );
            assert!(
                session.harness().base().open_select().is_some() == stands,
                "{mode}: row {row}: the list's state"
            );
            assert!(
                focused(&session).0 == [SELECT],
                "{mode}: row {row}: the click focuses"
            );
        }
        assert!(
            session.harness().time() == time,
            "{mode}: opening and closing moves no time"
        );
    }
}

#[test]
fn a_screen_read_after_a_step_reads_the_new_state_with_no_advance() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = flight(incremental);
        let answer = session.run(&click(SELECT));
        assert!(
            matches!(answer, Ok(Outcome::Acted { settled: true, .. })),
            "{mode}: the click settles"
        );
        assert!(
            bounds(&session, ROWS[0]) != bounds(&session, SELECT),
            "{mode}: the next read shows the rows"
        );
    }
}

/// The lines of the screen's text holding the `highlighted` token.
fn highlighted_lines(session: &mut Session) -> Vec<String> {
    match session.run(&snapshot()) {
        Ok(Outcome::Screen { text }) => text
            .lines()
            .filter(|line| line.split_whitespace().any(|word| word == "highlighted"))
            .map(str::to_string)
            .collect(),
        _ => panic!("the screen is read whole"),
    }
}

#[test]
fn a_press_in_an_open_list_returns_the_highlight_move_in_its_diff() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = flight(incremental);
        assert!(
            highlighted_lines(&mut session).is_empty(),
            "{mode}: a closed list highlights nothing"
        );
        assert!(
            act(&mut session, &click(SELECT)).is_some(),
            "{mode}: the click opens the list"
        );
        let open = highlighted_lines(&mut session);
        assert_eq!(open.len(), 1, "{mode}: one row reads highlighted");
        assert!(
            open[0].contains(&format!("id=\"{}\"", ROWS[0])),
            "{mode}: the chosen row is highlighted at opening"
        );
        let moved = act(&mut session, &press("arrow-down", false))
            .unwrap_or_else(|| panic!("{mode}: the press is accepted"));
        assert!(moved.settled, "{mode}: the press settles");
        for (row, id) in ROWS.into_iter().enumerate() {
            assert!(
                differs(&moved, id).contains(&Reading::Highlighted),
                "{mode}: row {row}: the diff names the row's highlight"
            );
        }
        let highlighted: Vec<&str> = moved
            .diff
            .changed
            .iter()
            .filter(|node| node.state.highlighted)
            .map(|node| node.id.as_str())
            .collect();
        assert_eq!(
            highlighted,
            [ROWS[1]],
            "{mode}: the new row reads highlighted"
        );
        let after = highlighted_lines(&mut session);
        assert_eq!(after.len(), 1, "{mode}: still one row reads highlighted");
        assert!(
            after[0].contains(&format!("id=\"{}\"", ROWS[1])),
            "{mode}: the token moved to the new row"
        );
        assert!(
            act(&mut session, &press("escape", false)).is_some(),
            "{mode}: escape is accepted"
        );
        assert!(
            highlighted_lines(&mut session).is_empty(),
            "{mode}: a closed list highlights nothing again"
        );
    }
}

/// Runs both `Session::lint()` and the `lint` verb through `Session::run()`, asserting both
/// agree and returning the findings alongside the serialized wire JSON.
#[track_caller]
fn lint_both_and_json(session: &mut Session, at: &str) -> (Vec<Finding>, String) {
    let direct = session
        .lint()
        .unwrap_or_else(|_| panic!("{at}: Session::lint succeeds"));
    let outcome = session
        .run(&lint())
        .unwrap_or_else(|_| panic!("{at}: lint verb succeeds"));
    let json = outcome.to_json();
    let Outcome::Linted { findings: via_verb } = outcome else {
        panic!("{at}: lint verb returns Outcome::Linted");
    };
    assert_eq!(direct, via_verb, "{at}: Session::lint and lint verb match");
    (direct, json)
}

fn overlap_pairs(findings: &[Finding]) -> Vec<(String, String)> {
    findings
        .iter()
        .filter_map(|finding| match (&finding.defect, &finding.reason) {
            (Defect::Overlap, Reason::Overlap { other, .. }) => {
                Some((finding.id.clone(), other.clone()))
            }
            _ => None,
        })
        .collect()
}

fn active_alertdialog_scrim_page() -> Element {
    rsx! {
        div { id: "bg-shell", style: "position: relative; width: 760px; height: 560px; background: #ffffff;",
            header { id: "bg-header", style: "height: 60px; color: #000000; background: #ffffff;", "App Header" }
            main { id: "bg-main", style: "height: 400px; color: #000000; background: #ffffff;",
                p { id: "bg-copy", style: "margin: 0; color: #000000; background: #ffffff;", "Workspace summary" }
                button { id: "bg-action", style: "margin-top: 12px; color: #000000; background: #eeeeee;", "Apply" }
            }
            footer { id: "bg-footer", style: "height: 60px; color: #000000; background: #ffffff;", "Status Footer" }
        }
        div {
            id: "modal-scrim",
            role: "alertdialog",
            "aria-modal": "true",
            style: "position: fixed; left: 0; top: 0; width: 760px; height: 560px; background: #ffffff;",
            div {
                id: "modal-card",
                style: "position: absolute; left: 160px; top: 120px; width: 420px; height: 240px; background: #ffffff;",
                h2 { id: "modal-title", style: "margin: 0; color: #000000; background: #ffffff;", "Confirm promotion" }
                button { id: "modal-confirm", style: "margin-top: 16px; color: #000000; background: #eeeeee;", "Promote" }
            }
        }
    }
}

fn active_fixed_dialog_page() -> Element {
    rsx! {
        header { id: "bg-header", style: "height: 50px; color: #000000; background: #ffffff;", "Header" }
        main { id: "bg-main", style: "height: 360px; color: #000000; background: #ffffff;", "Main content" }
        footer { id: "bg-footer", style: "height: 50px; color: #000000; background: #ffffff;", "Footer" }
        div {
            id: "fixed-dialog",
            role: "dialog",
            "aria-modal": "true",
            style: "position: fixed; left: 20px; top: 20px; width: 360px; height: 220px; background: #ffffff;",
            p { id: "dialog-body", style: "margin: 0; color: #000000; background: #ffffff;", "Dialog copy" }
        }
    }
}

fn active_native_dialog_page() -> Element {
    rsx! {
        header { id: "bg-header", style: "height: 50px; color: #000000; background: #ffffff;", "Header" }
        main { id: "bg-main", style: "height: 360px; color: #000000; background: #ffffff;", "Main content" }
        footer { id: "bg-footer", style: "height: 50px; color: #000000; background: #ffffff;", "Footer" }
        dialog {
            id: "native-dialog",
            open: true,
            "aria-modal": "true",
            style: "position: fixed; left: 30px; top: 30px; width: 340px; height: 200px; background: #ffffff;",
            p { id: "native-body", style: "margin: 0; color: #000000; background: #ffffff;", "Native dialog" }
        }
    }
}

fn active_padded_aria_modal_page() -> Element {
    rsx! {
        main { id: "bg-main", style: "width: 760px; height: 480px; color: #000000; background: #ffffff;", "Main" }
        div {
            id: "padded-dialog",
            role: "dialog",
            "aria-modal": " true ",
            style: "position: fixed; left: 20px; top: 20px; width: 300px; height: 180px; background: #ffffff;",
            p { id: "padded-body", style: "margin: 0; color: #000000; background: #ffffff;", "Padded" }
        }
    }
}

fn active_backdrop_scrim_container_page() -> Element {
    rsx! {
        header { id: "bg-header", style: "height: 50px; color: #000000; background: #ffffff;", "Header" }
        main { id: "bg-main", style: "height: 360px; color: #000000; background: #ffffff;", "Main content" }
        footer { id: "bg-footer", style: "height: 50px; color: #000000; background: #ffffff;", "Footer" }
        div {
            id: "backdrop-scrim",
            style: "position: fixed; left: 0; top: 0; width: 760px; height: 560px; background: #ffffff;",
            div {
                id: "backdrop-center",
                style: "position: relative; left: 120px; top: 100px; width: 400px; height: 220px;",
                div {
                    id: "backdrop-dialog",
                    role: "dialog",
                    "aria-modal": "true",
                    style: "width: 400px; height: 220px; background: #ffffff;",
                    p { id: "backdrop-text", style: "margin: 0; color: #000000; background: #ffffff;", "Backdrop panel" }
                    button { id: "backdrop-ok", style: "margin-top: 12px; color: #000000; background: #eeeeee;", "OK" }
                }
            }
        }
    }
}

fn stacked_active_modals_page() -> Element {
    rsx! {
        main { id: "bg-main", style: "width: 760px; height: 480px; color: #000000; background: #ffffff;", "Main" }
        div {
            id: "outer-modal",
            role: "dialog",
            "aria-modal": "true",
            style: "position: fixed; left: 20px; top: 20px; width: 420px; height: 280px; background: #ffffff;",
            p { id: "outer-copy", style: "margin: 0; color: #000000; background: #ffffff;", "Outer dialog" }
            div {
                id: "nested-modal",
                role: "alertdialog",
                "aria-modal": "true",
                style: "position: fixed; left: 40px; top: 40px; width: 260px; height: 140px; background: #ffffff;",
                p { id: "nested-copy", style: "margin: 0; color: #000000; background: #ffffff;", "Nested confirm" }
            }
        }
        div {
            id: "sibling-modal",
            role: "alertdialog",
            "aria-modal": "true",
            style: "position: fixed; left: 60px; top: 60px; width: 280px; height: 160px; background: #ffffff;",
            p { id: "sibling-copy", style: "margin: 0; color: #000000; background: #ffffff;", "Sibling confirm" }
        }
    }
}

fn fixed_app_shell_with_modal_page() -> Element {
    rsx! {
        div {
            id: "app-shell",
            style: "position: fixed; left: 0; top: 0; width: 760px; height: 560px; background: #ffffff;",
            main {
                id: "shell-main",
                style: "position: relative; width: 760px; height: 560px;",
                div {
                    id: "bg-overlap-a",
                    style: "position: absolute; left: 20px; top: 20px; width: 120px; height: 40px; background: #dddddd;",
                }
                div {
                    id: "bg-overlap-b",
                    style: "position: absolute; left: 80px; top: 30px; width: 120px; height: 40px; background: #bbbbbb;",
                }
            }
            div {
                id: "shell-modal",
                role: "dialog",
                "aria-modal": "true",
                style: "position: fixed; left: 0; top: 0; width: 760px; height: 560px; background: #ffffff;",
                button { id: "shell-modal-ok", style: "color: #000000; background: #eeeeee;", "Close" }
            }
        }
    }
}

#[test]
fn modal_overlay_exempts_active_fixed_dialog_alertdialog_and_backdrop_scrim_from_background_overlap()
 {
    let zero_overlap_cases: [(&str, fn() -> Element, &[&str]); 6] = [
        (
            "alertdialog-scrim",
            active_alertdialog_scrim_page,
            &[
                "bg-header",
                "bg-main",
                "bg-footer",
                "modal-scrim",
                "modal-card",
            ],
        ),
        (
            "fixed-dialog",
            active_fixed_dialog_page,
            &["bg-header", "bg-main", "bg-footer", "fixed-dialog"],
        ),
        (
            "native-dialog",
            active_native_dialog_page,
            &["bg-header", "bg-main", "bg-footer", "native-dialog"],
        ),
        (
            "padded-aria-modal",
            active_padded_aria_modal_page,
            &["bg-main", "padded-dialog"],
        ),
        (
            "backdrop-scrim-container",
            active_backdrop_scrim_container_page,
            &[
                "bg-header",
                "bg-main",
                "bg-footer",
                "backdrop-scrim",
                "backdrop-dialog",
            ],
        ),
        (
            "stacked-modals",
            stacked_active_modals_page,
            &["bg-main", "outer-modal", "nested-modal", "sibling-modal"],
        ),
    ];

    for (case_name, app, required_ids) in zero_overlap_cases {
        let mut by_mode = Vec::new();
        for incremental in [false, true] {
            let at = format!("case={case_name} incremental={incremental}");
            let mut session = fixtures::hold("lint", app, incremental);
            let snap = session.harness().doc.snapshot();
            for id in required_ids {
                assert!(snap.get(id).is_some(), "{at}: fixture renders element");
            }
            let (findings, _) = lint_both_and_json(&mut session, &at);
            let overlaps = overlap_pairs(&findings);
            assert!(
                overlaps.is_empty(),
                "{at}: active modal overlay emits zero overlap findings"
            );
            by_mode.push(findings);
        }
        assert_eq!(
            by_mode[0], by_mode[1],
            "case={case_name}: full and incremental layout match"
        );
    }

    let mut shell_by_mode = Vec::new();
    for incremental in [false, true] {
        let at = format!("case=fixed-app-shell incremental={incremental}");
        let mut session = fixtures::hold("lint", fixed_app_shell_with_modal_page, incremental);
        let (findings, _) = lint_both_and_json(&mut session, &at);
        let overlaps = overlap_pairs(&findings);
        assert_eq!(
            overlaps,
            vec![("bg-overlap-a".to_string(), "bg-overlap-b".to_string())],
            "{at}: fixed app shell is not promoted and background overlap still fires"
        );
        shell_by_mode.push(findings);
    }
    assert_eq!(
        shell_by_mode[0], shell_by_mode[1],
        "case=fixed-app-shell: full and incremental layout match"
    );
}

fn intra_modal_overlap_page() -> Element {
    rsx! {
        main { id: "bg-main", style: "width: 760px; height: 480px; color: #000000; background: #ffffff;", "Main" }
        div {
            id: "active-modal",
            role: "dialog",
            "aria-modal": "true",
            style: "position: fixed; left: 0; top: 0; width: 760px; height: 560px; background: #ffffff;",
            div {
                id: "modal-overlap-a",
                style: "position: absolute; left: 40px; top: 40px; width: 120px; height: 40px; background: #dddddd;",
            }
            div {
                id: "modal-overlap-b",
                style: "position: absolute; left: 90px; top: 50px; width: 120px; height: 40px; background: #bbbbbb;",
            }
        }
    }
}

fn non_modal_fixed_toast_page() -> Element {
    rsx! {
        main { id: "bg-main", style: "width: 760px; height: 480px; color: #000000; background: #ffffff;", "Main" }
        div {
            id: "fixed-toast",
            style: "position: fixed; left: 20px; top: 20px; width: 220px; height: 80px; background: #eeeeee;",
            "Toast"
        }
    }
}

fn dialog_without_aria_modal_page() -> Element {
    rsx! {
        main { id: "bg-main", style: "width: 760px; height: 480px; color: #000000; background: #ffffff;", "Main" }
        div {
            id: "dialog-no-modal",
            role: "dialog",
            style: "position: fixed; left: 20px; top: 20px; width: 220px; height: 80px; background: #eeeeee;",
            "Non-modal"
        }
    }
}

fn dialog_aria_modal_false_page() -> Element {
    rsx! {
        main { id: "bg-main", style: "width: 760px; height: 480px; color: #000000; background: #ffffff;", "Main" }
        div {
            id: "dialog-false",
            role: "dialog",
            "aria-modal": "false",
            style: "position: fixed; left: 20px; top: 20px; width: 220px; height: 80px; background: #eeeeee;",
            "False"
        }
    }
}

fn dialog_aria_modal_upper_page() -> Element {
    rsx! {
        main { id: "bg-main", style: "width: 760px; height: 480px; color: #000000; background: #ffffff;", "Main" }
        div {
            id: "dialog-upper",
            role: "dialog",
            "aria-modal": "TRUE",
            style: "position: fixed; left: 20px; top: 20px; width: 220px; height: 80px; background: #eeeeee;",
            "Upper"
        }
    }
}

const ADVERSARIAL_MODAL_SENTINEL: &str = "MODAL_SENTINEL_UNTRUSTED_ATTR";

fn dialog_aria_modal_adversarial_page() -> Element {
    let payload = format!("{}{}", ADVERSARIAL_MODAL_SENTINEL, "x".repeat(4096));
    rsx! {
        main { id: "bg-main", style: "width: 760px; height: 480px; color: #000000; background: #ffffff;", "Main" }
        div {
            id: "dialog-adversarial",
            role: "dialog",
            "aria-modal": "{payload}",
            style: "position: fixed; left: 20px; top: 20px; width: 220px; height: 80px; background: #eeeeee;",
            "Adversarial"
        }
    }
}

fn plain_div_aria_modal_page() -> Element {
    rsx! {
        main { id: "bg-main", style: "width: 760px; height: 480px; color: #000000; background: #ffffff;", "Main" }
        div {
            id: "plain-div-modal",
            "aria-modal": "true",
            style: "position: fixed; left: 20px; top: 20px; width: 220px; height: 80px; background: #eeeeee;",
            "Div"
        }
    }
}

fn region_aria_modal_page() -> Element {
    rsx! {
        main { id: "bg-main", style: "width: 760px; height: 480px; color: #000000; background: #ffffff;", "Main" }
        section {
            id: "region-modal",
            role: "region",
            "aria-label": "Banner",
            "aria-modal": "true",
            style: "position: fixed; left: 20px; top: 20px; width: 220px; height: 80px; background: #eeeeee;",
            "Region"
        }
    }
}

fn scrim_display_none_dialog_page() -> Element {
    rsx! {
        main { id: "bg-main", style: "width: 760px; height: 480px; color: #000000; background: #ffffff;", "Main" }
        div {
            id: "scrim-display-none",
            style: "position: fixed; left: 20px; top: 20px; width: 240px; height: 120px; background: #eeeeee;",
            div {
                id: "gone-dialog",
                role: "dialog",
                "aria-modal": "true",
                style: "display: none; width: 180px; height: 80px;",
                "Gone"
            }
        }
    }
}

fn scrim_visibility_hidden_dialog_page() -> Element {
    rsx! {
        main { id: "bg-main", style: "width: 760px; height: 480px; color: #000000; background: #ffffff;", "Main" }
        div {
            id: "scrim-vis-hidden",
            style: "position: fixed; left: 20px; top: 20px; width: 240px; height: 120px; background: #eeeeee;",
            div {
                id: "vis-hidden-dialog",
                role: "dialog",
                "aria-modal": "true",
                style: "visibility: hidden; width: 180px; height: 80px;",
                "Invisible"
            }
        }
    }
}

fn hidden_attr_display_block_dialog_page() -> Element {
    rsx! {
        main { id: "bg-main", style: "width: 760px; height: 480px; color: #000000; background: #ffffff;", "Main" }
        div {
            id: "hidden-override-dialog",
            role: "dialog",
            "aria-modal": "true",
            hidden: true,
            style: "display: block; position: fixed; left: 20px; top: 20px; width: 220px; height: 80px; background: #eeeeee;",
            "Hidden override"
        }
    }
}

fn scrim_inert_dialog_page() -> Element {
    rsx! {
        main { id: "bg-main", style: "width: 760px; height: 480px; color: #000000; background: #ffffff;", "Main" }
        div {
            id: "scrim-inert",
            style: "position: fixed; left: 20px; top: 20px; width: 240px; height: 120px; background: #eeeeee;",
            div {
                id: "inert-dialog",
                role: "dialog",
                "aria-modal": "true",
                "inert": "true",
                style: "width: 180px; height: 80px;",
                "Inert"
            }
        }
    }
}

fn aria_hidden_dialog_page() -> Element {
    rsx! {
        main { id: "bg-main", style: "width: 760px; height: 480px; color: #000000; background: #ffffff;", "Main" }
        div {
            id: "aria-hidden-dialog",
            role: "dialog",
            "aria-modal": "true",
            "aria-hidden": "true",
            style: "position: fixed; left: 20px; top: 20px; width: 220px; height: 80px; background: #eeeeee;",
            "Aria hidden"
        }
    }
}

fn scrim_zero_size_dialog_page() -> Element {
    rsx! {
        main { id: "bg-main", style: "width: 760px; height: 480px; color: #000000; background: #ffffff;", "Main" }
        div {
            id: "scrim-zero",
            style: "position: fixed; left: 20px; top: 20px; width: 240px; height: 120px; background: #eeeeee;",
            div {
                id: "zero-dialog",
                role: "dialog",
                "aria-modal": "true",
                style: "width: 0; height: 0; padding: 0; border: 0;",
            }
        }
    }
}

#[test]
fn modal_overlay_enforces_intra_modal_and_non_modal_overlaps_and_rejects_invalid_or_hidden_modals()
{
    let mut intra_by_mode = Vec::new();
    for incremental in [false, true] {
        let at = format!("case=intra-modal incremental={incremental}");
        let mut session = fixtures::hold("lint", intra_modal_overlap_page, incremental);
        let (findings, _) = lint_both_and_json(&mut session, &at);
        let overlaps = overlap_pairs(&findings);
        assert_eq!(
            overlaps,
            vec![("modal-overlap-a".to_string(), "modal-overlap-b".to_string())],
            "{at}: intra-modal overlap remains flagged while background overlap is exempt"
        );
        intra_by_mode.push(findings);
    }
    assert_eq!(
        intra_by_mode[0], intra_by_mode[1],
        "case=intra-modal: full and incremental layout match"
    );

    let must_flag_cases: [(&str, fn() -> Element, &str); 13] = [
        ("fixed-toast", non_modal_fixed_toast_page, "fixed-toast"),
        (
            "dialog-no-aria-modal",
            dialog_without_aria_modal_page,
            "dialog-no-modal",
        ),
        (
            "dialog-aria-modal-false",
            dialog_aria_modal_false_page,
            "dialog-false",
        ),
        (
            "dialog-aria-modal-upper",
            dialog_aria_modal_upper_page,
            "dialog-upper",
        ),
        (
            "dialog-aria-modal-adversarial",
            dialog_aria_modal_adversarial_page,
            "dialog-adversarial",
        ),
        (
            "plain-div-aria-modal",
            plain_div_aria_modal_page,
            "plain-div-modal",
        ),
        ("region-aria-modal", region_aria_modal_page, "region-modal"),
        (
            "scrim-display-none-dialog",
            scrim_display_none_dialog_page,
            "scrim-display-none",
        ),
        (
            "scrim-visibility-hidden-dialog",
            scrim_visibility_hidden_dialog_page,
            "scrim-vis-hidden",
        ),
        (
            "hidden-attr-display-block-dialog",
            hidden_attr_display_block_dialog_page,
            "hidden-override-dialog",
        ),
        ("scrim-inert-dialog", scrim_inert_dialog_page, "scrim-inert"),
        (
            "aria-hidden-dialog",
            aria_hidden_dialog_page,
            "aria-hidden-dialog",
        ),
        (
            "scrim-zero-size-dialog",
            scrim_zero_size_dialog_page,
            "scrim-zero",
        ),
    ];

    for (case_name, app, expected_other) in must_flag_cases {
        let mut by_mode = Vec::new();
        for incremental in [false, true] {
            let at = format!("case={case_name} incremental={incremental}");
            let mut session = fixtures::hold("lint", app, incremental);
            let (findings, json) = lint_both_and_json(&mut session, &at);
            assert!(
                !json.contains(ADVERSARIAL_MODAL_SENTINEL),
                "{at}: raw attribute text never leaks into lint JSON"
            );
            let overlaps = overlap_pairs(&findings);
            assert!(
                overlaps
                    .iter()
                    .any(|(earlier, later)| earlier == "bg-main" && later == expected_other),
                "{at}: non-modal, invalid, or hidden overlay remains flagged as overlap"
            );
            by_mode.push(findings);
        }
        assert_eq!(
            by_mode[0], by_mode[1],
            "case={case_name}: full and incremental layout match"
        );
    }
}

const BG_TEXT_SENTINEL: &str = "BG_CONTRAST_SENTINEL_COPY";
const MODAL_TEXT_SENTINEL: &str = "MODAL_CONTRAST_SENTINEL_COPY";

fn non_overlap_defects_inside_and_outside_modal_page() -> Element {
    rsx! {
        main {
            id: "bg-main",
            style: "position: relative; width: 760px; height: 560px; background: #ffffff;",
            div {
                id: "bg-clip-box",
                style: "position: absolute; left: 20px; top: 20px; width: 100px; height: 40px; overflow: hidden;",
                div { id: "bg-clipped", style: "width: 200px; height: 20px;" }
            }
            p {
                id: "bg-truncated",
                style: "position: absolute; left: 20px; top: 80px; width: 80px; margin: 0; white-space: nowrap; overflow: hidden; color: #000000; background: #ffffff;",
                "A background line much wider than its box"
            }
            div {
                id: "bg-offscreen",
                style: "position: absolute; left: 820px; top: 80px; width: 50px; height: 20px;",
            }
            button {
                id: "bg-zero",
                style: "position: absolute; left: 140px; top: 80px; width: 0; height: 0; padding: 0; border: 0;",
                "Bg"
            }
            p {
                id: "bg-low-contrast",
                style: "position: absolute; left: 220px; top: 80px; margin: 0; color: #999999; background: #ffffff;",
                "{BG_TEXT_SENTINEL}"
            }
        }
        div {
            id: "active-modal",
            role: "dialog",
            "aria-modal": "true",
            style: "position: fixed; left: 0; top: 0; width: 760px; height: 560px; background: #ffffff;",
            div {
                id: "modal-clip-box",
                style: "position: absolute; left: 20px; top: 200px; width: 100px; height: 40px; overflow: hidden;",
                div { id: "modal-clipped", style: "width: 200px; height: 20px;" }
            }
            p {
                id: "modal-truncated",
                style: "position: absolute; left: 20px; top: 280px; width: 80px; margin: 0; white-space: nowrap; overflow: hidden; color: #000000; background: #ffffff;",
                "A modal line much wider than its box"
            }
            div {
                id: "modal-offscreen",
                style: "position: absolute; left: 820px; top: 280px; width: 50px; height: 20px;",
            }
            button {
                id: "modal-zero",
                style: "position: absolute; left: 140px; top: 280px; width: 0; height: 0; padding: 0; border: 0;",
                "Md"
            }
            p {
                id: "modal-low-contrast",
                style: "position: absolute; left: 220px; top: 280px; margin: 0; color: #999999; background: #ffffff;",
                "{MODAL_TEXT_SENTINEL}"
            }
        }
    }
}

#[test]
fn modal_overlay_preserves_all_non_overlap_defects_inside_and_outside_modal() {
    let expected = [
        ("bg-clipped", Defect::Clipped),
        ("bg-truncated", Defect::Truncated),
        ("bg-offscreen", Defect::OffScreen),
        ("bg-zero", Defect::ZeroSize),
        ("bg-low-contrast", Defect::Contrast),
        ("modal-clipped", Defect::Clipped),
        ("modal-truncated", Defect::Truncated),
        ("modal-offscreen", Defect::OffScreen),
        ("modal-zero", Defect::ZeroSize),
        ("modal-low-contrast", Defect::Contrast),
    ];
    let mut by_mode = Vec::new();
    for incremental in [false, true] {
        let at = format!("incremental={incremental}");
        let mut session = fixtures::hold(
            "lint",
            non_overlap_defects_inside_and_outside_modal_page,
            incremental,
        );
        let (findings, json) = lint_both_and_json(&mut session, &at);
        assert!(
            overlap_pairs(&findings).is_empty(),
            "{at}: active modal overlay produces zero overlap findings"
        );
        let pairs: Vec<(&str, Defect)> = findings
            .iter()
            .map(|finding| (finding.id.as_str(), finding.defect))
            .collect();
        assert_eq!(
            pairs, expected,
            "{at}: all five non-overlap defects remain enforced inside and outside modal"
        );
        assert!(
            !json.contains(BG_TEXT_SENTINEL)
                && !json.contains(MODAL_TEXT_SENTINEL)
                && !json.contains("aria-modal"),
            "{at}: lint JSON carries closed words, ids, and numbers only"
        );
        by_mode.push(findings);
    }
    assert_eq!(
        by_mode[0], by_mode[1],
        "full and incremental layout match on non-overlap defects"
    );
}

fn fixed_body_single_child_modal_page() -> Element {
    rsx! {
        style {
            "body {{ position: fixed; left: 0; top: 0; width: 400px; height: 240px; margin: 0; background: #ffffff; }} #main {{ width: 400px; height: 240px; }}"
        }
        div {
            id: "only-modal",
            role: "dialog",
            "aria-modal": "true",
            style: "position: fixed; left: 20px; top: 20px; width: 160px; height: 80px; background: #ffffff;",
            p { id: "only-modal-copy", style: "margin: 0; color: #000000; background: #ffffff;", "Modal copy" }
        }
    }
}

#[test]
fn modal_overlay_does_not_promote_single_child_fixed_body_to_scrim() {
    let mut by_mode = Vec::new();
    for incremental in [false, true] {
        let at = format!("case=fixed-body-scrim incremental={incremental}");
        let mut session = fixtures::hold("lint", fixed_body_single_child_modal_page, incremental);
        {
            let mut doc = session.harness_mut().base_mut();
            let html_id = doc.root_element().id;
            let body_id = doc
                .get_node(html_id)
                .expect("html element exists")
                .children
                .iter()
                .copied()
                .find(|&child_id| {
                    doc.get_node(child_id)
                        .and_then(|node| node.element_data())
                        .is_some_and(|el| &*el.name.local == "body")
                })
                .expect("body element exists");

            let mut mutator = doc.mutate();
            let id_attr = blitz_dom::QualName::new(None, markup5ever::ns!(), "id".into());
            let style_attr = blitz_dom::QualName::new(None, markup5ever::ns!(), "style".into());
            mutator.set_attribute(body_id, id_attr.clone(), "fixed-body");

            let div_name = blitz_dom::QualName::new(None, markup5ever::ns!(html), "div".into());
            let outside_id = mutator.create_element(
                div_name,
                vec![
                    blitz_dom::Attribute {
                        name: id_attr,
                        value: "outside-body".to_string(),
                    },
                    blitz_dom::Attribute {
                        name: style_attr,
                        value: "position: fixed; left: 0; top: 0; width: 200px; height: 100px; background: #eeeeee;"
                            .to_string(),
                    },
                ],
            );
            mutator.append_children(html_id, &[outside_id]);
        }
        let _ = session.harness_mut().settle();

        let snap = session.harness().doc.snapshot();
        let fixed_body = snap
            .get("fixed-body")
            .unwrap_or_else(|| panic!("{at}: #fixed-body exists in snapshot"));
        assert_eq!(
            fixed_body.children.len(),
            1,
            "{at}: #fixed-body must have exactly one child (#main)"
        );
        assert_eq!(
            fixed_body.children[0].id, "main",
            "{at}: #fixed-body single child must be #main"
        );
        assert_eq!(
            fixed_body.children[0].children.len(),
            1,
            "{at}: #main must hold only #only-modal"
        );
        assert_eq!(
            fixed_body.children[0].children[0].id, "only-modal",
            "{at}: #main single child must be #only-modal"
        );
        assert!(
            snap.get("outside-body").is_some(),
            "{at}: #outside-body sibling exists in snapshot"
        );
        assert!(
            snap.get("only-modal").is_some(),
            "{at}: #only-modal exists in snapshot"
        );

        let (findings, _) = lint_both_and_json(&mut session, &at);
        let overlaps = overlap_pairs(&findings);
        assert!(
            overlaps.contains(&("fixed-body".to_string(), "outside-body".to_string())),
            "{at}: single-child fixed body must not be promoted to modal scrim"
        );
        assert!(
            !overlaps
                .iter()
                .any(|(a, b)| a == "only-modal" || b == "only-modal"),
            "{at}: active modal dialog itself remains exempt from overlap with #outside-body"
        );
        by_mode.push(findings);
    }
    assert_eq!(
        by_mode[0], by_mode[1],
        "case=fixed-body-scrim: full and incremental layout match"
    );
}
