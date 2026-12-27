//! The shared Freedesktop thumbnail cache (`~/.cache/thumbnails/{normal,large}/<md5>.png`):
//! thumbnails other apps made are read, and ones File Manager decodes are saved for them.

use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use super::file_uri;

/// Where the thumbnail of one file lives, and the stamps the specification stores in it.
struct CacheEntry {
    dir: PathBuf,
    uri: String,
    digest: String,
    mtime: String,
}

impl CacheEntry {
    fn read(dir: &Path, path: &Path) -> Option<Self> {
        use md5::{Digest, Md5};
        let dir = dir.to_path_buf();
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let uri = file_uri(&canonical);
        let digest = format!("{:x}", Md5::digest(uri.as_bytes()));
        // A thumbnail made before the file last changed is stale (Thumb::MTime, as the spec asks).
        let mtime = std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs()
            .to_string();
        Some(Self {
            dir,
            uri,
            digest,
            mtime,
        })
    }

    fn file(&self, bucket: &str) -> PathBuf {
        self.dir.join(bucket).join(format!("{}.png", self.digest))
    }
}

/// The bucket and edge length the specification gives for a requested size.
fn bucket(size_px: i32) -> (&'static str, u32) {
    if size_px > 128 {
        ("large", 256)
    } else {
        ("normal", 128)
    }
}

/// The cached thumbnail of `path` that is newer than its last change, if any app made one.
pub(super) fn read_cached_thumbnail(path: &Path, size_px: i32) -> Option<PathBuf> {
    find_thumbnail(&cache_dir()?, path, size_px)
}

/// `$XDG_CACHE_HOME/thumbnails`.
fn cache_dir() -> Option<PathBuf> {
    Some(dirs::cache_dir()?.join("thumbnails"))
}

fn find_thumbnail(cache: &Path, path: &Path, size_px: i32) -> Option<PathBuf> {
    let entry = CacheEntry::read(cache, path)?;
    let buckets: &[&str] = if size_px > 128 {
        &["large", "normal"]
    } else {
        &["normal", "large"]
    };
    buckets.iter().map(|b| entry.file(b)).find(|candidate| {
        std::fs::read(candidate)
            .is_ok_and(|png| png_text(&png, "Thumb::MTime") == Some(entry.mtime.as_str()))
    })
}

/// Shrinks `image` (decoded from `path`) to the cache size for `size_px` and saves it for
/// later sessions and other apps. An image already that small is returned as it is, unsaved.
pub(super) fn save_thumbnail(
    path: &Path,
    size_px: i32,
    image: image::DynamicImage,
) -> image::DynamicImage {
    match cache_dir() {
        Some(cache) => save_in(&cache, path, size_px, image),
        None => image,
    }
}

fn save_in(
    cache: &Path,
    path: &Path,
    size_px: i32,
    image: image::DynamicImage,
) -> image::DynamicImage {
    let (bucket, edge) = bucket(size_px);
    if image.width() <= edge && image.height() <= edge {
        return image;
    }
    let thumbnail = image.thumbnail(edge, edge);
    store(cache, path, bucket, &thumbnail);
    thumbnail
}

/// Saves the picture a thumbnailer program made of `path` at the `large` size.
pub(super) fn save_rendered_thumbnail(path: &Path, image: &image::DynamicImage) {
    if let Some(cache) = cache_dir() {
        store(&cache, path, "large", image);
    }
}

/// Writes `thumbnail` as the picture of `path` in `bucket`; a failure is only logged.
fn store(cache: &Path, path: &Path, bucket: &str, thumbnail: &image::DynamicImage) {
    let Some(entry) = CacheEntry::read(cache, path) else {
        return;
    };
    // Thumbnails of the cache's own files would never end.
    if path.starts_with(&entry.dir) {
        return;
    }
    if let Err(e) = write_png(&entry, bucket, thumbnail) {
        eprintln!(
            "file-manager: cannot save the thumbnail of {}: {e}",
            path.display()
        );
    }
}

/// Writes under a private name, then renames, so readers never see half a file.
fn write_png(entry: &CacheEntry, bucket: &str, image: &image::DynamicImage) -> std::io::Result<()> {
    let target = entry.file(bucket);
    let dir = target.parent().expect("a bucket file has a folder");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let write = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let partial = dir.join(format!(
        ".{}-{}-{write}.png",
        entry.digest,
        std::process::id()
    ));
    let result = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&partial)
        .and_then(|mut file| {
            file.write_all(&encode_png(entry, image)?)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&partial, &target));
    if result.is_err()
        && let Err(e) = std::fs::remove_file(&partial)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("file-manager: cannot remove {}: {e}", partial.display());
    }
    result
}

