use super::*;

#[test]
fn is_windows_or_unc_path_handles_drive_and_unc_boundaries() {
    assert!(is_windows_or_unc_path("C:\\foo"));
    assert!(is_windows_or_unc_path("C:\\"));
    assert!(is_windows_or_unc_path("\\\\server\\share\\file"));
    assert_eq!(scrub_wgpu_text("Path C:\\foo end"), "Path [path] end");
    assert_eq!(scrub_wgpu_text("Path C:\\ end"), "Path [path] end");
    assert_eq!(
        scrub_wgpu_text("Path \\\\server\\share\\file end"),
        "Path [path] end"
    );

    for non_path in ["C:", "1:\\foo", "C/\\foo", "C:/foo", "\\single", "plain"] {
        assert!(!is_windows_or_unc_path(non_path), "{non_path}");
        assert_eq!(
            scrub_wgpu_text(&format!("Path {non_path} end")),
            format!("Path {non_path} end")
        );
    }
}

#[test]
fn is_driver_or_source_path_exercises_every_branch_independently() {
    let paths = [
        "libvulkan.so",
        "libvulkan.so.1",
        "libMoltenVK.dylib",
        "nvoglv64.dll",
        "Metal.framework/Metal",
        "src/main.rs:42:7",
        "src/main.rs",
        "cache/.cargo/registry/x",
        "cache\\.cargo\\registry\\x",
        "file://relative/x",
        "/home/dev/shader.wgsl",
        "C:\\gpu\\shader.wgsl",
    ];
    for token in paths {
        assert!(is_driver_or_source_path(token), "{token}");
        assert_eq!(scrub_wgpu_text(token), "[path]", "{token}");
    }

    for safe in [
        "vulkan",
        "format",
        "shader_module",
        "version.2",
        "Cargo.toml",
        "lib.so_other",
        "framework",
    ] {
        assert!(!is_driver_or_source_path(safe), "{safe}");
        assert_eq!(scrub_wgpu_text(safe), safe, "{safe}");
    }
}

