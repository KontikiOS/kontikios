// SPDX-License-Identifier: MIT
// Copyright (c) 2026 KontikiOS contributors
//
//! Transactional installer: install manifest, dry-run planner, and a
//! fault-injectable executor over regular-file backends only.
//!
//! Safety boundary (unchanged from the rest of `konctl`): this module never
//! opens a block device. `FileBackend` writes only below an explicit
//! directory on a regular filesystem and rejects `/dev`/`mmcblk` paths.
//! The only GPT-illegal writes are impossible by construction: the planner
//! requires the `userdata` partition, proves the LBA span with the existing
//! `check_write_allowlist`, and refuses protected partitions outright.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use crate::allowlist::{check_write_allowlist, HardwareArea, WriteProfile, WriteRequest};
use crate::backup::{verify_backup_completeness, verify_backup_directory, BackupEntry};
use crate::device::{
    verify_device_identity, verify_hardware_compatibility, CompatibilityInput, DeviceIdentity,
    KonctlError, PowerStatus, KONTIKI2_BOARD_ID, KONTIKI2_MSM_ID, KONTIKI2_SECTOR_SIZE,
};
use crate::digest::{crc32_ieee, sha256_hex, sha256_reader};
use crate::gpt::{verify_kontiki2_layout, GptTable};
use crate::image::{verify_image_file, ImageKind, ImageSpec};
use crate::state::{Slot, SlotState};

pub const INSTALL_FORMAT_VERSION: u32 = 1;
pub const EXPECTED_PARTITION_COUNT: u32 = 48;
pub const STATE_A_FILE: &str = "state_a.bin";
pub const STATE_B_FILE: &str = "state_b.bin";
pub const JOURNAL_A_FILE: &str = "journal_a.bin";
pub const JOURNAL_B_FILE: &str = "journal_b.bin";

fn install_err(msg: impl Into<String>) -> KonctlError {
    KonctlError::InstallInvalid(msg.into())
}

pub fn slot_image_name(slot: Slot) -> String {
    format!("slot_{}.img", slot.as_str().to_ascii_lowercase())
}

pub fn state_path_for_seq(seq: u64) -> &'static str {
    if seq.is_multiple_of(2) {
        STATE_B_FILE
    } else {
        STATE_A_FILE
    }
}

fn journal_path_for_seq(seq: u64) -> &'static str {
    if seq.is_multiple_of(2) {
        JOURNAL_B_FILE
    } else {
        JOURNAL_A_FILE
    }
}

/// A relative path that cannot escape its root: no absolute prefix, no
/// `..`, no root/prefix components, no backslashes or empty components.
pub fn validate_rel_path(rel: &str) -> Result<(), KonctlError> {
    if rel.is_empty() || rel.contains('\\') || rel.contains('\0') {
        return Err(install_err(format!("invalid relative path '{rel}'")));
    }
    let path = Path::new(rel);
    if path.is_absolute() {
        return Err(install_err(format!("absolute path '{rel}' forbidden")));
    }
    for c in path.components() {
        match c {
            Component::Normal(_) => {}
            _ => return Err(install_err(format!("path traversal in '{rel}' forbidden"))),
        }
    }
    Ok(())
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

// ---------------------------------------------------------------------------
// Install manifest
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallManifest {
    pub format_version: u32,
    pub transaction_id: u64,
    pub device: String,
    pub dt_compatible: String,
    pub emmc_name: String,
    pub emmc_manfid: u32,
    pub sector_size: u64,
    pub total_sectors: u64,
    pub partition_count: u32,
    pub target_partition: String,
    pub target_start_lba: u64,
    pub target_sectors: u64,
    pub target_slot: Slot,
    pub image_rel_path: String,
    pub image_sha256: String,
    pub image_bytes: u64,
    pub kernel_min_major: u32,
    pub kernel_min_minor: u32,
    pub kernel_major: u32,
    pub kernel_minor: u32,
    pub min_free_bytes: u64,
    pub backup_required: bool,
    pub backup_manifest_name: String,
}

const MANIFEST_KEYS: &[&str] = &[
    "format_version",
    "transaction_id",
    "device",
    "dt_compatible",
    "emmc_name",
    "emmc_manfid",
    "sector_size",
    "total_sectors",
    "partition_count",
    "target_partition",
    "target_start_lba",
    "target_sectors",
    "target_slot",
    "image_rel_path",
    "image_sha256",
    "image_bytes",
    "kernel_min",
    "kernel_version",
    "min_free_bytes",
    "backup_required",
    "backup_manifest_name",
];

fn parse_u64(map: &HashMap<&str, &str>, key: &str) -> Result<u64, KonctlError> {
    let v = map
        .get(key)
        .ok_or_else(|| install_err(format!("missing manifest key '{key}'")))?;
    v.parse::<u64>()
        .map_err(|_| install_err(format!("manifest key '{key}' is not a valid u64: '{v}'")))
}

/// Checked narrowing: a value like 2^32+1 must be rejected, not wrap
/// (`as u32`) into a colliding valid value such as format_version 1.
fn parse_u32_narrow(map: &HashMap<&str, &str>, key: &str) -> Result<u32, KonctlError> {
    let v = parse_u64(map, key)?;
    u32::try_from(v).map_err(|_| install_err(format!("manifest key '{key}'={v} out of u32 range")))
}

fn parse_manfid(s: &str) -> Result<u32, KonctlError> {
    let t = s.trim();
    let v = if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16)
    } else {
        t.parse::<u32>()
    };
    v.map_err(|_| install_err(format!("invalid emmc_manfid '{s}'")))
}

fn parse_kernel_pair(s: &str, key: &str) -> Result<(u32, u32), KonctlError> {
    let parts: Vec<&str> = s.split('.').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return Err(install_err(format!(
            "{key} '{s}' is not major.minor[.patch]"
        )));
    }
    let mut nums = [0u32; 3];
    for (i, p) in parts.iter().enumerate() {
        nums[i] = p
            .parse::<u32>()
            .map_err(|_| install_err(format!("{key} '{s}' has a non-numeric component")))?;
    }
    Ok((nums[0], nums[1]))
}

pub fn parse_install_manifest(text: &str) -> Result<InstallManifest, KonctlError> {
    let mut map: HashMap<&str, &str> = HashMap::new();
    for (lineno, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = line.split_once('=').ok_or_else(|| {
            install_err(format!("manifest line {}: expected key=value", lineno + 1))
        })?;
        let key = key.trim();
        let value = value.trim();
        if !MANIFEST_KEYS.contains(&key) {
            return Err(install_err(format!(
                "manifest line {}: unknown key '{key}'",
                lineno + 1
            )));
        }
        if value.is_empty() {
            return Err(install_err(format!(
                "manifest line {}: empty value for '{key}'",
                lineno + 1
            )));
        }
        if map.insert(key, value).is_some() {
            return Err(install_err(format!(
                "manifest line {}: duplicate key '{key}'",
                lineno + 1
            )));
        }
    }
    for key in MANIFEST_KEYS {
        if !map.contains_key(key) {
            return Err(install_err(format!("missing manifest key '{key}'")));
        }
    }
    let get = |k: &str| -> String { map[k].to_string() };
    let (kmin_maj, kmin_min) = parse_kernel_pair(map["kernel_min"], "kernel_min")?;
    let (kern_maj, kern_min) = parse_kernel_pair(map["kernel_version"], "kernel_version")?;
    let backup_required = match map["backup_required"] {
        "true" | "1" => true,
        "false" | "0" => false,
        other => {
            return Err(install_err(format!(
                "backup_required must be true/false, got '{other}'"
            )))
        }
    };
    let image_sha256 = get("image_sha256").to_ascii_lowercase();
    if !is_sha256_hex(&image_sha256) {
        return Err(install_err("image_sha256 is not 64-digit hex"));
    }
    validate_rel_path(&get("image_rel_path"))?;
    validate_rel_path(&get("backup_manifest_name"))?;
    Ok(InstallManifest {
        format_version: parse_u32_narrow(&map, "format_version")?,
        transaction_id: parse_u64(&map, "transaction_id")?,
        device: get("device"),
        dt_compatible: get("dt_compatible"),
        emmc_name: get("emmc_name"),
        emmc_manfid: parse_manfid(map["emmc_manfid"])?,
        sector_size: parse_u64(&map, "sector_size")?,
        total_sectors: parse_u64(&map, "total_sectors")?,
        partition_count: parse_u32_narrow(&map, "partition_count")?,
        target_partition: get("target_partition"),
        target_start_lba: parse_u64(&map, "target_start_lba")?,
        target_sectors: parse_u64(&map, "target_sectors")?,
        target_slot: match map["target_slot"] {
            "A" => Slot::A,
            "B" => Slot::B,
            other => {
                return Err(install_err(format!(
                    "target_slot must be A or B, got '{other}'"
                )))
            }
        },
        image_rel_path: get("image_rel_path"),
        image_sha256,
        image_bytes: parse_u64(&map, "image_bytes")?,
        kernel_min_major: kmin_maj,
        kernel_min_minor: kmin_min,
        kernel_major: kern_maj,
        kernel_minor: kern_min,
        min_free_bytes: parse_u64(&map, "min_free_bytes")?,
        backup_required,
        backup_manifest_name: get("backup_manifest_name"),
    })
}

