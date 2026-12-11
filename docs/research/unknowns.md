# Открытые вопросы и критерии закрытия

Если не указано иначе, все ниже — **UNKNOWN**. Ни одна строка не разрешает
менять устройство. `P0` — блокирует соответствующий следующий этап.

| Приоритет | Неизвестное | Доказательство, которое нужно получить |
|---|---|---|
| P0 | Восстановление этого экземпляра, loader acceptance, путь входа без Android/ABL | В [M1](../milestones/M1-report.md) вход из Android и выход кнопкой Power без programmer подтверждены. Нужен доверенный programmer или другой штатный путь чтения, короткие повторные чтения и проверка обеих GPT. Полное восстановление доказывать на запасной плате, не на единственном экземпляре. |
| P0 | Хэши установленных `boot`/`recovery`, actual cmdline, `vbmeta`/anti-rollback/fuses, RAM boot recovery или изменённого образа | В [M1](../milestones/M1-report.md) прошёл RAM boot стокового boot; точный OTA recovery восстановлен офлайн, ramdisk и legacy BootSignature проверены. Нужны данные о live policy и безопасная RAM-проба. |
| P0 | Привязка LUT к ED078KH4, выбор температурного интервала, VCOM и момент готовности scanout | [В WBF из подписанного OTA проверены 14 температурных интервалов](../reverse-engineering/eink-stack.md); live чтение denied. Установить фактически выбранный файл, ветку выбора интервала и защиту при ошибке; не читать `onyxconfig` целиком. |
| P0 | Stock native EPD ABI, fb rgb offsets, ownership, markers/fences, init/blank/power order | Декомпиляция caller/callee или исходники, затем в разрешённом M3 только документированные методы и зафиксированный stop condition. Никакого перебора ioctl. |
| P0 | Точные исходники kernel 4.4.194 + DT + ONYX patchset, toolchain/signing | Запрос соответствующего source archive с версией/сборкой; репродуцируемый diff и build artifacts. Если отказ — stock бинарник на короткий этап, mainline ветка долгосрочно. |
| P1 | Native glibc/APT/sshd на 4.4, NCM gadget, user network groups | Отдельный smoke тест arm64, временный init, USB-only networking; stock PID 1/udev не обещаны. |
| P1 | Deep sleep, wireless runtime PM, cover mapping и реальный wake | Измерить quiet baseline с отключённым USB, короткий permissions-approved event/counter trace, battery current vs external meter, verify no display race. |
| P1 | WLAN/BT exact firmware, DSP and daemon dependency | Разрешённый inventory, firmware names and hashes без MAC/calibration; осознанное последовательное отключение зависимостей только на тестовом Debian. |
| P2 | PCB revision, RAM chip/type, exact FocalTech IC, pack design, GPU sysfs, amp SKU, USB connector capability | Сервисная спецификация/BOM, allowed attributes или инженерная документация. Не устраивать разборку/HW tests для инвентаризации. |
| P2 | Долгосрочный upstream ABI стабильной версии | Проверить board-specific changes и upstream acceptance; до этого версия дерева pin и отдельный набор regression tests. |
