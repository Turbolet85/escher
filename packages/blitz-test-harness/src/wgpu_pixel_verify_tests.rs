use std::error::Error;

use super::*;
use crate::headless_wgpu::{AdapterClass, AdapterSummary, BackendKind};
use crate::offscreen_wgpu::{MAX_OFFSCREEN_DIMENSION, MAX_READBACK_BYTES};

fn solid_raster(width: u32, height: u32, rgba: [u8; 4]) -> Raster {
    let mut bytes = Vec::with_capacity((width * height * BYTES_PER_PIXEL) as usize);
    for _ in 0..(width * height) {
        bytes.extend_from_slice(&rgba);
    }
    Raster {
        width,
        height,
        rgba: bytes,
    }
}

#[test]
fn sha256_matches_nist_fips_180_4_vectors_and_streaming_boundaries() {
    let cases = [
        (
            b"".as_slice(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        ),
        (
            b"abc".as_slice(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        // 55 bytes hits exact single-block padding boundary (buf_len = 56).
        (
            b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".as_slice(),
            "9f4390f8d30c2dd92ec9f095b65e2b9ae9b0a925a5258e241c9f1e910f734318",
        ),
        // 56 bytes forces two-block padding (buf_len = 57 > 56).
        (
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq".as_slice(),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        ),
        // 112 bytes exercises multi-block compression + remainder.
        (
            b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu"
                .as_slice(),
            "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1",
        ),
    ];

    for (input, expected_hex) in cases {
        let digest = PixelDigest::from_bytes(sha256_bytes(input));
        assert_eq!(digest.to_hex(), expected_hex);
        assert_eq!(digest.to_string(), expected_hex);
    }

    // Verify incremental streaming across partial, exact-64, and multi-block chunk boundaries.
    let payload: Vec<u8> = (0u8..=199u8).collect();
    let oneshot = sha256_bytes(&payload);
    for split_sizes in [&[1usize, 63, 64, 72][..], &[17, 19, 100, 64][..]] {
        let mut hasher = Sha256Hasher::new();
        let mut offset = 0usize;
        for &size in split_sizes {
            hasher.update(&payload[offset..offset + size]);
            offset += size;
        }
        assert_eq!(offset, payload.len());
        assert_eq!(hasher.finalize(), oneshot);
    }
}

#[test]
fn pixel_digest_hex_round_trip_and_pixel_free_debug() {
    let raw = sha256_bytes(b"escher-digest-test");
    let digest = PixelDigest::from_bytes(raw);
    assert_eq!(digest.as_bytes(), &raw);

    let lower = digest.to_hex();
    assert_eq!(lower.len(), 64);
    assert_eq!(PixelDigest::from_hex(&lower), Ok(digest));
    assert_eq!(PixelDigest::from_hex(&lower.to_uppercase()), Ok(digest));

    let dbg = format!("{digest:?}");
    assert_eq!(dbg, format!("PixelDigest(\"{lower}\")"));

    assert_eq!(
        PixelDigest::from_hex(""),
        Err(PixelVerifyError::InvalidDigestHex)
    );
    assert_eq!(
        PixelDigest::from_hex(&lower[..63]),
        Err(PixelVerifyError::InvalidDigestHex)
    );
    assert_eq!(
        PixelDigest::from_hex(&format!("{lower}0")),
        Err(PixelVerifyError::InvalidDigestHex)
    );

    let mut bad_hi = lower.clone();
    bad_hi.replace_range(0..1, "g");
    assert_eq!(
        PixelDigest::from_hex(&bad_hi),
        Err(PixelVerifyError::InvalidDigestHex)
    );

    let mut bad_lo = lower.clone();
    bad_lo.replace_range(1..2, "z");
    assert_eq!(
        PixelDigest::from_hex(&bad_lo),
        Err(PixelVerifyError::InvalidDigestHex)
    );
}

#[test]
fn pixel_verify_error_and_mode_strings_are_closed_and_host_sterile() {
    let errors = [
        (PixelVerifyError::EmptyRaster, "empty-raster"),
        (PixelVerifyError::MalformedRaster, "malformed-raster"),
        (PixelVerifyError::DimensionMismatch, "dimension-mismatch"),
        (PixelVerifyError::InvalidTolerance, "invalid-tolerance"),
        (PixelVerifyError::InvalidDigestHex, "invalid-digest-hex"),
    ];
    for (err, slug) in errors {
        assert_eq!(err.as_str(), slug);
        assert!(!err.meaning().is_empty());
        assert!(!err.remedy().is_empty());
        assert_ne!(err.meaning(), err.remedy());
        let display = err.to_string();
        assert!(display.contains(err.meaning()));
        assert!(display.contains(err.remedy()));
        assert!(err.source().is_none());
        for text in [err.as_str(), err.meaning(), err.remedy(), display.as_str()] {
            assert!(!text.contains('/') && !text.contains('\\'), "{text}");
        }
    }

    assert_eq!(PixelComparisonMode::PinnedExact.as_str(), "pinned-exact");
    assert_eq!(PixelComparisonMode::PinnedExact.to_string(), "pinned-exact");
    assert_eq!(
        PixelComparisonMode::BoundedTolerance.as_str(),
        "bounded-tolerance"
    );
    assert_eq!(
        PixelComparisonMode::BoundedTolerance.to_string(),
        "bounded-tolerance"
    );
}

#[test]
fn raster_pixel_digest_frames_dimensions_and_rejects_malformed_rasters() {
    let flat_bytes = vec![10, 20, 30, 255, 40, 50, 60, 255];
    let wide = Raster {
        width: 2,
        height: 1,
        rgba: flat_bytes.clone(),
    };
    let tall = Raster {
        width: 1,
        height: 2,
        rgba: flat_bytes,
    };
    let d_wide = raster_pixel_digest(&wide).expect("2x1 raster hashes");
    let d_tall = raster_pixel_digest(&tall).expect("1x2 raster hashes");
    assert_ne!(
        d_wide, d_tall,
        "dimension framing prevents 2x1 vs 1x2 collisions"
    );

    for (w, h) in [(0, 0), (0, 2), (2, 0)] {
        assert_eq!(
            raster_pixel_digest(&Raster {
                width: w,
                height: h,
                rgba: Vec::new(),
            }),
            Err(PixelVerifyError::EmptyRaster)
        );
    }
    assert_eq!(
        raster_pixel_digest(&Raster {
            width: 2,
            height: 2,
            rgba: vec![0u8; 15],
        }),
        Err(PixelVerifyError::MalformedRaster)
    );
    assert_eq!(
        raster_pixel_digest(&Raster {
            width: 2,
            height: 2,
            rgba: vec![0u8; 17],
        }),
        Err(PixelVerifyError::MalformedRaster)
    );
    assert_eq!(
        raster_pixel_digest(&Raster {
            width: u32::MAX,
            height: u32::MAX,
            rgba: Vec::new(),
        }),
        Err(PixelVerifyError::MalformedRaster)
    );
}

#[test]
fn tolerance_validation_accepts_bounds_and_rejects_non_finite_or_out_of_range() {
    assert_eq!(PixelTolerance::exact().validate(), Ok(()));
    assert_eq!(PixelTolerance::cross_adapter_default().validate(), Ok(()));
    assert_eq!(
        PixelTolerance {
            max_channel_diff: 255,
            max_mismatched_pixel_ratio: 1.0,
            max_rmse: 255.0,
        }
        .validate(),
        Ok(())
    );

    let invalid = [
        PixelTolerance {
            max_channel_diff: 1,
            max_mismatched_pixel_ratio: -0.01,
            max_rmse: 1.0,
        },
        PixelTolerance {
            max_channel_diff: 1,
            max_mismatched_pixel_ratio: 1.01,
            max_rmse: 1.0,
        },
        PixelTolerance {
            max_channel_diff: 1,
            max_mismatched_pixel_ratio: f64::NAN,
            max_rmse: 1.0,
        },
        PixelTolerance {
            max_channel_diff: 1,
            max_mismatched_pixel_ratio: f64::INFINITY,
            max_rmse: 1.0,
        },
        PixelTolerance {
            max_channel_diff: 1,
            max_mismatched_pixel_ratio: 0.5,
            max_rmse: -0.1,
        },
        PixelTolerance {
            max_channel_diff: 1,
            max_mismatched_pixel_ratio: 0.5,
            max_rmse: 255.1,
        },
        PixelTolerance {
            max_channel_diff: 1,
            max_mismatched_pixel_ratio: 0.5,
            max_rmse: f64::NAN,
        },
        PixelTolerance {
            max_channel_diff: 1,
            max_mismatched_pixel_ratio: 0.5,
            max_rmse: f64::INFINITY,
        },
    ];
    for tol in invalid {
        assert_eq!(tol.validate(), Err(PixelVerifyError::InvalidTolerance));
    }
}

#[test]
fn exact_vs_bounded_tolerance_verification_and_pixel_free_reports() {
    // Use distinctive sentinel pixel channel values (173, 211, 241, 255) to confirm non-leakage.
    let base = solid_raster(4, 4, [173, 211, 241, 255]);
    let identical = base.clone();
    let sw_adapter = AdapterSummary {
        class: AdapterClass::Software,
        backend: BackendKind::Vulkan,
    };

    let exact_ok = verify_pinned_exact(&base, &identical, Some(sw_adapter)).expect("exact ok");
    assert_eq!(exact_ok.mode, PixelComparisonMode::PinnedExact);
    assert!(exact_ok.passed);
    assert!(exact_ok.metrics.exact_match);
    assert_eq!(exact_ok.metrics.total_pixels, 16);
    assert_eq!(exact_ok.metrics.mismatched_pixels, 0);
    assert_eq!(exact_ok.metrics.mismatched_pixel_ratio, 0.0);
    assert_eq!(exact_ok.metrics.max_channel_diff, 0);
    assert_eq!(exact_ok.metrics.rmse, 0.0);
    assert_eq!(
        exact_ok.metrics.reference_digest,
        exact_ok.metrics.actual_digest
    );

    let digest_ok =
        verify_pinned_digest(exact_ok.metrics.reference_digest, &identical, None).expect("digest");
    assert!(digest_ok.passed);
    assert_eq!((digest_ok.width, digest_ok.height), (4, 4));
    assert_eq!(digest_ok.reference_digest, digest_ok.actual_digest);

    // 1-LSB perturbation fails exact and pinned-digest checks, passes cross-adapter default.
    let mut perturbed = base.clone();
    perturbed.rgba[0] = 174;
    let exact_fail = verify_pinned_exact(&base, &perturbed, None).expect("exact fail report");
    assert!(!exact_fail.passed);
    assert!(!exact_fail.metrics.exact_match);
    assert_eq!(exact_fail.metrics.mismatched_pixels, 1);
    assert_eq!(exact_fail.metrics.max_channel_diff, 1);
    assert!((exact_fail.metrics.mismatched_pixel_ratio - (1.0 / 16.0)).abs() < 1e-12);
    assert!((exact_fail.metrics.rmse - (1.0f64 / 64.0).sqrt()).abs() < 1e-12);
    assert_ne!(
        exact_fail.metrics.reference_digest,
        exact_fail.metrics.actual_digest
    );

    let digest_fail = verify_pinned_digest(
        exact_ok.metrics.reference_digest,
        &perturbed,
        Some(sw_adapter),
    )
    .expect("digest fail report");
    assert!(!digest_fail.passed);

    let bounded_ok = verify_bounded_tolerance(
        &base,
        &perturbed,
        PixelTolerance::cross_adapter_default(),
        Some(sw_adapter),
    )
    .expect("bounded ok");
    assert_eq!(bounded_ok.mode, PixelComparisonMode::BoundedTolerance);
    assert!(bounded_ok.passed);

    // Verify each tolerance axis independently rejects violations.
    let fail_channel = verify_bounded_tolerance(
        &base,
        &perturbed,
        PixelTolerance {
            max_channel_diff: 0,
            max_mismatched_pixel_ratio: 1.0,
            max_rmse: 10.0,
        },
        None,
    )
    .expect("channel limit check");
    assert!(!fail_channel.passed);

    let fail_ratio = verify_bounded_tolerance(
        &base,
        &perturbed,
        PixelTolerance {
            max_channel_diff: 4,
            max_mismatched_pixel_ratio: 0.01,
            max_rmse: 10.0,
        },
        None,
    )
    .expect("ratio limit check");
    assert!(!fail_ratio.passed);

    let fail_rmse = verify_bounded_tolerance(
        &base,
        &perturbed,
        PixelTolerance {
            max_channel_diff: 4,
            max_mismatched_pixel_ratio: 1.0,
            max_rmse: 0.01,
        },
        None,
    )
    .expect("rmse limit check");
    assert!(!fail_rmse.passed);

    // Exact-equality boundary passing across all three axes simultaneously:
    // 1 pixel with 1 channel off by 2 on a 4x4 raster => max_diff = 2, ratio = 1/16 = 0.0625,
    // rmse = sqrt(4 / 64) = 0.25.
    let mut exact_bound = base.clone();
    exact_bound.rgba[0] = 175;
    let bound_report = verify_bounded_tolerance(
        &base,
        &exact_bound,
        PixelTolerance {
            max_channel_diff: 2,
            max_mismatched_pixel_ratio: 0.0625,
            max_rmse: 0.25,
        },
        None,
    )
    .expect("exact-equality tolerance boundary");
    assert!(bound_report.passed);
    assert_eq!(bound_report.metrics.max_channel_diff, 2);
    assert_eq!(bound_report.metrics.mismatched_pixel_ratio, 0.0625);
    assert_eq!(bound_report.metrics.rmse, 0.25);

    // Direct pinned_exact_passed truth table checks.
    let d_a = exact_ok.metrics.reference_digest;
    let d_b = exact_fail.metrics.actual_digest;
    assert!(pinned_exact_passed(true, d_a, d_a));
    assert!(!pinned_exact_passed(false, d_a, d_a));
    assert!(!pinned_exact_passed(true, d_a, d_b));
    assert!(!pinned_exact_passed(false, d_a, d_b));

    // Structural regression fails cross_adapter_default cleanly.
    let regression = solid_raster(4, 4, [20, 40, 60, 255]);
    let reg_report = verify_bounded_tolerance(
        &base,
        &regression,
        PixelTolerance::cross_adapter_default(),
        None,
    )
    .expect("regression report");
    assert!(!reg_report.passed);
    assert!(reg_report.metrics.max_channel_diff > 100);
    assert!(reg_report.metrics.rmse > 100.0);

    // Dimension mismatch and invalid tolerance return closed errors.
    assert_eq!(
        compare_rasters(&base, &solid_raster(5, 4, [173, 211, 241, 255])),
        Err(PixelVerifyError::DimensionMismatch)
    );
    assert_eq!(
        compare_rasters(&base, &solid_raster(4, 5, [173, 211, 241, 255])),
        Err(PixelVerifyError::DimensionMismatch)
    );
    assert_eq!(
        verify_bounded_tolerance(
            &base,
            &identical,
            PixelTolerance {
                max_channel_diff: 1,
                max_mismatched_pixel_ratio: f64::NAN,
                max_rmse: 1.0,
            },
            None,
        ),
        Err(PixelVerifyError::InvalidTolerance)
    );

    // Debug and Display formatting must never emit sentinel raw pixel channel values.
    let formatted = [
        format!("{exact_ok}"),
        format!("{exact_ok:?}"),
        format!("{exact_fail}"),
        format!("{digest_ok}"),
        format!("{digest_fail}"),
        format!("{digest_fail:?}"),
        format!("{bounded_ok}"),
        format!("{}", exact_ok.metrics),
    ];
    for text in formatted {
        for sentinel in ["173", "211", "241"] {
            assert!(!text.contains(sentinel), "pixel byte leaked into: {text}");
        }
        assert!(!text.contains('/') && !text.contains('\\'), "{text}");
    }
    assert!(format!("{exact_ok}").contains("adapter=software (vulkan)"));
    assert!(format!("{digest_fail}").contains("adapter=software (vulkan)"));
}

#[test]
fn recommend_verification_mode_pins_identical_software_and_bounds_everything_else() {
    let all_backends = [
        BackendKind::Vulkan,
        BackendKind::Metal,
        BackendKind::Dx12,
        BackendKind::Gl,
        BackendKind::BrowserWebGpu,
        BackendKind::Noop,
        BackendKind::Other,
    ];
    for backend in all_backends {
        let sw = AdapterSummary {
            class: AdapterClass::Software,
            backend,
        };
        assert_eq!(
            recommend_verification_mode(sw, sw),
            PixelComparisonMode::PinnedExact,
            "same software backend {backend:?} uses PinnedExact"
        );
    }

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
    let igpu_metal = AdapterSummary {
        class: AdapterClass::IntegratedGpu,
        backend: BackendKind::Metal,
    };
    let vgpu_dx12 = AdapterSummary {
        class: AdapterClass::VirtualGpu,
        backend: BackendKind::Dx12,
    };

    for (lhs, rhs) in [
        (sw_vulkan, sw_metal),
        (hw_vulkan, sw_vulkan),
        (sw_vulkan, hw_vulkan),
        (hw_vulkan, hw_vulkan),
        (igpu_metal, vgpu_dx12),
    ] {
        assert_eq!(
            recommend_verification_mode(lhs, rhs),
            PixelComparisonMode::BoundedTolerance,
            "pair ({lhs}, {rhs}) must use BoundedTolerance"
        );
    }
}

#[test]
fn compute_scaled_offscreen_layout_bounds_extreme_dimensions_and_dpr() {
    let opts = OffscreenTargetOptions::default();

    let scaled = compute_scaled_offscreen_layout(
        100.0,
        50.0,
        2.0,
        &opts,
        MAX_OFFSCREEN_DIMENSION,
        MAX_READBACK_BYTES,
    )
    .expect("200x100 fits");
    assert_eq!((scaled.width(), scaled.height()), (200, 100));

    let frac = compute_scaled_offscreen_layout(
        101.0,
        61.0,
        1.5,
        &opts,
        MAX_OFFSCREEN_DIMENSION,
        MAX_READBACK_BYTES,
    )
    .expect("fractional DPR rounds cleanly");
    assert_eq!((frac.width(), frac.height()), (152, 92));

    // Invalid option bounds fail pre-flight.
    let bad_opts = OffscreenTargetOptions {
        max_dimension: 0,
        ..Default::default()
    };
    assert_eq!(
        compute_scaled_offscreen_layout(
            10.0,
            10.0,
            1.0,
            &bad_opts,
            MAX_OFFSCREEN_DIMENSION,
            MAX_READBACK_BYTES
        ),
        Err(OffscreenReadbackError::InvalidConfig)
    );

    // Invalid logical dimensions and DPR fail with InvalidConfig.
    for (w, h, dpr) in [
        (-1.0, 10.0, 1.0),
        (10.0, -1.0, 1.0),
        (f64::NAN, 10.0, 1.0),
        (10.0, f64::INFINITY, 1.0),
        (10.0, 10.0, 0.0),
        (10.0, 10.0, -2.0),
        (10.0, 10.0, f64::NAN),
        (10.0, 10.0, f64::INFINITY),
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
            Err(OffscreenReadbackError::InvalidConfig),
            "case ({w}, {h}, {dpr})"
        );
    }

    // Zero logical dimensions (including paired with oversized sibling axis) or sub-pixel values
    // rounding to 0 fail with EmptyDimensions.
    for (w, h, dpr) in [
        (0.0, 10.0, 1.0),
        (10.0, 0.0, 1.0),
        (0.01, 10.0, 1.0),
        (f64::MAX, 0.0, 2.0),
        (0.0, f64::MAX, 2.0),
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
            Err(OffscreenReadbackError::EmptyDimensions),
            "empty case ({w}, {h}, {dpr})"
        );
    }

    // Exact scale_logical_axis lower and upper clamp boundaries.
    assert_eq!(scale_logical_axis(1.0, 1.0, 64), Ok(1));
    assert_eq!(scale_logical_axis(0.5, 1.0, 64), Ok(1));
    assert_eq!(
        scale_logical_axis(0.4, 1.0, 64),
        Err(OffscreenReadbackError::EmptyDimensions)
    );
    assert_eq!(scale_logical_axis(64.0, 1.0, 64), Ok(64));
    assert_eq!(
        scale_logical_axis(65.0, 1.0, 64),
        Err(OffscreenReadbackError::DimensionsTooLarge)
    );

    // Extreme dimensions, huge DPR, and float overflow fail with DimensionsTooLarge.
    for (w, h, dpr, dev_max) in [
        (f64::MAX, 10.0, 2.0, MAX_OFFSCREEN_DIMENSION),
        (1000.0, 100.0, 16.0, MAX_OFFSCREEN_DIMENSION),
        (100.0, 600.0, 4.0, MAX_OFFSCREEN_DIMENSION),
        (200.0, 200.0, 2.0, 256),
    ] {
        assert_eq!(
            compute_scaled_offscreen_layout(w, h, dpr, &opts, dev_max, MAX_READBACK_BYTES),
            Err(OffscreenReadbackError::DimensionsTooLarge),
            "oversized case ({w}, {h}, {dpr}, dev_max={dev_max})"
        );
    }

    // Dimensions within texture cap but exceeding staging-buffer byte cap fail with ReadbackTooLarge.
    let tight_bytes = OffscreenTargetOptions {
        max_dimension: 1024,
        max_readback_bytes: 1024,
        ..Default::default()
    };
    assert_eq!(
        compute_scaled_offscreen_layout(
            64.0,
            64.0,
            2.0,
            &tight_bytes,
            MAX_OFFSCREEN_DIMENSION,
            MAX_READBACK_BYTES
        ),
        Err(OffscreenReadbackError::ReadbackTooLarge)
    );
    assert_eq!(
        compute_scaled_offscreen_layout(200.0, 200.0, 2.0, &opts, MAX_OFFSCREEN_DIMENSION, 1024),
        Err(OffscreenReadbackError::ReadbackTooLarge)
    );
}

#[test]
fn public_validate_raster_accepts_tightly_packed_rgba8_and_rejects_invalid_inputs() {
    let one_by_one = solid_raster(1, 1, [10, 20, 30, 255]);
    assert_eq!(validate_raster(&one_by_one), Ok(1));

    let four_by_three = solid_raster(4, 3, [1, 2, 3, 255]);
    assert_eq!(validate_raster(&four_by_three), Ok(12));

    for (w, h) in [(0, 0), (0, 4), (4, 0)] {
        assert_eq!(
            validate_raster(&Raster {
                width: w,
                height: h,
                rgba: Vec::new(),
            }),
            Err(PixelVerifyError::EmptyRaster)
        );
    }

    assert_eq!(
        validate_raster(&Raster {
            width: 2,
            height: 2,
            rgba: vec![0u8; 15],
        }),
        Err(PixelVerifyError::MalformedRaster)
    );
    assert_eq!(
        validate_raster(&Raster {
            width: 2,
            height: 2,
            rgba: vec![0u8; 17],
        }),
        Err(PixelVerifyError::MalformedRaster)
    );
    assert_eq!(
        validate_raster(&Raster {
            width: u32::MAX,
            height: u32::MAX,
            rgba: Vec::new(),
        }),
        Err(PixelVerifyError::MalformedRaster)
    );
}
