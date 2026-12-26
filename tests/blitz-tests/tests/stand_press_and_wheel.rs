//! End-to-end cross-layout integration tests for `v050-13`:
//! - Extended `press`: single non-control Unicode characters (`a`, `+`, `-`, `0`, `é`), `Alt`
//!   chords (`--alt`), `Shift`/`Ctrl`/`Alt` modifier combinations, C0/DEL/C1 control-byte
//!   rejection returning uncoloured zero-ESC `malformed` refusals that never echo key bytes,
//!   `<select>` typeahead triggered by plain chars but not by `Alt` chords, masked password
//!   recording (`*` when accepted, `masked` when refused) with deterministic replay and zero
//!   secret bytes on disk, and zero key bytes in tracing spans or stderr at `RUST_LOG=trace`.
//! - Dedicated 18th verb `wheel` (ordered after `drag` and before `help`): pointer-anchored
//!   wheel dispatch on scrollable containers and `onwheel` canvas surfaces with modifiers,
//!   scroll-offset viewport-to-page coordinate accuracy, open `<select>` list scrolling and
//!   outside-list closing, smooth-scroll cancellation, `inert` subtree parity, out-of-viewport
//!   `off-screen` and out-of-bound `malformed` refusals (uncoloured, zero ESC, zero side
//!   effects), `VirtualClock` invariance, and CLI / Unix socket (`SOCKET_DIR = "st-pw"`) / MCP
//!   recording and replay parity across both layout modes.

use std::io;
use std::process::Command;
#[cfg(unix)]
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
#[cfg(unix)]
use std::time::Duration;

use blitz_dom::ScrollBehavior;
use dioxus::prelude::*;
use dioxus_elements::geometry::WheelDelta;
use escher_driver::{
    Call, Cause, Check, MASKED_KEY_STAND_IN, MASKED_STAND_IN, Session, SessionError, VERBS,
    describe,
};
use seven_guis::stand;

mod session_common;
use session_common::{
    act, advance, centre, click, edges, mcp_tool_result, press, press_with_mods, refused_unchanged,
    serve_lines, snapshot, tool_call, wheel,
};

const APP: &str = "press-wheel";
#[cfg(unix)]
const SOCKET_DIR: &str = "st-pw";

fn mode_name(incremental: bool) -> &'static str {
    if incremental { "incremental" } else { "full" }
}

fn format_mods(mods: Modifiers) -> String {
    let shift = mods.contains(Modifiers::SHIFT);
    #[cfg(target_os = "macos")]
    let ctrl = mods.contains(Modifiers::META);
    #[cfg(not(target_os = "macos"))]
    let ctrl = mods.contains(Modifiers::CONTROL);
    let alt = mods.contains(Modifiers::ALT);
    format!(
        "{}{}{}",
        if shift { "S" } else { "-" },
        if ctrl { "C" } else { "-" },
        if alt { "A" } else { "-" },
    )
}

