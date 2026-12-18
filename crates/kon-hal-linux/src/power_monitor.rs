//! Read-only power peripheral monitors: USB/USB-C charger supply, hwmon
//! sensors, and PMIC RTC state.
//!
//! All interfaces in this module are strictly read-only: nothing is written
//! to `/sys/class/power_supply`, `/sys/class/hwmon`, `/sys/class/rtc`, or
//! `wakealarm`. Missing, corrupted, or sentinel values (such as `-40000` m°C
//! on unpopulated thermistors) stay explicit rather than synthesized.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use crate::battery::{BatteryReading, ChargeStatus, SupplyHealth, SysfsBattery};
use crate::error::{LinuxHalError, Result};

/// Active USB/USB-C supply type parsed from `power_supply/<dev>/usb_type`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UsbSupplyType {
    #[default]
    Unknown,
    Sdp,
    Dcp,
    Cdp,
    Aca,
    C,
    Pd,
    PdDrp,
    PdPps,
    BrickId,
    Other(String),
}

impl UsbSupplyType {
    /// Parses the bracketed active token in Linux's `usb_type` sysfs output,
    /// e.g. `"Unknown [SDP] CDP DCP"` -> `UsbSupplyType::Sdp`.
    pub fn parse_sysfs(raw: &str) -> Self {
        let token = raw
            .split_whitespace()
            .find_map(|tok| tok.strip_prefix('[').and_then(|s| s.strip_suffix(']')))
            .or_else(|| {
                let mut parts = raw.split_whitespace();
                let first = parts.next()?;
                if parts.next().is_none() {
                    Some(first)
                } else {
                    None
                }
            });
        match token {
            None | Some("Unknown") => Self::Unknown,
            Some("SDP") => Self::Sdp,
            Some("DCP") => Self::Dcp,
            Some("CDP") => Self::Cdp,
            Some("ACA") => Self::Aca,
            Some("C") => Self::C,
            Some("PD") => Self::Pd,
            Some("PD_DRP") => Self::PdDrp,
            Some("PD_PPS") => Self::PdPps,
            Some("BrickID") => Self::BrickId,
            Some(other) => Self::Other(other.to_owned()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UsbSupplyReading {
    pub name: Option<String>,
    pub supply_type: Option<String>,
    pub online: Option<bool>,
    pub status: ChargeStatus,
    pub health: SupplyHealth,
    pub usb_type: UsbSupplyType,
    pub usb_type_raw: Option<String>,
    /// `current_max` in µA (e.g. 500_000 for USB SDP).
    pub current_max_ua: Option<i64>,
    /// `current_now` in µA, sign preserved.
    pub current_now_ua: Option<i64>,
    /// `voltage_now` in µV.
    pub voltage_now_uv: Option<i64>,
    /// `voltage_now` converted µV -> mV (truncated).
    pub voltage_mv: Option<i64>,
    pub manufacturer: Option<String>,
    pub model_name: Option<String>,
    pub stale: bool,
}

pub struct SysfsCharger {
    dir: Option<PathBuf>,
    last: RefCell<Option<UsbSupplyReading>>,
    last_error: RefCell<Option<String>>,
}

impl SysfsCharger {
    /// Discovers the first `USB`, `USB_C`, or `Mains` power supply under `root`
    /// (production: `/sys/class/power_supply`).
    pub fn discover(root: &Path) -> Result<Self> {
        let mut candidates: Vec<(u8, PathBuf)> = Vec::new();
        let entries = std::fs::read_dir(root).map_err(LinuxHalError::Io)?;
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let ty = read_trim(&dir.join("type")).unwrap_or_default();
            let prio = match ty.as_str() {
                "USB_C" => 0,
                "USB" => 1,
                "Mains" => 2,
                _ => continue,
            };
            candidates.push((prio, dir));
        }
        candidates.sort();
        let dir = candidates.into_iter().next().map(|(_, d)| d);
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

    pub fn reading(&self) -> UsbSupplyReading {
        let Some(dir) = &self.dir else {
            *self.last_error.borrow_mut() =
                Some("no USB/charger power_supply device discovered".into());
            return UsbSupplyReading {
                stale: true,
                ..UsbSupplyReading::default()
            };
        };
        match read_charger_dir(dir) {
            Ok(reading) => {
                *self.last.borrow_mut() = Some(reading.clone());
                *self.last_error.borrow_mut() = None;
                reading
            }
            Err(e) => {
                *self.last_error.borrow_mut() = Some(format!("read {}: {e}", dir.display()));
                match self.last.borrow().clone() {
                    Some(mut stale) => {
                        stale.stale = true;
                        stale
                    }
                    None => UsbSupplyReading {
                        stale: true,
                        ..UsbSupplyReading::default()
                    },
                }
            }
        }
    }
}

fn read_charger_dir(dir: &Path) -> std::io::Result<UsbSupplyReading> {
    let supply_type = read_trim(&dir.join("type")).filter(|s| !s.is_empty());
    let online = parse::<i32>(dir, "online").map(|v| v != 0);
    let status_text = read_trim(&dir.join("status"));
    let usb_type_raw = read_trim(&dir.join("usb_type")).filter(|s| !s.is_empty());
    let voltage_now_uv = parse::<i64>(dir, "voltage_now");
    if supply_type.is_none()
        && online.is_none()
        && status_text.is_none()
        && usb_type_raw.is_none()
        && voltage_now_uv.is_none()
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "no charger attributes readable",
        ));
    }
    let usb_type = usb_type_raw
        .as_deref()
        .map(UsbSupplyType::parse_sysfs)
        .unwrap_or_default();
    Ok(UsbSupplyReading {
        name: dir.file_name().map(|s| s.to_string_lossy().into_owned()),
        supply_type,
        online,
        status: status_text
            .map(|s| ChargeStatus::from_sysfs(&s))
            .unwrap_or_default(),
        health: read_trim(&dir.join("health"))
            .map(|s| SupplyHealth::from_sysfs(&s))
            .unwrap_or_default(),
        usb_type,
        usb_type_raw,
        current_max_ua: parse::<i64>(dir, "current_max"),
        current_now_ua: parse::<i64>(dir, "current_now"),
        voltage_now_uv,
        voltage_mv: voltage_now_uv.map(|uv| uv / 1000),
        manufacturer: read_trim(&dir.join("manufacturer")).filter(|s| !s.is_empty()),
        model_name: read_trim(&dir.join("model_name")).filter(|s| !s.is_empty()),
        stale: false,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HwmonSensorKind {
    /// Millidegrees Celsius (`temp*_input`).
    Temp,
    /// Millivolts (`in*_input`).
    Voltage,
    /// Milliamps (`curr*_input`).
    Current,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HwmonSensor {
    pub channel: String,
    pub label: Option<String>,
    pub kind: HwmonSensorKind,
    /// Raw hwmon ABI integer value (m°C for Temp, mV for Voltage, mA for Current).
    pub value: i64,
    /// `false` for unpopulated/open-circuit thermistors reporting `<= -40000` m°C.
    pub valid: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HwmonDevice {
    pub id: String,
    pub name: String,
    pub sensors: Vec<HwmonSensor>,
}

pub struct SysfsHwmon {
    root: PathBuf,
}

impl SysfsHwmon {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    pub fn read_all(&self) -> Result<Vec<HwmonDevice>> {
        let entries = std::fs::read_dir(&self.root).map_err(LinuxHalError::Io)?;
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_dir()
                    && p.file_name()
                        .and_then(|s| s.to_str())
                        .is_some_and(|n| n.starts_with("hwmon"))
            })
            .collect();
        dirs.sort();
        let mut out = Vec::new();
        for dir in dirs {
            if let Ok(dev) = read_hwmon_device(&dir) {
                out.push(dev);
            }
        }
        Ok(out)
    }
}

pub fn read_hwmon_device(dir: &Path) -> std::io::Result<HwmonDevice> {
    let id = dir
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = read_trim(&dir.join("name")).ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::NotFound, "hwmon name unreadable")
    })?;
    let mut files: Vec<String> = std::fs::read_dir(dir)?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with("_input"))
        .collect();
    files.sort();
    let mut sensors = Vec::new();
    for fname in files {
        let prefix = fname.trim_end_matches("_input");
        let kind = if prefix.starts_with("temp") {
            HwmonSensorKind::Temp
        } else if prefix.starts_with("in") {
            HwmonSensorKind::Voltage
        } else if prefix.starts_with("curr") {
            HwmonSensorKind::Current
        } else {
            continue;
        };
        let Some(value) = parse::<i64>(dir, &fname) else {
            continue;
        };
        let valid = match kind {
            HwmonSensorKind::Temp => value > -40_000,
            _ => true,
        };
        let label = read_trim(&dir.join(format!("{prefix}_label"))).filter(|s| !s.is_empty());
        sensors.push(HwmonSensor {
            channel: prefix.to_owned(),
            label,
            kind,
            value,
            valid,
        });
    }
    Ok(HwmonDevice { id, name, sensors })
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RtcReading {
    pub id: Option<String>,
    pub name: Option<String>,
    pub time: Option<String>,
    pub date: Option<String>,
    pub since_epoch: Option<i64>,
    pub wakealarm: Option<String>,
    pub alarm_time: Option<String>,
    /// Always `false` in this read-only backend (`allow-set-time` is absent
    /// on Kon-Tiki 2, so Qualcomm `pm8xxx_rtc_set_time` returns `-ENODEV`).
    pub writable_by_policy: bool,
    pub stale: bool,
}

pub struct SysfsRtc {
    dir: Option<PathBuf>,
    last: RefCell<Option<RtcReading>>,
    last_error: RefCell<Option<String>>,
}

impl SysfsRtc {
    pub fn discover(root: &Path) -> Result<Self> {
        let entries = std::fs::read_dir(root).map_err(LinuxHalError::Io)?;
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_dir()
                    && p.file_name()
                        .and_then(|s| s.to_str())
                        .is_some_and(|n| n.starts_with("rtc"))
            })
            .collect();
        dirs.sort();
        Ok(Self::with_dir(dirs.into_iter().next()))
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

