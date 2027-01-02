#[allow(unsafe_code)]
pub(crate) fn demote_background_io() {
    // Best-effort Linux I/O idle scheduling class for the calling thread:
    // ioprio_set(IOPRIO_WHO_PROCESS = 1, who = 0, IOPRIO_PRIO_VALUE(IOPRIO_CLASS_IDLE = 3, 0)).
    const IOPRIO_WHO_PROCESS: libc::c_long = 1;
    const IOPRIO_SELF: libc::c_long = 0;
    const IOPRIO_CLASS_IDLE: libc::c_long = 3 << 13;
    // SAFETY: `SYS_ioprio_set` with `who = 0` scopes only the calling thread's
    // I/O scheduling class; failure on restricted kernels is harmlessly ignored.
    let _ = unsafe {
        libc::syscall(
            libc::SYS_ioprio_set,
            IOPRIO_WHO_PROCESS,
            IOPRIO_SELF,
            IOPRIO_CLASS_IDLE,
        )
    };
}
