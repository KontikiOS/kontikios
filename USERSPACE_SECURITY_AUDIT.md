# KontikiOS Userspace — Security Audit (Linux HAL, simulator/web, hygiene)

Candidate `2ad525e`, branch `audit/userspace-final-v2`. Evidence
`VERIFIED_OFFLINE`. Installer findings live in `INSTALLER_SAFETY_AUDIT.md`
(INST-*); renderer/contract findings in `SDK_RENDERER_AUDIT.md` (RND-*).
Threat model calibrated to what ships: offline dev tools on a trusted host,
loopback-by-default web UI, no device access. Severities state the exposure
condition explicitly (loopback vs LAN).

## 1. Summary

No CRITICAL. The web simulator is **safe by default** (loopback, exact route
allowlist, no filesystem serving, token/origin checks exist, frame/head caps
exist) and **fragile when exposed**: one flag (`--bind 0.0.0.0`) combines
no-auth-by-default, no socket deadlines, and unbounded threads/queues
(WEB-01/WEB-02 = HIGH in that configuration). The Linux HAL is honest about
missing hardware (blocked DRM never modesets; battery never infers charge
from current sign) with three MEDIUM robustness defects in the input hub and
battery cache (HAL-01..04). `unsafe` is confined to four libc call sites in
one file, all correctly guarded.

## 2. Linux HAL findings (`kon-hal-linux`)

### HAL-01 — MEDIUM — Out-of-range `ABS_MT_SLOT` corrupts the previous contact

- **Where:** `crates/kon-hal-linux/src/input.rs:247-272`.
- **Evidence:** `ABS_MT_SLOT` outside `0..slots.len()` is ignored, leaving
  `self.current` on the previous slot; subsequent `ABS_MT_POSITION_X/Y` and
  `ABS_MT_TRACKING_ID` are applied to that slot.
- **Consequence:** a driver/config slot-count mismatch (e.g. device reports
  10 slots, config built for fewer) turns a new contact into a teleporting
  move of an existing one instead of dropping it.
- **Reproduction:** `out_of_range_slot_must_not_corrupt_previous_contact`
  (`crates/kon-hal-linux/tests/audit_adversarial.rs`) fails on candidate —
  contact at (100,100) receives a Move to (500,500) from slot 99 events.
- **Fix:** track an "unknown slot" state: when slot selection is out of
  range, suppress position/tracking updates until a valid slot is selected
  (SYN_REPORT still flushes other slots).
- **Validation:** adversarial test + recorded-stream case with slot 99.

### HAL-02 — MEDIUM — Hub swallows device-open failures, then blocks forever without diagnostic

- **Where:** `input.rs:552-562` (inotify failure → best-effort `None`),
  `:664-673` (`if let Ok(file) = File::open(...)` — errors dropped, no
  event, no log), `:571-593` (`poll(-1)` on inotify alone).
- **Consequence:** permission-denied or vanished evdev nodes look exactly
  like "no touches yet" forever. An operator gets no signal to fix
  permissions/udev rules. (With neither devices nor inotify it does error —
  `NotFound` at :571-575 — so the silent case is specifically
  open-failure + inotify-present.)
- **Fix:** collect open errors: emit a `LinuxInputEvent::OpenFailed(path,
  error)` (or record `last_error()` on the hub) during `rescan()`.
- **Validation:** hub test with a discoverable-but-unopenable node
  (chmod 000 fixture) expecting the diagnostic event.

### HAL-03 — MEDIUM — `poll()` EINTR becomes a fatal `Io` error; no wake/shutdown path

- **Where:** `input.rs:593-596` (`n < 0 → Err(Io(last_os_error))`), blocking
  `poll(..., -1)` with no self-pipe/eventfd.
- **Consequence:** any signal (SIGWINCH-class benign interruptions included)
  spuriously fails the caller of `next_event()`; a thread blocked in
  `next_event()` cannot be cancelled cleanly at shutdown (no wake fd).
- **Fix:** retry on `EINTR`; add a wakeup fd (eventfd/pipe) polled alongside
  devices with a `wake()` method.
- **Validation:** signal-raising test against a fixture hub (or at minimum a
  code-level EINTR retry with a wake-fd unit test using a pipe).

