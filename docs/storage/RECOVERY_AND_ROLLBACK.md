# KontikiOS — Recovery, Rollback & Stock Android Restoration

> [!IMPORTANT]
> **Verification boundary:**
> - **Verified on hardware (`VERIFIED_DEVICE`):** Sahara v2 ID, Firehose read-only dump of `gpt_main0.bin`, `gpt_backup0.bin`, `boot`, `recovery`, `vbmeta`, `boot0`, `boot1`, full `LUN 0` (`31,268,536,320` B), bounded `4,096` B `<program>` write/restore inside `rawdump` (`LBA 10354688..10354695`), and `adb reboot recovery` into stock `Android Recovery` (`3.3.2-mc`, build `13752`).
> - **Unverified (`UNVERIFIED`):** `Full Device Restore` (multi-partition flashing of `boot`, `recovery`, `system`, `vendor`, `xbl`, `abl`, GPTs, `<erase>`, `<patch>`), physical PCB EDL test points on Kon-Tiki 2, and on-device A/B slot switching.

---

## 1. Recovery Layers (Defense in Depth)

KontikiOS separates recovery into four independent tiers so that a userspace or OS update failure never requires EDL, and an OS/kernel mistake during bring-up never touches the bootloader:

| Tier | Trigger / Mechanism | What It Recovers | Hardware Status |
|---|---|---|---|
| **Tier 1: Automatic A/B Slot Fallback** | Stage-1 initramfs `try_count` exhaustion | Broken rootfs update, failed `systemd` boot, bad userland config | `INFERRED` (offline tested in `konctl`) |
| **Tier 2: RAM-Only Rescue (`fastboot boot`)** | Hold/enter Fastboot (`ABL`), `fastboot boot rescue.img` | Broken Stage-1 `boot` config, corrupted `/kontikios/persist`, manual backup/fsck | `VERIFIED_DEVICE` (RAM boot `/init` + NCM in M2) |
| **Tier 3: Stock Android Recovery (`recovery`)** | `5×` Power clicks in `ABL` (`GetBootIntoModeRecovery`) or `adb reboot recovery` | Return to stock Recovery UI (`3.3.2-mc`), `cache`/`userdata` wipe | `VERIFIED_DEVICE` (menu entry & reboot verified in M0/M1) |
| **Tier 4: Qualcomm EDL (Sahara + Firehose)** | `adb reboot edl`, `ABL` key combo (`0x02`/`0x08` + `PON`), or PCB test points | Full off-host eMMC backup and sector-level recovery | `VERIFIED_DEVICE` for read + 4 KiB write; **`UNVERIFIED` for Full Device Restore** |

---

## 2. Non-GPT A/B Boot & Rollback State Machine

Because `ABL` (`LinuxLoader.efi`) only boots the single `boot` partition (`LBA 262,144`, `64 MiB`), A/B rootfs rollback is implemented in **Stage-1 initramfs** using a double-buffered metadata pair (`state_a.json` and `state_b.json`) on the persistent host filesystem:

### Metadata Record (`SlotState`)
Each file carries:
- `seq: u64` — strictly monotonic sequence counter (higher valid `seq` wins on power loss)
- `active_slot: A | B` — target rootfs image (`slot_a.img` or `slot_b.img`)
- `fallback_slot: A | B` — known-good slot to fall back to
- `try_count: u8` — remaining boot attempts (`0..=3`)
- `active_healthy: bool` — set `true` only by `konctl health-confirm` after `systemd` + SSH/display reach ready state
- `crc32: u32` (or SHA-256) — integrity check over all fields; corrupt copy is discarded in favor of the lower-`seq` valid copy

### Power-Loss-Safe Update & Rollback Flow
1. **Idle healthy state:** `active_slot = A`, `active_healthy = true`, `try_count = 0`.
2. **Stage update (`konctl install-slot`):**
   - Write new `slot_b.img` sequentially while `A` stays mounted `ro`.
   - `fsync()` `slot_b.img` and verify full SHA-256 readback from eMMC.
   - Write the **older** state file (`seq + 1`) with `active_slot = B`, `fallback_slot = A`, `try_count = 3`, `active_healthy = false`, `fsync()`.
   - *Power loss before state write:* `slot_a.img` boots normally; partial `slot_b.img` is ignored.
3. **First boot of Slot B (Stage-1 initramfs):**
   - Reads both state files, picks highest valid `seq`.
   - Sees `active_slot = B`, `active_healthy = false`, `try_count = 3 > 0`:
     - Writes `seq + 1` with `try_count = 2`, `fsync()`.
     - Mounts `slot_b.img` read-only and executes `switch_root`.
   - *Boot failure / watchdog reset:* Next reboot decrements `try_count` (`2 → 1 → 0`).
   - *Automatic rollback when `try_count == 0` and `!active_healthy`:* Stage-1 switches `active_slot = fallback_slot (A)`, `active_healthy = true`, writes `seq + 1`, and boots `slot_a.img`!
