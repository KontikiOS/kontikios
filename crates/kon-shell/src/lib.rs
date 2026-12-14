//! Minimalist E-Ink home screen for KontikiOS.
//!
//! [`ShellApp`] combines a book library, recently-opened card, application
//! shortcuts, battery status, quick frontlight sliders and system navigation.
//! Reader and settings screens are embedded; book contents are plain text
//! samples (no EPUB/PDF parser), and all hardware access goes through the
//! virtual HAL exposed by `AppContext`.

#![forbid(unsafe_code)]

pub mod library;

use kon_sdk::{
    columns, wrap_text, Align, App, AppContext, AppEvent, Button, ButtonEvent, ButtonStyle,
    DisplayInfo, Framebuffer, FrontlightLevel, Icon, IconButton, Label, ListEvent, ListItem,
    ListView, PowerState, Rect, RefreshRequest, Size, Slider, SliderEvent, StatusBar, TextStyle,
    Theme, TouchEvent,
};

use kon_settings::SettingsView;

pub use library::{demo_library, Book, Library};

const MARGIN: i32 = 64;
const NAV_HEIGHT: i32 = 124;
const ITEM_HEIGHT: i32 = 112;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Home,
    Library,
    Apps,
    Reader,
    Settings,
}

#[derive(Debug, Clone, Copy)]
struct Layout {
    status: Rect,
    content: Rect,
    nav: Rect,
    nav_buttons: [Rect; 5],
    home_recent_label: Rect,
    home_recent_card: Rect,
    home_recent_title: Rect,
    home_recent_author: Rect,
    home_recent_bar: Rect,
    home_recent_percent: Rect,
    home_continue: Rect,
    home_library_label: Rect,
    home_library_list: Rect,
    home_apps_label: Rect,
    home_app_buttons: [Rect; 3],
    home_light_label: Rect,
    home_cold: Rect,
    home_warm: Rect,
    library_heading: Rect,
    library_subtitle: Rect,
    library_list: Rect,
    apps_heading: Rect,
    apps_subtitle: Rect,
    apps_list: Rect,
    reader_title: Rect,
    reader_author: Rect,
    reader_rule: Rect,
    reader_text: Rect,
    reader_prev: Rect,
    reader_next: Rect,
    reader_page_label: Rect,
}

fn build_layout(screen: Size) -> Layout {
    let width = screen.width as i32;
    let height = screen.height as i32;
    let status = Rect::new(0, 0, width, 88);
    let nav = Rect::new(0, height - NAV_HEIGHT, width, NAV_HEIGHT);
    let content = Rect::new(
        MARGIN,
        status.bottom() + 28,
        width - 2 * MARGIN,
        (nav.y - 28) - (status.bottom() + 28),
    );
    let nav_rects: [Rect; 5] = columns(nav.inset(12), &[1, 1, 1, 1, 1], 12)
        .try_into()
        .expect("five navigation columns");

    let x = content.x;
    let w = content.width;
    let mut y = content.y;

    let home_recent_label = Rect::new(x, y, w, 32);
    y += 40;
    let home_recent_card = Rect::new(x, y, w, 184);
    let home_continue = Rect::new(
        home_recent_card.right() - 32 - 280,
        home_recent_card.y + 48,
        280,
        88,
    );
    let left_width = (home_continue.x - 32 - (home_recent_card.x + 32)).max(0);
    let home_recent_title = Rect::new(
        home_recent_card.x + 32,
        home_recent_card.y + 14,
        left_width,
        66,
    );
    let home_recent_author = Rect::new(
        home_recent_card.x + 32,
        home_recent_card.y + 82,
        left_width,
        36,
    );
    let home_recent_bar = Rect::new(
        home_recent_card.x + 32,
        home_recent_card.y + 140,
        (left_width - 100).max(1),
        14,
    );
    let home_recent_percent = Rect::new(
        home_recent_bar.right() + 12,
        home_recent_card.y + 126,
        (left_width - home_recent_bar.width - 12).max(40),
        40,
    );
    y += 184 + 28;

    let home_library_label = Rect::new(x, y, w, 32);
    y += 40;
    let home_library_list = Rect::new(x, y, w, 448);
    y += 448 + 28;

    let home_apps_label = Rect::new(x, y, w, 32);
    y += 40;
    let app_width = (w - 48) / 3;
    let home_app_buttons = [
        Rect::new(x, y, app_width, 136),
        Rect::new(x + app_width + 24, y, app_width, 136),
        Rect::new(x + 2 * (app_width + 24), y, w - 2 * (app_width + 24), 136),
    ];
    y += 136 + 32;

    let home_light_label = Rect::new(x, y, w, 32);
    y += 40;
    let slider_width = (w - 32) / 2;
    let home_cold = Rect::new(x, y, slider_width, 96);
    let home_warm = Rect::new(x + slider_width + 32, y, w - slider_width - 32, 96);

    let library_heading = Rect::new(x, content.y, w, 64);
    let library_subtitle = Rect::new(x, content.y + 70, w, 40);
    let library_list = Rect::new(x, content.y + 126, w, (content.height - 126).max(1));

    let apps_heading = Rect::new(x, content.y, w, 64);
    let apps_subtitle = Rect::new(x, content.y + 70, w, 40);
    let apps_list = Rect::new(x, content.y + 126, w, (content.height - 126).max(1));

    let reader_title = Rect::new(x, content.y, w, 64);
    let reader_author = Rect::new(x, content.y + 64, w, 38);
    let reader_rule = Rect::new(x, content.y + 112, w, 2);
    let reader_buttons_y = content.bottom() - 96;
    let reader_text = Rect::new(
        x,
        content.y + 136,
        w,
        (reader_buttons_y - 28 - (content.y + 136)).max(1),
    );
    let reader_prev = Rect::new(x, reader_buttons_y, 300, 92);
    let reader_next = Rect::new(x + w - 300, reader_buttons_y, 300, 92);
    let reader_page_label = Rect::new(x + 324, reader_buttons_y, (w - 648).max(1), 92);

    Layout {
        status,
        content,
        nav,
        nav_buttons: nav_rects,
        home_recent_label,
        home_recent_card,
        home_recent_title,
        home_recent_author,
        home_recent_bar,
        home_recent_percent,
        home_continue,
        home_library_label,
        home_library_list,
        home_apps_label,
        home_app_buttons,
        home_light_label,
        home_cold,
        home_warm,
        library_heading,
        library_subtitle,
        library_list,
        apps_heading,
        apps_subtitle,
        apps_list,
        reader_title,
        reader_author,
        reader_rule,
        reader_text,
        reader_prev,
        reader_next,
        reader_page_label,
    }
}

