//! Thumbnail cache and asynchronous rich preview decoders (images, syntax-highlighted code,
//! Markdown, folder summaries, and freedesktop thumbnails).

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{Cursor, Read};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

use file_manager_core::{ArchivePath, FileEntry, FileKind, IconStyle, PreviewStamp};
use file_manager_platform::{
    RawBgraImage, RenderedPdfPage, ShellWorker, SystemIconRequest, render_pdf_page_from_bytes,
    render_pdf_page_from_path,
};
use gpui_kit::{HighlightStyle, RenderImage};
use image::{
    AnimationDecoder as _, Delay, Frame, ImageDecoder as _, ImageFormat, RgbaImage,
    codecs::{gif::GifDecoder, webp::WebPDecoder},
    imageops::FilterType,
};
use smallvec::{SmallVec, smallvec};

const PDF_PREVIEW_MAX_DIM: u32 = 1400;
/// Largest archived PDF or document read into memory for preview.
const ARCHIVE_DOCUMENT_MAX_BYTES: usize = 16 * 1024 * 1024;

use crate::theme::{Palette, solid};

mod cache;
pub use cache::{
    SystemIconCache, SystemIconKey, ThumbnailCache, ThumbnailKey, resolve_system_icon_target,
};
mod images;
pub use images::{
    decode_animated_gif_bytes, decode_animated_webp_bytes, decode_local_image,
    raw_bgra_to_render_image,
};
mod pdf;
pub use pdf::decode_pdf_page_at;
use pdf::{decode_pdf_page_from_bytes, decode_pdf_page_from_path};
mod loaders;
pub use loaders::{load_archive_entry_preview_blocking, load_preview_blocking};
mod syntax;
pub use syntax::highlight_code_lines;

/// A single line of syntax-highlighted source code ready for GPUI `StyledText`.
#[derive(Debug, Clone)]
pub struct HighlightedLine {
    pub line_number: usize,
    pub text: String,
    pub spans: Vec<(Range<usize>, HighlightStyle)>,
}

/// Rich asynchronous preview payload for Spacebar QuickLook.
#[derive(Clone)]
pub enum PreviewPayload {
    Loading,
    Image {
        image: Arc<RenderImage>,
        orig_width: u32,
        orig_height: u32,
        frame_count: usize,
    },
    Pdf {
        image: Arc<RenderImage>,
        page_index: u32,
        page_count: u32,
        page_width: u32,
        page_height: u32,
        loading_page: Option<u32>,
    },
    ShellThumbnail {
        image: Arc<RenderImage>,
        subtitle: String,
    },
    Markdown {
        source: String,
        truncated: bool,
        /// The source was not UTF-8; invalid bytes show as U+FFFD.
        not_utf8: bool,
    },
    Code {
        language: &'static str,
        lines: Vec<HighlightedLine>,
        truncated: bool,
        /// The source was not UTF-8; invalid bytes show as U+FFFD.
        not_utf8: bool,
    },
    FolderSummary {
        total_items: usize,
        /// The folder holds more than the `total_items` counted (a very large folder).
        more: bool,
        files: usize,
        folders: usize,
        immediate_bytes: u64,
    },
    /// Access can change without changing the item's modification time or size.
    ReadError {
        reason: String,
    },
    /// Reopening Quick Look retries the read. Cancelling the prompt does not.
    ArchivePassword {
        reason: String,
    },
    Unsupported {
        reason: String,
    },
}

