#!/bin/sh
# Builds the KontikiOS userspace stack for Debian 13 ARM64 (aarch64).
# Static musl binaries include web simulator + headless modes; the desktop
# minifb window is host-only and disabled for this target.
#
# Extra args are forwarded to cargo: pass --release for device artifacts
# (~3 MB unstripped vs ~14 MB for the default debug profile; strip with
# llvm-strip afterwards if desired). The reproducibility check
# (scripts/check-arm64-repro.sh) intentionally uses the default profile.
set -eu
cd "$(dirname "$0")/.."
target="${KON_ARM64_TARGET:-aarch64-unknown-linux-musl}"
if command -v rustup >/dev/null 2>&1; then
    rustup target add "$target" >/dev/null 2>&1 || true
fi
# Fails early (and offline-friendly) when the host rustc lacks the target's std, e.g. a
# distro rustc earlier in PATH than ~/.cargo/bin; rebuilding c6fd69b with the rustup 1.100.1
# toolchain is bit-identical to the shipped binaries.
rustc --print target-libdir --target "$target" >/dev/null 2>&1 &&
    ls "$(rustc --print target-libdir --target "$target")"/libcore-* >/dev/null 2>&1 || {
    echo "error: no std for $target in $(command -v rustc); put the rustup toolchain first in PATH" >&2
    exit 1
}
cargo build --workspace --target "$target" --no-default-features "$@"
