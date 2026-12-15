// SPDX-License-Identifier: MIT
// Copyright (c) 2026 KontikiOS contributors

use crate::device::KonctlError;
use crate::gpt::{verify_kontiki2_layout, GptTable};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwareArea {
    UserDataArea,
    Boot0,
    Boot1,
    Rpmb,
    GeneralPurpose(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteProfile {
    ReadOnly,
    BoundedRawdumpDiag,
    Phase1UserdataOnly,
    Phase2SplitSystem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteRequest {
    pub area: HardwareArea,
    pub start_lba: u64,
    pub sector_count: u64,
}

/// Partitions that must NEVER be overwritten by any installer profile.
pub const PROTECTED_PARTITIONS: &[&str] = &[
    "xbl",
    "xblbak",
    "tz",
    "rpm",
    "hyp",
    "pmic",
    "fsg",
    "recovery",
    "vendor",
    "keymaster",
    "cmnlib",
    "cmnlib64",
    "mdtpsecapp",
    "mdtp",
    "modem",
    "dsp",
    "abl",
    "dip",
    "devinfo",
    "apdp",
    "msadp",
    "dpo",
    "splash",
    "limits",
    "toolsfv",
    "logfs",
    "ddr",
    "sec",
    "bluetooth",
    "fsc",
    "ssd",
    "modemst1",
    "modemst2",
    "persist",
    "misc",
    "keystore",
    "devcfg",
    "frp",
    "logdump",
    "sti",
    "storsec",
    "vbmeta",
    "onyxconfig",
];

pub fn check_write_allowlist(
    profile: WriteProfile,
    req: WriteRequest,
    gpt: &GptTable,
) -> Result<String, KonctlError> {
    if req.area != HardwareArea::UserDataArea {
        return Err(KonctlError::AllowlistDenied(format!(
            "hardware area {:?} is unconditionally protected (only UserDataArea allowed)",
            req.area
        )));
    }
    if profile == WriteProfile::ReadOnly {
        return Err(KonctlError::AllowlistDenied(
            "active profile is ReadOnly; all writes denied".into(),
        ));
    }
    // Reject tampered or renamed GPT layouts before checking any LBA spans.
    verify_kontiki2_layout(gpt)?;
    if req.sector_count == 0 {
        return Err(KonctlError::AllowlistDenied(
            "zero-sector write request rejected".into(),
        ));
    }
    let end_exclusive = req
        .start_lba
        .checked_add(req.sector_count)
        .ok_or_else(|| KonctlError::AllowlistDenied("LBA arithmetic overflow".into()))?;
    let end_lba = end_exclusive - 1;

    if end_lba >= gpt.total_sectors {
        return Err(KonctlError::AllowlistDenied(format!(
            "write end LBA {} exceeds disk capacity {}",
            end_lba, gpt.total_sectors
        )));
    }

    // Primary GPT (0..first_usable_lba-1) & Backup GPT (last_usable_lba+1..total_sectors-1)
    if req.start_lba < gpt.first_usable_lba {
        return Err(KonctlError::AllowlistDenied(format!(
            "write {}..={} overlaps Primary GPT / pre-usable area (< {})",
            req.start_lba, end_lba, gpt.first_usable_lba
        )));
    }
    if end_lba > gpt.last_usable_lba {
        return Err(KonctlError::AllowlistDenied(format!(
            "write {}..={} overlaps Backup GPT (> {})",
            req.start_lba, end_lba, gpt.last_usable_lba
        )));
    }

    // Explicitly reject any overlap with any protected partition regardless of profile.
    for part in &gpt.partitions {
        if PROTECTED_PARTITIONS.contains(&part.name.as_str())
            && req.start_lba <= part.end_lba
            && end_lba >= part.start_lba
        {
            return Err(KonctlError::AllowlistDenied(format!(
                "write {}..={} overlaps protected partition '{}' ({}..={})",
                req.start_lba, end_lba, part.name, part.start_lba, part.end_lba
            )));
        }
    }

    let allowed_names: &[&str] = match profile {
        WriteProfile::ReadOnly => unreachable!(),
        WriteProfile::BoundedRawdumpDiag => &["rawdump"],
        WriteProfile::Phase1UserdataOnly => &["userdata", "boot"],
        WriteProfile::Phase2SplitSystem => &["system", "userdata", "boot"],
    };

    // Bounded diagnostic profile locks strictly to the verified 4 KiB window in rawdump.
    if profile == WriteProfile::BoundedRawdumpDiag
        && (req.start_lba != 10_354_688 || req.sector_count != 8)
    {
        return Err(KonctlError::AllowlistDenied(format!(
            "BoundedRawdumpDiag locked strictly to LBA 10354688..=10354695 (8 sectors), got {}..={}",
            req.start_lba, end_lba
        )));
    }

    // Entire span must reside strictly within a single allowlisted partition (no cross-gap or cross-partition writes).
    for name in allowed_names {
        if let Some(p) = gpt.find(name) {
            if req.start_lba >= p.start_lba && end_lba <= p.end_lba {
                return Ok(p.name.clone());
            }
        }
    }

    Err(KonctlError::AllowlistDenied(format!(
        "write {}..={} does not lie strictly inside any allowlisted partition for {:?}",
        req.start_lba, end_lba, profile
    )))
}
