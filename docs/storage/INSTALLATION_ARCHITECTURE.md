# KontikiOS — Installation Architecture & Transactional RootFS

> [!IMPORTANT]
> **Verification boundary:** The installer described here is an **offline
> prototype** (`VERIFIED_OFFLINE`: `cargo test` green, CLI exercised against
> regular files only). It does **not** open `/dev/mmcblk*`, invoke
> `adb`/`fastboot`/`edl`, or write to any physical device. **Permanent
> installation is not ready and not authorized** — see the gates in
> [`RECOVERY_PLAN.md`](RECOVERY_PLAN.md). This document implements the
> transactional layer designed in [`INSTALLATION_DESIGN.md`](INSTALLATION_DESIGN.md)
> (which remains the design spec) and the Phase-1 layout recommended in
> [`ROOTFS_ARCHITECTURE.md`](ROOTFS_ARCHITECTURE.md).

---

## 1. Reuse Map (no second installer)

The transactional installer (`tools/konctl/src/install.rs`) is built on the
existing `storage-architecture` `konctl` modules — nothing was reimplemented:

| Existing module | Reuse in the installer |
|---|---|
| `device.rs` (`verify_device_identity`, `verify_hardware_compatibility`) | Manifest-declared identity is checked with the same verifier (DT compatible, MSM/board ID, Samsung manfid `0x15`, eMMC `DX68MB`, sector count). |
| `gpt.rs` (`parse_gpt`, `verify_kontiki2_layout`, reference GPT) | Planner validates the 48-partition layout and the exact `userdata` geometry before any plan is issued. |
| `allowlist.rs` (`check_write_allowlist`, `PROTECTED_PARTITIONS`) | The image span is proven to lie strictly inside `userdata` via `Phase1UserdataOnly`; protected partitions and both GPTs are denied as before. |
| `backup.rs` (`verify_backup_completeness`, `ensure_off_host_path`) | `backup_required=true` manifests demand a complete off-host backup manifest (RPMB excluded, as before). |
| `image.rs` (`verify_image_file`) | Source image size + SHA-256 are verified at plan time and enforced against the partition quota. |
| `digest.rs` (SHA-256, CRC32) | Image readback hashing; journal/state integrity. |
| `state.rs` (`SlotState`) | Double-buffered A/B state (`seq`/`active`/`fallback`/`try_count`/`healthy` + CRC32), stage/boot/confirm/rollback transitions. |

## 2. Install Manifest (`kontikios-install-manifest-v1`)

Line-based `key=value` text (same strictness conventions as `SlotState` and
the backup TSV: duplicate/unknown/missing keys and empty values are
rejected). One manifest describes exactly one transaction:

| Key | Meaning |
|---|---|
| `format_version` | Must be `1`. |
| `transaction_id` | Monotonic operator-assigned u64; names temp files and journal records. |
| `device`, `dt_compatible`, `emmc_name`, `emmc_manfid` | Expected device identity (`Kon_Tiki2`, `onyx,kontiki2`, `DX68MB`, `0x15`). Any deviation = wrong device, refused. |
| `sector_size`, `total_sectors`, `partition_count` | Expected geometry: `512`, `61071360`, `48`. |
| `target_partition`, `target_start_lba`, `target_sectors` | Must be **`userdata` only** (`10682368` + `50388959`) and must match the GPT exactly. Any other target (boot/system/vendor/recovery/cache/misc/GPT) is refused — see §5. |
| `target_slot` | `A` or `B` — the *inactive* slot to write. |
| `image_rel_path`, `image_sha256`, `image_bytes` | Source artifact: safe relative path (traversal/absolute rejected), expected SHA-256 and size. |
| `kernel_min`, `kernel_version` | Compatibility pair, e.g. `6.12` floor vs. bundled `6.12.0`. Bundled < min, or < `6.12`, is refused. |
| `min_free_bytes` | Minimum free space that must remain *in addition* to the image (checked arithmetic). |
| `backup_required`, `backup_manifest_name` | Whether a complete off-host backup must be presented, and its manifest file name. |

`build-rootfs.sh` emits this manifest for every built image (§6), so the
builder and installer share one format.

## 3. Dry-Run Planner (`plan_install` / `konctl plan-install`)

