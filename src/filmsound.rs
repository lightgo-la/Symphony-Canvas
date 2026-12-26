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

/// What `heard` finds in a video.
pub(crate) enum Found {
    Sound(Sound),
    /// It has no sound at all.
    Silent,
    /// Not a video, or not one this PC can read (no codec, not Windows).
    Unread,
}

/// The sound of `path` when it is a video. None: it is not one, or this PC cannot read it;
/// the engine is then given the file itself and says what it takes.
pub(crate) fn of(ctx: &Ctx<'_>, path: &Path) -> Result<Option<Sound>, JobError> {
    match heard(ctx, path, (None, None))? {
        Found::Sound(sound) => Ok(Some(sound)),
        Found::Unread => Ok(None),
        Found::Silent => Err(JobError::Other(format!(
            "{}: 녹음에 소리가 없습니다",
            speech::file_label(path)
        ))),
    }
}

/// The sound of a video from `part.0` to `part.1` (seconds; None: its start, its end).
pub(crate) fn heard(
    ctx: &Ctx<'_>,
    path: &Path,
    part: (Option<u32>, Option<u32>),
) -> Result<Found, JobError> {
    let ext = speech::extension(&path.display().to_string());
    if !speech::VIDEO_EXTENSIONS.contains(&ext.as_str()) || !path.is_file() {
        return Ok(Found::Unread);
    }
    let name = speech::file_label(path);
    (ctx.progress)(format!("{name} · {}", ctx.word("소리 꺼내는 중")));
    let dir = std::env::temp_dir().join(format!(
        "symphony_sound_{}_{}",
        std::process::id(),
        crate::media::unique_stem("v")
    ));
    if std::fs::create_dir_all(&dir).is_err() {
        return Ok(Found::Unread);
    }
    // Named after the video: the progress and errors show it.
    let stem = path.file_name().unwrap_or_default().to_string_lossy();
    let sound = Sound {
        wav: dir.join(format!("{stem}.wav")),
        dir,
    };
    match take_out(ctx, path, &sound.wav, part)? {
        Taken::Done if speech::wav_info_file(&sound.wav).is_ok_and(|i| i.data_len > 0) => {
            Ok(Found::Sound(sound))
        }
        Taken::Silent => Ok(Found::Silent),
        _ => Ok(Found::Unread),
    }
}

/// A job of Windows, done: `Ok(None)` when Windows could not do it. Polled, not joined, so
/// that a cancel or the time limit ends a long video too.
#[cfg(windows)]
macro_rules! done {
    ($stop:expr, $until:expr, $job:expr) => {
        (|| {
            use std::time::{Duration, Instant};
            let Ok(job) = $job else {
                return Ok(None);
            };
            // 0 is AsyncStatus::Started.
            while job.Status().is_ok_and(|s| s.0 == 0) {
                let stop = if $stop() {
                    crate::run::JobError::Cancelled
                } else if Instant::now() >= $until {
                    crate::run::JobError::Timeout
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
            Ok(job.GetResults().ok())
        })()
    };
}
#[cfg(windows)]
pub(crate) use done;

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug)]
enum Taken {
    Done,
    /// The file has no sound at all.
    Silent,
    /// Not something this PC can read.
    Unread,
}

#[cfg(not(windows))]
fn take_out(
    _: &Ctx<'_>,
    _: &Path,
    _: &Path,
    _: (Option<u32>, Option<u32>),
) -> Result<Taken, JobError> {
    Ok(Taken::Unread)
}

/// On a busy PC, Windows now and then leaves one of these jobs lying for half a minute and
/// more; asked again, it does it at once (12-26, a few in some thousand under full load).
/// So a step that gets nowhere is given up and all of it asked again. The last try waits as
/// long as the run may take: a slow disk is no reason to fail.
#[cfg(windows)]
const TRIES: usize = 3;
/// How long a step before the last try may get nowhere: what only opens the file, and the
/// sound itself, which shows in the size of what is written.
#[cfg(windows)]
const STALLED: [std::time::Duration; 2] = [
    std::time::Duration::from_secs(8),
    std::time::Duration::from_secs(20),
];

/// When a job is given up that writes the file `of`: `patience` after that last grew.
#[cfg(windows)]
struct Growing<'a> {
    of: &'a Path,
    patience: std::time::Duration,
    last: std::cell::Cell<(u64, std::time::Instant)>,
}

#[cfg(windows)]
impl Growing<'_> {
    fn until(&self) -> std::time::Instant {
        let (size, at) = self.last.get();
        let now = std::fs::metadata(self.of).map_or(0, |m| m.len());
        if now != size {
            self.last.set((now, std::time::Instant::now()));
            return self.last.get().1 + self.patience;
        }
        at + self.patience
    }
}

#[cfg(windows)]
fn take_out(
    ctx: &Ctx<'_>,
    from: &Path,
    to: &Path,
    part: (Option<u32>, Option<u32>),
) -> Result<Taken, JobError> {
    for left in (0..TRIES).rev() {
        match take_out_once(ctx, from, to, part, (left > 0).then_some(STALLED)) {
            Err(JobError::Timeout) if left > 0 && std::time::Instant::now() < ctx.deadline => {}
            done => return done,
        }
    }
    Err(JobError::Timeout)
}

