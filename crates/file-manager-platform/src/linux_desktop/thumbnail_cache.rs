//! The shared Freedesktop thumbnail cache (`~/.cache/thumbnails/{normal,large}/<md5>.png`):
//! thumbnails other apps made are read, and ones File Manager decodes are saved for them.

use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use super::file_uri;

/// The full stamp of the source. The specification's `Thumb::MTime` counts whole seconds, so
/// two saves within one second look the same to it. Other apps ignore this key.
const STAMP_KEY: &str = "X-FileManager::Stamp";

/// Where the thumbnail of one file lives, and the stamps stored in it. Read it before the file
/// is decoded: a change during the decoding then makes the saved thumbnail stale.
pub(super) struct CacheEntry {
    dir: PathBuf,
    uri: String,
    digest: String,
    mtime: String,
    stamp: String,
}

impl CacheEntry {
    pub(super) fn of(path: &Path) -> Option<Self> {
        Self::read(&cache_dir()?, path)
    }

    fn read(dir: &Path, path: &Path) -> Option<Self> {
        use md5::{Digest, Md5};
        use std::os::unix::fs::MetadataExt as _;
        let dir = dir.to_path_buf();
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let uri = file_uri(&canonical);
        let digest = format!("{:x}", Md5::digest(uri.as_bytes()));
        // A thumbnail made before the file last changed is stale (Thumb::MTime, as the spec asks).
        let meta = std::fs::metadata(path).ok()?;
        let mtime = meta
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs()
            .to_string();
        let stamp = format!(
            "{}.{}-{}.{}-{}-{}",
            meta.mtime(),
            meta.mtime_nsec(),
            meta.ctime(),
            meta.ctime_nsec(),
            meta.size(),
            meta.ino()
        );
        Some(Self {
            dir,
            uri,
            digest,
            mtime,
            stamp,
        })
    }

    fn file(&self, bucket: &str) -> PathBuf {
        self.dir.join(bucket).join(format!("{}.png", self.digest))
    }

    /// The cached thumbnail made since the file last changed, if any app made one.
    pub(super) fn find(&self, size_px: i32) -> Option<PathBuf> {
        let buckets: &[&str] = if size_px > 128 {
            &["large", "normal"]
        } else {
            &["normal", "large"]
        };
        buckets.iter().map(|b| self.file(b)).find(|candidate| {
            std::fs::read(candidate).is_ok_and(|png| {
                png_text(&png, "Thumb::MTime") == Some(self.mtime.as_str())
                    && png_text(&png, STAMP_KEY).is_none_or(|stamp| stamp == self.stamp)
            })
        })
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

/// `$XDG_CACHE_HOME/thumbnails`.
fn cache_dir() -> Option<PathBuf> {
    Some(dirs::cache_dir()?.join("thumbnails"))
}

/// Shrinks `image` (decoded from `path`) to the cache size for `size_px` and saves it at
/// `entry` for later sessions and other apps. An image already that small is returned as it
/// is, unsaved.
pub(super) fn save_thumbnail(
    entry: &CacheEntry,
    path: &Path,
    size_px: i32,
    image: image::DynamicImage,
) -> image::DynamicImage {
    let (bucket, edge) = bucket(size_px);
    if image.width() <= edge && image.height() <= edge {
        return image;
    }
    let thumbnail = image.thumbnail(edge, edge);
    store(entry, path, bucket, &thumbnail);
    thumbnail
}

/// Saves the picture a thumbnailer program made of `path` at the `large` size.
pub(super) fn save_rendered_thumbnail(
    entry: &CacheEntry,
    path: &Path,
    image: &image::DynamicImage,
) {
    store(entry, path, "large", image);
}

/// Writes `thumbnail` as the picture of `path` in `bucket`; a failure is only logged.
fn store(entry: &CacheEntry, path: &Path, bucket: &str, thumbnail: &image::DynamicImage) {
    // Thumbnails of the cache's own files would never end.
    if path.starts_with(&entry.dir) {
        return;
    }
    if let Err(e) = write_png(entry, bucket, thumbnail) {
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
        (STAMP_KEY, entry.stamp.as_str()),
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

        let entry = CacheEntry::read(&cache, &photo).unwrap();
        let shown = save_thumbnail(&entry, &photo, 96, image.clone());
        let saved = entry.find(96).unwrap();
        let bytes = std::fs::read(&saved).unwrap();
        let mode = std::fs::metadata(&saved).unwrap().permissions().mode() & 0o777;
        let decoded = image::load_from_memory(&bytes).unwrap();
        // A later edit makes the saved thumbnail stale.
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&photo)
            .unwrap()
            .set_modified(later)
            .unwrap();
        let stale = CacheEntry::read(&cache, &photo).unwrap().find(96);
        let small = save_thumbnail(
            &entry,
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

    /// Two saves within one second: Grid kept the first picture, whatever was refreshed.
    /// A thumbnail of another app has no full stamp and still counts by its second.
    #[test]
    fn a_second_save_within_the_same_second_makes_the_thumbnail_stale() {
        let root = std::env::temp_dir().join(format!("fm-thumb-second-{}", std::process::id()));
        let cache = root.join("cache");
        std::fs::create_dir_all(&root).unwrap();
        let photo = root.join("photo.png");
        let second = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        let save_photo = |width, millis| {
            image::DynamicImage::new_rgb8(width, 400)
                .save(&photo)
                .unwrap();
            let time = second + std::time::Duration::from_millis(millis);
            let file = std::fs::File::options().write(true).open(&photo).unwrap();
            file.set_modified(time).unwrap();
            CacheEntry::read(&cache, &photo).unwrap()
        };
        let first = save_photo(600, 100);
        save_thumbnail(&first, &photo, 96, image::open(&photo).unwrap());
        let found = first.find(96);
        let second = save_photo(500, 200);
        let stale = second.find(96);
        let mut unstamped = encode_png(&first, &image::DynamicImage::new_rgb8(8, 8)).unwrap();
        let key_at = unstamped
            .windows(STAMP_KEY.len())
            .position(|bytes| bytes == STAMP_KEY.as_bytes())
            .unwrap();
        unstamped[key_at] = b'Y';
        std::fs::write(second.file("normal"), unstamped).unwrap();
        let from_another_app = second.find(96);
        std::fs::remove_dir_all(&root).unwrap();

        assert!(found.is_some());
        assert_eq!(first.mtime, second.mtime);
        assert_eq!(stale, None);
        assert!(from_another_app.is_some());
    }

    #[test]
    fn a_large_request_uses_the_large_bucket() {
        let root = std::env::temp_dir().join(format!("fm-thumb-large-{}", std::process::id()));
        let cache = root.join("cache");
        std::fs::create_dir_all(&root).unwrap();
        let photo = root.join("photo.png");
        let image = image::DynamicImage::new_rgb8(300, 1200);
        image.save(&photo).unwrap();
        let entry = CacheEntry::read(&cache, &photo).unwrap();
        let shown = save_thumbnail(&entry, &photo, 200, image);
        let saved = entry.find(200);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!((shown.width(), shown.height()), (64, 256));
        assert!(saved.unwrap().starts_with(cache.join("large")));
    }
}
