"""Pin the native sherpa-onnx libraries used by Cargo on release runners."""
import hashlib
import os
from pathlib import Path
import platform
import subprocess

VERSION = "2.0.4"
ARCHIVES = {
    ("Linux", "x86_64"): ("linux-x64-static", "26b2dcc7d07885bf3d0662c656bd6f8bdd24f83dad024fead68b1571aba052ed"),
    ("Darwin", "arm64"): ("osx-arm64-static", "9ad41dac6b0dec78a6750a494eb596c9eadce91e0f232bfe1b361b1ced7cd25e"),
    ("Darwin", "x86_64"): ("osx-x64-static", "70a47de34c8a1708d80720940b3f197fefef690fd6837e1cbb1772527041a9a2"),
    ("Windows", "amd64"): ("win-x64-static-MT-Release", "e20324f24f74efd6977b7b17bd21f0304e019c49f57f03fc81b40302c29a2be3"),
}


def main():
    kind, expected = ARCHIVES[platform.system(), platform.machine().lower()]
    name = f"sherpa-onnx-v{VERSION}-{kind}-lib.tar.bz2"
    url = f"https://github.com/k2-fsa/sherpa-onnx/releases/download/v{VERSION}/{name}"
    directory = Path(os.environ.get("RUNNER_TEMP", "target")).resolve() / "speech-libs"
    directory.mkdir(parents=True, exist_ok=True)
    archive = directory / name
    pending = directory / f"{name}.part"
    subprocess.run(["curl", "--fail", "--location", "--retry", "4", "--proto", "=https",
                    "--silent", "--show-error", "--output", str(pending), url], check=True)
    digest = hashlib.sha256()
    with pending.open("rb") as downloaded:
        for chunk in iter(lambda: downloaded.read(1024 * 1024), b""):
            digest.update(chunk)
    if digest.hexdigest() != expected:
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
