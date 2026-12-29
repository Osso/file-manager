use super::audio::audio_args;
use super::*;

#[test]
fn parses_ffprobe_metadata_fields() {
    let sample = "width=1920\nheight=1080\nduration=14.750000\n";
    assert_eq!(parse_ffprobe_metadata(sample), (1920, 1080, 14.75));
}

#[test]
fn fits_video_dimensions_preserving_aspect_ratio() {
    assert_eq!(fit_video_dimensions(1920, 1080, 960, 560), (960, 540));
    assert_eq!(fit_video_dimensions(1080, 1920, 960, 560), (315, 560));
    assert_eq!(fit_video_dimensions(640, 360, 960, 560), (640, 360));
    assert_eq!(fit_video_dimensions(0, 0, 960, 560), (2, 2));
}

#[test]
fn audio_plays_from_the_position_at_the_volume_on_pulse() {
    let args = audio_args(Path::new("/v/clip one.mp4"), 12.3456, 0.5);
    let args: Vec<&str> = args.iter().map(|a| a.to_str().unwrap()).collect();
    assert_eq!(
        args,
        [
            "-v",
            "error",
            "-nostdin",
            "-ss",
            "12.346",
            "-i",
            "/v/clip one.mp4",
            "-vn",
            "-af",
            "volume=0.500",
            "-f",
            "pulse",
            "-name",
            "File Manager",
            "default",
        ]
    );
}

/// A playing video whose sound is the long-running `sleep` process.
fn playing_with_sound() -> Playback {
    Playback {
        path: PathBuf::from("/v/clip.mp4"),
        loop_playback: false,
        native_w: 2,
        native_h: 2,
        out_w: 2,
        out_h: 2,
        duration_secs: 60.0,
        position_secs: 0.0,
        playing: true,
        muted: false,
        volume: 1.0,
        stream: None,
        stream_frames: 0,
        next_frame_due: Instant::now(),
        has_audio: true,
        audio: Some(sound_from(Command::new("sleep").arg("30"))),
        audio_failed: false,
        audio_failure: None,
        audio_restart_due: None,
    }
}

fn sound_from(command: &mut Command) -> Sound {
    Sound::watch(command.stderr(Stdio::piped()).spawn().unwrap()).unwrap()
}

