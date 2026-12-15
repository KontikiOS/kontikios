//! Linux evdev input: capability discovery, a pure MT-protocol decoder and
//! an event-driven (poll + inotify) hub.
//!
//! The decoder is deliberately separate from file I/O: it consumes decoded
//! [`RawEvent`] records and is exercised by recorded-stream tests, so the
//! FT5436 (which does not answer yet, `UNKNOWN` on hardware) is not needed
//! to validate slot tracking, `SYN_DROPPED` recovery or coordinate mapping.
//!
//! Axis orientation of the FT5436 relative to the panel is `UNKNOWN` from
//! the factory DTB (`hw-discovery` / touchscreen audit), so the default
//! [`Orientation::Normal`] is a placeholder that must be confirmed on
//! hardware with a corner-touch test before it is trusted.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use kon_hal::{Point, Size, TouchEvent, TouchPhase, PANEL_HEIGHT, PANEL_WIDTH};

use crate::error::{LinuxHalError, Result};

// --- evdev constants (linux/input-event-codes.h, stable UAPI) ---------------

pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_ABS: u16 = 0x03;
pub const EV_SW: u16 = 0x05;

pub const SYN_REPORT: u16 = 0;
pub const SYN_DROPPED: u16 = 3;

pub const BTN_TOUCH: u16 = 0x14a;
pub const KEY_POWER: u16 = 116;
pub const KEY_BACK: u16 = 158;
pub const SW_LID: u16 = 0;

pub const ABS_MT_SLOT: u16 = 0x2f;
pub const ABS_MT_POSITION_X: u16 = 0x35;
pub const ABS_MT_POSITION_Y: u16 = 0x36;
pub const ABS_MT_TRACKING_ID: u16 = 0x39;

/// Bytes in one `struct input_event` on 64-bit Linux (aarch64/x86_64):
/// `timeval` (16 bytes) + `__u16 type` + `__u16 code` + `__s32 value`.
pub const RECORD_LEN: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RawEvent {
    pub sec: i64,
    pub usec: i64,
    pub ty: u16,
    pub code: u16,
    pub value: i32,
}

impl RawEvent {
    pub fn new(ty: u16, code: u16, value: i32) -> Self {
        Self {
            sec: 0,
            usec: 0,
            ty,
            code,
            value,
        }
    }

    pub fn to_bytes(&self) -> [u8; RECORD_LEN] {
        let mut b = [0u8; RECORD_LEN];
        b[0..8].copy_from_slice(&self.sec.to_le_bytes());
        b[8..16].copy_from_slice(&self.usec.to_le_bytes());
        b[16..18].copy_from_slice(&self.ty.to_le_bytes());
        b[18..20].copy_from_slice(&self.code.to_le_bytes());
        b[20..24].copy_from_slice(&self.value.to_le_bytes());
        b
    }

    fn from_bytes(b: &[u8]) -> Self {
        let sec = i64::from_le_bytes(b[0..8].try_into().unwrap());
        let usec = i64::from_le_bytes(b[8..16].try_into().unwrap());
        let ty = u16::from_le_bytes(b[16..18].try_into().unwrap());
        let code = u16::from_le_bytes(b[18..20].try_into().unwrap());
        let value = i32::from_le_bytes(b[20..24].try_into().unwrap());
        Self {
            sec,
            usec,
            ty,
            code,
            value,
        }
    }
}

/// Splits a byte stream into records. Returns the trailing partial record
/// length consumed; callers keep the remaining bytes for the next read.
pub fn parse_records(bytes: &[u8]) -> Vec<RawEvent> {
    bytes
        .chunks(RECORD_LEN)
        .filter(|c| c.len() == RECORD_LEN)
        .map(RawEvent::from_bytes)
        .collect()
}

/// Rotation of touch axes relative to the panel, applied in the unit square
/// before scaling to panel pixels. `UNKNOWN` for the FT5436 until measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Orientation {
    #[default]
    Normal,
    Rotate90,
    Rotate180,
    Rotate270,
}

impl Orientation {
    fn apply(self, u: f64, v: f64) -> (f64, f64) {
        match self {
            Self::Normal => (u, v),
            Self::Rotate90 => (v, 1.0 - u),
            Self::Rotate180 => (1.0 - u, 1.0 - v),
            Self::Rotate270 => (1.0 - v, u),
        }
    }
}

/// Coordinate mapping for one touch device. Ranges are the raw
/// `ABS_MT_POSITION_X/Y` limits from `EVIOCGABS` (or the driver's
/// touchscreen size); they are configuration, not discovered facts, because
/// sysfs does not publish absinfo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TouchConfig {
    pub panel: Size,
    pub x_range: (i32, i32),
    pub y_range: (i32, i32),
    pub orientation: Orientation,
    /// The FT5436 reports 10 points (`VERIFIED_SOURCE`, stock `fts` driver).
    pub max_slots: usize,
}

