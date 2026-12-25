//! The sound of a video, taken out on this PC before a speech engine hears it.
//!
//! Each engine takes other video files (Gemini no mp4, RTZR nothing but mp4) and OpenAI
//! 25 MB at most. As a WAV every engine takes it, a long one can be sent in pieces, and its
//! length (so its price) is known. The picture never leaves the PC.

use crate::run::JobError;
use crate::speech;
use crate::transcribe::Ctx;
use std::path::{Path, PathBuf};

/// A WAV in a folder of its own, removed with it.
pub(crate) struct Sound {
    dir: PathBuf,
    wav: PathBuf,
}

impl Sound {
    pub(crate) fn path(&self) -> &Path {
        &self.wav
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The sound of `path` when it is a video. None: it is not one, or this PC cannot read it
/// (no codec, not Windows); the engine is then given the file itself and says what it takes.
pub(crate) fn of(ctx: &Ctx<'_>, path: &Path) -> Result<Option<Sound>, JobError> {
    let ext = speech::extension(&path.display().to_string());
    if !speech::VIDEO_EXTENSIONS.contains(&ext.as_str()) || !path.is_file() {
        return Ok(None);
    }
    let name = speech::file_label(path);
    (ctx.progress)(format!("{name} · {}", ctx.word("소리 꺼내는 중")));
    let dir = std::env::temp_dir().join(format!(
        "symphony_sound_{}_{}",
        std::process::id(),
        crate::media::unique_stem("v")
    ));
    if std::fs::create_dir_all(&dir).is_err() {
        return Ok(None);
    }
    // Named after the video: the progress and errors show it.
    let stem = path.file_name().unwrap_or_default().to_string_lossy();
    let sound = Sound {
        wav: dir.join(format!("{stem}.wav")),
        dir,
    };
    match take_out(ctx, path, &sound.wav)? {
        Taken::Done if speech::wav_info_file(&sound.wav).is_ok_and(|i| i.data_len > 0) => {
            Ok(Some(sound))
        }
        Taken::Silent => Err(JobError::Other(format!("{name}: 녹음에 소리가 없습니다"))),
        _ => Ok(None),
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
enum Taken {
    Done,
    /// The file has no sound at all.
    Silent,
    /// Not something this PC can read.
    Unread,
}

#[cfg(not(windows))]
fn take_out(_: &Ctx<'_>, _: &Path, _: &Path) -> Result<Taken, JobError> {
    Ok(Taken::Unread)
}

#[cfg(windows)]
fn take_out(ctx: &Ctx<'_>, from: &Path, to: &Path) -> Result<Taken, JobError> {
    use std::time::{Duration, Instant};
    use windows::Media::MediaProperties::{
        AudioEncodingProperties, AudioEncodingQuality, MediaEncodingProfile,
    };
    use windows::Media::Transcoding::MediaTranscoder;
    use windows::Storage::StorageFile;
    use windows::core::HSTRING;

    // Polled, not joined: a cancel or the time limit ends a long video too. 0 is
    // AsyncStatus::Started. None: Windows could not do it.
    macro_rules! wait {
        ($job:expr) => {{
            let Ok(job) = $job else {
                return Ok(Taken::Unread);
            };
            loop {
                match job.Status() {
                    Ok(s) if s.0 == 0 => {}
                    _ => break,
                }
                let stop = if (ctx.stop)() {
                    JobError::Cancelled
                } else if Instant::now() >= ctx.deadline {
                    JobError::Timeout
                } else {
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                };
                let _ = job.Cancel();
                // It lets go of the file a moment later; the folder is then removable.
                for _ in 0..100 {
                    if job.Status().is_ok_and(|s| s.0 != 0) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                return Err(stop);
            }
            match job.GetResults() {
                Ok(v) => v,
                Err(_) => return Ok(Taken::Unread),
            }
        }};
    }
    let Ok(from) = std::path::absolute(from) else {
        return Ok(Taken::Unread);
    };
    if std::fs::File::create(to).is_err() {
        return Ok(Taken::Unread);
    }
    let source = wait!(StorageFile::GetFileFromPathAsync(&HSTRING::from(
        from.as_os_str()
    )));
    let dest = wait!(StorageFile::GetFileFromPathAsync(&HSTRING::from(
        to.as_os_str()
    )));
    let found = wait!(MediaEncodingProfile::CreateFromFileAsync(&source));
    // A video read, with no sound in it. (One whose picture is not read either is left to
    // the engine.)
    if found.Audio().is_err() {
        return Ok(if found.Video().is_ok() {
            Taken::Silent
        } else {
            Taken::Unread
        });
    }
    // Speech engines hear 16 kHz, one channel.
    let made = (|| {
        let profile = MediaEncodingProfile::CreateWav(AudioEncodingQuality::Low)?;
        profile.SetAudio(&AudioEncodingProperties::CreatePcm(16_000, 1, 16)?)?;
        MediaTranscoder::new()?.PrepareFileTranscodeAsync(&source, &dest, &profile)
    })();
    let ready = wait!(made);
    if !ready.CanTranscode().unwrap_or(false) {
        return Ok(Taken::Unread);
    }
    wait!(ready.TranscodeAsync());
    Ok(Taken::Done)
}
