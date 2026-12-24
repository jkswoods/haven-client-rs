"""Pin the native sherpa-onnx libraries used by Cargo on developer machines and release runners."""
import hashlib
import os
from pathlib import Path
import platform
import subprocess
import tempfile

VERSION = "2.0.4"
ARCHIVES = {
    ("Linux", "x86_64"): ("linux-x64-static", "26b2dcc7d07885bf3d0662c656bd6f8bdd24f83dad024fead68b1571aba052ed"),
    ("Darwin", "arm64"): ("osx-arm64-static", "9ad41dac6b0dec78a6750a494eb596c9eadce91e0f232bfe1b361b1ced7cd25e"),
    ("Darwin", "x86_64"): ("osx-x64-static", "70a47de34c8a1708d80720940b3f197fefef690fd6837e1cbb1772527041a9a2"),
    ("Windows", "amd64"): ("win-x64-static-MT-Release", "e20324f24f74efd6977b7b17bd21f0304e019c49f57f03fc81b40302c29a2be3"),
}


def verified(path, expected):
    if path.is_symlink() or not path.is_file():
        return False
    with path.open("rb") as archive:
        return hashlib.file_digest(archive, "sha256").hexdigest() == expected


def main():
    host = (platform.system(), platform.machine().lower())
    if host not in ARCHIVES:
        raise SystemExit(f"No pinned speech archive for {host}. See CONTRIBUTING.md.")
    kind, expected = ARCHIVES[host]
    name = f"sherpa-onnx-v{VERSION}-{kind}-lib.tar.bz2"
    url = f"https://github.com/k2-fsa/sherpa-onnx/releases/download/v{VERSION}/{name}"
    default = Path(os.environ.get("RUNNER_TEMP", os.environ.get("CARGO_TARGET_DIR", "target")))
    directory = Path(os.environ.get("SHERPA_ONNX_ARCHIVE_DIR", default / "speech-libs")).resolve()
    directory.mkdir(parents=True, exist_ok=True)
    archive = directory / name
    if not verified(archive, expected):
        with tempfile.TemporaryDirectory(dir=directory) as staging:
            pending = Path(staging) / name
            subprocess.run(["curl", "--fail", "--location", "--retry", "4", "--proto", "=https",
                            "--silent", "--show-error", "--output", str(pending), url], check=True)
            if not verified(pending, expected):
                raise SystemExit(f"Unexpected SHA-256 for {name}")
            pending.replace(archive)
    setting = f"SHERPA_ONNX_ARCHIVE_DIR={directory}"
    print(f"Verified {name}")
    if "GITHUB_ENV" in os.environ:
        with open(os.environ["GITHUB_ENV"], "a", encoding="utf-8") as env:
            print(setting, file=env)
    else:
        print(setting)


if __name__ == "__main__":
    main()