impl Default for TouchConfig {
    fn default() -> Self {
        Self {
            panel: Size::new(PANEL_WIDTH, PANEL_HEIGHT),
            x_range: (0, PANEL_WIDTH as i32 - 1),
            y_range: (0, PANEL_HEIGHT as i32 - 1),
            orientation: Orientation::Normal,
            max_slots: 10,
        }
    }
}

/// Backend-level input event. `kon-hal` only defines touch contacts, so
/// power/back/lid/hotplug live here and are translated by the runner that
/// owns a `kon-host::Host` (`press_power` / `back` / `pointer`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinuxInputEvent {
    Touch(TouchEvent),
    PowerPressed,
    PowerReleased,
    BackPressed,
    BackReleased,
    /// `SW_LID` value 1 (cover closed) / 0 (cover open).
    LidClosed,
    LidOpened,
    /// The kernel dropped events (`SYN_DROPPED`): pending state was
    /// discarded and active contacts were reported up before this marker.
    SynDropped,
    Disconnected(PathBuf),
    Reconnected(PathBuf),
    /// A discovered, relevant device could not be opened (permissions,
    /// vanished node, ...). Emitted once per failing path per rescan
    /// series instead of silently never producing touches from it.
    OpenFailed(PathBuf, String),
}

#[derive(Debug, Default)]
struct Slot {
    tracking: Option<i32>,
    x: Option<i32>,
    y: Option<i32>,
    dirty: bool,
    down: bool,
    id: u32,
    point: Option<Point>,
}

/// Pure evdev MT-protocol-B decoder (slots + tracking IDs + `BTN_TOUCH`).
pub struct TouchDecoder {
    config: TouchConfig,
    slots: Vec<Slot>,
    current: usize,
    /// False after an out-of-range `ABS_MT_SLOT`: following position and
    /// tracking updates belong to an unknown contact and must be dropped,
    /// not applied to the previously selected slot.
    current_valid: bool,
    pending_keys: Vec<LinuxInputEvent>,
    btn_touch: Option<bool>,
}

impl TouchDecoder {
    pub fn new(config: TouchConfig) -> Self {
        let max = config.max_slots.max(1);
        Self {
            config,
            slots: (0..max).map(|_| Slot::default()).collect(),
            current: 0,
            current_valid: true,
            pending_keys: Vec::new(),
            btn_touch: None,
        }
    }

    pub fn config(&self) -> TouchConfig {
        self.config
    }

