use std::error::Error;

use blitz_test_harness::{
    AdapterClass, AdapterSummary, BackendKind, Harness, OffscreenFormat, OffscreenReadbackError,
    PixelComparisonMode, PixelTolerance, PixelVerifyError, Raster, RasterViewportSource,
    RenderPassStats, WgpuCapturedDiagnostics, WgpuDiagnostic, WgpuViewportMetadata,
    WgpuViewportOptions, WgpuViewportWidget,
};
use serde_json::json;

use super::*;
use crate::command::{ArgValue, Call};
use crate::image::png;
use crate::refusal::Cause;

fn solid_raster(width: u32, height: u32, rgba: [u8; 4]) -> Raster {
    let mut bytes = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..(width * height) {
        bytes.extend_from_slice(&rgba);
    }
    Raster {
        width,
        height,
        rgba: bytes,
    }
}

fn call(verb: &str, args: &[(&str, ArgValue)]) -> Call {
    Call {
        verb: verb.to_string(),
        args: args
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
    }
}

fn record_step(tool: &str, arguments: &str, answer: &Result<Outcome, Refusal>) -> String {
    format!(
        r#"{{"tool":"{tool}","arguments":{arguments},"accepted":{},"digest":"{:016x}","answer":{}}}"#,
        answer.is_ok(),
        crate::answer_digest(answer),
        kept_line(answer)
    )
}

fn build_check(app: &str, records: &[String]) -> Check {
    let mut all = vec![format!(
        r#"{{"tool":"start","arguments":{{"app":"{app}"}}}}"#
    )];
    all.extend_from_slice(records);
    Check::from_bytes(format!("[{}]", all.join(",")).as_bytes()).expect("check parses")
}

fn empty_session(app: &str) -> Session {
    Session::start(app, || Harness::from_component(|| Ok(Default::default())))
        .expect("empty session starts")
}

fn session_with_viewport(
    app: &str,
    summary: AdapterSummary,
    rgba: [u8; 4],
    pass_stats: RenderPassStats,
) -> (Session, String) {
    let mut session = empty_session(app);
    let root_id = session.harness().base().root_element().id;
    let source = RasterViewportSource::new(move |w, h, _, _| Ok(solid_raster(w, h, rgba)))
        .with_adapter_summary(summary)
        .with_pass_stats(pass_stats);
    let widget = WgpuViewportWidget::new(source, WgpuViewportOptions::default());
    session
        .harness_mut()
        .base_mut()
        .set_custom_widget(root_id, Box::new(widget));
    let snap = session.harness().doc.snapshot();
    let root_stable_id = snap
        .nodes()
        .next()
        .map(|n| n.id.clone())
        .unwrap_or_else(|| "/div:0".to_string());
    (session, root_stable_id)
}

#[test]
fn options_builders_errors_and_pixel_free_debug_display() {
    let default_opts = CrossAdapterReplayOptions::default();
    assert_eq!(
        default_opts.tolerance(),
        PixelTolerance::cross_adapter_default()
    );
    assert_eq!(default_opts.reference_count(), 0);

    // Distinctive sentinel pixel bytes must never appear in Debug or Display.
    let sentinel = solid_raster(3, 2, [173, 211, 241, 255]);
    let sentinel_png = png(3, 2, &sentinel.rgba).expect("valid png");

    let opts = CrossAdapterReplayOptions::new(PixelTolerance::exact())
        .with_reference_raster(0, sentinel.clone())
        .with_reference_png(2, &sentinel_png)
        .expect("valid reference png");
    assert_eq!(opts.tolerance(), PixelTolerance::exact());
    assert_eq!(opts.reference_count(), 2);

    let dbg = format!("{opts:?}");
    assert!(dbg.contains("CrossAdapterReplayOptions"));
    assert!(dbg.contains("(0, 3, 2)"));
    assert!(dbg.contains("(2, 3, 2)"));
    for secret in ["173", "211", "241", "/", "\\"] {
        assert!(!dbg.contains(secret), "leaked {secret:?} in {dbg}");
    }

    // Invalid PNG bytes fail closed with pixel-free/path-free error.
    let empty_err = CrossAdapterReplayOptions::default()
        .with_reference_png(0, &[])
        .expect_err("empty png fails");
    assert_eq!(
        empty_err,
        CrossAdapterReplayError::PixelVerify(PixelVerifyError::EmptyRaster)
    );
    assert!(empty_err.source().is_some());

    let corrupt_err = CrossAdapterReplayOptions::default()
        .with_reference_png(0, b"corrupt-png-bytes")
        .expect_err("corrupt png fails");
    assert_eq!(
        corrupt_err,
        CrossAdapterReplayError::PixelVerify(PixelVerifyError::MalformedRaster)
    );

    let step_err = CrossAdapterReplayError::InvalidReferenceStep { step: 7 };
    assert!(step_err.source().is_none());
    for err in [empty_err, corrupt_err, step_err] {
        let disp = err.to_string();
        let err_dbg = format!("{err:?}");
        assert!(!disp.is_empty());
        for forbidden in ["/", "\\", "173", "211", "241"] {
            assert!(!disp.contains(forbidden), "{disp}");
            assert!(!err_dbg.contains(forbidden), "{err_dbg}");
        }
    }
    assert!(step_err.to_string().contains("reference step 7"));
}

