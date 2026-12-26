//! Cross-OS headless WGPU adapter verification (Linux Vulkan/Lavapipe, macOS Metal, and Windows
//! DX12 WARP), unconditional zero-silent-skip CI witnesses, and honest `HeadlessWgpuError::NoAdapter`
//! / `Cause::RenderFailed` refusals on adapter-less hosts.
//!
//! Non-ignored tests run under `cargo test --workspace --locked` on every host, including GPU-less
//! Linux workstations, verifying host-sterile refusal paths and a negative control proving the CI
//! witness fails red when no Vulkan ICD is present. Explicit `#[ignore]` CI witnesses run under
//! `-- --ignored --exact` in CI legs with zero process environment variable reads and assert
//! 0-byte `stderr` when `DISPLAY`, `WAYLAND_DISPLAY`, and `RUST_LOG` are unset.

use std::process::{Command, Output};

use blitz_test_harness::{
    AdapterClass, AdapterPolicy, AdapterSummary, BackendKind, BackendMask, DEFAULT_DEVICE_TIMEOUT,
    HeadlessWgpuContext, HeadlessWgpuError, HeadlessWgpuOptions, MAX_OFFSCREEN_DIMENSION,
    MAX_READBACK_BYTES, OffscreenFormat, OffscreenRenderTarget, OffscreenTargetOptions,
    PixelComparisonMode, PixelTolerance, Raster, enumerate_headless_adapters,
    raster_has_non_blank_pixels, recommend_verification_mode, verify_bounded_tolerance,
    verify_pinned_exact, wgpu,
};
use escher_driver::{Cause, Outcome, Session};
use seven_guis::stand;

mod session_common;
use session_common::{
    act, canvas, click, drag_by, refused_unchanged, screenshot, screenshot_of, shot,
};
mod wgpu_common;
use wgpu_common::{
    assert_host_sterile_no_adapter_error, build_gradient_pipeline, record_gradient_pass,
};

const VIEWPORT: &str = "ws-viewport";
const ITEM_BEACON: &str = "ws-viewport///item-beacon";

fn hold_wgpu_scene(incremental: bool) -> Session {
    Session::start("wgpu-scene", move || {
        stand::boot_wgpu_scene(stand::options(incremental))
    })
    .expect("wgpu-scene is a valid stand session label")
}

#[track_caller]
fn verify_negotiated_4k_limits_and_readback(ctx: &HeadlessWgpuContext) {
    let expected_max_2d = ctx
        .adapter()
        .limits()
        .max_texture_dimension_2d
        .min(MAX_OFFSCREEN_DIMENSION);
    assert_eq!(
        ctx.device().limits().max_texture_dimension_2d,
        expected_max_2d,
        "negotiated 2D texture limit must match adapter limit capped at MAX_OFFSCREEN_DIMENSION"
    );
    if expected_max_2d >= MAX_OFFSCREEN_DIMENSION {
        let target = OffscreenRenderTarget::new(
            ctx,
            MAX_OFFSCREEN_DIMENSION,
            16,
            OffscreenTargetOptions {
                max_dimension: MAX_OFFSCREEN_DIMENSION,
                max_readback_bytes: MAX_READBACK_BYTES,
                ..Default::default()
            },
        )
        .expect("4096x16 offscreen target must allocate on 4K-capable adapter");
        let raster = target
            .clear_and_readback(
                ctx,
                wgpu::Color {
                    r: 0.25,
                    g: 0.5,
                    b: 0.75,
                    a: 1.0,
                },
            )
            .expect("4096x16 offscreen clear_and_readback must succeed");
        assert_eq!((raster.width, raster.height), (MAX_OFFSCREEN_DIMENSION, 16));
        assert!(
            raster_has_non_blank_pixels(&raster),
            "4096x16 rendered frame must be non-blank"
        );
    }
}

