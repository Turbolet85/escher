//! Host-sterile, panic-free, zero-dependency diagnostic text scrubber for WGPU and Naga error
//! messages.
//!
//! Strips raw WGSL/GLSL shader source lines, ANSI escape and control bytes, host filesystem
//! paths, GPU driver library paths, GPU vendor/driver tokens, debug labels, and internal
//! numeric/Vulkan handles without allocating regex engines, reading process environment variables,
//! or introducing `tracing` or `style` dependencies.

#![deny(missing_docs)]

const GPU_VENDOR_OR_DRIVER_TOKENS: &[&str] = &[
    "nvidia",
    "geforce",
    "quadro",
    "tesla",
    "rtx",
    "gtx",
    "amd",
    "radeon",
    "intel",
    "mesa",
    "llvmpipe",
    "lavapipe",
    "radv",
    "anv",
    "nvk",
    "nouveau",
    "swiftshader",
    "warp",
    "moltenvk",
    "apple",
    "qualcomm",
    "adreno",
    "mali",
    "powervr",
    "broadcom",
    "videocore",
];

fn skip_csi_sequence(bytes: &[u8], mut idx: usize) -> usize {
    while idx < bytes.len() && (0x20..=0x3F).contains(&bytes[idx]) {
        idx += 1;
    }
    if idx < bytes.len() && (0x40..=0x7E).contains(&bytes[idx]) {
        idx += 1;
    }
    idx
}

fn skip_osc_sequence(bytes: &[u8], mut idx: usize) -> usize {
    while idx < bytes.len() {
        if bytes[idx] == 0x07 {
            return idx + 1;
        }
        if bytes[idx] == 0x1B && bytes.get(idx + 1) == Some(&b'\\') {
            return idx + 2;
        }
        if bytes[idx] == 0xC2 && bytes.get(idx + 1) == Some(&0x9C) {
            return idx + 2;
        }
        idx += 1;
    }
    bytes.len()
}

fn skip_esc_sequence(bytes: &[u8], start: usize) -> usize {
    let next = start + 1;
    if next >= bytes.len() {
        return bytes.len();
    }
    match bytes[next] {
        b'[' => skip_csi_sequence(bytes, next + 1),
        b']' => skip_osc_sequence(bytes, next),
        0x20..=0x2F => {
            let mut idx = next;
            while idx < bytes.len() && (0x20..=0x2F).contains(&bytes[idx]) {
                idx += 1;
            }
            if idx < bytes.len() && (0x30..=0x7E).contains(&bytes[idx]) {
                idx += 1;
            }
            idx
        }
        0x30..=0x7E => next + 1,
        _ => next,
    }
}

fn strip_ansi_and_controls(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut idx = 0;
    while let Some(ch) = raw[idx..].chars().next() {
        if ch == '\x1b' {
            idx = skip_esc_sequence(bytes, idx);
            continue;
        }
        if matches!(ch, '\n' | '\r' | '\t') || !ch.is_control() {
            out.push(ch);
        }
        idx += ch.len_utf8();
    }
    out
}

fn is_gpu_vendor_or_driver_token(core: &str) -> bool {
    core.split(['-', '_', '/', ':', '=']).any(|segment| {
        !segment.is_empty()
            && GPU_VENDOR_OR_DRIVER_TOKENS
                .iter()
                .any(|needle| segment.eq_ignore_ascii_case(needle))
    })
}

fn is_source_gutter_line(trimmed: &str) -> bool {
    if trimmed.contains('│') {
        return true;
    }
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i > 0 {
        let rest = trimmed[i..].trim_start();
        if rest.starts_with('|') || rest.starts_with(':') {
            return true;
        }
    }
    false
}

fn is_shader_source_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return true;
    }
    const DROP_PREFIXES: &[&str] = &[
        "┌─",
        "├─",
        "└─",
        "╭─",
        "╰─",
        "│",
        "@vertex",
        "@fragment",
        "@compute",
        "@location",
        "@builtin",
        "@group",
        "@binding",
        "@workgroup_size",
        "fn ",
        "struct ",
        "var<",
        "var ",
        "let ",
        "const ",
        "#version",
        "#extension",
        "layout(",
        "uniform ",
        "return ",
    ];
    if DROP_PREFIXES
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
    {
        return true;
    }
    if is_source_gutter_line(trimmed) {
        return true;
    }
    trimmed
        .chars()
        .all(|c| matches!(c, '^' | '~' | '-' | '|' | ' ' | '\t'))
}

