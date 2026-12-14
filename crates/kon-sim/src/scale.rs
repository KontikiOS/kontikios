//! Mouse-to-touch coordinate mapping.

use kon_hal::{Point, Size};

/// Maps a window coordinate to panel coordinates, clamping at the edges.
pub fn window_to_panel(window_pos: (f32, f32), window_size: (usize, usize), panel: Size) -> Point {
    let (x, y) = window_pos;
    let width = window_size.0.max(1) as f32;
    let height = window_size.1.max(1) as f32;
    Point::new(
        (x * panel.width as f32 / width)
            .round()
            .clamp(0.0, (panel.width.saturating_sub(1)) as f32) as i32,
        (y * panel.height as f32 / height)
            .round()
            .clamp(0.0, (panel.height.saturating_sub(1)) as f32) as i32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANEL: Size = Size::new(1872, 1404);

    #[test]
    fn maps_scaled_corners() {
        assert_eq!(
            window_to_panel((0.0, 0.0), (936, 702), PANEL),
            Point::new(0, 0)
        );
        assert_eq!(
            window_to_panel((936.0, 702.0), (936, 702), PANEL),
            Point::new(1871, 1403)
        );
        assert_eq!(
            window_to_panel((468.0, 351.0), (936, 702), PANEL),
            Point::new(936, 702)
        );
    }

    #[test]
    fn clamps_out_of_range_coordinates() {
        assert_eq!(
            window_to_panel((-50.0, 9000.0), (936, 702), PANEL),
            Point::new(0, 1403)
        );
    }
}
