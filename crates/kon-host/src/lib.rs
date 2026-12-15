//! Backend-neutral application host.
//!
//! Every display backend (desktop window, web browser, future DRM/KMS panel)
//! feeds the same events through this type. It owns the application, the
//! persistent framebuffer, the theme and the frontlight/power/battery devices,
//! applies the SDK refresh contract and reports which regions the backend must
//! present. Backends only decode input, transport the damage and paint pixels.

#![forbid(unsafe_code)]

use std::time::Instant;

use kon_sdk::{
    App, AppContext, AppEvent, Battery, BatteryInfo, BatteryState, Damage, Framebuffer, Frontlight,
    FrontlightLevel, Point, Power, PowerState, RefreshMode, RefreshRequest, Size, Theme,
    TouchEvent, TouchPhase,
};

/// The result of feeding one event (or forcing a redraw) through the app.
#[derive(Debug, Clone, Default)]
pub struct Update {
    /// `None` means the application changed nothing and the panel stays as is.
    pub mode: Option<RefreshMode>,
    /// Regions the application drew since the previous update.
    pub damage: Damage,
}

impl Update {
    pub fn is_empty(&self) -> bool {
        self.mode.is_none()
    }
}

/// Counters and timings exposed to simulator user interfaces.
#[derive(Debug, Clone, Copy, Default)]
pub struct Stats {
    pub frames: u64,
    pub full: u64,
    pub partial: u64,
    /// Time spent inside the application's draw call, in milliseconds.
    pub last_render_ms: f64,
    pub last_damage_rects: usize,
    pub last_damage_pixels: usize,
}

/// Owns an application and drives it identically on every backend.
///
/// Damage lifecycle: each [`Update`] with a mode is remembered as *pending*.
/// The runner must call [`Host::present_succeeded`] after the backend has
/// presented **and** confirmed completion (`Display::wait`), or
/// [`Host::present_failed`] if presenting failed. Unconfirmed damage is
/// restored into the framebuffer damage queue at the next commit, so a
/// failed present never silently loses the changed regions; a failed *full*
/// refresh additionally upgrades the next refresh to Full. Damage is only
/// ever dropped on confirmed success.
pub struct Host<A, F, P, B> {
    app: A,
    screen: Size,
    theme: Theme,
    frontlight: F,
    power: P,
    battery: B,
    framebuffer: Framebuffer,
    pointer_down: bool,
    /// The current contact only woke the device; its Down was never
    /// dispatched, so its release must not synthesize an Up either.
    wake_consumed: bool,
    last_point: Point,
    stats: Stats,
    pending: Option<Update>,
    force_full_next: bool,
}

impl<A: App, F: Frontlight, P: Power, B: Battery> Host<A, F, P, B> {
    pub fn new(app: A, screen: Size, theme: Theme, frontlight: F, power: P, battery: B) -> Self {
        Self {
            app,
            screen,
            theme,
            frontlight,
            power,
            battery,
            framebuffer: Framebuffer::new(screen),
            pointer_down: false,
            wake_consumed: false,
            last_point: Point::default(),
            stats: Stats::default(),
            pending: None,
            force_full_next: false,
        }
    }

    /// Draws the first frame and asks for a full panel refresh.
    pub fn start(&mut self) -> Update {
        self.commit(RefreshRequest::Full)
    }

    /// Feeds a pointer/touch state. The host synthesises down, move and up
    /// events, wakes a suspended device on the first press and ignores the
    /// press that only woke it.
    pub fn pointer(&mut self, point: Point, down: bool) -> Update {
        let wake = down && !self.pointer_down && self.power.state() == PowerState::Suspended;
        let mut request = RefreshRequest::None;

        if wake {
            self.power.request(PowerState::Active);
            request = request.merge(self.dispatch(AppEvent::Power(PowerState::Active)));
        }

        if down && !self.pointer_down {
            if !wake {
                request =
                    request.merge(self.dispatch(AppEvent::Touch(touch(TouchPhase::Down, point))));
            } else {
                self.wake_consumed = true;
            }
            self.pointer_down = true;
        } else if down && self.pointer_down && point != self.last_point && !self.wake_consumed {
            request = request.merge(self.dispatch(AppEvent::Touch(touch(TouchPhase::Move, point))));
        } else if !down && self.pointer_down {
            if !self.wake_consumed {
                request =
                    request.merge(self.dispatch(AppEvent::Touch(touch(TouchPhase::Up, point))));
            }
            self.pointer_down = false;
            self.wake_consumed = false;
        }
        self.last_point = point;

        self.commit(request)
    }

