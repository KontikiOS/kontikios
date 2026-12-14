#!/bin/sh
# Offline reproducibility check: builds the ARM64 headless binaries twice in separate target dirs
# (source path remapped) and requires identical SHA-256. Prints the hashes to compare with a shipped binary.
set -eu
cd "$(dirname "$0")/.."
target="${KON_ARM64_TARGET:-aarch64-unknown-linux-musl}"
src="$(pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
for n in a b; do
    RUSTFLAGS="--remap-path-prefix=$src=/src" CARGO_TARGET_DIR="$tmp/$n" \
        sh scripts/build-arm64.sh --offline -p kon-shell -p kon-settings >/dev/null 2>&1
done
(cd "$tmp/a/$target/debug" && sha256sum kon-shell kon-settings) > "$tmp/a.sha"
(cd "$tmp/b/$target/debug" && sha256sum kon-shell kon-settings) > "$tmp/b.sha"
cmp "$tmp/a.sha" "$tmp/b.sha" && cat "$tmp/a.sha"
