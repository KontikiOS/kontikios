//! Linux sysfs backlight frontlight (`/sys/class/backlight/<name>`).
//!
//! Discovery classifies devices by name instead of hardcoding paths: the
//! Kon-Tiki 2 LM3630A exposes `warm` and `white` (`VERIFIED_DEVICE` in the
//! peripherals bring-up). Only the standard `brightness` attribute is
//! written, scaled to each device's `max_brightness`; LED current limits
//! and panel registers are never touched from here.

use std::path::{Path, PathBuf};

use kon_hal::{Frontlight, FrontlightLevel};

use crate::error::{LinuxHalError, Result};

#[derive(Debug, Clone)]
struct Channel {
    dir: PathBuf,
    max: u32,
}

impl Channel {
    fn new(dir: PathBuf) -> Option<Self> {
        let max = std::fs::read_to_string(dir.join("max_brightness"))
            .ok()?
            .trim()
            .parse::<u32>()
            .ok()?;
        if max == 0 {
            return None;
        }
        Some(Self { dir, max })
    }

    /// Reads `actual_brightness` (what the hardware reports), falling back
    /// to `brightness` for drivers that do not publish the former.
    fn read_raw(&self) -> std::io::Result<u32> {
        for f in ["actual_brightness", "brightness"] {
            if let Ok(text) = std::fs::read_to_string(self.dir.join(f)) {
                if let Ok(v) = text.trim().parse::<u32>() {
                    return Ok(v.min(self.max));
                }
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "no brightness value",
        ))
    }

    fn to_byte(&self, raw: u32) -> u8 {
        ((raw as u64 * 255 + self.max as u64 / 2) / self.max as u64) as u8
    }

    fn to_raw(&self, byte: u8) -> u32 {
        ((byte as u32 * self.max + 127) / 255).min(self.max)
    }

    fn write_raw(&self, raw: u32) -> std::io::Result<()> {
        std::fs::write(self.dir.join("brightness"), raw.min(self.max).to_string())
    }
}

/// Which discovered channels exist; keeps missing-channel writes observable
/// through `last_error()` instead of silently pretending both were set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FrontlightChannels {
    pub white: bool,
    pub warm: bool,
}

pub struct SysfsFrontlight {
    white: Option<Channel>,
    warm: Option<Channel>,
    cached: FrontlightLevel,
    // `level()` takes `&self` in the trait; diagnostics use interior mutability.
    last_error: std::cell::RefCell<Option<String>>,
    stale: std::cell::Cell<bool>,
}

impl SysfsFrontlight {
    /// Scans `root` (production: `/sys/class/backlight`) and classifies
    /// channels by device name: contains `warm`/`amber`/`yellow` → warm,
    /// contains `white`/`cold`/`cool` → white. Unknown names are ignored
    /// rather than guessed, because swapping warm/white is a hardware fact.
    pub fn discover(root: &Path) -> Result<Self> {
        let mut white = None;
        let mut warm = None;
        let entries = std::fs::read_dir(root).map_err(LinuxHalError::Io)?;
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for dir in dirs {
            let Some(name) = dir.file_name().map(|n| n.to_string_lossy().to_lowercase()) else {
                continue;
            };
            let channel = Channel::new(dir);
            let is_warm =
                name.contains("warm") || name.contains("amber") || name.contains("yellow");
            let is_white = name.contains("white") || name.contains("cold") || name.contains("cool");
            if is_warm && warm.is_none() {
                warm = channel;
            } else if is_white && white.is_none() {
                white = channel;
            }
        }
        Ok(Self {
            white,
            warm,
            cached: FrontlightLevel::OFF,
            last_error: std::cell::RefCell::new(None),
            stale: std::cell::Cell::new(false),
        })
    }

    /// Explicit channel directories (tests, nonstandard naming).
    pub fn with_channels(white: Option<PathBuf>, warm: Option<PathBuf>) -> Self {
        Self {
            white: white.and_then(Channel::new),
            warm: warm.and_then(Channel::new),
            cached: FrontlightLevel::OFF,
            last_error: std::cell::RefCell::new(None),
            stale: std::cell::Cell::new(false),
        }
    }

    pub fn channels(&self) -> FrontlightChannels {
        FrontlightChannels {
            white: self.white.is_some(),
            warm: self.warm.is_some(),
        }
    }

    pub fn last_error(&self) -> Option<String> {
        self.last_error.borrow().clone()
    }

    /// True when the last sysfs read/write failed and `level()` is serving
    /// a cached value instead of current hardware state.
    pub fn is_stale(&self) -> bool {
        self.stale.get()
    }

