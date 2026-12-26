#!/usr/bin/env python3
"""Verify docs/capabilities.md, docs/migration-0.5.md, and README.md against driver schema tables.

Run with: python3 -m unittest discover -s .github/scripts
"""

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DRIVER = ROOT / "packages" / "escher-driver" / "src"
STATEMENT = ROOT / "docs" / "capabilities.md"
README = ROOT / "README.md"
ATSPI2_GUIDE = ROOT / "docs" / "linux-atspi2-harness.md"
MIGRATION_GUIDE = ROOT / "docs" / "migration-0.5.md"
CI_LEG = ROOT / ".github" / "scripts" / "ci-leg.sh"

EXPECTED_STATEMENT_SECTIONS = [
    "## What it can do",
    "## Stated limits",
    "## Accessibility reach",
    "## What an MCP client carries onward",
    "## Where each claim is proven",
]

REQUIRED_050_WITNESSES = [
    "stand_requirement_sweep_050",
    "docs/linux-atspi2-harness.md",
    "textarea_sync",
    "engine_api_ergonomics",
    "unix_accessibility_adapter_is_non_noop",
    "prefers_reduced_motion",
    "accessibility_bounds_and_virtual_nodes",
    "accessibility_aria_live_ranges_landmarks",
    "programmatic_focus_and_unfocused_keys",
    "stand_press_and_wheel",
    "stand_recording_diagnostics_and_timings",
    "stand_render_failed_and_cross_adapter_replay",
    "text_range_no_change_event",
]

REQUIRED_052_WITNESSES = [
    "outline_offset_painted",
    "dioxus_mount_root_generic_container_promotes_landmarks_and_preserves_unfocused_keys",
    "custom_widget_redraw",
    "table_section_bounds_and_lint",
    "harness_wgpu_limits",
    "ci_linux_4k_limits_lavapipe_strict",
    "docs/migration-0.5.md",
]

NUMBER_WORDS = {
    1: "one",
    2: "two",
    3: "three",
    4: "four",
    5: "five",
    6: "six",
    7: "seven",
    8: "eight",
    9: "nine",
    10: "ten",
    11: "eleven",
    12: "twelve",
    13: "thirteen",
    14: "fourteen",
    15: "fifteen",
    16: "sixteen",
    17: "seventeen",
    18: "eighteen",
    19: "nineteen",
    20: "twenty",
    21: "twenty-one",
    22: "twenty-two",
    23: "twenty-three",
    24: "twenty-four",
    25: "twenty-five",
    26: "twenty-six",
    27: "twenty-seven",
    28: "twenty-eight",
    29: "twenty-nine",
    30: "thirty",
    31: "thirty-one",
}


def read(path: Path) -> str:
    return path.read_text(encoding="utf-8")


def prose(path: Path) -> str:
    return " ".join(read(path).split())


def markdown_headings(path: Path, level: int | None = None) -> list[str]:
    headings = []
    in_fence = False
    for raw_line in read(path).splitlines():
        line = raw_line.strip()
        if line.startswith("```"):
            in_fence = not in_fence
            continue
        if in_fence:
            continue
        match = re.match(r"^(#+)\s+.+$", line)
        if match and (level is None or len(match.group(1)) == level):
            headings.append(line)
    return headings


def host_path_patterns():
    return [
        ("posix-home-path", re.compile(re.escape("".join(("/", "ho", "me", "/"))))),
        ("macos-users-path", re.compile(re.escape("".join(("/", "us", "ers", "/"))))),
        ("posix-root-path", re.compile(re.escape("".join(("/", "ro", "ot", "/"))))),
        ("windows-drive-path", re.compile(r"(?<![a-z0-9_])" + re.escape("".join(("c", ":", "\\"))))),
    ]


def number_word(count: int) -> str:
    if count not in NUMBER_WORDS:
        raise AssertionError(f"no number word for {count}: extend NUMBER_WORDS")
    return NUMBER_WORDS[count]


