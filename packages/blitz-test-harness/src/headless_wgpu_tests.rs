use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, mpsc};
use std::time::{Duration, Instant};

use super::*;

fn candidate(class: AdapterClass, backend: BackendKind) -> AdapterCandidate {
    AdapterCandidate {
        summary: AdapterSummary { class, backend },
    }
}

#[test]
fn adapter_class_predicates_strings_and_mapping() {
    let cases = [
        (
            wgpu::DeviceType::DiscreteGpu,
            AdapterClass::DiscreteGpu,
            true,
            false,
            "discrete-gpu",
        ),
        (
            wgpu::DeviceType::IntegratedGpu,
            AdapterClass::IntegratedGpu,
            true,
            false,
            "integrated-gpu",
        ),
        (
            wgpu::DeviceType::VirtualGpu,
            AdapterClass::VirtualGpu,
            true,
            false,
            "virtual-gpu",
        ),
        (
            wgpu::DeviceType::Cpu,
            AdapterClass::Software,
            false,
            true,
            "software",
        ),
        (
            wgpu::DeviceType::Other,
            AdapterClass::Other,
            false,
            false,
            "other",
        ),
    ];

    for (device_type, expected, is_hw, is_sw, text) in cases {
        let class = AdapterClass::from_device_type(device_type);
        assert_eq!(class, expected);
        assert_eq!(class.is_hardware(), is_hw);
        assert_eq!(class.is_software(), is_sw);
        assert_eq!(class.as_str(), text);
        assert_eq!(class.to_string(), text);
    }
}

#[test]
fn backend_kind_strings_and_mapping() {
    let cases = [
        (wgpu::Backend::Vulkan, BackendKind::Vulkan, "vulkan"),
        (wgpu::Backend::Metal, BackendKind::Metal, "metal"),
        (wgpu::Backend::Dx12, BackendKind::Dx12, "dx12"),
        (wgpu::Backend::Gl, BackendKind::Gl, "gl"),
        (
            wgpu::Backend::BrowserWebGpu,
            BackendKind::BrowserWebGpu,
            "browser-webgpu",
        ),
        (wgpu::Backend::Noop, BackendKind::Noop, "noop"),
    ];

    for (backend, expected, text) in cases {
        let kind = BackendKind::from_backend(backend);
        assert_eq!(kind, expected);
        assert_eq!(kind.as_str(), text);
        assert_eq!(kind.to_string(), text);
    }
    assert_eq!(BackendKind::Other.as_str(), "other");
    assert_eq!(BackendKind::Other.to_string(), "other");
}

#[test]
fn adapter_summary_ignores_host_identifying_fields() {
    let mut info = wgpu::AdapterInfo::new(wgpu::DeviceType::DiscreteGpu, wgpu::Backend::Vulkan);
    info.name = "Secret Vendor GPU 9000".to_string();
    info.vendor = 0x10de;
    info.device = 0x2684;
    info.device_pci_bus_id = "0000:01:00.0".to_string();
    info.driver = "proprietary-driver".to_string();
    info.driver_info = "555.42.02".to_string();

    let summary = AdapterSummary::from_info(&info);
    assert_eq!(
        summary,
        AdapterSummary {
            class: AdapterClass::DiscreteGpu,
            backend: BackendKind::Vulkan,
        }
    );
    let displayed = summary.to_string();
    let debugged = format!("{summary:?}");
    assert_eq!(displayed, "discrete-gpu (vulkan)");
    for forbidden in ["Secret", "0000:01:00.0", "proprietary", "555.42"] {
        assert!(!displayed.contains(forbidden));
        assert!(!debugged.contains(forbidden));
    }
}

