//! A canvas and the files it uses (pictures, sounds, attachments, forms) in one .zip. A
//! canvas handed on as a .json leaves them behind: they are files of one PC.

use crate::store::{Loaded, StoredDoc};
use std::io::{Read as _, Seek, Write};
use std::path::Path;

const CANVAS: &str = "canvas.json";
const FILES: &str = "files/";
/// The largest file put in, and the most of them all.
const MOST_FILE: u64 = 300 * 1024 * 1024;
const MOST_ALL: u64 = 2 * 1024 * 1024 * 1024;
const MOST_CANVAS: u64 = 512 * 1024 * 1024;

/// What is made of the file, where the document names it.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    Picture,
    Sound,
    Attached,
}

/// Every place `doc` names a file.
fn each_file(doc: &mut StoredDoc, mut f: impl FnMut(Use, &mut String)) {
    for n in &mut doc.nodes {
        if let Some(path) = &mut n.image_path {
            f(Use::Picture, path);
        }
        if let Some(path) = &mut n.audio_path {
            f(Use::Sound, path);
        }
        if let Some(path) = &mut n.form_file {
            f(Use::Attached, path);
        }
        n.attachments.iter_mut().for_each(|p| f(Use::Attached, p));
        // What is not there any more is no file of the node's.
        n.image_path = n.image_path.take().filter(|p| !p.is_empty());
        n.audio_path = n.audio_path.take().filter(|p| !p.is_empty());
        n.form_file = n.form_file.take().filter(|p| !p.is_empty());
        n.attachments.retain(|p| !p.is_empty());
    }
    for path in doc.notes.iter_mut().filter_map(|n| n.image.as_mut()) {
        f(Use::Picture, path);
    }
}

/// Whether `path` is a canvas with its files.
pub(crate) fn is_bundle(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
        && std::fs::File::open(path)
            .ok()
            .and_then(|f| zip::ZipArchive::new(std::io::BufReader::new(f)).ok())
            .is_some_and(|z| z.index_for_name(CANVAS).is_some())
}

/// What went into a bundle: how many files, and the names of those that could not be read.
#[derive(Debug, Default)]
pub(crate) struct Packed {
    pub(crate) files: usize,
    pub(crate) left: Vec<String>,
}

/// Writes the canvas with its files to `to`: what a shared .json has of it, and the files.
pub(crate) fn pack(to: &Path, doc: &StoredDoc) -> Result<Packed, String> {
    let name = crate::attach::file_name(&to.to_string_lossy());
    let beside = to.with_file_name(format!("{name}.{}.tmp", crate::media::unique_stem("w")));
    let made = std::fs::File::create_new(&beside)
        .map_err(|e| e.to_string())
        .and_then(|file| pack_into(std::io::BufWriter::new(file), doc))
        .and_then(|packed| {
            std::fs::rename(&beside, to).map_err(|e| e.to_string())?;
            Ok(packed)
        });
    if made.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    made
}

