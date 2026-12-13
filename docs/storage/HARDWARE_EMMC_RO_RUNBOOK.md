# KontikiOS — Reproducible First Hardware Read-Only eMMC Verification Runbook

> [!CAUTION]
> **Do NOT execute this runbook without explicit device-owner authorization.**
> Every physical probe runs **strictly RAM-only** via `fastboot boot` with a bounded watchdog timer and `CONFIG_MMC_RO_GUARD=y` + `CONFIG_MMC_RO_GUARD_LOCKED=y`. Never run `fastboot flash`, `fastboot erase`, or writable mounts during M5 eMMC bring-up.

---

## 1. Pre-Conditions & Off-Host Safety Gate

1. **Off-host backup verified (`edl-discovery` / `konctl verify-backup`):**
   - Confirm `gpt_main0.bin` (SHA-256 `00a06830aa619458c164d634a89b2746f9a0d00b8a3cb5c2e87026d1c1c65478`), `gpt_backup0.bin` (SHA-256 `070991372b3e81311e7296e0cb8c65e5a27b00a3dbee96a5f7946601ecc14e09`), `boot.img`, `recovery.img`, `vbmeta.img`, `boot0.bin`, `boot1.bin`, and `mmcblk0_user_area.raw` are stored off-host and verified.
2. **QEMU virtual eMMC gate passed:**
   - Run `tools/boot/test_emmc_ro_qemu.sh` in `KontikiOS/kernel` and confirm `konos-emmc-ro-guard-verified` plus identical pre/post backing image SHA-256.
3. **Standalone hardware check:**
   - Ensure only **one** Kon-Tiki 2 is attached over a reliable data USB cable, the owner is present for manual `20 s` Power reset if needed, and no other agent is using the device.

---

## 2. Reproducible Kernel & RAM Probe Image Build

On the build host (using a clean copy of Linux `6.12.0` patched with `arm64-ng-bss.patch` and `0001-mmc-add-fail-closed-read-only-guard.patch`):

```sh
# 1. Verify patched kernel + DTS build cleanly
#    (merge mainline-probe.config + trixie-ram.config + emmc-ro.config)
./tools/boot/build_ram_kernel.sh \
  "$PATCHED_LINUX_6_12" \
  "$STOCK_BOOT_IMG" \
  "$SSH_INITRAMFS_CPIO_GZ" \
  ./artifacts/analysis/emmc-ro-probe-out \
  ./tools/boot/trixie-ram.config \
  ./tools/boot/emmc-ro.config
```

> [!NOTE]
> `build_ram_kernel.sh` currently checks that `BLOCK` and `MMC` are disabled for M2 RAM-only probes and compiles `sdm636-onyx-kontiki2-review.dts`. For the M5 eMMC RO probe, pass `sdm636-onyx-kontiki2-emmc-ro.dts` and verify in `.config` before packing `boot.img` that:
> - `CONFIG_MMC_RO_GUARD=y`, `CONFIG_MMC_RO_GUARD_DEFAULT=y`, `CONFIG_MMC_RO_GUARD_LOCKED=y`
> - `CONFIG_MMC_BLOCK_MINORS=64`, `CONFIG_PM_DEVFREQ=y`, `CONFIG_PM_OPP=y`
> - `CONFIG_MMC_CRYPTO` is not set, `CONFIG_MODULES` is not set, `CONFIG_DRM` is not set, `CONFIG_FB` is not set
> - Record the exact output `SHA256SUMS` of `.config`, `Image`, `board.dtb`, and `konos-emmc-ro-probe.img`.

Add `systemd.gpt_auto=0` to the probe `/chosen/bootargs` (or mask `systemd-gpt-auto-generator` and `systemd-fsck@.service` inside the embedded initramfs) and keep a `120 s` watchdog fallback reboot to stock Android unless explicitly disarmed after SSH verification.

---

## 3. Pre-Boot Device & Fastboot Gate (Per `M2-handoff.md`)

1. **Verify stock Android baseline over ADB:**
   ```sh
   printf '%s  %s\n' "${EXPECTED_SHA256:?}" konos-emmc-ro-probe.img | sha256sum -c &&
   timeout -k 1s 5s adb -d get-state &&
   timeout -k 1s 5s adb -d shell 'getprop ro.product.device; getprop sys.boot_completed; getprop ro.build.version.incremental'
   ```
   Abort unless output is `OK`, `device`, `Kon_Tiki2`, `1`, `13752`.
