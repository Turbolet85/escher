//! End-to-end deterministic headless WGPU pixel verification tests.
//!
//! Proves repeated headless WGPU pixel determinism across both layout modes (`incremental = false`
//! and `incremental = true`), single `VirtualClock` governance and non-blocking `settle` with zero
//! wall-clock pauses, explicit separation between pinned exact SHA-256 verification and bounded
//! cross-adapter tolerance comparison, panic-free extreme dimension and DPR allocation bounds,
//! pixel-free `Debug`/logs/kept checks (`Session::recording_into` + `Check::replay`), trace-level
//! scrub across default and `blitz-dom/tracing` builds, and display-free zero-stderr live WGPU
//! adapter verification.

use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use blitz_test_harness::{
    AdapterClass, AdapterPolicy, AdapterSummary, BackendKind, BackendMask, Clock as _,
    DEFAULT_DEVICE_TIMEOUT, HarnessOptions, HeadlessWgpuContext, HeadlessWgpuError,
    HeadlessWgpuOptions, MAX_OFFSCREEN_DIMENSION, MAX_READBACK_BYTES, OffscreenReadbackError,
    OffscreenRenderTarget, OffscreenTargetOptions, PixelComparisonMode, PixelDigest,
    PixelTolerance, Raster, ViewportStateHandle, VirtualClock, WgpuViewportOptions,
    WgpuViewportWidget, compute_scaled_offscreen_layout, enumerate_headless_adapters,
    raster_has_non_blank_pixels, raster_pixel_digest, recommend_verification_mode,
    verify_bounded_tolerance, verify_pinned_digest, verify_pinned_exact, wgpu,
};
use blitz_traits::shell::{ColorScheme, Viewport};
use dioxus::prelude::*;
use dioxus_native_dom::CustomWidgetAttr;
use escher_driver::{Check, Outcome, Session, answer_digest};
use seven_guis::stand;

mod session_common;
use session_common::{advance, screenshot, screenshot_of, shot};

const SENTINEL_RGBA: [u8; 4] = [173, 211, 241, 255];

const GRADIENT_WGSL: &str = r#"
struct VertexOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VertexOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let pos = positions[index];
    var out: VertexOut;
    out.clip_pos = vec4<f32>(pos, 0.0, 1.0);
    out.uv = vec2<f32>((pos.x + 1.0) * 0.5, (1.0 - pos.y) * 0.5);
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let r = clamp(in.uv.x, 0.0, 1.0);
    let g = clamp(in.uv.y, 0.0, 1.0);
    let b = clamp(1.0 - in.uv.x, 0.0, 1.0);
    return vec4<f32>(r, g, b, 1.0);
}
"#;

type StateSlot = Arc<Mutex<Option<ViewportStateHandle>>>;

#[derive(Props, Clone)]
struct ClockedViewportProps {
    style: &'static str,
    options: WgpuViewportOptions,
    slot: StateSlot,
}

impl PartialEq for ClockedViewportProps {
    fn eq(&self, other: &Self) -> bool {
        self.style == other.style
            && self.options == other.options
            && Arc::ptr_eq(&self.slot, &other.slot)
    }
}

fn time_driven_raster(now: Duration, width: u32, height: u32) -> Raster {
    let phase = (now.as_millis() % 1000) as u32;
    let shift = ((phase * width) / 1000).min(width);
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let color = if x < shift {
                [30, 195, 75, 255]
            } else if y < height / 2 {
                SENTINEL_RGBA
            } else {
                [45, 70, 220, 255]
            };
            rgba.extend_from_slice(&color);
        }
    }
    Raster {
        width,
        height,
        rgba,
    }
}

fn clocked_viewport_page(props: ClockedViewportProps) -> Element {
    let slot = props.slot.clone();
    let options = props.options;
    let clock = use_context::<VirtualClock>();
    let attr = use_hook(move || {
        let widget =
            WgpuViewportWidget::from_clocked_raster_fn(clock, options, |now, w, h, _, _| {
                Ok(time_driven_raster(now, w, h))
            });
        *slot.lock().expect("state slot unlocked") = Some(widget.state_handle());
        CustomWidgetAttr::new(widget)
    });
    rsx! {
        div {
            id: "det-root",
            style: "position: fixed; left: 0; top: 0; width: 800px; height: 600px;",
            object {
                id: "wgpu-clock-vp",
                style: props.style,
                "data": attr,
            }
        }
    }
}

