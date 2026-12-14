//! Battery status contract. Real fuel-gauge integration belongs to the board
//! backend; simulators provide a virtual implementation.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BatteryState {
    #[default]
    Discharging,
    Charging,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BatteryInfo {
    /// Charge level in percent. Consumers clamp values above 100 for display.
    pub percent: u8,
    pub state: BatteryState,
}

impl BatteryInfo {
    pub const fn new(percent: u8, state: BatteryState) -> Self {
        Self { percent, state }
    }
}

pub trait Battery {
    fn info(&self) -> BatteryInfo;
}
