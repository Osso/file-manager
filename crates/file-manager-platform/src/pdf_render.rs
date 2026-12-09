//! PDF pages rendered to PNG with poppler's `pdfinfo` and `pdftoppm`.
//!
//! The document goes to both tools as a path, or on stdin (`-`) for an in-memory buffer such as
//! an archive entry; the page comes back on stdout, so no temporary files are written.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// A single rendered PDF page.
#[derive(Debug, Clone)]
pub struct RenderedPdfPage {
    /// Zero-based page index that was rendered (clamped to `0..page_count`).
    pub page_index: u32,
    /// Total number of pages in the PDF document.
    pub page_count: u32,
    /// The page as PNG, its longest edge scaled to the requested size.
    pub png_bytes: Vec<u8>,
}

/// Where the PDF comes from.
#[derive(Clone, Copy)]
enum PdfSource<'a> {
    Path(&'a Path),
    Bytes(&'a [u8]),
}

/// Renders zero-based page `page_index` (clamped to the last page) of the PDF file at `path`,
/// its longest edge `max_dim` px.
pub fn render_pdf_page_from_path(
    path: &Path,
    page_index: u32,
    max_dim: u32,
) -> Result<RenderedPdfPage, String> {
    render_pdf_page(PdfSource::Path(path), page_index, max_dim)
}

/// Like [`render_pdf_page_from_path`], for a PDF held in memory.
pub fn render_pdf_page_from_bytes(
    bytes: &[u8],
    page_index: u32,
    max_dim: u32,
) -> Result<RenderedPdfPage, String> {
    render_pdf_page(PdfSource::Bytes(bytes), page_index, max_dim)
}

fn render_pdf_page(
    source: PdfSource,
    page_index: u32,
    max_dim: u32,
) -> Result<RenderedPdfPage, String> {
    let info = run_poppler("pdfinfo", &[], source)?;
    let page_count = parse_pdfinfo_page_count(&String::from_utf8_lossy(&info))
        .ok_or("pdfinfo reported no page count")?;
    let page_index = page_index.min(page_count - 1);
    let page = (page_index + 1).to_string();
    let dim = max_dim.clamp(64, 2400).to_string();
    let png_bytes = run_poppler(
        "pdftoppm",
        &[
            "-png",
            "-singlefile",
            "-f",
            &page,
            "-l",
            &page,
            "-scale-to",
            &dim,
        ],
        source,
    )?;
    Ok(RenderedPdfPage {
        page_index,
        page_count,
        png_bytes,
    })
}

/// Runs poppler's `tool` with `args` on `source` and returns its stdout, or the reason it failed.
fn run_poppler(tool: &str, args: &[&str], source: PdfSource) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new(tool);
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    match source {
        PdfSource::Path(path) => cmd.arg(path).stdin(Stdio::null()),
        PdfSource::Bytes(_) => cmd.arg("-").stdin(Stdio::piped()),
    };
    let mut child = cmd.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            "Install poppler (pdfinfo, pdftoppm) to preview PDFs.".to_string()
        }
        _ => format!("Cannot run {tool}: {e}"),
    })?;
    let (output, written) = std::thread::scope(|s| {
        // Written on its own thread so a full stdout pipe cannot deadlock the write.
        let writer = match source {
            PdfSource::Bytes(bytes) => {
                let mut stdin = child.stdin.take().expect("stdin is piped");
                Some(s.spawn(move || stdin.write_all(bytes)))
            }
            PdfSource::Path(_) => None,
        };
        let output = child.wait_with_output();
        let written = writer.map_or(Ok(()), |w| w.join().expect("stdin writer panicked"));
        (output, written)
    });
    let output = output.map_err(|e| format!("{tool} failed: {e}"))?;
    if output.status.success() {
        written.map_err(|e| format!("Cannot send the PDF to {tool}: {e}"))?;
        return Ok(output.stdout);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    if stderr.to_ascii_lowercase().contains("password") {
        return Err("Password-protected PDF — click Open to view in your PDF reader.".to_string());
    }
    Err(format!("{tool} failed: {}", stderr.trim()))
}

/// Parses `Pages: <N>` (N > 0) from `pdfinfo` output.
fn parse_pdfinfo_page_count(output: &str) -> Option<u32> {
    output
        .lines()
        .find_map(|line| line.trim().strip_prefix("Pages:"))
        .and_then(|rest| rest.trim().parse::<u32>().ok())
        .filter(|&count| count > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pdfinfo_page_count() {
        let sample = "Title: Spec\nAuthor: Alice\nPages:          42\nPage size: 612 x 792 pts\n";
        assert_eq!(parse_pdfinfo_page_count(sample), Some(42));
        assert_eq!(parse_pdfinfo_page_count("Pages: 0\n"), None);
    }

    /// A two-page PDF whose pages are 200×100 white and gray, made with ImageMagick and
    /// pdfunite.
    fn two_page_pdf(dir: &Path) -> std::path::PathBuf {
        for (name, color) in [("p1.pdf", "white"), ("p2.pdf", "gray")] {
            let status = Command::new("magick")
                .args(["-size", "200x100", &format!("xc:{color}")])
                .arg(dir.join(name))
                .status()
                .expect("magick runs");
            assert!(status.success());
        }
        let out = dir.join("two.pdf");
        let status = Command::new("pdfunite")
            .arg(dir.join("p1.pdf"))
            .arg(dir.join("p2.pdf"))
            .arg(&out)
            .status()
            .expect("pdfunite runs");
        assert!(status.success());
        out
    }

    #[test]
    fn renders_the_requested_page_from_a_file_or_memory() {
        let dir = std::env::temp_dir().join(format!("fm-pdf-render-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pdf = two_page_pdf(&dir);
        let bytes = std::fs::read(&pdf).unwrap();

        let from_file = render_pdf_page_from_path(&pdf, 1, 64).unwrap();
        let from_memory = render_pdf_page_from_bytes(&bytes, 9, 64).unwrap();
        for page in [&from_file, &from_memory] {
            assert_eq!((page.page_index, page.page_count), (1, 2));
            let img = image::load_from_memory(&page.png_bytes).unwrap().to_rgb8();
            assert_eq!(img.dimensions(), (64, 32));
            let [r, g, b] = img.get_pixel(5, 5).0;
            assert!(
                r == g && g == b && (100..160).contains(&r),
                "gray page: {r}"
            );
        }

        let err = render_pdf_page_from_bytes(b"not a pdf", 0, 64).unwrap_err();
        assert!(err.starts_with("pdfinfo failed:"), "{err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