impl InstallManifest {
    /// Identity declared by the manifest, as a full `DeviceIdentity` for the
    /// existing verifier. Fields the manifest does not carry take the
    /// Kon-Tiki 2 reference values, so a wrong-device manifest still fails.
    fn declared_identity(&self) -> DeviceIdentity {
        DeviceIdentity {
            dt_compatibles: vec![self.dt_compatible.clone(), "qcom,sdm636".into()],
            msm_id: KONTIKI2_MSM_ID,
            board_id: KONTIKI2_BOARD_ID,
            emmc_manfid: self.emmc_manfid,
            emmc_name: self.emmc_name.clone(),
            emmc_sectors: self.total_sectors,
            boot0_bytes: crate::device::KONTIKI2_BOOT_HW_PART_BYTES,
            boot1_bytes: crate::device::KONTIKI2_BOOT_HW_PART_BYTES,
            adb_product_device: Some(self.device.clone()),
            fastboot_unlocked: None,
            fastboot_product: Some("sdm660".into()),
        }
    }

    pub fn validate_against(&self, gpt: &GptTable) -> Result<(), KonctlError> {
        if self.format_version != INSTALL_FORMAT_VERSION {
            return Err(install_err(format!(
                "unsupported manifest format_version {}, expected {}",
                self.format_version, INSTALL_FORMAT_VERSION
            )));
        }
        if self.device != "Kon_Tiki2" {
            return Err(KonctlError::IdentityMismatch(format!(
                "manifest device '{}' != 'Kon_Tiki2' (wrong device)",
                self.device
            )));
        }
        // Reuses the existing identity verifier (manfid, eMMC name, sectors,
        // DT compatible, ADB product string).
        verify_device_identity(&self.declared_identity())?;
        verify_hardware_compatibility(
            &self.declared_identity(),
            &CompatibilityInput {
                kernel_major: self.kernel_major,
                kernel_minor: self.kernel_minor,
                power: PowerStatus {
                    battery_percent: None,
                    usb_power_present: true,
                },
                require_unlocked_fastboot: false,
            },
        )?;
        if (self.kernel_major, self.kernel_minor) < (self.kernel_min_major, self.kernel_min_minor) {
            return Err(install_err(format!(
                "bundled kernel {}.{} is older than manifest kernel_min {}.{}",
                self.kernel_major, self.kernel_minor, self.kernel_min_major, self.kernel_min_minor
            )));
        }
        if self.sector_size != KONTIKI2_SECTOR_SIZE {
            return Err(install_err(format!(
                "sector_size {}, expected {}",
                self.sector_size, KONTIKI2_SECTOR_SIZE
            )));
        }
        if self.partition_count != EXPECTED_PARTITION_COUNT {
            return Err(install_err(format!(
                "partition_count {}, expected {}",
                self.partition_count, EXPECTED_PARTITION_COUNT
            )));
        }
        // Transactional rootfs lives only in `userdata` files (Phase 1). Any
        // other target would overwrite stock boot/system/vendor/recovery or
        // the GPT and is rejected even if some allowlist profile permits it.
        if self.target_partition != "userdata" {
            return Err(install_err(format!(
                "target_partition '{}' refused: transactional installs write only inside 'userdata' \
                 (stock boot/system/vendor/recovery/cache/misc and both GPTs stay untouched)",
                self.target_partition
            )));
        }
        verify_kontiki2_layout(gpt)?;
        if self.total_sectors != gpt.total_sectors {
            return Err(install_err(format!(
                "manifest total_sectors {} != GPT {}",
                self.total_sectors, gpt.total_sectors
            )));
        }
        let part = gpt
            .find(&self.target_partition)
            .ok_or_else(|| install_err("target partition missing from GPT"))?;
        if part.start_lba != self.target_start_lba || part.sectors() != self.target_sectors {
            return Err(install_err(format!(
                "target geometry mismatch: manifest {}+{} sectors, GPT {}+{} sectors",
                self.target_start_lba,
                self.target_sectors,
                part.start_lba,
                part.sectors()
            )));
        }
        if self.image_bytes == 0 {
            return Err(install_err("image_bytes must be > 0"));
        }
        if self.target_sectors == 0 {
            return Err(install_err("target_sectors must be > 0"));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Dry-run planner
// ---------------------------------------------------------------------------

pub struct PlanInput<'a> {
    pub gpt: &'a GptTable,
    /// Free bytes in the target filesystem/partition. `None` skips the space
    /// check (dry-run display only; the executor always supplies a value).
    pub free_bytes: Option<u64>,
    /// Off-host backup manifest entries (checked when backup_required).
    pub backup_entries: Option<&'a [BackupEntry]>,
    pub backup_dir: Option<&'a Path>,
    /// Actual source image file to hash-verify during planning.
    pub image_path: Option<&'a Path>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPlan {
    pub transaction_id: u64,
    pub target_slot: Slot,
    pub target_partition: String,
    pub start_lba: u64,
    pub sectors_needed: u64,
    pub image_bytes: u64,
    pub image_sha256: String,
    pub min_free_bytes: u64,
    pub space_check_skipped: bool,
    pub steps: Vec<String>,
}

impl InstallPlan {
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("transaction_id={}\n", self.transaction_id));
        out.push_str(&format!("target_slot={}\n", self.target_slot.as_str()));
        out.push_str(&format!(
            "target_partition={} start_lba={} sectors_needed={}\n",
            self.target_partition, self.start_lba, self.sectors_needed
        ));
        out.push_str(&format!(
            "image_bytes={} image_sha256={}\n",
            self.image_bytes, self.image_sha256
        ));
        out.push_str(&format!("min_free_bytes={}\n", self.min_free_bytes));
        if self.space_check_skipped {
            out.push_str("WARNING: free-space check skipped (no free_bytes supplied)\n");
        }
        out.push_str("steps:\n");
        for (i, step) in self.steps.iter().enumerate() {
            out.push_str(&format!("  {}. {step}\n", i + 1));
        }
        out.push_str("DRY-RUN ONLY: no writes performed by the planner.\n");
        out
    }
}

pub fn ceil_sectors(bytes: u64, sector_size: u64) -> Result<u64, KonctlError> {
    if sector_size == 0 {
        return Err(install_err("sector_size is zero"));
    }
    let q = bytes / sector_size;
    let r = bytes % sector_size;
    if r == 0 {
        Ok(q)
    } else {
        q.checked_add(1)
            .ok_or_else(|| install_err("sector count arithmetic overflow"))
    }
}

pub fn plan_install(
    manifest: &InstallManifest,
    input: &PlanInput<'_>,
) -> Result<InstallPlan, KonctlError> {
    manifest.validate_against(input.gpt)?;
    let gpt = input.gpt;
    let part = gpt.find(&manifest.target_partition).unwrap();

    // A verified off-host backup is a hard precondition for *any* install:
    // the manifest flag can only add requirements, never opt out
    // (INSTALLATION_DESIGN Stage 3). Completeness (names+sizes) is always
    // checked; when a backup directory is supplied the actual files' sizes
    // and SHA-256 are verified too.
    let entries = input.backup_entries.ok_or_else(|| {
        install_err("an off-host backup manifest is required before any install (none supplied)")
    })?;
    verify_backup_completeness(entries)?;
    if let Some(dir) = input.backup_dir {
        verify_backup_directory(dir, entries)?;
    }

    let sectors_needed = ceil_sectors(manifest.image_bytes, manifest.sector_size)?;
    // The image is written as a file inside userdata; this LBA check proves
    // the equivalent raw span stays strictly inside the allowlisted
    // partition and clear of both GPTs and every protected partition.
    check_write_allowlist(
        WriteProfile::Phase1UserdataOnly,
        WriteRequest {
            area: HardwareArea::UserDataArea,
            start_lba: part.start_lba,
            sector_count: sectors_needed,
        },
        gpt,
    )?;

    let partition_bytes = part
        .sectors()
        .checked_mul(manifest.sector_size)
        .ok_or_else(|| install_err("partition byte size overflow"))?;
    if manifest.image_bytes > partition_bytes {
        return Err(install_err(format!(
            "image {} B exceeds target partition {} B",
            manifest.image_bytes, partition_bytes
        )));
    }

    let space_check_skipped = input.free_bytes.is_none();
    if let Some(free) = input.free_bytes {
        let needed = manifest
            .image_bytes
            .checked_add(manifest.min_free_bytes)
            .ok_or_else(|| install_err("image_bytes + min_free_bytes overflow"))?;
        if free < needed {
            return Err(install_err(format!(
                "insufficient free space: need {needed} B (image {} + min_free {}), have {free} B",
                manifest.image_bytes, manifest.min_free_bytes
            )));
        }
    }

    if let Some(image_path) = input.image_path {
        let size = verify_image_file(
            image_path,
            &ImageSpec {
                target_device: manifest.device.clone(),
                kind: ImageKind::RootfsSlot,
                expected_sha256: manifest.image_sha256.clone(),
                max_target_bytes: partition_bytes,
            },
        )?;
        if size != manifest.image_bytes {
            return Err(install_err(format!(
                "image size mismatch: manifest {}, file {size}",
                manifest.image_bytes
            )));
        }
    }

    let dest = slot_image_name(manifest.target_slot);
    let steps = vec![
        format!(
            "verify manifest/device/GPT geometry (tx {})",
            manifest.transaction_id
        ),
        format!(
            "write '{}' to inactive slot image '{dest}' (temp file, fsync)",
            manifest.image_rel_path
        ),
        "read back and SHA-256-verify the written slot image".into(),
        format!("atomically rename temp image to '{dest}' (fsync file + directory)"),
        format!(
            "stage A/B state: active={} fallback=<current>, try_count=3, healthy=false",
            manifest.target_slot.as_str()
        ),
        "first boot decrements try_count; health-confirm marks the slot healthy".into(),
        "on try_count exhaustion the boot path falls back to the previous healthy slot".into(),
    ];
    Ok(InstallPlan {
        transaction_id: manifest.transaction_id,
        target_slot: manifest.target_slot,
        target_partition: manifest.target_partition.clone(),
        start_lba: part.start_lba,
        sectors_needed,
        image_bytes: manifest.image_bytes,
        image_sha256: manifest.image_sha256.clone(),
        min_free_bytes: manifest.min_free_bytes,
        space_check_skipped,
        steps,
    })
}

