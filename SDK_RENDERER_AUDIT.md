# KontikiOS — SDK & Renderer Audit (kon-hal / kon-render / kon-ui / kon-sdk / kon-host / kon-hal-linux display)

Candidate `2ad525e`, branch `audit/userspace-final-v2`. Evidence `VERIFIED_OFFLINE`.
Kernel-side reference: `kernel-final-consolidation` @ `338cf81`
(`EINK_DISPLAY_CONTRACT.md`, `EINK_ARCHITECTURE_AUDIT.md` EA-7,
`EINK_ELECTRICAL_SAFETY_AUDIT.md`).

## 1. The E-Ink contract question (the important part)

The logical display contract is **sound**: applications draw into a persistent
Gray8 1872×1404 framebuffer, the host records clipped damage, and
`kon-hal::Display::present(frame, damage, Partial|Full)` expresses *intent*
only. `Surface::new` validates stride×height with checked arithmetic
(`kon-hal/src/display.rs:57-73`). There is no animation loop, no timer redraw,
and no continuous refresh anywhere in `kon-host`/widgets (event-driven;
verified idle CPU 0.000% over 5 s for the web backend — see performance
report). The 60 Hz poll exists only in the host-only minifb runner and never
triggers `present` by itself (`docs/architecture/native-sdk.md:196-200`).

Three places nevertheless bend that contract toward the forbidden design:

1. the **DRM adapter template** in `kon-hal-linux` (RND-01..03) treats a
   hypothetical Gray8 DRM mode as the panel, marks completion at commit, and
   reuses one buffer with no sequencing gate;
2. the **host damage lifecycle** (RND-04): no production code calls
   `Display::wait()` — the completion fence documented in `kon-hal`
   (`display.rs:139-143`) and even restated as app guidance
   (`native-sdk.md:416-417`) is dead code in every runner;
3. the **documentation** (RND-05) prescribes direct Gray8→DRM conversion and
   kernel-owned waveform policy, contradicting the final-v2 contract where a
   userspace SEPDC service owns waveform packing against retained previous
   Gray8 levels and the kernel only transports 325×1423 wire frames.

