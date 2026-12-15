//! Adversarial offline tests added by the userspace audit
//! (branch `audit/userspace-final-v2`, candidate `2ad525e`).
//!
//! `#[ignore]` tests encode the *secure* expectation for defects confirmed
//! against the candidate; they FAIL when run explicitly:
//!
//! ```sh
//! cargo test -p kon-hal-linux --test audit_adversarial -- --ignored --nocapture
//! ```

use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use kon_hal::{Battery, Display, RefreshMode, Size, Surface};
use kon_hal_linux::display::{DrmCapabilities, DrmDisplay, DrmState, MockDrmBackend};
use kon_hal_linux::error::LinuxHalError;
use kon_hal_linux::input::{
    LinuxInputEvent, RawEvent, TouchConfig, TouchDecoder, ABS_MT_POSITION_X, ABS_MT_POSITION_Y,
    ABS_MT_SLOT, ABS_MT_TRACKING_ID, EV_ABS, EV_SYN, SYN_REPORT,
};
use kon_hal_linux::InputHub;
use kon_hal_linux::SysfsBattery;

fn abs(code: u16, value: i32) -> RawEvent {
    RawEvent::new(EV_ABS, code, value)
}
fn syn() -> RawEvent {
    RawEvent::new(EV_SYN, SYN_REPORT, 0)
}

/// HAL-01 (MEDIUM): an out-of-range `ABS_MT_SLOT` is silently ignored
/// (input.rs:247-251), so the following position events are applied to the
/// *previous* slot — corrupting an existing contact instead of dropping the
/// unknown one. A slot-count mismatch must drop the unknown contact's
/// updates, not redirect them.
#[test]
fn out_of_range_slot_must_not_corrupt_previous_contact() {
    let cfg = TouchConfig {
        max_slots: 2,
        ..TouchConfig::default()
    };
    let mut dec = TouchDecoder::new(cfg);

    // Contact 0 goes down at (100, 100).
    let mut evs = Vec::new();
    for e in [
        abs(ABS_MT_SLOT, 0),
        abs(ABS_MT_TRACKING_ID, 10),
        abs(ABS_MT_POSITION_X, 100),
        abs(ABS_MT_POSITION_Y, 100),
        syn(),
    ] {
        evs.extend(dec.push(e));
    }
    assert!(evs
        .iter()
        .any(|e| matches!(e, LinuxInputEvent::Touch(t) if t.x == 100 && t.y == 100)));

    // Kernel (or a misconfigured slot count) selects slot 99, then reports
    // a position. 99 >= max_slots: this must not move contact 0.
    let mut evs = Vec::new();
    for e in [
        abs(ABS_MT_SLOT, 99),
        abs(ABS_MT_TRACKING_ID, 11),
        abs(ABS_MT_POSITION_X, 500),
        abs(ABS_MT_POSITION_Y, 500),
        syn(),
    ] {
        evs.extend(dec.push(e));
    }
    assert!(
        !evs.iter()
            .any(|e| matches!(e, LinuxInputEvent::Touch(t) if t.x == 500 && t.y == 500)),
        "out-of-range slot position leaked onto existing contact: {evs:?}"
    );
}

/// HAL-04 (MEDIUM): "readable" battery attributes are probed with
/// `Path::exists()` (battery.rs:155-157), not by successful reads. An
/// existing-but-unreadable `capacity` parses as `None`, and that all-unknown
/// reading *overwrites the last-good cache* as a fresh reading
/// (battery.rs:119-123), destroying the stale fallback; `info()` then
/// reports `0% Discharging` for a battery last seen at 55%.
#[test]
#[cfg(unix)]
fn unreadable_capacity_must_serve_stale_last_good() {
    use std::os::unix::fs::PermissionsExt;

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let base = std::env::temp_dir().join(format!("kon-hal-linux-audit-bat-{nanos}"));
    let bat = base.join("bat");
    fs::create_dir_all(&bat).unwrap();
    fs::write(bat.join("type"), "Battery").unwrap();
    fs::write(bat.join("capacity"), "55").unwrap();
    fs::write(bat.join("status"), "Discharging").unwrap();

    let battery = SysfsBattery::discover(&base).unwrap();
    let first = battery.reading();
    assert_eq!(first.percent, Some(55));
    assert!(!first.stale);

    // Capacity still exists but can no longer be read (transient sysfs EIO
    // in production; EACCES here). Root ignores mode 000 — skip vacuously.
    let cap = bat.join("capacity");
    fs::set_permissions(&cap, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_to_string(&cap).is_ok() {
        let _ = fs::remove_dir_all(&base);
        return;
    }

    let second = battery.reading();
    let info = battery.info();
    let _ = fs::set_permissions(&cap, fs::Permissions::from_mode(0o644));
    let _ = fs::remove_dir_all(&base);

    assert_eq!(
        second.percent,
        Some(55),
        "last-good percent must be served (stale) when a fresh read fails"
    );
    assert!(
        second.stale,
        "reading served from cache must be marked stale"
    );
    assert_eq!(info.percent, 55, "info() must not collapse unknown to 0%");
}

/// HAL-03 (fixed): a thread blocked in `next_event` is released promptly by
/// `HubWaker::wake()` with `Err(Woken)` — the clean shutdown path.
#[test]
#[cfg(target_os = "linux")]
fn hub_wake_unblocks_next_event() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let base = std::env::temp_dir().join(format!("kon-hal-linux-audit-wake-{nanos}"));
    let sys = base.join("sys");
    let dev = base.join("dev");
    fs::create_dir_all(&sys).unwrap();
    fs::create_dir_all(&dev).unwrap();

    let mut hub = InputHub::with_roots(TouchConfig::default(), dev, sys).unwrap();
    let waker = hub.waker();
    let handle = std::thread::spawn(move || hub.next_event());
    std::thread::sleep(std::time::Duration::from_millis(150));
    waker.wake();
    let joined = handle.join().unwrap();
    let _ = fs::remove_dir_all(&base);
    assert!(
        matches!(joined, Err(LinuxHalError::Woken)),
        "wake must release next_event with Woken, got {joined:?}"
    );
}

