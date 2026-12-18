//! Native Linux hardware backend for KontikiOS (`kon-hal` on real Linux).
//!
//! - [`input`] — evdev discovery by capability, pure MT-protocol decoder
//!   (slots, tracking IDs, `BTN_TOUCH`, `SYN_DROPPED` resync), and a
//!   poll+inotify event hub with disconnect/reconnect. No busy polling.
//! - [`frontlight`] — sysfs backlight discovery with independent
//!   warm/white channels, `max_brightness`-scaled, error/stale aware.
//! - [`battery`] — power-supply sysfs with kernel units preserved and
//!   unknown/stale values explicit; charge state is never inferred from
//!   the sign of `current_now`.
//! - [`display`] — backend-neutral DRM/KMS adapter (discovery, allocation,
//!   presentation, completion separated). Real presentation is `BLOCKED`
//!   pending a verified E-Ink kernel contract; [`display::MockDrmBackend`]
//!   is the verifiable path today. Nothing modesets automatically.
//! - [`power`] — power-state adapter; suspend stays unsupported until
//!   hardware validation.
//!
//! Status of the hardware paths is `UNKNOWN`/`BLOCKED`, not verified: the
//! FT5436 does not answer yet and the E-Ink DRM pipeline is unverified.
//! This crate was validated offline (fixtures, recorded evdev streams,
//! mock DRM) and by cross-compiling; see `LINUX_HAL.md`. It is not wired
//! into the applications, so simulator/headless behaviour is unchanged.

// No crate-wide unsafe ban: the evdev hub needs three libc calls
// (poll/inotify) that std does not expose. All other modules are safe.

pub mod battery;
pub mod display;
pub mod error;
pub mod frontlight;
pub mod input;
pub mod power;
pub mod power_monitor;

pub use battery::{BatteryReading, ChargeStatus, SupplyHealth, SysfsBattery};
pub use display::{
    BlockedDrmBackend, CommitRecord, DrmBackend, DrmBuffer, DrmCapabilities, DrmDisplay, DrmState,
    MockDrmBackend,
};
pub use error::{LinuxHalError, Result};
pub use frontlight::{FrontlightChannels, SysfsFrontlight};
pub use input::{
    capability_contains, discover_devices, parse_records, HubWaker, InputDeviceInfo, InputHub,
    LinuxInputEvent, Orientation, RawEvent, TouchConfig, TouchDecoder,
};
pub use power::{LinuxPower, PowerCapabilities, SuspendSupport};
pub use power_monitor::{
    read_hwmon_device, HwmonDevice, HwmonSensor, HwmonSensorKind, PowerMonitor,
    PowerMonitorSnapshot, RtcReading, SysfsCharger, SysfsHwmon, SysfsRtc, UsbSupplyReading,
    UsbSupplyType,
};
