//! Native Windows SMB / UNC shared folder authentication, session enumeration, and teardown
//! via Win32 `WNet*` APIs.

use std::path::Path;

use texplorer_core::{normalize_smb_share_path, smb_server_ipc_path, smb_share_root};

/// Authenticates and connects a Windows SMB/UNC shared folder (e.g. `\\192.168.1.10\Share`).
/// Returns the normalized UNC path ready to navigate via `Location::Local`.
pub fn connect_smb_share(
    raw_path: &str,
    username: Option<&str>,
    password: Option<&str>,
) -> Result<String, String> {
    let unc = normalize_smb_share_path(raw_path)
        .ok_or_else(|| "Invalid SMB share path (expected \\\\server\\share).".to_string())?;

    #[cfg(target_os = "windows")]
    {
        windows_impl::wnet_connect(&unc, username, password)?;
        Ok(unc)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (username, password);
        Ok(unc)
    }
}

/// Force-disconnects an active Windows SMB/UNC share session.
///
/// When `cancel_ipc` is `true`, also tears down `\\server\IPC$` (ignoring `ERROR_NOT_CONNECTED`)
/// so Windows flushes cached SMB credentials for that server instead of silently keeping the
/// logon session alive.
pub fn disconnect_smb_share(raw_path: &str, cancel_ipc: bool) -> Result<(), String> {
    let unc = normalize_smb_share_path(raw_path)
        .ok_or_else(|| "Invalid SMB share path.".to_string())?;
    let share_root = smb_share_root(Path::new(&unc));
    let ipc = if cancel_ipc {
        smb_server_ipc_path(&unc)
    } else {
        None
    };

    #[cfg(target_os = "windows")]
    {
        windows_impl::wnet_disconnect(&unc, share_root.as_deref(), ipc.as_deref())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (unc, share_root, ipc);
        Ok(())
    }
}

/// Passively enumerates currently connected Windows SMB/UNC disk shares in the local logon
/// session via `WNetOpenEnumW(RESOURCE_CONNECTED)`. Sends zero network packets and never
/// attempts authentication.
pub fn list_connected_smb_shares() -> Vec<String> {
    #[cfg(target_os = "windows")]
    {
        windows_impl::wnet_list_connected_shares()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "windows")]
mod windows_impl {
    use std::collections::HashSet;
    use std::ffi::{OsStr, OsString, c_void};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::ptr;