#[track_caller]
fn decode_png_to_raster(png_bytes: &[u8]) -> Raster {
    let decoder = png::Decoder::new(io::Cursor::new(png_bytes));
    let mut reader = decoder.read_info().expect("shot must decode as PNG");
    let mut rgba = vec![0u8; reader.output_buffer_size().expect("bounded image")];
    let info = reader.next_frame(&mut rgba).expect("PNG must hold a frame");
    assert!(info.color_type == png::ColorType::Rgba && info.bit_depth == png::BitDepth::Eight);
    rgba.truncate(info.buffer_size());
    Raster {
        width: info.width,
        height: info.height,
        rgba,
    }
}

const DEFAULT_VP_STYLE: &str =
    "position: absolute; left: 24px; top: 24px; display: block; width: 120px; height: 80px;";

fn boot_clocked_session(incremental: bool) -> (Session, StateSlot) {
    let slot: StateSlot = Arc::new(Mutex::new(None));
    let slot_boot = slot.clone();
    let session = Session::start("wgpu-det", move || {
        stand::boot_alone(
            clocked_viewport_page,
            move || ClockedViewportProps {
                style: DEFAULT_VP_STYLE,
                options: WgpuViewportOptions::default(),
                slot: slot_boot.clone(),
            },
            stand::options(incremental),
        )
    })
    .expect("clocked session boots");
    (session, slot)
}

#[track_caller]
fn assert_host_sterile_adapter_error(err: HeadlessWgpuError) {
    let meaning = err.meaning();
    let remedy = err.remedy();
    let display = err.to_string();
    assert!(!meaning.is_empty() && !remedy.is_empty() && meaning != remedy);
    assert!(display.contains(meaning) && display.contains(remedy));
    for text in [meaning, remedy, display.as_str()] {
        assert!(!text.contains('/') && !text.contains('\\'), "{text}");
    }
}

// ---------------------------------------------------------------------------
// 1. Dual-layout repeat determinism & single VirtualClock governance
// ---------------------------------------------------------------------------

