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
        self.assertEqual(verify(LOCK, report()), 1)

    def test_advisory_without_severity(self):
        with self.assertRaisesRegex(ValueError, "RUSTSEC-TEST"):
            verify(LOCK, report(vulnerabilities=[{"id": "RUSTSEC-TEST"}]))

    def test_incomplete_or_deprecated(self):
        for result in ({"results": []}, report(groups=[{"ids": ["missing"]}]),
                       report(deprecated=True), report(package={
                           "ecosystem": "crates.io", "name": "example", "version": "1.2.4"})):
            with self.subTest(result=result), self.assertRaises(ValueError):
                verify(LOCK, result)

    def test_deprecated_version_in_osv_package_metadata(self):
        data = report()
        data["results"][0]["packages"][0]["package"]["deprecated"] = True
        with self.assertRaisesRegex(ValueError, "example 1.2.3  deprecated"):
            verify(LOCK, data)

    def test_unscanned_second_version(self):
        extra = LOCK[LOCK.rfind(b"[[package]]"):].replace(b"1.2.3", b"1.1.0")
        with self.assertRaisesRegex(ValueError, "1.1.0"):
            verify(LOCK + extra, report())

    def test_unrecognized_source(self):
        with self.assertRaisesRegex(ValueError, "Cannot verify the source"):
            verify(LOCK.replace(b"registry+", b"git+"), report())

    def test_no_report_or_invalid_json(self):
        for data in (None, "{", "{}"):
            def run(args, cwd, **kwargs):
                if data is not None:
                    (cwd / "report.json").write_text(data)
                return subprocess.CompletedProcess(args, 0, "", "")

            with self.subTest(data=data), patch.object(Path, "read_bytes", return_value=LOCK), \
                    patch("osv_gate.subprocess.run", run), \
                    self.assertRaises((FileNotFoundError, ValueError, KeyError)):
                scan("osv-scanner")

    def test_scanner_failure_overrides_clean_output(self):
        for code, warning in [(1, ""), (128, ""), (0, "incomplete data")]:
            def run(args, cwd, **kwargs):
                (cwd / "report.json").write_text(json.dumps(report()))
                return subprocess.CompletedProcess(args, code, "", warning)
            with self.subTest(code=code), patch.object(Path, "read_bytes", return_value=LOCK), \
                    patch("osv_gate.subprocess.run", run), self.assertRaises(ValueError):
                scan("osv-scanner")
