//! Target prefixes and text scrubber for WGPU and Naga error diagnostics captured into driver
//! `caused` items.
//!
//! Non-error records under [`WGPU_TARGET_PREFIXES`] are dropped before capture, and admitted
//! `ERROR` records are scrubbed here to strip host paths, driver library paths, raw WGSL/GLSL
//! shader source, debug labels, and internal handles without allocating regex engines or reading
//! process environment variables.

/// Target prefixes of WGPU and Naga crates: admitted in [`CaptureLayer`](crate::CaptureLayer) at
/// `ERROR` alone as [`Source::Engine`](crate::Source::Engine), scrubbed before truncation, and
/// always dropped whole by the stderr sink.
pub const WGPU_TARGET_PREFIXES: &[&str] = &["wgpu", "naga"];

pub(crate) fn is_wgpu_target(target: &str) -> bool {
    WGPU_TARGET_PREFIXES
        .iter()
        .any(|prefix| target.starts_with(prefix))
}

/// Scrubs raw WGPU/Naga diagnostic text by delegating to [`escher_wgpu_scrub::scrub_wgpu_text`].
pub(crate) fn scrub_wgpu_text(raw: &str) -> String {
    escher_wgpu_scrub::scrub_wgpu_text(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_prefix_matcher_recognizes_wgpu_and_naga_only() {
        assert_eq!(WGPU_TARGET_PREFIXES, &["wgpu", "naga"]);
        for matched in [
            "wgpu",
            "wgpu_core::device",
            "wgpu_hal::vulkan",
            "naga::front::wgsl",
        ] {
            assert!(is_wgpu_target(matched), "{matched}");
        }
        for other in [
            "blitz_dom",
            "escher_driver",
            "stand_app",
            "dioxus_core",
            "winit",
            "",
        ] {
            assert!(!is_wgpu_target(other), "{other}");
        }
    }

    #[test]
    fn scrubber_strips_host_driver_paths_shader_source_labels_and_handles() {
        let raw = "\
Shader error in label: Some(\"secret-mesh\") with label 'pass-alpha' labeled secret_obj\n\
Paths: /home/dev/a.wgsl /Users/dev/lib.dylib /usr/lib/libvulkan_mesa.so.1 C:\\gpu\\nv.dll \\\\srv\\share\\f.wgsl file:///tmp/x\n\
Cargo: /root/.cargo/registry/wgpu.rs:88:4\n\
Handles: Id(7, 2) NodeId(44) VkPipeline(0x1234) handle=0x99 0xCAFEBABE\n\
┌─ wgsl:1:1\n\
│\n\
1 │ @fragment fn fs_main() { let secret_x = 1.0; }\n\
  │ ^^^^^^^^^\n\
struct SecretData { a: u32 }\n\
#version 450\n\
layout(binding = 0) uniform UBO { float v; };\n\
7 | return vec4(0.0);\n\
Diagnostic summary: incompatible color target format";

        let scrubbed = scrub_wgpu_text(raw);
        assert!(scrubbed.contains("Shader error"));
        assert!(scrubbed.contains("Diagnostic summary: incompatible color target format"));
        assert!(scrubbed.contains("label [redacted]"));
        assert!(scrubbed.contains("labeled [redacted]"));
        assert!(scrubbed.contains("[path]"));
        assert!(scrubbed.contains("[handle]"));
        assert!(scrubbed.contains("handle=[redacted]"));

        for forbidden in [
            "secret-mesh",
            "pass-alpha",
            "secret_obj",
            "/home/dev",
            "/Users/dev",
            "libvulkan_mesa",
            "lib.dylib",
            "nv.dll",
            "\\\\srv",
            "file://",
            "wgpu.rs:88",
            "Id(7",
            "NodeId(44)",
            "VkPipeline",
            "0x1234",
            "0x99",
            "0xCAFEBABE",
            "@fragment",
            "fs_main",
            "secret_x",
            "SecretData",
            "#version",
            "layout(",
            "┌─",
            "│",
        ] {
            assert!(
                !scrubbed.contains(forbidden),
                "leaked {forbidden:?}: {scrubbed}"
            );
        }
    }

    #[test]
    fn scrubber_handles_escaped_and_unclosed_labels_and_empty_inputs() {
        let input = r#"Error with label "a \"b\" c" and label 'unclosed"#;
        let out = scrub_wgpu_text(input);
        assert!(!out.contains("\"b\""));
        assert!(!out.contains("unclosed"));
        assert!(out.contains("label [redacted]"));

        assert_eq!(scrub_wgpu_text(""), "");
        assert_eq!(scrub_wgpu_text("@vertex fn vs() {}\n   ^^^^"), "");

        let wgpu30 = "In Device::create_shader_module, label = 'secret-shd': Shader 'secret-naga' parsing error on ShaderModule with 'secret-mod' label";
        let out30 = scrub_wgpu_text(wgpu30);
        assert!(!out30.contains("secret-shd"), "{out30}");
        assert!(!out30.contains("secret-naga"), "{out30}");
        assert!(!out30.contains("secret-mod"), "{out30}");
        assert!(out30.contains("label [redacted]"));
        assert!(out30.contains("Shader [redacted]"));
        assert!(out30.contains("with [redacted] label"));
    }
}
