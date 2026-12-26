use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use super::*;

#[test]
fn failure_kind_and_device_lost_reason_strings_and_summaries_are_distinct_and_sterile() {
    let kinds = [
        (WgpuFailureKind::ShaderCompilation, "shader-compilation"),
        (WgpuFailureKind::PipelineValidation, "pipeline-validation"),
        (WgpuFailureKind::Validation, "validation"),
        (WgpuFailureKind::OutOfMemory, "out-of-memory"),
        (WgpuFailureKind::Internal, "internal"),
        (WgpuFailureKind::DeviceLost, "device-lost"),
        (WgpuFailureKind::ReadbackFailed, "readback-failed"),
    ];
    let mut names = HashSet::new();
    let mut summaries = HashSet::new();
    for (kind, name) in kinds {
        assert_eq!(kind.as_str(), name);
        assert_eq!(kind.to_string(), name);
        let summary = kind.summary();
        assert!(!summary.is_empty());
        assert!(!summary.contains('/'));
        assert!(!summary.contains('\\'));
        assert!(names.insert(name));
        assert!(summaries.insert(summary));
    }
    assert_eq!(names.len(), 7);
    assert_eq!(summaries.len(), 7);

    assert_eq!(
        WgpuDeviceLostReason::from_wgpu(wgpu::DeviceLostReason::Unknown),
        WgpuDeviceLostReason::Unknown
    );
    assert_eq!(
        WgpuDeviceLostReason::from_wgpu(wgpu::DeviceLostReason::Destroyed),
        WgpuDeviceLostReason::Destroyed
    );
    assert_eq!(WgpuDeviceLostReason::Unknown.as_str(), "unknown");
    assert_eq!(WgpuDeviceLostReason::Unknown.to_string(), "unknown");
    assert_eq!(WgpuDeviceLostReason::Destroyed.as_str(), "destroyed");
    assert_eq!(WgpuDeviceLostReason::Destroyed.to_string(), "destroyed");
}

#[test]
fn classify_validation_message_partitions_pipeline_shader_device_lost_and_general() {
    let cases = [
        (
            "In Device::create_render_pipeline: Color target format mismatch",
            WgpuFailureKind::PipelineValidation,
        ),
        (
            "In Device::create_compute_pipeline: Entry point 'cs_main' not found",
            WgpuFailureKind::PipelineValidation,
        ),
        (
            "Error matching ShaderStages(FRAGMENT) against the pipeline layout",
            WgpuFailureKind::PipelineValidation,
        ),
        (
            "Incompatible bind group layout on vertex state",
            WgpuFailureKind::PipelineValidation,
        ),
        (
            "In Device::create_shader_module: WGSL parse error",
            WgpuFailureKind::ShaderCompilation,
        ),
        (
            "Naga shader validation failed for GLSL fragment",
            WgpuFailureKind::ShaderCompilation,
        ),
        (
            "SPIR-V module invalid opcode",
            WgpuFailureKind::ShaderCompilation,
        ),
        (
            "Device has been destroyed prior to submission",
            WgpuFailureKind::DeviceLost,
        ),
        ("The graphics device is lost", WgpuFailureKind::DeviceLost),
        (
            "Copy texture bytes_per_row must be a multiple of 256",
            WgpuFailureKind::Validation,
        ),
    ];
    for (msg, expected) in cases {
        assert_eq!(classify_validation_message(msg), expected, "{msg}");
    }
}