fn press_wheel_page() -> Element {
    let mut key_log = use_signal(String::new);
    let mut text_val = use_signal(String::new);
    let mut pw_val = use_signal(String::new);
    let mut choice = use_signal(|| "apple".to_string());
    let mut wheel_log = use_signal(String::new);
    let mut inert_wheels = use_signal(|| 0u32);

    rsx! {
        div {
            id: "pw-root",
            style: "position: relative; width: 780px; height: 1100px;",
            div {
                id: "pw-key-target",
                tabindex: "0",
                style: "position: absolute; left: 10px; top: 10px; width: 220px; height: 32px;",
                onkeydown: move |evt| {
                    let key_str = match evt.key() {
                        Key::Character(s) => s,
                        other => format!("{other:?}"),
                    };
                    key_log.set(format!("{}|{}", key_str, format_mods(evt.modifiers())));
                },
                "Key target"
            }
            p {
                id: "pw-key-log",
                style: "position: absolute; left: 240px; top: 10px; width: 260px; height: 32px;",
                "{key_log}"
            }
            input {
                id: "pw-text",
                r#type: "text",
                aria_label: "Plain text",
                value: "{text_val}",
                oninput: move |evt| text_val.set(evt.value()),
                style: "position: absolute; left: 10px; top: 50px; width: 180px; height: 28px;",
            }
            input {
                id: "pw-password",
                r#type: "password",
                aria_label: "Password",
                value: "{pw_val}",
                oninput: move |evt| pw_val.set(evt.value()),
                style: "position: absolute; left: 210px; top: 50px; width: 180px; height: 28px;",
            }
            select {
                id: "pw-select",
                aria_label: "Fruit",
                value: "{choice}",
                onchange: move |evt| choice.set(evt.value()),
                style: "position: absolute; left: 410px; top: 50px; width: 160px; height: 28px;",
                option { id: "pw-opt-apple", value: "apple", "Apple" }
                option { id: "pw-opt-banana", value: "banana", "Banana" }
                option { id: "pw-opt-cherry", value: "cherry", "Cherry" }
                for idx in 0..30 {
                    option {
                        key: "{idx}",
                        id: "pw-opt-extra-{idx}",
                        value: "extra-{idx}",
                        "Extra {idx}"
                    }
                }
            }
            div {
                id: "pw-scroller",
                style: "position: absolute; left: 10px; top: 100px; width: 200px; height: 120px; overflow-y: auto;",
                for row in 0..24 {
                    div {
                        key: "{row}",
                        id: "pw-row-{row}",
                        style: "height: 30px;",
                        "Row {row}"
                    }
                }
            }
            div {
                id: "pw-canvas",
                style: "position: absolute; left: 230px; top: 100px; width: 200px; height: 120px;",
                onwheel: move |evt| {
                    evt.prevent_default();
                    let (dx, dy) = match evt.delta() {
                        WheelDelta::Pixels(v) => (v.x.round() as i32, v.y.round() as i32),
                        WheelDelta::Lines(v) => (v.x.round() as i32, v.y.round() as i32),
                        WheelDelta::Pages(v) => (v.x.round() as i32, v.y.round() as i32),
                    };
                    wheel_log.set(format!("{dx},{dy}|{}", format_mods(evt.modifiers())));
                },
                "Wheel surface"
            }
            p {
                id: "pw-wheel-log",
                style: "position: absolute; left: 450px; top: 100px; width: 220px; height: 32px;",
                "{wheel_log}"
            }
            div {
                id: "pw-inert-wrap",
                "inert": "",
                style: "position: absolute; left: 450px; top: 140px; width: 160px; height: 80px; overflow-y: auto;",
                onwheel: move |_| inert_wheels += 1,
                for row in 0..10 {
                    div { key: "{row}", style: "height: 30px;", "Inert {row}" }
                }
            }
            p {
                id: "pw-inert-count",
                style: "position: absolute; left: 450px; top: 230px; width: 160px; height: 24px;",
                "inert={inert_wheels}"
            }
            div {
                id: "pw-lower-wheel",
                style: "position: absolute; left: 10px; top: 760px; width: 220px; height: 100px;",
                onwheel: move |evt| {
                    evt.prevent_default();
                    let (dx, dy) = match evt.delta() {
                        WheelDelta::Pixels(v) => (v.x.round() as i32, v.y.round() as i32),
                        WheelDelta::Lines(v) => (v.x.round() as i32, v.y.round() as i32),
                        WheelDelta::Pages(v) => (v.x.round() as i32, v.y.round() as i32),
                    };
                    wheel_log.set(format!("lower:{dx},{dy}|{}", format_mods(evt.modifiers())));
                },
                "Lower wheel surface"
            }
        }
    }
}

fn boot(incremental: bool) -> Session {
    Session::start(APP, move || {
        stand::boot_alone(press_wheel_page, || (), stand::options(incremental))
    })
    .expect("press-wheel session starts")
}

fn scroll_offset_y(session: &Session, id: &str) -> f64 {
    let harness = session.harness();
    let node = harness.node(&format!("#{id}"));
    harness
        .base()
        .get_node(node)
        .expect("node exists")
        .scroll_offset()
        .y
}

fn text_of(session: &Session, id: &str) -> String {
    session.harness().text_content(&format!("#{id}"))
}

