// SPDX-License-Identifier: MIT
// Copyright (c) 2026 KontikiOS contributors
//
// Integration tests for build-rootfs.sh: reproducibility of the tar image
// and manifests, firmware rejection, and manifest/planner interop.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let p = std::env::temp_dir().join(format!("konctl_builder_{tag}_{nanos}"));
    fs::create_dir_all(&p).unwrap();
    p
}

fn script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("build-rootfs.sh")
}

/// Minimal Debian-shaped rootfs fixture (no network, no root needed).
fn fixture(dir: &Path) {
    fs::create_dir_all(dir.join("etc")).unwrap();
    fs::create_dir_all(dir.join("lib/systemd")).unwrap();
    fs::create_dir_all(dir.join("usr/bin")).unwrap();
    fs::create_dir_all(dir.join("sbin")).unwrap();
    fs::write(
        dir.join("etc/os-release"),
        "PRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"\nID=debian\nVERSION_ID=\"13\"\n",
    )
    .unwrap();
    fs::write(dir.join("lib/systemd/systemd"), "fake-systemd-binary\n").unwrap();
    fs::write(dir.join("usr/bin/hello"), "hello\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("../lib/systemd/systemd", dir.join("sbin/init")).unwrap();
}

fn run_builder(args: &[&str]) -> (bool, String) {
    let out = Command::new("bash")
        .arg(script())
        .args(args)
        .output()
        .expect("failed to run build-rootfs.sh");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr),
    )
}

#[test]
fn builder_is_reproducible_and_manifest_plans() {
    let base = temp_dir("repro");
    let rootfs = base.join("rootfs");
    fixture(&rootfs);
    let out1 = base.join("out1");
    let out2 = base.join("out2");
    let run = |out: &Path| {
        run_builder(&[
            "--from-dir",
            rootfs.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
            "--transaction-id",
            "11",
            "--source-date-epoch",
            "1700000000",
        ])
    };
    let (ok1, log1) = run(&out1);
    assert!(ok1, "build 1 failed: {log1}");

    // Perturb input mtimes; output must still be byte-identical.
    for f in ["etc/os-release", "lib/systemd/systemd", "usr/bin/hello"] {
        let p = rootfs.join(f);
        let touched = Command::new("touch")
            .args(["-d", "2031-05-17 12:34:56", p.to_str().unwrap()])
            .status()
            .unwrap();
        assert!(touched.success());
    }
    let (ok2, log2) = run(&out2);
    assert!(ok2, "build 2 failed: {log2}");

    for name in ["rootfs.tar", "rootfs.manifest", "install-manifest.txt"] {
        assert_eq!(
            fs::read(out1.join(name)).unwrap(),
            fs::read(out2.join(name)).unwrap(),
            "{name} must be reproducible"
        );
    }

    // Manifest interop: parses, validates against the reference GPT, and
    // the dry-run planner accepts the built image.
    let text = fs::read_to_string(out1.join("install-manifest.txt")).unwrap();
    let manifest = konctl::install::parse_install_manifest(&text).unwrap();
    let gpt = konctl::gpt::kontiki2_reference_gpt();
    manifest.validate_against(&gpt).unwrap();
    let entries: Vec<konctl::backup::BackupEntry> = konctl::backup::REQUIRED_BACKUP_FILES
        .iter()
        .map(|&(n, s)| konctl::backup::BackupEntry {
            rel_path: n.into(),
            expected_size: s,
            expected_sha256: "0".repeat(64),
        })
        .collect();
    let plan = konctl::install::plan_install(
        &manifest,
        &konctl::install::PlanInput {
            gpt: &gpt,
            free_bytes: Some(1 << 30),
            backup_entries: Some(&entries),
            backup_dir: None,
            image_path: Some(&out1.join("rootfs.tar")),
        },
    )
    .unwrap();
    assert_eq!(plan.transaction_id, 11);
    assert_eq!(plan.target_slot, konctl::state::Slot::B);

    // Reproducible manifest hygiene: no absolute paths, firmware-free.
    let rootfs_manifest = fs::read_to_string(out1.join("rootfs.manifest")).unwrap();
    assert!(
        !rootfs_manifest.contains("/tmp/"),
        "manifest must not leak host paths"
    );
    assert!(!rootfs_manifest.contains("firmware"));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn builder_rejects_firmware_and_bad_args() {
    let base = temp_dir("reject");
    let rootfs = base.join("rootfs");
    fixture(&rootfs);
    fs::create_dir_all(rootfs.join("lib/firmware/qcom")).unwrap();
    fs::write(rootfs.join("lib/firmware/qcom/evil.bin"), b"blob").unwrap();
    let out = base.join("out");
    let (ok, log) = run_builder(&[
        "--from-dir",
        rootfs.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--transaction-id",
        "11",
    ]);
    assert!(!ok, "firmware blobs must be rejected: {log}");
    assert!(!out.join("rootfs.tar").exists());

    let (ok, _) = run_builder(&[
        "--from-dir",
        rootfs.to_str().unwrap(),
        "--out",
        base.join("out2").to_str().unwrap(),
    ]);
    assert!(!ok, "missing --transaction-id must fail");

    let (ok, _) = run_builder(&[
        "--from-dir",
        rootfs.to_str().unwrap(),
        "--out",
        base.join("out3").to_str().unwrap(),
        "--transaction-id",
        "11",
        "--packages",
        "linux-firmware",
    ]);
    assert!(!ok, "firmware packages must be rejected");

    let (ok, _) = run_builder(&[
        "--mmdebstrap",
        "--out",
        base.join("out4").to_str().unwrap(),
        "--transaction-id",
        "11",
        "--arch",
        "armhf",
    ]);
    assert!(!ok, "non-arm64 arch must fail");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn builder_rejects_newline_names_and_firmware_symlinks() {
    // Newline in a filename would corrupt the line-based rootfs.manifest.
    let base = temp_dir("newline");
    let rootfs = base.join("rootfs");
    fixture(&rootfs);
    fs::write(rootfs.join("usr/bin/bad\nname"), b"x").unwrap();
    let (ok, log) = run_builder(&[
        "--from-dir",
        rootfs.to_str().unwrap(),
        "--out",
        base.join("out").to_str().unwrap(),
        "--transaction-id",
        "11",
    ]);
    assert!(!ok, "newline filename must be rejected: {log}");
    let _ = fs::remove_dir_all(&base);

    // A symlink into a firmware directory is firmware content by policy,
    // even though the link target itself is not shipped as a regular file.
    let base = temp_dir("fwlink");
    let rootfs = base.join("rootfs");
    fixture(&rootfs);
    fs::create_dir_all(rootfs.join("lib/firmware/qcom")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/hostname", rootfs.join("lib/firmware/qcom/link.bin"))
        .unwrap();
    let (ok, log) = run_builder(&[
        "--from-dir",
        rootfs.to_str().unwrap(),
        "--out",
        base.join("out").to_str().unwrap(),
        "--transaction-id",
        "11",
    ]);
    assert!(!ok, "firmware symlink must be rejected: {log}");
    let _ = fs::remove_dir_all(&base);
}