    /// Feeds one record; returns events completed by it (non-empty only at
    /// `SYN_REPORT`, or immediately for `SYN_DROPPED` resync).
    pub fn push(&mut self, ev: RawEvent) -> Vec<LinuxInputEvent> {
        match ev.ty {
            EV_SYN if ev.code == SYN_REPORT => self.flush_frame(),
            EV_SYN if ev.code == SYN_DROPPED => self.handle_dropped(),
            EV_ABS => {
                self.handle_abs(ev);
                Vec::new()
            }
            EV_KEY => {
                self.handle_key(ev);
                Vec::new()
            }
            EV_SW if ev.code == SW_LID => {
                self.pending_keys.push(if ev.value != 0 {
                    LinuxInputEvent::LidClosed
                } else {
                    LinuxInputEvent::LidOpened
                });
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// Drops all state (device disconnected). Active contacts are reported
    /// up so no application keeps a phantom pointer down.
    pub fn reset(&mut self) -> Vec<LinuxInputEvent> {
        let mut out = self.lift_all();
        self.slots = (0..self.config.max_slots.max(1))
            .map(|_| Slot::default())
            .collect();
        self.current = 0;
        self.pending_keys.clear();
        self.btn_touch = None;
        out.append(&mut Vec::new());
        out
    }

    fn handle_abs(&mut self, ev: RawEvent) {
        match ev.code {
            ABS_MT_SLOT => {
                if ev.value >= 0 && (ev.value as usize) < self.slots.len() {
                    self.current = ev.value as usize;
                    self.current_valid = true;
                } else {
                    // Unknown slot (driver/config mismatch): drop its
                    // updates instead of corrupting the previous contact.
                    self.current_valid = false;
                }
            }
            ABS_MT_TRACKING_ID if self.current_valid => {
                let slot = &mut self.slots[self.current];
                if ev.value >= 0 && slot.tracking != Some(ev.value) {
                    // New contact: stale coordinates from a previous one
                    // must not produce a Down at the old position.
                    slot.x = None;
                    slot.y = None;
                }
                slot.tracking = Some(ev.value);
                slot.dirty = true;
            }
            ABS_MT_POSITION_X if self.current_valid => {
                let slot = &mut self.slots[self.current];
                slot.x = Some(ev.value);
                slot.dirty = true;
            }
            ABS_MT_POSITION_Y if self.current_valid => {
                let slot = &mut self.slots[self.current];
                slot.y = Some(ev.value);
                slot.dirty = true;
            }
            _ => {}
        }
    }

    fn handle_key(&mut self, ev: RawEvent) {
        match ev.code {
            BTN_TOUCH => {
                self.btn_touch = Some(ev.value != 0);
                for slot in &mut self.slots {
                    slot.dirty = true;
                }
            }
            KEY_POWER | KEY_BACK => {
                let event = match (ev.code, ev.value) {
                    (KEY_POWER, 1) => LinuxInputEvent::PowerPressed,
                    (KEY_POWER, 0) => LinuxInputEvent::PowerReleased,
                    (KEY_BACK, 1) => LinuxInputEvent::BackPressed,
                    (KEY_BACK, 0) => LinuxInputEvent::BackReleased,
                    _ => return, // autorepeat (2) and others: ignore
                };
                self.pending_keys.push(event);
            }
            _ => {}
        }
    }

    fn handle_dropped(&mut self) -> Vec<LinuxInputEvent> {
        // Kernel says events were lost: resync by reporting every active
        // contact up, then clearing state. Fresh state arrives with the
        // next SYN_REPORT-terminated frame.
        let mut out = self.reset();
        out.push(LinuxInputEvent::SynDropped);
        out
    }

    fn lift_all(&mut self) -> Vec<LinuxInputEvent> {
        let mut out = Vec::new();
        for slot in &mut self.slots {
            if slot.down {
                let p = slot.point.unwrap_or_default();
                out.push(LinuxInputEvent::Touch(TouchEvent {
                    id: slot.id,
                    phase: TouchPhase::Up,
                    x: p.x,
                    y: p.y,
                }));
                slot.down = false;
            }
        }
        out
    }

    fn flush_frame(&mut self) -> Vec<LinuxInputEvent> {
        let mut out = std::mem::take(&mut self.pending_keys);
        let btn_off = self.btn_touch == Some(false);
        for slot in &mut self.slots {
            if !slot.dirty && !btn_off {
                continue;
            }
            let desired = !btn_off
                && matches!(slot.tracking, Some(t) if t >= 0)
                && slot.x.is_some()
                && slot.y.is_some();
            if desired {
                let point = map_point(&self.config, slot.x.unwrap(), slot.y.unwrap());
                let id = slot.tracking.unwrap() as u32;
                if !slot.down {
                    out.push(LinuxInputEvent::Touch(TouchEvent {
                        id,
                        phase: TouchPhase::Down,
                        x: point.x,
                        y: point.y,
                    }));
                } else if slot.id != id {
                    // Tracking ID changed under a down slot within the same
                    // frame (old contact lifted, new one started): report
                    // Up(old) + Down(new), never a Move under an id that was
                    // never sent as Down.
                    let old = slot.point.unwrap_or_default();
                    out.push(LinuxInputEvent::Touch(TouchEvent {
                        id: slot.id,
                        phase: TouchPhase::Up,
                        x: old.x,
                        y: old.y,
                    }));
                    out.push(LinuxInputEvent::Touch(TouchEvent {
                        id,
                        phase: TouchPhase::Down,
                        x: point.x,
                        y: point.y,
                    }));
                } else if slot.point != Some(point) {
                    out.push(LinuxInputEvent::Touch(TouchEvent {
                        id,
                        phase: TouchPhase::Move,
                        x: point.x,
                        y: point.y,
                    }));
                }
                slot.down = true;
                slot.id = id;
                slot.point = Some(point);
            } else if slot.down {
                let p = slot.point.unwrap_or_default();
                out.push(LinuxInputEvent::Touch(TouchEvent {
                    id: slot.id,
                    phase: TouchPhase::Up,
                    x: p.x,
                    y: p.y,
                }));
                slot.down = false;
                slot.point = None;
            }
            if btn_off {
                slot.tracking = None;
                slot.x = None;
                slot.y = None;
            }
            slot.dirty = false;
        }
        self.btn_touch = None;
        out
    }
}

fn map_point(config: &TouchConfig, raw_x: i32, raw_y: i32) -> Point {
    fn norm(raw: i32, range: (i32, i32)) -> f64 {
        let (min, max) = range;
        if max <= min {
            return 0.0;
        }
        ((raw.clamp(min, max) - min) as f64 / (max - min) as f64).clamp(0.0, 1.0)
    }
    let (u, v) = config
        .orientation
        .apply(norm(raw_x, config.x_range), norm(raw_y, config.y_range));
    let x_max = config.panel.width.saturating_sub(1) as f64;
    let y_max = config.panel.height.saturating_sub(1) as f64;
    Point::new((u * x_max).round() as i32, (v * y_max).round() as i32)
}

// --- discovery ---------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputDeviceInfo {
    pub event_path: PathBuf,
    pub name: String,
    pub is_touch: bool,
    pub has_power_key: bool,
    pub has_back_key: bool,
    pub has_lid_switch: bool,
}

impl InputDeviceInfo {
    pub fn is_relevant(&self) -> bool {
        self.is_touch || self.has_power_key || self.has_back_key || self.has_lid_switch
    }
}

/// Test for one bit in a sysfs/proc capability bitmap. Format (verified
/// against host `/proc/bus/input/devices`): space-separated 64-bit words,
/// most-significant word first; word `i` (from the right) covers bits
/// `64*i..64*i+63`.
pub fn capability_contains(text: &str, bit: u16) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    let word_idx = (bit / 64) as usize;
    let trailing = words.len().checked_sub(word_idx + 1);
    let Some(pos) = trailing else { return false };
    u64::from_str_radix(words[pos], 16)
        .map(|w| (w >> (bit % 64)) & 1 == 1)
        .unwrap_or(false)
}

fn read_trim(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_owned())
}

