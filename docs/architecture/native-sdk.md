# Native SDK, Renderer & Simulator Prototype

> Status: **host-only vertical prototype**, integrated on the `userspace`
> branch with the Linux HAL and the `konctl` installer (see
> [Userspace Integration](userspace-integration.md) for provenance,
> subsystem status and validation). This work proves the userspace
> layering (`app -> kon-sdk -> kon-ui/kon-render -> kon-hal -> simulator`) on a
> normal Linux PC and in a browser. It is not a hardware bring-up result and
> does not claim that the stock or mainline E-Ink paths are ready. Panel geometry is taken from
> `hw-discovery` (`VERIFIED_DEVICE`); refresh timing, waveform behaviour and
> panel electrical contracts remain outside this prototype (`UNKNOWN`/future).

## 1. Why this exists

The physical display driver is not ready, but applications, layout, input and
refresh policy can be developed and tested now. The prototype therefore has one
rule: **the panel boundary is a trait, not an ioctl.** Nothing above `kon-hal`
knows about `sepdc`, `TC358762`, waveform tables or the stock framebuffer
stride.

This branch implements the userspace slice of the
[proposed architecture](proposed-architecture.md): `kon-sdk` / `KonRender`
applications, a compositor-facing display contract, and a simulator panel
owner. `kon-epdd`, `kon-powerd`, waveform selection and hardware power
sequencing are explicitly not implemented here.

```text
kon-shell (home/reader)   kon-settings (virtual HAL)   kon-demo (reader)
        \                         |                           /
         +------------------------+--------------------------+
                         kon-sdk
         App, AppContext, AppEvent, RefreshRequest, prelude re-exports
                 /                         \
            kon-ui                     kon-render
  ListView, ScrollView, Slider,      Gray8 framebuffer, clip stack,
  Dialog, IconButton, StatusBar,     TrueType text (fontdue + DejaVu),
  Button, Label, layout, theme       damage, dithering, PNG
                 \                         /
                            kon-hal
       Display, Frontlight, Power, Battery, TouchEvent, Rect/Size
                              |
                           kon-host
     backend-neutral event loop, pointer/wake rules, refresh stats
                              |
          +-------------------+-------------------+
       kon-sim             kon-sim-web         DRM/KMS (later)
   minifb window        HTTP + WebSocket     atomic commit +
   mouse-as-touch       damage-only patches  panel owner process
   PGM screenshot       PNG download, UI
          \                     /
                   kon-cli (shared CLI/runner)
        desktop (feature-gated) / --web / --headless PNG or PGM
```

## 2. Public SDK API review (Stage 2)

The first vertical slice was enough for one demo, but several contracts would
have been awkward once multiple applications existed. Stage 2 made the
following deliberate changes before adding shell/settings:

- **`AppContext` no longer leaks mutable HAL references through a shared
  reference.** `draw` receives `&AppContext` containing read-only snapshots
  (`frontlight`, `power`, `battery`, `screen`, `theme`). `on_event` receives
  `&mut AppContext` and mutates devices through `ctx.set_frontlight(level)` and
  `ctx.request_power(state)`, which update both the hardware device and the
  snapshot. A widget or drawing helper cannot accidentally change hardware.
- **External hardware changes are events.** `Host::set_frontlight` now returns
  an `Update` and dispatches `AppEvent::Frontlight(level)`. The browser
  frontlight sliders therefore stay in sync with the on-panel controls and
  status bar instead of silently diverging from application state.
- **Battery is a first-class HAL contract.** `kon-hal::Battery` exposes
  `BatteryInfo { percent, state }`; `kon-host::MemoryBattery` is the virtual
  implementation used by desktop/web/headless backends. Shell and settings read
  it through `AppContext`.
- **Text is styled, not integer-scaled.** `font8x8` was replaced by bundled
  DejaVu TrueType fonts rasterized through `fontdue`; `Theme` carries
  `TextStyle` tokens (`caption`, `body`, `subheading`, `heading`, `button`,
  `reader`). Cyrillic, Latin, Greek and common punctuation render with
  antialiasing and kerning.
