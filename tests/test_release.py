"""Exercise the release gates with fake CI responses and disposable package bytes."""
import copy
import json
import os
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import release

VERSION = "1.2.3-alpha.1"
SHA = "a" * 40


class DownloadLinkTests(unittest.TestCase):
    def test_download_text_host_tag_and_files_must_match(self):
        root = release.RELEASES
        links = "\n".join(f"[file]({root}/download/v{VERSION}/{p})" for p in release.PACKAGES)
        readme = f"[Download Haven Native {VERSION}]({root}/tag/v{VERSION})\n{links}"
        body = f"Haven Native {VERSION}\n{links}"
        release.check_links(VERSION, readme, body)
        for wrong in (readme.replace(VERSION, "0.1.0", 1),
                      readme.replace("/tag/v", "/tag/"),
                      readme.replace("github.com", "example.invalid"),
                      readme.replace("/download/v", "/download/v0."),
                      readme.replace(release.PACKAGES[0], release.PACKAGES[1])):
            with self.assertRaises(ValueError):
                release.check_links(VERSION, wrong, body)
        with self.assertRaises(ValueError):
            release.check_links(VERSION, readme, body.replace("github.com", "example.invalid"))


class EligibilityTests(unittest.TestCase):
    def setUp(self):
        self.enterContext(patch.dict(os.environ, GITHUB_EVENT_NAME="push", GITHUB_SHA=SHA,
                                     GITHUB_REF=f"refs/tags/v{VERSION}"))
        self.run_info = dict(id=13, head_sha=SHA, head_branch="main", event="push", status="completed",
                             conclusion="success", run_attempt=2, html_url="https://example.invalid")
        self.jobs = [{"name": name, "conclusion": "success"} for name in ("Linux checks", "Haven checks")]
        self.enterContext(patch("builtins.print"))

    def check(self, main=SHA, tag=SHA):
        runs = [self.run_info] if self.run_info else []
        data = [{"sha": main}, {"sha": tag}, {"workflow_runs": runs}, {"jobs": self.jobs}]
        with patch.object(release, "api", side_effect=data) as api:
            release.eligible(VERSION)
            self.assertIn("/attempts/2/jobs", api.call_args.args[0])

    def test_matching_green_push(self):
        self.check()

    def test_manual_dispatch_or_wrong_ref_cannot_sign(self):
        for change in (dict(GITHUB_EVENT_NAME="workflow_dispatch"),
                       dict(GITHUB_REF="refs/heads/main"), dict(GITHUB_REF="refs/tags/v1.0.0")):
            with patch.dict(os.environ, **change), self.assertRaises(ValueError):
                self.check()

    def test_tag_or_main_moved(self):
        for change in (dict(main="b" * 40), dict(tag="b" * 40)):
            with self.assertRaises(ValueError):
                self.check(**change)

    def test_missing_stale_failed_or_pull_request_run(self):
        for change in (dict(event="pull_request"), dict(head_sha="b" * 40), dict(head_branch="other"),
                       dict(status="in_progress"), dict(conclusion="failure")):
            with patch.dict(self.run_info, **change), self.assertRaises(ValueError):
                self.check()
        self.run_info.clear()
        with self.assertRaises(ValueError):
            self.check()

    def test_docs_only_or_missing_required_check(self):
        for job in self.jobs:
            with patch.dict(job, conclusion="skipped"), self.assertRaises(ValueError):
                self.check()
        self.jobs.pop()
        with self.assertRaises(ValueError):
            self.check()


class DraftTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(TemporaryDirectory()))
        for name in release.PACKAGES:
            (self.root / name).write_bytes(name.encode())
        manifest = release.manifest(self.root, VERSION)
        (self.root / "updates.json").write_text(json.dumps(manifest))
        (self.root / "updates.json.sig").write_bytes(b"test")
        notices = Path("THIRD-PARTY-NOTICES.txt")
        (self.root / notices).write_bytes(notices.read_bytes())
        (self.root / "SHA256SUMS.txt").write_text("".join(
            f"{release.digest(path)}  {path.name}\n" for path in self.root.iterdir()))
        assets = [{"name": p.name, "state": "uploaded", "size": p.stat().st_size,
                   "digest": f"sha256:{release.digest(p)}"} for p in self.root.iterdir()]
        self.draft = dict(tag_name="v" + VERSION, prerelease=True, draft=True, body="Notes", assets=assets)
        self.enterContext(patch("release.notes", return_value="Notes"))
        self.openssl = self.enterContext(patch("release.subprocess.run"))
        self.enterContext(patch("builtins.print"))

    def test_complete_draft_requires_signature_check(self):
        release.verify_files(self.root, VERSION, self.draft, True)
        self.assertIn("-verify", self.openssl.call_args.args[0])
        self.assertTrue(self.openssl.call_args.kwargs["check"])

    def test_incomplete_or_corrupt_uploads(self):
        for field, value in (("size", 0), ("digest", "wrong"), ("state", "pending")):
            draft = copy.deepcopy(self.draft)
            draft["assets"][0][field] = value
            with self.assertRaises(ValueError):
                release.verify_files(self.root, VERSION, draft, True)
        for change in (dict(assets=[]), dict(draft=False), dict(prerelease=False), dict(body="Other")):
            with self.assertRaises(ValueError):
                release.verify_files(self.root, VERSION, {**self.draft, **change}, True)

    def test_corrupted_local_package_or_checksum_list(self):
        (self.root / "SHA256SUMS.txt").write_text("")
        with self.assertRaisesRegex(ValueError, "SHA256SUMS"):
            release.verify_files(self.root, VERSION, self.draft, True)
        (self.root / release.PACKAGES[0]).write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "Manifest"):
            release.verify_files(self.root, VERSION, self.draft, True)
        (self.root / release.PACKAGES[0]).unlink()
        with self.assertRaisesRegex(ValueError, "inventory"):
            release.manifest(self.root, VERSION)
