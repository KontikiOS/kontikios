# KontikiOS Userspace — Architecture Audit

**Candidate:** `consolidation/userspace-v2` @ `2ad525ee42cf3b29ce97d1e9b1709cde72c4d7fc`
(`kontikios-final-consolidation`), 27 linear commits on `main` (`a6fb2bf`), +21,269 lines.
**This audit:** worktree `kontikios-userspace-review`, branch `audit/userspace-final-v2`.
**Evidence:** `VERIFIED_OFFLINE` only (host builds/tests). Nothing ran on the device.
Platform target: Debian 13 ARM64, ONYX BOOX Kon-Tiki 2, SDM636, E-Ink 1872×1404.

Companion reports: `USERSPACE_SECURITY_AUDIT.md` (HAL/web/security findings),
`SDK_RENDERER_AUDIT.md` (RND-*), `INSTALLER_SAFETY_AUDIT.md` (INST-*),
`USERSPACE_PERFORMANCE_AUDIT.md` (PERF-*), `USERSPACE_REMEDIATION_PLAN.md`.

## 1. Verdict

**READY_WITH_LIMITATIONS** for publishing the candidate to `main` *as an offline
prototype*, with the limitations in the companion reports merged alongside and
tracked. **BLOCKED** for any step beyond offline use — wiring a block-device
backend, a real DRM/SEPDC presentation path, or LAN-exposed web serving —
until the HIGH gates in `USERSPACE_REMEDIATION_PLAN.md` are closed. No CRITICAL
defect is reachable in the candidate as shipped: the installer has no block
writer, the real DRM backend is blocked by construction, and the web simulator
defaults to loopback.

## 2. Dependency graph (verified with `cargo tree`)

```text
kon-hal            (0 deps)  traits: Display/Surface, Frontlight, Power, Battery, geometry
kon-render ──► kon-hal, fontdue ──► ttf-parser ──► core_maths ──► libm
kon-ui     ──► kon-hal, kon-render
kon-sdk    ──► kon-hal, kon-render, kon-ui        public App/AppContext contract
kon-host   ──► kon-sdk                            event loop, virtual HAL
kon-sim    ──► kon-hal, kon-render, kon-sdk, kon-host [, minifb if desktop]
kon-sim-web──► kon-sdk, kon-host, kon-render
kon-cli    ──► kon-sdk, kon-host, kon-render, kon-sim, kon-sim-web   shared runner
kon-demo   ──► kon-sdk, kon-cli, kon-sim
kon-settings► kon-sdk, kon-cli
kon-shell  ──► kon-sdk, kon-settings, kon-cli
kon-hal-linux ► kon-hal                           (not wired into any app/runner)
konctl (tools/)   (0 deps)                        offline installer tooling
```

The graph is acyclic and layered in the right direction: applications depend on
`kon-sdk`; `kon-host` sits above the SDK as the single event-loop/dispatch
implementation; simulators and `kon-cli` are adapters below apps. `kon-hal`
contains no Linux specifics (no device nodes, ioctls, or panel registers) —
verified in `crates/kon-hal/src/lib.rs:1-11`.

Device-relevant footprint is exceptionally small: the ARM64 musl build with
`--no-default-features` compiles exactly four external crates (`fontdue`,
`ttf-parser`, `core_maths`, `libm`). The 97-package `Cargo.lock` is dominated by
host/desktop `minifb` platform backends for other targets (Windows/WASM/X11/
Wayland) that are never compiled for the device. `konctl` and `kon-hal-linux`
have zero dependencies; their only FFI is three libc calls for poll/inotify.

## 3. Findings

### ARCH-01 — `kon-hal-linux` is isolated but its adapter is the wrong template (REFACTOR, pre-backend)