#[test]
fn repeated_wgpu_renders_match_across_layout_modes_and_virtual_clock() {
    let mut t0_digests: Vec<PixelDigest> = Vec::new();
    let mut t250_digests: Vec<PixelDigest> = Vec::new();
    let mut t500_split_digests: Vec<PixelDigest> = Vec::new();
    let mut t500_combined_digests: Vec<PixelDigest> = Vec::new();

    for incremental in [false, true] {
        let at = format!("incremental={incremental}");
        let (mut session, _slot) = boot_clocked_session(incremental);
        let clock = session.harness().clock();
        assert_eq!(clock.now(), Duration::ZERO, "{at}: starts at t=0");

        // Repeated settles and screenshots never advance virtual time and yield identical digests.
        assert!(session.harness_mut().settle().is_ok(), "{at}: settle 1");
        let whole_1 = session.run(&screenshot());
        let whole_1_digest = answer_digest(&whole_1);
        let whole_1_png = match whole_1 {
            Ok(Outcome::Shot { png, .. }) => png,
            other => panic!("{at}: expected Shot, got {other:?}"),
        };
        let whole_1_raster = decode_png_to_raster(&whole_1_png);

        assert!(session.harness_mut().settle().is_ok(), "{at}: settle 2");
        let whole_2 = session.run(&screenshot());
        let whole_2_digest = answer_digest(&whole_2);
        let whole_2_png = match whole_2 {
            Ok(Outcome::Shot { png, .. }) => png,
            other => panic!("{at}: expected Shot, got {other:?}"),
        };
        let whole_2_raster = decode_png_to_raster(&whole_2_png);

        assert_eq!(
            clock.now(),
            Duration::ZERO,
            "{at}: settle and screenshot must not move virtual clock"
        );
        assert_eq!(whole_1_digest, whole_2_digest, "{at}: answer_digest repeat");
        let exact_t0 = verify_pinned_exact(&whole_1_raster, &whole_2_raster, None)
            .expect("pinned exact check succeeds");
        assert!(exact_t0.passed, "{at}: t=0 exact match: {exact_t0}");
        assert_eq!(exact_t0.metrics.max_channel_diff, 0);
        assert_eq!(exact_t0.metrics.mismatched_pixels, 0);
        assert_eq!(exact_t0.metrics.rmse, 0.0);

        let elem_1 = shot(&mut session, &screenshot_of("wgpu-clock-vp")).expect("elem shot 1");
        let elem_2 = shot(&mut session, &screenshot_of("wgpu-clock-vp")).expect("elem shot 2");
        let elem_1_raster = decode_png_to_raster(&elem_1.png);
        let elem_2_raster = decode_png_to_raster(&elem_2.png);
        assert_eq!((elem_1_raster.width, elem_1_raster.height), (120, 80));
        assert!(
            verify_pinned_exact(&elem_1_raster, &elem_2_raster, None)
                .expect("elem exact")
                .passed
        );
        assert_eq!(clock.now(), Duration::ZERO);

        // advance --ms 250 moves clock by exact 250 ms, settles non-blockingly, and updates frame.
        let adv_1 = session.run(&advance(250)).expect("advance 250 accepted");
        match adv_1 {
            Outcome::Advanced { settled, .. } => {
                assert!(settled, "{at}: advance 250 settles without blocking");
            }
            other => panic!("{at}: expected Advanced, got {other:?}"),
        }
        assert_eq!(clock.now(), Duration::from_millis(250));

        let elem_250_a = decode_png_to_raster(
            &shot(&mut session, &screenshot_of("wgpu-clock-vp"))
                .unwrap()
                .png,
        );
        let elem_250_b = decode_png_to_raster(
            &shot(&mut session, &screenshot_of("wgpu-clock-vp"))
                .unwrap()
                .png,
        );
        let exact_250 = verify_pinned_exact(&elem_250_a, &elem_250_b, None).expect("250 exact");
        assert!(exact_250.passed, "{at}: repeated t=250 frames match");
        let diff_0_250 = verify_pinned_exact(&elem_1_raster, &elem_250_a, None).expect("0 vs 250");
        assert!(
            !diff_0_250.passed,
            "{at}: advancing virtual clock updates viewport pixels"
        );

        // Split schedule (250 + 250 ms) vs combined schedule (500 ms) on independent sessions.
        let adv_2 = session.run(&advance(250)).expect("second advance 250");
        assert!(matches!(adv_2, Outcome::Advanced { settled: true, .. }));
        assert_eq!(clock.now(), Duration::from_millis(500));
        let split_ans = session.run(&screenshot_of("wgpu-clock-vp"));
        let split_ans_digest = answer_digest(&split_ans);
        let split_raster = match split_ans {
            Ok(Outcome::Shot { png, .. }) => decode_png_to_raster(&png),
            other => panic!("{at}: expected split Shot, got {other:?}"),
        };

        let (mut combined_session, _) = boot_clocked_session(incremental);
        let adv_comb = combined_session
            .run(&advance(500))
            .expect("combined advance 500");
        assert!(matches!(adv_comb, Outcome::Advanced { settled: true, .. }));
        assert_eq!(
            combined_session.harness().clock().now(),
            Duration::from_millis(500)
        );
        let comb_ans = combined_session.run(&screenshot_of("wgpu-clock-vp"));
        let comb_ans_digest = answer_digest(&comb_ans);
        let comb_raster = match comb_ans {
            Ok(Outcome::Shot { png, .. }) => decode_png_to_raster(&png),
            other => panic!("{at}: expected combined Shot, got {other:?}"),
        };

        assert_eq!(split_ans_digest, comb_ans_digest, "{at}: 250+250 == 500");
        let split_vs_comb =
            verify_pinned_exact(&split_raster, &comb_raster, None).expect("split vs combined");
        assert!(split_vs_comb.passed, "{at}: split vs combined exact match");

        t0_digests.push(exact_t0.metrics.actual_digest);
        t250_digests.push(exact_250.metrics.actual_digest);
        t500_split_digests.push(split_vs_comb.metrics.reference_digest);
        t500_combined_digests.push(split_vs_comb.metrics.actual_digest);
    }

    assert_eq!(t0_digests[0], t0_digests[1], "t=0 matches across modes");
    assert_eq!(
        t250_digests[0], t250_digests[1],
        "t=250 matches across modes"
    );
    assert_eq!(
        t500_split_digests[0], t500_split_digests[1],
        "t=500 split matches across modes"
    );
    assert_eq!(
        t500_combined_digests[0], t500_combined_digests[1],
        "t=500 combined matches across modes"
    );
}

// ---------------------------------------------------------------------------
// 2. Pinned exact vs bounded cross-OS / hardware-vs-software comparison
// ---------------------------------------------------------------------------

