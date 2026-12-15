# Userspace Integration — Architecture, Subsystem Status & Validation

Status: **integrated offline candidate on branch `userspace`**
(worktree `kontikios-integration`). Nothing here has run on the physical
device; no kernel code was touched. Evidence labels follow `AGENTS.md`:
`VERIFIED_OFFLINE` below means built/tested on the host only.

## 1. Provenance — where every commit came from

Linear cherry-pick integration onto `main` (`a6fb2bf`). No merge commits,
no rewritten patches: each source commit keeps its diff and message; the
integration commits on top are the three `fix(integration)`/`style`/
`fix(konctl)` commits listed last.

| Source branch | Source commits | Integrated as (`userspace`) |
|---|---|---|
| `sdk-bootstrap` @ `c6fd69b` | `7c0b78b..c6fd69b` (8) | `a4f17dd..f9e33d9` |
| `qa/arm64-offline-build` @ `de57178` | `0865e91`, `007a3a7`, `de57178` | `cabd914`, `9cb5ced`, `16d8c72` |
| `kontikios-linux-hal` @ `534f884` | `534f884` only (its 3 QA commits `ce80667/479d1c3/8b60b26` are byte-identical duplicates of the QA branch — verified by empty `git diff` — so not duplicated) | `19a84aa` |
| `storage-architecture` @ `f4dfe74` (base of the installer branch) | `18b7317..f4dfe74` (5) | `11332ef..abf6644` |
| `installer/transactional-rootfs` @ `4589273` | `bbcc33d..4589273` (4) | `121bea0..2318dfb` |
| integration fixes | — | `0fadc9b` workspace membership for `tools/konctl`; `81d56b5` rustfmt+clippy for konctl; `81e9943` FileBackend symlink hardening (see §4) |

The union is exact: tree diff vs `kontikios-linux-hal` is precisely the
26 installer/storage files, and vs `installer/transactional-rootfs`
precisely the 92 SDK/HAL/QA files. All cherry-picks applied without
conflict (both `README.md` edits auto-merged).

## 2. Architecture (one workspace)

```text
crates/  (root Cargo workspace, aarch64-unknown-linux-musl target)
  kon-hal          backend-neutral HAL traits (display/frontlight/input/power/battery)
  kon-hal-linux    Linux backend: evdev decoder + discovery, sysfs
                   frontlight/battery, power gating (suspend unsupported),
                   MockDrmBackend + BlockedDrmBackend (real DRM BLOCKED)
  kon-render       Gray8 framebuffer, damage/clip, dithering, TrueType (DejaVu), PNG
  kon-ui           widgets/theme/layout
  kon-sdk          App/AppContext public contract
  kon-host         backend-neutral event loop, virtual HAL
  kon-sim          desktop minifb simulator (host only)
  kon-sim-web      browser simulator (HTTP+WS, damage patches)
  kon-cli          shared desktop/web/headless runner
  kon-shell        home/library/reader/apps shell app
  kon-settings     settings app (virtual frontlight/power/battery)
  kon-demo         reading demo
tools/konctl/      offline installer tooling (same workspace since 0fadc9b, one lockfile)
  device/gpt/allowlist/backup/image/preflight   identity, GPT, LBA allowlist, backup, ...
  state            double-buffered A/B state machine (try_count fallback, health-confirm, manual rollback)
  install          transactional installer: manifest, dry-run planner,
                   CRC32 journal, FileBackend (regular files only) + FakeBackend,
                   fault injection, interrupted-install recovery
  build-rootfs.sh  reproducible Debian 13 arm64 rootfs.tar + manifests (firmware-rejecting)
  main             CLI: verify-*/plan-install/install-file/install-{recover,boot-once,confirm,rollback}
docs/storage/      eMMC bring-up, RO safety, rootfs/installation/recovery designs, HW runbook
docs/screenshots/  sanitized headless renders (documentation, not firmware)
```

`kon-hal-linux` is deliberately **not** wired into `kon-shell`/
`kon-settings`/simulators: wiring is a separate supervised step, and
headless/web behaviour is unchanged by its presence.

## 3. Subsystem status

