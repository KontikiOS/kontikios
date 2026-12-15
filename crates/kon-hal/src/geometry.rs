//! Pixel geometry shared by the renderer, UI and backends.

/// A point in panel coordinates. The origin is the top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// Panel dimensions in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub const fn area(self) -> usize {
        self.width as usize * self.height as usize
    }
}

/// An axis-aligned rectangle, with non-negative dimensions by convention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn from_size(size: Size) -> Self {
        // Saturate instead of wrapping for u32 sizes beyond i32 range.
        let w = if size.width > i32::MAX as u32 {
            i32::MAX
        } else {
            size.width as i32
        };
        let h = if size.height > i32::MAX as u32 {
            i32::MAX
        } else {
            size.height as i32
        };
        Self::new(0, 0, w, h)
    }

    pub const fn right(self) -> i32 {
        self.x.saturating_add(self.width)
    }

    pub const fn bottom(self) -> i32 {
        self.y.saturating_add(self.height)
    }

    pub const fn is_empty(self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    pub const fn contains(self, point: Point) -> bool {
        point.x >= self.x && point.y >= self.y && point.x < self.right() && point.y < self.bottom()
    }

    /// Returns true when `other` lies entirely inside `self`.
    pub fn contains_rect(self, other: Rect) -> bool {
        !other.is_empty()
            && other.x >= self.x
            && other.y >= self.y
            && other.right() <= self.right()
            && other.bottom() <= self.bottom()
    }

    pub fn intersects(self, other: Rect) -> bool {
        !self.intersect(other).is_empty()
    }

    /// Intersection, or an empty rectangle when the inputs do not overlap.
    pub fn intersect(self, other: Rect) -> Rect {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        Rect::new(x, y, (right - x).max(0), (bottom - y).max(0))
    }

    /// Smallest rectangle containing both inputs. Empty inputs are ignored.
    pub fn union(self, other: Rect) -> Rect {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let right = self.right().max(other.right());
        let bottom = self.bottom().max(other.bottom());
        Rect::new(x, y, right.saturating_sub(x), bottom.saturating_sub(y))
    }

    /// Shrinks the rectangle on every side, never going below zero.
    /// Arithmetic saturates at i32 extremes instead of overflowing.
    pub fn inset(self, amount: i32) -> Rect {
        Rect::new(
            self.x.saturating_add(amount),
            self.y.saturating_add(amount),
            self.width.saturating_sub(amount.saturating_mul(2)).max(0),
            self.height.saturating_sub(amount.saturating_mul(2)).max(0),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intersection_respects_edges() {
        let a = Rect::new(0, 0, 10, 10);
        let b = Rect::new(5, 5, 10, 10);
        assert_eq!(a.intersect(b), Rect::new(5, 5, 5, 5));
        assert!(a.intersects(b));
        assert!(!a.intersects(Rect::new(10, 0, 5, 5)));
    }

    #[test]
    fn containment_is_half_open() {
        let r = Rect::new(10, 20, 30, 40);
        assert!(r.contains(Point::new(10, 20)));
        assert!(r.contains(Point::new(39, 59)));
        assert!(!r.contains(Point::new(40, 59)));
        assert!(r.contains_rect(Rect::new(11, 21, 1, 1)));
        assert!(!r.contains_rect(r.inset(-1)));
    }

    #[test]
    fn union_ignores_empty_rects() {
        let r = Rect::new(1, 2, 3, 4);
        assert_eq!(r.union(Rect::default()), r);
        assert_eq!(Rect::default().union(r), r);
        assert_eq!(
            Rect::new(0, 0, 10, 10).union(Rect::new(20, 30, 5, 5)),
            Rect::new(0, 0, 25, 35)
        );
    }

    #[test]
    fn inset_clamps_at_zero() {
        assert_eq!(Rect::new(0, 0, 10, 10).inset(3), Rect::new(3, 3, 4, 4));
        assert!(Rect::new(0, 0, 4, 4).inset(3).is_empty());
    }
}
