//! Linux power-supply sysfs battery (`/sys/class/power_supply/<name>`).
//!
//! Kernel ABI units are used as-is internally and converted only at the
//! edges: `voltage_now` is microvolts, `current_now` is microamps (sign
//! convention is driver-specific, so the raw signed value is reported and
//! **never** used to infer charge state), `temp` is tenths of a degree C.
//! Missing/unknown/stale data stays explicit in [`BatteryReading`]; the
//! lossy `kon-hal::Battery` mapping is documented on `info()`.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use kon_hal::{Battery, BatteryInfo, BatteryState};

use crate::error::{LinuxHalError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChargeStatus {
    Charging,
    Discharging,
    Full,
    NotCharging,
    #[default]
    Unknown,
}

impl ChargeStatus {
    pub(crate) fn from_sysfs(text: &str) -> Self {
        match text.trim() {
            "Charging" => Self::Charging,
            "Discharging" => Self::Discharging,
            "Full" => Self::Full,
            "Not charging" => Self::NotCharging,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SupplyHealth {
    Good,
    Overheat,
    Dead,
    Overvoltage,
    UnspecFailure,
    Cold,
    Warm,
    Cool,
    Hot,
    #[default]
    Unknown,
}

impl SupplyHealth {
    pub fn from_sysfs(text: &str) -> Self {
        match text.trim() {
            "Good" => Self::Good,
            "Overheat" => Self::Overheat,
            "Dead" => Self::Dead,
            "Over voltage" => Self::Overvoltage,
            "Unspecified failure" => Self::UnspecFailure,
            "Cold" => Self::Cold,
            "Warm" => Self::Warm,
            "Cool" => Self::Cool,
            "Hot" => Self::Hot,
            _ => Self::Unknown,
        }
    }
}

/// Rich reading. `None`/`Unknown` mean "the driver did not report it",
/// never a synthesized value; `stale` means the last successful reading
/// is being served because the current one failed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BatteryReading {
    pub percent: Option<u8>,
    pub status: ChargeStatus,
    pub health: SupplyHealth,
    pub present: Option<bool>,
    pub technology: Option<String>,
    /// `voltage_now` converted µV → mV (truncated).
    pub voltage_mv: Option<i64>,
    /// `voltage_min_design` converted µV → mV (truncated).
    pub voltage_min_design_mv: Option<i64>,
    /// `voltage_max_design` converted µV → mV (truncated).
    pub voltage_max_design_mv: Option<i64>,
    /// `current_now` in µA, sign preserved as reported. Interpretation of
    /// the sign is **not** defined here.
    pub current_microamp: Option<i64>,
    /// `charge_now` in µAh (if exposed by fuel gauge).
    pub charge_now_uah: Option<i64>,
    /// `charge_full` in µAh (if exposed by fuel gauge).
    pub charge_full_uah: Option<i64>,
    /// `charge_full_design` in µAh.
    pub charge_full_design_uah: Option<i64>,
    /// `temp` in tenths of a degree Celsius.
    pub temperature_deci_c: Option<i32>,
    /// `false` when `temp` reports the open-circuit sentinel (`<= -400` deci-°C).
    pub temp_sensor_valid: Option<bool>,
    pub temp_min_deci_c: Option<i32>,
    pub temp_max_deci_c: Option<i32>,
    pub temp_alert_min_deci_c: Option<i32>,
    pub temp_alert_max_deci_c: Option<i32>,
    pub stale: bool,
}

pub struct SysfsBattery {
    dir: Option<PathBuf>,
    last: RefCell<Option<BatteryReading>>,
    last_error: RefCell<Option<String>>,
}

impl SysfsBattery {
    /// Picks the battery under `root` (production:
    /// `/sys/class/power_supply`): entries whose `type` is `Battery`,
    /// preferring names containing `bat`, first in sorted order otherwise.
    /// No battery is not an error here — `reading()` then reports missing
    /// data honestly instead of inventing a charge level.
    pub fn discover(root: &Path) -> Result<Self> {
        let mut candidates: Vec<(bool, PathBuf)> = Vec::new();
        let entries = std::fs::read_dir(root).map_err(LinuxHalError::Io)?;
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let ty = read_trim(&dir.join("type")).unwrap_or_default();
            if ty == "Battery" {
                let name = entry.file_name().to_string_lossy().to_lowercase();
                candidates.push((name.contains("bat"), dir));
            }
        }
        candidates.sort();
        let dir = candidates
            .iter()
            .find(|(pref, _)| *pref)
            .or_else(|| candidates.first())
            .map(|(_, d)| d.clone());
        Ok(Self::with_dir(dir))
    }

    pub fn with_dir(dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            last: RefCell::new(None),
            last_error: RefCell::new(None),
        }
    }

    pub fn device_dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    pub fn last_error(&self) -> Option<String> {
        self.last_error.borrow().clone()
    }

    /// Fresh sysfs read if possible; on failure the last good reading with
    /// `stale = true`, or an all-unknown reading if there never was one.
    pub fn reading(&self) -> BatteryReading {
        let Some(dir) = &self.dir else {
            *self.last_error.borrow_mut() =
                Some("no battery power_supply device discovered".into());
            return BatteryReading {
                stale: true,
                ..BatteryReading::default()
            };
        };
        match read_battery_dir(dir) {
            Ok(mut reading) => {
                reading.stale = false;
                // Percent regressing to unknown while we hold a good value
                // means the capacity read failed (EIO/unparseable), even if
                // other attributes still read fine. Serve the last-good
                // reading as stale instead of overwriting the cache with an
                // all-unknown "fresh" one.
                let cached = self.last.borrow().clone();
                if reading.percent.is_none() && cached.as_ref().is_some_and(|l| l.percent.is_some())
                {
                    *self.last_error.borrow_mut() =
                        Some(format!("read {}: capacity unreadable", dir.display()));
                    let mut stale = cached.unwrap();
                    stale.stale = true;
                    stale
                } else {
                    *self.last.borrow_mut() = Some(reading.clone());
                    *self.last_error.borrow_mut() = None;
                    reading
                }
            }
            Err(e) => {
                *self.last_error.borrow_mut() = Some(format!("read {}: {e}", dir.display()));
                match self.last.borrow().clone() {
                    Some(mut stale) => {
                        stale.stale = true;
                        stale
                    }
                    None => BatteryReading {
                        stale: true,
                        ..BatteryReading::default()
                    },
                }
            }
        }
    }
}

fn read_trim(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_owned())
}

