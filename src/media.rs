//! Speech audio without an API key, and the files of made pictures and sounds (pictures are
//! made in `picture`, Gemini's voices in `voice`).
//!
//! - Audio: the speech voices installed in Windows or macOS (text → WAV); nothing leaves
//!   the PC

use crate::run::JobError;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// Kind of media to create.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Audio,
}

impl MediaKind {
    pub fn ext(&self) -> &'static str {
        match self {
            MediaKind::Image => "png",
            MediaKind::Audio => "wav",
        }
    }
}

/// Minimal URL encoding (keeps alphanumerics and -_.~; everything else becomes %XX).
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~' {
            out.push(b as char);
        } else if b == b' ' {
            out.push_str("%20");
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A Korean voice if any Hangul syllable (U+AC00-U+D7A3) is present, an English one otherwise.
pub fn detect_lang(text: &str) -> &'static str {
    if text.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c)) {
        "ko"
    } else {
        "en"
    }
}

/// Image-generation URL. `private=true` keeps the prompt (which carries the node's inputs)
/// out of the service's public feed. The picture comes as the service makes it: its mark, if
/// it puts one, is not asked away.
pub fn image_url(base: &str, prompt: &str, seed: u32, width: u32, height: u32) -> String {
    format!(
        "{base}/prompt/{}?width={width}&height={height}&private=true&seed={seed}",
        url_encode(prompt)
    )
}

/// Which installed voice reads `lang`, by the voices' language tags ("ko-KR"). `None` is the
/// system's default voice. Only a Korean voice can read Hangul (others skip it without a
/// word), so Korean text without one is an error.
#[cfg(any(windows, target_os = "macos", test))]
fn pick_voice(langs: &[String], lang: &str) -> Result<Option<usize>, String> {
    if langs.is_empty() {
        return Err(if cfg!(target_os = "macos") {
            "설치된 macOS 음성이 없습니다. 시스템 설정 > 손쉬운 사용의 음성 항목에서 추가하세요"
        } else {
            "설치된 Windows 음성이 없습니다. Windows 설정 > 시간 및 언어 > 음성에서 추가하세요"
        }
        .to_string());
    }
    let hit = langs.iter().position(|tag| {
        tag.split('-')
            .next()
            .is_some_and(|l| l.eq_ignore_ascii_case(lang))
    });
    if hit.is_none() && lang == "ko" {
        return Err(if cfg!(target_os = "macos") {
            "한국어 macOS 음성이 없습니다. 시스템 설정 > 손쉬운 사용의 음성 항목에서 추가하세요"
        } else {
            "한국어 Windows 음성이 없습니다. Windows 설정 > 시간 및 언어 > 음성에서 추가하세요"
        }
        .to_string());
    }
    Ok(hit)
}

/// Most characters one audio node reads aloud: about half an hour of speech, a WAV of
/// some 100 MB. A model's or a web page's long text made a sound file of gigabytes,
/// held in memory whole.
pub(crate) const MAX_SPEECH_CHARS: usize = 20_000;

/// Why `text` is too long to read aloud, when it is.
pub(crate) fn too_long_to_speak(text: &str) -> Option<String> {
    let n = text.chars().count();
    (n > MAX_SPEECH_CHARS).then(|| {
        format!(
            "글이 너무 깁니다: {n}자. 소리로 읽는 글은 {MAX_SPEECH_CHARS}자까지입니다. 글을 나눠 주세요"
        )
    })
}

