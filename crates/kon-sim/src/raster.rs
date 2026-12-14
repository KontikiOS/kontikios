//! Pure panel-to-window rasterization, kept separate from the window handle.

use kon_hal::{Rect, Size};

const DAMAGE_COLOR: u32 = 0x00E03030;
const DAMAGE_BORDER: usize = 2;

/// Samples the Gray8 panel into a `0RGB` buffer and optionally draws red
/// outlines around the damage rectangles. No window or GPU state is involved.
pub fn render(
    frame: &[u8],
    panel: Size,
    window_size: (usize, usize),
    scale: u32,
    damage: &[Rect],
    overlay: bool,
) -> Vec<u32> {
    let scale = scale.max(1) as usize;
    let half = scale / 2;
    let mut rgb = vec![0; window_size.0 * window_size.1];

    for window_y in 0..window_size.1 {
        let panel_y = (window_y * scale + half).min(panel.height as usize - 1);
        for window_x in 0..window_size.0 {
            let panel_x = (window_x * scale + half).min(panel.width as usize - 1);
            let gray = frame[panel_y * panel.width as usize + panel_x] as u32;
            rgb[window_y * window_size.0 + window_x] = (gray << 16) | (gray << 8) | gray;
        }
    }

    if overlay {
        for rect in damage {
            draw_overlay_rect(&mut rgb, window_size, scale, *rect);
        }
    }

    rgb
}

fn draw_overlay_rect(rgb: &mut [u32], window_size: (usize, usize), scale: usize, rect: Rect) {
    let width = window_size.0;
    let height = window_size.1;
    let x0 = ((rect.x.max(0) as usize) / scale).min(width.saturating_sub(1));
    let y0 = ((rect.y.max(0) as usize) / scale).min(height.saturating_sub(1));
    let x1 = ((rect.right().max(0) as usize).div_ceil(scale)).min(width);
    let y1 = ((rect.bottom().max(0) as usize).div_ceil(scale)).min(height);
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    for x in x0..x1 {
        for offset in 0..DAMAGE_BORDER {
            let top = y0 + offset;
            let bottom = y1.saturating_sub(1 + offset);
            if top < height {
                rgb[top * width + x] = DAMAGE_COLOR;
            }
            if bottom < height {
                rgb[bottom * width + x] = DAMAGE_COLOR;
            }
        }
    }
    for y in y0..y1 {
        for offset in 0..DAMAGE_BORDER {
            let left = x0 + offset;
            let right = x1.saturating_sub(1 + offset);
            if left < width {
                rgb[y * width + left] = DAMAGE_COLOR;
            }
            if right < width {
                rgb[y * width + right] = DAMAGE_COLOR;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gray_pixels_are_scaled_and_replicated_to_rgb() {
        let panel = Size::new(4, 1);
        let frame = vec![0, 10, 20, 30];
        let rgb = render(&frame, panel, (2, 1), 2, &[], false);
        assert_eq!(rgb, vec![0x000A_0A0A, 0x001E_1E1E]);
    }

    #[test]
    fn damage_overlay_only_touches_the_border() {
        let panel = Size::new(8, 8);
        let frame = vec![255; panel.area()];
        let rgb = render(&frame, panel, (4, 4), 2, &[Rect::new(0, 0, 4, 4)], true);
        assert_eq!(rgb[0], DAMAGE_COLOR);
        assert_eq!(rgb[3], 0x00FF_FFFF);
        assert_eq!(rgb[4], DAMAGE_COLOR);
        assert_eq!(rgb[15], 0x00FF_FFFF);
    }

    #[test]
    fn clipping_keeps_overlay_inside_the_window() {
        let panel = Size::new(4, 4);
        let frame = vec![255; panel.area()];
        let rgb = render(
            &frame,
            panel,
            (2, 2),
            2,
            &[Rect::new(-100, -100, 500, 500)],
            true,
        );
        assert_eq!(rgb.len(), 4);
        assert!(rgb.iter().all(|pixel| *pixel == DAMAGE_COLOR));
    }
}