fn skip_quoted(input: &str, start: usize, quote: u8) -> Option<usize> {
    let bytes = input.as_bytes();
    if bytes.get(start) != Some(&quote) {
        return None;
    }
    let mut idx = start + 1;
    while idx < bytes.len() {
        if bytes[idx] == b'\\' {
            idx = idx.saturating_add(2);
            continue;
        }
        if bytes[idx] == quote {
            return Some(idx + 1);
        }
        idx += 1;
    }
    Some(bytes.len())
}

fn scrub_double_quoted_label(input: &str, idx: usize) -> Option<(&'static str, usize)> {
    const PREFIXES: &[(&str, &str, bool)] = &[
        ("label: Some(\"", "label [redacted]", true),
        ("with label \"", "label [redacted]", false),
        ("labeled \"", "label [redacted]", false),
        ("label = \"", "label [redacted]", false),
        ("label=\"", "label [redacted]", false),
        ("label \"", "label [redacted]", false),
        ("Shader \"", "Shader [redacted]", false),
    ];
    let rest = &input[idx..];
    for &(prefix, replacement, consume_paren) in PREFIXES {
        if !rest.starts_with(prefix) {
            continue;
        }
        let quote_pos = idx + prefix.len() - 1;
        let Some(mut end) = skip_quoted(input, quote_pos, b'"') else {
            continue;
        };
        if consume_paren && input.as_bytes().get(end) == Some(&b')') {
            end += 1;
        }
        return Some((replacement, end));
    }
    None
}

fn scrub_single_quoted_label(input: &str, idx: usize) -> Option<(&'static str, usize)> {
    const PREFIXES: &[(&str, &str)] = &[
        ("with label '", "label [redacted]"),
        ("labeled '", "label [redacted]"),
        ("label = '", "label [redacted]"),
        ("label='", "label [redacted]"),
        ("label '", "label [redacted]"),
        ("Shader '", "Shader [redacted]"),
    ];
    let rest = &input[idx..];
    for &(prefix, replacement) in PREFIXES {
        if !rest.starts_with(prefix) {
            continue;
        }
        let quote_pos = idx + prefix.len() - 1;
        if let Some(end) = skip_quoted(input, quote_pos, b'\'') {
            return Some((replacement, end));
        }
    }
    None
}

fn scrub_with_label(input: &str, idx: usize) -> Option<(&'static str, usize)> {
    let rest = &input[idx..];
    for (prefix, quote) in [("with '", b'\''), ("with \"", b'"')] {
        if !rest.starts_with(prefix) {
            continue;
        }
        let quote_pos = idx + prefix.len() - 1;
        if let Some(end) = skip_quoted(input, quote_pos, quote)
            && input[end..].starts_with(" label")
        {
            return Some(("with [redacted] label", end + " label".len()));
        }
    }
    None
}

fn scrub_bare_labeled(input: &str, idx: usize) -> Option<(&'static str, usize)> {
    if !input[idx..].starts_with("labeled ") {
        return None;
    }
    let mut end = idx + "labeled ".len();
    let bytes = input.as_bytes();
    while end < bytes.len()
        && !bytes[end].is_ascii_whitespace()
        && !matches!(bytes[end], b',' | b';' | b')' | b']')
    {
        end += 1;
    }
    Some(("labeled [redacted]", end))
}

fn scrub_label_prefix(input: &str, idx: usize) -> Option<(&'static str, usize)> {
    scrub_double_quoted_label(input, idx)
        .or_else(|| scrub_single_quoted_label(input, idx))
        .or_else(|| scrub_with_label(input, idx))
        .or_else(|| scrub_bare_labeled(input, idx))
}

fn scrub_paren_handle(input: &str, idx: usize) -> Option<(&'static str, usize)> {
    let rest = &input[idx..];
    for prefix in ["Id(", "NodeId("] {
        if rest.starts_with(prefix) {
            let after = idx + prefix.len();
            if let Some(close) = input[after..].find(')') {
                return Some(("[handle]", after + close + 1));
            }
        }
    }
    if rest.starts_with("Vk") {
        let bytes = rest.as_bytes();
        let mut pos = 2;
        while pos < bytes.len() && bytes[pos].is_ascii_alphanumeric() {
            pos += 1;
        }
        if pos > 2
            && bytes.get(pos) == Some(&b'(')
            && let Some(close) = rest[pos + 1..].find(')')
        {
            return Some(("[handle]", idx + pos + 1 + close + 1));
        }
    }
    None
}