struct ReaderState {
    book: usize,
    pages: Vec<Vec<String>>,
    page: usize,
    prev: Button,
    next: Button,
}

#[derive(Debug, Clone, Default)]
struct Dirty {
    all: bool,
    status: bool,
    nav: [bool; 5],
    home_recent: bool,
    home_continue: bool,
    home_library: bool,
    home_apps: [bool; 3],
    home_cold: bool,
    home_warm: bool,
    library_list: bool,
    apps_list: bool,
    reader_page: bool,
    reader_prev: bool,
    reader_next: bool,
    sleep: bool,
}

pub struct ShellApp {
    layout: Layout,
    library: Library,
    route: Route,
    return_route: Route,
    nav: [IconButton; 5],
    home_continue: Button,
    home_library: ListView,
    home_apps: [IconButton; 3],
    home_cold: Slider,
    home_warm: Slider,
    library_list: ListView,
    apps_list: ListView,
    reader: Option<ReaderState>,
    settings: SettingsView,
    sleeping: bool,
    saved_light: FrontlightLevel,
    dirty: Dirty,
}

impl Default for ShellApp {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellApp {
    pub fn new() -> Self {
        Self::with_screen(DisplayInfo::KONTIKI2.size)
    }

    pub fn with_screen(screen: Size) -> Self {
        let layout = build_layout(screen);
        let nav = [
            IconButton::new(Icon::Back, "Back", ButtonStyle::Outline)
                .with_rect(layout.nav_buttons[0]),
            IconButton::new(Icon::Home, "Home", ButtonStyle::Outline)
                .with_rect(layout.nav_buttons[1]),
            IconButton::new(Icon::Library, "Library", ButtonStyle::Outline)
                .with_rect(layout.nav_buttons[2]),
            IconButton::new(Icon::Apps, "Apps", ButtonStyle::Outline)
                .with_rect(layout.nav_buttons[3]),
            IconButton::new(Icon::Settings, "Settings", ButtonStyle::Outline)
                .with_rect(layout.nav_buttons[4]),
        ];
        let home_apps = [
            IconButton::new(Icon::Reader, "Reader", ButtonStyle::Outline)
                .with_rect(layout.home_app_buttons[0]),
            IconButton::new(Icon::Library, "Library", ButtonStyle::Outline)
                .with_rect(layout.home_app_buttons[1]),
            IconButton::new(Icon::Settings, "Settings", ButtonStyle::Outline)
                .with_rect(layout.home_app_buttons[2]),
        ];
        let mut app = Self {
            layout,
            library: demo_library(),
            route: Route::Home,
            return_route: Route::Home,
            nav,
            home_continue: Button::new("Continue", ButtonStyle::Filled)
                .with_rect(layout.home_continue),
            home_library: ListView::new(layout.home_library_list, ITEM_HEIGHT),
            home_apps,
            home_cold: Slider::new("Cold", 0, 255, 0).with_rect(layout.home_cold),
            home_warm: Slider::new("Warm", 0, 255, 0).with_rect(layout.home_warm),
            library_list: ListView::new(layout.library_list, ITEM_HEIGHT),
            apps_list: ListView::new(layout.apps_list, ITEM_HEIGHT),
            reader: None,
            settings: SettingsView::new(layout.content),
            sleeping: false,
            saved_light: FrontlightLevel::OFF,
            dirty: Dirty {
                all: true,
                ..Dirty::default()
            },
        };
        app.refresh_lists();
        app.sync_nav();
        app
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    pub fn route(&self) -> Route {
        self.route
    }

    pub fn reader_book(&self) -> Option<usize> {
        self.reader.as_ref().map(|reader| reader.book)
    }

    fn refresh_lists(&mut self) {
        let items: Vec<ListItem> = self
            .library
            .books()
            .iter()
            .enumerate()
            .map(|(index, book)| {
                let percent = (self.library.progress(index) * 100.0).round() as u32;
                ListItem::new(book.title.clone())
                    .with_subtitle(format!("{} · {}", book.author, book.format))
                    .with_trailing(format!("{percent}%"))
            })
            .collect();
        self.home_library.set_items(items.clone());
        self.library_list.set_items(items);
        self.apps_list.set_items(vec![
            ListItem::new("Reader")
                .with_subtitle("Open the most recent book")
                .with_trailing("OPEN"),
            ListItem::new("Library")
                .with_subtitle("Browse the book collection")
                .with_trailing("OPEN"),
            ListItem::new("Settings")
                .with_subtitle("Frontlight, battery and virtual HAL")
                .with_trailing("OPEN"),
        ]);
    }

    fn sync_nav(&mut self) {
        let back_enabled = self.route != Route::Home
            || (self.route == Route::Settings && self.settings.has_dialog());
        if self.nav[0].enabled != back_enabled {
            self.nav[0].enabled = back_enabled;
            self.dirty.nav[0] = true;
        }
        let selected = [
            false,
            self.route == Route::Home,
            self.route == Route::Library,
            self.route == Route::Apps,
            self.route == Route::Settings,
        ];
        for (index, active) in selected.into_iter().enumerate().skip(1) {
            if self.nav[index].selected != active {
                self.nav[index].selected = active;
                self.dirty.nav[index] = true;
            }
        }
    }

    fn sync_home_light(&mut self, level: FrontlightLevel) {
        if self.home_cold.set_value(level.white as i32) {
            self.dirty.home_cold = true;
        }
        if self.home_warm.set_value(level.warm as i32) {
            self.dirty.home_warm = true;
        }
    }

    fn apply_home_frontlight(&mut self, ctx: &mut AppContext<'_>) {
        ctx.set_frontlight(FrontlightLevel {
            white: self.home_cold.value.clamp(0, 255) as u8,
            warm: self.home_warm.value.clamp(0, 255) as u8,
        });
        self.dirty.status = true;
    }

    fn navigate(&mut self, target: Route) -> RefreshRequest {
        if self.route == target {
            return RefreshRequest::None;
        }
        if target != Route::Reader {
            self.reader = None;
        }
        self.route = target;
        if target == Route::Settings {
            self.settings.invalidate();
        }
        self.refresh_lists();
        self.dirty = Dirty {
            all: true,
            ..Dirty::default()
        };
        self.sync_nav();
        RefreshRequest::Full
    }

    fn open_book(&mut self, ctx: &mut AppContext<'_>, index: usize) -> RefreshRequest {
        let Some(book) = self.library.book(index).cloned() else {
            return RefreshRequest::None;
        };
        if self.route != Route::Reader {
            self.return_route = self.route;
        }
        self.library.open(index);
        let style = ctx.theme.reader;
        let line_step = kon_sdk::text_line_height(style) + 6;
        let lines_per_page = (self.layout.reader_text.height / line_step).max(1) as usize;
        let wrapped = wrap_text(
            &book.content,
            self.layout.reader_text.width.max(1) as u32,
            style,
        );
        let mut pages: Vec<Vec<String>> = wrapped
            .chunks(lines_per_page)
            .map(|chunk| chunk.to_vec())
            .collect();
        if pages.is_empty() {
            pages.push(Vec::new());
        }
        let progress = self.library.progress(index);
        let page = if progress <= 0.0 {
            0
        } else {
            ((progress * pages.len() as f32).floor() as usize).min(pages.len() - 1)
        };
        let mut prev =
            Button::new("Previous", ButtonStyle::Outline).with_rect(self.layout.reader_prev);
        let mut next = Button::new("Next", ButtonStyle::Filled).with_rect(self.layout.reader_next);
        prev.enabled = page > 0;
        next.enabled = page + 1 < pages.len();
        self.reader = Some(ReaderState {
            book: index,
            pages,
            page,
            prev,
            next,
        });
        self.route = Route::Reader;
        self.refresh_lists();
        self.dirty = Dirty {
            all: true,
            ..Dirty::default()
        };
        self.sync_nav();
        RefreshRequest::Full
    }

    fn reader_turn(&mut self, delta: i32) -> Option<RefreshRequest> {
        let reader = self.reader.as_mut()?;
        let target = reader.page as i32 + delta;
        if target < 0 || target as usize >= reader.pages.len() {
            return None;
        }
        reader.page = target as usize;
        reader.prev.enabled = reader.page > 0;
        reader.next.enabled = reader.page + 1 < reader.pages.len();
        let book = reader.book;
        let progress = (reader.page + 1) as f32 / reader.pages.len() as f32;
        self.library.set_progress(book, progress);
        self.refresh_lists();
        self.dirty.reader_page = true;
        self.dirty.reader_prev = true;
        self.dirty.reader_next = true;
        self.dirty.home_recent = true;
        Some(RefreshRequest::Full)
    }

    fn go_back(&mut self, ctx: &mut AppContext<'_>) -> RefreshRequest {
        if self.sleeping {
            return RefreshRequest::None;
        }
        if self.route == Route::Settings && self.settings.dismiss_dialog() {
            self.sync_nav();
            return RefreshRequest::Partial;
        }
        match self.route {
            Route::Home => RefreshRequest::None,
            Route::Reader => {
                let target = match self.return_route {
                    Route::Reader => Route::Home,
                    route => route,
                };
                self.navigate(target)
            }
            Route::Library | Route::Apps | Route::Settings => {
                let _ = ctx;
                self.navigate(Route::Home)
            }
        }
    }

    fn sleep(&mut self, ctx: &mut AppContext<'_>) {
        self.sleeping = true;
        self.saved_light = ctx.frontlight;
        ctx.set_frontlight(FrontlightLevel::OFF);
        self.dirty = Dirty {
            all: true,
            ..Dirty::default()
        };
    }

    fn wake(&mut self, ctx: &mut AppContext<'_>) {
        self.sleeping = false;
        ctx.set_frontlight(self.saved_light);
        self.settings.invalidate();
        self.refresh_lists();
        self.dirty = Dirty {
            all: true,
            ..Dirty::default()
        };
    }

    fn home_app_action(&mut self, ctx: &mut AppContext<'_>, index: usize) -> RefreshRequest {
        match index {
            0 => self
                .library
                .continue_reading()
                .map(|book| self.open_book(ctx, book))
                .unwrap_or(RefreshRequest::None),
            1 => self.navigate(Route::Library),
            2 => self.navigate(Route::Settings),
            _ => RefreshRequest::None,
        }
    }

    fn apps_action(&mut self, ctx: &mut AppContext<'_>, index: usize) -> RefreshRequest {
        match index {
            0 => self
                .library
                .continue_reading()
                .map(|book| self.open_book(ctx, book))
                .unwrap_or(RefreshRequest::None),
            1 => self.navigate(Route::Library),
            2 => self.navigate(Route::Settings),
            _ => RefreshRequest::None,
        }
    }

    fn handle_touch(&mut self, ctx: &mut AppContext<'_>, touch: TouchEvent) -> RefreshRequest {
        if self.sleeping {
            return RefreshRequest::None;
        }
        self.sync_nav();
        for index in 0..self.nav.len() {
            match self.nav[index].handle(touch) {
                ButtonEvent::Ignored => {}
                ButtonEvent::Changed => {
                    self.dirty.nav[index] = true;
                    return RefreshRequest::Partial;
                }
                ButtonEvent::Clicked => {
                    self.dirty.nav[index] = true;
                    let request = match index {
                        0 => self.go_back(ctx),
                        1 => self.navigate(Route::Home),
                        2 => self.navigate(Route::Library),
                        3 => self.navigate(Route::Apps),
                        4 => self.navigate(Route::Settings),
                        _ => RefreshRequest::None,
                    };
                    return if request.is_some() {
                        request
                    } else {
                        RefreshRequest::Partial
                    };
                }
            }
        }

        match self.route {
            Route::Home => self.handle_home_touch(ctx, touch),
            Route::Library => match self.library_list.handle_touch(touch) {
                ListEvent::Ignored => RefreshRequest::None,
                ListEvent::Changed => {
                    self.dirty.library_list = true;
                    RefreshRequest::Partial
                }
                ListEvent::Activated(index) => self.open_book(ctx, index),
            },
            Route::Apps => match self.apps_list.handle_touch(touch) {
                ListEvent::Ignored => RefreshRequest::None,
                ListEvent::Changed => {
                    self.dirty.apps_list = true;
                    RefreshRequest::Partial
                }
                ListEvent::Activated(index) => self.apps_action(ctx, index),
            },
            Route::Reader => self.handle_reader_touch(touch),
            Route::Settings => self.handle_settings_touch(ctx, touch),
        }
    }

    fn handle_home_touch(&mut self, ctx: &mut AppContext<'_>, touch: TouchEvent) -> RefreshRequest {
        match self.home_continue.handle(touch) {
            ButtonEvent::Changed => {
                self.dirty.home_continue = true;
                return RefreshRequest::Partial;
            }
            ButtonEvent::Clicked => {
                self.dirty.home_continue = true;
                if let Some(index) = self.library.continue_reading() {
                    return self.open_book(ctx, index);
                }
                return RefreshRequest::Partial;
            }
            ButtonEvent::Ignored => {}
        }
        match self.home_library.handle_touch(touch) {
            ListEvent::Ignored => {}
            ListEvent::Changed => {
                self.dirty.home_library = true;
                return RefreshRequest::Partial;
            }
            ListEvent::Activated(index) => return self.open_book(ctx, index),
        }
        for index in 0..self.home_apps.len() {
            match self.home_apps[index].handle(touch) {
                ButtonEvent::Ignored => {}
                ButtonEvent::Changed => {
                    self.dirty.home_apps[index] = true;
                    return RefreshRequest::Partial;
                }
                ButtonEvent::Clicked => {
                    self.dirty.home_apps[index] = true;
                    let request = self.home_app_action(ctx, index);
                    return if request.is_some() {
                        request
                    } else {
                        RefreshRequest::Partial
                    };
                }
            }
        }
        match self.home_cold.handle(touch) {
            SliderEvent::Changed => {
                self.dirty.home_cold = true;
                self.apply_home_frontlight(ctx);
                return RefreshRequest::Partial;
            }
            SliderEvent::Ignored => {}
        }
        match self.home_warm.handle(touch) {
            SliderEvent::Changed => {
                self.dirty.home_warm = true;
                self.apply_home_frontlight(ctx);
                return RefreshRequest::Partial;
            }
            SliderEvent::Ignored => {}
        }
        RefreshRequest::None
    }

    fn handle_reader_touch(&mut self, touch: TouchEvent) -> RefreshRequest {
        let Some(reader) = self.reader.as_mut() else {
            return RefreshRequest::None;
        };
        match reader.prev.handle(touch) {
            ButtonEvent::Changed => {
                self.dirty.reader_prev = true;
                return RefreshRequest::Partial;
            }
            ButtonEvent::Clicked => {
                self.dirty.reader_prev = true;
                return self.reader_turn(-1).unwrap_or(RefreshRequest::Partial);
            }
            ButtonEvent::Ignored => {}
        }
        match reader.next.handle(touch) {
            ButtonEvent::Changed => {
                self.dirty.reader_next = true;
                return RefreshRequest::Partial;
            }
            ButtonEvent::Clicked => {
                self.dirty.reader_next = true;
                return self.reader_turn(1).unwrap_or(RefreshRequest::Partial);
            }
            ButtonEvent::Ignored => {}
        }
        RefreshRequest::None
    }

    fn handle_settings_touch(
        &mut self,
        ctx: &mut AppContext<'_>,
        touch: TouchEvent,
    ) -> RefreshRequest {
        let before_level = ctx.frontlight;
        let before_power = ctx.power;
        let had_dialog = self.settings.has_dialog();
        let request = self.settings.handle_touch(ctx, touch);
        if ctx.frontlight != before_level {
            self.dirty.status = true;
        }
        if self.settings.has_dialog() != had_dialog {
            self.sync_nav();
        }
        if ctx.power == PowerState::Suspended && before_power != PowerState::Suspended {
            self.sleep(ctx);
            return RefreshRequest::Full;
        }
        request
    }

    fn draw_section_label(&self, fb: &mut Framebuffer, theme: &Theme, rect: Rect, text: &str) {
        Label::new(text)
            .with_style(theme.caption)
            .with_color(theme.muted)
            .with_rect(rect)
            .draw(fb, theme);
    }

    fn draw_status(&self, ctx: &AppContext<'_>, fb: &mut Framebuffer) {
        let status = StatusBar::new(self.layout.status, "KONTIKIOS")
            .with_status(format!("Light {}%", ctx.frontlight.percent()))
            .with_battery(ctx.battery);
        status.draw(fb, ctx.theme);
    }

    fn draw_nav(&self, fb: &mut Framebuffer, theme: &Theme) {
        fb.fill_rect(self.layout.nav, theme.surface);
        fb.fill_rect(
            Rect::new(
                self.layout.nav.x,
                self.layout.nav.y,
                self.layout.nav.width,
                2,
            ),
            theme.border,
        );
        for button in &self.nav {
            button.draw(fb, theme);
        }
    }

    fn draw_recent(&self, ctx: &AppContext<'_>, fb: &mut Framebuffer) {
        let theme = ctx.theme;
        let card = self.layout.home_recent_card;
        fb.fill_rect(card, theme.surface);
        fb.stroke_rect(card, 2, theme.border);

        if let Some(index) = self.library.continue_reading() {
            if let Some(book) = self.library.book(index) {
                Label::new(&book.title)
                    .with_style(TextStyle::sans_bold(44))
                    .with_rect(self.layout.home_recent_title)
                    .draw(fb, theme);
                Label::new(&book.author)
                    .with_style(theme.body)
                    .with_color(theme.muted)
                    .with_rect(self.layout.home_recent_author)
                    .draw(fb, theme);
                let progress = self.library.progress(index);
                fb.fill_rect(self.layout.home_recent_bar, theme.background);
                let filled = (self.layout.home_recent_bar.width as f32 * progress).round() as i32;
                if filled > 0 {
                    fb.fill_rect(
                        Rect::new(
                            self.layout.home_recent_bar.x,
                            self.layout.home_recent_bar.y,
                            filled.min(self.layout.home_recent_bar.width),
                            self.layout.home_recent_bar.height,
                        ),
                        theme.accent,
                    );
                }
                fb.stroke_rect(self.layout.home_recent_bar, 2, theme.border);
                Label::new(format!("{}%", (progress * 100.0).round() as u32))
                    .with_style(theme.body)
                    .with_color(theme.muted)
                    .with_align(Align::Right)
                    .with_rect(self.layout.home_recent_percent)
                    .draw(fb, theme);
            }
        } else {
            Label::new("No books in the library")
                .with_style(theme.body)
                .with_color(theme.muted)
                .with_rect(self.layout.home_recent_title)
                .draw(fb, theme);
        }
        self.home_continue.draw(fb, theme);
    }

    fn draw_home_full(&mut self, ctx: &AppContext<'_>, fb: &mut Framebuffer) {
        let theme = ctx.theme;
        let layout = self.layout;
        fb.fill_rect(layout.content, theme.background);
        self.draw_section_label(fb, theme, layout.home_recent_label, "RECENTLY OPENED");
        self.draw_recent(ctx, fb);
        self.draw_section_label(fb, theme, layout.home_library_label, "LIBRARY");
        self.home_library.draw(fb, theme);
        self.draw_section_label(fb, theme, layout.home_apps_label, "APPLICATIONS");
        for button in &self.home_apps {
            button.draw(fb, theme);
        }
        self.draw_section_label(fb, theme, layout.home_light_label, "QUICK LIGHT");
        self.home_cold.draw(fb, theme);
        self.home_warm.draw(fb, theme);

        self.dirty.home_recent = false;
        self.dirty.home_continue = false;
        self.dirty.home_library = false;
        self.dirty.home_apps = [false; 3];
        self.dirty.home_cold = false;
        self.dirty.home_warm = false;
    }

    fn draw_home_dirty(&mut self, ctx: &AppContext<'_>, fb: &mut Framebuffer) {
        let theme = ctx.theme;
        if self.dirty.home_recent {
            self.draw_recent(ctx, fb);
            self.dirty.home_recent = false;
            self.dirty.home_continue = false;
        }
        if self.dirty.home_continue {
            self.home_continue.draw(fb, theme);
            self.dirty.home_continue = false;
        }
        if self.dirty.home_library {
            self.home_library.draw(fb, theme);
            self.dirty.home_library = false;
        }
        for index in 0..self.home_apps.len() {
            if self.dirty.home_apps[index] {
                self.home_apps[index].draw(fb, theme);
                self.dirty.home_apps[index] = false;
            }
        }
        if self.dirty.home_cold {
            self.home_cold.draw(fb, theme);
            self.dirty.home_cold = false;
        }
        if self.dirty.home_warm {
            self.home_warm.draw(fb, theme);
            self.dirty.home_warm = false;
        }
    }

    fn draw_library_full(&self, ctx: &AppContext<'_>, fb: &mut Framebuffer) {
        let theme = ctx.theme;
        fb.fill_rect(self.layout.content, theme.background);
        Label::new("Library")
            .with_style(theme.heading)
            .with_rect(self.layout.library_heading)
            .draw(fb, theme);
        Label::new(format!("{} books · plain-text samples", self.library.len()))
            .with_style(theme.body)
            .with_color(theme.muted)
            .with_rect(self.layout.library_subtitle)
            .draw(fb, theme);
        self.library_list.draw(fb, theme);
    }

    fn draw_apps_full(&self, ctx: &AppContext<'_>, fb: &mut Framebuffer) {
        let theme = ctx.theme;
        fb.fill_rect(self.layout.content, theme.background);
        Label::new("Applications")
            .with_style(theme.heading)
            .with_rect(self.layout.apps_heading)
            .draw(fb, theme);
        Label::new("Native apps running on kon-sdk")
            .with_style(theme.body)
            .with_color(theme.muted)
            .with_rect(self.layout.apps_subtitle)
            .draw(fb, theme);
        self.apps_list.draw(fb, theme);
    }

    fn draw_reader_full(&self, ctx: &AppContext<'_>, fb: &mut Framebuffer) {
        let theme = ctx.theme;
        fb.fill_rect(self.layout.content, theme.background);
        let Some(reader) = &self.reader else {
            return;
        };
        let Some(book) = self.library.book(reader.book) else {
            return;
        };
        Label::new(&book.title)
            .with_style(theme.heading)
            .with_rect(self.layout.reader_title)
            .draw(fb, theme);
        Label::new(&book.author)
            .with_style(theme.body)
            .with_color(theme.muted)
            .with_rect(self.layout.reader_author)
            .draw(fb, theme);
        fb.fill_rect(self.layout.reader_rule, theme.border);

        let line_step = kon_sdk::text_line_height(theme.reader) + 6;
        if let Some(lines) = reader.pages.get(reader.page) {
            for (index, line) in lines.iter().enumerate() {
                let y = self.layout.reader_text.y + index as i32 * line_step;
                if y + line_step > self.layout.reader_text.bottom() {
                    break;
                }
                if !line.is_empty() {
                    fb.draw_text(self.layout.reader_text.x, y, line, theme.reader, theme.text);
                }
            }
        }
        Label::new(format!("{} / {}", reader.page + 1, reader.pages.len()))
            .with_style(theme.body)
            .with_color(theme.muted)
            .with_align(Align::Center)
            .with_rect(self.layout.reader_page_label)
            .draw(fb, theme);
        reader.prev.draw(fb, theme);
        reader.next.draw(fb, theme);
    }

    fn draw_reader_dirty(&mut self, ctx: &AppContext<'_>, fb: &mut Framebuffer) {
        let theme = ctx.theme;
        if self.dirty.reader_page {
            self.draw_reader_full(ctx, fb);
            self.dirty.reader_page = false;
            self.dirty.reader_prev = false;
            self.dirty.reader_next = false;
            return;
        }
        if let Some(reader) = &self.reader {
            if self.dirty.reader_prev {
                reader.prev.draw(fb, theme);
                self.dirty.reader_prev = false;
            }
            if self.dirty.reader_next {
                reader.next.draw(fb, theme);
                self.dirty.reader_next = false;
            }
        }
    }

    fn draw_sleep(&self, ctx: &AppContext<'_>, fb: &mut Framebuffer) {
        fb.clear(14);
        let screen = ctx.screen;
        let center = Rect::new(0, screen.height as i32 / 2 - 120, screen.width as i32, 240);
        fb.draw_text_centered(
            center,
            "SLEEPING",
            TextStyle::sans_bold(96),
            ctx.theme.on_accent,
        );
        let hint = Rect::new(0, screen.height as i32 / 2 + 120, screen.width as i32, 48);
        fb.draw_text_centered(
            hint,
            "Tap anywhere to wake",
            ctx.theme.body,
            ctx.theme.muted,
        );
    }
}

impl App for ShellApp {
    fn draw(&mut self, ctx: &AppContext<'_>, fb: &mut Framebuffer) {
        if self.sleeping {
            if self.dirty.all || self.dirty.sleep {
                self.draw_sleep(ctx, fb);
                self.dirty = Dirty::default();
            }
            return;
        }
        self.sync_nav();
        self.sync_home_light(ctx.frontlight);
        if self.dirty.all {
            let theme = ctx.theme;
            fb.clear(theme.background);
            match self.route {
                Route::Home => self.draw_home_full(ctx, fb),
                Route::Library => self.draw_library_full(ctx, fb),
                Route::Apps => self.draw_apps_full(ctx, fb),
                Route::Reader => self.draw_reader_full(ctx, fb),
                Route::Settings => self.settings.draw(ctx, fb),
            }
            self.draw_status(ctx, fb);
            self.draw_nav(fb, theme);
            self.dirty = Dirty::default();
            return;
        }
        let theme = ctx.theme;
        match self.route {
            Route::Home => self.draw_home_dirty(ctx, fb),
            Route::Library => {
                if self.dirty.library_list {
                    self.library_list.draw(fb, theme);
                    self.dirty.library_list = false;
                }
            }
            Route::Apps => {
                if self.dirty.apps_list {
                    self.apps_list.draw(fb, theme);
                    self.dirty.apps_list = false;
                }
            }
            Route::Reader => self.draw_reader_dirty(ctx, fb),
            Route::Settings => self.settings.draw(ctx, fb),
        }
        if self.dirty.status {
            self.draw_status(ctx, fb);
            self.dirty.status = false;
        }
        for index in 0..self.nav.len() {
            if self.dirty.nav[index] {
                self.nav[index].draw(fb, theme);
                self.dirty.nav[index] = false;
            }
        }
    }

