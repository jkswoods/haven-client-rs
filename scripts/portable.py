"""Build a portable archive from the x64 GNU release before bundling NSIS."""
import argparse
import json
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED

root = Path(__file__).resolve().parents[1]
version = json.loads((root / "tauri.conf.json").read_text(encoding="utf-8"))["version"]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("target", type=Path, help="Cargo target directory")
parser.add_argument("destination", type=Path, help="Output directory")
args = parser.parse_args()
directory = args.target / "x86_64-pc-windows-gnu" / "release"
folder = "Haven Client"
files = {
    "Haven Client.exe": directory / "haven-client-rs.exe",
    "WebView2Loader.dll": directory / "WebView2Loader.dll",
    "LICENSE.txt": directory / "LICENSE.txt",
}
for notice in sorted((directory / "notices").glob("*.txt")):
    files["notices/" + notice.name] = notice
if "notices/WebView2-LICENSE.txt" not in files or "notices/Rust-NOTICES.txt" not in files:
    raise SystemExit("The build is missing third-party notices.")
for name, source in files.items():
    if not source.is_file():
        raise SystemExit(f"Missing {name}. Build the x64 GNU target first.")
args.destination.mkdir(exist_ok=True, parents=True)
output = args.destination / f"Haven-Client-{version}-Windows-x64-portable.zip"
with ZipFile(output, "w", compression=ZIP_DEFLATED, compresslevel=9) as archive:
    for name, source in files.items():
        archive.write(source, f"{folder}/{name}")
    archive.writestr(f"{folder}/Read me.txt", (
        f"Haven Client {version} for Windows x64\r\n\r\n"
        "Extract the whole folder, then open Haven Client.exe. Keep WebView2Loader.dll beside it.\r\n"
        "Microsoft Edge WebView2 Runtime is required. Get it from the Microsoft site if it is missing.\r\n"
        "Use a trusted Haven address. Sign in only on your server's page.\r\n"
        "The app stores saved connections and webview data in your Windows profile.\r\n"
        "This is an unsigned build. Verify its source and checksum before running it.\r\n"
    ))
with ZipFile(output) as archive:
    if archive.testzip():
        raise SystemExit("The portable archive failed integrity verification.")
print(output)
