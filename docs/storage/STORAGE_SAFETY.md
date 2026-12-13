# KontikiOS — Read-Only eMMC Protection & Storage Safety Architecture

> [!IMPORTANT]
> **Verification boundary:** All Linux `6.12` kernel internals cited below are **`VERIFIED_SOURCE`** against the local Linux `6.12.0` tree (`drivers/mmc/core/*`, `block/*`, `fs/ext4/super.c`). Hardware storage observations (`DX68MB` eMMC, 48 GPT partitions, `boot0`/`boot1` all-zero, `rawdump` 4 KiB EDL persistence) are **`VERIFIED_DEVICE`** from M0/M1/EDL research. The hardened `CONFIG_MMC_RO_GUARD` kernel patch has been **compiled (`LLVM=1`) and verified in QEMU 11.1.4 `virt` against a read-write virtual eMMC (`boot0`/`boot1`/`RPMB` + dirty `ext4`) with bit-exact backing-image preservation**, but has **not** yet been run on the physical Kon-Tiki 2 hardware (`UNVERIFIED` on device).

---

## 1. Why a Standard Read-Only Mount (`mount -o ro`) Is Insufficient

Treating `mount -o ro` (or userspace `blockdev --setro`) as a guarantee against physical eMMC writes is **unsafe** on Linux `6.12`. Multiple kernel and userspace paths bypass VFS read-only flags or actively issue physical writes during a nominally "read-only" mount:

1. **Filesystem Journal Replay (`fs/ext4/super.c`):**
   - **`VERIFIED_SOURCE`:** In `ext4_load_journal()`, if an `ext4` volume has the `EXT4_FEATURE_INCOMPAT_RECOVER` (`needs_recovery`) flag set—which is normal after an unclean Android shutdown—`mount -o ro` **without** `noload`/`norecovery` logs `"write access will be enabled during recovery"` (`super.c:6010-6012`) and **replays the JBD2 journal onto the block device** unless `bdev_read_only(sb->s_bdev)` is already true (in which case `ext4_load_journal` returns `-EROFS` and asks for `noload`).
   - Similar journal/log replay risks apply to `f2fs` (without `norecovery`), `xfs`, and `btrfs`.

2. **Runtime `BLKROSET` Bypass (`block/ioctl.c`):**
   - **`VERIFIED_SOURCE`:** `blkdev_roset()` (`block/ioctl.c:436-456`) allows any process with `CAP_SYS_ADMIN` (e.g., `systemd`, `udevd`, `lvm`, or root tooling) to execute `ioctl(fd, BLKROSET, &zero)` and clear `BD_READ_ONLY`.
   - Stock `drivers/mmc/core/block.c` (`mmc_bdops`) does **not** implement `.set_read_only`, so `BLKROSET(0)` succeeds silently on stock `mmcblk0` and all partitions `mmcblk0p1..p48`.

3. **Sysfs `force_ro` Unlock (`drivers/mmc/core/block.c`):**
   - **`VERIFIED_SOURCE`:** `/sys/block/mmcblk0/force_ro` (`force_ro_store()`, `block.c:352-369`) is mode `0644`. Unless `md->read_only` was set at probe time, root can write `0` to `force_ro` (clearing `GD_READ_ONLY` via `set_disk_ro()`). Note that `boot0`/`boot1` default to `default_ro=true` at allocation, whereas the user area (`MMC_BLK_DATA_AREA_MAIN`) defaults to `default_ro=false`.

4. **Raw MMC Passthrough Ioctls (`MMC_IOC_CMD` / `MMC_IOC_MULTI_CMD`):**
   - **`VERIFIED_SOURCE`:** `mmc_blk_ioctl_cmd()`, `mmc_blk_ioctl_multi_cmd()`, and `mmc_rpmb_ioctl()` (`drivers/mmc/core/block.c:703-878, 2679-2702`) check **only** `capable(CAP_SYS_RAWIO)` and `!bdev_is_partition(bdev)`. They **do not** check `bdev_read_only(bdev)` or `md->read_only`.
   - Even with `force_ro=1` and `BLKROSET(1)`, a privileged caller can issue raw `CMD24`/`CMD25` (block writes), `CMD35`/`CMD36`/`CMD38` (erase/trim/discard/sanitize), `CMD6` (`SWITCH` to `EXT_CSD` registers including non-volatile `PART_CONFIG`, `BOOT_WP`, `SANITIZE_START`, `BKOPS_EN`), or `CMD42` (`LOCK_UNLOCK`).
   - Similarly, `mmc_route_rpmb_frames()` (`block.c:2808-2904`) dispatches `MMC_DRV_OP_IOCTL_RPMB` directly into the request queue.

