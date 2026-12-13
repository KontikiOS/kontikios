# `konctl` — Offline Verification & Safety Prototype

> [!WARNING]
> This is an **offline validation prototype** (`cargo test` / dry-run CLI only).
> It does **not** open `/dev/mmcblk*`, invoke `adb`/`fastboot`/`edl`, or write to
> any physical storage device.

## Implemented Modules

- `digest`: Pure-Rust FIPS 180-4 SHA-256 and IEEE 802.3 CRC32.
- `device`: Kon-Tiki 2 (`Kon_Tiki2`, SDM636, `DX68MB`) identity & hardware compatibility checks.
- `gpt`: Binary Protective MBR + GPT header/entry parser, CRC32 verification, and 48-partition Kon-Tiki 2 layout validator.
- `allowlist`: Fail-closed LUN/LBA write allowlist (`UserDataArea` only, protected partition & GPT boundary rejection, overflow guards).
- `backup`: Off-host EDL backup manifest & SHA-256 verification (excluding non-clonable `RPMB`).
- `image`: OS/boot image integrity & quota verification.
- `preflight`: RAM-only preflight gate (`ro_guard`, `mmcblk0/ro`, RAM root, verified stock Android return).
- `state`: Double-buffered A/B slot state machine (`try_count` exhaustion fallback, `health_confirm`, manual rollback).

## Usage

```sh
cargo test
cargo run -- --help
cargo run -- restore-plan --phase phase1
```