#[test]
fn extended_press_single_chars_alt_chords_control_rejection_and_select_non_typeahead() {
    assert_eq!(VERBS.len(), 18, "verb table holds 18 verbs");
    assert_eq!(VERBS[13].name, "wheel", "wheel sits immediately after drag");
    assert_eq!(VERBS[17].name, "help", "help stays last");

    for incremental in [false, true] {
        let mode = mode_name(incremental);
        let mut session = boot(incremental);

        // 1. Focus key target and press single non-control chars + Shift/Ctrl/Alt chords.
        assert!(
            act(&mut session, &click("pw-key-target")).is_some_and(|a| a.settled),
            "{mode}: focus key target"
        );
        for (idx, (key, shift, ctrl, alt, expected)) in [
            ("a", false, false, false, "a|---"),
            ("+", false, false, false, "+|---"),
            ("-", false, false, false, "-|---"),
            ("0", false, false, false, "0|---"),
            ("é", false, false, false, "é|---"),
            ("a", false, false, true, "a|--A"),
            ("+", true, false, true, "+|S-A"),
            ("0", false, true, true, "0|-CA"),
            ("z", true, true, true, "z|SCA"),
        ]
        .into_iter()
        .enumerate()
        {
            let acted = act(&mut session, &press_with_mods(key, shift, ctrl, alt))
                .unwrap_or_else(|| panic!("{mode} row {idx}: press accepted"));
            assert!(acted.settled, "{mode} row {idx}: press settled");
            assert_eq!(
                text_of(&session, "pw-key-log"),
                expected,
                "{mode} row {idx}: key + modifier reading"
            );
        }

        // 2. Single-character press types into a focused text input.
        assert!(
            act(&mut session, &click("pw-text")).is_some_and(|a| a.settled),
            "{mode}: focus text input"
        );
        for ch in ["a", "+", "0", "é"] {
            assert!(
                act(&mut session, &press(ch, false)).is_some_and(|a| a.settled),
                "{mode}: text input char press"
            );
        }
        let val = session
            .harness()
            .doc
            .snapshot()
            .get("pw-text")
            .and_then(|n| n.state.value.clone());
        assert_eq!(
            val.as_deref(),
            Some("a+0é"),
            "{mode}: text input received pressed characters"
        );

        // 3. C0 / DEL / C1 controls, empty string, and multi-char non-named strings refuse cleanly.
        let rejected = [
            "",
            "ab",
            "secret-xyz",
            "\0",
            "\n",
            "\r",
            "\t",
            "\x1b",
            "\x1f",
            "\x7f",
            "\u{80}",
            "\u{9f}",
        ];
        for (idx, bad_key) in rejected.into_iter().enumerate() {
            let call = press(bad_key, false);
            let (cause, unchanged) = refused_unchanged(&mut session, &call);
            assert_eq!(
                cause,
                Some(Cause::Malformed),
                "{mode} bad key {idx}: refused malformed"
            );
            assert!(unchanged, "{mode} bad key {idx}: session unchanged");
            let json = session.run(&call).expect_err("bad key refused").to_json();
            assert!(
                !json.contains('\u{1b}') && !json.contains('\n'),
                "{mode} bad key {idx}: uncoloured zero-ESC single-line refusal"
            );
            if !bad_key.is_empty() {
                assert!(
                    !json.contains(bad_key),
                    "{mode} bad key {idx}: refusal never echoes key bytes"
                );
            }
        }

        // 4. `<select>` typeahead: plain char selects Banana; Alt chord does NOT trigger typeahead.
        assert!(
            act(&mut session, &click("pw-select")).is_some_and(|a| a.settled),
            "{mode}: open select"
        );
        // Close popup leaving focus on `<select>`.
        assert!(
            act(&mut session, &press("escape", false)).is_some_and(|a| a.settled),
            "{mode}: close select popup"
        );
        let select_val = |s: &Session| {
            s.harness()
                .doc
                .snapshot()
                .get("pw-select")
                .and_then(|n| n.state.value.clone())
        };
        assert_eq!(select_val(&session).as_deref(), Some("apple"));
        assert!(
            act(&mut session, &press_with_mods("b", false, false, true)).is_some_and(|a| a.settled),
            "{mode}: Alt+b accepted on select"
        );
        assert_eq!(
            select_val(&session).as_deref(),
            Some("apple"),
            "{mode}: Alt+b does NOT trigger select typeahead"
        );
        assert!(
            act(&mut session, &press("b", false)).is_some_and(|a| a.settled),
            "{mode}: plain b accepted on select"
        );
        assert_eq!(
            select_val(&session).as_deref(),
            Some("banana"),
            "{mode}: plain b triggers select typeahead"
        );
    }
}

