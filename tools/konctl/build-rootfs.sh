#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 KontikiOS contributors
#
# KontikiOS Debian 13 (trixie) ARM64 rootfs image builder.
#
# Produces a reproducible rootfs.tar (GNU tar, sorted names, epoch mtime,
# uid/gid 0), a reproducible rootfs.manifest (sorted package list and
# per-file size/SHA-256), and an install-manifest.txt that the konctl
# transactional installer consumes (see src/install.rs).
#
# No proprietary firmware blobs: any regular file below a `firmware`
# directory, and any package whose name contains "firmware", aborts the
# build. Debian's linux-firmware package is therefore never included.
#
# Modes:
#   --from-dir <dir>   package an existing rootfs directory (offline)
#   --mmdebstrap       build a fresh trixie/arm64 rootfs with mmdebstrap
#                      (fails closed if mmdebstrap is not installed)
set -euo pipefail

fail() { echo "build-rootfs: error: $*" >&2; exit 1; }

OUT=""
FROM_DIR=""
MODE=""
TX_ID=""
TARGET_SLOT="B"
KERNEL_VERSION="6.12.0"
MIN_FREE_BYTES="268435456"
SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-0}"
PACKAGES="systemd,dbus,openssh-server,ca-certificates,python3-minimal"
SUITE="trixie"
ARCH="arm64"

while [ $# -gt 0 ]; do
  case "$1" in
    --out) OUT="$2"; shift 2 ;;
    --from-dir) FROM_DIR="$2"; MODE="from-dir"; shift 2 ;;
    --mmdebstrap) MODE="mmdebstrap"; shift ;;
    --transaction-id) TX_ID="$2"; shift 2 ;;
    --target-slot) TARGET_SLOT="$2"; shift 2 ;;
    --kernel-version) KERNEL_VERSION="$2"; shift 2 ;;
    --min-free-bytes) MIN_FREE_BYTES="$2"; shift 2 ;;
    --source-date-epoch) SOURCE_DATE_EPOCH="$2"; shift 2 ;;
    --packages) PACKAGES="$2"; shift 2 ;;
    --suite) SUITE="$2"; shift 2 ;;
    --arch) ARCH="$2"; shift 2 ;;
    -h|--help)
      sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'
      exit 0 ;;
    *) fail "unknown argument '$1' (see --help)" ;;
  esac
done

[ -n "$OUT" ] || fail "--out <dir> is required"
[ -n "$MODE" ] || fail "one of --from-dir <dir> or --mmdebstrap is required"
[ -n "$TX_ID" ] || fail "--transaction-id <n> is required"
case "$TX_ID" in *[!0-9]*|'') fail "--transaction-id must be an unsigned integer" ;; esac
case "$SOURCE_DATE_EPOCH" in *[!0-9]*|'') fail "--source-date-epoch must be an unsigned integer" ;; esac
case "$MIN_FREE_BYTES" in *[!0-9]*|'') fail "--min-free-bytes must be an unsigned integer" ;; esac
case "$TARGET_SLOT" in A|B) ;; *) fail "--target-slot must be A or B" ;; esac
[ "$ARCH" = "arm64" ] || fail "only --arch arm64 is supported (KontikiOS targets Kon-Tiki 2 ARM64)"
[ "$SUITE" = "trixie" ] || fail "only --suite trixie (Debian 13) is supported"
case ",$PACKAGES," in *firmware*) fail "firmware packages are never included in the KontikiOS rootfs" ;; esac
case "$OUT" in /dev*|*mmcblk*) fail "refusing block-device-like --out path '$OUT'" ;; esac

WORK_TMP=""
cleanup() { if [ -n "$WORK_TMP" ]; then rm -rf "$WORK_TMP"; fi; }
trap cleanup EXIT

ROOTFS=""
if [ "$MODE" = "from-dir" ]; then
  [ -d "$FROM_DIR" ] || fail "--from-dir '$FROM_DIR' is not a directory"
  ROOTFS="$FROM_DIR"
else
  command -v mmdebstrap >/dev/null 2>&1 \
    || fail "mmdebstrap not found; install it (Debian: apt install mmdebstrap) or use --from-dir"
  WORK_TMP="$(mktemp -d)"
  ROOTFS="$WORK_TMP/rootfs"
  MM_MODE="root"
  [ "$(id -u)" -ne 0 ] && MM_MODE="fakeroot"
  echo "build-rootfs: mmdebstrap --arch=$ARCH $SUITE (packages: $PACKAGES)"
  mmdebstrap --arch="$ARCH" --mode="$MM_MODE" --variant=minbase \
    --include="$PACKAGES" "$SUITE" "$ROOTFS"
fi

# --- rootfs sanity gates (fail closed) -------------------------------------
[ -f "$ROOTFS/etc/os-release" ] || fail "rootfs has no /etc/os-release (not a Debian rootfs?)"
{ [ -e "$ROOTFS/sbin/init" ] || [ -L "$ROOTFS/sbin/init" ] || [ -e "$ROOTFS/usr/lib/systemd/systemd" ]; } \
  || fail "rootfs has no /sbin/init or systemd binary"
