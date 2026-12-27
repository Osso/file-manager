use super::{apply_shape_and_fonts, format_size, format_timestamp_in, override_notes};
use super::{apply_theme, resolve_palette, solid};
use file_manager_core::{AccentPreset, AppSettings, ColorOverrides, ThemePreset};
use gpui_kit::TestAppContext;

#[gpui_kit::test]
fn widget_colours_follow_live_theme_and_accent_changes(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        for theme in [
            ThemePreset::FilesLight,
            ThemePreset::FilesDark,
            ThemePreset::ObsidianDark,
            ThemePreset::PiDark,
            ThemePreset::PiSystem,
        ] {
            for accent in AccentPreset::ALL {
                let settings = AppSettings {
                    theme,
                    accent,
                    ..Default::default()
                };
                let colours = resolve_palette(theme, accent, false);
                apply_theme(colours, &settings, cx);
                let widgets = gpui_widgets::Palette::of(cx);
                assert_eq!(widgets.dark, colours.is_dark);
                assert_eq!(widgets.raised, solid(colours.bg_elevated));
                assert_eq!(widgets.text, solid(colours.text_primary));
                assert_eq!(widgets.accent, solid(colours.accent_primary));
                assert_eq!(widgets.on_accent, solid(colours.accent_fg));
            }
        }
    });
}

/// Which override wins over the Theme/Accent pills: a theme_file's mode overrides the
/// Theme row; an accent override names `[colors]` when inline sets it, else the theme
/// file; no override means the saved pill decides.
#[test]
fn override_notes_name_the_winning_override() {
    let inline = ColorOverrides {
        accent: Some(0x112233),
        ..Default::default()
    };
    let named = override_notes(&inline, &inline, None, None);
    assert_eq!(
        named,
        (
            None,
            Some("Overridden by [colors] in config.toml — #112233".to_string())
        )
    );

    let from_file = ColorOverrides {
        accent: Some(0xaabbcc),
        ..Default::default()
    };
    let named = override_notes(
        &from_file,
        &ColorOverrides::default(),
        Some(true),
        Some("mocha"),
    );
    assert_eq!(
        named,
        (
            Some("Overridden by theme_file \"mocha\" — forces dark mode".to_string()),
            Some("Overridden by theme_file \"mocha\" — #aabbcc".to_string())
        )
    );

    let named = override_notes(
        &ColorOverrides::default(),
        &ColorOverrides::default(),
        Some(false),
        Some("mocha"),
    );
    assert_eq!(
        named.0,
        Some("Overridden by theme_file \"mocha\" — forces light mode".to_string())
    );
    assert_eq!(named.1, None);

    // A theme_file with no mode and no accent overrides nothing, so both rows stay silent.
    let named = override_notes(
        &ColorOverrides::default(),
        &ColorOverrides::default(),
        None,
        Some("mocha"),
    );
    assert_eq!(named, (None, None));

    // No theme name recorded: the note still names the theme_file source generically.
    let named = override_notes(&from_file, &ColorOverrides::default(), None, None);
    assert_eq!(
        named.1,
        Some("Overridden by theme_file \"theme_file\" — #aabbcc".to_string())
    );
}

/// Regression guard: when the accent override is set, the resolved palette shows its
/// hex, not the saved accent preset's — so the Accent row must say what wins.
#[test]
fn overridden_accent_wins_over_the_saved_preset() {
    let colors = ColorOverrides {
        accent: Some(0xff0000),
        ..Default::default()
    };
    let settings = file_manager_core::AppSettings::default();
    assert_ne!(settings.theme, ThemePreset::FilesLight);
    let p = super::resolve_palette_with_overrides(&settings, &colors, None, true);
    assert_eq!(p.accent_primary, 0xff0000);
}

