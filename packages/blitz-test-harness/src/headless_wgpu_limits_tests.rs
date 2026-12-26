use super::*;
use crate::offscreen_wgpu::{MAX_OFFSCREEN_DIMENSION, MAX_READBACK_BYTES};

#[test]
fn default_desired_limits_cap_textures_at_4k_and_retain_buffer_headroom() {
    assert_eq!(MAX_HEADLESS_TEXTURE_DIMENSION, MAX_OFFSCREEN_DIMENSION);
    assert_eq!(MAX_HEADLESS_TEXTURE_DIMENSION, 4096);

    let desired = default_headless_desired_limits();
    assert_eq!(desired.max_texture_dimension_1d, 4096);
    assert_eq!(desired.max_texture_dimension_2d, 4096);
    assert!(desired.max_buffer_size >= MAX_READBACK_BYTES);
    assert_eq!(desired.max_immediate_size, 0);
    assert_eq!(desired.max_mesh_workgroup_total_count, 0);
    assert_eq!(desired.max_blas_primitive_count, 0);
    assert_eq!(validate_limit_floor(&desired), Ok(()));
    assert_eq!(LimitNegotiation::default(), LimitNegotiation::up_to_4k());
    assert_eq!(LimitNegotiation::up_to_4k().validate(), Ok(()));
    assert_eq!(LimitNegotiation::require_4k().validate(), Ok(()));
}

#[test]
fn negotiate_clamps_high_end_adapter_to_4k_and_preserves_exact_4k() {
    let mut adapter_16k = wgpu::Limits::defaults();
    adapter_16k.max_texture_dimension_1d = 16384;
    adapter_16k.max_texture_dimension_2d = 16384;
    adapter_16k.max_buffer_size = 1024 * 1024 * 1024;

    let negotiated_16k =
        negotiate_adapter_limits(&adapter_16k, &LimitNegotiation::up_to_4k()).expect("16k ok");
    assert_eq!(negotiated_16k.max_texture_dimension_2d, 4096);
    assert_eq!(negotiated_16k.max_texture_dimension_1d, 4096);
    assert!(negotiated_16k.max_buffer_size >= MAX_READBACK_BYTES);
    assert!(negotiated_16k.check_limits(&adapter_16k));

    let negotiated_req_4k =
        negotiate_adapter_limits(&adapter_16k, &LimitNegotiation::require_4k()).expect("req 4k ok");
    assert_eq!(negotiated_req_4k.max_texture_dimension_2d, 4096);
    assert!(negotiated_req_4k.check_limits(&adapter_16k));

    let mut adapter_4k = wgpu::Limits::defaults();
    adapter_4k.max_texture_dimension_1d = 4096;
    adapter_4k.max_texture_dimension_2d = 4096;

    let negotiated_4k =
        negotiate_adapter_limits(&adapter_4k, &LimitNegotiation::up_to_4k()).expect("4k ok");
    assert_eq!(negotiated_4k.max_texture_dimension_2d, 4096);
    assert!(negotiated_4k.check_limits(&adapter_4k));

    // Even when desired requests 8192, negotiation caps 2D textures at 4096.
    let wide_desired = LimitNegotiation::with_floor_and_desired(
        wgpu::Limits::downlevel_defaults(),
        wgpu::Limits::defaults(),
    );
    let negotiated_wide =
        negotiate_adapter_limits(&adapter_16k, &wide_desired).expect("wide desired capped to 4k");
    assert_eq!(negotiated_wide.max_texture_dimension_2d, 4096);
}

#[test]
fn negotiate_degrades_on_2048_downlevel_adapter_and_refuses_require_4k() {
    let adapter_2048 = wgpu::Limits::downlevel_defaults();
    assert_eq!(adapter_2048.max_texture_dimension_2d, 2048);

    let negotiated = negotiate_adapter_limits(&adapter_2048, &LimitNegotiation::up_to_4k())
        .expect("2048 downlevel adapter degrades cleanly under up_to_4k");
    assert_eq!(negotiated.max_texture_dimension_2d, 2048);
    assert!(negotiated.check_limits(&adapter_2048));
    assert!(wgpu::Limits::downlevel_defaults().check_limits(&negotiated));

    let err = negotiate_adapter_limits(&adapter_2048, &LimitNegotiation::require_4k())
        .expect_err("2048 adapter must refuse require_4k");
    assert_eq!(err, HeadlessWgpuError::DeviceRequestFailed);
}

