"""Collect the license files shipped with the locked desktop runtime crates."""
from collections import defaultdict
import hashlib
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
TARGETS = [
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-pc-windows-msvc",
    "x86_64-pc-windows-gnu",
    "x86_64-unknown-linux-gnu",
]
SUPPLEMENTS = {
    "objc2": "objc2",
    "block2": "objc2",
    "dispatch2": "objc2",
    "webview2-com": "webview2-rs",
    "webview2-com-sys": "webview2-rs",
    "libappindicator-sys": "libappindicator-rs",
    "alloc-stdlib": "rust-alloc-no-stdlib",
    "dlopen2": "dlopen2",
    "mac-notification-sys": "mac-notification-sys",
}


def packages():
    result = {}
    for target in TARGETS:
        metadata = json.loads(subprocess.check_output(
            ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target],
            cwd=ROOT,
        ))
        nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}
        index = {p["id"]: p for p in metadata["packages"]}
        seen = set()
        pending = [metadata["resolve"]["root"]]
        while pending:
            current = pending.pop()
            if current in seen:
                continue
            seen.add(current)
            for dep in nodes[current]["deps"]:
                if not any(not k["kind"] for k in dep["dep_kinds"]):
                    continue
                key = dep["pkg"]
                if any("proc-macro" in t["kind"] for t in index[key]["targets"]):
                    continue
                result[key] = index[key]
                pending.append(key)
    return sorted(result.values(), key=lambda p: (p["name"], p["version"]))


def files_for(package, mpl):
    folder = Path(package["manifest_path"]).parent
    files = sorted(f for f in folder.iterdir() if f.is_file()
                   and f.name.lower().startswith(("license", "licence", "notice", "copying", "unlicense")))
    if package["license_file"]:
        path = folder / package["license_file"]
        if path.is_file() and path not in files:
            files.append(path)
    name = package["name"]
    if not files and name == "selectors" and package["license"] == "MPL-2.0":
        files.append(mpl)
    if not files:
        supplement = "objc2" if name.startswith("objc2-") else SUPPLEMENTS.get(name)
        if supplement:
            files.append(ROOT / "scripts" / "licenses" / (supplement + ".txt"))
    if not files:
        raise ValueError("No license file for " + name + ". Check its upstream release.")
    return files


def main():
    deps = packages()
    mpl = next(Path(p["manifest_path"]).parent / "LICENSE" for p in deps if p["name"] == "cssparser")
    licenses = {}
    names = defaultdict(list)
    lines = [
        "Haven Client · Rust dependency notices",
        "",
        "This index covers the union of runtime dependencies for the desktop builds.",
        "Cargo.lock records the source version and checksum of each crate.",
        "The original source for each listed version is available from crates.io.",
        "License expressions below are taken from the packages' manifests.",
        "",
    ]
    for package in deps:
        label = package["name"] + " " + package["version"]
        ids = set()
        for source in files_for(package, mpl):
            raw = source.read_text(encoding="utf-8-sig").strip()
            if not raw:
                continue
            marker = hashlib.sha256(raw.encode()).hexdigest()[:12]
            if marker in ids:
                continue
            ids.add(marker)
            licenses[marker] = raw
            names[marker].append(label)
        if not ids:
            raise ValueError("Empty license for " + label)
        lines.append(f"{label}   {package['license'] or 'See license'}   {', '.join(sorted(ids))}")
    for marker in sorted(licenses):
        lines.extend(["", "=" * 72, marker, ", ".join(names[marker]), "", licenses[marker]])
    out = ROOT / "third-party" / "Rust-NOTICES.txt"
    out.parent.mkdir(exist_ok=True)
    out.write_bytes(("\n".join(lines) + "\n").encode())
    print(f"Collected {len(licenses)} distinct notices for {len(deps)} runtime crates.")


if __name__ == "__main__":
    main()