#[test]
fn noctalia_replaces_the_preset_but_not_explicit_colors() {
    let accent = pi_theme::noctalia::Accent {
        color: 0xe6b450,
        foreground: 0x0b0e14,
    };
    let settings = file_manager_core::AppSettings::default();
    let mut p = super::resolve_palette(settings.theme, settings.accent, true);
    let mut colors = ColorOverrides::default();
    super::palette::apply_accent_overrides(&mut p, &colors, Some(accent));
    assert_eq!((p.accent_primary, p.accent_fg), (0xe6b450, 0x0b0e14));
    colors.accent_fg = Some(0x123456);
    super::palette::apply_accent_overrides(&mut p, &colors, Some(accent));
    assert_eq!((p.accent_primary, p.accent_fg), (0xe6b450, 0x123456));
    colors.accent = Some(0x000000);
    colors.accent_fg = None;
    super::palette::apply_accent_overrides(&mut p, &colors, Some(accent));
    assert_eq!((p.accent_primary, p.accent_fg), (0, 0xffffff));
}

#[test]
fn format_timestamp_uses_the_offset_in_effect_at_that_time() {
    let chicago = jiff::tz::TimeZone::get("America/Chicago").unwrap();
    // 2025-05-05 10:05 UTC is CDT (-5); 2026-01-01 16:00 UTC is CST (-6).
    assert_eq!(
        format_timestamp_in(1_746_439_500, &chicago),
        "2025-05-05 05:05"
    );
    assert_eq!(
        format_timestamp_in(1_767_283_200, &chicago),
        "2026-01-01 10:00"
    );
    assert_eq!(format_timestamp_in(0, &chicago), "—");
    // 1969-07-20 00:00 UTC.
    assert_eq!(
        format_timestamp_in(-14_256_000, &chicago),
        "1969-07-19 19:00"
    );
}

/// Sizes keep three significant digits after rounding, so a value just under a unit shows in
/// the next unit and the precision follows the rounded number.
#[test]
fn a_size_just_under_a_unit_shows_in_the_next_unit() {
    use file_manager_core::SizeUnit::{Binary, Decimal};
    assert_eq!(format_size(1_048_575, Binary), "1.00 MiB");
    assert_eq!(format_size(999_999, Decimal), "1.00 MB");
    assert_eq!(format_size(102_350, Binary), "100 KiB");
    assert_eq!(format_size(9_996, Decimal), "10.0 KB");
    assert_eq!(format_size(1_536, Binary), "1.50 KiB");
    assert_eq!(format_size(1_023, Binary), "1023 B");
    assert_eq!(format_size(123_456_789, Decimal), "123 MB");
}

/// A font family removed from the config goes back to the theme's default, not the last one
/// set (the reload applies settings onto the live theme).
#[test]
fn a_removed_font_family_goes_back_to_the_default() {
    let mut theme = gpui_kit::component::Theme::default();
    let (sans, mono) = (theme.font_family.clone(), theme.mono_font_family.clone());
    let mut settings = file_manager_core::AppSettings::default();
    apply_shape_and_fonts(&mut theme, &settings);
    settings.font_family = Some(" Inter ".to_string());
    settings.mono_font_family = Some("Iosevka".to_string());
    apply_shape_and_fonts(&mut theme, &settings);
    assert_eq!(
        (theme.font_family.as_ref(), theme.mono_font_family.as_ref()),
        ("Inter", "Iosevka")
    );
    settings.font_family = None;
    settings.mono_font_family = Some("  ".to_string());
    apply_shape_and_fonts(&mut theme, &settings);
    assert_eq!(
        (theme.font_family.clone(), theme.mono_font_family.clone()),
        (sans, mono)
    );
}

/// Ayu's light accent is about 2:1 on a light surface; a dark theme keeps the accent.
#[test]
fn accent_text_is_readable_on_light_surfaces() {
    let palette = |dark| {
        let mut p = resolve_palette(ThemePreset::PiSystem, AccentPreset::System, dark);
        p.accent_primary = 0xff8f40;
        p
    };
    let light = palette(false);
    for surface in [light.bg_base, light.bg_surface, light.bg_elevated] {
        let contrast = gpui_widgets::contrast(solid(light.accent_text()), solid(surface));
        assert!(contrast >= 4.45, "{contrast} on {surface:06x}");
    }
    assert_eq!(palette(true).accent_text(), 0xff8f40);
}
