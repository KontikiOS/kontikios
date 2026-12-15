# KontikiOS Userspace — Remediation Plan

Candidate `2ad525e` (`consolidation/userspace-v2`). This plan sequences every
finding from the five companion audits into gates. Nothing here is authorized
to change production code yet — this branch (`audit/userspace-final-v2`)
contains only these reports and additive offline tests.

**Verdict recap:** READY_WITH_LIMITATIONS for `main` as an offline prototype;
BLOCKED for live wiring (block backend, real panel presentation, LAN exposure)
until Gate B closes.

## Gate A — before/at merge to `main` (documentation + tiny hardening)

These protect the *published* artifact as-is. Most are hours, not weeks.

| # | Item | Findings | Why now |
|---|---|---|---|
| A1 | Merge these five audit reports with the candidate; list known limitations in `docs/architecture/userspace-integration.md` §3/§4 addendum (unsigned manifests, self-asserted identity, backup wiring, WEB/RND/HAL residuals, PERF-02 unknown) | all | The candidate's own docs currently *overstate* installer readiness (identity/backup presented as enforced) |
| A2 | Refuse non-loopback bind without a non-empty token in `kon_sim_web::start()`; treat `Some("")` as no-token; reject empty token in `kon-cli` | WEB-02, WEB-03 | Small, closes the one-flag LAN exposure of the shipped binary; default loopback unchanged |
| A3 | Clip `Label::draw` to its rect (`push_clip`); clamp-at-use for `ListView::item_height` and `Slider` range | RND-07, RND-08 | Three-line-class fixes removing the easiest SDK panics/corruption |
| A4 | Battery: probe by successful read; never overwrite last-good cache with an all-`None` reading | HAL-04 | ~5 lines, restores documented stale contract |
| A5 | Manifest: checked u64→u32 narrowing for `format_version`/`partition_count` | INST-09 (part) | Two lines; removes the wrap-to-valid hole |
| A6 | Add `#![forbid(unsafe_code)]` to `kon-demo`, `konctl` (and bin stubs) | hygiene | Prevents future silent unsafe creep |
| A7 | `build-arm64.sh`: add `--release` (stripped) artifact path; keep debug repro check | PERF-06 | Device artifacts shrink 14 MB → ~3 MB |

Gate A exit criteria: `cargo fmt/clippy/test` green; the 16 ignored
adversarial tests for A2–A5 items turned into passing tests (un-ignored);
existing 155 tests still pass unchanged in intent.

## Gate B — before any live wiring (block backend / real present / LAN web)

Hard blockers, in dependency order:

1. **Display contract first (docs + adapter shape).**
   - Rewrite backend guidance around the userspace SEPDC service
     (RND-05, ARCH-01/02): SDK/host supply Gray8 + damage + intent; the
     service owns prev-level retention, WBF, temperature gating, wire
     packing (325×1423), sequencing; kernel transports only.
   - Fix `DrmDisplay` semantics: no `Completed` before `wait` (RND-01),
     per-sequence buffer lifetime or internal wait-gate (RND-02), strict
     size validation (RND-03), size from verified discovery (HAL-07).
   - Host two-phase present/confirm so failed presents re-queue damage;
     runners call `wait()` (RND-04). Document prev-level/unknown-state
     obligations on the trait (RND-06).
   - *Exit:* adversarial tests RND-01/RND-03 green; a fake SEPDC-shaped
     backend test (retains prev levels, rejects unknown-state waveform
     selection, simulates async completion) passes against `kon-host`.
2. **Installer trust chain.**
   - Ed25519 manifest signatures + pinned keys, vetted crypto crate
     (INST-01, ARCH-07); replace hand-rolled SHA-256 in the same step with
     NIST multi-block vectors.
   - Observed-device identity (DT/sysfs under RAM-boot preflight) wired
     into `run_install`; battery gate enforced; remove hard-coded
     `gpt_verified` (INST-02).
   - Backup verification on the install path (existence+size+SHA-256,
     canonical off-host check by device), manifest cannot opt out
     (INST-03).
   - Real free-space query (INST-04); install lock (INST-05); hardlink/
     non-regular final-component rejection (INST-07); journal error
     propagation + state-first recovery classification (INST-08);
     tx monotonicity + checked seq (INST-09 rest); `slot-sim` through the
     safe backend (INST-10); builder newline/firmware-symlink gates
     (INST-11).
   - Directory-race (INST-06): acceptable only under the documented
     single-operator, root-owned-target threat model; record the model in
     the installer README as a hard precondition. `openat2` fd-based
     traversal + post-rename hash if the model ever widens.
   - `--fault` hook removed/feature-gated out of release binaries
     (INST-12).
   - *Exit:* adversarial tests INST-03/07/09 green; concurrent-install
     test; forged-manifest and same-device-backup tests rejected;
     fault-injection suite still green at every stage.
