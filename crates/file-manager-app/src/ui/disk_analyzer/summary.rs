//! Analyzer summary footer and count formatting.

use super::*;

// ================================================================================================
// Compact Bottom Summary Strip
// ================================================================================================

pub(super) fn render_summary_footer(
    ws: &Workspace,
    p: Palette,
    unit: SizeUnit,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let da = &ws.disk_analyzer;
    let Some(tree) = &da.tree else {
        return div().into_any_element();
    };
    let root = tree.get(tree.root);
    let total_logical = root.map(|r| r.logical_size).unwrap_or(0);
    let total_alloc = root.map(|r| r.allocated_size).unwrap_or(0);
    let root_capacity = root.and_then(|r| {
        resolve_node_capacity(
            da.target.as_ref(),
            tree,
            &ws.volumes,
            tree.root,
            &r.name,
            r.parent,
        )
    });
    let size_summary = if let Some((used_bytes, total_bytes)) = root_capacity {
        let free_bytes = total_bytes.saturating_sub(used_bytes);
        let pct = (used_bytes as f64 / total_bytes as f64) * 100.0;
        format!(
            "{} / {} used ({pct:.1}% • {} free)  •  {} scanned",
            format_size(used_bytes, unit),
            format_size(total_bytes, unit),
            format_size(free_bytes, unit),
            format_size(total_logical, unit),
        )
    } else {
        format!(
            "{} ({} allocated)",
            format_size(total_logical, unit),
            format_size(total_alloc, unit),
        )
    };
    let summary: SharedString = format!(
        "{size_summary}  •  {} files, {} folders  •  {:.2}s ({})",
        format_count(tree.total_files),
        format_count(tree.total_dirs),
        da.elapsed_ms as f64 / 1000.0,
        tree.engine.label(),
    )
    .into();
    let denied = tree.total_denied;

    h_flex()
        .w_full()
        .h(px(28.))
        .px_3()
        .gap_2()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .bg(p.chrome_bg())
        .border_t_1()
        .border_color(p.border_cut())
        .child(
            div()
                .truncate()
                .text_size(px(12.5))
                .text_color(solid(p.text_muted))
                .child(summary),
        )
        .when(denied > 0, |el| {
            el.child(
                h_flex()
                    .id("da-footer-denied")
                    .px_1p5()
                    .py_0p5()
                    .gap_1()
                    .flex_shrink_0()
                    .items_center()
                    .rounded(px(3.))
                    .cursor_pointer()
                    .bg(soft_tint(p.status_error, 0.12))
                    .text_size(px(11.5))
                    .text_color(solid(p.status_error))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_disk_denied_only(cx);
                    }))
                    .child(Icon::new(LucideIcon::Lock).xsmall())
                    .child(format!("{denied} access denied")),
            )
        })
        .into_any_element()
}

pub(super) fn format_count(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}