5. **Discard, TRIM, Secure Erase, and Write Zeroes (`block/ioctl.c`, `drivers/mmc/core/queue.c`):**
   - **`VERIFIED_SOURCE`:** `blk_ioctl_discard()` (`BLKDISCARD`), `blk_ioctl_secure_erase()` (`BLKSECDISCARD`), and `blk_ioctl_zeroout()` (`BLKZEROOUT`) check `BLK_OPEN_WRITE` and `bdev_read_only(bdev)`, while `mmc_queue_setup_discard()` (`queue.c:177-197`) advertises `max_hw_discard_sectors`, `max_secure_erase_sectors`, and `max_write_zeroes_sectors` whenever `mmc_can_erase(card)` is true.
   - If `bdev_read_only` is cleared (e.g. via `BLKROSET(0)`) or a mounted filesystem issues `REQ_OP_DISCARD` (`fstrim` / `-o discard`), `mmc_blk_mq_issue_rq()` translates them into `CMD35`/`CMD36`/`CMD38` (`MMC_TRIM_ARG` / `MMC_DISCARD_ARG` / `MMC_SECURE_ERASE_ARG`).

6. **Block Layer `bio_check_ro()` Is Warning-Only (`block/blk-core.c`):**
   - **`VERIFIED_SOURCE`:** In `submit_bio_noacct()` (`blk-core.c:768`), `bio_check_ro()` (`blk-core.c:502-520`) **only prints a rate-limited warning** (`"Trying to write to read-only block-device"`) and sets `BD_RO_WARNED`; it **does not fail or drop the `bio`**. Write protection relies on `blkdev_open()` rejecting `BLK_OPEN_WRITE` plus driver-level enforcement.

7. **Automount, Auto-fsck, and Systemd Generators:**
   - Standard Debian `systemd` ships `systemd-gpt-auto-generator` and `systemd-fsck@.service`, and `udev` rules can probe or auto-mount filesystems (`udisks2`, `usbmount`, etc.). `e2fsck -p` or an accidental RW mount in `/etc/fstab` mutates storage automatically on boot.

8. **MMC Card Initialization `CMD6` (`drivers/mmc/core/mmc.c`):**
   - **`VERIFIED_SOURCE`:** Even before any block I/O, `mmc_init_card()` (`mmc.c:1737-1895`) executes `CMD6` (`SWITCH`) for volatile bus configuration (`EXT_CSD_ERASE_GROUP_DEF`, `EXT_CSD_PART_CONFIG` `ACC_MASK` clear, `EXT_CSD_POWER_OFF_NOTIFICATION`, `EXT_CSD_HS_TIMING`, `EXT_CSD_BUS_WIDTH`, `EXT_CSD_POWER_CLASS`) as well as `EXT_CSD_HPI_MGMT` (`mmc.c:1846-1858`) and `EXT_CSD_CACHE_CTRL` (`mmc.c:1868-1887`).

---

## 2. Fail-Closed Read-Only Architecture (`CONFIG_MMC_RO_GUARD`)

To eliminate all software write paths during initial eMMC bring-up and read-only inspection, KontikiOS adds an explicit kernel patch (`0001-mmc-add-fail-closed-read-only-guard.patch` in `KontikiOS/kernel`) controlled by `CONFIG_MMC_RO_GUARD`, `CONFIG_MMC_RO_GUARD_DEFAULT=y`, `CONFIG_MMC_RO_GUARD_LOCKED=y`, and `mmc_core.ro_guard` (sysfs mode `0444`, backed by upstream `param_ops_bool_enable_only` so neither sysfs writes nor kernel command-line `mmc_core.ro_guard=0` can disable it when locked).

### Defense Matrix

