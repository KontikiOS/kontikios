//! Linux power-state adapter.
//!
//! Real suspend is **unsupported by construction** in this iteration: the
//! kernel advertising `mem` in `/sys/power/state` is necessary but not
//! sufficient — suspend/resume (including the FT5436 and the panel) has no
//! hardware validation yet. `request(Suspended)` therefore records an
//! error and keeps the visible state `Active`; it never writes to
//! `/sys/power/state`.

use std::cell::RefCell;
use std::path::Path;

use kon_hal::{Power, PowerState};

use crate::error::{LinuxHalError, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SuspendSupport {
    /// Kernel does not advertise suspend at all.
    NotAdvertisedByKernel,
    /// Kernel advertises suspend, but userspace must not use it until the
    /// suspend/resume path is validated on hardware.
    KernelAdvertisesButUnvalidated {
        reason: &'static str,
    },
    Supported,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerCapabilities {
    pub suspend: SuspendSupport,
    /// `Idle` here is a software latch only; no OS idle state is entered.
    pub idle_is_software_latch: bool,
}

pub struct LinuxPower {
    state: PowerState,
    /// Informational only — see [`SuspendSupport`].
    kernel_advertises_suspend: bool,
    last_error: RefCell<Option<String>>,
}

impl LinuxPower {
    /// Reads `<sysfs_power_root>/state` (production: `/sys/power/state`)
    /// for the informational flag. Missing file → not advertised.
    pub fn new(sysfs_power_root: &Path) -> Self {
        let advertised = std::fs::read_to_string(sysfs_power_root.join("state"))
            .map(|s| s.split_whitespace().any(|t| t == "mem"))
            .unwrap_or(false);
        Self {
            state: PowerState::Active,
            kernel_advertises_suspend: advertised,
            last_error: RefCell::new(None),
        }
    }

    pub fn capabilities(&self) -> PowerCapabilities {
        PowerCapabilities {
            suspend: if self.kernel_advertises_suspend {
                SuspendSupport::KernelAdvertisesButUnvalidated {
                    reason: "suspend/resume not validated on Kon-Tiki 2 hardware (panel, touch, frontlight); gated until a supervised RAM-boot validation exists",
                }
            } else {
                SuspendSupport::NotAdvertisedByKernel
            },
            idle_is_software_latch: true,
        }
    }

    pub fn kernel_advertises_suspend(&self) -> bool {
        self.kernel_advertises_suspend
    }

    pub fn last_error(&self) -> Option<String> {
        self.last_error.borrow().clone()
    }

    /// Rich request API. `Active`/`Idle` update the latch; `Suspended`
    /// always returns [`LinuxHalError::Unsupported`] and changes nothing.
    pub fn request_power(&mut self, state: PowerState) -> Result<()> {
        match state {
            PowerState::Active | PowerState::Idle => {
                self.state = state;
                *self.last_error.borrow_mut() = None;
                Ok(())
            }
            PowerState::Suspended => {
                let msg = match self.capabilities().suspend {
                    SuspendSupport::NotAdvertisedByKernel => {
                        "suspend not advertised by kernel (/sys/power/state has no 'mem')"
                    }
                    _ => "suspend unsupported until hardware validation",
                };
                *self.last_error.borrow_mut() = Some(msg.to_owned());
                Err(LinuxHalError::Unsupported(msg.into()))
            }
        }
    }
}

impl Default for LinuxPower {
    fn default() -> Self {
        Self::new(Path::new("/sys/power"))
    }
}

impl Power for LinuxPower {
    fn state(&self) -> PowerState {
        self.state
    }

    /// Infallible trait form: a refused suspend keeps `Active` and is
    /// observable via `last_error()` / `capabilities()`.
    fn request(&mut self, state: PowerState) {
        let _ = self.request_power(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn fixture(tag: &str, state_text: Option<&str>) -> std::path::PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "kon-hal-linux-pwr-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(s) = state_text {
            std::fs::write(dir.join("state"), s).unwrap();
        }
        dir
    }

    #[test]
    fn suspend_is_unsupported_even_when_kernel_advertises_mem() {
        let root = fixture("mem", Some("freeze mem"));
        let mut power = LinuxPower::new(&root);
        assert!(power.kernel_advertises_suspend());
        assert!(matches!(
            power.capabilities().suspend,
            SuspendSupport::KernelAdvertisesButUnvalidated { .. }
        ));
        let err = power.request_power(PowerState::Suspended).unwrap_err();
        assert!(matches!(err, LinuxHalError::Unsupported(_)));
        assert_eq!(power.state(), PowerState::Active);
        assert!(power.last_error().is_some());

        // Trait form behaves the same way (state stays Active).
        power.request(PowerState::Suspended);
        assert_eq!(power.state(), PowerState::Active);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn suspend_without_mem_is_not_advertised() {
        let root = fixture("nomem", Some("freeze"));
        let power = LinuxPower::new(&root);
        assert_eq!(
            power.capabilities().suspend,
            SuspendSupport::NotAdvertisedByKernel
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn active_and_idle_latch_without_touching_the_kernel() {
        let root = fixture("latch", Some("freeze mem"));
        let mut power = LinuxPower::new(&root);
        power.request_power(PowerState::Idle).unwrap();
        assert_eq!(power.state(), PowerState::Idle);
        assert!(power.capabilities().idle_is_software_latch);
        power.request_power(PowerState::Active).unwrap();
        assert_eq!(power.state(), PowerState::Active);
        assert!(power.last_error().is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
