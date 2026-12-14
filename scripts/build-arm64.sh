#!/bin/sh
# Builds the KontikiOS userspace stack for Debian 13 ARM64 (aarch64).
# Static musl binaries include web simulator + headless modes; the desktop
# minifb window is host-only and disabled for this target.
set -eu
cd "$(dirname "$0")/.."
target="${KON_ARM64_TARGET:-aarch64-unknown-linux-musl}"
if command -v rustup >/dev/null 2>&1; then
    rustup target add "$target" >/dev/null 2>&1 || true
fi
cargo build --workspace --target "$target" --no-default-features "$@"
