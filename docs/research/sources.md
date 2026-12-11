# Источники и журнал M0

| Тег | Значение |
|---|---|
| `VERIFIED_DEVICE` | наблюдалось на данном экземпляре, включая статическое чтение и анализ его системных файлов; не обещание работы на другом устройстве |
| `VERIFIED_SOURCE` | прочитан исходный код, официальный документ, метаданные или бинарный контракт публичного пакета |
| `COMMUNITY_REPORTED` | воспроизведение сообщено кем-то ещё, даже разработчиками проекта |
| `INFERRED` | гипотеза из названных фактов/рекомендация, не проверенная на целевом железе |
| `UNKNOWN` | прямых данных нет или проба не дала ответа |

## Устройство

Все пути `artifacts/...` ниже локальные и игнорируются Git. Для каждого
снимка `commands.jsonl` хранит точный argv, время, host exit code, отметку
преобразования, файл результата и наличие stderr. `shell` probes составные:
процесс может завершиться 0 при отдельных отказах; читать `.stderr`.
`exec-out` не гарантирует удалённый код возврата, поэтому ещё проверяется
ожидаемая сигнатура, а отсутствующие/отклонённые файлы зафиксированы.

| Артефакт | Что смотреть |
|---|---|
| `artifacts/raw/20261211T101653Z/identity.txt`, `soc.txt`, `sample-{a,b}.txt` | версия, lock props, SELinux, CPU, PMIC ID, baseline CPU/RAM. |
| Первый срез `storage.txt`, `storage.stderr` | eMMC start/size/by-name, open denied `boot/recovery/vbmeta`, ошибочный первичный awk-фильтр mount points; исправлен в скрипте и повторён в supplement. |
| Первый срез `cmdline.txt/.stderr`, `kernel.txt/.stderr`, `dt-targets.txt/.stderr` | отказ `/proc/cmdline` → нет даже санитизированной строки; blocks `/proc/iomem`, `/sys/firmware/fdt`, wakeup sources; live DT с открытыми whitelisted properties; first DT compatible timeout. |
| Первый срез `display`, `input`, `power`, `firmware-metadata`, `android` | fb classes, devices, capabilities, CPU idle, power states, namespaces/services/inventory. Отказы DRM absent, GPU model, battery sysfs, HAL binaries — в отдельных `.stderr`. |
| Первый срез `files/` | `/proc/config.gz`, system APK/JAR/VDEX, ELF, выбранные `.rc` и fstab. Пропущены unreadable vendor blobs; rc/manifest signatures уточнены после первой проверки. |
| `artifacts/raw/20261211T102004Z/` | первичный повтор compatible без timeout, но awk обрезал вторичные NUL-delimited строчки; актуален снимок `104901Z`. `supplement.txt`: mounts, panel timing, drivers, filtered Android battery. VINTF XML и `init.onyx.rc` получены. `.wbf` у Note Air path absent. |
| `artifacts/raw/20261211T103229Z/` | `display-endpoints.txt`: FIFO и существование каталогов, не их содержимое. |
| `artifacts/raw/20261211T104239Z/`, `104456Z`, `104901Z` | Узкие проверки WBF по строкам OTA kernel, принятый `waveform_version`, чтение `/waveform/eink_waveform.wbf` denied. Последний DT census без потери NUL-separated строк; thermal DT properties совпали с OTA. |
| `artifacts/analysis/m0/derived/` | из первого среза: `kernel.config`, `passive.txt`, `sha256.txt`, `partitions.md` (перегенерирована исправленным парсером в `artifacts/analysis/m0/final-derived/`). |
| `artifacts/analysis/m0/jadx/`, `elf/`, `ota/` | статический JADX 1.5.7, arm64 `llvm-objdump`, OTA manifest; исходники приложений не публиковать. Встречаются JADX status 1 (первый неверный package ViewUpdateHelper) и 3 (partial output), не все классы декомпилированы корректно. |

Пример локального воспроизведения (без ADB):

```sh
d=artifacts/raw/20261211T101653Z/files/system
a=artifacts/analysis/replay
mkdir -p "$a"
jadx -j 1 -r --single-class android.onyx.ViewUpdateHelper \
  --single-class-output "$a/ViewUpdateHelper.java" "$d/framework/framework.jar"
jadx -j 1 -r --single-class com.onyx.android.sdk.device.SDMDevice \
  --single-class-output "$a/SDMDevice.java" "$d/app/kreader2-release/kreader2-release.apk"
readelf --dyn-syms -W "$d/lib64/libgui.so" | c++filt
strings -t x "$d/lib64/libsurfaceflinger.so" > "$a/sf-strings.txt"
llvm-objdump -d --demangle "$d/lib64/libsurfaceflinger.so" > "$a/sf-asm.txt"
```

Чтение `/dev/graphics/fb*` памяти, debugfs clocks/GPIO, `/data`, серийников,
адресов Wi‑Fi/BT, raw boot blocks, тестовых ioctl и записей в sysfs не выполнялось.
Два CPU/mem среза с ограниченным интервалом, без длительного опроса.

## Публичные ссылки

Стабильные ссылки на commit/tag — в [таблице проектов](external-projects.md).
Требования [glibc](https://github.com/bminor/glibc/blob/glibc-2.41/sysdeps/unix/sysv/linux/aarch64/configure.ac),
[systemd](https://github.com/systemd/systemd/tree/v257), реальный ELF note и пакет —
в [оценке Debian](debian-feasibility.md). `.deb` был извлечён на хосте через
`ar`/`tar` без установки; `deb13u6` на выбранном зеркале вернул 404,
использован доступный `deb13u5`. Официальная страница UPX и HTTP HEAD
(`artifacts/analysis/m0/external/ota-head.txt`). Отдельно прочитаны каталог ZIP,
`META-INF/com/android/metadata` и `boot.img`, проверен CRC выбранного ZIP entry,
записаны SHA256 извлечённых `boot.img` и DTB. OTA fingerprint совпал с live;
не проверено, что обновление можно безопасно применить или что installed
partition побайтово совпадает. В M0 полный UPX не скачивался; в
[M1](../milestones/M1-report.md#stock-recovery-восстановлен-офлайн-из-подписанного-ota)
полный пакет получен, CMS проверена по сертификату из Android, а recovery
восстановлен из дельты. `external/ota-{zip,metadata,boot}.txt`, `ota-epdc.asm`,
`ota-epdc-temperature.asm`, `ota-vmlinux.log` содержат воспроизводимые
доказательства. История EDL — [таблица](../reverse-engineering/edl.md).

```sh
# Выбранные диапазоны общедоступного пакета; без установки на устройство.
a=artifacts/analysis/ota-replay
uv run --no-project --with pycryptodome python tools/discovery/inspect_ota.py \
  --metadata --out "$a"
python3 tools/discovery/inspect_boot.py "$a/boot.img" --image "$a/Image" \
  --dtb-dir "$a/dtb"
uvx vmlinux-to-elf "$a/Image" "$a/vmlinux.elf"
llvm-objdump -d --disassemble-symbols=epdc_ioctl,onyx_epdc_init_wavefw "$a/vmlinux.elf"
```

`.elf` реконструирован из public OTA через `kallsyms`, это не оригинальный
linker ELF или source drop. Адреса приведены для этой сборки и инструмента.
