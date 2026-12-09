//! Native Windows video playback engine built on Windows Media Foundation (`IMFMediaEngine`)
//! in frame-server mode with WIC BGRA frame transfer. Zero external DLLs or CLI dependencies.

use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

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
}

#[cfg_attr(
    all(not(target_os = "windows"), not(target_os = "linux")),
    allow(dead_code)
)]
#[derive(Debug, Clone, Copy)]
enum VideoCommand {
    Play,
    Pause,
    TogglePlay,
    Seek(f64),
    SetMuted(bool),
    ToggleMute,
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

    pub fn play(&self) {
        let _ = self.cmd_tx.send(VideoCommand::Play);
    }

    pub fn pause(&self) {
        let _ = self.cmd_tx.send(VideoCommand::Pause);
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

    pub fn toggle_mute(&self) {
        let _ = self.cmd_tx.send(VideoCommand::ToggleMute);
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

/// Spawns a dedicated background video playback worker for `path`.
pub fn spawn_video_player(
    path: PathBuf,
    options: VideoStartOptions,
    on_notify: impl Fn(VideoNotify) + Send + 'static,
) -> Result<VideoPlayerHandle, String> {
    linux_impl::spawn_ffmpeg_video_player(path, options, on_notify)
}

mod linux_impl {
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

    use super::{
        VideoCommand, VideoFrameSnapshot, VideoNotify, VideoPlaybackStatus, VideoPlayerHandle,
        VideoStartOptions, fit_video_dimensions, parse_ffprobe_metadata,
    };

    const MAX_W: u32 = 960;
    const MAX_H: u32 = 560;
    const PLAYBACK_FPS: f64 = 15.0;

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
            .map_err(|_| "Install ffmpeg to preview videos inline on Linux.".to_string())?;

        if !out.status.success() {
            return Err("Unable to inspect video metadata with ffprobe.".to_string());
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        let (w, h, dur) = parse_ffprobe_metadata(&stdout);
        if w == 0 || h == 0 {
            return Err("Video stream dimensions could not be determined.".to_string());
        }
        Ok((w, h, dur))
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
            .map_err(|_| "Install ffmpeg to preview videos inline on Linux.".to_string())?;

        let expected = (out_w as usize) * (out_h as usize) * 4;
        if !out.status.success() || out.stdout.len() < expected {
            return Err("Failed decoding video frame with ffmpeg.".to_string());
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
            .map_err(|_| "Install ffmpeg to preview videos inline on Linux.".to_string())
    }

    fn kill_child(child: &mut Option<Child>) {
        if let Some(mut c) = child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    pub fn spawn_ffmpeg_video_player(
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
                    run_linux_video_loop(path, options, cmd_rx, latest_bg, stopped_bg, &on_notify)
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

    fn run_linux_video_loop(
        path: PathBuf,
        options: VideoStartOptions,
        cmd_rx: mpsc::Receiver<VideoCommand>,
        latest_frame: Arc<Mutex<Option<VideoFrameSnapshot>>>,
        stopped: Arc<AtomicBool>,
        on_notify: &impl Fn(VideoNotify),
    ) -> Result<(), String> {
        let (native_w, native_h, duration_secs) = probe_video(&path)?;
        let (out_w, out_h) = fit_video_dimensions(native_w, native_h, MAX_W, MAX_H);
        let frame_bytes = (out_w as usize) * (out_h as usize) * 4;

        let mut playing = false;
        let mut muted = options.initial_muted;
        let mut volume = options.initial_volume.clamp(0.0, 1.0);
        let mut position_secs = 0.0f64;
        let mut stream_child: Option<Child> = None;

        let push_frame = |bgra: Vec<u8>, pos: f64, is_playing: bool, is_muted: bool, vol: f64| {
            let snap = VideoFrameSnapshot {
                image: RawBgraImage {
                    width: out_w,
                    height: out_h,
                    bgra,
                },
                position_secs: pos,
                duration_secs,
                playing: is_playing,
                muted: is_muted,
                volume: vol,
                native_width: native_w,
                native_height: native_h,
            };
            let should_signal = if let Ok(mut slot) = latest_frame.lock() {
                let empty = slot.is_none();
                *slot = Some(snap);
                empty
            } else {
                false
            };
            if should_signal {
                on_notify(VideoNotify::FrameReady);
            }
        };

        // Decode initial poster frame immediately.
        let initial_pos = if duration_secs > 1.5 { 0.5 } else { 0.0 };
        if let Ok(poster) = decode_single_frame(&path, initial_pos, out_w, out_h) {
            position_secs = initial_pos;
            push_frame(poster, position_secs, false, muted, volume);
        }
        on_notify(VideoNotify::Ready);

        let frame_interval = Duration::from_secs_f64(1.0 / PLAYBACK_FPS);
        let mut next_frame_due = Instant::now();

        while !stopped.load(Ordering::Acquire) {
            let timeout = if playing {
                Duration::from_millis(10)
            } else {
                Duration::from_millis(40)
            };

            let mut needs_seek_frame = false;
            match cmd_rx.recv_timeout(timeout) {
                Ok(cmd) => {
                    let mut cmds = vec![cmd];
                    while let Ok(more) = cmd_rx.try_recv() {
                        cmds.push(more);
                    }
                    for c in cmds {
                        match c {
                            VideoCommand::Stop => {
                                kill_child(&mut stream_child);
                                return Ok(());
                            }
                            VideoCommand::Play => {
                                if !playing {
                                    playing = true;
                                    kill_child(&mut stream_child);
                                    stream_child =
                                        spawn_stream_decoder(&path, position_secs, out_w, out_h)
                                            .ok();
                                    next_frame_due = Instant::now();
                                }
                            }
                            VideoCommand::Pause => {
                                playing = false;
                                kill_child(&mut stream_child);
                            }
                            VideoCommand::TogglePlay => {
                                playing = !playing;
                                kill_child(&mut stream_child);
                                if playing {
                                    stream_child =
                                        spawn_stream_decoder(&path, position_secs, out_w, out_h)
                                            .ok();
                                    next_frame_due = Instant::now();
                                }
                            }
                            VideoCommand::Seek(secs) => {
                                position_secs = if duration_secs > 0.0 {
                                    secs.clamp(0.0, duration_secs)
                                } else {
                                    secs.max(0.0)
                                };
                                kill_child(&mut stream_child);
                                if playing {
                                    stream_child =
                                        spawn_stream_decoder(&path, position_secs, out_w, out_h)
                                            .ok();
                                    next_frame_due = Instant::now();
                                } else {
                                    needs_seek_frame = true;
                                }
                            }
                            VideoCommand::SetMuted(m) => muted = m,
                            VideoCommand::ToggleMute => muted = !muted,
                            VideoCommand::SetVolume(v) => volume = v.clamp(0.0, 1.0),
                        }
                    }
                    on_notify(VideoNotify::StatusChanged(VideoPlaybackStatus {
                        position_secs,
                        duration_secs,
                        playing,
                        muted,
                        volume,
                        native_width: native_w,
                        native_height: native_h,
                    }));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }

            if needs_seek_frame
                && let Ok(bgra) = decode_single_frame(&path, position_secs, out_w, out_h)
            {
                push_frame(bgra, position_secs, playing, muted, volume);
            }

            if playing && Instant::now() >= next_frame_due {
                let mut eof = false;
                if let Some(child) = stream_child.as_mut()
                    && let Some(stdout) = child.stdout.as_mut()
                {
                    let mut buf = vec![0u8; frame_bytes];
                    if stdout.read_exact(&mut buf).is_ok() {
                        position_secs += 1.0 / PLAYBACK_FPS;
                        if duration_secs > 0.0 && position_secs > duration_secs {
                            position_secs = duration_secs;
                        }
                        push_frame(buf, position_secs, playing, muted, volume);
                        next_frame_due = Instant::now() + frame_interval;
                    } else {
                        eof = true;
                    }
                } else {
                    eof = true;
                }

                if eof {
                    kill_child(&mut stream_child);
                    if options.loop_playback && duration_secs > 0.0 {
                        position_secs = 0.0;
                        stream_child = spawn_stream_decoder(&path, 0.0, out_w, out_h).ok();
                        next_frame_due = Instant::now();
                    } else {
                        playing = false;
                        on_notify(VideoNotify::StatusChanged(VideoPlaybackStatus {
                            position_secs,
                            duration_secs,
                            playing,
                            muted,
                            volume,
                            native_width: native_w,
                            native_height: native_h,
                        }));
                    }
                }
            }
        }

        kill_child(&mut stream_child);
        Ok(())
    }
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
}
