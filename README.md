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
> - **Verified on hardware (`VERIFIED_DEVICE`):** Linux 6.12 booted from RAM, ran `/init` as PID 1 and served HTTP over USB NCM in the `maskinit` probe (`kernel`). It returned automatically to stock Android. M0/M1 discovery, EDL backup and bounded write/restore were verified separately.
> - **Not yet verified on physical hardware:** SSH, native Debian rootfs, E-Ink refresh (`ED078KH4`), touchscreen/frontlight/Hall cover drivers, suspend, Wi-Fi/BT, `konctl`, and apps. The Debian 13 `dash` smoke test ran in **QEMU `virt` only**.
> - **Userspace integration (`userspace` branch, `VERIFIED_OFFLINE` only):** SDK/KonShell/KonSettings, Linux HAL, `konctl` transactional installer (file backend) and rootfs builder are integrated in one workspace with passing host tests and reproducible ARM64 musl builds. Real DRM presentation and suspend remain `BLOCKED`; no block-device writer exists. See [Userspace Integration](docs/architecture/userspace-integration.md).

---

## Fundamental Safety Invariant

**KontikiOS preserves the factory Qualcomm boot chain untouched:**
- Primary Boot Loader (**PBL**), **XBL** / **XBLBAK**, **ABL**, **stock recovery**, **primary and backup GPTs**, **RPMB**, **eFuse**, **`modem*`**, and **device calibration partitions** (`onyxconfig`, `persist`, `fsg`/`fsc`, `ddr`) must remain unmodified.
- OS bring-up uses temporary RAM-only `fastboot boot` probes while boot/recovery/bootloader partitions stay intact.
- Public end-user installation is prohibited until off-host recovery backups, protected critical LBA ranges, recoverable updates, and hardware-tested stock restoration are fully verified.

---

## Native SDK & Simulator (Vertical Prototype)

The `userspace` integration branch carries a host-testable native userspace
stack for KontikiOS (SDK + Linux HAL + transactional installer in one Cargo
workspace; provenance, subsystem status and the offline validation report:
[Userspace Integration](docs/architecture/userspace-integration.md)):

- `kon-hal` — backend-independent display, touch, frontlight, power and battery traits
- `kon-render` — Gray8 framebuffer, clipping stack, TrueType text (bundled DejaVu, Cyrillic/Unicode), dirty rectangles, dithering, PNG
- `kon-ui` — retained Button/Label/IconButton/ListView/ScrollView/Slider/Dialog/StatusBar, layout and theme
- `kon-sdk` — public `App` interface, snapshot-based `AppContext`, event/refresh contract
- `kon-host` — backend-neutral event loop, pointer/wake rules, virtual HAL devices and refresh stats
- `kon-hal-linux` — native-Linux backend prototype: evdev input discovery/decoding, sysfs frontlight/battery, mock DRM/KMS adapter (real presentation BLOCKED, suspend unsupported); see [`crates/kon-hal-linux/LINUX_HAL.md`](crates/kon-hal-linux/LINUX_HAL.md)
- `kon-sim` — desktop simulator: mouse-as-touch, PGM screenshots, damage overlay
- `kon-sim-web` — browser simulator: HTTP + WebSocket, damage-only pixel patches
- `kon-cli` — shared desktop/web/headless runner for applications
- `kon-shell` — minimalist E-Ink home screen: library, recently opened, apps list, battery, quick frontlight, system navigation and embedded reader/settings
- `kon-settings` — settings app exercising the virtual frontlight/power/battery HAL, with reset confirmation dialog
- `kon-demo` — event-driven reading demo

