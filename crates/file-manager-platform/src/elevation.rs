//! Process elevation detection used by file operations and service controls.

pub fn is_elevated() -> bool {
    unsafe { libc::geteuid() == 0 }
}
