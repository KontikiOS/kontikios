# KontikiOS — `konctl` Installation & Safety Architecture Design

> [!IMPORTANT]
> **Verification boundary:** `konctl` is a **design specification** paired with an **offline Rust validation prototype** (`tools/konctl/`). No active flashing or persistent eMMC writes to the physical Kon-Tiki 2 are implemented or authorized in this phase. All hardware identifiers, GPT layouts, and EDL/fastboot parameters referenced below are **`VERIFIED_DEVICE`** / **`VERIFIED_SOURCE`** from M0–M2 and [`edl-discovery`](https://github.com/KontikiOS/edl-discovery).

---

## 1. Design Goals & Fail-Closed Philosophy

`konctl` is the unified Rust CLI and verification library responsible for validating, installing, updating, rolling back, and restoring KontikiOS on the **ONYX BOOX Kon-Tiki 2** (`Kon_Tiki2`).

Every operation in `konctl` follows three non-negotiable invariants:
1. **Fail-Closed by Default:** Any missing field, hash mismatch, unexpected GPT partition, unknown hardware ID, or unverified backup immediately aborts the workflow before any write handle is opened.
2. **Zero Implicit Boot-Chain Mutation:** `konctl` never modifies `PBL`, `XBL`, `XBLBAK`, `ABL`, `recovery`, `PrimaryGPT`, `BackupGPT`, `RPMB`, `boot0`, `boot1`, `modem*`, `persist`, `onyxconfig`, `fsg`, `fsc`, `ddr`, `vbmeta`, or `keymaster`.
3. **Dry-Run & Offline Testability First:** All policy engines (device identification, compatibility checks, backup verification, manifest verification, GPT/LBA allowlist checking, and slot state transitions) operate on pure data structures and offline fixtures before touching live block devices.

---

## 2. Crate & Module Architecture (`tools/konctl/`)

```text
konctl (Rust workspace / crate)
├── cli / main.rs          Command dispatch: preflight, verify-backup, verify-image,
│                          check-allowlist, plan-install, slot-status (dry-run only)
├── device.rs              Device identity parsing & hardware compatibility matrix
├── gpt.rs                 GPT header/entry parser & LBA range invariants
├── backup.rs              Off-host EDL backup manifest & checksum/slice verifier
├── image.rs               OS image manifest, SHA-256 & signature metadata checks
├── preflight.rs           RAM-only preflight gate (dt, cmdline, ro_guard, fastboot)
├── allowlist.rs           Explicit LBA/LUN/partition write allowlist & boundary checker
└── state.rs               Double-buffered A/B slot metadata & rollback state machine
```

---

## 3. Nine-Stage Lifecycle

### Stage 1: Device Identification (`device.rs`)
`konctl` refuses to operate on generic ARM64 hosts or unknown ONYX models. It collects and cross-checks identity across up to three layers depending on execution context:
- **Linux sysfs / DT (`/proc/device-tree`):**
  - `compatible` contains `"onyx,kontiki2"` and `"qcom,sdm636"`.
  - `qcom,msm-id` = `0x159` (SDM636), `qcom,board-id` = `8 0`.
  - eMMC sysfs (`/sys/block/mmcblk0/device/`): `manfid = 0x000015` (Samsung), `name = "DX68MB"`, user-area sector count = `61,071,360` (`512` B/sector = `31,268,536,320` B), `boot0` = `4,194,304` B, `boot1` = `4,194,304` B.
- **Fastboot / Android ADB context (when orchestrated from host):**
  - ADB: `ro.product.device == "Kon_Tiki2"`, `ro.build.version.incremental == "13752"` (or explicitly allowlisted stock build).
  - Fastboot (single-process `getvar unlocked getvar product`): `unlocked == "yes"`, `product == "sdm660"` (observed ABL string on Kon-Tiki 2).
- **Sahara / EDL context:**
  - `HWID == 0x000cc0e100000000` (`MSM_ID=0x000cc0e1` SDM636, `OEM_ID=0x0000`, `MODEL_ID=0x0000`), `PK_HASH == 0x7be49b72f9e43372...`.

### Stage 2: Hardware Compatibility Checks (`device.rs` + `gpt.rs`)
Before any backup check or install plan:
1. Verify exact **48-partition GPT** matches the reference Kon-Tiki 2 partition map (`PrimaryGPT` LBA `0..33`, `BackupGPT` LBA `61071327..61071359`, exact partition names, start LBAs, and sector counts for all critical partitions `xbl`, `xblbak`, `abl`, `recovery`, `system`, `vendor`, `cache`, `vbmeta`, `onyxconfig`, `persist`, `userdata`).
2. Verify `boot0` and `boot1` are `4,194,304` B (warn/abort if unexpected non-zero boot blocks exist).
3. Verify kernel version (`>= 6.12`), active `CONFIG_MMC_RO_GUARD` / `ro_guard` state during preflight, and minimum free space on the target installation medium.
4. Check power state: refuse persistent writes if battery SoC `< 30%` (or unknown without verified external USB power), to reduce mid-write brownout risk.

### Stage 3: Backup Verification (`backup.rs`)
`konctl` **never** authorizes persistent writes unless a complete, verified off-host backup manifest exists and passes verification:
- **Required backup artifacts (matching `edl-discovery` `ARCHIVE_MANIFEST.json` / `SHA256SUMS`):**
  - `gpt_main0.bin` (`17,408` B, SHA-256 verified) and `gpt_backup0.bin` (`16,896` B, SHA-256 verified)
  - `boot.img` (`67,108,864` B) and `recovery.img` (`67,108,864` B) and `vbmeta.img` (`65,536` B)
  - `boot0.bin` (`4,194,304` B) and `boot1.bin` (`4,194,304` B)
  - Full `mmcblk0_user_area.raw` (`31,268,536,320` B) OR complete per-partition backups covering all 48 partitions (`system`, `vendor`, `cache`, `persist`, `onyxconfig`, `modem*`, `fsg`, `fsc`, `ddr`, `xbl*`, `abl`, etc.) — **excluding `RPMB`**, which is non-clonable.
- **Verification rules:**
  - Validate exact byte sizes, SHA-256 digests against the manifest, non-empty critical partitions, and optional cross-check of backup GPT headers/CRCs against live device GPT.
  - Check that backup destination is **off-host / external** (never accept a "backup" stored on the same eMMC being modified!).

### Stage 4: Image Integrity Verification (`image.rs`)
Every KontikiOS release artifact (`slot.img`, `boot.img` / stage-1 kernel+initramfs) must carry a deterministic build manifest (`kontiki-image.json` + detached cryptographic signature):
- Verify format version, target device (`"Kon_Tiki2"`), minimum kernel ABI, payload type (`squashfs`, `erofs`, or `ext4` / `android-boot-v0`), exact uncompressed/compressed byte sizes, and SHA-256 digest.
- Verify image size fits strictly inside the target partition/slot quota with required alignment and metadata headroom (e.g. `<= 67,108,864` B for `boot`, `<= slot_max_bytes` for `slot_{a,b}.img`).
- Verify cryptographic signature (Ed25519 over canonical manifest bytes) against pinned project/owner public keys before staging.

### Stage 5: RAM-Only Preflight (`preflight.rs`)
Before any persistent installation is planned or permitted, the target kernel and hardware profile must pass a **RAM-only preflight** booted via `fastboot boot`:
- Confirm the running kernel booted via RAM (`fastboot boot`, `androidboot.slot_suffix` empty, root on `initramfs`/`tmpfs` rather than target eMMC root).
- Confirm `eMMC` enumerated read-only (`mmc_core.ro_guard == Y` / `mmcblk0/ro == 1`), GPT CRC valid, all 48 partitions visible, and target partition readback matches backup expectations.
- Confirm healthy return to stock Android (or clean reboot) was verified on the current kernel build.

### Stage 6: Explicit Write Allowlist (`allowlist.rs`)
All write targets in `konctl` must pass an **explicit hardware-area + LBA allowlist** independent of partition names or mutable `/dev/block/by-name` symlinks:
1. **Hardware area check:** Allow **only** `LUN 0` (`User Data Area`). Reject `boot0` (`LUN 1`), `boot1` (`LUN 2`), `RPMB` (`LUN 3`), and general-purpose hardware partitions unconditionally.
2. **Protected LBA deny-list (hard-coded + GPT cross-checked):**
   - `LBA 0..33` (Primary GPT)
   - `LBA 61,071,327..61,071,359` (Backup GPT)
   - Every LBA belonging to protected partitions (`xbl`, `xblbak`, `tz`, `rpm`, `hyp`, `pmic`, `fsg`, `recovery`, `vendor`, `keymaster`, `cmnlib`, `cmnlib64`, `mdtpsecapp`, `mdtp`, `modem`, `dsp`, `abl`, `dip`, `devinfo`, `apdp`, `msadp`, `dpo`, `splash`, `limits`, `toolsfv`, `logfs`, `ddr`, `sec`, `bluetooth`, `fsc`, `ssd`, `modemst1`, `modemst2`, `persist`, `misc`, `keystore`, `devcfg`, `frp`, `logdump`, `sti`, `storsec`, `vbmeta`, `onyxconfig`).
3. **Explicit write allowlist profiles:**
   - **`BoundedDiag` (`rawdump` test only):** `LBA 10223616..10485759` (or locked sub-window `10354688..10354695`).
   - **`Phase1UserdataOnly` (recommended initial install):** Allow writes **only** inside `userdata` (`LBA 10682368..61071326`) — and optionally `boot` (`LBA 262144..393215`) *only* after Stage-1 boot image is proven via `fastboot boot` and `Full Device Restore` is verified!
   - **`Phase2SplitSystem` (future production):** Allow writes inside `system` (`LBA 524288..6815743`), `userdata` (`LBA 10682368..61071326`), and `boot` (`LBA 262144..393215`).
4. **Arithmetic & boundary rules:**
   - Reject `sector_count == 0`, integer overflow (`start + count` checked with `checked_add`), any partial overlap with any protected range, or unaligned writes outside the permitted partition span.

### Stage 7: Installation (`plan-install` — dry-run in offline prototype)
When authorized in a future live release:
1. Run Stages 1–6 and print the exact LBA/partition plan for explicit owner confirmation (`--confirm-plan <plan-sha256>`).
2. Format/initialize target storage (`userdata` ext4 in Phase 1) with `barrier=1,data=ordered` and directory layout (`/kontikios/slots/`, `/kontikios/boot/`, `/kontikios/persist/`).
3. Stream verified `slot_a.img` sequentially, `fsync()` file + parent directory, and read back SHA-256 from disk to verify write persistence.
4. Write double-buffered `boot/state_a.json` & `boot/state_b.json` (with `active_slot = A`, `try_count = 3`, `healthy = false` until first-boot healthcheck succeeds).
5. Keep `boot` (`LBA 262144`) untouched during early development (`fastboot boot` Stage-1); only write `boot` in M6 after `Full Device Restore` is hardware-verified.

### Stage 8: Rollback (`state.rs`)
- OTA/upgrade writes strictly to the **inactive** slot (`slot_b.img` when `A` is active), verifies SHA-256 on disk, and sets `pending_slot = B, try_count = 3, healthy = false`.
- Stage-1 initramfs decrements `try_count` before `switch_root`. If userspace fails to reach `konctl health-confirm` (or panics/watchdogs), subsequent reboots automatically fall back to `slot_a.img` (`healthy = true`) once `try_count == 0`.
- `konctl rollback` manually reverts `active_slot` back to the prior healthy slot without touching user data in `/kontikios/persist/`.

### Stage 9: Stock Android Restoration
`konctl restore-stock --plan` generates a verified restoration plan from the off-host backup manifest:
- **From Phase 1 (`userdata`-only):** Restore `boot.img` (`12,973,352` B + zero tail, or full `64 MiB` `boot` dump) if `boot` was flashed, and either restore `userdata` from backup or run `fastboot -w` / stock recovery factory reset (since `system` and `vendor` were never modified).
- **From Phase 2 (`system` + `userdata`):** Restore `boot` (`64 MiB`), `system` (`3,072 MiB`), and `userdata` (`24.03 GiB` or clean factory format), verifying SHA-256 readback and `ro.product.device=Kon_Tiki2` / `sys.boot_completed=1`.
- Note: Full multi-partition restoration (`Full Device Restore`) remains **`UNVERIFIED`** on hardware until tested in M6.

---

## 4. Implementation Status (2026, `installer/transactional-rootfs`)

The transactional layer designed above is now implemented as an **offline
prototype** in `tools/konctl/src/install.rs`, documented in
[`INSTALLATION_ARCHITECTURE.md`](INSTALLATION_ARCHITECTURE.md) with the
runbook in [`RECOVERY_PLAN.md`](RECOVERY_PLAN.md): install-manifest format,
dry-run planner reusing Stages 1–6 above, fault-injectable executor over
regular-file backends, transaction journal, and boot/confirm/rollback/
recovery operations; plus a reproducible Debian 13 ARM64 rootfs builder
(`tools/konctl/build-rootfs.sh`). Permanent installation remains gated —
see `RECOVERY_PLAN.md` §6.

## 5. Offline Prototype Scope (`tools/konctl/`)

The offline prototype implemented in `tools/konctl/` validates Stages 1–6 and Stage 8 purely in memory / against synthetic files (`cargo test`):
- Does **not** open `/dev/mmcblk*`, execute `adb`/`fastboot`/`edl`, or write to any block device.
- Includes synthetic unit tests covering GPT parsing, boundary overflow/overlap rejection on every protected LBA range, backup manifest completeness & digest validation, image manifest verification, RAM-only preflight gating, and A/B rollback state transitions.
