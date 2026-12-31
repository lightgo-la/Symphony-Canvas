//! The system output node: saves its input anywhere on this PC with the app user's rights.
//! Folders come from the shell (a Desktop moved into OneDrive is not `~/Desktop`), and every
//! check runs on the path Windows will really open.
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

/// Files Windows would run on open or at sign-in.
const BLOCKED_EXTENSIONS: &[&str] = &[
    "exe",
    "dll",
    "bat",
    "cmd",
    "ps1",
    "psm1",
    "psd1",
    "scr",
    "msi",
    "msp",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "hta",
    "lnk",
    "pif",
    "reg",
    "com",
    "sys",
    "cpl",
    "msc",
    "scf",
    "jar",
    "url",
    "website",
    "appref-ms",
    "application",
    "settingcontent-ms",
    "chm",
    "inf",
    "ws",
    "wsc",
    "mst",
    "psc1",
    "xll",
    "gadget",
    // Run by Python at start (a `.pth` in site-packages, a script), or by Explorer as it
    // shows a folder (a library or search connector reaching for a network share).
    "py",
    "pyw",
    "pyz",
    "pyzw",
    "pyc",
    "pyo",
    "pth",
    // PowerShell's and the old Monad shell's own files, and other kinds Windows hands to a
    // program that runs what is in them (help, packages, Access, shortcuts of the web).
    "ps1xml",
    "ps2",
    "ps2xml",
    "psc2",
    "msh",
    "msh1",
    "msh2",
    "mshxml",
    "msh1xml",
    "msh2xml",
    "vb",
    "shs",
    "shb",
    "hlp",
    "ins",
    "isp",
    "xbap",
    "appx",
    "appxbundle",
    "msix",
    "msixbundle",
    "appinstaller",
    "diagcab",
    "mde",
    "ade",
    "adp",
    "library-ms",
    "searchconnector-ms",
    "theme",
    "themepack",
    "desktopthemepack",
];

/// Files macOS or a Linux desktop would run on open, or that install or link to something
/// that runs.
#[cfg(not(windows))]
const BLOCKED_HERE: &[&str] = &[
    "command",
    "tool",
    "app",
    "sh",
    "bash",
    "zsh",
    "fish",
    "csh",
    "ksh",
    "terminal",
    "workflow",
    "action",
    "scpt",
    "scptd",
    "applescript",
    "osax",
    "pkg",
    "mpkg",
    "dmg",
    "plist",
    "mobileconfig",
    "webloc",
    "inetloc",
    "fileloc",
    "shortcut",
    "prefpane",
    "saver",
    "bundle",
    "dylib",
    "so",
    "desktop",
    "run",
    "bin",
    "appimage",
    "deb",
    "rpm",
    "snap",
    "flatpak",
    "flatpakref",
    "flatpakrepo",
    "service",
    "timer",
    "socket",
    "path",
];
#[cfg(windows)]
const BLOCKED_HERE: &[&str] = &[];

/// Names Explorer reads on its own when it shows the folder they are in.
const BLOCKED_NAMES: &[&str] = &["desktop.ini", "autorun.inf"];

const RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Whether a file name without its ending is one Windows keeps for a device.
pub(crate) fn is_device_name(stem: &str) -> bool {
    RESERVED_NAMES.iter().any(|r| r.eq_ignore_ascii_case(stem))
}

/// The user's shell folders as Explorer shows them.
#[derive(Clone, Debug, PartialEq)]
struct KnownFolders {
    desktop: PathBuf,
    documents: PathBuf,
    downloads: PathBuf,
}

#[cfg(windows)]
fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;
    let mut raw: windows_sys::core::PWSTR = std::ptr::null_mut();
    // SAFETY: SHGetKnownFolderPath allocates `raw` (even on failure), which is read up to its
    // terminating NUL and then freed with CoTaskMemFree as documented.
    unsafe {
        let hr = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut raw);
        let path = if hr >= 0 && !raw.is_null() {
            let mut len = 0;
            while *raw.add(len) != 0 {
                len += 1;
            }
            let wide = std::slice::from_raw_parts(raw, len);
            Some(PathBuf::from(String::from_utf16_lossy(wide)))
        } else {
            None
        };
        CoTaskMemFree(raw as *const std::ffi::c_void);
        path
    }
}

fn home() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn real_known_folders() -> KnownFolders {
    let home = home();
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Shell::{
            FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads,
        };
        KnownFolders {
            desktop: known_folder(&FOLDERID_Desktop).unwrap_or_else(|| home.join("Desktop")),
            documents: known_folder(&FOLDERID_Documents).unwrap_or_else(|| home.join("Documents")),
            downloads: known_folder(&FOLDERID_Downloads).unwrap_or_else(|| home.join("Downloads")),
        }
    }
    // On a Linux desktop these have the names of its language (`~/바탕화면`), which
    // `user-dirs.dirs` keeps.
    #[cfg(not(windows))]
    {
        let dirs = directories::UserDirs::new();
        let or = |found: Option<&Path>, name: &str| {
            found.map_or_else(|| home.join(name), Path::to_path_buf)
        };
        let dirs = dirs.as_ref();
        KnownFolders {
            desktop: or(dirs.and_then(|d| d.desktop_dir()), "Desktop"),
            documents: or(dirs.and_then(|d| d.document_dir()), "Documents"),
            downloads: or(dirs.and_then(|d| d.download_dir()), "Downloads"),
        }
    }
}

/// Where tests stand in for this PC's folders: a test, or a mutant that drops a check, must
/// never write to the real Desktop or Startup folder.
#[cfg(test)]
fn stand_in(name: &str) -> PathBuf {
    std::env::temp_dir()
        .join(format!("pc_sysout_{}", std::process::id()))
        .join(name)
}

fn known_folders() -> KnownFolders {
    #[cfg(test)]
    {
        KnownFolders {
            desktop: stand_in("desktop"),
            documents: stand_in("documents"),
            downloads: stand_in("downloads"),
        }
    }
    #[cfg(not(test))]
    {
        real_known_folders()
    }
}

/// Folders whose contents run at sign-in.
fn real_startup_folders() -> Vec<PathBuf> {
    #[cfg(target_os = "linux")]
    let folders = {
        let config = directories::BaseDirs::new().map_or_else(
            || home().join(".config"),
            |dirs| dirs.config_dir().to_path_buf(),
        );
        vec![
            config.join("autostart"),
            config.join("autostart-scripts"),
            config.join("systemd"),
            config.join("environment.d"),
            config.join("plasma-workspace"),
            PathBuf::from("/etc"),
        ]
    };
    #[cfg(not(any(windows, target_os = "linux")))]
    let folders = vec![
        home().join("Library/LaunchAgents"),
        PathBuf::from("/Library/LaunchAgents"),
        PathBuf::from("/Library/LaunchDaemons"),
        PathBuf::from("/Library/StartupItems"),
        home().join(".config/autostart"),
    ];
    #[cfg(windows)]
    let mut folders = Vec::new();
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Shell::{FOLDERID_CommonStartup, FOLDERID_Startup};
        folders.extend(known_folder(&FOLDERID_Startup));
        folders.extend(known_folder(&FOLDERID_CommonStartup));
    }
    folders
}