#[track_caller]
fn render_gradient_twice(ctx: &HeadlessWgpuContext) -> (Raster, Raster) {
    let target = OffscreenRenderTarget::new(ctx, 64, 48, OffscreenTargetOptions::default())
        .expect("offscreen target creates on selected adapter");
    let pipeline = build_gradient_pipeline(ctx.device(), target.wgpu_format());
    let clear = wgpu::Color {
        r: 0.08,
        g: 0.14,
        b: 0.28,
        a: 1.0,
    };

    let first = target
        .render_and_readback(ctx, |_device, _queue, encoder, view| {
            record_gradient_pass(&pipeline, encoder, view, clear);
        })
        .expect("first offscreen WGSL readback succeeds");
    let second = target
        .render_and_readback(ctx, |_device, _queue, encoder, view| {
            record_gradient_pass(&pipeline, encoder, view, clear);
        })
        .expect("second offscreen WGSL readback succeeds");

    assert!(
        raster_has_non_blank_pixels(&first),
        "first rendered WGSL frame must be non-blank"
    );
    assert!(
        raster_has_non_blank_pixels(&second),
        "second rendered WGSL frame must be non-blank"
    );
    (first, second)
}

#[track_caller]
fn assert_repeat_pixels_for_adapter(summary: AdapterSummary, first: &Raster, second: &Raster) {
    let recommended = recommend_verification_mode(summary, summary);
    if summary.class == AdapterClass::Software {
        assert_eq!(
            recommended,
            PixelComparisonMode::PinnedExact,
            "same software adapter must recommend PinnedExact"
        );
        let exact = verify_pinned_exact(first, second, Some(summary))
            .expect("pinned exact verification succeeds");
        assert!(
            exact.passed,
            "software adapter repeat must be bit-identical: {exact}"
        );
        assert_eq!(exact.metrics.max_channel_diff, 0);
        assert_eq!(exact.metrics.mismatched_pixels, 0);
    } else {
        assert_eq!(
            recommended,
            PixelComparisonMode::BoundedTolerance,
            "non-software adapter must recommend BoundedTolerance"
        );
        let bounded = verify_bounded_tolerance(
            first,
            second,
            PixelTolerance::cross_adapter_default(),
            Some(summary),
        )
        .expect("bounded tolerance verification succeeds");
        assert!(
            bounded.passed,
            "hardware adapter repeat must stay within cross-adapter tolerance: {bounded}"
        );
    }
}

#[track_caller]
fn verify_wgpu_scene_live_both_modes(expected_summary: Option<AdapterSummary>) {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_wgpu_scene(incremental);

        let reading = session
            .canvas(VIEWPORT)
            .expect("live wgpu-scene canvas inspection succeeds");
        let meta = reading
            .wgpu
            .expect("live wgpu-scene canvas carries WgpuViewportMetadata");
        if let Some(expected) = expected_summary {
            assert_eq!(
                meta.adapter, expected.class,
                "{mode}: wgpu-scene adapter class matches expected"
            );
            assert_eq!(
                meta.backend, expected.backend,
                "{mode}: wgpu-scene backend kind matches expected"
            );
        }
        assert_eq!(meta.format, OffscreenFormat::Rgba8Unorm, "{mode}: format");
        assert_eq!(meta.width, 696, "{mode}: content width == 696");
        assert_eq!(meta.height, 396, "{mode}: content height == 396");
        assert_eq!(meta.frames, 0, "{mode}: frames == 0 before screenshot");
        assert_eq!(meta.passes, 1, "{mode}: passes == 1");
        assert_eq!(meta.draws, 6, "{mode}: draws == 6");
        assert!(meta.non_blank, "{mode}: non_blank == true");

        let full_shot = shot(&mut session, &screenshot()).expect("full screenshot succeeds");
        assert_eq!(
            (full_shot.width, full_shot.height),
            (800, 600),
            "{mode}: full viewport screenshot is 800x600"
        );
        let after_full = session
            .canvas(VIEWPORT)
            .expect("canvas after full shot")
            .wgpu
            .expect("wgpu metadata after full shot");
        assert_eq!(
            after_full.frames, 1,
            "{mode}: full screenshot increments frames to 1"
        );

        let vp_boot =
            shot(&mut session, &screenshot_of(VIEWPORT)).expect("viewport screenshot succeeds");
        assert_eq!(
            (vp_boot.width, vp_boot.height),
            (700, 400),
            "{mode}: viewport element screenshot is 700x400"
        );
        let after_vp = session
            .canvas(VIEWPORT)
            .expect("canvas after viewport shot")
            .wgpu
            .expect("wgpu metadata after viewport shot");
        assert_eq!(
            after_vp.frames, 2,
            "{mode}: viewport screenshot increments frames to 2"
        );

        assert!(
            act(&mut session, &click("ws-select-next")).is_some_and(|a| a.settled)
                && act(&mut session, &drag_by(ITEM_BEACON, 32, 24)).is_some_and(|a| a.settled)
                && act(&mut session, &click("ws-zoom-in")).is_some_and(|a| a.settled)
                && act(&mut session, &click("ws-toggle-mode")).is_some_and(|a| a.settled),
            "{mode}: interactive mutations settle"
        );
        let vp_mutated =
            shot(&mut session, &screenshot_of(VIEWPORT)).expect("mutated screenshot succeeds");
        assert_ne!(
            vp_mutated.png, vp_boot.png,
            "{mode}: interactive mutations change rendered WGSL viewport pixels"
        );

        assert!(
            act(&mut session, &click("ws-reset")).is_some_and(|a| a.settled),
            "{mode}: reset settles"
        );
        let vp_reset =
            shot(&mut session, &screenshot_of(VIEWPORT)).expect("reset screenshot succeeds");
        assert_eq!(
            vp_reset.png, vp_boot.png,
            "{mode}: reset restores deterministic boot pixels"
        );

        let Outcome::CanvasSummary {
            wgpu: Some(meta_final),
            ..
        } = session
            .run(&canvas(VIEWPORT))
            .expect("final canvas summary runs")
        else {
            panic!("{mode}: final canvas summary carries WgpuViewportMetadata");
        };
        assert!(
            meta_final.passes == 1 && meta_final.draws == 6 && meta_final.non_blank,
            "{mode}: final tracked WGSL stats stay consistent"
        );
    }
}