#[test]
fn negotiate_handles_alignment_intersection_and_unattainable_custom_floors() {
    // Ordering::Greater: lower alignment value is better on adapter; intersection picks worse (larger) of desired/adapter.
    let mut adapter_align_64 = default_headless_desired_limits();
    adapter_align_64.min_uniform_buffer_offset_alignment = 64;
    adapter_align_64.min_storage_buffer_offset_alignment = 64;

    let negotiated = negotiate_adapter_limits(&adapter_align_64, &LimitNegotiation::up_to_4k())
        .expect("adapter with stricter alignment 64 satisfies desired 256");
    assert_eq!(negotiated.min_uniform_buffer_offset_alignment, 256);
    assert_eq!(negotiated.min_storage_buffer_offset_alignment, 256);

    // Custom floor requiring 64-byte alignment succeeds on 64-byte adapter and refuses 256-byte adapter.
    let mut strict_align_floor = wgpu::Limits::downlevel_defaults();
    strict_align_floor.min_uniform_buffer_offset_alignment = 64;
    let strict_req = LimitNegotiation::with_floor(strict_align_floor);
    let negotiated_64 = negotiate_adapter_limits(&adapter_align_64, &strict_req)
        .expect("64-byte adapter satisfies 64-byte alignment floor");
    assert_eq!(negotiated_64.min_uniform_buffer_offset_alignment, 64);

    let adapter_align_256 = default_headless_desired_limits();
    assert_eq!(
        negotiate_adapter_limits(&adapter_align_256, &strict_req),
        Err(HeadlessWgpuError::DeviceRequestFailed)
    );

    // Adapter with worse alignment (512) fails default floor (256).
    let mut adapter_align_512 = default_headless_desired_limits();
    adapter_align_512.min_uniform_buffer_offset_alignment = 512;
    assert_eq!(
        negotiate_adapter_limits(&adapter_align_512, &LimitNegotiation::up_to_4k()),
        Err(HeadlessWgpuError::DeviceRequestFailed)
    );

    // Unattainable custom floors across multiple limit fields all map to DeviceRequestFailed.
    let baseline_adapter = wgpu::Limits::downlevel_defaults();
    let unattainable_floors = [
        wgpu::Limits {
            max_bind_groups: 16,
            ..wgpu::Limits::downlevel_defaults()
        },
        wgpu::Limits {
            max_storage_buffers_per_shader_stage: 16,
            ..wgpu::Limits::downlevel_defaults()
        },
        wgpu::Limits {
            max_color_attachments: 8,
            ..wgpu::Limits::downlevel_defaults()
        },
        wgpu::Limits {
            min_storage_buffer_offset_alignment: 32,
            ..wgpu::Limits::downlevel_defaults()
        },
    ];
    for floor in unattainable_floors {
        let req = LimitNegotiation::with_floor(floor);
        assert_eq!(req.validate(), Ok(()));
        assert_eq!(
            negotiate_adapter_limits(&baseline_adapter, &req),
            Err(HeadlessWgpuError::DeviceRequestFailed)
        );
    }
}