3. **Web exposure hardening (if LAN mode is ever enabled).**
   - Socket read/write deadlines, bounded channels with drop-slow-client,
     connection caps, accept-error backoff (WEB-01); loopback-Host
     allowlist for rebinding resistance (WEB-05); shutdown closes client
     sockets (WEB-04); control-frame ≤125 B enforcement (WEB-07).
   - *Exit:* slow-loris and slow-consumer tests green (WEB-01 seeded);
     otherwise keep the server loopback-only (Gate A2 refusal makes this
     structurally enforced).
4. **Linux HAL robustness for the FT5436 wiring milestone.**
   - Unknown-slot suppression (HAL-01), open-failure diagnostics (HAL-02),
     EINTR retry + wake fd (HAL-03), frontlight stale correctness (HAL-05).
   - *Exit:* adversarial HAL-01/HAL-04 tests green; hub test with
     unopenable fixture node emits diagnostic. (Orientation/range on real
     hardware remains a device-validation task, UNKNOWN today.)

## Gate C — scheduled improvements (after first device light)

- **PERF-02 investigation:** allocation profile of the musl binary
  (counting allocator / DHAT), glyph-cache bound (RND-09), then re-measure
  RSS on device. Bound cache and clamp `TextStyle` size (RND-09) can land
  earlier with Gate A if desired — both are small.
- **Geometry/drawing hardening:** saturating `Rect::inset`/`union`, checked
  radius/size inputs, `stroke_rect` clip correctness, capture-clear on
  disable, host contact-id/suspend semantics, `surface()`/`encode_png`
  error returns (RND-10..RND-14, WEB-06/08). Cheap, batchable.
- **Damage quality for the SEPDC service** (PERF-03) and drag coalescing
  (PERF-04) — design with the service, measure on device first.
- **SDK evolution:** decide fat-vs-split `kon-sdk` (ARCH-03) and shell↔
  settings peer-app launch (ARCH-04) when a second external app appears.
- **Wireless productization:** install templates from the rootfs builder,
  review sshd/resolved choices for product, validate on hardware
  (ARCH-09). Keep `rmtfs` RAM-backed until modem data ownership is proven.
- **CI additions:** system PNG decoder cross-check for screenshots;
  qemu-aarch64 test run for the musl binaries when available; per-target
  dependency audit in release checklist.

## Explicitly keep (do not churn)

Layered crate graph and intent-only HAL; persistent-framebuffer +
event-driven host (no timers, no refresh loop ever); pure evdev decoder
design; blocked-until-verified real backends; dependency-free `konctl`
structure (crypto provider swap excepted); hand-rolled loopback web
transport (ARCH-06 triggers defined); stored-DEFLATE PNG for now;
double-buffered A/B state + CRC journal design; fault-injection test
style; honest UNKNOWN/BLOCKED documentation culture — the fixes above are
mostly *extending* that honesty from prose into enforced code paths.

## Evidence attached to this audit branch

- `tools/konctl/tests/audit_adversarial.rs` — 3 ignored defect tests
  (INST-03/07/09) + 1 passing control. All 3 fail on candidate when run
  with `-- --ignored`.
- `crates/kon-ui/tests/audit_adversarial.rs` — RND-07/08 (3 tests, fail).
- `crates/kon-render/tests/audit_adversarial.rs` — RND-09/11/13 (3, fail).
- `crates/kon-hal-linux/tests/audit_adversarial.rs` — HAL-01/04, RND-01/03
  (4, fail).
- `crates/kon-sim-web/tests/audit_adversarial.rs` — WEB-01/02/03 (3, fail).
- Suite state on this branch: `cargo test --workspace` = **156 passed,
  16 ignored**; `cargo clippy -- -D warnings` and `cargo fmt --check`
  clean; candidate's original 155 tests untouched and passing.
- Independent re-verification: fmt/clippy/test on candidate (155 pass),
  ARM64 musl build + double-build reproducibility hashes identical to the
  integration report, feature-combination checks, license/hygiene scans,
  host performance measurements and micro-benchmarks (see performance
  report for methods and caveats). No device was used; no production code
  was modified.
