# KontikiOS Userspace — Remediation Report

Branch `audit/userspace-final-v2` on candidate `2ad525e`
(commits `72cfd55`…`cc519ab` on top of the audit commits `2b7999b`/`a4982aa`).
All 16 previously-ignored adversarial tests are now ordinary passing tests.
No new features, no new dependencies, no block backend, no device access.

## Finding → fix mapping

### Renderer / display contract (`72cfd55`, `9011e88`, `01c2b54`)

| Finding | Fix |
|---|---|
| RND-01 Completed-at-commit | `DrmDisplay` stays `Presenting` after `present`; only `wait()` sets `Completed`. Mock lifecycle test updated. |
| RND-02 Buffer reuse | `present()` internally waits any unconfirmed prior sequence before rewriting the single buffer; `pending` tracked explicitly. |
| RND-03 Size conflation/truncation | Frame/buffer size mismatch is `InvalidSurface` in adapter and mock backend; no silent `min()` crop. |
| RND-04 Damage consumed pre-present | Two-phase host lifecycle: pending `Update`, `present_succeeded()`/`present_failed()`; unconfirmed damage restored at next commit, failed Full upgrades next refresh. Desktop runner presents+waits and requeues on error; web runner confirms after publish (clients resync via full frame). Regression tests added in `kon-host`. |
| RND-05 Docs vs SEPDC | `native-sdk.md` future-backend section and `LINUX_HAL.md` §5 rewritten around the SEPDC-service boundary (sole DRM master, wire packing, flip ≠ completion); `01c2b54`. |
| RND-06 Trait obligations | `kon-hal` `present()` docs: retain prev levels, unknown state never invented; framebuffer initial white documented as logical-only. |
| RND-12 stroke_rect | Strokes original rect edges (per-fill clipping), no spurious clip-edge border. |
| RND-11 (framebuffer part) | `draw_line` i64 Bresenham with clamped brush, `fill_circle` i64 distances + clamped radius, `draw_text` saturating baseline. |
| RND-13 | `Framebuffer::surface()` and `encode_png()` return errors instead of panicking/asserting. |

### UI / render hardening (`64e30d7`)

| Finding | Fix |
|---|---|
| RND-07 Label spill | `Label::draw` and `draw_text_centered` clip to their rect. |
| RND-08 Pub-field panics | `ListView` row height clamped at every use site; `Slider` range normalized (ordered) in `clamp`/`fraction`/`update_from_x` with i64 math. |
| RND-09 Glyph cache/size | Text size clamped to 512 px in `px()`; cache capped at 8192 glyphs/thread with clear-all eviction. |
| RND-10 Capture on disable | Disabling mid-press/drag cancels capture and reports `Changed`; widgets gain `cancel()`; same-id stale captures restart on re-Down. |
| RND-11 (geometry part) | `Rect::inset`/`union`/`from_size` saturate. |
| RND-14 (host part) | Suspend cancels pointer state; wake-consumed contacts synthesize no Up/Move; host regression tests. Multi-contact id collapse remains documented single-pointer host semantics (see Deferred). |

### Linux HAL (`3f254ad`)

| Finding | Fix |
|---|---|
| HAL-01 Slot confusion | Out-of-range `ABS_MT_SLOT` drops the unknown contact's updates (`current_valid` flag). |
| HAL-02 Silent open failures | `LinuxInputEvent::OpenFailed` emitted once per failing path (deduped); test added. |
| HAL-03 EINTR / no wake | `poll` EINTR retries; self-pipe + `HubWaker::wake()` releases `next_event` with `Err(Woken)`; wake test added. |
| HAL-04 Battery cache | Probe requires a successfully read indicator; percent regressing to unknown over a last-good value serves stale instead of overwriting cache. |
| HAL-05 Frontlight stale | Stale clears only when every present channel read (or wrote) successfully. |
| HAL-08 Tracking switch | Up(old)+Down(new) when tracking changes under a down slot in one frame. |
| HAL-09 Classification | Touch discovery also requires `ABS_MT_SLOT` + `ABS_MT_TRACKING_ID`; fixture updated. |
| HAL-07 | Fallback size documented as an assumption at the site; `present` still fails BLOCKED (see Deferred). |

### Web simulator (`367625f`)

| Finding | Fix |
|---|---|
| WEB-02 Unsafe bind | `start()` refuses non-loopback binds without a non-empty token (library-level, verified live: refusal exit 1; loopback HTTP 200 unaffected). |
| WEB-03 Empty token | Empty configured token never authenticates; constant-time token comparison. |
| WEB-01 Resource exhaustion | Head read deadline 2 s, write deadline 10 s, bounded event (1024) and per-client (8) channels with drop-slow-client, 64-connection cap, accept-error backoff. |
| WEB-04 Shutdown hang | WebSocket cleanup shuts the socket down before joining the writer. |
| WEB-05 Rebinding | On loopback binds, `Host` must name a loopback authority in addition to Origin==Host. |
| WEB-07 (partial) | RSV bits rejected; control frames limited to 125 bytes. |

### Installer / builder (`be22c86`, `7882b4e`)