// ---------------------------------------------------------------------------
// Transaction journal (double-buffered, CRC32, same conventions as state.rs)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxPhase {
    Planned,
    WritingImage,
    ImageVerified,
    Renamed,
    StateStaged,
    Booted,
    Confirmed,
    RolledBack,
    Failed,
}

impl TxPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::WritingImage => "writing_image",
            Self::ImageVerified => "image_verified",
            Self::Renamed => "renamed",
            Self::StateStaged => "state_staged",
            Self::Booted => "booted",
            Self::Confirmed => "confirmed",
            Self::RolledBack => "rolled_back",
            Self::Failed => "failed",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "planned" => Self::Planned,
            "writing_image" => Self::WritingImage,
            "image_verified" => Self::ImageVerified,
            "renamed" => Self::Renamed,
            "state_staged" => Self::StateStaged,
            "booted" => Self::Booted,
            "confirmed" => Self::Confirmed,
            "rolled_back" => Self::RolledBack,
            "failed" => Self::Failed,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxRecord {
    pub seq: u64,
    pub tx_id: u64,
    pub phase: TxPhase,
    pub target_slot: Slot,
    pub image_sha256: String,
}

impl TxRecord {
    pub fn serialize(&self) -> Vec<u8> {
        let payload = format!(
            "seq={}\ntx_id={}\nphase={}\ntarget_slot={}\nimage_sha256={}\n",
            self.seq,
            self.tx_id,
            self.phase.as_str(),
            self.target_slot.as_str(),
            self.image_sha256
        );
        let crc = crc32_ieee(payload.as_bytes());
        format!("{payload}crc32={crc:08x}\n").into_bytes()
    }

    pub fn parse(raw: &[u8]) -> Result<Self, KonctlError> {
        let text = std::str::from_utf8(raw)
            .map_err(|_| KonctlError::StateError("journal is not valid UTF-8".into()))?;
        let mut seq = None;
        let mut tx_id = None;
        let mut phase = None;
        let mut target_slot = None;
        let mut image_sha256 = None;
        let mut crc_hex = None;
        let mut payload_lines = String::new();
        for line in text.lines() {
            if crc_hex.is_some() {
                return Err(KonctlError::StateError(
                    "trailing journal data after crc32".into(),
                ));
            }
            if let Some(v) = line.strip_prefix("crc32=") {
                crc_hex = Some(v.to_string());
                continue;
            }
            payload_lines.push_str(line);
            payload_lines.push('\n');
            if let Some(v) = line.strip_prefix("seq=") {
                if seq.is_some() {
                    return Err(KonctlError::StateError("duplicate journal seq".into()));
                }
                seq = v.parse::<u64>().ok();
            } else if let Some(v) = line.strip_prefix("tx_id=") {
                if tx_id.is_some() {
                    return Err(KonctlError::StateError("duplicate journal tx_id".into()));
                }
                tx_id = v.parse::<u64>().ok();
            } else if let Some(v) = line.strip_prefix("phase=") {
                if phase.is_some() {
                    return Err(KonctlError::StateError("duplicate journal phase".into()));
                }
                phase = TxPhase::parse(v);
            } else if let Some(v) = line.strip_prefix("target_slot=") {
                if target_slot.is_some() {
                    return Err(KonctlError::StateError(
                        "duplicate journal target_slot".into(),
                    ));
                }
                target_slot = match v {
                    "A" => Some(Slot::A),
                    "B" => Some(Slot::B),
                    _ => None,
                };
            } else if let Some(v) = line.strip_prefix("image_sha256=") {
                if image_sha256.is_some() {
                    return Err(KonctlError::StateError(
                        "duplicate journal image_sha256".into(),
                    ));
                }
                image_sha256 = Some(v.to_string());
            } else {
                return Err(KonctlError::StateError(format!(
                    "unexpected journal line '{line}'"
                )));
            }
        }
        let expected = crc_hex
            .and_then(|s| u32::from_str_radix(&s, 16).ok())
            .ok_or_else(|| KonctlError::StateError("missing/invalid journal crc32".into()))?;
        if crc32_ieee(payload_lines.as_bytes()) != expected {
            return Err(KonctlError::StateError("journal CRC32 mismatch".into()));
        }
        Ok(Self {
            seq: seq.ok_or_else(|| KonctlError::StateError("missing journal seq".into()))?,
            tx_id: tx_id.ok_or_else(|| KonctlError::StateError("missing journal tx_id".into()))?,
            phase: phase
                .ok_or_else(|| KonctlError::StateError("missing/invalid journal phase".into()))?,
            target_slot: target_slot
                .ok_or_else(|| KonctlError::StateError("missing journal target_slot".into()))?,
            image_sha256: image_sha256
                .ok_or_else(|| KonctlError::StateError("missing journal image_sha256".into()))?,
        })
    }
}

// ---------------------------------------------------------------------------
// Backends: regular files only. No physical block device backend exists.
// ---------------------------------------------------------------------------

pub trait TargetBackend {
    fn free_bytes(&self) -> u64;
    fn write_image(
        &mut self,
        rel: &str,
        src: &Path,
        fail_after: Option<u64>,
    ) -> Result<u64, KonctlError>;
    fn read_rel(&self, rel: &str) -> Option<Vec<u8>>;
    fn hash_rel(&self, rel: &str) -> Result<String, KonctlError>;
    fn atomic_write(&mut self, rel: &str, data: &[u8]) -> Result<(), KonctlError>;
    fn rename_rel(&mut self, from: &str, to: &str) -> Result<(), KonctlError>;
    fn remove_rel(&mut self, rel: &str) -> Result<(), KonctlError>;
    fn list_rel(&self) -> Vec<String>;
}

fn io_err(ctx: &str, e: std::io::Error) -> KonctlError {
    KonctlError::Io(format!("{ctx}: {e}"))
}

/// Backend rooted at a plain directory. `free_bytes` is supplied by the
/// caller (e.g. from `df`) — the prototype never guesses host free space.
///
/// Containment: the root is canonicalized at construction (a symlink root
/// to a regular directory is the operator's explicit choice and is kept,
/// resolved; a root resolving into `/dev` or onto an `mmcblk` name is
/// refused). Every relative path is then checked prefix-by-prefix with
/// `symlink_metadata`: no symlinked intermediate component, and no
/// symlinked final component except where the operation replaces/removes
/// the link itself (`atomic_write` destination, `rename_rel` destination,
/// `remove_rel`). Creates/opens additionally use `O_NOFOLLOW` on Unix so
/// the final component cannot be swapped for a symlink between the check
/// and the open. Residual: `std` has no `openat2(RESOLVE_BENEATH)`, so a
/// concurrent writer actively swapping a *directory* component inside
/// the root during an install is outside this prototype's threat model;
/// the target directory must not be writable by untrusted parties while
/// an install runs.
/// shortcut: intermediate-component checks are check-then-open, upgrade
/// to openat2 RESOLVE_BENEATH if the target dir ever becomes multi-writer.
pub struct FileBackend {
    root: PathBuf,
    free_bytes: u64,
    /// Held exclusive lock on the root directory (unix): concurrent
    /// install/boot operations on one target root are refused instead of
    /// interleaving state commits. Released automatically on drop/crash.
    _lock: Option<fs::File>,
}

/// Acquires the per-root install lock (flock LOCK_EX|LOCK_NB on the root
/// directory fd). The returned `File` must be kept alive by the backend.
fn acquire_install_lock(root: &Path) -> Result<Option<fs::File>, KonctlError> {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        extern "C" {
            fn flock(fd: i32, operation: i32) -> i32;
        }
        const LOCK_EX: i32 = 2;
        const LOCK_NB: i32 = 4;
        let file = fs::File::open(root).map_err(|e| io_err("opening target root for lock", e))?;
        let rc = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) };
        if rc != 0 {
            return Err(install_err(format!(
                "another konctl process holds the install lock on '{}' (concurrent installs are refused)",
                root.display()
            )));
        }
        Ok(Some(file))
    }
    #[cfg(not(unix))]
    {
        let _ = root;
        Ok(None)
    }
}