#[test]
fn backend_mask_operations_and_wgpu_conversion() {
    assert!(BackendMask::EMPTY.is_empty());
    assert_eq!(
        BackendMask::EMPTY.to_wgpu_backends(),
        wgpu::Backends::empty()
    );

    let combined = BackendMask::VULKAN.union(BackendMask::GL);
    assert!(!combined.is_empty());
    assert!(combined.contains(BackendMask::VULKAN));
    assert!(combined.contains(BackendMask::GL));
    assert!(!combined.contains(BackendMask::METAL));
    assert_eq!(
        combined.to_wgpu_backends(),
        wgpu::Backends::VULKAN | wgpu::Backends::GL
    );

    assert!(BackendMask::PRIMARY.contains(BackendMask::VULKAN));
    assert!(BackendMask::PRIMARY.contains(BackendMask::METAL));
    assert!(BackendMask::PRIMARY.contains(BackendMask::DX12));
    assert!(!BackendMask::PRIMARY.contains(BackendMask::GL));

    let all_wgpu = BackendMask::ALL_NATIVE.to_wgpu_backends();
    assert_eq!(
        all_wgpu,
        wgpu::Backends::VULKAN | wgpu::Backends::METAL | wgpu::Backends::DX12 | wgpu::Backends::GL
    );
    assert!(!all_wgpu.contains(wgpu::Backends::NOOP));
    assert!(!all_wgpu.contains(wgpu::Backends::BROWSER_WEBGPU));
}

#[test]
fn options_defaults_and_timeout_validation() {
    let defaults = HeadlessWgpuOptions::default();
    assert_eq!(defaults.policy, AdapterPolicy::PreferHardware);
    assert_eq!(defaults.backends, BackendMask::PRIMARY);
    assert_eq!(defaults.device_timeout, DEFAULT_DEVICE_TIMEOUT);
    assert_eq!(defaults.poll_timeout, DEFAULT_POLL_TIMEOUT);
    assert_eq!(defaults.required_features, wgpu::Features::empty());
    assert!(defaults.required_limits.is_none());
    assert_eq!(defaults.validate(), Ok(()));

    let at_max = HeadlessWgpuOptions {
        device_timeout: MAX_DEVICE_TIMEOUT,
        poll_timeout: MAX_POLL_TIMEOUT,
        ..Default::default()
    };
    assert_eq!(at_max.validate(), Ok(()));

    for invalid in [
        HeadlessWgpuOptions {
            device_timeout: Duration::ZERO,
            ..Default::default()
        },
        HeadlessWgpuOptions {
            device_timeout: MAX_DEVICE_TIMEOUT + Duration::from_millis(1),
            ..Default::default()
        },
        HeadlessWgpuOptions {
            poll_timeout: Duration::ZERO,
            ..Default::default()
        },
        HeadlessWgpuOptions {
            poll_timeout: MAX_POLL_TIMEOUT + Duration::from_millis(1),
            ..Default::default()
        },
    ] {
        assert_eq!(invalid.validate(), Err(HeadlessWgpuError::InvalidConfig));
    }
}

#[test]
fn error_messages_and_remedies_are_distinct_non_empty_and_path_free() {
    let variants = [
        HeadlessWgpuError::InvalidConfig,
        HeadlessWgpuError::NoAdapter,
        HeadlessWgpuError::DeviceRequestFailed,
        HeadlessWgpuError::TimedOut,
        HeadlessWgpuError::PollFailed,
    ];
    let mut meanings = HashSet::new();
    let mut remedies = HashSet::new();
    let mut displays = HashSet::new();

    for err in variants {
        let meaning = err.meaning();
        let remedy = err.remedy();
        let display = err.to_string();
        assert!(!meaning.is_empty());
        assert!(!remedy.is_empty());
        assert!(!meaning.contains('/'), "{meaning}");
        assert!(!remedy.contains('/'), "{remedy}");
        assert!(!display.contains('/'), "{display}");
        assert!(display.contains(meaning));
        assert!(display.contains(remedy));
        assert!(meanings.insert(meaning));
        assert!(remedies.insert(remedy));
        assert!(displays.insert(display));
    }
}

