// SPDX-License-Identifier: MIT
// Copyright (c) 2026 KontikiOS contributors

use crate::device::KonctlError;
use crate::digest::crc32_ieee;

pub const DEFAULT_TRY_COUNT: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    A,
    B,
}

impl Slot {
    pub fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotState {
    pub seq: u64,
    pub active_slot: Slot,
    pub fallback_slot: Slot,
    pub try_count: u8,
    pub active_healthy: bool,
}

impl SlotState {
    pub fn initial_a() -> Self {
        Self {
            seq: 1,
            active_slot: Slot::A,
            fallback_slot: Slot::A,
            try_count: 0,
            active_healthy: true,
        }
    }

    pub fn serialize(&self) -> Vec<u8> {
        let payload = format!(
            "seq={}\nactive={}\nfallback={}\ntry_count={}\nhealthy={}\n",
            self.seq,
            self.active_slot.as_str(),
            self.fallback_slot.as_str(),
            self.try_count,
            if self.active_healthy { 1 } else { 0 }
        );
        let crc = crc32_ieee(payload.as_bytes());
        format!("{payload}crc32={crc:08x}\n").into_bytes()
    }

    pub fn parse(raw: &[u8]) -> Result<Self, KonctlError> {
        let text = std::str::from_utf8(raw)
            .map_err(|_| KonctlError::StateError("slot state is not valid UTF-8".into()))?;
        let mut seq = None;
        let mut active = None;
        let mut fallback = None;
        let mut try_count = None;
        let mut healthy = None;
        let mut crc_hex = None;
        let mut payload_lines = String::new();

        for line in text.lines() {
            if crc_hex.is_some() {
                return Err(KonctlError::StateError(
                    "unexpected trailing data after crc32".into(),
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
                    return Err(KonctlError::StateError("duplicate seq".into()));
                }
                seq = v.parse::<u64>().ok();
            } else if let Some(v) = line.strip_prefix("active=") {
                if active.is_some() {
                    return Err(KonctlError::StateError("duplicate active".into()));
                }
                active = match v {
                    "A" => Some(Slot::A),
                    "B" => Some(Slot::B),
                    _ => None,
                };
            } else if let Some(v) = line.strip_prefix("fallback=") {
                if fallback.is_some() {
                    return Err(KonctlError::StateError("duplicate fallback".into()));
                }
                fallback = match v {
                    "A" => Some(Slot::A),
                    "B" => Some(Slot::B),
                    _ => None,
                };
            } else if let Some(v) = line.strip_prefix("try_count=") {
                if try_count.is_some() {
                    return Err(KonctlError::StateError("duplicate try_count".into()));
                }
                try_count = v.parse::<u8>().ok().filter(|&n| n <= DEFAULT_TRY_COUNT);
            } else if let Some(v) = line.strip_prefix("healthy=") {
                if healthy.is_some() {
                    return Err(KonctlError::StateError("duplicate healthy".into()));
                }
                healthy = match v {
                    "1" => Some(true),
                    "0" => Some(false),
                    _ => None,
                };
            } else {
                return Err(KonctlError::StateError(format!(
                    "unexpected slot state line '{line}'"
                )));
            }
        }

        let expected_crc = crc_hex
            .and_then(|s| u32::from_str_radix(&s, 16).ok())
            .ok_or_else(|| KonctlError::StateError("missing or invalid crc32".into()))?;
        let actual_crc = crc32_ieee(payload_lines.as_bytes());
        if actual_crc != expected_crc {
            return Err(KonctlError::StateError(format!(
                "slot state CRC32 mismatch: expected 0x{expected_crc:08x}, got 0x{actual_crc:08x}"
            )));
        }

        Ok(Self {
            seq: seq.ok_or_else(|| KonctlError::StateError("missing seq".into()))?,
            active_slot: active.ok_or_else(|| KonctlError::StateError("missing active".into()))?,
            fallback_slot: fallback
                .ok_or_else(|| KonctlError::StateError("missing fallback".into()))?,
            try_count: try_count
                .ok_or_else(|| KonctlError::StateError("missing try_count".into()))?,
            active_healthy: healthy
                .ok_or_else(|| KonctlError::StateError("missing healthy".into()))?,
        })
    }

    pub fn select_newest_valid(a: Option<&[u8]>, b: Option<&[u8]>) -> Result<Self, KonctlError> {
        let pa = a.and_then(|raw| Self::parse(raw).ok());
        let pb = b.and_then(|raw| Self::parse(raw).ok());
        match (pa, pb) {
            (Some(sa), Some(sb)) => Ok(if sb.seq > sa.seq { sb } else { sa }),
            (Some(sa), None) => Ok(sa),
            (None, Some(sb)) => Ok(sb),
            (None, None) => Err(KonctlError::StateError(
                "neither slot state copy is valid".into(),
            )),
        }
    }

    pub fn stage_update(&self, target: Slot) -> Result<Self, KonctlError> {
        if !self.active_healthy {
            return Err(KonctlError::StateError(
                "cannot stage update while current active slot is unconfirmed".into(),
            ));
        }
        if target == self.active_slot {
            return Err(KonctlError::StateError(
                "target update slot must be the inactive slot".into(),
            ));
        }
        let next_seq = self
            .seq
            .checked_add(1)
            .ok_or_else(|| KonctlError::StateError("slot state seq overflow".into()))?;
        Ok(Self {
            seq: next_seq,
            active_slot: target,
            fallback_slot: self.active_slot,
            try_count: DEFAULT_TRY_COUNT,
            active_healthy: false,
        })
    }

    pub fn boot_step(&self) -> (Slot, Self) {
        if self.active_healthy {
            return (self.active_slot, self.clone());
        }
        if self.try_count > 0 {
            let next = Self {
                seq: self.seq.saturating_add(1),
                active_slot: self.active_slot,
                fallback_slot: self.fallback_slot,
                try_count: self.try_count - 1,
                active_healthy: false,
            };
            (self.active_slot, next)
        } else {
            let next = Self {
                seq: self.seq.saturating_add(1),
                active_slot: self.fallback_slot,
                fallback_slot: self.fallback_slot,
                try_count: 0,
                active_healthy: true,
            };
            (self.fallback_slot, next)
        }
    }

    pub fn health_confirm(&self) -> Self {
        Self {
            seq: self.seq.saturating_add(1),
            active_slot: self.active_slot,
            fallback_slot: self.active_slot,
            try_count: 0,
            active_healthy: true,
        }
    }

    pub fn manual_rollback(&self) -> Result<Self, KonctlError> {
        if self.active_slot == self.fallback_slot && self.active_healthy {
            return Err(KonctlError::StateError(
                "already running on the fallback healthy slot".into(),
            ));
        }
        Ok(Self {
            seq: self.seq.saturating_add(1),
            active_slot: self.fallback_slot,
            fallback_slot: self.fallback_slot,
            try_count: 0,
            active_healthy: true,
        })
    }
}