/// Real free space of the filesystem containing `path` via statvfs
/// (first five `unsigned long` fields have a stable layout on Linux
/// aarch64/x86_64 for both glibc and musl). Returns `None` on any failure,
/// in which case the caller-supplied value stands.
#[cfg(unix)]
fn real_free_bytes(path: &Path) -> Option<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn statvfs(path: *const std::ffi::c_char, buf: *mut u8) -> i32;
    }
    let cpath = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut buf = [0u8; 256];
    let rc = unsafe { statvfs(cpath.as_ptr(), buf.as_mut_ptr()) };
    if rc != 0 {
        return None;
    }
    let field = |off: usize| u64::from_le_bytes(buf[off..off + 8].try_into().unwrap());
    let frsize = field(8); // f_frsize
    let bavail = field(32); // f_bavail
    frsize.checked_mul(bavail)
}

#[cfg(not(unix))]
fn real_free_bytes(_path: &Path) -> Option<u64> {
    None
}

#[cfg(unix)]
fn no_follow(opts: &mut fs::OpenOptions) {
    use std::os::unix::fs::OpenOptionsExt;
    // O_NOFOLLOW is 0o0400000 on Linux (aarch64 and x86_64 alike).
    opts.custom_flags(0o0400000);
}

#[cfg(not(unix))]
fn no_follow(_opts: &mut fs::OpenOptions) {}

fn create_no_follow(path: &Path) -> std::io::Result<fs::File> {
    // O_NOFOLLOW stops symlinks but not hardlinks or special files: a planted
    // hardlink to an outside file would be truncated through this name, and
    // a FIFO/device would be opened as the temp file. Refuse any existing
    // final component that is not a singly-linked regular file. (A symlink
    // is left for O_NOFOLLOW to fail with ELOOP.)
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Ok(md) = fs::symlink_metadata(path) {
            if !md.file_type().is_symlink() && (!md.is_file() || md.nlink() > 1) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "refusing to truncate non-regular or hardlinked install path component",
                ));
            }
        }
    }
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    no_follow(&mut opts);
    opts.open(path)
}

fn open_read_no_follow(path: &Path) -> std::io::Result<fs::File> {
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    no_follow(&mut opts);
    opts.open(path)
}

fn is_block_device_path(path: &Path) -> bool {
    path.starts_with("/dev")
        || path
            .components()
            .any(|c| c.as_os_str().to_string_lossy().contains("mmcblk"))
}

impl FileBackend {
    pub fn new(root: impl Into<PathBuf>, free_bytes: u64) -> Result<Self, KonctlError> {
        let root = root.into();
        let s = root.to_string_lossy();
        if s.starts_with("/dev") || s.contains("mmcblk") || s.contains("/dev/") {
            return Err(install_err(format!(
                "refusing block-device path '{s}' as install target root (regular files only)"
            )));
        }
        // Canonicalize BEFORE creating anything if the root already
        // exists (e.g. a symlink into /dev must not gain new entries),
        // then again after create_dir_all for the fresh-directory case.
        if root.exists() {
            let canonical =
                fs::canonicalize(&root).map_err(|e| io_err("canonicalizing target root", e))?;
            if is_block_device_path(&canonical) {
                return Err(install_err(format!(
                    "refusing block-device path '{}' as install target root (regular files only)",
                    canonical.display()
                )));
            }
            if !canonical.is_dir() {
                return Err(install_err(format!(
                    "install target root '{}' is not a directory",
                    canonical.display()
                )));
            }
            return Self::finish(canonical, free_bytes);
        }
        fs::create_dir_all(&root).map_err(|e| io_err("creating target root", e))?;
        let canonical =
            fs::canonicalize(&root).map_err(|e| io_err("canonicalizing target root", e))?;
        if is_block_device_path(&canonical) || !canonical.is_dir() {
            return Err(install_err(format!(
                "refusing block-device/non-directory path '{}' as install target root",
                canonical.display()
            )));
        }
        Self::finish(canonical, free_bytes)
    }

    fn finish(root: PathBuf, supplied_free: u64) -> Result<Self, KonctlError> {
        let lock = acquire_install_lock(&root)?;
        // The caller-supplied figure (e.g. from `df` output pasted by an
        // operator) is advisory: never trust more than the filesystem
        // actually reports when it can be queried.
        let free_bytes = match real_free_bytes(&root) {
            Some(real) => supplied_free.min(real),
            None => supplied_free,
        };
        Ok(Self {
            root,
            free_bytes,
            _lock: lock,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Join `rel` below the canonical root, refusing symlinked path
    /// components. `allow_final_symlink` is only for operations that
    /// replace or remove the final link itself, never follow it.
    fn join(&self, rel: &str, allow_final_symlink: bool) -> Result<PathBuf, KonctlError> {
        validate_rel_path(rel)?;
        let parts: Vec<std::ffi::OsString> = Path::new(rel)
            .components()
            .map(|c| c.as_os_str().to_os_string())
            .collect();
        let last = parts.len().saturating_sub(1);
        let mut cur = self.root.clone();
        for (i, part) in parts.iter().enumerate() {
            cur.push(part);
            match fs::symlink_metadata(&cur) {
                Ok(md) if md.file_type().is_symlink() => {
                    if !(allow_final_symlink && i == last) {
                        return Err(install_err(format!(
                            "symlink in install path '{rel}' refused (paths must stay below the target root)"
                        )));
                    }
                }
                Ok(md) if i != last && !md.is_dir() => {
                    return Err(install_err(format!(
                        "non-directory component in install path '{rel}' refused"
                    )));
                }
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                Err(e) => return Err(io_err("inspecting install path", e)),
            }
        }
        Ok(self.root.join(rel))
    }

    fn fsync_parent(&self, path: &Path) -> Result<(), KonctlError> {
        let dir_path = path.parent().unwrap_or(&self.root);
        let dir =
            fs::File::open(dir_path).map_err(|e| io_err("opening target dir for fsync", e))?;
        dir.sync_all().map_err(|e| io_err("fsync target dir", e))
    }
}

impl TargetBackend for FileBackend {
    fn free_bytes(&self) -> u64 {
        self.free_bytes
    }

    fn write_image(
        &mut self,
        rel: &str,
        src: &Path,
        fail_after: Option<u64>,
    ) -> Result<u64, KonctlError> {
        let dst = self.join(rel, false)?;
        let mut input = fs::File::open(src).map_err(|e| io_err("opening source image", e))?;
        let mut output =
            create_no_follow(&dst).map_err(|e| io_err("creating image temp file", e))?;
        let mut buf = [0u8; 65536];
        let mut written: u64 = 0;
        loop {
            let n = input
                .read(&mut buf)
                .map_err(|e| io_err("reading source image", e))?;
            if n == 0 {
                break;
            }
            let chunk = &buf[..n];
            if let Some(limit) = fail_after {
                if written + n as u64 > limit {
                    let allowed = limit.saturating_sub(written) as usize;
                    if allowed > 0 {
                        output
                            .write_all(&chunk[..allowed])
                            .map_err(|e| io_err("writing image", e))?;
                        written += allowed as u64;
                    }
                    return Err(install_err(format!(
                        "injected fault: image write stopped after {written} B (partial temp file left)"
                    )));
                }
            }
            output
                .write_all(chunk)
                .map_err(|e| io_err("writing image", e))?;
            written += n as u64;
        }
        output
            .sync_all()
            .map_err(|e| io_err("fsync image file", e))?;
        Ok(written)
    }

    fn read_rel(&self, rel: &str) -> Option<Vec<u8>> {
        let p = self.join(rel, false).ok()?;
        let mut f = open_read_no_follow(&p).ok()?;
        let mut data = Vec::new();
        f.read_to_end(&mut data).ok()?;
        Some(data)
    }

    fn hash_rel(&self, rel: &str) -> Result<String, KonctlError> {
        let p = self.join(rel, false)?;
        let f = open_read_no_follow(&p).map_err(|e| io_err("opening written image for hash", e))?;
        sha256_reader(f).map_err(|e| io_err("hashing written image", e))
    }

    fn atomic_write(&mut self, rel: &str, data: &[u8]) -> Result<(), KonctlError> {
        // Destination symlink is safe here: rename replaces the link
        // itself. The temp file is opened O_NOFOLLOW, so a planted
        // symlink at the temp path is refused instead of followed.
        let dst = self.join(rel, true)?;
        let tmp = dst.with_extension("bin.tmp");
        {
            let mut f =
                create_no_follow(&tmp).map_err(|e| io_err("creating atomic-write temp", e))?;
            f.write_all(data)
                .map_err(|e| io_err("writing atomic temp", e))?;
            f.sync_all().map_err(|e| io_err("fsync atomic temp", e))?;
        }
        fs::rename(&tmp, &dst).map_err(|e| io_err("renaming atomic temp", e))?;
        self.fsync_parent(&dst)?;
        Ok(())
    }

    fn rename_rel(&mut self, from: &str, to: &str) -> Result<(), KonctlError> {
        let a = self.join(from, false)?;
        let b = self.join(to, true)?;
        fs::rename(&a, &b).map_err(|e| io_err("renaming image temp", e))?;
        self.fsync_parent(&b)?;
        Ok(())
    }

    fn remove_rel(&mut self, rel: &str) -> Result<(), KonctlError> {
        // Final symlink may be removed (removes the link, not its
        // target); intermediate symlinks are refused by join().
        let p = self.join(rel, true)?;
        match fs::remove_file(&p) {
            Ok(()) => self.fsync_parent(&p),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io_err("removing file", e)),
        }
    }

    fn list_rel(&self) -> Vec<String> {
        let mut names = Vec::new();
        if let Ok(rd) = fs::read_dir(&self.root) {
            for e in rd.flatten() {
                names.push(e.file_name().to_string_lossy().into_owned());
            }
        }
        names.sort();
        names
    }
}

/// In-memory backend with a hard capacity, for executor/fault tests.
pub struct FakeBackend {
    files: HashMap<String, Vec<u8>>,
    capacity: u64,
}

impl FakeBackend {
    pub fn new(capacity: u64) -> Self {
        Self {
            files: HashMap::new(),
            capacity,
        }
    }
    fn used(&self) -> u64 {
        self.files.values().map(|v| v.len() as u64).sum()
    }
    fn check_capacity(&self, incoming: u64) -> Result<(), KonctlError> {
        if self
            .used()
            .checked_add(incoming)
            .is_none_or(|t| t > self.capacity)
        {
            return Err(install_err(format!(
                "fake backend capacity {} exhausted (used {}, incoming {})",
                self.capacity,
                self.used(),
                incoming
            )));
        }
        Ok(())
    }
}

impl TargetBackend for FakeBackend {
    fn free_bytes(&self) -> u64 {
        self.capacity.saturating_sub(self.used())
    }

    fn write_image(
        &mut self,
        rel: &str,
        src: &Path,
        fail_after: Option<u64>,
    ) -> Result<u64, KonctlError> {
        validate_rel_path(rel)?;
        let mut data = fs::read(src).map_err(|e| io_err("reading source image", e))?;
        if let Some(limit) = fail_after {
            let keep = (limit as usize).min(data.len());
            data.truncate(keep);
            self.files.insert(rel.to_string(), data);
            return Err(install_err(format!(
                "injected fault: image write stopped after {keep} B (partial temp file left)"
            )));
        }
        self.check_capacity(data.len() as u64)?;
        let n = data.len() as u64;
        self.files.insert(rel.to_string(), data);
        Ok(n)
    }

    fn read_rel(&self, rel: &str) -> Option<Vec<u8>> {
        self.files.get(rel).cloned()
    }

    fn hash_rel(&self, rel: &str) -> Result<String, KonctlError> {
        let data = self
            .files
            .get(rel)
            .ok_or_else(|| install_err(format!("'{rel}' not present in fake backend")))?;
        Ok(sha256_hex(data))
    }

    fn atomic_write(&mut self, rel: &str, data: &[u8]) -> Result<(), KonctlError> {
        validate_rel_path(rel)?;
        let old = self.files.get(rel).map(|v| v.len() as u64).unwrap_or(0);
        self.check_capacity(data.len() as u64 - old.min(data.len() as u64))?;
        self.files.insert(rel.to_string(), data.to_vec());
        Ok(())
    }

    fn rename_rel(&mut self, from: &str, to: &str) -> Result<(), KonctlError> {
        validate_rel_path(from)?;
        validate_rel_path(to)?;
        let data = self
            .files
            .remove(from)
            .ok_or_else(|| install_err(format!("'{from}' not present for rename")))?;
        self.files.insert(to.to_string(), data);
        Ok(())
    }

    fn remove_rel(&mut self, rel: &str) -> Result<(), KonctlError> {
        validate_rel_path(rel)?;
        self.files.remove(rel);
        Ok(())
    }

    fn list_rel(&self) -> Vec<String> {
        let mut names: Vec<String> = self.files.keys().cloned().collect();
        names.sort();
        names
    }
}

// ---------------------------------------------------------------------------
// Fault injection + executor + boot/recovery operations
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultPoint {
    None,
    DuringImageWrite,
    CorruptAfterWrite,
    BeforeRename,
    BeforeStateWrite,
    AfterStateStaged,
}

impl FaultPoint {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "none" => Self::None,
            "during-image-write" => Self::DuringImageWrite,
            "corrupt-after-write" => Self::CorruptAfterWrite,
            "before-rename" => Self::BeforeRename,
            "before-state-write" => Self::BeforeStateWrite,
            "after-state-staged" => Self::AfterStateStaged,
            _ => return None,
        })
    }
}

