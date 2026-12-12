# Дорожная карта

Главная цель — нативный Debian через временный `fastboot boot`. Владелец
согласовал RAM-пробы без записи; постоянные изменения требуют отдельного
согласия. EDL и Magisk не блокируют M2. Выполнение — по [протоколу M2](M2-ram-bringup.md).

| Этап | Результат и условие выхода |
|---|---|
| **M0 Discovery** | Read-only инвентарь, live DT/конфиг, on-device E-Ink static chain, source/recovery evidence и неизвестные. См. [отчёт](M0-report.md). |
| **M1 Recovery, параллельно** | [Подпись OTA, stock RAM boot, штатное меню recovery и возврат из EDL без programmer](M1-report.md) подтверждены. EDL-чтение и Magisk необязательны. Малый бэкап можно снять из собственного Linux при успехе M2; восстановление повреждённой flash не проверено. |
| **M2 Headless RAM prototype** | [На BOOX `start` с маркером на входе в `start_kernel` вернул Android за 26.26 с](M2-ram-bringup.md). `/init` и Debian 13 ARM64 `dash` проверены только в QEMU. [План M2](#план-m2). |
| **M3 Stock E-Ink/input** | Pin panel-specific LUT, восстановленный UAPI и последовательность питания, подтверждённый минимальный grayscale update и completion, затем touch/light/cover; только под контролем и после независимого ревью HV. |
| **M4 Power/radio** | Passive baseline, повторяемые suspend/resume и wake от крышки, безопасный frontlight restore, USB dev mode; firmware/daemon closures для Wi‑Fi/BT; сравнение энергопотребления. |
| **M5 Mainline** | DTS Kon‑Tiki 2, отдельный bring-up kernel от Glassine/upstream, headless → PM/input → panel/DRM → wireless/optional DSP; стандартный Debian systemd/udev и регрессии. Исходники и офлайн tests можно начинать параллельно M2–M4. |
| **M6 Release engineering** | [Safety, Recovery & Installation](../architecture/proposed-architecture.md#safety-recovery--installation): воспроизводимые builds и криптографическая проверка, совместимость и проверенный бэкап до fail-safe установки, защищённые области, восстанавливаемые обновления и документированный stock restore. Исследовать Rust CLI `konctl` и rollback rootfs без изменения GPT. Публичный стабильный релиз — только после проверки установщика и инфраструктуры восстановления. |

## План M2

1. **Готово на хосте:** воспроизведены `pre-sctlr` и `sctlr-roundtrip`;
   на BOOX в обоих порядках `getvar` отказал второй запрос отдельного клиента.
2. **Готово на хосте:** [проверка двух `getvar` одним клиентом](M2-handoff.md)
   прошла 11 локальных TCP-сценариев и 5 проверок вывода Bash.
3. **BOOX, 12 декабря:** с запретом LPM до подключения Fastboot оба
   `getvar` прошли вместе. В отдельных сеансах `roundtrip`, `noi` и `noc` приняты,
   за 75 с не вернулись. После каждого Power штатный Android подтверждён.
   `nom` без включения трансляции вернул Android за 26.18 с без Power.
   [ng0](M2-ram-bringup.md#раннее-чтение-bss-diag-idmap-ng0-v4) исключил
   раннее чтение BSS и вернул Android за 26.68 с с проверкой включения MMU.
   Значение байта на BOOX неизвестно. `pre-ret` после штатных `ic iallu`
   и барьеров вернул Android за 25.29 с, `post-ret` с маркером на адресе
   возврата из `__enable_mmu` — за 26.22 с. `post-map` после возврата
   из `__pi_early_map_kernel` — за 25.21 с, `high` на входе в
   `__primary_switched` — за 26.28 с. Это не доказывает успешный поиск
   `/chosen`. [start](M2-ram-bringup.md#вход-в-start_kernel-diag-ng0-start-v4)
   на входе в `start_kernel` вернул Android за 26.26 с; тело функции
   не выполнялось. Старые образы не повторять.
4. **Восстановление Android:** полный RAM-образ `diag-ng0-init-v4`
   принят 2026-12-12 в 15:53:51 UTC, но за 170 с Android не вернулся;
   наблюдался USB `05c6:900e`. Запрошен Power. До подтверждения штатного
   Android по ADB аппаратные пробы остановлены. Образ не повторять;
   причина и исполнение `/init` неизвестны.
5. **Выход M2 на BOOX:** собственный `/init` (PID 1, UID 0), NCM
   `1d6b:0104`, HTTP `192.168.249.2:8080`, автовозврат через 100 с и ADB.
