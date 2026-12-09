//! PDF page decoding.

use file_manager_core::Location;

use super::*;

fn rendered_pdf_to_payload(rendered: RenderedPdfPage) -> Result<PreviewPayload, String> {
    let dyn_img = image::load_from_memory(&rendered.png_bytes)
        .map_err(|e| format!("Failed decoding rendered PDF page: {e}"))?;
    let mut rgba = dyn_img.to_rgba8();
    let page_width = rgba.width();
    let page_height = rgba.height();
    for px in rgba.pixels_mut() {
        px.0.swap(0, 2);
    }
    let frame = Frame::new(rgba);
    Ok(PreviewPayload::Pdf {
        image: Arc::new(RenderImage::new(smallvec![frame])),
        page_index: rendered.page_index,
        page_count: rendered.page_count,
        page_width,
        page_height,
        loading_page: None,
    })
}

/// Renders a specific zero-based page of a local PDF file into a GPUI `PreviewPayload::Pdf`.
pub(super) fn decode_pdf_page_from_path(
    path: &Path,
    page_index: u32,
) -> Result<PreviewPayload, String> {
    let rendered = render_pdf_page_from_path(path, page_index, PDF_PREVIEW_MAX_DIM)?;
    rendered_pdf_to_payload(rendered)
}

/// Renders a specific zero-based page of an in-memory PDF buffer (e.g. from an archive)
/// into a GPUI `PreviewPayload::Pdf`.
pub(super) fn decode_pdf_page_from_bytes(
    bytes: &[u8],
    page_index: u32,
) -> Result<PreviewPayload, String> {
    let rendered = render_pdf_page_from_bytes(bytes, page_index, PDF_PREVIEW_MAX_DIM)?;
    rendered_pdf_to_payload(rendered)
}

/// Renders zero-based page `page_index` of the PDF at `location`: a local file, or an archive
/// entry of at most 16 MiB.
pub fn decode_pdf_page_at(location: &Location, page_index: u32) -> Result<PreviewPayload, String> {
    match location {
        Location::Local(path) => decode_pdf_page_from_path(path, page_index),
        Location::Archive {
            archive_path,
            inner_path,
        } => {
            let (bytes, truncated) = file_manager_vfs::archive::read_archive_entry_bytes(
                archive_path,
                inner_path,
                ARCHIVE_DOCUMENT_MAX_BYTES,
            )?;
            if truncated {
                return Err("Archived PDF exceeds 16 MiB inline limit.".to_string());
            }
            decode_pdf_page_from_bytes(&bytes, page_index)
        }
        _ => Err("PDF pages can only be rendered from a file or an archive entry.".to_string()),
    }
}
