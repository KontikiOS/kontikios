// SPDX-License-Identifier: MIT
// Copyright (c) 2026 KontikiOS contributors

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use konctl::allowlist::{check_write_allowlist, HardwareArea, WriteProfile, WriteRequest};
use konctl::backup::{parse_manifest_tsv, verify_backup_directory};
use konctl::device::KONTIKI2_TOTAL_SECTORS;
use konctl::gpt::{kontiki2_reference_gpt, parse_gpt, verify_kontiki2_layout};
use konctl::image::{verify_image_file, ImageKind, ImageSpec};
use konctl::install::{
    boot_once, confirm_boot, manual_rollback, parse_install_manifest, plan_install, recover,
    run_install, FaultPoint, FileBackend, PlanInput, RecoveryOutcome,
};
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
           konctl preflight-check --cmdline <str> --root-fstype <str> --ro-guard <bool> --mmc-ro <bool> --ram-boot <bool> --android-return <bool> [--gpt-verified <bool>]\n  \
           konctl slot-sim <state_a> <state_b> <step|confirm|stage-a|stage-b|rollback>\n  \
           konctl verify-manifest <install-manifest.txt> [--gpt-main <bin>] [--gpt-backup <bin>]\n  \
           konctl plan-install --manifest <install-manifest.txt> [--image <file>] [--free-bytes <n>] [--gpt-main <bin>] [--gpt-backup <bin>] [--backup-manifest <tsv>] [--backup-dir <dir>]\n  \
           konctl install-file --manifest <install-manifest.txt> --image <file> --target <dir> --free-bytes <n> [--backup-manifest <tsv>] [--backup-dir <dir>] [--fault <none|during-image-write|corrupt-after-write|before-rename|before-state-write|after-state-staged>]\n  \
           konctl install-recover --target <dir>\n  \
           konctl install-boot-once --target <dir>\n  \
           konctl install-confirm --target <dir>\n  \
           konctl install-rollback --target <dir>\n  \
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

fn load_gpt(args: &[String]) -> Result<konctl::gpt::GptTable, String> {
    match arg_val(args, "--gpt-main") {
        Some(p) => {
            let primary = fs::read(p).map_err(|e| e.to_string())?;
            let backup = match arg_val(args, "--backup") {
                Some(b) => Some(fs::read(b).map_err(|e| e.to_string())?),
                _ => match arg_val(args, "--gpt-backup") {
                    Some(b) => Some(fs::read(b).map_err(|e| e.to_string())?),
                    None => None,
                },
            };
            parse_gpt(&primary, backup.as_deref(), KONTIKI2_TOTAL_SECTORS)
                .map_err(|e| e.to_string())
        }
        None => Ok(kontiki2_reference_gpt()),
    }
}

fn load_backup_entries(
    args: &[String],
) -> Result<Option<Vec<konctl::backup::BackupEntry>>, String> {
    match arg_val(args, "--backup-manifest") {
        Some(p) => {
            let tsv = fs::read_to_string(p).map_err(|e| e.to_string())?;
            Ok(Some(parse_manifest_tsv(&tsv).map_err(|e| e.to_string())?))
        }
        None => Ok(None),
    }
}

fn load_manifest(args: &[String]) -> Result<konctl::install::InstallManifest, String> {
    let path = arg_val(args, "--manifest")
        .or_else(|| args.get(2).cloned())
        .ok_or("missing --manifest <install-manifest.txt>")?;
    let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    parse_install_manifest(&text).map_err(|e| e.to_string())
}

fn file_backend(args: &[String], free_bytes: u64) -> Result<FileBackend, String> {
    let target = arg_val(args, "--target").ok_or("missing --target <dir>")?;
    // FileBackend rejects /dev and mmcblk paths itself.
    FileBackend::new(PathBuf::from(target), free_bytes).map_err(|e| e.to_string())
}

