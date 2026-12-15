// SPDX-License-Identifier: MIT
// Copyright (c) 2026 KontikiOS contributors

use crate::device::{KonctlError, KONTIKI2_SECTOR_SIZE, KONTIKI2_TOTAL_SECTORS};
use crate::digest::crc32_ieee;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptPartition {
    pub index: usize,
    pub name: String,
    pub start_lba: u64,
    pub end_lba: u64,
    pub attributes: u64,
}

impl GptPartition {
    pub fn sectors(&self) -> u64 {
        self.end_lba - self.start_lba + 1
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptTable {
    pub total_sectors: u64,
    pub first_usable_lba: u64,
    pub last_usable_lba: u64,
    pub backup_lba: u64,
    pub partitions: Vec<GptPartition>,
}

impl GptTable {
    pub fn find(&self, name: &str) -> Option<&GptPartition> {
        self.partitions.iter().find(|p| p.name == name)
    }

    pub fn backup_gpt_start_lba(&self) -> u64 {
        self.last_usable_lba + 1
    }
}

pub fn parse_gpt(
    primary_bytes: &[u8],
    backup_bytes: Option<&[u8]>,
    total_sectors: u64,
) -> Result<GptTable, KonctlError> {
    if total_sectors < 68 {
        return Err(KonctlError::GptInvalid(format!(
            "total_sectors {total_sectors} too small for GPT (< 68)"
        )));
    }
    let min_primary = 34 * KONTIKI2_SECTOR_SIZE as usize;
    if primary_bytes.len() < min_primary {
        return Err(KonctlError::GptInvalid(format!(
            "primary GPT buffer too short: {} < {}",
            primary_bytes.len(),
            min_primary
        )));
    }

    // Protective MBR signature at 510..512
    if primary_bytes[510] != 0x55 || primary_bytes[511] != 0xaa {
        return Err(KonctlError::GptInvalid(
            "missing PMBR 0x55AA signature".into(),
        ));
    }
    if primary_bytes[450] != 0xee {
        return Err(KonctlError::GptInvalid(format!(
            "PMBR partition type expected 0xEE, got 0x{:02x}",
            primary_bytes[450]
        )));
    }

    let hdr = &primary_bytes[512..1024];
    if &hdr[0..8] != b"EFI PART" {
        return Err(KonctlError::GptInvalid(
            "missing 'EFI PART' signature".into(),
        ));
    }
    let header_size = u32::from_le_bytes(hdr[12..16].try_into().unwrap()) as usize;
    if !(92..=512).contains(&header_size) {
        return Err(KonctlError::GptInvalid(format!(
            "invalid GPT header size {header_size}"
        )));
    }
    let expected_hdr_crc = u32::from_le_bytes(hdr[16..20].try_into().unwrap());
    let mut hdr_copy = hdr[..header_size].to_vec();
    hdr_copy[16..20].fill(0);
    let actual_hdr_crc = crc32_ieee(&hdr_copy);
    if actual_hdr_crc != expected_hdr_crc {
        return Err(KonctlError::GptInvalid(format!(
            "primary GPT header CRC32 mismatch: expected 0x{expected_hdr_crc:08x}, got 0x{actual_hdr_crc:08x}"
        )));
    }

    let current_lba = u64::from_le_bytes(hdr[24..32].try_into().unwrap());
    let backup_lba = u64::from_le_bytes(hdr[32..40].try_into().unwrap());
    let first_usable_lba = u64::from_le_bytes(hdr[40..48].try_into().unwrap());
    let last_usable_lba = u64::from_le_bytes(hdr[48..56].try_into().unwrap());
    let ent_lba = u64::from_le_bytes(hdr[72..80].try_into().unwrap());
    let num_entries = u32::from_le_bytes(hdr[80..84].try_into().unwrap()) as usize;
    let entry_size = u32::from_le_bytes(hdr[84..88].try_into().unwrap()) as usize;
    let expected_ent_crc = u32::from_le_bytes(hdr[88..92].try_into().unwrap());

    if current_lba != 1
        || ent_lba != 2
        || num_entries == 0
        || !(128..=4096).contains(&entry_size)
        || !entry_size.is_multiple_of(128)
    {
        return Err(KonctlError::GptInvalid(
            "unexpected primary GPT header LBA, count, or entry size".into(),
        ));
    }
    if backup_lba != total_sectors - 1 {
        return Err(KonctlError::GptInvalid(format!(
            "backup_lba {} != total_sectors - 1 ({})",
            backup_lba,
            total_sectors - 1
        )));
    }
    if first_usable_lba < 34 || last_usable_lba >= backup_lba || first_usable_lba > last_usable_lba
    {
        return Err(KonctlError::GptInvalid("invalid usable LBA bounds".into()));
    }

    let ent_offset = (ent_lba as usize) * 512;
    let ent_bytes_len = num_entries
        .checked_mul(entry_size)
        .ok_or_else(|| KonctlError::GptInvalid("entry table overflow".into()))?;
    let ent_end = ent_offset
        .checked_add(ent_bytes_len)
        .ok_or_else(|| KonctlError::GptInvalid("entry offset overflow".into()))?;
    if ent_end > primary_bytes.len() {
        return Err(KonctlError::GptInvalid(
            "primary GPT buffer truncated inside partition array".into(),
        ));
    }
    let ent_slice = &primary_bytes[ent_offset..ent_offset + ent_bytes_len];
    let actual_ent_crc = crc32_ieee(ent_slice);
    if actual_ent_crc != expected_ent_crc {
        return Err(KonctlError::GptInvalid(format!(
            "primary GPT entries CRC32 mismatch: expected 0x{expected_ent_crc:08x}, got 0x{actual_ent_crc:08x}"
        )));
    }

    let mut partitions = Vec::new();
    for idx in 0..num_entries {
        let e = &ent_slice[idx * entry_size..(idx + 1) * entry_size];
        if e[0..16].iter().all(|&b| b == 0) {
            continue;
        }
        let start_lba = u64::from_le_bytes(e[32..40].try_into().unwrap());
        let end_lba = u64::from_le_bytes(e[40..48].try_into().unwrap());
        let attributes = u64::from_le_bytes(e[48..56].try_into().unwrap());
        if start_lba < first_usable_lba || end_lba > last_usable_lba || start_lba > end_lba {
            return Err(KonctlError::GptInvalid(format!(
                "partition {} has out-of-bounds LBA {}..{}",
                idx + 1,
                start_lba,
                end_lba
            )));
        }
        let mut u16_units = Vec::with_capacity(36);
        for pair in e[56..128].chunks(2) {
            let v = u16::from_le_bytes([pair[0], pair[1]]);
            if v == 0 {
                break;
            }
            u16_units.push(v);
        }
        let name = String::from_utf16(&u16_units)
            .map_err(|_| KonctlError::GptInvalid(format!("invalid UTF-16 name at index {idx}")))?;

        for prev in &partitions {
            let p: &GptPartition = prev;
            if start_lba <= p.end_lba && end_lba >= p.start_lba {
                return Err(KonctlError::GptInvalid(format!(
                    "partition '{name}' overlaps '{}'",
                    p.name
                )));
            }
        }
        partitions.push(GptPartition {
            index: idx + 1,
            name,
            start_lba,
            end_lba,
            attributes,
        });
    }

    if let Some(bak) = backup_bytes {
        let min_bak = 33 * 512;
        if bak.len() < min_bak {
            return Err(KonctlError::GptInvalid(
                "backup GPT buffer too short".into(),
            ));
        }
        let bak_hdr_off = bak.len() - 512;
        let bhdr = &bak[bak_hdr_off..bak_hdr_off + 512];
        if &bhdr[0..8] != b"EFI PART" {
            return Err(KonctlError::GptInvalid(
                "backup GPT missing signature".into(),
            ));
        }
        let bh_sz = u32::from_le_bytes(bhdr[12..16].try_into().unwrap()) as usize;
        if !(92..=512).contains(&bh_sz) {
            return Err(KonctlError::GptInvalid(
                "invalid backup GPT header size".into(),
            ));
        }
        let exp_bh_crc = u32::from_le_bytes(bhdr[16..20].try_into().unwrap());
        let mut bh_copy = bhdr[..bh_sz].to_vec();
        bh_copy[16..20].fill(0);
        if crc32_ieee(&bh_copy) != exp_bh_crc {
            return Err(KonctlError::GptInvalid(
                "backup GPT header CRC mismatch".into(),
            ));
        }
        let b_ent_lba = u64::from_le_bytes(bhdr[72..80].try_into().unwrap());
        let b_cur_lba = u64::from_le_bytes(bhdr[24..32].try_into().unwrap());
        let b_bak_lba = u64::from_le_bytes(bhdr[32..40].try_into().unwrap());
        let b_fu = u64::from_le_bytes(bhdr[40..48].try_into().unwrap());
        let b_lu = u64::from_le_bytes(bhdr[48..56].try_into().unwrap());
        let b_nent = u32::from_le_bytes(bhdr[80..84].try_into().unwrap()) as usize;
        let b_esz = u32::from_le_bytes(bhdr[84..88].try_into().unwrap()) as usize;
        let min_bak_ent_lba = last_usable_lba
            .checked_add(1)
            .ok_or_else(|| KonctlError::GptInvalid("last_usable_lba overflow".into()))?;
        if b_cur_lba != backup_lba
            || b_bak_lba != 1
            || b_fu != first_usable_lba
            || b_lu != last_usable_lba
            || b_nent != num_entries
            || b_esz != entry_size
            || b_ent_lba < min_bak_ent_lba
        {
            return Err(KonctlError::GptInvalid(
                "backup GPT header fields do not match primary GPT".into(),
            ));
        }
        let b_ent_crc = u32::from_le_bytes(bhdr[88..92].try_into().unwrap());
        if b_ent_crc != expected_ent_crc {
            return Err(KonctlError::GptInvalid(
                "backup GPT entry CRC differs from primary GPT".into(),
            ));
        }
        let b_rel_sects = b_ent_lba - min_bak_ent_lba;
        let b_start_u64 = b_rel_sects
            .checked_mul(512)
            .ok_or_else(|| KonctlError::GptInvalid("backup entry byte offset overflow".into()))?;
        let b_start_off = usize::try_from(b_start_u64)
            .map_err(|_| KonctlError::GptInvalid("backup entry offset exceeds usize".into()))?;
        let b_end_off = b_start_off
            .checked_add(ent_bytes_len)
            .ok_or_else(|| KonctlError::GptInvalid("backup entry end overflow".into()))?;
        if b_end_off > bak_hdr_off {
            return Err(KonctlError::GptInvalid(
                "backup GPT entries truncated".into(),
            ));
        }
        let b_ent_slice = &bak[b_start_off..b_start_off + ent_bytes_len];
        if b_ent_slice != ent_slice {
            return Err(KonctlError::GptInvalid(
                "backup GPT entries do not match primary GPT entries".into(),
            ));
        }
    }

    Ok(GptTable {
        total_sectors,
        first_usable_lba,
        last_usable_lba,
        backup_lba,
        partitions,
    })
}

pub const KONTIKI2_EXPECTED_PARTITIONS: &[(&str, u64, u64)] = &[
    ("xbl", 131_072, 7_168),
    ("xblbak", 138_240, 7_168),
    ("tz", 145_408, 8_192),
    ("rpm", 153_600, 1_024),
    ("hyp", 154_624, 1_024),
    ("pmic", 155_648, 1_024),
    ("fsg", 156_672, 4_096),
    ("boot", 262_144, 131_072),
    ("recovery", 393_216, 131_072),
    ("system", 524_288, 6_291_456),
    ("vendor", 6_815_744, 1_638_400),
    ("cache", 8_519_680, 524_288),
    ("keymaster", 9_043_968, 2_048),
    ("cmnlib", 9_046_016, 2_048),
    ("cmnlib64", 9_048_064, 2_048),
    ("mdtpsecapp", 9_050_112, 8_192),
    ("mdtp", 9_058_304, 65_536),
    ("modem", 9_123_840, 225_280),
    ("dsp", 9_349_120, 32_768),
    ("abl", 9_381_888, 2_048),
    ("dip", 9_383_936, 2_048),
    ("devinfo", 9_385_984, 8),
    ("apdp", 9_385_992, 512),
    ("msadp", 9_386_504, 512),
    ("dpo", 9_387_016, 2),
    ("splash", 9_387_024, 66_848),
    ("limits", 9_453_872, 8),
    ("toolsfv", 9_453_880, 2_048),
    ("logfs", 9_568_256, 16_384),
    ("ddr", 9_699_328, 2_048),
    ("sec", 9_701_376, 32),
    ("bluetooth", 9_701_408, 2_048),
    ("fsc", 9_830_400, 2),
    ("ssd", 9_830_408, 16),
    ("modemst1", 9_830_424, 4_096),
    ("modemst2", 9_834_520, 4_096),
    ("persist", 9_838_616, 65_536),
    ("misc", 9_904_152, 2_048),
    ("keystore", 9_906_200, 1_024),
    ("devcfg", 9_907_224, 2_048),
    ("frp", 9_909_272, 1_024),
    ("logdump", 9_910_296, 131_072),
    ("sti", 10_041_368, 4_096),
    ("storsec", 10_092_544, 256),
    ("rawdump", 10_223_616, 262_144),
    ("vbmeta", 10_485_760, 128),
    ("onyxconfig", 10_616_832, 65_536),
    ("userdata", 10_682_368, 50_388_959),
];

pub fn kontiki2_reference_gpt() -> GptTable {
    let partitions = KONTIKI2_EXPECTED_PARTITIONS
        .iter()
        .enumerate()
        .map(|(i, &(name, start, count))| GptPartition {
            index: i + 1,
            name: name.into(),
            start_lba: start,
            end_lba: start + count - 1,
            attributes: 0,
        })
        .collect();
    GptTable {
        total_sectors: KONTIKI2_TOTAL_SECTORS,
        first_usable_lba: 34,
        last_usable_lba: KONTIKI2_TOTAL_SECTORS - 34,
        backup_lba: KONTIKI2_TOTAL_SECTORS - 1,
        partitions,
    }
}

pub fn verify_kontiki2_layout(gpt: &GptTable) -> Result<(), KonctlError> {
    if gpt.total_sectors != KONTIKI2_TOTAL_SECTORS {
        return Err(KonctlError::GptInvalid(format!(
            "unexpected total sectors {}, expected {}",
            gpt.total_sectors, KONTIKI2_TOTAL_SECTORS
        )));
    }
    if gpt.partitions.len() != KONTIKI2_EXPECTED_PARTITIONS.len() {
        return Err(KonctlError::GptInvalid(format!(
            "expected {} partitions, got {}",
            KONTIKI2_EXPECTED_PARTITIONS.len(),
            gpt.partitions.len()
        )));
    }
    for &(name, start, count) in KONTIKI2_EXPECTED_PARTITIONS {
        let p = gpt
            .find(name)
            .ok_or_else(|| KonctlError::GptInvalid(format!("missing partition '{name}'")))?;
        if p.start_lba != start || p.sectors() != count {
            return Err(KonctlError::GptInvalid(format!(
                "partition '{name}' mismatch: got {}..{} ({} sectors), expected {} ({} sectors)",
                p.start_lba,
                p.end_lba,
                p.sectors(),
                start,
                count
            )));
        }
    }
    Ok(())
}

pub fn build_synthetic_gpt(gpt: &GptTable) -> (Vec<u8>, Vec<u8>) {
    let num_entries = 48usize;
    let entry_size = 128usize;
    let mut entries = vec![0u8; num_entries * entry_size];
    for (idx, p) in gpt.partitions.iter().enumerate() {
        let off = idx * entry_size;
        // Linux filesystem type GUID (non-zero placeholder)
        entries[off..off + 16].copy_from_slice(&[
            0xaf, 0x3d, 0xc6, 0x0f, 0x83, 0x84, 0x72, 0x47, 0x8e, 0x79, 0x3d, 0x69, 0xd8, 0x47,
            0x7d, 0xe4,
        ]);
        entries[off + 16] = (idx + 1) as u8;
        entries[off + 32..off + 40].copy_from_slice(&p.start_lba.to_le_bytes());
        entries[off + 40..off + 48].copy_from_slice(&p.end_lba.to_le_bytes());
        entries[off + 48..off + 56].copy_from_slice(&p.attributes.to_le_bytes());
        for (i, u) in p.name.encode_utf16().take(36).enumerate() {
            entries[off + 56 + i * 2..off + 58 + i * 2].copy_from_slice(&u.to_le_bytes());
        }
    }
    let ent_crc = crc32_ieee(&entries);

    let mut primary = vec![0u8; 34 * 512];
    primary[450] = 0xee;
    primary[510] = 0x55;
    primary[511] = 0xaa;

    let build_hdr = |cur: u64, bak: u64, ent_lba: u64| -> Vec<u8> {
        let mut h = vec![0u8; 92];
        h[0..8].copy_from_slice(b"EFI PART");
        h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        h[12..16].copy_from_slice(&92u32.to_le_bytes());
        h[24..32].copy_from_slice(&cur.to_le_bytes());
        h[32..40].copy_from_slice(&bak.to_le_bytes());
        h[40..48].copy_from_slice(&gpt.first_usable_lba.to_le_bytes());
        h[48..56].copy_from_slice(&gpt.last_usable_lba.to_le_bytes());
        h[72..80].copy_from_slice(&ent_lba.to_le_bytes());
        h[80..84].copy_from_slice(&(num_entries as u32).to_le_bytes());
        h[84..88].copy_from_slice(&(entry_size as u32).to_le_bytes());
        h[88..92].copy_from_slice(&ent_crc.to_le_bytes());
        let crc = crc32_ieee(&h);
        h[16..20].copy_from_slice(&crc.to_le_bytes());
        h
    };

    let p_hdr = build_hdr(1, gpt.backup_lba, 2);
    primary[512..512 + 92].copy_from_slice(&p_hdr);
    primary[1024..1024 + entries.len()].copy_from_slice(&entries);

    let mut backup_clean = vec![0u8; 33 * 512];
    backup_clean[0..entries.len()].copy_from_slice(&entries);
    let b_hdr = build_hdr(gpt.backup_lba, 1, gpt.last_usable_lba + 1);
    backup_clean[32 * 512..32 * 512 + 92].copy_from_slice(&b_hdr);

    (primary, backup_clean)
}