#[track_caller]
fn assert_host_sterile_no_adapter(err: HeadlessWgpuError) {
    assert_host_sterile_no_adapter_error(err);
}

#[track_caller]
fn assert_all_policies_return_no_adapter() {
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
        .expect_err("adapter-less host must refuse selection as NoAdapter");
        assert_host_sterile_no_adapter(err);
    }
}

#[track_caller]
fn assert_wgpu_scene_refuses_honestly_both_modes() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_wgpu_scene(incremental);
        for (label, call) in [
            ("canvas", canvas(VIEWPORT)),
            ("screenshot", screenshot()),
            ("screenshot_of", screenshot_of(VIEWPORT)),
        ] {
            let (cause, unchanged) = refused_unchanged(&mut session, &call);
            assert_eq!(
                cause,
                Some(Cause::RenderFailed),
                "{mode}: adapter-less {label} refuses honestly as RenderFailed"
            );
            assert!(
                unchanged,
                "{mode}: adapter-less {label} leaves snapshot and focus unchanged"
            );
        }
    }
}

fn spawn_isolated_child(child: &str, extra_env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(std::env::current_exe().expect("test binary path"));
    cmd.args(["--ignored", "--exact", child, "--nocapture"])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("RUST_LOG");
    for &(key, value) in extra_env {
        cmd.env(key, value);
    }
    cmd.output().expect("isolated child test process runs")
}

#[track_caller]
fn assert_child_succeeded_with_zero_stderr(label: &str, output: &Output) {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "{label} failed (status={:?})\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status.code(),
    );
    assert!(
        output.stderr.is_empty(),
        "{label} must emit 0 bytes on stderr with DISPLAY/WAYLAND_DISPLAY/RUST_LOG unset, got {} bytes:\n{stderr}",
        output.stderr.len(),
    );
}

#[test]
fn forced_unavailable_backend_and_wgpu_scene_refuse_honestly_without_panic() {
    let err = HeadlessWgpuContext::select(HeadlessWgpuOptions {
        backends: BackendMask::EMPTY,
        ..Default::default()
    })
    .expect_err("BackendMask::EMPTY must refuse as NoAdapter");
    assert_host_sterile_no_adapter(err);

    let enumerated = enumerate_headless_adapters(BackendMask::EMPTY, DEFAULT_DEVICE_TIMEOUT)
        .expect("empty backend enumeration succeeds cleanly");
    assert!(enumerated.is_empty());

    #[cfg(target_os = "linux")]
    {
        let output = spawn_isolated_child(
            "child_linux_null_icd_honest_refusal",
            &[
                ("VK_ICD_FILENAMES", "/dev/null"),
                ("VK_DRIVER_FILES", "/dev/null"),
            ],
        );
        assert_child_succeeded_with_zero_stderr("child_linux_null_icd_honest_refusal", &output);
    }
}

