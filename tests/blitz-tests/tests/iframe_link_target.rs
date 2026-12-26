use std::sync::{Arc, Mutex};

use blitz_dom::{BaseDocument, DocGuard, Document, DocumentConfig};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_test_harness::mouse_pointer_event;
use blitz_traits::{
    events::{UiEvent, UiEventData},
    navigation::{NavigationOptions, NavigationProvider, NavigationTarget},
    net::{NetHandler, NetProvider, Request},
    shell::{ColorScheme, Viewport},
};

const BASE_URL: &str = "https://example.com/toc.html";
const CHAPTER_URL: &str = "https://example.com/chapter.html";

#[derive(Default)]
struct Recorder {
    navigations: Mutex<Vec<NavigationOptions>>,
    fetches: Mutex<Vec<(usize, String)>>,
}

impl NavigationProvider for Recorder {
    fn navigate_to(&self, options: NavigationOptions) {
        self.navigations.lock().unwrap().push(options);
    }
}

impl NetProvider for Recorder {
    fn fetch(&self, doc_id: usize, request: Request, _handler: Box<dyn NetHandler>) {
        self.fetches
            .lock()
            .unwrap()
            .push((doc_id, request.url.to_string()));
    }
}

fn wrap_in_iframe(contents: &str) -> String {
    let srcdoc = contents.replace('&', "&amp;").replace('"', "&quot;");
    format!(
        r#"<body style="margin:0">
            <iframe srcdoc="{srcdoc}" style="display:block;border:0;width:100px;height:100px"></iframe>
        </body>"#
    )
}

fn child_document(doc: &BaseDocument) -> DocGuard<'_> {
    let node_id = doc.query_selector("iframe").unwrap().unwrap();
    doc.subdoc(node_id).unwrap().inner()
}

struct ClickResult {
    top_id: usize,
    source_id: usize,
    navigations: Vec<NavigationOptions>,
    fetches: Vec<(usize, String)>,
}

fn click_framed_link(href: &str, target: Option<&str>, nested: bool) -> ClickResult {
    let target_attr = target.map_or_else(String::new, |target| format!("target='{target}'"));
    let link = format!(
        r#"<body style="margin:0"><a href="{href}" {target_attr}
            style="display:block;width:100px;height:100px">link</a></body>"#
    );
    let mut html = wrap_in_iframe(&link);
    if nested {
        html = wrap_in_iframe(&html);
    }

    let recorder = Arc::new(Recorder::default());
    let mut doc = HtmlDocument::from_html(
        &html,
        DocumentConfig {
            base_url: Some(BASE_URL.into()),
            viewport: Some(Viewport::new(200, 200, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider)),
            navigation_provider: Some(recorder.clone()),
            net_provider: Some(recorder.clone()),
            ..Default::default()
        },
    );
    doc.resolve_at_time_origin();
    let source_id = {
        let outer = child_document(&doc);
        if nested {
            child_document(&outer).id()
        } else {
            outer.id()
        }
    };

    let event = mouse_pointer_event(50.0, 50.0);
    doc.handle_ui_event(UiEvent::untimed(UiEventData::PointerDown(event.clone())));
    doc.handle_ui_event(UiEvent::untimed(UiEventData::PointerUp(event)));
    doc.resolve_at_frame_time();

    ClickResult {
        top_id: doc.id(),
        source_id,
        navigations: std::mem::take(&mut *recorder.navigations.lock().unwrap()),
        fetches: std::mem::take(&mut *recorder.fetches.lock().unwrap()),
    }
}

fn assert_top_level_navigation(result: ClickResult, url: &str, forwarded_target: NavigationTarget) {
    let [navigation] = result.navigations.as_slice() else {
        panic!("expected one navigation, got {:?}", result.navigations);
    };
    assert_eq!(navigation.url.as_str(), url);
    assert_eq!(navigation.target, forwarded_target);
    assert_eq!(navigation.source_document, result.source_id);
    assert!(result.fetches.is_empty());
}

#[test]
fn out_of_frame_targets_reach_the_top_level_provider() {
    for (target, forwarded) in [
        ("_blank", NavigationTarget::Blank),
        ("_top", NavigationTarget::Top),
        ("_parent", NavigationTarget::Self_),
        ("_BLANK", NavigationTarget::Blank),
        ("_new", NavigationTarget::Blank),
        ("article", NavigationTarget::Blank),
    ] {
        let result = click_framed_link("chapter.html", Some(target), false);
        assert_top_level_navigation(result, CHAPTER_URL, forwarded);
    }
}

#[test]
fn missing_empty_and_self_targets_stay_in_the_frame() {
    for target in [None, Some(""), Some("_self"), Some("_SELF")] {
        let result = click_framed_link("chapter.html", target, false);
        assert!(result.navigations.is_empty(), "{target:?}");
        assert_eq!(result.fetches, [(result.top_id, CHAPTER_URL.into())]);
    }
}

#[test]
fn nested_frame_targets_distinguish_parent_from_top() {
    let parent = click_framed_link("chapter.html", Some("_PARENT"), true);
    assert!(parent.navigations.is_empty());
    assert_eq!(parent.fetches, [(parent.top_id, CHAPTER_URL.into())]);

    let top = click_framed_link("chapter.html", Some("_top"), true);
    assert_top_level_navigation(top, CHAPTER_URL, NavigationTarget::Top);
}

