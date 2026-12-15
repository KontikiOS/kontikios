//! Adversarial offline tests added by the userspace audit
//! (branch `audit/userspace-final-v2`, candidate `2ad525e`).
//!
//! `#[ignore]` tests encode the *secure* expectation for defects confirmed
//! against the candidate; they FAIL when run explicitly:
//!
//! ```sh
//! cargo test -p kon-ui --test audit_adversarial -- --ignored --nocapture
//! ```

use kon_hal::{Rect, Size};
use kon_render::Framebuffer;
use kon_ui::{Label, ListItem, ListView, Slider, Theme};

/// RND-08 (MEDIUM): `ListView::item_height` is a public field. The
/// constructor clamps it to >= 1 (list_view.rs:61-62), but direct assignment
/// `item_height = 0` reaches division by zero in `draw` (list_view.rs:124).
#[test]
#[ignore = "RND-08: ListView item_height=0 via pub field divides by zero in draw"]
fn list_view_zero_item_height_must_not_panic() {
    let mut fb = Framebuffer::new(Size::new(200, 200));
    let theme = Theme::default();
    let mut lv = ListView::new(Rect::new(0, 0, 200, 200), 40);
    lv.items.push(ListItem::new("one"));
    lv.item_height = 0; // pub field bypasses the constructor clamp
    lv.draw(&mut fb, &theme); // must clamp at use site, not panic
}

/// RND-08 (MEDIUM): `Slider::min/max` are public fields. The constructor
/// normalizes them, but `min > max` via direct assignment makes
/// `value.clamp(min, max)` panic in `set_value` (slider.rs:204).
#[test]
#[ignore = "RND-08: Slider min>max via pub fields panics in clamp()"]
fn slider_inverted_range_must_not_panic() {
    let mut s = Slider::new("level", 0, 100, 50);
    s.min = 10;
    s.max = 5; // pub fields bypass constructor normalization
    s.set_value(7); // must degrade (clamp/swap), not panic
    assert!(
        (5..=10).contains(&s.value),
        "value {} outside range",
        s.value
    );
}

/// RND-07 (MEDIUM): `Label::draw` never pushes a clip for its rect
/// (label.rs:56-71), unlike `Button::draw` (button.rs:81-83). Over-wide
/// text paints outside the widget and enters damage, so neighbours are
/// overdrawn and the spill region can stay stale until repainted.
#[test]
#[ignore = "RND-07: Label text spills outside its rect (no clip in Label::draw)"]
fn label_text_must_stay_inside_rect() {
    let mut fb = Framebuffer::new(Size::new(300, 80));
    fb.clear(255);
    fb.take_damage();
    let theme = Theme::default();
    let rect = Rect::new(0, 0, 60, 30);
    let label = Label::new("WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW").with_rect(rect);
    label.draw(&mut fb, &theme);
    for r in fb.damage().rects() {
        assert!(
            r.x >= rect.x
                && r.y >= rect.y
                && r.x + r.width <= rect.x + rect.width
                && r.y + r.height <= rect.y + rect.height,
            "damage rect {r:?} escapes label rect {rect:?}"
        );
    }
}