#[test]
fn select_candidate_rankings_across_all_policies() {
    let mixed = [
        candidate(AdapterClass::Other, BackendKind::Vulkan),
        candidate(AdapterClass::Software, BackendKind::Vulkan),
        candidate(AdapterClass::VirtualGpu, BackendKind::Vulkan),
        candidate(AdapterClass::IntegratedGpu, BackendKind::Vulkan),
        candidate(AdapterClass::DiscreteGpu, BackendKind::Vulkan),
    ];

    assert_eq!(
        select_candidate(AdapterPolicy::PreferHardware, &mixed),
        Ok(4)
    );
    assert_eq!(select_candidate(AdapterPolicy::HardwareOnly, &mixed), Ok(4));
    assert_eq!(
        select_candidate(AdapterPolicy::PreferSoftware, &mixed),
        Ok(1)
    );
    assert_eq!(select_candidate(AdapterPolicy::SoftwareOnly, &mixed), Ok(1));

    let software_and_other = [
        candidate(AdapterClass::Other, BackendKind::Vulkan),
        candidate(AdapterClass::Software, BackendKind::Vulkan),
    ];
    assert_eq!(
        select_candidate(AdapterPolicy::PreferHardware, &software_and_other),
        Ok(1)
    );
    assert_eq!(
        select_candidate(AdapterPolicy::HardwareOnly, &software_and_other),
        Err(HeadlessWgpuError::NoAdapter)
    );

    let hardware_only = [
        candidate(AdapterClass::VirtualGpu, BackendKind::Vulkan),
        candidate(AdapterClass::IntegratedGpu, BackendKind::Vulkan),
    ];
    assert_eq!(
        select_candidate(AdapterPolicy::PreferSoftware, &hardware_only),
        Ok(1)
    );
    assert_eq!(
        select_candidate(AdapterPolicy::SoftwareOnly, &hardware_only),
        Err(HeadlessWgpuError::NoAdapter)
    );

    let other_only = [candidate(AdapterClass::Other, BackendKind::Other)];
    assert_eq!(
        select_candidate(AdapterPolicy::PreferHardware, &other_only),
        Ok(0)
    );
    assert_eq!(
        select_candidate(AdapterPolicy::PreferSoftware, &other_only),
        Ok(0)
    );
    assert_eq!(
        select_candidate(AdapterPolicy::HardwareOnly, &other_only),
        Err(HeadlessWgpuError::NoAdapter)
    );
    assert_eq!(
        select_candidate(AdapterPolicy::SoftwareOnly, &other_only),
        Err(HeadlessWgpuError::NoAdapter)
    );

    assert_eq!(
        select_candidate(AdapterPolicy::PreferHardware, &[]),
        Err(HeadlessWgpuError::NoAdapter)
    );
}

#[test]
fn select_candidate_tie_breaks_by_backend_then_original_index_and_excludes_noop() {
    let backends = [
        candidate(AdapterClass::DiscreteGpu, BackendKind::Other),
        candidate(AdapterClass::DiscreteGpu, BackendKind::BrowserWebGpu),
        candidate(AdapterClass::DiscreteGpu, BackendKind::Gl),
        candidate(AdapterClass::DiscreteGpu, BackendKind::Vulkan),
        candidate(AdapterClass::DiscreteGpu, BackendKind::Dx12),
        candidate(AdapterClass::DiscreteGpu, BackendKind::Metal),
        candidate(AdapterClass::DiscreteGpu, BackendKind::Noop),
    ];
    assert_eq!(
        select_candidate(AdapterPolicy::PreferHardware, &backends),
        Ok(5)
    );
    assert_eq!(
        select_candidate(AdapterPolicy::PreferHardware, &backends[..5]),
        Ok(4)
    );
    assert_eq!(
        select_candidate(AdapterPolicy::PreferHardware, &backends[..4]),
        Ok(3)
    );
    assert_eq!(
        select_candidate(AdapterPolicy::PreferHardware, &backends[..3]),
        Ok(2)
    );
    assert_eq!(
        select_candidate(AdapterPolicy::PreferHardware, &backends[..2]),
        Ok(1)
    );
    assert_eq!(
        select_candidate(AdapterPolicy::PreferHardware, &backends[..1]),
        Ok(0)
    );

    let identical = [
        candidate(AdapterClass::IntegratedGpu, BackendKind::Vulkan),
        candidate(AdapterClass::IntegratedGpu, BackendKind::Vulkan),
    ];
    assert_eq!(
        select_candidate(AdapterPolicy::PreferHardware, &identical),
        Ok(0)
    );

    let noop_only = [
        candidate(AdapterClass::DiscreteGpu, BackendKind::Noop),
        candidate(AdapterClass::Software, BackendKind::Noop),
    ];
    for policy in [
        AdapterPolicy::PreferHardware,
        AdapterPolicy::PreferSoftware,
        AdapterPolicy::HardwareOnly,
        AdapterPolicy::SoftwareOnly,
    ] {
        assert_eq!(
            select_candidate(policy, &noop_only),
            Err(HeadlessWgpuError::NoAdapter)
        );
    }
}