| Threat / Bypass Vector | Mitigation in `0001-mmc-add-fail-closed-read-only-guard.patch` + Userspace Policy | Layer |
|---|---|---|
| Normal block writes (`O_WRONLY`/`O_RDWR`, `dd`, `mkfs`) | `md->read_only = 1` + `set_disk_ro(md->disk, 1)` (`GD_READ_ONLY`), rejecting `BLK_OPEN_WRITE` with `-EROFS` in `mmc_blk_open()`, plus `REQ_OP_WRITE` blocked in `mmc_blk_mq_issue_rq()` (`BLK_STS_IOERR`). | MMC block + request queue |
| `BLKROSET(0)` (`CAP_SYS_ADMIN`) | Implements `mmc_bdops.set_read_only = mmc_blk_set_read_only`, returning `-EPERM` if `ro_guard` is active and `!ro`. | Block ioctl |
| Sysfs `force_ro=0` & `ro_guard=0` (`chmod` / cmdline) | `force_ro_store()` returns `-EROFS`; `ro_guard` uses `0444` (`mattr.store = NULL` in `kernel/params.c`) + `param_ops_bool_enable_only` (`-EROFS` on `mmc_core.ro_guard=0`) + `CONFIG_MMC_RO_GUARD_LOCKED`. (`force_ro` reads `0` because `force_ro_show()` computes `get_disk_ro() ^ md->read_only`; `/sys/block/mmcblk0/ro` reads `1`.) | MMC sysfs + module params |
| Sysfs `ro_lock_until_next_power_on` (`BOOT_WP`) | `power_ro_lock_store()` returns `-EPERM` when `mmc_ro_guard_active()`, preventing accidental `EXT_CSD[173]` boot write-protect programming. | MMC sysfs |
| Discard / TRIM / Secure Erase / Write Zeroes | `mmc_alloc_disk()` skips `mmc_queue_setup_discard()` (`max_hw_discard_sectors = 0`, `max_secure_erase_sectors = 0`, `max_write_zeroes_sectors = 0`), clears `BLK_FEAT_WRITE_CACHE | BLK_FEAT_FUA`, `mmc_erase()` returns `-EPERM`, and `mmc_blk_mq_issue_rq()` blocks all non-`REQ_OP_READ` requests. | MMC queue + core |
| Raw `MMC_IOC_CMD`, `MMC_IOC_MULTI_CMD`, RPMB chardev & `rpmb_dev` | `mmc_blk_ioctl_cmd()`, `mmc_blk_ioctl_multi_cmd()`, `mmc_rpmb_ioctl()`, and `mmc_route_rpmb_frames()` return `-EPERM` immediately when `mmc_ro_guard_active()`. | MMC ioctl + RPMB |
| `EXT_CSD` init `CMD6`, `bkops`, `sanitize` & protocol requests | `mmc_init_card()` skips `HPI_MGMT`/`CACHE_CTRL`; `mmc_run_bkops()` returns; `mmc_sanitize()` returns `-EPERM`; `__mmc_switch()` enforces a strict volatile-only `EXT_CSD` allowlist (`PART_CONFIG` non-volatile bits `[7:3]` preserved); and `mmc_mrq_prep()` blocks `MMC_DATA_WRITE` (except `MMC_BUS_TEST_W`) and all write/erase/lock/CQE-write/vendor opcodes across both standard and CQE paths. | MMC core + protocol prep |
| Filesystem journal replay (`ext4`) | With `GD_READ_ONLY` enforced at block layer, `ext4_load_journal()` sets `really_read_only = 1` and refuses dirty-journal mounts with `-EROFS` unless explicit `-o ro,noload` is passed. | VFS / `ext4` |
| Automatic mounting & `fsck` | Read-only probe initramfs/systemd boot uses `systemd.gpt_auto=0` kernel parameter, masks `systemd-gpt-auto-generator` / `systemd-fsck@.service`, keeps `/etc/fstab` free of eMMC entries, and omits `udisks2`/`usbmount`. | Boot cmdline + userspace |

### QEMU Virtual eMMC Verification (`11.1.4`, Emulation Only)
- Executed `tools/boot/test_emmc_ro_qemu.sh` in `KontikiOS/kernel` (`-machine virt,gic-version=3 -device sdhci-pci -device emmc,drive=emmc0,boot-partition-size=4194304,rpmb-partition-size=4194304`) with a **read-write** `44 MiB` backing file (`boot0`, `boot1`, `RPMB`, GPT, and dirty `ext4` journal `EXT4_FEATURE_INCOMPAT_RECOVER`) and cmdline `mmc_core.ro_guard=0`.
- Confirmed `konos-emmc-ro-guard-verified`: cmdline disable rejected, reads succeeded, `O_WRONLY`/`O_RDWR`, `BLKROSET(0)`, `BLKDISCARD`/`BLKSECDISCARD`/`BLKZEROOUT`, `chmod`+write on `ro_guard`, `force_ro=0`, `ro_lock`, `MMC_IOC_CMD`/`MMC_IOC_MULTI_CMD` on disk/`boot0`/`rpmb`, RW mount, and dirty RO mount without `noload` all failed; `mount -o ro,noload` succeeded; backing `emmc.img` SHA-256 (`7fe8326b96cc522650efe480e2496c79b84387b9c241378a8c5d2e30fb02edea`) remained identical before and after QEMU.

