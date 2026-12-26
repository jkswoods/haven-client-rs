"""A local feature test may run only the chosen cases, on a clean checkout."""
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools/fixtures"))
import loopback


class FixtureSafetyTests(unittest.TestCase):
    def test_existing_settings_or_data_prevent_launch(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp).resolve()
            (source / "package.json").write_text(json.dumps({
                "name": "haven", "version": loopback.VERSION, "main": "server.js",
            }))
            (source / "server.js").touch()
            (source / "node_modules").mkdir()
            self.assertEqual(loopback.checkout(source), source)
            for name in (".env", "haven.db", "data", "uploads"):
                path = source / name
                path.touch()
                with self.assertRaises(ValueError):
                    loopback.checkout(source)
                path.unlink()
            (source / "package.json").write_text('{"name": "unrelated"}')
            with self.assertRaises(ValueError):
                loopback.checkout(source)

    def test_fixture_environment_is_private(self):
        supplied = {"HAVEN_TEST_LOGIN": "outside", "HAVEN_DATA_DIR": "outside",
                    "NODE_OPTIONS": "outside", "DATABASE_URL": "outside",
                    "HAVEN_RELAY_ROOT": "outside", "MEDIASOUP_WORKER_BIN": "outside",
                    "HAVEN_TEST_HOSTING": "outside", "HAVEN_TEST_RELAY": "outside",
                    "HTTPS_PROXY": "outside", "HOME": "outside"}
        with patch.dict(os.environ, supplied, clear=True):
            env = loopback.environment(Path("temporary"))
        self.assertNotIn("outside", env.values())
        self.assertEqual(env["HOME"], "temporary")

    def test_each_disposable_scenario_is_run_once(self):
        selected = [name for group in loopback.SUITES.values() for name in group]
        self.assertEqual(len(set(selected)), len(selected))
        self.assertEqual(set(loopback.NATIVE_SUITES), set(loopback.SUITES) - {"browser", "relay", "browser-relay", "hosting"})
        self.assertEqual({
            "account_lifecycle_round_trip", "guest_access_round_trip", "signup_and_invitation_round_trip",
        }, set(loopback.SUITES["accounts"]))

    def test_filters_must_resolve_to_exactly_one_test(self):
        case = "account_lifecycle_round_trip"
        for listing in ("", f"m::{case}_other: test", f"one::{case}: test\ntwo::{case}: test"):
            with patch.object(loopback.subprocess, "check_output", return_value=listing):
                with self.assertRaises(ValueError):
                    loopback.cases("test", "accounts")
        for group, scenarios in loopback.SUITES.items():
            expected = [f"m::{name}" for name in scenarios]
            listing = "".join(f"{test}: test\nextra::{test}_other: test\n" for test in expected)
            with patch.object(loopback.subprocess, "check_output", return_value=listing):
                self.assertEqual(loopback.cases("test", group), expected)
            if len(scenarios) > 1:
                incomplete = "".join(f"{test}: test\n" for test in expected[:-1])
                with patch.object(loopback.subprocess, "check_output", return_value=incomplete):
                    with self.assertRaises(ValueError):
                        loopback.cases("test", group)