#[cfg(unix)]
fn record_calls(
    dir: &std::path::Path,
    boot_fn: impl FnOnce() -> Session,
    calls: &[Call],
    mode: &str,
) -> Vec<u8> {
    let _ = std::fs::remove_dir_all(dir);
    {
        let mut session = boot_fn()
            .recording_into(dir)
            .unwrap_or_else(|e| panic!("{mode}: recording starts: {e:?}"));
        for call in calls {
            let _ = session.run(call);
        }
        assert!(!session.recording_failed(), "{mode}: recording stands");
    }
    let bytes = std::fs::read(dir.join("check-1.json"))
        .unwrap_or_else(|e| panic!("{mode}: read recorded check: {e:?}"));
    let _ = std::fs::remove_dir_all(dir);
    bytes
}

#[cfg(unix)]
#[test]
fn extended_press_masked_password_recording_replay_and_zero_secret_bytes() {
    use session_common::state_dir;

    for incremental in [false, true] {
        let mode = mode_name(incremental);
        let dir = state_dir(&format!("pw-mask-{}", if incremental { "i" } else { "f" }));
        let calls = [
            click("pw-password"),
            press("Q", false),
            press("7", false),
            press("space", false),
            press("backspace", false),
            press("secret-pw-9Kx", false),
            press("\x1b", false),
            snapshot(),
        ];
        let bytes = record_calls(&dir, || boot(incremental), &calls, mode);
        let text = std::str::from_utf8(&bytes).expect("check is utf8");
        assert!(
            !text.contains("\"Q\"")
                && !text.contains("\"7\"")
                && !text.contains("secret-pw-9Kx")
                && !text.contains("\\u001b")
                && !text.contains('\u{1b}'),
            "{mode}: zero secret key bytes persisted in kept check"
        );
        assert!(
            text.contains(&format!(
                r#""tool":"press","arguments":{{"key":"{MASKED_KEY_STAND_IN}"}},"masked":true,"accepted":true"#
            )),
            "{mode}: accepted masked presses use MASKED_KEY_STAND_IN"
        );
        assert!(
            text.contains(&format!(
                r#""tool":"press","arguments":{{"key":"{MASKED_STAND_IN}"}},"masked":true,"accepted":false"#
            )),
            "{mode}: refused masked presses use MASKED_STAND_IN"
        );

        let check = Check::from_bytes(&bytes).expect("recorded check parses");
        assert_eq!(check.steps().len(), calls.len());
        assert!(check.steps()[1].masked() && check.steps()[1].accepted());
        assert!(check.steps()[2].masked() && check.steps()[2].accepted());
        assert!(check.steps()[3].masked() && check.steps()[3].accepted());
        assert!(!check.steps()[4].masked() && check.steps()[4].accepted());
        assert!(check.steps()[5].masked() && !check.steps()[5].accepted());
        assert!(check.steps()[6].masked() && !check.steps()[6].accepted());

        let replay = check.replay(&mut boot(incremental));
        assert!(
            replay.holds() && replay.ran() == calls.len(),
            "{mode}: masked press check replays deterministically: {replay:?}"
        );
    }
}