- **The renderer has a clip stack.** `Framebuffer::push_clip` /
  `pop_clip` restrict pixels and damage. Scroll views and lists can draw
  unmodified rows and still keep painting inside their viewport.
- **Simulator desktop dependencies are feature-gated.** `kon-sim`, `kon-cli`
  and application binaries have a `desktop` feature (default on). Building with
  `--no-default-features` removes `minifb`/X11 so the arm64 cross build still
  contains the web simulator and headless CLI.
- **Shared CLI runner.** `kon-cli` owns the common `--web`, `--headless`,
  `--out`, `--bind`, `--port`, `--token` and desktop options for `kon-demo`,
  `kon-shell` and `kon-settings`; each application binary is a thin launcher.

`RefreshRequest::{None, Partial, Full}`, `App::on_event`, `App::draw` and the
formula that the application asks for a refresh while the backend decides how
to implement it remain unchanged.

## 3. HAL contracts

`kon-hal` defines five small, backend-independent interfaces:

| Contract | Purpose | Simulator implementation |
|---|---|---|
| `Display` | `present(Surface<'_>, damage: &[Rect], mode: RefreshMode)` plus a completion hook `wait()` | Copies the frame into a window and highlights damage |
| `Frontlight` | Dual white/warm channel `FrontlightLevel` (0..255) | `MemoryFrontlight`; browser sliders and on-panel controls share it |
| `Power` | `Active`, `Idle`, `Suspended` state and requests | `MemoryPower`; a press or the Power button wakes from `Suspended` |
| `Battery` | `BatteryInfo { percent, state }` (charging/discharging/full) | `MemoryBattery` (78% discharging by default) |
| `InputEvent` | Touch contacts with `Down`/`Move`/`Up`, id and panel coordinates | Mouse button/motion mapped into panel coordinates; web pointer commands |

The display format is **`Gray8`**: one byte per pixel, `0 = black`,
`255 = white`, row-major with an explicit stride on `Surface`. A backend may
convert to 1-bit, 2-bit or the panel's native packing afterwards. Stride,
dimensions and buffer length are validated before the backend sees the frame.

`kon-hal`, `kon-render`, `kon-ui`, `kon-sdk`, `kon-host` and `kon-sim-web`
use only the Rust standard library plus `fontdue` (pure Rust). Only the desktop
simulator depends on `minifb`; the workspace bundles DejaVu Sans/Serif regular
and bold fonts under the DejaVu/Bitstream Vera license
(`crates/kon-render/fonts/LICENSE-DejaVu.txt`). HTTP, WebSocket and PNG encoding
are implemented in-tree so the browser backend builds and runs on a headless
server without an async runtime or a browser toolchain.

`DisplayInfo::KONTIKI2` records the panel size `1872x1404` and declares partial
refresh support for the simulated panel. A real backend is allowed to promote a
partial request to a full one, align rectangles or limit their count; the API
expresses intent, not a hardware promise.

### Future backend mapping (aligned with the kernel final-v2 E-Ink contract)

The physical path is **not** Gray8→DRM. Per `EINK_DISPLAY_CONTRACT.md`
(kernel `consolidation/final-v2`): applications/`kon-hal` supply the logical
Gray8 1872×1404 frame plus damage and Full/Partial intent; a future userspace
**SEPDC service** (sole DRM master) retains previous gray levels, checks the
WBF and temperature, selects waveforms, packs the 325×1423 wire frames and
serialises the drive sequence; the kernel/DRM layer only transports wire
frames (XBGR8888 words) over DSI to the TC358762/MAX17135. Direct Gray8
modesets are forbidden. `present()` returning, an atomic commit succeeding,
or a flip event firing is **not** electrophoretic completion — `wait()`
returns only after the whole drive sequence and clean transaction end.
Pixel state at entry (and after any error) is unknown: no invented
`old_gray`. The application and `kon-sdk` do not change; the SEPDC service
is a new backend-side component behind the same `Display` trait, and the
exact kernel transport ABI is still `UNKNOWN` until hardware validation
(H3/H5 gates in the kernel plan).