fn startup_folders() -> Vec<PathBuf> {
    #[cfg(test)]
    {
        vec![stand_in("startup")]
    }
    #[cfg(not(test))]
    {
        real_startup_folders()
    }
}

fn lower(path: &Path) -> String {
    path.display().to_string().replace('/', "\\").to_lowercase()
}

/// `path` is a real path already; the folders are resolved the same way.
fn path_in_any(path: &Path, folders: &[PathBuf]) -> bool {
    let target = lower(path);
    folders.iter().any(|folder| {
        let folder = lower(&real_path(folder));
        target == folder || target.starts_with(&format!("{}\\", folder.trim_end_matches('\\')))
    })
}

/// `\\?\C:\x` → `C:\x`, the way `canonicalize` returns it.
pub(crate) fn strip_verbatim(path: PathBuf) -> PathBuf {
    let text = path.display().to_string();
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(local) = text.strip_prefix(r"\\?\") {
        PathBuf::from(local)
    } else {
        path
    }
}

/// Where Windows keeps what is deleted while something has it open.
fn is_deleted(path: &Path) -> bool {
    cfg!(windows) && lower(path).contains(r"\$extend\$deleted\")
}

/// `.` and `..` folded the way Win32 folds them (by name, before any folder is looked at),
/// then the longest existing part resolved: 8.3 short names, junctions and letter case come
/// out as Windows stores them. A folder being deleted at that moment counts as gone: it
/// came out as `C:\$Extend\$Deleted\…`, and a save next to it was refused as one outside
/// the folder it names.
pub(crate) fn real_path(path: &Path) -> PathBuf {
    let mut folded = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    folded.components().next_back(),
                    None | Some(Component::Prefix(_) | Component::RootDir)
                ) {
                    folded.pop();
                }
            }
            other => folded.push(other.as_os_str()),
        }
    }
    let mut existing = folded.clone();
    let mut rest = Vec::new();
    loop {
        if let Ok(canonical) = existing.canonicalize()
            && !is_deleted(&canonical)
        {
            let mut real = strip_verbatim(canonical);
            for name in rest.iter().rev() {
                real.push(name);
            }
            return real;
        }
        match (existing.file_name(), existing.parent()) {
            (Some(name), Some(parent)) => {
                rest.push(name.to_os_string());
                existing = parent.to_path_buf();
            }
            _ => return folded,
        }
    }
}

/// Parts Windows would store under another name or treat as a device.
fn check_parts(path: &str) -> Result<(), String> {
    for part in path.split('\\') {
        if part.is_empty() || part == "." || part == ".." {
            continue;
        }
        if part.ends_with('.') || part.ends_with(' ') {
            return Err(format!("'{part}': 끝에 점이나 공백이 올 수 없습니다"));
        }
        let stem = part
            .split('.')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if RESERVED_NAMES.contains(&stem.as_str()) {
            return Err(format!("'{part}': 장치 이름이라 쓸 수 없습니다"));
        }
    }
    Ok(())
}

/// A path written with `\`, as this system writes it.
fn native(text: &str) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(text)
    } else {
        PathBuf::from(text.replace('\\', "/"))
    }
}

/// A location as written in the node. A network path is refused before anything looks at it:
/// even resolving one would send this PC's sign-in to that server.
fn spelled(raw: &str, folders: &KnownFolders) -> Result<PathBuf, String> {
    let text = raw.trim().replace('/', "\\");
    if text.is_empty() {
        return Err("저장 위치가 비어 있습니다".to_string());
    }
    if text.ends_with('\\') {
        return Err("저장 위치에 파일 이름이 없습니다".to_string());
    }
    if text.starts_with(r"\\") || text.starts_with(r"\??\") {
        return Err(format!("'{text}': 네트워크·장치 경로는 쓸 수 없습니다"));
    }
    // Only Windows has drives: elsewhere a full path starts at the root.
    let rooted = text.starts_with('\\');
    if rooted && cfg!(windows) {
        return Err(format!("'{text}': 드라이브부터 전체 경로를 쓰세요"));
    }
    let bytes = text.as_bytes();
    let drive =
        cfg!(windows) && bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if drive && bytes.get(2) != Some(&b'\\') {
        return Err(format!("'{text}': 드라이브부터 전체 경로를 쓰세요"));
    }
    let rest = if drive { &text[2..] } else { text.as_str() };
    if rest.contains(':') {
        return Err(format!("'{text}': 경로에 ':'를 쓸 수 없습니다"));
    }
    check_parts(rest)?;
    if drive || rooted {
        return Ok(real_path(&native(&text)));
    }
    // On Windows too: a copied card has the person's own folder that way (12-24).
    if let Some(rest) = text.strip_prefix(r"~\") {
        return Ok(real_path(&home().join(native(rest))));
    }
    let (head, tail) = text.split_once('\\').unwrap_or((&text, ""));
    let base = match head.to_lowercase().as_str() {
        "바탕화면" | "desktop" => Some(&folders.desktop),
        "문서" | "documents" => Some(&folders.documents),
        "다운로드" | "downloads" => Some(&folders.downloads),
        _ => None,
    };
    let (folder, inside) = match base {
        Some(_) if tail.is_empty() => return Err("저장 위치에 파일 이름이 없습니다".to_string()),
        Some(base) => (base, tail),
        None => (&folders.desktop, text.as_str()),
    };
    let path = real_path(&folder.join(native(inside)));
    // A place named by its folder stays in that folder: `바탕화면\..\AppData\Roaming\pip\
    // pip.ini` folded to a file outside it (settings another program runs by).
    if !path_in_any(&path, std::slice::from_ref(folder)) {
        return Err(format!(
            "'{text}': '..'로 그 폴더 밖에 저장할 수 없습니다. 드라이브부터 전체 경로를 쓰세요"
        ));
    }
    Ok(path)
}

/// The real file a location names, or why the node must not write there.
pub fn target(raw: &str) -> Result<PathBuf, String> {
    let path = spelled(raw, &known_folders())?;
    // No extension at all is refused too: a Git hook (`.git/hooks/pre-commit`) has none.
    let blocked = match path.extension().and_then(|ext| ext.to_str()) {
        Some(ext) => {
            let ext = ext.to_ascii_lowercase();
            BLOCKED_EXTENSIONS.contains(&ext.as_str()) || BLOCKED_HERE.contains(&ext.as_str())
        }
        // A folder has none either; it gets its own answer below.
        None => !path.is_dir(),
    } || path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| BLOCKED_NAMES.contains(&n.to_ascii_lowercase().as_str()));
    if blocked {
        return Err(format!(
            "'{}': 실행될 수 있는 파일 형식이라 저장할 수 없습니다",
            path.display()
        ));
    }
    if path_in_any(&path, &startup_folders()) {
        return Err(format!(
            "'{}': 시작프로그램 폴더에는 저장할 수 없습니다",
            path.display()
        ));
    }
    if path.is_dir() {
        return Err(format!(
            "'{}': 폴더입니다. 파일 이름까지 쓰세요",
            path.display()
        ));
    }
    Ok(path)
}