pub struct InstallReport {
    pub plan: InstallPlan,
    pub staged_state: SlotState,
    pub phase: TxPhase,
}

fn read_state<B: TargetBackend>(backend: &B) -> Result<Option<SlotState>, KonctlError> {
    let a = backend.read_rel(STATE_A_FILE);
    let b = backend.read_rel(STATE_B_FILE);
    if a.is_none() && b.is_none() {
        return Ok(None);
    }
    Ok(Some(SlotState::select_newest_valid(
        a.as_deref(),
        b.as_deref(),
    )?))
}

fn read_journal<B: TargetBackend>(backend: &B) -> Option<TxRecord> {
    let a = backend
        .read_rel(JOURNAL_A_FILE)
        .and_then(|r| TxRecord::parse(&r).ok());
    let b = backend
        .read_rel(JOURNAL_B_FILE)
        .and_then(|r| TxRecord::parse(&r).ok());
    match (a, b) {
        (Some(x), Some(y)) => Some(if y.seq > x.seq { y } else { x }),
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (None, None) => None,
    }
}

fn write_journal<B: TargetBackend>(
    backend: &mut B,
    prev: Option<u64>,
    tx_id: u64,
    phase: TxPhase,
    target_slot: Slot,
    image_sha256: &str,
) -> Result<u64, KonctlError> {
    let seq = prev
        .map(|s| s.checked_add(1))
        .unwrap_or(Some(1))
        .ok_or_else(|| KonctlError::StateError("journal seq overflow".into()))?;
    let rec = TxRecord {
        seq,
        tx_id,
        phase,
        target_slot,
        image_sha256: image_sha256.to_string(),
    };
    backend.atomic_write(journal_path_for_seq(seq), &rec.serialize())?;
    Ok(seq)
}

fn persist_state<B: TargetBackend>(backend: &mut B, state: &SlotState) -> Result<(), KonctlError> {
    backend.atomic_write(state_path_for_seq(state.seq), &state.serialize())
}

pub fn run_install<B: TargetBackend>(
    backend: &mut B,
    manifest: &InstallManifest,
    gpt: &GptTable,
    image_path: &Path,
    backup_entries: Option<&[BackupEntry]>,
    backup_dir: Option<&Path>,
    fault: FaultPoint,
) -> Result<InstallReport, KonctlError> {
    let plan = plan_install(
        manifest,
        &PlanInput {
            gpt,
            free_bytes: Some(backend.free_bytes()),
            backup_entries,
            backup_dir,
            image_path: Some(image_path),
        },
    )?;

    let current = read_state(backend)?.unwrap_or_else(SlotState::initial_a);
    if !current.active_healthy {
        return Err(KonctlError::StateError(
            "refusing to install while the active slot is an unconfirmed pending boot".into(),
        ));
    }
    if manifest.target_slot == current.active_slot {
        return Err(install_err(format!(
            "target slot {} is the active healthy slot; updates go to the inactive slot",
            manifest.target_slot.as_str()
        )));
    }

    // Replay/monotonicity guard: an older transaction than the journal's
    // newest, or the exact transaction after it already committed, is
    // refused. Retrying an *interrupted* transaction (non-terminal phase)
    // remains allowed after recover().
    if let Some(prev) = read_journal(backend) {
        let terminal = matches!(
            prev.phase,
            TxPhase::StateStaged | TxPhase::Booted | TxPhase::Confirmed | TxPhase::RolledBack
        );
        if prev.tx_id > manifest.transaction_id
            || (prev.tx_id == manifest.transaction_id && terminal)
        {
            return Err(install_err(format!(
                "transaction {} refused as replay/out-of-order: journal is at tx {} phase {}",
                manifest.transaction_id,
                prev.tx_id,
                prev.phase.as_str()
            )));
        }
    }

    let tx = manifest.transaction_id;
    let target = manifest.target_slot;
    let mut jseq = read_journal(backend).map(|r| r.seq);
    let mut journal = |b: &mut B, phase: TxPhase| -> Result<(), KonctlError> {
        jseq = Some(write_journal(
            b,
            jseq,
            tx,
            phase,
            target,
            &manifest.image_sha256,
        )?);
        Ok(())
    };

    journal(backend, TxPhase::Planned)?;
    journal(backend, TxPhase::WritingImage)?;
    let tmp_name = format!("slot_{}.img.tmp.{tx}", target.as_str().to_ascii_lowercase());
    let fail_after = if fault == FaultPoint::DuringImageWrite {
        Some(manifest.image_bytes / 2)
    } else {
        None
    };
    backend.write_image(&tmp_name, image_path, fail_after)?;

    if fault == FaultPoint::CorruptAfterWrite {
        let mut data = backend
            .read_rel(&tmp_name)
            .ok_or_else(|| install_err("written temp image vanished"))?;
        if data.is_empty() {
            return Err(install_err("written temp image is empty"));
        }
        data[0] ^= 0xff;
        backend.atomic_write(&tmp_name, &data)?;
    }

    let actual = backend.hash_rel(&tmp_name)?;
    if actual != manifest.image_sha256 {
        let _ = backend.remove_rel(&tmp_name);
        let _ = journal(backend, TxPhase::Failed);
        return Err(install_err(format!(
            "written image SHA-256 mismatch: expected {}, got {} (temp removed, active slot unchanged)",
            manifest.image_sha256, actual
        )));
    }
    journal(backend, TxPhase::ImageVerified)?;

    if fault == FaultPoint::BeforeRename {
        return Err(install_err(
            "injected fault: power loss before temp-image rename (active slot unchanged, temp left for recovery)",
        ));
    }
    backend.rename_rel(&tmp_name, &slot_image_name(target))?;
    // Verify what actually landed under the slot name before committing to
    // it: substitution between the temp hash check and the rename (or a
    // torn rename) must not be staged as good.
    let landed = backend.hash_rel(&slot_image_name(target))?;
    if landed != manifest.image_sha256 {
        let _ = backend.remove_rel(&slot_image_name(target));
        let _ = journal(backend, TxPhase::Failed);
        return Err(install_err(format!(
            "renamed slot image SHA-256 mismatch: expected {}, got {} (removed, active slot unchanged)",
            manifest.image_sha256, landed
        )));
    }
    journal(backend, TxPhase::Renamed)?;

    if fault == FaultPoint::BeforeStateWrite {
        return Err(install_err(
            "injected fault: power loss before A/B state write (new image inactive, active slot unchanged)",
        ));
    }
    let staged = current.stage_update(target)?;
    persist_state(backend, &staged)?;
    journal(backend, TxPhase::StateStaged)?;

    if fault == FaultPoint::AfterStateStaged {
        return Err(install_err(
            "injected fault: power loss after state staged, before first boot (slot pending, try_count=3)",
        ));
    }
    Ok(InstallReport {
        plan,
        staged_state: staged,
        phase: TxPhase::StateStaged,
    })
}

