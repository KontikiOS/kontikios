# Debian 13 ARM64 Feasibility Analysis

## `glibc` vs. `systemd` Compatibility Baseline (`VERIFIED_SOURCE`)

Debian 13 (`trixie`) ships **`glibc 2.41`** and **`systemd 257`** for `arm64` (default Debian kernel `6.12` — distinct from minimum userspace runtime floors; see [Trixie Release Notes](https://www.debian.org/releases/trixie/release-notes/), [libc6](https://packages.debian.org/trixie/libc6), [systemd](https://packages.debian.org/trixie/systemd)):

- **`libc6_2.41-12+deb13u5_arm64.deb`:** `readelf -n` on `libc.so.6` reports GNU ABI note **Linux `3.7.0`** (matching [`arch_minimum_kernel`](https://github.com/bminor/glibc/blob/glibc-2.41/sysdeps/unix/sysv/linux/aarch64/configure.ac)). Baseline `dash`/`libc6` binaries are compatible with ARMv8 baseline (`-march=armv8.1-a+lse` must **not** be forced since `atomics` is absent on SDM636).
- **`systemd v257`:** [Upstream `README`](https://github.com/systemd/systemd/blob/v257/README#L31) requires kernel `>= 3.15` (`>= 5.4` recommended) and mandates **`DEVTMPFS`** and **`FHANDLE`** (`v257 NEWS` restricts legacy `cgroup v1`; `pids` needs `>= 4.5`, cgroup namespaces `>= 4.6`, cgroup BPF `>= 4.10`/`4.15`, `PSI` `>= 4.20`).

| Kernel Feature Check | Stock `4.4.194` (`VERIFIED_DEVICE`) | Implication (`INFERRED`) |
|---|---|---|
| `DEVTMPFS` & `FHANDLE` | **Both `n`** | Stock kernel cannot run standard Debian `systemd + udev`; requires minimal static `/init` first or mainline kernel. |
| `inotify`/`epoll`/`timerfd`/`signalfd`, `proc`/`sysfs` | `y` (`SYSFS_DEPRECATED=n`) | Basic POSIX event primitives present. |
| Namespaces / BPF / Cgroups | `NET_NS=y`; `USER_NS`, `PID_NS`, `UTS_NS`, `PIDS`, `MEMCG`, `BPF` off; `cgroup2` registered, Android uses v1 | Rootless/full containers and resource-isolated `systemd` units unavailable on `4.4.194`. |
| `seccomp` / `tmpfs` ACLs | `SECCOMP_FILTER=y`, `tmpfs` xattr/ACL `y`, `ext4` ACL off | Minimal services only; verify ACL expectations explicitly. |
| `ANDROID_PARANOID_NETWORK=y` | Enabled | Must test non-root network GID ownership on stock `4.4` (root SSH does not prove non-root networking). |

## Four Integration Paths Evaluated (`INFERRED`)

| Path | Feasibility & Mechanics | Hardware & Power | Assessment |
|---|---|---|---|
| **A. Android `chroot`** | Requires privileged shell; cannot test real PID 1 | Retains Android display/PM/BT | Useful only for quick binary smoke checks, not a KontikiOS product path. |
| **B. Native userspace on stock `4.4.194`** | Minimal static `/init` in RAM/rootfs; signed `.ko` enforcement (`MODULE_SIG_FORCE=y`) | USB SSH/eMMC/input/frontlight plausible; E-Ink ABI & radio closures hard; EOL `4.4` | Short-term fallback probe path only if mainline delays occur. |
| **C. Stock kernel + selected vendor daemons** | Requires narrow Bionic/VNDK29 bridge | Only if a specific radio/DSP blob proves impossible natively | High maintenance/licensing friction; strictly conditional last resort. |
| **D. Mainline `6.12+` + board DTS (`GlassineOS` baseline)** | Full Debian `systemd`/`udev`, native DRM/EPDC engine | Full hardware bring-up required (display LUT/power, Hall, Wi-Fi/BT, suspend) | **Selected primary target for KontikiOS** (`KontikiOS/kernel`). |

See [`M2-ram-bringup.md`](https://github.com/KontikiOS/kernel/blob/main/docs/milestones/M2-ram-bringup.md) for current mainline RAM-only status and QEMU Debian `dash`/`syscall_smoke` results.