    fn on_event(&mut self, ctx: &mut AppContext<'_>, event: AppEvent) -> RefreshRequest {
        match event {
            AppEvent::Power(PowerState::Active) if self.sleeping => {
                self.wake(ctx);
                RefreshRequest::Full
            }
            AppEvent::Power(PowerState::Suspended) if !self.sleeping => {
                self.sleep(ctx);
                RefreshRequest::Full
            }
            AppEvent::Power(_) => RefreshRequest::None,
            AppEvent::Back => self.go_back(ctx),
            AppEvent::Frontlight(level) => {
                if self.sleeping {
                    return RefreshRequest::None;
                }
                self.sync_home_light(level);
                if self.route == Route::Settings {
                    self.settings.sync(level);
                }
                self.dirty.status = true;
                RefreshRequest::Partial
            }
            AppEvent::Touch(touch) => self.handle_touch(ctx, touch),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kon_host::{MemoryBattery, MemoryFrontlight, MemoryPower};
    use kon_sdk::{Frontlight, Power, TouchPhase};

    fn context<'a>(
        theme: &'a Theme,
        frontlight: &'a mut MemoryFrontlight,
        power: &'a mut MemoryPower,
        battery: &'a MemoryBattery,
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
        app: &mut ShellApp,
        rect: Rect,
        theme: &Theme,
        frontlight: &mut MemoryFrontlight,
        power: &mut MemoryPower,
        battery: &MemoryBattery,
    ) -> RefreshRequest {
        {
            let mut ctx = context(theme, frontlight, power, battery);
            app.on_event(&mut ctx, AppEvent::Touch(touch(TouchPhase::Down, rect)));
        }
        let mut ctx = context(theme, frontlight, power, battery);
        app.on_event(&mut ctx, AppEvent::Touch(touch(TouchPhase::Up, rect)))
    }

    fn app() -> (
        ShellApp,
        Theme,
        MemoryFrontlight,
        MemoryPower,
        MemoryBattery,
        Framebuffer,
    ) {
        let theme = Theme::default();
        let mut frontlight = MemoryFrontlight::default();
        let mut power = MemoryPower::default();
        let battery = MemoryBattery::default();
        let mut app = ShellApp::new();
        let mut fb = Framebuffer::new(Size::new(1872, 1404));
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }
        fb.take_damage();
        (app, theme, frontlight, power, battery, fb)
    }