fn pack_into(out: impl Write + Seek, doc: &StoredDoc) -> Result<Packed, String> {
    let mut shared = doc.for_sharing();
    for (n, own) in shared.nodes.iter_mut().zip(&doc.nodes) {
        n.image_path.clone_from(&own.image_path);
        n.audio_path.clone_from(&own.audio_path);
        n.form_file.clone_from(&own.form_file);
        n.attachments.clone_from(&own.attachments);
    }
    for (n, own) in shared.notes.iter_mut().zip(&doc.notes) {
        n.image.clone_from(&own.image);
    }
    let mut zip = zip::ZipWriter::new(out);
    let mut packed = Packed::default();
    let mut all = 0u64;
    let mut inside = std::collections::HashMap::<String, String>::new();
    let mut failed = None;
    each_file(&mut shared, |_, path| {
        if path.is_empty() || failed.is_some() {
            return;
        }
        // One picture is often on several cards.
        if let Some(name) = inside.get(path.as_str()) {
            path.clone_from(name);
            return;
        }
        let name = crate::attach::file_name(path);
        let open = || {
            let file = std::fs::File::open(path.as_str()).ok()?;
            let size = file.metadata().ok().filter(|m| m.is_file())?.len();
            (size <= MOST_FILE && all + size <= MOST_ALL).then_some((file, size))
        };
        let Some((file, size)) = open() else {
            packed.left.push(name);
            path.clear();
            return;
        };
        all += size;
        let entry = format!("{FILES}{}-{name}", packed.files + 1);
        // Pictures, sounds and office files are packed already.
        let wordy = [
            "txt", "md", "csv", "tsv", "json", "xml", "html", "bmp", "wav",
        ];
        let ext = Path::new(&name).extension().unwrap_or_default();
        let method = if wordy.iter().any(|w| ext.eq_ignore_ascii_case(w)) {
            zip::CompressionMethod::Deflated
        } else {
            zip::CompressionMethod::Stored
        };
        let how = zip::write::SimpleFileOptions::default().compression_method(method);
        let wrote = zip
            .start_file(&entry, how)
            .map_err(|e| e.to_string())
            // No more than its size said: one still being written to grows.
            .and_then(|()| {
                std::io::copy(&mut file.take(MOST_FILE), &mut zip).map_err(|e| e.to_string())
            });
        if let Err(e) = wrote {
            failed = Some(format!("{name}: {e}"));
            return;
        }
        packed.files += 1;
        inside.insert(std::mem::replace(path, entry.clone()), entry);
    });
    if let Some(why) = failed {
        return Err(why);
    }
    let how = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let text = shared.to_json()?;
    zip.start_file(CANVAS, how).map_err(|e| e.to_string())?;
    zip.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    let mut out = zip.finish().map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())?;
    Ok(packed)
}

/// Reads a bundle: its files go into a folder of their own among the app's media, and the
/// canvas names them there. It is someone else's, whatever it says.
pub(crate) fn load(path: &Path) -> Result<Loaded, String> {
    let to = crate::media::media_dir()
        .join("bundles")
        .join(crate::media::unique_stem("canvas"));
    let loaded = load_into(path, &to);
    if loaded.is_err() {
        let _ = std::fs::remove_dir_all(&to);
    }
    loaded
}

fn load_into(path: &Path, to: &Path) -> Result<Loaded, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|e| e.to_string())?;
    let mut text = String::new();
    zip.by_name(CANVAS)
        .map_err(|_| crate::store::NOT_A_CANVAS.to_string())?
        .take(MOST_CANVAS)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    let mut doc = StoredDoc::from_json(&text)?;
    let mut all = 0u64;
    let mut out = std::collections::HashMap::<String, String>::new();
    let mut failed = None;
    each_file(&mut doc, |what, name| {
        // Anything else names a file of the PC it was made on, or of this one.
        if !name.starts_with(FILES) || failed.is_some() {
            name.clear();
            return;
        }
        if let Some(path) = out.get(name.as_str()) {
            name.clone_from(path);
            return;
        }
        let entry = std::mem::take(name);
        let Some(safe) = safe_name(&entry, what) else {
            return;
        };
        let Ok(from) = zip.by_name(&entry) else {
            return;
        };
        let path = to.join(safe);
        let made = std::fs::create_dir_all(to)
            .and_then(|()| std::fs::File::create_new(&path))
            // By what is read, not by the size it gives: that can say anything.
            .and_then(|mut file| std::io::copy(&mut from.take(MOST_FILE + 1), &mut file));
        match made {
            Ok(size) => {
                all += size;
                if size > MOST_FILE || all > MOST_ALL {
                    failed = Some("묶음 안의 파일이 너무 큽니다".to_string());
                    return;
                }
                *name = path.display().to_string();
                out.insert(entry, name.clone());
            }
            Err(e) => failed = Some(e.to_string()),
        }
    });
    if let Some(why) = failed {
        return Err(why);
    }
    Ok(Loaded {
        doc,
        main_failed: None,
        bundled: true,
    })
}