    pub fn reading(&self) -> RtcReading {
        let Some(dir) = &self.dir else {
            *self.last_error.borrow_mut() = Some("no rtc device discovered".into());
            return RtcReading {
                stale: true,
                ..RtcReading::default()
            };
        };
        let since_epoch = parse::<i64>(dir, "since_epoch");
        let date = read_trim(&dir.join("date")).filter(|s| !s.is_empty());
        let time = read_trim(&dir.join("time")).filter(|s| !s.is_empty());
        if since_epoch.is_none() && date.is_none() && time.is_none() {
            *self.last_error.borrow_mut() = Some(format!(
                "read {}: no rtc time attributes readable",
                dir.display()
            ));
            return match self.last.borrow().clone() {
                Some(mut stale) => {
                    stale.stale = true;
                    stale
                }
                None => RtcReading {
                    stale: true,
                    ..RtcReading::default()
                },
            };
        }
        let reading = RtcReading {
            id: dir.file_name().map(|s| s.to_string_lossy().into_owned()),
            name: read_trim(&dir.join("name")).filter(|s| !s.is_empty()),
            time,
            date,
            since_epoch,
            wakealarm: read_trim(&dir.join("wakealarm")).filter(|s| !s.is_empty()),
            alarm_time: read_trim(&dir.join("alarm_time")).filter(|s| !s.is_empty()),
            writable_by_policy: false,
            stale: false,
        };
        *self.last.borrow_mut() = Some(reading.clone());
        *self.last_error.borrow_mut() = None;
        reading
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerMonitorSnapshot {
    pub battery: BatteryReading,
    pub charger: UsbSupplyReading,
    pub hwmon: Vec<HwmonDevice>,
    pub rtc: RtcReading,
    pub errors: Vec<String>,
}

pub struct PowerMonitor {
    pub battery: SysfsBattery,
    pub charger: SysfsCharger,
    pub hwmon: SysfsHwmon,
    pub rtc: SysfsRtc,
}

impl PowerMonitor {
    pub fn snapshot(&self) -> PowerMonitorSnapshot {
        let mut errors = Vec::new();
        let battery = self.battery.reading();
        if let Some(err) = self.battery.last_error() {
            errors.push(format!("battery: {err}"));
        }
        let charger = self.charger.reading();
        if let Some(err) = self.charger.last_error() {
            errors.push(format!("charger: {err}"));
        }
        let hwmon = match self.hwmon.read_all() {
            Ok(devs) => devs,
            Err(e) => {
                errors.push(format!("hwmon: {e}"));
                Vec::new()
            }
        };
        let rtc = self.rtc.reading();
        if let Some(err) = self.rtc.last_error() {
            errors.push(format!("rtc: {err}"));
        }
        PowerMonitorSnapshot {
            battery,
            charger,
            hwmon,
            rtc,
            errors,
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn tempdir(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "kon-hal-linux-pwrmon-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_usb_type_active_bracket_token() {
        assert_eq!(
            UsbSupplyType::parse_sysfs("Unknown [SDP] CDP DCP"),
            UsbSupplyType::Sdp
        );
        assert_eq!(
            UsbSupplyType::parse_sysfs("Unknown SDP [CDP] DCP"),
            UsbSupplyType::Cdp
        );
        assert_eq!(
            UsbSupplyType::parse_sysfs("Unknown SDP CDP [DCP]"),
            UsbSupplyType::Dcp
        );
        assert_eq!(UsbSupplyType::parse_sysfs("PD"), UsbSupplyType::Pd);
        assert_eq!(
            UsbSupplyType::parse_sysfs("Unknown SDP CDP DCP"),
            UsbSupplyType::Unknown
        );
        assert_eq!(
            UsbSupplyType::parse_sysfs("[Proprietary]"),
            UsbSupplyType::Other("Proprietary".into())
        );
    }

    #[test]
    fn charger_discovers_usb_and_preserves_units_and_stale() {
        let root = tempdir("chg");
        let chg_dir = root.join("pm660-charger");
        std::fs::create_dir_all(&chg_dir).unwrap();
        for (k, v) in [
            ("type", "USB\n"),
            ("online", "1\n"),
            ("status", "Charging\n"),
            ("health", "Good\n"),
            ("usb_type", "Unknown [SDP] CDP DCP\n"),
            ("current_max", "500000\n"),
            ("current_now", "133530\n"),
            ("voltage_now", "5117187\n"),
            ("manufacturer", "Qualcomm\n"),
            ("model_name", "pm660\n"),
        ] {
            std::fs::write(chg_dir.join(k), v).unwrap();
        }
        let chg = SysfsCharger::discover(&root).unwrap();
        let r = chg.reading();
        assert_eq!(r.online, Some(true));
        assert_eq!(r.status, ChargeStatus::Charging);
        assert_eq!(r.health, SupplyHealth::Good);
        assert_eq!(r.usb_type, UsbSupplyType::Sdp);
        assert_eq!(r.current_max_ua, Some(500_000));
        assert_eq!(r.current_now_ua, Some(133_530));
        assert_eq!(r.voltage_now_uv, Some(5_117_187));
        assert_eq!(r.voltage_mv, Some(5117));
        assert!(!r.stale);

        std::fs::remove_dir_all(&chg_dir).unwrap();
        let stale = chg.reading();
        assert!(stale.stale);
        assert_eq!(stale.usb_type, UsbSupplyType::Sdp);
        assert!(chg.last_error().is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn hwmon_flags_open_thermistor_sentinel() {
        let root = tempdir("hwmon");
        let h0 = root.join("hwmon0");
        std::fs::create_dir_all(&h0).unwrap();
        std::fs::write(h0.join("name"), "qcom-adc\n").unwrap();
        std::fs::write(h0.join("temp1_label"), "quiet_therm\n").unwrap();
        std::fs::write(h0.join("temp1_input"), "26742\n").unwrap();
        std::fs::write(h0.join("temp2_label"), "pa_therm0\n").unwrap();
        std::fs::write(h0.join("temp2_input"), "-40000\n").unwrap();
        std::fs::write(h0.join("in0_input"), "4308\n").unwrap();
        std::fs::write(h0.join("curr1_input"), "bad\n").unwrap();

        let devs = SysfsHwmon::new(&root).read_all().unwrap();
        assert_eq!(devs.len(), 1);
        assert_eq!(devs[0].name, "qcom-adc");
        assert_eq!(devs[0].sensors.len(), 3); // invalid 'bad' skipped
        let s_in = devs[0].sensors.iter().find(|s| s.channel == "in0").unwrap();
        assert_eq!(s_in.kind, HwmonSensorKind::Voltage);
        assert!(s_in.valid);
        let s_ok = devs[0]
            .sensors
            .iter()
            .find(|s| s.channel == "temp1")
            .unwrap();
        assert_eq!(s_ok.value, 26_742);
        assert!(s_ok.valid);
        let s_open = devs[0]
            .sensors
            .iter()
            .find(|s| s.channel == "temp2")
            .unwrap();
        assert_eq!(s_open.value, -40_000);
        assert!(!s_open.valid);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rtc_is_readonly_and_combined_snapshot_collects_errors() {
        let root = tempdir("snap");
        let psy = root.join("psy");
        let hwmon = root.join("hwmon");
        let rtc_root = root.join("rtc");
        let r0 = rtc_root.join("rtc0");
        std::fs::create_dir_all(&psy).unwrap();
        std::fs::create_dir_all(&r0).unwrap();
        std::fs::write(r0.join("name"), "pm8xxx_rtc\n").unwrap();
        std::fs::write(r0.join("date"), "2026-12-18\n").unwrap();
        std::fs::write(r0.join("time"), "20:00:00\n").unwrap();
        std::fs::write(r0.join("since_epoch"), "1797624000\n").unwrap();
        std::fs::write(r0.join("wakealarm"), "\n").unwrap();

        let mon = PowerMonitor {
            battery: SysfsBattery::discover(&psy).unwrap(),
            charger: SysfsCharger::discover(&psy).unwrap(),
            hwmon: SysfsHwmon::new(&hwmon), // missing dir -> explicit error
            rtc: SysfsRtc::discover(&rtc_root).unwrap(),
        };
        let snap = mon.snapshot();
        assert!(snap.battery.stale);
        assert!(snap.charger.stale);
        assert!(snap.hwmon.is_empty());
        assert!(!snap.rtc.stale);
        assert!(!snap.rtc.writable_by_policy);
        assert_eq!(snap.rtc.date.as_deref(), Some("2026-12-18"));
        assert_eq!(snap.rtc.since_epoch, Some(1_797_624_000));
        assert_eq!(snap.errors.len(), 3); // battery, charger, hwmon
        let _ = std::fs::remove_dir_all(&root);
    }
}