def verb_names() -> list[str]:
    schema = read(DRIVER / "schema.rs")
    body = re.search(r"pub const VERBS: &\[VerbSpec\] = &\[(.*?)\];", schema, re.S)
    if body is None:
        raise AssertionError("VERBS not found in schema.rs")
    return [name.strip().lower() for name in body.group(1).split(",") if name.strip()]


def cause_names() -> list[str]:
    refusal = read(DRIVER / "refusal.rs")
    body = re.search(r"pub const fn name\(self\) -> &'static str \{(.*?)\n    \}", refusal, re.S)
    if body is None:
        raise AssertionError("Cause::name not found in refusal.rs")
    return re.findall(r'Cause::\w+ => "([a-z-]+)"', body.group(1))


def table_length(path: Path, pattern: str) -> int:
    found = re.search(pattern, read(path))
    if found is None:
        raise AssertionError(f"{pattern} not found in {path.name}")
    return int(found.group(1))


def a11y_leg_files() -> list[str]:
    leg = re.search(r"^\s*a11y\) (.*?) ;;$", read(CI_LEG), re.M)
    if leg is None:
        raise AssertionError("the a11y arm not found in ci-leg.sh")
    return re.findall(r"--test (\w+)", leg.group(1))


def stand_repeat_named_targets() -> list[str]:
    arm = re.search(r"^\s*stand-repeat\)(.*?)^\s*;;$", read(CI_LEG), re.M | re.S)
    if arm is None:
        raise AssertionError("the stand-repeat arm not found in ci-leg.sh")
    named = re.search(r"stand\+=\((--test \w+.*?)\)", arm.group(1), re.S)
    if named is None:
        raise AssertionError("the stand-repeat named list not found in ci-leg.sh")
    return re.findall(r"--test (\w+)", named.group(1))


