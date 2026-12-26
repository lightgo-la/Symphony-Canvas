//! The scenes of a video as pictures, taken on this PC, for an AI that takes pictures and no
//! video.

use crate::run::JobError;
use std::path::Path;
use std::time::Instant;

/// One picture for so many seconds of a short video, and the fewest there are.
const EVERY: f64 = 3.0;
const LEAST: usize = 4;
/// Their longer side: enough to read a slide by, a few hundred tokens each.
#[cfg(windows)]
const SIDE: u32 = 768;

pub(crate) struct Scene {
    /// Seconds from the start of the video.
    pub at: f64,
    pub media_type: &'static str,
    pub picture: Vec<u8>,
}

// Only Windows has a reader: the others answer `Unread`.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum Scenes {
    Taken(Vec<Scene>),
    /// The part asked for begins after the end; how long the video is.
    Past(u32),
    /// Not a video this PC can read (no codec, not Windows).
    Unread,
}

/// `most` moments at most, spread evenly from `from` to `to`, each in the middle of its share.
pub(crate) fn moments(from: f64, to: f64, most: usize) -> Vec<f64> {
    let long = (to - from).max(0.0);
    let n = ((long / EVERY).ceil() as usize).max(LEAST).min(most.max(1));
    (0..n)
        .map(|i| from + long * (i as f64 + 0.5) / n as f64)
        .collect()
}

#[cfg(not(windows))]
pub(crate) fn of(
    _: &Path,
    _: (Option<u32>, Option<u32>),
    _: usize,
    _: &dyn Fn() -> bool,
    _: Instant,
) -> Result<Scenes, JobError> {
    Ok(Scenes::Unread)
}

/// The scenes of the video at `path` between `part.0` and `part.1` seconds (None: its start,
/// its end).
#[cfg(windows)]
pub(crate) fn of(
    path: &Path,
    part: (Option<u32>, Option<u32>),
    most: usize,
    stop: &dyn Fn() -> bool,
    until: Instant,
) -> Result<Scenes, JobError> {
    asked_again(stop, &AGAIN, |over| once(path, part, most, over, until))
}

/// When all of it is asked once more beside the first try. Windows now and then leaves such
/// a job lying for a minute and more on a busy PC, and does it at once when it is asked
/// again; a long video on a slow disk takes its time as well, so the first goes on.
#[cfg(windows)]
const AGAIN: [std::time::Duration; 2] = [
    std::time::Duration::from_secs(12),
    std::time::Duration::from_secs(35),
];

/// The first answer of `work`, which is asked again beside itself after each of `again`. The
/// others are told that it is over.
#[cfg(windows)]
fn asked_again<T: Send>(
    stop: &dyn Fn() -> bool,
    again: &[std::time::Duration],
    work: impl Fn(&dyn Fn() -> bool) -> T + Sync,
) -> T {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    let over = AtomicBool::new(stop());
    let (tx, rx) = std::sync::mpsc::channel();
    let begun = Instant::now();
    std::thread::scope(|s| {
        let ask = || {
            let (tx, over, work) = (tx.clone(), &over, &work);
            s.spawn(move || tx.send(work(&|| over.load(Relaxed))));
        };
        ask();
        let mut later = again.iter();
        let mut next = later.next();
        loop {
            // A try that is stopped answers so.
            if let Ok(done) = rx.recv_timeout(std::time::Duration::from_millis(25)) {
                over.store(true, Relaxed);
                return done;
            }
            if stop() {
                over.store(true, Relaxed);
            } else if next.is_some_and(|t| begun.elapsed() >= *t) {
                ask();
                next = later.next();
            }
        }
    })
}

