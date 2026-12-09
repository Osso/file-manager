//! Commented starter configuration template.

pub(super) const STARTER_TEMPLATE: &str = r###"# ==============================================================================
# File Manager Configuration (Live-Reloaded)
# ==============================================================================
# Linux:   ~/.config/file-manager/config.toml  ($XDG_CONFIG_HOME/file-manager/config.toml)
# Windows: %APPDATA%\File Manager\config.toml
#
# Save this file in any editor (Neovim, VS Code, Nano, etc.) to reload colors,
# typography, layout, and scripts instantly without restarting File Manager.
# Changes made in the Settings UI preserve your comments in this file.

[appearance]
# Preset: "files_system" | "files_dark" | "files_light" | "obsidian_dark" | "pi_dark"
theme = "files_system"
# Accent: "files_blue" | "files_cobalt" | "files_teal" | "emerald" | "violet" | "monochrome" | "pi_blue"
accent = "files_blue"
# Optional external TOML palette file (relative to config dir or absolute, supports ~/):
# Ideal for Catppuccin, Gruvbox, Tokyo Night, pywal, or matugen templates!
# theme_file = "themes/catppuccin-mocha.toml"
# Backdrop (Windows): "none" | "acrylic" | "mica" | "mica_alt" | "transparent"
window_backdrop = "none"
backdrop_opacity = 78
# Icons: "system_files" | "system_all" | "minimal"
icon_style = "system_files"
# Linux Freedesktop icon theme ("auto" follows GTK/KDE, or e.g. "Papirus-Dark", "Adwaita")
icon_theme = "auto"
# Optional font overrides (uncomment to customize):
# font_family = "Inter"
# mono_font_family = "JetBrainsMono Nerd Font"
font_size_px = 15
mono_font_size_px = 13
# Interface size: "smallest" | "small" | "normal" | "big" | "biggest"
# Scales text, toolbar and buttons, rows and icons together.
interface_size = "normal"
# Grid tile size in pixels (80..=180, default 116)
grid_item_size = 116
# Corner radius in pixels
radius = 4
row_radius = 6

[colors]
# Uncomment any hex color below to override the active theme / theme_file:
# bg_base = "#1e1e2e"
# bg_surface = "#181825"
# bg_elevated = "#313244"
# bg_hover = "#45475a"
# border_subtle = "#313244"
# border = "#45475a"
# text_primary = "#cdd6f4"
# text_secondary = "#bac2de"
# text_muted = "#6c7086"
# accent = "#89b4fa"
# accent_hover = "#b4befe"
# accent_fg = "#11111b"
# status_success = "#a6e3a1"
# status_warning = "#f9e2af"
# status_error = "#f38ba8"
# status_info = "#89dceb"

[layout]
# size_unit: "binary" (KiB/MiB/GiB) | "decimal" (KB/MB/GB)
size_unit = "binary"
# default_view_mode: "columns" | "details" | "grid" | "compact"
default_view_mode = "columns"
# default_group_by: "none" | "type" | "date_modified"
default_group_by = "none"
show_tabs = true
show_brand_title = true
show_hidden_files = false
show_file_extensions = true
show_sidebar = true
show_inspector = false

[behavior]
calculate_folder_sizes = true
use_mft_service = true
restore_tabs_on_startup = true
sync_gtk_bookmarks = true

[tools]
terminal_command = "wt.exe"
editor_command = "code"
quicklook_video_muted = true
quicklook_video_volume = 70

# Custom context-menu scripts can be placed as executables in <config_dir>/scripts/
# OR declared explicitly below:
# [[scripts]]
# name = "Optimize PNG"
# command = "oxipng"
# args = ["-o", "4"]
# extensions = ["png"]
# target = "files"       # "any" | "files" | "folders" | "background"
# terminal = false
# confirm = false
"###;