#[test]
fn preflight_rejects_invalid_tolerances_rasters_and_step_indices_before_running() {
    let snap_ans = empty_session("preflight").run(&call("snapshot", &[]));
    let shot_ok = Ok(Outcome::Shot {
        width: 4,
        height: 4,
        png: png(4, 4, &solid_raster(4, 4, [10, 20, 30, 255]).rgba).expect("png"),
    });
    let shot_refused = Err(Refusal::new(Cause::FontsUnavailable));
    let check = build_check(
        "preflight",
        &[
            record_step("snapshot", "{}", &snap_ans),
            record_step("screenshot", "{}", &shot_ok),
            record_step("screenshot", "{}", &shot_refused),
            record_step(
                "advance",
                r#"{"ms":50}"#,
                &empty_session("preflight").run(&call("advance", &[("ms", ArgValue::Number(50))])),
            ),
        ],
    );

    let bad_tolerances = [
        PixelTolerance {
            max_channel_diff: 2,
            max_mismatched_pixel_ratio: f64::NAN,
            max_rmse: 1.0,
        },
        PixelTolerance {
            max_channel_diff: 2,
            max_mismatched_pixel_ratio: f64::INFINITY,
            max_rmse: 1.0,
        },
        PixelTolerance {
            max_channel_diff: 2,
            max_mismatched_pixel_ratio: -0.1,
            max_rmse: 1.0,
        },
        PixelTolerance {
            max_channel_diff: 2,
            max_mismatched_pixel_ratio: 1.1,
            max_rmse: 1.0,
        },
        PixelTolerance {
            max_channel_diff: 2,
            max_mismatched_pixel_ratio: 0.5,
            max_rmse: 256.0,
        },
    ];
    for tol in bad_tolerances {
        let mut session = empty_session("preflight");
        let err = check
            .replay_cross_adapter(&mut session, &CrossAdapterReplayOptions::new(tol))
            .expect_err("invalid tolerance fails preflight");
        assert_eq!(
            err,
            CrossAdapterReplayError::PixelVerify(PixelVerifyError::InvalidTolerance)
        );
        assert_eq!(session.harness().time(), 0.0);
    }

    let valid_ref = solid_raster(4, 4, [10, 20, 30, 255]);
    // Step 0 is snapshot (not screenshot), step 2 is refused screenshot, step 99 is out of range.
    for bad_step in [0usize, 2, 99] {
        let mut session = empty_session("preflight");
        let opts =
            CrossAdapterReplayOptions::default().with_reference_raster(bad_step, valid_ref.clone());
        let err = check
            .replay_cross_adapter(&mut session, &opts)
            .expect_err("invalid reference step fails preflight");
        assert_eq!(
            err,
            CrossAdapterReplayError::InvalidReferenceStep { step: bad_step }
        );
        assert_eq!(session.harness().time(), 0.0);
    }

    // Empty and malformed rasters on a valid screenshot step fail preflight.
    let bad_rasters = [
        (
            Raster {
                width: 0,
                height: 4,
                rgba: Vec::new(),
            },
            PixelVerifyError::EmptyRaster,
        ),
        (
            Raster {
                width: 4,
                height: 4,
                rgba: vec![0u8; 7],
            },
            PixelVerifyError::MalformedRaster,
        ),
    ];
    for (bad_raster, expected) in bad_rasters {
        let mut session = empty_session("preflight");
        let opts = CrossAdapterReplayOptions::default().with_reference_raster(1, bad_raster);
        let err = check
            .replay_cross_adapter(&mut session, &opts)
            .expect_err("invalid raster fails preflight");
        assert_eq!(err, CrossAdapterReplayError::PixelVerify(expected));
        assert_eq!(session.harness().time(), 0.0);
    }

    // Another app returns Ok with another_app == true and ran == 0 without running steps.
    let mut wrong_app = empty_session("other-app");
    let replay = check
        .replay_cross_adapter(&mut wrong_app, &CrossAdapterReplayOptions::default())
        .expect("wrong app returns Ok report");
    assert!(!replay.holds());
    assert!(replay.another_app());
    assert_eq!(replay.ran(), 0);
    assert_eq!(replay.change(), None);
    assert_eq!(replay.pixel_failure(), None);
    assert!(replay.pixel_reports().is_empty());
    assert_eq!(replay.mode(), PixelComparisonMode::BoundedTolerance);
    assert_eq!(wrong_app.harness().time(), 0.0);
}

