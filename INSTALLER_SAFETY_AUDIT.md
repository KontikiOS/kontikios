# KontikiOS — Transactional Installer Safety Audit (`tools/konctl`)

Candidate `2ad525e`, branch `audit/userspace-final-v2`. Evidence
`VERIFIED_OFFLINE`. Scope: `tools/konctl/src/*.rs`, `build-rootfs.sh`,
`tools/konctl/tests/builder.rs`; design cross-check against
`docs/storage/INSTALLATION_DESIGN.md`.

**Headline:** as shipped, the installer cannot damage a device — it has no
block-device backend at all (`FileBackend` on regular files below an explicit
directory + in-memory `FakeBackend`; `/dev`/`mmcblk` roots refused;
`install.rs:768-820`). Permanent installation remains **BLOCKED**, correctly.
The defects below are therefore graded as **gates before any live backend is
added**, calibrated to "what happens the day someone wires this planner to a
real partition". INST-01..03 must close before that day; INST-04..10 are
required hardening for the same milestone. No finding is graded CRITICAL
*today* because the dangerous capability does not exist yet.

## 1. Findings

### INST-01 — HIGH (live-installer gate) — Unsigned manifests and images; no signature verification

- **Design requirement:** Ed25519 over canonical manifest bytes against pinned
  keys (`INSTALLATION_DESIGN.md:72`, Stage 4).
- **Evidence:** `MANIFEST_KEYS` (`install.rs:115-137`) has no signature field
  and unknown keys are rejected (`:185-190`), so a signature cannot even be
  represented. `image_sha256` comes from the same unauthenticated manifest
  (`:221-224,496-511`). The crate has zero dependencies; the only
  "signature" strings in the code are GPT magics.
- **Consequence:** anyone who can supply both manifest and image stages an
  arbitrary rootfs by choosing its SHA-256. Integrity is self-consistent,
  never authentic.
- **Fix:** add an Ed25519 (or equivalent) signature over canonical manifest
  bytes + pinned owner public key(s), verified in `parse_install_manifest`/
  `validate_against` before any planning. Bring a vetted signing crate in one
  step with the SHA-256 provider (ARCH-07).
- **Validation:** forge-a-manifest test (modified image + recomputed hash,
  no valid signature → rejected); golden-fixture signed manifest accepted.

### INST-02 — HIGH (live-installer gate) — Device identity, battery, preflight are self-asserted in the install path

- **Where:** `install.rs:266-280` (`declared_identity()` fills MSM ID, board
  ID, boot sizes, fastboot product from constants), `:297-309`
  (`validate_against` verifies the manifest-derived identity against itself;
  battery hard-coded `None` + USB present; `require_unlocked_fastboot:
  false`; kernel version from the manifest at `:301-302,310-314`).
- **Evidence:** no collection from `/proc/device-tree`, sysfs, ADB, or
  fastboot exists in `main.rs`/`install.rs`. The real `<30%` battery logic
  exists in the library (`device.rs:176-190`) but is bypassed by the
  construction above. `verify_ram_preflight()` is never called by
  `plan_install()`/`run_install()`; the standalone `preflight-check` CLI
  hard-codes `gpt_verified: true` (`main.rs:222`).
- **Consequence:** a manifest naming the right strings installs on unknown
  hardware, low battery, or a non-RAM-only state. Wrong strings fail — that
  is format validation, not device authentication.
- **Fix:** separate two constructors: manifest-declared identity (format
  checks, offline) vs *observed* identity (sysfs/DT reads under the RAM-boot
  preflight), and require observed==reference before `run_install` when a
  live backend exists. Wire `verify_ram_preflight` into the install path;
  stop hard-coding `gpt_verified`.
- **Validation:** fixture with mismatched observed identity → plan rejected;
  low-battery fixture → rejected (the library logic already exists).

### INST-03 — HIGH (live-installer gate) — Backup verification is not wired into installation

- **Where:** `install.rs:445-454`: `backup_required=false` skips backup
  checks entirely (`let _ = &manifest.backup_manifest_name; // recorded for
  the audit trail` :453 — the name is never even opened); when required,
  only completeness (names/sizes, `backup.rs:111-127`) plus a lexical
  off-host string check (`backup.rs:100-109`) are applied.
  `verify_backup_directory()` (file existence + SHA-256) is **not called**
  by `plan_install`/`run_install`. Existing tests install successfully with
  fabricated zero hashes (`install.rs:1458-1467`).
