# Proposed KontikiOS Architecture

> [!NOTE]
> This document describes the **target OS design**, not an implemented system. Verified hardware/source facts are tagged explicitly alongside design plans. Supporting references: [Display Hardware](https://github.com/KontikiOS/hw-discovery/blob/main/docs/hardware/display.md), [Stock Kernel Constraints](https://github.com/KontikiOS/hw-discovery/blob/main/docs/reverse-engineering/kernel.md), and [Mainline Feasibility](https://github.com/KontikiOS/kernel/blob/main/docs/research/mainline-feasibility.md).

```text
  Stock signed PBL / XBL / ABL remain unmodified
                     │  temporary fastboot boot probes first
     initramfs + minimal /init + USB NCM/SSH bring-up
                     │
   Debian 13 ARM64 ext4 rootfs · APT · key-only SSH · separate persistent data
                     │
     Rust apps (kon-sdk / kon-apps) ─► compositor (KonRender) ─► kon-epdd (panel owner)
                                         ├─ stock path: verified SEPDC/fbdev ABI
                                         └─ mainline path: waveform engine ─► DRM link/PM
                     │
    libinput/evdev + kon-powerd ◄── Hall cover, battery, dual frontlight, thermal
                     ↕
         systemd-logind + delay inhibitors (supported kernel only)
```

## Boot Chain & Storage Invariant

KontikiOS preserves factory **PBL, XBL, XBLBAK, ABL, stock recovery, primary & backup GPTs**, and critical firmware partitions (`modem*`, `tz`, `rpm`, `hyp`, `pmic`, calibrations, `RPMB`). Bootloader replacement is out of scope unless technically proven necessary and explicitly approved by the owner under stricter safety controls ([AGENTS.md](../../AGENTS.md)).

Planned kernel/image profiles (design targets, not three shipped builds):

1. **RAM-only development:** Storage unmounted; block/MMC/SDHCI excluded (`CONFIG_BLOCK=n`, `CONFIG_MMC=n` in `kernel/tools/boot/mainline-probe.config`, `sdhc_1`/`sdhc_2` disabled in review DTS).
2. **Read-only storage research:** Fail-closed read-only access strictly limited to approved small checks (GPTs, `boot`, `recovery`, `vbmeta`) after `/init` is proven.
3. **Production:** Dedicated rootfs layout and recoverable update scheme TBD without mutating stock GPT or critical firmware partitions.

### Critical Storage Range Protection Research (`INFERRED`)

**`VERIFIED_SOURCE` (`Linux v6.12`, unverified on Kon-Tiki 2):** In [`block/blk-core.c`](https://github.com/torvalds/linux/blob/v6.12/block/blk-core.c), `blk_partition_remap()` translates partition offsets and `submit_bio_noacct()` handles writes, discard, secure erase, and write zeroes. A lower-layer MMC/block guard could theoretically enforce LBA range denials across raw disk and partitions, whereas userspace mounts/`ro` flags alone are bypassable via `CAP_SYS_ADMIN` `BLKROSET` ([`block/ioctl.c`](https://github.com/torvalds/linux/blob/v6.12/block/ioctl.c)) or `CAP_SYS_RAWIO` `MMC_IOC_CMD`/`MMC_IOC_MULTI_CMD` passthrough ([`drivers/mmc/core/block.c`](https://github.com/torvalds/linux/blob/v6.12/drivers/mmc/core/block.c)). Any future guard must deny by default, protect both GPTs and `boot0`/`boot1`/`RPMB` boundaries across all write/erase/ioctl paths, and pass VM regression tests before device use.

**Acceptance criteria for a future guard** ([original design notes](https://github.com/KontikiOS/kontikios/blob/c807ef17dd1f40b5d86fe4f6a127c7eca4e47892/docs/architecture/proposed-architecture.md#L55-L94)):

- Deny writes until device identity, eMMC hardware area and absolute sector bounds are verified independently of partition names or an untrusted GPT. A sector number on `boot0` is not the same address as that sector on the user area. Keep RPMB out of scope.
- Reject the **entire** request on arithmetic overflow, unknown operation or any overlap with a protected range. Test both sides of each boundary, including requests that start outside it, through whole-disk, partition and passthrough paths on a synthetic disk in a VM.
- A kernel policy cannot constrain another OS, a bootloader or firmware. Do not change hardware write protection as part of this research.

## Safety, Recovery & Installation Gates

KontikiOS will **not** publish an end-user release installer until all safety requirements are proven on hardware:

- Preserve stock bootloader chain, recovery, GPTs, and critical firmware partitions.
- Fail-safe pre-flight checks in future **`konctl`** Rust CLI: verify exact device/build identity, verified off-host backup, and abort on any mismatch or ambiguity.
- Reproducible build artifacts with cryptographic provenance and hash manifests.
- Recoverable rootfs updates and rollback designed **without changing stock GPT**, plus documented and hardware-tested full stock restoration (`Full Device Restore` — currently `UNVERIFIED`).
- Do not enable permanent flashing tooling before full recovery infrastructure is validated.

The [EDL experiment](https://github.com/KontikiOS/edl-discovery/blob/main/EDL_RECOVERY_REPORT.md) verified restoration of **4 KiB in one partition** on one unit. It did not test a full restore or recovery after power loss. Before a stable public release, validate the installer and recovery procedure on suitable hardware, including interrupted updates, and show that the backup can actually restore the target build. A checksum alone cannot establish that.

## Userspace, Display & Power Subsystems (Planned)

- **Headless Debian 13 ARM64 baseline:** Offline reproducible rootfs (`mmdebstrap` + signed APT snapshot, pinned digests). On stock `4.4.194` (lacking `DEVTMPFS`/`FHANDLE`), run minimal BusyBox `/init`; target `systemd`/`udev` only on mainline `6.12+`.
- **`kon-display` / `kon-epdd` & `KonRender`:** Single panel owner; CPU renderer first. Compositor protocol uses damage rects, update intent (`text`, `animation`, `clean`), and completion fences rather than raw vendor ioctls. Bounded queues, panel-verified LUT/thermal ranges, fail-closed on missing temperature/waveform, zero blind VCOM writes.
- **`kon-powerd`:** Dual-channel (`white`/`warm`) frontlight limits & resume restore, Hall cover debounce bridging to one clean lid action for `systemd-logind`, idle radio teardown, atomic app state saves with short flush delay inhibitors.
- **Connectivity & sync:** Dev SSH over isolated key-only USB gadget link (with explicit wake inhibit); battery mode disables active gadget/Wi-Fi by default. Future **`kon-sync` (`KonSync`)** provides manual-by-default open self-hosted library sync without cloud lock-in.
- **No Android/Binder dependency:** Applications use `kon-sdk` (`KonSDK`) / native Linux APIs; any narrow Bionic compatibility shim during transition is an explicit temporary isolation layer only.
