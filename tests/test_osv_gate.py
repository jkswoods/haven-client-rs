"""A partial, unavailable or warning-only scan must never unlock a release."""
import json
from pathlib import Path
import subprocess
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "packaging"))
from osv_gate import scan, verify

LOCK = b"""
[[package]]
name = "haven-native"
version = "0.1.0"
[[package]]
name = "example"
version = "1.2.3"
source = "registry+https://github.com/rust-lang/crates.io-index"
"""


def report(**fields):
    entry = {"package": {"ecosystem": "crates.io", "name": "example", "version": "1.2.3"}}
    return {"results": [{"source": {"type": "lockfile"}, "packages": [{**entry, **fields}]}]}


class GateTests(unittest.TestCase):
    def setUp(self):
        self.enterContext(patch("builtins.print"))

    def test_complete_clean(self):
        verify(LOCK, report())

    def test_advisory_without_severity(self):
        with self.assertRaisesRegex(ValueError, "RUSTSEC-TEST"):
            verify(LOCK, report(vulnerabilities=[{"id": "RUSTSEC-TEST"}]))

    def test_incomplete_or_deprecated(self):
        for result in ({"results": []}, report(groups=[{"ids": ["missing"]}]),
                       report(deprecated=True), report(package={
                           "ecosystem": "crates.io", "name": "example", "version": "1.2.4"})):
            with self.subTest(result=result), self.assertRaises(ValueError):
                verify(LOCK, result)

    def test_scanner_failure_overrides_clean_output(self):
        for code, warning in [(1, ""), (128, ""), (0, "incomplete data")]:
            def run(args, cwd, **kwargs):
                (cwd / "report.json").write_text(json.dumps(report()))
                return subprocess.CompletedProcess(args, code, "", warning)
            with self.subTest(code=code), patch.object(Path, "read_bytes", return_value=LOCK), \
                    patch("osv_gate.subprocess.run", run), self.assertRaises(ValueError):
                scan("osv-scanner")