- **Evidence:** `ensure_off_host_path` is a string-prefix check for
  `/dev/mmcblk`, `/mnt/emmc`, `/kontikios` — no canonicalization, no device
  comparison; symlinks/bind mounts/other eMMC mounts bypass it. Standalone
  verification follows symlinks when opening backup files
  (`backup.rs:137-152`).
- **Consequence:** `--backup-manifest` omitted with `backup_required=false`,
  or a "backup" placed on the target storage through another mount, permits
  installation with no verified rescue copy — violating the project's
  public-release gate.
- **Reproduction:** `manifest_cannot_opt_out_of_backup_verification`
  (`tools/konctl/tests/audit_adversarial.rs`) fails on candidate: planning
  succeeds with no backup at all.
- **Fix:** always require a verified backup for live installs regardless of
  the manifest flag (the flag may only *add* requirements); call
  `verify_backup_directory` in the planner (existence + size + SHA-256);
  canonicalize the backup path and compare its device against the target
  device (st_dev) for the off-host rule.
- **Validation:** adversarial test turns green; tampered-backup fixture
  rejected; same-device backup fixture rejected.

### INST-04 — MEDIUM — Free-space validation trusts caller-supplied bytes

- **Where:** `install.rs:720-722,741,869-870` (`free_bytes` is a constructor
  argument "e.g. from `df`"); `main.rs:302-305` requires `--free-bytes` but
  accepts any `u64` without querying the filesystem; planning compares the
  claim (`install.rs:481-493`); `plan-install` may skip the check entirely
  (`free_bytes: None`).
- **Consequence:** an incorrect/malicious claim passes planning; the copy
  then fails ENOSPC mid-transaction (contained today by temp-file staging,
  but a live installer could exhaust userdata or strand a half-written slot
  transition).
- **Fix:** query the real filesystem (`statvfs` on the target root) in
  `FileBackend::new` or in `run_install`; keep the parameter only as a
  test/fake-backend override.
- **Validation:** small tmpfs target → install refused before any write.

### INST-05 — MEDIUM — No install/state lock; concurrent invocations interleave

- **Where:** no lock/flock/O_EXCL anywhere in `tools/konctl/src` (grep
  empty). `run_install` does read-modify-write on state/journal
  (`install.rs:1193,1208-1219`); `boot_once`/`confirm_boot`/
  `manual_rollback` likewise (`:1285-1347`); temp names are deterministic
  (`slot_<s>.img.tmp.<tx>`, :1223); `recover()` deletes `*.img.tmp.*` files
  another process may be writing (`:1372-1376`).
- **Consequence:** concurrent operator/service invocations can interleave
  image rename and state commits, reuse sequence numbers, lose `try_count`
  updates, or have recovery delete a live temp image.
- **Fix:** exclusive lock file (`O_EXCL` create + pid, or flock via a small
  libc call — the crate is dependency-free, so raw syscall or a vetted
  `fs2`-class crate are both defensible; raw `flock(2)` FFI is 10 lines and
  consistent with existing style elsewhere in the workspace) held for the
  whole transaction and for boot/confirm/rollback/recover.
- **Validation:** two concurrent `install-file` processes on one target:
  exactly one proceeds, the other fails fast; lock released on crash
  (flock semantics) allows retry.

### INST-06 — MEDIUM — Directory-component race; no `openat2(RESOLVE_BENEATH)`

- **Where:** documented in-code (`install.rs:732-738`, `shortcut:` comment);
  `join()` checks components with `symlink_metadata` (`:829-858`) then
  returns a pathname reopened later by every operation. `O_NOFOLLOW`
  protects only the final component.
- **Consequence:** a local writer able to write inside the target tree
  *during* install can swap a directory for a symlink and redirect
  writes/removals outside the root; the hashed temp file can also be
  substituted between hash-verify (`:1242-1250`) and rename (`:1258`) —
  there is no post-rename hash.
- **Precondition:** untrusted write access to the target tree mid-install.
  With an exclusively root-owned target on a single-operator device this is
  a narrow window — acceptable **only** under that stated threat model.
- **Fix (when the threat model widens):** fd-based traversal
  (`openat`/`openat2` with `RESOLVE_BENEATH|RESOLVE_NO_SYMLINKS` via FFI,
  the crate already hand-rolls CRC/SHA; or a vetted `cap-std`-class crate),
  plus hash-after-rename verification of the slot image before state commit.
- **Validation:** racing-swapper harness (thread flipping a component
  symlink during install) must never write outside the root.

### INST-07 — MEDIUM — Hardlinks and non-regular final components not rejected

