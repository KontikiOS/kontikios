# Дорожная карта

План **INFERRED**; аппаратные тесты после M0 требуют нового отдельного
разрешения и выполнения gates [M1](M1-root-and-recovery.md).

| Этап | Результат и условие выхода |
|---|---|
| **M0 Discovery** | Read-only инвентарь, live DT/конфиг, on-device E-Ink static chain, source/recovery evidence и неизвестные. См. [отчёт](M0-report.md). |
| **M1 Recovery readiness** | Exact OTA offline, подтверждённый consent и backup plan, условия возврата и доказываемый read path либо no-go для изменения устройства. |
| **M2 Headless stock prototype** | Воспроизводимый Debian rootfs и ARM64 smoke сначала QEMU, затем по возможности временный boot, `/init` + USB/SSH, APT, перезапуск с возвратом в Android. Без портирования UI. |
| **M3 Stock E-Ink/input** | Pin panel-specific LUT, восстановленный UAPI и последовательность питания, подтверждённый минимальный grayscale update и completion, затем touch/light/cover; только под контролем и после независимого ревью HV. |
| **M4 Power/radio** | Passive baseline, повторяемые suspend/resume и wake от крышки, безопасный frontlight restore, USB dev mode; firmware/daemon closures для Wi‑Fi/BT; сравнение энергопотребления. |
| **M5 Mainline** | DTS Kon‑Tiki 2, отдельный bring-up kernel от Glassine/upstream, headless → PM/input → panel/DRM → wireless/optional DSP; стандартный Debian systemd/udev и регрессии. Исходники и офлайн tests можно начинать параллельно M2–M4. |
| **M6 Release engineering** | Повторяемые builds, подписанные артефакты и сборочный manifest, измеримые thresholds/CI, согласованный installer и подтверждённый recovery на запасном устройстве. |
