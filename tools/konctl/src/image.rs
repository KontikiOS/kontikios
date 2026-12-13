// SPDX-License-Identifier: MIT
// Copyright (c) 2026 KontikiOS contributors

use std::fs::File;
use std::path::Path;

use crate::device::KonctlError;
use crate::digest::sha256_reader;

pub const BOOT_PARTITION_MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageKind {
    RootfsSlot,
    Stage1Boot,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageSpec {
    pub target_device: String,
    pub kind: ImageKind,
    pub expected_sha256: String,
    pub max_target_bytes: u64,
}

pub fn verify_image_file(path: &Path, spec: &ImageSpec) -> Result<u64, KonctlError> {
    if spec.target_device != "Kon_Tiki2" {
        return Err(KonctlError::ImageInvalid(format!(
            "image target device '{}' != 'Kon_Tiki2'",
            spec.target_device
        )));
    }
    if spec.expected_sha256.len() != 64
        || !spec
            .expected_sha256
            .chars()
            .all(|c| c.is_ascii_hexdigit())
    {
        return Err(KonctlError::ImageInvalid("invalid expected SHA-256".into()));
    }
    let meta = std::fs::metadata(path)
        .map_err(|e| KonctlError::ImageInvalid(format!("cannot stat '{}': {e}", path.display())))?;
    let size = meta.len();
    if size == 0 {
        return Err(KonctlError::ImageInvalid("image file is empty".into()));
    }
    let hard_cap = match spec.kind {
        ImageKind::Stage1Boot => spec.max_target_bytes.min(BOOT_PARTITION_MAX_BYTES),
        ImageKind::RootfsSlot => spec.max_target_bytes,
    };
    if size > hard_cap {
        return Err(KonctlError::ImageInvalid(format!(
            "image size {size} B exceeds target quota {hard_cap} B"
        )));
    }

    let mut file = File::open(path)
        .map_err(|e| KonctlError::ImageInvalid(format!("cannot open '{}': {e}", path.display())))?;
    if spec.kind == ImageKind::Stage1Boot {
        use std::io::{Read, Seek, SeekFrom};
        let mut magic = [0u8; 8];
        file.read_exact(&mut magic)
            .map_err(|e| KonctlError::ImageInvalid(format!("cannot read Android boot magic: {e}")))?;
        if &magic != b"ANDROID!" {
            return Err(KonctlError::ImageInvalid(
                "Stage1Boot image missing 'ANDROID!' header magic".into(),
            ));
        }
        file.seek(SeekFrom::Start(0))
            .map_err(|e| KonctlError::Io(format!("seeking '{}': {e}", path.display())))?;
    }

    let actual = sha256_reader(file)
        .map_err(|e| KonctlError::Io(format!("hashing '{}': {e}", path.display())))?;
    if actual != spec.expected_sha256.to_ascii_lowercase() {
        return Err(KonctlError::ImageInvalid(format!(
            "SHA-256 mismatch: expected {}, got {}",
            spec.expected_sha256, actual
        )));
    }
    Ok(size)
}
