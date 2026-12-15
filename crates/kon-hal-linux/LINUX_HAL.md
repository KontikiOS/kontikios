# kon-hal-linux — native Linux hardware backend

Status labels follow the workspace evidence rules. Nothing in this crate
has touched the physical device:

| Path | Status | Basis |
|---|---|---|
| evdev decoder, discovery parsing, sysfs frontlight/battery parsing | `VERIFIED_OFFLINE` | fixture + recorded-stream unit tests |
| ARM64 musl compilation of the crate and workspace | `VERIFIED_OFFLINE` | `scripts/build-arm64.sh` (see §6) |
| evdev hub against a real FT5436 | `UNKNOWN` / `BLOCKED` | FT5436 does not answer yet; axis orientation also unmeasured |
| Frontlight/battery against Kon-Tiki 2 sysfs | `UNKNOWN` (offline-validated parsing) | sysfs names/units are kernel ABI; channel names `warm`/`white` are `VERIFIED_DEVICE` from the peripherals bring-up, but this crate has not run on the device |
| Real DRM presentation | `BLOCKED` | no verified E-Ink DRM contract (see §5) |
| Suspend | `UNSUPPORTED` by construction | no suspend/resume validation exists |

The crate is **not** wired into `kon-shell`/`kon-settings`/simulators yet:
headless and web-simulator behaviour is bit-identical to the base branch
by construction (no application, `kon-ui`, `kon-host` or `kon-sdk` sources
were changed). Wiring it in is a separate, supervised step.

## 1. Input (`input.rs`)

- **Discovery** scans `/sys/class/input/event*/device/{name,capabilities/*}`
  (`discover_devices(sys_root, dev_root)`; roots are parameters for tests).
  A touch device must advertise `BTN_TOUCH` in `capabilities/key` **and**
  `ABS_MT_POSITION_X`/`ABS_MT_POSITION_Y` in `capabilities/abs`;
  `KEY_POWER` (116), `KEY_BACK` (158) and `SW_LID` in `capabilities/sw`
  classify power/back/lid without any hardcoded path or device number.
  Capability bitmaps are space-separated 64-bit words, most-significant
  word first (verified against host `/proc/bus/input/devices`).
- **Decoder** (`TouchDecoder`) is pure: it consumes decoded `input_event`
  records and implements MT protocol B — `ABS_MT_SLOT`,
  `ABS_MT_TRACKING_ID` (-1 = lift), `ABS_MT_POSITION_X/Y`, `BTN_TOUCH`
  (0 lifts every contact), with events emitted only at `SYN_REPORT`
  frame boundaries (moves coalesce to the final position per frame).
  On `SYN_DROPPED` it discards the partial frame, reports every active
  contact **up** at its last known point, emits `SynDropped`, and rebuilds
  state from the next frame — the kernel's resync contract. A new tracking
  ID clears stale coordinates so a Down never appears at a previous
  contact's position.
- **Coordinates**: raw ranges are configuration (`TouchConfig::x_range /
  y_range`, defaulting to the 1872×1404 panel from the FT5436's factory
  display-coords, `VERIFIED_SOURCE`) because sysfs does not publish
  absinfo. Values clamp to the range, normalize, pass through
  `Orientation` (`Normal`/`Rotate90`/`Rotate180`/`Rotate270`) in the unit
  square, then scale to panel pixels. Orientation is `UNKNOWN` on the
  real panel until a corner-touch test on hardware measures it; do not
  ship the default as a hardware fact.
- **Events**: `LinuxInputEvent::{Touch, PowerPressed/Released,
  BackPressed/Released, LidClosed/Opened, SynDropped, Disconnected,
  Reconnected}`. Autorepeat (value 2) is ignored. `SW_LID` 1 = closed.
- **Hub** (`InputHub`, Linux only): `poll()` over evdev fds plus an
  inotify watch on `/dev/input` — the thread sleeps in the kernel, there
  is no busy polling and no periodic rescan. EOF/`POLLHUP`/read error
  lifts contacts and emits `Disconnected`; inotify create/move events
  trigger a rescan that opens newly relevant devices and emits
  `Reconnected`. Record layout assumes 64-bit `struct input_event`
  (24 bytes), correct for aarch64/x86_64.

