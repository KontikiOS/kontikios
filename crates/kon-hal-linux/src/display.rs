//! Backend-neutral DRM/KMS adapter skeleton.
//!
//! Responsibilities are deliberately separated behind [`DrmBackend`]:
//! capability discovery, buffer allocation, presentation (commit) and
//! refresh completion (`wait`). The only implementation that can present
//! today is [`MockDrmBackend`] (in-memory, no `/dev/dri` access, no
//! modeset). The real backend is [`BlockedDrmBackend`]: the
//! `experimental-eink` kernel profile builds MSM DRM/DSI command mode with
//! a panel link driver, but no E-Ink-specific DRM properties, damage or
//! partial-refresh contract has been verified, so real presentation is
//! `BLOCKED` rather than guessed. No property names beyond the standard
//! DRM/KMS model are assumed anywhere in this module.

use std::collections::HashMap;

use kon_hal::{Display, DisplayError, DisplayInfo, PixelFormat, Rect, RefreshMode, Size, Surface};

/// What discovery learned about the connector. Filled by the backend from
/// real DRM enumeration later; the mock fabricates test values. `modes`
/// uses `(width, height)`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DrmCapabilities {
    pub connector_present: bool,
    pub connector_name: Option<String>,
    pub modes: Vec<(u32, u32)>,
    pub supports_partial_refresh: bool,
    pub supports_atomic_commit: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrmBuffer {
    pub id: u32,
    pub size: Size,
    pub stride: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitRecord {
    pub sequence: u64,
    pub buffer_id: u32,
    pub damage: Vec<Rect>,
    pub requested: RefreshMode,
    /// Mode actually applied after backend promotion (partial → full when
    /// the backend cannot refresh sub-regions).
    pub effective: RefreshMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DrmState {
    #[default]
    Created,
    Discovered,
    BufferAllocated,
    Presenting,
    Completed,
    Failed,
}

/// Backend operations, in lifecycle order. Implementations must not
/// modeset implicitly: discovery is read-only enumeration.
pub trait DrmBackend {
    fn capabilities(&mut self) -> Result<DrmCapabilities, DisplayError>;
    fn allocate(&mut self, size: Size, format: PixelFormat) -> Result<DrmBuffer, DisplayError>;
    fn commit(
        &mut self,
        buffer: &DrmBuffer,
        frame: Surface<'_>,
        damage: &[Rect],
        mode: RefreshMode,
    ) -> Result<u64, DisplayError>;
    /// Completion fence for `sequence` returned by `commit`.
    fn wait(&mut self, sequence: u64) -> Result<(), DisplayError>;
}

/// In-memory backend for host tests: records commits and buffer contents.
#[derive(Debug, Default)]
pub struct MockDrmBackend {
    caps: DrmCapabilities,
    next_buffer_id: u32,
    next_sequence: u64,
    buffers: HashMap<u32, Vec<u8>>,
    commits: Vec<CommitRecord>,
    waits: Vec<u64>,
    /// Test hook: make the next commit fail once.
    pub fail_next_commit: bool,
}

impl MockDrmBackend {
    pub fn new(caps: DrmCapabilities) -> Self {
        Self {
            caps,
            ..Self::default()
        }
    }

    pub fn commits(&self) -> &[CommitRecord] {
        &self.commits
    }

    pub fn waits(&self) -> &[u64] {
        &self.waits
    }

    pub fn buffer_bytes(&self, id: u32) -> Option<&[u8]> {
        self.buffers.get(&id).map(|v| &v[..])
    }
}

impl DrmBackend for MockDrmBackend {
    fn capabilities(&mut self) -> Result<DrmCapabilities, DisplayError> {
        Ok(self.caps.clone())
    }

    fn allocate(&mut self, size: Size, format: PixelFormat) -> Result<DrmBuffer, DisplayError> {
        if format != PixelFormat::Gray8 {
            return Err(DisplayError::Backend(
                "mock backend only supports Gray8".into(),
            ));
        }
        self.next_buffer_id += 1;
        let id = self.next_buffer_id;
        let stride = size.width as usize;
        self.buffers
            .insert(id, vec![0u8; stride * size.height as usize]);
        Ok(DrmBuffer { id, size, stride })
    }

    fn commit(
        &mut self,
        buffer: &DrmBuffer,
        frame: Surface<'_>,
        damage: &[Rect],
        mode: RefreshMode,
    ) -> Result<u64, DisplayError> {
        if self.fail_next_commit {
            self.fail_next_commit = false;
            return Err(DisplayError::Backend("injected commit failure".into()));
        }
        if frame.size() != buffer.size {
            return Err(DisplayError::InvalidSurface(
                "frame size differs from allocated buffer size",
            ));
        }
        let stored = self
            .buffers
            .get_mut(&buffer.id)
            .ok_or_else(|| DisplayError::Backend("unknown buffer id".into()))?;
        for y in 0..frame.size().height {
            if let Some(row) = frame.row(y) {
                let start = y as usize * buffer.stride;
                stored[start..start + row.len().min(buffer.stride)]
                    .copy_from_slice(&row[..row.len().min(buffer.stride)]);
            }
        }
        self.next_sequence += 1;
        let effective = if mode == RefreshMode::Partial && !self.caps.supports_partial_refresh {
            RefreshMode::Full
        } else {
            mode
        };
        self.commits.push(CommitRecord {
            sequence: self.next_sequence,
            buffer_id: buffer.id,
            damage: damage.to_vec(),
            requested: mode,
            effective,
        });
        Ok(self.next_sequence)
    }

    fn wait(&mut self, sequence: u64) -> Result<(), DisplayError> {
        self.waits.push(sequence);
        Ok(())
    }
}

/// Real-hardware placeholder. Presentation stays `BLOCKED` until the
/// kernel display contract (connector properties actually exposed by the
/// panel driver, damage/partial-refresh semantics, completion signalling)
/// is verified; opening `/dev/dri/*` or modesetting here would guess at
/// that contract. See `LINUX_HAL.md`.
#[derive(Debug, Clone)]
pub struct BlockedDrmBackend {
    pub device_path: String,
}

impl BlockedDrmBackend {
    pub fn new(device_path: impl Into<String>) -> Self {
        Self {
            device_path: device_path.into(),
        }
    }

    fn blocked<T>() -> Result<T, DisplayError> {
        Err(DisplayError::Backend(
            "BLOCKED: real DRM presentation requires a verified E-Ink panel contract \
             (connector properties, partial-refresh/damage semantics, completion); \
             no modeset is performed"
                .into(),
        ))
    }
}

impl DrmBackend for BlockedDrmBackend {
    fn capabilities(&mut self) -> Result<DrmCapabilities, DisplayError> {
        // Read-only discovery is also deferred: without a verified driver
        // contract we do not even claim a connector layout.
        Ok(DrmCapabilities::default())
    }

    fn allocate(&mut self, _size: Size, _format: PixelFormat) -> Result<DrmBuffer, DisplayError> {
        Self::blocked()
    }

    fn commit(
        &mut self,
        _buffer: &DrmBuffer,
        _frame: Surface<'_>,
        _damage: &[Rect],
        _mode: RefreshMode,
    ) -> Result<u64, DisplayError> {
        Self::blocked()
    }

    fn wait(&mut self, _sequence: u64) -> Result<(), DisplayError> {
        Self::blocked()
    }
}

/// `kon-hal::Display` adapter over any [`DrmBackend`]: lazy one-time
/// allocation, then commit + completion tracking. Partial requests are
/// always accepted; the backend decides promotion internally.
///
/// Completion semantics follow the final-v2 E-Ink contract: a successful
/// commit is **not** refresh completion. The adapter stays in
/// [`DrmState::Presenting`] after `present` until [`Display::wait`] (or the
/// internal wait before a subsequent `present`) confirms the sequence, and
/// the single buffer is never rewritten while its sequence is unconfirmed.
/// This adapter is a *template* for talking to a future SEPDC service, not a
/// direct Gray8→DRM modeset path: the service owns waveform packing, the
/// kernel only transports wire frames.
pub struct DrmDisplay<B: DrmBackend> {
    backend: B,
    info: DisplayInfo,
    buffer: Option<DrmBuffer>,
    state: DrmState,
    last_sequence: Option<u64>,
    /// Sequence committed but not yet confirmed via `wait`.
    pending: Option<u64>,
}

impl<B: DrmBackend> DrmDisplay<B> {
    /// Runs discovery immediately (read-only in every backend here).
    pub fn new(mut backend: B) -> Result<Self, DisplayError> {
        let caps = backend.capabilities()?;
        let (size, partial) = match caps.modes.first() {
            Some(&(w, h)) => (Size::new(w, h), caps.supports_partial_refresh),
            // No connector/mode discovered (e.g. BlockedDrmBackend): the
            // logical panel size is reported as an *assumption* for layout
            // planning; present() still fails BLOCKED before any modeset.
            None => (
                kon_hal::DisplayInfo::KONTIKI2.size,
                caps.supports_partial_refresh,
            ),
        };
        Ok(Self {
            backend,
            info: DisplayInfo {
                size,
                format: PixelFormat::Gray8,
                partial_refresh: partial,
            },
            buffer: None,
            state: if caps.connector_present || !caps.modes.is_empty() {
                DrmState::Discovered
            } else {
                DrmState::Created
            },
            last_sequence: None,
            pending: None,
        })
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    pub fn state(&self) -> DrmState {
        self.state
    }

    pub fn last_sequence(&self) -> Option<u64> {
        self.last_sequence
    }
}

impl<B: DrmBackend> Display for DrmDisplay<B> {
    fn info(&self) -> DisplayInfo {
        self.info
    }

    fn present(
        &mut self,
        frame: Surface<'_>,
        damage: &[Rect],
        mode: RefreshMode,
    ) -> Result<(), DisplayError> {
        self.state = DrmState::Presenting;
        // Never rewrite the one buffer while its sequence is unconfirmed:
        // wait for the previous update to finish first.
        if let Some(seq) = self.pending.take() {
            if let Err(e) = self.backend.wait(seq) {
                self.pending = Some(seq);
                self.state = DrmState::Failed;
                return Err(e);
            }
        }
        if self.buffer.is_none() {
            match self.backend.allocate(frame.size(), frame_format(&frame)) {
                Ok(buf) => {
                    self.buffer = Some(buf);
                    self.state = DrmState::BufferAllocated;
                }
                Err(e) => {
                    self.state = DrmState::Failed;
                    return Err(e);
                }
            }
        }
        let buffer = self.buffer.expect("allocated above");
        if frame.size() != buffer.size {
            self.state = DrmState::Failed;
            return Err(DisplayError::InvalidSurface(
                "frame size differs from allocated buffer size",
            ));
        }
        match self.backend.commit(&buffer, frame, damage, mode) {
            Ok(seq) => {
                self.last_sequence = Some(seq);
                self.pending = Some(seq);
                // Commit success is not completion: stay Presenting until
                // wait() (or the next present's internal wait) confirms.
                self.state = DrmState::Presenting;
                Ok(())
            }
            Err(e) => {
                self.state = DrmState::Failed;
                Err(e)
            }
        }
    }

    fn wait(&mut self) -> Result<(), DisplayError> {
        match self.pending.take() {
            Some(seq) => match self.backend.wait(seq) {
                Ok(()) => {
                    self.state = DrmState::Completed;
                    Ok(())
                }
                Err(e) => {
                    self.pending = Some(seq);
                    self.state = DrmState::Failed;
                    Err(e)
                }
            },
            None => Ok(()),
        }
    }
}

fn frame_format(_frame: &Surface<'_>) -> PixelFormat {
    // Surface only exists in Gray8 today (kon-hal contract).
    PixelFormat::Gray8
}

#[cfg(test)]
mod tests {
    use super::*;
    use kon_hal::Size;

    fn mock_caps(partial: bool) -> DrmCapabilities {
        DrmCapabilities {
            connector_present: true,
            connector_name: Some("mock-0".into()),
            modes: vec![(1872, 1404)],
            supports_partial_refresh: partial,
            supports_atomic_commit: true,
        }
    }

    fn frame(w: u32, h: u32, value: u8) -> Vec<u8> {
        vec![value; (w * h) as usize]
    }

    #[test]
    fn mock_lifecycle_allocates_once_and_promotes_partial_to_full() {
        let mut display = DrmDisplay::new(MockDrmBackend::new(mock_caps(false))).unwrap();
        assert_eq!(display.state(), DrmState::Discovered);
        assert!(!display.info().partial_refresh);

        let data = frame(1872, 1404, 200);
        let surface = Surface::new(&data, Size::new(1872, 1404), 1872).unwrap();
        let damage = [Rect::new(0, 0, 100, 50)];
        display
            .present(surface, &damage, RefreshMode::Partial)
            .unwrap();
        // Commit success is not completion: still Presenting until wait().
        assert_eq!(display.state(), DrmState::Presenting);
        assert_eq!(display.last_sequence(), Some(1));

        let data2 = frame(1872, 1404, 90);
        let surface2 = Surface::new(&data2, Size::new(1872, 1404), 1872).unwrap();
        display
            .present(surface2, &damage, RefreshMode::Full)
            .unwrap();
        display.wait().unwrap();

        let commits = display.backend().commits();
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].requested, RefreshMode::Partial);
        assert_eq!(commits[0].effective, RefreshMode::Full); // promoted: caps say no partial
        assert_eq!(commits[1].effective, RefreshMode::Full);
        assert_eq!(commits[0].buffer_id, commits[1].buffer_id); // allocated once
        assert_eq!(
            display
                .backend()
                .buffer_bytes(commits[1].buffer_id)
                .unwrap()[0],
            90
        );
        // Second present internally waited seq 1 before reusing the buffer;
        // the explicit wait() afterwards confirmed seq 2.
        assert_eq!(display.backend().waits(), &[1, 2]);
    }

    #[test]
    fn mock_keeps_partial_when_backend_supports_it() {
        let mut display = DrmDisplay::new(MockDrmBackend::new(mock_caps(true))).unwrap();
        assert!(display.info().partial_refresh);
        let data = frame(1872, 1404, 10);
        let surface = Surface::new(&data, Size::new(1872, 1404), 1872).unwrap();
        display.present(surface, &[], RefreshMode::Partial).unwrap();
        assert_eq!(
            display.backend().commits()[0].effective,
            RefreshMode::Partial
        );
    }

    #[test]
    fn commit_failure_marks_failed_and_next_present_recovers() {
        let mut display = DrmDisplay::new(MockDrmBackend::new(mock_caps(true))).unwrap();
        display.backend_mut().fail_next_commit = true;
        let data = frame(1872, 1404, 1);
        let surface = Surface::new(&data, Size::new(1872, 1404), 1872).unwrap();
        assert!(display.present(surface, &[], RefreshMode::Full).is_err());
        assert_eq!(display.state(), DrmState::Failed);
        let surface = Surface::new(&data, Size::new(1872, 1404), 1872).unwrap();
        display.present(surface, &[], RefreshMode::Full).unwrap();
        assert_eq!(display.state(), DrmState::Presenting);
        display.wait().unwrap();
        assert_eq!(display.state(), DrmState::Completed);
    }

    #[test]
    fn blocked_backend_never_presents_and_never_modesets() {
        let mut display = DrmDisplay::new(BlockedDrmBackend::new("/dev/dri/card0")).unwrap();
        assert_eq!(display.state(), DrmState::Created); // no connector is claimed
        let data = frame(1872, 1404, 1);
        let surface = Surface::new(&data, Size::new(1872, 1404), 1872).unwrap();
        let err = display
            .present(surface, &[], RefreshMode::Full)
            .unwrap_err();
        assert!(
            matches!(err, DisplayError::Backend(ref m) if m.contains("BLOCKED")),
            "{err:?}"
        );
        assert_eq!(display.state(), DrmState::Failed);
        assert!(display.wait().is_ok()); // nothing in flight: no-op
    }
}
