use super::{apply_shape_and_fonts, count_noun, format_size, format_timestamp_in};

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
}

#[test]
fn count_noun_uses_singular_only_for_one() {
    assert_eq!(count_noun(0, "item"), "0 items");
    assert_eq!(count_noun(1, "item"), "1 item");
    assert_eq!(count_noun(2, "folder"), "2 folders");
    assert_eq!(count_noun(1234, "file"), "1,234 files");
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
