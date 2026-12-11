//! Fields of the kernel's mount tables (`/proc/self/mounts`, `/proc/self/mountinfo`).

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt as _;

/// The space-separated fields of a mount-table line. The kernel writes names byte for byte
/// (only space, tab, line break and `\` are escaped), so a name may not be UTF-8.
pub fn mount_fields(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    line.split(u8::is_ascii_whitespace)
        .filter(|field| !field.is_empty())
}

/// Unescapes octal sequences used in `/proc/mounts` (e.g. `\040` for space).
pub fn unescape_proc_mount_field(bytes: &[u8]) -> OsString {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && bytes[i + 1].is_ascii_digit()
            && bytes[i + 2].is_ascii_digit()
            && bytes[i + 3].is_ascii_digit()
        {
            let d1 = bytes[i + 1] - b'0';
            let d2 = bytes[i + 2] - b'0';
            let d3 = bytes[i + 3] - b'0';
            if d1 <= 3 && d2 <= 7 && d3 <= 7 {
                out.push((d1 << 6) | (d2 << 3) | d3);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    OsString::from_vec(out)
}
