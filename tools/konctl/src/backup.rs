// SPDX-License-Identifier: MIT
// Copyright (c) 2026 KontikiOS contributors

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Component, Path};

use crate::device::{
    KonctlError, KONTIKI2_BOOT_HW_PART_BYTES, KONTIKI2_SECTOR_SIZE, KONTIKI2_TOTAL_SECTORS,
};
use crate::digest::sha256_reader;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupEntry {
    pub rel_path: String,
    pub expected_size: u64,
    pub expected_sha256: String,
}

pub const REQUIRED_BACKUP_FILES: &[(&str, u64)] = &[
    ("gpt_main0.bin", 34 * KONTIKI2_SECTOR_SIZE),
    ("gpt_backup0.bin", 33 * KONTIKI2_SECTOR_SIZE),
    ("boot.img", 64 * 1024 * 1024),
    ("recovery.img", 64 * 1024 * 1024),
    ("vbmeta.img", 64 * 1024),
    ("boot0.bin", KONTIKI2_BOOT_HW_PART_BYTES),
    ("boot1.bin", KONTIKI2_BOOT_HW_PART_BYTES),
    (
        "mmcblk0_user_area.raw",
        KONTIKI2_TOTAL_SECTORS * KONTIKI2_SECTOR_SIZE,
    ),
];

pub fn parse_manifest_tsv(text: &str) -> Result<Vec<BackupEntry>, KonctlError> {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    for (lineno, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 3 {
            return Err(KonctlError::BackupInvalid(format!(
                "manifest line {}: expected 3 tab-separated columns (name, size, sha256)",
                lineno + 1
            )));
        }
        let name = cols[0].trim();
        if name.is_empty() {
            return Err(KonctlError::BackupInvalid(format!(
                "manifest line {}: empty artifact path",
                lineno + 1
            )));
        }
        let rel = Path::new(name);
        if rel.is_absolute()
            || rel.components().any(|c| {
                matches!(
                    c,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return Err(KonctlError::BackupInvalid(format!(
                "manifest line {}: path traversal or absolute path '{name}' forbidden",
                lineno + 1
            )));
        }
        if name.to_ascii_lowercase().contains("rpmb") {
            return Err(KonctlError::BackupInvalid(
                "RPMB cannot be cloned or included in portable backups".into(),
            ));
        }
        if !seen.insert(name.to_string()) {
            return Err(KonctlError::BackupInvalid(format!(
                "manifest line {}: duplicate artifact '{name}'",
                lineno + 1
            )));
        }
        let size: u64 = cols[1].trim().parse().map_err(|_| {
            KonctlError::BackupInvalid(format!("manifest line {}: invalid byte size", lineno + 1))
        })?;
        let sha = cols[2].trim().to_ascii_lowercase();
        if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(KonctlError::BackupInvalid(format!(
                "manifest line {}: invalid SHA-256 hex",
                lineno + 1
            )));
        }
        entries.push(BackupEntry {
            rel_path: name.to_string(),
            expected_size: size,
            expected_sha256: sha,
        });
    }
    Ok(entries)
}

pub fn ensure_off_host_path(backup_dir: &Path) -> Result<(), KonctlError> {
    let s = backup_dir.to_string_lossy();
    if s.starts_with("/dev/mmcblk") || s.starts_with("/mnt/emmc") || s.starts_with("/kontikios") {
        return Err(KonctlError::BackupInvalid(format!(
            "backup path '{}' appears to reside on target device storage; must be off-host",
            s
        )));
    }
    Ok(())
}

pub fn verify_backup_completeness(entries: &[BackupEntry]) -> Result<(), KonctlError> {
    let by_name: HashMap<&str, &BackupEntry> =
        entries.iter().map(|e| (e.rel_path.as_str(), e)).collect();

    for &(req_name, req_size) in REQUIRED_BACKUP_FILES {
        let entry = by_name.get(req_name).ok_or_else(|| {
            KonctlError::BackupInvalid(format!("missing mandatory backup artifact '{req_name}'"))
        })?;
        if entry.expected_size != req_size {
            return Err(KonctlError::BackupInvalid(format!(
                "artifact '{req_name}' size mismatch: expected {req_size} B, manifest has {} B",
                entry.expected_size
            )));
        }
    }
    Ok(())
}

pub fn verify_backup_directory(
    backup_dir: &Path,
    entries: &[BackupEntry],
) -> Result<(), KonctlError> {
    ensure_off_host_path(backup_dir)?;
    verify_backup_completeness(entries)?;

    for entry in entries {
        let p = backup_dir.join(&entry.rel_path);
        let meta = std::fs::metadata(&p).map_err(|e| {
            KonctlError::BackupInvalid(format!("cannot stat '{}': {e}", p.display()))
        })?;
        if meta.len() != entry.expected_size {
            return Err(KonctlError::BackupInvalid(format!(
                "'{}' size mismatch: expected {}, got {}",
                entry.rel_path,
                entry.expected_size,
                meta.len()
            )));
        }
        let file = File::open(&p).map_err(|e| {
            KonctlError::BackupInvalid(format!("cannot open '{}': {e}", p.display()))
        })?;
        let actual_sha = sha256_reader(file)
            .map_err(|e| KonctlError::Io(format!("hashing '{}': {e}", p.display())))?;
        if actual_sha != entry.expected_sha256 {
            return Err(KonctlError::BackupInvalid(format!(
                "'{}' SHA-256 mismatch: expected {}, got {}",
                entry.rel_path, entry.expected_sha256, actual_sha
            )));
        }
    }
    Ok(())
}