/// One initramfs-style boot decision, persisted atomically. Returns the slot
/// to boot and the resulting state.
pub fn boot_once<B: TargetBackend>(backend: &mut B) -> Result<(Slot, SlotState), KonctlError> {
    let current = read_state(backend)?
        .ok_or_else(|| KonctlError::StateError("no A/B slot state present to boot from".into()))?;
    let (slot, next) = current.boot_step();
    if next.seq != current.seq {
        persist_state(backend, &next)?;
        let prev_journal = read_journal(backend);
        let rolled_back = !current.active_healthy
            && next.active_healthy
            && next.active_slot == current.fallback_slot
            && current.active_slot != current.fallback_slot;
        // Journal is an audit trail here; the persisted slot state above is
        // authoritative. A journal-write failure must not fail the boot
        // decision (retrying boot_step would double-decrement try_count),
        // and recover() classifies from state first.
        let _ = write_journal(
            backend,
            prev_journal.as_ref().map(|r| r.seq),
            prev_journal.as_ref().map(|r| r.tx_id).unwrap_or(0),
            if rolled_back {
                TxPhase::RolledBack
            } else {
                TxPhase::Booted
            },
            next.active_slot,
            prev_journal
                .as_ref()
                .map(|r| r.image_sha256.as_str())
                .unwrap_or(""),
        );
    }
    Ok((slot, next))
}

pub fn confirm_boot<B: TargetBackend>(backend: &mut B) -> Result<SlotState, KonctlError> {
    let current = read_state(backend)?
        .ok_or_else(|| KonctlError::StateError("no A/B slot state present to confirm".into()))?;
    let next = current.health_confirm();
    persist_state(backend, &next)?;
    if let Some(prev) = read_journal(backend) {
        write_journal(
            backend,
            Some(prev.seq),
            prev.tx_id,
            TxPhase::Confirmed,
            next.active_slot,
            &prev.image_sha256,
        )?;
    }
    Ok(next)
}

