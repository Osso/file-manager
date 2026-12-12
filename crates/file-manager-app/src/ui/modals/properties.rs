//! Properties modal card: read-only facts about one folder.

use super::*;
use std::os::unix::fs::MetadataExt as _;

/// `path`, its type, size, times and permissions; a gone folder still opens, saying so.
pub(super) fn render_properties_card(
    ws: &Workspace,
    path: &std::path::Path,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let rows = property_rows(ws, path);
    modal_card("properties-modal-card", 440., p, cx)
        .child(modal_title_bar("Properties", p.text_primary, p))
        .child(
            v_flex()
                .p_4()
                .gap_3()
                .children(
                    rows.into_iter()
                        .map(|(label, value)| property_row(label, value, p)),
                )
                .child(
                    h_flex().justify_end().child(
                        Button::new("properties-close")
                            .with_size(Size::Small)
                            .primary()
                            .label("Close")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_modal(cx);
                            })),
                    ),
                ),
        )
}

fn property_row(label: &'static str, value: SharedString, p: Palette) -> impl IntoElement {
    h_flex()
        .gap_3()
        .child(
            div()
                .w(px(110.))
                .flex_shrink_0()
                .text_xs()
                .font_semibold()
                .text_color(solid(p.text_muted))
                .child(label),
        )
        .child(
            div()
                .min_w_0()
                .text_xs()
                .text_color(solid(p.text_primary))
                .child(value),
        )
}

/// The (label, value) lines for `path`: existence, kind, size, times, permissions.
fn property_rows(ws: &Workspace, path: &std::path::Path) -> Vec<(&'static str, SharedString)> {
    let path_text = crate::ui::single_line_name(path.display().to_string().into());
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(err) => return vec![("Path", path_text), metadata_error_row(err)],
    };
    let kind = if meta.file_type().is_symlink() {
        "Folder (symbolic link)"
    } else if meta.is_dir() {
        "Folder"
    } else {
        "File"
    };
    let size: SharedString = match ws.cached_folder_size(path) {
        Some(size) => {
            crate::theme::format_known_size(size.bytes, size.partial, ws.settings.size_unit)
        }
        None => "—".to_string(),
    }
    .into();
    vec![
        ("Path", path_text),
        ("Type", kind.into()),
        ("Size", size),
        ("Modified", timestamp_text(meta.modified())),
        ("Created", timestamp_text(meta.created())),
        ("Accessed", timestamp_text(meta.accessed())),
        (
            "Permissions",
            format!("{:04o}", meta.mode() & 0o7777).into(),
        ),
    ]
}

fn metadata_error_row(err: std::io::Error) -> (&'static str, SharedString) {
    match err.kind() {
        std::io::ErrorKind::NotFound => ("Type", "Does not exist".into()),
        _ => ("Error", err.to_string().into()),
    }
}

#[test]
fn properties_distinguish_inaccessible_and_missing_folders() {
    use std::os::unix::fs::PermissionsExt;
    let parent = std::env::temp_dir().join(format!("fm-props-{}", std::process::id()));
    let child = parent.join("existing");
    std::fs::create_dir_all(&child).unwrap();
    let missing = parent.join("missing").symlink_metadata().unwrap_err();
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o000)).unwrap();
    let denied = child.symlink_metadata();
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::remove_dir_all(parent).unwrap();
    assert_eq!(
        metadata_error_row(missing),
        ("Type", "Does not exist".into())
    );
    // Privileged users can still inspect the child.
    if let Err(err) = denied {
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        let message = err.to_string();
        assert_eq!(metadata_error_row(err), ("Error", message.into()));
    }
}

fn timestamp_text(value: std::io::Result<std::time::SystemTime>) -> SharedString {
    match value {
        Ok(time) => match time.duration_since(std::time::UNIX_EPOCH) {
            Ok(elapsed) => {
                crate::theme::format_timestamp(elapsed.as_secs().min(i64::MAX as u64) as i64).into()
            }
            Err(_) => "—".into(),
        },
        Err(_) => "—".into(),
    }
}
