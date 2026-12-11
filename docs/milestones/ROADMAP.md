# Дорожная карта

Главная цель — нативный Debian через временный `fastboot boot`. Владелец
согласовал RAM-пробы без записи; постоянные изменения требуют отдельного
согласия. EDL и Magisk не блокируют M2. Выполнение — по [протоколу M2](M2-ram-bringup.md).

| Этап | Результат и условие выхода |
|---|---|
| **M0 Discovery** | Read-only инвентарь, live DT/конфиг, on-device E-Ink static chain, source/recovery evidence и неизвестные. См. [отчёт](M0-report.md). |
| **M1 Recovery, параллельно** | [Подпись OTA, stock RAM boot, штатное меню recovery и возврат из EDL без programmer](M1-report.md) подтверждены. EDL-чтение и Magisk необязательны. Малый бэкап можно снять из собственного Linux при успехе M2; восстановление повреждённой flash не проверено. |
| **M2 Headless RAM prototype** | [Stock fastboot принял образ, но штатное ядро стартовало Android с `skip_initramfs`](M2-ram-bringup.md). Mainline 6.12 со встроенным `/init` и Debian 13 ARM64 `dash` прошёл QEMU. Следующий аппаратный этап — собственный DTS, подтверждение `/init` через USB NCM и штатный возврат; затем root shell и Debian userspace на плате. |
| **M3 Stock E-Ink/input** | Pin panel-specific LUT, восстановленный UAPI и последовательность питания, подтверждённый минимальный grayscale update и completion, затем touch/light/cover; только под контролем и после независимого ревью HV. |
| **M4 Power/radio** | Passive baseline, повторяемые suspend/resume и wake от крышки, безопасный frontlight restore, USB dev mode; firmware/daemon closures для Wi‑Fi/BT; сравнение энергопотребления. |
| **M5 Mainline** | DTS Kon‑Tiki 2, отдельный bring-up kernel от Glassine/upstream, headless → PM/input → panel/DRM → wireless/optional DSP; стандартный Debian systemd/udev и регрессии. Исходники и офлайн tests можно начинать параллельно M2–M4. |
| **M6 Release engineering** | Повторяемые builds, подписанные артефакты и сборочный manifest, измеримые thresholds/CI, согласованный installer и подтверждённый recovery на запасном устройстве. |