| Subsystem | Status | Evidence / blocker |
|---|---|---|
| SDK (`kon-sdk`/`kon-ui`/`kon-render`/`kon-host`), KonShell, KonSettings, KonDemo | `VERIFIED_OFFLINE` (host) | workspace tests, headless PNG render, web smoke (§5) |
| Desktop simulator (`kon-sim`, minifb) | `VERIFIED_OFFLINE` by tests; interactive window not exercised headless | feature-gated host-only |
| Web simulator (`kon-sim-web`) | `VERIFIED_OFFLINE` | `tests/server.rs` + live HTTP 200 smoke on loopback |
| `kon-hal-linux` evdev/sysfs parsing & mock DRM lifecycle | `VERIFIED_OFFLINE` | fixture/recorded-stream unit tests |
| `kon-hal-linux` on real FT5436 / Kon-Tiki 2 sysfs | `UNKNOWN` | crate never ran on device |
| Real DRM presentation (`BlockedDrmBackend`) | `BLOCKED` | no verified E-Ink DRM contract; no modeset is ever performed (`crates/kon-hal-linux/LINUX_HAL.md` §5) |
| Suspend/resume (`LinuxPower`) | `BLOCKED`/`UNSUPPORTED` by construction | `request_power(Suspended)` returns `Unsupported`, writes nothing |
| `konctl` offline verification (identity/GPT/allowlist/backup/image/preflight) | `VERIFIED_OFFLINE` | unit + fuzz/negative tests |
| Transactional installer, **file backend only** (manifest/planner/journal/A/B staging, fault injection, recovery) | `VERIFIED_OFFLINE` | unit tests at every fault point + CLI end-to-end smoke (§5) |
| Physical block-device writer | **does not exist** | `FileBackend`/`FakeBackend` are the only backends; `/dev`/`mmcblk` roots refused. Not implemented in this integration |
| Rootfs builder (`build-rootfs.sh --from-dir`) | `VERIFIED_OFFLINE` | byte-identical double build; firmware rejection tested |
| Rootfs builder (`--mmdebstrap` fresh trixie build) | `UNKNOWN` (not run: needs mmdebstrap + network/root) | `--from-dir` path is the validated offline path |
| ARM64 musl cross-build + offline reproducibility | `VERIFIED_OFFLINE` | §5 hashes; requires the rustup toolchain first in `PATH` (distro rustc lacks musl std — the QA script fails early on exactly this) |
| Anything on physical hardware | `UNKNOWN` | no device was used for this integration |

## 4. Installer file-backend security review

Reviewed `FileBackend` (`tools/konctl/src/install.rs`) for symlink/path
traversal, atomic rename, fsync and recovery. Findings and fixes
(commit `81e9943`):