class CapabilityStatementTest(unittest.TestCase):
    def test_every_verb_is_named_as_a_code_span(self):
        statement = prose(STATEMENT)
        verbs = verb_names()
        self.assertTrue(verbs)
        for verb in verbs:
            self.assertIn(f"`{verb}`", statement, verb)

    def test_every_cause_is_named_as_a_code_span(self):
        statement = prose(STATEMENT)
        causes = cause_names()
        self.assertTrue(causes)
        for cause in causes:
            self.assertIn(f"`{cause}`", statement, cause)

    def test_the_table_counts_are_stated_in_words(self):
        statement = prose(STATEMENT)
        counts = {
            "verbs": len(verb_names()),
            "refusal causes": len(cause_names()),
            "session errors": table_length(DRIVER / "error.rs", r"SESSION_ERRORS: \[ErrorSpec; (\d+)\]"),
            "node keys": table_length(DRIVER / "schema.rs", r"NODE_FIELDS: \[NodeFieldSpec; (\d+)\]"),
            "exit statuses": table_length(DRIVER / "schema.rs", r"EXIT_STATUSES: \[ExitStatus; (\d+)\]"),
        }
        for noun, count in counts.items():
            self.assertIn(f"{number_word(count)} {noun}", statement)

    def test_the_leg_counts_are_stated_in_words(self):
        statement = prose(STATEMENT)
        named = len(stand_repeat_named_targets())
        files = len(a11y_leg_files())
        self.assertEqual(named, 17)
        self.assertEqual(files, 31)
        for phrase in (f"{number_word(named)} named blitz-tests targets", f"runs {number_word(files)} files"):
            self.assertIn(phrase, statement)

    def test_the_readme_counts_the_mcp_tools(self):
        phrase = f"the {number_word(len(verb_names()))} driver commands as tools"
        self.assertIn(phrase, prose(README))

    def test_five_top_level_sections_in_order(self):
        self.assertEqual(markdown_headings(STATEMENT, level=2), EXPECTED_STATEMENT_SECTIONS)

    def test_050_claims_witnesses_and_new_sections(self):
        raw = read(STATEMENT)
        statement = prose(STATEMENT)
        opening = " ".join(raw.splitlines()[:10])
        self.assertIn("Escher 0.5.2", opening)
        self.assertNotIn("ScriptDocument::with_seed", raw)
        self.assertNotIn("blitz-vibey-script", raw)

        headings = markdown_headings(STATEMENT)
        self.assertIn("### Viewport-clipped virtual-node culling", headings)
        self.assertIn("### Live dogfood benchmark summary", headings)
        what_idx = headings.index("## What it can do")
        limits_idx = headings.index("## Stated limits")
        culling_idx = headings.index("### Viewport-clipped virtual-node culling")
        proven_idx = headings.index("## Where each claim is proven")
        bench_idx = headings.index("### Live dogfood benchmark summary")
        self.assertTrue(what_idx < culling_idx < limits_idx)
        self.assertTrue(proven_idx < bench_idx)

        for witness in REQUIRED_050_WITNESSES:
            self.assertIn(witness, statement, witness)

    def test_052_migration_guide_coverage(self):
        self.assertTrue(MIGRATION_GUIDE.is_file(), "docs/migration-0.5.md is missing")
        guide = prose(MIGRATION_GUIDE)
        for token in (
            "0.5.0",
            "0.5.1",
            "0.5.2",
            "accesskit_xplat",
            "async-io",
            "UiEvent",
            "HarnessOptions",
            "outline-offset",
            "outline_offset_painted",
            ":focus",
            ":focus-visible",
            "env-filter",
            '<div id="main">',
            "5a130bcb4",
            "0.3.0-beta.8",
            "taffy",
            "workspace.lints",
            "request_redraw",
            "table_cell_spans_row_or_section",
            "is_dialog_role",
            "aria-modal",
            "LimitNegotiation",
            "select_with_limits",
            "MAX_HEADLESS_TEXTURE_DIMENSION",
            "HeadlessWgpuError",
        ):
            self.assertIn(token, guide, token)
        self.assertIn("docs/migration-0.5.md", read(README))

    def test_052_capabilities_and_readme_pins(self):
        statement = prose(STATEMENT)
        for witness in REQUIRED_052_WITNESSES:
            self.assertIn(witness, statement, witness)
        for token in (
            "0.3.0-beta.8",
            "Taffy 0.17.0",
            "accesskit_xplat 0.2.2",
            "InvalidConfig",
            "NoAdapter",
            "DeviceRequestFailed",
            "TimedOut",
            "PollFailed",
            "outline-offset",
            ":focus-visible",
            "env-filter",
            "WGPU_TARGET_PREFIXES",
            "escher-wgpu-scrub",
            "SC 2.1.1",
            "SC 1.4.3",
            "SC 2.4.3",
            "input[type=image]",
        ):
            self.assertIn(token, statement, token)
        self.assertNotIn("packages/accesskit_xplat", read(ATSPI2_GUIDE))

    def test_readme_contains_required_public_sections(self):
        readme = read(README)
        for heading in (
            "# Escher",
            "## Why Escher",
            "## 30-Second Quickstart (CLI & MCP)",
            "## Architecture",
            "## Driver Verbs (18 Tools)",
            "## Built on Blitz — Upstream Attribution",
            "## Documentation & Honest Limits",
            "## License",
        ):
            self.assertIn(heading, readme)
        self.assertIn("DioxusLabs/blitz", readme)
        self.assertIn("docs/capabilities.md", readme)

    def test_public_docs_contain_no_host_paths(self):
        patterns = host_path_patterns()
        for path in (STATEMENT, README, ATSPI2_GUIDE, MIGRATION_GUIDE):
            lowered = read(path).lower()
            for label, pattern in patterns:
                match = pattern.search(lowered)
                self.assertIsNone(
                    match,
                    f"{path.relative_to(ROOT)} matched forbidden {label}: {match.group(0) if match else ''}",
                )


if __name__ == "__main__":
    unittest.main()