### HAL-04 — MEDIUM — Battery "readable" probe uses `exists()`; unknown reading overwrites last-good cache

- **Where:** `crates/kon-hal-linux/src/battery.rs:152-173` (goodness =
  any of capacity/status/voltage_now `exists()`), `:118-123` (Ok reading
  replaces cache), `:183-195` (`info()` falls back to last-known-or-0).
- **Evidence:** an existing-but-unreadable attribute (EIO/EACCES — real sysfs
  failure modes) parses as `None`; the resulting all-unknown reading is
  stored as the new last-good with `stale=false`, destroying the fallback.
  `info()` then reports `0% / Discharging` for a battery last seen at 55%.
  The documented contract says stale fallback exists precisely for failed
  reads (battery.rs:39-41) — the probe defeats it.
- **Reproduction:** `unreadable_capacity_must_serve_stale_last_good` fails on
  candidate: second `reading()` has `percent=None, stale=false`.
- **Fix:** probe by *successful read* of at least one indicator (or treat a
  reading with all of capacity/status/voltage `None` as failure); only
  replace cache on a reading that contains at least one real value.
- **Validation:** adversarial test + existing fixture tests.

### HAL-05 — LOW — Frontlight `level()` clears stale when only the white channel read OK

- **Where:** `crates/kon-hal-linux/src/frontlight.rs:165-174` (clear if
  white readable, regardless of warm serving cached fallback); also
  `set_level` clears stale before writes are attempted (:180ff).
- **Consequence:** `is_stale()` can falsely report fresh hardware state.
- **Fix:** clear stale only when *both* present channels read successfully
  (and after successful writes in `set_level`).

### HAL-06 — INFO (documented tradeoff) — Infallible trait surfaces mask unknown hardware

`kon-hal::Battery::info()` maps missing → `0%`, `Unknown/NotCharging` →
`Discharging` (battery.rs:176-196); `Frontlight::level()` returns 0 for
missing channels; refused suspend keeps prior state (`power.rs:112-116`).
All documented in-tree with the rich APIs (`reading()`, `last_error()`,
`capabilities()`) as the honest path. Acceptable *if* callers use them; the
risk is a future runner that only polls the trait. Recommendation: when the
HAL is wired into a runner, that runner must surface `last_error()`/
staleness in its UI/diagnostics (add to the wiring checklist in the
remediation plan). The rich battery API itself is exemplary: kernel units
preserved/µV→mV once, signed `current_now` never interpreted, unknown stays
unknown (battery.rs:3-8,164-173).

### HAL-07 — LOW/INFO — Blocked backend claims a panel size before any connector exists

`BlockedDrmBackend::capabilities()` returns `Ok(default)` (display.rs:200-204)
and `DrmDisplay::new` falls back to the Kon-Tiki 2 size (:242-246), so
`info()` reports 1872×1404 partial-capable-looking state while `present`
fails BLOCKED. Honest failure is preserved where it matters; the size claim
could mislead a future UI into planning layout. Fix with RND-03 (size must
come from verified discovery; `Created` state should report unknown/zero or
the constant explicitly labelled as assumed).

### HAL-08 — LOW (suspicion) — Tracking-ID switch mid-frame within one slot

`input.rs:336-356`: if the tracking ID changes while a slot is already down
in the same frame, the decoder emits Move (or nothing) under the new ID
rather than Up(old)+Down(new) — consumers may see Moves for an id never Down.
Kernel reachability unproven (normal drivers lift before reuse). Fix when
touched: in `flush_frame`, treat id change on a down slot as Up+Down.

### HAL-09 — LOW (suspicion) — Touch classification doesn't require SLOT/TRACKING_ID

Discovery requires `BTN_TOUCH` + MT X/Y (`input.rs:460-462`); a protocol-A
device could classify as touch while the protocol-B decoder produces no
contacts (gated at :332-335). Add `ABS_MT_SLOT`/`ABS_MT_TRACKING_ID` +
`BTN_TOUCH` to the capability requirement when real FT5436 enumeration is
available to confirm.

### HAL strengths (KEEP)