#[test]
fn pinned_exact_vs_bounded_tolerance_modes_and_regressions() {
    let sw_vulkan = AdapterSummary {
        class: AdapterClass::Software,
        backend: BackendKind::Vulkan,
    };
    let sw_metal = AdapterSummary {
        class: AdapterClass::Software,
        backend: BackendKind::Metal,
    };
    let hw_vulkan = AdapterSummary {
        class: AdapterClass::DiscreteGpu,
        backend: BackendKind::Vulkan,
    };

    assert_eq!(
        recommend_verification_mode(sw_vulkan, sw_vulkan),
        PixelComparisonMode::PinnedExact
    );
    assert_eq!(
        recommend_verification_mode(hw_vulkan, sw_vulkan),
        PixelComparisonMode::BoundedTolerance
    );
    assert_eq!(
        recommend_verification_mode(sw_vulkan, sw_metal),
        PixelComparisonMode::BoundedTolerance
    );

    let baseline = time_driven_raster(Duration::from_millis(250), 32, 24);
    let pinned_digest = raster_pixel_digest(&baseline).expect("baseline digest");
    assert!(
        verify_pinned_digest(pinned_digest, &baseline, Some(sw_vulkan))
            .expect("digest verify")
            .passed
    );

    // 1-LSB perturbation fails pinned exact and pinned digest, passes bounded cross-adapter default.
    let mut one_lsb = baseline.clone();
    one_lsb.rgba[0] = one_lsb.rgba[0].saturating_add(1);
    let exact = verify_pinned_exact(&baseline, &one_lsb, Some(sw_vulkan)).expect("exact report");
    assert!(!exact.passed);
    assert_eq!(exact.mode, PixelComparisonMode::PinnedExact);
    assert_eq!(exact.metrics.max_channel_diff, 1);

    let digest_report =
        verify_pinned_digest(pinned_digest, &one_lsb, Some(sw_vulkan)).expect("digest report");
    assert!(!digest_report.passed);

    let bounded = verify_bounded_tolerance(
        &baseline,
        &one_lsb,
        PixelTolerance::cross_adapter_default(),
        Some(hw_vulkan),
    )
    .expect("bounded report");
    assert_eq!(bounded.mode, PixelComparisonMode::BoundedTolerance);
    assert!(bounded.passed);

    // Structural regression (shifted time state) fails bounded tolerance cleanly.
    let regressed = time_driven_raster(Duration::from_millis(750), 32, 24);
    let reg_report = verify_bounded_tolerance(
        &baseline,
        &regressed,
        PixelTolerance::cross_adapter_default(),
        Some(hw_vulkan),
    )
    .expect("regression report");
    assert!(!reg_report.passed);
    assert!(reg_report.metrics.max_channel_diff > 100);
}

// ---------------------------------------------------------------------------
// 3. Extreme logical dimensions & DPR allocation safety
// ---------------------------------------------------------------------------

