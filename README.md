# KontikiOS

**KontikiOS** is a device-specific native Linux operating system for the **ONYX BOOX Kon-Tiki 2** (`Kon_Tiki2`, Qualcomm SDM636, 7.8" `ED078KH4` E-Ink panel), based on **Debian 13 (`trixie`) ARM64**.

*(Split from the legacy `KonOS` research repository into focused open-source repositories under [github.com/KontikiOS](https://github.com/KontikiOS).)*

---

## Project Purpose & Long-Term Goals (Planned Architecture)

KontikiOS aims to replace Android with a clean, owner-controlled native Linux environment tailored specifically for reading and focused work on E-Ink hardware:

- **Native Linux without Android userspace** (minimal Debian 13 ARM64 core; no Android Framework / Binder runtime)
- **Minimal and resource-efficient** background footprint
- **E-Ink-specific graphics architecture** (dedicated `kon-display` / `kon-epdd` panel owner & `KonRender` damage/waveform/thermal compositor)
- **Native applications and SDK** (`kon-apps` reader/library/settings/file manager and Rust `kon-sdk` / `KonSDK`)
- **Full owner control** — root/SSH access, inspectable updates, no mandatory cloud accounts or vendor telemetry
- **Optional standard Linux GUI & dev tooling** (Wayland compatibility bridge `kon-wayland`, optional Debian developer/server packages)
- **Self-hosted, manual-by-default library synchronization** (`kon-sync` / `KonSync` open protocol & server)
- **Safe installation and recoverable updates** (`konctl` pre-flight validation, off-host backup verification, rollback without repatitioning)

> [!IMPORTANT]
> **Current Status vs. Planned Vision:**
> KontikiOS is **NOT** yet a runnable Debian OS on the physical device.
> - **Verified today (`VERIFIED_DEVICE`):** Hardware/Android/OTA reverse engineering (`M0`/`M1`), Qualcomm EDL identification, full eMMC backup/verify + bounded 4 KiB write/restore validation (`edl-discovery`), and Linux `6.12` RAM-only early boot up to **`start_kernel` entry** on physical hardware (`kernel`), alongside Debian 13 `dash`/BusyBox `/init` execution in **QEMU `virt` only**.
> - **Not yet working on physical hardware:** Mainline execution past `start_kernel` to `/init` (`diag-ng0-init-v4` trapped to `05c6:900e`), USB NCM networking on device, native Debian rootfs, E-Ink refresh driver (`ED078KH4`), touchscreen/frontlight/Hall cover drivers, power suspend, Wi-Fi/BT, `konctl`, and apps.

---

## Fundamental Safety Invariant

**KontikiOS preserves the factory Qualcomm boot chain untouched:**
- Primary Boot Loader (**PBL**), **XBL** / **XBLBAK**, **ABL**, **stock recovery**, **primary and backup GPTs**, **RPMB**, **eFuse**, **`modem*`**, and **device calibration partitions** (`onyxconfig`, `persist`, `fsg`/`fsc`, `ddr`) must remain unmodified.
- OS bring-up uses temporary RAM-only `fastboot boot` probes while boot/recovery/bootloader partitions stay intact.
- Public end-user installation is prohibited until off-host recovery backups, protected critical LBA ranges, recoverable updates, and hardware-tested stock restoration are fully verified.

---

## Repositories in [`KontikiOS`](https://github.com/KontikiOS)

| Repository | Scope & Purpose | Current State |
|---|---|---|
| [`KontikiOS/kontikios`](https://github.com/KontikiOS/kontikios) | System architecture, Debian compatibility, roadmap, and safety invariants | Active architecture & planning |
| [`KontikiOS/hw-discovery`](https://github.com/KontikiOS/hw-discovery) | Hardware specs, DT census, partition map, OTA/E-Ink reverse engineering, M0/M1 tools | **M0 & M1 Complete** (`VERIFIED_DEVICE` / `VERIFIED_SOURCE`) |
| [`KontikiOS/edl-discovery`](https://github.com/KontikiOS/edl-discovery) | Qualcomm Sahara/Firehose EDL tools, `QC_SDM636.bin` research, backup/verify, write validation | **Read, Backup & Bounded 4 KiB Write/Restore Verified** |
| [`KontikiOS/kernel`](https://github.com/KontikiOS/kernel) | Experimental Linux `6.12` bring-up, review DTS, kernel config, RAM-boot probe builders | **M2 In Progress** (device `start_kernel` entry verified; `/init` blocked at `05c6:900e`) |

---

## Realistic Roadmap

| Milestone | Scope | Current Reality |
|---|---|---|
| **M0 — Hardware Discovery** | Read-only ADB inventory, DT/sysfs/kernel config, static E-Ink/framework trace | **Done** (`hw-discovery`) |
| **M1 & EDL Recovery** | Signed OTA verification, recovery rebuild, EDL Sahara/Firehose read, full backup, local write/restore test | **Read/Backup & Local Write/Restore Done** (`Full Device Restore` & PCB test points `UNVERIFIED`) (`edl-discovery`) |
| **M2 — Headless RAM Probe** | Unsigned legacy v0 `fastboot boot`, reach `/init` PID 1 & USB NCM SSH with storage/panel disabled | **In progress:** Reached `start_kernel` entry on hardware (`26.26 s` return); full `/init` hit `05c6:900e` (`kernel`) |
| **M3 — Stock / Mainline E-Ink & Input** | Resolve `ED078KH4` WBF/VCOM/HV power sequence (`MAX17135`/`TC358762`), grayscale refresh, `fts_ts`, `LM3630A`, Hall sensor | Planned (blocked by M2 & hardware HV review) |
| **M4 — Power & Wireless** | Passive power baseline, real suspend/resume, Hall wake, `WCN3990` Wi-Fi/BT via `qrtr`/`rmtfs` | Planned |
| **M5 — Mainline Platform Polish** | Complete SDM636 Kon-Tiki 2 DTS, standard Debian `systemd`/`udev`, USB dev mode | Planned |
| **M6 — Release & `konctl`** | Fail-safe installer, cryptographic verification, non-GPT-altering rollback, stock restore verification | Blocked until recovery infrastructure & `Full Device Restore` are verified |

Detailed documentation: [Proposed Architecture](docs/architecture/proposed-architecture.md) · [Roadmap](docs/milestones/ROADMAP.md) · [Debian 13 Feasibility](docs/research/debian-feasibility.md) · [External Projects](docs/research/external-projects.md) · [Sources](docs/research/sources.md) · [Open Questions](docs/research/unknowns.md).

## Licensing

Original architecture documents and notes in `KontikiOS/kontikios` do not yet carry a repository-wide `LICENSE` file (owner decision pending; `MIT` or `CC-BY-SA-4.0` is recommended for documentation). Individual subsystem repositories follow their component requirements (e.g. `GPL-2.0-only` on Linux DTS in `KontikiOS/kernel`).
