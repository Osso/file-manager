//! Inline video playback engine decoding frames with `ffmpeg` (metadata via `ffprobe`).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

use crate::shell_worker::RawBgraImage;

/// A decoded BGRA video frame bundled with synchronized transport telemetry.
#[derive(Debug, Clone)]
pub struct VideoFrameSnapshot {
    pub image: RawBgraImage,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub playing: bool,
    pub muted: bool,
    pub volume: f64,
    pub native_width: u32,
    pub native_height: u32,
}

/// Lightweight playback status snapshot (emitted when state changes without a new video frame).
#[derive(Debug, Clone, Copy)]
pub struct VideoPlaybackStatus {
    pub position_secs: f64,
    pub duration_secs: f64,
    pub playing: bool,
    pub muted: bool,
    pub volume: f64,
    pub native_width: u32,
    pub native_height: u32,
}

/// Initial audio and looping configuration for a spawned video player session.
#[derive(Debug, Clone, Copy)]
pub struct VideoStartOptions {
    pub initial_muted: bool,
    pub initial_volume: f64,
    pub loop_playback: bool,
}

impl Default for VideoStartOptions {
    fn default() -> Self {
        Self {
            initial_muted: true,
            initial_volume: 0.7,
            loop_playback: true,
        }
    }
}

/// Notifications pushed from the background video engine to the UI thread.
#[derive(Debug, Clone)]
pub enum VideoNotify {
    Ready,
    FrameReady,
    StatusChanged(VideoPlaybackStatus),
    Error(String),
    /// A problem that does not stop playback: the sound could not play, or a frame could not
    /// be decoded.
    Problem(String),
}

#[derive(Debug, Clone, Copy)]
enum VideoCommand {
    TogglePlay,
    Seek(f64),
    SetMuted(bool),
    SetVolume(f64),
    Stop,
}

/// Handle controlling a running background video playback session.
/// Dropping this handle immediately stops playback and releases the underlying file handle.
pub struct VideoPlayerHandle {
    cmd_tx: mpsc::Sender<VideoCommand>,
    latest_frame: Arc<Mutex<Option<VideoFrameSnapshot>>>,
    stopped: Arc<AtomicBool>,
}

impl VideoPlayerHandle {
    /// Takes the most recent decoded frame from the single-slot mailbox (preventing queue lag).
    pub fn take_latest_frame(&self) -> Option<VideoFrameSnapshot> {
        self.latest_frame
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
    }

    pub fn toggle_play(&self) {
        let _ = self.cmd_tx.send(VideoCommand::TogglePlay);
    }

    pub fn seek(&self, seconds: f64) {
        let _ = self.cmd_tx.send(VideoCommand::Seek(seconds));
    }

    pub fn set_muted(&self, muted: bool) {
        let _ = self.cmd_tx.send(VideoCommand::SetMuted(muted));
    }

    pub fn set_volume(&self, volume: f64) {
        let _ = self
            .cmd_tx
            .send(VideoCommand::SetVolume(volume.clamp(0.0, 1.0)));
    }

    pub fn stop(&self) {
        if !self.stopped.swap(true, Ordering::AcqRel) {
            let _ = self.cmd_tx.send(VideoCommand::Stop);
        }
    }
}

impl Drop for VideoPlayerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Computes aspect-ratio-preserving target dimensions capped to `(max_w, max_h)`.
pub fn fit_video_dimensions(native_w: u32, native_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if native_w == 0 || native_h == 0 || max_w == 0 || max_h == 0 {
        return (2, 2);
    }
    if native_w <= max_w && native_h <= max_h {
        return (native_w.max(2), native_h.max(2));
    }
    let scale = (max_w as f64 / native_w as f64).min(max_h as f64 / native_h as f64);
    let w = ((native_w as f64 * scale).round() as u32).clamp(2, max_w);
    let h = ((native_h as f64 * scale).round() as u32).clamp(2, max_h);
    (w, h)
}

