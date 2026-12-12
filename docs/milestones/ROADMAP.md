# KontikiOS Roadmap

Goal: Native **Debian 13 ARM64** for the **ONYX BOOX Kon-Tiki 2** while preserving the stock Qualcomm boot chain (`PBL`/`XBL`/`ABL`/stock `recovery`/`GPT`). Hardware tests run strictly RAM-only via `fastboot boot` until recovery infrastructure is proven.

| Milestone | Scope & Current State | Exit Criteria |
|---|---|---|
| **M0 — Discovery** | **Done** (`2026-12-11`) in [`hw-discovery`](https://github.com/KontikiOS/hw-discovery/blob/main/docs/milestones/M0-report.md) | Read-only DT, kernel config, eMMC map, static E-Ink/Android dependency audit |
| **M1 & EDL Recovery** | **Read, Backup & Local 4 KiB Write/Restore Done** (`2026-12-12`) in [`hw-discovery` M1](https://github.com/KontikiOS/hw-discovery/blob/main/docs/milestones/M1-report.md) & [`edl-discovery`](https://github.com/KontikiOS/edl-discovery) | Signed OTA verification, full LUN 0 + `boot0`/`boot1` backup, bounded `<program>` persistence verified. `Full Device Restore` & PCB test points remain `UNVERIFIED`. |
| **M2 — Headless RAM Prototype** | **In progress** in [`kernel`](https://github.com/KontikiOS/kernel/blob/main/docs/milestones/M2-ram-bringup.md) | Hardware reached **`start_kernel` entry** (`diag-ng0-start-v4` returned in `26.26 s`); full `/init` (`diag-ng0-init-v4`) hit `05c6:900e` at `t=89.88 s` (needs post-`start_kernel` isolation). Goal: live PID 1 `/init`, USB NCM (`1d6b:0104`), `100 s` clean reboot. |
| **M3 — E-Ink Display & Input** | **Planned** (not started) | Verified `ED078KH4` WBF/thermal/VCOM contract & `MAX17135`/`TC358762` power sequence, minimal grayscale refresh + completion, `fts_ts` touch, `LM3630A` frontlight, `onyx-hall` |
| **M4 — Power & Wireless** | **Planned** (not started) | Passive dark current baseline, repeatable suspend/resume, cover wake, frontlight restore, `WCN3990` Wi-Fi/BT via `qrtr`/`rmtfs`/`pd-mapper` |
| **M5 — Mainline Platform** | **Planned** (not started) | Clean Kon-Tiki 2 DTS + `363cd2b81cfd` / downstream fixes, standard Debian `systemd`/`udev` + `kon-display` / `kon-powerd` / `kon-sdk` / `kon-apps` |
| **M6 — Release Engineering (`konctl`)** | **Planned / Blocked on recovery** | Fail-safe `konctl` installer, hardware-verified `Full Device Restore`, recoverable rootfs updates without modifying GPT, signed builds |
