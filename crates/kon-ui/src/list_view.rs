//! Scrollable list of text rows with tap activation.

use kon_hal::{Point, Rect, TouchEvent};
use kon_render::{measure_text, Framebuffer};

use crate::label::{Align, Label};
use crate::scroll::{ScrollEvent, ScrollView};
use crate::theme::Theme;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    pub title: String,
    pub subtitle: String,
    pub trailing: String,
    pub enabled: bool,
}

impl ListItem {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            subtitle: String::new(),
            trailing: String::new(),
            enabled: true,
        }
    }

    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = subtitle.into();
        self
    }

    pub fn with_trailing(mut self, trailing: impl Into<String>) -> Self {
        self.trailing = trailing.into();
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListEvent {
    Ignored,
    Changed,
    Activated(usize),
}

#[derive(Debug, Clone)]
pub struct ListView {
    pub rect: Rect,
    pub items: Vec<ListItem>,
    pub item_height: i32,
    pub selected: Option<usize>,
    scroll: ScrollView,
}

impl ListView {
    pub fn new(rect: Rect, item_height: i32) -> Self {
        let item_height = item_height.max(1);
        Self {
            rect,
            items: Vec::new(),
            item_height,
            selected: None,
            scroll: ScrollView::new(rect, 0),
        }
    }

    /// Effective row height. `item_height` is a public field, so the
    /// constructor's `>= 1` clamp is re-applied at every use site: direct
    /// assignment of 0 or a negative value degrades instead of dividing by
    /// zero.
    fn row_height(&self) -> i32 {
        self.item_height.max(1)
    }

    pub fn set_items(&mut self, items: Vec<ListItem>) {
        self.items = items;
        if self.selected.is_some_and(|index| index >= self.items.len()) {
            self.selected = None;
        }
        self.scroll
            .set_content_height((self.items.len() as i32).saturating_mul(self.row_height()));
    }

    pub fn set_rect(&mut self, rect: Rect) {
        self.rect = rect;
        self.scroll.set_rect(rect);
    }

    pub fn scroll_offset(&self) -> i32 {
        self.scroll.offset()
    }

    pub fn set_scroll_offset(&mut self, offset: i32) -> bool {
        self.scroll.set_offset(offset)
    }

    pub fn scroll_to_index(&mut self, index: usize) {
        if index >= self.items.len() {
            return;
        }
        let top = (index as i32).saturating_mul(self.row_height());
        let bottom = top.saturating_add(self.row_height());
        let viewport = self.rect.height;
        let offset = if top < self.scroll.offset() {
            top
        } else if bottom > self.scroll.offset() + viewport {
            bottom - viewport
        } else {
            self.scroll.offset()
        };
        self.scroll.set_offset(offset);
    }

    pub fn handle_touch(&mut self, event: TouchEvent) -> ListEvent {
        match self.scroll.handle_touch(event) {
            ScrollEvent::Ignored => ListEvent::Ignored,
            ScrollEvent::Changed => ListEvent::Changed,
            ScrollEvent::Tap(point) => self.activate_at(point),
        }
    }

    pub fn draw(&self, fb: &mut Framebuffer, theme: &Theme) {
        fb.fill_rect(self.rect, theme.background);
        fb.push_clip(self.rect);

        let offset = self.scroll.offset();
        let row_height = self.row_height();
        let first = (offset / row_height).max(0) as usize;
        let visible = (self.rect.height / row_height).max(1) as usize + 2;
        let text_right = self.rect.width - 40;

        for index in first..(first + visible).min(self.items.len()) {
            let item = &self.items[index];
            let top = self.rect.y + (index as i32).saturating_mul(row_height) - offset;
            let row = Rect::new(self.rect.x, top, self.rect.width, row_height);
            let selected = self.selected == Some(index);
            if selected {
                fb.fill_rect(row, theme.surface);
                fb.fill_rect(Rect::new(row.x, row.y, 8, row.height), theme.accent);
            }

            let text_color = if item.enabled {
                theme.text
            } else {
                theme.muted
            };
            let trailing_width = if item.trailing.is_empty() {
                0
            } else {
                measure_text(&item.trailing, theme.caption).width as i32 + 24
            };
            let title_width = (text_right - trailing_width - 24).max(0);

            if item.subtitle.is_empty() {
                Label::new(&item.title)
                    .with_style(theme.subheading)
                    .with_color(text_color)
                    .with_rect(Rect::new(row.x + 24, row.y, title_width, row.height))
                    .draw(fb, theme);
            } else {
                Label::new(&item.title)
                    .with_style(theme.subheading)
                    .with_color(text_color)
                    .with_rect(Rect::new(row.x + 24, row.y + 14, title_width, 42))
                    .draw(fb, theme);
                Label::new(&item.subtitle)
                    .with_style(theme.caption)
                    .with_color(theme.muted)
                    .with_rect(Rect::new(row.x + 24, row.y + 56, title_width, 34))
                    .draw(fb, theme);
            }

            if !item.trailing.is_empty() {
                Label::new(&item.trailing)
                    .with_style(theme.caption)
                    .with_color(theme.muted)
                    .with_align(Align::Right)
                    .with_rect(Rect::new(row.x + 24, row.y, row.width - 48, row.height))
                    .draw(fb, theme);
            }

            if index + 1 < self.items.len() {
                fb.fill_rect(
                    Rect::new(row.x + 24, row.bottom() - 1, row.width - 48, 1),
                    theme.surface,
                );
            }
        }
        fb.pop_clip();
        self.scroll.draw_scrollbar(fb, theme);
    }

    fn activate_at(&mut self, point: Point) -> ListEvent {
        if !self.rect.contains(point) {
            return ListEvent::Ignored;
        }
        let content_y = point.y - self.rect.y + self.scroll.offset();
        if content_y < 0 {
            return ListEvent::Ignored;
        }
        let index = (content_y / self.row_height()) as usize;
        let Some(item) = self.items.get(index) else {
            return ListEvent::Ignored;
        };
        if !item.enabled {
            return ListEvent::Ignored;
        }
        self.selected = Some(index);
        ListEvent::Activated(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kon_hal::TouchPhase;

    fn touch(phase: TouchPhase, x: i32, y: i32) -> TouchEvent {
        TouchEvent { id: 1, phase, x, y }
    }

    #[test]
    fn tap_activates_the_row_under_the_finger() {
        let mut list = ListView::new(Rect::new(0, 100, 400, 210), 100);
        list.set_items(vec![
            ListItem::new("One"),
            ListItem::new("Two"),
            ListItem::new("Three"),
        ]);
        list.handle_touch(touch(TouchPhase::Down, 50, 280));
        assert_eq!(
            list.handle_touch(touch(TouchPhase::Up, 50, 280)),
            ListEvent::Activated(1)
        );
        assert_eq!(list.selected, Some(1));
    }

    #[test]
    fn drag_scrolls_instead_of_activating() {
        let mut list = ListView::new(Rect::new(0, 0, 400, 200), 100);
        list.set_items((0..5).map(|i| ListItem::new(format!("Item {i}"))).collect());
        list.handle_touch(touch(TouchPhase::Down, 50, 150));
        assert_eq!(
            list.handle_touch(touch(TouchPhase::Move, 50, 80)),
            ListEvent::Changed
        );
        assert!(list.scroll_offset() > 0);
        assert_eq!(
            list.handle_touch(touch(TouchPhase::Up, 50, 80)),
            ListEvent::Changed
        );
    }

    #[test]
    fn scroll_to_index_keeps_rows_visible() {
        let mut list = ListView::new(Rect::new(0, 0, 400, 200), 100);
        list.set_items((0..8).map(|i| ListItem::new(format!("Item {i}"))).collect());
        list.scroll_to_index(7);
        assert_eq!(list.scroll_offset(), 600);
        list.scroll_to_index(0);
        assert_eq!(list.scroll_offset(), 0);
    }
}