Also absent anywhere in userspace: the numbers 325/1423, any SEPDC/wire concept,
any retention of previous levels, any INIT/unknown-pixel-state intent. That
absence is *correct for the SDK layer* — those belong to the future SEPDC
service — but the trait never says the backend must retain previous levels or
how unknown/error pixel state must be handled (RND-06), so a naively conforming
backend cannot select waveforms and may invent `old_gray = white` on first
boot or error recovery, which final-v2 explicitly forbids ("state unknown ·
do not invent `old_gray`").

Severity calibration: RND-01..04 are **HIGH-latent** — unreachable today
because the only real backend is blocked and the simulators present by copying
the full surface — but they are the exact failure modes final-v2 warns about
(buffer reuse during an in-flight drive sequence; treating flip/atomic success
as electrophoretic completion). They must close before a real backend is wired.

## 2. Findings

### RND-01 — HIGH (latent) — Completion reported at commit, before `wait()`

- **Where:** `crates/kon-hal-linux/src/display.rs:306-311` (`present` sets
  `DrmState::Completed` on commit Ok); `wait()` at `:319-333`; test asserts the
  wrong semantics at `:372`.
- **Evidence:** state transitions `Presenting → Completed` inside `present()`;
  the mock `wait()` merely records the sequence (`:166-169`).
- **Consequence:** any consumer keying buffer reuse or next-waveform issue off
  `Completed`/`present()` returning Ok can start a NEW drive sequence before
  the physical one finishes. Final-v2: "return from `present`, successful
  atomic commit and flip event are **not** confirmation of an E-Ink update"
  (`EINK_DISPLAY_CONTRACT.md:49-53`).
- **Reproduction:** adversarial test `state_must_not_be_completed_before_wait`
  (`crates/kon-hal-linux/tests/audit_adversarial.rs`), fails on candidate:
  state is `Completed` immediately after `present`.
- **Fix:** `present` ends in `Presenting` (or a `Committed(seq)` state);
  only `wait(seq)` success moves to `Completed`. Update the `:372` test.
- **Validation:** the adversarial test plus a two-present test asserting the
  second `present` is gated (RND-02) until `wait` returns.

### RND-02 — HIGH (latent) — One buffer reused with no wait-for-previous gate

- **Where:** `display.rs:293-305` (single lazy allocation, reused forever),
  `:387` (existing test asserts same buffer id across presents as a feature).
- **Evidence:** nothing serializes sequences; `present` overwrites the stored
  buffer via `commit` copy (`:143-149`) regardless of in-flight state.
- **Consequence:** for a wire-format backend this overwrites a buffer still
  being driven — torn/merged waveform frames. Final-v2 requires the buffer to
  be immutable until confirmed transfer completion and each drive frame sent
  exactly once, in order.
- **Fix:** either allocate per sequence (pool with non-reuse until wait), or
  make `present` internally `wait(previous)` before touching the buffer.
  The SEPDC-service design makes this mostly the service's problem — which is
  exactly why the adapter should model sequences honestly now.
- **Validation:** adversarial-style test: second present without wait must
  either block/wait internally or fail fast, never silently overwrite.

### RND-03 — MEDIUM (latent) — Logical size conflated with connector mode; silent truncation

- **Where:** `display.rs:240-253` (info size = first connector mode, else
  assumed panel size), `:143-149` (`min(frame, buffer)` row copy).
- **Evidence:** a frame smaller than the buffer leaves stale bytes in the
  remainder and commits them as content; a larger frame is cropped.
- **Consequence:** silent pixel loss instead of an error; encourages the
  "Gray8 = DRM mode" fallacy final-v2 EA-7 flags.
- **Reproduction:** `mismatched_frame_size_must_be_rejected` — candidate
  accepts a 1872×1404 frame into a 100×100-allocated buffer.
- **Fix:** validate `frame.size() == buffer.size` (and info size) in
  `present`/`commit`; return `InvalidSurface`. Display-info size must come
  from the logical contract, not a guessed connector mode.

### RND-04 — HIGH (latent) — Host consumes damage before present; nobody calls `wait()`

- **Where:** `crates/kon-host/src/lib.rs:167-202` (`take_damage()` at :174,
  stats incremented at :186-196, `Update` returned); the only production
  `present` caller is the desktop sim (`kon-sim/src/runner.rs:187`, propagates
  `?`); `grep` shows **zero** production `Display::wait()` calls. The web
  backend does not call `present` at all — `run_host` reads framebuffer pixels
  and diffs patches itself.
- **Evidence:** damage is consumed by `commit()` before any backend
  confirmation exists. If `present` fails, that damage is never re-sable:
  the framebuffer pixels are correct, but a damage-driven backend (web patch
  protocol; a future SEPDC differ that trusts damage) permanently misses the
  region until an undocumented manual `force_full`.
- **Consequence:** fire-and-forget into a future SEPDC service; stats count
  frames the panel never showed.
- **Fix (contract-level, before real backend):** two-phase host API —
  `commit()` returns an `Update` token, runner calls `present` then
  `host.confirm_present(token)` / `host.fail_present(token)` which either
  drops the damage or re-queues it (and forces Full as needed). Runners must
  call `wait()` where the backend is async and surface errors instead of
  discarding damage. Simulator backends (full-surface copy) mask this today;
  say so in the trait docs.
- **Validation:** host unit test with a failing fake `Display`: after failed
  present + confirm/fail cycle, next `Update` must re-include the lost damage
  (or a Full).

### RND-05 — MEDIUM (docs; HIGH priority) — Guidance prescribes the forbidden backend

- **Where:** `docs/architecture/native-sdk.md:125-135` ("Convert Gray8 to the
  negotiated DRM format… use `wait()` as the completion fence" inside a
  panel-owner `Display`; "Mainline waveform engine owns waveform/LUT…");
  `crates/kon-hal-linux/LINUX_HAL.md:138-160` (Gray8 format/stride negotiation,
  DRM plane damage clips, "Policy stays in the kernel", waveform/LUT/VCOM as
  driver duties, page-flip mapped to `wait(sequence)` at :152-155).
- **Contradiction:** final-v2 — SEPDC userspace service is sole DRM master,
  packs wire frames from Gray8 + retained previous levels + WBF; kernel
  transports 325×1423 XBGR words only; direct Gray8 modeset forbidden;
  flip/atomic ≠ completion; `wait` returns only after the whole sequence.
- **Consequence:** the next implementer following these docs builds exactly
  the unsafe design the kernel audit rejected (EA-7).
- **Fix:** rewrite both sections around the SEPDC-service boundary: SDK/host
  supply Gray8+damage+Full/Partial intent; the service (future crate) owns
  prev-level state, WBF, temperature gating, wire packing, sequencing;
  `kon-hal-linux` real backend becomes a client of that service, not of DRM.
- **Validation:** docs review against `EINK_DISPLAY_CONTRACT.md` §"Кто чем
  владеет"; no code change needed for the blocked backend.

### RND-06 — MEDIUM (trait obligations) — Prev-level retention & unknown state unspecified

- **Where:** `kon-hal/src/display.rs:128-137` (`present` contract),
  `:40-45` (`RefreshMode`), `:33` (`DisplayInfo::KONTIKI2.partial_refresh =
  true`); `kon-render/src/framebuffer.rs:26` (framebuffer initialized to
  all-white 255).
- **Evidence:** nothing states a backend must retain previous Gray8 levels,
  handle unknown initial/error pixel state, or refuse waveform selection when
  state is unknown. `partial_refresh=true` asserts hardware partial support
  before any SEPDC service exists (the sim panel does support it; the claim
  leaks into a "KONTIKI2" constant).
- **Fix:** document obligations on `present`/`wait` (retain levels; unknown
  state after entry/error/reset requires backend INIT policy, never invented
  `old_gray`); consider `partial_refresh` meaning "logical damage supported"
  renamed/documented, or false for the hardware constant until the service
  declares capability.
- **Validation:** doc review; a conforming fake backend in tests that tracks
  prev-levels and rejects waveform selection from unknown state.

### RND-07 — MEDIUM — `Label` draws without clipping to its rect

- **Where:** `kon-ui/src/label.rs:56-71`; `kon-render/src/framebuffer.rs:
  227-232` (`draw_text_centered` likewise unclipped). Contrast
  `kon-ui/src/button.rs:81-83` (push_clip).
- **Evidence:** reproduce test `label_text_must_stay_inside_rect`: a 60px-wide
  label with long text produces damage far outside the rect.
- **Consequence:** over-wide/tall text paints over neighbours in the
  persistent framebuffer and enters damage; the spill can remain visible
  until the neighbour redraws (partial-refresh honesty broken).
- **Fix:** `push_clip(self.rect)`/`pop_clip()` in `Label::draw` (and audit
  other widgets: slider already clips — `slider.rs:103`).
- **Validation:** adversarial test above turns green; add a centered/right-
  aligned spill case.

### RND-08 — MEDIUM — Public fields break widget invariants; production panics

- **Where:** `kon-ui/src/list_view.rs:55` (`pub item_height`, ctor clamps at
  :62; divisions at :124-125, :197), `kon-ui/src/slider.rs:19-26` (`pub
  min/max/step`; `clamp()` at :202-209 panics when `min > max`).
- **Reproduction (both fail on candidate):**
  `list_view_zero_item_height_must_not_panic` → panic at `list_view.rs:124`
  (division by zero); `slider_inverted_range_must_not_panic` → panic at
  `slider.rs:204` (`clamp` assertion).
- **Consequence:** ordinary third-party app mistakes crash the host process
  instead of degrading. Pub fields are an intentional ergonomics trade-off
  (the shell assigns rects in draw) — but *invariant-bearing numeric* fields
  must either be private with setters, or re-validated at every use site.
- **Fix:** clamp at use (`effective_item_height() = max(1)`, range-swap in
  `clamp()`), or make the fields private. Prefer use-site clamping to keep
  the API style.
- **Validation:** the two adversarial tests; fuzz-ish widget tests with
  zero/negative/inverted values.

### RND-09 — MEDIUM — Unbounded glyph cache; unbounded text size

- **Where:** `kon-render/src/font.rs:145-152` (thread-local `HashMap` cache,
  insert-only, never evicted), `:29-33,60-62` (`TextStyle.size: u16`, `px()`
  clamps only the low end).
- **Evidence:** key = (style incl. size, char). Distinct-char space is bounded
  by what apps render × sizes used, so realistic growth for a reader is
  megabytes — but a long-lived process rendering many sizes or a large
  missing-glyph repertoire grows monotonically, per thread, forever. At
  `u16::MAX` size the rasterizer attempts a gigantic coverage allocation
  (measured: `measure_text` reports ≈59k px for "W"; rasterization is worse).
- **Reproduction:** `huge_text_size_must_be_clamped` fails on candidate.
- **Fix:** clamp `px()` to a panel-sane bound (e.g. ≤ 512 or ≤ panel height);
  bound the cache (simple size cap with clear-all eviction is enough at this
  scale, or LRU if profiling later justifies it).
- **Validation:** adversarial test; cache-size bound test with synthetic chars.

### RND-10 — LOW — Disabling a widget mid-press leaves stale capture

- **Where:** `kon-ui/src/capture.rs:24-26` (`if !enabled { return Ignored }`
  before clearing `pointer`/`pressed`); same shape in `slider.rs:73-75`.
- **Consequence:** after re-enable the widget shows ghost-pressed state and
  ignores the next Down until a stale Up arrives.
- **Fix:** on `!enabled`, clear capture state (and report `Changed` if it was
  pressed).
- **Validation:** unit test: Down → disable → enable → Down must activate.

### RND-11 — LOW — Unchecked `i32` arithmetic in public geometry/drawing APIs

- **Where:** `kon-hal/src/geometry.rs:114-121` (`inset`: `x + amount`,
  `width - 2*amount`), `:95-121` (`intersect`/`union` inner math is mostly
  saturating-safe via `right()`/`bottom()`, but `right - x` at :121 can
  overflow for extreme inputs); `kon-render/src/framebuffer.rs:154-169`
  (line diffs/`abs`, `i32::abs(i32::MIN)` panics in debug), `:197-201`
  (`radius*2+1`, `radius*radius` — overflow at radius ≳ 46341), `:222`
  (text baseline); `kon-ui/src/layout.rs:54,56,64` (gap product, weight sum),
  `kon-ui/src/scroll.rs:95` (drag delta).
- **Reproduction:** `rect_inset_must_saturate` panics at `geometry.rs:116`.
- **Consequence:** debug builds panic, release wraps into wrong rects/damage
  or huge loops. Normal panel coordinates (≤1872×1404) are safe; this is an
  API-robustness issue for SDK consumers feeding untrusted/layout-derived
  values.
- **Fix:** saturating arithmetic in `inset`/`union`, checked or clamped
  radius/size inputs at draw entry points. `Surface::new` and
  `Rect::right/bottom` already show the house style to copy.
- **Validation:** boundary tests at i32 extremes for the listed functions.

### RND-12 — LOW — `stroke_rect` strokes the clipped rect

- **Where:** `kon-render/src/framebuffer.rs:133-148`.
- **Evidence:** a partially offscreen rect gains a border along the panel/clip
  edge that was never in the source rectangle (reachable via small-screen
  dialog geometry, `dialog.rs:164-172`).
- **Fix:** stroke the unclipped edges intersected with the clip, skipping
  edges outside it.
- **Validation:** pixel test with a half-offscreen rect.

### RND-13 — LOW — Panics at API edges instead of errors

- **Where:** `kon-render/src/framebuffer.rs:52-55` (`surface()` `.expect()`
  on a legally-constructible zero-size `Framebuffer`); `kon-render/src/
  png.rs:19-25` (`encode_png` `assert!` on dimensions — also WEB-08);
  `kon-render/src/font.rs:72-76` (bundled-font parse `panic!` — unreachable
  with embedded fonts, but a panic path in a library).
- **Reproduction:** `zero_size_framebuffer_surface_must_not_panic` panics at
  `framebuffer.rs:54`.
- **Fix:** `surface()` returns `Result<Surface, DisplayError>` (or
  `Framebuffer::new` rejects empty), `encode_png` returns
  `Result<Vec<u8>, io::Error>`-style errors, font load failure degrades to a
  stub font rather than panic (or `expect` with the reasoning in a comment —
  embedded bytes are compile-time fixed, so this is lowest priority).

### RND-14 — LOW — Host collapses contact ids; suspend-mid-press leaks Moves

- **Where:** `kon-host/src/lib.rs:227-234` (every synthesized contact `id:
  0`, pointer+bool API erases the ids widgets capture on —
  `capture.rs:32`); `:112-121` (`press_power` does not clear
  `pointer_down`; wake check at `:85` requires `!pointer_down`).
- **Consequence:** multicontact input interleaves into spurious
  single-pointer gestures; sliding after a mid-press suspend dispatches
  `Move` to a suspended app. Shell/settings guard this themselves; the host
  contract should.
- **Fix:** carry contact id through the host pointer API (or document
  single-pointer-only explicitly and synthesize Up on suspend), clear
  pointer state in `press_power`.
- **Validation:** host tests: suspend-mid-press sequence; two-contact
  sequence keeps ids distinct.

### RND-15 — LOW (perf) — Repeated measure/clone work in draw paths

See PERF-04: `kon-ui/src/text.rs:21,38` clones candidate/probe strings and
re-measures per word/char on every `Dialog::draw`; `list_view.rs:151-175`
re-measures trailing text per row per draw; the framebuffer blends
per-pixel with clip checks. Host is fast enough today (1 ms class); the risk
is ARM cost on long text during drags (host commits per event, no coalescing
— `kon-host/src/lib.rs:84-108`). Fix when profiling on target exists:
cache measurements in widgets, coalesce drag commits.

## 3. Confirmed strengths (KEEP)

- `#![forbid(unsafe_code)]` in kon-hal/kon-render/kon-ui/kon-sdk/kon-host;
  zero unsafe blocks in scope. (kon-demo and konctl lack the lint — hygiene
  INFO, one line each.)
- `Surface::new` validation; framebuffer always clips to panel ∩ clip-stack
  and records exactly the clipped damage; `pop_clip` cannot remove the base
  clip; damage collapses to a *superset* bounding box — never under-reports
  (`damage.rs`). Measured coalescing behavior is in PERF-03.
- Genuinely event-driven: no timers/loops/sleep in `kon-host`; idle pointer
  is a no-op (tested); widgets timer-free. No continuous-refresh assumption
  anywhere below the apps.
- Capture semantics (slide-off cancels), synced `AppContext` device
  snapshots, kerning-consistent measure/draw, safe `get()`-based list
  activation, honest `BlockedDrmBackend`.

## 4. Test gaps (renderer/SDK)

No tests for: present/wait ordering or buffer-mismatch in the DRM adapter
(one test asserts the wrong completion semantics, RND-01); geometry/text-size
overflow boundaries; glyph-cache bounds; label spill; `stroke_rect` clipping;
disabled-mid-press capture; pub-field invariant breaks; zero-size framebuffer;
host wake-touch consumption, suspend-mid-press, multicontact id handling,
empty-damage suppression, present-failure recovery. The adversarial tests in
`crates/{kon-ui,kon-render,kon-hal-linux}/tests/audit_adversarial.rs` seed
several of these (currently `#[ignore]`d, RND-01/03/07/08/09/11/13).
