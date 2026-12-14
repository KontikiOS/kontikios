//! KontikiOS demo reader: a small, fully event-driven E-Ink UI.
//!
//! Mouse clicks in the simulator are touch events. Only dirty widgets are
//! drawn, so control taps produce partial refreshes while page turns request a
//! full refresh (and can be switched to partial at runtime).

use kon_sdk::{
    columns, wrap_text, Align, App, AppContext, AppEvent, Button, ButtonEvent, ButtonStyle,
    Framebuffer, FrontlightLevel, Label, PowerState, Rect, RefreshRequest, Size, TextStyle, Theme,
    TouchEvent,
};

const MARGIN: i32 = 72;
const LINE_HEIGHT: i32 = 36;
const PAGE_LINES: usize = 22;
const PAGE_WIDTH: u32 = (1872 - 2 * MARGIN) as u32;
const BUTTON_COUNT: usize = 5;
const LIGHT_LEVELS: [u8; 4] = [0, 64, 128, 255];

const STORY: &str = "\
A reader is not a window onto a glowing feed. It is a page that stays still
while your attention moves. On an E-Ink panel the image is already printed;
the computer only asks the ink to change when something has actually changed.

KontikiOS treats that distinction as an architectural rule. Applications do not
run an animation loop. They receive a touch, decide what changed, draw only the
dirty rectangle, and state whether the panel should do a small local update or
a full refresh.

The simulator you are looking at is deliberately boring. It owns a grayscale
framebuffer the size of the Kon-Tiki 2 panel, draws with a tiny bitmap font,
maps the mouse to a single touch contact, and sends the same damage rectangles
to a display backend that a real device would receive.

Tap Next or Previous to turn a page. The page turn asks for a full refresh,
which clears the accumulated residue of text and controls. Tap Refresh to
switch between full and partial page turns, or Light to cycle the frontlight.

The display abstraction does not mention waveforms, VCOM, the stock sepdc ioctl
or the TC358762 bridge. Those details are real and important, but they belong to
the panel owner. An application should be portable from the simulator to a
DRM/KMS backend without knowing which one is underneath.

That is also why the SDK has no EPUB or PDF parser. A format parser is a large,
separately testable component. It returns a sequence of characters or an image;
the reader lays it out, the renderer produces grayscale pixels, and the backend
decides how to put those pixels on glass.

Partial refresh is a budget, not a promise. A panel may promote a partial
request to a full one, limit the number of regions, or require alignment. The
HAL exposes the intent and the damage; the backend remains in charge of the
physical contract.

The demo keeps a persistent framebuffer. When a button is pressed, only that
button is painted again. When a page changes, the header, body and page counter
are painted again. The damage list follows the drawing calls, so the simulator
can show exactly which region the panel would be asked to update.

Dithering is a separate, explicit step. The application draws eight-bit
grayscale. If a backend needs one bit per pixel, a 4x4 ordered dither converts
the frame deterministically. The page progress bar in the header uses that
primitive to show how a gray fill becomes black and white dots.

Power is part of the same small contract. Tap Sleep and the application asks
the power manager to suspend, turns the frontlight off and paints a full-screen
sleep card. A touch wakes the device, restores the light and redraws the reader.

Nothing here is a waveform engine. The simulator does not simulate ghosting,
temperature bins, refresh latency or the optical response of the ED078KH4. It
tests the userspace architecture: application, SDK, renderer, HAL and input.

When the real display path is verified, the same application should keep
working. The backend becomes a compositor process that owns the panel, maps
damage to panel modes and reports completion. The simulator remains the fast
place to test layout and interaction without risking the hardware.

Reading is mostly waiting. A good E-Ink system spends most of its time not
changing the screen. The best refresh is the one the application never asks
for.

That is the whole prototype. A page, a few controls, a visible damage contract
and a display boundary simple enough to replace. The next chapters add a real
font stack, library sync, and hardware-backed refresh scheduling, but the
vertical slice should stay this small.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Previous,
    Next,
    Refresh,
    Light,
    Sleep,
}

const ACTIONS: [Action; BUTTON_COUNT] = [
    Action::Previous,
    Action::Next,
    Action::Refresh,
    Action::Light,
    Action::Sleep,
];

