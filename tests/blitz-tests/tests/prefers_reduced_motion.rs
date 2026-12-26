//! `@media (prefers-reduced-motion)` evaluates the explicit `Viewport::prefers_reduced_motion`
//! preference (default `false`, zero ambient OS or environment probing) through Stylo `Device`,
//! full subtree recascade on toggle, embedded `<iframe>` sub-document viewports, and
//! `HarnessOptions`, while leaving engine-owned motion (smooth scrolling) unchanged.

use std::sync::Arc;
use std::time::Duration;

use blitz_dom::{Clock, Document, DocumentConfig, ScrollBehavior, VirtualClock};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_test_harness::{Harness, HarnessOptions};
use blitz_traits::shell::{ColorScheme, Viewport};
use dioxus::prelude::*;
use dioxus_native_dom::DioxusDocument;
use seven_guis::stand;
use style::queries::values::PrefersReducedMotion;

const MEDIA_CSS: &str = r#"
body { margin: 0; }
#static { width: 100px; height: 20px; }
#reduce { width: 10px; height: 20px; }
#no-pref { width: 10px; height: 20px; }
#bool-mq { width: 10px; height: 20px; }
@media (prefers-reduced-motion: reduce) {
    #reduce { width: 50px; }
}
@media (prefers-reduced-motion: no-preference) {
    #no-pref { width: 70px; }
}
@media (prefers-reduced-motion) {
    #bool-mq { width: 90px; }
}
"#;

const MEDIA_HTML: &str = r#"<!DOCTYPE html>
<html><head><style>
body { margin: 0; }
#static { width: 100px; height: 20px; }
#reduce { width: 10px; height: 20px; }
#no-pref { width: 10px; height: 20px; }
#bool-mq { width: 10px; height: 20px; }
@media (prefers-reduced-motion: reduce) {
    #reduce { width: 50px; }
}
@media (prefers-reduced-motion: no-preference) {
    #no-pref { width: 70px; }
}
@media (prefers-reduced-motion) {
    #bool-mq { width: 90px; }
}
</style></head>
<body>
    <div id="static"></div>
    <div id="reduce"></div>
    <div id="no-pref"></div>
    <div id="bool-mq"></div>
</body></html>"#;

