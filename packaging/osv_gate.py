"""Require a clean, complete OSV scan of the exact lockfile used by cargo --locked."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import tomllib


def verify(lock, report):
    expected = set()
    for entry in tomllib.loads(lock.decode())["package"]:
        if "source" not in entry and entry["name"] == "haven-native":
            continue
        if entry.get("source") != "registry+https://github.com/rust-lang/crates.io-index":
            raise ValueError(f"Cannot verify the source of {entry['name']} with this scan")
        expected.add((entry["name"], entry["version"]))

    scanned = set()
    findings = []
    for result in report["results"]:
        if result["source"]["type"] != "lockfile":
            raise ValueError("Expected only Cargo.lock results")
        for item in result["packages"]:
            package = item["package"]
            if package["ecosystem"] != "crates.io":
                raise ValueError("Unexpected package ecosystem in OSV results")
            pair = (package["name"], package["version"])
            scanned.add(pair)
            issues = item.get("vulnerabilities", [])
            for issue in issues:
                findings.append(f"{pair[0]} {pair[1]}  https://osv.dev/vulnerability/{issue['id']}")
            if item.get("groups") and not issues:
                raise ValueError(f"Incomplete advisory data for {pair[0]} {pair[1]}")
            if item.get("deprecated") or package.get("deprecated"):
                findings.append(f"{pair[0]} {pair[1]}  deprecated")

    if not expected or scanned != expected:
        raise ValueError(f"OSV coverage mismatch. Missing {sorted(expected - scanned)}, "
                         f"unexpected {sorted(scanned - expected)}")
    print(f"Checked all {len(scanned)} external package versions. "
          f"Cargo.lock SHA-256 {hashlib.sha256(lock).hexdigest()}", flush=True)
    if findings:
        raise ValueError("Blocked by OSV\n" + "\n".join(sorted(findings)))
    return len(scanned)


def scan(scanner):
    if os.path.dirname(scanner):
        scanner = str(Path(scanner).resolve())
    lock = Path("Cargo.lock").read_bytes()
    # Scan a standalone lockfile so repository ignore rules cannot hide advisories.
    # Do not run build scripts or exclude any targets on the basis of reachability.
    with tempfile.TemporaryDirectory() as folder:
        directory = Path(folder)
        (directory / "Cargo.lock").write_bytes(lock)
        proc = subprocess.run([
            scanner, "scan", "source", "--no-call-analysis=rust", "--all-packages",
            "--all-vulns", "--x-flag-deprecated-packages", "--verbosity=warn",
            "--format=json", "--output-file=report.json", "-L", "Cargo.lock",
        ], cwd=directory, capture_output=True, text=True, timeout=360)
        if proc.stderr or proc.stdout:
            print(proc.stderr, proc.stdout, file=sys.stderr)
        if proc.returncode not in (0, 1):
            raise ValueError(f"OSV-Scanner failed with exit code {proc.returncode}")
        count = verify(lock, json.loads((directory / "report.json").read_text()))
        if proc.returncode or proc.stderr or proc.stdout:
            raise ValueError("OSV-Scanner did not complete cleanly")
        return count, hashlib.sha256(lock).hexdigest()


def summary(message):
    if path := os.getenv("GITHUB_STEP_SUMMARY"):
        with open(path, "a", encoding="utf-8") as stream:
            print("### OSV dependency check\n", message, sep="\n", file=stream)


if __name__ == "__main__":
    try:
        count, digest = scan(sys.argv[1] if len(sys.argv) > 1 else "osv-scanner")
        summary(f"Passed for all **{count}** external package versions. "
                f"OSV reported no advisories or deprecated packages.\n\n"
                f"Cargo.lock SHA-256 `{digest}`")
    except (OSError, ValueError, KeyError, TypeError, subprocess.TimeoutExpired) as error:
        summary("**Blocked.** Review the OSV-Scanner log for affected versions, "
                "advisory links or a scan error.")
        sys.exit(f"Dependency check failed. {error}")
