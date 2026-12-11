# Открытые вопросы и критерии закрытия

Если не указано иначе, все ниже — **UNKNOWN**. Ни одна строка не разрешает
менять устройство. `P0` — блокирует соответствующий следующий этап.

| Приоритет | Неизвестное | Доказательство, которое нужно получить |
|---|---|---|
| P0 | Восстановление этого экземпляра, loader acceptance, независимый путь входа/выхода | M1 с владельцем: vendor/service docs, USB enumeration, read-only short-repeat, verify both GPT, точный return-to-stock plan и контрольные суммы. Полное восстановление доказывать на запасной плате, не на единственном экземпляре. |
| P0 | Installed `boot` hash, отдельный `recovery` ramdisk, actual cmdline, AVB/anti-rollback/fuses, возможность RAM-only boot | OTA boot v0/без ramdisk/с DTB уже разобран. Нужен ограниченный разрешённый доступ к отсутствующим в OTA recovery/vbmeta и штатная документация ABL. |
| P0 | Привязка LUT к ED078KH4, thermal bins, VCOM и момент готовности scanout | Названия и fallback найдены, root WBF denied. Получить exact WBF из официального system image и SHA256; не читать `onyxconfig` целиком. Подтвердить режим и fail-safe защиту. |
| P0 | Stock native EPD ABI, fb rgb offsets, ownership, markers/fences, init/blank/power order | Декомпиляция caller/callee или исходники, затем в разрешённом M3 только документированные методы и зафиксированный stop condition. Никакого перебора ioctl. |
| P0 | Точные исходники kernel 4.4.194 + DT + ONYX patchset, toolchain/signing | Запрос соответствующего source archive с версией/сборкой; репродуцируемый diff и build artifacts. Если отказ — stock бинарник на короткий этап, mainline ветка долгосрочно. |
| P1 | Native glibc/APT/sshd на 4.4, NCM gadget, user network groups | Отдельный smoke тест arm64, временный init, USB-only networking; stock PID 1/udev не обещаны. |
| P1 | Deep sleep, wireless runtime PM, cover mapping и реальный wake | Измерить quiet baseline с отключённым USB, короткий permissions-approved event/counter trace, battery current vs external meter, verify no display race. |
| P1 | WLAN/BT exact firmware, DSP and daemon dependency | Разрешённый inventory, firmware names and hashes без MAC/calibration; осознанное последовательное отключение зависимостей только на тестовом Debian. |
| P2 | PCB revision, RAM chip/type, exact FocalTech IC, pack design, GPU sysfs, amp SKU, USB connector capability | Сервисная спецификация/BOM, allowed attributes или инженерная документация. Не устраивать разборку/HW tests для инвентаризации. |
| P2 | Долгосрочный upstream ABI стабильной версии | Проверить board-specific changes и upstream acceptance; до этого версия дерева pin и отдельный набор regression tests. |
