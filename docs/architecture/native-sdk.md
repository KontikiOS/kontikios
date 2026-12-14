# Native SDK, Renderer & Simulator Prototype

> Status: **host-only vertical prototype**. This work proves the userspace
> layering (`app -> kon-sdk -> kon-ui/kon-render -> kon-hal -> simulator`) on a
> normal Linux PC. It is not a hardware bring-up result and does not claim that
> the stock or mainline E-Ink paths are ready. Panel geometry is taken from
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
kon-demo (reader)
   |
kon-sdk         App trait, AppEvent, RefreshRequest, AppContext
   |
kon-ui          Button, Label, Stack, columns, text wrapping, Theme
kon-render      Gray8 framebuffer, clipping, text, damage, dithering
   |
kon-hal         Display, Frontlight, Power, TouchEvent, Rect/Size
   |
kon-sim (now)   minifb window, mouse-as-touch, PGM screenshot, damage overlay
DRM/KMS (later)  atomic commit + panel owner process
```

## 2. HAL contracts

`kon-hal` defines four small, backend-independent interfaces:

| Contract | Purpose | Simulator implementation |
|---|---|---|
| `Display` | `present(Surface<'_>, damage: &[Rect], mode: RefreshMode)` plus a completion hook `wait()` | Copies the frame into a window and highlights damage |
| `Frontlight` | Dual white/warm channel `FrontlightLevel` (0..255) | Prints changes, stores state |
| `Power` | `Active`, `Idle`, `Suspended` state and requests | Stores state; a click wakes from `Suspended` |
| `InputEvent` | Touch contacts with `Down`/`Move`/`Up`, id and panel coordinates | Mouse button/motion mapped into panel coordinates |

The display format is **`Gray8`**: one byte per pixel, `0 = black`,
`255 = white`, row-major with an explicit stride on `Surface`. A backend may
convert to 1-bit, 2-bit or the panel's native packing afterwards. Stride,
dimensions and buffer length are validated before the backend sees the frame.

`kon-hal`, `kon-render`, `kon-ui` and `kon-sdk` use only the Rust standard
library and stay platform-neutral. Only the host simulator depends on `minifb`;
text uses the small `font8x8` bitmap font. These are the only two direct
dependencies in the workspace.

`DisplayInfo::KONTIKI2` records the panel size `1872x1404` and declares partial
refresh support for the simulated panel. A real backend is allowed to promote a
partial request to a full one, align rectangles or limit their count; the API
expresses intent, not a hardware promise.

### Future backend mapping

- **DRM/KMS:** implement `Display` in the compositor/panel-owner process.
  Convert `Gray8` to the negotiated DRM format, map `RefreshMode` and damage to
  the panel's update policy, and use `wait()` as the completion fence. The
  application and `kon-sdk` do not change.
- **Stock kernel `sepdc`/fbdev:** keep the vendor ABI isolated in one backend.
  The exact update struct and completion token are still `UNKNOWN`; do not leak
  them into public application APIs.
- **Mainline waveform engine:** owns waveform/LUT selection, temperature bins,
  power sequencing and VCOM. Applications only supply pixels and damage.

## 3. Renderer

`kon-render` is CPU-first and dependency-light:

- Persistent `Framebuffer` with `Gray8` pixels.
- `fill_rect`, `stroke_rect`, scaled bitmap text and centered text.
- Every drawing call intersects with the panel bounds and records the clipped
  rectangle in `Damage`.
- `Damage` keeps at most eight regions; beyond that it collapses to a bounding
  box, matching the small update lists typical panel protocols want.
- `dither_to_mono` converts the frame to packed 1-bit using a 4x4 Bayer matrix.
- `fill_rect_dithered` renders a gray value as a deterministic black/white
  pattern; the demo uses it for the page progress bar.

There is no font shaping engine, EPUB parser or PDF parser. Text is ASCII drawn
with an embedded 8x8 bitmap font at integer scale. A richer font stack is a
separate component.

## 4. Event model

There is no animation loop and no periodic redraw in the application:

```text
mouse/touch -> AppEvent::Touch
            -> Button::handle (retained pressed state)
            -> App::on_event returns RefreshRequest::{None,Partial,Full}
            -> App::draw paints only dirty widgets into the persistent framebuffer
            -> Framebuffer::take_damage
            -> Display::present(frame, damage, mode)
```

The demo marks dirty flags for the header, body, status line and individual
buttons. A control tap repaints only that control and the status line; a page
turn repaints the header/body/status and asks for a full refresh. The simulator
prints the mode, rectangle count and damaged area for each refresh.

The host window polls input at 60 Hz because the windowing backend reports
mouse and keyboard state. That polling is not a panel refresh: `Display::present`
is called only when the application requests one, and the demo never redraws on
a timer.

`RefreshRequest::Full` refreshes the whole panel but does not require the app to
repaint the whole frame. This distinction matters on E-Ink: a page turn may
reuse unchanged chrome while still clearing ghosting across the panel.

## 5. Simulator

`kon-sim` implements a desktop panel and runner:

```sh
cargo run -p kon-demo            # 936x702 window showing the 1872x1404 panel
cargo run -p kon-demo -- --scale 1
```

Controls:

| Input | Action |
|---|---|
| Left mouse | Touchscreen contact (down/move/up) |
| `S` | Save the last panel frame as a binary PGM under `screenshots/` |
| `D` | Toggle red damage-rectangle overlay |
| `F` | Full refresh of the current frame |
| `Q` / `Esc` | Quit |

Screenshots are `P5` PGM at the full `1872x1404` panel resolution and contain
no simulator overlay. The overlay is visualization only; it is not part of the
panel image. The simulator does not model ghosting, latency, temperature or
waveform behaviour.

### Headless rendering

For CI, layout reviews or a machine with no X11/Wayland display, the demo has a
headless example that renders the first frame and writes a PGM:

```sh
cargo run -p kon-demo --example headless
# writes ./headless-frame.pgm
```

This exercises the same `DemoApp -> kon-sdk -> kon-render` path without opening
a window.

## 6. Writing an application

Implement `kon_sdk::App` and pass it to the runner. The complete public
contract is `on_event` + `draw`; see the crate-level doc test for a compiling
counter example. The important habits are:

1. Keep a persistent framebuffer; do not recreate it per event.
2. Track which widgets changed and draw only those rectangles.
3. Return `RefreshRequest::Full` for page turns or deliberate ghosting cleanup.
4. Never assume a partial refresh physically completed until `Display::wait()`
   returns.

## 7. Build and test

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Tests cover geometry and clipping, surface validation, damage coalescing,
dithering, text measurement, layout, button capture/cancel, wrapping, the demo
page turn, partial damage size, and sleep/wake state restoration. Simulator
tests cover coordinate mapping, raster scaling, damage overlay and PGM encoding.
Window creation requires a desktop session and is not part of headless CI.

## 8. Deliberate non-goals

- No EPUB/PDF parser, library sync, font shaping or cloud account.
- No kernel driver, DSI/bridge register programming or waveform/VCOM work.
- No claim that the stock path's pixel packing or update ABI is known.
- No hardware interaction in this prototype; the physical device is untouched.

The next useful backend step is a `kon-display` panel owner implementing
`Display`, first in a host or QEMU harness, then on verified panel hardware.