pub fn manual_rollback<B: TargetBackend>(backend: &mut B) -> Result<SlotState, KonctlError> {
    let current = read_state(backend)?
        .ok_or_else(|| KonctlError::StateError("no A/B slot state present to roll back".into()))?;
    let next = current.manual_rollback()?;
    persist_state(backend, &next)?;
    if let Some(prev) = read_journal(backend) {
        write_journal(
            backend,
            Some(prev.seq),
            prev.tx_id,
            TxPhase::RolledBack,
            next.active_slot,
            &prev.image_sha256,
        )?;
    }
    Ok(next)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryOutcome {
    Fresh,
    InterruptedBeforeCommit,
    PendingBoot,
    HealthyConfirmed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryReport {
    pub outcome: RecoveryOutcome,
    pub active_slot: Option<Slot>,
    pub pending_try_count: Option<u8>,
    pub cleaned: Vec<String>,
}

/// Interrupted-install recovery. Never confirms or boots a pending slot:
/// it removes leftover temp images and reports the persisted phase so the
/// boot path (or operator) decides. The previously healthy slot remains
/// bootable in every outcome except `Fresh`.
pub fn recover<B: TargetBackend>(backend: &mut B) -> Result<RecoveryReport, KonctlError> {
    let mut cleaned = Vec::new();
    for name in backend.list_rel() {
        if name.contains(".img.tmp.") || name.ends_with(".bin.tmp") {
            backend.remove_rel(&name)?;
            cleaned.push(name);
        }
    }
    let state = read_state(backend)?;
    let journal = read_journal(backend);
    // State is authoritative for the boot decision; the journal is an audit
    // trail. A pending (unhealthy) state always reports PendingBoot even if
    // the StateStaged journal write was lost. A healthy state with a
    // pre-commit journal phase reports InterruptedBeforeCommit (the
    // interrupted transaction changed nothing bootable).
    let outcome = match &state {
        Some(s) if !s.active_healthy => RecoveryOutcome::PendingBoot,
        Some(_) => match &journal {
            Some(j)
                if matches!(
                    j.phase,
                    TxPhase::Planned
                        | TxPhase::WritingImage
                        | TxPhase::ImageVerified
                        | TxPhase::Renamed
                        | TxPhase::Failed
                ) =>
            {
                RecoveryOutcome::InterruptedBeforeCommit
            }
            _ => RecoveryOutcome::HealthyConfirmed,
        },
        None => match &journal {
            None => RecoveryOutcome::Fresh,
            Some(j) => match j.phase {
                TxPhase::StateStaged | TxPhase::Booted => RecoveryOutcome::PendingBoot,
                TxPhase::Confirmed | TxPhase::RolledBack => RecoveryOutcome::HealthyConfirmed,
                _ => RecoveryOutcome::InterruptedBeforeCommit,
            },
        },
    };
    Ok(RecoveryReport {
        outcome,
        active_slot: state.as_ref().map(|s| s.active_slot),
        pending_try_count: state.as_ref().and_then(|s| {
            if s.active_healthy {
                None
            } else {
                Some(s.try_count)
            }
        }),
        cleaned,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::REQUIRED_BACKUP_FILES;
    use crate::gpt::kontiki2_reference_gpt;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!("konctl_install_{tag}_{nanos}"));
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn fake_image(dir: &Path, bytes: &[u8]) -> (PathBuf, String) {
        let p = dir.join("rootfs.tar");
        fs::write(&p, bytes).unwrap();
        (p, sha256_hex(bytes))
    }

    fn manifest_text(image_bytes: u64, sha: &str) -> String {
        format!(
            "format_version=1\n\
             transaction_id=42\n\
             device=Kon_Tiki2\n\
             dt_compatible=onyx,kontiki2\n\
             emmc_name=DX68MB\n\
             emmc_manfid=0x15\n\
             sector_size=512\n\
             total_sectors=61071360\n\
             partition_count=48\n\
             target_partition=userdata\n\
             target_start_lba=10682368\n\
             target_sectors=50388959\n\
             target_slot=B\n\
             image_rel_path=rootfs.tar\n\
             image_sha256={sha}\n\
             image_bytes={image_bytes}\n\
             kernel_min=6.12\n\
             kernel_version=6.12.0\n\
             min_free_bytes=1000\n\
             backup_required=true\n\
             backup_manifest_name=manifest.tsv\n"
        )
    }

    fn backup_entries_ok() -> Vec<BackupEntry> {
        REQUIRED_BACKUP_FILES
            .iter()
            .map(|&(n, s)| BackupEntry {
                rel_path: n.into(),
                expected_size: s,
                expected_sha256: "0".repeat(64),
            })
            .collect()
    }

    fn valid_manifest() -> (InstallManifest, PathBuf, Vec<u8>) {
        let dir = temp_dir("valid");
        let payload = vec![b'k'; 8192];
        let (img, sha) = fake_image(&dir, &payload);
        let m = parse_install_manifest(&manifest_text(payload.len() as u64, &sha)).unwrap();
        (m, img, payload)
    }

    fn seeded_fake(capacity: u64) -> FakeBackend {
        let mut b = FakeBackend::new(capacity);
        b.atomic_write(STATE_A_FILE, &SlotState::initial_a().serialize())
            .unwrap();
        b.atomic_write(&slot_image_name(Slot::A), b"stock-slot-a")
            .unwrap();
        b
    }

    #[test]
    fn manifest_and_dry_run_plan_ok() {
        let (m, img, payload) = valid_manifest();
        let gpt = kontiki2_reference_gpt();
        let entries = backup_entries_ok();
        let plan = plan_install(
            &m,
            &PlanInput {
                gpt: &gpt,
                free_bytes: Some(payload.len() as u64 + 1000),
                backup_entries: Some(&entries),
                backup_dir: None,
                image_path: Some(&img),
            },
        )
        .unwrap();
        assert_eq!(plan.transaction_id, 42);
        assert_eq!(plan.target_partition, "userdata");
        assert_eq!(plan.start_lba, 10_682_368);
        assert_eq!(plan.sectors_needed, 16);
        let text = plan.to_text();
        assert!(text.contains("DRY-RUN ONLY"));
        assert!(text.contains("slot_b.img"));
    }

    #[test]
    fn invalid_manifest_and_wrong_device_rejected() {
        let (m, _img, _p) = valid_manifest();
        let gpt = kontiki2_reference_gpt();
        let mut wrong = m.clone();
        wrong.device = "Kon_Tiki1".into();
        assert!(matches!(
            plan_install(
                &wrong,
                &PlanInput {
                    gpt: &gpt,
                    free_bytes: None,
                    backup_entries: None,
                    backup_dir: None,
                    image_path: None
                }
            ),
            Err(KonctlError::IdentityMismatch(_))
        ));
        let mut wrong_emmc = m.clone();
        wrong_emmc.emmc_name = "OTHER".into();
        assert!(plan_install(
            &wrong_emmc,
            &PlanInput {
                gpt: &gpt,
                free_bytes: None,
                backup_entries: None,
                backup_dir: None,
                image_path: None
            }
        )
        .is_err());
        let mut wrong_target = m.clone();
        wrong_target.target_partition = "system".into();
        assert!(plan_install(
            &wrong_target,
            &PlanInput {
                gpt: &gpt,
                free_bytes: None,
                backup_entries: None,
                backup_dir: None,
                image_path: None
            }
        )
        .is_err());
        let mut wrong_geom = m.clone();
        wrong_geom.target_start_lba += 512;
        assert!(plan_install(
            &wrong_geom,
            &PlanInput {
                gpt: &gpt,
                free_bytes: None,
                backup_entries: None,
                backup_dir: None,
                image_path: None
            }
        )
        .is_err());
        let mut old_kernel = m.clone();
        old_kernel.kernel_major = 5;
        assert!(plan_install(
            &old_kernel,
            &PlanInput {
                gpt: &gpt,
                free_bytes: None,
                backup_entries: None,
                backup_dir: None,
                image_path: None
            }
        )
        .is_err());

        // Parser level: duplicate/unknown keys, bad sha, traversal, overflow numbers.
        let sha = "a".repeat(64);
        let base = manifest_text(10, &sha);
        assert!(parse_install_manifest(&format!("{base}device=Kon_Tiki2\n")).is_err());
        assert!(parse_install_manifest(&format!("{base}bogus=1\n")).is_err());
        assert!(parse_install_manifest(&manifest_text(10, "xyz")).is_err());
        assert!(parse_install_manifest(&base.replace("rootfs.tar", "../evil.tar")).is_err());
        assert!(parse_install_manifest(&base.replace("rootfs.tar", "/abs.tar")).is_err());
        assert!(parse_install_manifest(
            &base.replace("image_bytes=10", "image_bytes=99999999999999999999999")
        )
        .is_err());
        assert!(
            parse_install_manifest(&base.replace("image_bytes=10", "image_bytes=u64max")).is_err()
        );
    }

    #[test]
    fn planner_space_backup_hash_and_gpt_gates() {
        let (m, _img, payload) = valid_manifest();
        let gpt = kontiki2_reference_gpt();
        let entries = backup_entries_ok();
        let none: Option<&[BackupEntry]> = None;
        // Insufficient space: image + min_free must fit.
        assert!(plan_install(
            &m,
            &PlanInput {
                gpt: &gpt,
                free_bytes: Some(payload.len() as u64 + 999),
                backup_entries: Some(&entries),
                backup_dir: None,
                image_path: None
            }
        )
        .is_err());
        // Backup required but missing / incomplete.
        assert!(plan_install(
            &m,
            &PlanInput {
                gpt: &gpt,
                free_bytes: None,
                backup_entries: none,
                backup_dir: None,
                image_path: None
            }
        )
        .is_err());
        assert!(plan_install(
            &m,
            &PlanInput {
                gpt: &gpt,
                free_bytes: None,
                backup_entries: Some(&entries[1..]),
                backup_dir: None,
                image_path: None
            }
        )
        .is_err());
        // Corrupted source image (hash mismatch at plan time).
        let dir = temp_dir("corrupt");
        let bad = dir.join("bad.tar");
        fs::write(&bad, b"tampered").unwrap();
        assert!(plan_install(
            &m,
            &PlanInput {
                gpt: &gpt,
                free_bytes: None,
                backup_entries: Some(&entries),
                backup_dir: None,
                image_path: Some(&bad)
            }
        )
        .is_err());
        // Invalid GPT (renamed partition breaks the reference layout).
        let mut fake_gpt = kontiki2_reference_gpt();
        fake_gpt.partitions[47].name = "userdata2".into();
        assert!(plan_install(
            &m,
            &PlanInput {
                gpt: &fake_gpt,
                free_bytes: None,
                backup_entries: Some(&entries),
                backup_dir: None,
                image_path: None
            }
        )
        .is_err());
        // Arithmetic overflow in manifest byte counts.
        let mut huge = m.clone();
        huge.image_bytes = u64::MAX;
        assert!(plan_install(
            &huge,
            &PlanInput {
                gpt: &gpt,
                free_bytes: Some(u64::MAX),
                backup_entries: Some(&entries),
                backup_dir: None,
                image_path: None
            }
        )
        .is_err());
        let mut overflow_free = m.clone();
        overflow_free.min_free_bytes = u64::MAX;
        assert!(plan_install(
            &overflow_free,
            &PlanInput {
                gpt: &gpt,
                free_bytes: Some(u64::MAX),
                backup_entries: Some(&entries),
                backup_dir: None,
                image_path: None
            }
        )
        .is_err());
    }

    #[test]
    fn file_backend_full_install_confirm_and_next_update() {
        let (m, img, payload) = valid_manifest();
        let gpt = kontiki2_reference_gpt();
        let entries = backup_entries_ok();
        let dir = temp_dir("filefull");
        let mut backend = FileBackend::new(dir.join("target"), 1 << 30).unwrap();

        let report = run_install(
            &mut backend,
            &m,
            &gpt,
            &img,
            Some(&entries),
            None,
            FaultPoint::None,
        )
        .unwrap();
        assert_eq!(report.phase, TxPhase::StateStaged);
        assert_eq!(report.staged_state.active_slot, Slot::B);
        assert!(!report.staged_state.active_healthy);
        assert_eq!(backend.hash_rel("slot_b.img").unwrap(), m.image_sha256);
        assert_eq!(backend.read_rel("slot_b.img").unwrap(), payload);

        let (booted, _st) = boot_once(&mut backend).unwrap();
        assert_eq!(booted, Slot::B);
        let confirmed = confirm_boot(&mut backend).unwrap();
        assert!(confirmed.active_healthy);
        assert_eq!(confirmed.active_slot, Slot::B);

        // Next update targets A and is staged from healthy B.
        let mut m2 = m.clone();
        m2.target_slot = Slot::A;
        m2.transaction_id = 43;
        let report2 = run_install(
            &mut backend,
            &m2,
            &gpt,
            &img,
            Some(&entries),
            None,
            FaultPoint::None,
        )
        .unwrap();
        assert_eq!(report2.staged_state.active_slot, Slot::A);
        assert_eq!(report2.staged_state.fallback_slot, Slot::B);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rollback_after_failed_boots_fake_backend() {
        let (m, img, _p) = valid_manifest();
        let gpt = kontiki2_reference_gpt();
        let entries = backup_entries_ok();
        let mut backend = seeded_fake(1 << 30);
        run_install(
            &mut backend,
            &m,
            &gpt,
            &img,
            Some(&entries),
            None,
            FaultPoint::None,
        )
        .unwrap();

        // Three pending boots fail (no health-confirm), fourth falls back.
        assert_eq!(boot_once(&mut backend).unwrap().0, Slot::B);
        assert_eq!(boot_once(&mut backend).unwrap().0, Slot::B);
        assert_eq!(boot_once(&mut backend).unwrap().0, Slot::B);
        let (fourth, state) = boot_once(&mut backend).unwrap();
        assert_eq!(fourth, Slot::A);
        assert!(state.active_healthy);
        assert_eq!(state.active_slot, Slot::A);
        // Healthy fallback image was never touched.
        assert_eq!(backend.read_rel("slot_a.img").unwrap(), b"stock-slot-a");
        let rec = recover(&mut backend).unwrap();
        assert_eq!(rec.outcome, RecoveryOutcome::HealthyConfirmed);
        assert_eq!(rec.active_slot, Some(Slot::A));
    }

    #[test]
    fn power_loss_at_every_stage_keeps_bootable_state() {
        let (m, img, _p) = valid_manifest();
        let gpt = kontiki2_reference_gpt();
        let entries = backup_entries_ok();
        for fault in [
            FaultPoint::DuringImageWrite,
            FaultPoint::CorruptAfterWrite,
            FaultPoint::BeforeRename,
            FaultPoint::BeforeStateWrite,
            FaultPoint::AfterStateStaged,
        ] {
            let mut backend = seeded_fake(1 << 30);
            let result = run_install(&mut backend, &m, &gpt, &img, Some(&entries), None, fault);
            assert!(result.is_err(), "fault {fault:?} must abort the install");

            // Invariant: a valid A/B state always survives, and slot A (the
            // previously healthy image) is byte-identical.
            assert_eq!(
                backend.read_rel("slot_a.img").unwrap(),
                b"stock-slot-a",
                "{fault:?}"
            );
            let rec = recover(&mut backend).unwrap();
            assert!(
                backend.list_rel().iter().all(|n| !n.contains(".img.tmp.")),
                "{fault:?}: recovery must clean temp images, left {:?}",
                backend.list_rel()
            );
            match fault {
                FaultPoint::AfterStateStaged => {
                    assert_eq!(rec.outcome, RecoveryOutcome::PendingBoot, "{fault:?}");
                    assert_eq!(rec.pending_try_count, Some(3));
                    // Exhausting pending boots returns to healthy A.
                    for _ in 0..4 {
                        boot_once(&mut backend).unwrap();
                    }
                    let after = recover(&mut backend).unwrap();
                    assert_eq!(after.active_slot, Some(Slot::A));
                    assert_eq!(after.outcome, RecoveryOutcome::HealthyConfirmed);
                }
                _ => {
                    assert_eq!(
                        rec.outcome,
                        RecoveryOutcome::InterruptedBeforeCommit,
                        "{fault:?}"
                    );
                    assert_eq!(rec.active_slot, Some(Slot::A), "{fault:?}");
                    let (slot, state) = boot_once(&mut backend).unwrap();
                    assert_eq!(slot, Slot::A);
                    assert!(state.active_healthy);
                }
            }
        }
    }

    #[test]
    fn install_refuses_active_slot_and_pending_boot() {
        let (mut m, img, _p) = valid_manifest();
        let gpt = kontiki2_reference_gpt();
        let entries = backup_entries_ok();
        m.target_slot = Slot::A; // seeded active healthy slot
        let mut backend = seeded_fake(1 << 30);
        assert!(run_install(
            &mut backend,
            &m,
            &gpt,
            &img,
            Some(&entries),
            None,
            FaultPoint::None
        )
        .is_err());

        // Pending (unconfirmed) active slot blocks staging a new update.
        let (m2, _i2, _p2) = valid_manifest();
        let mut pending = seeded_fake(1 << 30);
        run_install(
            &mut pending,
            &m2,
            &gpt,
            &img,
            Some(&entries),
            None,
            FaultPoint::None,
        )
        .unwrap();
        let mut m3 = m2.clone();
        m3.target_slot = Slot::A;
        assert!(run_install(
            &mut pending,
            &m3,
            &gpt,
            &img,
            Some(&entries),
            None,
            FaultPoint::None
        )
        .is_err());
        assert_eq!(pending.read_rel("slot_a.img").unwrap(), b"stock-slot-a");
    }

    #[test]
    fn corrupt_newest_state_copy_falls_back_to_healthy_one() {
        let (m, img, _p) = valid_manifest();
        let gpt = kontiki2_reference_gpt();
        let entries = backup_entries_ok();
        let mut backend = seeded_fake(1 << 30);
        run_install(
            &mut backend,
            &m,
            &gpt,
            &img,
            Some(&entries),
            None,
            FaultPoint::None,
        )
        .unwrap();
        // Corrupt whichever state file holds the newest (staged) seq.
        let a = backend.read_rel(STATE_A_FILE).unwrap();
        let b = backend.read_rel(STATE_B_FILE).unwrap();
        let newest_path = if SlotState::parse(&b).map(|s| s.seq).unwrap_or(0)
            > SlotState::parse(&a).map(|s| s.seq).unwrap_or(0)
        {
            STATE_B_FILE
        } else {
            STATE_A_FILE
        };
        let mut corrupt = backend.read_rel(newest_path).unwrap();
        corrupt[3] ^= 0x55;
        backend.atomic_write(newest_path, &corrupt).unwrap();
        let rec = recover(&mut backend).unwrap();
        assert_eq!(rec.active_slot, Some(Slot::A));
        let (slot, state) = boot_once(&mut backend).unwrap();
        assert_eq!(slot, Slot::A);
        assert!(state.active_healthy);
    }

    #[test]
    fn backend_guards_path_traversal_and_block_devices() {
        let dir = temp_dir("guards");
        assert!(FileBackend::new("/dev/mmcblk0", 1 << 20).is_err());
        assert!(FileBackend::new(dir.join("mmcblk0p48"), 1 << 20).is_err());
        let mut backend = FileBackend::new(dir.join("target"), 1 << 20).unwrap();
        assert!(backend.atomic_write("../escape", b"x").is_err());
        assert!(backend.atomic_write("/abs", b"x").is_err());
        assert!(backend.atomic_write("./escape", b"x").is_err());
        assert!(backend.atomic_write("", b"x").is_err());
        assert!(backend
            .write_image("../escape.img", Path::new("x"), None)
            .is_err());
        let mut fake = FakeBackend::new(1 << 20);
        assert!(fake.atomic_write("../escape", b"x").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn file_backend_refuses_symlink_escapes() {
        use std::os::unix::fs::symlink;
        let dir = temp_dir("symlink");
        let root = dir.join("target");
        let mut backend = FileBackend::new(&root, 1 << 20).unwrap();
        let victim = dir.join("victim.txt");
        fs::write(&victim, b"victim").unwrap();
        let src = dir.join("src.img");
        fs::write(&src, b"image-bytes").unwrap();
        let outside = dir.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("keep.txt"), b"keep").unwrap();

        // Final-component symlink: write_image must not follow it.
        symlink(&victim, root.join("slot_b.img.tmp.42")).unwrap();
        assert!(backend
            .write_image("slot_b.img.tmp.42", &src, None)
            .is_err());
        assert_eq!(fs::read(&victim).unwrap(), b"victim");

        // Planted symlink at the atomic-write temp path is refused.
        symlink(&victim, root.join("journal_a.bin.tmp")).unwrap();
        assert!(backend.atomic_write("journal_a.bin", b"x").is_err());
        assert_eq!(fs::read(&victim).unwrap(), b"victim");

        // Reads/hashes must not follow a symlinked slot file.
        symlink(&victim, root.join("escape.txt")).unwrap();
        assert!(backend.read_rel("escape.txt").is_none());
        assert!(backend.hash_rel("escape.txt").is_err());

        // Intermediate symlink component: nothing escapes the root,
        // including via remove (recovery cleanup).
        symlink(&outside, root.join("linkdir")).unwrap();
        assert!(backend.write_image("linkdir/evil.img", &src, None).is_err());
        assert!(!outside.join("evil.img").exists());
        assert!(backend.atomic_write("linkdir/evil", b"x").is_err());
        assert!(backend.remove_rel("linkdir/keep.txt").is_err());
        assert_eq!(fs::read(outside.join("keep.txt")).unwrap(), b"keep");

        // Removing a final symlink itself is safe and allowed.
        backend.remove_rel("escape.txt").unwrap();
        assert!(root.join("escape.txt").symlink_metadata().is_err());
        assert_eq!(fs::read(&victim).unwrap(), b"victim");

        // Root symlink resolving into /dev is refused; a root symlink
        // to a regular directory resolves and works.
        let dev_link = dir.join("devlink");
        symlink("/dev", &dev_link).unwrap();
        assert!(FileBackend::new(&dev_link, 1 << 20).is_err());
        let real = dir.join("real");
        fs::create_dir_all(&real).unwrap();
        let real_link = dir.join("reallink");
        symlink(&real, &real_link).unwrap();
        let mut via_link = FileBackend::new(&real_link, 1 << 20).unwrap();
        via_link.atomic_write("state_a.bin", b"ok").unwrap();
        assert_eq!(fs::read(real.join("state_a.bin")).unwrap(), b"ok");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn manual_rollback_and_recover_fresh() {
        let (m, img, _p) = valid_manifest();
        let gpt = kontiki2_reference_gpt();
        let entries = backup_entries_ok();
        let mut backend = seeded_fake(1 << 30);
        run_install(
            &mut backend,
            &m,
            &gpt,
            &img,
            Some(&entries),
            None,
            FaultPoint::None,
        )
        .unwrap();
        let rolled = manual_rollback(&mut backend).unwrap();
        assert_eq!(rolled.active_slot, Slot::A);
        assert!(rolled.active_healthy);

        let mut fresh = FakeBackend::new(1 << 20);
        let rec = recover(&mut fresh).unwrap();
        assert_eq!(rec.outcome, RecoveryOutcome::Fresh);
        assert_eq!(rec.active_slot, None);
    }
}