/// Words that name a file type, by the extension they mean. "한글" alone is left out: "한글로"
/// usually means "in Korean".
const FORMAT_WORDS: &[(&str, &[&str])] = &[
    ("docx", &["워드", "word", "docx", "doc"]),
    (
        "xlsx",
        &[
            "엑셀",
            "excel",
            "xlsx",
            "xls",
            "스프레드시트",
            "spreadsheet",
        ],
    ),
    (
        "pptx",
        &[
            "파워포인트",
            "powerpoint",
            "피피티",
            "ppt",
            "pptx",
            "프레젠테이션",
            "presentation",
            "슬라이드",
            "발표자료",
        ],
    ),
    ("pdf", &["피디에프", "pdf"]),
    (
        "hwpx",
        &["한글파일", "한글문서", "아래아한글", "hwp", "hwpx"],
    ),
    ("html", &["html", "htm", "웹페이지", "웹문서", "홈페이지"]),
    ("md", &["마크다운", "markdown", "md"]),
    ("csv", &["csv", "씨에스브이"]),
    ("tsv", &["tsv"]),
    ("json", &["json", "제이슨"]),
    ("rtf", &["rtf", "리치텍스트"]),
    ("txt", &["텍스트", "메모장", "txt"]),
    ("xml", &["xml"]),
    ("yaml", &["yaml", "yml", "야믈"]),
    ("py", &["파이썬", "python", "py"]),
];

/// Korean endings, longest first.
const PARTICLES: &[&str] = &[
    "이라는",
    "에다가",
    "라는",
    "에다",
    "에서",
    "으로",
    "이랑",
    "하고",
    "에",
    "로",
    "을",
    "를",
    "은",
    "는",
    "이",
    "가",
    "의",
    "와",
    "과",
    "랑",
    "도",
];

const FILLERS: &[&str] = &[
    "파일",
    "폴더",
    "이름",
    "제목",
    "결과",
    "내용",
    "출력",
    "답변",
    "이것",
    "이거",
    "이걸",
    "위",
    "앞",
    "좀",
    "문서",
    "내",
    "그리고",
    "또",
    "또는",
    "해줘",
    "해",
    "주세요",
    "해주세요",
    "부탁해",
    "각각",
    "둘",
    "모두",
    "다",
    "형식",
    "포맷",
    "as",
    "to",
    "in",
    "on",
    "the",
    "a",
    "an",
    "my",
    "file",
    "folder",
    "named",
    "called",
    "and",
    "or",
    "please",
    "save",
    "export",
    "write",
    "create",
    "make",
];

const MAX_FILES: usize = 10;

fn without_particle(word: &str) -> &str {
    PARTICLES
        .iter()
        .find_map(|p| word.strip_suffix(p).filter(|rest| !rest.is_empty()))
        .unwrap_or(word)
}

/// A file name without the ending the sentence gave it. Only the endings that follow a name:
/// 결과, 회의 and 경로 end in syllables that are particles elsewhere.
fn name_stem(word: &str) -> &str {
    for ending in ["이라는", "라는", "으로", "로", "을", "를", "은", "는"] {
        if let Some(rest) = word.strip_suffix(ending)
            && (rest.chars().count() >= 2 || !matches!(ending, "로" | "으로") && !rest.is_empty())
        {
            return rest;
        }
    }
    word
}

fn format_of(word: &str) -> Option<&'static str> {
    let word = word.to_lowercase();
    let mut stems = vec![word.as_str(), without_particle(&word)];
    // A case ending other languages join with a mark: "PDF-ként", "pdf:nä", "PDF'ye",
    // "Word-" (in "Word- ja PDF-tiedostona").
    if let Some((stem, _)) = word.split_once(['-', ':', '\'', '’'])
        && !stem.is_empty()
    {
        stems.push(stem);
    }
    for suffix in ["파일", "문서", "형식", "포맷"] {
        let last = *stems.last().unwrap();
        // "한글파일" is a name in the table, so the whole word is tried before the suffix goes.
        if let Some(rest) = last.strip_suffix(suffix) {
            stems.push(rest);
        }
    }
    FORMAT_WORDS
        .iter()
        .find(|(_, words)| stems.iter().any(|s| words.contains(s)))
        .map(|(ext, _)| *ext)
}

fn is_verb(word: &str) -> bool {
    static VERB: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"^((저장|생성|출력|작성)(해|하|합|$)|만들|내보내|넣어|담아|옮겨|써줘|써주)",
        )
        .unwrap()
    });
    VERB.is_match(word)
}

/// The word for "save" in every UI language ("speichern", "enregistrer"), from the app's own
/// translations: a sentence in the language the person reads the app in.
fn is_save_word(word: &str) -> bool {
    static WORDS: LazyLock<Vec<String>> = LazyLock::new(|| {
        crate::i18n::Lang::ALL
            .iter()
            .map(|&lang| crate::i18n::t(lang, "저장").to_lowercase())
            .filter(|w| !w.contains(char::is_whitespace))
            .collect()
    });
    let word = word.trim_end_matches(['.', ',', '!', '?']).to_lowercase();
    WORDS.contains(&word)
}

/// Chinese, Japanese: scripts that put no spaces between words.
fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

/// The words of a sentence. Latin letters inside Chinese or Japanese are a word of their own
/// ("WordとPDFで" says Word and PDF); a word with a slash is a path and stays whole.
fn sentence_words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for word in text.split_whitespace() {
        if word.contains(['/', '\\']) {
            out.push(word);
            continue;
        }
        let mut start = 0;
        let mut prev: Option<bool> = None;
        for (i, c) in word.char_indices() {
            let kind = if c.is_ascii_alphanumeric() {
                Some(true)
            } else if is_cjk(c) {
                Some(false)
            } else {
                None
            };
            if prev.is_some() && kind.is_some() && prev != kind {
                out.push(&word[start..i]);
                start = i;
            }
            prev = kind;
        }
        out.push(&word[start..]);
    }
    out
}

/// Whether a line is a sentence rather than a path. A word holding a slash or a dot is
/// part of a path, so `바탕화면/저장본.md` stays one.
fn is_sentence(line: &str) -> bool {
    // Quotes of every language the app speaks: „…“, «…», »…«, ”…”, ‘…’, 「…」.
    if line.contains(['"', '“', '「', '『', '„', '«', '»', '”', '‘']) {
        return true;
    }
    let first = line.split_whitespace().next().unwrap_or("").to_lowercase();
    if ["save", "export", "write", "create", "make"].contains(&first.as_str()) && line.contains(' ')
    {
        return true;
    }
    // "save" in the UI's languages, where they put it: first, or last ("… speichern").
    let last = line.split_whitespace().next_back().unwrap_or("");
    if line.contains(' ') && (is_save_word(&first) || is_save_word(last)) {
        return true;
    }
    sentence_words(line).into_iter().any(|word| {
        let word = word.trim_end_matches(['.', ',', '!', '?']);
        if word.contains(['/', '\\', '.']) {
            return false;
        }
        let bare = without_particle(word);
        is_verb(word)
            || (bare != word && (format_of(word).is_some() || folder_named(word, None).is_some()))
            || word.ends_with("파일로")
            || word.ends_with("형식으로")
    })
}

