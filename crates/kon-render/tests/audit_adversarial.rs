//! Adversarial offline tests added by the userspace audit
//! (branch `audit/userspace-final-v2`, candidate `2ad525e`).
//!
//! `#[ignore]` tests encode the *secure* expectation for defects confirmed
//! against the candidate; they FAIL when run explicitly:
//!
//! ```sh
//! cargo test -p kon-render --test audit_adversarial -- --ignored --nocapture
//! ```

use kon_hal::Rect;
use kon_render::{measure_text, TextStyle};

/// RND-09 (MEDIUM): `TextStyle::size` is an unbounded `u16` (font.rs:29-33).
/// `px()` only clamps the low end. Measuring at `u16::MAX` reports a
/// ~59k-wide glyph; rasterizing comparable sizes attempts multi-gigabyte
/// coverage allocations. Sizes must be clamped to a sane panel-scale bound.
#[test]
#[ignore = "RND-09: TextStyle size u16::MAX is not clamped (measure returns ~59k px)"]
fn huge_text_size_must_be_clamped() {
    let style = TextStyle::sans(u16::MAX);
    let size = measure_text("W", style);
    assert!(
        size.width <= 8192 && size.height <= 8192,
        "measured size {:?} is unbounded",
        size
    );
}

/// RND-13 (LOW): `Framebuffer::surface()` is `.expect()` on a dimension the
/// constructor accepted as legal (zero-size framebuffer). Degenerate sizes
/// must surface as an error, not panic the runner.
#[test]
#[ignore = "RND-13: zero-size Framebuffer::surface() panics via expect()"]
fn zero_size_framebuffer_surface_must_not_panic() {
    use kon_hal::Size;
    let fb = kon_render::Framebuffer::new(Size::new(0, 0));
    let _ = fb.surface(); // must not panic
}

/// RND-11 (LOW): `Rect::inset` does unchecked `x + amount` / `width - 2 *
/// amount` i32 arithmetic (geometry.rs:114-121). Near `i32::MAX` this panics
/// in debug and wraps in release; `right()`/`bottom()` already saturate.
/// `inset` must saturate likewise.
#[test]
#[ignore = "RND-11: Rect::inset overflows i32 near MAX instead of saturating"]
fn rect_inset_must_saturate() {
    let r = Rect::new(i32::MAX - 1, 0, 100, 100);
    let out = r.inset(10);
    assert_eq!(out.x, i32::MAX, "inset must saturate x, got {}", out.x);
}