    /// Emulates the hardware power button: sleeps an active device and wakes a
    /// suspended one. Suspending cancels any in-flight contact, so a finger
    /// still sliding afterwards cannot dispatch Moves to the sleeping app;
    /// the next press is consumed by the wake path in [`Host::pointer`].
    pub fn press_power(&mut self) -> Update {
        let target = if self.power.state() == PowerState::Suspended {
            PowerState::Active
        } else {
            PowerState::Suspended
        };
        if target == PowerState::Suspended {
            self.pointer_down = false;
            self.wake_consumed = false;
        }
        self.power.request(target);
        let request = self.dispatch(AppEvent::Power(target));
        self.commit(request)
    }

    /// Emulates the hardware back button.
    pub fn back(&mut self) -> Update {
        let request = self.dispatch(AppEvent::Back);
        self.commit(request)
    }

    /// Repaints regardless of dirty flags and requests a whole-panel refresh.
    pub fn force_full(&mut self) -> Update {
        self.commit(RefreshRequest::Full)
    }

    /// Sets the frontlight without the application initiating it, then notifies
    /// the application with [`AppEvent::Frontlight`] so its UI can follow.
    pub fn set_frontlight(&mut self, level: FrontlightLevel) -> Update {
        self.frontlight.set_level(level);
        let actual = self.frontlight.level();
        let request = self.dispatch(AppEvent::Frontlight(actual));
        self.commit(request)
    }

    pub fn screen(&self) -> Size {
        self.screen
    }

    pub fn framebuffer(&self) -> &Framebuffer {
        &self.framebuffer
    }

    pub fn frontlight(&self) -> &F {
        &self.frontlight
    }

    pub fn power(&self) -> &P {
        &self.power
    }

    pub fn battery(&self) -> &B {
        &self.battery
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// Records that the last [`Update`] was presented *and* its completion
    /// was confirmed (`Display::wait()` returned Ok). Its damage is dropped.
    pub fn present_succeeded(&mut self) {
        self.pending = None;
    }

    /// Records that presenting the last [`Update`] failed. Its damage goes
    /// back into the damage queue (merged into the next commit), and a failed
    /// Full refresh upgrades the next refresh to Full.
    pub fn present_failed(&mut self) {
        if let Some(update) = self.pending.take() {
            if update.mode == Some(RefreshMode::Full) {
                self.force_full_next = true;
            }
            self.framebuffer.restore_damage(&update.damage);
        }
    }

    fn restore_pending(&mut self) {
        if let Some(update) = self.pending.take() {
            if update.mode == Some(RefreshMode::Full) {
                self.force_full_next = true;
            }
            self.framebuffer.restore_damage(&update.damage);
        }
    }

    fn commit(&mut self, request: RefreshRequest) -> Update {
        // Damage from a previous update the runner never confirmed is
        // re-queued before drawing, so it cannot be lost between commits.
        self.restore_pending();
        let request = if self.force_full_next && request.is_some() {
            self.force_full_next = false;
            RefreshRequest::Full
        } else {
            request
        };
        if !request.is_some() {
            return Update::default();
        }

        let started = Instant::now();
        self.draw_frame();
        let damage = self.framebuffer.take_damage();
        let mode = if request == RefreshRequest::Full {
            RefreshMode::Full
        } else {
            RefreshMode::Partial
        };
        self.stats.last_render_ms = started.elapsed().as_secs_f64() * 1000.0;

        if mode == RefreshMode::Partial && damage.is_empty() {
            return Update { mode: None, damage };
        }

        self.stats.frames += 1;
        match mode {
            RefreshMode::Full => self.stats.full += 1,
            RefreshMode::Partial => self.stats.partial += 1,
        }
        self.stats.last_damage_rects = damage.rects().len();
        self.stats.last_damage_pixels = if mode == RefreshMode::Full {
            self.screen.area()
        } else {
            damage.area()
        };

        let update = Update {
            mode: Some(mode),
            damage,
        };
        self.pending = Some(update.clone());
        update
    }

    fn dispatch(&mut self, event: AppEvent) -> RefreshRequest {
        let mut ctx = AppContext::new(
            self.screen,
            &self.theme,
            &mut self.frontlight,
            &mut self.power,
            &self.battery,
        );
        self.app.on_event(&mut ctx, event)
    }

    fn draw_frame(&mut self) {
        let ctx = AppContext::new(
            self.screen,
            &self.theme,
            &mut self.frontlight,
            &mut self.power,
            &self.battery,
        );
        self.app.draw(&ctx, &mut self.framebuffer);
    }
}

fn touch(phase: TouchPhase, point: Point) -> TouchEvent {
    TouchEvent {
        id: 0,
        phase,
        x: point.x,
        y: point.y,
    }
}

/// In-memory frontlight used by host-side backends.
#[derive(Debug, Default)]
pub struct MemoryFrontlight {
    level: FrontlightLevel,
}

impl Frontlight for MemoryFrontlight {
    fn level(&self) -> FrontlightLevel {
        self.level
    }

