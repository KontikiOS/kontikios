// SPDX-License-Identifier: MIT
// Copyright (c) 2026 KontikiOS contributors

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use konctl::allowlist::{check_write_allowlist, HardwareArea, WriteProfile, WriteRequest};
use konctl::backup::{parse_manifest_tsv, verify_backup_directory};
use konctl::device::KONTIKI2_TOTAL_SECTORS;
use konctl::gpt::{kontiki2_reference_gpt, parse_gpt, verify_kontiki2_layout};
use konctl::image::{verify_image_file, ImageKind, ImageSpec};
use konctl::preflight::{verify_ram_preflight, RamPreflightState};
use konctl::state::{Slot, SlotState};

fn print_help() {
    println!(
        "konctl (offline prototype - NO block device writes)\n\n\
         USAGE:\n  \
           konctl verify-gpt <gpt_main.bin> [--backup <gpt_backup.bin>] [--total-sectors <n>]\n  \
           konctl check-write --profile <ro|diag|phase1|phase2> --area <user|boot0|boot1|rpmb> --lba <start> --count <sectors>\n  \
           konctl verify-backup <manifest.tsv> --dir <backup_dir>\n  \
           konctl verify-image <image_file> --sha256 <hex> --kind <rootfs|boot> --max-bytes <n>\n  \
           konctl preflight-check --cmdline <str> --root-fstype <str> --ro-guard <bool> --mmc-ro <bool> --ram-boot <bool> --android-return <bool>\n  \
           konctl slot-sim <state_a> <state_b> <step|confirm|stage-a|stage-b|rollback>\n  \
           konctl restore-plan --phase <ram|phase1|phase2>"
    );
}

fn arg_val(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone())
}

fn parse_bool(s: &str) -> Result<bool, String> {
    match s {
        "true" | "1" | "yes" => Ok(true),
        "false" | "0" | "no" => Ok(false),
        _ => Err(format!("invalid boolean '{s}'")),
    }
}