/// The file name of an entry on this PC, None for a file that is not what the canvas uses it
/// for. The system opens a sound by its name: a program named as one would have run.
fn safe_name(entry: &str, what: Use) -> Option<String> {
    let last = entry.rsplit(['/', '\\']).next()?;
    let mut name: String = last
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    // Windows drops them from the end, and the type with them.
    name.truncate(name.trim_end_matches(['.', ' ']).len());
    let ext = Path::new(&name)
        .extension()?
        .to_string_lossy()
        .to_lowercase();
    let picture = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "heif"];
    let fits = match what {
        Use::Picture => picture.contains(&ext.as_str()),
        Use::Sound => crate::speech::is_audio(&name),
        Use::Attached => {
            crate::attach::PICKER_EXTENSIONS.contains(&ext.as_str())
                || crate::dataprof::is_data_file(&name)
                || crate::speech::is_audio(&name)
        }
    };
    let runs = [
        "bat", "cmd", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "reg", "msi",
        "scr", "com", "exe", "lnk", "url", "jar", "sh", "command", "py", "pyw", "rb", "pl",
    ];
    if !fits || name.chars().count() > 180 {
        return None;
    }
    Some(if runs.contains(&ext.as_str()) {
        format!("{name}.txt")
    } else {
        name
    })
}

impl crate::state::App {
    /// Writes the canvas with its files to `path`, beside the window.
    pub(crate) fn export_bundle(&mut self, path: &Path) {
        let doc = self.snapshot();
        let (tx, rx) = std::sync::mpsc::channel();
        let to = path.to_path_buf();
        let work = move || {
            let held = crate::store::holds_credentials(&doc.for_sharing());
            let _ = tx.send(pack(&to, &doc).map(|p| (p, held)));
        };
        if cfg!(test) {
            work();
        } else {
            crate::aside::spawn("export-bundle", work);
        }
        self.ways.packing = Some(rx);
        self.status = crate::i18n::t(self.config.lang, "캔버스와 파일을 묶는 중…").to_string();
    }

    /// Says how the bundle being written came out.
    pub(crate) fn poll_bundle(&mut self) {
        use crate::i18n::t;
        let Some(done) = self.ways.packing.as_ref().map(PathWatch::try_recv) else {
            return;
        };
        let lang = self.config.lang;
        let done = match done {
            Ok(done) => done,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("작업이 중단됨".to_string()),
        };
        self.ways.packing = None;
        self.status = match done {
            Err(e) => {
                t(lang, "내보내기 실패: {e}").replace("{e}", &crate::i18n::translated(lang, &e))
            }
            Ok((packed, held)) => {
                let mut said = t(lang, "캔버스와 파일 {n}개를 묶어 내보냈습니다.")
                    .replace("{n}", &packed.files.to_string());
                let names = |list: &[String]| {
                    let list: Vec<&str> = list.iter().map(String::as_str).collect();
                    crate::state::some_names(&list)
                };
                if !packed.left.is_empty() {
                    let left = t(lang, "⚠ 읽지 못했거나 너무 커서 빠진 파일: {names}")
                        .replace("{names}", &names(&packed.left));
                    said = format!("{said} {left}");
                }
                if !held.is_empty() {
                    let note = t(
                        lang,
                        "키나 비밀번호처럼 보이는 글이 든 노드가 있으니 넘기기 전에 확인하세요: {names}",
                    );
                    said = format!("{said} {}", note.replace("{names}", &names(&held)));
                }
                said
            }
        };
    }
}

