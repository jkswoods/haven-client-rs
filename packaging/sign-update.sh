#!/usr/bin/env bash
# Run after verifying the package inventory. Only this isolated step receives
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
openssl pkeyutl -sign -rawin -inkey "$key" -in dist/updates.json -out dist/updates.json.sig
openssl pkeyutl -verify -rawin -pubin -keyform DER -inkey assets/update-public.der \
    -in dist/updates.json -sigfile dist/updates.json.sig
