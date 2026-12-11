# Debian 13 ARM64: реально совместимые уровни

## glibc и systemd — отдельно

**VERIFIED_SOURCE**: Debian 13 (`trixie`) поставляет glibc 2.41 и systemd 257,
arm64 поддерживается; штатное ядро Debian — серия 6.12, а не указание
минимума для каждого userspace binary ([release notes](https://www.debian.org/releases/trixie/release-notes/),
[libc6](https://packages.debian.org/trixie/libc6),
[systemd](https://packages.debian.org/trixie/systemd)).
В проверенном `libc6_2.41-12+deb13u5_arm64.deb` `readelf -n` на `libc.so.6`
показал GNU ABI note **Linux 3.7.0**; совпадает с
[`arch_minimum_kernel` для AArch64](https://github.com/bminor/glibc/blob/glibc-2.41/sysdeps/unix/sysv/linux/aarch64/configure.ac).
Это baseline glibc, не доказательство работы всех пакетов на stock SoC,
наличия syscalls, применимости Bionic, поддержки контейнеров или работы apt/sshd.
**INFERRED**: ARM64 ELF + stock 4.4.194 подходят для пользовательского
smoke test glibc/minimal chroot. BTI/PAC в ELF note не означает, что приложение
требует LSE; проверять конкретный toolchain, не задавать `-march=armv8.1-a+lse`.

**VERIFIED_SOURCE**: upstream [`systemd v257 README`](https://github.com/systemd/systemd/blob/v257/README#L31)
задаёт минимум 3.15, рекомендует ≥5.4 и требует `DEVTMPFS`, `FHANDLE` и др.;
[`v257 NEWS`](https://github.com/systemd/systemd/blob/v257/NEWS#L54)
требует осознанного force для legacy/hybrid cgroup v1. Не смешивать с
требованиями v258+. V257 ожидает новые возможности по отдельности: cgroup v2
pids от 4.5, cgroup namespaces от 4.6, cgroup BPF от 4.10/4.15, PSI от 4.20,
надёжные pidfd и рекомендуемый baseline от 5.4.

| Проверка | Stock ONYX (**VERIFIED_DEVICE**, конфиг) | Следствие (**INFERRED**) |
|---|---|---|
| `DEVTMPFS` и `FHANDLE` | оба `n` | Не выполнять штатный bring-up на systemd+udev; временно минимальный init, статические dev nodes/проверенный hotplug; затем rebuild/mainline. |
| inotify/epoll/timerfd/signalfd, UNIX, proc/sysfs | `y`; `SYSFS_DEPRECATED=n` | Базовые POSIX/udev предпосылки частично есть. |
| namespaces / BPF / cgroups | `NET_NS=y`; USER/PID/UTS off; cgroup2 зарегистрирован, Android v1; PIDS, MEMCG, BPF syscall off | Контейнеры, unit isolation, BPF и memory/pid limits не обещать. Даже принудительная legacy hierarchy не устраняет DEVTMPFS/FHANDLE. |
| seccomp/ACL/tmpfs | filter on, tmpfs xattr/ACL on, ext4 ACL off | Выбирать минимальные сервисы, отдельно тестировать unit policies и storage ACL. |
| Firmware/network | fallback firmware helper, `ANDROID_PARANOID_NETWORK=y` | Владение network GIDs и драйверные firmware paths проверять; root-run SSH не означает работоспособность непривилегированных процессов. |

Точный результат загрузки Debian PID 1/udev, glibc syscall fallback
(`statx`, `execveat`, `getrandom`, clocks, pthread/futex, `getdents64`),
APT TLS/GPG и SSH key-only **UNKNOWN**: M0 не выполнял ARM64 binaries
и не запускал Debian на устройстве. После gate: воспроизвести на host QEMU
arm64 rootfs/install/test, затем на устройстве в RAM/без изменения Android;
QEMU не заменяет тест на старом vendor kernel.

## Четыре пути

| Вариант | Реализуемость / изменения | Оборудование, Android, энергия | Риски и трудоёмкость |
|---|---|---|---|
| **A. chroot** | **INFERRED**: полезен как smoke test, нужен законно подтверждённый privileged chroot в M1 или host/QEMU аналог, не запускает полноценный PID 1 | Android сохраняет display/PM/BT и потребление, Debian как userspace, APT/SSH ограничены окружением | Низкая–средняя; не производственный вариант, не проверяет recovery, EPD ABI, suspend и device policy |
| **B. нативный stock kernel** | **INFERRED**: первый headless prototype — минимальный init/initramfs; точно определённый boot/rollback | USB SSH, eMMC, input и light вероятны; display LUT, power, radio неизвестны; меньше Android, не доказано меньше mW | Средняя–высокая; no devtmpfs/FHANDLE, подписанные модули, EOL 4.4, boot boundary, аппаратный ABI |
| **C. stock + необходимые vendor daemons** | **INFERRED**: только если B изолировал зависимость | Мост Bionic/VNDK29 для radio/DSP либо vendor-specific setup; power оценивать отдельно, не считать добавление Android бесплатным | Высокая: сервисное замыкание, лицензия, old kernel, sandbox limitations, воспроизводимость |
| **D. mainline/downstream-current** | **INFERRED**: лучший конечный путь, отдельная board DTS + Glassine patches/firmware, затем upstream | Debian systemd/udev, upstream tooling, native engine. Display, Hall, radio, suspend и sound — этапы | Высокая: ни одного verified boot на Kon‑Tiki 2, критичны панель и безопасное питание; не прошивать donor board |

### Матрица аппаратной совместимости (гипотеза для порта)

`Android` = фактический stock exposure, `проба` = M1+; все оценки Debian
**INFERRED**, не рабочий порт.

| Узел | A — Android сохраняется | B — stock native | C — compatibility | D — mainline |
|---|---|---|---|---|
| CPU/RAM/eMMC | хост Android | kernel, отдельный rootfs | как B | SDM636 code, своя DTS и storage regulators |
| USB/SSH | поверх Android | prior NCM на UDC, потом SSH | как B | DWC3/USB gadget; проверить PHY, wake/resume |
| Тач/кнопки | Android input | evdev | как B | FocalTech variant не Cypress Note Air |
| Hall/light/charger | Android policy | evdev & backlight, PMIC data | как B | board GPIO, две строки, charger/FG |
| E-Ink | ONYX Framework | ABI SEPDC + LUT, critical blocker | узкий fallback, доказать необходимость | DRM link + software engine + panel LUT |
| GPU | KGSL | не нужен для MVP | gralloc/HWC complex | Adreno/A5xx firmware, после CPU renderer |
| Wi‑Fi/BT | Android HAL | firmware+startup unknown | возможно набор vendor daemons | ath10k / Bluetooth + firmware/QRTR, probe |
| Audio/sensors | Android HAL | peripheral, отложить | вероятен DSP closure | stubs пока не проверены |
| Suspend/resume | Android unchanged | function unknown | vendor зависимости unknown | проверять PSCI/CPR/wake/panel independently |

Порядок: host reproducibility и [разрешённый RAM-only M2](../milestones/M2-ram-bringup.md)
независимо от Android root/EDL → B как короткий headless/ABI этап → C только
для доказанной зависимости → D параллельно как целевой стек. A необязателен.
Не тратить M1 на воспроизведение Android Framework или замену загрузчика.
