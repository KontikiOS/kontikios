# KontikiOS — Project Rules & Architectural Invariants

*(Translated from the original `KonOS` project rules; internal identifiers such as `konctl`, `kon-epdd`, `kon-powerd`, `kon-sdk`, `KonSDK`, `KonRender`, and `KonSync` remain intentionally preserved.)*

- **Fundamental Safety Invariant:** Keep the factory **Qualcomm PBL, XBL, XBLBAK, ABL, stock recovery, primary & backup GPTs, RPMB, eFuse, `modem*`, and calibration partitions unmodified**. Bootloader replacement is strictly out of scope unless a technical blocker is proven and explicitly approved by the device owner.
- **Privacy & Repository Hygiene:** Keep raw captures, device dumps, private logs, decompilations, and proprietary firmware (`LICENSE_RESTRICTED`) strictly outside Git in `artifacts/`. Commit only documentation, source code, tests, and sanitized derivatives (never serials, MACs, `/data`, keys, or credentials).
- **Verification Discipline:** Strictly separate `VERIFIED_DEVICE`, `VERIFIED_SOURCE`, `COMMUNITY_REPORTED`, `INFERRED`, and `UNKNOWN`, and always separate QEMU emulation from physical hardware proof.
- **RAM-Only Bring-Up Rule:** Initial Linux experiments boot strictly from RAM via `fastboot boot` with storage (`CONFIG_BLOCK=n`, `CONFIG_MMC=n`, disabled `sdhc_*`) and display (`mdss`) disabled until userspace `/init` and diagnostics are verified.
- **Public Release Gate:** No public release installer may ship until fail-safe device compatibility checks, verified off-host backups, reproducible builds, integrity checks, protected critical storage ranges, recoverable Debian rootfs updates (without altering stock GPT), and documented stock restoration are experimentally verified on hardware.
- **Licensing:** Original documentation in this repository is CC-BY-SA-4.0. Other KontikiOS repositories define separate source-code licenses; never imply that these licenses cover vendor firmware, third-party binaries, or cited upstream work.
