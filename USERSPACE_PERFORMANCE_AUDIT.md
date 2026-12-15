# KontikiOS Userspace — Performance & Energy Audit (host-side measurements)

Candidate `2ad525e`, branch `audit/userspace-final-v2`. All numbers below are
**host measurements** (x86_64, this workspace's laptop, rustc 1.100.1,
release profile unless noted). They are *not* SDM636 measurements, not E-Ink
latency, and not energy numbers — no device was used and no qemu-aarch64 is
installed on this host. Treat ratios as "host cost of the algorithm", useful
for relative comparisons (full vs partial, cached vs cold) only.

## 1. Measured results

### Process level (release, host glibc binary)

| Scenario | Result |
|---|---|
| `kon-shell --headless` full render + PNG write | median 108.6 ms (5 runs, 101–114 ms), peak child RSS 73.3 MiB |
| `kon-settings --headless` full render + PNG write | median 99.9 ms (94.8–105.6 ms), peak child RSS 73.0 MiB |
| `kon-demo --web` idle (5 s, after serving index) | **0.000 s CPU** (0 timer ticks — <0.2% of one core bound), RSS 68.7 MiB (65.1 MiB anonymous heap), 3 threads |
| Web index response | HTTP 200, 15,186 B, loopback |

### Renderer micro-benchmarks (release profile, in-process, warmed caches)

| Operation (1872×1404 unless noted) | Median |
|---|---|
| `clear` full panel | 4.45 ms |
| `fill_rect` full panel | 4.45 ms |
| `fill_rect` 400×100 partial | 0.068 ms |
| `draw_text` one line (serif 28px, cached glyphs) | 0.042 ms |
| `draw_text` 25 lines | 0.96 ms |
| `measure_text` one line | 0.005 ms |
| `encode_png` full panel (stored DEFLATE) | 7.7 ms → 2,629,960 B output |
| `dither_to_mono` full panel | 4.5 ms |
| First-ever `draw_text` in process (font parse + glyph raster) | 78.7 ms |
| First draw of a second family right after | 0.67 ms (all four fonts parse once at first use — `font.rs` `OnceLock`) |

### PNG output analysis

Both headless PNGs are exactly **2,629,960 bytes** for 2,628,288 pixels:
single IDAT chunk, filter byte 0 on every row, stored (uncompressed)
DEFLATE blocks. That is the documented `shortcut:` in `png.rs:8` — correct,
deterministic, ~7.7 ms to encode on host, and roughly 10–50× larger than a
deflated mostly-white E-Ink screen would be. Acceptable for operator
screenshots; it is not on any device transport path (web patches are raw
Gray8 rects; the future SEPDC service packs wire frames itself). See PERF-01.

### Damage coalescing behavior

After `clear` + 100 scattered 20×20 fills across the panel, `Damage` holds
**4 rects with area 2,321,632 px = 88.3% of the panel** (bounding-box
collapse past 8 regions, per `damage.rs` design). Correctness is preserved
(superset), efficiency is not: scattered small changes degenerate to
near-full-panel damage. See PERF-03.

### Binary sizes (aarch64-unknown-linux-musl, unstripped)

| Binary | debug (script default) | release | release + llvm-strip |
|---|---|---|---|
| kon-shell | 14.1 MB | 3,436,408 B | 3,054,200 B |
| kon-settings | 13.6 MB | 3,375,768 B | (similar ratio) |
| kon-demo | 13.8 MB | ~3.2 MB | — |
| konctl | 7.3 MB | 838,880 B | — |

Release SHA-256 (this audit): kon-shell `61331a38…dce7a`, kon-settings
`bb4ccb09…4308`, konctl `85503515…c9`. See PERF-06.

## 2. Findings

### PERF-01 — LOW — PNG encoder stores uncompressed data (documented shortcut)

2.63 MB and 7.7 ms (host) per full frame vs ~50–300 KB for DEFLATE on typical
screens. Impact confined to `--headless` artifacts and the web simulator's
screenshot download. **Keep** the stored encoder now (zero dependency,
deterministic, CRC-tested); if screenshot workflow becomes painful, add a
vetted compression implementation behind `encode_png` (ARCH-06). Do not put
PNG on any panel transport path.

### PERF-02 — MEDIUM (investigate before device) — ~65–73 MiB heap/RSS for a text screen

`kon-demo --web` idle shows 65.1 MiB anonymous heap; headless peaks at
73 MiB RSS. The live data is small (2.6 MB framebuffer + ~2.2 MB embedded
fonts + glyph bitmaps). Likely contributors, *hypotheses not yet isolated*:
glibc malloc arena retention after transient first-render peaks (font
parsing of 4 faces, layout measurement allocations), unbounded per-thread
glyph cache growth (RND-09), and full-panel snapshot/patch clones in the web
server (`server.rs:329-342,513-514`).

