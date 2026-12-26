use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use blitz_dom::{BoundingRect, VirtualNodeDeclaration, VirtualNodeRole};
use blitz_traits::events::UiEvent;

use super::*;
use crate::mouse_pointer_event;

struct DefaultInteraction;

impl ViewportInteraction for DefaultInteraction {}

fn sample_decl(key: &str, name: &str) -> VirtualNodeDeclaration {
    VirtualNodeDeclaration {
        key: key.to_string(),
        role: VirtualNodeRole::Button,
        name: name.to_string(),
        region: BoundingRect {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 15.0,
        },
        disabled: false,
        selected: Some(true),
    }
}

fn sample_pointer_event() -> UiEvent {
    UiEvent::untimed(blitz_traits::events::UiEventData::PointerDown(
        mouse_pointer_event(12.0, 24.0),
    ))
}

#[test]
fn viewport_interaction_trait_defaults_are_inert() {
    let mut interaction = DefaultInteraction;
    assert!(interaction.virtual_nodes().is_empty());
    assert!(!interaction.requires_redraw());
    interaction.handle_event(&sample_pointer_event());
    interaction.attribute_changed("data-mode", None, Some("active"));
    assert!(interaction.virtual_nodes().is_empty());
    assert!(!interaction.requires_redraw());
}

#[test]
fn callbacks_empty_and_configured_forward_with_host_sterile_debug() {
    let mut empty = ViewportInteractionCallbacks::new();
    let empty_dbg = format!("{empty:?}");
    assert!(empty_dbg.contains("ViewportInteractionCallbacks"));
    assert!(empty_dbg.contains("has_virtual_nodes: false"));
    assert!(empty_dbg.contains("has_event_handler: false"));
    assert!(empty_dbg.contains("has_attribute_handler: false"));
    assert!(empty_dbg.contains("has_redraw_probe: false"));
    assert!(!empty_dbg.contains('/') && !empty_dbg.contains('\\'));
    assert!(empty.virtual_nodes().is_empty());
    assert!(!empty.requires_redraw());
    empty.handle_event(&sample_pointer_event());
    empty.attribute_changed("data-k", Some("old"), Some("new"));

    let vn_calls = Arc::new(AtomicUsize::new(0));
    let events_seen = Arc::new(AtomicUsize::new(0));
    let attrs_seen = Arc::new(Mutex::new(
        Vec::<(String, Option<String>, Option<String>)>::new(),
    ));
    let redraw_flag = Arc::new(AtomicBool::new(false));
    let redraw_calls = Arc::new(AtomicUsize::new(0));

    let vn_c = Arc::clone(&vn_calls);
    let ev_c = Arc::clone(&events_seen);
    let attr_c = Arc::clone(&attrs_seen);
    let rd_f = Arc::clone(&redraw_flag);
    let rd_c = Arc::clone(&redraw_calls);

    let mut callbacks = ViewportInteractionCallbacks::default()
        .on_virtual_nodes(move || {
            vn_c.fetch_add(1, Ordering::SeqCst);
            vec![sample_decl("secret-key", "Private Node / Label")]
        })
        .on_event(move |_| {
            ev_c.fetch_add(1, Ordering::SeqCst);
        })
        .on_attribute_changed(move |name, old_val, new_val| {
            attr_c.lock().expect("attr lock").push((
                name.to_string(),
                old_val.map(str::to_string),
                new_val.map(str::to_string),
            ));
        })
        .on_requires_redraw(move || {
            rd_c.fetch_add(1, Ordering::SeqCst);
            rd_f.load(Ordering::SeqCst)
        });

    // Debug prints presence flags only, never invokes closures or leaks declared names/keys/paths.
    let dbg = format!("{callbacks:?}");
    assert!(dbg.contains("has_virtual_nodes: true"));
    assert!(dbg.contains("has_event_handler: true"));
    assert!(dbg.contains("has_attribute_handler: true"));
    assert!(dbg.contains("has_redraw_probe: true"));
    assert!(!dbg.contains("secret-key"));
    assert!(!dbg.contains("Private Node"));
    assert!(!dbg.contains('/') && !dbg.contains('\\'));
    assert_eq!(vn_calls.load(Ordering::SeqCst), 0);
    assert_eq!(redraw_calls.load(Ordering::SeqCst), 0);

    let nodes = callbacks.virtual_nodes();
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].key, "secret-key");
    assert_eq!(vn_calls.load(Ordering::SeqCst), 1);

    callbacks.handle_event(&sample_pointer_event());
    assert_eq!(events_seen.load(Ordering::SeqCst), 1);

    callbacks.attribute_changed("data-zoom", Some("1"), Some("2"));
    assert_eq!(
        *attrs_seen.lock().expect("attr lock"),
        vec![(
            "data-zoom".to_string(),
            Some("1".to_string()),
            Some("2".to_string())
        )]
    );

    assert!(!callbacks.requires_redraw());
    redraw_flag.store(true, Ordering::SeqCst);
    assert!(callbacks.requires_redraw());
    assert_eq!(redraw_calls.load(Ordering::SeqCst), 2);
}