#[test]
fn resolve_wgpu_backends_guards_empty_and_disjoint_sets() {
    assert_eq!(
        resolve_wgpu_backends(BackendMask::EMPTY, wgpu::Backends::VULKAN),
        Err(HeadlessWgpuError::NoAdapter)
    );
    assert_eq!(
        resolve_wgpu_backends(BackendMask::PRIMARY, wgpu::Backends::empty()),
        Err(HeadlessWgpuError::NoAdapter)
    );
    assert_eq!(
        resolve_wgpu_backends(BackendMask::METAL, wgpu::Backends::VULKAN),
        Err(HeadlessWgpuError::NoAdapter)
    );
    assert_eq!(
        resolve_wgpu_backends(BackendMask::PRIMARY, wgpu::Backends::VULKAN),
        Ok(wgpu::Backends::VULKAN)
    );
}

#[test]
fn instance_descriptor_is_display_free_and_sets_indirect_validation() {
    let desc = build_instance_descriptor(wgpu::Backends::VULKAN);
    assert!(desc.display.is_none());
    assert_eq!(desc.backends, wgpu::Backends::VULKAN);
    assert_eq!(desc.flags, wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL);
}

#[test]
fn run_bounded_and_recv_bounded_cover_success_timeout_and_disconnect() {
    assert_eq!(run_bounded(Duration::from_secs(10), || Ok(42u32)), Ok(42));
    assert_eq!(
        run_bounded::<u32, _>(Duration::from_secs(10), || Err(
            HeadlessWgpuError::NoAdapter
        )),
        Err(HeadlessWgpuError::NoAdapter)
    );
    let (release_tx, release_rx) = mpsc::channel::<()>();
    assert_eq!(
        run_bounded(Duration::from_millis(5), move || {
            let _ = release_rx.recv();
            Ok(1u32)
        }),
        Err(HeadlessWgpuError::TimedOut)
    );
    drop(release_tx);

    let (tx, rx) = mpsc::sync_channel::<Result<u32, HeadlessWgpuError>>(1);
    drop(tx);
    assert_eq!(
        recv_bounded(&rx, Duration::from_secs(1)),
        Err(HeadlessWgpuError::DeviceRequestFailed)
    );

    assert_eq!(map_device_request::<u32, ()>(Ok(7)), Ok(7));
    assert_eq!(
        map_device_request::<u32, ()>(Err(())),
        Err(HeadlessWgpuError::DeviceRequestFailed)
    );
}

#[test]
fn map_poll_result_covers_every_status_and_error() {
    assert_eq!(map_poll_result(Ok(wgpu::PollStatus::QueueEmpty)), Ok(true));
    assert_eq!(
        map_poll_result(Ok(wgpu::PollStatus::WaitSucceeded)),
        Ok(true)
    );
    assert_eq!(map_poll_result(Ok(wgpu::PollStatus::Poll)), Ok(false));
    assert_eq!(
        map_poll_result(Err(wgpu::PollError::Timeout)),
        Err(HeadlessWgpuError::TimedOut)
    );
    assert_eq!(
        map_poll_result(Err(wgpu::PollError::WrongSubmissionIndex(2, 1))),
        Err(HeadlessWgpuError::PollFailed)
    );
}

#[test]
fn init_gate_serializes_concurrent_work() {
    const THREADS: usize = 8;
    let gate = Arc::new(InitGate::new());
    let barrier = Arc::new(Barrier::new(THREADS));
    let active = Arc::new(AtomicUsize::new(0));
    let max_concurrent = Arc::new(AtomicUsize::new(0));

    let handles: Vec<_> = (0..THREADS)
        .map(|tid| {
            let gate = Arc::clone(&gate);
            let barrier = Arc::clone(&barrier);
            let active = Arc::clone(&active);
            let max_concurrent = Arc::clone(&max_concurrent);
            std::thread::spawn(move || {
                barrier.wait();
                run_bounded_on(&gate, Duration::from_secs(5), move || {
                    let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                    max_concurrent.fetch_max(now, Ordering::SeqCst);
                    for _ in 0..8 {
                        std::thread::yield_now();
                    }
                    active.fetch_sub(1, Ordering::SeqCst);
                    Ok(tid)
                })
            })
        })
        .collect();

    for (tid, handle) in handles.into_iter().enumerate() {
        let joined = handle.join();
        assert_eq!(joined.ok(), Some(Ok(tid)));
    }
    assert_eq!(max_concurrent.load(Ordering::SeqCst), 1);
    assert_eq!(active.load(Ordering::SeqCst), 0);
}