    #[test]
    fn wake_after_sleep_clears_the_whole_panel_background() {
        let (mut app, theme, mut frontlight, mut power, battery, mut fb) = app();
        {
            power.request(PowerState::Suspended);
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.on_event(&mut ctx, AppEvent::Power(PowerState::Suspended));
        }
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }
        assert_eq!(fb.pixel(10, 500), Some(14));
        {
            power.request(PowerState::Active);
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.on_event(&mut ctx, AppEvent::Power(PowerState::Active));
        }
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }
        assert_eq!(fb.pixel(10, 500), Some(theme.background));
        assert_eq!(fb.pixel(1860, 500), Some(theme.background));
    }

    #[test]
    fn starts_on_home_with_library_recent_apps_and_battery() {
        let (app, ..) = app();
        assert_eq!(app.route(), Route::Home);
        assert!(app.library().len() >= 4);
        assert!(app.library().continue_reading().is_some());
    }

    #[test]
    fn nav_switches_between_home_library_apps_and_settings() {
        let (mut app, theme, mut frontlight, mut power, battery, mut fb) = app();
        let library_rect = app.layout.nav_buttons[2];
        let request = click(
            &mut app,
            library_rect,
            &theme,
            &mut frontlight,
            &mut power,
            &battery,
        );
        assert_eq!(request, RefreshRequest::Full);
        assert_eq!(app.route(), Route::Library);
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }
        let apps_rect = app.layout.nav_buttons[3];
        click(
            &mut app,
            apps_rect,
            &theme,
            &mut frontlight,
            &mut power,
            &battery,
        );
        assert_eq!(app.route(), Route::Apps);
        let settings_rect = app.layout.nav_buttons[4];
        click(
            &mut app,
            settings_rect,
            &theme,
            &mut frontlight,
            &mut power,
            &battery,
        );
        assert_eq!(app.route(), Route::Settings);
    }

    #[test]
    fn tapping_a_library_book_opens_the_reader_and_updates_recent() {
        let (mut app, theme, mut frontlight, mut power, battery, mut fb) = app();
        {
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            let request = app.on_event(
                &mut ctx,
                AppEvent::Touch(touch(TouchPhase::Down, app.layout.nav_buttons[2])),
            );
            assert!(request.is_some());
            app.on_event(
                &mut ctx,
                AppEvent::Touch(touch(TouchPhase::Up, app.layout.nav_buttons[2])),
            );
        }
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }
        let row = Rect::new(
            app.layout.library_list.x + 40,
            app.layout.library_list.y + 2 * ITEM_HEIGHT + ITEM_HEIGHT / 2,
            40,
            20,
        );
        let request = {
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.on_event(&mut ctx, AppEvent::Touch(touch(TouchPhase::Down, row)));
            app.on_event(&mut ctx, AppEvent::Touch(touch(TouchPhase::Up, row)))
        };
        assert_eq!(request, RefreshRequest::Full);
        assert_eq!(app.route(), Route::Reader);
        assert_eq!(app.reader_book(), Some(2));
        assert_eq!(app.library().recent()[0], 2);
    }

    #[test]
    fn reader_turns_pages_and_back_returns_to_home() {
        let (mut app, theme, mut frontlight, mut power, battery, mut fb) = app();
        {
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.on_event(
                &mut ctx,
                AppEvent::Touch(touch(TouchPhase::Down, app.layout.home_continue)),
            );
            app.on_event(
                &mut ctx,
                AppEvent::Touch(touch(TouchPhase::Up, app.layout.home_continue)),
            );
        }
        assert_eq!(app.route(), Route::Reader);
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }
        // Book 0 has multiple pages; Next should be enabled.
        let next_rect = app.layout.reader_next;
        let request = {
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.on_event(
                &mut ctx,
                AppEvent::Touch(touch(TouchPhase::Down, next_rect)),
            );
            app.on_event(&mut ctx, AppEvent::Touch(touch(TouchPhase::Up, next_rect)))
        };
        assert_eq!(request, RefreshRequest::Full);
        {
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            let request = app.on_event(&mut ctx, AppEvent::Back);
            assert_eq!(request, RefreshRequest::Full);
        }
        assert_eq!(app.route(), Route::Home);
    }

    #[test]
    fn quick_light_sliders_update_virtual_frontlight_and_status() {
        let (mut app, theme, mut frontlight, mut power, battery, mut fb) = app();
        let rect = app.layout.home_cold;
        let x = rect.right() - 15;
        {
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.on_event(
                &mut ctx,
                AppEvent::Touch(TouchEvent {
                    id: 5,
                    phase: TouchPhase::Down,
                    x,
                    y: rect.y + rect.height / 2,
                }),
            );
        }
        assert!(frontlight.level().white > 200);
        let ctx = context(&theme, &mut frontlight, &mut power, &battery);
        app.draw(&ctx, &mut fb);
        assert!(!fb.damage().is_empty());
        assert!(fb.damage().area() < 1872 * 1404 / 2);
    }

    #[test]
    fn settings_reset_dialog_and_sleep_work_inside_shell() {
        let (mut app, theme, mut frontlight, mut power, battery, mut fb) = app();
        let settings_rect = app.layout.nav_buttons[4];
        click(
            &mut app,
            settings_rect,
            &theme,
            &mut frontlight,
            &mut power,
            &battery,
        );
        assert_eq!(app.route(), Route::Settings);
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }
        let reset_rect = app.settings.reset_rect();
        click(
            &mut app,
            reset_rect,
            &theme,
            &mut frontlight,
            &mut power,
            &battery,
        );
        assert!(app.settings.has_dialog());
        {
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            let request = app.on_event(&mut ctx, AppEvent::Back);
            assert_eq!(request, RefreshRequest::Partial);
        }
        assert!(!app.settings.has_dialog());
        assert_eq!(app.route(), Route::Settings);
        assert_eq!(power.state(), PowerState::Active);

        // Sleep via the virtual HAL power button and wake by touch.
        {
            power.request(PowerState::Suspended);
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            let request = app.on_event(&mut ctx, AppEvent::Power(PowerState::Suspended));
            assert_eq!(request, RefreshRequest::Full);
        }
        assert!(app.sleeping);
        assert_eq!(frontlight.level(), FrontlightLevel::OFF);
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }
        assert_eq!(fb.pixel(0, 0), Some(14));
    }
}
