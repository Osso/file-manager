//! OS Light/Dark appearance detection for automatic System theme selection.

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