/// The shell folder a word names. "문서" is that folder only when said so, since "문서로"
/// and "워드 문서" mean a document.
fn folder_named(word: &str, next: Option<&str>) -> Option<&'static str> {
    let bare = without_particle(word).to_lowercase();
    match bare.as_str() {
        "바탕화면" | "바탕" | "데스크톱" | "desktop" => Some("바탕화면"),
        "다운로드" | "downloads" | "download" => Some("다운로드"),
        "내문서" | "documents" => Some("문서"),
        "문서"
            if word.ends_with('에')
                || word.ends_with("에다")
                || word.ends_with("에다가")
                || next.is_some_and(|n| n.starts_with("폴더")) =>
        {
            Some("문서")
        }
        _ => None,
    }
}

/// A name Windows can store: its forbidden characters go, and it ends in neither dot nor space.
fn clean_name(name: &str) -> String {
    let kept: String = name
        .chars()
        .filter(|c| !"\\/:*?\"<>|".contains(*c) && !c.is_control())
        .collect();
    kept.trim().trim_end_matches(['.', ' ']).to_string()
}

/// A drive or network path, one from the home folder, or (but on Windows) from the root. A
/// network one must reach [`spelled`], which refuses it, rather than lose its slashes and
/// become a file name.
fn is_full_path(word: &str) -> bool {
    if word.starts_with("~/")
        || word.starts_with(r"~\")
        || !cfg!(windows) && word.len() > 1 && word.starts_with('/')
    {
        return true;
    }
    let bytes = word.as_bytes();
    (bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || word.starts_with(r"\\")
        || word.starts_with("//")
}

fn split_extension(word: &str) -> Option<(&str, &str)> {
    let (stem, ext) = word.rsplit_once('.')?;
    // A digit first is a version, as in "보고서 v1.2".
    (!stem.is_empty()
        && (1..=8).contains(&ext.len())
        && ext.as_bytes()[0].is_ascii_alphabetic()
        && ext.bytes().all(|b| b.is_ascii_alphanumeric()))
    .then_some((stem, ext))
}

/// The locations a sentence asks for, as a path the node would accept.
fn sentence_locations(line: &str, title: &str) -> Vec<String> {
    static QUOTED: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r#""([^"]+)"|'([^']+)'|“([^”]+)”|‘([^’]+)’|「([^」]+)」|『([^』]+)』|„([^“”]+)[“”]|«\s*([^»]+?)\s*»|»([^«]+)«|”([^”]+)”"#,
        )
        .unwrap()
    });
    let mut rest = line.to_string();
    let mut name: Option<String> = None;
    let mut full_path: Option<String> = None;
    let mut quoted_format: Option<String> = None;
    for found in QUOTED.captures_iter(line) {
        let inner = found
            .iter()
            .skip(1)
            .flatten()
            .next()
            .map_or("", |m| m.as_str());
        if is_full_path(inner) {
            full_path = Some(inner.to_string());
        } else if name.is_none() {
            match split_extension(inner) {
                Some((stem, ext)) => {
                    name = Some(stem.to_string());
                    quoted_format = Some(ext.to_ascii_lowercase());
                }
                None => name = Some(inner.to_string()),
            }
        }
        rest = rest.replace(&found[0], " ");
    }
    let words: Vec<&str> = sentence_words(&rest)
        .into_iter()
        .map(|w| w.trim_end_matches([',', '!', '?']).trim_end_matches('.'))
        .filter(|w| !w.is_empty())
        .collect();
    let mut folder: Option<&str> = None;
    let mut subfolder: Option<String> = None;
    let mut formats: Vec<String> = Vec::new();
    let mut left: Vec<&str> = Vec::new();
    for (i, word) in words.iter().enumerate() {
        let next = words.get(i + 1).copied();
        if is_full_path(word) {
            full_path = Some(without_particle(word).to_string());
        } else if let Some(found) = folder_named(word, next) {
            folder = Some(found);
        } else if next.is_some_and(|n| n.starts_with("폴더")) {
            subfolder = Some(clean_name(word));
        } else if *word == "한글"
            && next.is_some_and(|n| n.starts_with("파일") || n.starts_with("문서"))
        {
            if !formats.iter().any(|f| f == "hwpx") {
                formats.push("hwpx".to_string());
            }
        } else if let Some(ext) = format_of(word) {
            if !formats.iter().any(|f| f == ext) {
                formats.push(ext.to_string());
            }
        } else if let Some((stem, ext)) = split_extension(without_particle(word)) {
            let ext = ext.to_ascii_lowercase();
            if !formats.contains(&ext) {
                formats.push(ext);
            }
            name = Some(stem.to_string());
        } else if !is_verb(word)
            && !is_save_word(word)
            && !FILLERS.contains(&word.to_lowercase().as_str())
            && !FILLERS.contains(&without_particle(word).to_lowercase().as_str())
        {
            left.push(word);
        }
    }
    let spoken = match left.split_last() {
        Some((last, head)) => {
            let mut parts = head.to_vec();
            parts.push(name_stem(last));
            parts.join(" ")
        }
        None => String::new(),
    };
    let name = [name.unwrap_or(spoken).as_str(), title, "출력"]
        .iter()
        .map(|n| clean_name(n))
        .find(|n| !n.is_empty())
        .unwrap_or_default();
    // A full path in the sentence is the file when it has an extension, else the folder.
    if let Some(path) = &full_path {
        let last = path.rsplit(['\\', '/']).next().unwrap_or("");
        if formats.is_empty() && split_extension(last).is_some() {
            return vec![path.clone()];
        }
    }
    if formats.is_empty() {
        formats.push(quoted_format.unwrap_or_else(|| "txt".to_string()));
    }
    let base = match (&full_path, folder) {
        (Some(path), _) => path.trim_end_matches(['\\', '/']).to_string(),
        (None, Some(folder)) => folder.to_string(),
        (None, None) => "바탕화면".to_string(),
    };
    let base = match subfolder.filter(|s| !s.is_empty()) {
        Some(sub) => format!("{base}\\{sub}"),
        None => base,
    };
    formats
        .iter()
        .map(|ext| format!("{base}\\{name}.{ext}"))
        .collect()
}

/// The files a node's text asks for: one line each, a path or a sentence.
pub fn locations(spec: &str, title: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in spec.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if is_sentence(line) {
            out.extend(sentence_locations(line, title));
        } else {
            out.push(line.to_string());
        }
    }
    out
}

/// Every file a node's text asks for, checked; at least one, or the reason there is none.
pub fn targets(spec: &str, title: &str) -> Result<Vec<PathBuf>, String> {
    let wanted = locations(spec, title);
    if wanted.is_empty() {
        return target("").map(|path| vec![path]);
    }
    if wanted.len() > MAX_FILES {
        return Err("한 노드에서 파일은 10개까지 저장할 수 있습니다".to_string());
    }
    wanted.iter().map(|w| target(w)).collect()
}

