//! Stack and column layout helpers. All values are in panel pixels.

use kon_hal::Rect;

/// A vertical layout cursor with a fixed gap between rows.
#[derive(Debug, Clone, Copy)]
pub struct Stack {
    area: Rect,
    cursor: i32,
    gap: i32,
}

impl Stack {
    pub fn new(area: Rect, gap: i32) -> Self {
        Self {
            area,
            cursor: area.y,
            gap,
        }
    }

    /// Returns the next row, clamped to the remaining space.
    pub fn next(&mut self, height: i32) -> Rect {
        let height = height.max(0).min(self.remaining_height());
        let rect = Rect::new(self.area.x, self.cursor, self.area.width, height);
        self.cursor += height + self.gap;
        rect
    }

    /// Returns and consumes all remaining space.
    pub fn take_remaining(&mut self) -> Rect {
        let rect = Rect::new(
            self.area.x,
            self.cursor,
            self.area.width,
            self.remaining_height(),
        );
        self.cursor = self.area.bottom();
        rect
    }

    pub fn remaining_height(&self) -> i32 {
        (self.area.bottom() - self.cursor).max(0)
    }
}

/// Splits a row into proportional columns, distributing rounding remainder to
/// the last column so the result always fills `area.width`.
pub fn columns(area: Rect, weights: &[u32], gap: i32) -> Vec<Rect> {
    let count = weights.len();
    if count == 0 {
        return Vec::new();
    }
    let total_gap = gap.max(0) * (count.saturating_sub(1) as i32);
    let available = (area.width - total_gap).max(0);
    let total_weight: u32 = weights.iter().copied().sum::<u32>().max(1);

    let mut rects = Vec::with_capacity(count);
    let mut x = area.x;
    for (index, weight) in weights.iter().enumerate() {
        let width = if index + 1 == count {
            (area.right() - x).max(0)
        } else {
            available * (*weight as i32) / total_weight as i32
        };
        rects.push(Rect::new(x, area.y, width, area.height));
        x += width + gap.max(0);
    }
    rects
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_advances_and_clamps() {
        let mut stack = Stack::new(Rect::new(0, 10, 100, 50), 5);
        assert_eq!(stack.next(20), Rect::new(0, 10, 100, 20));
        assert_eq!(stack.next(20), Rect::new(0, 35, 100, 20));
        assert_eq!(stack.next(100), Rect::new(0, 60, 100, 0));
        assert_eq!(stack.remaining_height(), 0);
    }

    #[test]
    fn stack_take_remaining_uses_rest() {
        let mut stack = Stack::new(Rect::new(2, 4, 10, 30), 4);
        let _ = stack.next(10);
        assert_eq!(stack.take_remaining(), Rect::new(2, 18, 10, 16));
        assert_eq!(stack.remaining_height(), 0);
    }

    #[test]
    fn columns_fill_the_row_exactly() {
        let rects = columns(Rect::new(0, 0, 100, 10), &[1, 1, 2], 4);
        assert_eq!(rects.len(), 3);
        assert_eq!(rects[0].width + rects[1].width + rects[2].width + 8, 100);
        assert_eq!(rects[0].x, 0);
        assert_eq!(rects[2].right(), 100);
        assert_eq!(rects[2].width, 100 - rects[0].width - rects[1].width - 8);
    }

    #[test]
    fn columns_handles_empty_input() {
        assert!(columns(Rect::new(0, 0, 100, 10), &[], 4).is_empty());
    }

    #[test]
    fn columns_never_produce_negative_widths() {
        let rects = columns(Rect::new(0, 0, 10, 10), &[1, 1, 1], 24);
        assert!(rects.iter().all(|rect| rect.width >= 0));
    }
}