fn parse<T: std::str::FromStr>(dir: &Path, file: &str) -> Option<T> {
    read_trim(&dir.join(file))?.parse::<T>().ok()
}

fn read_battery_dir(dir: &Path) -> std::io::Result<BatteryReading> {
    // At least one indicator must be *successfully read* (not merely
    // present): an existing-but-unreadable attribute (EIO/EACCES) must
    // count as a failed read so the caller serves the last-good cache as
    // stale instead of overwriting it with an all-unknown "fresh" reading.
    let percent = parse::<i32>(dir, "capacity").map(|v| v.clamp(0, 100) as u8);
    let status_text = read_trim(&dir.join("status"));
    let voltage_mv = parse::<i64>(dir, "voltage_now").map(|uv| uv / 1000);
    if percent.is_none() && status_text.is_none() && voltage_mv.is_none() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "no battery attributes readable",
        ));
    }
    let temperature_deci_c = parse::<i32>(dir, "temp");
    let temp_sensor_valid = temperature_deci_c.map(|t| t > -400);
    let present = parse::<i32>(dir, "present").map(|v| v != 0);
    let technology = read_trim(&dir.join("technology")).filter(|s| !s.is_empty());
    let health = read_trim(&dir.join("health"))
        .map(|s| SupplyHealth::from_sysfs(&s))
        .unwrap_or_default();
    Ok(BatteryReading {
        percent,
        status: status_text
            .map(|s| ChargeStatus::from_sysfs(&s))
            .unwrap_or_default(),
        health,
        present,
        technology,
        voltage_mv,
        voltage_min_design_mv: parse::<i64>(dir, "voltage_min_design").map(|uv| uv / 1000),
        voltage_max_design_mv: parse::<i64>(dir, "voltage_max_design").map(|uv| uv / 1000),
        current_microamp: parse::<i64>(dir, "current_now"),
        charge_now_uah: parse::<i64>(dir, "charge_now"),
        charge_full_uah: parse::<i64>(dir, "charge_full"),
        charge_full_design_uah: parse::<i64>(dir, "charge_full_design"),
        temperature_deci_c,
        temp_sensor_valid,
        temp_min_deci_c: parse::<i32>(dir, "temp_min"),
        temp_max_deci_c: parse::<i32>(dir, "temp_max"),
        temp_alert_min_deci_c: parse::<i32>(dir, "temp_alert_min"),
        temp_alert_max_deci_c: parse::<i32>(dir, "temp_alert_max"),
        stale: false,
    })
}