Pure validation — the planner performs **no writes**. Gates, in order:

1. Manifest vs. reference/supplied GPT: identity, geometry, kernel
   compatibility (`device.rs` verifiers).
2. Backup: completeness of the required off-host artifact set (+ off-host
   path guard) when `backup_required=true`.
3. Space: `image_bytes + min_free_bytes` (checked) must fit the free bytes
   supplied by the caller; image must fit the `userdata` partition itself.
4. Allowlist proof: the equivalent raw span (`ceil(image_bytes/512)`
   sectors from `userdata`'s first LBA) must pass
   `check_write_allowlist(Phase1UserdataOnly)`.
5. Source image: size and SHA-256 verified against the manifest
   (`verify_image_file`) when an image path is supplied.

The plan prints the transaction id, slot, target LBA span, image hash/size
and the seven execution steps. `--free-bytes` may be omitted for a preview;
the plan then carries an explicit `WARNING: free-space check skipped`.

## 4. Transaction Executor, A/B State Machine, Recovery

`run_install` executes over a `TargetBackend` trait — **only regular-file
backends exist** (§5). Stages, each journaled (double-buffered CRC32
`journal_a.bin`/`journal_b.bin`, monotonic `seq`):

```
planned → writing_image → image_verified → renamed → state_staged
                                                    ├→ booted (try_count decremented)
                                                    ├→ confirmed (healthy)
                                                    └→ rolled_back (try_count exhausted / manual)
```

1. **Write** the image to `slot_<x>.img.tmp.<txid>` in the target
   directory, `fsync` the file. Active slot untouched.
2. **Verify** by reading the temp file back and comparing SHA-256. On
   mismatch: temp removed, journal `failed`, active slot unchanged.
3. **Rename** temp → `slot_<x>.img` (same directory), `fsync` file +
   directory.
4. **Stage** the A/B state: `SlotState::stage_update` (`active=<new>`,
   `fallback=<old>`, `try_count=3`, `healthy=false`) written atomically
   (temp + rename + dir fsync) to the double-buffer file selected by
   `seq` parity — the sibling copy still holds the previous healthy state,
   so a torn write or power loss mid-stage selects the older valid copy.
5. **Boot decisions** (`boot_once`, the operation a Stage-1 initramfs will
   perform): pending slot boots while `try_count > 0` (each attempt
   decrements and persists atomically); at `try_count == 0` unconfirmed,
   the boot path automatically returns to the fallback slot
   (`healthy=true`) and journals `rolled_back`.
6. **Confirm**: `confirm_boot` (`health-confirm`) marks the pending slot
   healthy (`try_count=0`, `fallback=active`) after userspace is up.
   `manual_rollback` returns to the fallback slot on demand.
7. **Recovery** (`recover`): removes leftover `*.img.tmp.*`/`*.bin.tmp`
   files and reports the persisted phase (`fresh` /
   `interrupted_before_commit` / `pending_boot` / `healthy_confirmed`)
   plus the active slot. Recovery never auto-confirms or boots a pending
   slot; before commit it proves the previous healthy slot is still the
   selected one.

Invariants asserted by tests after a fault at **every** stage: a valid
`SlotState` is always selectable; the previously healthy slot image is
byte-identical; an un-staged install never changes the active slot; a
staged-but-unconfirmed update exhausts `try_count` back to the healthy
fallback.

Intentionally absent (future hardware-gated work, not stubbed silently):
a physical block-device backend, live device-identity collection (the
offline planner checks the *declared* identity against the reference),
on-device initramfs integration of `boot_once`, and cryptographic
signatures over the manifest (integrity today = SHA-256 against the
manifest; signature verification from `INSTALLATION_DESIGN.md` Stage 4 is
still **TODO**).

### Fault injection

`FaultPoint` (`during-image-write`, `corrupt-after-write`,
`before-rename`, `before-state-write`, `after-state-staged`) simulates
power loss at each stage, via `konctl install-file --fault <point>` or
the library API. `FakeBackend` additionally enforces a hard capacity so
space exhaustion is testable in memory.

## 5. Android Recovery & Stock Partition Compatibility

Phase-1 transactional installs preserve the stock system exactly, as
required by [`ROOTFS_ARCHITECTURE.md`](ROOTFS_ARCHITECTURE.md) §4:

- **Written:** only files inside `userdata`
  (`slot_a.img`/`slot_b.img`, state/journal) on a future on-device layout
  under `/kontikios/...`; in this prototype, files under an explicit host
  directory. The planner **refuses** any `target_partition != userdata`,
  even though the legacy allowlist profiles would permit `boot`/`system`.
- **Never written:** `boot`, `recovery`, `system`, `vendor`, `cache`,
  `misc` (BCB — no `boot-recovery` writes, ever), `vbmeta`, both GPTs,
  and every partition in `PROTECTED_PARTITIONS` (firmware/calibration).
- **Stock recovery** therefore still finds valid `ext4` at `system`,
  `vendor`, `cache` (`wait,check`) and can enter its menu; `misc` stays
  clean so ABL does not trap into a recovery loop.
- **Known hazard (documented, unchanged):** stock recovery "Wipe
  data/factory reset" reformats `userdata` and `cache` — it would destroy
  a Phase-1 KontikiOS installation stored in `userdata`. Operators must
  not run factory reset on a device carrying a Phase-1 install unless
  that loss is intended. Phase-2 (OS in `system`) remains a future,
  separately gated option; this installer does not implement it.
- Stock Android return path is unchanged while `boot` is untouched
  (RAM-boot via `fastboot boot`, or restore `boot`+`userdata` per
  [`RECOVERY_PLAN.md`](RECOVERY_PLAN.md)): `system`/`vendor` dm-verity
  continue to match untouched stock images.

## 6. Debian 13 ARM64 Rootfs Builder

`tools/konctl/build-rootfs.sh` produces `rootfs.tar` + `rootfs.manifest`
+ `install-manifest.txt`:

- `--from-dir <dir>` packages an existing rootfs tree fully offline
  (reproducibility-tested); `--mmdebstrap` builds a fresh
  `trixie`/ARM64 tree and **fails closed** if `mmdebstrap` is absent
  (that path is `UNVERIFIED` in the current environment).
- The tar is reproducible: sorted entries, `--mtime=@SOURCE_DATE_EPOCH`,
  uid/gid 0. Same tree with perturbed mtimes → byte-identical archive
  and manifests (asserted by `tests/builder.rs`).
- `rootfs.manifest` carries a fixed-order header (arch, suite, epoch,
  kernel version, image size/SHA-256), the sorted package list, and a
  sorted per-file `path<TAB>size<TAB>sha256` table — no host paths, no
  wall-clock timestamps.
- **No proprietary firmware:** any file under a `firmware/` directory or
  any `*firmware*` package aborts the build. Special files, missing
  `/etc/os-release`/`init`, non-ARM64/non-trixie targets and
  block-device-like output paths are likewise rejected.
- The emitted image is an opaque, hash-verified payload for the
  installer; the slot image *format* (today: tar; ro squashfs/erofs per
  the architecture docs) is a rootfs-packaging decision above this layer.

## 7. Scenario Coverage (offline tests)

| Scenario | Where |
|---|---|
| Interrupted installation / power loss at every stage | `power_loss_at_every_stage_keeps_bootable_state`, CLI `--fault` drills |
| Corrupted image / hash mismatch | planner gate + `corrupt-after-write` executor path |
| Invalid manifest (dup/unknown/missing keys, bad values) | `invalid_manifest_and_wrong_device_rejected` |
| Wrong device (product, eMMC, geometry, kernel) | same test |
| Insufficient space | `planner_space_backup_hash_and_gpt_gates` |
| Invalid GPT (layout mismatch) | same test; existing `gpt` fuzzer |
| Arithmetic overflow (bytes→sectors, free-space sums, seq) | planner gates; saturating `SlotState` seq increments |
| Path traversal / absolute paths / block-device targets | manifest + backend guards (`backend_guards_path_traversal_and_block_devices`) |
| Rollback after failed boot; manual rollback | `rollback_after_failed_boots_fake_backend`, `manual_rollback_and_recover_fresh` |
| Builder reproducibility + firmware rejection | `tests/builder.rs` |

CLI reference: [`tools/konctl/README.md`](../../tools/konctl/README.md).
Recovery runbook: [`RECOVERY_PLAN.md`](RECOVERY_PLAN.md).