#[derive(Debug, Clone, Copy)]
struct Dirty {
    background: bool,
    header: bool,
    body: bool,
    status: bool,
    buttons: [bool; BUTTON_COUNT],
}

impl Dirty {
    const fn everything() -> Self {
        Self {
            background: true,
            header: true,
            body: true,
            status: true,
            buttons: [true; BUTTON_COUNT],
        }
    }

    fn any(self) -> bool {
        self.background
            || self.header
            || self.body
            || self.status
            || self.buttons.iter().any(|dirty| *dirty)
    }

    fn clear(&mut self) {
        *self = Self {
            background: false,
            header: false,
            body: false,
            status: false,
            buttons: [false; BUTTON_COUNT],
        };
    }
}

struct Layout {
    header: Rect,
    body: Rect,
    status: Rect,
    buttons: [Rect; BUTTON_COUNT],
}

fn compute_layout(screen: Size) -> Layout {
    let content = Rect::new(
        MARGIN,
        MARGIN,
        screen.width as i32 - 2 * MARGIN,
        screen.height as i32 - 2 * MARGIN,
    );
    let header = Rect::new(content.x, content.y, content.width, 190);
    let status = Rect::new(content.x, content.bottom() - 196, content.width, 44);
    let body_y = header.bottom() + 40;
    let body = Rect::new(
        content.x,
        body_y,
        content.width,
        (status.y - 40 - body_y).max(0),
    );
    let row = Rect::new(content.x, content.bottom() - 112, content.width, 112);
    let column_rects = columns(row, &[6, 6, 11, 7, 5], 24);

    Layout {
        header,
        body,
        status,
        buttons: [
            column_rects[0],
            column_rects[1],
            column_rects[2],
            column_rects[3],
            column_rects[4],
        ],
    }
}

