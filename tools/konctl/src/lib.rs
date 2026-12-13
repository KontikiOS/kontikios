// SPDX-License-Identifier: MIT
// Copyright (c) 2026 KontikiOS contributors

pub mod allowlist;
pub mod backup;
pub mod device;
pub mod digest;
pub mod gpt;
pub mod image;
pub mod preflight;
pub mod state;

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::allowlist::{
        check_write_allowlist, HardwareArea, WriteProfile, WriteRequest, PROTECTED_PARTITIONS,
    };
    use crate::backup::{
        ensure_off_host_path, parse_manifest_tsv, verify_backup_completeness,
        verify_backup_directory, REQUIRED_BACKUP_FILES,
    };
    use crate::device::{
        verify_device_identity, verify_hardware_compatibility, CompatibilityInput, DeviceIdentity,
        KonctlError, PowerStatus,
    };
    use crate::digest::{crc32_ieee, sha256_hex};
    use crate::gpt::{
        build_synthetic_gpt, kontiki2_reference_gpt, parse_gpt, verify_kontiki2_layout,
    };
    use crate::image::{verify_image_file, ImageKind, ImageSpec};
    use crate::preflight::{verify_ram_preflight, RamPreflightState};
    use crate::state::{Slot, SlotState};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!("konctl_test_{tag}_{nanos}"));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn test_sha256_and_crc32_vectors() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(crc32_ieee(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn test_device_identity_and_compatibility() {
        let id = DeviceIdentity::verified_kontiki2();
        verify_device_identity(&id).unwrap();

        let ok_env = CompatibilityInput {
            kernel_major: 6,
            kernel_minor: 12,
            power: PowerStatus {
                battery_percent: Some(55),
                usb_power_present: true,
            },
            require_unlocked_fastboot: true,
        };
        verify_hardware_compatibility(&id, &ok_env).unwrap();

        // Reject sibling model or wrong eMMC
        let mut wrong_emmc = id.clone();
        wrong_emmc.emmc_name = "OTHER".into();
        assert!(matches!(
            verify_device_identity(&wrong_emmc),
            Err(KonctlError::IdentityMismatch(_))
        ));

        // Reject low battery
        let low_bat = CompatibilityInput {
            power: PowerStatus {
                battery_percent: Some(15),
                usb_power_present: true,
            },
            ..ok_env.clone()
        };
        assert!(matches!(
            verify_hardware_compatibility(&id, &low_bat),
            Err(KonctlError::CompatibilityBlocked(_))
        ));

        // Reject locked bootloader
        let mut locked = id.clone();
        locked.fastboot_unlocked = Some(false);
        assert!(matches!(
            verify_hardware_compatibility(&locked, &ok_env),
            Err(KonctlError::CompatibilityBlocked(_))
        ));
    }

    #[test]
    fn test_gpt_roundtrip_and_corruption_detection() {
        let ref_gpt = kontiki2_reference_gpt();
        let (primary, backup) = build_synthetic_gpt(&ref_gpt);
        let parsed = parse_gpt(&primary, Some(&backup), ref_gpt.total_sectors).unwrap();
        verify_kontiki2_layout(&parsed).unwrap();

        // Corrupt a byte in primary GPT entries -> CRC must fail
        let mut bad_primary = primary.clone();
        bad_primary[1024] ^= 0xff;
        assert!(matches!(
            parse_gpt(&bad_primary, Some(&backup), ref_gpt.total_sectors),
            Err(KonctlError::GptInvalid(_))
        ));

        // Corrupt backup GPT -> cross-check must fail
        let mut bad_backup = backup.clone();
        bad_backup[0] ^= 0x01;
        assert!(matches!(
            parse_gpt(&primary, Some(&bad_backup), ref_gpt.total_sectors),
            Err(KonctlError::GptInvalid(_))
        ));
    }

    #[test]
    fn test_allowlist_boundaries_and_protected_ranges() {
        let gpt = kontiki2_reference_gpt();

        // 1. Hardware areas other than UserDataArea are always denied
        for area in [
            HardwareArea::Boot0,
            HardwareArea::Boot1,
            HardwareArea::Rpmb,
            HardwareArea::GeneralPurpose(0),
        ] {
            let r = check_write_allowlist(
                WriteProfile::Phase2SplitSystem,
                WriteRequest {
                    area,
                    start_lba: 0,
                    sector_count: 8,
                },
                &gpt,
            );
            assert!(matches!(r, Err(KonctlError::AllowlistDenied(_))));
        }

        // 2. ReadOnly profile denies everything
        assert!(check_write_allowlist(
            WriteProfile::ReadOnly,
            WriteRequest {
                area: HardwareArea::UserDataArea,
                start_lba: 10_682_368,
                sector_count: 8,
            },
            &gpt,
        )
        .is_err());

        // 3. Primary and Backup GPT boundaries + overlap rejected
        for (start, count) in [
            (0, 1),
            (33, 1),
            (33, 2),
            (61_071_326, 2),
            (61_071_327, 1),
            (u64::MAX - 5, 10), // overflow
            (10_682_368, 0),    // zero sectors
        ] {
            assert!(check_write_allowlist(
                WriteProfile::Phase2SplitSystem,
                WriteRequest {
                    area: HardwareArea::UserDataArea,
                    start_lba: start,
                    sector_count: count,
                },
                &gpt,
            )
            .is_err());
        }

        // 4. Every protected partition is rejected even if overlapping at boundary
        for &name in PROTECTED_PARTITIONS {
            let p = gpt.find(name).unwrap();
            assert!(check_write_allowlist(
                WriteProfile::Phase2SplitSystem,
                WriteRequest {
                    area: HardwareArea::UserDataArea,
                    start_lba: p.start_lba,
                    sector_count: 1,
                },
                &gpt,
            )
            .is_err());
            // Boundary crossing from userdata into onyxconfig (p47 ends 10682367, userdata starts 10682368)
            if name == "onyxconfig" {
                assert!(check_write_allowlist(
                    WriteProfile::Phase1UserdataOnly,
                    WriteRequest {
                        area: HardwareArea::UserDataArea,
                        start_lba: p.end_lba,
                        sector_count: 2,
                    },
                    &gpt,
                )
                .is_err());
            }
        }

        // 5. Phase1UserdataOnly allows userdata, rejects system
        assert_eq!(
            check_write_allowlist(
                WriteProfile::Phase1UserdataOnly,
                WriteRequest {
                    area: HardwareArea::UserDataArea,
                    start_lba: 10_682_368,
                    sector_count: 8,
                },
                &gpt,
            )
            .unwrap(),
            "userdata"
        );
        assert!(check_write_allowlist(
            WriteProfile::Phase1UserdataOnly,
            WriteRequest {
                area: HardwareArea::UserDataArea,
                start_lba: 524_288,
                sector_count: 8,
            },
            &gpt,
        )
        .is_err());

        // 6. Phase2SplitSystem allows system and userdata, still rejects vendor/recovery/xbl
        assert_eq!(
            check_write_allowlist(
                WriteProfile::Phase2SplitSystem,
                WriteRequest {
                    area: HardwareArea::UserDataArea,
                    start_lba: 524_288,
                    sector_count: 8,
                },
                &gpt,
            )
            .unwrap(),
            "system"
        );
        assert!(check_write_allowlist(
            WriteProfile::Phase2SplitSystem,
            WriteRequest {
                area: HardwareArea::UserDataArea,
                start_lba: 6_815_744, // vendor
                sector_count: 8,
            },
            &gpt,
        )
        .is_err());

        // 7. BoundedRawdumpDiag allows ONLY LBA 10354688..=10354695
        assert_eq!(
            check_write_allowlist(
                WriteProfile::BoundedRawdumpDiag,
                WriteRequest {
                    area: HardwareArea::UserDataArea,
                    start_lba: 10_354_688,
                    sector_count: 8,
                },
                &gpt,
            )
            .unwrap(),
            "rawdump"
        );
        assert!(check_write_allowlist(
            WriteProfile::BoundedRawdumpDiag,
            WriteRequest {
                area: HardwareArea::UserDataArea,
                start_lba: 10_354_687,
                sector_count: 8,
            },
            &gpt,
        )
        .is_err());
    }

    #[test]
    fn test_backup_manifest_and_offhost_guard() {
        assert!(ensure_off_host_path(&PathBuf::from("/dev/mmcblk0p48")).is_err());
        assert!(ensure_off_host_path(&PathBuf::from("/kontikios/backup")).is_err());
        assert!(ensure_off_host_path(&PathBuf::from("/home/user/backups/k2")).is_ok());

        let zero_sha = "0".repeat(64);
        let mut tsv = String::new();
        for &(name, sz) in REQUIRED_BACKUP_FILES {
            tsv.push_str(&format!("{name}\t{sz}\t{zero_sha}\n"));
        }
        let entries = parse_manifest_tsv(&tsv).unwrap();
        verify_backup_completeness(&entries).unwrap();

        // Missing file rejected
        assert!(verify_backup_completeness(&entries[1..]).is_err());

        // RPMB in manifest rejected
        let bad_rpmb = format!("{tsv}mmcblk0rpmb.bin\t4194304\t{zero_sha}\n");
        assert!(parse_manifest_tsv(&bad_rpmb).is_err());

        // Directory verification failure when files absent
        let dir = temp_dir("bak");
        assert!(verify_backup_directory(&dir, &entries).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_image_verification_and_preflight() {
        let dir = temp_dir("img");
        let boot_path = dir.join("boot.img");
        let mut payload = b"ANDROID!test-boot-image".to_vec();
        payload.resize(4096, 0);
        fs::write(&boot_path, &payload).unwrap();
        let sha = sha256_hex(&payload);

        let spec = ImageSpec {
            target_device: "Kon_Tiki2".into(),
            kind: ImageKind::Stage1Boot,
            expected_sha256: sha.clone(),
            max_target_bytes: 64 * 1024 * 1024,
        };
        assert_eq!(verify_image_file(&boot_path, &spec).unwrap(), 4096);

        // Wrong SHA fails
        let bad_spec = ImageSpec {
            expected_sha256: "f".repeat(64),
            ..spec.clone()
        };
        assert!(verify_image_file(&boot_path, &bad_spec).is_err());

        // Over quota fails
        let small_spec = ImageSpec {
            max_target_bytes: 2048,
            ..spec
        };
        assert!(verify_image_file(&boot_path, &small_spec).is_err());
        let _ = fs::remove_dir_all(&dir);

        // Preflight gate
        let good_pre = RamPreflightState {
            booted_from_ram: true,
            cmdline: "console=ttyMSM0,115200 mmc_core.ro_guard=1 systemd.gpt_auto=0".into(),
            root_fstype: "rootfs".into(),
            ro_guard_active: true,
            mmcblk0_ro: true,
            gpt_verified: true,
            stock_android_return_verified: true,
        };
        verify_ram_preflight(&good_pre).unwrap();

        let bad_pre = RamPreflightState {
            ro_guard_active: false,
            ..good_pre
        };
        assert!(verify_ram_preflight(&bad_pre).is_err());
    }

    #[test]
    fn test_ab_slot_state_double_buffer_and_rollback() {
        let s1 = SlotState::initial_a();
        let staged = s1.stage_update(Slot::B).unwrap();
        assert_eq!(staged.active_slot, Slot::B);
        assert_eq!(staged.fallback_slot, Slot::A);
        assert_eq!(staged.try_count, 3);
        assert!(!staged.active_healthy);

        // Double-buffer selection survives corruption of the newer copy
        let raw_old = s1.serialize();
        let mut raw_corrupt = staged.serialize();
        raw_corrupt[5] ^= 0x55;
        let recovered = SlotState::select_newest_valid(Some(&raw_old), Some(&raw_corrupt)).unwrap();
        assert_eq!(recovered, s1);

        // Simulate 3 failed boot attempts -> automatic rollback to Slot A
        let (boot1, st1) = staged.boot_step();
        assert_eq!(boot1, Slot::B);
        assert_eq!(st1.try_count, 2);

        let (boot2, st2) = st1.boot_step();
        assert_eq!(boot2, Slot::B);
        assert_eq!(st2.try_count, 1);

        let (boot3, st3) = st2.boot_step();
        assert_eq!(boot3, Slot::B);
        assert_eq!(st3.try_count, 0);

        let (boot4, st4) = st3.boot_step();
        assert_eq!(boot4, Slot::A);
        assert!(st4.active_healthy);
        assert_eq!(st4.active_slot, Slot::A);

        // Confirm healthy path
        let confirmed = st1.health_confirm();
        assert!(confirmed.active_healthy);
        assert_eq!(confirmed.active_slot, Slot::B);
        assert_eq!(confirmed.try_count, 0);
    }
}