`kon-hal-linux` is deliberately not wired into `kon-shell`/`kon-settings`/sims,
and its real backend `BlockedDrmBackend` presents nothing
(`crates/kon-hal-linux/src/display.rs:189-223`) — both correct decisions today.
But the intermediate `DrmDisplay<B: DrmBackend>` adapter (`display.rs:228-334`)
is the shape a future implementer will copy, and it encodes three forbidden
semantics against the final-v2 E-Ink contract (`kernel-final-consolidation/
EINK_DISPLAY_CONTRACT.md`): completion at commit (RND-01), single-buffer reuse
without a wait gate (RND-02), and logical-size conflation with silent
truncation (RND-03). Classification: **REFACTOR before any real backend**;
the blocked backend itself is **KEEP**.

### ARCH-02 — Display contract docs target the wrong backend design (MEDIUM, docs)

`docs/architecture/native-sdk.md:125-135` prescribes converting Gray8 to a
"negotiated DRM format" inside a panel-owner `Display` impl, and
`crates/kon-hal-linux/LINUX_HAL.md:138-160` negotiates Gray8 buffer formats and
DRM damage clips with "policy stays in the kernel" (waveform/LUT/VCOM as driver
duties). The kernel final-v2 contract instead requires a **userspace SEPDC
service** as sole DRM master that packs Gray8 + retained previous levels into
325×1423 wire frames via WBF; the kernel/DRM layer only transports wire frames
and must never see a direct Gray8 modeset (`EINK_DISPLAY_CONTRACT.md:12-21`,
kernel audit EA-7). The `kon-hal` trait itself is compatible (intent-only
`present`/`wait`); the *guidance text* will misdirect the next implementer.
Fix is documentation-only and listed as P1 in the remediation plan. See RND-05.

### ARCH-03 — `kon-sdk` is a fat public API (ACCEPTABLE_TEMPORARY)

`kon-sdk` re-exports/hal depends on `kon-ui` (widgets/theme) and `kon-render`
(framebuffer/fonts/PNG) in one crate. Third-party apps therefore pull the whole
widget kit and the TrueType stack even for a trivial reader. For a 0.1.0
single-vendor SDK this is fine — it is also why exactly three apps exist with
zero glue. **KEEP for now**; if a third-party ecosystem emerges, split
`kon-sdk-core` (App/AppContext/events) from `kon-ui`/`kon-render` re-exports.
Not a defect; recorded so the decision is deliberate. The public widget fields
that break constructor invariants are a real defect (RND-08), separate from
this ergonomic choice.

### ARCH-04 — App-to-app coupling: `kon-shell` embeds `kon-settings` (ACCEPTABLE_TEMPORARY)

`kon-shell` depends on `kon-settings` to reuse `SettingsView` (shell §7 of
native-sdk.md). It works and avoids duplication, but an application crate
depending on another application crate is unusual for an SDK story: the shell
binary necessarily ships the standalone settings app's view code. Acceptable
for the integrated shell; when a real app launcher/protocol exists, settings
should be launched as a peer app through `kon-host`, not linked. No change
recommended before main.

### ARCH-05 — Virtual HAL duplication is intentional and bounded (KEEP)

`kon-host` provides in-memory `MemoryFrontlight/MemoryPower/MemoryBattery` for
simulators; `kon-hal-linux` provides sysfs/evdev implementations; `kon-sim`
and `kon-sim-web` each implement `Display` presentation over the host's
persistent framebuffer. This is duplication of *backend* code, which is the
point of the HAL split, and each implementation is small (sim display 195
lines, web patch protocol). No shared-code extraction is warranted.

### ARCH-06 — Hand-rolled protocols: keep transport, fix hardening (KEEP + harden)

`kon-sim-web` implements HTTP/1.1, WebSocket (RFC 6455 subset), and (in
`kon-render`) PNG encoding in-tree with zero dependencies. The audit's
recommendation (argued in `USERSPACE_SECURITY_AUDIT.md` §4) is **KEEP for the
loopback developer simulator after the WEB-* hardening**, because an async
framework (tokio-class) would add a runtime and a large transitive audit/binary
surface for one fixed page, one fixed panel, and five fixed commands. Replace
only the transport behind `protocol.rs` if the server ever becomes LAN-facing,
multi-user, TLS-terminating, or needs fragmentation/extensions. PNG stored
DEFLATE is a documented `shortcut:` (`png.rs:8`) — keep until screenshot
transfer size matters, then add a vetted compression backend behind
`encode_png`, not a framework migration.

