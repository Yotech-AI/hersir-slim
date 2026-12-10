//! Processes this program starts get a group of their own, so that ending one ends what it started too.

/// Ends the process group that `pid` leads: the process itself and everything it started.
pub fn end_group(pid: u32) {
    #[cfg(unix)]
    if pid > 1 {
        // SAFETY: a plain signal to a process group this program made itself.
        unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
    }
    #[cfg(not(unix))]
    let _ = pid;
}