impl Battery for SysfsBattery {
    /// Lossy mapping onto the `kon-hal` contract, which has no
    /// unknown/not-charging state: `NotCharging`/`Unknown` collapse to
    /// `Discharging` and a missing percent to the last known one (or 0).
    /// Applications needing honesty should use [`SysfsBattery::reading`].
    fn info(&self) -> BatteryInfo {
        let reading = self.reading();
        let percent = reading.percent.unwrap_or_else(|| {
            self.last
                .borrow()
                .as_ref()
                .and_then(|r| r.percent)
                .unwrap_or(0)
        });
        let state = match reading.status {
            ChargeStatus::Charging => BatteryState::Charging,
            ChargeStatus::Full => BatteryState::Full,
            _ => BatteryState::Discharging,
        };
        BatteryInfo::new(percent, state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn tempdir(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "kon-hal-linux-bat-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn battery(root: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("type"), "Battery").unwrap();
        for (f, v) in files {
            std::fs::write(dir.join(f), v).unwrap();
        }
        dir
    }

    #[test]
    fn reads_all_fields_with_kernel_units() {
        let root = tempdir("full");
        battery(
            &root,
            "BAT0",
            &[
                ("capacity", "83\n"),
                ("status", "Charging\n"),
                ("voltage_now", "4123456"),
                ("current_now", "-512000"),
                ("temp", "273"),
            ],
        );
        let bat = SysfsBattery::discover(&root).unwrap();
        let r = bat.reading();
        assert_eq!(r.percent, Some(83));
        assert_eq!(r.status, ChargeStatus::Charging);
        assert_eq!(r.voltage_mv, Some(4123)); // µV truncated to mV
        assert_eq!(r.current_microamp, Some(-512_000)); // sign preserved, not interpreted
        assert_eq!(r.temperature_deci_c, Some(273)); // 27.3 °C
        assert!(!r.stale);
        assert_eq!(bat.info(), BatteryInfo::new(83, BatteryState::Charging));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unknown_status_is_not_inferred_from_current_sign() {
        let root = tempdir("unk");
        battery(
            &root,
            "BAT0",
            &[
                ("capacity", "40"),
                ("status", "Unknown"),
                ("current_now", "-900000"),
            ],
        );
        let bat = SysfsBattery::discover(&root).unwrap();
        let r = bat.reading();
        assert_eq!(r.status, ChargeStatus::Unknown);
        assert_eq!(r.current_microamp, Some(-900_000));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_fields_and_stale_reads_are_explicit() {
        let root = tempdir("stale");
        let dir = battery(
            &root,
            "BAT0",
            &[("capacity", "61"), ("status", "Discharging")],
        );
        let bat = SysfsBattery::with_dir(Some(dir.clone()));
        let r = bat.reading();
        assert_eq!(r.percent, Some(61));
        assert_eq!(r.voltage_mv, None);
        assert_eq!(r.temperature_deci_c, None);
        // Device disappears: last good reading is served, marked stale.
        std::fs::remove_dir_all(&dir).unwrap();
        let r = bat.reading();
        assert!(r.stale);
        assert_eq!(r.percent, Some(61));
        assert!(bat.last_error().is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn no_battery_device_reports_missing_not_zero_charge() {
        let root = tempdir("none");
        let ac = root.join("AC");
        std::fs::create_dir_all(&ac).unwrap();
        std::fs::write(ac.join("type"), "Mains").unwrap();
        let bat = SysfsBattery::discover(&root).unwrap();
        assert!(bat.device_dir().is_none());
        let r = bat.reading();
        assert_eq!(r.percent, None);
        assert_eq!(r.status, ChargeStatus::Unknown);
        assert!(r.stale);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn capacity_is_clamped_and_not_charging_collapses_in_info() {
        let root = tempdir("clamp");
        battery(
            &root,
            "battery",
            &[("capacity", "140"), ("status", "Not charging")],
        );
        let bat = SysfsBattery::discover(&root).unwrap();
        assert_eq!(bat.reading().percent, Some(100));
        assert_eq!(bat.reading().status, ChargeStatus::NotCharging);
        assert_eq!(bat.info().state, BatteryState::Discharging); // documented lossy mapping
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reads_extended_kontiki2_fuel_gauge_and_detects_open_therm() {
        let root = tempdir("ext");
        battery(
            &root,
            "qcom-battery",
            &[
                ("capacity", "100\n"),
                ("status", "Charging\n"),
                ("health", "Good\n"),
                ("present", "1\n"),
                ("technology", "Li-ion\n"),
                ("voltage_now", "4308094\n"),
                ("voltage_min_design", "3300000\n"),
                ("voltage_max_design", "4350000\n"),
                ("current_now", "3417\n"),
                ("charge_full_design", "3150000\n"),
                ("charge_now", "not_a_number\n"),
                ("temp", "-400\n"),
                ("temp_min", "0\n"),
                ("temp_max", "450\n"),
            ],
        );
        let bat = SysfsBattery::discover(&root).unwrap();
        let r = bat.reading();
        assert_eq!(r.health, SupplyHealth::Good);
        assert_eq!(r.present, Some(true));
        assert_eq!(r.technology.as_deref(), Some("Li-ion"));
        assert_eq!(r.voltage_mv, Some(4308));
        assert_eq!(r.voltage_min_design_mv, Some(3300));
        assert_eq!(r.voltage_max_design_mv, Some(4350));
        assert_eq!(r.current_microamp, Some(3417));
        assert_eq!(r.charge_full_design_uah, Some(3_150_000));
        assert_eq!(r.charge_now_uah, None); // corrupted attr stays None
        assert_eq!(r.temperature_deci_c, Some(-400));
        assert_eq!(r.temp_sensor_valid, Some(false)); // -40.0 C open sentinel
        assert_eq!(r.temp_min_deci_c, Some(0));
        assert_eq!(r.temp_max_deci_c, Some(450));
        let _ = std::fs::remove_dir_all(&root);
    }
}