- **Where:** `join()` (`install.rs:839-855`) rejects symlinked/non-dir
  *intermediate* components; the final `Ok(_)` arm accepts any file type
  and any link count. `create_no_follow` (`:754-759`) uses
  `O_CREATE|O_TRUNC|O_NOFOLLOW` — stops symlinks, not hardlinks.
- **Evidence/reproduction:** `hardlinked_final_component_must_be_refused`
  fails on candidate: planting a hardlink to an outside victim as
  `slot_b.img.tmp.42` and calling `write_image` truncates/overwrites the
  victim inode through the install root.
- **Consequence:** write outside the root via a planted hardlink (same
  filesystem); a planted FIFO/device as final component has no
  regular-file check either (contrast the rootfs builder, which rejects
  special files).
- **Fix:** before create, `lstat` the final path if it exists: require
  regular file with `nlink == 1`; prefer `O_EXCL` creation after refusing
  pre-existing finals for image temps. Apply the same check in
  `atomic_write` destinations (rename-onto is safe against the *link*
  itself, but a hardlink destination replaced by rename is fine — the
  dangerous op is truncate-in-place, i.e. `write_image`/`create_no_follow`
  callers: check all of them).
- **Validation:** adversarial test turns green; FIFO-as-temp refused.

### INST-08 — LOW — Journal write failures are swallowed; recovery classification can disagree with state

- **Where:** `let _ = journal(...)` at `install.rs:1251,1259,1268` and
  boot/confirm/rollback `:1295,1320,1337`; `recover()` classifies outcome
  primarily from the newest journal phase (`:1380-1393`) while boot
  decisions use slot state (`:1285-1311`).
- **Consequence:** state commits but the `StateStaged` journal write fails →
  recovery reports "interrupted before commit" though the pending slot will
  boot (and vice versa). Operator/automation correctness issue; the
  double-buffered state remains authoritative, so boot safety is intact.
  Related: `recover`/`boot_once`/`confirm_boot`/rollback never verify the
  selected slot image exists or matches the journal hash.
- **Fix:** propagate journal errors (or at least surface them in
  `InstallReport`); base `RecoveryOutcome` on state first, journal second;
  optionally verify slot image presence/hash in `recover` and report
  divergence.

### INST-09 — LOW — Replay, truncating casts, saturating sequences

- **Where:** `transaction_id` is journaled but never compared with prior
  journal/state in `run_install` (old manifests replayable when their slot
  is again inactive); `format_version`/`partition_count` narrow via `as
  u32` (`install.rs:228,236`) so `2^32+1`/`2^32+48` wrap to valid values
  (**reproduced** in the pre-audit experiment; the committed adversarial
  test `manifest_truncating_casts_must_be_rejected` covers it);
  `SlotState` boot/confirm/rollback use `saturating_add` for `seq`
  (`state.rs:196,205,217,232`) unlike the checked staging/journal paths
  (`state.rs:179`, `install.rs:1155`) — at `u64::MAX` advancement stalls
  and equal-seq selection prefers copy A (`state.rs:153-157`). Practically
  unreachable, internally inconsistent.
- **Fix:** checked `u64→u32` narrowing with rejection; reject `tx_id <=`
  last committed tx (monotonicity); use checked seq increments everywhere
  (fail closed at MAX).

### INST-10 — LOW — `slot-sim` bypasses `FileBackend` protections

- **Where:** `main.rs:251-252`: plain `fs::write` to operator-named paths —
  follows symlinks, truncates any writable file, no fsync, no lock.
- **Consequence:** a privileged run with a device/important path as argument
  truncates it. Inconsistent with the otherwise careful backend.
- **Fix:** route `slot-sim` through the same atomic-write discipline (or
  refuse absolute/`/dev` paths like the backend does); fsync file + parent.

### INST-11 — LOW — Rootfs builder edge gaps (`build-rootfs.sh`)

- Newline filenames: comment declares them unsupported
  (`build-rootfs.sh:104-105`) but only tabs are rejected (`:101-103`), so a
  newline corrupts the line-based `rootfs.manifest` rows. (The install
  manifest carrying the authoritative image hash is unaffected.)
- Firmware gate (`:99-100`) matches only `-type f` under `*/firmware/*`;
  a symlink into a firmware directory passes and is tarred as a link.
  `--out` block-device guard (`:66`) is a string check (symlink roots
  bypass the letter, though writing `<dev>/rootfs.tar` then fails ENOTDIR
  in practice).