## 4. Renderer and typography

`kon-render` is CPU-first and E-Ink-oriented:

- Persistent `Framebuffer` with `Gray8` pixels and a clipping stack. Every
  drawing call intersects with the current clip and panel bounds and records
  the clipped rectangle in `Damage`.
- `Damage` keeps at most eight regions; beyond that it collapses to a bounding
  box, matching the small update lists typical panel protocols want.
- `fill_rect`, `stroke_rect`, `draw_line`, `fill_circle`,
  `fill_rect_dithered` and text drawing.
- **TrueType text** through `fontdue`: bundled DejaVu Sans and DejaVu Serif
  (regular and bold) support Latin, Cyrillic, Greek and common punctuation.
  Glyphs are rasterized at the requested pixel size, cached per thread and
  alpha-blended into the framebuffer (`coverage` 0..255). Metrics include
  ascent/descent/line height and horizontal kerning.
- `TextStyle { family, weight, size }` is the public unit; `measure_text`,
  `text_line_height`, `text_ascent` and `wrap_text` use real font metrics.
  There is no complex-script shaping/bidi engine; missing glyphs fall back to
  the font's `.notdef`/replacement glyph.
- `dither_to_mono` converts the frame to packed 1-bit using a 4x4 Bayer matrix.
- `fill_rect_dithered` renders a gray value as a deterministic black/white
  pattern; the demo uses it for the page progress bar.
- `encode_png` / `write_png` export a frame as grayscale PNG. The encoder uses
  stored DEFLATE blocks, so it has no compression dependency and is
  deterministic; the resulting file is larger than a zlib-compressed PNG
  (screenshots in `docs/screenshots/` are losslessly recompressed for Git).

There is no EPUB parser or PDF parser. Book content and metadata in the shell
are plain-text samples; a future format crate would feed text into the same
paragraph wrapping/layout.

## 5. Event model

There is no animation loop and no periodic redraw in the application:

```text
mouse/touch -> AppEvent::Touch
            -> retained widget handle (Button/ListView/Slider/Dialog/...)
            -> App::on_event returns RefreshRequest::{None,Partial,Full}
            -> App::draw paints only dirty widgets into the persistent framebuffer
            -> Framebuffer::take_damage
            -> kon-host::Update { mode, damage }
            -> Display::present(frame, damage, mode)
```

`kon-host` implements this sequence once for every backend. It owns the
application, persistent framebuffer, theme, frontlight, power, battery, pointer
state and statistics. Backends only decode input, call `host.pointer`,
`host.press_power`, `host.back`, `host.force_full` or `host.set_frontlight`,
and present the returned damage. Adding the web UI and future DRM/KMS runner
therefore does not duplicate application semantics or touch application sources.

The demo marks dirty flags for header, body, status line and individual
buttons. A control tap repaints only that control and the status line; a page
turn repaints header/body/status and asks for a full refresh. The shell marks
individual home cards, sliders, app tiles and navigation buttons dirty; route
changes, page turns and sleep/wake request full refreshes.

The desktop window polls input at 60 Hz because minifb reports mouse and
keyboard state. That polling is not a panel refresh: `Display::present` is
called only when the application requests one, and applications never redraw on
a timer. The web backend has no polling at all: it reads browser commands from
a socket and renders only in response to them.

`RefreshRequest::Full` refreshes the whole panel but does not require the app to
repaint the whole frame. This distinction matters on E-Ink: a page turn may
reuse unchanged chrome while still clearing ghosting across the panel.

## 6. UI kit (`kon-ui`)