/// A file this app generated, when the input is only its path (an image or audio node's
/// output). Text from elsewhere that looks like a path is not read.
pub fn own_media(text: &str) -> Option<PathBuf> {
    let text = text.trim();
    let path = Path::new(text);
    (crate::media::is_own_media(text) && path.is_file()).then(|| path.to_path_buf())
}

/// Saves `text` in the form each file's name asks for. Stops at the first failure and says
/// what was already saved.
#[cfg(test)]
pub fn save_all(
    lang: crate::i18n::Lang,
    paths: &[PathBuf],
    text: &str,
    title: &str,
    design: &crate::reportdesign::Design,
) -> Result<String, String> {
    save_all_form(lang, paths, text, title, design, (None, false))
}

/// `save_all` with the node's company form: each file of the form's kind is the form
/// filled in from `text` (`formfill`), with the form's own properties. `ai`: an AI wrote the
/// text, and every other file says so in its properties (`aimark`).
pub fn save_all_form(
    lang: crate::i18n::Lang,
    paths: &[PathBuf],
    text: &str,
    title: &str,
    design: &crate::reportdesign::Design,
    (form, ai): (Option<&str>, bool),
) -> Result<String, String> {
    let media = own_media(text);
    let own = |path: &Path, bytes: Vec<u8>| {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        match ai {
            true => write(path, &crate::aimark::marked(ext, bytes)),
            false => write(path, &bytes),
        }
    };
    if let Some(form) = form
        && media.is_none()
        && !paths.iter().any(|p| crate::formfill::fills(form, p))
    {
        let ext = format!(".{}", crate::formfill::made_extension(form));
        return Err(format!(
            "양식({ext})에 맞는 저장 파일이 없습니다. 저장할 파일 이름을 {ext}로 쓰세요"
        ));
    }
    let mut written: Vec<String> = Vec::new();
    let mut blank = None;
    for path in paths {
        let made = match (&media, form) {
            (Some(source), _) => copy_media(source, path),
            (None, Some(form)) if crate::formfill::fills(form, path) => {
                crate::formfill::fill_file(form, text, design).and_then(|filled| {
                    blank = crate::formfill::blank_line(lang, &filled.blank);
                    write(path, &filled.bytes)
                })
            }
            // Laid out by the app: a model's HTML, SVG or XHTML kept as written ran its
            // scripts when opened, and what the model wrote may come from a web page.
            (None, _) => crate::filegen::render_as_text(lang, path, text, title, design)
                .and_then(|bytes| own(path, bytes)),
        };
        match made {
            Ok(done) => {
                written.push(crate::i18n::t(lang, "[저장됨] {path}").replace("{path}", &done))
            }
            Err(e) if written.is_empty() => return Err(e),
            Err(e) => return Err(format!("{e}\n{}", written.join("\n"))),
        }
    }
    // After the files, whose lines are read by their mark.
    written.extend(blank);
    Ok(written.join("\n"))
}

/// Keeps a generated picture or sound what it is, whatever extension the sentence implied.
fn copy_media(source: &Path, path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(source).map_err(|e| format!("저장 실패: {e}"))?;
    match source.extension() {
        Some(ext) => write(&path.with_extension(ext), &bytes),
        None => write(path, &bytes),
    }
}

/// Saves `content` at `path`, making its folders. An existing file is never replaced.
pub fn write(path: &Path, content: &[u8]) -> Result<String, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("저장 실패: {e}"))?;
    }
    crate::exec::write_new(path, content)
}

