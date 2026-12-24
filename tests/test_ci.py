"""A skipped build is valid only when the entire diff is known documentation."""
from contextlib import chdir
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
from ci import classify, passed, plan
from check_docs import links


class ChangeTests(unittest.TestCase):
    def test_only_known_docs_and_forms_are_fast(self):
        self.assertEqual(classify(["README.md", "CONTRIBUTING.md", "docs/adding-features.md",
                                   ".github/ISSUE_TEMPLATE/02-call.yml",
                                   ".github/pull_request_template.md"]), "docs")
        for path in ("docs/soundboard.png", "examples/ChannelNote.plugin.js", "Cargo.lock",
                     "docs/releases/1.0.0.md", ".github/workflows/checks.yml",
                     "src/main.rs", "rust-toolchain.toml", "unknown", "README.md\nfile"):
            with self.subTest(path=path):
                self.assertEqual(classify(["README.md", path]), "full")
        self.assertEqual(classify([]), "full")
        self.assertEqual(plan("0" * 40), "full")
        self.assertEqual(plan(""), "full")

    def test_real_document_only_diff_and_rename_out_of_assets(self):
        def git(*args):
            return subprocess.check_output(
                ["git", "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                 "-c", "commit.gpgsign=false", *args], text=True).strip()

        # A contributor may run this suite inside a Git hook. Isolate its index,
        # work tree and hooks so the fixture can never touch that checkout.
        env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
        with (tempfile.TemporaryDirectory() as tmp, chdir(tmp),
              patch.dict(os.environ, env, clear=True), patch("builtins.print")):
            git("init", "-q")
            Path("docs").mkdir()
            Path("docs/soundboard.png").write_bytes(b"example")
            git("add", "docs")
            git("commit", "-qm", "Initial fixture")
            base = git("rev-parse", "HEAD")
            Path("README.md").write_text("# Guide\n")
            git("add", "README.md")
            git("commit", "-qm", "Prose")
            self.assertEqual(plan(base), "docs")
            base = git("rev-parse", "HEAD")
            git("mv", "docs/soundboard.png", "docs/guide.md")
            git("commit", "-qm", "Rename")
            self.assertEqual(plan(base), "full")

    def test_aggregate_rejects_failures_missing_jobs_and_unplanned_skips(self):
        for mode in ("full", "docs"):
            build = "success" if mode == "full" else "skipped"
            needs = {"plan": {"result": "success", "outputs": {"mode": mode}},
                     "osv": {"result": "success"}, "linux": {"result": build},
                     "platforms": {"result": build}}
            self.assertTrue(passed(needs))
            for job in needs:
                self.assertFalse(passed({k: v for k, v in needs.items() if k != job}))
                for result in ("failure", "cancelled", "skipped", "success", ""):
                    if result != needs[job]["result"]:
                        bad = {**needs, job: {**needs[job], "result": result}}
                        self.assertFalse(passed(bad), f"{mode} {job} {result}")
            for outputs in ({}, {"mode": "unknown"}):
                self.assertFalse(passed({**needs, "plan": {"result": "success", "outputs": outputs}}))

    def test_document_references(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            doc = root / "README.md"
            doc.touch()
            body = "## What’s new\n[News](#whats-new)"
            self.assertEqual(links(root, {doc: body}), 1)
            for url in ("#no-such-section", "missing.png", "../", "%2e%2e/"):
                with self.assertRaises(ValueError):
                    links(root, {doc: f"[broken]({url})"})