#[test]
fn wheel_verb_scroll_onwheel_modifiers_select_smooth_scroll_inert_and_clock_invariance() {
    for incremental in [false, true] {
        let mode = mode_name(incremental);
        let mut session = boot(incremental);
        assert_eq!(session.harness().time(), 0.0, "{mode}: clock starts at 0.0");

        // 1. Scrollable container responds to pointer-anchored wheel (negative dy scrolls down).
        let scroller_pt = centre(&session, "pw-scroller");
        assert_eq!(scroll_offset_y(&session, "pw-scroller"), 0.0);
        let acted = act(
            &mut session,
            &wheel(
                scroller_pt.0 as i64,
                scroller_pt.1 as i64,
                None,
                Some(-120),
                false,
                false,
                false,
            ),
        )
        .unwrap_or_else(|| panic!("{mode}: wheel over scroller accepted"));
        assert!(acted.settled, "{mode}: wheel over scroller settled");
        let after_down = scroll_offset_y(&session, "pw-scroller");
        assert!(
            after_down > 0.0,
            "{mode}: negative dy scrolled container down ({after_down})"
        );
        assert_eq!(
            session.harness().time(),
            0.0,
            "{mode}: wheel preserves VirtualClock invariance"
        );

        // 2. Canvas/surface `onwheel` receives exact `(dx, dy)` and `shift`/`ctrl`/`alt` modifiers.
        let canvas_pt = centre(&session, "pw-canvas");
        let acted = act(
            &mut session,
            &wheel(
                canvas_pt.0 as i64,
                canvas_pt.1 as i64,
                Some(25),
                Some(-80),
                true,
                true,
                true,
            ),
        )
        .unwrap_or_else(|| panic!("{mode}: wheel over canvas accepted"));
        assert!(acted.settled, "{mode}: wheel over canvas settled");
        assert_eq!(
            text_of(&session, "pw-wheel-log"),
            "25,-80|SCA",
            "{mode}: onwheel received exact delta and all modifiers"
        );
        // Omitting dy defaults dy to 0.
        assert!(
            act(
                &mut session,
                &wheel(
                    canvas_pt.0 as i64,
                    canvas_pt.1 as i64,
                    Some(-40),
                    None,
                    false,
                    false,
                    true,
                ),
            )
            .is_some_and(|a| a.settled),
            "{mode}: dx-only wheel accepted"
        );
        assert_eq!(
            text_of(&session, "pw-wheel-log"),
            "-40,0|--A",
            "{mode}: dx-only wheel defaulted dy to 0 with alt"
        );

        // 3. `inert` subtree parity: wheel over inert element dispatches nothing and scrolls nothing.
        let inert_pt = session.harness().center_of("#pw-inert-wrap");
        assert!(
            act(
                &mut session,
                &wheel(
                    inert_pt.0 as i64,
                    inert_pt.1 as i64,
                    None,
                    Some(-90),
                    false,
                    false,
                    false,
                ),
            )
            .is_some_and(|a| a.settled),
            "{mode}: wheel over inert settled"
        );
        assert_eq!(
            text_of(&session, "pw-inert-count"),
            "inert=0",
            "{mode}: inert element did not receive onwheel"
        );
        assert_eq!(
            scroll_offset_y(&session, "pw-inert-wrap"),
            0.0,
            "{mode}: inert container did not scroll"
        );
        // Wheel up to return root viewport scroll to top (inert subtree ignores positive dy too).
        assert!(
            act(
                &mut session,
                &wheel(
                    inert_pt.0 as i64,
                    inert_pt.1 as i64,
                    None,
                    Some(200),
                    false,
                    false,
                    false,
                ),
            )
            .is_some_and(|a| a.settled),
            "{mode}: return viewport scroll to top"
        );
        assert_eq!(
            text_of(&session, "pw-inert-count"),
            "inert=0",
            "{mode}: inert element still received no onwheel"
        );

        // 4. Open `<select>` list scrolling inside list & closing on outside wheel.
        assert!(
            act(&mut session, &click("pw-select")).is_some_and(|a| a.settled),
            "{mode}: open select list"
        );
        let list_view = session
            .harness()
            .base()
            .select_list_view()
            .expect("open select list view");
        let before_thumb_y = list_view.thumb.expect("scrollable select list thumb").y;
        let list_cx = (list_view.scrollport.x + list_view.scrollport.width / 2.0) as i64;
        let list_cy = (list_view.scrollport.y + list_view.scrollport.height / 2.0) as i64;
        assert!(
            act(
                &mut session,
                &wheel(list_cx, list_cy, None, Some(-80), false, false, false),
            )
            .is_some_and(|a| a.settled),
            "{mode}: wheel inside open select list accepted"
        );
        let after_list_view = session
            .harness()
            .base()
            .select_list_view()
            .expect("select list stays open after inside wheel");
        let after_thumb_y = after_list_view
            .thumb
            .expect("scrollable select list thumb after wheel")
            .y;
        assert!(
            after_thumb_y > before_thumb_y,
            "{mode}: wheel scrolled open select list (thumb y {before_thumb_y} -> {after_thumb_y})"
        );
        // Wheel outside the open select list closes it.
        assert!(
            act(
                &mut session,
                &wheel(15, 15, None, Some(-40), false, false, false),
            )
            .is_some_and(|a| a.settled),
            "{mode}: wheel outside select list accepted"
        );
        assert!(
            session.harness().base().open_select().is_none(),
            "{mode}: outside wheel closed open select list"
        );

        // 5. Smooth-scroll cancellation on wheel.
        let scroller_node = session.harness().node("#pw-scroller");
        session.harness_mut().base_mut().scroll_to(
            scroller_node,
            0.0,
            360.0,
            ScrollBehavior::Smooth,
        );
        assert!(
            act(&mut session, &advance(50)).is_some_and(|a| a.settled),
            "{mode}: smooth scroll advances partway"
        );
        let mid_scroll = scroll_offset_y(&session, "pw-scroller");
        let scroller_pt = centre(&session, "pw-scroller");
        assert!(
            act(
                &mut session,
                &wheel(
                    scroller_pt.0 as i64,
                    scroller_pt.1 as i64,
                    None,
                    Some(20),
                    false,
                    false,
                    false,
                ),
            )
            .is_some_and(|a| a.settled),
            "{mode}: wheel cancels smooth scroll"
        );
        let after_wheel_scroll = scroll_offset_y(&session, "pw-scroller");
        assert!(
            act(&mut session, &advance(500)).is_some_and(|a| a.settled),
            "{mode}: advance after wheel"
        );
        assert_eq!(
            scroll_offset_y(&session, "pw-scroller"),
            after_wheel_scroll,
            "{mode}: smooth scroll stayed cancelled after wheel (was {mid_scroll}, now {after_wheel_scroll})"
        );

        // 6. Scroll-offset coordinate accuracy: scroll viewport down, then wheel at logical viewport coords.
        let lower_node = session.harness().node("#pw-lower-wheel");
        session.harness_mut().scroll_into_view(lower_node);
        let vscroll = session.harness().base().viewport_scroll();
        assert!(vscroll.y > 0.0, "{mode}: viewport scrolled down");
        let lower_edges = edges(&session, "pw-lower-wheel");
        let lower_vx = ((lower_edges.0 + lower_edges.2) / 2.0) as i64;
        let lower_vy = ((lower_edges.1 + lower_edges.3) / 2.0) as i64;
        assert!(
            act(
                &mut session,
                &wheel(lower_vx, lower_vy, Some(5), Some(-30), false, false, false),
            )
            .is_some_and(|a| a.settled),
            "{mode}: wheel at scrolled viewport point accepted"
        );
        assert_eq!(
            text_of(&session, "pw-wheel-log"),
            "lower:5,-30|---",
            "{mode}: logical viewport coordinate converted accurately with viewport scroll"
        );

        // 7. Out-of-viewport `off-screen` and out-of-bound / missing-delta `malformed` refusals.
        let refusal_cases: [(Call, Cause); 6] = [
            (
                wheel(-1, 10, None, Some(-40), false, false, false),
                Cause::OffScreen,
            ),
            (
                wheel(800, 10, None, Some(-40), false, false, false),
                Cause::OffScreen,
            ),
            (
                wheel(10, 600, None, Some(-40), false, false, false),
                Cause::OffScreen,
            ),
            (
                wheel(10, 10, None, None, false, false, false),
                Cause::Malformed,
            ),
            (
                wheel(10_001, 10, None, Some(-40), false, false, false),
                Cause::Malformed,
            ),
            (
                wheel(10, 10, Some(-10_001), None, false, false, false),
                Cause::Malformed,
            ),
        ];
        let time_before_refusals = session.harness().time();
        for (idx, (call, expected_cause)) in refusal_cases.into_iter().enumerate() {
            let (cause, unchanged) = refused_unchanged(&mut session, &call);
            assert_eq!(cause, Some(expected_cause), "{mode} refusal {idx}: cause");
            assert!(unchanged, "{mode} refusal {idx}: zero side effects");
            let json = session.run(&call).expect_err("refused").to_json();
            assert!(
                !json.contains('\u{1b}') && !json.contains('\n'),
                "{mode} refusal {idx}: uncoloured zero-ESC single-line JSON"
            );
        }
        assert_eq!(
            session.harness().time(),
            time_before_refusals,
            "{mode}: refused wheel calls did not advance VirtualClock"
        );
    }
}