All widgets are retained, timer-free and report change/activation events so the
application chooses which rectangle to repaint.

| Widget | Role |
|---|---|
| `Button`, `ButtonStyle` | Filled/outline touch button with pointer capture; sliding off cancels |
| `Label`, `Align` | Stateless styled text with horizontal and vertical centering |
| `Icon`, `IconButton` | Pixel-grid icons (back, home, library, apps, settings, reader, light, check, close, prev, next) in icon-and-label buttons with selected state |
| `ListView`, `ListItem`, `ListEvent` | Scrollable title/subtitle/trailing rows; tap activates a row, drag scrolls; disabled rows ignored |
| `ScrollView`, `ScrollEvent` | Drag-only vertical viewport (no inertia animation), clamped offset, tap vs drag threshold, thin scrollbar |
| `Slider`, `SliderEvent` | Horizontal integer slider with label/value, step snapping, pointer capture, clamped mapping |
| `Dialog`, `DialogEvent` | Centered modal box with title, wrapped message, action buttons, optional outside-tap dismiss |
| `StatusBar` | Title, status text and battery icon/percent/charging mark |
| `Stack`, `columns`, `wrap_text` | Pixel layout helpers and Unicode pixel-width word wrapping |
| `Theme` | Grayscale tokens plus `TextStyle` tokens for caption/body/subheading/heading/button/reader |

`Framebuffer::push_clip`/`pop_clip` keep list rows and scrolled content inside
their viewport. Widgets fill their own rectangle when redrawn, so partial
refresh only touches the widget that changed.

## 7. `kon-shell`

`kon-shell` is the minimalist E-Ink home screen and application launcher:

- **Home**: recently-opened book card with progress and Continue button;
  scrollable library preview; application tiles (Reader, Library, Settings);
  quick cold/warm frontlight sliders; persistent status bar with battery and
  light percentage; persistent bottom navigation (Back, Home, Library, Apps,
  Settings).
- **Library**: complete book catalogue with author/format/progress; tapping a
  book opens the reader at its saved progress.
- **Applications**: list of native apps with subtitles; launches Reader,
  Library or Settings.
- **Reader**: paginated plain-text reading view using the serif font, page
  controls, page indicator and per-book progress; opens from recent/library and
  returns via system navigation. Cyrillic and Latin samples exercise the font
  stack.
- **Settings**: reuses `kon_settings::SettingsView` inside the shell content
  area so frontlight sliders, battery info, sleep, reset dialog and device info
  are identical to the standalone settings app.
- **Power**: touch wake consumes the waking press; sleep/wake clears and
  repaints the full panel, restores the saved frontlight and updates the
  battery/status bar.

Book content is embedded plain text excerpts (public-domain Russian classics
and a short English note). No EPUB/PDF parser or filesystem scanner is included.

Screenshots of the main screens are stored in `docs/screenshots/`:
`home.png`, `library.png`, `apps.png`, `reader.png`, `settings.png`,
`settings-dialog.png`.

## 8. `kon-settings` and virtual HAL

`kon-settings` exposes a reusable `SettingsView` plus a standalone `SettingsApp`:

- **Frontlight**: cold and warm sliders (0..255) write directly to the virtual
  `Frontlight` HAL through `AppContext::set_frontlight`; status bar light
  percentage follows.
- **Power & battery**: battery percentage/state from virtual `Battery` HAL,
  plus a Sleep button requesting `PowerState::Suspended`; wake restores the
  previous frontlight.
- **Device**: panel format `1872 x 1404 · Gray8` and virtual HAL description.
- **Restore defaults**: opens a `Dialog`; Restore sets cold/warm to 128/32
  (50% / 12%) and Cancel/outside tap dismisses; hardware/on-screen Back closes
  an open dialog before leaving settings.

`kon-host::{MemoryFrontlight, MemoryPower, MemoryBattery}` are the virtual HAL
devices used by desktop, web and headless backends. Tests also inject their own
implementations; no hardware nodes or ioctls are touched.