/// Scans `<sys_root>/event*/device/{name,capabilities/*}` and classifies
/// each device. Roots are parameters so tests use fixtures; production
/// passes `/sys/class/input` and `/dev/input`.
pub fn discover_devices(sys_root: &Path, dev_root: &Path) -> Result<Vec<InputDeviceInfo>> {
    let mut paths: Vec<PathBuf> = Vec::new();
    let entries = std::fs::read_dir(sys_root).map_err(LinuxHalError::Io)?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("event") {
            paths.push(entry.path());
        }
    }
    paths.sort();
    let mut out = Vec::new();
    for sysfs_dir in paths {
        let dev_name = sysfs_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let device_dir = sysfs_dir.join("device");
        let name = read_trim(&device_dir.join("name")).unwrap_or_default();
        let caps =
            |f: &str| read_trim(&device_dir.join("capabilities").join(f)).unwrap_or_default();
        let key_caps = caps("key");
        let abs_caps = caps("abs");
        let sw_caps = caps("sw");
        // MT protocol B needs SLOT + TRACKING_ID in addition to positions;
        // a protocol-A device must not classify as touch for this decoder.
        let is_touch = capability_contains(&key_caps, BTN_TOUCH)
            && capability_contains(&abs_caps, ABS_MT_POSITION_X)
            && capability_contains(&abs_caps, ABS_MT_POSITION_Y)
            && capability_contains(&abs_caps, ABS_MT_SLOT)
            && capability_contains(&abs_caps, ABS_MT_TRACKING_ID);
        out.push(InputDeviceInfo {
            event_path: dev_root.join(&dev_name),
            name,
            is_touch,
            has_power_key: capability_contains(&key_caps, KEY_POWER),
            has_back_key: capability_contains(&key_caps, KEY_BACK),
            has_lid_switch: capability_contains(&sw_caps, SW_LID),
        });
    }
    Ok(out)
}

// --- event-driven hub (Linux only) -------------------------------------------

#[cfg(target_os = "linux")]
mod hub {
    use super::*;
    use std::collections::HashSet;
    use std::ffi::CString;
    use std::io::{Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }

    extern "C" {
        fn poll(fds: *mut PollFd, nfds: u64, timeout: i32) -> i32;
        fn inotify_init1(flags: i32) -> i32;
        fn inotify_add_watch(fd: i32, pathname: *const std::ffi::c_char, mask: u32) -> i32;
        fn pipe2(fds: *mut i32, flags: i32) -> i32;
    }

    const EINTR: i32 = 4;

    const POLLIN: i16 = 0x1;
    const POLLERR: i16 = 0x8;
    const POLLHUP: i16 = 0x10;
    const IN_NONBLOCK: i32 = 0o4000;
    const IN_CLOEXEC: i32 = 0o2000000;
    const IN_CREATE: u32 = 0x100;
    const IN_DELETE: u32 = 0x200;
    const IN_MOVED_FROM: u32 = 0x40;
    const IN_MOVED_TO: u32 = 0x80;
    const IN_CLOSE_WRITE: u32 = 0x8;

    struct HubDevice {
        path: PathBuf,
        file: std::fs::File,
        decoder: TouchDecoder,
        leftover: Vec<u8>,
    }