#[test]
fn wgpu_canvas_cross_adapter_comparison_ignores_only_adapter_and_checks_structure() {
    let base_meta = WgpuViewportMetadata::from_frame(
        AdapterSummary {
            class: AdapterClass::Software,
            backend: BackendKind::Vulkan,
        },
        OffscreenFormat::Rgba8Unorm,
        160,
        120,
        2,
        RenderPassStats::new(1, 3),
        true,
    );
    let canvas_ans = |wgpu: Option<WgpuViewportMetadata>| -> Result<Outcome, Refusal> {
        Ok(Outcome::CanvasSummary {
            canvas: true,
            width: 160.0,
            height: 120.0,
            kinds: [0, 0, 0, 0, 1, 0, 0, 0],
            depth: 0,
            digest: 0x0123_4567_89ab_cdef,
            wgpu,
        })
    };

    let check = build_check(
        "vp",
        &[record_step(
            "canvas",
            r#"{"id":"vp-node"}"#,
            &canvas_ans(Some(base_meta)),
        )],
    );
    let [step] = check.steps() else {
        panic!("one step");
    };

    // Differing adapter class passes cross-adapter, while strict replay rejects it.
    let discrete_meta = WgpuViewportMetadata {
        adapter: AdapterClass::DiscreteGpu,
        ..base_meta
    };
    assert_eq!(
        cross_adapter_change_of(0, step, &canvas_ans(Some(discrete_meta))),
        None
    );
    let strict_diff = change_of(0, step, &canvas_ans(Some(discrete_meta)))
        .expect("strict replay rejects adapter mismatch");
    assert_eq!(strict_diff.keys(), ["wgpu"]);

    // Identical answer passes fast path.
    assert_eq!(
        cross_adapter_change_of(0, step, &canvas_ans(Some(base_meta))),
        None
    );

    // Mutating any of the 8 non-adapter wgpu fields or removing wgpu fails naming ["wgpu"].
    let mismatches = [
        WgpuViewportMetadata {
            backend: BackendKind::Metal,
            ..discrete_meta
        },
        WgpuViewportMetadata {
            format: OffscreenFormat::Rgba8UnormSrgb,
            ..discrete_meta
        },
        WgpuViewportMetadata {
            width: 161,
            ..discrete_meta
        },
        WgpuViewportMetadata {
            height: 121,
            ..discrete_meta
        },
        WgpuViewportMetadata {
            frames: 3,
            ..discrete_meta
        },
        WgpuViewportMetadata {
            passes: 2,
            ..discrete_meta
        },
        WgpuViewportMetadata {
            draws: 4,
            ..discrete_meta
        },
        WgpuViewportMetadata {
            non_blank: false,
            ..discrete_meta
        },
    ];
    for bad in mismatches {
        let diff = cross_adapter_change_of(0, step, &canvas_ans(Some(bad)))
            .expect("non-adapter wgpu change fails");
        assert_eq!(diff.keys(), ["wgpu"]);
        assert!(diff.accepted_then());
        assert!(diff.accepted_now());
    }
    let missing_wgpu =
        cross_adapter_change_of(0, step, &canvas_ans(None)).expect("missing wgpu fails");
    assert_eq!(missing_wgpu.keys(), ["wgpu"]);
    assert!(missing_wgpu.accepted_then());
    assert!(missing_wgpu.accepted_now());

    // Non-wgpu canvas field mismatch names only that field even when wgpu.adapter differs.
    let diff_digest = Ok(Outcome::CanvasSummary {
        canvas: true,
        width: 160.0,
        height: 120.0,
        kinds: [0, 0, 0, 0, 1, 0, 0, 0],
        depth: 0,
        digest: 0xfedc_ba98_7654_3210,
        wgpu: Some(discrete_meta),
    });
    let digest_change = cross_adapter_change_of(0, step, &diff_digest).expect("digest changed");
    assert_eq!(digest_change.keys(), ["digest"]);

    // Refused canvas steps and non-object / non-string adapter JSON fail closed.
    let mut diags = WgpuCapturedDiagnostics::default();
    diags.push(WgpuDiagnostic::from_kind(
        blitz_test_harness::WgpuFailureKind::ShaderCompilation,
    ));
    let refused = cross_adapter_change_of(0, step, &Err(Refusal::render_failed(diags)))
        .expect("acceptance flip fails");
    assert!(refused.keys().contains(&"refused"));
    assert!(refused.accepted_then());
    assert!(!refused.accepted_now());

    // Accepted non-canvas step divergence delegates to strict `change_of` and reports non-canvas keys.
    let empty_diff = || dioxus_native_dom::SnapshotDiff {
        added: Vec::new(),
        removed: Vec::new(),
        changed: Vec::new(),
    };
    let adv_check = build_check(
        "vp",
        &[record_step(
            "advance",
            r#"{"ms":10}"#,
            &Ok(Outcome::Advanced {
                settled: true,
                busy: None,
                diff: empty_diff(),
                advanced_ms: 10,
                caused: Vec::new(),
                caused_past: Vec::new(),
            }),
        )],
    );
    let adv_diff = cross_adapter_change_of(
        0,
        &adv_check.steps()[0],
        &Ok(Outcome::Advanced {
            settled: true,
            busy: None,
            diff: empty_diff(),
            advanced_ms: 20,
            caused: Vec::new(),
            caused_past: Vec::new(),
        }),
    )
    .expect("advance ms divergence detected");
    assert_eq!(adv_diff.keys(), ["advanced_ms"]);
    assert!(adv_diff.accepted_then());
    assert!(adv_diff.accepted_now());

    assert!(!wgpu_equal_ignoring_adapter(&json!(1), &json!({})));
    assert!(!wgpu_equal_ignoring_adapter(
        &json!({"adapter": 123, "backend": "vulkan"}),
        &json!({"adapter": "software", "backend": "vulkan"})
    ));
    assert!(!wgpu_equal_ignoring_adapter(
        &json!({"adapter": "software"}),
        &json!({"adapter": "discrete-gpu", "backend": "vulkan"})
    ));
    assert!(!canvas_values_match_cross_adapter(&json!(1), &json!({})));
    assert!(!canvas_values_match_cross_adapter(
        &json!({"canvas": true}),
        &json!({"canvas": true, "width": 1})
    ));
    assert!(!canvas_values_match_cross_adapter(
        &json!({"a": 1}),
        &json!({"b": 1})
    ));
    assert!(canvas_diff_keys_cross_adapter(step.answer(), None).contains(&"wgpu"));
}

