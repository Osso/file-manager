//! SVG and SVGZ drawing, for previews and thumbnails.

use std::path::Path;
use std::sync::Arc;

use crate::shell_worker::RawBgraImage;

/// SVG files larger than this (after unpacking an SVGZ) are not drawn.
const MAX_SVG_FILE_BYTES: usize = 32 * 1024 * 1024;

/// The SVG file at `path` drawn as [`render_svg`] does; a file over the size limit is not read.
pub fn render_svg_file(path: &Path, max_dim: u32) -> Result<(RawBgraImage, u32, u32), String> {
    let read = || -> std::io::Result<Vec<u8>> {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(MAX_SVG_FILE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let bytes = read().map_err(|e| format!("Cannot read file: {e}"))?;
    render_svg(&bytes, path.parent(), max_dim)
}

/// The SVG (or gzipped SVGZ) in `bytes` drawn with its longer side `max_dim` px, and its own
/// size; images it links to are found from `resources_dir`.
pub fn render_svg(
    bytes: &[u8],
    resources_dir: Option<&Path>,
    max_dim: u32,
) -> Result<(RawBgraImage, u32, u32), String> {
    use resvg::usvg;
    let too_large = || format!("SVG larger than {} MB.", MAX_SVG_FILE_BYTES / (1024 * 1024));
    if bytes.len() > MAX_SVG_FILE_BYTES {
        return Err(too_large());
    }
    // usvg would unpack an SVGZ with no limit.
    let unpacked;
    let bytes = if bytes.starts_with(&[0x1f, 0x8b]) {
        unpacked = gunzip_at_most(bytes, MAX_SVG_FILE_BYTES)?.ok_or_else(too_large)?;
        &unpacked[..]
    } else {
        bytes
    };
    let options = usvg::Options {
        resources_dir: resources_dir.map(Path::to_path_buf),
        fontdb: system_fonts(),
        ..usvg::Options::default()
    };
    let tree =
        usvg::Tree::from_data(bytes, &options).map_err(|e| format!("Cannot read SVG: {e}"))?;
    let size = tree.size();
    let image = draw_svg_tree(&tree, max_dim)?;
    let (orig_w, orig_h) = (size.width().round() as u32, size.height().round() as u32);
    Ok((image, orig_w, orig_h))
}

/// `tree` drawn with its longer side `max_dim` px, as straight (not premultiplied) BGRA, which
/// GPUI wants.
fn draw_svg_tree(tree: &resvg::usvg::Tree, max_dim: u32) -> Result<RawBgraImage, String> {
    use resvg::tiny_skia;
    let size = tree.size();
    let scale = max_dim as f32 / size.width().max(size.height());
    let width = ((size.width() * scale).round() as u32).max(1);
    let height = ((size.height() * scale).round() as u32).max(1);
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or("Cannot draw this SVG.")?;
    resvg::render(
        tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let bgra = pixmap
        .pixels()
        .iter()
        .flat_map(|px| {
            let c = px.demultiply();
            [c.blue(), c.green(), c.red(), c.alpha()]
        })
        .collect();
    Ok(RawBgraImage {
        width,
        height,
        bgra,
    })
}

/// The gzip data in `bytes` unpacked, or `None` when it is longer than `limit` bytes.
fn gunzip_at_most(bytes: &[u8], limit: usize) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read;
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .take(limit as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("Cannot unpack SVGZ: {e}"))?;
    Ok((out.len() <= limit).then_some(out))
}

/// The system fonts, for text in SVGs; loaded once.
fn system_fonts() -> Arc<resvg::usvg::fontdb::Database> {
    use resvg::usvg::fontdb::Database;
    static FONTS: std::sync::OnceLock<Arc<Database>> = std::sync::OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut fonts = Database::new();
            fonts.load_system_fonts();
            // fontdb names Arial, Times New Roman, … for these; use the desktop's choices.
            type SetFamily = fn(&mut Database, String);
            let generic: [(&str, SetFamily); 5] = [
                ("sans-serif", Database::set_sans_serif_family),
                ("serif", Database::set_serif_family),
                ("monospace", Database::set_monospace_family),
                ("cursive", Database::set_cursive_family),
                ("fantasy", Database::set_fantasy_family),
            ];
            for (name, set_family) in generic {
                match fontconfig_family(name) {
                    Ok(family) => set_family(&mut fonts, family),
                    Err(e) => eprintln!("file-manager: no font for SVG {name} text: {e}"),
                }
            }
            Arc::new(fonts)
        })
        .clone()
}

/// The family fontconfig gives for the font name `name`.
fn fontconfig_family(name: &str) -> Result<String, String> {
    let output = std::process::Command::new("fc-match")
        .args(["--format=%{family[0]}", name])
        .output()
        .map_err(|e| format!("fc-match: {e}"))?;
    let family = String::from_utf8_lossy(&output.stdout).into_owned();
    if !output.status.success() || family.is_empty() {
        return Err(format!("fc-match {name} failed ({})", output.status));
    }
    Ok(family)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file over the limit is refused.
    #[test]
    fn a_file_over_the_limit_is_refused() {
        let path = std::env::temp_dir().join(format!("fm-big-{}.svg", std::process::id()));
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(4 * MAX_SVG_FILE_BYTES as u64).unwrap();
        let result = render_svg_file(&path, 100).map(|_| ());
        std::fs::remove_file(&path).unwrap();
        assert_eq!(result, Err("SVG larger than 32 MB.".to_string()));
    }

    /// Drawn at the asked size, as straight BGRA.
    #[test]
    fn an_svg_is_drawn_at_preview_size() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">
            <rect width="20" height="20" fill="#ff0000"/></svg>"##;
        let (image, width, height) = render_svg(svg, None, 1280).unwrap();
        assert_eq!((width, height), (40, 20));
        assert_eq!((image.width, image.height), (1280, 640));
        let frame = &image.bgra;
        let pixel = |x: usize, y: usize| &frame[(y * 1280 + x) * 4..][..4];
        assert_eq!(pixel(100, 100), [0, 0, 255, 255], "left half: red, as BGRA");
        assert_eq!(pixel(1000, 100), [0, 0, 0, 0], "right half: empty");
        assert!(render_svg(b"<svg", None, 1280).is_err());
    }

    /// An SVGZ was unpacked with no limit, so a small file could take gigabytes.
    #[test]
    fn svgz_is_unpacked_within_the_limit() {
        use std::io::Write;
        let gzip = |data: &[u8]| {
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
            gz.write_all(data).unwrap();
            gz.finish().unwrap()
        };
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"#;
        let (_, width, height) = render_svg(&gzip(svg), None, 100).unwrap();
        assert_eq!((width, height), (10, 10));

        let mut huge = svg.to_vec();
        huge.resize(33 * 1024 * 1024, b' ');
        let packed = gzip(&huge);
        assert!(packed.len() < 1024 * 1024);
        assert_eq!(
            render_svg(&packed, None, 100).unwrap_err(),
            "SVG larger than 32 MB."
        );
    }

    /// Text in a generic font family was dropped: fontdb asks for Arial, which few Linux
    /// systems have.
    #[test]
    fn svg_text_in_a_generic_family_is_drawn() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="40">
            <text x="0" y="30" font-size="30" font-family="sans-serif">Hi</text></svg>"#;
        let (image, ..) = render_svg(svg, None, 100).unwrap();
        let alpha = image.bgra.chunks(4).filter(|px| px[3] > 0).count();
        assert!(alpha > 50, "only {alpha} pixels drawn");
    }
}