/// Reads `text` out with a voice installed in Windows. The answer is a WAV file's bytes.
#[cfg(windows)]
pub(crate) fn speak(
    text: &str,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, JobError> {
    use std::sync::atomic::Ordering;
    use windows::Media::SpeechSynthesis::SpeechSynthesizer;
    use windows::Storage::Streams::{Buffer, DataReader, InputStreamOptions};

    let failed = |e: windows::core::Error| JobError::Other(format!("음성 합성 실패: {e}"));
    let started = std::time::Instant::now();
    if cancel.load(Ordering::Relaxed) {
        return Err(JobError::Cancelled);
    }
    if let Some(why) = too_long_to_speak(text) {
        return Err(JobError::Other(why));
    }
    let voices: Vec<_> = SpeechSynthesizer::AllVoices()
        .map_err(failed)?
        .into_iter()
        .collect();
    let langs: Vec<String> = voices
        .iter()
        .map(|v| v.Language().map(|l| l.to_string()).unwrap_or_default())
        .collect();
    let voice = pick_voice(&langs, detect_lang(text)).map_err(JobError::Other)?;
    let synth = SpeechSynthesizer::new().map_err(failed)?;
    if let Some(i) = voice {
        synth.SetVoice(&voices[i]).map_err(failed)?;
    }
    let job = synth
        .SynthesizeTextToStreamAsync(&text.into())
        .map_err(failed)?;
    // 0 is AsyncStatus::Started. Polled, not joined, so a cancel ends a long text too.
    while job.Status().map_err(failed)?.0 == 0 {
        let stop = if cancel.load(Ordering::Relaxed) {
            JobError::Cancelled
        } else if started.elapsed() >= timeout {
            JobError::Timeout
        } else {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        };
        let _ = job.Cancel();
        return Err(stop);
    }
    let stream = job.GetResults().map_err(failed)?;
    let size = u32::try_from(stream.Size().map_err(failed)?)
        .map_err(|_| JobError::Other("음성이 너무 깁니다. 글을 나눠 주세요".to_string()))?;
    // Read through one small buffer into the answer: a buffer of the whole size and a
    // copy of it held the sound three times over (with the stream).
    const CHUNK: u32 = 1 << 20;
    let buffer = Buffer::Create(CHUNK).map_err(failed)?;
    let mut wav = Vec::with_capacity(size as usize);
    while wav.len() < size as usize {
        if cancel.load(Ordering::Relaxed) {
            return Err(JobError::Cancelled);
        }
        let read = stream
            .ReadAsync(&buffer, CHUNK, InputStreamOptions::None)
            .and_then(|r| r.join())
            .map_err(failed)?;
        let n = read.Length().map_err(failed)? as usize;
        if n == 0 {
            break;
        }
        let at = wav.len();
        wav.resize(at + n, 0);
        DataReader::FromBuffer(&read)
            .and_then(|r| r.ReadBytes(&mut wav[at..]))
            .map_err(failed)?;
    }
    drop(stream);
    if wav.is_empty() {
        return Err(JobError::Other("빈 응답".to_string()));
    }
    Ok(wav)
}

/// The voices `say -v ?` lists, as (name, language tag). A name can hold spaces and
/// parentheses: `Eddy (Korean (South Korea)) ko_KR    # 안녕하세요.`
#[cfg(any(target_os = "macos", test))]
fn say_voices(list: &str) -> Vec<(String, String)> {
    let mut voices: Vec<(String, String)> = list
        .lines()
        .filter_map(|line| {
            let (name, tag) = line
                .split_once('#')
                .map_or(line, |(voice, _sample)| voice)
                .trim()
                .rsplit_once(char::is_whitespace)?;
            Some((name.trim().to_string(), tag.replace('_', "-")))
        })
        .collect();
    // The first English one by name is a novelty voice (Albert): the plain ones go first.
    voices.sort_by_key(|(name, _)| !matches!(name.as_str(), "Samantha" | "Yuna"));
    voices
}

/// Reads `text` out with a voice installed in macOS. The answer is a WAV file's bytes.
#[cfg(target_os = "macos")]
pub(crate) fn speak(
    text: &str,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, JobError> {
    use std::process::{Command, Stdio};

    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(JobError::Cancelled);
    }
    // Before the voices: a Mac without a Korean voice was told that, not that the text
    // is too long.
    if let Some(why) = too_long_to_speak(text) {
        return Err(JobError::Other(why));
    }
    // An app started from the Finder has no LANG, and `say` reads files by it.
    let say = || {
        let mut cmd = Command::new("/usr/bin/say");
        cmd.env("LC_ALL", "en_US.UTF-8").stdin(Stdio::null());
        cmd
    };
    let list = say()
        .args(["-v", "?"])
        .output()
        .map_err(|e| JobError::Other(format!("음성 합성 실패: {e}")))?;
    let voices = say_voices(&String::from_utf8_lossy(&list.stdout));
    let langs: Vec<String> = voices.iter().map(|(_, tag)| tag.clone()).collect();
    let voice = pick_voice(&langs, detect_lang(text)).map_err(JobError::Other)?;
    speak_to_file(text, timeout, cancel, |input, output| {
        let mut cmd = say();
        if let Some(i) = voice {
            cmd.arg("-v").arg(&voices[i].0);
        }
        cmd.arg("-f")
            .arg(input)
            .arg("-o")
            .arg(output)
            .args(["--file-format=WAVE", "--data-format=LEI16@22050"]);
        cmd
    })
}

/// Reads `text` out with eSpeak NG, which has both languages in one package. The answer is a
/// WAV file's bytes.
#[cfg(target_os = "linux")]
pub(crate) fn speak(
    text: &str,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, JobError> {
    let voice = if detect_lang(text) == "ko" {
        "ko"
    } else {
        "en-us"
    };
    speak_to_file(text, timeout, cancel, |input, output| {
        let mut cmd = std::process::Command::new("espeak-ng");
        // -b 1: the text is UTF-8, whatever the locale says.
        cmd.args(["-b", "1", "-v", voice, "-f"])
            .arg(input)
            .arg("-w")
            .arg(output);
        cmd
    })
}

/// The command that installs `package` on the Linux that `os_release` (/etc/os-release)
/// describes: the package manager differs (a hint naming apt was wrong everywhere else).
#[cfg_attr(not(any(test, target_os = "linux")), allow(dead_code))]
fn install_command(os_release: &str, package: &str) -> String {
    let field = |name: &str| {
        os_release
            .lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix('='))
            .map(|v| v.trim().trim_matches(['"', '\'']).to_ascii_lowercase())
            .unwrap_or_default()
    };
    let (id, like) = (field("ID"), field("ID_LIKE"));
    let is = |names: &[&str]| {
        std::iter::once(id.as_str())
            .chain(like.split_whitespace())
            .any(|w| names.contains(&w))
    };
    if is(&["alpine"]) {
        format!("sudo apk add {package}")
    } else if is(&["arch"]) {
        format!("sudo pacman -S {package}")
    } else if is(&["fedora", "rhel", "centos"]) {
        format!("sudo dnf install {package}")
    } else if is(&["suse", "opensuse"]) {
        format!("sudo zypper install {package}")
    } else {
        format!("sudo apt install {package}")
    }
}

/// Runs the speech program `command` makes for a text file and a WAV file, and reads that.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn speak_to_file(
    text: &str,
    timeout: Duration,
    cancel: &AtomicBool,
    command: impl FnOnce(&std::path::Path, &std::path::Path) -> std::process::Command,
) -> Result<Vec<u8>, JobError> {
    use std::process::Stdio;
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);

    /// Removes the folder however the run ends.
    struct Folder(std::path::PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let failed = |e: std::io::Error| JobError::Other(format!("음성 합성 실패: {e}"));
    let started = std::time::Instant::now();
    if cancel.load(Ordering::Relaxed) {
        return Err(JobError::Cancelled);
    }
    if let Some(why) = too_long_to_speak(text) {
        return Err(JobError::Other(why));
    }
    let dir = Folder(std::env::temp_dir().join(format!(
        "pc_say_{}_{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )));
    std::fs::create_dir_all(&dir.0).map_err(failed)?;
    let (input, output) = (dir.0.join("text.txt"), dir.0.join("speech.wav"));
    std::fs::write(&input, text).map_err(failed)?;
    let mut cmd = command(&input, &output);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let (mut child, _tree) = crate::proctree::spawn_in_tree(&mut cmd, 0).map_err(|e| {
        if cfg!(target_os = "linux") && e.kind() == std::io::ErrorKind::NotFound {
            let os = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
            let cmd = install_command(&os, "espeak-ng");
            JobError::Other(format!(
                "음성 합성에는 espeak-ng가 필요합니다. 터미널에서 '{cmd}'로 설치하세요"
            ))
        } else {
            failed(e)
        }
    })?;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(failed)? {
            break status;
        }
        let stop = if cancel.load(Ordering::Relaxed) {
            JobError::Cancelled
        } else if started.elapsed() >= timeout {
            JobError::Timeout
        } else {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        };
        let _ = child.kill();
        let _ = child.wait();
        return Err(stop);
    };
    if !status.success() {
        return Err(failed(std::io::Error::other(status.to_string())));
    }
    let wav = std::fs::read(&output).map_err(failed)?;
    if wav.is_empty() {
        return Err(JobError::Other("빈 응답".to_string()));
    }
    Ok(wav)
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub(crate) fn speak(
    text: &str,
    _timeout: Duration,
    _cancel: &AtomicBool,
) -> Result<Vec<u8>, JobError> {
    let _ = too_long_to_speak(text);
    Err(JobError::Other(
        "오디오 노드는 Windows, macOS, Linux에서만 쓸 수 있습니다".to_string(),
    ))
}

/// Detects the extension from image magic bytes (PNG/JPEG/WebP).
pub fn sniff_image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && bytes[0..8] == [137, 80, 78, 71, 13, 10, 26, 10] {
        Some("png")
    } else if bytes.len() >= 3 && bytes[0..3] == [255, 216, 255] {
        Some("jpg")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// Where made pictures and sounds are kept: next to the save file. They were in %TEMP%
/// alone, which Windows clears, the ones paid for too (12-23, s6).
pub(crate) fn media_dir() -> std::path::PathBuf {
    crate::store::store_path()
        .and_then(|p| Some(p.parent()?.join("media")))
        .unwrap_or_else(passing_dir)
}

/// The temp folder: speech by this PC's own voices, which costs nothing to make again (a
/// long text's is 100 MB), and everything earlier versions made.
pub(crate) fn passing_dir() -> std::path::PathBuf {
    std::env::temp_dir().join("prompt_canvas_media")
}

/// What the name of a sound made by this PC's own voices starts with.
pub(crate) const FREE_VOICE: &str = "voice_";
/// The most those sounds take together.
const FREE_VOICE_MAX: u64 = 2 << 30;

/// Lets the oldest sounds of this PC's own voices go, past `FREE_VOICE_MAX`: a long text's is
/// 100 MB, and nothing took them away. Only files of that name: what earlier versions left
/// in the folder may have been paid for. The canvas's own (`in_use`) and new ones stay.
pub(crate) fn prune_free_speech(in_use: &std::collections::HashSet<std::path::PathBuf>) {
    prune_free_in(&passing_dir(), in_use, FREE_VOICE_MAX, 24 * 3600);
}

/// Takes away the videos and the sounds of videos that the app left in the temp folder when
/// it was ended in the middle of a job: up to 500 MB each, and nothing did (12-27, D3).
/// Another copy of the app may be at work with one: only those half a day old.
#[cfg(not(test))]
pub(crate) fn prune_left_videos() {
    prune_left_in(&passing_dir(), &std::env::temp_dir(), 12 * 3600);
}

fn prune_left_in(films: &std::path::Path, sounds: &std::path::Path, young_secs: u64) {
    // `<start><process>_…`, as the app names them.
    let left = |e: &std::fs::DirEntry, start: &str| {
        let name = e.file_name();
        let name = name.to_string_lossy();
        let ours = name.strip_prefix(start).and_then(|n| n.split_once('_'));
        let age = e
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok()?.elapsed().ok());
        ours.is_some_and(|(id, _)| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
            && age.is_some_and(|a| a.as_secs() >= young_secs)
    };
    let all = |dir: &std::path::Path| std::fs::read_dir(dir).into_iter().flatten().flatten();
    for e in all(films).filter(|e| left(e, "watch_")) {
        if e.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    for e in all(sounds).filter(|e| left(e, "symphony_sound_")) {
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            for wav in all(&e.path()).filter(|f| f.path().extension().is_some_and(|x| x == "wav")) {
                let _ = std::fs::remove_file(wav.path());
            }
            // Only an empty one goes: what else is in it is not the app's.
            let _ = std::fs::remove_dir(e.path());
        }
    }
}

fn prune_free_in(
    dir: &std::path::Path,
    in_use: &std::collections::HashSet<std::path::PathBuf>,
    most: u64,
    young_secs: u64,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, u64, std::path::PathBuf)> = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.starts_with(FREE_VOICE) && name.ends_with(".wav")
        })
        .filter_map(|e| {
            let m = e.metadata().ok().filter(|m| m.is_file())?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    let mut held = 0u64;
    for (at, len, path) in files {
        held = held.saturating_add(len);
        let young = at.elapsed().is_ok_and(|age| age.as_secs() < young_secs);
        if held > most && !young && !in_use.contains(&path) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Whether a path is a plain file this app generated (inside a media folder, no `..`).
/// Imported files can name any path, and playing one goes through the OS shell.
pub fn is_own_media(path: &str) -> bool {
    let p = std::path::Path::new(path);
    (p.starts_with(media_dir()) || p.starts_with(passing_dir()))
        && !p
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
}

/// The path of the app's own picture or sound of this name.
pub(crate) fn own_media_named(name: &str) -> std::path::PathBuf {
    let passing = passing_dir().join(name);
    if passing.is_file() {
        passing
    } else {
        media_dir().join(name)
    }
}

/// Pictures and sounds of `nodes` that earlier versions left in the temp folder get a place
/// in the media folder, and the nodes name that one. A link where the disk allows; the old
/// file stays, for other documents that name it. A document that still names an old file
/// since cleared away gets the one kept here. Speech by this PC's own voices is left there:
/// it costs nothing to make again, and each start brought 100 MB files along (12-24, B5).
/// Whether any path changed, to be saved.
pub(crate) fn keep_old_media(nodes: &mut [crate::node::PromptNode]) -> bool {
    let (old, new) = (passing_dir(), media_dir());
    let mut changed = false;
    if old == new {
        return changed;
    }
    for n in nodes {
        let free = n.mode == crate::node::NodeMode::Audio && n.tts_engine.is_default();
        let sound = (!free).then_some(&mut n.audio_path);
        for path in [Some(&mut n.image_path), sound].into_iter().flatten() {
            let Some(from) = path.as_deref().map(std::path::PathBuf::from) else {
                continue;
            };
            let Some(name) = from.file_name().filter(|_| from.parent() == Some(&old)) else {
                continue;
            };
            let to = new.join(name);
            let here = |p: &std::path::Path| p.metadata().map(|m| m.len()).ok();
            let gone = here(&from).is_none();
            if (gone && here(&to).is_none()) || std::fs::create_dir_all(&new).is_err() {
                continue;
            }
            // A name taken by another file is left alone.
            if here(&to).is_none()
                && std::fs::hard_link(&from, &to).is_err()
                && std::fs::copy(&from, &to).is_err()
            {
                let _ = std::fs::remove_file(&to);
            }
            if !gone && here(&to) != here(&from) {
                continue;
            }
            let (was, now) = (from.display().to_string(), to.display().to_string());
            for text in [Some(&mut n.output), n.prev_output.as_mut()]
                .into_iter()
                .flatten()
            {
                if text.contains(&was) {
                    *text = text.replace(&was, &now);
                }
            }
            *path = Some(now);
            changed = true;
        }
    }
    changed
}

/// UNC/network paths (`\\host\share`, `//host/share`). Reading one makes Windows
/// authenticate to that host, so imported documents must not point at them.
///
/// Windows reads either slash, mixed too, and `\??\` as the start of a device path.
pub fn is_network_path(path: &str) -> bool {
    let p = path.replace('/', "\\");
    p.starts_with("\\\\") || p.starts_with("\\??\\")
}

/// The last part of a path.
pub fn file_name(path: &str) -> Option<String> {
    let name = std::path::Path::new(path).file_name()?;
    Some(name.to_string_lossy().into_owned())
}

/// A file name stem no other media file of this app takes: `prefix`, the time in
/// milliseconds and a running number. Named by the second, two sub-canvas nodes that made
/// a picture in the same second wrote one file, the first one's picture lost.
pub fn unique_stem(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    format!("{prefix}_{ms}_{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// Saves media bytes as a new file: a name already there gets a number (`-2`, `-3`…),
/// never written over.
pub fn save_media(stem: &str, ext: &str, bytes: &[u8]) -> Result<std::path::PathBuf, String> {
    save_media_in(&media_dir(), stem, ext, bytes)
}

/// `save_media` in one of the media folders.
pub(crate) fn save_media_in(
    dir: &std::path::Path,
    stem: &str,
    ext: &str,
    bytes: &[u8],
) -> Result<std::path::PathBuf, String> {
    use std::io::Write as _;
    std::fs::create_dir_all(dir).map_err(|e| format!("폴더 만들기 실패: {e}"))?;
    for n in 1..=1000 {
        let name = if n == 1 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem}-{n}.{ext}")
        };
        let path = dir.join(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                let written = file.write_all(bytes);
                drop(file);
                return match written {
                    Ok(()) => Ok(path),
                    Err(e) => {
                        // Half a picture is no picture.
                        let _ = std::fs::remove_file(&path);
                        Err(format!("파일 쓰기 실패: {e}"))
                    }
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("파일 쓰기 실패: {e}")),
        }
    }
    Err("파일 쓰기 실패: 같은 이름의 파일이 너무 많습니다".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d03_what_a_killed_app_left_of_videos_goes() {
        let dir = crate::store::TestDir::new("sc_d03_left");
        let at = |name: &str| dir.path().join(name);
        let sound = |name: &str| {
            std::fs::create_dir_all(at(name)).unwrap();
            std::fs::write(at(name).join("a.mp4.wav"), b"w").unwrap();
        };
        for name in ["watch_4242_1.mp4", "watch_mine.mp4", "voice_1.wav", "a.png"] {
            std::fs::write(at(name), b"v").unwrap();
        }
        sound("symphony_sound_4242_v1");
        sound("symphony_sound_mine");
        sound("symphony_sound_4242_v2");
        std::fs::write(at("symphony_sound_4242_v2").join("note.txt"), b"t").unwrap();
        // At work yet, as far as anyone can tell.
        prune_left_in(dir.path(), dir.path(), 3600);
        assert!(at("watch_4242_1.mp4").exists() && at("symphony_sound_4242_v1").exists());
        prune_left_in(dir.path(), dir.path(), 0);
        assert!(!at("watch_4242_1.mp4").exists() && !at("symphony_sound_4242_v1").exists());
        for name in [
            "watch_mine.mp4",
            "voice_1.wav",
            "a.png",
            "symphony_sound_mine",
        ] {
            assert!(at(name).exists(), "{name}");
        }
        assert!(at("symphony_sound_4242_v2").join("note.txt").exists());
    }

    /// The /etc/os-release of each Linux the packages are for, cut to the lines read.
    #[test]
    fn the_install_hint_names_the_package_manager_of_this_linux() {
        for (os, want) in [
            (
                "NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian",
                "sudo apt install espeak-ng",
            ),
            ("ID=debian", "sudo apt install espeak-ng"),
            (
                "NAME=\"Rocky Linux\"\nID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"",
                "sudo dnf install espeak-ng",
            ),
            (
                "ID=\"almalinux\"\nID_LIKE=\"rhel centos fedora\"",
                "sudo dnf install espeak-ng",
            ),
            (
                "ID=\"rhel\"\nID_LIKE=\"fedora\"",
                "sudo dnf install espeak-ng",
            ),
            ("ID=fedora", "sudo dnf install espeak-ng"),
            ("NAME=\"Alpine Linux\"\nID=alpine", "sudo apk add espeak-ng"),
            ("NAME=\"Arch Linux\"\nID=arch", "sudo pacman -S espeak-ng"),
            ("ID=manjaro\nID_LIKE=arch", "sudo pacman -S espeak-ng"),
            (
                "ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"",
                "sudo zypper install espeak-ng",
            ),
            // ID_LIKE alone must not be read as ID, nor the other way round.
            ("ID_LIKE=arch\nID=endeavouros", "sudo pacman -S espeak-ng"),
            ("", "sudo apt install espeak-ng"),
        ] {
            assert_eq!(install_command(os, "espeak-ng"), want, "{os}");
        }
        // The hint reads as English with the command as it is.
        assert_eq!(
            crate::i18n::translated(
                crate::i18n::Lang::En,
                "음성 합성에는 espeak-ng가 필요합니다. 터미널에서 'sudo pacman -S espeak-ng'로 설치하세요"
            ),
            "Speech needs espeak-ng. Install it in a terminal: 'sudo pacman -S espeak-ng'"
        );
    }

    #[test]
    fn encode_keeps_safe_chars() {
        assert_eq!(url_encode("abc-_.~"), "abc-_.~");
        assert_eq!(url_encode("a b"), "a%20b");
        assert!(url_encode("가").starts_with('%'));
    }

    #[test]
    fn lang_detects_korean() {
        assert_eq!(detect_lang("안녕 world"), "ko");
        assert_eq!(detect_lang("hello"), "en");
        assert_eq!(detect_lang("123"), "en");
    }

    #[test]
    fn the_voice_matches_the_text_language() {
        let tags = |t: &[&str]| t.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let both = tags(&["en-US", "ko-KR"]);
        assert_eq!(pick_voice(&both, "ko"), Ok(Some(1)));
        assert_eq!(pick_voice(&both, "en"), Ok(Some(0)));
        // English falls back to the default voice; Hangul has no voice to fall back to.
        assert_eq!(pick_voice(&tags(&["ko-KR"]), "en"), Ok(None));
        assert!(pick_voice(&tags(&["en-US"]), "ko").is_err());
        // "kok" (Konkani) is not Korean.
        assert!(pick_voice(&tags(&["kok-IN"]), "ko").is_err());
        assert!(pick_voice(&[], "en").is_err());
    }

    #[test]
    fn the_voices_say_lists_are_read() {
        let list = "Albert              en_US    # Hello! My name is Albert.\n\
                    Eddy (Korean (South Korea)) ko_KR    # 안녕하세요. #1\n\
                    Samantha            en_US    # Hello! My name is Samantha.\n\
                    Yuna                ko_KR    # 안녕하세요. 제 이름은 유나입니다.\n";
        let voices = say_voices(list);
        let names: Vec<&str> = voices.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            ["Samantha", "Yuna", "Albert", "Eddy (Korean (South Korea))"]
        );
        let tags: Vec<String> = voices.iter().map(|(_, t)| t.clone()).collect();
        assert_eq!(tags, ["en-US", "ko-KR", "en-US", "ko-KR"]);
        assert_eq!(pick_voice(&tags, "en"), Ok(Some(0)));
        assert_eq!(pick_voice(&tags, "ko"), Ok(Some(1)));
        assert!(say_voices("").is_empty());
    }

    /// Real speech with the voices of this PC (no network).
    /// cargo test -- --ignored live_speech
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    #[test]
    #[ignore]
    fn live_speech() {
        let go = AtomicBool::new(false);
        let wait = Duration::from_secs(60);
        for text in ["hello world", "안녕하세요. 오늘 회의를 시작하겠습니다."] {
            let wav = speak(text, wait, &go).unwrap_or_else(|e| panic!("{text}: {e:?}"));
            assert_eq!((&wav[..4], &wav[8..12]), (&b"RIFF"[..], &b"WAVE"[..]));
            // Real sound, not a header with silence.
            assert!(wav.len() > 10_000, "{}", wav.len());
            assert!(wav[44..].iter().any(|b| *b != 0));
            println!("{text}: {} bytes", wav.len());
        }
        // A long text (within the cap) stops at its time limit.
        let long = "긴 글을 소리 내어 읽습니다. ".repeat(1_000);
        let got = speak(&long, Duration::from_millis(1), &go);
        assert!(
            matches!(got, Err(JobError::Timeout)),
            "{:?}",
            got.map(|w| w.len())
        );
    }

    /// Repro 2026-12-12: media named by the second overwrote each other (two sub-canvas
    /// pictures in one second), and a file there was written over.
    #[test]
    fn repro_1212_media_files_never_overwrite_each_other() {
        let a = unique_stem("sub_7");
        let b = unique_stem("sub_7");
        assert_ne!(a, b, "the same node in the same millisecond");
        let stem = format!("test_{}_{a}", std::process::id());
        let first = save_media(&stem, "png", b"one").unwrap();
        let second = save_media(&stem, "png", b"two").unwrap();
        assert_ne!(first, second);
        assert_eq!(std::fs::read(&first).unwrap(), b"one", "not written over");
        assert_eq!(std::fs::read(&second).unwrap(), b"two");
        assert!(is_own_media(&second.display().to_string()));
        let _ = std::fs::remove_file(first);
        let _ = std::fs::remove_file(second);
    }

    /// Speech by this PC's own voices is let go once there is too much of it, the oldest
    /// first; what the canvas uses, new files and others' names stay.
    #[test]
    fn free_speech_is_kept_within_a_size() {
        let dir = std::env::temp_dir().join(format!("symphony-free-{}", unique_stem("t")));
        std::fs::create_dir_all(&dir).unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(10 * 24 * 3600);
        let make = |name: &str, age: u64| {
            let path = dir.join(name);
            std::fs::write(&path, [0u8; 100]).unwrap();
            let f = std::fs::File::options().write(true).open(&path).unwrap();
            f.set_modified(old - Duration::from_secs(age)).unwrap();
            path
        };
        let used = make("voice_used.wav", 900);
        let oldest = make("voice_a.wav", 500);
        let newer = make("voice_b.wav", 10);
        let paid = make("node_3.wav", 1000);
        let picture = make("voice_c.png", 1000);
        prune_free_in(&dir, &[used.clone()].into(), 100, 3600);
        assert!(!oldest.exists());
        for p in [&used, &newer, &paid, &picture] {
            assert!(p.exists(), "{}", p.display());
        }
        // Made within the hour: a job may still be at it.
        prune_free_in(&dir, &Default::default(), 0, 365 * 24 * 3600);
        assert!(newer.exists() && used.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 12-23, s6: what is made goes where nothing clears it, and what earlier versions left
    /// in %TEMP% is kept there too when a document that names it is opened.
    #[test]
    fn made_media_is_not_left_to_the_temp_folder() {
        let kept = save_media(&unique_stem("keep"), "png", b"paid").unwrap();
        assert!(!kept.starts_with(passing_dir()), "{}", kept.display());
        let _ = std::fs::remove_file(kept);
        let old = save_media_in(&passing_dir(), &unique_stem("old"), "png", b"earlier").unwrap();
        let was = old.display().to_string();
        let mut n = crate::node::PromptNode::new(1, "a".into(), "p".into(), true, [0.0, 0.0]);
        n.image_path = Some(was.clone());
        n.output = format!("[이미지 저장됨] {was}");
        let mut other = n.clone();
        other.image_path = Some("C:/mine/a.png".into());
        let as_written = n.clone();
        let mut nodes = [n, other];
        assert!(keep_old_media(&mut nodes), "to be saved");
        assert!(!keep_old_media(&mut nodes), "once");
        std::fs::remove_file(&old).unwrap();
        // A document that was not saved since still names the file now cleared away.
        let mut again = [as_written];
        assert!(keep_old_media(&mut again));
        assert_eq!(again[0].image_path, nodes[0].image_path);
        assert_eq!(again[0].output, nodes[0].output);
        let now = nodes[0].image_path.clone().unwrap();
        assert_eq!(std::fs::read(&now).unwrap(), b"earlier");
        assert_eq!(nodes[0].output, format!("[이미지 저장됨] {now}"));
        assert!(is_own_media(&now) && is_own_media(&was));
        assert_eq!(nodes[1].image_path.as_deref(), Some("C:/mine/a.png"));
        let _ = std::fs::remove_file(now);
        // 12-24, B5: speech that cost nothing stays where it was; paid speech is kept.
        let wav = save_media_in(&passing_dir(), &unique_stem("said"), "wav", b"free").unwrap();
        let mut n = crate::node::PromptNode::new(3, "c".into(), "p".into(), true, [0.0, 0.0]);
        n.mode = crate::node::NodeMode::Audio;
        n.audio_path = Some(wav.display().to_string());
        let mut nodes = [n];
        assert!(!keep_old_media(&mut nodes), "made again for nothing");
        nodes[0].tts_engine = crate::speech::TtsEngine::Gemini;
        assert!(keep_old_media(&mut nodes));
        let paid = nodes[0].audio_path.clone().unwrap();
        assert!(
            std::path::Path::new(&paid).starts_with(media_dir()),
            "{paid}"
        );
        let _ = std::fs::remove_file(paid);
        let _ = std::fs::remove_file(wav);
    }

    /// Repro 2026-12-12: any length of text was read aloud, its WAV (gigabytes for a
    /// long web page) held in memory whole. Past the cap it says so, before any voice.
    #[test]
    fn repro_1212_a_text_too_long_to_speak_is_refused() {
        let go = AtomicBool::new(false);
        let long = "가".repeat(MAX_SPEECH_CHARS + 1);
        match speak(&long, Duration::from_secs(5), &go) {
            Err(JobError::Other(e)) => assert!(
                e.contains("글이 너무 깁니다") && e.contains(&MAX_SPEECH_CHARS.to_string()),
                "{e}"
            ),
            other => panic!("{:?}", other.map(|w| w.len())),
        }
        assert!(too_long_to_speak(&"a".repeat(MAX_SPEECH_CHARS)).is_none());
        assert_eq!(
            crate::i18n::translated(crate::i18n::Lang::En, &too_long_to_speak(&long).unwrap()),
            format!(
                "The text is too long: {} characters. Up to {MAX_SPEECH_CHARS} characters are read aloud. Split the text",
                MAX_SPEECH_CHARS + 1
            )
        );
    }

    #[test]
    fn sniff_tells_png_from_jpeg() {
        assert_eq!(
            sniff_image_ext(&[137, 80, 78, 71, 13, 10, 26, 10, 0]),
            Some("png")
        );
        assert_eq!(sniff_image_ext(&[255, 216, 255, 224]), Some("jpg"));
        assert_eq!(sniff_image_ext(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
        assert_eq!(sniff_image_ext(b"RIFF\0\0\0\0WAVEfmt "), None);
        assert_eq!(sniff_image_ext(&[0, 1, 2]), None);
        assert_eq!(sniff_image_ext(&[]), None);
    }

    #[test]
    fn urls_contain_params() {
        let u = image_url("https://image.pollinations.ai", "cat", 7, 768, 768);
        assert!(u.contains("prompt/cat"));
        assert!(u.contains("seed=7"));
        // Not listed in the service's public feed.
        assert!(u.contains("private=true"), "{u}");
        // The service's mark is not asked away.
        assert!(!u.contains("nologo"), "{u}");
    }
}
