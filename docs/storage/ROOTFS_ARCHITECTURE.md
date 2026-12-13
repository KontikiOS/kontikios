# KontikiOS — Rootfs Storage Architecture & Partition Evaluation

> [!IMPORTANT]
> **Verification boundary:** All GPT partition offsets, sizes, and stock filesystem measurements below are **`VERIFIED_DEVICE`** from the live Kon-Tiki 2 (`Kon_Tiki2`, build `13752`) EDL dump (`gpt_main0.bin`, `gpt_backup0.bin`, `mmcblk0_user_area.raw`, `recovery.img`) in [`edl-discovery`](https://github.com/KontikiOS/edl-discovery). Debian 13 (`trixie`) rootfs sizing (`76 MiB` base) is **`VERIFIED_SOURCE`** from the M3 local build artifacts. KontikiOS persistent installation on physical hardware has **not** been executed (`UNVERIFIED`).

---

## 1. Existing GPT Layout & Stock Recovery Dependencies (`VERIFIED_DEVICE`)

The Kon-Tiki 2 Samsung `DX68MB` eMMC (`LUN 0`, User Data Area) has **`61,071,360` sectors** × `512` B = **`31,268,536,320` B (`29.12 GiB` / `29,820.00 MiB`)**, with **`48` unsuffixed A-only GPT partitions** (no `super`, `dtbo`, `vbmeta_a/b`, or dynamic partitions). `boot0` (`LUN 1`) and `boot1` (`LUN 2`) are `4,194,304` B (`4 MiB`) each and 100% `0x00`; `RPMB` (`LUN 3`, `4 MiB`) is excluded.

### Key Partitions Relevant to OS Storage & Boot

| # | Partition | Start LBA | End LBA | Sectors (512 B) | Size | Current Contents / Role (`VERIFIED_DEVICE`) |
|--:|---|--:|--:|--:|--:|---|
| — | Primary GPT | `0` | `33` | `34` | `17 KiB` | Protective MBR + GPT header + 48 entries (**Protected / Immutable**) |
| 1–7 | `xbl`..`fsg` | `131,072` | `160,767` | `29,696` | `14.50 MiB` | Bootloader / TEE / modem calibration (**Protected / Immutable**) |
| 8 | `boot` | `262,144` | `393,215` | `131,072` | `64.00 MiB` | Android `boot.img` (`12,973,352` B used, zero-padded tail); single A-only kernel slot |
| 9 | `recovery` | `393,216` | `524,287` | `131,072` | `64.00 MiB` | Stock Android Recovery (`19,252,524` B used) (**Protected / Immutable**) |
| 10 | `system` | `524,288` | `6,815,743` | `6,291,456` | `3,072.00 MiB` | Android `ext4` (`774,155` × 4 KiB = `3,024.04 MiB`, `217.19 MiB` free) + `dm-verity` tail |
| 11 | `vendor` | `6,815,744` | `8,454,143` | `1,638,400` | `800.00 MiB` | Vendor `ext4` (`201,594` × 4 KiB = `787.48 MiB`, `637.70 MiB` used) + `dm-verity` tail |
| 12 | `cache` | `8,519,680` | `9,043,967` | `524,288` | `256.00 MiB` | Android `/cache` `ext4` (`24.92 MiB` used, `231.08 MiB` free) |
| 13–37 | `keymaster`..`persist` | `9,043,968` | `9,904,151` | `860,184` | `420.00 MiB` | TrustZone, `modem` (`110 MiB`), `abl` (`1 MiB`), `splash`, `ddr`, `modemst*`, `persist` (**Protected**) |
| 38 | `misc` | `9,904,152` | `9,906,199` | `2,048` | `1.00 MiB` | Bootloader Control Block (BCB) checked by `ABL` (`LinuxLoader.efi`) and `recovery` |
| 39–44 | `keystore`..`storsec` | `9,906,200` | `10,092,799` | `186,600` | `91.11 MiB` | `devcfg`, `frp`, `logdump` (`64 MiB`), `sti`, `storsec` (**Protected**) |
| 45 | `rawdump` | `10,223,616` | `10,485,759` | `262,144` | `128.00 MiB` | All `0x00` bytes (validated for 4 KiB EDL write/restore test) |
| 46 | `vbmeta` | `10,485,760` | `10,485,887` | `128` | `64 KiB` | All `0x00` bytes (**Protected** — ABL still probes partition) |
| 47 | `onyxconfig` | `10,616,832` | `10,682,367` | `65,536` | `32.00 MiB` | Device-specific ONYX `ext4` config/calibration (**Protected**) |
| 48 | `userdata` | `10,682,368` | `61,071,326` | `50,388,959` | `24,603.98 MiB` | Android FDE (`encryptable=footer`, `0xd0b5b1c4` magic in last 16 KiB) |
| — | Backup GPT | `61,071,327` | `61,071,359` | `33` | `16.5 KiB` | Secondary GPT header + entries (**Protected / Immutable**) |

> [!CAUTION]
> **Unallocated LBA gaps are NOT free space:** Small gaps between partitions (e.g., between `fsg` and `boot`, or `vendor` and `cache`) exist for Qualcomm alignment/carveouts and must never be treated as writable space. Changing GPT partition entries or boundaries is **prohibited** by the project's Fundamental Safety Invariant.

### Stock Recovery (`recovery.img`) Dependencies (`VERIFIED_SOURCE`)

Inspection of `/system/etc/recovery.fstab` inside the live `recovery.img` ramdisk proves that stock Android Recovery references partitions **by GPT name** (`/dev/block/bootdevice/by-name/<name>`):

- `system` (`ext4`, `wait,verify`) and `vendor` (`ext4`, `wait,verify`)
- `cache` (`ext4`, `wait,check`) — used for recovery logs and OTA staging
- `userdata` (`ext4`, `wait,check,encryptable=footer`) — **wiped on factory reset**
- `boot`, `recovery`, `misc`, `onyxconfig` (`ext4`)

**Critical implications for KontikiOS:**
1. **Stock `recovery` expects `cache` to remain a valid `ext4` filesystem** (or at least non-corrupted if recovery is ever entered).
2. **A stock recovery "Wipe data/factory reset" reformats `userdata` and `cache`**, which would destroy any KontikiOS installation stored solely inside `userdata` or `cache`. Conversely, stock recovery factory reset does **not** wipe `system`.
3. **Writing `boot-recovery` into `misc` causes `ABL` to boot stock `recovery` instead of `boot`.**
4. **Stock Android `userdata` uses hardware Keymaster-wrapped FDE (`forceencrypt=footer`)**, so mainline Linux `6.12` cannot mount or resize Android's encrypted `userdata` non-destructively; reusing `userdata` requires an explicit owner-approved off-host backup and clean reformat.

---

## 2. Option Comparison (Without Modifying GPT)

### Baseline Debian 13 (`trixie`) ARM64 Footprint (`VERIFIED_SOURCE` / `INFERRED`)
- Minimal headless `trixie` rootfs directory (from M3 `inputs/trixie`): **`76 MiB`** uncompressed.
- Expected full KontikiOS rootfs (systemd, SSH, Python/tooling, fonts, `kon-epdd` / `kon-powerd` / `kon-apps`, Wayland bridge, APT cache margin): **`~500 MiB – 1.2 GiB`** (`INFERRED`).

### Comparison Matrix

| Criterion | Opt A: Rootfs directly in `system` (`3,072 MiB`) | Opt B: Loop image (`rootfs.img`) in `userdata` | Opt C: Direct `userdata` (`24.03 GiB`) | Opt D: Image-based A/B in `userdata` (`ro` slots + RW `/data`) | Opt E: Split `system` (OS/A-B) + `userdata` (user data) |
|---|---|---|---|---|---|
| **Usable OS space** | `3,072 MiB` (`3.0 GiB`) | Up to `~24 GiB` (configurable image size, e.g. `2 GiB`) | `24,604 MiB` (`24.03 GiB`) | `2 × 1.5–2.0 GiB` OS slots + `~20 GiB` user data | `3,072 MiB` (`2 × 1.5 GiB` A/B or `3 GiB` single) + `24 GiB` user |
| **GPT unchanged?** | Yes | Yes | Yes | Yes | Yes |
| **Preserves stock Android `system` & `vendor`?** | **No** (overwrites `system`) | **Yes** (`system` `3 GiB` + `vendor` `800 MiB` untouched!) | **Yes** (`system` + `vendor` untouched) | **Yes** (`system` + `vendor` untouched) | **No** (overwrites `system`; `vendor` untouched) |
| **Raw I/O performance** | Native `ext4` on `mmcblk0p10` (fastest, no loop overhead) | Loop device over host FS (extra page-cache/FS layer; double journaling if ext4-on-ext4) | Native `ext4` on `mmcblk0p48` | Fast if host is `ext4` and slots are `ro` **SquashFS/EROFS** (`direct` or single journal) | Native `ext4` or SquashFS on `p10` + native `ext4` on `p48` |
| **A/B atomic updates without GPT changes** | Tight (`~1.5 GiB` per slot if split inside `system`, or image-based in `system`) | **Easy** (`slot_a.img`, `slot_b.img` inside host FS) | Hard (single mutable rootfs; no atomic rollback) | **Excellent** (atomic image replace + metadata flip + boot-count fallback) | Easy if `system` holds A/B images or `ro` rootfs + `userdata` holds fallback/data |
| **System vs. user data isolation** | OS isolated in `p10`, but user data still needs `p48` (`userdata`) | Logical separation (OS image vs `/data` directory on `p48`) | Poor (OS and user files share one mutable FS) | **Strong** (`ro` immutable OS slot image + separate `/persistent` dir) | **Strongest physical separation** (`p10` OS vs `p48` user data) |
| **Power-loss resilience** | Moderate (`ext4` RW rootfs can corrupt `/etc` or `dpkg` mid-upgrade) | Poor if RW `ext4`-on-`ext4`; **High** if `ro` SquashFS/EROFS + overlay | Low (mid-`apt` crash leaves broken OS + user data together) | **High** (writes go only to inactive slot image; active slot is `ro`) | **High** if `system` is `ro` image/A-B; moderate if RW `ext4` |
| **Stock Android restoration speed** | Slow (`boot` + `3 GiB` `system` + `userdata` restore) | **Fast** (restore `boot` `13 MiB` + wipe/restore `userdata`) | **Fast** (restore `boot` + wipe/restore `userdata`) | **Fast** (restore `boot` + wipe/restore `userdata`) | Slow (`boot` + `3 GiB` `system` + `userdata`) |
| **Stock recovery factory-reset risk** | `system` survives factory reset; `userdata` wiped | Both OS images and user data wiped by factory reset | Wiped by factory reset | Both OS images and user data wiped by factory reset | **OS in `system` survives factory reset**; user data wiped |

---

## 3. Detailed Architectural Analysis of Key Variants

### 3.1 Debian Rootfs Inside `system` (`3,072 MiB`)
- Formatting `mmcblk0p10` (`system`) as `ext4` gives `3,072 MiB` directly on eMMC with zero loop indirection.
- **Limitation 1:** Destroys the `3,024.04 MiB` stock Android `system` partition (which also has `dm-verity` metadata). Returning to stock Android requires re-flashing the full `3 GiB` `system` backup (~3+ minutes over EDL at ~16 MiB/s, or fastboot sparse flash).
- **Limitation 2:** `3,072 MiB` is insufficient for large user document libraries alongside an OS, and splitting `system` into two mutable `ext4` A/B files (e.g. `1.4 GiB` each) leaves tighter headroom once Debian desktop/E-Ink packages and caches grow.

### 3.2 Rootfs in a File Image (`rootfs.img`) vs. Direct `userdata`
- **Direct mutable `ext4` on `userdata` (`24.03 GiB`):** Simple, maximum single-partition capacity, zero loop overhead, **but** offers no atomic OS rollback: an interrupted `apt upgrade` or power loss during `/usr` extraction can leave `/sbin/init` or `libc` broken while mixed into the same filesystem as user books and SSH keys.
- **Mutable `ext4` loop image on `userdata` (`ext4`-on-`ext4`):** Avoid! Double JBD2 journaling causes write amplification on eMMC and complex fsync ordering risks on sudden power loss.
- **Read-only compressed/uncompressed image (`EROFS` or `SquashFS`, or `ext4` mounted `ro,noload`) on `userdata` + separate persistent `/data`:** Eliminates double journaling for the OS image! Updating writes a new `slot_b.img` sequentially to host `userdata` (with `fsync()` + SHA-256 verification), flips an atomic boot-slot descriptor, and reboots. On sudden power loss mid-update, `slot_a.img` remains untouched and bootable.

### 3.3 A/B Rootfs Without Modifying GPT (Boot Chain Constraint)
Because Kon-Tiki 2's `ABL` (`LinuxLoader.efi`) is **A-only**:
- `ABL` always loads `boot` (`LBA 262,144`, `64 MiB`) unless `misc` BCB selects `recovery`.
- Therefore, **GPT cannot provide `boot_a`/`boot_b` or `system_a`/`system_b`**.
- **Two-stage boot pattern solves A/B without touching GPT:**
  1. `boot` (`64 MiB`) holds a **minimal, rarely-updated Stage-1 Linux 6.12 kernel + initramfs** (same verified `Image.gz-dtb` + initramfs architecture from M2, ~5–12 MiB, well under `64 MiB`), OR boots a slot-selected kernel via `kexec` from the active slot.
  2. During early development (M2–M5), `boot` is **never flashed**—`fastboot boot` supplies the kernel/initramfs from RAM!
  3. Stage-1 initramfs mounts the host partition (`userdata` or `system`), reads a redundant A/B slot state block (`slot_state_a` / `slot_state_b` with monotonic sequence number, `try_count`, `healthy` flag, and CRC32/SHA-256), decrements `try_count`, selects the active `rootfs_{a,b}.img` (falling back automatically to the known-good slot if `try_count == 0`), mounts `/persistent` for `/home`, `/var`, and `/etc` machine-local overlay, and runs `switch_root`.

---

## 4. Recommended Architecture for KontikiOS

KontikiOS recommends a **phased hybrid architecture** that respects both development safety and production resilience without ever modifying the GPT:

### Phase 1 (Development / Early Persistent Testing — Preserves Stock Android `system` + `vendor`)
- **Keep `system` (`3,072 MiB`) and `vendor` (`800 MiB`) untouched** (alongside all bootloader/calibration partitions).
- After full off-host backup and explicit owner formatting consent, format **`userdata` (`24.03 GiB`)** as `ext4` (`data=ordered,barrier=1`).
- Layout on `userdata`:
  - `/kontikios/slots/slot_a.img` (`ro` SquashFS/EROFS or `ro` ext4 rootfs image, e.g. `1.5–2.0 GiB` max)
  - `/kontikios/slots/slot_b.img` (inactive A/B slot)
  - `/kontikios/boot/state.json` (+ `.bak` atomic double-buffered slot metadata)
  - `/kontikios/persist/{home,var,etc-overlay,library}` (separate persistent user data & local config)
- **Why this wins in Phase 1:** `system` (`3 GiB`) and `vendor` (`800 MiB`) stay intact on eMMC, so returning to stock Android requires restoring **only** `boot` (or never flashing `boot` at all during `fastboot boot`) and formatting/restoring `userdata`.

### Phase 2 (Optional Production Dedicated Split — Maximum Recovery Isolation)
- If stock Android is permanently retired on a device and isolation from stock recovery factory-reset (`userdata` wipe) is desired:
  - **`system` (`mmcblk0p10`, `3,072 MiB`)**: holds the primary KontikiOS OS (`ro` image + fallback slot, or `2 × 1.5 GiB` A/B SquashFS/EROFS images, which easily fits `500–1,000 MiB` compressed Debian ARM64 images!). Note that SquashFS/EROFS (`zstd`/`lz4`) compresses a `1.2 GiB` Debian rootfs down to `~450–650 MiB`, making **true A/B inside `3,072 MiB` `system`** comfortably feasible (`2 × ~700 MiB` images + kernel staging)!
  - **`userdata` (`mmcblk0p48`, `24.03 GiB`)**: dedicated exclusively to `/home`, `/var/lib/kontikios`, user library, and optional swap/build scratch.
- **`cache` (`256 MiB`)** remains `ext4` (untouched for stock recovery compatibility, or optional non-critical scratch), and **`vendor` (`800 MiB`)** remains intact until proprietary Wi-Fi/BT/DSP firmware extraction is finalized.
