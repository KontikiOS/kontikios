# Предлагаемая архитектура KonOS

Весь этот документ — **INFERRED**: проект, не реализация. Основания:
[ED078KH4 и software EPDC](../hardware/display.md),
[stock kernel constraints](../reverse-engineering/kernel.md),
[похожие GlassineOS компоненты](../research/mainline-feasibility.md).

```text
   подписанные штатные ступени PBL/XBL/ABL остаются нетронутыми
                   │  сначала проверенный временный boot
      initramfs + минимальный init + USB NCM/SSH bring-up
                   │
    Debian 13 ARM64 ext4 rootfs · APT · SSH key-only · persistent data отдельно
                   │
      Rust apps → damage/grayscale compositor → kon-epdd (panel owner)
                     stock: verified SEPDC/fbdev ABI
                     mainline: waveform engine → DRM link/power
                   │
     libinput/evdev + kon-powerd ← Hall, supplies, frontlight, thermal
                   ↕
          systemd-logind + inhibitors на поддерживаемом ядре
```

- Первый userspace headless, ARM64 baseline, offline reproducible Debian
  rootfs (signed APT sources с фиксированным snapshot, pinned recipe и checksums).
  На stock временный `/init`, proc/sys/tmpfs, строго необходимый `/dev` и
  firmware. Debian systemd/udev — на пересобранном совместимом или mainline
  ядре. Не считать удалённую сборку ABL частью первого образа.
- Один владелец панели. CPU renderer сначала; вершина протокола — размеры
  damage, intent (`text`, `animation`, `clean`) и presentation completion,
  а не Android enum/магические ioctl в приложениях. Все координаты проверяются,
  очередь bounded, oversized requests rejected. Пробовать rate limit, GC/ghost
  budget, partial coalescing и полное обновление по явно измеряемым критериям.
  Выбор modes зависит от panel-specific LUT и thermal bounds; fail closed
  при неправильном/неизвестном waveform, отсутствии temp или отказе timing.
  Никаких default writes VCOM. GPU — оптимизация после корректного CPU path.
- `kon-powerd`: двухканальный frontlight с безопасными лимитами и восстановлением
  состояния после resume, Hall event adapter с debounce/dedup, координация
  выключения idle Wi‑Fi/BT средствами нативных драйверов, battery thresholds.
  Приложения сохраняют состояние атомарно; краткие delay inhibitors для
  flush/EPD quiesce. `logind` получает один semantic lid action, избегать
  второго suspend по power key. Убедиться, что вывод завершён/обесточен
  безопасным способом до suspend; повторная инициализация при resume.
- Development mode: SSH только по изолированному USB link/key-only,
  видимое временное отключение автосна, по таймеру или решению пользователя.
  Battery mode: без постоянно активного gadget/Wi‑Fi по умолчанию;
  тестировать `open→wake` и восстановление сетевого сеанса отдельно.
- Не требовать Android/Binder у приложений KonOS. Compatibility layer для
  одного устройства — ограниченный Bionic sidecar только как осознанное
  исключение M3/M4, с IPC, минимальными правами и планом удаления.
- Офлайн recipe выпускает manifest и hashes для kernel/config/DTB/ramdisk/rootfs.
  Firmware и калибровки извлекаются по прозрачному allowlist из законно
  полученного точного образа/владельческого устройства, не распространяются;
  журнал/секреты/индивидуальные файлы не входят в сборку. Не делать installer
  до подтверждённого плана восстановления и отдельной машины для destructive tests.
