//! Raster image decoding and animation frame preparation.

use super::*;

/// Converts raw top-down BGRA bytes into a GPUI `RenderImage`.
pub fn raw_bgra_to_render_image(raw: RawBgraImage) -> Option<Arc<RenderImage>> {
    if raw.width == 0 || raw.height == 0 {
        return None;
    }
    let buf = RgbaImage::from_raw(raw.width, raw.height, raw.bgra)?;
    let frame = Frame::new(buf);
    Some(Arc::new(RenderImage::new(smallvec![frame])))
}

const MAX_ANIMATED_FRAMES: usize = 240;
pub(super) const MAX_ANIMATED_DIM: u32 = 800;
const MAX_ANIMATED_FILE_BYTES: u64 = 32 * 1024 * 1024;
const MIN_FRAME_DELAY_MS: u32 = 20;
const DEFAULT_FRAME_DELAY_MS: u32 = 100;

/// Normalizes GIF/WebP frame delays matching web browser behavior:
/// delays under 20 ms (such as 0 ms or 10 ms) default to 100 ms so animations never spin uncontrollably.
fn normalize_frame_delay(delay: Delay) -> Delay {
    let (numer, denom) = delay.numer_denom_ms();
    let ms = numer.checked_div(denom).unwrap_or(DEFAULT_FRAME_DELAY_MS);
    if ms < MIN_FRAME_DELAY_MS {
        Delay::from_numer_denom_ms(DEFAULT_FRAME_DELAY_MS, 1)
    } else {
        delay
    }
}

/// Resizes an animation frame proportionally if larger than `max_dim` and swizzles RGBA -> BGRA for GPUI.
fn prepare_animated_frame(frame: Frame, max_dim: u32) -> Frame {
    let delay = normalize_frame_delay(frame.delay());
    let mut rgba = frame.into_buffer();
    let w = rgba.width();
    let h = rgba.height();
    if (w > max_dim || h > max_dim) && w > 0 && h > 0 {
        let scale = (max_dim as f32 / w as f32).min(max_dim as f32 / h as f32);
        let target_w = ((w as f32 * scale).round() as u32).max(1);
        let target_h = ((h as f32 * scale).round() as u32).max(1);
        rgba = image::imageops::resize(&rgba, target_w, target_h, FilterType::Triangle);
    }
    for px in rgba.pixels_mut() {
        px.0.swap(0, 2);
    }
    Frame::from_parts(rgba, 0, 0, delay)
}

/// Decodes a multi-frame GIF from memory into an animated GPUI `RenderImage`.
/// Returns `None` if decoding fails or the GIF contains only a single static frame.
pub fn decode_animated_gif_bytes(
    bytes: &[u8],
    max_dim: u32,
) -> Option<(Arc<RenderImage>, u32, u32, usize)> {
    let decoder = GifDecoder::new(Cursor::new(bytes)).ok()?;
    let (orig_w, orig_h) = decoder.dimensions();
    decode_animation_frames(decoder.into_frames(), orig_w, orig_h, max_dim)
}

/// Decodes an animated WebP from memory into an animated GPUI `RenderImage`.
/// Returns `None` for static WebP images so they decode at full static resolution.
pub fn decode_animated_webp_bytes(
    bytes: &[u8],
    max_dim: u32,
) -> Option<(Arc<RenderImage>, u32, u32, usize)> {
    let decoder = WebPDecoder::new(Cursor::new(bytes)).ok()?;
    if !decoder.has_animation() {
        return None;
    }
    let (orig_w, orig_h) = decoder.dimensions();
    decode_animation_frames(decoder.into_frames(), orig_w, orig_h, max_dim)
}