/// One try.
#[cfg(windows)]
fn once(
    path: &Path,
    part: (Option<u32>, Option<u32>),
    most: usize,
    stop: &dyn Fn() -> bool,
    until: Instant,
) -> Result<Scenes, JobError> {
    use windows::Foundation::TimeSpan;
    use windows::Media::Editing::{MediaClip, MediaComposition, VideoFramePrecision};
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::DataReader;
    use windows::core::HSTRING;

    macro_rules! wait {
        ($job:expr) => {
            match crate::filmsound::done!(stop, until, $job)? {
                Some(v) => v,
                None => return Ok(Scenes::Unread),
            }
        };
    }
    macro_rules! got {
        ($made:expr) => {
            match $made {
                Ok(v) => v,
                Err(_) => return Ok(Scenes::Unread),
            }
        };
    }
    const TICKS: f64 = 1e7;
    let path = got!(std::path::absolute(path));
    let file = wait!(StorageFile::GetFileFromPathAsync(&HSTRING::from(
        path.as_os_str()
    )));
    let clip = wait!(MediaClip::CreateFromFileAsync(&file));
    let long = got!(clip.OriginalDuration()).Duration as f64 / TICKS;
    let from = f64::from(part.0.unwrap_or(0));
    if from >= long && part.0.is_some() {
        return Ok(Scenes::Past(long as u32));
    }
    let to = part.1.map_or(long, |e| f64::from(e).min(long));
    // The other side follows from the one that is given.
    let about = got!(clip.GetVideoEncodingProperties());
    let (w, h) = (got!(about.Width()).max(1), got!(about.Height()).max(1));
    let height = if w >= h {
        (h * SIDE.min(w)).div_ceil(w)
    } else {
        SIDE.min(h)
    };
    let film = got!(MediaComposition::new());
    got!(got!(film.Clips()).Append(&clip));
    let at = moments(from, to, most);
    let time = |s: &f64| TimeSpan {
        Duration: (s * TICKS) as i64,
    };
    let near = VideoFramePrecision::NearestFrame;
    // All at once is many times faster, but with one moment after the last picture (the sound
    // may go on without one) none comes: then each is asked for by itself.
    let times = windows_collections::IIterable::from(at.iter().map(time).collect::<Vec<_>>());
    let all = film.GetThumbnailsAsync(&times, 0, height as i32, near);
    let mut streams = Vec::new();
    match crate::filmsound::done!(stop, until, all)? {
        Some(all) => streams.extend(at.iter().copied().zip(&all)),
        None => {
            for s in &at {
                let one = film.GetThumbnailAsync(time(s), 0, height as i32, near);
                if let Some(one) = crate::filmsound::done!(stop, until, one)? {
                    streams.push((*s, one));
                }
            }
        }
    }
    let mut scenes = Vec::new();
    for (at, stream) in streams {
        // Some come with their end as the place to read from: nothing would be read there.
        let made = stream.Seek(0).and_then(|()| {
            let reader = DataReader::CreateDataReader(&stream)?;
            Ok((stream.Size()? as u32, reader))
        });
        let Ok((size, reader)) = made else {
            continue;
        };
        if crate::filmsound::done!(stop, until, reader.LoadAsync(size))? != Some(size) {
            continue;
        }
        let mut picture = vec![0; size as usize];
        if reader.ReadBytes(&mut picture).is_err() {
            continue;
        }
        let media_type = match crate::media::sniff_image_ext(&picture) {
            Some("jpg") => "image/jpeg",
            Some("png") => "image/png",
            _ => continue,
        };
        scenes.push(Scene {
            at,
            media_type,
            picture,
        });
    }
    Ok(match scenes.is_empty() {
        true => Scenes::Unread,
        false => Scenes::Taken(scenes),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_moments_are_spread_over_the_part() {
        assert_eq!(moments(0.0, 8.0, 32), [1.0, 3.0, 5.0, 7.0]);
        assert_eq!(moments(10.0, 18.0, 2), [12.0, 16.0]);
        let long = moments(0.0, 3600.0, 32);
        assert_eq!(long.len(), 32);
        assert!(long[31] < 3600.0 && long[31] > 3500.0);
        assert_eq!(moments(0.0, 30.0, 32).len(), 10);
        assert_eq!(moments(5.0, 5.0, 32), [5.0; 4], "a part of no length");
    }

    /// A real video: its scenes are pictures, in order, of the part that was asked for.
    #[cfg(windows)]
    #[test]
    fn scenes_come_out_of_a_real_video() {
        let film = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/testdata/clip.mp4");
        // Each has its own: on a busy PC one try left lying takes most of a minute.
        let later = || Instant::now() + std::time::Duration::from_secs(150);
        let take = |part, most| of(&film, part, most, &|| false, later()).unwrap();
        let Scenes::Taken(all) = take((None, None), 32) else {
            panic!("not read");
        };
        assert_eq!(all.len(), 4);
        assert!(all.windows(2).all(|w| w[0].at < w[1].at));
        for s in &all {
            let made = image::load_from_memory(&s.picture).expect(s.media_type);
            // A small one is not blown up.
            assert_eq!((made.width(), made.height()), (64, 48));
        }
        let Scenes::Taken(end) = take((Some(1), None), 2) else {
            panic!("not read");
        };
        assert_eq!(end.len(), 2);
        assert!(end[0].at > 1.0 && end[1].at < 2.1);
        assert!(matches!(take((Some(9), None), 4), Scenes::Past(2)));
        // An end after the video's own is its end. Two moments of these fall on one picture.
        let Scenes::Taken(end) = take((Some(1), Some(90)), 32) else {
            panic!("not read");
        };
        let at: Vec<f64> = end.iter().map(|s| s.at).collect();
        assert_eq!(at, [1.125, 1.375, 1.625, 1.875]);
        // No video; and nobody waits for it any more.
        let not = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let read = of(&not, (None, None), 4, &|| false, later()).unwrap();
        assert!(matches!(read, Scenes::Unread));
        let stopped = of(&film, (None, None), 4, &|| true, later());
        assert!(matches!(stopped, Err(JobError::Cancelled)));
        // Its time over, it says so, and the same video is read after that.
        let late = of(&film, (None, None), 4, &|| false, Instant::now());
        assert!(matches!(
            late,
            Err(JobError::Timeout) | Ok(Scenes::Taken(_))
        ));
        assert!(matches!(take((None, None), 4), Scenes::Taken(all) if all.len() == 4));
    }

    /// A try left lying is no reason to wait: another is made beside it, and the first
    /// answer ends them all.
    #[cfg(windows)]
    #[test]
    fn a_try_left_lying_gets_another_beside_it() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        use std::time::Duration;
        let soon = [Duration::from_millis(30), Duration::from_millis(60)];
        let (asked, told) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let answers_on = |n: usize| {
            let (asked, told) = (&asked, &told);
            move |over: &dyn Fn() -> bool| {
                let me = asked.fetch_add(1, SeqCst) + 1;
                if me == n {
                    return me;
                }
                loop {
                    if over() {
                        told.fetch_add(1, SeqCst);
                        return 0;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        };
        assert_eq!(asked_again(&|| false, &soon, answers_on(3)), 3);
        assert_eq!((asked.load(SeqCst), told.load(SeqCst)), (3, 2));
        // One that answers in time is asked once.
        asked.store(0, SeqCst);
        assert_eq!(asked_again(&|| false, &AGAIN, answers_on(1)), 1);
        assert_eq!(asked.load(SeqCst), 1);
        // A person's stop ends it, with nothing asked again.
        asked.store(0, SeqCst);
        assert_eq!(asked_again(&|| true, &AGAIN, answers_on(9)), 0);
        assert_eq!(asked.load(SeqCst), 1);
    }
}
