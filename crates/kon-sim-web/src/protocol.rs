//! Wire protocol between the Rust host and the browser simulator.
//!
//! Text frames carry small whitespace-separated control lines. Framebuffer
//! updates are binary frames so pixels never pass through JavaScript rendering
//! code, and only damaged regions are encoded.
//!
//! Server to client:
//! - `hello <width> <height>`
//! - `state <active|idle|suspended> <white> <warm> <battery> <battery-state>`
//! - `stats <refreshes> <full> <partial> <regions> <pixels> <render-ms> <mode>`
//! - binary patch: `u8 kind=1`, `u32 count`, rects (`i32 x, i32 y, u32 w, u32 h`),
//!   then each region's `Gray8` rows in order.
//!
//! Client to server:
//! - `pointer <x> <y> <0|1>`
//! - `power`, `back`, `full`
//! - `light <white> <warm>`

use kon_host::Stats;
use kon_sdk::{
    BatteryInfo, BatteryState, FrontlightLevel, Point, PowerState, Rect, RefreshMode, Size,
};

pub const PATCH_KIND: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Pointer { point: Point, down: bool },
    Power,
    Back,
    Full,
    Light(FrontlightLevel),
}

/// Describes which regions of `frame` a binary patch contains.
pub fn encode_patch(frame: &[u8], screen: Size, rects: &[Rect]) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + 4 + rects.len() * 16 + frame.len());
    out.push(PATCH_KIND);
    out.extend_from_slice(&(rects.len() as u32).to_be_bytes());
    for rect in rects {
        out.extend_from_slice(&rect.x.to_be_bytes());
        out.extend_from_slice(&rect.y.to_be_bytes());
        out.extend_from_slice(&(rect.width.max(0) as u32).to_be_bytes());
        out.extend_from_slice(&(rect.height.max(0) as u32).to_be_bytes());
    }
    for rect in rects {
        let clipped = rect.intersect(Rect::from_size(screen));
        for y in clipped.y..clipped.bottom() {
            let start = y as usize * screen.width as usize + clipped.x as usize;
            let end = start + clipped.width as usize;
            out.extend_from_slice(&frame[start..end]);
        }
    }
    out
}

pub fn hello(width: u32, height: u32) -> String {
    format!("hello {width} {height}")
}

pub fn state_line(power: PowerState, level: FrontlightLevel, battery: BatteryInfo) -> String {
    let power = match power {
        PowerState::Active => "active",
        PowerState::Idle => "idle",
        PowerState::Suspended => "suspended",
    };
    let battery_state = match battery.state {
        BatteryState::Discharging => "discharging",
        BatteryState::Charging => "charging",
        BatteryState::Full => "full",
    };
    format!(
        "state {power} {} {} {} {battery_state}",
        level.white,
        level.warm,
        battery.percent.min(100)
    )
}

pub fn stats_line(stats: Stats, mode: Option<RefreshMode>) -> String {
    let mode = match mode {
        Some(RefreshMode::Full) => "full",
        Some(RefreshMode::Partial) => "partial",
        None => "none",
    };
    format!(
        "stats {} {} {} {} {} {:.2} {}",
        stats.frames,
        stats.full,
        stats.partial,
        stats.last_damage_rects,
        stats.last_damage_pixels,
        stats.last_render_ms,
        mode
    )
}

pub fn parse_command(text: &str, screen: Size) -> Option<Command> {
    let mut parts = text.split_whitespace();
    let command = match parts.next()? {
        "pointer" => {
            let x = parts.next()?.parse::<i32>().ok()?;
            let y = parts.next()?.parse::<i32>().ok()?;
            let down = match parts.next()? {
                "1" => true,
                "0" => false,
                _ => return None,
            };
            Command::Pointer {
                point: Point::new(
                    x.clamp(0, screen.width as i32 - 1),
                    y.clamp(0, screen.height as i32 - 1),
                ),
                down,
            }
        }
        "power" => Command::Power,
        "back" => Command::Back,
        "full" => Command::Full,
        "light" => {
            let white = parts.next()?.parse().ok()?;
            let warm = parts.next()?.parse().ok()?;
            Command::Light(FrontlightLevel { white, warm })
        }
        _ => return None,
    };
    if parts.next().is_some() {
        return None;
    }
    Some(command)
}

#[cfg(test)]
mod tests {
    use super::*;
    const SCREEN: Size = Size::new(8, 4);

    #[test]
    fn patch_starts_with_kind_count_and_header_bytes() {
        let frame = [0u8; 32];
        let patch = encode_patch(&frame, SCREEN, &[Rect::new(2, 1, 3, 2)]);
        assert_eq!(patch[0], PATCH_KIND);
        assert_eq!(u32::from_be_bytes(patch[1..5].try_into().unwrap()), 1);
        assert_eq!(i32::from_be_bytes(patch[5..9].try_into().unwrap()), 2);
        assert_eq!(i32::from_be_bytes(patch[9..13].try_into().unwrap()), 1);
        assert_eq!(u32::from_be_bytes(patch[13..17].try_into().unwrap()), 3);
        assert_eq!(u32::from_be_bytes(patch[17..21].try_into().unwrap()), 2);
        assert_eq!(patch.len(), 21 + 6);
    }

    #[test]
    fn patch_clips_regions_to_the_panel() {
        let frame: Vec<u8> = (0..32).collect();
        let patch = encode_patch(&frame, SCREEN, &[Rect::new(-1, -1, 100, 100)]);
        assert_eq!(u32::from_be_bytes(patch[1..5].try_into().unwrap()), 1);
        assert_eq!(patch.len(), 21 + 32);
    }

    #[test]
    fn commands_are_strict_and_clamped() {
        assert_eq!(
            parse_command("pointer 999 999 1", SCREEN),
            Some(Command::Pointer {
                point: Point::new(7, 3),
                down: true
            })
        );
        assert_eq!(
            parse_command("light 255 0", SCREEN),
            Some(Command::Light(FrontlightLevel {
                white: 255,
                warm: 0
            }))
        );
        assert_eq!(parse_command("power", SCREEN), Some(Command::Power));
        assert_eq!(parse_command("power extra", SCREEN), None);
        assert_eq!(parse_command("exec rm -rf /", SCREEN), None);
        assert_eq!(parse_command("pointer 1 2", SCREEN), None);
        assert_eq!(parse_command("light 300 0", SCREEN), None);
    }

    #[test]
    fn status_lines_are_stable() {
        let stats = Stats {
            frames: 3,
            full: 1,
            partial: 2,
            last_render_ms: 1.5,
            last_damage_rects: 2,
            last_damage_pixels: 50,
        };
        assert_eq!(
            stats_line(stats, Some(RefreshMode::Partial)),
            "stats 3 1 2 2 50 1.50 partial"
        );
        assert_eq!(
            state_line(
                PowerState::Suspended,
                FrontlightLevel { white: 8, warm: 2 },
                BatteryInfo::new(78, BatteryState::Discharging),
            ),
            "state suspended 8 2 78 discharging"
        );
        assert_eq!(hello(8, 4), "hello 8 4");
    }
}
