"""Release checks. This program has no access to the signing key."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import subprocess
import sys
import tempfile
import tomllib

RELEASES = "https://github.com/jkswoods/haven-client-rs/releases"
PACKAGES = sorted([
    *(f"Haven-Native-macOS-{cpu}.{kind}" for cpu in ("arm64", "x86_64") for kind in ("zip", "dmg")),
    "Haven-Native-Windows-x64.exe", "Haven-Native-Windows-x64-Setup.exe",
    "Haven-Native-Linux-x86_64.tar.gz", "Haven-Native-Linux-x86_64.deb",
])
FILES = set(PACKAGES) | {"updates.json", "updates.json.sig", "THIRD-PARTY-NOTICES.txt", "SHA256SUMS.txt"}
VERSION = r"(\d+\.\d+\.\d+)(?:-(?:alpha|beta|rc)\.(\d+))?"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def notes(version):
    return Path(f"docs/releases/{version}.md").read_text(encoding="utf-8")


def metadata():
    version = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    match = re.fullmatch(VERSION, version)
    require(match, "Use a release version or a numbered alpha, beta or rc")
    lock = tomllib.loads(Path("Cargo.lock").read_text(encoding="utf-8"))["package"]
    require([p["version"] for p in lock if p["name"] == "haven-native"] == [version],
            "Cargo.lock must match the package version")
    bundle = plistlib.loads(Path("packaging/Info.plist").read_bytes())
    require(bundle["CFBundleShortVersionString"] == match[1], "Review the macOS short version")
    build = bundle["CFBundleVersion"]
    require(build.isdigit() and (not match[2] or build == match[2]), "Review the macOS build number")
    header = Path("THIRD-PARTY-NOTICES.txt").read_text(encoding="utf-8").splitlines()[0]
    require(header.startswith(f"Haven Native {version} "), "Refresh third-party notices")
    review = Path("src/desktop/news/tests.rs").read_text(encoding="utf-8")
    require(re.search(r'assert_eq!\(\s*VERSION,\s*"' + re.escape(version) + '"', review),
            "Review the in-app update guide and its version test")
    body = notes(version)
    readme = Path("README.md").read_text(encoding="utf-8")
    check_links(version, readme, body)
    print(f"Verified metadata and download links for v{version}", flush=True)
    return version


def check_links(version, readme, body):
    tag = f"v{version}"
    require(f"[Download Haven Native {version}]({RELEASES}/tag/{tag})" in readme
            and f"Haven Native {version}" in body, "Review the download heading and release notes")
    for label, content in (("README", readme), ("release notes", body)):
        links = re.findall(r"\]\((https?://[^)\s]+/releases/download/[^)\s]+/Haven-[^)\s]+)\)", content)
        require(sorted(links) == [f"{RELEASES}/download/{tag}/{name}" for name in PACKAGES],
                f"Expected eight matching package links in {label}")


def api(path):
    repo = os.environ["GITHUB_REPOSITORY"]
    return json.loads(subprocess.check_output(["gh", "api", f"repos/{repo}/{path}"]))


def eligible(version):
    sha = os.environ["GITHUB_SHA"]
    tag = f"v{version}"
    require(os.environ["GITHUB_EVENT_NAME"] == "push" and os.environ["GITHUB_REF"] == f"refs/tags/{tag}",
            "Signing requires a push of the exact package tag")
    for ref in ("heads/main", f"tags/{tag}"):
        require(api(f"commits/refs/{ref}")["sha"] == sha, f"{ref} no longer matches this commit")
    runs = api(f"actions/workflows/checks.yml/runs?branch=main&event=push&head_sha={sha}")
    run = next(iter(runs["workflow_runs"]), None)
    require(run and run["head_sha"] == sha and run["head_branch"] == "main"
            and run["event"] == "push" and run["status"] == "completed"
            and run["conclusion"] == "success", "This commit needs successful push checks on main")
    jobs = api(f"actions/runs/{run['id']}/attempts/{run['run_attempt']}/jobs?per_page=100")["jobs"]
    for name in ("Haven checks", "Linux checks"):
        require([j["conclusion"] for j in jobs if j["name"] == name] == ["success"],
                f"Missing, skipped or unsuccessful {name} for {sha}")
    print(f"Verified a full main run for {sha} at {run['html_url']}")


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def manifest(root, version):
    require(sorted(p.name for p in root.glob("Haven-*")) == PACKAGES, "Unexpected platform inventory")
    assets = []
    for name in PACKAGES:
        path = root / name
        require(path.is_file() and not path.is_symlink() and 0 < path.stat().st_size <= 192 * 1024**2,
                f"Invalid package {name}")
        assets.append(dict(name=name, size=path.stat().st_size, sha256=digest(path)))
    return dict(schema=1, version=version, assets=assets)


def verify_files(root, version, release, draft):
    require(release["tag_name"] == f"v{version}" and release["draft"] is draft
            and release["prerelease"] == ("-" in version), "Unexpected release tag, draft or channel")
    require(release["body"].replace("\r\n", "\n").strip() == notes(version).strip(),
            "Release notes differ from the reviewed file")
    assets = release["assets"]
    require(len(assets) == len(FILES) and {a["name"] for a in assets} == FILES,
            "Expected eight downloads and four supporting files")
    require({p.name for p in root.iterdir()} == FILES, "Unexpected local release inventory")
    require((root / "THIRD-PARTY-NOTICES.txt").read_bytes() == Path("THIRD-PARTY-NOTICES.txt").read_bytes(),
            "Notices differ from the release commit")
    subprocess.run(["openssl", "pkeyutl", "-verify", "-rawin", "-pubin", "-keyform", "DER",
                    "-inkey", "assets/update-public.der", "-in", root / "updates.json",
                    "-sigfile", root / "updates.json.sig"], check=True)
    expected = manifest(root, version)
    require(json.loads((root / "updates.json").read_bytes()) == expected, "Manifest mismatch")
    hashes = {a["name"]: a["sha256"] for a in expected["assets"]}
    hashes.update({f: digest(root / f) for f in FILES - set(PACKAGES)})
    checksums = sorted((root / "SHA256SUMS.txt").read_text(encoding="utf-8").splitlines())
    require(checksums == sorted(f"{hashes[f]}  {f}" for f in FILES - {"SHA256SUMS.txt"}),
            "Unexpected SHA256SUMS.txt contents")
    for asset in assets:
        name = asset["name"]
        require(asset["state"] == "uploaded" and asset["size"] == (root / name).stat().st_size
                and asset["digest"] == f"sha256:{hashes[name]}", f"Upload mismatch for {name}")
    print(f"Verified v{version} notes, all 12 assets, checksums and updater signature")


def published(version, releases):
    tag = f"v{version}"
    release = next((r for r in releases if r["tag_name"] == tag and not r["draft"]), None)
    require(release, f"{tag} missing from the public updater feed")
    older = [r for r in releases if not r["draft"] and r["published_at"] < release["published_at"]
             and re.fullmatch("v" + VERSION, r["tag_name"])]
    require(older, "No previous release available for an upgrade test")
    previous = max(older, key=lambda r: r["published_at"])["tag_name"]
    repo = os.environ["GITHUB_REPOSITORY"]
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for name in sorted(FILES):
            url = f"https://github.com/{repo}/releases/download/{tag}/{name}"
            subprocess.run(["curl", "--fail", "--silent", "--show-error", "--location",
                            "--proto", "=https", "--retry", "4", "--max-time", "180",
                            "--max-filesize", str(192 * 1024**2), "-o", root / name, url], check=True)
        verify_files(root, version, release, False)
    print(f"Previous published client is {previous}")
    if "GITHUB_OUTPUT" in os.environ:
        # A shared runner's anonymous API quota can be exhausted. Give the old
        # updater the public feed we just fetched, never a GitHub token.
        feed = [item for item in releases if not item["draft"]]
        raw = json.dumps(feed, ensure_ascii=False).encode("utf-8")
        require(len(raw) <= 4 * 1024**2, "The feed exceeds the updater's response limit")
        (Path(os.environ["RUNNER_TEMP"]) / "public-releases.json").write_bytes(raw)
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
            print(f"previous={previous}\nversion={version}", file=out)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["metadata", "eligible", "manifest", "draft", "public"])
    cmd = parser.parse_args().command
    version = metadata()
    if cmd == "eligible":
        eligible(version)
    if cmd == "manifest":
        require(os.environ["GITHUB_REF_NAME"] == f"v{version}", "Tag does not match package")
        data = manifest(Path("dist"), version)
        Path("dist/updates.json").write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    if cmd == "draft":
        release = next((r for r in api("releases?per_page=25") if r["tag_name"] == f"v{version}"), None)
        require(release, "Draft release missing")
        verify_files(Path("dist"), version, release, True)
    if cmd == "public":
        published(version, api("releases?per_page=25"))


if __name__ == "__main__":
    try:
        main()
    except (KeyError, ValueError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(f"Release check failed. {error}")