### ARCH-07 — `konctl` hand-rolls SHA-256/CRC32 (REFACTOR when signatures land)

The crate is dependency-free; SHA-256 is original code (`digest.rs`) tested
only against the `"abc"` vector (`lib.rs:50-56`). CRC32 is trivial and fine to
keep. When Ed25519 manifest signatures are added (INST-01, required by design
Stage 4), the signing stack should be a vetted crate (e.g. `ed25519-dalek`
class) and SHA-256 should move to the same vetted provider in one step, with
multi-block NIST vectors. Until then the hand-rolled hash is a correctness risk
bounded by self-consistency (a wrong-but-deterministic SHA-256 still detects
accidental corruption, not adversarial substitution — which INST-01 covers).

### ARCH-08 — Feature flags: device build depends on `--no-default-features` (ACCEPTABLE_TEMPORARY)

Application crates default-enable `desktop` (`minifb`). The device build works
because `scripts/build-arm64.sh` passes `--no-default-features` workspace-wide
(verified: builds and reproduces bit-identically). Risk: a naive
`cargo build -p kon-shell --target aarch64-unknown-linux-musl` pulls `minifb`
(which dlopens X11/Wayland at runtime and needs platform build machinery).
The script is the documented path and fails early on the wrong toolchain —
acceptable, but the remediation plan lists making `desktop` opt-in or adding a
`embedded` profile as a cheap future hardening. See PERF-06 for the related
debug-profile issue in the same script.

### ARCH-09 — Wireless configs are templates, not yet product (KEEP as templates)

`configs/wireless/` (iwd, networkd, resolved, BlueZ, sshd, udev PM, rmtfs, modem
rproc) are sane, minimal, power-conscious templates; `rmtfs-ro.service.example`
is correctly suffixed `.example` with a never-write-eMMC rule. But nothing
installs them: `build-rootfs.sh` package list (`systemd,dbus,openssh-server,
ca-certificates,python3-minimal`) and copy logic do not include these files,
and no validation exists (`UNKNOWN` on hardware). KEEP as bring-up templates;
do not let their presence in the tree be read as "wireless works". The sshd
template binds all interfaces key-only (`PermitRootLogin prohibit-password`) —
right for a dev device, wrong to ship unreviewed in a rootfs; flagged in the
security report (§5).

### ARCH-10 — Rootfs builder manifest is line-based (LOW)

`build-rootfs.sh:101-105` rejects tab filenames and its comment declares
newline filenames unsupported, but only the tab is actually checked.
`find -printf` output with a newline in a filename silently corrupts the
tab-separated `rootfs.manifest` (the install manifest, which carries the
authoritative image hash, is unaffected). Also the firmware rejection
(`build-rootfs.sh:99-100`) matches only regular files under `*/firmware/*`;
a symlink into a firmware directory passes (tar stores the link). Both are
LOW for an offline builder whose output hash is independently verified, but
the manifest is the kind of artifact a future verifier may trust — fix by
rejecting newline too and checking symlinks (`-type f -o -type l`) in the
firmware gate. See INST-11.

### ARCH-11 — Test architecture is strong where it matters (KEEP)

Positive findings, because they shape what "fixed" means later:

- Pure, fixture-driven decoders: the evdev MT-B decoder is I/O-free and tested
  with recorded streams (framing, multi-slot, BTN_TOUCH release-all,
  SYN_DROPPED resync, rotation, disconnect) — the right boundary for hardware
  that does not answer yet.
- Fault injection at every transaction stage of the installer, including
  power-loss simulation and recovery proving the previous healthy slot stays
  bootable (`install.rs` tests; CLI `--fault` ×5 in the integration report).
- Symlink-escape regression tests for `FileBackend` (final/intermediate/temp/
  root symlinks) after commit `81e9943`.