impl PreviewPayload {
    /// The image this preview shows, if any.
    pub fn image(&self) -> Option<&Arc<RenderImage>> {
        match self {
            Self::Image { image, .. }
            | Self::Pdf { image, .. }
            | Self::ShellThumbnail { image, .. } => Some(image),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use file_manager_core::{AccentPreset, EntryFlags, ThemePreset};

    #[test]
    fn highlights_rust_code_with_non_overlapping_ranges() {
        let palette =
            crate::theme::resolve_palette(ThemePreset::FilesDark, AccentPreset::FilesBlue, true);
        let src = "pub fn answer() -> u32 {\n    // comment\n    let x = \"hi\";\n    42\n}";
        let lines = highlight_code_lines(src, "rs", 50, palette);
        assert_eq!(lines.len(), 5);
        for line in &lines {
            let mut prev_end = 0usize;
            for (range, _) in &line.spans {
                assert!(range.start >= prev_end);
                assert!(range.end <= line.text.len());
                prev_end = range.end;
            }
        }
    }

    #[test]
    fn highlights_tokens_without_treating_quoted_comment_markers_as_comments() {
        let palette =
            crate::theme::resolve_palette(ThemePreset::FilesDark, AccentPreset::FilesBlue, true);
        let cases = [
            (
                "rs",
                r#"let x = "a\"//b"; Foo 42 // note"#,
                vec!["let", r#""a\"//b""#, "Foo", "42", "// note"],
            ),
            ("py", "\tdef x: # note", vec!["def", "# note"]),
            (
                "sql",
                "SELECT 1_000 -- note",
                vec!["SELECT", "1_000", "-- note"],
            ),
            ("ini", "key=7 ; note", vec!["7", "; note"]),
        ];
        for (ext, source, expected) in cases {
            let lines = highlight_code_lines(source, ext, 1, palette);
            let line = &lines[0];
            let tokens: Vec<&str> = line
                .spans
                .iter()
                .map(|(range, _)| &line.text[range.clone()])
                .collect();
            assert_eq!(tokens, expected, "{ext}");
        }
    }

    #[test]
    fn a_damaged_png_previews_as_its_decode_error() {
        let root = std::env::temp_dir().join(format!("fm_bad_png_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(RgbaImage::new(8, 8))
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        png.truncate(png.len() / 2);
        let path = root.join("photo.png");
        std::fs::write(&path, &png).unwrap();
        let zip = root.join("photos.zip");
        file_manager_vfs::archive::compress_to_zip(std::slice::from_ref(&path), &zip).unwrap();
        let palette =
            crate::theme::resolve_palette(ThemePreset::FilesDark, AccentPreset::FilesBlue, true);

        let err = decode_local_image(&path, 64).err().unwrap();
        assert!(err.starts_with("Cannot decode image: "), "{err}");
        let payload = load_archive_entry_preview_blocking(
            zip,
            ArchivePath::file("photo.png", b"photo.png"),
            FileKind::Image,
            palette,
        );
        let PreviewPayload::Unsupported { reason } = payload else {
            panic!("the damaged archive image was not reported");
        };
        assert!(reason.starts_with("Cannot decode image: "), "{reason}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_damaged_archive_entry_previews_as_its_read_error() {
        let root = std::env::temp_dir().join(format!("fm_bad_entry_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let notes = root.join("notes.txt");
        std::fs::write(&notes, "hello archive ".repeat(40)).unwrap();
        let zip = root.join("notes.zip");
        file_manager_vfs::archive::compress_to_zip(std::slice::from_ref(&notes), &zip).unwrap();
        let mut bytes = std::fs::read(&zip).unwrap();
        // The entry data follows its name in the local header.
        let data = bytes.windows(9).position(|w| w == b"notes.txt").unwrap() + 9;
        bytes[data + 2] ^= 0xff;
        std::fs::write(&zip, &bytes).unwrap();
        let palette =
            crate::theme::resolve_palette(ThemePreset::FilesDark, AccentPreset::FilesBlue, true);

        let payload = load_archive_entry_preview_blocking(
            zip,
            ArchivePath::file("notes.txt", b"notes.txt"),
            FileKind::Document,
            palette,
        );
        let PreviewPayload::Unsupported { reason } = payload else {
            panic!("the damaged entry was not reported");
        };
        assert!(
            reason.starts_with("Failed reading archive entry"),
            "{reason}"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A small GIF whose canvas is 12000×12000: each frame was decoded at 576 MB.
    #[test]
    fn an_animation_on_a_huge_canvas_is_refused() {
        let root = std::env::temp_dir().join(format!("fm_huge_gif_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let frame =
            b"!\xf9\x04\x00\x0a\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00";
        let mut gif = b"GIF89a\xe0\x2e\xe0\x2e\x80\x00\x00\xff\xff\xff\x00\x00\x00".to_vec();
        gif.extend_from_slice(frame);
        gif.extend_from_slice(frame);
        gif.push(b';');
        let path = root.join("huge.gif");
        std::fs::write(&path, &gif).unwrap();

        let err = decode_local_image(&path, 64).err().unwrap();
        assert!(err.starts_with("Cannot decode image: "), "{err}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn decodes_multi_frame_gif_with_preserved_animation_frames() {
        let mut encoded = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut encoded);
            let f1 = Frame::from_parts(
                RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255])),
                0,
                0,
                Delay::from_numer_denom_ms(80, 1),
            );
            let f2 = Frame::from_parts(
                RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 255, 255])),
                0,
                0,
                Delay::from_numer_denom_ms(0, 1), // tests normalization (<20ms -> 100ms)
            );
            encoder.encode_frames([f1, f2]).expect("encode 2-frame gif");
        }

        let (render_img, w, h, count) =
            decode_animated_gif_bytes(&encoded, 800).expect("decode animated gif");
        assert_eq!((w, h), (4, 4));
        assert_eq!(count, 2);
        assert_eq!(render_img.frame_count(), 2);
        assert!(render_img.delay(0).numer_denom_ms().0 >= 70);
        assert_eq!(render_img.delay(1).numer_denom_ms(), (100, 1));
    }

    #[test]
    fn resolves_system_icon_targets_by_icon_style_and_entry_kind() {
        use file_manager_core::Location;

        let make_entry =
            |name: &str, ext: &str, loc: Location, flags: EntryFlags, kind: FileKind| FileEntry {
                location: loc,
                name: name.to_string(),
                extension: ext.to_string(),
                size: if flags.contains(EntryFlags::IS_DIR) {
                    None
                } else {
                    Some(1024)
                },
                modified_secs: 100,
                created_secs: 100,
                preview_stamp: PreviewStamp::default(),
                flags,
                kind,
                type_label: String::new(),
            };

        let rust_file = make_entry(
            "main.rs",
            "rs",
            Location::local("/home/demo/main.rs"),
            EntryFlags::empty(),
            FileKind::Code,
        );
        let dir = make_entry(
            "Projects",
            "",
            Location::local("/home/demo/Projects"),
            EntryFlags::IS_DIR,
            FileKind::Folder,
        );

        // Minimal mode: built-in icons everywhere.
        assert!(resolve_system_icon_target(&rust_file, IconStyle::Minimal, 32).is_none());
        assert!(resolve_system_icon_target(&dir, IconStyle::Minimal, 32).is_none());

        // SystemFiles (default): extension-cached file icons, built-in Lucide icons for folders.
        assert!(matches!(
            resolve_system_icon_target(&rust_file, IconStyle::SystemFiles, 32),
            Some((
                SystemIconKey::Extension { ref ext, size_px: 32 },
                SystemIconRequest::Extension(ref req_ext)
            )) if ext == "rs" && req_ext == "rs"
        ));
        assert!(resolve_system_icon_target(&dir, IconStyle::SystemFiles, 32).is_none());

        // SystemAll: the generic themed folder icon for folders.
        assert!(matches!(
            resolve_system_icon_target(&dir, IconStyle::SystemAll, 32),
            Some((
                SystemIconKey::GenericFolder { size_px: 32 },
                SystemIconRequest::GenericFolder
            ))
        ));
    }

    #[test]
    fn refresh_retries_missing_thumbnails_without_evicting_images_or_repeating_requests() {
        let key = |name: &str| ThumbnailKey {
            path: PathBuf::from(name),
            stamp: PreviewStamp::default(),
            size_px: 128,
        };
        let mut cache = ThumbnailCache::new(2);
        let missing = key("report.pdf");
        let ready = key("photo.png");
        let pending = key("video.mp4");
        let image = Arc::new(RenderImage::new(smallvec![Frame::new(RgbaImage::new(
            2, 2
        ))]));
        cache.insert(missing.clone(), None);
        cache.insert(ready.clone(), Some(image.clone()));
        assert!(!cache.try_mark_in_flight(missing.clone()));
        assert!(cache.try_mark_in_flight(pending.clone()));

        cache.forget_misses();
        assert!(cache.try_mark_in_flight(missing.clone()));
        assert!(!cache.try_mark_in_flight(pending.clone()));
        assert!(Arc::ptr_eq(
            cache.get(&ready).unwrap().as_ref().unwrap(),
            &image
        ));
        cache.insert(missing.clone(), Some(image));
        cache.insert(pending, None);
        assert!(cache.get(&ready).is_none());
        assert!(cache.get(&missing).unwrap().is_some());
    }

    #[test]
    fn drawing_a_cached_icon_can_queue_a_different_size_once() {
        let mut cache = SystemIconCache::new(2);
        let small = SystemIconKey::GenericFolder { size_px: 32 };
        let large = SystemIconKey::GenericFolder { size_px: 48 };
        let frame = Frame::new(RgbaImage::new(2, 2));
        let image = Arc::new(RenderImage::new(smallvec![frame]));
        cache.insert(small.clone(), Some(image.clone()));
        let displayed = cache.get(&small).unwrap().as_ref().unwrap();
        assert!(cache.try_mark_in_flight(large.clone()));
        assert!(!cache.try_mark_in_flight(large.clone()));
        assert!(Arc::ptr_eq(displayed, &image));
        cache.insert(large.clone(), None);
        assert!(!cache.try_mark_in_flight(large));
    }

    #[test]
    fn replacing_an_image_releases_it_without_changing_fifo_order() {
        let mut cache = ThumbnailCache::new(2);
        let key = |name: &str| ThumbnailKey {
            path: name.into(),
            stamp: PreviewStamp::default(),
            size_px: 128,
        };
        let image = || {
            Arc::new(RenderImage::new(smallvec![Frame::new(RgbaImage::new(
                2, 2
            ))]))
        };
        let first = image();
        let replacement = image();
        let second = image();
        assert!(cache.insert(key("a.png"), Some(first.clone())).is_none());
        assert!(cache.insert(key("b.png"), Some(second.clone())).is_none());
        let old = cache
            .insert(key("a.png"), Some(replacement.clone()))
            .unwrap();
        assert!(Arc::ptr_eq(&old, &first));
        let evicted = cache.insert(key("missing.pdf"), None).unwrap();
        assert!(Arc::ptr_eq(&evicted, &replacement));
        assert!(cache.try_mark_in_flight(key("a.png")));
        assert!(!cache.try_mark_in_flight(key("missing.pdf")));
        assert!(Arc::ptr_eq(
            cache.get(&key("b.png")).unwrap().as_ref().unwrap(),
            &second
        ));
    }

    #[test]
    fn icon_cache_invalidation_clears_system_icons() {
        let make_img = || {
            let buf = RgbaImage::from_pixel(2, 2, image::Rgba([10, 20, 30, 255]));
            Arc::new(RenderImage::new(smallvec![Frame::new(buf)]))
        };

        let mut sys_cache = SystemIconCache::new(16);
        let png_key = SystemIconKey::Extension {
            ext: "png".to_string(),
            size_px: 32,
        };
        let pdf_key = SystemIconKey::Extension {
            ext: "pdf".to_string(),
            size_px: 32,
        };
        assert!(sys_cache.try_mark_in_flight(png_key.clone()));
        assert!(
            sys_cache
                .insert(png_key.clone(), Some(make_img()))
                .is_none()
        );
        assert!(sys_cache.try_mark_in_flight(pdf_key.clone()));

        let drained_sys = sys_cache.clear_and_drain_images();
        assert_eq!(drained_sys.len(), 1);
        assert!(sys_cache.get(&png_key).is_none());
        assert!(sys_cache.try_mark_in_flight(png_key));
        assert!(sys_cache.try_mark_in_flight(pdf_key));
    }
}