```sh
# Desktop window (needs X11/Wayland)
cargo run -p kon-shell           # shell home screen
cargo run -p kon-demo            # 936x702 view of the 1872x1404 panel
cargo run -p kon-demo -- --scale 1

# Browser simulator (works on a headless laptop)
cargo run -p kon-shell -- --web            # http://127.0.0.1:7800/
cargo run -p kon-settings -- --web --port 7801
cargo run -p kon-demo -- --web --port 7802
cargo run -p kon-demo -- --web --bind 0.0.0.0 --port 7800 --token s3cret

# One frame, no window and no server
cargo run -p kon-shell -- --headless --out home.png        # or .pgm
cargo run -p kon-settings -- --headless --out settings.png

# ARM64 (Debian 13) static binaries: web simulator + headless, no X11
# (the rustup toolchain must precede any distro rustc in PATH, otherwise
# the script fails early: no musl std for the distro rustc)
rustup target add aarch64-unknown-linux-musl
./scripts/build-arm64.sh
./scripts/check-arm64-repro.sh   # offline double-build bit-identity check

cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace          # SDK, simulators, Linux HAL and konctl
```

Desktop keys: left mouse = touch, `S` = PGM screenshot, `D` = damage overlay,
`F` = full refresh, `P` = sleep/wake, `B` = back, `Q`/`Esc` = quit.

The web UI shows the virtual panel, Power/Back, cold and warm frontlight
sliders, battery state, zoom, damage visualization, a forced full refresh, PNG
download and refresh statistics. It defaults to loopback; from another machine
use SSH forwarding (`ssh -L 7800:127.0.0.1:7800 <user>@<laptop>`) or set
`--token` before exposing a bind address.

Screenshots of the main shell screens live in [`docs/screenshots/`](docs/screenshots/):
home, library, applications, reader, settings and the reset dialog.

This is a host-only prototype: it does not touch the device, a kernel E-Ink
driver or waveform hardware. It includes no EPUB/PDF parser; shell books are
plain-text samples. Fonts are bundled DejaVu Sans/Serif under their original
license (`crates/kon-render/fonts/LICENSE-DejaVu.txt`).

See [Native SDK Architecture](docs/architecture/native-sdk.md) and
[Userspace Integration: architecture, status & validation](docs/architecture/userspace-integration.md).

---

## Repositories in [`KontikiOS`](https://github.com/KontikiOS)

