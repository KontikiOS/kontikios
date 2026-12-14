//! Dual-channel frontlight contract.

/// Raw frontlight levels. The Kon-Tiki 2 exposes separate white and warm
/// channels (`LM3630A`, `VERIFIED_DEVICE`); mapping these values to calibrated
/// current limits is a backend responsibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FrontlightLevel {
    pub white: u8,
    pub warm: u8,
}

impl FrontlightLevel {
    pub const OFF: Self = Self { white: 0, warm: 0 };

    pub const fn percent(self) -> u8 {
        let max = if self.white > self.warm {
            self.white
        } else {
            self.warm
        };
        (max as u16 * 100 / 255) as u8
    }
}

pub trait Frontlight {
    /// Current hardware state, not the last requested value.
    fn level(&self) -> FrontlightLevel;
    fn set_level(&mut self, level: FrontlightLevel);
}
