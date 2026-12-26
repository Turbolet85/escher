#!/usr/bin/env python3
"""Invariants for public CI/Release workflows, ci-leg.sh, and apt-install.sh.

Run with: python3 -m unittest discover -s .github/scripts
"""

import re
import subprocess
import unittest
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[2]
WORKFLOWS = ROOT / ".github" / "workflows"
LEG_SCRIPT = ROOT / ".github" / "scripts" / "ci-leg.sh"

FAST_JOBS = {"fmt", "clippy", "test-features-default", "ci-scripts"}
LINUX_JOB_LEGS = {
    "fmt": "fmt",
    "clippy": "clippy",
    "test-features-default": "test",
    "ci-scripts": "ci-scripts",
    "build-msrv": "msrv",
    "build-wasm-examples": "wasm",
    "doc": "doc",
    "audit": "audit",
    "a11y": "a11y",
    "stand-repeat": "stand-repeat",
    "wgpu-ci": "wgpu-ci",
}
PINNED_USES = re.compile(r"^[^/@\s]+/[^@\s]+@[0-9a-f]{40}$")
USES_LINE = re.compile(r"^\s*(?:-\s*)?uses:")
PINNED_USES_LINE = re.compile(r"^\s*(?:-\s*)?uses:\s*[^/@\s]+/[^@\s]+@[0-9a-f]{40} # \S+\s*$")
LEG_STEP = re.compile(r"^bash \.github/scripts/ci-leg\.sh (\S+)$")


def load(name: str):
    with open(WORKFLOWS / name, encoding="utf-8") as f:
        return yaml.safe_load(f)


def script_legs() -> set[str]:
    proc = subprocess.run(["bash", str(LEG_SCRIPT)], capture_output=True, text=True)
    for line in proc.stderr.splitlines():
        if line.startswith("legs: "):
            return set(line[len("legs: ") :].split())
    raise AssertionError(f"ci-leg.sh printed no leg list: {proc.stderr!r}")


def leg_of(job: dict) -> str | None:
    for step in job.get("steps", []):
        match = LEG_STEP.match(str(step.get("run", "")).strip())
        if match:
            return match.group(1)
    return None


class PublicWorkflowInvariantsTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.ci = load("ci.yml")
        cls.release = load("release.yml")
        cls.jobs = cls.ci["jobs"]

    def test_only_clean_public_workflows_exist(self):
        names = sorted(p.name for p in WORKFLOWS.glob("*.yml"))
        self.assertEqual(names, ["ci.yml", "release.yml"])

    def test_ci_permissions_are_read_only(self):
        self.assertEqual(self.ci.get("permissions"), {"contents": "read"})
        for job_id, job in self.jobs.items():
            with self.subTest(job=job_id):
                self.assertNotIn("permissions", job)

    def test_every_action_in_every_workflow_is_sha_pinned_with_comment(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            data = load(path.name)
            for job_id, job in data["jobs"].items():
                for step in job.get("steps", []):
                    uses = step.get("uses")
                    if uses:
                        self.assertRegex(uses, PINNED_USES, f"{path.name}:{job_id}:{uses}")
            for lineno, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
                if USES_LINE.match(line):
                    self.assertRegex(line, PINNED_USES_LINE, f"{path.name}:{lineno}")

    def test_three_os_runners_are_explicit_and_current(self):
        linux_jobs = {j for j, job in self.jobs.items() if job.get("runs-on") == "ubuntu-24.04"}
        self.assertEqual(linux_jobs, set(LINUX_JOB_LEGS))
        platforms = self.jobs["matrix_test"]["strategy"]["matrix"]["platform"]
        oses = {p["name"]: p["os"] for p in platforms}
        self.assertEqual(oses, {"macos": "macos-15", "windows": "windows-2025"})

    def test_linux_jobs_dispatch_through_ci_leg_script(self):
        legs = script_legs()
        for job_id, leg in LINUX_JOB_LEGS.items():
            with self.subTest(job=job_id):
                self.assertEqual(leg_of(self.jobs[job_id]), leg)
                self.assertIn(leg, legs)

    def test_slow_jobs_depend_on_all_fast_jobs(self):
        for job_id, job in self.jobs.items():
            needs = job.get("needs", [])
            needs_set = {needs} if isinstance(needs, str) else set(needs)
            if job_id in FAST_JOBS:
                self.assertEqual(needs_set, set(), job_id)
            else:
                self.assertEqual(needs_set, FAST_JOBS, job_id)

    def test_release_workflow_builds_all_three_os_targets(self):
        includes = self.release["jobs"]["build-binaries"]["strategy"]["matrix"]["include"]
        targets = {row["os"]: row["target"] for row in includes}
        self.assertEqual(
            targets,
            {
                "ubuntu-24.04": "x86_64-unknown-linux-gnu",
                "macos-15": "aarch64-apple-darwin",
                "windows-2025": "x86_64-pc-windows-msvc",
            },
        )
        self.assertEqual(self.release.get("permissions"), {"contents": "read"})
        self.assertEqual(
            self.release["jobs"]["publish-release"].get("permissions"),
            {"contents": "write"},
        )


if __name__ == "__main__":
    unittest.main()