2. **Pin physical USB port and apply `18d1:d00d:k` quirk (if required by host) before entering Fastboot.**
3. **Single-process Fastboot verification:**
   ```sh
   adb -d reboot bootloader
   reply=$(timeout -k 1s 5s fastboot -s "$target" getvar unlocked getvar product 2>&1)
   # Must match: unlocked: yes / product: sdm660
   ```
4. **Boot strictly from RAM (170 s USB observer ready):**
   ```sh
   timeout -k 2s 25s fastboot -s "$target" boot ./konos-emmc-ro-probe.img
   ```

---

## 4. In-Session Read-Only Verification Checklist (Over USB NCM SSH)

Once connected over USB NCM (`192.168.249.2`):

### 4.1 Controller & Guard State
```sh
cat /proc/cmdline
cat /sys/module/mmc_core/parameters/ro_guard      # Expect: Y (even if mmc_core.ro_guard=0 passed)
cat /sys/block/mmcblk0/ro                         # Expect: 1 (all partitions inherit GD_READ_ONLY)
cat /sys/block/mmcblk0/force_ro                   # Expect: 0 (force_ro_show = get_disk_ro ^ md->read_only)
cat /sys/block/mmcblk0boot0/ro                    # Expect: 1
cat /sys/block/mmcblk0boot1/ro                    # Expect: 1
cat /sys/block/mmcblk0/device/manfid              # Expect: 0x000015 (Samsung)
cat /sys/block/mmcblk0/device/name                # Expect: DX68MB
cat /sys/block/mmcblk0/size                       # Expect: 61071360
dmesg | grep -E "sdhci|mmc0|mmcblk0|ro_guard"
```

### 4.2 GPT & Reference Partition Digest Verification (`VERIFIED_DEVICE` Cross-Check)
```sh
# 1. Verify all 48 GPT partitions enumerated
ls -1 /dev/mmcblk0p* | wc -l                        # Expect: 48

# 2. Compare Primary & Backup GPT SHA-256 against edl-discovery reference
dd if=/dev/mmcblk0 bs=512 count=34 status=none | sha256sum
# Expected: 00a06830aa619458c164d634a89b2746f9a0d00b8a3cb5c2e87026d1c1c65478

dd if=/dev/mmcblk0 bs=512 skip=61071327 count=33 status=none | sha256sum
# Expected: 070991372b3e81311e7296e0cb8c65e5a27b00a3dbee96a5f7946601ecc14e09

# 3. Verify boot0 and boot1 remain 100% zero (4,194,304 B each)
sha256sum /dev/mmcblk0boot0 /dev/mmcblk0boot1

# 4. Run offline konctl preflight & GPT verifier on device (read-only)
konctl verify-gpt /tmp/gpt_main0.bin --backup /tmp/gpt_backup0.bin
```

### 4.3 Negative Bypass Verification (Expect Rejection)
```sh
# Each of these MUST fail (non-zero exit, EROFS/EPERM/EACCES):
sh -c 'echo 0 > /sys/module/mmc_core/parameters/ro_guard' && echo UNEXPECTED_PASS || echo OK_RO_GUARD_LOCKED
sh -c 'echo 0 > /sys/block/mmcblk0/force_ro' && echo UNEXPECTED_PASS || echo OK_FORCE_RO_LOCKED
dd if=/dev/zero of=/dev/mmcblk0 bs=512 count=1 2>&1 || true     # Must fail: Read-only file system
blockdev --setrw /dev/mmcblk0 2>&1 || true                      # Must fail: Operation not permitted
# Optional: run /bin/emmc_ro_adversary (excluding dirty-mount test on live partitions)
```

### 4.4 Safe Read-Only Filesystem Inspection
```sh
mkdir -p /tmp/mnt_sys
# NEVER omit noload when inspecting ext4 read-only!
mount -t ext4 -o ro,noload /dev/mmcblk0p10 /tmp/mnt_sys
ls /tmp/mnt_sys/system/build.prop
umount /tmp/mnt_sys
```

---

## 5. Return to Stock Android & Post-Probe Integrity Confirmation

1. Trigger clean reboot (`reboot` or watchdog expiry) and wait for Android ADB (`18d1:4ee2`).
2. Verify stock Android returns cleanly:
   ```sh
   adb -d wait-for-device shell 'getprop ro.product.device; getprop sys.boot_completed; getprop ro.build.version.incremental'
   ```
   Confirm `Kon_Tiki2`, `1`, `13752`.
3. **If the device hangs or drops to `05c6:900e`:** Hold **Power ~20 s** to force hardware reset, release, wait 3 s, press **Power ~3 s** to boot stock Android, and verify ADB before inspecting `pstore`/`ramoops` or adjusting the kernel config. Never blindly repeat an unresponsive boot image.
