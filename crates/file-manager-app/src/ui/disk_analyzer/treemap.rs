//! Interactive treemap rendering.

use super::*;

// ================================================================================================
// GPU Squarified Treemap View (Dynamic Theme-Aware)
// ================================================================================================

pub(super) fn render_treemap_pane(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let da = &ws.disk_analyzer;
    let Some(tree) = da.tree.clone() else {
        return div().size_full().bg(solid(p.bg_base)).into_any_element();
    };

    let unit = ws.settings.size_unit;
    let show_hidden = ws.settings.show_hidden_files;
    let treemap_root = da
        .treemap_root
        .filter(|&id| tree.get(id).is_some_and(|n| !n.removed))
        .unwrap_or(tree.root);
    let can_go_up =
        treemap_root != tree.root && tree.get(treemap_root).and_then(|n| n.parent).is_some();

    let mut crumbs: Vec<(NodeId, SharedString)> = Vec::new();
    let mut cursor = Some(treemap_root);
    while let Some(cid) = cursor {
        if let Some(n) = tree.get(cid) {
            crumbs.push((cid, SharedString::new(Arc::clone(&n.name))));
            if cid == tree.root {
                break;
            }
            cursor = n.parent;
        } else {
            break;
        }
    }
    crumbs.reverse();

    let active_hover = da
        .treemap_hovered
        .or(da.list_hovered)
        .filter(|&hid| hid != treemap_root);
    let hover_from_list = da.treemap_hovered.is_none() && active_hover.is_some();

    let hover_info: Option<(Option<SharedString>, SharedString, SharedString)> = active_hover
        .and_then(|hid| {
            let node = tree.get(hid)?;
            let parent_prefix = tree.full_path(hid).and_then(|fp| {
                let parent = fp.parent()?;
                let s = parent.to_string_lossy();
                if s.is_empty() {
                    None
                } else {
                    Some(SharedString::from(format_parent_prefix(&s)))
                }
            });
            let item_name = SharedString::new(Arc::clone(&node.name));
            let root_sz = tree.get(treemap_root).map(|r| r.logical_size).unwrap_or(0);
            let pct = if root_sz == 0 {
                0.0
            } else {
                (node.logical_size as f64 / root_sz as f64 * 100.0).clamp(0.0, 100.0)
            };
            Some((
                parent_prefix,
                item_name,
                SharedString::from(format!(
                    "{} ({:.1}%)",
                    format_size(node.logical_size, unit),
                    pct
                )),
            ))
        });
    let has_hover_info = hover_info.is_some();

    let cache_for_canvas = da.treemap_cache.clone();
    let cache_for_paint = da.treemap_cache.clone();
    let tree_for_prepaint = tree.clone();
    let tree_for_paint = tree;
    let tree_version = da.tree_version;
    let selected_node = da.selected_node;
    let hovered_node = active_hover;
    let palette_key = (p.is_dark, p.text_primary, p.text_muted);

    v_flex()
        .size_full()
        .bg(solid(p.bg_base))
        .overflow_hidden()
        // Treemap Header Bar (Zoom Breadcrumbs + Live Hover Readout / Legend)
        .child(
            h_flex()
                .w_full()
                .h(px(28.))
                .px_2p5()
                .gap_2()
                .flex_shrink_0()
                .items_center()
                .justify_between()
                .bg(solid(p.bg_surface))
                .border_b_1()
                .border_color(solid(p.border_subtle))
                .child(
                    h_flex()
                        .min_w_0()
                        .when(!has_hover_info, |r| r.flex_1())
                        .when(has_hover_info, |r| r.flex_shrink_0().max_w(px(260.)))
                        .items_center()
                        .gap_1()
                        .overflow_hidden()
                        .when(can_go_up, |row| {
                            row.child(
                                Button::new("da-tm-up-btn")
                                    .with_size(Size::XSmall)
                                    .ghost()
                                    .icon(LucideIcon::ArrowUp)
                                    .tooltip("Zoom Out One Level")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.disk_treemap_zoom_up(cx);
                                    })),
                            )
                        })
                        .children(crumbs.into_iter().enumerate().map(|(ix, (cid, label))| {
                            let is_last = cid == treemap_root;
                            h_flex()
                                .items_center()
                                .gap_0p5()
                                .flex_shrink_0()
                                .when(ix > 0, |el| {
                                    el.child(
                                        Icon::new(LucideIcon::ChevronRight)
                                            .xsmall()
                                            .text_color(solid(p.text_muted)),
                                    )
                                })
                                .child(
                                    div()
                                        .id(("da-tm-crumb", ix))
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(px(RADIUS_CONTROL))
                                        .cursor_pointer()
                                        .text_xs()
                                        .when(is_last, |d| {
                                            d.font_semibold().text_color(solid(p.text_primary))
                                        })
                                        .when(!is_last, |d| {
                                            d.text_color(solid(p.text_secondary)).hover(move |s| {
                                                s.bg(solid(p.bg_elevated))
                                                    .text_color(solid(p.text_primary))
                                            })
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_disk_treemap_root(cid, cx);
                                        }))
                                        .child(label),
                                )
                        })),
                )
                .child(
                    h_flex()
                        .when(has_hover_info, |r| r.flex_1().min_w_0().justify_end())
                        .when(!has_hover_info, |r| r.flex_shrink_0())
                        .items_center()
                        .gap_2()
                        .child(
                            if let Some((parent_prefix, item_name, size_pct)) = hover_info {
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .justify_end()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        h_flex()
                                            .min_w_0()
                                            .flex_1()
                                            .justify_end()
                                            .items_center()
                                            .overflow_hidden()
                                            .when_some(parent_prefix, |row, prefix| {
                                                row.child(
                                                    div()
                                                        .min_w_0()
                                                        .flex_shrink(1.0)
                                                        .truncate()
                                                        .text_xs()
                                                        .text_color(solid(p.text_muted))
                                                        .child(prefix),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .max_w(px(320.))
                                                    .truncate()
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(solid(p.text_primary))
                                                    .child(item_name),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(solid(p.accent_primary))
                                            .child(size_pct),
                                    )
                                    .into_any_element()
                            } else {
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .children(TREEMAP_LEGEND_ITEMS.into_iter().map(
                                        |(label, color)| {
                                            h_flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .w(px(7.))
                                                        .h(px(7.))
                                                        .rounded(px(2.))
                                                        .bg(solid(color)),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(solid(p.text_muted))
                                                        .child(label),
                                                )
                                        },
                                    ))
                                    .into_any_element()
                            },
                        )
                        .child(
                            Button::new("da-tm-hide-btn")
                                .with_size(Size::XSmall)
                                .ghost()
                                .icon(IconName::Close)
                                .tooltip("Hide Treemap")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_disk_treemap(cx);
                                })),
                        ),
                ),
        )
        // GPU Canvas
        .child(
            div()
                .id("da-treemap-canvas-wrap")
                .flex_1()
                .min_h_0()
                .w_full()
                .bg(solid(p.bg_base))
                .cursor_pointer()
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if !*hovered {
                        this.clear_disk_treemap_hover(cx);
                    }
                }))
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    this.handle_disk_treemap_hover(event.position, cx);
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        this.handle_disk_treemap_click(event.position, event.click_count, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.handle_disk_treemap_right_click(event.position, cx);
                    }),
                )
                .child(
                    canvas(
                        move |bounds: Bounds<Pixels>, window, _cx| {
                            let w = f32::from(bounds.size.width).max(0.0);
                            let h = f32::from(bounds.size.height).max(0.0);
                            let mut cache = cache_for_canvas.borrow_mut();
                            cache.bounds = bounds;
                            cache.origin = bounds.origin;
                            let needs_recompute = cache.tree_version != tree_version
                                || cache.root_id != treemap_root
                                || cache.show_hidden != show_hidden
                                || cache.size_unit != unit
                                || cache.palette_key != palette_key
                                || (cache.width - w).abs() > 1.5
                                || (cache.height - h).abs() > 1.5;
                            if needs_recompute {
                                cache.layout = TreemapLayout::compute(
                                    &tree_for_prepaint,
                                    treemap_root,
                                    w,
                                    h,
                                    show_hidden,
                                );

                                let base_font = window.text_style().font();
                                let mut bold_font = base_font.clone();
                                bold_font.weight = FontWeight::SEMIBOLD;
                                let font_size = px(10.5);
                                let text_sys = window.text_system();

                                cache.shaped_headers = cache
                                    .layout
                                    .headers
                                    .iter()
                                    .filter_map(|hdr| {
                                        let node = tree_for_prepaint.get(hdr.node_id)?;
                                        let name_str = node.name.replace('\n', " ");
                                        let show_size = hdr.w >= 135.0;
                                        let (full_text, runs) = if show_size {
                                            let size_suffix = format!(
                                                "  {}",
                                                format_size(node.logical_size, unit)
                                            );
                                            let name_len = name_str.len();
                                            let suffix_len = size_suffix.len();
                                            let combined = format!("{name_str}{size_suffix}");
                                            (
                                                SharedString::from(combined),
                                                vec![
                                                    TextRun {
                                                        len: name_len,
                                                        font: bold_font.clone(),
                                                        color: solid(p.text_primary),
                                                        background_color: None,
                                                        underline: None,
                                                        strikethrough: None,
                                                    },
                                                    TextRun {
                                                        len: suffix_len,
                                                        font: base_font.clone(),
                                                        color: solid(p.text_muted),
                                                        background_color: None,
                                                        underline: None,
                                                        strikethrough: None,
                                                    },
                                                ],
                                            )
                                        } else {
                                            let name_len = name_str.len();
                                            (
                                                SharedString::from(name_str),
                                                vec![TextRun {
                                                    len: name_len,
                                                    font: bold_font.clone(),
                                                    color: solid(p.text_primary),
                                                    background_color: None,
                                                    underline: None,
                                                    strikethrough: None,
                                                }],
                                            )
                                        };
                                        let line =
                                            text_sys.shape_line(full_text, font_size, &runs, None);
                                        Some(ShapedFolderHeader {
                                            x: hdr.x,
                                            y: hdr.y,
                                            w: hdr.w,
                                            h: hdr.h,
                                            line,
                                        })
                                    })
                                    .collect();

                                cache.tree_version = tree_version;
                                cache.root_id = treemap_root;
                                cache.show_hidden = show_hidden;
                                cache.size_unit = unit;
                                cache.palette_key = palette_key;
                                cache.width = w;
                                cache.height = h;
                            }
                        },
                        move |bounds: Bounds<Pixels>, (), window, cx| {
                            window.paint_quad(fill(bounds, solid(p.bg_base)));

                            let cache = cache_for_paint.borrow();
                            let ox = f32::from(bounds.origin.x);
                            let oy = f32::from(bounds.origin.y);

                            // 1. Folder container plates adapted to active theme palette
                            for frame in &cache.layout.frames {
                                let rect = Bounds {
                                    origin: point(px(ox + frame.x), px(oy + frame.y)),
                                    size: GpuiSize {
                                        width: px(frame.w),
                                        height: px(frame.h),
                                    },
                                };
                                let (fill_col, border_col) = if frame.depth == 1 {
                                    (solid(p.bg_surface), solid(p.border))
                                } else {
                                    (solid(p.bg_elevated), solid(p.border_subtle))
                                };
                                window.paint_quad(PaintQuad {
                                    bounds: rect,
                                    corner_radii: (0.).into(),
                                    background: fill_col.into(),
                                    border_widths: px(1.).into(),
                                    border_color: border_col,
                                    border_style: BorderStyle::Solid,
                                });
                            }

                            // 2. Inline depth-1 folder headers
                            for hdr in &cache.shaped_headers {
                                let hdr_rect = Bounds {
                                    origin: point(px(ox + hdr.x), px(oy + hdr.y)),
                                    size: GpuiSize {
                                        width: px(hdr.w),
                                        height: px(hdr.h),
                                    },
                                };
                                window.paint_quad(fill(hdr_rect, solid(p.bg_elevated)));
                                let div_rect = Bounds {
                                    origin: point(px(ox + hdr.x), px(oy + hdr.y + hdr.h - 1.0)),
                                    size: GpuiSize {
                                        width: px(hdr.w),
                                        height: px(1.0),
                                    },
                                };
                                window.paint_quad(fill(div_rect, solid(p.border_subtle)));

                                let clip_rect = Bounds {
                                    origin: point(px(ox + hdr.x + 4.0), px(oy + hdr.y)),
                                    size: GpuiSize {
                                        width: px((hdr.w - 8.0).max(0.0)),
                                        height: px(hdr.h),
                                    },
                                };
                                window.with_content_mask(
                                    Some(ContentMask { bounds: clip_rect }),
                                    |window| {
                                        let _ = hdr.line.paint(
                                            point(px(ox + hdr.x + 5.0), px(oy + hdr.y + 2.0)),
                                            px(14.0),
                                            TextAlign::Left,
                                            None,
                                            window,
                                            cx,
                                        );
                                    },
                                );
                            }

                            // 3. Leaf tiles inset 0.5px for razor-sharp 1px seams
                            for tile in &cache.layout.leaves {
                                let inset = if tile.w > 4.0 && tile.h > 4.0 {
                                    0.5
                                } else {
                                    0.0
                                };
                                let tw = (tile.w - inset * 2.0).max(1.0);
                                let th = (tile.h - inset * 2.0).max(1.0);
                                let rect = Bounds {
                                    origin: point(px(ox + tile.x + inset), px(oy + tile.y + inset)),
                                    size: GpuiSize {
                                        width: px(tw),
                                        height: px(th),
                                    },
                                };
                                window.paint_quad(fill(rect, solid(tile.color_hex)));
                            }

                            // 4. Crisp depth-1 outlines
                            for frame in &cache.layout.frames {
                                if frame.depth == 1 {
                                    let rect = Bounds {
                                        origin: point(px(ox + frame.x), px(oy + frame.y)),
                                        size: GpuiSize {
                                            width: px(frame.w),
                                            height: px(frame.h),
                                        },
                                    };
                                    window.paint_quad(outline(
                                        rect,
                                        solid(p.border),
                                        BorderStyle::Solid,
                                    ));
                                }
                            }

                            // 5. Selected node highlight
                            if let Some(sel_id) = selected_node
                                && sel_id != treemap_root
                                && let Some(sel) = cache
                                    .layout
                                    .highlight_rect_for_node(&tree_for_paint, sel_id)
                            {
                                let rect = Bounds {
                                    origin: point(px(ox + sel.x), px(oy + sel.y)),
                                    size: GpuiSize {
                                        width: px(sel.w.max(2.0)),
                                        height: px(sel.h.max(2.0)),
                                    },
                                };
                                window.paint_quad(PaintQuad {
                                    bounds: rect,
                                    corner_radii: (0.).into(),
                                    background: soft_tint(p.accent_primary, 0.14).into(),
                                    border_widths: px(2.).into(),
                                    border_color: solid(p.accent_primary),
                                    border_style: BorderStyle::Solid,
                                });
                            }

                            // 6. Hovered node highlight
                            if let Some(hov_id) = hovered_node
                                && let Some(hov) = cache
                                    .layout
                                    .highlight_rect_for_node(&tree_for_paint, hov_id)
                            {
                                let rect = Bounds {
                                    origin: point(px(ox + hov.x), px(oy + hov.y)),
                                    size: GpuiSize {
                                        width: px(hov.w.max(2.0)),
                                        height: px(hov.h.max(2.0)),
                                    },
                                };
                                window.paint_quad(PaintQuad {
                                    bounds: rect,
                                    corner_radii: (0.).into(),
                                    background: soft_tint(
                                        p.accent_primary,
                                        if hover_from_list { 0.24 } else { 0.14 },
                                    )
                                    .into(),
                                    border_widths: if hover_from_list {
                                        px(2.).into()
                                    } else {
                                        px(1.5).into()
                                    },
                                    border_color: solid(p.text_primary),
                                    border_style: BorderStyle::Solid,
                                });
                            }
                        },
                    )
                    .size_full(),
                ),
        )
        .into_any_element()
}
