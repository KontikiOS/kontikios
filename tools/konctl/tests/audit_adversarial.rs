//! Adversarial offline tests added by the userspace security audit
//! (branch `audit/userspace-final-v2`, candidate `2ad525e`).
//!
//! Tests marked `#[ignore]` encode the *secure* expectation for defects
//! confirmed against the candidate and currently FAIL when run explicitly:
//!
//! ```sh
//! cargo test -p konctl --test audit_adversarial -- --ignored --nocapture
//! ```
//!
//! Passing tests are controls that already hold on the candidate.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use konctl::gpt::kontiki2_reference_gpt;
use konctl::install::{
    parse_install_manifest, plan_install, FileBackend, InstallManifest, PlanInput, TargetBackend,
};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let p = std::env::temp_dir().join(format!("konctl_audit_{tag}_{nanos}"));
    fs::create_dir_all(&p).unwrap();
    p
}

fn manifest_text(overrides: &[(&str, &str)]) -> String {
    let sha = "a".repeat(64);
    let mut kv: Vec<(&str, String)> = vec![
        ("format_version", "1".into()),
        ("transaction_id", "42".into()),
        ("device", "Kon_Tiki2".into()),
        ("dt_compatible", "onyx,kontiki2".into()),
        ("emmc_name", "DX68MB".into()),
        ("emmc_manfid", "0x15".into()),
        ("sector_size", "512".into()),
        ("total_sectors", "61071360".into()),
        ("partition_count", "48".into()),
        ("target_partition", "userdata".into()),
        ("target_start_lba", "10682368".into()),
        ("target_sectors", "50388959".into()),
        ("target_slot", "B".into()),
        ("image_rel_path", "rootfs.tar".into()),
        ("image_sha256", sha),
        ("image_bytes", "8192".into()),
        ("kernel_min", "6.12".into()),
        ("kernel_version", "6.12.0".into()),
        ("min_free_bytes", "1000".into()),
        ("backup_required", "true".into()),
        ("backup_manifest_name", "manifest.tsv".into()),
    ];
    for (k, v) in overrides {
        for e in kv.iter_mut() {
            if e.0 == *k {
                e.1 = v.to_string();
            }
        }
    }
    kv.iter().map(|(k, v)| format!("{k}={v}\n")).collect()
}

/// INST-07 (MEDIUM): `FileBackend::write_image` creates its temp file with
/// `O_CREATE|O_TRUNC|O_NOFOLLOW`. `O_NOFOLLOW` stops symlinks but not a
/// planted *hardlink*: truncating the hardlinked name truncates the shared
/// inode, i.e. a file outside the install root. The final component must be
/// required to be a regular file with link count 1 (or created with
/// `O_EXCL` after refusing any pre-existing final component).
#[test]
#[ignore = "INST-07: hardlinked final component is truncated through the install root"]
#[cfg(unix)]
fn hardlinked_final_component_must_be_refused() {
    let base = temp_dir("hardlink");
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();
    let victim = base.join("victim.txt");
    fs::write(&victim, b"precious outside data").unwrap();
    let planted = root.join("slot_b.img.tmp.42");
    fs::hard_link(&victim, &planted).unwrap();

    let src = base.join("src.img");
    fs::write(&src, b"attacker-controlled image").unwrap();

    let mut backend = FileBackend::new(&root, 1 << 20).unwrap();
    let res = backend.write_image("slot_b.img.tmp.42", &src, None);
    assert!(
        res.is_err(),
        "write through a hardlinked final component must be refused"
    );
    assert_eq!(
        fs::read(&victim).unwrap(),
        b"precious outside data",
        "file outside the install root was modified through a hardlink"
    );
    let _ = fs::remove_dir_all(&base);
}

/// INST-09 (LOW): `format_version` and `partition_count` are parsed as `u64`
/// and then narrowed with truncating `as u32` casts (install.rs:228,236), so
/// `4294967297` wraps to the valid `format_version=1` and `4294967344` wraps
/// to a valid `partition_count=48`. Out-of-range values must be rejected.
#[test]
#[ignore = "INST-09: manifest u64->u32 narrowing wraps 2^32+1 to a valid format_version"]
fn manifest_truncating_casts_must_be_rejected() {
    let text = manifest_text(&[("format_version", "4294967297")]);
    assert!(
        parse_install_manifest(&text).is_err(),
        "format_version=2^32+1 must be rejected, not wrapped to 1"
    );
    let text = manifest_text(&[("partition_count", "4294967344")]);
    assert!(
        parse_install_manifest(&text).is_err(),
        "partition_count=2^32+48 must be rejected, not wrapped to 48"
    );
}

/// INST-03 (HIGH, live-installer gate): a manifest that declares
/// `backup_required=false` skips backup verification in `plan_install`
/// entirely (install.rs:445-454), and even when required, only names/sizes
/// are checked (`verify_backup_completeness`), never the files' SHA-256
/// (`verify_backup_directory` is not called on the install path). Per
/// INSTALLATION_DESIGN.md Stage 3, no install may be authorized without a
/// complete, hash-verified off-host backup — the manifest must not be able
/// to opt out.
#[test]
#[ignore = "INST-03: backup_required=false plans an install with no verified backup"]
fn manifest_cannot_opt_out_of_backup_verification() {
    let text = manifest_text(&[("backup_required", "false")]);
    let manifest: InstallManifest = parse_install_manifest(&text).unwrap();
    let gpt = kontiki2_reference_gpt();
    let plan = plan_install(
        &manifest,
        &PlanInput {
            gpt: &gpt,
            free_bytes: Some(1 << 30),
            backup_entries: None,
            backup_dir: None,
            image_path: None,
        },
    );
    assert!(
        plan.is_err(),
        "planning without any verified backup must be refused"
    );
}

/// Control (passing on the candidate, INST-01): unknown manifest keys are
/// rejected fail-closed — which also means a detached signature cannot even
/// be represented in the current manifest format (`MANIFEST_KEYS`,
/// install.rs:115-137). When signature support is added, this test must be
/// updated deliberately: a `signature` key should be *required* and verified.
#[test]
fn unknown_manifest_key_including_signature_is_rejected() {
    let mut text = manifest_text(&[]);
    text.push_str("signature=deadbeef\n");
    let err = parse_install_manifest(&text).unwrap_err();
    assert!(err.to_string().contains("unknown key"), "got: {err}");
}