type Outcome = Result<(Packed, Vec<String>), String>;
/// A bundle being written.
pub(crate) type PathWatch = std::sync::mpsc::Receiver<Outcome>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::PromptNode;

    fn folder() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(crate::media::unique_stem("symphony-bundle"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn picture_note(image: &str) -> crate::node::CanvasNote {
        serde_json::from_value(serde_json::json!({
            "id": 1, "pos": [0.0, 0.0], "image": image
        }))
        .unwrap()
    }

    #[test]
    fn a_canvas_travels_with_its_files() {
        let dir = folder();
        let file = |name: &str, bytes: &[u8]| {
            std::fs::write(dir.join(name), bytes).unwrap();
            dir.join(name).display().to_string()
        };
        let (pic, csv) = (
            file("그림.png", b"\x89PNG-bytes"),
            file("표.csv", "이름,값".as_bytes()),
        );
        let script = file("run.js", b"1+1");
        let mut a = PromptNode::new(1, "a".into(), "p".into(), true, [0.0, 0.0]);
        a.image_path = Some(pic.clone());
        a.attachments = vec![csv, script, dir.join("없음.txt").display().to_string()];
        let mut b = PromptNode::new(2, "b".into(), "p".into(), true, [0.0, 0.0]);
        b.image_path = Some(pic.clone());
        let mut doc = StoredDoc {
            nodes: vec![a, b],
            notes: vec![picture_note(&pic)],
            ..StoredDoc::default()
        };
        doc.config.saved_key = "sk-secret-key-1234567890".into();
        let to = dir.join("묶음.zip");
        let packed = pack(&to, &doc).unwrap();
        assert_eq!(
            (packed.files, packed.left),
            (3, vec!["없음.txt".to_string()])
        );
        assert!(is_bundle(&to));
        let raw = std::fs::read(&to).unwrap();
        let home = dir.display().to_string();
        for secret in ["sk-secret-key", home.as_str()] {
            assert!(!raw.windows(secret.len()).any(|w| w == secret.as_bytes()));
        }
        let out = dir.join("out");
        let back = load_into(&to, &out).unwrap();
        assert!(back.bundled);
        let nodes = &back.doc.nodes;
        let read = |p: &str| std::fs::read(p).unwrap();
        assert_eq!(
            read(nodes[0].image_path.as_deref().unwrap()),
            b"\x89PNG-bytes"
        );
        assert_eq!(
            nodes[0].image_path, nodes[1].image_path,
            "one file for both"
        );
        assert_eq!(back.doc.notes[0].image, nodes[0].image_path);
        assert_eq!(nodes[0].attachments.len(), 2);
        assert!(nodes[0].attachments[0].ends_with("표.csv"));
        assert_eq!(read(&nodes[0].attachments[0]), "이름,값".as_bytes());
        assert!(
            nodes[0].attachments[1].ends_with("run.js.txt"),
            "nothing Windows runs"
        );
        let all = nodes.iter().filter_map(|n| n.image_path.as_ref());
        assert!(
            all.chain(&nodes[0].attachments)
                .all(|p| Path::new(p).starts_with(&out))
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A bundle someone made by hand: names that lead out of its folder, a program named as
    /// a sound, files of this PC.
    #[test]
    fn a_bundle_names_no_file_outside_it() {
        let dir = folder();
        std::fs::write(dir.join("mine.txt"), b"private").unwrap();
        let mine = dir.join("mine.txt").display().to_string();
        let mut n = PromptNode::new(1, "a".into(), "p".into(), true, [0.0, 0.0]);
        n.image_path = Some("files/../../up.png".into());
        n.audio_path = Some("files/1-song.exe".into());
        n.attachments = vec![mine, "files/none.txt".into(), "files/..\\..\\b.txt".into()];
        let doc = StoredDoc {
            nodes: vec![n],
            ..StoredDoc::default()
        };
        let path = dir.join("x.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let how = zip::write::SimpleFileOptions::default();
        let canvas = doc.to_json().unwrap();
        for (name, bytes) in [
            (CANVAS, canvas.as_bytes()),
            ("files/../../up.png", b"up"),
            ("files/1-song.exe", b"MZ"),
            ("files/..\\..\\b.txt", b"b"),
        ] {
            zip.start_file(name, how).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        let out = dir.join("in").join("out");
        let back = load_into(&path, &out).unwrap().doc;
        let n = &back.nodes[0];
        assert!(n.audio_path.is_none());
        let kept: Vec<&String> = n.image_path.iter().chain(&n.attachments).collect();
        assert!(
            kept.iter()
                .all(|p| Path::new(p).parent() == Some(out.as_path())),
            "{kept:?}"
        );
        assert!(!kept.iter().any(|p| p.contains("mine")));
        assert!(!dir.join("up.png").exists() && !dir.join("in").join("up.png").exists());
        // No canvas in it, and no zip at all.
        let mut zip = zip::ZipWriter::new(std::fs::File::create(dir.join("y.zip")).unwrap());
        zip.start_file("a.txt", how).unwrap();
        zip.finish().unwrap();
        assert!(!is_bundle(&dir.join("y.zip")));
        assert!(load_into(&dir.join("y.zip"), &out).is_err());
        std::fs::write(dir.join("z.zip"), b"no").unwrap();
        assert!(!is_bundle(&dir.join("z.zip")));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
