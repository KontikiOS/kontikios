// SPDX-License-Identifier: MIT
// Copyright (c) 2026 KontikiOS contributors

use crate::device::KonctlError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RamPreflightState {
    pub booted_from_ram: bool,
    pub cmdline: String,
    pub root_fstype: String,
    pub ro_guard_active: bool,
    pub mmcblk0_ro: bool,
    pub gpt_verified: bool,
    pub stock_android_return_verified: bool,
}

pub fn verify_ram_preflight(state: &RamPreflightState) -> Result<(), KonctlError> {
    if !state.booted_from_ram {
        return Err(KonctlError::PreflightFailed(
            "device is not running from RAM-only fastboot boot".into(),
        ));
    }
    if state.root_fstype != "rootfs" && state.root_fstype != "tmpfs" {
        return Err(KonctlError::PreflightFailed(format!(
            "expected RAM root filesystem (rootfs/tmpfs), got '{}'",
            state.root_fstype
        )));
    }
    if state.cmdline.contains("root=/dev/mmcblk") {
        return Err(KonctlError::PreflightFailed(
            "kernel cmdline specifies eMMC root= during RAM-only preflight".into(),
        ));
    }
    if !state.ro_guard_active || !state.mmcblk0_ro {
        return Err(KonctlError::PreflightFailed(
            "eMMC read-only guard (mmc_core.ro_guard & mmcblk0/ro) is not active".into(),
        ));
    }
    if !state.gpt_verified {
        return Err(KonctlError::PreflightFailed(
            "live GPT layout has not passed verification".into(),
        ));
    }
    if !state.stock_android_return_verified {
        return Err(KonctlError::PreflightFailed(
            "clean return to stock Android has not been verified for this build".into(),
        ));
    }
    Ok(())
}