fn folder_of(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

/// Whether a person has approved this file's own folder (its subfolders are separate).
pub fn folder_approved(approved: &[String], path: &Path) -> bool {
    let folder = lower(folder_of(path));
    approved.iter().any(|f| lower(Path::new(f)) == folder)
}

/// Remembers this file's folder as approved.
pub fn approve_folder(approved: &mut Vec<String>, path: &Path) {
    if !folder_approved(approved, path) {
        approved.push(folder_of(path).display().to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder deleted and made again by something else while a place in it is looked at.
    #[test]
    fn a_folder_being_deleted_is_not_somewhere_else() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let root = std::env::temp_dir().join(format!("symphony-gone-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let root = real_path(&root);
        let docs = root.join("documents");
        let want = docs.join("x").join("a.docx");
        let stop = AtomicBool::new(false);
        let odd = std::thread::scope(|s| {
            s.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    let _ = std::fs::create_dir_all(docs.join("x"));
                    let _ = std::fs::remove_dir_all(&docs);
                }
            });
            let end = std::time::Instant::now() + std::time::Duration::from_millis(1500);
            let mut odd = None;
            while odd.is_none() && std::time::Instant::now() < end {
                odd = Some(real_path(&want)).filter(|got| *got != want);
            }
            stop.store(true, Ordering::Relaxed);
            odd
        });
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(odd, None);
    }

    fn cleanup(path: &Path) {
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn this_pcs_real_folders_are_found_but_tests_use_stand_ins() {
        // Read only: nothing is written to any of these.
        let real = real_known_folders();
        for path in [&real.desktop, &real.documents] {
            assert!(path.is_absolute(), "{}", path.display());
            // A Linux without a desktop (a server, the CI) has none of them.
            #[cfg(not(target_os = "linux"))]
            assert!(path.is_dir(), "{}", path.display());
        }
        let startup = real_startup_folders();
        #[cfg(target_os = "linux")]
        assert!(
            startup.iter().any(|f| f.ends_with("autostart"))
                && startup.iter().all(|f| f.is_absolute()),
            "{startup:?}"
        );
        #[cfg(not(any(windows, target_os = "linux")))]
        assert!(startup.contains(&real.desktop.with_file_name("Library").join("LaunchAgents")));
        #[cfg(windows)]
        let appdata = PathBuf::from(std::env::var("APPDATA").unwrap());
        #[cfg(windows)]
        assert!(
            startup.iter().any(|f| lower(f)
                == lower(&appdata.join(r"Microsoft\Windows\Start Menu\Programs\Startup"))),
            "{startup:?}"
        );
        let temp = std::env::temp_dir();
        let stand_ins = known_folders();
        for path in [
            &stand_ins.desktop,
            &stand_ins.documents,
            &stand_ins.downloads,
        ] {
            assert!(path.starts_with(&temp), "{}", path.display());
        }
        assert!(startup_folders().iter().all(|f| f.starts_with(&temp)));
    }

    #[test]
    fn locations_name_the_shell_folders() {
        let folders = known_folders();
        let at = |raw: &str| target(raw).unwrap();
        let ends = |path: PathBuf, base: &Path, rest: &str| {
            assert_eq!(lower(&path), lower(&real_path(&base.join(rest))));
        };
        ends(at("바탕화면/요약.md"), &folders.desktop, "요약.md");
        ends(at("DESKTOP\\a\\b.txt"), &folders.desktop, r"a\b.txt");
        ends(at("문서/요약.md"), &folders.documents, "요약.md");
        ends(at("Documents/요약.md"), &folders.documents, "요약.md");
        ends(at("다운로드/요약.md"), &folders.downloads, "요약.md");
        ends(at("downloads/요약.md"), &folders.downloads, "요약.md");
        // Only a name: the Desktop.
        ends(at("요약.md"), &folders.desktop, "요약.md");
        ends(at("바탕화면.md"), &folders.desktop, "바탕화면.md");
        // A full path stays where it says.
        let elsewhere = std::env::temp_dir().join("pc_sysout_full.txt");
        assert_eq!(
            lower(&at(&elsewhere.display().to_string())),
            lower(&real_path(&elsewhere))
        );
    }

    #[test]
    fn locations_that_cannot_be_written_are_refused() {
        for (raw, why) in [
            ("", "비어"),
            ("바탕화면", "파일 이름"),
            ("바탕화면/", "파일 이름"),
            (r"C:\x\", "파일 이름"),
            ("바탕화면/nul.txt", "장치"),
            ("바탕화면/COM1", "장치"),
            ("바탕화면/끝점.", "끝에"),
            (r"\\server\share\a.txt", "네트워크"),
            ("//server/share/a.txt", "네트워크"),
            (r"\\?\C:\a.txt", "네트워크"),
            (r"\\.\PhysicalDrive0", "네트워크"),
            (r"\??\C:\a.txt", "네트워크"),
            #[cfg(windows)]
            (r"\Windows\a.txt", "드라이브"),
            #[cfg(windows)]
            ("C:relative.txt", "드라이브"),
            #[cfg(windows)]
            ("C:", "드라이브"),
            (r"C:\a.txt:stream", "':'"),
            ("바탕화면/a.txt:stream", "':'"),
        ] {
            let err = target(raw).unwrap_err();
            assert!(err.contains(why), "{raw}: {err}");
        }
        assert!(
            target("바탕화면/끝폴더 /a.txt")
                .unwrap_err()
                .contains("끝에")
        );
    }

    #[test]
    fn files_windows_would_run_are_refused() {
        for name in [
            "run.bat",
            "x.PS1",
            "link.lnk",
            "tool.exe",
            "a.vbs",
            "a.txt.exe",
            "site.url",
            "app.appref-ms",
            "h.chm",
            "s.inf",
            // Run by Python, read by Explorer, or a Git hook (no extension).
            "start.pth",
            "x.py",
            "share.library-ms",
            "Desktop.ini",
            "pre-commit",
        ] {
            let err = target(&format!("바탕화면/{name}")).unwrap_err();
            assert!(err.contains("실행될 수 있는"), "{name}: {err}");
        }
        assert!(target("바탕화면/notes.md").is_ok());
        assert!(
            target("바탕화면/data.ini").is_ok(),
            "other .ini files are data"
        );
    }

    /// A copied card's place, with `~` for the person's own folder, is that folder: on
    /// Windows it was a folder named `~` on the desktop (12-24).
    #[test]
    fn a_place_in_the_home_folder_is_there() {
        let want = real_path(&home()).join("pc_never_made").join("a.txt");
        for said in ["~/pc_never_made/a.txt", r"~\pc_never_made\a.txt"] {
            assert_eq!(target(said).unwrap(), want);
            assert_eq!(
                targets(&format!("{said}로 저장해줘"), "t").unwrap(),
                std::slice::from_ref(&want)
            );
        }
        let out = target(r"~\..\pc_never_made\a.txt");
        assert!(
            out.is_err() || !out.unwrap().starts_with(home()),
            "`..` is not hidden"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn full_paths_start_at_the_root_or_home_folder() {
        for name in [
            "run.command",
            "x.sh",
            "a.PLIST",
            "evil.app",
            "l.webloc",
            "a.AppImage",
            "a.deb",
            "x.desktop",
            "a.service",
        ] {
            let err = target(&format!("바탕화면/{name}")).unwrap_err();
            assert!(err.contains("실행될 수 있는"), "{name}: {err}");
        }
        // Folders below a shell folder are folders, not a name with a backslash in it.
        let nested = target(r"바탕화면\a\b.txt").unwrap();
        assert_eq!(nested.file_name().unwrap(), "b.txt");
        assert_eq!(nested.parent().unwrap().file_name().unwrap(), "a");
        assert_eq!(
            target("~/pc_never_made/a.txt").unwrap(),
            real_path(&home()).join("pc_never_made/a.txt")
        );
        let full = std::env::temp_dir().join("pc_never_made/보고서.docx");
        let said = format!("{}로 저장해줘", full.display());
        assert_eq!(targets(&said, "t").unwrap(), [real_path(&full)]);
    }

    /// Repro 2026-12-12: a zipped Python app (`.pyz` runs on a double-click) and other
    /// kinds Windows runs were saved; `..` after a named folder left it.
    #[test]
    fn repro_1212_more_runnable_kinds_and_dot_dot_are_refused() {
        for name in [
            "app.pyz",
            "app.PYZW",
            "m.pyc",
            "t.ps1xml",
            "p.msix",
            "i.appinstaller",
            "x.settingcontent-ms",
            "l.library-ms",
            "s.url",
            "k.lnk",
            "a.appref-ms",
        ] {
            let err = target(&format!("바탕화면/{name}")).unwrap_err();
            assert!(err.contains("실행될 수 있는"), "{name}: {err}");
        }
        for raw in [
            r"바탕화면\..\AppData\Roaming\pip\pip.ini",
            "문서/a/../../b.txt",
            "../밖.txt",
            r"다운로드\..\..\x.md",
        ] {
            let err = target(raw).unwrap_err();
            assert!(err.contains("'..'"), "{raw}: {err}");
        }
        // `..` that stays inside is a place in that folder.
        let folders = known_folders();
        assert_eq!(
            lower(&target("문서/a/../b.txt").unwrap()),
            lower(&real_path(&folders.documents.join("b.txt")))
        );
    }

    /// Repro 2026-12-12: the system output node saved the model's HTML (and SVG, XHTML)
    /// as written, its scripts able to run when the file was opened.
    #[test]
    fn repro_1212_pages_the_model_wrote_are_saved_as_text() {
        let root = stand_in("documents").join("pages");
        cleanup(&root);
        let page = "<!doctype html><html><body><script>alert(1)</script>답</body></html>";
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";
        for (name, text) in [("a.html", page), ("b.xhtml", page), ("c.svg", svg)] {
            let path = root.join(name);
            save_all(
                crate::i18n::Lang::Ko,
                std::slice::from_ref(&path),
                text,
                "제목",
                &crate::reportdesign::Design::plain(),
            )
            .unwrap();
            let saved = std::fs::read_to_string(&path).unwrap();
            assert!(!saved.contains("<script"), "{name}: {saved}");
            assert!(
                saved.contains("&lt;script&gt;"),
                "{name}: shown as text: {saved}"
            );
        }
        cleanup(&root);
    }

    /// Another spelling of the (stand-in) Startup folder is the same folder.
    #[test]
    fn every_spelling_of_a_startup_folder_is_refused() {
        let folder = startup_folders()[0].clone();
        std::fs::create_dir_all(&folder).unwrap();
        let work = stand_in("spellings");
        std::fs::create_dir_all(&work).unwrap();
        let name = folder.file_name().unwrap().to_str().unwrap().to_string();
        let parent = folder.parent().unwrap().display().to_string();
        let junction = work.join("to_startup");
        #[cfg(windows)]
        let made = std::process::Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&junction)
            .arg(&folder)
            .output()
            .is_ok_and(|out| out.status.success());
        #[cfg(not(windows))]
        let made = std::os::unix::fs::symlink(&folder, &junction).is_ok();
        assert!(made, "no junction");
        for path in [
            format!(r"{}\a.txt", folder.display()),
            format!(r"{parent}\never_made\..\{name}\a.txt"),
            format!(r"{parent}\.\{name}\a.txt"),
            format!(r"{parent}\\{name}\b.txt"),
            format!("{}/{}/c.txt", parent.replace('\\', "/"), name),
            format!(r"{}\{}\d.txt", parent, name.to_uppercase()),
            format!(r"{}\sub\e.txt", folder.display()),
            junction.join("f.txt").display().to_string(),
        ] {
            let err = target(&path).unwrap_err();
            assert!(err.contains("시작프로그램"), "{path}: {err}");
        }
        let _ = std::fs::remove_dir(&junction);
        // A name that merely starts the same is another folder.
        assert!(target(&format!(r"{parent}\{name}2\a.txt")).is_ok());
        cleanup(&work);
    }

    #[test]
    fn a_folder_is_not_a_file() {
        let folder = stand_in("documents").join("is_folder");
        std::fs::create_dir_all(&folder).unwrap();
        let err = target("문서/is_folder").unwrap_err();
        assert!(err.contains("폴더입니다"), "{err}");
        cleanup(&folder);
    }

    #[test]
    fn writing_makes_folders_and_never_replaces() {
        let root = stand_in("downloads").join("write_test");
        cleanup(&root);
        let path = root.join("sub").join("글.txt");
        let first = write(&path, "첫 글".as_bytes()).unwrap();
        assert_eq!(first, path.display().to_string());
        let second = write(&path, "둘째 글".as_bytes()).unwrap();
        assert!(second.ends_with("글 (2).txt"), "{second}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "첫 글");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "둘째 글");
        cleanup(&root);
    }

    #[test]
    fn refusals_read_in_english_and_keep_the_path() {
        use crate::i18n::{Lang, translated};
        let err = target("바탕화면/실행.exe").unwrap_err();
        let english = translated(Lang::En, &err);
        assert!(
            english.contains("cannot be saved") && english.contains("실행.exe"),
            "{english}"
        );
        let err = target(r"\\server\share\a.txt").unwrap_err();
        let english = translated(Lang::En, &err);
        assert!(
            english.contains("network") && english.contains(r"\\server"),
            "{english}"
        );
    }

    /// (sentence, title, expected locations)
    #[test]
    fn sentences_name_files() {
        for (line, want) in [
            (
                "바탕화면에 회의록을 워드로 저장해줘",
                vec![r"바탕화면\회의록.docx"],
            ),
            (
                "바탕화면에 회의록을 워드 파일로 저장해줘",
                vec![r"바탕화면\회의록.docx"],
            ),
            (
                "문서 폴더에 매출 보고서를 엑셀로 만들어줘",
                vec![r"문서\매출 보고서.xlsx"],
            ),
            ("내 문서에 ... 저장", vec![r"문서\노드.txt"]),
            ("문서에 발표를 피피티로 저장", vec![r"문서\발표.pptx"]),
            (
                "다운로드에 report.pdf로 저장해줘",
                vec![r"다운로드\report.pdf"],
            ),
            (
                "회의록을 워드와 PDF로 저장해줘",
                vec![r"바탕화면\회의록.docx", r"바탕화면\회의록.pdf"],
            ),
            (
                "엑셀, CSV, 제이슨 파일로 내보내줘",
                vec![
                    r"바탕화면\노드.xlsx",
                    r"바탕화면\노드.csv",
                    r"바탕화면\노드.json",
                ],
            ),
            ("워드 문서로 저장", vec![r"바탕화면\노드.docx"]),
            ("한글 파일로 저장", vec![r"바탕화면\노드.hwpx"]),
            ("한글파일로 저장해줘", vec![r"바탕화면\노드.hwpx"]),
            (
                "'주간 보고'라는 이름으로 PDF로 저장",
                vec![r"바탕화면\주간 보고.pdf"],
            ),
            ("\"주간 보고\" 저장", vec![r"바탕화면\주간 보고.txt"]),
            ("\"보고서 v1.2\" 저장", vec![r"바탕화면\보고서 v1.2.txt"]),
            ("\"표.xlsx\" 저장", vec![r"바탕화면\표.xlsx"]),
            (
                "바탕화면 결과 폴더에 요약을 마크다운으로 저장",
                vec![r"바탕화면\결과\요약.md"],
            ),
            (
                r"D:\결과에 요약을 웹페이지로 저장",
                vec![r"D:\결과\요약.html"],
            ),
            (r"D:\결과\요약.docx에 저장", vec![r"D:\결과\요약.docx"]),
            (
                r#""D:\내 결과\a.xlsx"에 저장해줘"#,
                vec![r"D:\내 결과\a.xlsx"],
            ),
            (
                "save report as pdf to desktop",
                vec![r"바탕화면\report.pdf"],
            ),
            (
                "생성AI보고서를 워드로 저장",
                vec![r"바탕화면\생성AI보고서.docx"],
            ),
            ("저장해줘", vec![r"바탕화면\노드.txt"]),
            ("바탕화면에 자료 저장", vec![r"바탕화면\자료.txt"]),
            ("바탕화면에 경로 저장", vec![r"바탕화면\경로.txt"]),
            ("바탕화면에 회의 저장", vec![r"바탕화면\회의.txt"]),
            ("다운로드에 회의를 워드로 저장", vec![r"다운로드\회의.docx"]),
            ("보고서로 저장", vec![r"바탕화면\보고서.txt"]),
        ] {
            assert_eq!(locations(line, "노드"), want, "{line}");
        }
        // No title to fall back on.
        assert_eq!(locations("저장해줘", " "), vec![r"바탕화면\출력.txt"]);
        // A name is made safe for Windows.
        assert_eq!(
            locations("저장 \"a/b:c?\"", "노드"),
            vec![r"바탕화면\abc.txt"]
        );
    }

    /// I2: the example the node shows, in every UI language, saves the file it names as
    /// Word and PDF, and sentences in other languages are sentences.
    #[test]
    fn the_example_and_sentences_work_in_every_language() {
        use crate::i18n::{Lang, t};
        for lang in Lang::ALL {
            let hint = t(lang, "예: 바탕화면에 회의록을 워드와 PDF로 저장해줘");
            let words: Vec<&str> = hint.split_whitespace().collect();
            // As typed after the "e.g." that leads it ("z. B.", "p. ej.").
            let works = (0..words.len().min(4)).any(|skip| {
                let got = locations(&words[skip..].join(" "), "노드");
                let names: Vec<&str> = got
                    .iter()
                    .filter_map(|l| l.strip_prefix(r"바탕화면\"))
                    .filter_map(|l| l.rsplit_once('.'))
                    .map(|(name, _)| name)
                    .collect();
                let exts: Vec<&str> = got
                    .iter()
                    .filter_map(|l| l.rsplit_once('.'))
                    .map(|(_, e)| e)
                    .collect();
                // Word and PDF on the desktop, under one short name (the quoted one), not
                // the words around it.
                exts == ["docx", "pdf"]
                    && names.len() == 2
                    && names[0] == names[1]
                    && names[0].split_whitespace().count() <= 2
            });
            assert!(works, "{}: {hint}", lang.code());
        }
        for (line, want) in [
            // Quotes of other languages name the file.
            (
                "Datei „Bericht“ als PDF speichern",
                vec![r"바탕화면\Bericht.pdf"],
            ),
            (
                "le fichier « rapport » en pdf",
                vec![r"바탕화면\rapport.pdf"],
            ),
            ("gem »rapport« som pdf", vec![r"바탕화면\rapport.pdf"]),
            ("spara ”rapport” som pdf", vec![r"바탕화면\rapport.pdf"]),
            // A case ending after a mark, and Latin words inside Japanese.
            (
                "mentsd a „jelentés” fájlt PDF-ként",
                vec![r"바탕화면\jelentés.pdf"],
            ),
            (
                "「議事録」をWordとPDFで保存",
                vec![r"바탕화면\議事録.docx", r"바탕화면\議事録.pdf"],
            ),
            // "Save" in the person's language, first or last, makes a sentence.
            (
                "Bericht als PDF speichern",
                vec![r"바탕화면\Bericht als.pdf"],
            ),
            (
                "guardar informe como pdf",
                vec![r"바탕화면\informe como.pdf"],
            ),
        ] {
            assert_eq!(locations(line, "노드"), want, "{line}");
        }
    }

    #[test]
    fn paths_stay_paths() {
        for line in [
            "바탕화면/저장본.md",
            "요약.md",
            "확장자없음",
            "문서/보고서 초안.txt",
            r"D:\저장 폴더\워드로.txt",
            "엑셀",
            // A word that is "save" somewhere, inside a path with spaces.
            "my gem file.txt",
            r"D:\報告AI\a.docx",
        ] {
            assert_eq!(locations(line, "노드"), vec![line], "{line}");
        }
    }

    #[test]
    fn each_line_is_its_own_file_and_the_count_is_capped() {
        assert_eq!(
            locations("a.txt\n\n바탕화면에 b를 워드로 저장\n", "노드"),
            vec!["a.txt", r"바탕화면\b.docx"]
        );
        let eleven: String = (0..11).map(|i| format!("{i}.txt\n")).collect();
        assert!(targets(&eleven, "노드").unwrap_err().contains("10개"));
        let ten: String = (0..10).map(|i| format!("{i}.txt\n")).collect();
        assert_eq!(targets(&ten, "노드").unwrap().len(), 10);
        assert!(targets("  \n", "노드").unwrap_err().contains("비어"));
    }

    /// A sentence goes through the same refusals as a typed path.
    #[test]
    fn sentences_cannot_reach_what_paths_cannot() {
        for (line, why) in [
            (r"\\server\share에 워드로 저장", "네트워크"),
            (r#""\\server\share\a.docx"에 저장해줘"#, "네트워크"),
            ("//server/share에 PDF로 저장", "네트워크"),
            ("바탕화면에 a.exe로 저장해줘", "실행될 수 있는"),
            ("\"run.bat\" 저장", "실행될 수 있는"),
        ] {
            let err = targets(line, "노드").unwrap_err();
            assert!(err.contains(why), "{line}: {err}");
        }
    }

    #[test]
    fn a_document_is_built_for_each_name() {
        let root = stand_in("documents").join("save_all");
        cleanup(&root);
        let (docx, txt) = (root.join("a.docx"), root.join("a.txt"));
        let done = save_all(
            crate::i18n::Lang::Ko,
            &[docx.clone(), txt.clone()],
            "# 글",
            "제목",
            &crate::reportdesign::Design::plain(),
        )
        .unwrap();
        assert_eq!(
            done,
            format!("[저장됨] {}\n[저장됨] {}", docx.display(), txt.display())
        );
        assert!(std::fs::read(&docx).unwrap().starts_with(b"PK"));
        assert_eq!(std::fs::read_to_string(&txt).unwrap(), "# 글");
        // The second fails: the first is still reported.
        let bad = root.join("없는").join("a.txt");
        std::fs::write(root.join("없는"), "a file where a folder must go").unwrap();
        let err = save_all(
            crate::i18n::Lang::Ko,
            &[root.join("b.txt"), bad],
            "글",
            "제목",
            &crate::reportdesign::Design::plain(),
        )
        .unwrap_err();
        assert!(err.contains("저장 실패") && err.contains("b.txt"), "{err}");
        cleanup(&root);
    }

    #[test]
    fn only_this_apps_own_media_is_copied() {
        let root = stand_in("downloads").join("media");
        cleanup(&root);
        let source = crate::media::save_media(
            &format!("sysout_{}", std::process::id()),
            "png",
            b"\x89PNG not really",
        )
        .unwrap();
        let wanted = root.join("그림.txt");
        let done = save_all(
            crate::i18n::Lang::Ko,
            std::slice::from_ref(&wanted),
            &source.display().to_string(),
            "제목",
            &crate::reportdesign::Design::plain(),
        )
        .unwrap();
        assert!(done.ends_with("그림.png"), "{done}");
        assert_eq!(
            std::fs::read(root.join("그림.png")).unwrap(),
            b"\x89PNG not really"
        );
        // Any other path in the text is only text.
        let secret = root.join("secret.txt");
        std::fs::write(&secret, "비밀").unwrap();
        let copy = root.join("out.txt");
        let text = secret.display().to_string();
        save_all(
            crate::i18n::Lang::Ko,
            std::slice::from_ref(&copy),
            &text,
            "제목",
            &crate::reportdesign::Design::plain(),
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), text);
        let _ = std::fs::remove_file(&source);
        cleanup(&root);
    }

    #[test]
    fn approval_covers_one_folder() {
        let mut approved = Vec::new();
        let file = native(r"C:\Out\a.txt");
        assert!(!folder_approved(&approved, &file));
        approve_folder(&mut approved, &file);
        approve_folder(&mut approved, &native(r"C:\OUT\b.txt"));
        assert_eq!(approved, vec![native(r"C:\Out").display().to_string()]);
        assert!(folder_approved(&approved, &native(r"c:\out\other.md")));
        assert!(!folder_approved(&approved, &native(r"C:\Out\sub\a.txt")));
        assert!(!folder_approved(&approved, &native(r"C:\Out2\a.txt")));
    }
}