#[test]
fn camera2d_bounds_pan_zoom_wheel_reset_and_non_finite_guards() {
    let default_cam = ViewportCamera2d::default();
    assert_eq!(default_cam, ViewportCamera2d::new());
    assert_eq!(default_cam.pan(), (0.0, 0.0));
    assert_eq!(default_cam.zoom(), 1.0);
    assert_eq!(default_cam.zoom_bounds(), (0.25, 8.0));

    // Invalid bounds are ignored; valid bounds clamp active zoom.
    for (min_z, max_z) in [
        (0.0, 4.0),
        (-1.0, 4.0),
        (4.0, 2.0),
        (f64::NAN, 4.0),
        (0.5, f64::INFINITY),
    ] {
        assert_eq!(
            ViewportCamera2d::new()
                .with_zoom_bounds(min_z, max_z)
                .zoom_bounds(),
            (0.25, 8.0)
        );
    }

    let mut high_cam = ViewportCamera2d::new().with_zoom_bounds(2.0, 4.0);
    assert_eq!(high_cam.zoom_bounds(), (2.0, 4.0));
    assert_eq!(high_cam.zoom(), 2.0);
    high_cam.pan_by(25.0, -10.0);
    high_cam.reset();
    assert_eq!(high_cam.pan(), (0.0, 0.0));
    assert_eq!(high_cam.zoom(), 2.0);

    // pan_by updates finitely and ignores non-finite inputs or overflow.
    let mut cam = ViewportCamera2d::new();
    cam.pan_by(30.0, -15.0);
    assert_eq!(cam.pan(), (30.0, -15.0));
    for (dx, dy) in [
        (f64::NAN, 1.0),
        (1.0, f64::INFINITY),
        (f64::NEG_INFINITY, 0.0),
    ] {
        cam.pan_by(dx, dy);
        assert_eq!(cam.pan(), (30.0, -15.0));
    }
    let mut big_pan = ViewportCamera2d::new();
    big_pan.pan_by(f64::MAX, 0.0);
    big_pan.pan_by(f64::MAX, 0.0);
    assert_eq!(big_pan.pan(), (f64::MAX, 0.0));

    // zoom_at preserves world anchor under (vx, vy) and clamps to [min_zoom, max_zoom].
    let anchor = (90.0, 45.0);
    let before_world = cam.viewport_to_world(anchor.0, anchor.1).expect("world");
    cam.zoom_at(anchor.0, anchor.1, 2.0);
    assert_eq!(cam.zoom(), 2.0);
    let after_world = cam.viewport_to_world(anchor.0, anchor.1).expect("world");
    assert!((after_world.0 - before_world.0).abs() < 1e-9);
    assert!((after_world.1 - before_world.1).abs() < 1e-9);

    // Non-finite or non-positive zoom_at inputs are ignored.
    let snap = cam;
    for (vx, vy, factor) in [
        (f64::NAN, 10.0, 2.0),
        (10.0, f64::INFINITY, 2.0),
        (10.0, 10.0, 0.0),
        (10.0, 10.0, -2.0),
        (10.0, 10.0, f64::NAN),
        (10.0, 10.0, f64::INFINITY),
    ] {
        cam.zoom_at(vx, vy, factor);
        assert_eq!(cam, snap);
    }

    // Overflowing zoom factor clamps to max_zoom; repeating at bound is a no-op.
    cam.zoom_at(anchor.0, anchor.1, f64::MAX);
    assert_eq!(cam.zoom(), 8.0);
    let at_max = cam;
    cam.zoom_at(anchor.0, anchor.1, 2.0);
    assert_eq!(cam, at_max);

    // zoom_at ignores overflow in viewport_to_world or resulting pan.
    let mut extreme = ViewportCamera2d::new();
    extreme.pan_by(-f64::MAX, 0.0);
    let extreme_snap = extreme;
    extreme.zoom_at(f64::MAX, 0.0, 2.0);
    assert_eq!(extreme, extreme_snap);

    let mut pan_overflow = ViewportCamera2d::new().with_zoom_bounds(0.5, 4.0);
    pan_overflow.pan_by(0.0, 0.0);
    let ov_anchor = f64::MAX * 0.6;
    pan_overflow.zoom_at(ov_anchor, 0.0, 4.0);
    assert!(pan_overflow.pan().0.is_finite());

    // zoom_by_wheel: negative zooms in, positive zooms out, zero/non-finite ignored, extreme clamped.
    cam.reset();
    assert_eq!(cam.pan(), (0.0, 0.0));
    assert_eq!(cam.zoom(), 1.0);
    for bad in [0.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        cam.zoom_by_wheel(50.0, 40.0, bad);
        assert_eq!(cam.zoom(), 1.0);
    }
    cam.zoom_by_wheel(50.0, 40.0, -120.0);
    assert!((cam.zoom() - 2.0).abs() < 1e-9);
    cam.zoom_by_wheel(50.0, 40.0, 120.0);
    assert!((cam.zoom() - 1.0).abs() < 1e-9);
    cam.zoom_by_wheel(50.0, 40.0, -1e300);
    assert_eq!(cam.zoom(), 8.0);
    cam.zoom_by_wheel(50.0, 40.0, 1e300);
    assert_eq!(cam.zoom(), 0.25);
}

