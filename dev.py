"""Local checks and fictional UI previews. Run with Python 3.11+ from the checkout."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

if sys.version_info < (3, 11):
    sys.exit("Use Python 3.11 or newer. See CONTRIBUTING.md.")

from tools.fixtures.loopback import SUITES

ROOT = Path(__file__).resolve().parent
PREVIEWS = ("dialogs", "call-health", "whats-new", "community")


def run(*args):
    print("+", *args, flush=True)
    subprocess.run(args, check=True)


def setup():
    import tomllib

    tools = ("git", "cmake", "curl", "rustc", "cargo")
    missing = [tool for tool in tools if not shutil.which(tool)]
    if missing:
        sys.exit(f"Missing {', '.join(missing)}. See CONTRIBUTING.md for native prerequisites.")
    pinned = tomllib.loads(Path("rust-toolchain.toml").read_text())["toolchain"]["channel"]
    installed = subprocess.check_output(["rustc", "-V"], text=True).split()[1]
    if installed != pinned:
        sys.exit(f"Expected Rust {pinned}, found {installed}. Check rustup overrides.")
    run("cargo", "fmt", "--version")
    run("cargo", "clippy", "--version")
    os.environ.setdefault("CMAKE_POLICY_VERSION_MINIMUM", "3.5")
    if sys.platform == "win32":
        os.environ.setdefault("CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS",
                              "-C target-feature=+crt-static")
    directory = Path(os.environ.get("RUNNER_TEMP", os.environ.get("CARGO_TARGET_DIR", "target")))
    os.environ.setdefault("SHERPA_ONNX_ARCHIVE_DIR", str((directory / "speech-libs").resolve()))
    run(sys.executable, "-B", "packaging/speech-libs.py")


def focused(pattern):
    if not pattern.strip() or pattern.startswith("-"):
        sys.exit("Supply a nonempty test name or module, such as call_ui::health::")
    # Cargo exits successfully even if no test matched, or all matches were ignored.
    args = ["cargo", "test", "--locked", pattern]
    result = subprocess.run(args, stdout=subprocess.PIPE, text=True, encoding="utf-8")
    print(result.stdout, end="")
    result.check_returncode()
    if not re.search(r"^test result: ok\. [1-9]\d* passed", result.stdout, re.M):
        sys.exit(f"No tests ran for {pattern!r}. Check the filter or the integration test guide.")


def preview(group):
    target = Path(os.environ.get("CARGO_TARGET_DIR", "target"))
    for example in PREVIEWS if group == "all" else (group,):
        source = Path("examples", example)
        cases = json.loads((source / "examples.json").read_text(encoding="utf-8"))
        names = {case["name"] for case in cases}
        if not cases or len(names) != len(cases) or not all(re.fullmatch(r"[\w-]+", n) for n in names):
            sys.exit(f"Expected unique, nonempty example names in {source}")
        for size in (("desktop",) if example == "call-health" else ("desktop", "compact")):
            output = target / "previews" / example / size
            args = ["cargo", "run", "--locked", "--features", "preview-examples", "--",
                    "--preview-examples", source, output]
            if size == "compact":
                args.append("--compact")
            # Only count images produced by this run.
            for name in names:
                (output / f"{name}.png").unlink(missing_ok=True)
            run(*args)
            for name in names:
                with (output / f"{name}.png").open("rb") as png:
                    if png.read(8) != b"\x89PNG\r\n\x1a\n":
                        sys.exit(f"Invalid PNG for {name} in {output}")
            print(f"Verified {len(names)} images in {output}")


def main():
    os.chdir(ROOT)
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("setup", help="check tools and prepare the speech library")
    commands.add_parser("docs", help="check local documentation links and whitespace")
    commands.add_parser("check", help="run the local checks, Clippy and regular Rust tests")
    commands.add_parser("test", help="run a focused Rust test").add_argument("filter")
    commands.add_parser("preview", help="render offline examples on a display").add_argument(
        "group", choices=(*PREVIEWS, "all"), nargs="?", default="dialogs")
    fixture = commands.add_parser("fixture", help="test a disposable standalone checkout of Haven 4.33.0")
    fixture.add_argument("directory", type=Path)
    fixture.add_argument("suite", choices=(*SUITES, "all"),
                         nargs="?", default="all")
    commands.add_parser("release-check", help="verify release metadata without signing or publishing")
    args = parser.parse_args()
    if args.command in ("docs", "check"):
        run(sys.executable, "-B", "tools/check_docs.py")
        run("git", "diff", "--check")
        run("git", "diff", "--cached", "--check")
    if args.command in ("release-check", "check"):
        run(sys.executable, "-B", "tools/release.py", "metadata")
    if args.command == "check":
        run(sys.executable, "-B", "-m", "unittest", "discover", "-s", "tests", "-p", "test_*.py")
    if args.command in ("setup", "check", "test", "preview", "fixture"):
        setup()
    if args.command == "test":
        focused(args.filter)
    elif args.command == "preview":
        preview(args.group)
    elif args.command == "fixture":
        run(sys.executable, "-B", "tools/fixtures/loopback.py", args.directory, args.suite)
    elif args.command == "check":
        run("cargo", "fmt", "--check")
        run("cargo", "clippy", "--locked", "--all-targets", "--all-features", "--", "-D", "warnings")
        run("cargo", "test", "--locked")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
    except OSError as error:
        sys.exit(str(error))