/// HAL-02 (fixed): a discovered touch device whose evdev node cannot be
/// opened yields `OpenFailed` instead of silent infinite blocking.
#[test]
#[cfg(target_os = "linux")]
fn hub_reports_unopenable_device() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let base = std::env::temp_dir().join(format!("kon-hal-linux-audit-open-{nanos}"));
    let sys = base.join("sys");
    let dev = base.join("dev");
    let caps = sys.join("event0/device/capabilities");
    fs::create_dir_all(&caps).unwrap();
    fs::create_dir_all(&dev).unwrap();
    fs::write(sys.join("event0/device/name"), "FT5436 touch\n").unwrap();
    fs::write(caps.join("key"), "400 0 0 0 0 0").unwrap();
    fs::write(caps.join("abs"), "0 260800000000000").unwrap();
    fs::write(caps.join("sw"), "0").unwrap();
    // dev/event0 intentionally absent: File::open will fail.

    let mut hub = InputHub::with_roots(TouchConfig::default(), dev.clone(), sys).unwrap();
    let first = hub.next_event();
    let _ = fs::remove_dir_all(&base);
    assert!(
        matches!(first, Ok(LinuxInputEvent::OpenFailed(ref p, _)) if *p == dev.join("event0")),
        "expected OpenFailed for the missing node, got {first:?}"
    );
}

fn mock_caps() -> DrmCapabilities {
    DrmCapabilities {
        connector_present: true,
        connector_name: Some("mock-0".into()),
        modes: vec![(1872, 1404)],
        supports_partial_refresh: true,
        supports_atomic_commit: true,
    }
}

/// RND-01 (HIGH, latent): `DrmDisplay::present` sets `DrmState::Completed`
/// as soon as `commit` returns Ok (display.rs:309) — i.e. atomic/flip
/// success is treated as electrophoretic completion, before `wait()`.
/// Per EINK_DISPLAY_CONTRACT.md final-v2, commit/flip success is explicitly
/// NOT update completion. State must stay `Presenting` until `wait()`.
#[test]
fn state_must_not_be_completed_before_wait() {
    let mut display = DrmDisplay::new(MockDrmBackend::new(mock_caps())).unwrap();
    let data = vec![200u8; 1872 * 1404];
    let surface = Surface::new(&data, Size::new(1872, 1404), 1872).unwrap();
    display.present(surface, &[], RefreshMode::Full).unwrap();
    assert_eq!(
        display.state(),
        DrmState::Presenting,
        "commit success must not be reported as refresh completion"
    );
    display.wait().unwrap();
    assert_eq!(display.state(), DrmState::Completed);
}

/// RND-03 (MEDIUM, latent): the adapter allocates one buffer from the first
/// frame forever (display.rs:293-305) and the mock commit silently truncates
/// mismatched frames by `min(...)` (display.rs:143-149). A frame whose size
/// differs from the allocated buffer must be an error, not a silent crop
/// that leaves stale bytes in the remainder of the buffer.
#[test]
fn mismatched_frame_size_must_be_rejected() {
    let mut display = DrmDisplay::new(MockDrmBackend::new(mock_caps())).unwrap();
    let small = vec![10u8; 100 * 100];
    let surface = Surface::new(&small, Size::new(100, 100), 100).unwrap();
    display.present(surface, &[], RefreshMode::Full).unwrap();

    let big = vec![20u8; 1872 * 1404];
    let surface = Surface::new(&big, Size::new(1872, 1404), 1872).unwrap();
    let res = display.present(surface, &[], RefreshMode::Full);
    assert!(
        res.is_err(),
        "frame size differing from the allocated buffer must be rejected, not truncated"
    );
}