#[test]
fn replay_cross_adapter_handles_tolerance_pass_failure_dimension_mismatch_and_semantic_diff() {
    let sw = AdapterSummary {
        class: AdapterClass::Software,
        backend: BackendKind::Vulkan,
    };
    let hw = AdapterSummary {
        class: AdapterClass::DiscreteGpu,
        backend: BackendKind::Vulkan,
    };
    let stats = RenderPassStats::new(1, 3);

    // Record check on Software adapter with sentinel pixels [100, 120, 140, 255].
    let (mut rec_session, vp_id) =
        session_with_viewport("cross-vp", sw, [100, 120, 140, 255], stats);
    if !rec_session.harness().base().can_paint_text() {
        return;
    }
    let c_snap = call("snapshot", &[]);
    let c_canvas = call("canvas", &[("id", ArgValue::Text(vp_id.clone()))]);
    let c_shot = call("screenshot", &[]);

    let a_snap = rec_session.run(&c_snap);
    let a_canvas = rec_session.run(&c_canvas);
    let a_shot = rec_session.run(&c_shot);
    let Ok(Outcome::Shot {
        width: shot_w,
        height: shot_h,
        png: ref ref_png,
    }) = a_shot
    else {
        panic!("expected accepted screenshot");
    };
    let ref_raster = decode_rgba_png(
        ref_png,
        MAX_OFFSCREEN_DIMENSION,
        MAX_READBACK_BYTES as usize,
    )
    .expect("reference shot decodes");

    let check = build_check(
        "cross-vp",
        &[
            record_step("snapshot", "{}", &a_snap),
            record_step("canvas", &format!(r#"{{"id":"{vp_id}"}}"#), &a_canvas),
            record_step("screenshot", "{}", &a_shot),
        ],
    );

    // 1. Replay on DiscreteGpu with +1 channel delta passes BoundedTolerance while strict replay fails.
    let (mut hw_within, _) = session_with_viewport("cross-vp", hw, [101, 120, 140, 255], stats);
    let strict = check.replay(&mut hw_within);
    assert!(!strict.holds());
    assert_eq!(strict.change().expect("strict change").keys(), ["wgpu"]);

    let (mut hw_within2, _) = session_with_viewport("cross-vp", hw, [101, 120, 140, 255], stats);
    let opts = CrossAdapterReplayOptions::default()
        .with_reference_png(2, ref_png)
        .expect("valid reference png");
    let passed = check
        .replay_cross_adapter(&mut hw_within2, &opts)
        .expect("cross-adapter replay runs");
    assert!(
        passed.holds(),
        "within-tolerance replay must hold: {passed:?}"
    );
    assert!(!passed.another_app());
    assert_eq!(passed.ran(), 3);
    assert_eq!(passed.change(), None);
    assert_eq!(passed.pixel_failure(), None);
    assert_eq!(passed.pixel_reports().len(), 1);
    let step_rep = passed.pixel_reports()[0];
    assert_eq!(step_rep.step(), 2);
    assert!(step_rep.report().passed);
    assert_eq!(
        step_rep.report().mode,
        PixelComparisonMode::BoundedTolerance
    );
    assert_eq!(step_rep.report().adapter, Some(hw));
    assert!(
        step_rep
            .to_string()
            .contains("step=2 mode=bounded-tolerance passed=true")
    );

    // 2. Out-of-tolerance pixel drift fails with pixel_failure populated.
    let (mut hw_drift, _) = session_with_viewport("cross-vp", hw, [10, 20, 30, 255], stats);
    let failed = check
        .replay_cross_adapter(&mut hw_drift, &opts)
        .expect("pixel drift returns Ok with pixel_failure");
    assert!(!failed.holds());
    assert_eq!(failed.ran(), 3);
    assert_eq!(failed.change(), None);
    let failure = failed.pixel_failure().expect("pixel failure recorded");
    assert_eq!(failure.step(), 2);
    assert!(!failure.report().passed);
    assert!(failure.report().metrics.max_channel_diff > 50);

    // 3. Mismatched reference raster dimensions fail closed with DimensionMismatch.
    let (mut hw_dim, _) = session_with_viewport("cross-vp", hw, [100, 120, 140, 255], stats);
    let wrong_dim_opts = CrossAdapterReplayOptions::default().with_reference_raster(
        2,
        solid_raster(shot_w.saturating_add(1), shot_h, [100, 120, 140, 255]),
    );
    let dim_err = check
        .replay_cross_adapter(&mut hw_dim, &wrong_dim_opts)
        .expect_err("dimension mismatch fails closed");
    assert_eq!(
        dim_err,
        CrossAdapterReplayError::PixelVerify(PixelVerifyError::DimensionMismatch)
    );

    // 4. Non-adapter semantic/metadata divergence (passes count) stops replay before screenshot.
    let (mut hw_bad_passes, _) = session_with_viewport(
        "cross-vp",
        hw,
        [100, 120, 140, 255],
        RenderPassStats::new(2, 3),
    );
    let sem_fail = check
        .replay_cross_adapter(
            &mut hw_bad_passes,
            &CrossAdapterReplayOptions::default().with_reference_raster(2, ref_raster),
        )
        .expect("semantic mismatch returns Ok with change");
    assert!(!sem_fail.holds());
    assert_eq!(sem_fail.ran(), 2);
    assert_eq!(
        sem_fail.change().expect("wgpu passes changed").keys(),
        ["wgpu"]
    );
    assert_eq!(sem_fail.pixel_failure(), None);
    assert!(sem_fail.pixel_reports().is_empty());

    // 5. Refusal regression on screenshot stops replay with change naming refused.
    let mut failing_session = empty_session("cross-vp");
    let root_id = failing_session.harness().base().root_element().id;
    let failing_widget =
        WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |_, _, _, _| {
            Err(OffscreenReadbackError::ShaderCompilation)
        });
    failing_session
        .harness_mut()
        .base_mut()
        .set_custom_widget(root_id, Box::new(failing_widget));
    let refused_replay = check
        .replay_cross_adapter(&mut failing_session, &opts)
        .expect("refused step returns Ok with change");
    assert!(!refused_replay.holds());
    assert_eq!(refused_replay.ran(), 2);
    assert!(
        refused_replay
            .change()
            .expect("canvas refused")
            .keys()
            .contains(&"refused")
    );
}