Caveats that prevent a stronger claim: host binary is glibc-dynamic with the
desktop `minifb` linked (device build is musl static, `--no-default-features`),
and RSS includes allocator-retained free pages that musl's allocator may
behave differently for. **Required before device bring-up:** allocation
profile on the *musl* binary (e.g. DHAT/valgrind on host build, or a counting
global allocator behind a debug feature), then re-measure. Target: an
E-Ink shell should sit in single-digit MiB; 70 MiB invites swapping pressure
in a 4–6 GiB device shared with the OS. This is the audit's top performance
unknown, stated plainly rather than extrapolated.

### PERF-03 — LOW/MEDIUM — Damage collapse inflates scattered updates to ~full panel

100 scattered fills → 88% panel area (measured above). For the current apps
(shell/settings/demo draw clustered widgets) this rarely triggers;
page-turn-adjacent flows are already Full. For future regional-update
policies in the SEPDC service, damage quality matters (energy per update ∝
driven area). Options when the service exists: cap rects by merging
*nearest* neighbours instead of global bounding box, or pass the frame and
let the service diff (it must retain prev levels anyway — RND-06 — making
host damage an advisory hint). No change recommended until the service
design exists; recorded so the 8-rect collapse is a conscious trade-off.

### PERF-04 — LOW — Per-event redraw costs are fine on host, unmeasured on ARM

`kon-host` commits per input event with no coalescing (drag Move → full
widget redraw). Host costs: cached text line 0.042 ms, 25 lines ~1 ms,
full-panel fills 4.4 ms — all trivial at host speed, and text measurement
clones strings per word (`kon-ui/src/text.rs:21,38`, re-run per
`Dialog::draw`). On SDM636 (several× slower, unmeasured here) a drag-heavy
dialog could reach tens of ms per event — noticeable but not structural.
No optimization now (audit constraint); the remediation plan schedules
measurement-cache/coalescing work only after an on-device profile exists.
Do not extrapolate these host numbers to the device.

### PERF-05 — INFO — Cold font initialization ~79 ms (host), once per process

First text draw parses all four embedded DejaVu faces (OnceLock) and
rasterizes ~120 glyphs: 78.7 ms host. Subsequent families are warm. On the
device this is a one-time startup cost (expect a few hundred ms — UNKNOWN
until measured; do not budget from the host number). The design (parse all
four upfront, thread-local glyph cache) is reasonable; PERF-02's allocator
investigation should confirm whether parse transients explain retained RSS.

### PERF-06 — LOW — `build-arm64.sh` builds the debug profile

`scripts/build-arm64.sh` runs plain `cargo build` (dev profile): 13.6–14.1 MB
unstripped binaries vs 3.2–3.4 MB release (~3.05 MB stripped). For a
reproducibility *check* the debug build is fine (and its hashes are pinned
in the integration report), but device artifacts should be `--release` +
stripped. Fix: add a `--release` path to the script (keep the debug
reproducibility check as-is). Also note the script's status in docs
("static ELF" claims remain true either way).

### PERF-07 — INFO (positive) — Idle behavior is genuinely idle

Web backend: 0.000% CPU over 5 s idle (0 scheduler ticks), correct
event-driven design (no polling loop anywhere in `kon-host`/web paths).
Desktop minifb polls at 60 Hz on the host dev machine only
(`native-sdk.md:196-200`) and is feature-excluded from device builds — it
must never be ported to the panel path, where the input hub's blocking
`poll(-1)` (HAL-03) is the correct model. When the SEPDC service exists,
its idle must be similarly zero (no heartbeat refreshes; E-Ink holds image
for free).

### PERF-08 — INFO — Full vs partial economics are sane

Full-panel CPU ops cost ~4.5 ms host (fill/clear/dither), partial 400×100
fills 0.068 ms — a ~65× ratio, so damage-driven partial redraw (the normal
path) is cheap, and even full repaints are single-digit ms on host. The
dominant E-Ink costs on hardware will be waveform drive time/energy
(service-side, PERF-03/RND-06), not CPU rendering — another reason not to
optimize here blind: measure on device first.

## 3. What was not measured (and why)

- **SDM636 CPU timing / energy / E-Ink latency:** no device access (audit
  constraint) and no qemu-aarch64 on this host. Any number would be
  extrapolation; none is presented.
- **Web simulator traffic under load:** only idle + single-request smoke
  measured; slow-consumer memory growth is bounded by code reading (WEB-01),
  not by a load test (would exercise the defect, scheduled in remediation).
- **Allocation counts:** no DHAT/valgrind on this host (not installed);
  PERF-02 stands as the open measurement task.
- **Startup on musl binary:** ARM binaries built and verified as ELF +
  reproducible hashes, but not executed (no qemu).
