# KonOS

Исследование нативного Debian 13 ARM64 для ONYX BOOX Kon‑Tiki 2.
На M0 прошивка и конфигурация устройства не менялись. KonOS как ОС пока не реализуется.

- [Отчёт M0 и чеклист владельца](docs/milestones/M0-report.md)
- [Аппаратная спецификация](docs/hardware/overview.md)
- [E-Ink: путь обновления и границы ABI](docs/reverse-engineering/eink-stack.md)
- [Debian: оценка вариантов](docs/research/debian-feasibility.md) · [Mainline](docs/research/mainline-feasibility.md)
- [Архитектура](docs/architecture/proposed-architecture.md) · [Дорожная карта](docs/milestones/ROADMAP.md)
- [Источники и журнал проб](docs/research/sources.md)

Сбор на Linux-хосте, при одном уже авторизованном устройстве:

```sh
python3 tools/discovery/collect.py           # метаданные + конфигурация ядра
python3 tools/discovery/collect.py --files   # дополнительно выбранные системные файлы (~120 МиБ)
python3 tools/discovery/derive.py artifacts/raw/ИМЯ_СНИМКА artifacts/analysis/derived
```

Для точечного запуска: `--probe supplement`, `--probe dt-compatible`,
`--file /system/framework/framework.jar`. Сбор пишет только в новый локальный
каталог. Не передавайте сырые файлы и результаты декомпиляции третьим лицам.

Для [офлайн-анализа официального OTA](docs/research/sources.md#публичные-ссылки)
есть отдельные `inspect_ota.py` и `inspect_boot.py`: они не вызывают ADB.