/// Atomic file replacement for `slot-sim` (same discipline as the install
/// backend's atomic write): temp sibling + fsync(file) + rename +
/// fsync(parent). Rename replaces a destination symlink itself rather than
/// following it, and block-device-looking paths are refused outright.
fn atomic_write_file(path: &str, data: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let p = Path::new(path);
    if p.starts_with("/dev")
        || p.components()
            .any(|c| c.as_os_str().to_string_lossy().contains("mmcblk"))
    {
        return Err(format!("refusing block-device path '{path}'"));
    }
    let tmp = p.with_extension("slot-sim.tmp");
    {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        f.write_all(data).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    fs::rename(&tmp, p).map_err(|e| e.to_string())?;
    if let Some(parent) = p.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        fs::File::open(parent)
            .and_then(|d| d.sync_all())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn describe_state(state: &SlotState) -> String {
    format!(
        "seq={} active={} fallback={} try_count={} healthy={}",
        state.seq,
        state.active_slot.as_str(),
        state.fallback_slot.as_str(),
        state.try_count,
        state.active_healthy
    )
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
            let gpt =
                parse_gpt(&primary, backup.as_deref(), total_sectors).map_err(|e| e.to_string())?;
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
                ro_guard_active: parse_bool(
                    &arg_val(args, "--ro-guard").ok_or("missing --ro-guard")?,
                )?,
                mmcblk0_ro: parse_bool(&arg_val(args, "--mmc-ro").ok_or("missing --mmc-ro")?)?,
                booted_from_ram: parse_bool(
                    &arg_val(args, "--ram-boot").ok_or("missing --ram-boot")?,
                )?,
                // Not hard-coded: the operator states whether GPT CRCs were
                // actually verified (e.g. via verify-gpt beforehand).
                gpt_verified: match arg_val(args, "--gpt-verified") {
                    Some(s) => parse_bool(&s)?,
                    None => false,
                },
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
            atomic_write_file(target_file, &next.serialize())?;
            println!(
                "Updated {target_file}: seq={}, active={}, try_count={}, healthy={}",
                next.seq,
                next.active_slot.as_str(),
                next.try_count,
                next.active_healthy
            );
            Ok(())
        }
        "verify-manifest" => {
            let gpt = load_gpt(args)?;
            let m = load_manifest(args)?;
            m.validate_against(&gpt).map_err(|e| e.to_string())?;
            println!(
                "OK: install manifest valid (tx={}, device={}, target={} slot={})",
                m.transaction_id,
                m.device,
                m.target_partition,
                m.target_slot.as_str()
            );
            Ok(())
        }
        "plan-install" => {
            let gpt = load_gpt(args)?;
            let m = load_manifest(args)?;
            let entries = load_backup_entries(args)?;
            let free: Option<u64> = arg_val(args, "--free-bytes")
                .map(|s| s.parse::<u64>())
                .transpose()
                .map_err(|e: std::num::ParseIntError| e.to_string())?;
            let image = arg_val(args, "--image").map(PathBuf::from);
            let plan = plan_install(
                &m,
                &PlanInput {
                    gpt: &gpt,
                    free_bytes: free,
                    backup_entries: entries.as_deref(),
                    backup_dir: arg_val(args, "--backup-dir").as_deref().map(Path::new),
                    image_path: image.as_deref(),
                },
            )
            .map_err(|e| e.to_string())?;
            print!("{}", plan.to_text());
            Ok(())
        }
        "install-file" => {
            let gpt = load_gpt(args)?;
            let m = load_manifest(args)?;
            let entries = load_backup_entries(args)?;
            let free: u64 = arg_val(args, "--free-bytes")
                .ok_or("missing --free-bytes <n> (pass free space of the target directory, e.g. from `df`)")?
                .parse::<u64>()
                .map_err(|e| e.to_string())?;
            let image = PathBuf::from(arg_val(args, "--image").ok_or("missing --image <file>")?);
            let fault = match arg_val(args, "--fault").as_deref() {
                None | Some("none") => FaultPoint::None,
                Some(s) => FaultPoint::parse(s).ok_or_else(|| format!("invalid --fault '{s}'"))?,
            };
            let mut backend = file_backend(args, free)?;
            let report = run_install(
                &mut backend,
                &m,
                &gpt,
                &image,
                entries.as_deref(),
                arg_val(args, "--backup-dir").as_deref().map(Path::new),
                fault,
            )
            .map_err(|e| e.to_string())?;
            println!(
                "STAGED (file backend only): tx={} target_slot={} phase={}\n  state: {}",
                report.plan.transaction_id,
                report.plan.target_slot.as_str(),
                report.phase.as_str(),
                describe_state(&report.staged_state)
            );
            Ok(())
        }
        "install-recover" => {
            let mut backend = file_backend(args, u64::MAX)?;
            let r = recover(&mut backend).map_err(|e| e.to_string())?;
            let outcome = match r.outcome {
                RecoveryOutcome::Fresh => "fresh (no install state)",
                RecoveryOutcome::InterruptedBeforeCommit => {
                    "interrupted before commit (previous healthy slot kept)"
                }
                RecoveryOutcome::PendingBoot => "pending boot (try_count left for the boot path)",
                RecoveryOutcome::HealthyConfirmed => "healthy confirmed slot",
            };
            println!(
                "RECOVERY: {outcome}\n  active_slot={:?} pending_try_count={:?} cleaned={:?}",
                r.active_slot, r.pending_try_count, r.cleaned
            );
            Ok(())
        }
        "install-boot-once" => {
            let mut backend = file_backend(args, u64::MAX)?;
            let (slot, state) = boot_once(&mut backend).map_err(|e| e.to_string())?;
            println!(
                "BOOT slot={} state: {}",
                slot.as_str(),
                describe_state(&state)
            );
            Ok(())
        }
        "install-confirm" => {
            let mut backend = file_backend(args, u64::MAX)?;
            let state = confirm_boot(&mut backend).map_err(|e| e.to_string())?;
            println!("CONFIRMED state: {}", describe_state(&state));
            Ok(())
        }
        "install-rollback" => {
            let mut backend = file_backend(args, u64::MAX)?;
            let state = manual_rollback(&mut backend).map_err(|e| e.to_string())?;
            println!("ROLLED BACK state: {}", describe_state(&state));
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