    fn note_error(&self, msg: String) {
        *self.last_error.borrow_mut() = Some(msg);
        self.stale.set(true);
    }
}

impl Frontlight for SysfsFrontlight {
    /// Re-reads sysfs on every call so external changes (another process,
    /// a hardware key path) are reflected immediately.
    fn level(&self) -> FrontlightLevel {
        // Stale clears only when *every* present channel read successfully;
        // one channel serving its cached fallback keeps the reading stale.
        let mut all_ok = true;
        let mut read = |ch: &Option<Channel>, fallback: u8| -> u8 {
            match ch {
                Some(c) => match c.read_raw() {
                    Ok(raw) => c.to_byte(raw),
                    Err(e) => {
                        self.note_error(format!("read {}: {e}", c.dir.display()));
                        all_ok = false;
                        fallback
                    }
                },
                None => 0,
            }
        };
        let level = FrontlightLevel {
            white: read(&self.white, self.cached.white),
            warm: read(&self.warm, self.cached.warm),
        };
        if all_ok {
            self.stale.set(false);
        }
        level
    }

    fn set_level(&mut self, level: FrontlightLevel) {
        self.cached = level;
        let mut all_ok = true;
        for (ch, value, label) in [
            (&self.white, level.white, "white"),
            (&self.warm, level.warm, "warm"),
        ] {
            match ch {
                Some(c) => {
                    if let Err(e) = c.write_raw(c.to_raw(value)) {
                        self.note_error(format!("write {label} {}: {e}", c.dir.display()));
                        all_ok = false;
                    }
                }
                None if value != 0 => {
                    self.note_error(format!("no {label} backlight channel discovered"));
                    all_ok = false;
                }
                None => {}
            }
        }
        if all_ok {
            self.stale.set(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn tempdir(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("kon-hal-linux-fl-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn channel(root: &Path, name: &str, max: u32, actual: u32) -> PathBuf {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("max_brightness"), max.to_string()).unwrap();
        std::fs::write(dir.join("actual_brightness"), actual.to_string()).unwrap();
        std::fs::write(dir.join("brightness"), actual.to_string()).unwrap();
        dir
    }

    #[test]
    fn discovery_and_scaling_respect_max_brightness() {
        let root = tempdir("disc");
        channel(&root, "white", 100, 50);
        channel(&root, "warm", 255, 0);
        channel(&root, "intel_backlight", 255, 10); // unknown name: ignored
        let mut fl = SysfsFrontlight::discover(&root).unwrap();
        assert_eq!(
            fl.channels(),
            FrontlightChannels {
                white: true,
                warm: true
            }
        );
        // 50/100 -> 128 (rounded), external value is what level() reports.
        assert_eq!(fl.level().white, 128);
        fl.set_level(FrontlightLevel {
            white: 255,
            warm: 128,
        });
        assert_eq!(
            std::fs::read_to_string(root.join("white/brightness"))
                .unwrap()
                .trim(),
            "100"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("warm/brightness"))
                .unwrap()
                .trim(),
            "128"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn external_change_is_seen_and_missing_channel_is_reported() {
        let root = tempdir("ext");
        let white = channel(&root, "white", 255, 10);
        let mut fl = SysfsFrontlight::with_channels(Some(white.clone()), None);
        assert_eq!(fl.level().white, 10);
        std::fs::write(white.join("actual_brightness"), "200").unwrap();
        assert_eq!(fl.level().white, 200);
        fl.set_level(FrontlightLevel { white: 0, warm: 99 });
        assert_eq!(fl.level().warm, 0);
        assert!(fl.last_error().is_some_and(|e| e.contains("warm")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn level_falls_back_to_cached_when_sysfs_disappears() {
        let root = tempdir("gone");
        let white = channel(&root, "white", 255, 77);
        let mut fl = SysfsFrontlight::with_channels(Some(white.clone()), None);
        assert_eq!(fl.level().white, 77);
        fl.set_level(FrontlightLevel { white: 55, warm: 0 });
        std::fs::remove_dir_all(&white).unwrap();
        // Read now fails: cached last-written value is served, not a panic.
        assert_eq!(fl.level().white, 55);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn zero_max_brightness_channel_is_unavailable() {
        let root = tempdir("zero");
        channel(&root, "white", 0, 0);
        let fl = SysfsFrontlight::discover(&root).unwrap();
        assert!(!fl.channels().white);
        let _ = std::fs::remove_dir_all(&root);
    }
}