#[test]
fn init_gate_timeout_does_not_wedge_subsequent_callers() {
    let gate = Arc::new(InitGate::new());
    let (started_tx, started_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (done_tx, done_rx) = mpsc::channel::<()>();

    assert_eq!(
        run_bounded_on(&gate, Duration::from_millis(20), move || {
            let _ = started_tx.send(());
            let _ = release_rx.recv();
            let _ = done_tx.send(());
            Ok(1u32)
        }),
        Err(HeadlessWgpuError::TimedOut)
    );
    assert_eq!(started_rx.recv_timeout(Duration::from_secs(5)), Ok(()));

    // Past deadline while busy returns None immediately without spawning a worker.
    assert!(gate.acquire_until(Instant::now()).is_none());

    // Bounded wait while busy times out without leaking a worker thread.
    let worker_ran = Arc::new(AtomicUsize::new(0));
    let worker_ran_clone = Arc::clone(&worker_ran);
    assert_eq!(
        run_bounded_on(&gate, Duration::from_millis(15), move || {
            worker_ran_clone.fetch_add(1, Ordering::SeqCst);
            Ok(2u32)
        }),
        Err(HeadlessWgpuError::TimedOut)
    );
    assert_eq!(worker_ran.load(Ordering::SeqCst), 0);

    // Releasing the timed-out worker frees the gate for the next caller.
    drop(release_tx);
    assert_eq!(done_rx.recv_timeout(Duration::from_secs(5)), Ok(()));

    assert_eq!(
        run_bounded_on(&gate, Duration::from_secs(5), || Ok(3u32)),
        Ok(3)
    );
}

#[test]
fn init_gate_releases_permit_on_zero_remaining_and_worker_disconnect() {
    let gate = Arc::new(InitGate::new());

    // Zero timeout acquires and immediately drops the permit before spawning a worker.
    assert_eq!(
        run_bounded_on(&gate, Duration::ZERO, || Ok(1u32)),
        Err(HeadlessWgpuError::TimedOut)
    );
    assert_eq!(
        run_bounded_on(&gate, Duration::from_secs(5), || Ok(2u32)),
        Ok(2)
    );

    // Direct permit drop unblocks subsequent acquisition.
    let permit = gate.acquire_until(Instant::now() + Duration::from_secs(1));
    assert!(permit.is_some());
    assert!(gate.acquire_until(Instant::now()).is_none());
    drop(permit);
    assert_eq!(
        run_bounded_on(&gate, Duration::from_secs(5), || Ok(3u32)),
        Ok(3)
    );

    // Disconnected channel maps to DeviceRequestFailed.
    let (tx, rx) = mpsc::sync_channel::<Result<u32, HeadlessWgpuError>>(1);
    drop(tx);
    assert_eq!(
        recv_bounded(&rx, Duration::from_secs(1)),
        Err(HeadlessWgpuError::DeviceRequestFailed)
    );
}

#[test]
fn concurrent_headless_wgpu_init_stress_is_crash_free() {
    const THREADS: usize = 8;
    const ROUNDS: usize = 3;
    let barrier = Arc::new(Barrier::new(THREADS));
    let timeout = Duration::from_secs(30);

    let handles: Vec<_> = (0..THREADS)
        .map(|_| {
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                let mut observed = Vec::with_capacity(ROUNDS);
                for _ in 0..ROUNDS {
                    barrier.wait();
                    let summaries = enumerate_headless_adapters(BackendMask::PRIMARY, timeout);
                    assert!(summaries.is_ok(), "enumerate failed: {summaries:?}");
                    let summaries = summaries.unwrap_or_default();

                    let selected = HeadlessWgpuContext::select(HeadlessWgpuOptions {
                        policy: AdapterPolicy::PreferSoftware,
                        backends: BackendMask::PRIMARY,
                        device_timeout: timeout,
                        ..Default::default()
                    });
                    if summaries.is_empty() {
                        assert_eq!(selected.err(), Some(HeadlessWgpuError::NoAdapter));
                        observed.push(None);
                    } else {
                        assert!(selected.is_ok(), "select failed: {selected:?}");
                        if let Ok(ctx) = selected {
                            assert_eq!(ctx.poll_bounded(None), Ok(true));
                            let entry = (ctx.summary(), ctx.instance().clone());
                            drop(ctx);
                            observed.push(Some(entry));
                        }
                    }
                }
                observed
            })
        })
        .collect();

    let mut all_observations = Vec::with_capacity(THREADS * ROUNDS);
    for handle in handles {
        let joined = handle.join();
        assert!(joined.is_ok(), "stress worker thread panicked");
        if let Ok(mut items) = joined {
            all_observations.append(&mut items);
        }
    }

    assert_eq!(all_observations.len(), THREADS * ROUNDS);
    let first = &all_observations[0];
    for entry in &all_observations[1..] {
        assert_eq!(entry, first);
    }
}

