//! Small error type for the Linux backend. Backends reachable through the
//! infallible `kon-hal` traits record the error internally (see
//! `last_error()`) instead of panicking; the rich APIs return it.

use std::fmt;
use std::io;

#[derive(Debug)]
pub enum LinuxHalError {
    Io(io::Error),
    /// The feature is not available on this platform/kernel configuration.
    Unsupported(String),
    /// The feature is designed but blocked on an unverified hardware/kernel
    /// contract; returning this must never touch the device.
    Blocked(String),
    InvalidConfig(String),
    NotFound(String),
    /// `InputHub::next_event` returned because another thread called
    /// `HubWaker::wake()` — a clean shutdown/cancellation signal, not a
    /// failure. Only returned when a wakeup was explicitly requested.
    Woken,
}

impl fmt::Display for LinuxHalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "i/o error: {e}"),
            Self::Unsupported(s) => write!(f, "unsupported: {s}"),
            Self::Blocked(s) => write!(f, "blocked: {s}"),
            Self::InvalidConfig(s) => write!(f, "invalid configuration: {s}"),
            Self::NotFound(s) => write!(f, "not found: {s}"),
            Self::Woken => write!(f, "woken"),
        }
    }
}

impl std::error::Error for LinuxHalError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for LinuxHalError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, LinuxHalError>;