#[test]
fn validation_rejects_zero_non_pow2_out_of_range_and_incoherent_limits_panic_free() {
    let base = wgpu::Limits::downlevel_defaults();
    let structurally_invalid = [
        wgpu::Limits {
            max_texture_dimension_1d: 0,
            ..base.clone()
        },
        wgpu::Limits {
            max_texture_dimension_2d: 0,
            ..base.clone()
        },
        wgpu::Limits {
            max_texture_dimension_3d: 0,
            ..base.clone()
        },
        wgpu::Limits {
            max_texture_array_layers: 0,
            ..base.clone()
        },
        wgpu::Limits {
            max_buffer_size: 0,
            ..base.clone()
        },
        wgpu::Limits {
            max_color_attachments: 0,
            ..base.clone()
        },
        wgpu::Limits {
            max_bind_groups: 0,
            ..base.clone()
        },
        wgpu::Limits {
            max_bind_groups_plus_vertex_buffers: 0,
            ..base.clone()
        },
        wgpu::Limits {
            max_bindings_per_bind_group: 0,
            ..base.clone()
        },
        wgpu::Limits {
            max_vertex_buffers: 0,
            ..base.clone()
        },
        wgpu::Limits {
            max_vertex_attributes: 0,
            ..base.clone()
        },
        wgpu::Limits {
            max_vertex_buffer_array_stride: 0,
            ..base.clone()
        },
        wgpu::Limits {
            max_non_sampler_bindings: 0,
            ..base.clone()
        },
        wgpu::Limits {
            min_uniform_buffer_offset_alignment: 0,
            ..base.clone()
        },
        wgpu::Limits {
            min_uniform_buffer_offset_alignment: 48,
            ..base.clone()
        },
        wgpu::Limits {
            min_storage_buffer_offset_alignment: 0,
            ..base.clone()
        },
        wgpu::Limits {
            min_storage_buffer_offset_alignment: 96,
            ..base.clone()
        },
    ];

    let adapter = default_headless_desired_limits();
    for bad in structurally_invalid {
        assert_eq!(
            validate_explicit_limits(&bad),
            Err(HeadlessWgpuError::InvalidConfig)
        );
        assert_eq!(
            validate_limit_floor(&bad),
            Err(HeadlessWgpuError::InvalidConfig)
        );
        let req = LimitNegotiation::with_floor(bad.clone());
        assert_eq!(
            negotiate_adapter_limits(&adapter, &req),
            Err(HeadlessWgpuError::InvalidConfig)
        );
        let bad_desired = LimitNegotiation::with_floor_and_desired(base.clone(), bad);
        assert_eq!(
            negotiate_adapter_limits(&adapter, &bad_desired),
            Err(HeadlessWgpuError::InvalidConfig)
        );
    }

    // Out-of-range 2D texture floors above MAX_HEADLESS_TEXTURE_DIMENSION (4096).
    for oversized in [4097, 8192, u32::MAX] {
        let floor = wgpu::Limits {
            max_texture_dimension_2d: oversized,
            ..base.clone()
        };
        assert_eq!(validate_explicit_limits(&floor), Ok(()));
        assert_eq!(
            validate_limit_floor(&floor),
            Err(HeadlessWgpuError::InvalidConfig)
        );
        assert_eq!(
            negotiate_adapter_limits(&adapter, &LimitNegotiation::with_floor(floor)),
            Err(HeadlessWgpuError::InvalidConfig)
        );
    }

    // Floor exceeding capped desired target fails validation as InvalidConfig.
    let incoherent = LimitNegotiation::with_floor_and_desired(
        wgpu::Limits {
            max_texture_dimension_2d: 4096,
            ..base.clone()
        },
        wgpu::Limits {
            max_texture_dimension_2d: 2048,
            ..base.clone()
        },
    );
    assert_eq!(incoherent.validate(), Err(HeadlessWgpuError::InvalidConfig));
    assert_eq!(
        negotiate_adapter_limits(&adapter, &incoherent),
        Err(HeadlessWgpuError::InvalidConfig)
    );
}

#[test]
fn limit_negotiation_debug_and_display_are_host_sterile_and_hide_raw_limits() {
    let default_req = LimitNegotiation::up_to_4k();
    let custom_req = LimitNegotiation::with_floor_and_desired(
        wgpu::Limits {
            max_bind_groups: 7,
            max_buffer_size: 134_217_728,
            ..wgpu::Limits::downlevel_defaults()
        },
        wgpu::Limits {
            max_texture_dimension_2d: 16384,
            max_buffer_size: 268_435_456,
            ..wgpu::Limits::defaults()
        },
    );

    let default_dbg = format!("{default_req:?}");
    let default_disp = default_req.to_string();
    assert!(default_dbg.contains("default-up-to-4k"), "{default_dbg}");
    assert!(default_dbg.contains("4096"), "{default_dbg}");
    assert!(default_disp.contains("default-up-to-4k"), "{default_disp}");
    assert!(default_disp.contains("4096"), "{default_disp}");

    let custom_dbg = format!("{custom_req:?}");
    let custom_disp = custom_req.to_string();
    assert!(custom_dbg.contains("custom-floor"), "{custom_dbg}");
    assert!(custom_dbg.contains("4096"), "{custom_dbg}");
    assert!(custom_disp.contains("custom-floor"), "{custom_disp}");
    assert!(custom_disp.contains("4096"), "{custom_disp}");

    for rendered in [default_dbg, default_disp, custom_dbg, custom_disp] {
        for forbidden in [
            "16384",
            "134217728",
            "268435456",
            "max_buffer_size",
            "max_bind_groups",
            "/",
            "\\",
            "NVIDIA",
            "llvmpipe",
            "Mesa",
        ] {
            assert!(
                !rendered.contains(forbidden),
                "leaked raw limit or host token {forbidden:?} in {rendered}"
            );
        }
    }
}

#[test]
fn with_floor_caps_desired_2d_texture_dimension_at_4096_even_for_8192_floor() {
    let floor = wgpu::Limits {
        max_texture_dimension_2d: 8192,
        ..wgpu::Limits::downlevel_defaults()
    };
    let req = LimitNegotiation::with_floor(floor);
    assert_eq!(
        req.desired.max_texture_dimension_2d,
        MAX_HEADLESS_TEXTURE_DIMENSION
    );
    assert_eq!(req.floor.max_texture_dimension_2d, 8192);
    assert_eq!(req.validate(), Err(HeadlessWgpuError::InvalidConfig));
}