Translation to `kon-host` is the runner's job: `Touch` →
`Host::pointer(Point, down)`, `PowerPressed` → `Host::press_power()`,
`BackPressed` → `Host::back()`. Multicontact beyond the host's single
pointer is exposed in the event stream; aggregating it is a host policy
decision, not a decoder one.

## 2. Frontlight (`frontlight.rs`)

`SysfsFrontlight::discover("/sys/class/backlight")` classifies channels by
device name (`warm`/`amber`/`yellow` → warm; `white`/`cold`/`cool` →
white — the LM3630A on Kon-Tiki 2 publishes `warm` and `white`,
`VERIFIED_DEVICE`). Unknown names are ignored, never guessed, because a
swapped warm/white mapping is a hardware fact.

- Writes go only to the standard `brightness` attribute, scaled from
  0..255 to each channel's own `max_brightness` (read at discovery;
  `max_brightness == 0` means unavailable). LED current registers/limits
  are never touched from userspace here.
- `level()` re-reads `actual_brightness` (falling back to `brightness`)
  on every call, so external changes are visible immediately. On read
  failure it serves the last cached value, sets `is_stale()`, and records
  `last_error()` — the infallible `kon-hal::Frontlight` trait has nowhere
  else to put errors.
- A missing channel requested at a nonzero level is reported via
  `last_error()`; its level reads back 0.

## 3. Battery (`battery.rs`)

`SysfsBattery::discover("/sys/class/power_supply")` selects the entry
whose `type` is `Battery` (preferring a `bat`-named one). Kernel ABI
units are preserved/converted exactly once: `voltage_now` µV → mV
(truncated), `temp` stays tenths of °C, `current_now` stays signed µA.

- `reading()` returns the rich `BatteryReading`. Missing attributes are
  `None`, `status: Unknown` stays unknown, and **the sign of
  `current_now` is never used to infer charging** — its convention is
  driver-specific (this is covered by a dedicated test).
- If a fresh read fails, the last good reading is returned with
  `stale = true`; if there never was one, an all-unknown stale reading.
  No battery device is likewise explicit, not "0 %".
- The `kon-hal::Battery::info()` mapping is lossy by necessity (the
  contract has no unknown state): `NotCharging`/`Unknown` → `Discharging`,
  missing percent → last known or 0. Prefer `reading()` when honesty
  matters.

## 4. Power (`power.rs`)

`LinuxPower` reads `/sys/power/state` only to report whether the kernel
advertises `mem`. Suspend is **unsupported regardless**: until a
supervised RAM-boot validation proves suspend/resume of panel, touch and
frontlight, `request_power(Suspended)` returns `Unsupported` and writes
nothing; the trait form keeps state `Active` and records `last_error()`.
`Idle` is a software latch (no OS idle state is entered). Lid events from
the input hub must not be turned into automatic suspend by callers until
that validation exists.

## 5. Display (`display.rs`) and the kernel contract still needed

