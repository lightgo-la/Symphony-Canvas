//! Taking a new version in by itself (Windows). The release's zip is fetched from this
//! project's GitHub page, its SHA-256 is held against the one GitHub gives for it, and the
//! exe in it is put beside the running one. The two change places as the app closes, never
//! while it works; the old one goes once the new one has run. macOS and Linux have packages
//! with their own ways to update: there the page is opened.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use crate::i18n::{Lang, t};
use crate::newer::Look;
use crate::skills::sha256_hex;
use crate::state::App;

/// The exe's name in the zip.
const EXE: &str = "SymphonyCanvas.exe";
/// A download, and an exe, longer than this is none of ours.
const MOST: u64 = 300 << 20;
/// The word before the pid the restarted app waits for.
pub(crate) const AFTER: &str = "--after";

const NOT_THERE: &str = "새 판을 내려받지 못했습니다";
const NOT_SAME: &str = "받은 파일이 GitHub에 올라온 것과 다릅니다";
const NO_ROOM: &str = "앱이 있는 폴더에 쓸 수 없습니다";

/// The zip of a release for this kind of PC, and what GitHub says it is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Package {
    pub(crate) url: String,
    pub(crate) sha256: String,
}

/// A new exe beside the running one, checked.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Ready {
    exe: PathBuf,
    sha256: String,
    /// What it is: a later look can find a newer one while this one waits.
    version: String,
}

#[derive(Default)]
pub(crate) enum Update {
    #[default]
    None,
    Getting(mpsc::Receiver<Result<Ready, String>>),
    Ready(Ready),
    Failed(String),
}

/// This PC's name in the names of the downloads.
fn arch() -> Option<(&'static str, u16)> {
    if !cfg!(windows) {
        None
    } else if cfg!(target_arch = "x86_64") {
        Some(("x64", 0x8664))
    } else if cfg!(target_arch = "aarch64") {
        Some(("arm64", 0xAA64))
    } else {
        None
    }
}

/// The package among the files of a release GitHub tells of: this project's own, with a
/// SHA-256. None where the app does not change itself.
pub(crate) fn package(release: &serde_json::Value) -> Option<Package> {
    let (arch, _) = arch()?;
    let name = format!(
        "SymphonyCanvas-{}-windows-{arch}.zip",
        release["tag_name"].as_str()?
    );
    let file = release["assets"]
        .as_array()?
        .iter()
        .find(|a| a["name"].as_str() == Some(name.as_str()))?;
    let url = file["browser_download_url"].as_str()?;
    let ours = format!("{}/releases/download/", crate::panels::REPOSITORY);
    let sha256 = file["digest"].as_str()?.strip_prefix("sha256:")?;
    let whole = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
    (url.starts_with(&ours) && whole).then(|| Package {
        url: url.to_string(),
        sha256: sha256.to_ascii_lowercase(),
    })
}

/// GitHub hands its downloads on to a host of its own: followed there and nowhere else.
fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(900))
        .connect_timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::custom(|to| {
            let its = to.url().scheme() == "https"
                && to
                    .url()
                    .host_str()
                    .is_some_and(|h| h == "github.com" || h.ends_with(".githubusercontent.com"));
            if its && to.previous().len() < 6 {
                to.follow()
            } else {
                to.stop()
            }
        }))
        .build()
        .map_err(|e| e.to_string())
}

/// Fetches the package and puts its exe beside `exe`, whole and checked.
fn fetch(package: &Package, exe: &Path) -> Result<Ready, String> {
    use std::io::Read as _;
    let answer = client()?
        .get(&package.url)
        .header("User-Agent", "SymphonyCanvas")
        .send()
        .map_err(|_| NOT_THERE.to_string())?;
    if answer.status().as_u16() != 200 {
        return Err(NOT_THERE.into());
    }
    let mut zip = Vec::new();
    answer
        .take(MOST)
        .read_to_end(&mut zip)
        .map_err(|_| NOT_THERE.to_string())?;
    if sha256_hex(&zip) != package.sha256 {
        return Err(NOT_SAME.into());
    }
    let new = exe_in(zip)?;
    let sha256 = sha256_hex(&new);
    let at = beside(exe, "new");
    let write = || {
        let mut file = std::fs::File::create(&at)?;
        std::io::Write::write_all(&mut file, &new)?;
        file.sync_all()
    };
    if write().is_err() {
        let _ = std::fs::remove_file(&at);
        return Err(NO_ROOM.into());
    }
    Ok(Ready {
        exe: exe.to_path_buf(),
        sha256,
        version: String::new(),
    })
}