fn scrub_inline_phrases(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut idx = 0;
    while let Some(ch) = line[idx..].chars().next() {
        if let Some((replacement, next)) = scrub_label_prefix(line, idx) {
            out.push_str(replacement);
            idx = next;
            continue;
        }
        if let Some((replacement, next)) = scrub_paren_handle(line, idx) {
            out.push_str(replacement);
            idx = next;
            continue;
        }
        out.push(ch);
        idx += ch.len_utf8();
    }
    out
}

fn is_windows_or_unc_path(token: &str) -> bool {
    if token.starts_with("\\\\") {
        return true;
    }
    let bytes = token.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\'
}

fn is_unix_host_path(token: &str) -> bool {
    const ROOTS: &[&str] = &[
        "/home/",
        "/Users/",
        "/tmp/",
        "/var/",
        "/usr/",
        "/opt/",
        "/etc/",
        "/lib/",
        "/lib64/",
        "/proc/",
        "/sys/",
        "/dev/",
        "/run/",
        "/root/",
        "/nix/",
        "/System/",
        "/Library/",
        "/Applications/",
    ];
    ROOTS.iter().any(|root| token.starts_with(root))
}

fn is_driver_or_source_path(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    if lower.starts_with("file://") {
        return true;
    }
    if lower.ends_with(".so")
        || lower.contains(".so.")
        || lower.ends_with(".dylib")
        || lower.ends_with(".dll")
        || lower.contains(".framework/")
        || lower.contains(".rs:")
        || lower.ends_with(".rs")
        || lower.contains("/.cargo/")
        || lower.contains("\\.cargo\\")
    {
        return true;
    }
    is_unix_host_path(token) || is_windows_or_unc_path(token)
}

fn is_hex_handle(token: &str) -> bool {
    let Some(hex) = token
        .strip_prefix("0x")
        .or_else(|| token.strip_prefix("0X"))
    else {
        return false;
    };
    !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

fn trim_token_wrappers(token: &str) -> (&str, &str, &str) {
    let leading_len = token
        .bytes()
        .take_while(|b| matches!(b, b'(' | b'[' | b'{' | b'"' | b'\'' | b'`' | b'<'))
        .count();
    let rest = &token[leading_len..];
    let trailing_len = rest
        .bytes()
        .rev()
        .take_while(|b| {
            matches!(
                b,
                b')' | b']' | b'}' | b'"' | b'\'' | b'`' | b'>' | b',' | b';' | b'.' | b':'
            )
        })
        .count();
    let core_end = rest.len().saturating_sub(trailing_len);
    (&token[..leading_len], &rest[..core_end], &rest[core_end..])
}

fn scrub_token(token: &str) -> String {
    let (lead, core, trail) = trim_token_wrappers(token);
    let replaced = if core.starts_with("handle=") {
        Some("handle=[redacted]")
    } else if is_driver_or_source_path(core) {
        Some("[path]")
    } else if is_hex_handle(core) {
        Some("[handle]")
    } else if is_gpu_vendor_or_driver_token(core) {
        Some("[redacted]")
    } else {
        None
    };
    match replaced {
        Some(rep) => [lead, rep, trail].concat(),
        None => token.to_string(),
    }
}

/// Scrubs raw WGPU/Naga diagnostic text by stripping ANSI escape/control bytes, shader source
/// lines, host and driver paths, GPU vendor/driver tokens, debug labels, and internal handles, and
/// collapsing whitespace.
pub fn scrub_wgpu_text(raw: &str) -> String {
    let stripped = strip_ansi_and_controls(raw);
    let mut out = String::new();
    for line in stripped.lines() {
        if is_shader_source_line(line) {
            continue;
        }
        let cleaned = scrub_inline_phrases(line);
        for token in cleaned.split_whitespace() {
            let scrubbed = scrub_token(token);
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&scrubbed);
        }
    }
    out
}

/// Truncates `text` to at most `max_bytes` bytes on a valid UTF-8 character boundary.
///
/// Returns `(truncated_text, bytes_cut)`.
pub fn truncate_utf8_bytes(mut text: String, max_bytes: usize) -> (String, usize) {
    let original_len = text.len();
    let mut end = original_len.min(max_bytes);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    (text, original_len - end)
}

/// Scrubs raw WGPU/Naga diagnostic text via [`scrub_wgpu_text`] and caps the result to at most
/// `max_bytes` bytes on a UTF-8 character boundary.
///
/// Returns `(scrubbed_message, bytes_cut)`.
pub fn scrub_wgpu_message(raw: &str, max_bytes: usize) -> (String, usize) {
    truncate_utf8_bytes(scrub_wgpu_text(raw), max_bytes)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