fn run(args: &[String]) -> Result<(), String> {
    if args.len() < 2 || args[1] == "--help" || args[1] == "-h" {
        print_help();
        return Ok(());
    }

    match args[1].as_str() {
        "verify-gpt" => {
            let main_path = args.get(2).ok_or("missing <gpt_main.bin>")?;
            let primary = fs::read(main_path).map_err(|e| e.to_string())?;
            let backup = match arg_val(args, "--backup") {
                Some(p) => Some(fs::read(p).map_err(|e| e.to_string())?),
                None => None,
            };
            let total_sectors = match arg_val(args, "--total-sectors") {
                Some(s) => s.parse::<u64>().map_err(|e| e.to_string())?,
                None => KONTIKI2_TOTAL_SECTORS,
            };
            let gpt = parse_gpt(&primary, backup.as_deref(), total_sectors)
                .map_err(|e| e.to_string())?;
            verify_kontiki2_layout(&gpt).map_err(|e| e.to_string())?;
            println!(
                "OK: Kon-Tiki 2 GPT verified ({} partitions, total_sectors={})",
                gpt.partitions.len(),
                gpt.total_sectors
            );
            Ok(())
        }
        "check-write" => {
            let profile = match arg_val(args, "--profile").as_deref() {
                Some("ro") => WriteProfile::ReadOnly,
                Some("diag") => WriteProfile::BoundedRawdumpDiag,
                Some("phase1") => WriteProfile::Phase1UserdataOnly,
                Some("phase2") => WriteProfile::Phase2SplitSystem,
                other => return Err(format!("invalid --profile: {other:?}")),
            };
            let area = match arg_val(args, "--area").as_deref() {
                Some("user") => HardwareArea::UserDataArea,
                Some("boot0") => HardwareArea::Boot0,
                Some("boot1") => HardwareArea::Boot1,
                Some("rpmb") => HardwareArea::Rpmb,
                other => return Err(format!("invalid --area: {other:?}")),
            };
            let start_lba = arg_val(args, "--lba")
                .ok_or("missing --lba")?
                .parse::<u64>()
                .map_err(|e| e.to_string())?;
            let sector_count = arg_val(args, "--count")
                .ok_or("missing --count")?
                .parse::<u64>()
                .map_err(|e| e.to_string())?;
            let gpt = kontiki2_reference_gpt();
            let part = check_write_allowlist(
                profile,
                WriteRequest {
                    area,
                    start_lba,
                    sector_count,
                },
                &gpt,
            )
            .map_err(|e| e.to_string())?;
            println!(
                "ALLOWLISTED (dry-run only): partition='{part}', LBA {start_lba}..={}",
                start_lba + sector_count - 1
            );
            Ok(())
        }
        "verify-backup" => {
            let manifest_path = args.get(2).ok_or("missing <manifest.tsv>")?;
            let dir = PathBuf::from(arg_val(args, "--dir").ok_or("missing --dir")?);
            let tsv = fs::read_to_string(manifest_path).map_err(|e| e.to_string())?;
            let entries = parse_manifest_tsv(&tsv).map_err(|e| e.to_string())?;
            verify_backup_directory(&dir, &entries).map_err(|e| e.to_string())?;
            println!("OK: verified {} backup artifact(s) off-host", entries.len());
            Ok(())
        }
        "verify-image" => {
            let img_path = PathBuf::from(args.get(2).ok_or("missing <image_file>")?);
            let sha = arg_val(args, "--sha256").ok_or("missing --sha256")?;
            let kind = match arg_val(args, "--kind").as_deref() {
                Some("rootfs") => ImageKind::RootfsSlot,
                Some("boot") => ImageKind::Stage1Boot,
                other => return Err(format!("invalid --kind: {other:?}")),
            };
            let max_bytes = arg_val(args, "--max-bytes")
                .ok_or("missing --max-bytes")?
                .parse::<u64>()
                .map_err(|e| e.to_string())?;
            let sz = verify_image_file(
                &img_path,
                &ImageSpec {
                    target_device: "Kon_Tiki2".into(),
                    kind,
                    expected_sha256: sha,
                    max_target_bytes: max_bytes,
                },
            )
            .map_err(|e| e.to_string())?;
            println!("OK: verified image ({sz} B)");
            Ok(())
        }
        "preflight-check" => {
            let state = RamPreflightState {
                cmdline: arg_val(args, "--cmdline").ok_or("missing --cmdline")?,
                root_fstype: arg_val(args, "--root-fstype").ok_or("missing --root-fstype")?,
                ro_guard_active: parse_bool(&arg_val(args, "--ro-guard").ok_or("missing --ro-guard")?)?,
                mmcblk0_ro: parse_bool(&arg_val(args, "--mmc-ro").ok_or("missing --mmc-ro")?)?,
                booted_from_ram: parse_bool(&arg_val(args, "--ram-boot").ok_or("missing --ram-boot")?)?,
                gpt_verified: true,
                stock_android_return_verified: parse_bool(
                    &arg_val(args, "--android-return").ok_or("missing --android-return")?,
                )?,
            };
            verify_ram_preflight(&state).map_err(|e| e.to_string())?;
            println!("OK: RAM-only preflight checks passed");
            Ok(())
        }
        "slot-sim" => {
            let path_a = args.get(2).ok_or("missing <state_a>")?;
            let path_b = args.get(3).ok_or("missing <state_b>")?;
            let op = args.get(4).ok_or("missing operation")?;
            let raw_a = fs::read(path_a).ok();
            let raw_b = fs::read(path_b).ok();
            let cur = SlotState::select_newest_valid(raw_a.as_deref(), raw_b.as_deref())
                .map_err(|e| e.to_string())?;
            let next = match op.as_str() {
                "step" => {
                    let (slot, s) = cur.boot_step();
                    println!("Selected boot slot: {}", slot.as_str());
                    s
                }
                "confirm" => cur.health_confirm(),
                "stage-a" => cur.stage_update(Slot::A).map_err(|e| e.to_string())?,
                "stage-b" => cur.stage_update(Slot::B).map_err(|e| e.to_string())?,
                "rollback" => cur.manual_rollback().map_err(|e| e.to_string())?,
                _ => return Err(format!("unknown slot-sim op '{op}'")),
            };
            let target_file = if next.seq % 2 == 0 { path_b } else { path_a };
            fs::write(target_file, next.serialize()).map_err(|e| e.to_string())?;
            println!("Updated {target_file}: seq={}, active={}, try_count={}, healthy={}",
                     next.seq, next.active_slot.as_str(), next.try_count, next.active_healthy);
            Ok(())
        }
        "restore-plan" => {
            match arg_val(args, "--phase").as_deref() {
                Some("ram") => println!(
                    "RAM-only probe restoration:\n  1. Reboot normally (or hold Power 20s + press Power 3s).\n  2. Verify ADB: ro.product.device=Kon_Tiki2, sys.boot_completed=1, build 13752."
                ),
                Some("phase1") => println!(
                    "Phase 1 (userdata-only) stock restoration plan (DRY-RUN):\n  1. Keep system, vendor, recovery, GPTs untouched.\n  2. Restore boot (LBA 262144, 64 MiB) if modified.\n  3. Restore userdata backup or run factory format (fastboot -w / stock recovery wipe).\n  4. Verify Android boot & build 13752."
                ),
                Some("phase2") => println!(
                    "Phase 2 (system + userdata) stock restoration plan (DRY-RUN):\n  1. Restore boot (LBA 262144, 64 MiB).\n  2. Restore system (LBA 524288, 3072 MiB) for dm-verity match.\n  3. Restore or factory-format userdata (LBA 10682368) and verify cache ext4.\n  4. Note: Full Device Restore remains UNVERIFIED on hardware until M6."
                ),
                other => return Err(format!("invalid --phase: {other:?}")),
            }
            Ok(())
        }
        other => Err(format!("unknown subcommand '{other}'")),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("konctl error: {e}");
            ExitCode::FAILURE
        }
    }
}