case "$(cd "$ROOTFS" && pwd)" in
  "$OUT"|"$OUT"/*) fail "--out must not be inside the rootfs directory" ;;
esac

SPECIAL="$(find "$ROOTFS" ! \( -type f -o -type d -o -type l \) -print | head -5)"
[ -z "$SPECIAL" ] || fail "rootfs contains special files (devices/fifos/sockets): $SPECIAL"

FW="$(find "$ROOTFS" \( -type f -o -type l \) -path '*/firmware/*' | head -5)"
[ -z "$FW" ] || fail "firmware files or links must not ship in the KontikiOS rootfs: $FW"
# The line-based manifest cannot represent tab or newline filenames; reject
# both (NUL-delimited find output, so the check itself is unambiguous).
if find "$ROOTFS" \( -type f -o -type d -o -type l \) -print0 | grep -qzP '\t'; then
  fail "rootfs contains a filename with a tab (unsupported)"
fi
if find "$ROOTFS" \( -type f -o -type d -o -type l \) -print0 | grep -qzP '\n'; then
  fail "rootfs contains a filename with a newline (unsupported)"
fi

mkdir -p "$OUT"
case "$(cd "$OUT" && pwd -P)" in
  /dev*|*mmcblk*) fail "refusing block-device-like --out path '$OUT' (resolved)" ;;
esac
IMAGE="$OUT/rootfs.tar"
IMAGE_REL="rootfs.tar"

# --- reproducible archive ---------------------------------------------------
# Sorted entries, fixed epoch mtime, uid/gid 0: same input tree (regardless
# of file mtimes/inode order) yields a byte-identical tar.
tar --sort=name --format=gnu --mtime="@$SOURCE_DATE_EPOCH" \
    --owner=0 --group=0 --numeric-owner \
    -cf "$IMAGE" -C "$ROOTFS" .

IMAGE_BYTES="$(stat -c %s "$IMAGE")"
IMAGE_SHA256="$(sha256sum "$IMAGE" | awk '{print $1}')"

# --- reproducible rootfs manifest ------------------------------------------
# Header keys in fixed order (values only; the epoch is an input, not a
# wall-clock timestamp), packages sorted, then per-file path/size/sha256
# sorted by path. No absolute paths anywhere.
ROOTFS_MANIFEST="$OUT/rootfs.manifest"
{
  echo "format=kontikios-rootfs-manifest-v1"
  echo "arch=$ARCH"
  echo "suite=$SUITE"
  echo "source_date_epoch=$SOURCE_DATE_EPOCH"
  echo "kernel_version=$KERNEL_VERSION"
  echo "image_file=$IMAGE_REL"
  echo "image_bytes=$IMAGE_BYTES"
  echo "image_sha256=$IMAGE_SHA256"
  if [ -f "$ROOTFS/var/lib/dpkg/status" ]; then
    awk '/^Package: /{print $2}' "$ROOTFS/var/lib/dpkg/status" | LC_ALL=C sort -u | sed 's/^/package=/'
  else
    echo "package=unknown-offline-dir"
  fi
  echo "files:"
  ( cd "$ROOTFS" && find . -type f -printf '%P\t%s\n' | LC_ALL=C sort ) | \
  while IFS="$(printf '\t')" read -r rel size; do
    sha="$(cd "$ROOTFS" && sha256sum -- "$rel" | awk '{print $1}')"
    printf '%s\t%s\t%s\n' "$rel" "$size" "$sha"
  done
} > "$ROOTFS_MANIFEST"

# --- install manifest for the konctl transactional installer ----------------
# Geometry values are the verified Kon-Tiki 2 reference (see gpt.rs);
# the planner rejects the manifest if they ever drift from the GPT.
INSTALL_MANIFEST="$OUT/install-manifest.txt"
{
  echo "format_version=1"
  echo "transaction_id=$TX_ID"
  echo "device=Kon_Tiki2"
  echo "dt_compatible=onyx,kontiki2"
  echo "emmc_name=DX68MB"
  echo "emmc_manfid=0x15"
  echo "sector_size=512"
  echo "total_sectors=61071360"
  echo "partition_count=48"
  echo "target_partition=userdata"
  echo "target_start_lba=10682368"
  echo "target_sectors=50388959"
  echo "target_slot=$TARGET_SLOT"
  echo "image_rel_path=$IMAGE_REL"
  echo "image_sha256=$IMAGE_SHA256"
  echo "image_bytes=$IMAGE_BYTES"
  echo "kernel_min=6.12"
  echo "kernel_version=$KERNEL_VERSION"
  echo "min_free_bytes=$MIN_FREE_BYTES"
  echo "backup_required=true"
  echo "backup_manifest_name=manifest.tsv"
} > "$INSTALL_MANIFEST"

echo "build-rootfs: wrote $IMAGE ($IMAGE_BYTES B, sha256=$IMAGE_SHA256)"
echo "build-rootfs: wrote $ROOTFS_MANIFEST"
echo "build-rootfs: wrote $INSTALL_MANIFEST"
echo "build-rootfs: next: konctl verify-manifest --manifest $INSTALL_MANIFEST"