/// A version of these bytes, fetched for `exe`.
#[cfg(all(test, windows))]
pub(crate) fn ready_for_test(exe: &Path, new: &[u8]) -> Update {
    Update::Ready(Ready {
        exe: exe.to_path_buf(),
        sha256: sha256_hex(new),
        version: "9.0.0".into(),
    })
}

/// The app in the zip: a Windows program for this kind of processor.
fn exe_in(zip: Vec<u8>) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let read = || {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(zip)).ok()?;
        let mut out = Vec::new();
        zip.by_name(EXE)
            .ok()?
            .take(MOST)
            .read_to_end(&mut out)
            .ok()?;
        let word = |at: usize| Some(u16::from_le_bytes(out.get(at..at + 2)?.try_into().ok()?));
        let pe = u32::from_le_bytes(out.get(0x3C..0x40)?.try_into().ok()?) as usize;
        let ours = out.starts_with(b"MZ")
            && out.get(pe..pe + 4)? == b"PE\0\0"
            && Some(word(pe + 4)?) == arch().map(|(_, machine)| machine);
        ours.then_some(out)
    };
    read().ok_or_else(|| NOT_SAME.to_string())
}

/// `SymphonyCanvas.exe.new` for `SymphonyCanvas.exe`.
fn beside(exe: &Path, what: &str) -> PathBuf {
    let mut name = exe.as_os_str().to_owned();
    name.push(format!(".{what}"));
    PathBuf::from(name)
}

/// Puts the new exe in the old one's place. Windows lets a running program be renamed, not
/// written over. Whatever goes wrong, an exe stands where it stood.
fn swap(ready: &Ready) -> Result<(), String> {
    let (exe, new, old) = (
        &ready.exe,
        beside(&ready.exe, "new"),
        beside(&ready.exe, "old"),
    );
    // Looked at again: it lay there while the app was open.
    let same = std::fs::read(&new).is_ok_and(|b| sha256_hex(&b) == ready.sha256);
    if !same {
        let _ = std::fs::remove_file(&new);
        return Err(NOT_SAME.into());
    }
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old).map_err(|_| NO_ROOM.to_string())?;
    if std::fs::rename(&new, exe).is_err() {
        let _ = std::fs::rename(&old, exe);
        return Err(NO_ROOM.into());
    }
    Ok(())
}