#[test]
fn options_debug_is_host_sterile_and_builders_toggle_limit_mode() {
    let intersected = HeadlessWgpuOptions::default().with_adapter_intersected_limits();
    assert!(intersected.required_limits.is_none());
    let intersected_dbg = format!("{intersected:?}");
    assert!(
        intersected_dbg.contains("adapter-intersected"),
        "{intersected_dbg}"
    );
    assert!(
        intersected_dbg.contains("has_required_features: false"),
        "{intersected_dbg}"
    );

    let explicit_limits = wgpu::Limits {
        max_texture_dimension_2d: 16384,
        max_buffer_size: 134_217_728,
        ..wgpu::Limits::defaults()
    };
    let explicit = HeadlessWgpuOptions {
        required_features: wgpu::Features::POLYGON_MODE_LINE,
        ..Default::default()
    }
    .with_required_limits(explicit_limits);
    assert!(explicit.required_limits.is_some());
    let explicit_dbg = format!("{explicit:?}");
    assert!(explicit_dbg.contains("explicit"), "{explicit_dbg}");
    assert!(
        explicit_dbg.contains("has_required_features: true"),
        "{explicit_dbg}"
    );
    for forbidden in [
        "16384",
        "134217728",
        "268435456",
        "max_buffer_size",
        "max_texture_dimension_2d",
        "POLYGON_MODE_LINE",
    ] {
        assert!(
            !explicit_dbg.contains(forbidden),
            "HeadlessWgpuOptions Debug leaked {forbidden:?}: {explicit_dbg}"
        );
    }

    let back_to_intersected = explicit.with_adapter_intersected_limits();
    assert!(back_to_intersected.required_limits.is_none());
}

#[test]
fn options_validate_and_select_with_limits_reject_invalid_and_conflicting_configs() {
    let invalid_limits = wgpu::Limits {
        max_texture_dimension_2d: 0,
        ..wgpu::Limits::downlevel_defaults()
    };
    let invalid_opts = HeadlessWgpuOptions::default().with_required_limits(invalid_limits);
    assert_eq!(
        invalid_opts.validate(),
        Err(HeadlessWgpuError::InvalidConfig)
    );
    assert_eq!(
        HeadlessWgpuContext::select(invalid_opts).err(),
        Some(HeadlessWgpuError::InvalidConfig)
    );

    let non_pow2_align = wgpu::Limits {
        min_uniform_buffer_offset_alignment: 192,
        ..wgpu::Limits::downlevel_defaults()
    };
    assert_eq!(
        HeadlessWgpuOptions::default()
            .with_required_limits(non_pow2_align)
            .validate(),
        Err(HeadlessWgpuError::InvalidConfig)
    );

    // Conflicting dual-limit configuration: required_limits: Some(...) + select_with_limits.
    let conflicting =
        HeadlessWgpuOptions::default().with_required_limits(wgpu::Limits::downlevel_defaults());
    assert_eq!(
        HeadlessWgpuContext::select_with_limits(conflicting, LimitNegotiation::up_to_4k()).err(),
        Some(HeadlessWgpuError::InvalidConfig)
    );

    // Out-of-range negotiation floor (> 4096) rejected pre-flight before worker spawn.
    let over_4k_floor = LimitNegotiation::with_floor(wgpu::Limits {
        max_texture_dimension_2d: 4097,
        ..wgpu::Limits::downlevel_defaults()
    });
    assert_eq!(
        HeadlessWgpuContext::select_with_limits(HeadlessWgpuOptions::default(), over_4k_floor)
            .err(),
        Some(HeadlessWgpuError::InvalidConfig)
    );

    // Empty backend mask with valid negotiation refuses honestly as NoAdapter.
    assert_eq!(
        HeadlessWgpuContext::select_with_limits(
            HeadlessWgpuOptions {
                backends: BackendMask::EMPTY,
                ..Default::default()
            },
            LimitNegotiation::up_to_4k(),
        )
        .err(),
        Some(HeadlessWgpuError::NoAdapter)
    );
}