#[test]
fn out_of_frame_target_bypasses_local_fragment_navigation() {
    let result = click_framed_link("#chapter", Some("_parent"), false);
    assert_top_level_navigation(
        result,
        "https://example.com/toc.html#chapter",
        NavigationTarget::Self_,
    );
}

#[test]
fn invalid_href_does_not_navigate_the_target() {
    let result = click_framed_link("http://[", Some("_parent"), false);
    assert!(result.navigations.is_empty());
    assert!(result.fetches.is_empty());
}

struct ServingRecorder {
    iframe_url: String,
    iframe_html: String,
    navigations: Mutex<Vec<NavigationOptions>>,
    fetches: Mutex<Vec<(usize, String)>>,
}

impl NavigationProvider for ServingRecorder {
    fn navigate_to(&self, options: NavigationOptions) {
        self.navigations.lock().unwrap().push(options);
    }
}

impl NetProvider for ServingRecorder {
    fn fetch(&self, doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        let url = request.url.to_string();
        self.fetches.lock().unwrap().push((doc_id, url.clone()));
        if url == self.iframe_url {
            handler.bytes(url, self.iframe_html.as_bytes().to_vec().into());
        }
    }
}

fn click_src_iframe_link(
    parent_base: &str,
    iframe_url: &str,
    href: &str,
    target: Option<&str>,
    nested_srcdoc: bool,
) -> ClickResult {
    let target_attr = target.map_or_else(String::new, |target| format!("target='{target}'"));
    let link = format!(
        r#"<body style="margin:0"><a href="{href}" {target_attr}
            style="display:block;width:100px;height:100px">link</a></body>"#
    );
    let iframe_html = if nested_srcdoc {
        wrap_in_iframe(&link)
    } else {
        link
    };
    let html = format!(
        r#"<body style="margin:0">
            <iframe src="{iframe_url}" style="display:block;border:0;width:100px;height:100px"></iframe>
        </body>"#
    );
    let recorder = Arc::new(ServingRecorder {
        iframe_url: iframe_url.into(),
        iframe_html,
        navigations: Mutex::new(Vec::new()),
        fetches: Mutex::new(Vec::new()),
    });
    let mut doc = HtmlDocument::from_html(
        &html,
        DocumentConfig {
            base_url: Some(parent_base.into()),
            viewport: Some(Viewport::new(200, 200, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider)),
            navigation_provider: Some(recorder.clone()),
            net_provider: Some(recorder.clone()),
            ..Default::default()
        },
    );
    doc.resolve_at_time_origin();
    let source_id = {
        let outer = child_document(&doc);
        if nested_srcdoc {
            child_document(&outer).id()
        } else {
            outer.id()
        }
    };
    recorder.fetches.lock().unwrap().clear();

    let event = mouse_pointer_event(50.0, 50.0);
    doc.handle_ui_event(UiEvent::untimed(UiEventData::PointerDown(event.clone())));
    doc.handle_ui_event(UiEvent::untimed(UiEventData::PointerUp(event)));
    doc.resolve_at_frame_time();

    ClickResult {
        top_id: doc.id(),
        source_id,
        navigations: std::mem::take(&mut *recorder.navigations.lock().unwrap()),
        fetches: std::mem::take(&mut *recorder.fetches.lock().unwrap()),
    }
}

#[test]
fn remote_iframe_in_file_parent_cannot_load_file_urls() {
    let parent = "file:///tmp/parent.html";
    let remote_frame = "https://example.com/frame.html";
    let local_frame = "file:///tmp/frame.html";
    let forbidden = "file:///etc/hosts";

    for nested_srcdoc in [false, true] {
        for target in [
            None,
            Some(""),
            Some("_self"),
            Some("_parent"),
            Some("_top"),
            Some("_blank"),
            Some("article"),
        ] {
            let result =
                click_src_iframe_link(parent, remote_frame, forbidden, target, nested_srcdoc);
            assert!(
                result.navigations.is_empty(),
                "nested_srcdoc={nested_srcdoc} target={target:?}: {:?}",
                result.navigations
            );
            assert!(
                result.fetches.is_empty(),
                "nested_srcdoc={nested_srcdoc} target={target:?}: {:?}",
                result.fetches
            );
        }
    }

    // Positive controls: remote -> remote succeeds, and file iframe -> file succeeds.
    let remote_self =
        click_src_iframe_link(parent, remote_frame, CHAPTER_URL, Some("_self"), false);
    assert!(remote_self.navigations.is_empty());
    assert_eq!(
        remote_self.fetches,
        [(remote_self.top_id, CHAPTER_URL.into())]
    );

    for (target, forwarded) in [
        ("_parent", NavigationTarget::Self_),
        ("_top", NavigationTarget::Top),
        ("_blank", NavigationTarget::Blank),
    ] {
        let remote_out =
            click_src_iframe_link(parent, remote_frame, CHAPTER_URL, Some(target), false);
        assert_top_level_navigation(remote_out, CHAPTER_URL, forwarded);
    }

    let file_chapter = "file:///tmp/chapter.html";
    let file_self = click_src_iframe_link(parent, local_frame, file_chapter, Some("_self"), false);
    assert!(file_self.navigations.is_empty());
    assert_eq!(file_self.fetches, [(file_self.top_id, file_chapter.into())]);

    let file_top = click_src_iframe_link(parent, local_frame, file_chapter, Some("_top"), false);
    assert_top_level_navigation(file_top, file_chapter, NavigationTarget::Top);
}
