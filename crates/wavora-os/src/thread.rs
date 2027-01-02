//! Background thread scheduling helpers.

use crate::sys;

/// Best-effort demotion of the calling worker thread to background CPU/I/O
/// priority so library indexing stays polite during interactive playback.
pub fn demote_background_thread() {
    sys::demote_background_thread();
}
