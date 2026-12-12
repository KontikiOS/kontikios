# Evidence Criteria, Sources & Local Artifacts

## Evidence Classification

| Tag | Meaning |
|---|---|
| `VERIFIED_DEVICE` | Directly observed on the inspected ONYX BOOX Kon-Tiki 2 (`Kon_Tiki2`, `3.3.2-mc` build `13752`), including verified static analysis of files pulled from it. Not a guarantee across other revisions. |
| `VERIFIED_SOURCE` | Directly inspected in upstream source code, official specification, signed OTA, or package binary metadata. |
| `COMMUNITY_REPORTED` | Reported by community developers or external users; not independently reproduced here. |
| `INFERRED` | Engineering conclusion or hypothesis derived from verified facts, unconfirmed experimentally on target hardware. |
| `UNKNOWN` | No direct evidence yet or probe denied access. |

## Private Local M0/M1 Artifact Index (Gitignored)

All `artifacts/` directories remain strictly local and gitignored. In M0, `commands.jsonl` records exact `argv`, UTC timestamp, host exit code, transform notes, and `.stderr` for every read-only ADB command.

- `artifacts/raw/20261211T101653Z/` (plus supplements `102004Z`, `103229Z`, `104239Z`, `104456Z`, `104901Z`): device identity (`identity.txt`), CPU/PMIC/mem (`soc.txt`, `sample-{a,b}.txt`), storage map (`storage.txt`), allowlisted DT `compatible` census (`dt-targets.txt`), display/input/power/VINTF/process inventories, `/proc/config.gz`, and selected stock `system`/`vendor` binaries (never `/data`, serials, or MACs).
- `artifacts/analysis/m0/{derived,final-derived,jadx,elf,ota}`: offline partition geometry, JADX 1.5.7 / `llvm-objdump` analysis (`ViewUpdateHelper`, `SDMDevice`, `libsurfaceflinger.so`), and OTA `vmlinux.elf` reconstruction via `vmlinux-to-elf` (`kallsyms` symbol recovery for `epdc_ioctl`, `onyx_epdc_init_wavefw`).
- Public host verification workflows (`inspect_ota.py`, `inspect_boot.py`, `rebuild_stock_recovery.py`) live in [`KontikiOS/hw-discovery`](https://github.com/KontikiOS/hw-discovery); EDL provenance and backups live in [`KontikiOS/edl-discovery`](https://github.com/KontikiOS/edl-discovery).

See [External Projects](external-projects.md) for pinned external repository commits and [Debian Feasibility](debian-feasibility.md) for Debian 13 `libc6` / `systemd` source checks.
