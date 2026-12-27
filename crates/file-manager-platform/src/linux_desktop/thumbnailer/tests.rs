use super::*;
use crate::linux_desktop::extract_linux_thumbnail;

/// A data folder with the glTF type and three thumbnailers: one that fails, one that logs its
/// arguments and writes a 256x128 picture, and one for TIFF that must never run.
fn build_fixture(root: &Path) {
    let data = root.join("data");
    for dir in ["data/mime", "data/thumbnailers", "cache", "tmp"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(
        data.join("mime/globs2"),
        "50:model/gltf-binary:*.glb\n50:image/tiff:*.tiff\n",
    )
    .unwrap();
    let picture = root.join("picture.png");
    image::DynamicImage::new_rgb8(256, 128)
        .save(&picture)
        .unwrap();
    let script = root.join("fake.sh");
    std::fs::write(
        &script,
        format!(
            "printf '%s\\n' \"$1\" \"$2\" \"$4\" >> '{}'\ncp '{}' \"$3\"\n",
            root.join("log").display(),
            picture.display()
        ),
    )
    .unwrap();
    let thumbnailer = |name: &str, exec: &str, mime: &str| {
        std::fs::write(
            data.join("thumbnailers").join(name),
            format!("[Thumbnailer Entry]\nTryExec=sh\nExec={exec}\nMimeType={mime}\n"),
        )
        .unwrap();
    };
    let run = format!("sh {} %i %u %o --size=%s,%s%%", script.display());
    thumbnailer("a.thumbnailer", "false %i %o", "model/gltf-binary");
    thumbnailer("b.thumbnailer", &run, "model/obj;model/gltf-binary;");
    thumbnailer("c.thumbnailer", &run, "image/tiff");
}

fn check_model_thumbnail(root: &Path) {
    let model = root.join("big cat 100%.glb");
    // The size of the user's model: no limit may exclude it.
    std::fs::File::create(&model)
        .unwrap()
        .set_len(100_000_000)
        .unwrap();
    let scan = root.join("scan.tiff");
    std::fs::write(&scan, b"II*\0").unwrap();
    let size =
        |path: &Path, px| extract_linux_thumbnail(path, px, false).map(|t| (t.width, t.height));

    assert!(needs_thumbnailer(&model, 128));
    assert_eq!(size(&model, 128), Some((128, 64)));
    // The one run also serves the larger preview, from the cache.
    assert!(!needs_thumbnailer(&model, 384));
    assert_eq!(size(&model, 384), Some((256, 128)));
    let log = std::fs::read_to_string(root.join("log")).unwrap();
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        [
            model.to_str().unwrap(),
            &file_uri(&model),
            "--size=256,256%"
        ]
    );

    assert!(!needs_thumbnailer(&scan, 128));
    assert_eq!(size(&scan, 128), None);
    let left = std::fs::read_dir(root.join("tmp")).unwrap().count();
    assert_eq!(left, 0, "a temporary folder stayed");
}

/// Runs in a child process: the XDG folders come from the environment.
#[test]
fn a_model_gets_the_picture_of_an_installed_thumbnailer() {
    const CHILD: &str = "FM_THUMBNAILER_CHILD";
    const PATH: &str =
        "linux_desktop::thumbnailer::tests::a_model_gets_the_picture_of_an_installed_thumbnailer";
    if let Some(root) = std::env::var_os(CHILD) {
        return check_model_thumbnail(Path::new(&root));
    }
    let root = std::env::temp_dir().join(format!("fm-thumbnailer-{}", std::process::id()));
    build_fixture(&root);
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", PATH, "--nocapture"])
        .env(CHILD, &root)
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_DATA_DIRS", root.join("none"))
        .env("XDG_CACHE_HOME", root.join("cache"))
        .env("TMPDIR", root.join("tmp"))
        .output()
        .unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    let log = String::from_utf8_lossy(&out.stdout);
    let passed = out.status.success() && log.contains("test result: ok. 1 passed");
    assert!(passed, "{log}{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn a_thumbnailer_that_hangs_is_stopped() {
    let started = Instant::now();
    let argv = ["sleep".into(), "60".into()];
    let error = run_to_end(&argv, Duration::from_millis(100)).unwrap_err();
    assert!(error.contains("did not finish"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(10));
}