/// A sound process that writes far more than a pipe holds to stderr still ends, and its
/// first line is the reported cause.
#[test]
fn a_noisy_failing_sound_process_reports_its_first_line() {
    let mut pb = playing_with_sound();
    pb.stop_audio();
    pb.audio = Some(sound_from(Command::new("sh").args([
        "-c",
        "echo 'first cause' >&2; yes 'decode error' | head -c 1000000 >&2; exit 1",
    ])));
    let deadline = Instant::now() + Duration::from_secs(10);
    let failure = loop {
        if let Some(failure) = pb.take_audio_failure() {
            break failure;
        }
        assert!(Instant::now() < deadline, "the sound process never ended");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(failure, "No sound: first cause");
    assert!(pb.audio.is_none() && pb.audio_failed);
}

#[test]
fn muting_or_zero_volume_stops_the_sound_at_once() {
    for cmd in [VideoCommand::SetMuted(true), VideoCommand::SetVolume(0.0)] {
        let mut pb = playing_with_sound();
        let pid = pb.audio.as_ref().unwrap().child.id();
        assert!(pb.apply(cmd, &mut false).unwrap());
        assert!(pb.audio.is_none());
        assert!(pb.audio_restart_due.is_none());
        // Reaped by `end_child`, so the pid no longer exists.
        assert!(!Path::new(&format!("/proc/{pid}")).exists());
    }
}

/// Each step of a volume drag sends its mute state too. The sound stopped at every step.
#[test]
fn a_volume_change_keeps_the_sound_until_the_drag_settles() {
    let mut pb = playing_with_sound();
    let pid = pb.audio.as_ref().unwrap().child.id();
    for volume in [0.6, 0.5, 0.4] {
        pb.apply(VideoCommand::SetVolume(volume), &mut false)
            .unwrap();
        pb.apply(VideoCommand::SetMuted(false), &mut false).unwrap();
    }
    assert_eq!(pb.audio.as_ref().unwrap().child.id(), pid);
    assert!(pb.audio_restart_due.is_some());
    pb.stop_audio();
}

/// The sound plays on by itself: a frame shown late must not move the times of the next ones.
#[test]
fn a_late_frame_does_not_delay_the_frames_after_it() {
    let mut pb = playing_with_sound();
    pb.stream = Some(
        Command::new("cat")
            .arg("/dev/zero")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let interval = Duration::from_secs_f64(1.0 / PLAYBACK_FPS);
    let show = |pb: &mut Playback| show_next_frame(pb, 16, &|_| {}, &|_| {}).unwrap();
    let before = Instant::now();
    show(&mut pb);
    let start = pb.next_frame_due - interval;
    assert!(start >= before && start <= Instant::now());

    std::thread::sleep(interval * 3);
    show(&mut pb);
    show(&mut pb);
    assert_eq!(pb.next_frame_due, start + interval * 3);
    pb.stop_stream();
}

#[test]
fn a_looping_stream_that_decodes_nothing_stops_with_an_error() {
    let mut pb = playing_with_sound();
    pb.loop_playback = true;
    // A decoder that ends at once without a frame.
    let decoder = Command::new("true").stdout(Stdio::piped()).spawn().unwrap();
    pb.stream = Some(decoder);
    assert!(pb.read_next_frame(16).is_none());
    assert!(pb.finish_stream().is_err());
    assert!(!pb.playing);
    assert!(pb.stream.is_none() && pb.audio.is_none());
}

/// A file whose header reads but whose frames do not: the poster and a seek each report
/// the decode failure instead of leaving the preview blank or stale without a word.
#[test]
fn frames_that_cannot_be_decoded_are_reported() {
    let dir = std::env::temp_dir().join(format!("fm-video-cut-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let whole = dir.join("whole.mp4");
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .args([
            "testsrc=duration=3:size=160x120:rate=25",
            "-pix_fmt",
            "yuv420p",
        ])
        .args(["-movflags", "+faststart"])
        .arg(&whole)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success());
    // The index sits at the start (faststart); the cut keeps it and loses the frames.
    let cut = dir.join("cut.mp4");
    std::fs::write(&cut, &std::fs::read(&whole).unwrap()[..3000]).unwrap();

    let (tx, rx) = mpsc::channel();
    let handle = spawn_video_player(cut, VideoStartOptions::default(), move |notify| {
        let _ = tx.send(notify);
    })
    .unwrap();
    let next_problem = |until: &dyn Fn(&VideoNotify) -> bool| loop {
        match rx.recv_timeout(Duration::from_secs(20)).expect("a notice") {
            VideoNotify::Problem(err) => return Some(err),
            other if until(&other) => return None,
            _ => {}
        }
    };
    let poster = next_problem(&|n| matches!(n, VideoNotify::Ready));
    assert!(poster.is_some_and(|err| err.starts_with("ffmpeg could not decode a frame: ")));
    handle.seek(1.0);
    assert!(next_problem(&|_| false).is_some());
    drop(handle);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn probe_finds_an_audio_track_only_when_there_is_one() {
    let dir = std::env::temp_dir().join(format!("fm-audio-probe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let with_audio = dir.join("with.mkv");
    let silent = dir.join("silent.mkv");
    let make = |out: &Path, audio: bool| {
        let mut cmd = Command::new("ffmpeg");
        cmd.args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=size=32x32:d=1",
        ]);
        if audio {
            cmd.args(["-f", "lavfi", "-i", "sine=d=1"]);
        }
        let status = cmd.arg(out).status().expect("ffmpeg runs");
        assert!(status.success(), "ffmpeg could not write {}", out.display());
    };
    make(&with_audio, true);
    make(&silent, false);

    assert!(probe_has_audio(&with_audio).unwrap());
    assert!(!probe_has_audio(&silent).unwrap());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A FIFO named like a video: ffprobe waited for a writer forever, and the player never
/// answered again.
#[test]
fn a_pipe_named_like_a_video_is_refused_without_reading_it() {
    let dir = std::env::temp_dir().join(format!("fm-video-fifo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let fifo = dir.join("clip.mp4");
    let c_path = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: a valid NUL-terminated path.
    assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);

    let (tx, rx) = std::sync::mpsc::channel();
    let options = VideoStartOptions {
        initial_muted: true,
        initial_volume: 0.0,
        loop_playback: false,
    };
    std::thread::spawn(move || {
        let _ = tx.send(Playback::open(fifo, &options).err());
    });
    let err = rx.recv_timeout(std::time::Duration::from_secs(5));
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(
        err.expect("opening the pipe hung").as_deref(),
        Some("Pipes, sockets and devices have no preview.")
    );
}

/// A sound or decoder process ends with the playback thread that started it, so a crash or
/// kill of the app does not leave the sound playing.
#[test]
fn ffmpeg_children_die_with_the_playback_thread() {
    use std::os::unix::process::ExitStatusExt;
    let mut child = std::thread::spawn(|| {
        dies_with_playback_thread(&mut Command::new("sleep"))
            .arg("30")
            .spawn()
            .unwrap()
    })
    .join()
    .unwrap();
    let started = Instant::now();
    let status = child.wait().unwrap();
    assert_eq!(status.signal(), Some(libc::SIGKILL));
    assert!(started.elapsed() < Duration::from_secs(5));
}

/// A player stopped while it probes the file (Quick Look moved on to the next file) ends
/// without decoding the poster frame and without reporting it is ready.
#[test]
fn a_player_stopped_during_its_probes_decodes_nothing() {
    let dir = std::env::temp_dir().join(format!("fm-video-stop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let clip = dir.join("clip.mkv");
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=size=32x32:d=1",
        ])
        .arg(&clip)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success());

    let (tx, rx) = mpsc::channel();
    let handle = spawn_video_player(clip, VideoStartOptions::default(), move |notify| {
        let _ = tx.send(notify);
    })
    .unwrap();
    // Far sooner than the two ffprobe runs end.
    drop(handle);

    let notices: Vec<VideoNotify> = rx.iter().collect();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(notices.is_empty(), "{notices:?}");
}