fn encode_png(entry: &CacheEntry, image: &image::DynamicImage) -> std::io::Result<Vec<u8>> {
    let rgba = image.to_rgba8();
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, rgba.width(), rgba.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    for (key, value) in [
        ("Thumb::URI", entry.uri.as_str()),
        ("Thumb::MTime", entry.mtime.as_str()),
        ("Software", "File Manager"),
    ] {
        encoder
            .add_text_chunk(key.to_owned(), value.to_owned())
            .map_err(std::io::Error::other)?;
    }
    let mut writer = encoder.write_header().map_err(std::io::Error::other)?;
    writer
        .write_image_data(rgba.as_raw())
        .map_err(std::io::Error::other)?;
    writer.finish().map_err(std::io::Error::other)?;
    Ok(bytes)
}

/// The value of the PNG `tEXt` chunk named `key`.
fn png_text<'a>(png: &'a [u8], key: &str) -> Option<&'a str> {
    let mut rest = png.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    while rest.len() >= 12 {
        let len = u32::from_be_bytes(rest[..4].try_into().ok()?) as usize;
        let kind = &rest[4..8];
        let data = rest.get(8..8 + len)?;
        if kind == b"tEXt"
            && let Some((name, value)) = data.split_at_checked(key.len())
            && name == key.as_bytes()
        {
            return std::str::from_utf8(value.strip_prefix(b"\0")?).ok();
        }
        rest = rest.get(8 + len + 4..)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    #[test]
    fn reads_a_png_text_chunk_by_name() {
        fn chunk(kind: &[u8], data: &[u8]) -> Vec<u8> {
            let mut out = (data.len() as u32).to_be_bytes().to_vec();
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            out.extend_from_slice(&[0; 4]);
            out
        }
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend(chunk(b"IHDR", &[0; 13]));
        png.extend(chunk(b"tEXt", b"Thumb::URI\0file:///tmp/a.png"));
        png.extend(chunk(b"IDAT", &[1, 2, 3]));
        png.extend(chunk(b"tEXt", b"Thumb::MTime\x001733800000"));
        png.extend(chunk(b"IEND", &[]));
        assert_eq!(png_text(&png, "Thumb::MTime"), Some("1733800000"));
        assert_eq!(png_text(&png, "Thumb::URI"), Some("file:///tmp/a.png"));
        assert_eq!(png_text(&png, "Thumb::Size"), None);
        assert_eq!(png_text(&png[..40], "Thumb::MTime"), None);
    }

    #[test]
    fn a_decoded_photo_is_saved_where_other_apps_find_it() {
        let root = std::env::temp_dir().join(format!("fm-thumb-save-{}", std::process::id()));
        let cache = root.join("cache");
        std::fs::create_dir_all(&root).unwrap();
        let photo = root.join("photo.png");
        let image = image::DynamicImage::new_rgb8(600, 400);
        image.save(&photo).unwrap();

        let shown = save_in(&cache, &photo, 96, image.clone());
        let saved = find_thumbnail(&cache, &photo, 96).unwrap();
        let bytes = std::fs::read(&saved).unwrap();
        let mode = std::fs::metadata(&saved).unwrap().permissions().mode() & 0o777;
        let entry = CacheEntry::read(&cache, &photo).unwrap();
        let decoded = image::load_from_memory(&bytes).unwrap();
        // A later edit makes the saved thumbnail stale.
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&photo)
            .unwrap()
            .set_modified(later)
            .unwrap();
        let stale = find_thumbnail(&cache, &photo, 96);
        let small = save_in(
            &cache,
            &root.join("icon.png"),
            96,
            image::DynamicImage::new_rgb8(64, 64),
        );
        std::fs::remove_dir_all(&root).unwrap();

        assert_eq!((shown.width(), shown.height()), (128, 85));
        assert_eq!(
            saved,
            cache.join("normal").join(format!("{}.png", entry.digest))
        );
        assert_eq!((decoded.width(), decoded.height()), (128, 85));
        assert_eq!(png_text(&bytes, "Thumb::URI"), Some(entry.uri.as_str()));
        assert_eq!(png_text(&bytes, "Thumb::MTime"), Some(entry.mtime.as_str()));
        assert_eq!(mode, 0o600);
        assert_eq!(stale, None);
        assert_eq!((small.width(), small.height()), (64, 64));
    }

    #[test]
    fn a_large_request_uses_the_large_bucket() {
        let root = std::env::temp_dir().join(format!("fm-thumb-large-{}", std::process::id()));
        let cache = root.join("cache");
        std::fs::create_dir_all(&root).unwrap();
        let photo = root.join("photo.png");
        let image = image::DynamicImage::new_rgb8(300, 1200);
        image.save(&photo).unwrap();
        let shown = save_in(&cache, &photo, 200, image);
        let saved = find_thumbnail(&cache, &photo, 200);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!((shown.width(), shown.height()), (64, 256));
        assert!(saved.unwrap().starts_with(cache.join("large")));
    }
}
