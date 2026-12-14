//! Simulated frontlight and power managers.

use kon_hal::{Frontlight, FrontlightLevel, Power, PowerState};

#[derive(Debug, Default)]
pub struct SimFrontlight {
    level: FrontlightLevel,
}

impl Frontlight for SimFrontlight {
    fn level(&self) -> FrontlightLevel {
        self.level
    }

    fn set_level(&mut self, level: FrontlightLevel) {
        if level != self.level {
            self.level = level;
            println!(
                "frontlight: white={} warm={} ({}%)",
                level.white,
                level.warm,
                level.percent()
            );
        }
    }
}

#[derive(Debug, Default)]
pub struct SimPower {
    state: PowerState,
}

impl Power for SimPower {
    fn state(&self) -> PowerState {
        self.state
    }

    fn request(&mut self, state: PowerState) {
        if state != self.state {
            self.state = state;
            println!("power: {state:?}");
        }
    }
}