/// Parses `width,height,duration` output lines produced by `ffprobe`.
pub fn parse_ffprobe_metadata(raw: &str) -> (u32, u32, f64) {
    let mut width = 0u32;
    let mut height = 0u32;
    let mut duration = 0.0f64;

    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(v) = trimmed.strip_prefix("width=")
            && let Ok(n) = v.trim().parse::<u32>()
        {
            width = n;
        } else if let Some(v) = trimmed.strip_prefix("height=")
            && let Ok(n) = v.trim().parse::<u32>()
        {
            height = n;
        } else if let Some(v) = trimmed.strip_prefix("duration=")
            && let Ok(d) = v.trim().parse::<f64>()
            && d.is_finite()
            && d > 0.0
        {
            duration = d;
        }
    }
    (width, height, duration)
}

const MAX_W: u32 = 960;
const MAX_H: u32 = 560;
const PLAYBACK_FPS: f64 = 15.0;

/// Spawns a dedicated background video playback worker for `path`.
pub fn spawn_video_player(
    path: PathBuf,
    options: VideoStartOptions,
    on_notify: impl Fn(VideoNotify) + Send + 'static,
) -> Result<VideoPlayerHandle, String> {
    let (cmd_tx, cmd_rx) = mpsc::channel::<VideoCommand>();
    let latest_frame = Arc::new(Mutex::new(None));
    let stopped = Arc::new(AtomicBool::new(false));

    let latest_bg = Arc::clone(&latest_frame);
    let stopped_bg = Arc::clone(&stopped);

    std::thread::Builder::new()
        .name("file-manager-video-linux".to_string())
        .spawn(move || {
            if let Err(err) =
                run_video_loop(path, options, cmd_rx, latest_bg, stopped_bg, &on_notify)
            {
                on_notify(VideoNotify::Error(err));
            }
        })
        .map_err(|e| format!("Failed spawning Linux video thread: {e}"))?;

    Ok(VideoPlayerHandle {
        cmd_tx,
        latest_frame,
        stopped,
    })
}