/// One try. With `stalled`, a step that gets nowhere for that long is a `Timeout` too.
#[cfg(windows)]
fn take_out_once(
    ctx: &Ctx<'_>,
    from: &Path,
    to: &Path,
    part: (Option<u32>, Option<u32>),
    stalled: Option<[std::time::Duration; 2]>,
) -> Result<Taken, JobError> {
    use windows::Foundation::TimeSpan;
    use windows::Media::MediaProperties::{
        AudioEncodingProperties, AudioEncodingQuality, MediaEncodingProfile,
    };
    use windows::Media::Transcoding::MediaTranscoder;
    use windows::Storage::StorageFile;
    use windows::core::HSTRING;

    macro_rules! wait {
        ($job:expr) => {{
            let given = stalled.map(|s| std::time::Instant::now() + s[0]);
            let until = given.map_or(ctx.deadline, |t| t.min(ctx.deadline));
            match done!((ctx.stop), until, $job)? {
                Some(v) => v,
                None => return Ok(Taken::Unread),
            }
        }};
    }
    let Ok(from) = std::path::absolute(from) else {
        return Ok(Taken::Unread);
    };
    // A try that was given up may hold the file a while longer.
    let from_now = std::time::Instant::now();
    while let Err(e) = std::fs::File::create(to) {
        // 32: another has it open.
        if e.raw_os_error() != Some(32) {
            return Ok(Taken::Unread);
        }
        let given = stalled.map_or(ctx.deadline, |s| from_now + s[1]);
        if (ctx.stop)() {
            return Err(JobError::Cancelled);
        }
        if std::time::Instant::now() >= given.min(ctx.deadline) {
            return Err(JobError::Timeout);
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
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
        let coder = MediaTranscoder::new()?;
        let at = |seconds: u32| TimeSpan {
            Duration: i64::from(seconds) * 10_000_000,
        };
        if let Some(start) = part.0 {
            coder.SetTrimStartTime(at(start))?;
        }
        if let Some(end) = part.1 {
            coder.SetTrimStopTime(at(end))?;
        }
        coder.PrepareFileTranscodeAsync(&source, &dest, &profile)
    })();
    let ready = wait!(made);
    if !ready.CanTranscode().unwrap_or(false) {
        return Ok(Taken::Unread);
    }
    let grows = stalled.map(|s| Growing {
        of: to,
        patience: s[1],
        last: std::cell::Cell::new((0, std::time::Instant::now())),
    });
    let until = || {
        let given = grows.as_ref().map(Growing::until);
        given.map_or(ctx.deadline, |t| t.min(ctx.deadline))
    };
    Ok(match done!((ctx.stop), until(), ready.TranscodeAsync())? {
        Some(()) => Taken::Done,
        None => Taken::Unread,
    })
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// A step that gets nowhere is given up before the run's own time is over, and what it
    /// left does not stand in the way of the next try.
    #[test]
    fn a_step_that_gets_nowhere_is_given_up_and_asked_again() {
        let film = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/testdata/clip.mp4");
        let dir = std::env::temp_dir().join(crate::media::unique_stem("symphony-stall"));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("a.wav");
        let ctx = Ctx {
            deadline: Instant::now() + Duration::from_secs(120),
            stop: &|| false,
            progress: &|_| {},
            pace: speech::Pace::for_app(),
            diarize: false,
            language: String::new(),
            keywords: Vec::new(),
            secrets: Vec::new(),
            lang: crate::i18n::Lang::Ko,
        };
        // While the file is opened, and while the sound is written.
        let long = Duration::from_secs(60);
        for stalled in [[Duration::ZERO, long], [long, Duration::ZERO]] {
            let mut given_up = 0;
            for _ in 0..4 {
                match take_out_once(&ctx, &film, &wav, (None, None), Some(stalled)) {
                    Err(JobError::Timeout) => given_up += 1,
                    // Done before it was looked at.
                    Ok(Taken::Done) => {}
                    _ => panic!("neither done nor given up"),
                }
            }
            assert!(given_up > 0, "{stalled:?}");
        }
        let taken = take_out(&ctx, &film, &wav, (None, None));
        assert!(matches!(taken, Ok(Taken::Done)), "{taken:?}");
        let info = speech::wav_info_file(&wav).unwrap();
        assert!((info.seconds() - 2.0).abs() < 0.2, "{}", info.seconds());

        // The run's own time over: no other try is made.
        let late = Ctx {
            deadline: Instant::now(),
            ..ctx
        };
        let taken = take_out(&late, &film, &wav, (None, None));
        assert!(matches!(taken, Err(JobError::Timeout) | Ok(Taken::Done)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A long sound is written for minutes: it is only given up once nothing more comes.
    #[test]
    fn a_file_that_grows_is_waited_for() {
        let file = std::env::temp_dir().join(crate::media::unique_stem("symphony-grows"));
        let grows = Growing {
            of: &file,
            patience: Duration::from_millis(80),
            last: std::cell::Cell::new((0, Instant::now())),
        };
        for n in 1..=5 {
            std::fs::write(&file, vec![0; n * 10]).unwrap();
            assert!(grows.until() > Instant::now(), "{n}");
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(90));
        assert!(grows.until() <= Instant::now());
        let _ = std::fs::remove_file(&file);
    }
}