#[test]
fn classify_wgpu_error_handles_all_three_variants() {
    let oom = wgpu::Error::OutOfMemory {
        source: Box::new(std::io::Error::other("oom")),
    };
    let oom_diag = classify_wgpu_error(&oom);
    assert_eq!(oom_diag.kind, WgpuFailureKind::OutOfMemory);
    assert_eq!(oom_diag.reason, None);
    assert_eq!(oom_diag.cut, 0);

    let validation = wgpu::Error::Validation {
        source: Box::new(std::io::Error::other("val")),
        description:
            "In Device::create_shader_module with label 'secret-shd' at /home/alice/app.rs:9:1\n\
             ┌─ wgsl:1:1\n\
             │\n\
             1 │ @fragment fn fs_main() { let secret = 1; }\n\
             │ ^^^^^^^^ unknown token"
                .to_string(),
    };
    let val_diag = classify_wgpu_error(&validation);
    assert_eq!(val_diag.kind, WgpuFailureKind::ShaderCompilation);
    assert!(!val_diag.message.contains("secret-shd"));
    assert!(!val_diag.message.contains("/home/alice"));
    assert!(!val_diag.message.contains("@fragment"));
    assert!(!val_diag.message.contains("fs_main"));
    assert!(val_diag.message.contains("create_shader_module"));

    let internal = wgpu::Error::Internal {
        source: Box::new(std::io::Error::other("int")),
        description: "Driver /usr/lib/libvulkan_radeon.so.1 failed for VkDevice(0xdeadbeef)"
            .to_string(),
    };
    let int_diag = classify_wgpu_error(&internal);
    assert_eq!(int_diag.kind, WgpuFailureKind::Internal);
    assert!(!int_diag.message.contains("libvulkan_radeon"));
    assert!(!int_diag.message.contains("0xdeadbeef"));
    assert!(!int_diag.message.contains("VkDevice"));
    assert!(int_diag.message.contains("[path]"));
    assert!(int_diag.message.contains("[handle]"));
}

#[test]
fn scrub_wgpu_message_redacts_paths_shader_source_labels_and_handles() {
    let raw = "\
Validation failed in label: Some(\"secret-viewport-42\") with label 'my-pass' labeled secret_tag\n\
Driver paths: /home/bob/proj/a.wgsl /Users/carol/lib.dylib /tmp/x /var/log/g /opt/gpu/lib.so.2\n\
Windows paths: C:\\Users\\dave\\nvoglv64.dll \\\\fileserver\\share\\shader.wgsl file:///etc/passwd\n\
Source loc: packages/demo/src/main.rs:142:17\n\
Handles: Id(12, 3, Vulkan) NodeId(99) VkShaderModule(0x1a2b) handle=0xfeed 0xDEADBEEF\n\
┌─ wgsl:4:5\n\
│\n\
4 │ @vertex fn vs_main() -> @builtin(position) vec4<f32> {\n\
5 │     var<private> secret_var: f32 = 1.0;\n\
  │     ^^^^^^^^^^\n\
struct SecretUniform { x: f32 }\n\
#version 450\n\
layout(location = 0) in vec3 pos;\n\
12 | uniform sampler2D tex;\n\
   ~~~~~~\n\
Reason: color target format incompatible";

    let (scrubbed, cut) = scrub_wgpu_message(raw);
    assert_eq!(cut, 0);
    assert!(scrubbed.contains("Validation failed"));
    assert!(scrubbed.contains("Reason: color target format incompatible"));
    assert!(scrubbed.contains("label [redacted]"));
    assert!(scrubbed.contains("labeled [redacted]"));
    assert!(scrubbed.contains("[path]"));
    assert!(scrubbed.contains("[handle]"));
    assert!(scrubbed.contains("handle=[redacted]"));

    for forbidden in [
        "secret-viewport-42",
        "my-pass",
        "secret_tag",
        "/home/bob",
        "/Users/carol",
        "/tmp/x",
        "/var/log",
        "/opt/gpu",
        "lib.so",
        "lib.dylib",
        "nvoglv64.dll",
        "C:\\Users",
        "\\\\fileserver",
        "file://",
        "main.rs:142",
        "Id(12",
        "NodeId(99)",
        "VkShaderModule",
        "0x1a2b",
        "0xfeed",
        "0xDEADBEEF",
        "@vertex",
        "vs_main",
        "secret_var",
        "SecretUniform",
        "#version",
        "layout(",
        "sampler2D",
        "┌─",
        "│",
        "~~~~",
    ] {
        assert!(
            !scrubbed.contains(forbidden),
            "scrubbed output leaked {forbidden:?}: {scrubbed}"
        );
    }
}