const IFRAME_HTML: &str = r#"<!DOCTYPE html>
<html><head><style>
body { margin: 0; }
iframe { width: 200px; height: 100px; border: 0; display: block; }
</style></head>
<body>
    <iframe id="child" srcdoc="<!DOCTYPE html><html><head><style>
        body { margin: 0; }
        #inner { width: 20px; height: 20px; }
        @media (prefers-reduced-motion: reduce) { #inner { width: 60px; } }
        @media (prefers-reduced-motion: no-preference) { #inner { width: 30px; } }
    </style></head><body><div id='inner'></div></body></html>"></iframe>
</body></html>"#;

const SCROLL_HTML: &str = r#"<!DOCTYPE html>
<html><body style="margin:0">
    <div id="scroller" style="width:200px; height:100px; overflow-y:auto;">
        <div style="height:1000px;"></div>
    </div>
</body></html>"#;

fn media_app() -> Element {
    rsx! {
        style { {MEDIA_CSS} }
        div { id: "static" }
        div { id: "reduce" }
        div { id: "no-pref" }
        div { id: "bool-mq" }
    }
}

#[track_caller]
fn used_width<D: Document>(harness: &Harness<D>, selector: &str) -> f32 {
    let id = harness
        .query(selector)
        .expect("selector matches an element");
    harness
        .base()
        .get_node(id)
        .expect("node is live")
        .final_layout()
        .size
        .width
}

#[track_caller]
fn doc_used_width(doc: &HtmlDocument, selector: &str) -> f32 {
    let id = doc
        .query_selector(selector)
        .expect("selector parses")
        .expect("selector matches");
    doc.get_node(id)
        .expect("node is live")
        .final_layout()
        .size
        .width
}

#[track_caller]
fn style_ptr<D: Document>(harness: &Harness<D>, selector: &str) -> *const () {
    let id = harness
        .query(selector)
        .expect("selector matches an element");
    let base = harness.base();
    let node = base.get_node(id).expect("node is live");
    let styles = node.primary_styles().expect("element has primary styles");
    std::ptr::from_ref(&**styles).cast()
}

#[track_caller]
fn assert_no_preference_widths<D: Document>(harness: &Harness<D>, context: &str) {
    assert_eq!(used_width(harness, "#static"), 100.0, "{context}: #static");
    assert_eq!(used_width(harness, "#reduce"), 10.0, "{context}: #reduce");
    assert_eq!(used_width(harness, "#no-pref"), 70.0, "{context}: #no-pref");
    assert_eq!(used_width(harness, "#bool-mq"), 10.0, "{context}: #bool-mq");
}

#[track_caller]
fn assert_reduce_widths<D: Document>(harness: &Harness<D>, context: &str) {
    assert_eq!(used_width(harness, "#static"), 100.0, "{context}: #static");
    assert_eq!(used_width(harness, "#reduce"), 50.0, "{context}: #reduce");
    assert_eq!(used_width(harness, "#no-pref"), 10.0, "{context}: #no-pref");
    assert_eq!(used_width(harness, "#bool-mq"), 90.0, "{context}: #bool-mq");
}

fn make_html_doc(incremental: bool, prefers_reduced_motion: bool) -> HtmlDocument {
    let mut viewport = Viewport::new(800, 600, 1.0, ColorScheme::Light);
    viewport.prefers_reduced_motion = prefers_reduced_motion;
    let mut doc = HtmlDocument::from_html(
        MEDIA_HTML,
        DocumentConfig {
            viewport: Some(viewport),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            incremental: Some(incremental),
            ..Default::default()
        },
    );
    doc.resolve_at_time_origin();
    doc
}

fn make_scroll_doc(
    incremental: bool,
    prefers_reduced_motion: bool,
    clock: &VirtualClock,
) -> HtmlDocument {
    let stand_opts = stand::options(incremental);
    let mut viewport = Viewport::new(
        stand_opts.width,
        stand_opts.height,
        stand_opts.scale,
        stand_opts.color_scheme,
    );
    viewport.prefers_reduced_motion = prefers_reduced_motion;
    let mut doc = HtmlDocument::from_html(
        SCROLL_HTML,
        DocumentConfig {
            viewport: Some(viewport),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            font_ctx: stand_opts.font_ctx,
            incremental: Some(incremental),
            clock: Some(Arc::new(clock.clone()) as Arc<dyn Clock>),
            ..Default::default()
        },
    );
    doc.resolve_at_frame_time();
    doc
}

#[test]
fn default_prefers_reduced_motion_is_false_and_matches_no_preference() {
    assert!(!Viewport::default().prefers_reduced_motion);
    assert!(!Viewport::new(800, 600, 1.0, ColorScheme::Light).prefers_reduced_motion);
    assert!(!HarnessOptions::default().prefers_reduced_motion);

    for incremental in [false, true] {
        assert!(!stand::options(incremental).prefers_reduced_motion);

        let html_harness = Harness::from_html_with(
            MEDIA_HTML,
            HarnessOptions {
                incremental: Some(incremental),
                ..HarnessOptions::default()
            },
        );
        assert!(
            !html_harness.base().viewport().prefers_reduced_motion,
            "incremental={incremental}: HtmlDocument defaults to prefers_reduced_motion=false"
        );
        assert_no_preference_widths(&html_harness, &format!("html default inc={incremental}"));

        let dioxus_harness: Harness<DioxusDocument> = Harness::from_vdom(
            VirtualDom::new(media_app),
            HarnessOptions {
                incremental: Some(incremental),
                ..HarnessOptions::default()
            },
        );
        assert!(
            !dioxus_harness.base().viewport().prefers_reduced_motion,
            "incremental={incremental}: DioxusDocument defaults to prefers_reduced_motion=false"
        );
        assert_no_preference_widths(
            &dioxus_harness,
            &format!("dioxus default inc={incremental}"),
        );
    }
}

#[test]
fn explicit_prefers_reduced_motion_matches_reduce_on_html_and_dioxus() {
    for incremental in [false, true] {
        let html_harness = Harness::from_html_with(
            MEDIA_HTML,
            HarnessOptions {
                prefers_reduced_motion: true,
                incremental: Some(incremental),
                ..HarnessOptions::default()
            },
        );
        assert!(
            html_harness.base().viewport().prefers_reduced_motion,
            "incremental={incremental}: HtmlDocument honors explicit prefers_reduced_motion=true"
        );
        assert_reduce_widths(&html_harness, &format!("html explicit inc={incremental}"));

        let dioxus_harness: Harness<DioxusDocument> = Harness::from_vdom(
            VirtualDom::new(media_app),
            HarnessOptions {
                prefers_reduced_motion: true,
                incremental: Some(incremental),
                ..HarnessOptions::default()
            },
        );
        assert!(
            dioxus_harness.base().viewport().prefers_reduced_motion,
            "incremental={incremental}: DioxusDocument honors explicit prefers_reduced_motion=true"
        );
        assert_reduce_widths(
            &dioxus_harness,
            &format!("dioxus explicit inc={incremental}"),
        );
    }
}

#[test]
fn runtime_toggle_recascades_coalesces_and_flushes_on_stylist_device() {
    for incremental in [false, true] {
        let mut harness = Harness::from_html_with(
            MEDIA_HTML,
            HarnessOptions {
                incremental: Some(incremental),
                ..HarnessOptions::default()
            },
        );
        assert_no_preference_widths(&harness, &format!("initial inc={incremental}"));

        let static_before = style_ptr(&harness, "#static");
        harness.set_prefers_reduced_motion(true);
        assert_reduce_widths(&harness, &format!("after reduce=true inc={incremental}"));
        assert_ne!(
            style_ptr(&harness, "#static"),
            static_before,
            "incremental={incremental}: toggling prefers_reduced_motion triggers full subtree recascade"
        );

        let static_mid = style_ptr(&harness, "#static");
        harness.set_prefers_reduced_motion(false);
        assert_no_preference_widths(&harness, &format!("after reduce=false inc={incremental}"));
        assert_ne!(
            style_ptr(&harness, "#static"),
            static_mid,
            "incremental={incremental}: toggling prefers_reduced_motion back triggers full subtree recascade"
        );

        let mut doc = make_html_doc(incremental, false);
        assert_eq!(
            doc.stylist_device().reduced_motion(),
            PrefersReducedMotion::NoPreference,
            "incremental={incremental}: initial device reports NoPreference"
        );

        // Multiple toggles before resolve coalesce to the latest value.
        doc.viewport_mut().prefers_reduced_motion = true;
        doc.viewport_mut().prefers_reduced_motion = false;
        doc.viewport_mut().prefers_reduced_motion = true;
        doc.viewport_mut().prefers_reduced_motion = false;
        doc.resolve_at_time_origin();
        assert_eq!(doc_used_width(&doc, "#reduce"), 10.0);
        assert_eq!(doc_used_width(&doc, "#no-pref"), 70.0);
        assert_eq!(doc_used_width(&doc, "#bool-mq"), 10.0);

        // Reading stylist_device() before resolve flushes pending reduced-motion changes.
        doc.viewport_mut().prefers_reduced_motion = true;
        assert_eq!(
            doc.stylist_device().reduced_motion(),
            PrefersReducedMotion::Reduce,
            "incremental={incremental}: stylist_device() flushes pending reduced-motion change"
        );
        doc.resolve_at_time_origin();
        assert_eq!(doc_used_width(&doc, "#reduce"), 50.0);
        assert_eq!(doc_used_width(&doc, "#no-pref"), 10.0);
        assert_eq!(doc_used_width(&doc, "#bool-mq"), 90.0);
    }
}

#[test]
fn set_viewport_size_preserves_prefers_reduced_motion() {
    for incremental in [false, true] {
        let mut harness = Harness::from_html_with(
            MEDIA_HTML,
            HarnessOptions {
                prefers_reduced_motion: true,
                incremental: Some(incremental),
                ..HarnessOptions::default()
            },
        );
        assert_reduce_widths(&harness, &format!("before resize inc={incremental}"));

        harness.set_viewport_size(640, 480);
        assert!(
            harness.base().viewport().prefers_reduced_motion,
            "incremental={incremental}: set_viewport_size preserves prefers_reduced_motion"
        );
        assert_eq!(harness.base().viewport().window_size, (640, 480));
        assert_reduce_widths(&harness, &format!("after resize inc={incremental}"));
    }
}

#[test]
fn iframe_subdocument_inherits_and_updates_prefers_reduced_motion() {
    for incremental in [false, true] {
        let mut harness = Harness::from_html_with(
            IFRAME_HTML,
            HarnessOptions {
                prefers_reduced_motion: true,
                incremental: Some(incremental),
                ..HarnessOptions::default()
            },
        );
        let iframe_id = harness.query("#child").expect("iframe exists");

        let read_inner = |harness: &Harness<HtmlDocument>| -> (bool, f32) {
            let base = harness.base();
            let sub = base
                .subdoc(iframe_id)
                .expect("iframe has attached srcdoc sub-document")
                .inner();
            let inner_id = sub
                .query_selector("#inner")
                .expect("inner selector parses")
                .expect("#inner exists in iframe");
            let width = sub
                .get_node(inner_id)
                .expect("#inner node exists")
                .final_layout()
                .size
                .width;
            (sub.viewport().prefers_reduced_motion, width)
        };

        assert_eq!(
            read_inner(&harness),
            (true, 60.0),
            "incremental={incremental}: iframe inherits prefers_reduced_motion=true"
        );

        harness.set_prefers_reduced_motion(false);
        assert_eq!(
            read_inner(&harness),
            (false, 30.0),
            "incremental={incremental}: iframe updates to prefers_reduced_motion=false"
        );

        harness.set_prefers_reduced_motion(true);
        assert_eq!(
            read_inner(&harness),
            (true, 60.0),
            "incremental={incremental}: iframe updates back to prefers_reduced_motion=true"
        );
    }
}

#[test]
fn smooth_scroll_animation_is_unchanged_under_prefers_reduced_motion() {
    for incremental in [false, true] {
        let clock_normal = VirtualClock::new();
        let clock_reduced = VirtualClock::new();
        let mut doc_normal = make_scroll_doc(incremental, false, &clock_normal);
        let mut doc_reduced = make_scroll_doc(incremental, true, &clock_reduced);

        let scroller_normal = doc_normal
            .query_selector("#scroller")
            .expect("selector parses")
            .expect("scroller exists");
        let scroller_reduced = doc_reduced
            .query_selector("#scroller")
            .expect("selector parses")
            .expect("scroller exists");

        doc_normal.scroll_to(scroller_normal, 0.0, 200.0, ScrollBehavior::Smooth);
        doc_reduced.scroll_to(scroller_reduced, 0.0, 200.0, ScrollBehavior::Smooth);

        for (step_ms, in_progress) in [(0, true), (100, true), (100, true), (99, true), (1, false)]
        {
            if step_ms > 0 {
                clock_normal.advance(Duration::from_millis(step_ms));
                clock_reduced.advance(Duration::from_millis(step_ms));
            }
            doc_normal.resolve_at_frame_time();
            doc_reduced.resolve_at_frame_time();

            let y_normal = doc_normal
                .get_node(scroller_normal)
                .expect("scroller live")
                .scroll_offset()
                .y;
            let y_reduced = doc_reduced
                .get_node(scroller_reduced)
                .expect("scroller live")
                .scroll_offset()
                .y;

            if in_progress {
                assert!(
                    doc_normal.is_animating(),
                    "incremental={incremental}: step_ms={step_ms} normal still animating"
                );
                assert!(
                    y_normal < 200.0,
                    "incremental={incremental}: step_ms={step_ms} scroll still in progress"
                );
            } else {
                assert_eq!(
                    y_normal, 200.0,
                    "incremental={incremental}: step_ms={step_ms} normal reaches target at 300ms"
                );
            }
            assert_eq!(
                doc_reduced.is_animating(),
                doc_normal.is_animating(),
                "incremental={incremental}: step_ms={step_ms} reduced animating matches normal"
            );
            assert_eq!(
                y_reduced, y_normal,
                "incremental={incremental}: step_ms={step_ms} smooth scroll offset matches normal"
            );
        }

        // Advance past overlay scrollbar fade-out so both documents settle identically.
        clock_normal.advance(Duration::from_millis(700));
        clock_reduced.advance(Duration::from_millis(700));
        doc_normal.resolve_at_frame_time();
        doc_reduced.resolve_at_frame_time();
        assert!(!doc_normal.is_animating());
        assert!(!doc_reduced.is_animating());

        let final_y = doc_reduced
            .get_node(scroller_reduced)
            .expect("scroller live")
            .scroll_offset()
            .y;
        assert_eq!(
            final_y, 200.0,
            "incremental={incremental}: smooth scroll completes at target"
        );
    }
}