    fn drain_fd(file: &Option<std::fs::File>) {
        if let Some(mut f) = file.as_ref() {
            let mut buf = [0u8; 64];
            loop {
                match f.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => continue,
                }
            }
        }
    }

    /// Blocking event source: `poll` sleeps in the kernel (no busy loop)
    /// over evdev fds plus an inotify watch on `/dev/input` for hotplug.
    pub struct InputHub {
        devices: Vec<HubDevice>,
        queue: VecDeque<LinuxInputEvent>,
        config: TouchConfig,
        dev_root: PathBuf,
        sys_root: PathBuf,
        inotify: Option<std::fs::File>,
        wake_read: Option<std::fs::File>,
        wake_write: Option<std::fs::File>,
        wake_flag: Arc<AtomicBool>,
        open_failed: HashSet<PathBuf>,
    }

    /// Cloneable handle that unblocks a thread parked in
    /// [`InputHub::next_event`]. `wake()` makes that call return
    /// `Err(LinuxHalError::Woken)` promptly — the clean shutdown path for
    /// the blocking hub (there is no other way to interrupt `poll(-1)`).
    /// Obtain one per consumer via [`InputHub::waker`] (the write end is
    /// `try_clone`d; `File` itself is not `Clone`).
    pub struct HubWaker {
        write: Option<std::fs::File>,
        flag: Arc<AtomicBool>,
    }

    impl HubWaker {
        pub fn wake(&self) {
            self.flag.store(true, Ordering::SeqCst);
            if let Some(mut w) = self.write.as_ref() {
                let _ = w.write_all(&[1u8]);
            }
        }
    }

    impl InputHub {
        pub fn new(config: TouchConfig) -> Result<Self> {
            Self::with_roots(
                config,
                PathBuf::from("/dev/input"),
                PathBuf::from("/sys/class/input"),
            )
        }

        pub fn with_roots(
            config: TouchConfig,
            dev_root: PathBuf,
            sys_root: PathBuf,
        ) -> Result<Self> {
            let mut hub = Self {
                devices: Vec::new(),
                queue: VecDeque::new(),
                config,
                dev_root,
                sys_root,
                inotify: None,
                wake_read: None,
                wake_write: None,
                wake_flag: Arc::new(AtomicBool::new(false)),
                open_failed: HashSet::new(),
            };
            // Self-pipe for HubWaker::wake (best-effort, like inotify).
            let mut pipe_fds = [0i32; 2];
            let rc = unsafe { pipe2(pipe_fds.as_mut_ptr(), IN_NONBLOCK | IN_CLOEXEC) };
            if rc == 0 {
                hub.wake_read = Some(unsafe { std::fs::File::from_raw_fd(pipe_fds[0]) });
                hub.wake_write = Some(unsafe { std::fs::File::from_raw_fd(pipe_fds[1]) });
            }
            hub.rescan();
            // inotify is best-effort: without it hotplug-back-in only works
            // via an explicit rescan on disconnect.
            let fd = unsafe { inotify_init1(IN_NONBLOCK | IN_CLOEXEC) };
            if fd >= 0 {
                let file = unsafe { std::fs::File::from_raw_fd(fd) };
                let watch_path =
                    CString::new(hub.dev_root.as_os_str().as_bytes()).unwrap_or_default();
                let mask = IN_CREATE | IN_DELETE | IN_MOVED_FROM | IN_MOVED_TO | IN_CLOSE_WRITE;
                let wd = unsafe { inotify_add_watch(file.as_raw_fd(), watch_path.as_ptr(), mask) };
                if wd >= 0 {
                    hub.inotify = Some(file);
                }
            }
            Ok(hub)
        }

        /// Handle for unblocking [`Self::next_event`] from another thread.
        pub fn waker(&self) -> HubWaker {
            HubWaker {
                write: self.wake_write.as_ref().and_then(|f| f.try_clone().ok()),
                flag: Arc::clone(&self.wake_flag),
            }
        }

        pub fn next_event(&mut self) -> Result<LinuxInputEvent> {
            loop {
                if let Some(ev) = self.queue.pop_front() {
                    return Ok(ev);
                }
                if self.wake_flag.swap(false, Ordering::SeqCst) {
                    return Err(LinuxHalError::Woken);
                }
                if self.devices.is_empty() && self.inotify.is_none() && self.wake_read.is_none() {
                    return Err(LinuxHalError::NotFound(
                        "no input devices or inotify watch".into(),
                    ));
                }
                let mut fds: Vec<PollFd> = self
                    .devices
                    .iter()
                    .map(|d| PollFd {
                        fd: d.file.as_raw_fd(),
                        events: POLLIN,
                        revents: 0,
                    })
                    .collect();
                let device_count = fds.len();
                let wake_pos = self.wake_read.as_ref().map(|_| fds.len());
                if let Some(f) = &self.wake_read {
                    fds.push(PollFd {
                        fd: f.as_raw_fd(),
                        events: POLLIN,
                        revents: 0,
                    });
                }
                let inotify_pos = self.inotify.as_ref().map(|_| fds.len());
                if let Some(f) = &self.inotify {
                    fds.push(PollFd {
                        fd: f.as_raw_fd(),
                        events: POLLIN,
                        revents: 0,
                    });
                }
                let n = unsafe { poll(fds.as_mut_ptr(), fds.len() as u64, -1) };
                if n < 0 {
                    let err = std::io::Error::last_os_error();
                    if err.raw_os_error() == Some(EINTR) {
                        continue; // benign interruption: just re-poll
                    }
                    return Err(LinuxHalError::Io(err));
                }
                if let Some(pos) = wake_pos {
                    if fds[pos].revents & POLLIN != 0 {
                        drain_fd(&self.wake_read);
                        if self.wake_flag.swap(false, Ordering::SeqCst) {
                            return Err(LinuxHalError::Woken);
                        }
                        continue;
                    }
                }
                // Snapshot ready indices first and process in reverse:
                // read_device may remove a device, shifting later ones.
                let ready: Vec<(usize, i16)> = fds[..device_count]
                    .iter()
                    .enumerate()
                    .filter(|(_, fd)| fd.revents & (POLLIN | POLLERR | POLLHUP) != 0)
                    .map(|(i, fd)| (i, fd.revents))
                    .collect();
                for (i, revents) in ready.into_iter().rev() {
                    self.read_device(i, revents);
                }
                if let Some(pos) = inotify_pos {
                    if fds[pos].revents & POLLIN != 0 {
                        self.drain_inotify();
                    }
                }
            }
        }

        fn read_device(&mut self, idx: usize, revents: i16) {
            let mut buf = [0u8; 4096];
            let path = self.devices[idx].path.clone();
            let read_result = if revents & POLLIN != 0 {
                self.devices[idx].file.read(&mut buf).map(|n| n as i64)
            } else {
                Ok(0)
            };
            match read_result {
                Ok(n) if n > 0 => {
                    let dev = &mut self.devices[idx];
                    dev.leftover.extend_from_slice(&buf[..n as usize]);
                    let records = parse_records(&dev.leftover);
                    dev.leftover.drain(..records.len() * RECORD_LEN);
                    let mut events = Vec::new();
                    for rec in records {
                        events.extend(dev.decoder.push(rec));
                    }
                    self.queue.extend(events);
                }
                _ => {
                    // EOF/error/hangup: lift contacts, drop the fd.
                    let mut dev = self.devices.remove(idx);
                    self.queue.extend(dev.decoder.reset());
                    self.queue.push_back(LinuxInputEvent::Disconnected(path));
                }
            }
        }

        fn drain_inotify(&mut self) {
            let mut buf = [0u8; 4096];
            if let Some(f) = &mut self.inotify {
                let _ = f.read(&mut buf);
            }
            self.rescan();
        }

        fn rescan(&mut self) {
            let found = match discover_devices(&self.sys_root, &self.dev_root) {
                Ok(v) => v,
                Err(_) => return,
            };
            let open: Vec<PathBuf> = self.devices.iter().map(|d| d.path.clone()).collect();
            for info in found.iter().filter(|i| i.is_relevant()) {
                if open.contains(&info.event_path) {
                    continue;
                }
                match std::fs::File::open(&info.event_path) {
                    Ok(file) => {
                        self.open_failed.remove(&info.event_path);
                        self.devices.push(HubDevice {
                            path: info.event_path.clone(),
                            file,
                            decoder: TouchDecoder::new(self.config),
                            leftover: Vec::new(),
                        });
                        self.queue
                            .push_back(LinuxInputEvent::Reconnected(info.event_path.clone()));
                    }
                    Err(e) => {
                        // Surface permission/vanished-node failures once per
                        // path instead of silently blocking forever in poll
                        // with no device behind a healthy inotify watch.
                        if self.open_failed.insert(info.event_path.clone()) {
                            self.queue.push_back(LinuxInputEvent::OpenFailed(
                                info.event_path.clone(),
                                e.to_string(),
                            ));
                        }
                    }
                }
            }
            // Vanished devices that poll has not reported yet.
            let mut i = 0;
            while i < self.devices.len() {
                let path = self.devices[i].path.clone();
                if !found.iter().any(|f| f.event_path == path) {
                    let mut dev = self.devices.remove(i);
                    self.queue.extend(dev.decoder.reset());
                    self.queue.push_back(LinuxInputEvent::Disconnected(path));
                } else {
                    i += 1;
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
pub use hub::{HubWaker, InputHub};

#[cfg(not(target_os = "linux"))]
pub struct HubWaker {
    _private: (),
}

#[cfg(not(target_os = "linux"))]
impl HubWaker {
    pub fn wake(&self) {}
}

#[cfg(not(target_os = "linux"))]
pub struct InputHub {
    _private: (),
}

#[cfg(not(target_os = "linux"))]
impl InputHub {
    pub fn new(_config: TouchConfig) -> Result<Self> {
        Err(LinuxHalError::Unsupported(
            "evdev hub requires Linux".into(),
        ))
    }

    pub fn next_event(&mut self) -> Result<LinuxInputEvent> {
        Err(LinuxHalError::Unsupported(
            "evdev hub requires Linux".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn tempdir(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("kon-hal-linux-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn ev(ty: u16, code: u16, value: i32) -> RawEvent {
        RawEvent::new(ty, code, value)
    }

    fn feed(dec: &mut TouchDecoder, events: &[RawEvent]) -> Vec<LinuxInputEvent> {
        let mut out = Vec::new();
        for e in events {
            out.extend(dec.push(*e));
        }
        out
    }

    fn slot_frame(slot: i32, tracking: i32, x: i32, y: i32) -> Vec<RawEvent> {
        vec![
            ev(EV_ABS, ABS_MT_SLOT, slot),
            ev(EV_ABS, ABS_MT_TRACKING_ID, tracking),
            ev(EV_ABS, ABS_MT_POSITION_X, x),
            ev(EV_ABS, ABS_MT_POSITION_Y, y),
            ev(EV_KEY, BTN_TOUCH, 1),
            ev(EV_SYN, SYN_REPORT, 0),
        ]
    }

    fn small_config() -> TouchConfig {
        TouchConfig {
            panel: Size::new(100, 80),
            x_range: (0, 99),
            y_range: (0, 79),
            orientation: Orientation::Normal,
            max_slots: 4,
        }
    }

    #[test]
    fn record_roundtrip_and_partial_parse() {
        let rec = RawEvent {
            sec: 12,
            usec: 34,
            ty: EV_ABS,
            code: ABS_MT_POSITION_X,
            value: -5,
        };
        let bytes = rec.to_bytes();
        assert_eq!(parse_records(&bytes), vec![rec]);
        let mut doubled = bytes.to_vec();
        doubled.extend_from_slice(&bytes[..10]); // partial tail ignored by parser
        assert_eq!(parse_records(&doubled).len(), 1);
    }

    #[test]
    fn down_move_up_across_syn_report_frames() {
        let mut dec = TouchDecoder::new(small_config());
        // Nothing is emitted before SYN_REPORT.
        assert!(feed(&mut dec, &slot_frame(0, 7, 10, 20)[..5]).is_empty());
        let out = feed(&mut dec, &[ev(EV_SYN, SYN_REPORT, 0)]);
        assert_eq!(
            out,
            vec![LinuxInputEvent::Touch(TouchEvent {
                id: 7,
                phase: TouchPhase::Down,
                x: 10,
                y: 20
            })]
        );
        // Move in a new frame.
        let out = feed(&mut dec, &slot_frame(0, 7, 30, 20));
        assert_eq!(
            out,
            vec![LinuxInputEvent::Touch(TouchEvent {
                id: 7,
                phase: TouchPhase::Move,
                x: 30,
                y: 20
            })]
        );
        // Stationary frame: no duplicate event.
        let out = feed(&mut dec, &slot_frame(0, 7, 30, 20));
        assert!(out.is_empty(), "{out:?}");
        // Tracking -1 lifts at the last known point.
        let out = feed(
            &mut dec,
            &[
                ev(EV_ABS, ABS_MT_SLOT, 0),
                ev(EV_ABS, ABS_MT_TRACKING_ID, -1),
                ev(EV_KEY, BTN_TOUCH, 0),
                ev(EV_SYN, SYN_REPORT, 0),
            ],
        );
        assert_eq!(
            out,
            vec![LinuxInputEvent::Touch(TouchEvent {
                id: 7,
                phase: TouchPhase::Up,
                x: 30,
                y: 20
            })]
        );
    }

    #[test]
    fn btn_touch_zero_lifts_all_contacts() {
        let mut dec = TouchDecoder::new(small_config());
        feed(&mut dec, &slot_frame(0, 1, 10, 10));
        feed(&mut dec, &slot_frame(1, 2, 50, 50));
        let out = feed(
            &mut dec,
            &[ev(EV_KEY, BTN_TOUCH, 0), ev(EV_SYN, SYN_REPORT, 0)],
        );
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|e| matches!(
            e,
            LinuxInputEvent::Touch(TouchEvent {
                phase: TouchPhase::Up,
                ..
            })
        )));
    }

    #[test]
    fn syn_dropped_lifts_contacts_and_resyncs() {
        let mut dec = TouchDecoder::new(small_config());
        feed(&mut dec, &slot_frame(0, 3, 10, 10));
        // Partial frame, then the kernel reports loss.
        feed(&mut dec, &[ev(EV_ABS, ABS_MT_POSITION_X, 90)]);
        let out = dec.push(ev(EV_SYN, SYN_DROPPED, 0));
        assert_eq!(
            out,
            vec![
                LinuxInputEvent::Touch(TouchEvent {
                    id: 3,
                    phase: TouchPhase::Up,
                    x: 10,
                    y: 10
                }),
                LinuxInputEvent::SynDropped,
            ]
        );
        // Fresh state after resync produces a new Down, not a Move.
        let out = feed(&mut dec, &slot_frame(0, 4, 20, 20));
        assert_eq!(
            out,
            vec![LinuxInputEvent::Touch(TouchEvent {
                id: 4,
                phase: TouchPhase::Down,
                x: 20,
                y: 20
            })]
        );
    }

    #[test]
    fn power_back_and_lid_keys_emit_on_frame_boundary() {
        let mut dec = TouchDecoder::new(small_config());
        let out = feed(
            &mut dec,
            &[
                ev(EV_KEY, KEY_POWER, 1),
                ev(EV_SYN, SYN_REPORT, 0),
                ev(EV_KEY, KEY_POWER, 0),
                ev(EV_SYN, SYN_REPORT, 0),
                ev(EV_KEY, KEY_BACK, 1),
                ev(EV_SYN, SYN_REPORT, 0),
                ev(EV_KEY, KEY_BACK, 2),
                ev(EV_SYN, SYN_REPORT, 0), // repeat ignored
                ev(EV_SW, SW_LID, 1),
                ev(EV_SYN, SYN_REPORT, 0),
                ev(EV_SW, SW_LID, 0),
                ev(EV_SYN, SYN_REPORT, 0),
            ],
        );
        assert_eq!(
            out,
            vec![
                LinuxInputEvent::PowerPressed,
                LinuxInputEvent::PowerReleased,
                LinuxInputEvent::BackPressed,
                LinuxInputEvent::LidClosed,
                LinuxInputEvent::LidOpened,
            ]
        );
    }

    #[test]
    fn coordinates_clamp_and_rotate() {
        let mut cfg = small_config();
        cfg.orientation = Orientation::Rotate180;
        let mut dec = TouchDecoder::new(cfg);
        // Out-of-range raw values clamp to the panel edge, then rotate.
        let out = feed(&mut dec, &slot_frame(0, 1, 10_000, -50));
        assert_eq!(
            out,
            vec![LinuxInputEvent::Touch(TouchEvent {
                id: 1,
                phase: TouchPhase::Down,
                x: 0,
                y: 79
            })]
        );
    }

    #[test]
    fn decode_recorded_byte_stream() {
        // A recorded-style byte stream run through parse_records + decoder.
        let mut bytes = Vec::new();
        for e in slot_frame(2, 9, 25, 40) {
            bytes.extend_from_slice(&e.to_bytes());
        }
        let mut dec = TouchDecoder::new(small_config());
        let mut out = Vec::new();
        for rec in parse_records(&bytes) {
            out.extend(dec.push(rec));
        }
        assert_eq!(
            out,
            vec![LinuxInputEvent::Touch(TouchEvent {
                id: 9,
                phase: TouchPhase::Down,
                x: 25,
                y: 40
            })]
        );
        // Disconnect reset lifts the contact.
        let out = dec.reset();
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn capability_bitmap_matches_kernel_layout() {
        // Host-verified: Power Button KEY bitmap contains bit 116.
        assert!(capability_contains("8000 10000000000000 0", KEY_POWER));
        assert!(!capability_contains("8000 10000000000000 0", KEY_BACK));
        assert!(capability_contains("1", SW_LID));
        assert!(!capability_contains("0", SW_LID));
        assert!(!capability_contains("", BTN_TOUCH));
        assert!(!capability_contains("zz", BTN_TOUCH));
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn discovery_classifies_touch_power_back_and_lid() {
        let root = tempdir("input");
        let sys = root.join("sys");
        let dev = root.join("dev");
        std::fs::create_dir_all(&dev).unwrap();
        // Touchscreen-like: BTN_TOUCH(330) + MT SLOT(47)/X(53)/Y(54)/TRACKING(57).
        // word for bits 320..383 needs bit 330 -> token idx from right 5.
        let key_touch = "400 0 0 0 0 0"; // bit 330 = word5(320) bit10=0x400, words are high-first
        let abs_touch = "0 260800000000000"; // bits 47,53,54,57 in the low (rightmost) word
        write(&sys.join("event0/device/name"), "FT5436 touch\n");
        write(&sys.join("event0/device/capabilities/key"), key_touch);
        write(&sys.join("event0/device/capabilities/abs"), abs_touch);
        write(&sys.join("event0/device/capabilities/sw"), "0");
        // Power button only.
        write(&sys.join("event1/device/name"), "pm8941_pwrkey\n");
        write(
            &sys.join("event1/device/capabilities/key"),
            "8000 10000000000000 0",
        );
        write(&sys.join("event1/device/capabilities/sw"), "0");
        // Lid switch only.
        write(&sys.join("event2/device/name"), "onyx-hall\n");
        write(&sys.join("event2/device/capabilities/key"), "0");
        write(&sys.join("event2/device/capabilities/sw"), "1");
        // Unrelated device.
        write(&sys.join("event3/device/name"), "keyboard\n");
        write(&sys.join("event3/device/capabilities/key"), "0");
        write(&sys.join("event3/device/capabilities/sw"), "0");

        let found = discover_devices(&sys, &dev).unwrap();
        assert_eq!(found.len(), 4);
        assert!(found[0].is_touch && found[0].name.contains("FT5436"));
        assert_eq!(found[0].event_path, dev.join("event0"));
        assert!(found[1].has_power_key);
        assert!(found[2].has_lid_switch && found[2].is_relevant());
        assert!(!found[3].is_relevant());
        let _ = std::fs::remove_dir_all(&root);
    }
}