- Pure decoder with frame-boundary emission, stale-coordinate clearing on
  new tracking ID, `BTN_TOUCH` release-all, correct `SYN_DROPPED`
  lift-all/resync contract (:299-377); clamp/rotate math correct (:380-394);
  orientation uncertainty documented as UNKNOWN, never shipped as fact.
- Frontlight writes only standard `brightness`, scaled per-channel from
  `max_brightness` (frontlight.rs:50-56); unknown channel names ignored,
  never guessed.
- Power never writes `/sys/power/state`; suspend `Unsupported` by
  construction (power.rs:80-98).
- The 4 unsafe blocks (init/inotify_add_watch/from_raw_fd/poll,
  input.rs:552-593) are correctly guarded: `fd >= 0` before
  `from_raw_fd` (ownership taken once, dropped on watch failure — no leak),
  `#[repr(C)] PollFd` matches the kernel struct, `nfds: u64` is correct for
  LP64 (`nfds_t` = unsigned long) on the documented aarch64/x86_64 targets.
  32-bit targets would break the ABI — documented targets only (INFO).

## 3. Web simulator findings (`kon-sim-web`, `kon-sim`, `kon-cli`)

Severity calibration: on loopback (default) these are robustness issues
against a local attacker who already has local code execution; off-loopback
they are remotely exploitable resource-exhaustion/auth issues. Ratings give
both.

### WEB-01 — HIGH (non-loopback) / MEDIUM (loopback) — Unbounded threads & queues, no deadlines

- **Where:** `server.rs:155` (thread-per-connection spawn, no cap),
  `:245` (only `set_nodelay`; no read/write timeout anywhere in the crate),
  `:129,363` (unbounded `mpsc::channel` for events and per-client outbound),
  `ws.rs:151-153` (writer blocks in `write_all` on a slow consumer),
  `server.rs:150` (accept error → bare `continue`, no backoff → busy-spin
  under FD exhaustion).
- **Evidence:** a slow/non-reading WebSocket consumer makes the host worker
  queue unbounded ~2.6 MiB full-panel patches (cloned per client,
  server.rs:513-514) until OOM; slow-loris heads hold threads forever (each
  with the unbounded read loop in `http.rs:38-64`, capped at 16 KiB head —
  memory-safe but time-unbounded).
- **Reproduction:** `partial_head_must_be_closed_after_deadline`
  (`crates/kon-sim-web/tests/audit_adversarial.rs`) fails on candidate: the
  server never closes a stalled partial head.
- **Fix:** (a) `set_read_timeout`/`set_write_timeout` on accepted streams
  (e.g. 5 s head, 10 s write); (b) bounded outbound channel
  (`sync_channel` small bound) with drop-client-on-full policy in the host
  worker; (c) connection cap in the accept loop (counter + reject 503);
  (d) backoff sleep on accept error.
- **Validation:** adversarial slow-loris + slow-consumer tests (consumer
  that never reads while operator spams page turns; assert memory bounded
  and other clients still served).

### WEB-02 — MEDIUM (HIGH with WEB-01 on a LAN) — Non-loopback bind without token is allowed

- **Where:** `server.rs:24` doc ("use 0.0.0.0 only with a token") vs the code:
  `start()` accepts any bind with `token: None`; `run()` prints a warning
  only (`server.rs:195-198`); `kon-cli` passes `--bind` through with a
  console warning. README example (`--bind 0.0.0.0 --token s3cret`) is safe;
  the dangerous invocation is one flag away.
- **Reproduction:** `non_loopback_bind_without_token_must_be_refused` fails
  on candidate (0.0.0.0 start with token=None succeeds).
- **Fix:** in `start()` (library level, not just CLI), refuse
  non-loopback/unspecified binds when `token` is `None` or `Some("")`
  (see WEB-03). Allow explicit opt-in via a config flag if ever needed.
- **Validation:** adversarial test; CLI test with `--bind 0.0.0.0` no token
  expecting failure message.

Note also: even with a token, transport is plain HTTP/WS — the token is
sniffable/replayable on a LAN. The docs already steer to SSH forwarding;
the refusal above makes the safe path the only easy path.

### WEB-03 — LOW — Empty token authenticates (`?token=`)

- **Where:** `server.rs:302-307` (`Some("")` matches empty query token);
  `kon-cli` accepts `--token ""`.
