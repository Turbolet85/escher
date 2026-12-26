//! Headless WGPU adapter discovery, deterministic policy-driven selection, bounded polling, and
//! host-sterile error handling without a display server (`DISPLAY` / `WAYLAND_DISPLAY` unset) and
//! with zero `stderr` output when `RUST_LOG` is unset.

use std::process::Command;
use std::time::Duration;

use blitz_test_harness::{
    AdapterCandidate, AdapterPolicy, AdapterSummary, BackendMask, DEFAULT_DEVICE_TIMEOUT,
    DEFAULT_POLL_TIMEOUT, HeadlessWgpuContext, HeadlessWgpuError, HeadlessWgpuOptions,
    MAX_DEVICE_TIMEOUT, MAX_POLL_TIMEOUT, enumerate_headless_adapters, select_candidate,
};

#[test]
fn empty_backend_mask_returns_host_sterile_no_adapter() {
    let err = HeadlessWgpuContext::select(HeadlessWgpuOptions {
        backends: BackendMask::EMPTY,
        ..Default::default()
    })
    .expect_err("empty backend mask must return NoAdapter");
    assert_eq!(err, HeadlessWgpuError::NoAdapter);

    let meaning = err.meaning();
    let remedy = err.remedy();
    let display = err.to_string();
    assert!(!meaning.is_empty());
    assert!(!remedy.is_empty());
    assert_ne!(meaning, remedy);
    assert!(!meaning.contains('/'), "{meaning}");
    assert!(!remedy.contains('/'), "{remedy}");
    assert!(!display.contains('/'), "{display}");
    assert!(display.contains(meaning));
    assert!(display.contains(remedy));

    let enumerated = enumerate_headless_adapters(BackendMask::EMPTY, DEFAULT_DEVICE_TIMEOUT)
        .expect("empty backend enumeration succeeds with empty list");
    assert!(enumerated.is_empty());
}

#[test]
fn invalid_timeouts_return_invalid_config_without_panicking() {
    let invalid_options = [
        HeadlessWgpuOptions {
            device_timeout: Duration::ZERO,
            ..Default::default()
        },
        HeadlessWgpuOptions {
            device_timeout: MAX_DEVICE_TIMEOUT + Duration::from_secs(1),
            ..Default::default()
        },
        HeadlessWgpuOptions {
            poll_timeout: Duration::ZERO,
            ..Default::default()
        },
        HeadlessWgpuOptions {
            poll_timeout: MAX_POLL_TIMEOUT + Duration::from_secs(1),
            ..Default::default()
        },
    ];

    for options in invalid_options {
        let err = HeadlessWgpuContext::select(options)
            .expect_err("out-of-bounds timeout must return InvalidConfig");
        assert_eq!(err, HeadlessWgpuError::InvalidConfig);
        assert!(!err.meaning().is_empty());
        assert!(!err.remedy().is_empty());
        assert!(!err.to_string().contains('/'));
    }

    assert_eq!(
        enumerate_headless_adapters(BackendMask::PRIMARY, Duration::ZERO),
        Err(HeadlessWgpuError::InvalidConfig)
    );
    assert_eq!(
        enumerate_headless_adapters(
            BackendMask::PRIMARY,
            MAX_DEVICE_TIMEOUT + Duration::from_secs(1),
        ),
        Err(HeadlessWgpuError::InvalidConfig)
    );
}

#[test]
fn headless_adapter_selection_without_display_server_and_zero_stderr() {
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "child_headless_wgpu_probe",
            "--nocapture",
        ])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("RUST_LOG")
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        output.status.success(),
        "headless child failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        output.stderr.is_empty(),
        "expected 0 bytes on stderr with RUST_LOG unset, got {} bytes:\n{stderr}",
        output.stderr.len()
    );
}

