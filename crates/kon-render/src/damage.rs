//! Dirty-region accumulation for partial refresh.

use kon_hal::Rect;

/// Keep the update list small enough for a panel protocol. When a frame
/// produces more regions than this, they are collapsed into their bounding box.
const MAX_RECTS: usize = 8;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Damage {
    rects: Vec<Rect>,
}

impl Damage {
    pub fn add(&mut self, rect: Rect) {
        if rect.is_empty() {
            return;
        }
        if self.rects.iter().any(|known| known.contains_rect(rect)) {
            return;
        }
        self.rects.retain(|known| !rect.contains_rect(*known));
        self.rects.push(rect);

        if self.rects.len() > MAX_RECTS {
            let mut bounds = self.rects[0];
            for rect in &self.rects[1..] {
                bounds = bounds.union(*rect);
            }
            self.rects.clear();
            self.rects.push(bounds);
        }
    }

    pub fn extend(&mut self, rects: impl IntoIterator<Item = Rect>) {
        for rect in rects {
            self.add(rect);
        }
    }

    pub fn rects(&self) -> &[Rect] {
        &self.rects
    }

    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    pub fn area(&self) -> usize {
        self.rects
            .iter()
            .map(|rect| (rect.width.max(0) as usize) * (rect.height.max(0) as usize))
            .sum()
    }

    pub fn clear(&mut self) {
        self.rects.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contained_rects_are_dropped() {
        let mut damage = Damage::default();
        damage.add(Rect::new(0, 0, 100, 100));
        damage.add(Rect::new(10, 10, 20, 20));
        assert_eq!(damage.rects(), &[Rect::new(0, 0, 100, 100)]);
    }

    #[test]
    fn supersets_replace_old_rects() {
        let mut damage = Damage::default();
        damage.add(Rect::new(10, 10, 20, 20));
        damage.add(Rect::new(0, 0, 100, 100));
        assert_eq!(damage.rects(), &[Rect::new(0, 0, 100, 100)]);
    }

    #[test]
    fn too_many_rects_collapse_to_bounds() {
        let mut damage = Damage::default();
        for i in 0..(MAX_RECTS + 1) {
            damage.add(Rect::new(i as i32 * 100, 0, 10, 10));
        }
        assert_eq!(damage.rects().len(), 1);
        assert_eq!(
            damage.rects()[0],
            Rect::new(0, 0, (MAX_RECTS as i32) * 100 + 10, 10)
        );
    }

    #[test]
    fn empty_rects_are_ignored_and_area_adds_up() {
        let mut damage = Damage::default();
        damage.add(Rect::default());
        assert!(damage.is_empty());
        damage.add(Rect::new(0, 0, 5, 5));
        damage.add(Rect::new(10, 0, 5, 5));
        assert_eq!(damage.area(), 50);
        damage.clear();
        assert!(damage.is_empty());
    }
}
