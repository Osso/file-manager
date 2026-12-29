//! Paginated PDF preview body.

use super::*;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::scroll::{ScrollableElement as _, ScrollbarAxis};

pub(super) fn render_pdf_preview_body(
    ws: &Workspace,
    pdf: PdfViewData,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let zoom = ws.pdf_zoom;
    let toolbar = render_pdf_toolbar(&pdf, zoom, p, cx);
    let img_id = (
        "ql-preview-pdf",
        ws.preview_generation ^ ((pdf.page_index as u64) << 32),
    );
    v_flex()
        .flex_1()
        .size_full()
        .bg(solid(p.bg_base))
        .child(render_pdf_stage(ws, pdf, img_id, p, cx))
        .child(toolbar)
}

/// Zoom 1.0 fits the whole page; anything else is a fixed-width, scrollable page.
pub(crate) fn is_fit_zoom(zoom: f32) -> bool {
    (zoom - 1.0).abs() < 0.01
}

/// The page image: fitted (wheel flips pages) or zoomed (wheel scrolls).
fn render_pdf_stage(
    ws: &Workspace,
    pdf: PdfViewData,
    img_id: (&'static str, u64),
    p: Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    if is_fit_zoom(ws.pdf_zoom) {
        render_pdf_fit_stage(pdf, img_id, p, cx).into_any_element()
    } else {
        render_pdf_zoom_stage(ws, pdf, img_id, cx).into_any_element()
    }
}

/// The whole page fitted in the stage; the wheel flips pages.
fn render_pdf_fit_stage(
    pdf: PdfViewData,
    img_id: (&'static str, u64),
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let page_count = pdf.page_count;
    div()
        .id("ql-pdf-stage-fit")
        .flex_1()
        .min_h_0()
        .w_full()
        .p_4()
        .flex()
        .items_center()
        .justify_center()
        .bg(solid(p.bg_base))
        .on_scroll(cx.listener(move |this, ev: &ScrollEvent, _, cx| {
            cx.stop_propagation();
            if page_count > 1
                && let Some(delta) = wheel_page_step(ev.delta)
            {
                this.pdf_step_page(delta, cx);
            }
        }))
        // Directly in the stage, like image previews: max_h_full needs a definite parent
        // height, which a wrapper would not have (tall pages got center-cropped).
        .child(
            img(pdf.image)
                .id(img_id)
                .max_w_full()
                .max_h_full()
                .object_fit(ObjectFit::Contain),
        )
}

/// The page a wheel movement turns to: 1 (next) for a scroll down, -1 for up, none for a
/// small movement.
fn wheel_page_step(delta: ScrollDelta) -> Option<i32> {
    let dy = match delta {
        ScrollDelta::Lines(pt) => pt.y,
        ScrollDelta::Pixels(pt) => f32::from(pt.y) / 40.0,
    };
    if dy < -0.15 {
        Some(1)
    } else if dy > 0.15 {
        Some(-1)
    } else {
        None
    }
}

/// The page at a fixed, zoomed width in a stage that scrolls both ways.
fn render_pdf_zoom_stage(
    ws: &Workspace,
    pdf: PdfViewData,
    img_id: (&'static str, u64),
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    let (render_w, render_h) = zoomed_page_size(ws.pdf_zoom, pdf.page_width, pdf.page_height);
    let page = div()
        .w(px(render_w))
        .h(px(render_h))
        .flex_shrink_0()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(solid(p.border))
        .overflow_hidden()
        .child(
            img(pdf.image)
                .id(img_id)
                .w_full()
                .h_full()
                .object_fit(ObjectFit::Contain),
        );
    // As wide as the page: centring in the stage itself would put the left edge of a wide page
    // out of reach.
    let sheet = h_flex()
        .flex_shrink_0()
        .min_w_full()
        .justify_center()
        .p_4()
        .child(page);
    v_flex()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .child(
            v_flex()
                .id("ql-pdf-stage-zoom")
                .debug_selector(|| "ql-pdf-stage-zoom".into())
                .track_scroll(&ws.quicklook_scroll)
                .overflow_scroll()
                .size_full()
                .items_start()
                .bg(solid(p.bg_base))
                .child(sheet),
        )
        .scrollbar(&ws.quicklook_scroll, ScrollbarAxis::Both)
}

/// Width and height of a page of `page_width`×`page_height` at `zoom` (a letter page's
/// aspect when the size is unknown).
fn zoomed_page_size(zoom: f32, page_width: u32, page_height: u32) -> (f32, f32) {
    let aspect = if page_width > 0 {
        page_height as f32 / page_width as f32
    } else {
        1.294
    };
    let render_w = (780.0 * zoom).clamp(320.0, 2200.0);
    (render_w, (render_w * aspect).max(200.0))
}

/// Page and zoom controls under the page.
fn render_pdf_toolbar(
    pdf: &PdfViewData,
    zoom: f32,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    h_flex()
        .w_full()
        .h(px(40.))
        .px_3p5()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .gap_3()
        .bg(solid(p.bg_elevated))
        .border_t_1()
        .border_color(solid(p.border_subtle))
        .child(render_pdf_page_controls(pdf, p, cx))
        .child(render_pdf_zoom_controls(zoom, p, cx))
}

/// Previous / next page buttons around "Page N / M" (or the page being loaded).
fn render_pdf_page_controls(
    pdf: &PdfViewData,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let can_prev = pdf.page_index > 0;
    let can_next = pdf.page_index.saturating_add(1) < pdf.page_count;
    h_flex()
        .items_center()
        .gap_1p5()
        .child(
            pdf_page_button(
                "ql-pdf-prev",
                LucideIcon::ChevronLeft,
                "Previous Page (← / PgUp)",
            )
            .disabled(!can_prev)
            .on_click(cx.listener(|this, _, _, cx| this.pdf_step_page(-1, cx))),
        )
        .child(render_pdf_page_label(pdf, p, cx))
        .child(
            pdf_page_button(
                "ql-pdf-next",
                LucideIcon::ChevronRight,
                "Next Page (→ / PgDn)",
            )
            .disabled(!can_next)
            .on_click(cx.listener(|this, _, _, cx| this.pdf_step_page(1, cx))),
        )
}

/// The page label, in the accent colour while a page loads.
fn render_pdf_page_label(
    pdf: &PdfViewData,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let label_hex = if pdf.loading_page.is_some() {
        p.accent_text()
    } else {
        p.text_primary
    };
    div()
        .min_w(px(110.))
        .text_center()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(12.5))
        .text_color(solid(label_hex))
        .child(pdf_page_label(pdf))
}

/// "Page N / M", or the page being loaded.
fn pdf_page_label(pdf: &PdfViewData) -> SharedString {
    match pdf.loading_page {
        Some(target) => format!("Loading page {} / {}...", target + 1, pdf.page_count).into(),
        None => format!("Page {} / {}", pdf.page_index + 1, pdf.page_count).into(),
    }
}

fn pdf_page_button(id: &'static str, icon: LucideIcon, tooltip: &'static str) -> Button {
    Button::new(id)
        .tab_stop(false)
        .xsmall()
        .ghost()
        .icon(Icon::new(icon).xsmall())
        .tooltip(tooltip)
}

/// Fit, zoom out, the zoom level, and zoom in.
fn render_pdf_zoom_controls(
    zoom: f32,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let is_fit = is_fit_zoom(zoom);
    h_flex()
        .items_center()
        .gap_1()
        .child(
            pdf_zoom_button("ql-pdf-zoom-fit", "Fit")
                .disabled(is_fit)
                .on_click(cx.listener(|this, _, _, cx| this.pdf_set_zoom(1.0, cx))),
        )
        .child(
            pdf_zoom_button("ql-pdf-zoom-out", "−")
                .disabled(zoom <= 1.0)
                .tooltip("Zoom Out")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.pdf_adjust_zoom(-Workspace::PDF_ZOOM_STEP, cx);
                })),
        )
        .child(
            div()
                .w(px(44.))
                .text_center()
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(px(12.))
                .text_color(solid(p.text_secondary))
                .child(zoom_label(zoom)),
        )
        .child(
            pdf_zoom_button("ql-pdf-zoom-in", "+")
                .disabled(zoom >= 2.0)
                .tooltip("Zoom In")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.pdf_adjust_zoom(Workspace::PDF_ZOOM_STEP, cx);
                })),
        )
}

/// "Fit", or the zoom in percent.
fn zoom_label(zoom: f32) -> SharedString {
    if is_fit_zoom(zoom) {
        "Fit".into()
    } else {
        format!("{}%", (zoom * 100.0).round() as u32).into()
    }
}

fn pdf_zoom_button(id: &'static str, label: &'static str) -> Button {
    Button::new(id)
        .tab_stop(false)
        .xsmall()
        .secondary()
        .label(label)
}