Layering inside the adapter mirrors the DRM pipeline stages so each can
be validated independently: `DrmBackend::capabilities()` (read-only
discovery) → `allocate()` (buffer) → `commit()` (presentation) →
`wait(sequence)` (refresh completion), with `DrmDisplay` implementing
`kon-hal::Display` on top (lazy one-time allocation, partial requests
always accepted, backend promotes partial→full when it cannot do
sub-region refresh). `MockDrmBackend` exercises the full lifecycle
in-memory, including promotion and injected commit failure. The adapter
now honours the completion contract: `present` stays `Presenting` until
`wait()` (or the next present's internal wait) confirms the sequence,
the single buffer is never rewritten while a sequence is unconfirmed,
and frame/buffer size mismatches are errors, never silent truncation.

`BlockedDrmBackend` is the real-hardware implementation today: it claims
no connector, allocates nothing, presents nothing, and returns a
`BLOCKED` error. **No modeset is ever performed automatically.** The
`experimental-eink` kernel profile (MSM DRM/DSI command mode +
`panel-onyx-k2-link`, no fbdev) is the intended driver, but its userspace
contract is unverified. Per the kernel final-v2 contract
(`EINK_DISPLAY_CONTRACT.md`), the missing piece is a **userspace SEPDC
service**: applications supply logical Gray8 1872×1404 + damage + intent
to `kon-hal`; the service — sole DRM master — retains previous gray
levels, verifies WBF/temperature, packs the 325×1423 wire frames, owns
sequencing and completion, and hands wire buffers to DRM for transport
only. Direct Gray8 modesets are forbidden, and a flip/atomic success is
never electrophoretic completion. Before the real backend can present,
the kernel side + SEPDC service must verifiably provide:

1. **Enumeration.** Standard DRM/KMS enumeration readable without taking
   modeset ownership; the wire mode (325×1423 words, XBGR8888 in memory)
   must be the validated one, not assumed from the logical panel size.
2. **Buffer allocation/format.** A documented path (GEM/dumb buffers or
   explicit import) for *wire* buffers with format/stride negotiation.
   Gray8 conversion and packing belong to the SEPDC service; nobody
   guesses stock `sepdc` packing in the adapter.
3. **Damage / partial refresh.** Damage is an SDK/host-side hint; the
   SEPDC service derives regional drive from retained previous levels.
   Any DRM plane `damage` clips property must actually exist on the
   plane with documented semantics — **no E-Ink-specific DRM property
   name is assumed anywhere in this crate**.
4. **Presentation.** The SEPDC service is the only DRM master; no second
   client modesets or commits underneath it (no cursor/property/DPMS
   commits between drive phases). Buffers are immutable until confirmed
   transfer completion.
5. **Completion.** `wait(sequence)` returns success only after the whole
   drive sequence finishes and the transaction ends cleanly — never on
   page-flip/atomic success alone. Timeout/abandonment leaves the
   affected pixel state *unknown* and the drive queue stopped; no
   automatic retry.
6. **Policy split.** Waveform/LUT selection, WBF checks, temperature
   bins and previous-level/state tracking live in the userspace SEPDC
   service. The kernel driver owns clocks/bridge, MD0 interlock and
   fail-closed MAX17135 HV handling (staged H0e→H1/H3→H5 in the kernel
   runbook; HV stays disarmed until the reviewed DT step). Userspace
   above the service supplies pixels + damage + full/partial intent only.
7. **Power integration.** Suspend/resume and wake-source behaviour
   (power button, lid) must be defined before §4 can unlock.

Until 1–5 are answered from the driver source, a SEPDC service design
exists, and a supervised single-frame test passes, mock presentation is
the only honest path.

## 6. Build & validation

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace            # includes this crate's fixture/recorded/mock tests
./scripts/build-arm64.sh          # aarch64-unknown-linux-musl, --no-default-features
./scripts/check-arm64-repro.sh    # offline double-build bit-identity (from qa/arm64-offline-build)
```

The ARM64 scripts carry the `qa/arm64-offline-build` fixes: an early,
offline-friendly failure when the host `rustc` lacks the target std
(e.g. a distro rustc ahead of `~/.cargo/bin` in `PATH`), and the
double-build reproducibility check with `--remap-path-prefix`.

Tests in this crate: recorded evdev byte streams (down/move/up framing,
multi-slot, `BTN_TOUCH` release-all, `SYN_DROPPED` resync, key/lid
events, clamping, rotation, disconnect reset), capability-bitmap parsing
against host-verified values, sysfs fixture trees for frontlight
(discovery, `max_brightness` scaling, external change, stale fallback)
and battery (units, unknown status vs. current sign, stale/missing,
clamping), power gating (suspend unsupported even when `mem` is
advertised), and the mock DRM lifecycle (one allocation, partial→full
promotion, completion sequence, failure recovery, blocked backend).

Not yet validated and not claimed: any of this on the physical reader,
FT5436 axis orientation, real `/dev/dri` behaviour, suspend, and
concurrent multi-client access to the panel.