fn decode_animation_frames(
    frames: impl Iterator<Item = image::ImageResult<Frame>>,
    orig_w: u32,
    orig_h: u32,
    max_dim: u32,
) -> Option<(Arc<RenderImage>, u32, u32, usize)> {
    // Each frame is decoded at the full canvas size before it is scaled down. A canvas over the
    // image crate's allocation limit goes to the static decode, which reports it.
    let canvas_bytes = u64::from(orig_w) * u64::from(orig_h) * 4;
    if image::Limits::default()
        .max_alloc
        .is_some_and(|max| canvas_bytes > max)
    {
        return None;
    }
    let mut decoded_frames: SmallVec<[Frame; 1]> = SmallVec::new();
    for frame_res in frames.take(MAX_ANIMATED_FRAMES) {
        match frame_res {
            Ok(frame) => decoded_frames.push(prepare_animated_frame(frame, max_dim)),
            Err(_) if !decoded_frames.is_empty() => break,
            Err(_) => return None,
        }
    }
    if decoded_frames.len() <= 1 {
        return None;
    }
    let count = decoded_frames.len();
    Some((
        Arc::new(RenderImage::new(decoded_frames)),
        orig_w,
        orig_h,
        count,
    ))
}

/// Decodes a local raster image (including animated GIFs & animated WebPs), scales it cleanly
/// to fit `max_dim`, and swizzles RGBA -> BGRA for GPUI.
pub fn decode_local_image(
    path: &Path,
    max_dim: u32,
) -> Result<(Arc<RenderImage>, u32, u32, usize), String> {
    let reader = image::ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| format!("Cannot read image: {e}"))?;
    let format = reader.format();

    // Decode animated GIF / WebP with all frames preserved so GPUI animates them natively.
    if matches!(format, Some(ImageFormat::Gif | ImageFormat::WebP))
        && std::fs::metadata(path)
            .map(|m| m.len() <= MAX_ANIMATED_FILE_BYTES)
            .unwrap_or(false)
        && let Ok(bytes) = std::fs::read(path)
    {
        let anim_dim = max_dim.min(MAX_ANIMATED_DIM);
        let animated = match format {
            Some(ImageFormat::Gif) => decode_animated_gif_bytes(&bytes, anim_dim),
            Some(ImageFormat::WebP) => decode_animated_webp_bytes(&bytes, anim_dim),
            _ => None,
        };
        if let Some(result) = animated {
            return Ok(result);
        }
    }

    let image = reader
        .decode()
        .map_err(|e| format!("Cannot decode image: {e}"))?;
    Ok(render_static_image(image, max_dim))
}

pub(super) fn render_static_image(
    dyn_img: image::DynamicImage,
    max_dim: u32,
) -> (Arc<RenderImage>, u32, u32, usize) {
    let orig_w = dyn_img.width();
    let orig_h = dyn_img.height();
    let resized = if orig_w > max_dim || orig_h > max_dim {
        dyn_img.resize(max_dim, max_dim, FilterType::Triangle)
    } else {
        dyn_img
    };

    let mut rgba = resized.to_rgba8();
    // GPUI's `RenderImage` expects BGRA channel order inside `image::Frame`.
    for px in rgba.pixels_mut() {
        px.0.swap(0, 2);
    }
    let frame = Frame::new(rgba);
    (
        Arc::new(RenderImage::new(smallvec![frame])),
        orig_w,
        orig_h,
        1,
    )
}

/// SVG files larger than this (after unpacking an SVGZ) are not drawn.
const MAX_SVG_FILE_BYTES: usize = 32 * 1024 * 1024;

/// The SVG (or gzipped SVGZ) in `bytes` drawn with its longer side `max_dim` px; images it
/// links to are found from `resources_dir`.
pub(super) fn decode_svg(
    bytes: &[u8],
    resources_dir: Option<&Path>,
    max_dim: u32,
) -> Result<(Arc<RenderImage>, u32, u32, usize), String> {
    use resvg::{tiny_skia, usvg};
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
    let scale = max_dim as f32 / size.width().max(size.height());
    let width = ((size.width() * scale).round() as u32).max(1);
    let height = ((size.height() * scale).round() as u32).max(1);
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or("Cannot draw this SVG.")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // GPUI wants straight (not premultiplied) BGRA.
    let bgra = pixmap
        .pixels()
        .iter()
        .flat_map(|px| {
            let c = px.demultiply();
            [c.blue(), c.green(), c.red(), c.alpha()]
        })
        .collect();
    let image = raw_bgra_to_render_image(RawBgraImage {
        width,
        height,
        bgra,
    })
    .ok_or("Cannot draw this SVG.")?;
    let (orig_w, orig_h) = (size.width().round() as u32, size.height().round() as u32);
    Ok((image, orig_w, orig_h, 1))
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