/// Waits for the copy that started this one to be gone (`--after <pid>`): until then its
/// lock says that the app is open already.
pub(crate) fn wait_for_the_old_one(args: &[String]) {
    let Some(pid) = args
        .iter()
        .position(|a| a == AFTER)
        .and_then(|i| args.get(i + 1)?.parse::<u32>().ok())
    else {
        return;
    };
    for _ in 0..200 {
        if !crate::instance::process_alive(pid) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Why the new exe could not be put in, for the next start to say: the window was gone.
fn failed_mark() -> Option<PathBuf> {
    crate::store::store_path().map(|p| p.with_file_name("update-failed.txt"))
}

impl App {
    /// Whether a new version fetched is to go in: the switch is on, or its button was pressed.
    fn update_wanted(&self) -> bool {
        self.config.auto_update || self.update_asked || self.update_restart
    }

    /// The exe to change. A test names one of its own; the test program is never touched.
    fn own_exe(&self) -> Option<PathBuf> {
        #[cfg(test)]
        {
            self.update_exe.clone()
        }
        #[cfg(not(test))]
        {
            std::env::current_exe().ok()
        }
    }

    /// At the start: what an update left behind. A file half taken in goes; an old exe says
    /// that this is the new one's first start.
    pub(crate) fn after_update(&mut self) {
        let Some(exe) = self.own_exe().filter(|_| arch().is_some()) else {
            return;
        };
        let _ = std::fs::remove_file(beside(&exe, "new"));
        if beside(&exe, "old").exists() {
            self.status = t(self.config.lang, "새 판 {v}(으)로 바꿨습니다.")
                .replace("{v}", env!("CARGO_PKG_VERSION"));
        }
        if let Some(mark) = failed_mark()
            && let Ok(why) = std::fs::read_to_string(&mark)
        {
            let _ = std::fs::remove_file(&mark);
            self.status = failed_text(self.config.lang, &why);
            self.update = Update::Failed(why);
        }
    }

    /// Fetches the newer version found, when there is one for this PC.
    pub(crate) fn take_update(&mut self) {
        let Look::Newer(found) = &self.newer else {
            return;
        };
        if matches!(self.update, Update::Getting(_) | Update::Ready(_)) {
            return;
        }
        let (Some(package), Some(exe)) = (found.package.clone(), self.own_exe()) else {
            return;
        };
        let version = found.version.clone();
        let (tx, rx) = mpsc::channel();
        let started = std::thread::Builder::new()
            .name("new-version".into())
            .spawn(move || {
                let _ = tx.send(fetch(&package, &exe).map(|r| Ready { version, ..r }));
            });
        self.update = match started {
            Ok(_) => Update::Getting(rx),
            Err(e) => Update::Failed(e.to_string()),
        };
    }

    pub(crate) fn poll_update(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        // One try for each look: after a failure the next look tries again.
        if self.config.auto_update && matches!(self.update, Update::None) {
            self.take_update();
        }
        let Update::Getting(rx) = &self.update else {
            return;
        };
        self.update = match rx.try_recv() {
            // Switched off while it came.
            Ok(Ok(ready)) if !self.update_wanted() => {
                let _ = std::fs::remove_file(beside(&ready.exe, "new"));
                Update::None
            }
            Ok(Ok(ready)) => {
                self.status = t(lang, "새 판 {v}을 받았습니다. 앱을 닫으면 적용됩니다.")
                    .replace("{v}", &ready.version);
                Update::Ready(ready)
            }
            Ok(Err(why)) => Update::Failed(why),
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(300));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Update::Failed(NOT_THERE.into()),
        };
        if let Update::Failed(why) = &self.update {
            self.status = failed_text(lang, why);
        }
    }

    /// Everything is saved and the window is gone: the new exe takes its place, and starts
    /// when the person asked for that.
    pub(crate) fn finish_update(&mut self) {
        let Some(exe) = self.own_exe().filter(|_| arch().is_some()) else {
            return;
        };
        let wanted = self.update_wanted();
        let ready = match std::mem::take(&mut self.update) {
            Update::Ready(ready) if wanted => ready,
            other => {
                if matches!(other, Update::Ready(_)) {
                    let _ = std::fs::remove_file(beside(&exe, "new"));
                }
                // This version ran to its end: the one before it is not needed any more.
                let _ = std::fs::remove_file(beside(&exe, "old"));
                return;
            }
        };
        if let Err(why) = swap(&ready)
            && let Some(mark) = failed_mark()
        {
            let _ = mark.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(mark, why);
        }
        #[cfg(not(test))]
        if self.update_restart {
            // On a failure too: it is the app the person asked to have back.
            let _ = std::process::Command::new(&exe)
                .args([AFTER, &std::process::id().to_string()])
                .spawn();
        }
    }

    /// The About window's row while a new version is known of and this PC can take it in:
    /// its title, what is below it, and whether it stands out.
    pub(crate) fn update_words(&self) -> Option<(String, String, bool)> {
        let lang = self.config.lang;
        let Look::Newer(found) = &self.newer else {
            return None;
        };
        found.package.as_ref()?;
        let named = |key| t(lang, key).replace("{v}", &found.version);
        Some(match &self.update {
            Update::None => (
                named("새 판 {v} 받아 적용"),
                t(
                    lang,
                    "받아서 확인한 뒤 앱을 닫을 때 바꿉니다. 저장한 캔버스와 설정은 그대로 남습니다.",
                )
                .to_string(),
                true,
            ),
            Update::Getting(_) => (
                named("새 판 {v} 받는 중…"),
                t(
                    lang,
                    "앱을 닫으면 적용됩니다. 저장한 캔버스와 설정은 그대로 남습니다.",
                )
                .to_string(),
                false,
            ),
            Update::Ready(ready) => (
                t(lang, "지금 다시 시작해 새 판 {v} 쓰기").replace("{v}", &ready.version),
                t(
                    lang,
                    "앱을 닫으면 적용됩니다. 저장한 캔버스와 설정은 그대로 남습니다.",
                )
                .to_string(),
                true,
            ),
            Update::Failed(why) => (named("새 판 {v} 받기"), failed_text(lang, why), true),
        })
    }

    /// The row was pressed.
    pub(crate) fn press_update(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        match &self.update {
            Update::None => {
                self.update_asked = true;
                self.take_update();
            }
            Update::Getting(_) => {}
            Update::Ready(_) => {
                if self.batch.is_active() || !self.pending.is_empty() {
                    self.status = t(lang, "실행이 끝난 뒤에 다시 시작하세요.").to_string();
                } else {
                    self.update_restart = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Update::Failed(_) => {
                if let Look::Newer(found) = &self.newer
                    && !crate::gui::open_external(&found.page)
                {
                    self.status = t(lang, "브라우저를 열지 못했습니다.").to_string();
                }
            }
        }
    }

    /// The switch in the About window.
    pub(crate) fn auto_update_row(&mut self, ui: &mut egui::Ui) {
        if arch().is_none() {
            return;
        }
        let lang = self.config.lang;
        if ui
            .checkbox(
                &mut self.config.auto_update,
                t(lang, "새 판을 자동으로 받아 적용"),
            )
            .on_hover_text(t(
                lang,
                "하루에 한 번 GitHub에서 새 판을 확인해 받아 두고, 앱을 닫을 때 바꿉니다. 받은 파일이 GitHub에 올라온 것과 같은지 확인합니다. 이 PC의 정보는 보내지 않습니다.",
            ))
            .changed()
        {
            if self.config.auto_update {
                // Nothing to take in without looking, and now rather than tomorrow.
                self.config.look_for_new = true;
                if !matches!(self.newer, Look::Newer(_)) {
                    self.config.looked_for_new = 0;
                }
            } else if !self.update_wanted()
                && let Update::Ready(ready) = &self.update
            {
                let _ = std::fs::remove_file(beside(&ready.exe, "new"));
                self.update = Update::None;
            }
            self.mark_dirty();
        }
    }
}

fn failed_text(lang: Lang, why: &str) -> String {
    t(
        lang,
        "새 판을 적용하지 못했습니다: {e}. 누르면 받는 곳을 브라우저로 엽니다.",
    )
    .replace("{e}", &crate::i18n::translated(lang, why))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::app::tests::headless_app;
    use crate::newer::Release;

    /// A folder with an "old" exe in it.
    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("symphony-update-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(EXE), "old").unwrap();
            Self(dir)
        }
        fn exe(&self) -> PathBuf {
            self.0.join(EXE)
        }
        fn files(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The least of a Windows program for `machine`.
    fn program(machine: u16) -> Vec<u8> {
        let mut out = vec![0; 0x90];
        out[..2].copy_from_slice(b"MZ");
        out[0x3C] = 0x80;
        out[0x80..0x84].copy_from_slice(b"PE\0\0");
        out[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
        out
    }

    fn zipped(name: &str, bytes: &[u8]) -> Vec<u8> {
        use std::io::Write as _;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(bytes).unwrap();
        zip.finish().unwrap().into_inner()
    }

    /// Serves `body` once.
    fn served(status: &str, body: Vec<u8>) -> String {
        use std::io::{BufRead as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/zip", listener.local_addr().unwrap());
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nLocation: http://127.0.0.1:9/\r\nConnection: close\r\n\r\n",
            body.len()
        );
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut lines = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut asked = String::new();
            while lines.read_line(&mut asked).unwrap_or(0) > 2 {}
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        });
        url
    }

    fn machine() -> u16 {
        arch().unwrap().1
    }

    #[test]
    fn only_this_projects_package_with_a_hash_is_taken() {
        let (kind, _) = arch().unwrap();
        let name = format!("SymphonyCanvas-v9.0.0-windows-{kind}.zip");
        let good = format!(
            "{}/releases/download/v9.0.0/{name}",
            crate::panels::REPOSITORY
        );
        let sha = "AB".repeat(32);
        let told = |name: &str, url: &str, digest: &str| {
            serde_json::json!({"tag_name": "v9.0.0", "assets": [
                {"name": "SHA256SUMS.txt", "browser_download_url": good, "digest": "sha256:0"},
                {"name": name, "browser_download_url": url, "digest": digest},
            ]})
        };
        let hash = format!("sha256:{sha}");
        let got = package(&told(&name, &good, &hash)).unwrap();
        assert_eq!((got.url, got.sha256), (good.clone(), "ab".repeat(32)));
        for (n, u, d) in [
            (
                "SymphonyCanvas-v9.0.0-macos-universal.dmg",
                &good[..],
                &hash[..],
            ),
            (&name, "https://example.com/a.zip", &hash),
            (
                &name,
                &good.replace("Symphony-Canvas", "Symphony-Canvas.evil"),
                &hash,
            ),
            (&name, &good, ""),
            (&name, &good, "sha256:12"),
            (&name, &good, "md5:abc"),
        ] {
            assert_eq!(package(&told(n, u, d)), None, "{n} {u} {d}");
        }
        assert_eq!(package(&serde_json::json!({"tag_name": "v9.0.0"})), None);
    }

    /// Anything but the very file GitHub told of leaves the folder as it was.
    #[test]
    fn a_wrong_download_changes_nothing() {
        let place = Place::new("wrong");
        let good = zipped(EXE, &program(machine()));
        let other = if machine() == 0x8664 { 0xAA64 } else { 0x8664 };
        let mut turned = good.clone();
        turned[40] ^= 1;
        let cases = [
            ("200 OK", turned, sha256_hex(&good), NOT_SAME),
            ("404 Not Found", good.clone(), sha256_hex(&good), NOT_THERE),
            // Handed on to a host that is not GitHub's.
            ("302 Found", good.clone(), sha256_hex(&good), NOT_THERE),
        ];
        for (status, body, sha256, why) in cases {
            let url = served(status, body);
            let got = fetch(&Package { url, sha256 }, &place.exe());
            assert_eq!(got, Err(why.to_string()), "{status}");
        }
        for zip in [
            zipped(EXE, b"MZ not a program"),
            zipped(EXE, &program(other)),
            zipped("other.exe", &program(machine())),
            b"not a zip".to_vec(),
        ] {
            let sha256 = sha256_hex(&zip);
            let url = served("200 OK", zip);
            let got = fetch(&Package { url, sha256 }, &place.exe());
            assert_eq!(got, Err(NOT_SAME.to_string()));
        }
        assert_eq!(place.files(), [EXE]);
        assert_eq!(std::fs::read(place.exe()).unwrap(), b"old");
    }

    /// From the word of a new version to the new exe in place, and the old one gone.
    #[test]
    fn a_new_version_takes_its_place_as_the_app_closes() {
        let ctx = egui::Context::default();
        let place = Place::new("whole");
        let new = program(machine());
        let zip = zipped(EXE, &new);
        let (mut app, _frame) = headless_app(&ctx);
        assert!(!app.config.auto_update, "off to begin with");
        app.update_exe = Some(place.exe());
        app.newer = Look::Newer(Release {
            version: "9.0.0".into(),
            page: String::new(),
            package: Some(Package {
                url: served("200 OK", zip.clone()),
                sha256: sha256_hex(&zip),
            }),
        });
        app.poll_update(&ctx);
        assert!(matches!(app.update, Update::None), "nobody asked for it");
        app.config.auto_update = true;
        for _ in 0..1_000 {
            app.poll_update(&ctx);
            if !matches!(app.update, Update::Getting(_)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(app.update, Update::Ready(_)), "{}", app.status);
        assert!(app.status.contains("9.0.0"), "{}", app.status);
        assert_eq!(
            std::fs::read(place.exe()).unwrap(),
            b"old",
            "changed while open"
        );
        app.finish_update();
        assert_eq!(std::fs::read(place.exe()).unwrap(), new);
        assert_eq!(place.files(), [EXE, "SymphonyCanvas.exe.old"]);
        // The next start says so; its end clears the old one away.
        app.after_update();
        assert!(app.status.contains(env!("CARGO_PKG_VERSION")));
        app.finish_update();
        assert_eq!(place.files(), [EXE]);
        // Changed on the disk in the meantime: not put in.
        std::fs::write(beside(&place.exe(), "new"), "something else").unwrap();
        app.update = Update::Ready(Ready {
            exe: place.exe(),
            sha256: sha256_hex(&new),
            version: "9.0.0".into(),
        });
        app.finish_update();
        assert_eq!(std::fs::read(place.exe()).unwrap(), new);
        assert_eq!(place.files(), [EXE]);
        // Nobody saw it: the next start says so, once.
        app.status.clear();
        app.after_update();
        assert_eq!(app.status, failed_text(app.config.lang, NOT_SAME));
        app.status.clear();
        app.after_update();
        assert!(app.status.is_empty(), "{}", app.status);
    }

    /// Switched off after the download: nothing is changed.
    #[test]
    fn r26_17_switched_off_means_off() {
        let ctx = egui::Context::default();
        let place = Place::new("off");
        let new = program(machine());
        let (mut app, _frame) = headless_app(&ctx);
        app.update_exe = Some(place.exe());
        app.config.auto_update = true;
        std::fs::write(beside(&place.exe(), "new"), &new).unwrap();
        let ready = || {
            Update::Ready(Ready {
                exe: place.exe(),
                sha256: sha256_hex(&new),
                version: "9.0.0".into(),
            })
        };
        app.update = ready();
        app.config.auto_update = false;
        app.poll_update(&ctx);
        app.finish_update();
        assert_eq!(std::fs::read(place.exe()).unwrap(), b"old");
        assert_eq!(place.files(), [EXE], "what was fetched goes");
        // Asked for with the button, it goes in with the switch off.
        std::fs::write(beside(&place.exe(), "new"), &new).unwrap();
        app.update = ready();
        app.update_asked = true;
        app.finish_update();
        assert_eq!(std::fs::read(place.exe()).unwrap(), new);
    }

    /// The row names what is there to be put in, not what was found since.
    #[test]
    fn r26_18_the_row_names_the_version_it_puts_in() {
        let ctx = egui::Context::default();
        let place = Place::new("named");
        let (mut app, _frame) = headless_app(&ctx);
        let r = |v: &str| Release {
            version: v.into(),
            page: String::new(),
            package: Some(Package {
                url: String::new(),
                sha256: String::new(),
            }),
        };
        app.newer = Look::Newer(r("9.0.0"));
        app.update = Update::Ready(Ready {
            exe: place.exe(),
            sha256: String::new(),
            version: "9.0.0".into(),
        });
        app.newer = Look::Newer(r("9.1.0"));
        app.config.auto_update = true;
        app.poll_update(&ctx);
        let words = app.update_words().unwrap().0;
        assert!(
            words.contains("9.0.0") && !words.contains("9.1.0"),
            "{words}, but 9.0.0 is what was fetched"
        );
    }

    /// A restart waits for the run: it would be cut off.
    #[test]
    fn a_restart_waits_for_the_run() {
        let ctx = egui::Context::default();
        let place = Place::new("busy");
        let (mut app, _frame) = headless_app(&ctx);
        app.update = Update::Ready(Ready {
            exe: place.exe(),
            sha256: String::new(),
            version: String::new(),
        });
        app.batch = crate::state::BatchState::Running {
            queue: vec![1],
            done: vec![],
            failed: vec![],
            scope: crate::state::BatchScope::All,
        };
        app.press_update(&ctx);
        assert!(!app.update_restart);
        app.batch = crate::state::BatchState::Idle;
        app.press_update(&ctx);
        assert!(app.update_restart);
    }

    /// The real newest release: read, fetched, checked and unpacked in a folder of its own.
    /// `cargo test -- --ignored the_real_release`
    #[test]
    #[ignore = "downloads from GitHub"]
    fn the_real_release_can_be_taken_in() {
        let project = crate::panels::REPOSITORY.trim_start_matches("https://github.com/");
        let url = format!("https://api.github.com/repos/{project}/releases/latest");
        let found = crate::newer::ask(&url, Duration::from_secs(30)).unwrap();
        let place = Place::new("real");
        let ready = fetch(&found.package.expect("a package for this PC"), &place.exe()).unwrap();
        swap(&ready).unwrap();
        let size = std::fs::metadata(place.exe()).unwrap().len();
        eprintln!("{} · {size} bytes · sha256 {}", found.version, ready.sha256);
        assert!(size > 10 << 20);
    }
}