- **Reproduction:** `empty_token_must_not_open_the_interface` — candidate
  returns `HTTP/1.1 200 OK` for `/?token=` with token `Some("")`.
- **Fix:** treat `Some("")` as `None` at config construction (or refuse it);
  use constant-time comparison for the token (low value on loopback, cheap
  to add with a byte-wise fold).
- **Validation:** adversarial test; `?token=` and no-token both 401.

### WEB-04 — MEDIUM — Shutdown doesn't close live client sockets; join can hang

- **Where:** `server.rs:88-111` (shutdown signals threads; existing client
  streams are never shut down), `:390-410` (`writer.join()` with no socket
  shutdown/timeout — a writer blocked in `write_all` to a slow client hangs
  `websocket()` return, and the accept/worker `join()` in `SimServer::join`).
- **Consequence:** embedded/library shutdown can hang or return while
  detached connection threads linger, holding FDs and the snapshot.
- **Fix:** track live streams (or clone-and-shutdown_all on shutdown);
  set write timeouts (WEB-01 fix (a) mostly covers it); join with the
  shutdown flag checked in writer loop via bounded recv timeout.
- **Validation:** test: connect idle WS client → `server.join()` must return
  within ~2 s and the client socket must observe EOF.

### WEB-05 — MEDIUM (suspicion) — `origin_ok()` trusts the client-supplied `Host`

- **Where:** `server.rs:309-325`: Origin authority is compared to the
  request's own `Host` header; no loopback-Host allowlist; token defaults
  to `None`.
- **Consequence:** cross-site hijacking is blocked for the naive case, but a
  DNS-rebinding origin becomes "same-origin" to the loopback server (its
  rebinding Host matches by construction). Protection then depends on
  browser private-network-access enforcement, which varies.
- **Fix:** when bound to loopback, additionally require `Host` to be a
  loopback authority (127.0.0.1/::1/localhost with the bound port); keep the
  Origin↔Host check for non-loopback+token mode.
- **Validation:** request with `Host: evil.example` + matching Origin must
  be rejected on a loopback bind.

### WEB-06 — LOW — Pipelined bytes after the request head are discarded

`http.rs:38-64` reads whole 1024-byte chunks and parses the accumulated
buffer; bytes after `\r\n\r\n` in the same segment are consumed and lost
(a WebSocket client pipelining its first frame with the upgrade request
would desync). Browsers wait for 101, so impact is narrow. Fix requires
returning leftover bytes to the WS reader — small change to
`read_request`'s return type.

### WEB-07 — LOW — WebSocket handshake/framing leniency

`ws.rs:24-37,64-77,106-119`: `Connection` header, version, and key-shape
validation omitted; RSV bits and minimal-length encoding ignored; control
frames up to 64 KiB accepted and echoed as oversized Pongs (`server.rs:
397-399`) — RFC 6455 requires control payloads ≤ 125 bytes, so strict
clients may misbehave; compliant browsers tolerate all of this. Masking,
UTF-8 validation, and frame-size caps (64 MiB max frame) are enforced
correctly — the leniency is interop risk, not a security hole, except the
oversized-pong echo (bounded by the frame cap; cap control frames at 125
on receipt).

### WEB-08 — LOW — Encoders panic instead of returning errors (cross-ref RND-13)

`kon-render/src/png.rs:19-25` `assert!`s dimensions; `kon-sim/src/
capture.rs:8-14` same for PGM. Unreachable from fixed-panel internal
callers; a library misuse panics. Return `io::Result` (RND-13).

### Web strengths (KEEP)

Loopback default in both `server.rs:36-43` and `kon-cli`; exact-match route
allowlist with zero filesystem serving (no path traversal surface exists);
token checked on *all* routes when configured; head cap 16 KiB
(`http.rs:10`), frame cap 64 MiB (`ws.rs:11,79-84`); client masking + UTF-8
enforced; strict/clamped command parsing (`protocol.rs:98-131` — the entire
input surface is five fixed commands, no command execution); `read_exact`/
`write_all` with a single writer thread per socket (no partial-write
bugs found); CSP header present (`http.rs:113-114`); `Cache-Control:
no-store`; no session state; newly connected clients get exactly one full
frame then patches only; idle connections receive nothing (verified in
tests, and idle CPU 0.000% measured).

