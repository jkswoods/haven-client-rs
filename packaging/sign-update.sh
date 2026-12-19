#!/usr/bin/env bash
# Run after every build artifact is present. Only this isolated step receives
# the repository signing secret. The private key never goes into dist.
set -euo pipefail
: "${HAVEN_RELEASE_SIGNING_KEY:?Update signing key not configured}"
: "${GITHUB_REF_NAME:?Missing tag}"
[[ "$GITHUB_REF_NAME" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[A-Za-z0-9.-]+)?$ ]]
umask 077
key="$(mktemp "${RUNNER_TEMP:-/tmp}/haven-sign.XXXXXXXX")"
trap 'rm -f "$key"' EXIT
printf '%s\n' "$HAVEN_RELEASE_SIGNING_KEY" > "$key"
unset HAVEN_RELEASE_SIGNING_KEY
python3 - <<'PY'
import hashlib, json, os, pathlib
root = pathlib.Path('dist')
assets = []
expected = ['Haven-Native-macOS-%s.%s' % (cpu, kind)
            for cpu in ['arm64', 'x86_64'] for kind in ['zip', 'dmg']]
expected += ['Haven-Native-Windows-x64.exe', 'Haven-Native-Windows-x64-Setup.exe',
             'Haven-Native-Linux-x86_64.tar.gz',
             'Haven-Native-Linux-x86_64.deb']
if sorted(p.name for p in root.glob('Haven-*')) != sorted(expected):
    raise SystemExit('The set of platform files is incomplete or unexpected')
for name in sorted(expected):
    path = root / name
    if not path.is_file() or path.is_symlink() or not 0 < path.stat().st_size <= 192*1024**2:
        raise SystemExit('Invalid platform artifact')
    with path.open('rb') as f:
        digest = hashlib.file_digest(f, 'sha256').hexdigest()
    assets.append(dict(name=name, size=path.stat().st_size, sha256=digest))
manifest = dict(schema=1, version=os.environ['GITHUB_REF_NAME'][1:], assets=assets)
(root/'updates.json').write_text(json.dumps(manifest, indent=2) + '\n', encoding='utf-8')
PY
openssl pkeyutl -sign -rawin -inkey "$key" -in dist/updates.json -out dist/updates.json.sig
openssl pkeyutl -verify -rawin -pubin -keyform DER -inkey assets/update-public.der \
    -in dist/updates.json -sigfile dist/updates.json.sig
