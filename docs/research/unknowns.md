# Open Research Questions & Closure Criteria

Unless noted otherwise, items below are `UNKNOWN` or `UNVERIFIED`. `P0` items block corresponding downstream milestones.

| Priority | Open Question | Required Verification Evidence |
|---|---|---|
| `P0` | Full device EDL recovery (`Full Device Restore`) & PCB `FORCE_USB_BOOT` pads | Read/backup + local 4 KiB write/restore are now `VERIFIED_DEVICE` in [`edl-discovery`](https://github.com/KontikiOS/edl-discovery). Full-partition unbrick (`erase`/`patch`/`boot`/`recovery`/`gpt`) and Kon-Tiki 2 PCB test points remain `UNVERIFIED`. |
| `P0` | Mainline halt past `start_kernel` (`diag-ng0-init-v4` → `05c6:900e`) & hardware USB NCM | Apply upstream BSS fix [`363cd2b81cfd`](https://github.com/torvalds/linux/commit/363cd2b81cfdf706bbfc9ec78db000c9b1ecc552), isolate post-`start_kernel` trap (`ramoops`/`pstore`/watchdog), and confirm `/init` + USB NCM on device in [`kernel`](https://github.com/KontikiOS/kernel). |
| `P0` | Active runtime E-Ink LUT selection (`ED078KH4`), VCOM, thermal branches, HV power sequence | OTA WBF (`284,075` B, `14` temp intervals) extracted in [`hw-discovery`](https://github.com/KontikiOS/hw-discovery/blob/main/docs/reverse-engineering/eink-stack.md); confirm runtime WBF choice, VCOM bounds, and safe sequence without blind HV writes. |
| `P0` | Stock EPDC ioctl (`0x700c`/`0x700d`) struct layout, fb offsets, completion & ownership | Complete offline binary analysis of `epdc_ioctl` / `libsurfaceflinger` before any documented M3 trial. |
| `P0` | Exact ONYX `4.4.194` kernel + DT source drop (`EPDC`, Hall, `LM3630A` patches) | Vendor GPL source request / matching source tree; fallback is pure mainline `6.12+` bring-up (`kernel`). |
| `P1` | Real Debian `glibc`/APT/SSH behavior & non-root network GIDs | Run dynamic userspace smoke checks cleanly on device after M2 `/init` + USB NCM succeed. |
| `P1` | Deep sleep (`XO` shutdown), Hall cover polarity/wake & battery draw | Measure quiet un-tethered battery draw, `wakeup_sources`, and cover GPIO polarity under safe PM config. |
| `P1` | Exact `WCN3990` WLAN/BT firmware bundle, `qrtr`/`rmtfs` closure & HCI bus | Inventory non-personal firmware blobs & verify native `ath10k`/`btqca` + `pd-mapper` startup on test rootfs. |
| `P2` | Physical PCB revision, DRAM IC, exact FocalTech SKU, audio amp SKU, USB3 wiring | Inspect via non-invasive service specs or hardware owner docs without speculative teardown. |
| `P2` | Upstream Linux DTS & driver acceptance path | Track board diffs cleanly in [`KontikiOS/kernel`](https://github.com/KontikiOS/kernel) with offline regression tests. |