#[test]
fn resolve_device_limits_covers_negotiated_default_and_explicit_paths() {
    let mut adapter_16k = wgpu::Limits::defaults();
    adapter_16k.max_texture_dimension_2d = 16384;
    let adapter_2048 = wgpu::Limits::downlevel_defaults();

    // Default (None, None) negotiates up to 4096 on 16k adapter and 2048 on downlevel adapter.
    let def_16k = resolve_device_limits(&adapter_16k, None, None).expect("default 16k");
    assert_eq!(def_16k.max_texture_dimension_2d, 4096);
    let def_2048 = resolve_device_limits(&adapter_2048, None, None).expect("default 2048");
    assert_eq!(def_2048.max_texture_dimension_2d, 2048);

    // Explicit negotiation (None, Some(require_4k)) succeeds on 16k and refuses 2048.
    let req_16k = resolve_device_limits(&adapter_16k, None, Some(LimitNegotiation::require_4k()))
        .expect("require_4k 16k");
    assert_eq!(req_16k.max_texture_dimension_2d, 4096);
    assert_eq!(
        resolve_device_limits(&adapter_2048, None, Some(LimitNegotiation::require_4k())),
        Err(HeadlessWgpuError::DeviceRequestFailed)
    );

    // Explicit limits (Some(explicit), None) pass when satisfied and refuse panic-free otherwise.
    let explicit_ok = resolve_device_limits(
        &adapter_2048,
        Some(wgpu::Limits::downlevel_defaults()),
        None,
    )
    .expect("downlevel explicit ok");
    assert_eq!(explicit_ok.max_texture_dimension_2d, 2048);

    let unattainable = wgpu::Limits {
        max_bind_groups: u32::MAX,
        ..wgpu::Limits::downlevel_defaults()
    };
    assert_eq!(
        resolve_device_limits(&adapter_16k, Some(unattainable), None),
        Err(HeadlessWgpuError::DeviceRequestFailed)
    );
}

#[test]
fn with_adapter_intersected_limits_preserves_non_default_timeouts_and_fields() {
    let opts = HeadlessWgpuOptions {
        policy: AdapterPolicy::SoftwareOnly,
        backends: BackendMask::VULKAN,
        device_timeout: Duration::from_secs(12),
        poll_timeout: Duration::from_secs(7),
        required_features: wgpu::Features::POLYGON_MODE_LINE,
        required_limits: None,
    }
    .with_required_limits(wgpu::Limits::downlevel_defaults());

    assert!(opts.required_limits.is_some());
    let intersected = opts.with_adapter_intersected_limits();
    assert!(intersected.required_limits.is_none());
    assert_eq!(intersected.policy, AdapterPolicy::SoftwareOnly);
    assert_eq!(intersected.backends, BackendMask::VULKAN);
    assert_eq!(intersected.device_timeout, Duration::from_secs(12));
    assert_eq!(intersected.poll_timeout, Duration::from_secs(7));
    assert_eq!(
        intersected.required_features,
        wgpu::Features::POLYGON_MODE_LINE
    );
}