#[track_caller]
fn assert_selected_context(policy: AdapterPolicy, expected: AdapterSummary) {
    let ctx = HeadlessWgpuContext::select(HeadlessWgpuOptions {
        policy,
        ..Default::default()
    })
    .expect("expected policy to select an available adapter");

    assert_eq!(ctx.summary(), expected);
    assert_eq!(ctx.poll_timeout(), DEFAULT_POLL_TIMEOUT);
    assert_eq!(
        AdapterSummary::from_info(&ctx.adapter().get_info()),
        expected
    );
    let _ = ctx.instance();
    let _ = ctx.device();
    let _ = ctx.queue();
    let debug_repr = format!("{ctx:?}");
    assert!(debug_repr.contains("HeadlessWgpuContext"));
    assert_eq!(ctx.poll_bounded(None), Ok(true));
}

#[test]
#[ignore = "spawned as a child process by headless_adapter_selection_without_display_server_and_zero_stderr"]
fn child_headless_wgpu_probe() {
    let first = enumerate_headless_adapters(BackendMask::PRIMARY, DEFAULT_DEVICE_TIMEOUT)
        .expect("first headless enumeration must succeed");
    let second = enumerate_headless_adapters(BackendMask::PRIMARY, DEFAULT_DEVICE_TIMEOUT)
        .expect("second headless enumeration must succeed");
    assert_eq!(first, second, "adapter enumeration must be deterministic");

    let candidates: Vec<AdapterCandidate> = first
        .iter()
        .copied()
        .map(|summary| AdapterCandidate { summary })
        .collect();

    if first.is_empty() {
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
            .expect_err("host with zero adapters must return NoAdapter");
            assert_eq!(err, HeadlessWgpuError::NoAdapter);
        }
        return;
    }

    let has_hardware = first.iter().any(|summary| summary.class.is_hardware());
    let has_software = first.iter().any(|summary| summary.class.is_software());

    if has_hardware {
        let prefer_hw_expected =
            first[select_candidate(AdapterPolicy::PreferHardware, &candidates).unwrap()];
        let hw_only_expected =
            first[select_candidate(AdapterPolicy::HardwareOnly, &candidates).unwrap()];
        assert!(prefer_hw_expected.class.is_hardware());
        assert!(hw_only_expected.class.is_hardware());

        assert_selected_context(AdapterPolicy::PreferHardware, prefer_hw_expected);
        assert_selected_context(AdapterPolicy::PreferHardware, prefer_hw_expected);
        assert_selected_context(AdapterPolicy::HardwareOnly, hw_only_expected);
    } else {
        let err = HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy: AdapterPolicy::HardwareOnly,
            ..Default::default()
        })
        .expect_err("HardwareOnly must not silently fall back when no hardware adapter exists");
        assert_eq!(err, HeadlessWgpuError::NoAdapter);
    }

    if has_software {
        let prefer_sw_expected =
            first[select_candidate(AdapterPolicy::PreferSoftware, &candidates).unwrap()];
        let sw_only_expected =
            first[select_candidate(AdapterPolicy::SoftwareOnly, &candidates).unwrap()];
        assert!(prefer_sw_expected.class.is_software());
        assert!(sw_only_expected.class.is_software());

        assert_selected_context(AdapterPolicy::PreferSoftware, prefer_sw_expected);
        assert_selected_context(AdapterPolicy::PreferSoftware, prefer_sw_expected);
        assert_selected_context(AdapterPolicy::SoftwareOnly, sw_only_expected);
    } else {
        let err = HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy: AdapterPolicy::SoftwareOnly,
            ..Default::default()
        })
        .expect_err("SoftwareOnly must not silently fall back when no software adapter exists");
        assert_eq!(err, HeadlessWgpuError::NoAdapter);

        let prefer_sw_expected =
            first[select_candidate(AdapterPolicy::PreferSoftware, &candidates).unwrap()];
        assert_selected_context(AdapterPolicy::PreferSoftware, prefer_sw_expected);
    }
}