- **Was:** `validate_rel_path` is lexical only (`..`/absolute/`\` rejected —
  that part was already sound, including `./x` via `Component::CurDir`).
  A symlink planted inside the target directory redirected writes:
  `write_image` used `File::create` (follows a final symlink),
  `atomic_write` created its predictable `<name>.bin.tmp` with
  `File::create`, intermediate symlinked directories escaped the root
  for read/write/remove, and the block-device guard was a string prefix
  check on the *unresolved* root (a symlink root into `/dev` bypassed it,
  and any root containing the substring `mmcblk` was refused).
- **Now:** root is canonicalized and re-checked (`/dev` prefix or any
  `mmcblk` component, must be a directory) before/after creation; every
  path prefix is checked with `symlink_metadata` (no symlinked
  intermediate component; final symlink refused except for
  rename-onto/remove operations that replace the link itself, never
  follow it); creates/opens use `O_NOFOLLOW` on Unix so the final
  component cannot be swapped between check and open; `FakeBackend::
  remove_rel` now validates its path like the other operations.
  Regression test `file_backend_refuses_symlink_escapes` covers final,
  intermediate, temp-file and root symlinks; CLI smoke (§5) re-checks
  end-to-end (`victim.txt` byte-identical).
- **Atomicity/fsync (already sound, one gap fixed):** image temp gets
  `sync_all` before hash-verify and rename; `atomic_write` is
  temp-write → fsync(file) → rename → fsync(dir); journal/state use the
  same path with double-buffered CRC32 records. Gap fixed: `fsync_dir`
  fsynced only the root — it now fsyncs the actual parent directory of
  the renamed/removed file, and `remove_rel` fsyncs too.
- **Recovery:** `recover()` deletes only `*.img.tmp.*`/`*.bin.tmp`
  entries, never touches slot images or newest-valid state, and reports
  the persisted journal phase; power loss at every stage was verified
  to keep the previous healthy slot bootable (unit tests + CLI faults).
- **Residual (documented in code):** `std` has no `openat2(RESOLVE_BENEATH)`;
  directory components are check-then-open, so a concurrent untrusted
  writer swapping directories *during* an install is out of scope — the
  target directory must not be writable by untrusted parties mid-install.
  There is also no install lock; concurrent installs into one target
  directory are not supported (single-operator CLI).

## 5. Validation performed (all host-side, offline)

Toolchain: rustc/cargo 1.100.1 (rustup, `~/.cargo/bin` first in `PATH`
for ARM64 scripts). Code state for the binary hashes below: `81e9943`
(the docs commit adding this file changes no compiled code).

| Check | Command | Result |
|---|---|---|
| Format | `cargo fmt --all --check` | PASS |
| Clippy (SDK + konctl, one workspace) | `cargo clippy --workspace --all-targets --offline -- -D warnings` | PASS (konctl lints fixed in `81d56b5`) |
| Tests | `cargo test --workspace --offline` | PASS — 155 tests (incl. 1 doc-test), 0 failures; `konctl` alone: 21 |
| ARM64 cross-build | `./scripts/build-arm64.sh --offline` | PASS — `kon-shell`, `kon-settings`, `konctl` are static aarch64 musl ELFs |
| Offline double-build reproducibility | `./scripts/check-arm64-repro.sh` | PASS — two separate target dirs, `--remap-path-prefix`, identical SHA-256: `kon-shell 772131db…cee56bdeae05`, `kon-settings 0576a908…338dc` (script hashes; un-remapped local build differs as expected) |
| Headless rendering | `kon-shell`/`kon-settings --headless --out *.png` | PASS — valid 1872×1404 Gray8 PNGs, visually verified non-blank |
| Web simulator | test suite + live loopback smoke (`--web --port 17800`, HTTP 200, 15186 B HTML) | PASS |
| Installer fault injection (library) | `power_loss_at_every_stage_keeps_bootable_state` + FileBackend full-install test | PASS — all 5 fault points; healthy slot byte-identical after recovery |
| Installer fault injection (CLI) | `install-file --fault …` ×5 against a builder-produced rootfs, then `install-recover` | PASS — during-image-write/before-rename clean temp on recover; corrupt-after-write hash-mismatch abort; before-state-write keeps prior state; after-state-staged → pending try_count=3 → 4 boots exhaust to healthy A |
| Rootfs builder reproducibility | `build-rootfs.sh --from-dir` twice with perturbed mtimes | PASS — `rootfs.tar`, `rootfs.manifest`, `install-manifest.txt` byte-identical; firmware/`linux-firmware` rejection covered by `tests/builder.rs` |
| Symlink hardening | unit test + CLI planted-symlink install | PASS — refused, outside victim file unchanged |
| Repo hygiene | `git ls-files` scan | PASS — no firmware/blobs/binaries/target artifacts tracked; largest tracked files are the licensed DejaVu fonts (<0.75 MB) and sanitized docs screenshots; `artifacts/` holds only `.gitkeep` placeholders |
| No block-device writer | source scan of `konctl` backends | PASS — only `FileBackend` (regular files under an explicit directory) and in-memory `FakeBackend` exist |

Not run / not claimed: `--mmdebstrap` network rootfs build, interactive
desktop (minifb) window, any on-device execution, `cargo test` for the
ARM64 target under qemu.

## 6. Safety invariants preserved

- No physical device was used; no ADB/fastboot/EDL commands; kernel trees
  and other agents' worktrees untouched; nothing pushed or merged.
- No block-device writer implemented; real DRM presentation and suspend
  remain `BLOCKED` (see §3).
- No new applications or user-facing features were added: the integration
  is the three source branches plus workspace/fmt/clippy/symlink fixes.
- Public-release gate (project `AGENTS.md`) is unchanged: permanent
  installation on hardware remains unauthorized until off-host recovery,
  protected ranges and stock restoration are hardware-verified.