fn paginate(text: &str) -> Vec<Vec<String>> {
    // Source lines are hard-wrapped for readability; reflow each paragraph
    // before the layout wraps it to the panel width.
    let reflowed = text
        .split("\n\n")
        .map(|paragraph| {
            paragraph
                .lines()
                .map(str::trim)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let wrapped = wrap_text(&reflowed, PAGE_WIDTH, TextStyle::sans(30));
    let mut pages: Vec<Vec<String>> = wrapped
        .chunks(PAGE_LINES)
        .map(|chunk| chunk.to_vec())
        .collect();
    if pages.is_empty() {
        pages.push(Vec::new());
    }
    pages
}

pub struct DemoApp {
    pages: Vec<Vec<String>>,
    page: usize,
    full_refresh: bool,
    sleeping: bool,
    saved_light: FrontlightLevel,
    dirty: Dirty,
    buttons: [Button; BUTTON_COUNT],
}

impl Default for DemoApp {
    fn default() -> Self {
        Self::new()
    }
}

impl DemoApp {
    pub fn new() -> Self {
        Self {
            pages: paginate(STORY),
            page: 0,
            full_refresh: false,
            sleeping: false,
            saved_light: FrontlightLevel::OFF,
            dirty: Dirty::everything(),
            buttons: [
                Button::new("< Prev", ButtonStyle::Outline),
                Button::new("Next >", ButtonStyle::Filled),
                Button::new("Refresh: Partial", ButtonStyle::Outline),
                Button::new("Light: 0%", ButtonStyle::Outline),
                Button::new("Sleep", ButtonStyle::Outline),
            ],
        }
    }

    fn sync_labels(&mut self, level: FrontlightLevel) {
        self.buttons[0].enabled = self.page > 0;
        self.buttons[1].enabled = self.page + 1 < self.pages.len();
        self.buttons[2].label = if self.full_refresh {
            String::from("Refresh: Full")
        } else {
            String::from("Refresh: Partial")
        };
        self.buttons[3].label = format!("Light: {}%", level.percent());
    }

    fn activate(&mut self, action: Action, ctx: &mut AppContext<'_>) -> RefreshRequest {
        match action {
            Action::Previous => {
                if self.page == 0 {
                    return RefreshRequest::Partial;
                }
                self.page -= 1;
                self.page_changed()
            }
            Action::Next => {
                if self.page + 1 >= self.pages.len() {
                    return RefreshRequest::Partial;
                }
                self.page += 1;
                self.page_changed()
            }
            Action::Refresh => {
                self.full_refresh = !self.full_refresh;
                self.dirty.status = true;
                self.dirty.buttons[2] = true;
                RefreshRequest::Partial
            }
            Action::Light => {
                let current = ctx.frontlight.white;
                let next = LIGHT_LEVELS
                    .iter()
                    .copied()
                    .find(|level| *level > current)
                    .unwrap_or(LIGHT_LEVELS[0]);
                ctx.set_frontlight(FrontlightLevel {
                    white: next,
                    warm: next / 3,
                });
                self.dirty.status = true;
                self.dirty.buttons[3] = true;
                RefreshRequest::Partial
            }
            Action::Sleep => {
                self.sleep(ctx);
                RefreshRequest::Full
            }
        }
    }

    fn sleep(&mut self, ctx: &mut AppContext<'_>) {
        self.sleeping = true;
        self.saved_light = ctx.frontlight;
        ctx.set_frontlight(FrontlightLevel::OFF);
        ctx.request_power(PowerState::Suspended);
        self.dirty = Dirty::everything();
    }

    fn page_changed(&mut self) -> RefreshRequest {
        self.dirty.header = true;
        self.dirty.body = true;
        self.dirty.status = true;
        self.dirty.buttons[0] = true;
        self.dirty.buttons[1] = true;
        if self.full_refresh {
            RefreshRequest::Full
        } else {
            RefreshRequest::Partial
        }
    }

    fn draw_header(&self, fb: &mut Framebuffer, layout: &Layout, theme: &Theme) {
        let header = layout.header;
        fb.fill_rect(header, theme.background);

        Label::new("KONTIKIOS / NATIVE READER")
            .with_style(theme.caption)
            .with_color(theme.muted)
            .with_rect(Rect::new(header.x, header.y, header.width, 32))
            .draw(fb, theme);
        Label::new("The Quiet Screen")
            .with_style(theme.heading)
            .with_rect(Rect::new(header.x, header.y + 36, header.width, 66))
            .draw(fb, theme);
        Label::new("A prototype reading surface for grayscale glass")
            .with_style(theme.body)
            .with_color(theme.muted)
            .with_rect(Rect::new(header.x, header.y + 108, header.width, 40))
            .draw(fb, theme);
        Label::new(format!("{} / {}", self.page + 1, self.pages.len()))
            .with_style(theme.subheading)
            .with_align(Align::Right)
            .with_rect(Rect::new(header.x, header.y + 44, header.width, 56))
            .draw(fb, theme);

        let track = Rect::new(header.x, header.bottom() - 26, header.width, 14);
        fb.fill_rect(track, theme.surface);
        let filled = track.width * (self.page + 1) as i32 / self.pages.len() as i32;
        if filled > 0 {
            fb.fill_rect_dithered(
                Rect::new(track.x, track.y, filled, track.height),
                theme.muted,
            );
        }
        fb.stroke_rect(track, 2, theme.border);
    }

    fn draw_body(&self, fb: &mut Framebuffer, layout: &Layout, theme: &Theme) {
        fb.fill_rect(layout.body, theme.background);
        for (index, line) in self.pages[self.page].iter().enumerate() {
            let y = layout.body.y + index as i32 * LINE_HEIGHT;
            if y + LINE_HEIGHT > layout.body.bottom() {
                break;
            }
            fb.draw_text(layout.body.x, y, line, theme.body, theme.text);
        }

        let footer_rule = Rect::new(
            layout.body.x,
            layout.body.bottom() + 16,
            layout.body.width,
            2,
        );
        fb.fill_rect(footer_rule, theme.surface);
    }

    fn draw_status(
        &self,
        fb: &mut Framebuffer,
        layout: &Layout,
        theme: &Theme,
        light: FrontlightLevel,
    ) {
        fb.fill_rect(layout.status, theme.background);
        let mode = if self.full_refresh { "FULL" } else { "PARTIAL" };
        let left = format!(
            "PAGE {} OF {} | {} REFRESH | LIGHT {}%",
            self.page + 1,
            self.pages.len(),
            mode,
            light.percent()
        );
        Label::new(left)
            .with_style(theme.caption)
            .with_color(theme.muted)
            .with_rect(Rect::new(
                layout.status.x,
                layout.status.y,
                layout.status.width / 2,
                layout.status.height,
            ))
            .draw(fb, theme);
        Label::new("1872 x 1404 | GRAY8")
            .with_style(theme.caption)
            .with_color(theme.muted)
            .with_align(Align::Right)
            .with_rect(layout.status)
            .draw(fb, theme);
    }

    fn draw_sleep(&self, fb: &mut Framebuffer, screen: Size, theme: &Theme) {
        fb.clear(14);
        let center = Rect::new(0, screen.height as i32 / 2 - 120, screen.width as i32, 240);
        fb.draw_text_centered(
            center,
            "SLEEPING",
            TextStyle::sans_bold(96),
            theme.on_accent,
        );
        let hint = Rect::new(0, screen.height as i32 / 2 + 120, screen.width as i32, 48);
        fb.draw_text_centered(hint, "Tap anywhere to wake", theme.body, theme.muted);
    }
}

impl App for DemoApp {
    fn draw(&mut self, ctx: &AppContext<'_>, fb: &mut Framebuffer) {
        if self.sleeping {
            if self.dirty.any() {
                self.draw_sleep(fb, ctx.screen, ctx.theme);
                self.dirty.clear();
            }
            return;
        }

        if !self.dirty.any() {
            return;
        }

        self.sync_labels(ctx.frontlight);
        let layout = compute_layout(ctx.screen);
        for (button, rect) in self.buttons.iter_mut().zip(layout.buttons) {
            button.rect = rect;
        }

        if self.dirty.background {
            fb.clear(ctx.theme.background);
        }
        if self.dirty.header {
            self.draw_header(fb, &layout, ctx.theme);
        }
        if self.dirty.body {
            self.draw_body(fb, &layout, ctx.theme);
        }
        if self.dirty.status {
            self.draw_status(fb, &layout, ctx.theme, ctx.frontlight);
        }
        for (index, button) in self.buttons.iter().enumerate() {
            if self.dirty.buttons[index] {
                button.draw(fb, ctx.theme);
            }
        }

        self.dirty.clear();
    }

    fn on_event(&mut self, ctx: &mut AppContext<'_>, event: AppEvent) -> RefreshRequest {
        match event {
            AppEvent::Power(PowerState::Active) if self.sleeping => {
                self.sleeping = false;
                ctx.set_frontlight(self.saved_light);
                self.dirty = Dirty::everything();
                RefreshRequest::Full
            }
            AppEvent::Power(PowerState::Suspended) if !self.sleeping => {
                self.sleep(ctx);
                RefreshRequest::Full
            }
            AppEvent::Power(_) => RefreshRequest::None,
            AppEvent::Frontlight(level) => {
                if self.sleeping {
                    return RefreshRequest::None;
                }
                self.dirty.status = true;
                self.dirty.buttons[3] = true;
                self.buttons[3].label = format!("Light: {}%", level.percent());
                RefreshRequest::Partial
            }
            AppEvent::Back if !self.sleeping => self.activate(Action::Previous, ctx),
            AppEvent::Back => RefreshRequest::None,
            AppEvent::Touch(touch) => self.handle_touch(ctx, touch),
        }
    }
}

impl DemoApp {
    fn handle_touch(&mut self, ctx: &mut AppContext<'_>, touch: TouchEvent) -> RefreshRequest {
        if self.sleeping {
            return RefreshRequest::None;
        }

        let mut request = RefreshRequest::None;
        for (index, action) in ACTIONS.iter().enumerate() {
            match self.buttons[index].handle(touch) {
                ButtonEvent::Ignored => {}
                ButtonEvent::Changed => {
                    self.dirty.buttons[index] = true;
                    request = request.merge(RefreshRequest::Partial);
                }
                ButtonEvent::Clicked => {
                    self.dirty.buttons[index] = true;
                    request = request.merge(self.activate(*action, ctx));
                }
            }
        }
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kon_sdk::{Battery, BatteryInfo, BatteryState, Frontlight, Power, TouchPhase};

    struct TestFrontlight(FrontlightLevel);
    struct TestPower(PowerState);
    struct TestBattery(BatteryInfo);

    impl Default for TestBattery {
        fn default() -> Self {
            Self(BatteryInfo::new(78, BatteryState::Discharging))
        }
    }

    impl Battery for TestBattery {
        fn info(&self) -> BatteryInfo {
            self.0
        }
    }

    impl Frontlight for TestFrontlight {
        fn level(&self) -> FrontlightLevel {
            self.0
        }
        fn set_level(&mut self, level: FrontlightLevel) {
            self.0 = level;
        }
    }

    impl Power for TestPower {
        fn state(&self) -> PowerState {
            self.0
        }
        fn request(&mut self, state: PowerState) {
            self.0 = state;
        }
    }

    fn context<'a>(
        theme: &'a Theme,
        frontlight: &'a mut TestFrontlight,
        power: &'a mut TestPower,
        battery: &'a TestBattery,
    ) -> AppContext<'a> {
        AppContext::new(Size::new(1872, 1404), theme, frontlight, power, battery)
    }

    fn touch(phase: TouchPhase, rect: Rect) -> TouchEvent {
        TouchEvent {
            id: 1,
            phase,
            x: rect.x + rect.width / 2,
            y: rect.y + rect.height / 2,
        }
    }

    fn click(
        app: &mut DemoApp,
        index: usize,
        theme: &Theme,
        frontlight: &mut TestFrontlight,
        power: &mut TestPower,
        battery: &TestBattery,
    ) -> RefreshRequest {
        let rect = app.buttons[index].rect;
        {
            let mut ctx = context(theme, frontlight, power, battery);
            let request = app.on_event(&mut ctx, AppEvent::Touch(touch(TouchPhase::Down, rect)));
            assert_eq!(request, RefreshRequest::Partial);
        }
        let mut ctx = context(theme, frontlight, power, battery);
        app.on_event(&mut ctx, AppEvent::Touch(touch(TouchPhase::Up, rect)))
    }

    #[test]
    fn next_button_turns_the_page() {
        let theme = Theme::default();
        let mut frontlight = TestFrontlight(FrontlightLevel::OFF);
        let mut power = TestPower(PowerState::Active);
        let battery = TestBattery::default();
        let mut app = DemoApp::new();
        let mut fb = Framebuffer::new(Size::new(1872, 1404));

        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }
        let request = click(&mut app, 1, &theme, &mut frontlight, &mut power, &battery);
        assert_eq!(app.page, 1);
        assert_eq!(request, RefreshRequest::Partial);
    }

    #[test]
    fn light_button_only_damages_its_control_and_status() {
        let theme = Theme::default();
        let mut frontlight = TestFrontlight(FrontlightLevel::OFF);
        let mut power = TestPower(PowerState::Active);
        let battery = TestBattery::default();
        let mut app = DemoApp::new();
        let mut fb = Framebuffer::new(Size::new(1872, 1404));
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }
        fb.take_damage();

        let request = click(&mut app, 3, &theme, &mut frontlight, &mut power, &battery);
        assert_eq!(request, RefreshRequest::Partial);
        assert_eq!(frontlight.0.white, 64);
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }
        let damage = fb.take_damage().area();
        assert!(damage > 0);
        assert!(damage < 300_000, "light tap damaged {damage} pixels");
    }

    #[test]
    fn light_button_cycles_from_the_actual_hardware_level() {
        let theme = Theme::default();
        let mut frontlight = TestFrontlight(FrontlightLevel {
            white: 200,
            warm: 60,
        });
        let mut power = TestPower(PowerState::Active);
        let battery = TestBattery::default();
        let mut app = DemoApp::new();
        let mut fb = Framebuffer::new(Size::new(1872, 1404));
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }

        click(&mut app, 3, &theme, &mut frontlight, &mut power, &battery);
        assert_eq!(frontlight.0.white, 255);

        click(&mut app, 3, &theme, &mut frontlight, &mut power, &battery);
        assert_eq!(frontlight.0.white, 0);
    }

    #[test]
    fn sleep_and_wake_restore_state_and_repaint_the_panel() {
        let theme = Theme::default();
        let mut frontlight = TestFrontlight(FrontlightLevel::OFF);
        let mut power = TestPower(PowerState::Active);
        let battery = TestBattery::default();
        let mut app = DemoApp::new();
        let mut fb = Framebuffer::new(Size::new(1872, 1404));
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }

        click(&mut app, 3, &theme, &mut frontlight, &mut power, &battery);
        assert_eq!(frontlight.0.white, 64);

        let request = click(&mut app, 4, &theme, &mut frontlight, &mut power, &battery);
        assert_eq!(request, RefreshRequest::Full);
        assert!(app.sleeping);
        assert_eq!(power.0, PowerState::Suspended);
        assert_eq!(frontlight.0, FrontlightLevel::OFF);

        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }
        assert_eq!(fb.pixel(0, 0), Some(14));
        assert_eq!(fb.take_damage().area(), 1872 * 1404);

        let request = {
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.on_event(&mut ctx, AppEvent::Power(PowerState::Active))
        };
        assert_eq!(request, RefreshRequest::Full);
        assert!(!app.sleeping);
        assert_eq!(frontlight.0.white, 64);

        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }
        assert_eq!(fb.pixel(0, 0), Some(theme.background));
    }

    #[test]
    fn hardware_back_returns_to_the_previous_page() {
        let theme = Theme::default();
        let mut frontlight = TestFrontlight(FrontlightLevel::OFF);
        let mut power = TestPower(PowerState::Active);
        let battery = TestBattery::default();
        let mut app = DemoApp::new();
        let mut fb = Framebuffer::new(Size::new(1872, 1404));
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }
        click(&mut app, 1, &theme, &mut frontlight, &mut power, &battery);
        assert_eq!(app.page, 1);

        let request = {
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.on_event(&mut ctx, AppEvent::Back)
        };
        assert_eq!(request, RefreshRequest::Partial);
        assert_eq!(app.page, 0);
    }

    #[test]
    fn hardware_power_event_suspends_the_reader() {
        let theme = Theme::default();
        let mut frontlight = TestFrontlight(FrontlightLevel::OFF);
        let mut power = TestPower(PowerState::Active);
        let battery = TestBattery::default();
        let mut app = DemoApp::new();
        let mut fb = Framebuffer::new(Size::new(1872, 1404));
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }

        let request = {
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.on_event(&mut ctx, AppEvent::Power(PowerState::Suspended))
        };
        assert_eq!(request, RefreshRequest::Full);
        assert!(app.sleeping);
        assert_eq!(power.0, PowerState::Suspended);
    }

    #[test]
    fn full_refresh_toggle_applies_to_page_turns() {
        let theme = Theme::default();
        let mut frontlight = TestFrontlight(FrontlightLevel::OFF);
        let mut power = TestPower(PowerState::Active);
        let battery = TestBattery::default();
        let mut app = DemoApp::new();
        let mut fb = Framebuffer::new(Size::new(1872, 1404));
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }

        let request = click(&mut app, 2, &theme, &mut frontlight, &mut power, &battery);
        assert_eq!(request, RefreshRequest::Partial);
        assert!(app.full_refresh);

        let request = click(&mut app, 1, &theme, &mut frontlight, &mut power, &battery);
        assert_eq!(request, RefreshRequest::Full);
    }

    #[test]
    fn pagination_keeps_content_and_limits_lines() {
        let pages = paginate(STORY);
        assert!(pages.len() > 1);
        assert!(pages.iter().all(|page| page.len() <= PAGE_LINES));
        assert!(pages[0]
            .iter()
            .any(|line| line.contains("A reader is not a window")));
    }

    #[test]
    fn layout_buttons_stay_inside_the_panel() {
        let layout = compute_layout(Size::new(1872, 1404));
        assert!(layout.body.bottom() < layout.status.y);
        assert!(layout.status.bottom() < layout.buttons[0].y);
        for rect in layout.buttons {
            assert!(rect.x >= MARGIN);
            assert!(rect.right() <= 1872 - MARGIN);
            assert_eq!(rect.height, 112);
        }
    }
}
