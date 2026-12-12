//! The sound of a playing video: an `ffmpeg` process writing to PulseAudio / PipeWire.

use super::*;

/// Whether `path` has an audio stream.
pub(super) fn probe_has_audio(path: &Path) -> Result<bool, String> {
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
pub(super) fn audio_args(path: &Path, start_secs: f64, volume: f64) -> Vec<std::ffi::OsString> {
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

pub(super) fn spawn_audio(path: &Path, start_secs: f64, volume: f64) -> Result<Sound, String> {
    let child = dies_with_playback_thread(&mut Command::new("ffmpeg"))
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
pub(super) struct Sound {
    pub(super) child: Child,
    /// The first non-empty stderr line, which names the cause of a failure.
    pub(super) first_error: std::thread::JoinHandle<Result<Option<String>, String>>,
}

impl Sound {
    pub(super) fn watch(mut child: Child) -> Result<Self, String> {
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