| Finding | Fix |
|---|---|
| INST-03 Backup wiring | Planner always requires a complete backup manifest (flag cannot opt out); with `--backup-dir`, files are size+SHA-256 verified via `verify_backup_directory`. |
| INST-04 Free space | Caller figure capped by real `statvfs` free space on unix. |
| INST-05 No lock | `FileBackend` holds an exclusive non-blocking `flock` on the root; concurrent operations refused. |
| INST-06 (partial) | Slot-image SHA-256 re-verified after rename before staging. Directory-swap race remains (see Deferred). |
| INST-07 Hardlinks | `create_no_follow` refuses non-regular or multiply-linked final components. |
| INST-08 Journal | Journal errors propagate on install/confirm/rollback (boot_once keeps state authoritative by design); `recover()` classifies state-first with journal phase for the interrupted case. |
| INST-09 Replay/casts | Checked u64→u32 narrowing; tx replay/out-of-order guard in `run_install` (interrupted retries after `recover()` still allowed). |
| INST-10 slot-sim | Atomic temp+fsync+rename+parent-fsync writes; block-device paths refused. |
| INST-11 Builder | Newline filenames rejected (NUL-delimited check), firmware symlinks rejected, canonical `--out` re-checked after mkdir. Tests added. |
| INST-02 (partial) | `preflight-check --gpt-verified` is operator-supplied (default false) instead of hard-coded `true`. |
| PERF-06 | `build-arm64.sh` documents `--release` passthrough for device artifacts. |

## Verification evidence (this branch, re-run after all fixes)

| Check | Result |
|---|---|
| `cargo fmt --all --check` | PASS |
| `cargo clippy --workspace --all-targets -- -D warnings` | PASS (no issues) |
| `cargo test --workspace --offline` | **178 passed, 0 ignored** (baseline 155 + 23 new/un-ignored) |
| `cargo check --no-default-features` / `--all-features` | PASS |
| `./scripts/build-arm64.sh --offline` | PASS, static aarch64 musl ELFs |
| `./scripts/check-arm64-repro.sh` | PASS — `kon-shell 13ff24dc…698eb5`, `kon-settings c5fbdb75…025eaa9e53` (debug profile, new code) |
| Release musl build | PASS — kon-shell `6308b1fd…a777f58020a15cd22` (3.3 MB), kon-settings `e5987e13…`, konctl `264306ea…` (829 KB) |
| Live web smoke | loopback HTTP 200 (15,186 B); `--bind 0.0.0.0` without token refused (exit 1) |
| No device, no block backend, no push/merge/new worktree | respected |

## Explicitly deferred (Gate B restrictions preserved)

These were **not** fixed, deliberately — each needs device evidence, a
dependency/key-management decision, or a design that does not exist yet.
The corresponding functionality remains blocked exactly as before:

1. **INST-01 manifest signatures** — needs a vetted Ed25519 stack + pinned
   key management (new dependency decision). Until then: file/fake backends
   only, no live installs. Hand-rolled SHA-256 unchanged (ARCH-07).
2. **INST-02 observed identity/battery** — collecting DT/sysfs identity and
   enforcing battery/preflight gates needs the real device environment.
   Offline planner still validates manifest-declared format only.
3. **INST-06 directory-component race** — documented residual
   (`shortcut:` in code): no `openat2(RESOLVE_BENEATH)`. Precondition
   remains: target tree exclusively trusted, single-operator. Post-rename
   hash (above) narrows but does not close the window.
4. **INST-12 `--fault` CLI hook** — still shipped; no bypass found. Must be
   removed/feature-gated before any live release binary.
5. **Real DRM/SEPDC presentation** — `BlockedDrmBackend` unchanged; the
   fixed adapter is a template for a future SEPDC service client, not live
   wiring. No modeset code exists.
6. **WEB-06 pipelined bytes** after the HTTP head are still discarded
   (interop LOW; browsers never pipeline). Fragmentation/extensions remain
   unsupported by design.
7. **PERF-02 RSS root cause** — glyph cache is now bounded, but the
   ~65–73 MiB host heap was not allocation-profiled (no DHAT/valgrind on
   this host; musl/device profile is Gate C). Host numbers must not be
   extrapolated to SDM636.
8. **PERF-03 damage collapse policy, PERF-04 drag coalescing, RND-15**
   measurement clones — design with the future SEPDC service; measure on
   device first. `kon-ui` layout arithmetic extremes (RND-11 remainder)
   likewise panel-scale-safe today.
9. **RND-14 multi-contact ids** — host remains single-pointer (documented);
   suspend/wake contact bugs are fixed.
10. **State `seq` saturating increments** (`state.rs:196,205,217,232`) —
    unreachable at u64::MAX; checked conversion would need an API change.
11. **HAL-06 trait masking** — documented tradeoff kept; the future runner
    wiring must surface `last_error()`/staleness (checklist item).
12. **ARCH-03/04/08** — fat `kon-sdk`, shell→settings link, desktop-default
    feature: kept by design for 0.1.0; revisit triggers documented in the
    architecture audit.
13. **ARM tests under qemu** — not run (no qemu on host). ARM64 evidence is
    build + reproducibility only, as before.

## Status

The offline prototype is publication-ready with the limitations above
tracked in the audit reports. Gate B (live installer / real presentation /
LAN exposure) remains **BLOCKED** by items 1–5 — by construction, not by
oversight: there is still no block writer, no modeset path, and no
unauthenticated network surface in the shipped configuration.