#[test]
fn camera2d_projections_and_rect_round_trips_guard_invalid_inputs() {
    let mut cam = ViewportCamera2d::new();
    cam.pan_by(20.0, 10.0);
    cam.zoom_at(20.0, 10.0, 2.0);

    let (vx, vy) = cam.world_to_viewport(15.0, 25.0).expect("projected");
    assert_eq!((vx, vy), (50.0, 60.0));
    let (wx, wy) = cam.viewport_to_world(vx, vy).expect("unprojected");
    assert_eq!((wx, wy), (15.0, 25.0));

    let rect = cam
        .world_rect_to_viewport(BoundingRect {
            x: 15.0,
            y: 25.0,
            width: 30.0,
            height: 12.0,
        })
        .expect("projected rect");
    assert_eq!(
        rect,
        BoundingRect {
            x: 50.0,
            y: 60.0,
            width: 60.0,
            height: 24.0,
        }
    );

    // Zero-sized rect is permitted; negative or non-finite extents/coords return None.
    assert_eq!(
        cam.world_rect_to_viewport(BoundingRect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        }),
        Some(BoundingRect {
            x: 20.0,
            y: 10.0,
            width: 0.0,
            height: 0.0,
        })
    );

    assert_eq!(cam.world_to_viewport(f64::NAN, 0.0), None);
    assert_eq!(cam.world_to_viewport(0.0, f64::INFINITY), None);
    assert_eq!(cam.world_to_viewport(f64::MAX, 0.0), None);
    assert_eq!(cam.viewport_to_world(f64::NAN, 0.0), None);
    assert_eq!(cam.viewport_to_world(0.0, f64::NEG_INFINITY), None);

    for bad_rect in [
        BoundingRect {
            x: 0.0,
            y: 0.0,
            width: -1.0,
            height: 10.0,
        },
        BoundingRect {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: -0.1,
        },
        BoundingRect {
            x: f64::NAN,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        },
        BoundingRect {
            x: 0.0,
            y: 0.0,
            width: f64::INFINITY,
            height: 10.0,
        },
        BoundingRect {
            x: 0.0,
            y: 0.0,
            width: f64::MAX,
            height: 10.0,
        },
    ] {
        assert_eq!(cam.world_rect_to_viewport(bad_rect), None);
    }

    // Direct invalid-zoom state returns None on all projections.
    let degenerate = ViewportCamera2d {
        pan_x: 0.0,
        pan_y: 0.0,
        zoom: 0.0,
        min_zoom: 0.25,
        max_zoom: 8.0,
    };
    assert_eq!(degenerate.world_to_viewport(1.0, 2.0), None);
    assert_eq!(degenerate.viewport_to_world(1.0, 2.0), None);
    assert_eq!(
        degenerate.world_rect_to_viewport(BoundingRect {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        }),
        None
    );

    // Direct non-finite pan_x/pan_y overflow in zoom_at leaves camera untouched.
    let mut huge_zoom_cam = ViewportCamera2d {
        pan_x: 0.0,
        pan_y: 0.0,
        zoom: 0.5,
        min_zoom: 0.25,
        max_zoom: 8.0,
    };
    huge_zoom_cam.zoom_at(f64::MAX * 0.4, 0.0, 8.0);
    assert!(huge_zoom_cam.pan().0.is_finite());
}
