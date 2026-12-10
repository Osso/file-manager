//! OS Light/Dark appearance detection for automatic System theme selection.

use std::process::{Command, Stdio};

/// Whether the desktop asks for a dark theme. Asked in order: `GTK_THEME`, the GNOME color
/// scheme, the GNOME GTK theme name, KDE's color scheme; the first that names dark or light
/// decides. Dark when none does.
pub fn system_prefers_dark_mode() -> bool {
    let gtk_theme_env = || {
        let theme = std::env::var("GTK_THEME").ok()?;
        dark_or_light(&theme, "dark", "light")
    };
    let gnome_scheme = || {
        dark_or_light(
            &gnome_interface_setting("color-scheme")?,
            "prefer-dark",
            "prefer-light",
        )
    };
    let gnome_theme = || dark_or_light(&gnome_interface_setting("gtk-theme")?, "dark", "light");
    let kde_scheme = || {
        let kde = std::fs::read_to_string(dirs::config_dir()?.join("kdeglobals")).ok()?;
        kde.lines().find_map(|line| {
            let value = line.trim().strip_prefix("ColorScheme=")?;
            dark_or_light(value, "dark", "light")
        })
    };
    gtk_theme_env()
        .or_else(gnome_scheme)
        .or_else(gnome_theme)
        .or_else(kde_scheme)
        .unwrap_or(true)
}

/// `Some(true)` when `text` contains `dark` (ignoring case), `Some(false)` when it contains
/// `light`, else `None`.
fn dark_or_light(text: &str, dark: &str, light: &str) -> Option<bool> {
    let lower = text.to_ascii_lowercase();
    if lower.contains(dark) {
        Some(true)
    } else if lower.contains(light) {
        Some(false)
    } else {
        None
    }
}

/// `gsettings get org.gnome.desktop.interface <key>`; `None` when it cannot run or fails.
fn gnome_interface_setting(key: &str) -> Option<String> {
    let out = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", key])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}