- Builder reproducibility tests with perturbed mtimes; firmware and bad-arg
  rejection (`tools/konctl/tests/builder.rs`).
- Web integration tests: initial full frame, damage-only patches, idle
  no-traffic, token/origin checks, wildcard shutdown.

Gaps are enumerated per subsystem in the companion reports (no live InputHub
tests, no overflow tests for geometry/text sizes, no slow-client web tests, no
present/wait ordering tests — one existing test even encodes the wrong
completion semantics, RND-01).

## 4. Component classification

| Component | Class | Rationale |
|---|---|---|
| `kon-hal` traits + `Surface` validation | **KEEP** | Intent-only contract, checked geometry; needs only doc obligations (RND-06) |
| `kon-render` framebuffer/clip/damage | **KEEP** | Always clips, never under-reports damage; see RND-07/09/11/12 fixes |
| `kon-ui` widgets | **KEEP** (fix RND-07/08/10) | Timer-free retained model fits E-Ink; invariants need enforcement |
| `kon-sdk` | **KEEP** (ACCEPTABLE_TEMPORARY fatness, ARCH-03) | Snapshot `AppContext` design is sound |
| `kon-host` | **KEEP** (fix RND-04 contract) | Single event-loop implementation; damage lifecycle needs an ack story before a real backend |
| `kon-hal-linux` decoder/sysfs/parsing | **KEEP** (fix HAL-01..05) | Honest UNKNOWN/BLOCKED labelling throughout |
| `kon-hal-linux` `DrmDisplay` adapter | **REFACTOR** (pre-backend) | Wrong template vs SEPDC-service contract (ARCH-01, RND-01..03) |
| `BlockedDrmBackend` | **KEEP** | Fails closed, modesets nothing |
| `kon-sim` desktop | **KEEP** | Host-only by feature gate; 60 Hz minifb poll is host-side only |
| `kon-sim-web` transport | **KEEP + harden** (WEB-01..04), REPLACE only on LAN/multi-user trigger (ARCH-06) | Zero-dep is a feature at loopback scale |
| `kon-shell`/`kon-settings`/`kon-demo` | **KEEP** | Reference apps; ARCH-04 noted |
| `konctl` GPT/allowlist/state | **KEEP** | Checked arithmetic, CRCs, A/B recovery all verified sound |
| `konctl` install path | **KEEP offline; BLOCKED for live use** | INST-01..03 gates before any block backend |
| `build-rootfs.sh` | **KEEP** (fix INST-11) | Reproducible; two LOW gaps |
| Wireless config templates | **ACCEPTABLE_TEMPORARY** | Not installed by anything; UNKNOWN on hardware (ARCH-09) |

No component is classified UNSAFE *as shipped*: every dangerous capability
(real modeset, block writes, suspend, LAN exposure by default) is absent or
off by default. The UNSAFE classifications would attach to *wiring steps* that
skip the remediation gates.

## 5. Build/test evidence (independently reproduced in this audit)

| Check | Result |
|---|---|
| `cargo fmt --all --check` | PASS |
| `cargo clippy --workspace --all-targets -- -D warnings` | PASS |
| `cargo test --workspace` (candidate) | **155 passed**, 0 failed, 0 ignored |
| `cargo test --workspace` (this audit branch, incl. new tests) | 156 passed, 16 ignored (defect tests) |
| `./scripts/build-arm64.sh --offline` | PASS — static aarch64 musl ELFs |
| `./scripts/check-arm64-repro.sh` | PASS — `kon-shell 772131db…cee56bdeae05`, `kon-settings 0576a908…338dc` (identical to integration report) |
| `cargo check --no-default-features` / `--all-features` (host) | PASS |
| ARM64 tests under qemu | NOT RUN (no qemu on this host) |
| Interactive minifb window | NOT RUN (headless host; documented) |

Skipped: `--mmdebstrap` network rootfs build (needs network/root; the
`--from-dir` path is the validated offline one). No device was used.