#[cfg(unix)]
#[test]
fn wheel_and_extended_press_carrier_parity_cli_socket_and_mcp() {
    use escher_driver::{call, start, stop};
    use session_common::{Host, READY, clear, host_command, state_dir};

    // 1. Unix socket (`SOCKET_DIR = "st-pw"`, <= 8B) + CLI parity against in-process Session.
    let dir = state_dir(SOCKET_DIR);
    clear(&dir);
    let started = start(&dir, host_command("child_press_wheel_socket_host"), READY)
        .expect("socket host starts");
    let mut host = Host::new(started.child);

    let mut reference = boot(true);
    let canvas_pt = centre(&reference, "pw-canvas");
    let sequence = [
        click("pw-key-target"),
        press_with_mods("a", false, false, true),
        wheel(
            canvas_pt.0 as i64,
            canvas_pt.1 as i64,
            Some(12),
            Some(-64),
            true,
            false,
            true,
        ),
        wheel(-5, 10, None, Some(-20), false, false, false),
        press("\x1b", false),
    ];
    for (idx, step) in sequence.iter().enumerate() {
        let expected = match reference.run(step) {
            Ok(o) => (true, o.to_json()),
            Err(r) => (false, r.to_json()),
        };
        let answer = call(&dir, step).expect("socket call succeeds");
        assert_eq!(
            (answer.accepted, answer.json),
            expected,
            "socket parity step {idx}"
        );
    }

    // CLI child calling `wheel` and `press --alt` against the live host.
    let cli_out = Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--ignored",
            "--exact",
            "child_press_wheel_cli_client",
            "--nocapture",
        ])
        .env_remove("RUST_LOG")
        .output()
        .expect("cli child runs");
    assert!(
        cli_out.status.success(),
        "cli child failed\nstderr:\n{}",
        String::from_utf8_lossy(&cli_out.stderr)
    );
    assert!(cli_out.stderr.is_empty(), "cli child wrote zero stderr");

    assert!(stop(&dir).is_ok(), "socket host stops cleanly");
    assert_eq!(host.exit_code(), Some(0), "socket host exits 0");
    assert!(!dir.exists(), "socket dir cleaned up");
    clear(&dir);

    // 2. MCP carrier + recording/replay parity in both layout modes.
    for incremental in [false, true] {
        let mode = mode_name(incremental);
        let mut ref_session = boot(incremental);
        let pt = centre(&ref_session, "pw-canvas");
        let (x, y) = (pt.0 as i64, pt.1 as i64);

        let requests = vec![
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#.to_string(),
            tool_call(2, "help", "{}"),
            tool_call(3, "start", &format!(r#"{{"app":"{APP}"}}"#)),
            tool_call(4, "click", r#"{"id":"pw-key-target"}"#),
            tool_call(5, "press", r#"{"key":"é","alt":true}"#),
            tool_call(
                6,
                "wheel",
                &format!(r#"{{"x":{x},"y":{y},"dx":10,"dy":-50,"shift":true,"alt":true}}"#),
            ),
            tool_call(7, "wheel", r#"{"x":-1,"y":10,"dy":-20}"#),
            tool_call(8, "press", r#"{"key":"\u001b"}"#),
            tool_call(9, "stop", "{}"),
        ];
        let replies = serve_lines(&requests, &[APP], |_| Ok(boot(incremental)));
        assert_eq!(replies.len(), requests.len(), "{mode}: reply count");
        assert_eq!(
            replies[0].matches(r#""inputSchema":{"#).count(),
            18,
            "{mode}: 18 MCP tools"
        );
        let (help_err, help_text) = mcp_tool_result(&replies[1]);
        assert!(!help_err && help_text == describe(), "{mode}: help matches");

        let steps = [
            click("pw-key-target"),
            press_with_mods("é", false, false, true),
            wheel(x, y, Some(10), Some(-50), true, false, true),
            wheel(-1, 10, None, Some(-20), false, false, false),
            press("\x1b", false),
        ];
        for (offset, step) in steps.iter().enumerate() {
            let expected = match ref_session.run(step) {
                Ok(o) => (false, o.to_json()),
                Err(r) => (true, r.to_json()),
            };
            let actual = mcp_tool_result(&replies[offset + 3]);
            assert_eq!(actual, expected, "{mode}: mcp parity step {offset}");
        }

        // Recorded check replays identically.
        let rec_dir = state_dir(&format!("pw-rec-{}", if incremental { "i" } else { "f" }));
        let bytes = record_calls(&rec_dir, || boot(incremental), &steps, mode);
        let check = Check::from_bytes(&bytes).expect("recorded check parses");
        let replay = check.replay(&mut boot(incremental));
        assert!(
            replay.holds() && replay.ran() == steps.len(),
            "{mode}: recorded press/wheel check replays deterministically"
        );
    }
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by wheel_and_extended_press_carrier_parity_cli_socket_and_mcp"]
fn child_press_wheel_socket_host() {
    use session_common::state_dir;
    escher_driver::serve(&state_dir(SOCKET_DIR), boot(true), Duration::from_secs(120))
        .expect("socket host serves until stop");
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by wheel_and_extended_press_carrier_parity_cli_socket_and_mcp"]
fn child_press_wheel_cli_client() {
    use session_common::state_dir;
    use std::ffi::OsString;

    let dir = state_dir(SOCKET_DIR);
    let dir_str = dir.to_str().expect("utf8 path");
    let code_press = escher_driver::command_line(
        ["press", "--key", "+", "--alt", "--session", dir_str]
            .into_iter()
            .map(OsString::from),
        &[APP],
        |_| Err(SessionError::InvalidLabel),
    );
    assert_eq!(code_press, ExitCode::SUCCESS);
    let code_wheel = escher_driver::command_line(
        [
            "wheel",
            "--x",
            "100",
            "--y",
            "120",
            "--dy",
            "-40",
            "--alt",
            "--session",
            dir_str,
        ]
        .into_iter()
        .map(OsString::from),
        &[APP],
        |_| Err(SessionError::InvalidLabel),
    );
    assert_eq!(code_wheel, ExitCode::SUCCESS);
}

#[test]
fn extended_press_and_wheel_zero_key_or_coordinate_leak_in_trace_spans_and_stderr() {
    let out = Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--ignored",
            "--exact",
            "child_press_wheel_trace_scrub",
            "--nocapture",
        ])
        .env("RUST_LOG", "trace")
        .output()
        .expect("trace child runs");
    assert!(
        out.status.success(),
        "trace scrub child failed\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.stderr.is_empty(),
        "trace child wrote {} bytes to stderr",
        out.stderr.len()
    );
}

#[test]
#[ignore = "spawned by extended_press_and_wheel_zero_key_or_coordinate_leak_in_trace_spans_and_stderr"]
fn child_press_wheel_trace_scrub() {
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

    const REFUSED_KEY_SENTINEL: &str = "secret-key-trace-9Qx";
    for incremental in [false, true] {
        let mut session = boot(incremental);
        assert!(session.run(&click("pw-password")).is_ok());
        assert!(session.run(&press("é", false)).is_ok());
        assert!(
            session
                .run(&press_with_mods("€", false, false, true))
                .is_ok()
        );
        assert!(session.run(&press(REFUSED_KEY_SENTINEL, false)).is_err());
        assert!(
            session
                .run(&wheel(123, 234, Some(45), Some(-67), true, false, true))
                .is_ok()
        );
        assert!(
            session
                .run(&wheel(-999, 234, None, Some(-67), false, false, false))
                .is_err()
        );
    }

    let logged = String::from_utf8_lossy(&sink.0.lock().unwrap()).into_owned();
    let driver_lines: Vec<&str> = logged
        .lines()
        .filter(|line| line.split(' ').nth(2) == Some("escher_driver"))
        .collect();
    assert!(!driver_lines.is_empty(), "driver spans were recorded");
    assert!(
        driver_lines.iter().any(|l| l.contains("verb=\"wheel\"")),
        "wheel verb appears in driver spans"
    );
    assert!(
        driver_lines.iter().any(|l| l.contains("verb=\"press\"")),
        "press verb appears in driver spans"
    );
    let cleaned: String = logged
        .lines()
        .map(|line| {
            let without_timestamp = match line.split_once(char::is_whitespace) {
                Some((prefix, rest)) if prefix.ends_with('Z') && prefix.contains('T') => rest,
                _ => line,
            };
            without_timestamp
                .split_whitespace()
                .filter(|token| {
                    !token.starts_with("time.busy=") && !token.starts_with("time.idle=")
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n");
    for forbidden in [
        REFUSED_KEY_SENTINEL,
        "é",
        "€",
        "123",
        "234",
        "-999",
        "key=",
        "dx=",
        "dy=",
    ] {
        assert!(
            !cleaned.contains(forbidden),
            "trace output leaked forbidden token {forbidden:?}"
        );
    }
}