4. **Boot confirmation (`konctl health-confirm`):**
   - Once userspace services start cleanly, `konctl` writes `seq + 1` with `active_healthy = true`, `try_count = 0`.

---

## 3. Power-Loss Failure Modes & Mitigations

| Failure Point | Impact on Storage | Mitigation |
|---|---|---|
| Power loss during `slot_inactive.img` write | Incomplete/corrupt inactive image | Active slot (`ro`) and state metadata untouched; next boot uses active slot |
| Power loss during `state_{a,b}.json` write | One metadata file truncated/corrupt CRC | Double-buffered `state_a`/`state_b`: valid copy with lower `seq` is selected automatically |
| Power loss during `/kontikios/persist` metadata write | Journaled `ext4` (`data=ordered,barrier=1`) recovery | OS rootfs (`ro` SquashFS/EROFS) still boots cleanly; user data stays isolated |
| Power loss during `boot` (`64 MiB`) flash | **High risk** (A-only single `boot` partition!) | **Never flash `boot` during normal OS updates.** Keep a frozen, minimal Stage-1 kernel+initramfs in `boot` (or use `fastboot boot` during M2–M5); if `boot` is corrupted, `fastboot` / EDL recovery is required |
| Sudden `VCC`/`VCCQ` rail drop on eMMC | Potential FTL/cache loss if write cache un-flushed | Use `fsync()` + `sync` barriers (`BLK_FEAT_FUA` / `CACHE_FLUSH`) before metadata flips; never disable `barrier=1` |

---

## 4. Stock Recovery (`3.3.2-mc`) Interaction Hazards

Verified from `recovery.fstab` inside the live Kon-Tiki 2 `recovery.img`:
- **Never reformat `cache` (`mmcblk0p12`, `256 MiB`) as non-ext4:** Stock recovery expects `ext4` (`wait,check`) at `/cache`.
- **Never run "Wipe data/factory reset" in stock recovery if keeping KontikiOS on `userdata`:** Stock recovery formats `userdata` (`mmcblk0p48`) and `cache` (`mmcblk0p12`).
- **Keep `misc` (`mmcblk0p38`, `1 MiB`) clean:** Writing a BCB command such as `boot-recovery` into `misc` traps `ABL` in a stock recovery boot loop until `misc` is cleared.
- **No ADB shell in stock recovery:** `prop.default` sets `ro.debuggable=0`, `ro.adb.secure=1`; stock recovery is usable only via screen/button UI or sideload, not for Linux rescue shell access.

---

## 5. Stock Android Restoration Procedures

### Case A: RAM-Only Probes (M2–M5, current phase)
No restoration needed. A normal reboot (`reboot` or 20 s Power hold + 3 s Power press) immediately returns to stock Android `3.3.2-mc` (build `13752`).

### Case B: Phase 1 Installation (`userdata` only; `system` & `vendor` untouched)
1. **Restore `boot` (if Stage-1 `boot` was flashed):**
   - Via Fastboot (unlocked bootloader): `fastboot flash boot backup/boot.img` (using the verified `12,973,352` B OTA `boot.img` or full `64 MiB` backup `boot.img`), **or** via EDL (`<program>` to `LUN 0`, `LBA 262144`, `131072` sectors) — *note: fastboot/EDL full-partition flashing must be validated in M6 before public release*.
2. **Restore `userdata`:**
   - Either flash original `userdata` backup (or wipe cleanly for fresh Android setup via `fastboot -w` / stock recovery "Wipe data/factory reset" so Android recreates its `forceencrypt=footer` encrypted `/data`).
3. Verify `adb shell getprop ro.product.device` == `Kon_Tiki2`, `sys.boot_completed` == `1`, `ro.build.version.incremental` == `13752`.

### Case C: Phase 2 Installation (`system` + `userdata` modified)
1. Restore **`boot`** (`LBA 262144`, `64 MiB`).
2. Restore **`system`** (`LBA 524288`, `3,072 MiB`) from the verified off-host backup (`mmcblk0_user_area.raw` slice or sparse `system.img`) so `dm-verity` (`wait,verify`) passes under stock `boot.img`.
3. Restore or factory-format **`userdata`** (`LBA 10682368`, `24.03 GiB`) and verify **`cache`** (`LBA 8519680`, `256 MiB`) is intact `ext4`.
4. Reboot and verify `ro.boot.veritymode=enforcing` and `sys.boot_completed=1`.

### Remaining Gate Before Public Release (`UNVERIFIED`)
Per the project's Public Release Gate (`kontikios/AGENTS.md`), **none** of the persistent restore paths in Cases B or C are considered release-ready until:
1. `Full Device Restore` (flashing `boot` + `system` + `userdata` from off-host backup) is tested end-to-end on physical hardware.
2. Interrupted-update power-loss recovery is tested on hardware.
3. PCB hardware EDL entry test points are documented/verified as a last-resort unbrick path if `ABL` becomes unreachable (even though `ABL`/`XBL` are never modified by `konctl`).