## 9. Desktop simulator

`kon-sim` implements a desktop panel and runner when built with the `desktop`
feature:

```sh
cargo run -p kon-demo      # or kon-shell / kon-settings
cargo run -p kon-shell -- --scale 1
```

Controls:

| Input | Action |
|---|---|
| Left mouse | Touchscreen contact (down/move/up) |
| `S` | Save the last panel frame as a binary PGM under `screenshots/` |
| `D` | Toggle red damage-rectangle overlay |
| `F` | Full refresh of the current frame |
| `P` | Hardware power button (sleep/wake) |
| `B` | Hardware back button |
| `Q` / `Esc` | Quit |

Desktop screenshots are binary PGM at the full `1872x1404` panel resolution and
contain no simulator overlay. The overlay is visualization only; it is not part
of the panel image. Headless export and the web backend produce PNG as well.

### Headless rendering

For CI, layout reviews or a machine with no X11/Wayland display, render one
frame without opening a window or starting a server:

```sh
cargo run -p kon-shell -- --headless --out docs/screenshots/home.png
cargo run -p kon-settings -- --headless --out settings.png
cargo run -p kon-demo -- --headless --out frame.pgm
```

The format follows the output extension: PNG by default, binary PGM for `.pgm`.
This exercises the same `App -> kon-sdk -> kon-render/kon-host` path and is
safe for automated visual checks.

## 10. Browser simulator

`kon-sim-web` makes the same native applications reachable from a browser on
another machine, which is how the SDK is exercised on a headless Linux laptop.
Run any app launcher:

```sh
cargo run -p kon-shell -- --web
# http://127.0.0.1:7800/
```

Options:

```text
--bind ADDR     interface to bind (default 127.0.0.1)
--port PORT     TCP port (default 7800; 0 picks a free port)
--token TOKEN   require ?token=TOKEN on every route
```

The default listener is loopback-only. To use it from a desktop browser, forward
the port over SSH rather than exposing it:

```sh
ssh -L 7800:127.0.0.1:7800 <user>@<headless-laptop>
# then open http://127.0.0.1:7800/ locally
```

Binding `0.0.0.0` is possible but prints a warning; set `--token` if the network
is not trusted. The page and socket also pass an `Origin` check: a browser
WebSocket upgrade is only accepted when its origin authority matches the `Host`
header, which blocks cross-site socket hijacking. The server executes no
commands: the entire input surface is the fixed set `pointer`, `power`, `back`,
`full` and `light`.

The web UI shows the virtual panel, Power/Back, cold and warm frontlight
sliders, battery state, zoom, damage visualization, a forced full refresh, PNG
download and refresh statistics. It defaults to loopback and is responsive on
desktop and phone widths.

### Wire protocol

- HTTP serves one inline HTML document and `/screenshot.png`; it keeps no
  session state and sets `Cache-Control: no-store`.
- The WebSocket sends `hello`, `state` and `stats` text lines plus binary
  patches. `state <active|idle|suspended> <white> <warm> <battery-percent>
  <discharging|charging|full>` also carries the virtual battery state.
- A patch carries a region count, rectangle headers and only the `Gray8` bytes
  for those rectangles. A full refresh sends one full-panel rectangle; a
  partial refresh sends the damage list produced by the renderer.
- The browser blits patches into a full-resolution canvas and forwards pointer
  coordinates in panel space. No layout, typography or application logic is
  duplicated in JavaScript.
- `light` calls `Host::set_frontlight`, which dispatches `AppEvent::Frontlight`
  so an application that displays the level repaints just its affected widgets;
  the state line is broadcast to all clients.
- A newly connected client receives one full frame, current state and current
  statistics, then only changes. An idle connection receives nothing.

## 11. ARM64 cross-compilation

The target device is Debian 13 ARM64. The workspace builds static ARM64
binaries without X11 by disabling the desktop feature:

```sh
rustup target add aarch64-unknown-linux-musl
./scripts/build-arm64.sh
file target/aarch64-unknown-linux-musl/debug/kon-shell
# ELF 64-bit LSB executable, ARM aarch64, statically linked
```

- `scripts/build-arm64.sh` runs
  `cargo build --workspace --target aarch64-unknown-linux-musl --no-default-features`.
- `.cargo/config.toml` selects `scripts/rust-lld` for the musl target. The
  wrapper locates the `rust-lld` bundled in the active toolchain; its filename
  is intentionally `rust-lld` so rustc detects the linker flavour and passes
  raw linker arguments.
- Desktop window support is host-only (`minifb`/X11/Wayland); the ARM64
  artifacts still include the web simulator and headless renderer for
  `kon-shell`, `kon-settings` and `kon-demo`.
- A glibc `aarch64-unknown-linux-gnu` target entry is also configured with
  `aarch64-linux-gnu-gcc` and a `qemu-aarch64 -L /usr/aarch64-linux-gnu`
  runner for systems that provide the Debian cross toolchain and qemu-user.
- Verified in this environment: `kon-shell`, `kon-settings` and `kon-demo`
  linked as static `ELF 64-bit LSB executable, ARM aarch64`; they were not
  executed on physical hardware or under qemu here.

## 12. Writing an application

Implement `kon_sdk::App` and pass it to `kon_cli::run` (or construct a
`kon_host::Host` directly in tests). The complete public contract is
`on_event` + `draw`; see the crate-level doc test in `kon-sdk` for a compiling
counter example. The important habits are:

1. Keep a persistent framebuffer; do not recreate it per event.
2. Track which widgets changed and draw only those rectangles.
3. Return `RefreshRequest::Full` for page turns, route changes or deliberate
   ghosting cleanup.
4. Never assume a partial refresh physically completed until `Display::wait()`
   returns.
5. Treat `AppContext` device methods as the only hardware mutation path.

## 13. Build and test

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
./scripts/build-arm64.sh
```

Tests cover geometry and clipping, surface validation, damage coalescing,
dithering, TrueType metrics and Cyrillic rendering, clip stack limiting pixels
and damage, pixel word wrapping, layout, button/icon-button capture/cancel,
list activation and drag scroll, scroll clamping/tap detection, slider mapping
and stepping, dialog actions/dismissal, status bar drawing, theme/styles, the
demo page turn, partial damage size, sleep/wake state restoration, shell
navigation/home/reader/settings/light/sleep flows, settings sliders/reset
dialog/sleep/battery, host pointer synthesis, external frontlight events and
refresh statistics, simulator coordinate mapping/raster scaling/damage overlay,
PGM/PNG encoding and web HTTP/WebSocket integration (initial full frame,
damage-only patches, idle no-traffic, token/origin checks, wildcard shutdown).

Manual/automated browser checks ran the shell, standalone settings and demo
against headless Chromium: page turn, library/book open, reader pagination,
shell nav and apps list, quick light and settings sliders, reset dialog
cancel/restore, sleep/wake with frontlight restore, and mobile 390x844 layout.
Window creation with minifb requires an X11/Wayland session and was not run in
this headless environment.

## 14. Deliberate non-goals

- No EPUB/PDF parser, library sync, complex-script shaping/bidi or cloud
  account.
- No kernel driver, DSI/bridge register programming or waveform/VCOM work.
- No claim that the stock path's pixel packing or update ABI is known.
- No hardware interaction in this prototype; the physical device is untouched.
- No application, layout or renderer implementation in browser JavaScript, and
  no external CDN, telemetry or cloud dependency.
- No arbitrary command execution or shell access in the web control surface.

The next useful backend step is a `kon-display` panel owner implementing
`Display`, first in a host or QEMU harness, then on verified panel hardware. The
desktop, web and future panel runners share `kon-host`, so the application and
its event/refresh behaviour stay identical.
