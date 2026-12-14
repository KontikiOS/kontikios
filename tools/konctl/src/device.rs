// SPDX-License-Identifier: MIT
// Copyright (c) 2026 KontikiOS contributors

use std::fmt;

pub const KONTIKI2_SECTOR_SIZE: u64 = 512;
pub const KONTIKI2_TOTAL_SECTORS: u64 = 61_071_360;
pub const KONTIKI2_BOOT_HW_PART_BYTES: u64 = 4_194_304;
pub const KONTIKI2_MSM_ID: u32 = 0x159;
pub const KONTIKI2_BOARD_ID: (u32, u32) = (8, 0);
pub const KONTIKI2_EMMC_MANFID: u32 = 0x15;
pub const KONTIKI2_EMMC_NAME: &str = "DX68MB";
pub const MIN_SAFE_BATTERY_PCT: u8 = 30;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KonctlError {
    IdentityMismatch(String),
    CompatibilityBlocked(String),
    GptInvalid(String),
    AllowlistDenied(String),
    BackupInvalid(String),
    ImageInvalid(String),
    PreflightFailed(String),
    InstallInvalid(String),
    StateError(String),
    Io(String),
}

impl fmt::Display for KonctlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IdentityMismatch(m) => write!(f, "device identity mismatch: {m}"),
            Self::CompatibilityBlocked(m) => write!(f, "hardware compatibility blocked: {m}"),
            Self::GptInvalid(m) => write!(f, "invalid GPT: {m}"),
            Self::AllowlistDenied(m) => write!(f, "write allowlist denied: {m}"),
            Self::BackupInvalid(m) => write!(f, "backup verification failed: {m}"),
            Self::ImageInvalid(m) => write!(f, "image verification failed: {m}"),
            Self::PreflightFailed(m) => write!(f, "RAM-only preflight failed: {m}"),
            Self::InstallInvalid(m) => write!(f, "install plan/execution invalid: {m}"),
            Self::StateError(m) => write!(f, "slot state error: {m}"),
            Self::Io(m) => write!(f, "I/O error: {m}"),
        }
    }
}

impl std::error::Error for KonctlError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceIdentity {
    pub dt_compatibles: Vec<String>,
    pub msm_id: u32,
    pub board_id: (u32, u32),
    pub emmc_manfid: u32,
    pub emmc_name: String,
    pub emmc_sectors: u64,
    pub boot0_bytes: u64,
    pub boot1_bytes: u64,
    pub adb_product_device: Option<String>,
    pub fastboot_unlocked: Option<bool>,
    pub fastboot_product: Option<String>,
}

impl DeviceIdentity {
    pub fn verified_kontiki2() -> Self {
        Self {
            dt_compatibles: vec!["onyx,kontiki2".into(), "qcom,sdm636".into()],
            msm_id: KONTIKI2_MSM_ID,
            board_id: KONTIKI2_BOARD_ID,
            emmc_manfid: KONTIKI2_EMMC_MANFID,
            emmc_name: KONTIKI2_EMMC_NAME.into(),
            emmc_sectors: KONTIKI2_TOTAL_SECTORS,
            boot0_bytes: KONTIKI2_BOOT_HW_PART_BYTES,
            boot1_bytes: KONTIKI2_BOOT_HW_PART_BYTES,
            adb_product_device: Some("Kon_Tiki2".into()),
            fastboot_unlocked: Some(true),
            fastboot_product: Some("sdm660".into()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerStatus {
    pub battery_percent: Option<u8>,
    pub usb_power_present: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatibilityInput {
    pub kernel_major: u32,
    pub kernel_minor: u32,
    pub power: PowerStatus,
    pub require_unlocked_fastboot: bool,
}

pub fn verify_device_identity(id: &DeviceIdentity) -> Result<(), KonctlError> {
    if !id.dt_compatibles.iter().any(|c| c == "onyx,kontiki2") {
        return Err(KonctlError::IdentityMismatch(
            "missing DT compatible 'onyx,kontiki2'".into(),
        ));
    }
    if !id.dt_compatibles.iter().any(|c| c == "qcom,sdm636") {
        return Err(KonctlError::IdentityMismatch(
            "missing DT compatible 'qcom,sdm636'".into(),
        ));
    }
    if id.msm_id != KONTIKI2_MSM_ID {
        return Err(KonctlError::IdentityMismatch(format!(
            "expected msm-id 0x{:x}, got 0x{:x}",
            KONTIKI2_MSM_ID, id.msm_id
        )));
    }
    if id.board_id != KONTIKI2_BOARD_ID {
        return Err(KonctlError::IdentityMismatch(format!(
            "expected board-id {:?}, got {:?}",
            KONTIKI2_BOARD_ID, id.board_id
        )));
    }
    if id.emmc_manfid != KONTIKI2_EMMC_MANFID {
        return Err(KonctlError::IdentityMismatch(format!(
            "expected Samsung manfid 0x{:02x}, got 0x{:02x}",
            KONTIKI2_EMMC_MANFID, id.emmc_manfid
        )));
    }
    if id.emmc_name != KONTIKI2_EMMC_NAME {
        return Err(KonctlError::IdentityMismatch(format!(
            "expected eMMC {}, got {}",
            KONTIKI2_EMMC_NAME, id.emmc_name
        )));
    }
    if id.emmc_sectors != KONTIKI2_TOTAL_SECTORS {
        return Err(KonctlError::IdentityMismatch(format!(
            "expected {} sectors, got {}",
            KONTIKI2_TOTAL_SECTORS, id.emmc_sectors
        )));
    }
    if id.boot0_bytes != KONTIKI2_BOOT_HW_PART_BYTES
        || id.boot1_bytes != KONTIKI2_BOOT_HW_PART_BYTES
    {
        return Err(KonctlError::IdentityMismatch(
            "unexpected boot0/boot1 hardware partition size".into(),
        ));
    }
    if let Some(dev) = &id.adb_product_device {
        if dev != "Kon_Tiki2" {
            return Err(KonctlError::IdentityMismatch(format!(
                "expected ro.product.device 'Kon_Tiki2', got '{dev}'"
            )));
        }
    }
    if let Some(prod) = &id.fastboot_product {
        if prod != "sdm660" {
            return Err(KonctlError::IdentityMismatch(format!(
                "expected fastboot product 'sdm660', got '{prod}'"
            )));
        }
    }
    Ok(())
}

pub fn verify_hardware_compatibility(
    id: &DeviceIdentity,
    env: &CompatibilityInput,
) -> Result<(), KonctlError> {
    verify_device_identity(id)?;
    if (env.kernel_major, env.kernel_minor) < (6, 12) {
        return Err(KonctlError::CompatibilityBlocked(format!(
            "requires mainline kernel >= 6.12, got {}.{}",
            env.kernel_major, env.kernel_minor
        )));
    }
    if env.require_unlocked_fastboot && id.fastboot_unlocked != Some(true) {
        return Err(KonctlError::CompatibilityBlocked(
            "unlocked bootloader state not confirmed".into(),
        ));
    }
    match env.power.battery_percent {
        Some(pct) if pct >= MIN_SAFE_BATTERY_PCT => {}
        Some(pct) => {
            return Err(KonctlError::CompatibilityBlocked(format!(
                "battery {}% below minimum safe threshold {}%",
                pct, MIN_SAFE_BATTERY_PCT
            )));
        }
        None if env.power.usb_power_present => {}
        None => {
            return Err(KonctlError::CompatibilityBlocked(
                "battery state unknown and USB power not confirmed".into(),
            ));
        }
    }
    Ok(())
}