#[test]
fn scrub_wgpu_message_handles_unclosed_quotes_escaped_quotes_and_utf8_truncation() {
    let escaped = r#"Pipeline with label "a \"quoted\" secret" and label 'unclosed secret"#;
    let (cleaned, cut) = scrub_wgpu_message(escaped);
    assert_eq!(cut, 0);
    assert!(!cleaned.contains("quoted"));
    assert!(!cleaned.contains("unclosed"));
    assert!(cleaned.contains("label [redacted]"));

    let wgpu30 = "In Device::create_shader_module, label = 'secret-shd': Shader 'secret-naga' parsing error on ShaderModule with 'secret-mod' label";
    let (cleaned30, cut30) = scrub_wgpu_message(wgpu30);
    assert_eq!(cut30, 0);
    assert!(!cleaned30.contains("secret-shd"), "{cleaned30}");
    assert!(!cleaned30.contains("secret-naga"), "{cleaned30}");
    assert!(!cleaned30.contains("secret-mod"), "{cleaned30}");
    assert!(cleaned30.contains("label [redacted]"));
    assert!(cleaned30.contains("Shader [redacted]"));
    assert!(cleaned30.contains("with [redacted] label"));

    let exact = "x".repeat(WGPU_DIAGNOSTIC_MAX_BYTES);
    assert_eq!(scrub_wgpu_message(&exact), (exact.clone(), 0));

    let over = "a".repeat(WGPU_DIAGNOSTIC_MAX_BYTES + 25);
    let (kept, cut) = scrub_wgpu_message(&over);
    assert_eq!(kept.len(), WGPU_DIAGNOSTIC_MAX_BYTES);
    assert_eq!(cut, 25);

    // Multi-byte UTF-8 boundary: 1023 ASCII bytes + 2-byte 'é' must truncate to 1023 with cut = 2.
    let utf8_boundary = format!("{}é", "a".repeat(WGPU_DIAGNOSTIC_MAX_BYTES - 1));
    let (kept_u, cut_u) = scrub_wgpu_message(&utf8_boundary);
    assert_eq!(kept_u.len(), WGPU_DIAGNOSTIC_MAX_BYTES - 1);
    assert_eq!(cut_u, 2);
    assert_eq!(kept_u.len() + cut_u, utf8_boundary.len());
}

#[test]
fn diagnostic_constructors_display_and_sterile_debug_cover_empty_and_populated_messages() {
    let from_kind = WgpuDiagnostic::from_kind(WgpuFailureKind::DeviceLost);
    assert_eq!(from_kind.kind, WgpuFailureKind::DeviceLost);
    assert_eq!(from_kind.reason, Some(WgpuDeviceLostReason::Unknown));
    assert!(from_kind.to_string().contains("device-lost (unknown)"));

    let from_other = WgpuDiagnostic::from_kind(WgpuFailureKind::ReadbackFailed);
    assert_eq!(from_other.reason, None);
    assert!(from_other.to_string().contains("readback-failed:"));

    // Pure shader source input scrubs to empty and falls back to fixed summary.
    let empty_val = WgpuDiagnostic::from_validation_text("┌─ wgsl:1:1\n@fragment fn fs() {}");
    assert_eq!(empty_val.kind, WgpuFailureKind::ShaderCompilation);
    assert_eq!(
        empty_val.message,
        WgpuFailureKind::ShaderCompilation.summary()
    );

    let empty_int = WgpuDiagnostic::from_internal_text("   \n\t  ");
    assert_eq!(empty_int.message, WgpuFailureKind::Internal.summary());

    let empty_lost_destroyed =
        WgpuDiagnostic::from_device_lost(WgpuDeviceLostReason::Destroyed, "");
    assert_eq!(
        empty_lost_destroyed.message,
        "WGPU graphics device was destroyed"
    );
    let empty_lost_unknown = WgpuDiagnostic::from_device_lost(WgpuDeviceLostReason::Unknown, "");
    assert_eq!(
        empty_lost_unknown.message,
        WgpuFailureKind::DeviceLost.summary()
    );

    let lost_val = WgpuDiagnostic::from_validation_text("Device has been destroyed");
    assert_eq!(lost_val.kind, WgpuFailureKind::DeviceLost);
    assert_eq!(lost_val.reason, Some(WgpuDeviceLostReason::Unknown));

    let diag = WgpuDiagnostic::from_internal_text("secret-token-for-debug-check");
    let dbg = format!("{diag:?}");
    assert!(dbg.contains("WgpuDiagnostic"));
    assert!(dbg.contains("bytes"));
    assert!(!dbg.contains("secret-token-for-debug-check"));
}

