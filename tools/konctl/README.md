# `konctl` — Offline Verification & Safety Prototype

> [!WARNING]
> This is an **offline validation prototype** (`cargo test` / dry-run CLI only).
> It does **not** open `/dev/mmcblk*`, invoke `adb`/`fastboot`/`edl`, or write to
> any physical storage device. The transactional installer (`install.rs`)
> writes only to regular files below an explicit `--target` directory.

## Implemented Modules

- `digest`: Pure-Rust FIPS 180-4 SHA-256 and IEEE 802.3 CRC32.
- `device`: Kon-Tiki 2 (`Kon_Tiki2`, SDM636, `DX68MB`) identity & hardware compatibility checks.
- `gpt`: Binary Protective MBR + GPT header/entry parser, CRC32 verification, and 48-partition Kon-Tiki 2 layout validator.
- `allowlist`: Fail-closed LUN/LBA write allowlist (`UserDataArea` only, protected partition & GPT boundary rejection, overflow guards).
- `backup`: Off-host EDL backup manifest & SHA-256 verification (excluding non-clonable `RPMB`).
- `image`: OS/boot image integrity & quota verification.
- `preflight`: RAM-only preflight gate (`ro_guard`, `mmcblk0/ro`, RAM root, verified stock Android return).
- `state`: Double-buffered A/B slot state machine (`try_count` exhaustion fallback, `health_confirm`, manual rollback).
- `install`: Transactional installer — install manifest (device identity, GPT geometry, image/kernel hashes, min free space, backup requirement, transaction id), dry-run planner reusing all of the above, fault-injectable executor over regular-file backends (`FileBackend`, capacity-limited `FakeBackend`), CRC32 transaction journal, interrupted-install recovery. No block-device backend exists.

## Usage

`konctl` is a member of the root Cargo workspace (single lockfile at the
repository root), so run it with `-p konctl` from the repository root:

```sh
cargo test -p konctl
cargo run -p konctl -- --help
cargo run -p konctl -- restore-plan --phase phase1
```

## Transactional installer (offline, regular files only)

```sh
# Validate an install manifest against the reference (or supplied) GPT:
cargo run -p konctl -- verify-manifest --manifest install-manifest.txt \
    [--gpt-main gpt_main.bin --gpt-backup gpt_backup.bin]

# Dry-run plan (no writes). --free-bytes is the target filesystem's free
# space (e.g. from `df`); omit it only to preview without the space check.
cargo run -p konctl -- plan-install --manifest install-manifest.txt --image rootfs.tar \
    --free-bytes 100000000 --backup-manifest manifest.tsv

# Execute against a plain directory (temp image -> fsync -> SHA-256
# readback -> atomic rename -> staged pending A/B state):
cargo run -p konctl -- install-file --manifest install-manifest.txt --image rootfs.tar \
    --target ./slotdir --free-bytes 100000000 --backup-manifest manifest.tsv

# Simulate initramfs boot decisions / confirmation / rollback / recovery:
cargo run -p konctl -- install-boot-once --target ./slotdir   # decrements try_count, falls back when exhausted
cargo run -p konctl -- install-confirm   --target ./slotdir   # mark pending slot healthy
cargo run -p konctl -- install-rollback  --target ./slotdir   # manual return to fallback slot
cargo run -p konctl -- install-recover   --target ./slotdir   # clean temp files, report persisted phase

# Fault injection (power-loss simulation at each transaction stage):
cargo run -p konctl -- install-file ... --fault during-image-write|corrupt-after-write|before-rename|before-state-write|after-state-staged
```

Rules enforced by the planner/executor: target must be `userdata` (stock
`boot`/`system`/`vendor`/`recovery`/`cache`/`misc` and both GPTs are never
written), device identity and GPT geometry must match the Kon-Tiki 2
reference, the off-host backup manifest must be complete when the manifest
requires it, `image_bytes + min_free_bytes` must fit the supplied free
space, and all byte/LBA arithmetic is checked. `--target` paths containing
`/dev` or `mmcblk` are refused; the resolved target root is re-checked
after canonicalization, and symlinks inside the target directory are
refused for writes/reads (only rename-onto/remove of the link itself is
allowed) — see `docs/architecture/userspace-integration.md` §4.

A reproducible Debian 13 ARM64 rootfs image + install manifest are produced
by [`build-rootfs.sh`](build-rootfs.sh) (see its `--help`). Permanent
installation on hardware is **not** implemented or authorized; see
`docs/storage/INSTALLATION_ARCHITECTURE.md` and `docs/storage/RECOVERY_PLAN.md`.
