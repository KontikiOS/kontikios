//! Power-state contract used by applications and the future `kon-powerd`.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PowerState {
    #[default]
    Active,
    Idle,
    Suspended,
}

pub trait Power {
    fn state(&self) -> PowerState;
    fn request(&mut self, state: PowerState);
}