- **Fix:** reject newline filenames too; include `-type l` in the firmware
  find; canonicalize `--out` before the guard (mirror `FileBackend::new`).

### INST-12 — INFO — Residual observations

- State/journal authenticity is CRC32-only (`state.rs:60-62`,
  `install.rs:612-613`) — recomputable by anyone with target-dir write
  access. Subsumed by INST-01 (signatures) + INST-06 threat model.
- The shipped CLI exposes `--fault` injection (`main.rs:307-320`). Current
  faults abort before commit or fail hash verification (no bypass found),
  but the hook should not ship in a live release binary — feature-gate or
  remove at that milestone.
- Hand-rolled SHA-256 tested with a single "abc" vector (ARCH-07).
- GPT/manifest/state/image reads have no explicit size caps before
  load/hash (e.g. `install.rs:918-924`); bounded by the trusted-local CLI
  model — add caps when a live backend exists.
- `GptPartition::sectors()` (`gpt.rs:17-19`) would underflow for a manually
  constructed `start_lba > end_lba`, and `verify_kontiki2_layout` doesn't
  validate usable-LBA fields (`gpt.rs:351-381`) — but the parser path
  rejects out-of-bounds partitions before layout verification
  (`gpt.rs:155-161`), so no untrusted-GPT panic was reachable. Defense in
  depth: checked subtraction in `sectors()`.

## 2. What was verified sound (KEEP)

- **GPT parsing:** header + entry-table CRCs checked, backup compared
  byte-for-byte to primary, checked entry-table bounds, overlap and
  usable-range violations rejected (`gpt.rs:79-144,192-267`). No reachable
  panic/bounds bypass on malformed GPTs (negative/fuzz tests at
  `lib.rs:408-506`).
- **Allowlist:** exact reference-layout requirement, hardware-area denial,
  protected-partition overlap checks, zero/overflow rejection, single-
  partition containment (`allowlist.rs:83-171`); installer further restricts
  targets to `userdata` only (`install.rs:328-337`). Checked LBA arithmetic
  throughout (`checked_add`/`checked_mul`).
- **Manifest parsing:** unknown/duplicate/missing keys, bad SHA, traversal
  paths, unparsable integers all fail closed (`install.rs:173-260`) —
  modulo INST-09's narrowing casts.
- **Path containment (symlinks):** canonicalized root re-checked for
  `/dev`/`mmcblk`, per-component `symlink_metadata`, `O_NOFOLLOW` final
  opens, rename-onto replaces links rather than following them, regression
  tests for final/intermediate/temp/root symlinks (commit `81e9943`).
  INST-06/07 are the residuals of this otherwise strong design.
- **Hash TOCTOU (source side):** the written temp file is re-hashed after
  copy and before rename (`install.rs:1242-1250`), so source substitution
  between plan and copy is detected. (Temp-file substitution *after* that
  hash is INST-06.)
- **Durability ordering:** image temp fsync → hash verify → rename →
  parent-dir fsync → state commit (double-buffered CRC records via the
  same atomic path). Power-loss fault injection at every stage keeps the
  previous healthy slot bootable — the strongest part of the design.
- **A/B state machine:** alternating copies, newest-valid selection with
  corrupt-copy fallback (`corrupt_newest_state_copy_falls_back…`),
  inactive-slot-only staging, 3-try exhaustion fallback, health-confirm,
  manual rollback (`state.rs:153-238`).

## 3. Known-residual checklist (from the audit brief)

| Residual | Status in `2ad525e` |
|---|---|
| Concurrent directory-component replacement | **Confirmed** (INST-06, documented in-code) |
| No `openat2 RESOLVE_BENEATH` equivalent | **Confirmed** (pathname checks + O_NOFOLLOW only) |
| No full install lock | **Confirmed** (INST-05) |
| Caller-supplied free space | **Confirmed** (INST-04) |
| Unsigned manifests | **Confirmed** (INST-01) — also no signature *field* exists |
| Production block-device writes | **Absent** — no backend exists; paths refused |

## 4. Test quality notes

Strengths: fault injection at all five stages (library + CLI), corrupt-
state fallback, symlink escapes, builder reproducibility + firmware
rejection, malformed GPT/manifest/state fuzz-style negatives, manifest↔
planner↔builder interop. Gaps: no concurrency tests (INST-05), no lock
tests, no hardlink tests (seeded now, ignored), no hash-after-rename
verification test (INST-06), no signature/identity/backup-wiring tests
because the features don't exist (INST-01..03), SHA-256 single-vector
coverage (ARCH-07), no size-cap tests on untrusted inputs.