    fn set_level(&mut self, level: FrontlightLevel) {
        self.level = level;
    }
}

/// In-memory power state used by host-side backends.
#[derive(Debug, Default)]
pub struct MemoryPower {
    state: PowerState,
}

impl Power for MemoryPower {
    fn state(&self) -> PowerState {
        self.state
    }

    fn request(&mut self, state: PowerState) {
        self.state = state;
    }
}

/// Virtual battery for simulators and tests: 78% discharging by default.
#[derive(Debug)]
pub struct MemoryBattery {
    info: BatteryInfo,
}

impl Default for MemoryBattery {
    fn default() -> Self {
        Self {
            info: BatteryInfo::new(78, BatteryState::Discharging),
        }
    }
}

impl MemoryBattery {
    pub fn new(info: BatteryInfo) -> Self {
        Self { info }
    }

    pub fn set_info(&mut self, info: BatteryInfo) {
        self.info = info;
    }
}

impl Battery for MemoryBattery {
    fn info(&self) -> BatteryInfo {
        self.info
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kon_sdk::{
        AppContext, AppEvent, Button, ButtonEvent, ButtonStyle, Rect, RefreshRequest, TextStyle,
    };

    struct Clicker {
        button: Button,
        clicks: u32,
        dirty: bool,
        first: bool,
    }

    impl Clicker {
        fn new() -> Self {
            Self {
                button: Button::new("tap", ButtonStyle::Filled),
                clicks: 0,
                dirty: true,
                first: true,
            }
        }
    }

    impl App for Clicker {
        fn draw(&mut self, ctx: &AppContext<'_>, fb: &mut Framebuffer) {
            if !self.dirty {
                return;
            }
            if self.first {
                fb.clear(ctx.theme.background);
                self.first = false;
            }
            self.button.rect = Rect::new(20, 20, 200, 80);
            self.button.draw(fb, ctx.theme);
            fb.draw_text(
                20,
                160,
                &self.clicks.to_string(),
                TextStyle::sans(30),
                ctx.theme.text,
            );
            self.dirty = false;
        }

        fn on_event(&mut self, _ctx: &mut AppContext<'_>, event: AppEvent) -> RefreshRequest {
            match event {
                AppEvent::Touch(touch) => match self.button.handle(touch) {
                    ButtonEvent::Clicked => {
                        self.clicks += 1;
                        self.dirty = true;
                        RefreshRequest::Partial
                    }
                    ButtonEvent::Changed => {
                        self.dirty = true;
                        RefreshRequest::Partial
                    }
                    ButtonEvent::Ignored => RefreshRequest::None,
                },
                AppEvent::Power(PowerState::Active) | AppEvent::Frontlight(_) => {
                    self.dirty = true;
                    RefreshRequest::Full
                }
                AppEvent::Power(PowerState::Suspended) => {
                    self.button.cancel();
                    RefreshRequest::None
                }
                _ => RefreshRequest::None,
            }
        }
    }

    type TestHost = Host<Clicker, MemoryFrontlight, MemoryPower, MemoryBattery>;

    fn host() -> TestHost {
        Host::new(
            Clicker::new(),
            Size::new(400, 300),
            Theme::default(),
            MemoryFrontlight::default(),
            MemoryPower::default(),
            MemoryBattery::default(),
        )
    }

    #[test]
    fn start_draws_and_requests_a_full_refresh() {
        let mut host = host();
        let update = host.start();
        assert_eq!(update.mode, Some(RefreshMode::Full));
        assert_eq!(update.damage.area(), 400 * 300);
        assert_eq!(host.stats().frames, 1);
        assert_eq!(
            host.framebuffer().pixel(0, 0),
            Some(Theme::default().background)
        );
    }

    #[test]
    fn clicking_the_button_produces_a_small_partial_update() {
        let mut host = host();
        host.start();
        host.present_succeeded();
        let down = host.pointer(Point::new(100, 60), true);
        assert_eq!(down.mode, Some(RefreshMode::Partial));
        let up = host.pointer(Point::new(100, 60), false);
        assert_eq!(up.mode, Some(RefreshMode::Partial));
        assert!(up.damage.area() > 0);
        assert!(up.damage.area() < 400 * 300);
        assert_eq!(host.stats().partial, 2);
        assert_eq!(host.stats().full, 1);
    }

    #[test]
    fn idle_pointer_produces_no_update() {
        let mut host = host();
        host.start();
        host.present_succeeded();
        let update = host.pointer(Point::new(5, 5), false);
        assert!(update.is_empty());
        assert_eq!(host.stats().frames, 1);
    }

    #[test]
    fn power_button_toggles_suspension_and_wakes_on_touch() {
        let mut host = host();
        host.start();
        host.present_succeeded();
        host.press_power();
        assert_eq!(host.power().state(), PowerState::Suspended);
        let wake = host.pointer(Point::new(100, 60), true);
        assert_eq!(host.power().state(), PowerState::Active);
        assert!(wake.mode.is_some());
    }

    #[test]
    fn force_full_reports_the_whole_panel() {
        let mut host = host();
        host.start();
        host.present_succeeded();
        let update = host.force_full();
        assert_eq!(update.mode, Some(RefreshMode::Full));
        assert_eq!(host.stats().last_damage_pixels, 400 * 300);
    }

    #[test]
    fn external_frontlight_change_notifies_the_application() {
        let mut host = host();
        host.start();
        host.present_succeeded();
        let level = FrontlightLevel {
            white: 200,
            warm: 40,
        };
        let update = host.set_frontlight(level);
        assert_eq!(host.frontlight().level(), level);
        assert_eq!(update.mode, Some(RefreshMode::Full));
    }

    #[test]
    fn memory_devices_store_the_last_value() {
        let mut frontlight = MemoryFrontlight::default();
        frontlight.set_level(FrontlightLevel { white: 9, warm: 4 });
        assert_eq!(frontlight.level().warm, 4);
        let mut power = MemoryPower::default();
        power.request(PowerState::Idle);
        assert_eq!(power.state(), PowerState::Idle);
        let mut battery = MemoryBattery::default();
        assert_eq!(battery.info().percent, 78);
        battery.set_info(BatteryInfo::new(41, BatteryState::Charging));
        assert_eq!(battery.info().state, BatteryState::Charging);
    }

    #[test]
    fn failed_present_requeues_damage_for_the_next_commit() {
        let mut host = host();
        let _ = host.start();
        host.present_failed(); // start's Full was never presented
        let down = host.pointer(Point::new(100, 60), true);
        // The failed Full upgraded this refresh and covers the lost damage.
        assert_eq!(down.mode, Some(RefreshMode::Full));
        assert!(down.damage.area() >= 400 * 300 - 1);
    }

    #[test]
    fn unconfirmed_damage_is_restored_at_the_next_commit() {
        let mut host = host();
        let _ = host.start();
        host.present_succeeded();
        let down = host.pointer(Point::new(100, 60), true);
        assert_eq!(down.mode, Some(RefreshMode::Partial));
        let down_area = down.damage.area();
        assert!(down_area > 0 && down_area < 400 * 300);
        // Runner never confirms the Down present; the Up commit must still
        // carry the Down damage (merged), not lose it.
        let up = host.pointer(Point::new(100, 60), false);
        assert_eq!(up.mode, Some(RefreshMode::Partial));
        assert!(up.damage.area() >= down_area);
    }

    #[test]
    fn suspend_mid_press_cancels_the_contact() {
        let mut host = host();
        let _ = host.start();
        host.present_succeeded();
        let _ = host.pointer(Point::new(100, 60), true);
        host.present_succeeded();
        let _ = host.press_power(); // suspend mid-press
        host.present_succeeded();
        assert_eq!(host.power().state(), PowerState::Suspended);
        // Sliding while suspended must not dispatch Moves: the press is
        // consumed by the wake path (the app only redraws for Power(Active)).
        let slide = host.pointer(Point::new(120, 60), true);
        assert_eq!(host.power().state(), PowerState::Active);
        assert_eq!(slide.mode, Some(RefreshMode::Full)); // wake redraw only
                                                         // Releasing the consumed press produces no click...
        let _ = host.pointer(Point::new(120, 60), false);
        assert_eq!(host.app.clicks, 0);
        // ...and a fresh press/release still clicks exactly once.
        let _ = host.pointer(Point::new(100, 60), true);
        host.present_succeeded();
        let _ = host.pointer(Point::new(100, 60), false);
        assert_eq!(host.app.clicks, 1);
    }
}