### Read-Only Inspection Without `MMC_IOC_CMD`

Even with `MMC_IOC_CMD` completely blocked, standard sysfs attributes under `/sys/bus/mmc/devices/mmc0:0001/` remain readable (`manfid`, `oemid`, `name`, `hwrev`, `fwrev`, `serial`, `cid`, `csd`, `ext_csd` if debugfs or sysfs attributes are enabled, plus `/proc/partitions`, `/sys/block/mmcblk0/p*/{start,size}`, and read-only `dd`/`sha256sum` on `/dev/mmcblk0*`).

---

## 3. Boundaries & Limitations of Kernel Read-Only Protection

Even a fail-closed kernel guard has explicit architectural boundaries:

1. **Kernel-Internal Arbitrary I/O (`CAP_SYS_MODULE`, `/dev/mem`, direct MMIO):**
   - A malicious or buggy kernel driver that accesses SDHCI registers (`0x0c0c4000`) directly or builds raw `mmc_request`s bypassing `mmc_blk_mq_issue_rq()` is not stopped by block-layer guards. For initial bring-up, keep `CONFIG_MODULES=n` (or disable untrusted modules) and `CONFIG_DEVMEM=n` / `CONFIG_STRICT_DEVMEM=y`.
2. **Volatile Bus Initialization `CMD6` Still Occurs:**
   - Standard eMMC bring-up in `mmc_init_card()` still sends volatile `CMD6` commands (`HS_TIMING`, `BUS_WIDTH`, `POWER_CLASS`, `ERASE_GROUP_DEF`, `POWER_OFF_NOTIFICATION`, and `PART_CONFIG` `ACC_MASK` reset if non-zero) to negotiate bus speed/width. Only `HPI_MGMT` and `CACHE_CTRL` are skipped.
3. **Volatile `mmc_core.ro_guard` Is Kernel-Only:**
   - Kernel read-only protection constrains **only** the booted Linux kernel. It does **not** constrain Qualcomm PBL, XBL, ABL, stock Android, stock Recovery, or Firehose EDL, and it does **not** set eMMC hardware write-protection registers (`EXT_CSD[171] USER_WP` or `EXT_CSD[173] BOOT_WP`).
4. **No Physical Hardware Validation Yet:**
   - The `CONFIG_MMC_RO_GUARD` patch has been verified by source inspection and ARM64 compilation (`LLVM=1`), **not** by live execution on Kon-Tiki 2 hardware. Before transitioning from read-only bring-up to any persistent write phase, verify every block/ioctl refusal path in a QEMU/synthetic-MMC test harness and confirm zero sector drift on `mmcblk0` across probes.

---

## 4. Future Transition to Scoped Write Allowlisting

When KontikiOS advances from read-only eMMC validation (early M5) to controlled installer writes (`konctl` in M6), `mmc_core.ro_guard` is **not** meant to be replaced by unrestricted raw disk access. Instead, any persistent write kernel profile must enforce a **hardware-area and LBA allowlist** (see [Proposed Architecture](../architecture/proposed-architecture.md#critical-storage-range-protection-research-inferred) and [INSTALLATION_DESIGN.md](INSTALLATION_DESIGN.md)):

- Deny writes to **eMMC `boot0`, `boot1`, and `RPMB`** unconditionally (`area_type != MMC_BLK_DATA_AREA_MAIN`).
- Deny writes overlapping **Primary GPT (`LBA 0..33`)**, **Backup GPT (`LBA 61071327..61071359`)**, and all **protected partitions** (`xbl`, `xblbak`, `tz`, `rpm`, `hyp`, `pmic`, `abl`, `recovery`, `modem*`, `persist`, `onyxconfig`, `fsg`, `fsc`, `ddr`, `keymaster`, `vbmeta`, etc.) across both partition devices and whole-disk `/dev/mmcblk0`.
- Reject arithmetic overflows, unaligned/out-of-bounds spans, and any raw `MMC_IOC_CMD` write/erase/switch requests.
