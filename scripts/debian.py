"""Package an existing Linux x86-64 release with Python's standard library."""
import argparse
import hashlib
from io import BytesIO
import json
import os
from pathlib import Path
import tarfile

ROOT = Path(__file__).resolve().parents[1]
CONFIG = json.loads((ROOT / "tauri.conf.json").read_text(encoding="utf-8"))
NAME = "haven-client"
EXE = "haven-client-rs"
VERSION = CONFIG["version"]
EPOCH = int(os.environ.get("SOURCE_DATE_EPOCH", "0"))


def tarball(files):
    # Use explicit ownership, permissions and timestamps. Never copy host metadata.
    buf = BytesIO()
    with tarfile.open(fileobj=buf, mode="w:xz", format=tarfile.USTAR_FORMAT) as archive:
        dirs = {"."}
        for name in files:
            dirs.update(str(p) for p in Path(name).parents)
        for name in sorted(dirs):
            entry = tarfile.TarInfo("./" if name == "." else f"./{name}/")
            entry.type = tarfile.DIRTYPE
            entry.mode = 0o755
            entry.mtime = EPOCH
            entry.uname = entry.gname = "root"
            archive.addfile(entry)
        for name, data in sorted(files.items()):
            entry = tarfile.TarInfo("./" + name)
            entry.size = len(data)
            entry.mode = 0o755 if name.startswith("usr/bin/") else 0o644
            entry.mtime = EPOCH
            entry.uname = entry.gname = "root"
            archive.addfile(entry, BytesIO(data))
    return buf.getvalue()


def write_deb(output, metadata, files):
    # Debian binary package format 2.0 uses three short-name ar members.
    members = [
        ("debian-binary", b"2.0\n"),
        ("control.tar.xz", tarball(metadata)),
        ("data.tar.xz", tarball(files)),
    ]
    with output.open("wb") as stream:
        stream.write(b"!<arch>\n")
        for name, data in members:
            header = f"{name:<16}{EPOCH:<12}{0:<6}{0:<6}{'100644':<8}{len(data):<10}`\n"
            if len(header) != 60:
                raise ValueError("Invalid archive header length")
            stream.write(header.encode("ascii"))
            stream.write(data)
            if len(data) % 2:
                stream.write(b"\n")


def package(release, dest, maintainer):
    binary = (release / EXE).read_bytes()
    if binary[:6] != b"\x7fELF\x02\x01" or binary[18:20] != b"\x3e\x00":
        raise ValueError("An x86-64 Linux executable is required.")
    if not maintainer.strip() or not maintainer.isprintable():
        raise ValueError("Choose a single-line maintainer name.")

    docs = f"usr/share/doc/{NAME}"
    files = {
        f"usr/bin/{EXE}": binary,
        f"{docs}/copyright": (release / "LICENSE.txt").read_bytes(),
        "usr/share/applications/haven-client.desktop": (
            "[Desktop Entry]\n"
            "Type=Application\n"
            "Name=Haven Client\n"
            "Comment=Connect to self-hosted Haven servers\n"
            f"Exec={EXE}\n"
            "Icon=haven-client\n"
            "Terminal=false\n"
            "Categories=Network;Chat;InstantMessaging;\n"
            "StartupNotify=true\n"
        ).encode(),
    }
    for size, source in [(32, "32x32"), (128, "128x128"), (256, "128x128@2x")]:
        icon = f"usr/share/icons/hicolor/{size}x{size}/apps/haven-client.png"
        files[icon] = (ROOT / "icons" / (source + ".png")).read_bytes()
    for name in ("Rust-NOTICES.txt", "Inter-OFL.txt", "Montserrat-OFL.txt"):
        files[f"{docs}/{name}"] = (release / "notices" / name).read_bytes()
    deps = [
        "libc6 (>= 2.34)", "libgcc-s1", "libgtk-3-0", "libglib2.0-0", "libdbus-1-3",
        "libgdk-pixbuf-2.0-0", "libcairo2", "libsoup-3.0-0", "libjavascriptcoregtk-4.1-0",
        "ca-certificates", "xdg-utils", *CONFIG["bundle"]["linux"]["deb"]["depends"],
    ]
    installed_kib = sum((len(b) + 1023) // 1024 for b in files.values())
    control = (
        f"Package: {NAME}\nVersion: {VERSION}\nArchitecture: amd64\n"
        f"Maintainer: {maintainer}\nSection: net\nPriority: optional\n"
        f"Installed-Size: {installed_kib}\nDepends: {', '.join(deps)}\n"
        "Description: Independent desktop client for self-hosted Haven\n"
        " Manage multiple connections and use server-provided chat, calls and plugins.\n"
    )
    dest.mkdir(parents=True, exist_ok=True)
    output = dest / f"Haven-Client-{VERSION}-Linux-amd64.deb"
    checks = []
    for name, content in sorted(files.items()):
        # dpkg's installed-files integrity metadata uses the md5sums format.
        digest = hashlib.md5(content, usedforsecurity=False).hexdigest()
        checks.append(f"{digest}  {name}\n")
    write_deb(output, {"control": control.encode(), "md5sums": "".join(checks).encode()}, files)
    print(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", type=Path, help="Cargo target directory")
    parser.add_argument("destination", type=Path, help="Output directory")
    parser.add_argument("--maintainer", default=CONFIG["bundle"]["publisher"])
    args = parser.parse_args()
    package(args.target / "x86_64-unknown-linux-gnu" / "release", args.destination, args.maintainer)
