//! OS Light/Dark appearance detection for automatic System theme selection.

/// Returns `true` when the OS prefers dark mode for desktop applications.
#[cfg(target_os = "windows")]
pub fn system_prefers_dark_mode() -> bool {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };

    let subkey: Vec<u16> =
        "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
            .encode_utf16()
            .collect();
    let value_name: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();

    let mut key: HKEY = std::ptr::null_mut();
    let open_rc =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut key) };
    if open_rc != 0 {
        return true;
    }

    let mut reg_type: u32 = 0;
    let mut data: u32 = 0;
    let mut data_len: u32 = std::mem::size_of::<u32>() as u32;
    let query_rc = unsafe {
        RegQueryValueExW(
            key,
            value_name.as_ptr(),
            std::ptr::null(),
            &mut reg_type,
            &mut data as *mut u32 as *mut u8,
            &mut data_len,
        )
    };
    unsafe {
        RegCloseKey(key);
    }

    if query_rc == 0 && reg_type == REG_DWORD {
        data == 0
    } else {
        true
    }
}

#[cfg(target_os = "linux")]
pub fn system_prefers_dark_mode() -> bool {
    use std::process::{Command, Stdio};

    if let Ok(gtk_theme) = std::env::var("GTK_THEME") {
        let lower = gtk_theme.to_ascii_lowercase();
        if lower.contains("dark") {
            return true;
        }
        if lower.contains("light") {
            return false;
        }
    }

    if let Ok(out) = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        && out.status.success()
    {
        let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
        if text.contains("prefer-dark") {
            return true;
        }
        if text.contains("prefer-light") {
            return false;
        }
    }

    if let Ok(out) = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "gtk-theme"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        && out.status.success()
    {
        let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
        if text.contains("dark") {
            return true;
        }
        if text.contains("light") {
            return false;
        }
    }

    if let Some(cfg_dir) = dirs::config_dir()
        && let Ok(kde) = std::fs::read_to_string(cfg_dir.join("kdeglobals"))
    {
        for line in kde.lines() {
            if let Some(val) = line.trim().strip_prefix("ColorScheme=") {
                let lower = val.to_ascii_lowercase();
                if lower.contains("dark") {
                    return true;
                }
                if lower.contains("light") {
                    return false;
                }
            }
        }
    }

    true
}

#[cfg(all(not(target_os = "windows"), not(target_os = "linux")))]
pub fn system_prefers_dark_mode() -> bool {
    true
}