#[test]
fn wgpu_error_state_caps_diagnostics_tracks_device_loss_and_recovers_from_poison() {
    let state = Arc::new(WgpuErrorState::default());
    assert!(!state.is_device_lost());
    assert_eq!(state.device_lost_reason(), None);
    assert_eq!(state.last_diagnostic(), None);
    assert!(state.drain_diagnostics().is_empty());

    for idx in 0..(WGPU_DIAGNOSTICS_KEPT + 5) {
        state.record_diagnostic(WgpuDiagnostic::from_internal_text(&format!("err-{idx}")));
    }
    let state_dbg = format!("{state:?}");
    assert!(state_dbg.contains("WgpuErrorState"));
    assert!(state_dbg.contains("buffered: 16"));
    assert!(state_dbg.contains("dropped: 5"));

    let drained = state.drain_diagnostics();
    assert_eq!(drained.items.len(), WGPU_DIAGNOSTICS_KEPT);
    assert_eq!(drained.dropped, 5);
    assert!(format!("{drained:?}").contains("WgpuCapturedDiagnostics"));
    assert!(state.drain_diagnostics().is_empty());
    assert!(state.last_diagnostic().is_some());

    let err = wgpu::Error::OutOfMemory {
        source: Box::new(std::io::Error::other("oom")),
    };
    let recorded = state.record_error(&err);
    assert_eq!(recorded.kind, WgpuFailureKind::OutOfMemory);
    assert_eq!(state.drain_diagnostics().items.len(), 1);

    let lost = state.record_device_lost(
        wgpu::DeviceLostReason::Destroyed,
        "Destroyed at /home/user/gpu.rs:10:1",
    );
    assert_eq!(lost.kind, WgpuFailureKind::DeviceLost);
    assert_eq!(lost.reason, Some(WgpuDeviceLostReason::Destroyed));
    assert!(!lost.message.contains("/home/user"));
    assert!(state.is_device_lost());
    assert_eq!(
        state.device_lost_reason(),
        Some(WgpuDeviceLostReason::Destroyed)
    );

    // Poison recovery on inner mutex.
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let _guard = state.inner.lock().expect("lock acquired");
        panic!("intentional poison");
    }));
    assert!(state.inner.is_poisoned());
    assert!(state.is_device_lost());
    assert_eq!(
        state.device_lost_reason(),
        Some(WgpuDeviceLostReason::Destroyed)
    );
    let post_poison = state.drain_diagnostics();
    assert_eq!(post_poison.items.len(), 1);
}