#[test]
fn available_host_adapter_renders_deterministic_offscreen_frame_and_wgpu_scene() {
    let adapters = enumerate_headless_adapters(BackendMask::PRIMARY, DEFAULT_DEVICE_TIMEOUT)
        .expect("headless adapter enumeration succeeds");
    assert!(
        adapters.iter().all(|a| a.backend != BackendKind::Noop),
        "enumerated adapters must never contain noop backend"
    );

    if adapters.is_empty() {
        assert_all_policies_return_no_adapter();
        assert_wgpu_scene_refuses_honestly_both_modes();
        return;
    }

    let ctx = HeadlessWgpuContext::select(HeadlessWgpuOptions {
        policy: AdapterPolicy::PreferSoftware,
        ..Default::default()
    })
    .expect("available host adapter initializes");
    let (first, second) = render_gradient_twice(&ctx);
    assert_repeat_pixels_for_adapter(ctx.summary(), &first, &second);
    verify_wgpu_scene_live_both_modes(None);
}

#[cfg(target_os = "linux")]
#[test]
fn ci_provisioned_witness_fails_when_no_vulkan_icd_is_present() {
    let output = spawn_isolated_child(
        "child_ci_provisioned_wgpu_adapter_probe",
        &[
            ("VK_ICD_FILENAMES", "/dev/null"),
            ("VK_DRIVER_FILES", "/dev/null"),
        ],
    );
    assert!(
        !output.status.success(),
        "unconditional CI witness must fail red (never silently skip) when no Vulkan ICD is present\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "spawned by forced_unavailable_backend_and_wgpu_scene_refuse_honestly_without_panic"]
fn child_linux_null_icd_honest_refusal() {
    let adapters = enumerate_headless_adapters(BackendMask::PRIMARY, DEFAULT_DEVICE_TIMEOUT)
        .expect("adapter enumeration succeeds without panicking when Vulkan ICD is absent");
    assert!(
        adapters.is_empty(),
        "expected zero adapters with null Vulkan ICD, got {adapters:?}"
    );
    assert_all_policies_return_no_adapter();
    assert_wgpu_scene_refuses_honestly_both_modes();
}

#[test]
#[ignore = "unconditional cross-OS CI WGPU witness invoked via -- --ignored --exact"]
fn ci_provisioned_wgpu_adapter_renders_without_silent_skip() {
    let output = spawn_isolated_child("child_ci_provisioned_wgpu_adapter_probe", &[]);
    assert_child_succeeded_with_zero_stderr("child_ci_provisioned_wgpu_adapter_probe", &output);
}

#[test]
#[ignore = "spawned by ci_provisioned_wgpu_adapter_renders_without_silent_skip"]
fn child_ci_provisioned_wgpu_adapter_probe() {
    let adapters = enumerate_headless_adapters(BackendMask::PRIMARY, DEFAULT_DEVICE_TIMEOUT)
        .expect("headless adapter enumeration succeeds");
    assert!(
        !adapters.is_empty(),
        "CI runner must expose at least one headless WGPU adapter (zero silent skips)"
    );

    #[cfg(target_os = "linux")]
    {
        assert!(
            adapters.iter().any(|a| a.backend == BackendKind::Vulkan),
            "Linux CI must expose at least one Vulkan adapter, got {adapters:?}"
        );
        let ctx = HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy: AdapterPolicy::PreferSoftware,
            backends: BackendMask::VULKAN,
            ..Default::default()
        })
        .expect("Linux Vulkan adapter must initialize");
        assert_eq!(ctx.summary().backend, BackendKind::Vulkan);
        verify_negotiated_4k_limits_and_readback(&ctx);
        let (first, second) = render_gradient_twice(&ctx);
        assert_repeat_pixels_for_adapter(ctx.summary(), &first, &second);
        verify_wgpu_scene_live_both_modes(None);
    }

    #[cfg(target_os = "windows")]
    {
        let warp = AdapterSummary {
            class: AdapterClass::Software,
            backend: BackendKind::Dx12,
        };
        assert!(
            adapters.contains(&warp),
            "Windows CI must expose DX12 WARP software adapter ({warp}), got {adapters:?}"
        );
        let ctx = HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy: AdapterPolicy::SoftwareOnly,
            backends: BackendMask::DX12,
            ..Default::default()
        })
        .expect("Windows DX12 WARP adapter must initialize");
        let summary = ctx.summary();
        assert_eq!(summary, warp);
        assert_eq!(
            recommend_verification_mode(summary, summary),
            PixelComparisonMode::PinnedExact
        );
        verify_negotiated_4k_limits_and_readback(&ctx);
        let (first, second) = render_gradient_twice(&ctx);
        let report = verify_pinned_exact(&first, &second, Some(summary))
            .expect("Windows WARP pinned exact verification succeeds");
        assert!(
            report.passed,
            "Windows WARP repeat must match bit-identically: {report}"
        );
        assert_eq!(report.metrics.max_channel_diff, 0);
        assert_eq!(report.metrics.mismatched_pixels, 0);
        verify_wgpu_scene_live_both_modes(Some(warp));
    }

    #[cfg(target_os = "macos")]
    {
        assert!(
            adapters.iter().any(|a| a.backend == BackendKind::Metal),
            "macOS CI must expose at least one Metal adapter, got {adapters:?}"
        );
        let hw_ctx = HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy: AdapterPolicy::PreferHardware,
            backends: BackendMask::METAL,
            ..Default::default()
        })
        .expect("macOS PreferHardware Metal adapter must initialize");
        assert_eq!(hw_ctx.summary().backend, BackendKind::Metal);
        let sw_ctx = HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy: AdapterPolicy::PreferSoftware,
            backends: BackendMask::METAL,
            ..Default::default()
        })
        .expect("macOS PreferSoftware Metal adapter must initialize");
        assert_eq!(sw_ctx.summary().backend, BackendKind::Metal);
        verify_negotiated_4k_limits_and_readback(&hw_ctx);
        let (first, second) = render_gradient_twice(&hw_ctx);
        let repeat = verify_bounded_tolerance(
            &first,
            &second,
            PixelTolerance::cross_adapter_default(),
            Some(hw_ctx.summary()),
        )
        .expect("macOS Metal repeatability verification succeeds");
        assert!(
            repeat.passed,
            "macOS Metal repeat must stay within bounded tolerance: {repeat}"
        );
        verify_wgpu_scene_live_both_modes(None);
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "unconditional Linux Lavapipe CI witness invoked via -- --ignored --exact"]
fn ci_linux_software_adapter_lavapipe_strict() {
    let output = spawn_isolated_child("child_ci_linux_lavapipe_probe", &[]);
    assert_child_succeeded_with_zero_stderr("child_ci_linux_lavapipe_probe", &output);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "spawned by ci_linux_software_adapter_lavapipe_strict"]