#[test]
fn extreme_dimensions_and_dpr_reject_safely_with_zero_allocations() {
    let opts = OffscreenTargetOptions::default();

    for (w, h, dpr, expected) in [
        (0.0, 100.0, 1.0, OffscreenReadbackError::EmptyDimensions),
        (100.0, 0.0, 1.0, OffscreenReadbackError::EmptyDimensions),
        (-10.0, 100.0, 1.0, OffscreenReadbackError::InvalidConfig),
        (f64::NAN, 100.0, 1.0, OffscreenReadbackError::InvalidConfig),
        (100.0, 100.0, 0.0, OffscreenReadbackError::InvalidConfig),
        (100.0, 100.0, -4.0, OffscreenReadbackError::InvalidConfig),
        (
            100.0,
            100.0,
            f64::NAN,
            OffscreenReadbackError::InvalidConfig,
        ),
        (
            100.0,
            100.0,
            f64::INFINITY,
            OffscreenReadbackError::InvalidConfig,
        ),
        (
            2000.0,
            1000.0,
            4.0,
            OffscreenReadbackError::DimensionsTooLarge,
        ),
        (
            500.0,
            500.0,
            16.0,
            OffscreenReadbackError::DimensionsTooLarge,
        ),
        (
            f64::MAX,
            100.0,
            2.0,
            OffscreenReadbackError::DimensionsTooLarge,
        ),
    ] {
        assert_eq!(
            compute_scaled_offscreen_layout(
                w,
                h,
                dpr,
                &opts,
                MAX_OFFSCREEN_DIMENSION,
                MAX_READBACK_BYTES
            ),
            Err(expected),
            "scaled layout case ({w}, {h}, {dpr})"
        );
    }

    // Mounted WgpuViewportWidget under extreme CSS dimensions and extreme DPR (4.0, 16.0)
    // rejects pre-flight with target_allocations == 0 and zero panics.
    const HUGE_VP_STYLE: &str =
        "position: absolute; left: 0; top: 0; display: block; width: 600px; height: 600px;";
    for (dpr, max_dim, max_bytes, expected_err) in [
        (
            4.0f32,
            2048u32,
            16 * 1024 * 1024u64,
            OffscreenReadbackError::DimensionsTooLarge,
        ),
        (
            16.0f32,
            2048u32,
            16 * 1024 * 1024u64,
            OffscreenReadbackError::DimensionsTooLarge,
        ),
        (
            4.0f32,
            4096u32,
            1024u64,
            OffscreenReadbackError::ReadbackTooLarge,
        ),
    ] {
        let slot: StateSlot = Arc::new(Mutex::new(None));
        let slot_boot = slot.clone();
        let vp_opts = WgpuViewportOptions {
            target: OffscreenTargetOptions {
                max_dimension: max_dim,
                max_readback_bytes: max_bytes,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut harness = stand::boot_alone(
            clocked_viewport_page,
            move || ClockedViewportProps {
                style: HUGE_VP_STYLE,
                options: vp_opts,
                slot: slot_boot.clone(),
            },
            HarnessOptions {
                width: 64,
                height: 64,
                scale: dpr,
                font_ctx: Some(blitz_dom::build_single_font_ctx(blitz_dom::BULLET_FONT)),
                ..Default::default()
            },
        );
        // Set explicit high-DPR viewport and paint: soft bounds reject without panic or OOM.
        harness
            .base_mut()
            .set_viewport(Viewport::new(64, 64, dpr, ColorScheme::Light));
        harness.pump();
        assert!(
            harness.screenshot().is_ok(),
            "soft bounds rejection remains panic-free and non-fatal at dpr={dpr}"
        );
        let state = slot.lock().unwrap().clone().unwrap().get();
        assert_eq!(state.last_error, Some(expected_err), "dpr={dpr}");
        assert_eq!(state.target_allocations, 0, "dpr={dpr}");
        assert_eq!(state.painted_frames, 0, "dpr={dpr}");
    }
}

// ---------------------------------------------------------------------------
// 4. Pixel-free Debug, kept checks/replay, and dual-build trace scrub
// ---------------------------------------------------------------------------

#[cfg(unix)]
const REC_DIRS: [&str; 2] = ["wg-d-f", "wg-d-i"];

#[cfg(unix)]
fn short_rec_dir(name: &str) -> PathBuf {
    assert!(name.len() <= 8, "temp dir name must stay <= 8 bytes");
    std::env::temp_dir().join(name)
}

#[cfg(unix)]
fn file_mode(path: &std::path::Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .expect("path metadata")
        .permissions()
        .mode()
        & 0o777
}

#[test]
fn pixel_free_debug_logs_kept_checks_replay_and_dual_build_trace_scrub() {
    let sentinel_raster = Raster {
        width: 4,
        height: 4,
        rgba: SENTINEL_RGBA.repeat(16),
    };
    let digest = raster_pixel_digest(&sentinel_raster).expect("sentinel digest");
    let cmp_report = verify_pinned_exact(&sentinel_raster, &sentinel_raster, None).expect("cmp");
    let dig_report = verify_pinned_digest(digest, &sentinel_raster, None).expect("dig");

    for text in [
        format!("{sentinel_raster:?}"),
        format!("{digest:?}"),
        format!("{digest}"),
        format!("{cmp_report:?}"),
        format!("{cmp_report}"),
        format!("{dig_report:?}"),
        format!("{dig_report}"),
    ] {
        for sentinel in ["173", "211", "241"] {
            assert!(
                !text.contains(sentinel),
                "sentinel pixel channel leaked into formatted text: {text}"
            );
        }
    }

    // Unix owner-only kept checks + Check::replay across both layout modes.
    #[cfg(unix)]
    for (row, incremental) in [false, true].into_iter().enumerate() {
        let at = format!("incremental={incremental}");
        let rec_dir = short_rec_dir(REC_DIRS[row]);
        let _ = std::fs::remove_dir_all(&rec_dir);

        let (session, _slot) = boot_clocked_session(incremental);
        let mut recorded = session
            .recording_into(&rec_dir)
            .expect("recording session starts");
        assert!(recorded.run(&advance(250)).is_ok(), "{at}: advance runs");
        let whole_png = match recorded.run(&screenshot()) {
            Ok(Outcome::Shot { png, .. }) => png,
            other => panic!("{at}: expected whole Shot, got {other:?}"),
        };
        let elem_png = match recorded.run(&screenshot_of("wgpu-clock-vp")) {
            Ok(Outcome::Shot { png, .. }) => png,
            other => panic!("{at}: expected elem Shot, got {other:?}"),
        };
        drop(recorded);

        assert_eq!(file_mode(&rec_dir), 0o700, "{at}: recording dir is 0700");
        let check_path = rec_dir.join("check-1.json");
        assert_eq!(file_mode(&check_path), 0o600, "{at}: check-1.json is 0600");

        let bytes = std::fs::read(&check_path).expect("check-1.json reads");
        let text = String::from_utf8(bytes.clone()).expect("check-1.json is UTF-8");
        assert!(text.contains(r#""digest""#), "{at}: check keeps digests");
        assert!(
            text.contains(r#""answer":{"width":800,"height":600}"#),
            "{at}: check keeps whole shot dimensions only: {text}"
        );
        assert!(
            text.contains(r#""answer":{"width":120,"height":80}"#),
            "{at}: check keeps element shot dimensions only: {text}"
        );
        assert!(!text.contains(r#""png""#), "{at}: no png key in check");
        assert!(
            !text.contains("iVBORw0KGgo"),
            "{at}: no base64 PNG header in check"
        );
        assert!(!whole_png.is_empty() && !elem_png.is_empty());
        for sentinel in ["173", "211", "241"] {
            assert!(
                !text.contains(sentinel),
                "{at}: no sentinel pixel channel in check: {text}"
            );
        }

        let check = Check::from_bytes(&bytes).expect("check parses");
        let (mut fresh, _) = boot_clocked_session(incremental);
        let replay = check.replay(&mut fresh);
        assert!(replay.holds(), "{at}: replay holds: {replay:?}");
        assert_eq!(replay.ran(), 3, "{at}: all 3 steps replayed");

        let _ = std::fs::remove_dir_all(&rec_dir);
    }

    // Subprocess with RUST_LOG=trace verifies zero pixel bytes, zero image dimensions, and zero
    // wgpu/naga chatter in escher-telemetry sink capture (default + --features blitz-dom/tracing).
    let trace_out = Command::new(std::env::current_exe().expect("test exe"))
        .args([
            "--ignored",
            "--exact",
            "child_verify_trace_level_pixel_and_wgpu_scrub",
            "--nocapture",
        ])
        .env("RUST_LOG", "trace")
        .output()
        .expect("trace scrub child runs");
    assert!(
        trace_out.status.success(),
        "trace scrub child failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&trace_out.stdout),
        String::from_utf8_lossy(&trace_out.stderr),
    );
}

#[derive(Clone, Default)]
struct SinkCapture(Arc<Mutex<Vec<u8>>>);

impl io::Write for SinkCapture {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
#[ignore = "spawned by pixel_free_debug_logs_kept_checks_replay_and_dual_build_trace_scrub"]
fn child_verify_trace_level_pixel_and_wgpu_scrub() {
    let sink = SinkCapture::default();
    let writer = sink.clone();
    assert_eq!(
        escher_telemetry::init_with_writer(escher_telemetry::service_identity!(), move || {
            writer.clone()
        }),
        Ok(escher_telemetry::InitOutcome::Installed)
    );

    let before = sink.0.lock().unwrap().len();
    tracing::error!(target: "wgpu", "wgpu trace chatter 173 211 241");
    tracing::warn!(target: "wgpu_core", "wgpu_core chatter");
    tracing::debug!(target: "naga::front", "naga chatter");
    assert_eq!(
        before,
        sink.0.lock().unwrap().len(),
        "wgpu/naga events emit 0 sink bytes even at trace level"
    );

    let (mut session, _) = boot_clocked_session(false);
    assert!(session.run(&advance(250)).is_ok());
    let shot_res = shot(&mut session, &screenshot_of("wgpu-clock-vp")).expect("shot succeeds");
    let raster = decode_png_to_raster(&shot_res.png);
    let report = verify_pinned_exact(&raster, &raster, None).expect("verify exact");
    assert!(report.passed);

    let captured = String::from_utf8_lossy(&sink.0.lock().unwrap()[before..]).into_owned();
    // Strip the leading wall-clock timestamp and duration timings so microsecond digits cannot
    // spuriously collide with 3-digit RGB channel sentinel values.
    let scrubbed_lines: Vec<String> = captured
        .lines()
        .map(|line| {
            line.split_whitespace()
                .skip(1)
                .filter(|tok| !tok.starts_with("time.busy=") && !tok.starts_with("time.idle="))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    let payload = scrubbed_lines.join("\n");
    for forbidden in [
        "173",
        "211",
        "241",
        "iVBORw0KGgo",
        "wgpu_core",
        "naga",
        "120x80",
        "800x600",
        "rgba",
    ] {
        assert!(
            !payload.contains(forbidden),
            "trace sink leaked forbidden token {forbidden:?}:\n{captured}"
        );
    }
}

// ---------------------------------------------------------------------------
// 5. Display-free live WGPU adapter determinism & cross-adapter tolerance
// ---------------------------------------------------------------------------

fn build_gradient_pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("escher-det-gradient"),
        source: wgpu::ShaderSource::Wgsl(GRADIENT_WGSL.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("escher-det-layout"),
        bind_group_layouts: &[],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("escher-det-pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn record_clocked_gradient_pass(
    pipeline: &wgpu::RenderPipeline,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    width: u32,
    height: u32,
    now: Duration,
) {
    let shift = (((now.as_millis() % 1000) as u32) * (width / 2)) / 1000;
    let scissor_w = (width / 2).max(1).min(width.saturating_sub(shift));
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("escher-det-pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color {
                    r: 0.1,
                    g: 0.2,
                    b: 0.4,
                    a: 1.0,
                }),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_scissor_rect(shift, 0, scissor_w, height.max(1));
    pass.set_pipeline(pipeline);
    pass.draw(0..3, 0..1);
}

#[derive(Props, Clone)]
struct LiveClockedProps {
    ctx: Arc<HeadlessWgpuContext>,
    pipeline: Arc<wgpu::RenderPipeline>,
}

impl PartialEq for LiveClockedProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.ctx, &other.ctx) && Arc::ptr_eq(&self.pipeline, &other.pipeline)
    }
}

fn live_clocked_wgpu_page(props: LiveClockedProps) -> Element {
    let ctx = props.ctx.clone();
    let pipeline = props.pipeline.clone();
    let clock = use_context::<VirtualClock>();
    let attr = use_hook(move || {
        let widget = WgpuViewportWidget::from_wgpu(
            ctx,
            WgpuViewportOptions::default(),
            move |_device, _queue, encoder, view, width, height, _scale| {
                record_clocked_gradient_pass(&pipeline, encoder, view, width, height, clock.now());
            },
        );
        CustomWidgetAttr::new(widget)
    });
    rsx! {
        div {
            id: "live-det-root",
            style: "position: fixed; left: 0; top: 0; width: 800px; height: 600px;",
            object {
                id: "live-wgpu-vp",
                style: "position: absolute; left: 20px; top: 20px; display: block; width: 96px; height: 64px;",
                "data": attr,
            }
        }
    }
}

fn render_gradient_on_policy(policy: AdapterPolicy) -> (AdapterSummary, Raster, Raster) {
    let ctx = HeadlessWgpuContext::select(HeadlessWgpuOptions {
        policy,
        ..Default::default()
    })
    .expect("enumerated adapter policy initializes");
    let summary = ctx.summary();
    let target = OffscreenRenderTarget::new(&ctx, 64, 48, OffscreenTargetOptions::default())
        .expect("offscreen target creates");
    let pipeline = build_gradient_pipeline(ctx.device(), target.wgpu_format());

    let first = target
        .render_and_readback(&ctx, |_d, _q, encoder, view| {
            record_clocked_gradient_pass(&pipeline, encoder, view, 64, 48, Duration::ZERO);
        })
        .expect("first offscreen readback succeeds");
    let second = target
        .render_and_readback(&ctx, |_d, _q, encoder, view| {
            record_clocked_gradient_pass(&pipeline, encoder, view, 64, 48, Duration::ZERO);
        })
        .expect("second offscreen readback succeeds");
    assert!(raster_has_non_blank_pixels(&first));
    (summary, first, second)
}

#[test]
fn display_free_live_wgpu_determinism_and_cross_adapter_tolerance() {
    let out = Command::new(std::env::current_exe().expect("test exe"))
        .args([
            "--ignored",
            "--exact",
            "child_display_free_live_wgpu_determinism",
            "--nocapture",
        ])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("RUST_LOG")
        .output()
        .expect("live WGPU determinism child runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "live WGPU determinism child failed\nstdout:\n{}\nstderr:\n{stderr}",
        String::from_utf8_lossy(&out.stdout),
    );
    assert!(
        out.stderr.is_empty(),
        "expected 0 stderr bytes with DISPLAY/WAYLAND_DISPLAY/RUST_LOG unset, got {} bytes:\n{stderr}",
        out.stderr.len()
    );
}

#[test]
#[ignore = "spawned by display_free_live_wgpu_determinism_and_cross_adapter_tolerance"]
fn child_display_free_live_wgpu_determinism() {
    let adapters = enumerate_headless_adapters(BackendMask::PRIMARY, DEFAULT_DEVICE_TIMEOUT)
        .expect("headless adapter enumeration succeeds");

    if adapters.is_empty() {
        for policy in [
            AdapterPolicy::PreferHardware,
            AdapterPolicy::PreferSoftware,
            AdapterPolicy::HardwareOnly,
            AdapterPolicy::SoftwareOnly,
        ] {
            let err = HeadlessWgpuContext::select(HeadlessWgpuOptions {
                policy,
                ..Default::default()
            })
            .expect_err("zero-adapter host returns NoAdapter");
            assert_eq!(err, HeadlessWgpuError::NoAdapter);
            assert_host_sterile_adapter_error(err);
        }
        return;
    }

    let has_hardware = adapters.iter().any(|summary| summary.class.is_hardware());
    let has_software = adapters.iter().any(|summary| summary.class.is_software());

    let mut sw_gradient: Option<(AdapterSummary, Raster)> = None;
    if has_software {
        let (sw_summary, first, second) = render_gradient_on_policy(AdapterPolicy::SoftwareOnly);
        assert_eq!(
            recommend_verification_mode(sw_summary, sw_summary),
            PixelComparisonMode::PinnedExact
        );
        let exact = verify_pinned_exact(&first, &second, Some(sw_summary)).expect("sw exact");
        assert!(exact.passed, "software offscreen repeat exact: {exact}");
        assert_eq!(exact.metrics.max_channel_diff, 0);
        assert_eq!(exact.metrics.mismatched_pixels, 0);
        assert_eq!(exact.metrics.rmse, 0.0);

        let digest = raster_pixel_digest(&first).expect("sw digest");
        assert!(
            verify_pinned_digest(digest, &second, Some(sw_summary))
                .expect("sw pinned digest")
                .passed
        );

        // Clocked live WgpuViewportWidget::from_wgpu across both layout modes on software adapter.
        let ctx = Arc::new(
            HeadlessWgpuContext::select(HeadlessWgpuOptions {
                policy: AdapterPolicy::SoftwareOnly,
                ..Default::default()
            })
            .expect("software context initializes"),
        );
        let pipeline = Arc::new(build_gradient_pipeline(
            ctx.device(),
            wgpu::TextureFormat::Rgba8Unorm,
        ));
        let mut mode_t0: Vec<PixelDigest> = Vec::new();
        let mut mode_t250: Vec<PixelDigest> = Vec::new();
        for incremental in [false, true] {
            let ctx_boot = ctx.clone();
            let pipe_boot = pipeline.clone();
            let mut session = Session::start("live-det", move || {
                stand::boot_alone(
                    live_clocked_wgpu_page,
                    move || LiveClockedProps {
                        ctx: ctx_boot.clone(),
                        pipeline: pipe_boot.clone(),
                    },
                    stand::options(incremental),
                )
            })
            .expect("live clocked session boots");

            let r1 = session.harness_mut().screenshot().expect("live t0 shot 1");
            let r2 = session.harness_mut().screenshot().expect("live t0 shot 2");
            let rep_t0 = verify_pinned_exact(&r1, &r2, Some(sw_summary)).expect("live t0 exact");
            assert!(rep_t0.passed, "incremental={incremental}: live t0 exact");
            assert_eq!(session.harness().clock().now(), Duration::ZERO);

            assert!(session.run(&advance(250)).is_ok());
            assert_eq!(session.harness().clock().now(), Duration::from_millis(250));
            let r3 = session
                .harness_mut()
                .screenshot()
                .expect("live t250 shot 1");
            let r4 = session
                .harness_mut()
                .screenshot()
                .expect("live t250 shot 2");
            let rep_t250 =
                verify_pinned_exact(&r3, &r4, Some(sw_summary)).expect("live t250 exact");
            assert!(
                rep_t250.passed,
                "incremental={incremental}: live t250 exact"
            );
            assert_ne!(
                rep_t0.metrics.actual_digest, rep_t250.metrics.actual_digest,
                "incremental={incremental}: advance updates live WGPU viewport"
            );

            mode_t0.push(rep_t0.metrics.actual_digest);
            mode_t250.push(rep_t250.metrics.actual_digest);
        }
        assert_eq!(mode_t0[0], mode_t0[1], "live t=0 matches across modes");
        assert_eq!(
            mode_t250[0], mode_t250[1],
            "live t=250 matches across modes"
        );

        sw_gradient = Some((sw_summary, first));
    }

    if has_hardware {
        let (hw_summary, hw_first, hw_second) =
            render_gradient_on_policy(AdapterPolicy::HardwareOnly);
        let hw_repeat = verify_bounded_tolerance(
            &hw_first,
            &hw_second,
            PixelTolerance::cross_adapter_default(),
            Some(hw_summary),
        )
        .expect("hw repeat check");
        assert!(
            hw_repeat.passed,
            "hardware repeat within tolerance: {hw_repeat}"
        );

        if let Some((sw_summary, sw_first)) = sw_gradient {
            assert_eq!(
                recommend_verification_mode(hw_summary, sw_summary),
                PixelComparisonMode::BoundedTolerance
            );
            let cross = verify_bounded_tolerance(
                &sw_first,
                &hw_first,
                PixelTolerance::cross_adapter_default(),
                Some(hw_summary),
            )
            .expect("hw vs sw bounded check");
            assert!(
                cross.passed,
                "hardware vs software gradient must pass cross_adapter_default: {cross}"
            );
        }
    }
}