## 4. Hand-rolled HTTP/WebSocket/PNG — architecture decision

**Decision: KEEP in-tree for the loopback developer simulator, after
WEB-01..04 hardening; REPLACE only on defined triggers.**

- Footprint today: `kon-sim-web` has **zero** external dependencies; the
  whole transport (http.rs 154 + ws.rs 296 + protocol.rs 206 + server.rs
  522 lines) compiles into the musl binary with no async runtime. A vetted
  stack (tiny_http + tungstenite or an axum/tokio class stack) would add
  either a modest sync surface (acceptable) or a full runtime + hundreds of
  transitive crates (disproportionate) for one fixed HTML page, one
  screenshot route, and a 5-command control channel.
- The protocol *content* (Gray8 damage patches, command set) is bespoke
  either way and stays behind `protocol.rs` regardless of transport choice.
- PNG: stored-DEFLATE encoding is deterministic, dependency-free, and
  adequate for screenshots/downloads (PERF-01: ~7.6 ms and 2.6 MB per full
  frame on host). It is used for operator artifacts, not device transport.
  Keep; revisit only if screenshot size/transfer becomes a workflow pain.
- Replace triggers: LAN-facing deployment, multi-user/TLS termination,
  need for WS fragmentation/extensions/permessage-deflate, or maintenance
  burden exceeding the hardening cost. If triggered, swap the transport
  behind `protocol.rs` with a small *sync* vetted stack first; an async
  framework is justified only by a concurrency requirement the current
  thread-per-connection model cannot meet.
- The same logic endorses the hand-declared poll/inotify ABI in
  `kon-hal-linux` for the documented 64-bit targets; switch to `libc`
  bindings only if 32-bit support or more syscalls appear.

## 5. Repository / supply-chain hygiene (verified)

- 140 tracked files; largest are the four licensed DejaVu fonts (<0.75 MB)
  and sanitized screenshots. No firmware/blobs/binaries/target artifacts
  tracked (`artifacts/` holds only `.gitkeep`).
- No secrets, credentials, private keys, MACs, or device serials found
  (only documentation placeholders: `--token s3cret` example and the
  `00:00:00:00:00:00` invalid-address example in the wireless runbook).
- Licenses: workspace MIT; every lockfile package is permissive
  (MIT/Apache/Zlib/ISC/Unlicense/Unicode-3.0 OR-combinations); DejaVu fonts
  ship their Bitstream license file. No copyleft/GPL in the tree.
- `unsafe`: confined as described in HAL strengths; 11 of 14 crates carry
  `#![forbid(unsafe_code)]`. Missing only in `kon-demo`, `konctl`, and
  bin stubs (INFO: add the attribute; `kon-hal-linux` documents why not).
- Wireless templates: sshd key-only + `prohibit-password` is right for
  bring-up; `DNSSEC=no` in resolved is a deliberate LAN trade-off to
  revisit before any product rootfs; `rmtfs` template is correctly
  `.example`-only and RAM-backed. No template is installed by the builder
  (ARCH-09) — ensure that remains true until each is reviewed for product.
- Dependency hygiene note: audit the lockfile *per target* — the 97 locked
  packages are mostly other-target `minifb` backends; the device build
  compiles four external crates (see architecture report §2).

## 6. Test gaps (HAL/web)

HAL: no live `InputHub` tests (poll/inotify/hotplug/open-failure/EINTR);
no uinput fake-device orientation/range validation; untested out-of-range
slot (now seeded), mid-frame tracking switch, unreadable-but-existing
battery attributes (now seeded), warm-only frontlight stale.
Web: no slow-loris/oversized/slow-consumer/exhaustion/shutdown-with-clients/
rebinding-Host/empty-token tests (empty-token, slow-loris, and
bind-refusal now seeded in `crates/kon-sim-web/tests/audit_adversarial.rs`);
no fragmented/oversized-control-frame WS tests; PNG has no independent-
decoder cross-check (both encoder tests inflate with their own block
parser — at least validate one screenshot with a system PNG decoder in CI).