    use texplorer_core::normalize_smb_share_path;
    use windows_sys::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_ALREADY_ASSIGNED, ERROR_BAD_NET_NAME, ERROR_BAD_NETPATH,
        ERROR_INVALID_PASSWORD, ERROR_LOGON_FAILURE, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS,
        ERROR_NOT_CONNECTED, ERROR_SESSION_CREDENTIAL_CONFLICT, HANDLE, NO_ERROR,
    };
    use windows_sys::Win32::NetworkManagement::WNet::{
        NETRESOURCEW, RESOURCE_CONNECTED, RESOURCETYPE_DISK, WNetAddConnection2W,
        WNetCancelConnection2W, WNetCloseEnum, WNetEnumResourceW, WNetOpenEnumW,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    unsafe fn read_wide_ptr(ptr: *const u16) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        let mut len = 0usize;
        while len < 4096 && unsafe { *ptr.add(len) } != 0 {
            len += 1;
        }
        if len == 0 {
            return None;
        }
        let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
        Some(OsString::from_wide(slice).to_string_lossy().into_owned())
    }

    pub fn wnet_connect(
        unc: &str,
        username: Option<&str>,
        password: Option<&str>,
    ) -> Result<(), String> {
        let mut remote_w = to_wide(unc);
        let user_w = username
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(to_wide);
        let pass_w = password.filter(|s| !s.is_empty()).map(to_wide);

        let nr = NETRESOURCEW {
            dwScope: 0,
            dwType: RESOURCETYPE_DISK,
            dwDisplayType: 0,
            dwUsage: 0,
            lpLocalName: ptr::null_mut(),
            lpRemoteName: remote_w.as_mut_ptr(),
            lpComment: ptr::null_mut(),
            lpProvider: ptr::null_mut(),
        };

        let user_ptr = user_w.as_ref().map_or(ptr::null(), |v| v.as_ptr());
        let pass_ptr = pass_w.as_ref().map_or(ptr::null(), |v| v.as_ptr());

        let mut code = unsafe { WNetAddConnection2W(&nr, pass_ptr, user_ptr, 0) };
        if code == ERROR_SESSION_CREDENTIAL_CONFLICT {
            // If an existing session to the same host exists with different credentials,
            // verify if the share is already reachable; otherwise cancel and retry once.
            if std::fs::read_dir(unc).is_ok() {
                return Ok(());
            }
            let _ = unsafe { WNetCancelConnection2W(remote_w.as_ptr(), 0, 1) };
            code = unsafe { WNetAddConnection2W(&nr, pass_ptr, user_ptr, 0) };
        }

        match code {
            NO_ERROR | ERROR_ALREADY_ASSIGNED => Ok(()),
            ERROR_LOGON_FAILURE | ERROR_INVALID_PASSWORD | ERROR_ACCESS_DENIED => {
                Err(format!("Access denied connecting to {unc} — check username and password."))
            }
            ERROR_BAD_NETPATH | ERROR_BAD_NET_NAME => {
                Err(format!("Network share {unc} was not found or is unreachable."))
            }
            ERROR_SESSION_CREDENTIAL_CONFLICT => Err(format!(
                "Windows already has an active session to this server with different credentials ({unc})."
            )),
            other => Err(format!("Could not connect to {unc} (Win32 error {other}).")),
        }
    }

    pub fn wnet_disconnect(
        unc: &str,
        share_root: Option<&str>,
        ipc: Option<&str>,
    ) -> Result<(), String> {
        let remote_w = to_wide(unc);
        // Force disconnect (`fForce = 1`) so cached redirector/explorer handles do not silently
        // leave the SMB session alive.
        let mut code = unsafe { WNetCancelConnection2W(remote_w.as_ptr(), 0, 1) };
        if code == ERROR_NOT_CONNECTED
            && let Some(root) = share_root
            && !root.eq_ignore_ascii_case(unc)
        {
            let root_w = to_wide(root);
            code = unsafe { WNetCancelConnection2W(root_w.as_ptr(), 0, 1) };
        }
        if let Some(ipc_path) = ipc {
            let ipc_w = to_wide(ipc_path);
            let _ = unsafe { WNetCancelConnection2W(ipc_w.as_ptr(), 0, 1) };
        }
        match code {
            NO_ERROR | ERROR_NOT_CONNECTED => Ok(()),
            other => Err(format!("Failed to disconnect {unc} (Win32 error {other}).")),
        }
    }

    pub fn wnet_list_connected_shares() -> Vec<String> {
        let mut handle: HANDLE = ptr::null_mut();
        let open_res = unsafe {
            WNetOpenEnumW(
                RESOURCE_CONNECTED,
                RESOURCETYPE_DISK,
                0,
                ptr::null(),
                &mut handle,
            )
        };
        if open_res != NO_ERROR || handle.is_null() {
            return Vec::new();
        }

        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let mut buf_u64 = vec![0u64; 2048];

        loop {
            let mut count: u32 = u32::MAX;
            let mut buf_size: u32 = (buf_u64.len() * std::mem::size_of::<u64>()) as u32;
            let res = unsafe {
                WNetEnumResourceW(
                    handle,
                    &mut count,
                    buf_u64.as_mut_ptr() as *mut c_void,
                    &mut buf_size,
                )
            };
            if res == ERROR_NO_MORE_ITEMS {
                break;
            }
            if res != NO_ERROR && res != ERROR_MORE_DATA {
                break;
            }
            let entries = buf_u64.as_ptr() as *const NETRESOURCEW;
            for idx in 0..count as usize {
                let entry = unsafe { &*entries.add(idx) };
                if let Some(remote) = unsafe { read_wide_ptr(entry.lpRemoteName) }
                    && let Some(norm) = normalize_smb_share_path(&remote)
                {
                    let lower = norm.to_ascii_lowercase();
                    if !lower.ends_with(r"\ipc$") && seen.insert(lower) {
                        out.push(norm);
                    }
                }
            }
            if res != ERROR_MORE_DATA {
                break;
            }
        }

        unsafe {
            let _ = WNetCloseEnum(handle);
        }
        out
    }
}