fn child_ci_linux_lavapipe_probe() {
    let lavapipe = AdapterSummary {
        class: AdapterClass::Software,
        backend: BackendKind::Vulkan,
    };
    let ctx = HeadlessWgpuContext::select(HeadlessWgpuOptions {
        policy: AdapterPolicy::SoftwareOnly,
        backends: BackendMask::VULKAN,
        ..Default::default()
    })
    .expect("Linux CI must provide Vulkan software adapter (Lavapipe)");
    let summary = ctx.summary();
    assert_eq!(
        summary, lavapipe,
        "SoftwareOnly + VULKAN must select Software Vulkan (Lavapipe)"
    );
    assert_eq!(
        recommend_verification_mode(summary, summary),
        PixelComparisonMode::PinnedExact
    );
    assert_eq!(
        ctx.device().limits().max_texture_dimension_2d,
        MAX_OFFSCREEN_DIMENSION,
        "Lavapipe must negotiate 4096 2D texture ceiling"
    );
    verify_negotiated_4k_limits_and_readback(&ctx);
    let (first, second) = render_gradient_twice(&ctx);
    let exact = verify_pinned_exact(&first, &second, Some(summary))
        .expect("Lavapipe pinned exact verification succeeds");
    assert!(
        exact.passed,
        "Lavapipe repeat must match bit-identically: {exact}"
    );
    assert_eq!(exact.metrics.max_channel_diff, 0);
    assert_eq!(exact.metrics.mismatched_pixels, 0);
    verify_wgpu_scene_live_both_modes(Some(lavapipe));
}