#[test]
fn scrub_label_prefix_covers_all_label_forms_and_suffix_boundaries() {
    // Double-quoted Shader "..." at idx > 1 with exact suffix preservation.
    assert_eq!(
        scrub_wgpu_text("prefix Shader \"secret-wgsl\" failed"),
        "prefix Shader [redacted] failed"
    );
    // Single-quoted Shader '...' at idx > 1 with exact suffix preservation.
    assert_eq!(
        scrub_wgpu_text("prefix Shader 'secret-naga' failed"),
        "prefix Shader [redacted] failed"
    );

    // `label: Some("...")` consumes the matching closing `)`, while plain `label "..."` does not.
    assert_eq!(
        scrub_wgpu_text("err label: Some(\"secret\") rest"),
        "err label [redacted] rest"
    );
    assert_eq!(
        scrub_wgpu_text("err label \"secret\") rest"),
        "err label [redacted]) rest"
    );
    assert_eq!(
        scrub_wgpu_text("err label: Some(\"secret\" rest"),
        "err label [redacted] rest"
    );

    // `with '...' label` and `with "..." label` preserve trailing text exactly.
    assert_eq!(
        scrub_wgpu_text("obj with 'secret' label tail"),
        "obj with [redacted] label tail"
    );
    assert_eq!(
        scrub_wgpu_text("obj with \"secret\" label tail"),
        "obj with [redacted] label tail"
    );
    // Without trailing " label", `with '...'` is left alone.
    assert_eq!(
        scrub_wgpu_text("obj with 'keep' value"),
        "obj with 'keep' value"
    );

    // Bare `labeled <ident>` at idx > 1 stops at whitespace, delimiters, and EOF.
    assert_eq!(
        scrub_wgpu_text("prefix labeled secret_obj"),
        "prefix labeled [redacted]"
    );
    assert_eq!(
        scrub_wgpu_text("prefix labeled secret_obj tail"),
        "prefix labeled [redacted] tail"
    );
    assert_eq!(
        scrub_wgpu_text("prefix labeled secret_obj, tail"),
        "prefix labeled [redacted], tail"
    );
    assert_eq!(
        scrub_wgpu_text("prefix labeled secret_obj; tail"),
        "prefix labeled [redacted]; tail"
    );
    assert_eq!(
        scrub_wgpu_text("(labeled secret_obj) tail"),
        "(labeled [redacted]) tail"
    );
    assert_eq!(
        scrub_wgpu_text("[labeled secret_obj] tail"),
        "[labeled [redacted]] tail"
    );

    // Escaped quotes inside a label at idx >= 3 preserve tail cleanly.
    assert_eq!(
        scrub_wgpu_text(r#"prefix with label "ab\"cd" tail"#),
        "prefix label [redacted] tail"
    );
    assert_eq!(
        scrub_wgpu_text(r#"prefix label = 'ab\'cd' tail"#),
        "prefix label [redacted] tail"
    );
    assert_eq!(
        scrub_wgpu_text("prefix label=\"x\" tail"),
        "prefix label [redacted] tail"
    );
    assert_eq!(
        scrub_wgpu_text("prefix label='x' tail"),
        "prefix label [redacted] tail"
    );
    assert_eq!(
        scrub_wgpu_text("prefix labeled \"x\" tail"),
        "prefix label [redacted] tail"
    );
    assert_eq!(
        scrub_wgpu_text("prefix labeled 'x' tail"),
        "prefix label [redacted] tail"
    );
    assert_eq!(
        scrub_wgpu_text("prefix label = \"x\" tail"),
        "prefix label [redacted] tail"
    );
    assert_eq!(
        scrub_wgpu_text("prefix with label 'x' tail"),
        "prefix label [redacted] tail"
    );
    assert_eq!(
        scrub_wgpu_text("prefix label 'x' tail"),
        "prefix label [redacted] tail"
    );
}

#[test]
fn skip_quoted_handles_bounds_escapes_and_unclosed_strings() {
    assert_eq!(skip_quoted("abc", 0, b'"'), None);
    assert_eq!(skip_quoted("abc", 3, b'"'), None);
    assert_eq!(skip_quoted("abc", 10, b'"'), None);
    assert_eq!(skip_quoted(r#""ab\"cd"x"#, 0, b'"'), Some(8));
    assert_eq!(skip_quoted(r#""unclosed\"#, 0, b'"'), Some(10));
    assert_eq!(skip_quoted("'unclosed", 0, b'\''), Some(9));
}

#[test]
fn scrub_paren_handle_checks_idx_and_vk_boundaries() {
    assert_eq!(scrub_wgpu_text("Id(7, 2) tail"), "[handle] tail");
    assert_eq!(scrub_wgpu_text("a) Id(7, 2) tail"), "a) [handle] tail");
    assert_eq!(
        scrub_wgpu_text("prefix Id(7, 2) tail"),
        "prefix [handle] tail"
    );
    assert_eq!(
        scrub_wgpu_text("prefix NodeId(44) tail"),
        "prefix [handle] tail"
    );
    assert_eq!(
        scrub_wgpu_text("prefix VkPipeline(0x1234) tail"),
        "prefix [handle] tail"
    );
    // Negative boundary: `Vk(123)` has pos == 2 (no alphanumeric type name) and is preserved.
    assert_eq!(
        scrub_wgpu_text("prefix Vk(123) tail"),
        "prefix Vk(123) tail"
    );
    // Unterminated `VkFoo` without `(` (both mid-line and at EOF) or without `)` is preserved.
    assert_eq!(scrub_wgpu_text("prefix VkFoo"), "prefix VkFoo");
    assert_eq!(scrub_wgpu_text("prefix VkFoo tail"), "prefix VkFoo tail");
    assert_eq!(
        scrub_wgpu_text("prefix VkFoo(123 tail"),
        "prefix VkFoo(123 tail"
    );
    assert_eq!(
        scrub_wgpu_text("prefix Id(7, 2 tail"),
        "prefix Id(7, 2 tail"
    );
}

#[test]
fn is_hex_handle_rejects_bare_prefix_and_non_hex_digits() {
    assert!(is_hex_handle("0xCAFEBABE"));
    assert!(is_hex_handle("0X09af"));
    assert!(!is_hex_handle("0x"));
    assert!(!is_hex_handle("0X"));
    assert!(!is_hex_handle("0x123g"));
    assert!(!is_hex_handle("CAFE"));

    assert_eq!(scrub_wgpu_text("ptr 0xCAFEBABE end"), "ptr [handle] end");
    assert_eq!(scrub_wgpu_text("ptr 0X09af end"), "ptr [handle] end");
    assert_eq!(scrub_wgpu_text("keep 0x 0X 0x123g"), "keep 0x 0X 0x123g");
}

#[test]
fn gutter_and_shader_source_line_predicates_cover_edge_cases() {
    assert!(is_shader_source_line(""));
    assert!(is_shader_source_line("   \t "));
    assert!(is_shader_source_line("  ^^^^  ~~~ --- | "));
    assert!(is_shader_source_line("@fragment fn fs_main() {}"));
    assert!(is_shader_source_line("struct SecretUniform { a: u32 }"));
    assert!(is_shader_source_line("┌─ wgsl:1:1"));
    assert!(is_shader_source_line("1 │ @fragment fn fs() {}"));
    assert!(is_shader_source_line("7 | return vec4(0.0);"));
    assert!(is_shader_source_line("7: code"));
    assert!(is_source_gutter_line("7 | code"));
    assert!(is_source_gutter_line("7: code"));
    assert!(is_source_gutter_line("1 │ code"));

    // Digit-only lines and leading-separator lines without leading digits are preserved.
    assert!(!is_source_gutter_line("12345"));
    assert!(!is_shader_source_line("12345"));
    assert_eq!(scrub_wgpu_text("12345"), "12345");

    assert!(!is_source_gutter_line("| keep"));
    assert!(!is_shader_source_line("| keep"));
    assert_eq!(scrub_wgpu_text("| keep"), "| keep");

    assert!(!is_source_gutter_line(": keep"));
    assert!(!is_shader_source_line(": keep"));
    assert_eq!(scrub_wgpu_text(": keep"), ": keep");

    assert_eq!(scrub_wgpu_text("7 | code\n7: code\nkeep"), "keep");
}

#[test]
fn scrub_token_preserves_wrappers_and_redacts_handle_assignment() {
    assert_eq!(
        scrub_wgpu_text("(handle=0x99), [0xdeadbeef]; <src/main.rs>."),
        "(handle=[redacted]), [[handle]]; <[path]>."
    );
    assert_eq!(scrub_wgpu_text("() \"\" ''"), "() \"\" ''");
}

#[test]
fn truncate_utf8_bytes_and_scrub_wgpu_message_cover_boundaries() {
    assert_eq!(
        truncate_utf8_bytes("abcd".to_string(), 4),
        ("abcd".to_string(), 0)
    );
    assert_eq!(
        truncate_utf8_bytes("abcd".to_string(), 10),
        ("abcd".to_string(), 0)
    );
    assert_eq!(
        truncate_utf8_bytes("abcdef".to_string(), 4),
        ("abcd".to_string(), 2)
    );
    assert_eq!(
        truncate_utf8_bytes("abcdef".to_string(), 0),
        (String::new(), 6)
    );

    // Multi-byte UTF-8 boundary: "aé" is 3 bytes ('a' + 2-byte 'é'), max_bytes = 2 -> "a", cut = 2.
    assert_eq!(
        truncate_utf8_bytes("aé".to_string(), 2),
        ("a".to_string(), 2)
    );
    // 4-byte emoji '😀' truncated at 3 bytes backs up to 0, cut = 4.
    assert_eq!(truncate_utf8_bytes("😀".to_string(), 3), (String::new(), 4));

    let (msg, cut) = scrub_wgpu_message("Error at /home/alice/x.rs:1:1 detail", 14);
    assert_eq!(msg, "Error at [path");
    assert_eq!(cut, 8);
}

#[test]
fn strip_ansi_and_controls_removes_csi_osc_esc_and_control_bytes() {
    // CSI color/cursor codes around actionable text and shader gutter lines.
    let csi = "\x1b[31;1mWGSL error:\x1b[0m \x1b[?25hbad type\n\x1b[36m┌─\x1b[0m wgsl:1:1\n\x1b[33m1 │\x1b[0m fn secret() {}";
    let scrubbed = scrub_wgpu_text(csi);
    assert_eq!(scrubbed, "WGSL error: bad type");
    assert!(!scrubbed.contains('\x1b'));
    assert!(!scrubbed.chars().any(char::is_control));

    // OSC sequences terminated by BEL, 7-bit ST (ESC \), 8-bit ST (U+009C), and EOF.
    let osc_bel = "before \x1b]0;secret-window-title\x07after";
    assert_eq!(scrub_wgpu_text(osc_bel), "before after");
    let osc_st = "before \x1b]8;;file:///home/alice\x1b\\link\x1b]8;;\x1b\\ after";
    assert_eq!(scrub_wgpu_text(osc_st), "before link after");
    let osc_c1_st = "before \x1b]2;secret\u{9c}after";
    assert_eq!(scrub_wgpu_text(osc_c1_st), "before after");
    let osc_eof = "before \x1b]0;unterminated-osc";
    assert_eq!(scrub_wgpu_text(osc_eof), "before");

    // Direct skip_osc_sequence index boundaries and non-terminator lookalikes.
    assert_eq!(skip_osc_sequence(b"title\x07rest", 0), 6);
    assert_eq!(skip_osc_sequence(b"title\x1b\\rest", 0), 7);
    assert_eq!(skip_osc_sequence(b"title\xc2\x9crest", 0), 7);
    assert_eq!(skip_osc_sequence(b"a\x9cb\xc2\x9crest", 0), 5);
    assert_eq!(
        scrub_wgpu_text("before \x1b]0;a\\b\x1bXstill\x1b\\after"),
        "before after"
    );
    assert_eq!(
        scrub_wgpu_text("before \x1b]0;secret\u{00A9}more\u{009C}after"),
        "before after"
    );

    // Two-byte ESC, intermediate nF ESC, bare trailing ESC, and ESC before newline/ESC.
    assert_eq!(scrub_wgpu_text("a\x1b7b\x1b(Bc\x1b( d\x1b"), "abc");
    assert_eq!(scrub_wgpu_text("a\x1b( "), "a");
    assert_eq!(scrub_wgpu_text("a\x1b(\x00b"), "ab");
    assert_eq!(scrub_wgpu_text("a\x1b\nb"), "a b");
    assert_eq!(scrub_wgpu_text("a\x1b\x1b[31mb"), "ab");
    // Unterminated CSI at EOF or interrupted by control char does not panic.
    assert_eq!(scrub_wgpu_text("ok \x1b[31;1"), "ok");
    assert_eq!(scrub_wgpu_text("ok \x1b[31\nnext"), "ok next");

    // C0, DEL, and C1 control bytes are removed while \n, \r, \t still separate lines/tokens.
    let raw = "line1\x00\x01\x07\x08\x0b\x0c\x1f\x7f\u{80}\u{9f}\r\n\tline2";
    let stripped = strip_ansi_and_controls(raw);
    assert_eq!(stripped, "line1\r\n\tline2");
    let out = scrub_wgpu_text(raw);
    assert_eq!(out, "line1 line2");
    assert!(!out.chars().any(char::is_control));
}

#[test]
fn gpu_vendor_and_driver_tokens_are_redacted_while_preserving_actionable_diagnostics() {
    for token in GPU_VENDOR_OR_DRIVER_TOKENS {
        assert!(is_gpu_vendor_or_driver_token(token), "{token}");
        assert!(
            is_gpu_vendor_or_driver_token(&token.to_ascii_uppercase()),
            "{token}"
        );
        assert_eq!(scrub_wgpu_text(token), "[redacted]", "{token}");
    }

    // Delimiter-joined vendor/driver tokens redact while preserving wrappers.
    for (input, expected) in [
        (
            "NVIDIA GeForce RTX 4090",
            "[redacted] [redacted] [redacted] 4090",
        ),
        ("(Mesa-24.1.0),", "([redacted]),"),
        ("driver=llvmpipe", "[redacted]"),
        ("backend:radv_vulkan", "[redacted]"),
        ("vendor/apple", "[redacted]"),
        ("adreno-740", "[redacted]"),
        ("MoltenVK:1.2", "[redacted]"),
        ("libvulkan_mesa.so.1", "[path]"),
        ("libMoltenVK.dylib", "[path]"),
        ("handle=nvidia", "handle=[redacted]"),
    ] {
        assert_eq!(scrub_wgpu_text(input), expected, "{input}");
    }

    // Safe words and actionable Naga/WGPU error diagnostics remain intact.
    for safe in [
        "vulkan",
        "format",
        "shader_module",
        "normal",
        "canvas",
        "invalid",
        "parameter",
        "In Device::create_shader_module: WGSL validation error: expected vec4<f32>, found vec3<f32>",
    ] {
        assert_eq!(scrub_wgpu_text(safe), safe, "{safe}");
    }
}
