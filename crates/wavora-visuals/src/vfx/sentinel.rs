//! Crash / GPU-TDR safe-mode sentinel for external VFX packs (`[INV-VFX-03]`).
//!
//! Before activating an external pack, the host records its ID in
//! `<state_dir>/vfx_pending`. After 3 successful frame submissions, the
//! sentinel is cleared. If a buggy or infinite-loop shader triggers a process
//! crash or GPU driver reset, the next startup detects the lingering sentinel,
//! quarantines that pack ID, and falls back to `Chroma Wave`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Number of successful frame submissions required before an activated external
/// VFX pack is considered stable.
pub const STABLE_FRAME_THRESHOLD: u32 = 3;

const PENDING_FILE: &str = "vfx_pending";
const QUARANTINE_FILE: &str = "vfx_quarantine.txt";

/// Tracks pending external VFX activation and quarantined pack IDs.
#[derive(Debug, Clone)]
pub struct VfxSentinel {
    state_dir: PathBuf,
    quarantined: BTreeSet<String>,
    pending_frames: Option<u32>,
}

impl VfxSentinel {
    /// Initializes the sentinel from `state_dir`. If a lingering `vfx_pending`
    /// file exists from an interrupted prior run, its pack ID is quarantined
    /// and returned so the caller can surface a diagnostic toast.
    #[must_use]
    pub fn open(state_dir: &Path) -> (Self, Option<String>) {
        let mut quarantined = load_quarantine(&state_dir.join(QUARANTINE_FILE));
        let pending_path = state_dir.join(PENDING_FILE);
        let crashed_id = fs::read_to_string(&pending_path)
            .ok()
            .map(|raw| raw.trim().to_owned())
            .filter(|id| !id.is_empty());

        if let Some(id) = &crashed_id {
            quarantined.insert(id.clone());
            let _ = save_quarantine(&state_dir.join(QUARANTINE_FILE), &quarantined);
            let _ = fs::remove_file(&pending_path);
        }

        (
            Self {
                state_dir: state_dir.to_path_buf(),
                quarantined,
                pending_frames: None,
            },
            crashed_id,
        )
    }

    /// Returns `true` if `pack_id` was quarantined after a previous crash.
    #[must_use]
    pub fn is_quarantined(&self, pack_id: &str) -> bool {
        self.quarantined.contains(pack_id)
    }

    /// All currently quarantined pack IDs.
    #[must_use]
    pub fn quarantined_ids(&self) -> &BTreeSet<String> {
        &self.quarantined
    }

    /// Removes `pack_id` from quarantine (e.g., after the user explicitly
    /// retries or edits the pack during development).
    pub fn clear_quarantine(&mut self, pack_id: &str) {
        if self.quarantined.remove(pack_id) {
            let _ = save_quarantine(&self.state_dir.join(QUARANTINE_FILE), &self.quarantined);
        }
    }

    /// Marks `pack_id` as pending activation before its first GPU dispatch.
    pub fn begin_activation(&mut self, pack_id: &str) {
        self.pending_frames = Some(0);
        let _ = fs::create_dir_all(&self.state_dir);
        let _ = fs::write(self.state_dir.join(PENDING_FILE), pack_id);
    }

    /// Count a frame once its final pass is queued. GPU completion is asynchronous.
    pub fn note_frame_submitted(&mut self) {
        if let Some(count) = &mut self.pending_frames {
            *count += 1;
            if *count >= STABLE_FRAME_THRESHOLD {
                self.clear_pending();
            }
        }
    }

    /// Clears any active pending sentinel when switching back to a built-in
    /// effect cleanly.
    pub fn clear_pending(&mut self) {
        if self.pending_frames.take().is_some() {
            let _ = fs::remove_file(self.state_dir.join(PENDING_FILE));
        }
    }
}

fn load_quarantine(path: &Path) -> BTreeSet<String> {
    fs::read_to_string(path)
        .map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn save_quarantine(path: &Path, ids: &BTreeSet<String>) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut buf = String::new();
    for id in ids {
        buf.push_str(id);
        buf.push('\n');
    }
    fs::write(path, buf)
}