#[test]
fn thread_local_capture_scopes_nest_extend_and_restore_across_unwind() {
    // Recording outside any scope is a silent no-op.
    record_wgpu_diagnostic(WgpuDiagnostic::from_kind(WgpuFailureKind::Validation));
    record_wgpu_diagnostics(WgpuCapturedDiagnostics::default());
    record_paint_wgpu_error(WgpuFailureKind::ShaderCompilation);
    assert_eq!(current_wgpu_diagnostic_total(), 0);

    let (outer_val, outer_diags) = capture_wgpu_diagnostics(|| {
        record_wgpu_diagnostic(WgpuDiagnostic::from_kind(
            WgpuFailureKind::ShaderCompilation,
        ));
        assert_eq!(current_wgpu_diagnostic_total(), 1);

        let (inner_val, inner_diags) = capture_wgpu_diagnostics(|| {
            let mut batch = WgpuCapturedDiagnostics::default();
            for _ in 0..(WGPU_DIAGNOSTICS_KEPT + 3) {
                batch.push(WgpuDiagnostic::from_kind(
                    WgpuFailureKind::PipelineValidation,
                ));
            }
            record_wgpu_diagnostics(batch);
            assert_eq!(
                current_wgpu_diagnostic_total(),
                (WGPU_DIAGNOSTICS_KEPT + 3) as u64
            );
            7usize
        });
        assert_eq!(inner_val, 7);
        assert_eq!(inner_diags.items.len(), WGPU_DIAGNOSTICS_KEPT);
        assert_eq!(inner_diags.dropped, 3);

        // Unwinding inner scope restores outer scope cleanly.
        let unwound = catch_unwind(|| {
            let _ = capture_wgpu_diagnostics(|| {
                record_wgpu_diagnostic(WgpuDiagnostic::from_kind(WgpuFailureKind::Internal));
                panic!("unwind inner diagnostics scope");
            });
        });
        assert!(unwound.is_err());

        record_wgpu_diagnostic(WgpuDiagnostic::from_kind(WgpuFailureKind::DeviceLost));
        42usize
    });
    assert_eq!(outer_val, 42);
    assert_eq!(outer_diags.items.len(), 2);
    assert_eq!(
        outer_diags.items[0].kind,
        WgpuFailureKind::ShaderCompilation
    );
    assert_eq!(outer_diags.items[1].kind, WgpuFailureKind::DeviceLost);
    assert_eq!(outer_diags.dropped, 0);

    // Paint error scope keeps first failure, nests cleanly, and restores on unwind.
    let (val, outer_paint) = capture_paint_wgpu_error(|| {
        let (_, inner_paint) = capture_paint_wgpu_error(|| {
            record_paint_wgpu_error(WgpuFailureKind::ShaderCompilation);
            record_paint_wgpu_error(WgpuFailureKind::DeviceLost);
            1u8
        });
        assert_eq!(inner_paint, Some(WgpuFailureKind::ShaderCompilation));

        let unwound = catch_unwind(|| {
            let _ = capture_paint_wgpu_error(|| {
                record_paint_wgpu_error(WgpuFailureKind::OutOfMemory);
                panic!("unwind inner paint scope");
            });
        });
        assert!(unwound.is_err());

        record_paint_wgpu_error(WgpuFailureKind::PipelineValidation);
        record_paint_wgpu_error(WgpuFailureKind::Internal);
        2u8
    });
    assert_eq!(val, 2);
    assert_eq!(outer_paint, Some(WgpuFailureKind::PipelineValidation));
}

#[test]
fn captured_diagnostics_is_empty_and_device_lost_latch_guard_boundaries() {
    let empty = WgpuCapturedDiagnostics::default();
    assert!(empty.is_empty());

    let dropped_only = WgpuCapturedDiagnostics {
        items: Vec::new(),
        dropped: 1,
    };
    assert!(!dropped_only.is_empty());

    let mut kept_only = WgpuCapturedDiagnostics::default();
    kept_only.push(WgpuDiagnostic::from_kind(WgpuFailureKind::Validation));
    assert_eq!(kept_only.dropped, 0);
    assert!(!kept_only.is_empty());

    let state = WgpuErrorState::new();
    state.record_diagnostic(WgpuDiagnostic::from_kind(WgpuFailureKind::Validation));
    assert!(!state.is_device_lost());
    assert_eq!(state.device_lost_reason(), None);

    state.record_diagnostic(WgpuDiagnostic::from_device_lost(
        WgpuDeviceLostReason::Destroyed,
        "destroyed",
    ));
    assert!(state.is_device_lost());
    assert_eq!(
        state.device_lost_reason(),
        Some(WgpuDeviceLostReason::Destroyed)
    );

    // Subsequent DeviceLost diagnostic must not overwrite the latched Destroyed reason.
    state.record_diagnostic(WgpuDiagnostic::from_device_lost(
        WgpuDeviceLostReason::Unknown,
        "later unknown loss",
    ));
    assert_eq!(
        state.device_lost_reason(),
        Some(WgpuDeviceLostReason::Destroyed)
    );
}