| Repository | Scope & Purpose | Current State |
|---|---|---|
| [`KontikiOS/kontikios`](https://github.com/KontikiOS/kontikios) | System architecture, Debian compatibility, roadmap, and safety invariants | Active architecture & planning |
| [`KontikiOS/hw-discovery`](https://github.com/KontikiOS/hw-discovery) | Hardware specs, DT census, partition map, OTA/E-Ink reverse engineering, M0/M1 tools | **M0 & M1 Complete** (`VERIFIED_DEVICE` / `VERIFIED_SOURCE`) |
| [`KontikiOS/edl-discovery`](https://github.com/KontikiOS/edl-discovery) | Qualcomm Sahara/Firehose EDL tools, `QC_SDM636.bin` research, backup/verify, write validation | **Read, Backup & Bounded 4 KiB Write/Restore Verified** |
| [`KontikiOS/kernel`](https://github.com/KontikiOS/kernel) | Experimental Linux `6.12` bring-up, review DTS, kernel config, RAM-boot probe builders | **Headless RAM boot verified** (`/init` + USB NCM/HTTP; SSH pending) |

---

## Realistic Roadmap

| Milestone | Scope | Current Reality |
|---|---|---|
| **M0 — Hardware Discovery** | Read-only ADB inventory, DT/sysfs/kernel config, static E-Ink/framework trace | **Done** (`hw-discovery`) |
| **M1 & EDL Recovery** | Signed OTA verification, recovery rebuild, EDL Sahara/Firehose read, full backup, local write/restore test | **Read/Backup & Local Write/Restore Done** (`Full Device Restore` & PCB test points `UNVERIFIED`) (`edl-discovery`) |
| **M2 — Headless RAM Probe** | Unsigned legacy v0 `fastboot boot`, reach `/init` PID 1 & USB NCM SSH with storage/panel disabled | **Verified on device:** PID 1 and HTTP over NCM; Android returned after the watchdog. SSH pending (`kernel`). |
| **M3 — Stock / Mainline E-Ink & Input** | Resolve `ED078KH4` WBF/VCOM/HV power sequence (`MAX17135`/`TC358762`), grayscale refresh, `fts_ts`, `LM3630A`, Hall sensor | Planned; panel power sequence still needs hardware review |
| **M4 — Power & Wireless** | Passive power baseline, real suspend/resume, Hall wake, `WCN3990` Wi-Fi/BT via `qrtr`/`rmtfs` | Planned |
| **M5 — Mainline Platform Polish** | Complete SDM636 Kon-Tiki 2 DTS, standard Debian `systemd`/`udev`, USB dev mode | Planned |
| **M6 — Release & `konctl`** | Fail-safe installer, cryptographic verification, non-GPT-altering rollback, stock restore verification | Blocked until recovery infrastructure & `Full Device Restore` are verified |

Detailed documentation: [Proposed Architecture](docs/architecture/proposed-architecture.md) · [Roadmap](docs/milestones/ROADMAP.md) · [Debian 13 Feasibility](docs/research/debian-feasibility.md) · [External Projects](docs/research/external-projects.md) · [Sources](docs/research/sources.md) · [Open Questions](docs/research/unknowns.md).

### Storage Bring-Up & Installation Architecture
- [eMMC Bring-Up (`EMMC_BRINGUP.md`)](docs/storage/EMMC_BRINGUP.md) — SDM636 SDHCI mapping, clocks/regulators/OPPs, TLMM `gpio-reserved-ranges` dependency, and Linux 6.12 compile verification
- [Storage Safety (`STORAGE_SAFETY.md`)](docs/storage/STORAGE_SAFETY.md) — Fail-closed `CONFIG_MMC_RO_GUARD` design, ioctl/discard/journal bypass analysis, and boundaries
- [Rootfs Architecture (`ROOTFS_ARCHITECTURE.md`)](docs/storage/ROOTFS_ARCHITECTURE.md) — Kon-Tiki 2 48-partition GPT evaluation, recovery dependencies, and non-GPT A/B rootfs options
- [Installation Design (`INSTALLATION_DESIGN.md`)](docs/storage/INSTALLATION_DESIGN.md) — 9-stage `konctl` architecture and explicit LBA/LUN write allowlist
- [Recovery & Rollback (`RECOVERY_AND_ROLLBACK.md`)](docs/storage/RECOVERY_AND_ROLLBACK.md) — Double-buffered A/B fallback, power-loss behavior, and stock Android restoration
- [Hardware eMMC RO Runbook (`HARDWARE_EMMC_RO_RUNBOOK.md`)](docs/storage/HARDWARE_EMMC_RO_RUNBOOK.md) — Reproducible procedure for the first physical RAM-only read-only eMMC probe
- [`tools/konctl/`](tools/konctl/README.md) — Offline Rust tooling in the root workspace (`cargo test -p konctl`: identity, GPT, allowlist, backup, image, preflight, A/B state machine, transactional installer on a regular-file backend with fault injection and recovery, reproducible rootfs builder; no block-device writer exists)
- [Userspace Integration](docs/architecture/userspace-integration.md) — `userspace` branch provenance (sdk-bootstrap + QA + Linux HAL + installer), subsystem status (`VERIFIED_OFFLINE` vs `BLOCKED` DRM/suspend), FileBackend symlink review, and the full offline validation report
- **Wireless Bring-Up (`docs/wireless/` & `configs/wireless/`):** [Wireless Bring-Up](docs/wireless/WIRELESS_BRINGUP.md) · [Wireless Hardware Map](docs/wireless/WIRELESS_HARDWARE_MAP.md) · [Firmware Requirements](docs/wireless/FIRMWARE_REQUIREMENTS.md) · [Validation Runbook](docs/wireless/WIRELESS_VALIDATION_RUNBOOK.md) · [Debian 13 Wireless Configs](configs/wireless/README.md).

## Licensing

Original documentation in `KontikiOS/kontikios` is licensed under
**CC-BY-SA-4.0**; see [`LICENSE`](LICENSE). The Rust crates in this
repository (SDK, simulators, Linux HAL and `tools/konctl`) are source code
under the MIT license. Third-party works and firmware are not relicensed by this
notice. Kernel DTS/config and host utilities are licensed separately in their
respective repositories.