fn probe_video(path: &Path) -> Result<(u32, u32, f64), String> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height:format=duration",
            "-of",
            "default=noprint_wrappers=1",
        ])
        .arg(path)
        .output()
        .map_err(|e| cannot_run("ffprobe", &e))?;

    if !out.status.success() {
        return Err(format!(
            "ffprobe could not read the video: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let (w, h, dur) = parse_ffprobe_metadata(&stdout);
    if w == 0 || h == 0 {
        return Err("Video stream dimensions could not be determined.".to_string());
    }
    Ok((w, h, dur))
}

/// Whether `path` has an audio stream.
fn probe_has_audio(path: &Path) -> Result<bool, String> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=index",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .map_err(|e| cannot_run("ffprobe", &e))?;
    if !out.status.success() {
        return Err(format!(
            "ffprobe could not read the audio streams: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(!out.stdout.trim_ascii().is_empty())
}

/// The `ffmpeg` arguments that play the audio of `path` from `start_secs` at `volume`
/// (0.0–1.0) on the default PulseAudio / PipeWire output.
fn audio_args(path: &Path, start_secs: f64, volume: f64) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = ["-v", "error", "-nostdin", "-ss"]
        .into_iter()
        .map(Into::into)
        .collect();
    args.push(format!("{:.3}", start_secs.max(0.0)).into());
    args.push("-i".into());
    args.push(path.into());
    args.extend(
        [
            "-vn".to_string(),
            "-af".to_string(),
            format!("volume={:.3}", volume.clamp(0.0, 1.0)),
            "-f".to_string(),
            "pulse".to_string(),
            "-name".to_string(),
            "File Manager".to_string(),
            "default".to_string(),
        ]
        .map(Into::into),
    );
    args
}

fn spawn_audio(path: &Path, start_secs: f64, volume: f64) -> Result<Sound, String> {
    let child = Command::new("ffmpeg")
        .args(audio_args(path, start_secs, volume))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| cannot_run("ffmpeg", &e))?;
    Sound::watch(child)
}

/// The sound process and the thread that reads its stderr. A damaged file can make ffmpeg
/// write an error per packet; unread, the pipe fills and ffmpeg stops playing.
struct Sound {
    child: Child,
    /// The first non-empty stderr line, which names the cause of a failure.
    first_error: std::thread::JoinHandle<Result<Option<String>, String>>,
}

impl Sound {
    fn watch(mut child: Child) -> Result<Self, String> {
        use std::io::BufRead;

        let stderr = child
            .stderr
            .take()
            .expect("the sound process stderr is piped");
        let first_error = std::thread::Builder::new()
            .name("ffmpeg-sound-stderr".into())
            .spawn(move || {
                let mut first = None;
                for line in std::io::BufReader::new(stderr).lines() {
                    let line = line.map_err(|err| format!("(stderr unreadable: {err})"))?;
                    if first.is_none() && !line.trim().is_empty() {
                        first = Some(line.trim().to_string());
                    }
                }
                Ok(first)
            });
        match first_error {
            Ok(first_error) => Ok(Self { child, first_error }),
            Err(err) => {
                end_child(&mut child);
                Err(format!("Cannot start the sound stderr reader: {err}"))
            }
        }
    }
}

/// Kills and reaps `child`.
fn end_child(child: &mut Child) {
    if let Err(err) = child.kill().and_then(|()| child.wait().map(|_| ())) {
        eprintln!("Failed to stop ffmpeg {}: {err}", child.id());
    }
}

fn decode_single_frame(
    path: &Path,
    pos_secs: f64,
    out_w: u32,
    out_h: u32,
) -> Result<Vec<u8>, String> {
    let scale_arg = format!("scale={out_w}:{out_h}");
    let pos_arg = format!("{:.3}", pos_secs.max(0.0));
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-ss", &pos_arg, "-i"])
        .arg(path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &scale_arg,
            "-f",
            "rawvideo",
            "-pix_fmt",
            "bgra",
            "pipe:1",
        ])
        .output()
        .map_err(|e| cannot_run("ffmpeg", &e))?;

    let expected = (out_w as usize) * (out_h as usize) * 4;
    if !out.status.success() || out.stdout.len() < expected {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let cause = stderr.lines().next().unwrap_or_default().trim();
        return Err(format!("ffmpeg could not decode a frame: {cause}"));
    }
    let mut buf = out.stdout;
    buf.truncate(expected);
    Ok(buf)
}

fn spawn_stream_decoder(
    path: &Path,
    start_secs: f64,
    out_w: u32,
    out_h: u32,
) -> Result<Child, String> {
    let vf = format!("fps={PLAYBACK_FPS},scale={out_w}:{out_h}");
    let pos_arg = format!("{:.3}", start_secs.max(0.0));
    Command::new("ffmpeg")
        .args(["-v", "error", "-ss", &pos_arg, "-i"])
        .arg(path)
        .args(["-vf", &vf, "-f", "rawvideo", "-pix_fmt", "bgra", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| cannot_run("ffmpeg", &e))
}

fn cannot_run(program: &str, err: &std::io::Error) -> String {
    format!("Cannot run {program} ({err}). Install ffmpeg to preview videos inline.")
}

/// Worker-thread playback state: transport values plus the streaming `ffmpeg` decoder.
struct Playback {
    path: PathBuf,
    loop_playback: bool,
    native_w: u32,
    native_h: u32,
    out_w: u32,
    out_h: u32,
    duration_secs: f64,
    position_secs: f64,
    playing: bool,
    muted: bool,
    volume: f64,
    stream: Option<Child>,
    /// Frames read from `stream` since it started.
    stream_frames: u64,
    next_frame_due: Instant,
    has_audio: bool,
    audio: Option<Sound>,
    /// Set after the sound failed once; playback then stays silent.
    audio_failed: bool,
    /// A start failure not yet reported.
    audio_failure: Option<String>,
    /// When to restart the sound after mute / volume changes (coalesces slider drags).
    audio_restart_due: Option<Instant>,
}

impl Playback {
    /// A paused playback of `path` at the start, sized to fit `MAX_W` x `MAX_H`.
    fn open(path: PathBuf, options: &VideoStartOptions) -> Result<Self, String> {
        let (native_w, native_h, duration_secs) = probe_video(&path)?;
        let has_audio = probe_has_audio(&path)?;
        let (out_w, out_h) = fit_video_dimensions(native_w, native_h, MAX_W, MAX_H);
        Ok(Self {
            path,
            loop_playback: options.loop_playback,
            native_w,
            native_h,
            out_w,
            out_h,
            duration_secs,
            position_secs: 0.0,
            playing: false,
            muted: options.initial_muted,
            volume: options.initial_volume.clamp(0.0, 1.0),
            stream: None,
            stream_frames: 0,
            next_frame_due: Instant::now(),
            has_audio,
            audio: None,
            audio_failed: false,
            audio_failure: None,
            audio_restart_due: None,
        })
    }

    /// Applies `cmds` in order. `false` when one ends playback; the stream is stopped then and
    /// when a command fails.
    fn apply_all(
        &mut self,
        cmds: impl Iterator<Item = VideoCommand>,
        needs_seek_frame: &mut bool,
    ) -> Result<bool, String> {
        for cmd in cmds {
            let keep_running = self
                .apply(cmd, needs_seek_frame)
                .inspect_err(|_| self.stop_stream())?;
            if !keep_running {
                self.stop_stream();
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn status(&self) -> VideoPlaybackStatus {
        VideoPlaybackStatus {
            position_secs: self.position_secs,
            duration_secs: self.duration_secs,
            playing: self.playing,
            muted: self.muted,
            volume: self.volume,
            native_width: self.native_w,
            native_height: self.native_h,
        }
    }

    fn snapshot(&self, bgra: Vec<u8>) -> VideoFrameSnapshot {
        let status = self.status();
        VideoFrameSnapshot {
            image: RawBgraImage {
                width: self.out_w,
                height: self.out_h,
                bgra,
            },
            position_secs: status.position_secs,
            duration_secs: status.duration_secs,
            playing: status.playing,
            muted: status.muted,
            volume: status.volume,
            native_width: status.native_width,
            native_height: status.native_height,
        }
    }

    fn decode_frame_at_position(&self) -> Result<Vec<u8>, String> {
        decode_single_frame(&self.path, self.position_secs, self.out_w, self.out_h)
    }

    fn stop_stream(&mut self) {
        if let Some(mut child) = self.stream.take() {
            end_child(&mut child);
        }
        self.stop_audio();
    }

    fn stop_audio(&mut self) {
        if let Some(mut sound) = self.audio.take() {
            end_child(&mut sound.child);
        }
    }

    /// Restarts the streaming decoder and the sound at the current position.
    fn restart_stream(&mut self) -> Result<(), String> {
        self.stop_stream();
        self.stream = Some(spawn_stream_decoder(
            &self.path,
            self.position_secs,
            self.out_w,
            self.out_h,
        )?);
        self.stream_frames = 0;
        self.next_frame_due = Instant::now();
        self.restart_audio();
        Ok(())
    }

    /// (Re)starts the sound at the current position when it should be audible.
    fn restart_audio(&mut self) {
        self.stop_audio();
        self.audio_restart_due = None;
        let audible = self.playing && !self.muted && self.volume > 0.0;
        if !self.has_audio || self.audio_failed || !audible {
            return;
        }
        match spawn_audio(&self.path, self.position_secs, self.volume) {
            Ok(child) => self.audio = Some(child),
            Err(err) => {
                self.audio_failed = true;
                self.audio_failure = Some(err);
            }
        }
    }

    /// Why the sound failed, once: a start failure, or a sound process that exited with an
    /// error. A failure stops further attempts; a clean exit (the sound ended) just clears it.
    fn take_audio_failure(&mut self) -> Option<String> {
        if let Some(err) = self.audio_failure.take() {
            return Some(err);
        }
        let sound = self.audio.as_mut()?;
        let status = match sound.child.try_wait() {
            Ok(Some(status)) => status,
            Ok(None) => return None,
            Err(err) => {
                self.stop_audio();
                self.audio_failed = true;
                return Some(format!("Cannot check the sound process: {err}"));
            }
        };
        let sound = self.audio.take()?;
        if status.success() {
            return None;
        }
        self.audio_failed = true;
        // The first line names the cause; the rest is ffmpeg's teardown noise. The reader
        // ends at once: the process has exited, so its stderr is closed.
        let first_error = sound
            .first_error
            .join()
            .unwrap_or_else(|_| Err("(the stderr reader panicked)".to_string()));
        let cause = match first_error {
            Ok(Some(line)) => line,
            Ok(None) => format!("ffmpeg {status}"),
            Err(err) => format!("ffmpeg {status} {err}"),
        };
        Some(format!("No sound: {cause}"))
    }

    /// Applies one command. Returns `Ok(false)` on `Stop`; sets `needs_seek_frame` when a
    /// paused seek must show the frame at the new position.
    fn apply(&mut self, cmd: VideoCommand, needs_seek_frame: &mut bool) -> Result<bool, String> {
        const AUDIO_RESTART_DELAY: Duration = Duration::from_millis(150);
        match cmd {
            VideoCommand::Stop => return Ok(false),
            VideoCommand::TogglePlay => {
                self.playing = !self.playing;
                if self.playing {
                    self.restart_stream()?;
                } else {
                    self.stop_stream();
                }
            }
            VideoCommand::Seek(secs) => {
                self.position_secs = if self.duration_secs > 0.0 {
                    secs.clamp(0.0, self.duration_secs)
                } else {
                    secs.max(0.0)
                };
                if self.playing {
                    self.restart_stream()?;
                } else {
                    self.stop_stream();
                    *needs_seek_frame = true;
                }
            }
            VideoCommand::SetMuted(m) => {
                self.muted = m;
                self.restart_audio();
            }
            VideoCommand::SetVolume(v) => {
                self.volume = v.clamp(0.0, 1.0);
                // Silence at once; a slider drag restarts the sound only once it settles.
                if self.volume == 0.0 {
                    self.restart_audio();
                } else {
                    self.audio_restart_due = Some(Instant::now() + AUDIO_RESTART_DELAY);
                }
            }
        }
        Ok(true)
    }

    /// The decoder has no more frames: play again from the start when looping, else stop. A
    /// stream from the start that gave no frame at all is an error; looping it would start a
    /// new ffmpeg every few milliseconds, forever.
    fn finish_stream(&mut self) -> Result<(), String> {
        let decoded_nothing = self.stream_frames == 0 && self.position_secs == 0.0;
        self.stop_stream();
        if decoded_nothing {
            self.playing = false;
            return Err("ffmpeg decoded no frames of this video.".to_string());
        }
        if self.loop_playback && self.duration_secs > 0.0 {
            self.position_secs = 0.0;
            return self.restart_stream();
        }
        self.playing = false;
        Ok(())
    }

    /// Reads the next streamed frame, advancing the position; `None` at end of stream.
    fn read_next_frame(&mut self, frame_bytes: usize) -> Option<Vec<u8>> {
        let stdout = self.stream.as_mut()?.stdout.as_mut()?;
        let mut buf = vec![0u8; frame_bytes];
        stdout.read_exact(&mut buf).ok()?;
        self.stream_frames += 1;
        self.position_secs += 1.0 / PLAYBACK_FPS;
        if self.duration_secs > 0.0 && self.position_secs > self.duration_secs {
            self.position_secs = self.duration_secs;
        }
        Some(buf)
    }
}

/// Applies the commands that arrive within `timeout`. `Ok(None)`: playback ends (a Stop, or
/// the handle is gone); `Ok(Some(seek))`: `seek` when a jump needs its frame shown.
fn receive_commands(
    pb: &mut Playback,
    cmd_rx: &mpsc::Receiver<VideoCommand>,
    timeout: Duration,
    on_notify: &impl Fn(VideoNotify),
) -> Result<Option<bool>, String> {
    let cmd = match cmd_rx.recv_timeout(timeout) {
        Ok(cmd) => cmd,
        Err(mpsc::RecvTimeoutError::Timeout) => return Ok(Some(false)),
        Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
    };
    let mut needs_seek_frame = false;
    let cmds = std::iter::once(cmd).chain(cmd_rx.try_iter());
    if !pb.apply_all(cmds, &mut needs_seek_frame)? {
        return Ok(None);
    }
    on_notify(VideoNotify::StatusChanged(pb.status()));
    Ok(Some(needs_seek_frame))
}

/// Shows the frame at the current position; a frame ffmpeg cannot decode is reported and
/// `false` returned.
fn show_frame_at_position(
    pb: &Playback,
    push_frame: &impl Fn(VideoFrameSnapshot),
    on_notify: &impl Fn(VideoNotify),
) -> bool {
    match pb.decode_frame_at_position() {
        Ok(bgra) => {
            push_frame(pb.snapshot(bgra));
            true
        }
        Err(err) => {
            on_notify(VideoNotify::Problem(err));
            false
        }
    }
}

/// Restarts the sound when its restart is due, and reports a sound that failed.
fn tend_audio(pb: &mut Playback, on_notify: &impl Fn(VideoNotify)) {
    if pb
        .audio_restart_due
        .is_some_and(|due| Instant::now() >= due)
    {
        pb.restart_audio();
    }
    if let Some(err) = pb.take_audio_failure() {
        on_notify(VideoNotify::Problem(err));
    }
}

/// Shows the next streamed frame and schedules the one after; at the end of the stream,
/// loops or stops (reporting the stop).
fn show_next_frame(
    pb: &mut Playback,
    frame_bytes: usize,
    push_frame: &impl Fn(VideoFrameSnapshot),
    on_notify: &impl Fn(VideoNotify),
) -> Result<(), String> {
    if let Some(bgra) = pb.read_next_frame(frame_bytes) {
        push_frame(pb.snapshot(bgra));
        pb.next_frame_due = Instant::now() + Duration::from_secs_f64(1.0 / PLAYBACK_FPS);
        return Ok(());
    }
    pb.finish_stream()?;
    if !pb.playing {
        on_notify(VideoNotify::StatusChanged(pb.status()));
    }
    Ok(())
}

fn run_video_loop(
    path: PathBuf,
    options: VideoStartOptions,
    cmd_rx: mpsc::Receiver<VideoCommand>,
    latest_frame: Arc<Mutex<Option<VideoFrameSnapshot>>>,
    stopped: Arc<AtomicBool>,
    on_notify: &impl Fn(VideoNotify),
) -> Result<(), String> {
    let mut pb = Playback::open(path, &options)?;
    let frame_bytes = (pb.out_w as usize) * (pb.out_h as usize) * 4;

    // Single-slot mailbox: signal the UI only when it has consumed the previous frame.
    let push_frame = |snap: VideoFrameSnapshot| {
        let should_signal = latest_frame
            .lock()
            .is_ok_and(|mut slot| slot.replace(snap).is_none());
        if should_signal {
            on_notify(VideoNotify::FrameReady);
        }
    };

    // Poster frame.
    pb.position_secs = if pb.duration_secs > 1.5 { 0.5 } else { 0.0 };
    if !show_frame_at_position(&pb, &push_frame, on_notify) {
        pb.position_secs = 0.0;
    }
    on_notify(VideoNotify::Ready);

    while !stopped.load(Ordering::Acquire) {
        let timeout = Duration::from_millis(if pb.playing { 10 } else { 40 });
        let Some(needs_seek_frame) = receive_commands(&mut pb, &cmd_rx, timeout, on_notify)? else {
            break;
        };

        if needs_seek_frame {
            show_frame_at_position(&pb, &push_frame, on_notify);
        }
        tend_audio(&mut pb, on_notify);
        if pb.playing && Instant::now() >= pb.next_frame_due {
            show_next_frame(&mut pb, frame_bytes, &push_frame, on_notify)?;
        }
    }

    pb.stop_stream();
    Ok(())
}

#[cfg(test)]
mod tests {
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
}
