# KontikiOS

Открытая операционная система на базе нативного Debian GNU/Linux ARM64 для **ONYX BOOX Kon-Tiki 2** (Qualcomm SDM636, E-Ink `ED078KC2`).

> Нативный Debian на физическом устройстве ещё не запущен: проект находится на этапе hardware/EDL discovery и mainline Linux RAM-only bring-up.

## Репозитории организации [`KontikiOS`](https://github.com/KontikiOS)

- [`kontikios`](https://github.com/KontikiOS/kontikios) — архитектура ОС, дорожная карта, исследования совместимости и интеграция компонентов.
- [`hw-discovery`](https://github.com/KontikiOS/hw-discovery) — спецификации железа, Device Tree, карта разделов, реверс-инжиниринг E-Ink/OTA и отчёты M0/M1.
- [`edl-discovery`](https://github.com/KontikiOS/edl-discovery) — Qualcomm EDL (Sahara/Firehose), процедуры резервного копирования, валидация чтения/записи и инструкции аварийного входа.
- [`kernel`](https://github.com/KontikiOS/kernel) — mainline Linux bring-up, конфигурации, DTS и инструментарий сборки RAM-only `boot.img`.

## Архитектура и исследования (в этом репозитории)

- [Предлагаемая архитектура системы](docs/architecture/proposed-architecture.md)
- [Дорожная карта (Roadmap)](docs/milestones/ROADMAP.md)
- [Оценка вариантов Debian](docs/research/debian-feasibility.md)
- [Внешние проекты](docs/research/external-projects.md) · [Источники](docs/research/sources.md) · [Открытые вопросы](docs/research/unknowns.md)
