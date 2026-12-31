//! UI strings in 34 languages. Keys are the Korean source. English is the table below; the
//! other languages are `src/locales/<code>.json` (Korean key → text, packed into the
//! program by build.rs), and fall back to English, then to the Korean source, for a key
//! they do not have.
use std::collections::HashMap;
use std::sync::{LazyLock, OnceLock};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Lang {
    #[default]
    #[serde(rename = "ko")]
    Ko,
    #[serde(rename = "en")]
    En,
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "zh-TW")]
    ZhTw,
    #[serde(rename = "ja")]
    Ja,
    #[serde(rename = "es")]
    Es,
    #[serde(rename = "fr")]
    Fr,
    #[serde(rename = "de")]
    De,
    #[serde(rename = "pt")]
    Pt,
    #[serde(rename = "ru")]
    Ru,
    #[serde(rename = "it")]
    It,
    #[serde(rename = "tr")]
    Tr,
    #[serde(rename = "vi")]
    Vi,
    #[serde(rename = "id")]
    Id,
    #[serde(rename = "ms")]
    Ms,
    #[serde(rename = "pl")]
    Pl,
    #[serde(rename = "uk")]
    Uk,
    #[serde(rename = "nl")]
    Nl,
    #[serde(rename = "fil")]
    Fil,
    #[serde(rename = "sw")]
    Sw,
    #[serde(rename = "ro")]
    Ro,
    #[serde(rename = "cs")]
    Cs,
    #[serde(rename = "el")]
    El,
    #[serde(rename = "hu")]
    Hu,
    #[serde(rename = "sv")]
    Sv,
    #[serde(rename = "uz")]
    Uz,
    #[serde(rename = "az")]
    Az,
    #[serde(rename = "da")]
    Da,
    #[serde(rename = "fi")]
    Fi,
    #[serde(rename = "nb")]
    Nb,
    #[serde(rename = "sk")]
    Sk,
    #[serde(rename = "bg")]
    Bg,
    #[serde(rename = "hr")]
    Hr,
    #[serde(rename = "sr")]
    Sr,
}

impl Lang {
    /// Every language the app speaks, in the order the picker lists them.
    pub const ALL: [Lang; 34] = [
        Lang::Ko,
        Lang::En,
        Lang::ZhCn,
        Lang::ZhTw,
        Lang::Ja,
        Lang::Es,
        Lang::Fr,
        Lang::De,
        Lang::Pt,
        Lang::Ru,
        Lang::It,
        Lang::Tr,
        Lang::Vi,
        Lang::Id,
        Lang::Ms,
        Lang::Pl,
        Lang::Uk,
        Lang::Nl,
        Lang::Fil,
        Lang::Sw,
        Lang::Ro,
        Lang::Cs,
        Lang::El,
        Lang::Hu,
        Lang::Sv,
        Lang::Uz,
        Lang::Az,
        Lang::Da,
        Lang::Fi,
        Lang::Nb,
        Lang::Sk,
        Lang::Bg,
        Lang::Hr,
        Lang::Sr,
    ];

    /// The BCP 47 tag, as saved in the settings and used for the locale file's name.
    pub fn code(self) -> &'static str {
        match self {
            Self::Ko => "ko",
            Self::En => "en",
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::Ja => "ja",
            Self::Es => "es",
            Self::Fr => "fr",
            Self::De => "de",
            Self::Pt => "pt",
            Self::Ru => "ru",
            Self::It => "it",
            Self::Tr => "tr",
            Self::Vi => "vi",
            Self::Id => "id",
            Self::Ms => "ms",
            Self::Pl => "pl",
            Self::Uk => "uk",
            Self::Nl => "nl",
            Self::Fil => "fil",
            Self::Sw => "sw",
            Self::Ro => "ro",
            Self::Cs => "cs",
            Self::El => "el",
            Self::Hu => "hu",
            Self::Sv => "sv",
            Self::Uz => "uz",
            Self::Az => "az",
            Self::Da => "da",
            Self::Fi => "fi",
            Self::Nb => "nb",
            Self::Sk => "sk",
            Self::Bg => "bg",
            Self::Hr => "hr",
            Self::Sr => "sr",
        }
    }

    /// Its own name, as its speakers write it (the picker shows each in its own script).
    pub fn label(&self) -> &'static str {
        match self {
            Self::Ko => "한국어",
            Self::En => "English",
            Self::ZhCn => "简体中文",
            Self::ZhTw => "繁體中文",
            Self::Ja => "日本語",
            Self::Es => "Español",
            Self::Fr => "Français",
            Self::De => "Deutsch",
            Self::Pt => "Português",
            Self::Ru => "Русский",
            Self::It => "Italiano",
            Self::Tr => "Türkçe",
            Self::Vi => "Tiếng Việt",
            Self::Id => "Bahasa Indonesia",
            Self::Ms => "Bahasa Melayu",
            Self::Pl => "Polski",
            Self::Uk => "Українська",
            Self::Nl => "Nederlands",
            Self::Fil => "Filipino",
            Self::Sw => "Kiswahili",
            Self::Ro => "Română",
            Self::Cs => "Čeština",
            Self::El => "Ελληνικά",
            Self::Hu => "Magyar",
            Self::Sv => "Svenska",
            Self::Uz => "Oʻzbekcha",
            Self::Az => "Azərbaycanca",
            Self::Da => "Dansk",
            Self::Fi => "Suomi",
            Self::Nb => "Norsk bokmål",
            Self::Sk => "Slovenčina",
            Self::Bg => "Български",
            Self::Hr => "Hrvatski",
            Self::Sr => "Српски",
        }
    }

    /// Its name in English: what a model is told to reply in.
    pub fn english_name(self) -> &'static str {
        match self {
            Self::Ko => "Korean",
            Self::En => "English",
            Self::ZhCn => "Simplified Chinese",
            Self::ZhTw => "Traditional Chinese",
            Self::Ja => "Japanese",
            Self::Es => "Spanish",
            Self::Fr => "French",
            Self::De => "German",
            Self::Pt => "Portuguese",
            Self::Ru => "Russian",
            Self::It => "Italian",
            Self::Tr => "Turkish",
            Self::Vi => "Vietnamese",
            Self::Id => "Indonesian",
            Self::Ms => "Malay",
            Self::Pl => "Polish",
            Self::Uk => "Ukrainian",
            Self::Nl => "Dutch",
            Self::Fil => "Filipino",
            Self::Sw => "Swahili",
            Self::Ro => "Romanian",
            Self::Cs => "Czech",
            Self::El => "Greek",
            Self::Hu => "Hungarian",
            Self::Sv => "Swedish",
            Self::Uz => "Uzbek",
            Self::Az => "Azerbaijani",
            Self::Da => "Danish",
            Self::Fi => "Finnish",
            Self::Nb => "Norwegian",
            Self::Sk => "Slovak",
            Self::Bg => "Bulgarian",
            Self::Hr => "Croatian",
            Self::Sr => "Serbian",
        }
    }

    /// An instruction for a model: the Korean on a Korean screen; on any other the English
    /// (models follow it best) and, when it asks for prose, the language to write it in.
    pub fn instruction(self, ko: &str, en: &str, prose: bool) -> String {
        match self {
            Self::Ko => ko.to_string(),
            _ if prose => format!("{en} Answer in {}.", self.english_name()),
            _ => en.to_string(),
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

/// A packed list of texts (see build.rs), for the life of the program: `t` hands out
/// `&'static str`.
fn unpacked(bytes: &[u8]) -> Vec<&'static str> {
    use std::io::Read as _;
    let mut text = String::new();
    // Packed by this very build: it reads back, or a language shows English.
    if flate2::read::DeflateDecoder::new(bytes)
        .read_to_string(&mut text)
        .is_err()
    {
        return Vec::new();
    }
    let text: &'static str = Box::leak(text.into_boxed_str());
    text.split('\0').collect()
}

/// Where each Korean key is in every language's list.
static KEY_AT: LazyLock<HashMap<&'static str, usize>> = LazyLock::new(|| {
    unpacked(PACKED_KEYS)
        .into_iter()
        .enumerate()
        .map(|(i, key)| (key, i))
        .collect()
});

/// One language's texts, in the order of the keys.
#[derive(Clone, Copy)]
struct Table(&'static [&'static str]);

impl Table {
    /// The language's text for a Korean key, if it has one.
    fn get(&self, ko: &str) -> Option<&'static str> {
        let text = self.0.get(*KEY_AT.get(ko)?).copied()?;
        (text != "\u{1}").then_some(text)
    }
}

/// A language's table, unpacked once, when first asked for. None: Korean and English, which
/// have no locale file.
fn locale(lang: Lang) -> Option<Table> {
    static TABLES: [OnceLock<Table>; Lang::ALL.len()] =
        [const { OnceLock::new() }; Lang::ALL.len()];
    let bytes = packed_texts(lang.code())?;
    let table = TABLES[lang as usize].get_or_init(|| Table(Box::leak(unpacked(bytes).into())));
    Some(*table)
}

/// What `key` reads in every language, each text once: to know again a line the app wrote
/// while the screen was in another language.
pub fn in_every_language(key: &'static str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for text in Lang::ALL.map(|lang| t(lang, key)) {
        if !out.contains(&text) {
            out.push(text);
        }
    }
    out
}

impl Lang {
    /// The language a first run starts in: the system's, when the app speaks it, else
    /// English. Defaulting to Korean gave an English user a Korean first screen and samples.
    pub fn of_system() -> Self {
        #[cfg(test)]
        if let Some(fake) = FAKE_LOCALE.with(|f| f.borrow().clone()) {
            return Self::from_locale(&fake);
        }
        Self::from_locale(&system_locale())
    }

    /// `locale` as a BCP 47 / POSIX tag ("ko-KR", "ko_KR.UTF-8", "zh-Hant-TW"). A language
    /// the app does not speak is English.
    pub fn from_locale(locale: &str) -> Self {
        let lower = locale.trim().to_ascii_lowercase().replace('_', "-");
        let mut parts = lower.split(['-', '.', '@']);
        let primary = parts.next().unwrap_or("");
        let rest: Vec<&str> = parts.collect();
        match primary {
            "ko" => Self::Ko,
            // Traditional where the script or the region says so.
            "zh" if rest
                .iter()
                .any(|p| matches!(*p, "hant" | "tw" | "hk" | "mo")) =>
            {
                Self::ZhTw
            }
            "zh" => Self::ZhCn,
            // Bosnian, which the app does not have, in the nearest language of its letters:
            // Croatian in Latin ones (the Serbian here is Cyrillic), Serbian in Cyrillic.
            "bs" if rest.contains(&"cyrl") => Self::Sr,
            "bs" => Self::Hr,
            // Norwegian of either written form reads Bokmål; Tagalog is Filipino.
            "no" | "nn" => Self::Nb,
            "tl" => Self::Fil,
            other => Self::ALL
                .into_iter()
                .find(|l| l.code() == other)
                .unwrap_or(Self::En),
        }
    }
}

#[cfg(test)]
std::thread_local! {
    /// A system language for the tests on this thread (any machine's own would decide them).
    pub(crate) static FAKE_LOCALE: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

/// The user's UI language tag, "" when unknown.
#[cfg(windows)]
fn system_locale() -> String {
    // kernel32, linked by std on every Windows target: declared here rather than through
    // a new windows-sys feature. The UI language, not the regional format: a Korean
    // Windows with US number formats still reads Korean menus.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // SAFETY: takes no arguments and only returns a LANGID.
    let langid = unsafe { GetUserDefaultUILanguage() };
    langid_tag(langid).to_string()
}

/// A Windows LANGID as the tag `Lang::from_locale` reads: the primary language is the low
/// 10 bits, the sublanguage the high 6.
#[cfg_attr(not(windows), allow(dead_code))]
fn langid_tag(langid: u16) -> &'static str {
    let sub = langid >> 10;
    match langid & 0x3ff {
        0x12 => "ko",
        // Taiwan, Hong Kong, Macau, and the neutral Traditional Chinese (0x7C04).
        0x04 if matches!(sub, 0x01 | 0x03 | 0x05 | 0x1f) => "zh-TW",
        0x04 => "zh-CN",
        0x11 => "ja",
        0x0a => "es",
        0x0c => "fr",
        0x07 => "de",
        0x16 => "pt",
        0x19 => "ru",
        0x10 => "it",
        0x1f => "tr",
        0x2a => "vi",
        0x21 => "id",
        0x3e => "ms",
        0x15 => "pl",
        0x22 => "uk",
        0x13 => "nl",
        0x64 => "fil",
        0x41 => "sw",
        0x18 => "ro",
        0x05 => "cs",
        0x08 => "el",
        0x0e => "hu",
        0x1d => "sv",
        0x43 => "uz",
        0x2c => "az",
        0x06 => "da",
        0x0b => "fi",
        0x14 => "nb",
        0x1b => "sk",
        0x02 => "bg",
        // Croatian, Bosnian and Serbian share a primary id: Croatian is sublanguage 1 (and
        // 4), Bosnian in Latin letters 5 (0x1a and 0x1e neutral), in Cyrillic 8 (0x19),
        // Serbian the rest.
        0x1a if matches!(sub, 0x01 | 0x04) => "hr",
        0x1a if matches!(sub, 0x05 | 0x1a | 0x1e) => "bs-Latn",
        0x1a if matches!(sub, 0x08 | 0x19) => "bs-Cyrl",
        0x1a => "sr",
        _ => "en",
    }
}

#[cfg(not(windows))]
fn system_locale() -> String {
    let set = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.trim().is_empty());
    // An app opened from the Finder gets no LANG: the Mac keeps its language in the
    // global defaults ("ko-KR", "en-US", first the one the menus are in).
    #[cfg(target_os = "macos")]
    if set.is_none() {
        let read = std::process::Command::new("/usr/bin/defaults")
            .args(["read", "-g", "AppleLanguages"])
            .output();
        if let Ok(out) = read
            && out.status.success()
        {
            return first_apple_language(&String::from_utf8_lossy(&out.stdout));
        }
    }
    set.unwrap_or_default()
}

/// The first entry of `defaults read -g AppleLanguages`: `(\n    "ko-KR",\n    "en-US"\n)`.
#[cfg(any(target_os = "macos", test))]
fn first_apple_language(list: &str) -> String {
    list.split([',', '(', ')', '\n'])
        .map(|s| s.trim().trim_matches('"').trim())
        .find(|s| !s.is_empty())
        .unwrap_or("")
        .to_string()
}

/// Look up a UI string. `key` is the Korean source text.
pub fn t(lang: Lang, key: &'static str) -> &'static str {
    // Hints name keys ("... · Ctrl+S"): shown as the person set them.
    crate::commands::current_keys_in(match lang {
        Lang::Ko => key,
        Lang::En => en(key).unwrap_or(key),
        other => locale(other)
            .and_then(|table| table.get(key))
            .or_else(|| en(key))
            .unwrap_or(key),
    })
}

/// `t` for text that is only known at run time, including messages built with `format!`:
/// a table entry whose `{...}` holes the message fills. Unknown text comes back as it is.
pub fn translated(lang: Lang, text: &str) -> String {
    match lang {
        Lang::Ko => text.to_string(),
        other => lookup(other, text)
            .map(str::to_string)
            .or_else(|| from_template(other, text))
            .or_else(|| by_parts(other, text))
            .unwrap_or_else(|| text.to_string()),
    }
}

/// A message no entry knows as a whole, made of known parts: lines (problems joined one
/// per line), "name: message" (a file or a service before its error) and "message
/// (detail)". The known parts are translated, the name and the detail are kept:
/// "a.wav: 녹음에 소리가 없습니다 (ERROR_AUDIO_EMPTY)" read in Korean in every other
/// language.
fn by_parts(lang: Lang, text: &str) -> Option<String> {
    if text.contains('\n') {
        let lines: Vec<String> = text.split('\n').map(|l| translated(lang, l)).collect();
        let joined = lines.join("\n");
        return (joined != text).then_some(joined);
    }
    if let Some((head, tail)) = text.split_once(": ") {
        let shown = translated(lang, tail);
        if shown != tail {
            return Some(format!("{head}: {shown}"));
        }
    }
    let (main, detail) = text.split_once(" (")?;
    let shown = translated(lang, main);
    (shown != main).then(|| format!("{shown} ({detail}"))
}

/// The exact entry for `text` in `lang`, English where that language has none.
fn lookup(lang: Lang, text: &str) -> Option<&'static str> {
    if lang != Lang::En
        && let Some(found) = locale(lang).and_then(|table| table.get(text))
    {
        return Some(found);
    }
    en(text)
}

/// A table string cut at its `{name}` / `{}` holes: one more literal than holes.
struct Cut {
    literals: Vec<&'static str>,
    holes: Vec<&'static str>,
}

fn cut_at_holes(mut rest: &'static str) -> Cut {
    let (mut literals, mut holes) = (Vec::new(), Vec::new());
    let mut from = 0;
    while let Some(open) = rest[from..].find('{').map(|i| i + from) {
        let close = rest[open..].find('}').map(|i| i + open);
        let name = close.map(|c| &rest[open + 1..c]);
        match (close, name) {
            (Some(close), Some(name))
                if !rest[close + 1..].starts_with('}')
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') =>
            {
                literals.push(&rest[..open]);
                holes.push(name);
                rest = &rest[close + 1..];
                from = 0;
            }
            _ => from = open + 1,
        }
    }
    literals.push(rest);
    Cut { literals, holes }
}

/// What fills the holes of `cut` in `text`, or None when `text` is not of that shape.
fn holes_filled<'a>(cut: &Cut, text: &'a str) -> Option<Vec<&'a str>> {
    let mut rest = text.strip_prefix(cut.literals[0])?;
    let mut values = Vec::with_capacity(cut.holes.len());
    for (i, literal) in cut.literals.iter().enumerate().skip(1) {
        let at = if i + 1 == cut.literals.len() {
            rest.strip_suffix(literal)?.len()
        } else {
            rest.find(literal)?
        };
        values.push(&rest[..at]);
        rest = &rest[at + literal.len()..];
    }
    rest.is_empty().then_some(values)
}

/// The message templates of `lang`: each Korean entry with holes, cut, beside its text in
/// `lang` (English where that language has none), most specific first.
fn templates(lang: Lang) -> &'static [(Cut, Cut)] {
    type Templates = HashMap<Lang, &'static [(Cut, Cut)]>;
    static BY_LANG: LazyLock<std::sync::Mutex<Templates>> = LazyLock::new(Default::default);
    let mut cache = BY_LANG.lock().unwrap_or_else(|e| e.into_inner());
    cache.entry(lang).or_insert_with(|| {
        let table = (lang != Lang::En).then(|| locale(lang)).flatten();
        let mut list: Vec<(Cut, Cut)> = EN_TABLE
            .iter()
            .chain(EN_RUNTIME)
            .map(|&(ko, en)| {
                let target = table.and_then(|t| t.get(ko)).unwrap_or(en);
                (cut_at_holes(ko), cut_at_holes(target))
            })
            .filter(|(ko, _)| {
                !ko.holes.is_empty()
                    && ko
                        .literals
                        .iter()
                        .any(|l| l.chars().any(|c| ('가'..='힣').contains(&c)))
            })
            .collect();
        // Most specific first, so "{}: 전송 실패: {}" wins over a looser shape.
        list.sort_by_key(|(ko, _)| {
            std::cmp::Reverse(ko.literals.iter().map(|l| l.len()).sum::<usize>())
        });
        Box::leak(list.into_boxed_slice())
    })
}

fn from_template(lang: Lang, text: &str) -> Option<String> {
    templates(lang).iter().find_map(|(ko, english)| {
        let values = holes_filled(ko, text)?;
        // Unnamed holes go by position. A value can be translatable text of its own (a channel
        // name, a nested message); it is shorter than `text`, so this ends. A quoted value is
        // the person's own name for something, which stays as they wrote it.
        let mut unnamed = ko
            .holes
            .iter()
            .enumerate()
            .filter(|(_, h)| h.is_empty())
            .map(|(p, _)| p);
        let mut out = String::with_capacity(text.len());
        for (i, literal) in english.literals.iter().enumerate() {
            out.push_str(literal);
            let Some(hole) = english.holes.get(i) else {
                continue;
            };
            let at = if hole.is_empty() {
                unnamed.next()
            } else {
                ko.holes.iter().position(|h| h == hole)
            }?;
            let value = values[at];
            // Quoted in the Korean source ('{}'): a translation quotes it its own way
            // („{}“, «{}», 「{}」), so the language's own mark was not a sign of it.
            if literal.ends_with('\'') || ko.literals[at].ends_with('\'') {
                out.push_str(value);
            } else {
                out.push_str(&translated(lang, value));
            }
        }
        Some(out)
    })
}

/// Text that reaches the screen from worker threads, which have no UI language: job errors
/// and the like. `{...}` holes are filled from the message, see `translated`.
const EN_RUNTIME: &[(&str, &str)] = &[
    (
        "답을 받기 전에 연결이 끊겼거나 시간이 지났습니다. 이미 청구됐을 수 있어 자동으로 다시 보내지 않았습니다",
        "The connection was lost or timed out before the answer. It may have been billed already, so it was not sent again automatically",
    ),
    (
        "참고 그림이 너무 큽니다 (모두 합쳐 14MB까지)",
        "The reference pictures are too large (up to 14 MB together)",
    ),
    (
        "그림을 만들지 않았습니다 ({why})",
        "No picture was made ({why})",
    ),
    (
        "두 목소리로 읽으려면 글이 두 사람의 '이름: 말' 줄이어야 합니다 (찾은 이름 {n}개)",
        "Two voices need the text as 'name: words' lines of two people (names found: {n})",
    ),
    (
        "소리가 출력 한도에서 끊겼습니다 — 글을 나누어 실행하세요",
        "The sound was cut at the output limit — split the text and run the parts",
    ),
    (
        "소리를 만들지 않았습니다 ({why})",
        "No sound was made ({why})",
    ),
    // 12-19 i18n-text
    (
        "{name}: 파일을 읽지 못했습니다 ({e})",
        "{name}: could not read the file ({e})",
    ),
    (
        "글자로 읽지 않는 형식입니다",
        "This format is not read as text",
    ),
    ("파일이 너무 큽니다", "The file is too large"),
    ("읽을 수 있는 글자가 없습니다", "There is no text to read"),
    ("{} (실패: {})", "{} (failed: {})"),
    ("PDF 만들기 실패: {}", "Could not make the PDF: {}"),
    (
        "Gnani Evon은 이미지와 PDF를 받지 않습니다 — 이 노드의 AI를 Claude나 Gemini로 바꾸세요",
        "Gnani Evon does not take images or PDFs — switch this node's AI to Claude or Gemini",
    ),
    (
        "Gnani의 내용 필터가 답을 막았습니다(content_filter)",
        "Gnani's content filter blocked the answer (content_filter)",
    ),
    (
        "출력 한도에 닿아 답이 비었습니다. 추론도 한도를 씁니다 — 최대 토큰을 늘리거나 추론 깊이를 낮추세요",
        "The output limit was reached before any answer. Reasoning counts toward the limit — raise the max tokens or lower the reasoning depth",
    ),
    (
        "응답 스트림이 끝나기 전에 끊겼습니다",
        "The response stream broke off before it ended",
    ),
    ("읽을 글이 없습니다", "There is no text to read aloud"),
    (
        "Gnani 음성으로 읽을 글이 너무 깁니다 ({total}자, {TTS_MAX_CHARS}자까지) — 나누어 실행하세요",
        "The text is too long for Gnani speech ({total} characters, up to {TTS_MAX_CHARS}) — split it and run the parts",
    ),
    (
        "{}번째 조각이 WAV가 아닙니다: {e}",
        "Piece {} is not a WAV: {e}",
    ),
    (
        "{}번째 조각의 형식이 요청과 다릅니다 ({} Hz·{}채널·{}비트)",
        "Piece {} is not in the requested format ({} Hz · {} channels · {} bits)",
    ),
    (
        "{name}: Gnani가 받지 않는 형식입니다 (wav·mp3·mp4·flac·ogg·opus·m4a·aac·webm·amr)",
        "{name}: Gnani does not take this format (wav·mp3·mp4·flac·ogg·opus·m4a·aac·webm·amr)",
    ),
    ("{name}: 5GB보다 큽니다", "{name}: larger than 5 GB"),
    (
        "Gnani가 작업 번호(job_id)를 주지 않았습니다",
        "Gnani did not return a job number (job_id)",
    ),
    (
        "Gnani가 올릴 주소를 주지 않았습니다",
        "Gnani did not return an upload address",
    ),
    (
        "{name}: Gnani 작업이 실패했습니다 ({status}) {why}",
        "{name}: the Gnani job failed ({status}) {why}",
    ),
    (
        "{name}: Gnani 작업이 끝났지만 완성된 녹취가 없습니다 (일부 실패)",
        "{name}: the Gnani job ended with no finished transcript (partly failed)",
    ),
    (
        "녹취 주소(transcript_url)가 없습니다",
        "There is no transcript address (transcript_url)",
    ),
    (
        "차단한 도메인으로 넘어간 페이지: {landed}",
        "Page led to a blocked domain: {landed}",
    ),
    (
        "검색이 {MAX_CONTINUES}번 이어 보낸 뒤에도 끝나지 않았습니다",
        "The search had not finished after {MAX_CONTINUES} continuations",
    ),
    ("서버 입력 종료", "The server's input closed"),
    ("응답 JSON 오류: {}", "Response JSON error: {}"),
    (
        "서버가 입력을 {INPUT_ROUNDS}번 넘게 요구했습니다(input_required)",
        "The server asked for input more than {INPUT_ROUNDS} times (input_required)",
    ),
    (
        "서버가 이 앱이 하지 않는 요청을 했습니다: {}",
        "The server sent a request this app does not handle: {}",
    ),
    (
        "서버가 사람의 입력을 요구하지만(input_required) 물어볼 창이 없는 실행입니다",
        "The server asks for a person's input (input_required), but this run has no window to ask in",
    ),
    (
        "앱이 질문을 받지 못했습니다",
        "The app did not get the question",
    ),
    ("작업 id가 없습니다", "There is no task id"),
    ("작업 실패", "Task failed"),
    (
        "서버가 작업을 취소했습니다",
        "The server cancelled the task",
    ),
    (
        "파일 쓰기 실패: 같은 이름의 파일이 너무 많습니다",
        "Could not write the file: too many files with the same name",
    ),
    ("PDF가 {}MB보다 큽니다", "The PDF is larger than {} MB"),
    (
        "PDF에 글자가 없습니다(스캔한 문서일 수 있습니다)",
        "The PDF has no text (it may be a scanned document)",
    ),
    (
        "PDF를 읽다가 멈췄습니다(손상된 파일)",
        "Reading the PDF stopped (damaged file)",
    ),
    (
        "PDF를 읽는 데 너무 오래 걸립니다",
        "Reading the PDF is taking too long",
    ),
    (
        "PDF를 읽지 못했습니다 ({first})",
        "Could not read the PDF ({first})",
    ),
    (
        "스킬이 {MAX_SKILLS}개를 넘어 나머지는 읽지 않았습니다",
        "Over {MAX_SKILLS} skills: the rest were not read",
    ),
    (
        "'{name}' 이름이 겹칩니다: {kept} 것을 쓰고 {skipped}은(는) 무시합니다",
        "'{name}' is used twice: the one in {kept} is used, the one in {skipped} is ignored",
    ),
    (
        "통과 {passed}/{} · 켜야 할 질의 {tp}/{pos} 켬 · 켜지 말아야 할 질의 {fp}/{neg} 잘못 켬",
        "Passed {passed}/{} · should trigger: {tp}/{pos} triggered · should not trigger: {fp}/{neg} triggered wrongly",
    ),
    ("WAV 머리가 짧습니다", "The WAV header is too short"),
    ("WAV(RIFF) 파일이 아닙니다", "Not a WAV (RIFF) file"),
    ("WAV에 data 부분이 없습니다", "The WAV has no data chunk"),
    ("WAV fmt 부분이 짧습니다", "The WAV fmt chunk is too short"),
    (
        "WAV fmt를 읽지 못했습니다",
        "Could not read the WAV fmt chunk",
    ),
    (
        "WAV fmt가 data보다 뒤에 있습니다",
        "The WAV fmt chunk comes after the data chunk",
    ),
    (
        "WAV 형식 값이 올바르지 않습니다",
        "The WAV format values are not valid",
    ),
    ("{}번째 조각: {e}", "Piece {}: {e}"),
    (
        "{}번째 조각의 형식이 다릅니다 ({} Hz·{}채널·{}비트, 처음은 {} Hz·{}채널·{}비트)",
        "Piece {} has a different format ({} Hz · {} channels · {} bits; the first was {} Hz · {} channels · {} bits)",
    ),
    ("합칠 소리가 없습니다", "There is no sound to join"),
    (
        "소리가 너무 깁니다 (WAV 4GB 한도)",
        "The sound is too long (the WAV limit is 4 GB)",
    ),
    (
        "{what} 주소는 https여야 합니다 (설정에서 확인하세요)",
        "The {what} address must be https (check the settings)",
    ),
    (
        "저장할 내용을 다시 읽을 수 없어 이전 파일을 그대로 두었습니다 ({e})",
        "What was to be saved could not be read back, so the previous file was kept ({e})",
    ),
    (
        "하위 캔버스의 연결이 서로를 기다립니다 (순환)",
        "The sub-canvas's links wait for each other (a cycle)",
    ),
    ("노드 실행이 멈췄습니다", "The node's run stopped"),
    (
        "'{}': 지식 묶음을 고르세요",
        "'{}': choose a knowledge base",
    ),
    (
        "'{}': 에이전트는 연결된 MCP 서버나 지식 묶음이 필요합니다",
        "'{}': an agent needs a connected MCP server or a knowledge base",
    ),
    (
        "하위 캔버스는 {MAX_DEPTH}단계까지만 겹칠 수 있습니다",
        "Sub-canvases can nest only {MAX_DEPTH} levels deep",
    ),
    (
        "하위 캔버스가 자기 자신을 다시 부릅니다: {}",
        "The sub-canvas calls itself: {}",
    ),
    (
        "{name}: OpenAI가 받지 않는 형식입니다 (flac·mp3·mp4·mpeg·mpga·m4a·ogg·wav·webm)",
        "{name}: OpenAI does not take this format (flac·mp3·mp4·mpeg·mpga·m4a·ogg·wav·webm)",
    ),
    (
        "{name}: OpenAI는 25MB까지 받습니다 — WAV가 아닌 긴 녹음은 RTZR·CLOVA·Gemini 엔진을 쓰세요",
        "{name}: OpenAI takes up to 25 MB — for a long recording that is not a WAV, use the RTZR, CLOVA or Gemini engine",
    ),
    (
        "{name}: Gemini가 받지 않는 형식입니다 (wav·mp3·aiff·aac·ogg·flac·m4a·opus·webm)",
        "{name}: Gemini does not take this format (wav·mp3·aiff·aac·ogg·flac·m4a·opus·webm)",
    ),
    (
        "Gemini 주소가 올바르지 않습니다",
        "The Gemini address is not valid",
    ),
    (
        "Gemini가 올릴 주소를 주지 않았습니다",
        "Gemini did not return an upload address",
    ),
    (
        "Gemini가 올린 파일 이름을 주지 않았습니다",
        "Gemini did not return the uploaded file's name",
    ),
    (
        "{name}: Gemini가 받아 적기를 중단했습니다({finish})",
        "{name}: Gemini stopped the transcription ({finish})",
    ),
    (
        "{name}: Gemini가 요청을 차단했습니다({reason})",
        "{name}: Gemini blocked the request ({reason})",
    ),
    (
        "출력 한도에 닿아 녹취가 비었습니다 — 녹음을 나누어 다시 실행하세요",
        "The output limit was reached before any transcript — split the recording and run again",
    ),
    (
        "Gemini가 올린 녹음을 처리하지 못했습니다 (FAILED)",
        "Gemini could not process the uploaded recording (FAILED)",
    ),
    (
        "ElevenLabs가 API 키를 받아들이지 않았습니다 — 키를 확인하세요",
        "ElevenLabs did not accept the API key — check the key",
    ),
    (
        "ElevenLabs 크레딧이 모자랍니다",
        "Not enough ElevenLabs credits",
    ),
    (
        "ElevenLabs 키에 이 기능의 권한이 없습니다 — ElevenLabs의 API 키 화면에서 허용하세요",
        "The ElevenLabs key has no permission for this — allow it on ElevenLabs' API key page",
    ),
    (
        "목소리를 찾지 못했습니다 — 설정에서 목소리를 다시 불러와 고르세요",
        "The voice was not found — load the voices again in the settings and pick one",
    ),
    (
        "지금 ElevenLabs 요금제로는 쓸 수 없습니다 — 다른 목소리나 모델을 고르세요",
        "Not available on the current ElevenLabs plan — pick another voice or model",
    ),
    (
        "ElevenLabs 계정에 쓸 수 있는 목소리가 없습니다 — ElevenLabs에서 목소리를 추가하세요",
        "The ElevenLabs account has no voice to use — add one at ElevenLabs",
    ),
    (
        "목소리 ID가 올바르지 않습니다: {id}",
        "Not a valid voice ID: {id}",
    ),
    (
        "{name}: ElevenLabs는 5GB까지 받습니다",
        "{name}: ElevenLabs takes up to 5 GB",
    ),
    (
        "RTZR 인증 실패 — 설정의 client_id·client_secret을 확인하세요 ({m})",
        "RTZR sign-in failed — check client_id and client_secret in the settings ({m})",
    ),
    (
        "RTZR가 access_token을 주지 않았습니다",
        "RTZR did not return an access_token",
    ),
    (
        "{name}: RTZR가 받지 않는 형식입니다 (mp4·m4a·mp3·amr·flac·wav)",
        "{name}: RTZR does not take this format (mp4·m4a·mp3·amr·flac·wav)",
    ),
    (
        "{name}: RTZR는 2GB까지 받습니다",
        "{name}: RTZR takes up to 2 GB",
    ),
    (
        "RTZR가 작업 번호(id)를 주지 않았습니다",
        "RTZR did not return a job number (id)",
    ),
    (
        "{name}: RTZR 인식 실패 ({})",
        "{name}: RTZR recognition failed ({})",
    ),
    (
        "RTZR 사용량 한도를 넘었습니다",
        "The RTZR usage limit was exceeded",
    ),
    ("RTZR: 파일이 너무 큽니다", "RTZR: the file is too large"),
    (
        "RTZR: 녹음이 너무 깁니다 (4시간까지)",
        "RTZR: the recording is too long (up to 4 hours)",
    ),
    (
        "RTZR가 받지 않는 파일 형식입니다",
        "RTZR does not take this file format",
    ),
    (
        "RTZR 결과가 만료되었습니다 — 다시 실행하세요",
        "The RTZR result has expired — run again",
    ),
    (
        "Secret Key 또는 Invoke URL이 올바르지 않습니다",
        "The Secret Key or Invoke URL is not valid",
    ),
    (
        "동시에 처리 중인 작업이 너무 많습니다 — 잠시 뒤 다시 실행하세요",
        "Too many jobs are running at once — run again in a moment",
    ),
    ("녹음에 소리가 없습니다", "The recording has no sound"),
    (
        "녹음 형식을 변환하지 못했습니다",
        "Could not convert the recording's format",
    ),
    (
        "작업 토큰이 올바르지 않습니다",
        "The job token is not valid",
    ),
    (
        "CLOVA 게이트웨이 시간 초과 — 다시 실행하세요",
        "CLOVA gateway timeout — run again",
    ),
    (
        "CLOVA 서버가 바쁩니다 — 잠시 뒤 다시 실행하세요",
        "The CLOVA server is busy — run again in a moment",
    ),
    (
        "CLOVA 처리 시간이 초과되었습니다",
        "CLOVA processing timed out",
    ),
    ("CLOVA 인식에 실패했습니다", "CLOVA recognition failed"),
    (
        "{name}: CLOVA Speech가 받지 않는 형식입니다 (mp3·aac·ac3·ogg·flac·wav·m4a·avi·mp4·mov·wmv·flv·mkv)",
        "{name}: CLOVA Speech does not take this format (mp3·aac·ac3·ogg·flac·wav·m4a·avi·mp4·mov·wmv·flv·mkv)",
    ),
    (
        "{name}: CLOVA Speech는 2GB까지 받습니다",
        "{name}: CLOVA Speech takes up to 2 GB",
    ),
    (
        "{name}: CLOVA가 콜백 없는 비동기 처리를 받지 않아 동기 처리로 바꾸려 했지만, 2시간이 넘는 녹음은 동기 처리할 수 없습니다 — 녹음을 나누어 올리세요",
        "{name}: CLOVA takes no asynchronous job without a callback, so a synchronous one was tried, but a recording over 2 hours cannot be processed synchronously — split the recording and upload the parts",
    ),
    (
        "CLOVA가 작업 토큰을 주지 않았습니다",
        "CLOVA did not return a job token",
    ),
    (
        "OpenAI 주소가 올바르지 않습니다",
        "The OpenAI address is not valid",
    ),
    ("응답 읽기 실패: {}", "Could not read the response: {}"),
    (
        "내부 주소라서 건너뜀: {url}",
        "Skipped, an internal address: {url}",
    ),
    (
        "robots.txt가 막은 페이지: {url}",
        "Page blocked by robots.txt: {url}",
    ),
    (
        "다른 사이트로 넘어가 건너뜀: {url} → {landed}",
        "Skipped, it led to another site: {url} → {landed}",
    ),
    ("주소가 아닙니다: {url}", "Not an address: {url}"),
    // The MCP question form's checks (askui).
    ("'{name}': 숫자가 아닙니다", "'{name}': not a number"),
    (
        "'{name}': 정수여야 합니다",
        "'{name}': must be a whole number",
    ),
    ("'{name}': 범위 밖입니다", "'{name}': out of range"),
    (
        "'{name}': 고를 수 있는 값이 아닙니다",
        "'{name}': not one of the choices",
    ),
    ("'{name}'을(를) 채우세요", "Fill in '{name}'"),
    (
        "노드 형식이 아니라 빈 노드로 읽었습니다.",
        "Not in node format, so it was read as an empty node.",
    ),
    (
        "숫자가 아닌 입력 {bad}개를 뺐습니다.",
        "Removed {bad} non-numeric inputs.",
    ),
    (
        "숫자가 아닌 캔버스 연결 {bad}개를 뺐습니다.",
        "Removed {bad} non-numeric canvas links.",
    ),
    (
        "설계 JSON을 읽지 못했습니다: {e}",
        "Could not read the plan JSON: {e}",
    ),
    (
        "설계 JSON에 nodes 목록이 없습니다.",
        "The plan JSON has no nodes list.",
    ),
    (
        "노드가 없습니다. 설명을 더 구체적으로 쓰세요.",
        "No nodes. Describe it in more detail.",
    ),
    (
        "모드 '{}'를 몰라 일반 모드로 바꿨습니다.",
        "Unknown mode '{}', changed to the normal mode.",
    ),
    (
        "자기 자신을 가리키는 입력을 뺐습니다.",
        "Removed an input that pointed at the node itself.",
    ),
    (
        "범위를 벗어난 입력 {src}번을 뺐습니다.",
        "Removed input {src}, which is out of range.",
    ),
    (
        "온도 {t}를 0~2 안으로 맞췄습니다.",
        "Brought temperature {t} into 0 to 2.",
    ),
    (
        "캔버스에 없는 노드 {id}번 {what}을 뺐습니다.",
        "Removed {what} of node {id}, which is not on the canvas.",
    ),
    (
        "읽는 캔버스 노드로 다시 보내면 순환이 생겨 그 연결을 뺐습니다.",
        "Removed a link that would loop back into a canvas node it reads.",
    ),
    (
        "프롬프트가 비어 제목으로 채웠습니다.",
        "The prompt was empty, so it was filled with the title.",
    ),
    ("{}번 노드 '{}': {what}", "Node {} '{}': {what}"),
    (
        "뒤 노드를 입력으로 가리키는 노드가 있어 순서를 바꿨습니다.",
        "Reordered: a node took a later node as input.",
    ),
    ("순환 연결을 끊었습니다.", "Broke a circular link."),
    ("{}번 노드 '{}'", "Node {} '{}'"),
    (
        "{tag}: {} 모드는 지금 설정으로 실행할 수 없습니다 ({why}).",
        "{tag}: {} mode cannot run with the current settings ({why}).",
    ),
    (
        "{tag}: 평가는 입력이 둘 이상이어야 비교할 수 있습니다.",
        "{tag}: an evaluation needs at least two inputs to compare.",
    ),
    (
        "{tag}: 반복 프롬프트에 {{item}}이 없습니다.",
        "{tag}: the repeat prompt has no {{item}}.",
    ),
    ("{tag}: 가지 규칙이 없습니다.", "{tag}: no branch rules."),
    (
        "{tag}: 템플릿에 {{…}} 자리가 없습니다.",
        "{tag}: the template has no {{…}} slot.",
    ),
    (
        "{tag}: 가지 '{b}'를 붙였지만 입력에 조건 분기 노드가 없습니다.",
        "{tag}: branch '{b}' is set, but no input is a branch node.",
    ),
    (
        "{tag}: 가지 '{b}'가 분기 규칙에 없습니다.",
        "{tag}: branch '{b}' is not in the branch rules.",
    ),
    (
        "{tag}: 다른 노드와 연결되지 않았습니다.",
        "{tag}: not linked to any other node.",
    ),
    (
        "{}번 노드 '{}': 뺀 노드의 가지 '{label}' 대신 '{own}'을 씁니다.",
        "Node {} '{}': uses '{own}' in place of branch '{label}' of a removed node.",
    ),
    (
        "저장 위치를 찾지 못했습니다",
        "Could not find a place to save",
    ),
    (
        "JSON을 찾지 못했습니다. 다시 생성해 보세요.",
        "No JSON found. Try generating it again.",
    ),
    ("{}: 전송 실패: {}", "{}: send failed: {}"),
    ("{}: 서버 오류: {}", "{}: server error: {}"),
    ("전송 실패: {}", "Send failed: {}"),
    ("서버 오류: {}", "Server error: {}"),
    (
        "보낼 곳이 없습니다. 채널을 켜고 값을 입력하세요.",
        "Nowhere to send. Turn on a channel and fill in its values.",
    ),
    (
        "최대 단계에 도달했으나 최종 답을 받지 못했습니다 (마지막 단계에서도 도구를 부르려 했습니다).",
        "Reached the step limit without a final answer (it tried to call a tool on the last step too).",
    ),
    (
        "최대 단계에 도달했으나 최종 답을 받지 못했습니다.",
        "Reached the step limit without a final answer.",
    ),
    (
        "모델이 빈 답을 냈습니다 (stop: {}). 최대 토큰을 늘리거나 다시 실행하세요",
        "The model returned an empty answer (stop: {}). Raise max tokens or run it again",
    ),
    (
        "출력 한도에 닿아 도구 호출이 잘렸습니다. 최대 토큰을 늘리세요",
        "The output limit cut off a tool call. Raise max tokens",
    ),
    (
        "이미지는 한 노드에 {MAX_IMAGES}장까지 보낼 수 있습니다",
        "A node can send up to {MAX_IMAGES} images",
    ),
    (
        "{name}: 한 노드의 PDF는 합쳐서 {}MB까지입니다",
        "{name}: a node's PDFs can total up to {} MB",
    ),
    (
        "{name}: 읽을 수 있는 글자가 없습니다",
        "{name}: no readable text",
    ),
    (
        "{}: 파일을 읽지 못했습니다 ({e})",
        "{}: could not read the file ({e})",
    ),
    (
        "{name}: 파일을 찾지 못했습니다 ({e})",
        "{name}: file not found ({e})",
    ),
    (
        "{name}: 파일이 {}MB보다 큽니다",
        "{name}: the file is larger than {} MB",
    ),
    (
        "글자 파일이 아니라서 읽을 수 없습니다",
        "Not a text file, so it cannot be read",
    ),
    (
        "글자 인코딩을 알 수 없습니다 (UTF-8로 저장해 보세요)",
        "Unknown text encoding (try saving it as UTF-8)",
    ),
    (
        "문서를 열지 못했습니다 (암호가 걸렸거나 손상된 파일)",
        "Could not open the document (password-protected or damaged)",
    ),
    (
        "문서 안에 {name}이(가) 없습니다",
        "{name} is missing from the document",
    ),
    ("문서를 읽지 못했습니다", "Could not read the document"),
    (
        "문서의 내용이 너무 큽니다",
        "The document's content is too large",
    ),
    (
        "문서에서 내용을 찾지 못했습니다",
        "No content found in the document",
    ),
    (
        "문서에서 시트를 찾지 못했습니다",
        "No sheets found in the document",
    ),
    (
        "JSON 스키마를 읽지 못했습니다: {e}",
        "Could not read the JSON schema: {e}",
    ),
    (
        "JSON 스키마는 객체여야 합니다",
        "The JSON schema must be an object",
    ),
    (
        "알 수 없는 필드 형식 '{other}' (number·integer·boolean·list)",
        "Unknown field type '{other}' (number, integer, boolean, list)",
    ),
    (
        "추출할 필드를 한 줄에 하나씩 쓰세요 (예: 회사명: 계약 상대 회사)",
        "Write one field to extract per line (e.g. company: the other party)",
    ),
    ("답에 JSON 객체가 없습니다", "The answer has no JSON object"),
    (
        "답의 JSON을 읽지 못했습니다: {e}",
        "Could not read the answer's JSON: {e}",
    ),
    (
        "모르는 자리표시자: {} (입력: {})",
        "Unknown placeholder: {} (inputs: {})",
    ),
    (
        "첫 줄에 정규식을 쓰세요",
        "Write the regex on the first line",
    ),
    ("정규식 오류: {e}", "Regex error: {e}"),
    ("일치하는 부분이 없습니다", "Nothing matched"),
    (
        "그 시각을 이 시간대에서 찾을 수 없습니다",
        "That time does not exist in this time zone",
    ),
    (
        "대기 시간을 읽지 못했습니다 (예: 90, 5m, 2h, 14:30)",
        "Could not read the wait time (e.g. 90, 5m, 2h, 14:30)",
    ),
    (
        "모르는 단위 '{other}' (s·m·h)",
        "Unknown unit '{other}' (s, m, h)",
    ),
    (
        "대기는 하루(24시간)까지입니다",
        "A wait can be at most one day (24 hours)",
    ),
    (
        "설정에서 파일 노드가 쓸 폴더를 먼저 고르세요",
        "First choose the file node folder in Settings",
    ),
    ("파일 이름이 비어 있습니다", "The file name is empty"),
    (
        "'{rel}': 폴더 안의 상대 경로만 쓸 수 있습니다 (.. 과 절대 경로 금지)",
        "'{rel}': only relative paths inside the folder are allowed (no .. or absolute paths)",
    ),
    (
        "허용 폴더를 찾을 수 없습니다: {e}",
        "Cannot find the allowed folder: {e}",
    ),
    ("'{rel}': 폴더가 없습니다", "'{rel}': no such folder"),
    (
        "'{rel}': 허용 폴더 밖입니다",
        "'{rel}': outside the allowed folder",
    ),
    (
        "시스템 출력이 꺼져 있습니다. 설정의 '시스템 출력'에서 켜세요",
        "System output is off. Turn it on under 'System output' in Settings",
    ),
    ("저장 위치가 비어 있습니다", "The save location is empty"),
    (
        "한 노드에서 파일은 10개까지 저장할 수 있습니다",
        "A node can save up to 10 files",
    ),
    (
        "PDF를 만들려면 Microsoft Edge나 Chrome이 필요합니다. 웹 페이지(.html)로 저장한 뒤 브라우저에서 PDF로 인쇄하세요",
        "Making a PDF needs Microsoft Edge or Chrome. Save it as a web page (.html) and print it to PDF from a browser",
    ),
    ("PDF 만들기 시간이 초과됐습니다", "Making the PDF timed out"),
    ("PDF 만들기 실패: {e}", "Could not make the PDF: {e}"),
    (
        "PDF 만들기 실패: 브라우저가 파일을 만들지 못했습니다",
        "Could not make the PDF: the browser produced no file",
    ),
    ("파일 만들기 실패: {e}", "Could not make the file: {e}"),
    (
        "저장 위치에 파일 이름이 없습니다",
        "The save location has no file name",
    ),
    (
        "'{text}': 네트워크·장치 경로는 쓸 수 없습니다",
        "'{text}': network and device paths are not allowed",
    ),
    (
        "'{text}': 드라이브부터 전체 경로를 쓰세요",
        "'{text}': write the full path, starting with the drive",
    ),
    (
        "'{text}': '..'로 그 폴더 밖에 저장할 수 없습니다. 드라이브부터 전체 경로를 쓰세요",
        "'{text}': '..' cannot leave that folder. Write the full path, starting with the drive",
    ),
    (
        "'{text}': 경로에 ':'를 쓸 수 없습니다",
        "'{text}': ':' cannot be used in a path",
    ),
    (
        "'{part}': 끝에 점이나 공백이 올 수 없습니다",
        "'{part}': cannot end with a dot or space",
    ),
    (
        "'{part}': 장치 이름이라 쓸 수 없습니다",
        "'{part}': this is a device name",
    ),
    (
        "'{}': 실행될 수 있는 파일 형식이라 저장할 수 없습니다",
        "'{}': a file type that can run cannot be saved",
    ),
    (
        "'{}': 시작프로그램 폴더에는 저장할 수 없습니다",
        "'{}': saving in a Startup folder is not allowed",
    ),
    (
        "'{}': 폴더입니다. 파일 이름까지 쓰세요",
        "'{}': this is a folder. Include a file name",
    ),
    ("파일 이름이 없습니다", "No file name"),
    (
        "'{rel}': 링크 파일은 읽거나 쓸 수 없습니다",
        "'{rel}': link files cannot be read or written",
    ),
    (
        "읽을 파일을 한 줄에 하나씩 쓰세요",
        "Write one file to read per line",
    ),
    (
        "'{name}': 파일이 너무 큽니다 (2MB까지)",
        "'{name}': the file is too large (2 MB at most)",
    ),
    ("저장 실패: {e}", "Save failed: {e}"),
    (
        "같은 이름의 파일이 너무 많습니다",
        "Too many files with the same name",
    ),
    (
        "첫 줄에 요청을 쓰세요 (예: GET https://…)",
        "Write the request on the first line (e.g. GET https://…)",
    ),
    ("모르는 메서드 '{method}'", "Unknown method '{method}'"),
    (
        "'{url}': http:// 또는 https:// 주소여야 합니다",
        "'{url}': must be an http:// or https:// address",
    ),
    (
        "'{line}': 헤더는 '이름: 값' 형식입니다 (본문 앞에는 빈 줄)",
        "'{line}': headers are 'name: value' (blank line before the body)",
    ),
    ("{{env:…}}가 닫히지 않았습니다", "{{env:…}} is not closed"),
    (
        "환경 변수 '{name}'는 쓸 수 없습니다 — {ENV_PREFIX}로 시작하는 이름만 됩니다",
        "Environment variable '{name}' cannot be used: only names starting with {ENV_PREFIX}",
    ),
    (
        "환경 변수 {name}가 없습니다",
        "Environment variable {name} is not set",
    ),
    (
        "'{line}': '이름: 조건' 형식으로 쓰세요",
        "'{line}': write it as 'name: condition'",
    ),
    (
        "'{line}': 가지 이름이 비어 있습니다",
        "'{line}': the branch name is empty",
    ),
    ("'{name}' 정규식 오류: {e}", "'{name}' regex error: {e}"),
    (
        "'{name}': 조건이 비어 있습니다 (모든 경우는 *)",
        "'{name}': the condition is empty (use * for everything)",
    ),
    (
        "가지 규칙을 한 줄에 하나씩 쓰세요 (예: 긍정: 좋아)",
        "Write one branch rule per line (e.g. positive: good)",
    ),
    (
        "어느 가지 조건에도 맞지 않습니다 (모든 경우를 받으려면 '기타: *')",
        "No branch condition matched (add 'other: *' to catch everything)",
    ),
    (
        "평가 답에 JSON이 없습니다",
        "The evaluation answer has no JSON",
    ),
    (
        "평가 답에 후보 점수가 없습니다",
        "The evaluation answer has no candidate scores",
    ),
    ("HTTP 준비 실패: {e}", "HTTP setup failed: {e}"),
    (
        "API 키가 없습니다. 설정에서 키를 입력하거나 환경 변수를 지정하세요",
        "No API key. Enter one in Settings or set the environment variable",
    ),
    ("요청 시간이 초과되었습니다", "The request timed out"),
    ("API 오류({status}): {msg}", "API error ({status}): {msg}"),
    (
        "{}: png·jpg·gif·webp만 보낼 수 있습니다",
        "{}: only png, jpg, gif and webp can be sent",
    ),
    (
        "이 공급자는 네이티브 도구 호출을 지원하지 않습니다",
        "This provider does not support native tool calls",
    ),
    (
        "이 공급자에는 내장 웹 검색이 없습니다 — 'AI 내장 검색' 대신 '웹 검색 + 답변' 모드를 쓰세요",
        "This provider has no built-in web search: use the web search + answer mode instead",
    ),
    (
        "{}은(는) 이미지를 받지 않습니다 (deepseek-flash·Claude·Gemini는 받습니다)",
        "{} does not take images (deepseek-flash, Claude and Gemini do)",
    ),
    (
        "choices가 비어 있습니다",
        "The response's choices are empty",
    ),
    (
        "출력 한도에 닿아 답이 비었습니다. 최대 토큰을 늘리거나 추론을 끄세요",
        "The output limit left the answer empty. Raise max tokens or turn off reasoning",
    ),
    ("응답에 텍스트가 없습니다", "The response has no text"),
    (
        "모델이 요청을 거절했습니다(refusal). 프롬프트를 바꿔 다시 시도하세요",
        "The model refused the request. Change the prompt and try again",
    ),
    (
        "출력 한도(max_tokens)에 닿아 답이 비었습니다. 최대 토큰을 늘리세요",
        "The output limit (max_tokens) left the answer empty. Raise max tokens",
    ),
    (
        "작업이 {MAX_CONTINUES}번 이어 보낸 뒤에도 끝나지 않았습니다",
        "The task did not finish after {MAX_CONTINUES} continuations",
    ),
    (
        "파일 id가 이상합니다: {file_id}",
        "Unexpected file id: {file_id}",
    ),
    (
        "업로드 응답에 id가 없습니다",
        "The upload response has no id",
    ),
    (
        "Gemini 모델 이름이 올바르지 않습니다: {model}",
        "Invalid Gemini model name: {model}",
    ),
    (
        "Gemini가 답을 중단했습니다({reason}). 프롬프트를 바꿔 다시 시도하세요",
        "Gemini stopped answering ({reason}). Change the prompt and try again",
    ),
    (
        "Gemini가 요청을 차단했습니다({reason}). 프롬프트를 바꿔 다시 시도하세요",
        "Gemini blocked the request ({reason}). Change the prompt and try again",
    ),
    (
        "출력 한도에 닿아 답이 비었습니다. 추론도 한도를 씁니다 — 최대 토큰을 늘리거나 추론 강도를 낮추세요",
        "The output limit left the answer empty. Reasoning uses the limit too: raise max tokens or lower the reasoning level",
    ),
    (
        "응답에 텍스트가 없습니다(finishReason: {reason})",
        "The response has no text (finishReason: {reason})",
    ),
    (
        "candidates가 비어 있습니다",
        "The response's candidates are empty",
    ),
    (
        "프롬프트가 비어 있습니다. 위 입력창에 텍스트를 입력하세요.",
        "The prompt is empty. Type some text in the box above.",
    ),
    ("result 필드 없음", "No result field"),
    ("tools 배열 없음", "No tools array"),
    ("tool.name 없음", "No tool.name"),
    ("stdin 파이프 실패", "stdin pipe failed"),
    ("stdout 파이프 실패", "stdout pipe failed"),
    ("수신 스레드 실패: {e}", "Receive thread failed: {e}"),
    ("initialize 실패", "initialize failed"),
    (
        "서버의 MCP 버전 {agreed}을(를) 지원하지 않습니다 (지원: {})",
        "The server's MCP version {agreed} is not supported (supported: {})",
    ),
    ("stdin 잠금 실패", "stdin lock failed"),
    ("HTTP 전송이 아닙니다", "Not an HTTP transport"),
    (
        "서버 세션이 끝났습니다. 다시 연결하세요",
        "The server session ended. Connect again",
    ),
    ("응답 JSON 오류: {e}", "Response JSON error: {e}"),
    (
        "서버 스트림이 응답 없이 끝났습니다",
        "The server stream ended without a response",
    ),
    ("호출 잠금 실패", "Call lock failed"),
    ("응답 없음", "No response"),
    ("수신함 잠금 실패", "Inbox lock failed"),
    ("서버 출력 종료", "Server output ended"),
    ("텍스트 자원이 아닙니다", "Not a text resource"),
    (
        "포트 {port}를 열 수 없습니다: {e}",
        "Cannot open port {port}: {e}",
    ),
    ("다운로드 실패: {e}", "Download failed: {e}"),
    ("서버 오류: {e}", "Server error: {e}"),
    ("본문 읽기 실패: {e}", "Could not read the body: {e}"),
    ("빈 응답", "Empty response"),
    ("폴더 만들기 실패: {e}", "Could not create the folder: {e}"),
    ("파일 쓰기 실패: {e}", "Could not write the file: {e}"),
    ("음성 합성 실패: {e}", "Speech synthesis failed: {e}"),
    (
        "설치된 Windows 음성이 없습니다. Windows 설정 > 시간 및 언어 > 음성에서 추가하세요",
        "No Windows voice is installed. Add one in Windows Settings > Time & language > Speech",
    ),
    (
        "한국어 Windows 음성이 없습니다. Windows 설정 > 시간 및 언어 > 음성에서 추가하세요",
        "No Korean Windows voice is installed. Add one in Windows Settings > Time & language > Speech",
    ),
    // Gnani speech and the speech-to-text engines (gnani.rs, transcribe.rs).
    (
        "Gnani 음성은 한국어를 읽지 못합니다 — 이 노드의 음성 엔진을 Windows 음성으로 바꾸세요",
        "Gnani voices cannot read Korean — set this node's voice engine to the Windows voice",
    ),
    (
        "받아 적을 녹음이 없습니다 — 이 노드에 음성 파일을 넣거나 오디오 노드를 연결하세요",
        "Nothing to transcribe — put a recording on this node or link an audio node into it",
    ),
    (
        "인식된 말이 없습니다 (무음이거나 너무 짧은 녹음입니다)",
        "No speech was recognized (silence, or too short a recording)",
    ),
    (
        "RTZR 키(client_id·client_secret)가 없습니다 — 설정 › 모델 › 음성 → 텍스트에서 넣으세요",
        "No RTZR credentials (client_id, client_secret) — enter them in Settings › Model › Speech to text",
    ),
    (
        "CLOVA Speech의 Invoke URL·Secret Key가 없습니다 — 설정 › 모델 › 음성 → 텍스트에서 넣으세요",
        "No CLOVA Speech Invoke URL or Secret Key — enter them in Settings › Model › Speech to text",
    ),
    (
        "{name}: 음성 파일입니다 — 음성 → 텍스트 노드에 넣으세요",
        "{name}: a recording — give it to a speech-to-text node",
    ),
    (
        "'{title}': 음성 → 텍스트 노드는 하위 캔버스 안에서 실행할 수 없습니다",
        "'{title}': a speech-to-text node cannot run inside a sub-canvas",
    ),
    (
        "'{title}': Gnani 음성은 하위 캔버스 안에서 쓸 수 없습니다 — Windows 음성으로 바꾸세요",
        "'{title}': Gnani voices cannot be used inside a sub-canvas — switch to the Windows voice",
    ),
    (
        "설치된 macOS 음성이 없습니다. 시스템 설정 > 손쉬운 사용의 음성 항목에서 추가하세요",
        "No macOS voice is installed. Add one in System Settings > Accessibility, under its speech settings",
    ),
    (
        "한국어 macOS 음성이 없습니다. 시스템 설정 > 손쉬운 사용의 음성 항목에서 추가하세요",
        "No Korean macOS voice is installed. Add one in System Settings > Accessibility, under its speech settings",
    ),
    (
        "음성이 너무 깁니다. 글을 나눠 주세요",
        "The speech is too long. Split the text",
    ),
    (
        "오디오 노드는 Windows, macOS, Linux에서만 쓸 수 있습니다",
        "Audio nodes work on Windows, macOS and Linux only",
    ),
    (
        "음성 합성에는 espeak-ng가 필요합니다. 터미널에서 '{cmd}'로 설치하세요",
        "Speech needs espeak-ng. Install it in a terminal: '{cmd}'",
    ),
    (
        "글이 너무 깁니다: {n}자. 소리로 읽는 글은 {MAX_SPEECH_CHARS}자까지입니다. 글을 나눠 주세요",
        "The text is too long: {n} characters. Up to {MAX_SPEECH_CHARS} characters are read aloud. Split the text",
    ),
    (
        "입력 파일을 쓰지 못했습니다: {e}",
        "Could not write the input file: {e}",
    ),
    (
        "파이썬을 찾을 수 없습니다({last_err}). python을 설치하고 PATH에 등록하세요.",
        "Python not found ({last_err}). Install python and add it to PATH.",
    ),
    ("실행되지 않음", "Did not run"),
    ("연결 작업이 중단됨", "The connection job stopped"),
    (
        "스킬 폴더를 정할 수 없습니다",
        "Cannot determine the skill folder",
    ),
    ("초안 JSON이 없습니다", "The draft has no JSON"),
    ("스킬 폴더 없음", "No skill folder"),
    (
        "SKILL.md는 --- 머리말로 시작해야 합니다",
        "SKILL.md must start with a --- header",
    ),
    (
        "머리말이 ---로 닫히지 않았습니다",
        "The header is not closed with ---",
    ),
    ("description이 비어 있습니다", "description is empty"),
    (
        "이름 '{name}'은 소문자·숫자·-만 됩니다",
        "The name '{name}' can only use lowercase letters, digits and -",
    ),
    (
        "파일이 너무 많거나 큽니다 ({}개 · {}KB, 한도 {MAX_FILES}개·16MB)",
        "Too many or too large files ({} files, {} KB; limit {MAX_FILES} files, 16 MB)",
    ),
    (
        "4MB보다 큰 파일이 있어 검증할 수 없습니다",
        "A file larger than 4 MB cannot be verified",
    ),
    (
        "SKILL.md가 링크입니다 (승인할 수 없습니다)",
        "SKILL.md is a link (it cannot be approved)",
    ),
    (
        "SKILL.md가 읽는 사이에 바뀌었습니다. 다시 찾기를 누르세요",
        "SKILL.md changed while being read. Press rescan",
    ),
    (
        "'{rel}'은(는) 스킬 '{}'의 파일이 아닙니다",
        "'{rel}' is not a file of the skill '{}'",
    ),
    ("이 스킬은 폴더가 없습니다", "This skill has no folder"),
    (
        "'{rel}'이(가) 승인 뒤에 바뀌었습니다. 스킬을 다시 승인하세요",
        "'{rel}' changed after approval. Approve the skill again",
    ),
    (
        "'{rel}'은(는) 글 파일이 아닙니다",
        "'{rel}' is not a text file",
    ),
    (
        "스킬 폴더를 만들 수 없습니다: {e}",
        "Cannot create the skill folder: {e}",
    ),
    ("폴더 없는 스킬", "Skill without a folder"),
    ("{}이(가) 바뀌었습니다", "{} has changed"),
    ("skill:// 주소가 아닙니다", "Not a skill:// address"),
    ("파일이 없는 주소입니다", "The address has no file"),
    ("모르는 스킬입니다", "Unknown skill"),
    ("주소와 이름이 다릅니다", "The address and name differ"),
    (
        "매니페스트에 SKILL.md가 없습니다",
        "The manifest has no SKILL.md",
    ),
    (
        "서버의 SKILL.md가 매니페스트와 다릅니다",
        "The server's SKILL.md differs from the manifest",
    ),
    (
        "서버의 SKILL.md 이름이 목록과 다릅니다",
        "The server's SKILL.md name differs from the list",
    ),
    (
        "하위 캔버스에 켜진 노드가 없습니다",
        "The sub-canvas has no enabled nodes",
    ),
    (
        "하위 캔버스의 '{}' 노드는 {} 모드라 여기서 실행할 수 없습니다 (에이전트·승인·시스템 출력·이미지·오디오는 창이 필요합니다)",
        "Sub-canvas node '{}' is in {} mode and cannot run here (agents, approvals, system output, images and audio need the window)",
    ),
    (
        "{} 모드는 여기서 실행할 수 없습니다",
        "{} mode cannot run here",
    ),
    ("'{}': 반복할 항목이 없습니다", "'{}': no items to map"),
    (
        "'{}': 항목 {}개 — 반복은 한 번에 {}개까지입니다",
        "'{}': {} items — a map takes at most {} at once",
    ),
    ("'{}': 평가할 입력이 없습니다", "'{}': nothing to judge"),
    (
        "하위 캔버스는 {n}단계까지만 겹칠 수 있습니다",
        "Sub-canvases nest at most {n} deep",
    ),
    (
        "하위 캔버스가 자기 자신을 다시 부릅니다: {path}",
        "The sub-canvas runs itself again: {path}",
    ),
    (
        "[오류] 실행 변수 '{name}'가 없습니다.",
        "[error] There is no run variable '{name}'.",
    ),
    (
        "'{}': AI 공급자를 쓸 수 없습니다",
        "'{}': the AI provider cannot be used",
    ),
    ("검색어가 비어 있습니다", "The search words are empty"),
    (
        "{} API 키가 없습니다. 설정 > 웹·파일에서 입력하거나 {} 환경 변수를 지정하세요",
        "No {} API key. Enter it in Settings > Web and files or set {}",
    ),
    (
        "{} API 키가 없습니다. 설정 > AI에서 공급자 DeepSeek의 키를 입력하거나 {} 환경 변수를 지정하세요",
        "No {} API key. Enter the DeepSeek provider's key in Settings > AI or set {}",
    ),
    (
        "검색 API 오류({}): {short}",
        "Search API error ({}): {short}",
    ),
    (
        "내부 주소라서 막았습니다: {} (설정에서 내부망 허용을 켜면 됩니다)",
        "Blocked an internal address: {} (allow internal networks in Settings)",
    ),
    (
        "내부 주소라서 막았습니다: {host}",
        "Blocked an internal address: {host}",
    ),
    ("리디렉션이 너무 많습니다", "Too many redirects"),
    (
        "내부 주소로의 리디렉션을 막았습니다",
        "Blocked a redirect to an internal address",
    ),
    ("주소 오류: {e}", "Address error: {e}"),
    ("응답 읽기 실패: {e}", "Could not read the response: {e}"),
    ("주소가 아닙니다: {s}", "Not an address: {s}"),
    (
        "크롤링할 주소가 없습니다. 한 줄에 하나씩 URL을 적으세요",
        "No addresses to crawl. Write one URL per line",
    ),
    ("읽은 페이지가 없습니다", "No pages were read"),
    (
        "텍스트가 아닌 문서({ctype})",
        "Not a text document ({ctype})",
    ),
    (
        "서버가 추가 입력을 요구합니다(input_required) — 이 앱은 아직 지원하지 않습니다",
        "The server asks for more input (input_required) — this app does not support that yet",
    ),
    (
        "일괄 처리 id가 없습니다",
        "The batch came back without an id",
    ),
    (
        "끝난 일괄 처리에 결과 주소가 없습니다",
        "The ended batch has no results address",
    ),
    (
        "일괄 처리가 24시간 안에 끝나지 않아 만료됐습니다",
        "The batch did not finish within 24 hours and expired",
    ),
    ("알 수 없는 일괄 결과: {}", "Unknown batch result: {}"),
    (
        "일괄 처리 결과에 이 노드가 없습니다",
        "The batch results do not include this node",
    ),
    ("input_tokens가 없습니다", "input_tokens is missing"),
    (
        "일괄 처리 결과 주소가 API와 다른 곳을 가리킵니다: {url}",
        "The batch results address points somewhere other than the API: {url}",
    ),
    (
        "Gemini가 답을 중간에 끊어(CONTINUATION) JSON이 완성되지 않았습니다. 최대 토큰을 줄이거나 나누어 요청하세요",
        "Gemini cut the answer (CONTINUATION), so the JSON is incomplete. Lower the max tokens or ask in smaller parts",
    ),
    (
        "일괄 처리를 제출했지만 응답을 받지 못했습니다. 이미 접수됐을 수 있어 다시 제출하지 않습니다 — Anthropic 콘솔에서 확인하세요",
        "The batch was handed in but no answer came back. It may have been taken already, so it is not handed in again — check the Anthropic console",
    ),
    (
        "모델이 요청을 거절했습니다: {}",
        "The model refused the request: {}",
    ),
    (
        "내용 필터가 답을 중간에 멈췄습니다",
        "A content filter stopped the answer partway",
    ),
    (
        "출력 한도에 닿아 JSON이 완성되지 않았습니다. 최대 토큰을 늘리거나 추론 강도를 낮추세요",
        "The output limit cut the JSON before it was complete. Raise the max tokens or lower the reasoning effort",
    ),
    (
        "모델이 정해진 JSON 형식에 맞는 답을 만들지 못했습니다. 다시 실행하거나, 프롬프트와 형식이 같은 항목을 요구하는지 확인하세요",
        "The model could not make an answer that fits the required JSON format. Run it again, or check that the prompt and the format ask for the same fields",
    ),
    (
        "일괄 처리 결과가 JSON 줄이 아닙니다",
        "The batch results are not JSON lines",
    ),
    (
        "양식 파일이 네트워크·장치 경로에 있어 쓰지 않습니다",
        "The form file is on a network or device path, so it is not used",
    ),
    (
        "매크로가 든 양식(.docm·.xlsm·.dotm·.xltm)은 쓰지 않습니다",
        "Forms with macros (.docm, .xlsm, .dotm, .xltm) are not used",
    ),
    (
        "양식은 .docx·.dotx·.xlsx·.xltx 파일만 쓸 수 있습니다",
        "A form must be a .docx, .dotx, .xlsx or .xltx file",
    ),
    (
        "양식 파일을 읽지 못했습니다: {e}",
        "Could not read the form file: {e}",
    ),
    ("양식 파일이 너무 큽니다", "The form file is too large"),
    (
        "양식 파일을 열지 못했습니다 (암호가 걸렸거나 손상된 파일)",
        "Could not open the form file (password-protected or damaged)",
    ),
    (
        "양식 파일의 내용이 너무 큽니다",
        "The form file unpacks to too much",
    ),
    (
        "양식에 데이터 연결이 있어 쓰지 않습니다",
        "The form has a data connection, so it is not used",
    ),
    (
        "양식에 바깥 연결이 있어 쓰지 않습니다: {target}",
        "The form links to something outside it, so it is not used: {target}",
    ),
    (
        "양식에 모르는 자리가 있습니다: {names}",
        "The form has placeholders the text cannot fill: {names}",
    ),
    (
        "양식에 채울 자리가 하나도 없습니다",
        "The form has no placeholders to fill",
    ),
    (
        "반복 표시 '{open}'는 표의 한 행 안에 '{close}'와 함께 써야 합니다",
        "The repeat mark '{open}' must be in one table row together with '{close}'",
    ),
    (
        "양식의 '{place}' 칸 오른쪽·아래에 빈 칸이 모자랍니다",
        "Not enough empty cells to the right of and below the form's '{place}' cell",
    ),
    (
        "양식({ext})에 맞는 저장 파일이 없습니다. 저장할 파일 이름을 {ext}로 쓰세요",
        "No file to save fits the form ({ext}). Name the file to save with {ext}",
    ),
];

/// English translation table. Keys are Korean source, values are English translations.
const EN_TABLE: &[(&str, &str)] = &[
    ("[앞 노드의 결과]", "[what the nodes before it give]"),
    ("['{title}'의 결과]", "[the result of '{title}']"),
    ("[여기에 내용을 넣으세요]", "[put your text here]"),
    (
        "이미 있는 카드를 새로 만들지 않고 그대로 썼습니다: {titles}",
        "Used the cards that are already there instead of making them again: {titles}",
    ),
    (
        "실행하기 전에 {place} 자리를 채우세요: {titles}",
        "Fill in {place} before you run it: {titles}",
    ),
    (
        "그래도 실행하려면 한 번 더 누르세요.",
        "Press again to run it anyway.",
    ),
    // 12-28: ready sentences, when the web is searched, samples and saved plans
    ("필요하면", "When needed"),
    ("항상", "Always"),
    ("안 함", "Off"),
    ("문구 넣기", "Insert a phrase"),
    (
        "지금 프롬프트를 내 프리셋으로 저장",
        "Save this prompt as my preset",
    ),
    ("일반으로 바꾸기", "Change to Normal"),
    ("AI로 답하기", "Answer with AI"),
    (
        "켜면 AI가 찾은 글이나 계산한 통계를 근거로 프롬프트에 답합니다. 끄면 찾은 것을 그대로 냅니다",
        "On: the AI answers the prompt from what was found or computed. Off: that comes out as it is",
    ),
    (
        "이 모드는 목록에서 빠졌지만 그대로 실행됩니다. 누르면 같은 일을 하는 일반 카드가 되고, 보이지 않던 지시문은 프롬프트에 들어갑니다",
        "This mode left the list but still runs. Press to make a Normal card that does the same: the hidden instruction goes into the prompt",
    ),
    (
        "자주 쓰는 지시문을 프롬프트 맨 앞에 넣습니다. 넣은 글은 고칠 수 있습니다",
        "Puts a common instruction at the start of the prompt, where you can edit it",
    ),
    (
        "필요하면: AI가 검색이 필요하다고 볼 때만 찾습니다.\n항상: 답하기 전에 꼭 찾습니다. 못 찾으면 오류로 알립니다.\n안 함: 찾지 않습니다.",
        "When needed: the AI searches only when it needs to.\nAlways: searches before every answer. If the search fails, the node fails.\nOff: never searches.",
    ),
    (
        "'항상'이 지금 쓰는 검색: {way}",
        "'Always' now searches with: {way}",
    ),
    (
        "'필요하면'은 설정 > 웹·파일에서 키가 있는 검색 API를 골라야 작동합니다.",
        "'When needed' works once Settings > Web and files has a search API with a key.",
    ),
    ("{ai} 자체 검색", "{ai}'s own search"),
    ("샘플·보관함", "Samples & library"),
    (
        "바로 쓰는 예시와 저장해 둔 계획, 녹음으로 문서 만들기",
        "Ready samples, saved plans, and a document from a recording",
    ),
    ("계획을 만드는 중…", "Making the plan…"),
    (
        "계획을 만들지 못했습니다: {e}",
        "The plan could not be made: {e}",
    ),
    (
        "데모(Mock)에서는 계획을 만들 수 없습니다. 실제 AI를 선택하세요.",
        "The demo (Mock) cannot make plans. Choose a real AI.",
    ),
    ("노드 {n}개짜리 계획 만들기", "Make a plan of {n} nodes"),
    (
        "다 만들면 '샘플·보관함' 창에 열립니다. 확인하고 캔버스에 추가하세요.",
        "When it is done, it opens in the 'Samples & library' window. Check it and add it to the canvas.",
    ),
    (
        "하나씩 고치거나 뺀 뒤에 추가합니다",
        "Edit or leave out nodes one by one, then add them",
    ),
    (
        "AI가 이 스킬의 절차를 노드 그래프로 만듭니다",
        "The AI turns this skill's procedure into a node graph",
    ),
    ("새 계획", "New plan"),
    // 12-28: more of the desktop widget
    (
        "무엇을 할지 적거나 아래 단추를 누르세요",
        "Add what to do, or press a button below",
    ),
    ("이어서 물어보세요", "Ask a follow-up"),
    (
        "파일을 붙입니다. 끌어다 놓아도 되고, 그림은 Ctrl+V로도 붙습니다",
        "Attaches files. You can also drop them here, and paste a picture with Ctrl+V",
    ),
    (
        "다음 질문에 앞 대화 {n}개를 함께 보냅니다. 누르면 새로 시작합니다",
        "Also sends the last {n} questions and answers. Press to start over",
    ),
    ("실패 {n}개", "Failed: {n}"),
    ("어디서나 부르는 키", "Key that works anywhere"),
    (
        "다른 프로그램이 쓰고 있는 키입니다. 다른 키를 고르세요.",
        "Another program uses this key. Pick another one.",
    ),
    ("복사해 둔 것도 가져오기", "Bring what I copied"),
    (
        "그 키로 열 때 새로 복사한 글이나 그림을 질문 칸에 붙여 보여 줍니다. 실행을 눌러야 AI로 보냅니다. 비밀번호 관리 프로그램이 복사한 것은 가져오지 않습니다.",
        "When you open the widget with that key, newly copied text or a picture is shown in the question box. Nothing goes to the AI until you run it. What a password manager copied is left out.",
    ),
    ("실행이 끝나면 알림", "Notify me when a run ends"),
    (
        "전체·선택 실행이 끝나거나 승인을 기다릴 때, 이 앱을 보고 있지 않으면 Windows 알림을 띄웁니다.",
        "When a run of all or selected nodes ends, or waits for approval, and you are not looking at this app, a Windows notification appears.",
    ),
    (
        "앱을 껐다 켜도 최근 질문과 답 {n}개가 남습니다. 이 PC에만 저장하고, 끄면 저장한 것을 지웁니다.",
        "The last {n} questions and answers are still there after a restart. They are stored on this PC only, and deleted when you turn this off.",
    ),
    ("질문 기록 보관", "Keep question history"),
    (
        "한 번 더 누르면 기록을 지웁니다",
        "Press again to clear the history",
    ),
    ("질문 기록 지우기", "Clear question history"),
    ("지난 질문", "Past questions"),
    ("위젯 설정", "Widget settings"),
    ("번역", "Translate"),
    ("앞의 답 · {n}자", "Previous answer · {n} characters"),
    ("복사한 글 · {n}자", "Copied text · {n} characters"),
    ("그림 {w}×{h}", "Picture {w}×{h}"),
    // 12-29: Markdown on the canvas, tables of any size
    ("마크다운으로 보기", "Show as Markdown"),
    (
        "엑셀 시트는 {r}행 × {c}열까지라 이 표를 담을 수 없습니다. CSV로 저장하세요.",
        "An Excel sheet holds up to {r} rows × {c} columns, so it cannot hold this table. Save it as CSV.",
    ),
    (
        "엑셀 칸 하나에는 {n}자까지 들어가 넘는 글은 잘랐습니다. CSV에는 모두 들어갑니다.",
        "An Excel cell holds up to {n} characters, so longer text was cut. A CSV file keeps all of it.",
    ),
    // 12-30: what the AI checks looked at, and what they left out
    (
        "[오류] 평가 {score}점이 통과 점수 {pass}점에 못 미쳐 여기서 멈췄습니다",
        "[error] The score {score} is below the pass score {pass}, so it stopped here",
    ),
    (
        "평가 {score}점 — 통과 점수 {pass}점에 못 미침",
        "Score {score}: below the pass score {pass}",
    ),
    (
        "점수를 받지 못한 후보 {n}개: {names}",
        "Candidates without a score ({n}): {names}",
    ),
    ("빈 항목 {n}개: {names}", "Empty fields ({n}): {names}"),
    (
        "형식이 다른 항목 {n}개: {names}",
        "Fields of another type ({n}): {names}",
    ),
    (
        "- {col}: 숫자가 아닌 칸 {n}개({values})는 계산에서 뺐습니다",
        "- {col}: {n} cells that are not numbers ({values}) were left out of the figures",
    ),
    (
        "뺀 칸에 음수일 수 있는 값이 있어 합계가 실제와 다를 수 있습니다",
        "one of them may be a negative number, so the sum may be off",
    ),
    (
        "(상관은 원인이 아닙니다. 행이 적거나 열이 많으면 우연히 높게 나올 수 있습니다)",
        "(Correlation is not cause. With few rows or many columns it can be high by chance)",
    ),
    ("숫자 (오차 허용)", "Number (with tolerance)"),
    ("JSON 필수 항목", "Required JSON fields"),
    ("AI 채점", "AI grading"),
    ("이름, 금액", "name, amount"),
    (
        "답이 '{{expected}}'와(과) 같은 뜻이다",
        "The answer means the same as {{expected}}",
    ),
    (
        "대소문자와 '1,200'·'1200'의 차이는 무시하고, '150'에 '15'가 들어 있다고 보지 않습니다",
        "Ignores capitals and the difference between '1,200' and '1200', and does not find '15' in '150'",
    ),
    (
        "설정의 AI가 질문·근거와 함께 보고 뜻으로 판정합니다. 다른 검사를 통과한 행마다 한 번씩 부릅니다",
        "The AI in Settings judges by meaning, with the question and sources. Asked once for each row that passed the other checks",
    ),
    (
        "(더 긴 낱말이나 수의 일부로만 있음)",
        "(only inside a longer word or number)",
    ),
    ("(답이 JSON이 아님)", "(the answer is not JSON)"),
    (
        "(검사 값이 수가 아님)",
        "(the value to check is not a number)",
    ),
    ("(정규식이 잘못됨)", "(the pattern is broken)"),
    (
        "글이 길어 앞 {n}자만 보았습니다 (전체 {total}자).",
        "The text is long: only its first {n} characters were read (of {total}).",
    ),
    (
        "AI가 주장을 고르지 못해 제목으로 찾은 출처와 견주었습니다.",
        "The AI picked no claims, so it was compared with sources found by the title.",
    ),
    (
        "중요한 주장 {n}개만 골라 확인했습니다. 나머지는 확인하지 않은 것입니다.",
        "Only {n} key claims were picked and checked. The rest were not checked.",
    ),
    (
        "맞음 {a}개 · 다름 {b}개 · 확인 불가 {c}개",
        "confirmed {a} · contradicted {b} · unverified {c}",
    ),
    (
        "AI가 따온 문장이 출처에 없는 {n}개는 '확인 불가'로 바꿨습니다.",
        "{n} verdicts whose quote is not in the source were changed to 'unverified'.",
    ),
    ("따온 문장이 출처에 없음", "the quote is not in the source"),
    (
        "검색하지 못해 찾아보지 않았습니다: {e}",
        "Not looked up, the search could not be made: {e}",
    ),
    (
        "주장 {n}개는 검색이 되지 않아 찾아보지 못했습니다. 출처에 없다는 뜻이 아닙니다.",
        "Claims not looked up because their search failed: {n}. It does not mean that no source has them.",
    ),
    ("숫자를 검산하는 중…", "Checking the figures…"),
    (
        "검색어 {n}개 중 {m}개는 검색되지 않았습니다: {e}",
        "{m} of {n} searches could not be made: {e}",
    ),
    ("숫자 검산", "Figures checked"),
    (
        "앱이 글의 숫자 {n}곳을 다시 계산했고 모두 맞습니다.",
        "The app recalculated the text's figures ({n}) and all of them are right.",
    ),
    (
        "앱이 글의 숫자를 다시 계산하니 {n}곳이 맞지 않습니다.",
        "The app recalculated the text's figures and some do not add up ({n}).",
    ),
    ("순서 확인 ⚠", "check the order ⚠"),
    ("계산한 항목", "What was calculated"),
    ("앱의 계산", "The app's calculation"),
    ("글에 적힌 값", "Stated in the text"),
    ("모자람 ⚠", "runs short ⚠"),
    ("빠진 근거를 더 찾는 중…", "Looking for missing evidence…"),
    (
        "그래프로 보일 숫자를 고르는 중…",
        "Choosing the numbers for a chart…",
    ),
    ("보고서를 다시 검토하는 중…", "Reviewing the report…"),
    (
        "검토에서 찾은 곳을 고쳐 쓰는 중…",
        "Correcting what the review found…",
    ),
    (
        "이 보고서는 다시 검토하지 못했습니다: {e}",
        "This report could not be reviewed: {e}",
    ),
    (
        "검토한 AI의 답을 읽지 못했습니다",
        "The reviewing AI's answer could not be read",
    ),
    (
        "다시 검토한 AI: {model} · 고칠 곳을 찾지 못했습니다.",
        "Reviewed by {model} · nothing to correct was found.",
    ),
    ("다시 검토한 AI: {model}", "Reviewed by {model}"),
    (
        "다시 검토한 AI: {model} · {n}곳을 고쳤습니다.",
        "Reviewed by {model} · corrections made: {n}.",
    ),
    ("검토에서 찾은 점", "Review findings"),
    ("빠짐", "Missing"),
    ("틀림", "Wrong"),
    ("근거 없음", "No basis"),
    ("검토 전과 비교", "Compare with the draft"),
    (
        "검토를 멈추고 보고서를 보여 줍니다.",
        "The review is stopped and the report is shown.",
    ),
    (
        "보고서를 다시 검토하고 고치기",
        "Review and correct reports",
    ),
    (
        "AI 보고서를 보여 주기 전에 빠진 것·틀린 것·근거 없는 것을 찾아 고쳐 씁니다. 호출이 두 번 늘어납니다.",
        "Before an AI report is shown, what is missing, wrong or without a basis is found and corrected. It takes two more calls.",
    ),
    ("검토는 다른 AI에게 맡기기", "Have another AI do the review"),
    (
        "키를 넣은 다른 공급자의 AI가 검토합니다. 결과와 보고서가 그 공급자에게도 갑니다. 다른 AI가 없으면 같은 AI가 검토합니다.",
        "An AI of another provider whose key is entered does the review. The result and the report go to that provider too. With no other AI, the same one reviews.",
    ),
    (
        "PDF의 글자를 읽지 못했습니다(글꼴에 글자 정보가 없습니다)",
        "The PDF's text could not be read (its fonts hold no character information)",
    ),
    ("그래프", "Charts"),
    (
        "확인하지 않음: 견줄 출처가 없습니다 ({why})",
        "Not checked: there is no source to compare with ({why})",
    ),
    (
        "들어오는 글에 값이 없는 자리입니다. 파일에는 빈칸으로 남습니다",
        "The incoming text has no value for these places. They stay blank in the file",
    ),
    ("빈 자리 {n}개: {names}", "Blank places ({n}): {names}"),
    (
        "통과하지 못하면 여기서 멈춤",
        "Stop here if it does not pass",
    ),
    (
        "끝까지 통과 점수에 못 미치면 이 노드를 실패로 끝내고 뒤 노드를 실행하지 않습니다. 끄면 알리기만 하고 계속합니다",
        "If the score stays below the pass score, this node fails and the nodes after it do not run. Off: it only says so and goes on",
    ),
    (
        "두 답을 견준 AI: {model} (A를 쓴 AI)",
        "Compared by: {model} (the AI that wrote A)",
    ),
    (
        "견줄 출처가 없어 두 답이 맞는지는 확인하지 않았습니다. 같은 말을 했다고 맞는 것은 아닙니다.",
        "There was no source to compare with, so neither answer was checked. Saying the same thing does not make it right.",
    ),
    (
        "판정의 근거 문장이 출처에 있는지는 앱이 확인하지 못했습니다.",
        "The app could not check that the quoted sentences are in the sources.",
    ),
    (
        "앱의 규칙에 없는 오류입니다. 아래 설명은 오류 글만 보고 짐작한 것입니다.",
        "The app's rules do not know this error. What follows is a guess from the error text alone.",
    ),
    (
        "공급자가 그림을 받지 않았습니다: 크기나 용량을 줄이거나 PNG·JPEG로 바꾸세요.",
        "The provider did not accept the picture: make it smaller, or convert it to PNG or JPEG.",
    ),
    (
        "요청한 답의 틀(항목 목록·JSON 스키마)을 공급자가 받지 않았습니다: 항목 수를 줄이거나 더 단순하게 쓰세요.",
        "The provider did not accept the requested answer format (field list or JSON schema): use fewer fields or a simpler one.",
    ),
    (
        "이 모델이 받지 않는 온도 값입니다: 노드의 온도를 비우세요.",
        "This model does not accept that temperature: clear the node's temperature.",
    ),
    (
        "공급자의 안전 필터나 모델이 답을 거절했습니다: 프롬프트나 입력의 표현을 바꾸거나 다른 모델을 쓰세요.",
        "The provider's safety filter or the model refused to answer: reword the prompt or input, or use another model.",
    ),
    (
        "답이 요청한 모양(JSON)이 아닙니다: 다시 실행하거나, 틀을 지키는 모델(Claude·OpenAI·Gemini)을 고르세요.",
        "The answer is not in the requested form (JSON): run it again, or pick a model that keeps to a format (Claude, OpenAI, Gemini).",
    ),
    (
        "정규식이 잘못됐습니다: 괄호의 짝과 역슬래시를 확인하세요.",
        "The regular expression is broken: check its brackets and backslashes.",
    ),
    (
        "디스크에 빈 자리가 없습니다: 공간을 비운 뒤 다시 실행하세요.",
        "The disk is full: free some space and run it again.",
    ),
    (
        "파일을 쓸 권한이 없거나 다른 프로그램이 열어 두었습니다: 그 파일을 닫거나 다른 폴더를 고르세요.",
        "The file cannot be written, or another program has it open: close it or pick another folder.",
    ),
    (
        "파일이나 폴더가 그 자리에 없습니다: 경로를 확인하세요. 옮기거나 지웠을 수 있습니다.",
        "The file or folder is not there: check the path. It may have been moved or deleted.",
    ),
    (
        "잔액이나 사용 한도를 다 썼습니다. 키는 맞고, 기다려도 풀리지 않습니다: 공급자 사이트에서 충전하거나 한도를 올리거나, 다른 공급자를 고르세요.",
        "The balance or usage limit is used up. The key is fine and waiting does not help: top up or raise the limit on the provider's site, or pick another provider.",
    ),
    (
        "공급자가 이 지역에서는 서비스하지 않습니다. 키를 바꿔도 같습니다: 다른 공급자를 고르세요.",
        "The provider does not serve this region. Another key does not help: pick another provider.",
    ),
    (
        "공급자에 그런 모델이 없습니다: 노드와 설정의 모델 이름을 확인하거나 목록에서 다시 고르세요.",
        "The provider has no such model: check the model name in the node and in Settings, or pick one from the list.",
    ),
    (
        "모델이 빈 답을 냈습니다: 다시 실행해 보고, 되풀이되면 프롬프트를 더 분명하게 쓰거나 다른 모델을 고르세요.",
        "The model gave an empty answer: run it again, and if it keeps happening, make the prompt clearer or pick another model.",
    ),
    (
        "고장이 아니라 평가 점수가 통과 점수보다 낮아 멈춘 것입니다: 평가 의견을 보고 앞 노드의 프롬프트를 고치거나, 통과 점수·재시도를 바꾸세요.",
        "Nothing broke: it stopped because the score is below the pass score. Read the judge's comments and fix the prompt of the node before it, or change the pass score or retries.",
    ),
    (
        "'AI 채점' 검사에는 AI가 필요합니다. 설정 > AI에서 키를 입력하세요.",
        "The 'AI grading' check needs an AI. Enter a key in Settings > AI.",
    ),
    (
        "AI의 답에 판정이 없습니다",
        "The AI's answer has no verdict",
    ),
    (
        "AI가 채점하지 못한 {n}행은 뺌 ({e})",
        "{n} rows the AI could not grade are left out ({e})",
    ),
    (
        "지난번에 없던 행 {n}개는 비교하지 않음",
        "{n} rows that were not there last time are not compared",
    ),
    (
        "지난번과 검사가 달라, 차이가 답이 아니라 검사에서 왔을 수 있음",
        "The checks differ from last time, so a difference may come from them and not from the answers",
    ),
    (
        "되풀이되면 공급자 사이트에서 남은 한도와 결제 상태를 확인하세요.",
        "If it keeps happening, check the remaining quota and the billing on the provider's site.",
    ),
    // 12-24: the assistant, unused files, a newer version, the demo's word, suites
    ("메모", "Memo"),
    ("켜짐", "On"),
    ("꺼짐", "Off"),
    ("자동 재시도", "Automatic retries"),
    ("통과 점수", "Pass score"),
    ("최대 단계", "Max steps"),
    ("입력이 실패하면", "If an input fails"),
    ("스킬", "Skills"),
    ("강조색", "Accent color"),
    (
        "대화를 저장하지 못했습니다: {e}",
        "The conversation could not be saved: {e}",
    ),
    (
        "멈췄습니다. 바뀐 것은 없습니다.",
        "Stopped. Nothing was changed.",
    ),
    (
        "AI 어시스트가 답하는 중입니다.",
        "The AI assistant is answering.",
    ),
    (
        "AI를 연결해야 대화할 수 있습니다. 설정 > AI에서 키를 입력하세요.",
        "Connect an AI to chat. Enter a key in Settings > AI.",
    ),
    (
        "키로 보이는 글은 가리고 보냈습니다. 키는 설정이나 환경 변수에 넣으세요.",
        "Text that looks like a key was hidden before sending. Put keys in the settings or in environment variables.",
    ),
    (
        "AI 어시스트를 시작하지 못했습니다.",
        "The AI assistant could not start.",
    ),
    (
        "답이 중간에 끊겨 아무것도 바꾸지 않았습니다. 다시 시도하거나 나눠서 부탁하세요.",
        "The answer was cut off, so nothing was changed. Try again, or ask for it in parts.",
    ),
    ("AI 어시스트가 답했습니다.", "The AI assistant answered."),
    (
        "답이 비어 있습니다. 다르게 물어 보세요.",
        "The answer is empty. Try asking another way.",
    ),
    (
        "제안한 변경을 버렸습니다.",
        "The suggested changes were discarded.",
    ),
    (
        "답에서 읽지 못한 변경 {n}개를 뺐습니다.",
        "Left out {n} changes in the answer that could not be read.",
    ),
    (
        "쓸 수 없는 스킬을 뺐습니다: {names}",
        "Left out skills that cannot be used: {names}",
    ),
    ("'{title}' 추가 ({mode})", "Added '{title}' ({mode})"),
    ("변수 {name} = {value}", "Variable {name} = {value}"),
    (
        "AI 어시스트가 캔버스를 바꿨습니다 · Ctrl+Z로 되돌리기",
        "The AI assistant changed the canvas · Ctrl+Z to undo",
    ),
    (
        "캔버스에 없는 노드({id}번)를 바꾸려 해서 뺐습니다.",
        "Left out a change to a node that is not on the canvas (no. {id}).",
    ),
    ("'{title}' {what} 고침", "'{title}': {what} changed"),
    (
        "{what}에 쓸 수 없는 값이라 뺐습니다: {value}",
        "Left out a value that {what} cannot take: {value}",
    ),
    (
        "바꿀 글을 {what}에서 찾지 못했습니다: {text}",
        "The text to replace was not found in {what}: {text}",
    ),
    (
        "{ai}의 키가 없어 공급자를 바꾸지 않았습니다.",
        "There is no key for {ai}, so the provider was not changed.",
    ),
    (
        "지식 묶음 '{name}'이 없습니다. 카드에서 고르세요.",
        "There is no knowledge base '{name}'. Pick one on the card.",
    ),
    (
        "변수 이름으로 쓸 수 없어 뺐습니다: {name}",
        "Left out a name that a variable cannot have: {name}",
    ),
    (
        "비밀로 보이는 변수는 바꾸지 않았습니다: {name}. 실행 변수 창에서 직접 넣으세요.",
        "A variable that looks secret was not changed: {name}. Set it yourself in the run variables window.",
    ),
    (
        "설정 {name}에 쓸 수 없는 값이라 뺐습니다: {value}",
        "Left out a value that the setting {name} cannot take: {value}",
    ),
    (
        "안 바뀐 노드의 답 다시 쓰기",
        "Reuse answers of unchanged nodes",
    ),
    ("실행 예산", "Run budget"),
    ("제한 없음", "No limit"),
    ("기본 AI", "Default AI"),
    (
        "AI 어시스트가 바꾼 것을 되돌렸습니다.",
        "The AI assistant's changes were undone.",
    ),
    ("노드 {n}개 삭제: {names}", "Deleted {n} nodes: {names}"),
    ("삭제할지 묻기: {names}", "Ask whether to delete: {names}"),
    ("실행할지 묻기", "Ask whether to run"),
    (
        "캔버스에 없는 노드의 연결을 뺐습니다.",
        "Left out a link to a node that is not on the canvas.",
    ),
    ("'{from}' → '{to}' 연결 끊음", "Unlinked '{from}' → '{to}'"),
    (
        "순환이 생겨 연결하지 않았습니다: '{from}' → '{to}'",
        "Not linked, as it would make a loop: '{from}' → '{to}'",
    ),
    (
        "'{from}'에 '{branch}' 가지가 없어 가지 없이 연결했습니다.",
        "'{from}' has no branch '{branch}', so it was linked without one.",
    ),
    ("'{from}' → '{to}' 연결", "Linked '{from}' → '{to}'"),
    (
        "답을 기다리는 동안 내용이 바뀌어 덮어쓰지 않았습니다: {what}. 다시 부탁하세요.",
        "The text changed while waiting for the answer, so it was not overwritten: {what}. Please ask again.",
    ),
    (
        "키로 보이는 글이 있어 통째로 바꾸지 않았습니다: {what}. 바꿀 부분을 말해 주세요.",
        "It holds text that looks like a key, so it was not replaced as a whole: {what}. Say which part to change.",
    ),
    (
        "너무 길어 일부만 읽었으므로 통째로 바꾸지 않았습니다: {what}. 바꿀 부분을 말해 주세요.",
        "Only part of it was read because it is long, so it was not replaced as a whole: {what}. Say which part to change.",
    ),
    (
        "바꿀 글이 {what}에 {n}곳 있어 어느 것인지 알 수 없습니다: {text}",
        "The text to replace is in {what} {n} times, so it is unclear which one is meant: {text}",
    ),
    (
        "방금 실행한 결과를 확인해 줘. 실패했거나 부족한 부분이 있으면 고쳐 줘.",
        "Check the results of the last run. If anything failed or falls short, fix it.",
    ),
    (
        "주제를 조사해서 보고서로 정리하는 흐름을 만들어 줘",
        "Build a flow that researches a topic and writes it up as a report",
    ),
    (
        "회의록을 요약하고 할 일을 표로 뽑는 흐름을 만들어 줘",
        "Build a flow that summarizes meeting notes and puts the action items in a table",
    ),
    (
        "글을 쓰고 평가해서 고쳐 쓰는 흐름을 만들어 줘",
        "Build a flow that writes a text, grades it and rewrites it",
    ),
    (
        "무엇을 할 수 있는지 예를 들어 알려 줘",
        "Show me what you can do, with examples",
    ),
    (
        "실패한 노드의 원인을 찾아 고쳐 줘",
        "Find out why nodes failed and fix them",
    ),
    (
        "실행 결과를 짧게 요약해 줘",
        "Summarize the results in short",
    ),
    (
        "이 캔버스가 하는 일을 설명해 줘",
        "Explain what this canvas does",
    ),
    (
        "고칠 점을 찾아 알려 줘",
        "Find what could be better and tell me",
    ),
    (
        "선택한 노드의 프롬프트를 더 구체적으로 다듬어 줘",
        "Make the selected node's prompt more specific",
    ),
    (
        "선택한 노드가 결과를 표로 내게 해 줘",
        "Have the selected node answer as a table",
    ),
    (
        "선택한 노드 뒤에 결과를 검토하는 노드를 붙여 줘",
        "Add a node after the selected one that reviews its result",
    ),
    (
        "선택한 노드들을 순서대로 연결해 줘",
        "Link the selected nodes in order",
    ),
    (
        "선택한 노드들의 결과를 합치는 노드를 만들어 줘",
        "Make a node that combines the results of the selected nodes",
    ),
    ("AI 어시스트", "AI assistant"),
    (
        "AI와 대화하면서 노드·프롬프트·연결·설정을 만들고 고칩니다",
        "Chat with an AI to make and change nodes, prompts, links and settings",
    ),
    (
        "말로 캔버스를 만들고 고칩니다",
        "Build and change the canvas in your own words",
    ),
    ("AI 고르기", "Choose an AI"),
    (
        "대화에 답할 AI를 고릅니다. 노드가 쓰는 AI는 바뀌지 않습니다.",
        "Choose the AI that answers here. The AI your nodes use does not change.",
    ),
    ("어시스트 설정", "Assistant settings"),
    ("캔버스 위로 되돌리기", "Put back over the canvas"),
    (
        "별도 창으로 (다른 프로그램 위에)",
        "Open in its own window (above other programs)",
    ),
    ("대화 지우기", "Clear the conversation"),
    (
        "한 번 더 누르면 이 문서의 대화를 지웁니다",
        "Press again to clear this document's conversation",
    ),
    ("새 대화", "New conversation"),
    ("앱 설정과 같게 ({ai})", "Same as the app settings ({ai})"),
    (
        "이 PC의 Ollama가 답합니다. 캔버스가 밖으로 나가지 않습니다.",
        "Ollama on this PC answers. The canvas never leaves it.",
    ),
    (
        "키가 없습니다. 설정에서 키를 넣으면 쓸 수 있습니다.",
        "No key yet. Add one in the settings to use it.",
    ),
    ("AI·모델·키 설정…", "AI, model and key settings…"),
    ("바꾸는 것을 바로 적용", "Apply changes right away"),
    (
        "답이 오면 캔버스를 바로 바꿉니다(되돌리기 한 번으로 취소). 끄면 바꿀 것을 먼저 보여 줍니다. 웹·도구 글을 읽은 답은 켜져 있어도 먼저 보여 줍니다.",
        "Changes the canvas as soon as the answer comes (one undo takes it back). When off, the changes are shown first. An answer that read text from the web or a tool is always shown first.",
    ),
    ("실행 결과도 함께 보내기", "Send run results too"),
    (
        "선택했거나 말에 나온 노드의 최근 결과를 함께 보냅니다. 이 PC의 AI(Ollama)로 만든 결과는 회사 AI로 보내지 않습니다.",
        "Sends the latest results of the nodes you selected or mentioned. Results made by the AI on this PC (Ollama) are not sent to a company's AI.",
    ),
    ("실행은 묻지 않고 시작", "Start runs without asking"),
    (
        "부탁한 실행을 바로 시작합니다. 파일 저장·전송·코드 실행 노드가 있으면 켜져 있어도 묻습니다. 삭제는 늘 묻습니다.",
        "Starts a run you asked for right away. It still asks when a node saves files, sends something or runs code. Deleting always asks.",
    ),
    ("캔버스에 단추 두기", "Keep the button on the canvas"),
    (
        "꺼도 Ctrl+J로 열 수 있습니다",
        "Ctrl+J still opens it when off",
    ),
    ("다른 프로그램 위에 두기", "Keep above other programs"),
    ("무엇을 만들까요?", "What shall we build?"),
    (
        "하고 싶은 일을 말로 적으면 노드와 프롬프트를 만들어 연결합니다. 이미 있는 것을 고치거나, 실패한 까닭을 찾거나, 결과를 요약해 달라고 해도 됩니다.",
        "Say what you want to do, and it makes the nodes and prompts and links them. You can also ask it to change what is there, find out why something failed, or summarize the results.",
    ),
    (
        "대화하려면 AI가 필요합니다. 설정에서 Claude·Gemini·OpenAI 등의 키를 넣거나, 이 PC의 Ollama를 고르세요.",
        "Chatting needs an AI. Add a key for Claude, Gemini, OpenAI or another in the settings, or choose Ollama on this PC.",
    ),
    ("AI 연결하기", "Connect an AI"),
    ("다시 시도", "Try again"),
    ("AI 설정 열기", "Open the AI settings"),
    ("이렇게 바꿀까요?", "Make these changes?"),
    (
        "웹이나 도구에서 온 글을 읽고 낸 제안입니다. 확인하고 적용하세요.",
        "This suggestion read text from the web or a tool. Check it before you apply it.",
    ),
    (
        "다른 곳에서 온 캔버스라 바로 바꾸지 않았습니다. 확인하고 적용하세요.",
        "This canvas came from somewhere else, so nothing was changed yet. Check it before you apply it.",
    ),
    ("노드 {n}개째 쓰는 중", "Writing node {n}"),
    ("답을 쓰는 중", "Writing the answer"),
    ("노드 전문을 읽는 중", "Reading the nodes in full"),
    (
        "캔버스를 읽고 생각하는 중",
        "Reading the canvas and thinking",
    ),
    ("캔버스에서 이 노드 보기", "Show this node on the canvas"),
    ("바뀐 줄 보기 ({n})", "Show changed lines ({n})"),
    (
        "노드 {n}개를 삭제할까요? {names}",
        "Delete {n} nodes? {names}",
    ),
    ("그대로 두기", "Keep them"),
    ("▶ 실행 ({n}개)", "▶ Run ({n})"),
    ("실행하고 결과 확인", "Run and check the results"),
    (
        "실행이 끝나면 결과를 AI에게 보내 확인하고, 문제가 있으면 고치게 합니다",
        "Sends the results to the AI when the run ends, to check them and fix what went wrong",
    ),
    (
        "이 답이 바꾼 것을 한 번에 되돌립니다",
        "Undoes everything this answer changed",
    ),
    ("답 복사", "Copy answer"),
    ("실행 중 {done}/{all}", "Running {done}/{all}"),
    ("승인 대기 {n}개", "{n} waiting for approval"),
    (
        "끝나면 결과를 확인합니다",
        "Checks the results when it ends",
    ),
    ("선택: {names}", "Selected: {names}"),
    (
        "'이 노드'라고 말하면 지금 선택한 노드를 가리킵니다",
        "Say \"this node\" to mean the one selected now",
    ),
    (
        "만들거나 바꿀 것을 말해 보세요",
        "Say what to make or change",
    ),
    (
        "Enter 보내기 · Shift+Enter 줄 바꿈",
        "Enter sends · Shift+Enter new line",
    ),
    ("이 PC의 Ollama가 답합니다", "Ollama on this PC answers"),
    (
        "{ai}에 보냄: 노드 목록, 관련 노드의 글과 결과",
        "Sent to {ai}: the list of nodes, texts and results of those that matter",
    ),
    (
        "{ai}에 보냄: 노드 목록, 관련 노드의 글",
        "Sent to {ai}: the list of nodes, texts of those that matter",
    ),
    ("이 대화에 든 금액", "Cost of this conversation"),
    (
        "키와 비밀로 보이는 값은 가려서 보냅니다. 대화는 이 PC에만 저장하고 캔버스 파일에는 넣지 않습니다.",
        "Keys and values that look secret are hidden before sending. The conversation is kept on this PC only, never in the canvas file.",
    ),
    ("답을 복사했습니다.", "Answer copied."),
    ("AI에게 부탁하기…", "Ask the AI…"),
    (
        "이 노드를 고치거나 설명해 달라고 AI 어시스트에 말합니다 · Ctrl+J",
        "Ask the AI assistant to change or explain this node · Ctrl+J",
    ),
    ("AI와 대화로 만들기", "Build by chatting with AI"),
    (
        "하고 싶은 일을 말로 적으면 노드와 프롬프트를 만들어 연결합니다 · Ctrl+J",
        "Say what you want to do, and it makes the nodes and prompts and links them · Ctrl+J",
    ),
    (
        " · 에이전트 {n}개는 기록이 없어 최대 단계의 절반으로 셈",
        " · {n} agents have no record, counted at half their max steps",
    ),
    (
        " · 검색 API 호출 {n}번의 요금은 금액에 없음",
        " · fees of {n} search API calls are not in the amount",
    ),
    (
        " · 하위 캔버스 {n}개는 안을 읽지 못해 금액에 없음",
        " · {n} sub-canvases could not be read and are not in the amount",
    ),
    (
        " · 평가가 다시 시키면 최대 {n}번 더 부름 (금액에 없음)",
        " · up to {n} more calls if a judge asks for another try (not in the amount)",
    ),
    (
        "입력과 최대 토큰을 합한 양이 모델의 문맥 창을 넘습니다. 노드의 최대 토큰을 낮추거나, 넘기는 입력(앞 결과·파일·지식)을 줄이세요.",
        "The input and the max tokens together are more than the model's context window. Lower the node's max tokens, or pass it less (earlier results, files, knowledge).",
    ),
    (
        "입력이 모델의 문맥 창을 채워 답을 끝까지 쓸 자리가 없었습니다. 넘기는 입력(앞 결과·파일·지식)을 줄이거나, 문맥 창이 더 큰 모델을 고르세요.",
        "The input filled the model's context window and left no room for a whole answer. Pass it less (earlier results, files, knowledge), or choose a model with a larger window.",
    ),
    (
        "대화가 모델의 문맥 창을 다 채웠습니다. 에이전트의 최대 단계나 넘기는 자료를 줄이거나, 문맥 창이 더 큰 모델을 고르세요",
        "The conversation filled the model's context window. Lower the agent's max steps, pass it less, or choose a model with a larger window",
    ),
    (
        "지금은 데모 답입니다 · AI 연결",
        "These are demo answers · Connect an AI",
    ),
    (
        "데모는 키 없이 흐름만 보여 줍니다. 실제 답을 받으려면 Claude·Gemini·OpenAI 등의 키를 넣거나 이 PC의 Ollama를 고르세요.",
        "The demo needs no key and only shows how it works. For real answers, add a key for Claude, Gemini, OpenAI or another, or choose Ollama on this PC.",
    ),
    (
        "키가 없어도 데모로 흐름을 볼 수 있습니다.",
        "Without a key, the demo shows how it works.",
    ),
    ("데모로 바꾸기", "Switch to the demo"),
    (
        "새 판이 나왔습니다: {v} · 설정 → 정보에서 받기",
        "A new version is out: {v} · get it in Settings → About",
    ),
    ("새 판 확인", "Check for a new version"),
    (
        "누를 때만 GitHub에 최신 판 번호를 물어봅니다",
        "Asks GitHub for the latest version number, only when you press",
    ),
    ("확인하는 중…", "Checking…"),
    (
        "최신 판을 쓰고 있습니다 ({v})",
        "You have the latest version ({v})",
    ),
    ("새 판 {v} 받기", "Get version {v}"),
    (
        "받는 곳을 브라우저로 엽니다. 저장한 캔버스와 설정은 그대로 남습니다.",
        "Opens the download page in your browser. Your canvases and settings stay as they are.",
    ),
    ("하루에 한 번 스스로 확인", "Check by itself once a day"),
    (
        "앱이 켜져 있을 때 하루에 한 번 GitHub에 최신 판 번호를 물어보고, 새 판이 있으면 아래 상태 줄에 알립니다. 이 PC의 정보는 보내지 않습니다.",
        "While the app is open, asks GitHub for the latest version number once a day and tells you in the status line below when there is a new one. Nothing about this PC is sent.",
    ),
    (
        "GitHub에 연결하지 못했습니다. 인터넷 연결을 확인하세요.",
        "Could not reach GitHub. Check your internet connection.",
    ),
    (
        "GitHub가 지금은 답하지 않습니다. 조금 뒤에 다시 확인하세요.",
        "GitHub is not answering right now. Check again in a little while.",
    ),
    (
        "GitHub에서 판 정보를 읽지 못했습니다.",
        "The version could not be read from GitHub.",
    ),
    ("밝은 테마", "Light themes"),
    ("어두운 테마", "Dark themes"),
    ("이대로 쓰기", "Keep it"),
    ("디자인 고르기", "Choose a design"),
    ("이전 테마로", "Back to my old theme"),
    (
        "도구로 쓰거나 보낸 에이전트라 평가가 다시 실행하지 않음: {names} (그 노드의 자동 재시도를 1 이상으로 두면 다시 실행)",
        "Not run again by the judge, as these agents wrote or sent something with a tool: {names} (set the node's automatic retries to 1 or more to run it again)",
    ),
    (
        "이 에이전트의 도구(쓰기·보내기 포함)가 AI {n}개에서 한 번씩 모두 실행됩니다. 그래도 비교하려면 한 번 더 누르세요.",
        "This agent's tools, including those that write or send, will run once for each of {n} AIs. Press again to compare anyway.",
    ),
    (
        " · 중간에 멈춘 {n}행은 채점하지 않음",
        " · {n} rows stopped midway were not graded",
    ),
    ("[평가: 하지 않음] {what}", "[Suite: not done] {what}"),
    (
        "행마다 실제로 보내고 저장하기",
        "Really send and save for every row",
    ),
    (
        "끄면 알림·HTTP 전송·파일 저장은 하지 않고 보낼 글만 다음으로 넘기며, 승인과 대기는 그냥 지나갑니다",
        "When off, alerts, HTTP sends and file saves are not done and only pass on what they would send; approvals and waits are passed over",
    ),
    (
        "행마다 실제로 함: {names}",
        "Really done for every row: {names}",
    ),
    (
        "평가 중에는 하지 않음: {names}",
        "Not done during a suite: {names}",
    ),
    (
        "행마다 다시 도는 도구·코드: {names}",
        "Tools and code run again for every row: {names}",
    ),
    (
        "이 버전이 모르는 검사:",
        "A check this version does not know:",
    ),
    (
        "비밀로 보이는 변수의 값은 넣지 않음: {names}",
        "Values of variables that look secret were left out: {names}",
    ),
    (
        "키나 비밀번호처럼 보이는 글이 든 노드가 있으니 넘기기 전에 확인하세요: {names}",
        "Some nodes hold text that looks like a key or a password. Check them before you share: {names}",
    ),
    (
        "이 버전이 모르는 값 {n}개({names})를 기본값으로 읽었습니다. 저장하면 원래 값이 사라집니다.",
        "Read {n} values this version does not know ({names}) as defaults. Saving loses the original values.",
    ),
    (
        "파일에 표가 {n}개 있어 첫 표를 가져왔습니다.",
        "The file has {n} tables; the first one was taken.",
    ),
    (
        "지식 묶음을 고르지 않았습니다. 카드에서 고르세요.",
        "No knowledge base is chosen. Pick one on the card.",
    ),
    (
        "지식 묶음 '{wrote}'이 없습니다. 카드에서 고르세요.",
        "There is no knowledge base '{wrote}'. Pick one on the card.",
    ),
    (
        "외부 글(웹·HTTP·에이전트)이 섞인 입력이라 하위 캔버스의 이 노드를 실행하지 않았습니다. 이 노드를 바깥 캔버스로 옮겨 승인을 거치게 하세요. 바깥에서 들어온 글이면 바깥 하위 캔버스 노드의 '외부 글이 와도 실행'을 켜도 됩니다",
        "Outside text (web, HTTP, an agent) is in the input, so this sub-canvas node did not run. Move the node to the outer canvas so that it goes through approval. If the text came in from outside, you can also turn on 'Run even with outside text' for the sub-canvas node on the outer canvas",
    ),
    (
        "하위 캔버스의 '{title}' 노드는 {} 모드라 여기서 실행할 수 없습니다 (승인·시스템 출력은 사람이 필요하고, 기억 쓰기는 저장되지 않습니다)",
        "The sub-canvas node '{title}' is in {} mode and cannot run here (approval and system output need a person, and memory writes would not be kept)",
    ),
    ("만든 그림과 소리", "Made pictures and sounds"),
    ("폴더 열기", "Open folder"),
    (
        "복사한 노드가 너무 많습니다: {n}개 (한 번에 {max}개까지)",
        "Too many copied nodes: {n} (up to {max} at once)",
    ),
    (
        "시작 전 확인을 기다리는 실행이 있습니다",
        "A run is waiting for you to confirm it",
    ),
    (
        "노드 '{title}'에 들어갈 글이 너무 깁니다 (약 {tokens}토큰). AI가 한 번에 읽을 수 없으니 입력을 나누거나 줄이세요.",
        "The text going into node '{title}' is too long (about {tokens} tokens). No AI can read it at once: split or shorten its inputs.",
    ),
    (
        "[오류] 들어갈 글이 너무 깁니다 ({n}자). 보내지 않았습니다. 입력을 나누거나 줄이세요.",
        "[error] The text to send is too long ({n} characters). Nothing was sent. Split or shorten the inputs.",
    ),
    ("외 {n}개", "{n} more"),
    (
        "제목·프롬프트·메모·표 검색 (Ctrl+F)",
        "Search titles, prompts, memos & tables (Ctrl+F)",
    ),
    ("기록을 읽는 중…", "Reading the records…"),
    ("파일을 여는 중…", "Opening the file…"),
    ("결과 검색 (제목·출력)", "Search results (title, output)"),
    ("클릭: 노드로 이동", "Click: go to node"),
    ("개발자에게 의견 보내기", "Send feedback to the developer"),
    (
        "불편한 점이나 바라는 기능을 적어 주세요",
        "What bothers you, or what would you like to have?",
    ),
    ("메일 앱으로 보내기", "Send with the mail app"),
    ("Gmail로 보내기", "Send with Gmail"),
    ("주소 복사", "Copy address"),
    (
        "앱 버전과 운영체제 이름이 함께 적힙니다. 메일에서 확인하고 보내세요.",
        "The app version and the name of the operating system are added. Check the mail, then send it.",
    ),
    (
        "(앞부분만 들어갔습니다. 전체 글은 클립보드에 있으니 여기에 붙여 넣으세요.)",
        "(Only the start fits. The whole text is on the clipboard: paste it here.)",
    ),
    ("Symphony Canvas 의견", "Symphony Canvas feedback"),
    (
        "메일 작성 화면을 열었습니다. 확인하고 보내세요.",
        "The mail is open. Check it and send it.",
    ),
    (
        "메일 작성 화면을 열었습니다. 글이 길어 전체는 클립보드에 복사했으니 붙여 넣으세요.",
        "The mail is open. The text is long, so all of it was copied to the clipboard: paste it there.",
    ),
    (
        "새 판을 자동으로 받아 적용",
        "Get and apply new versions automatically",
    ),
    (
        "하루에 한 번 GitHub에서 새 판을 확인해 받아 두고, 앱을 닫을 때 바꿉니다. 받은 파일이 GitHub에 올라온 것과 같은지 확인합니다. 이 PC의 정보는 보내지 않습니다.",
        "Once a day a new version is looked for on GitHub and fetched, and it takes its place as the app closes. The file is checked against the one on GitHub. Nothing about this PC is sent.",
    ),
    ("새 판 {v} 받아 적용", "Get and apply version {v}"),
    (
        "받아서 확인한 뒤 앱을 닫을 때 바꿉니다. 저장한 캔버스와 설정은 그대로 남습니다.",
        "It is fetched and checked, then takes its place as the app closes. Your saved canvases and settings stay.",
    ),
    ("새 판 {v} 받는 중…", "Getting version {v}…"),
    (
        "지금 다시 시작해 새 판 {v} 쓰기",
        "Restart now with version {v}",
    ),
    (
        "앱을 닫으면 적용됩니다. 저장한 캔버스와 설정은 그대로 남습니다.",
        "It takes its place as the app closes. Your saved canvases and settings stay.",
    ),
    (
        "새 판 {v}을 받았습니다. 앱을 닫으면 적용됩니다.",
        "Version {v} is here. It takes its place as the app closes.",
    ),
    (
        "실행이 끝난 뒤에 다시 시작하세요.",
        "Restart once the run has ended.",
    ),
    ("새 판 {v}(으)로 바꿨습니다.", "Now on version {v}."),
    (
        "새 판을 적용하지 못했습니다: {e}. 누르면 받는 곳을 브라우저로 엽니다.",
        "The new version could not be applied: {e}. Press to open the download page in the browser.",
    ),
    (
        "새 판을 내려받지 못했습니다",
        "The new version could not be downloaded",
    ),
    (
        "받은 파일이 GitHub에 올라온 것과 다릅니다",
        "The file received differs from the one on GitHub",
    ),
    (
        "앱이 있는 폴더에 쓸 수 없습니다",
        "The app's folder cannot be written to",
    ),
    ("쓰지 않는 파일 찾기", "Find unused files"),
    (
        "실행할 때마다 새 파일을 만들어 이 PC에 둡니다. 저장한 캔버스, 판 이력, 실행 기록 어디에도 나오지 않는 파일만 찾습니다.",
        "Every run makes new files and keeps them on this PC. Only files that no saved canvas, version or run record names are found.",
    ),
    ("쓰지 않는 파일이 없습니다.", "There are no unused files."),
    ("쓰지 않는 파일: {what}", "Unused files: {what}"),
    (
        "읽지 못한 파일이 있어, 거기서 쓰는 그림도 들어 있을 수 있습니다: {names}",
        "Some files could not be read, so pictures they use may be among these: {names}",
    ),
    ("휴지통으로 옮기기", "Move to the recycle bin"),
    (
        "앱이 모르는 곳으로 옮긴 캔버스 파일이 쓰는 그림은 가려내지 못합니다. 필요하면 휴지통에서 되살리세요.",
        "Pictures used by a canvas file you moved to a place the app does not know cannot be told apart. Restore them from the recycle bin if you need them.",
    ),
    (
        "휴지통으로 옮겼습니다: {what}",
        "Moved to the recycle bin: {what}",
    ),
    (
        "옮기지 못한 파일: {names}",
        "Files that could not be moved: {names}",
    ),
    (
        "휴지통으로 옮기지 못했습니다 (코드 {code})",
        "Could not be moved to the recycle bin (code {code})",
    ),
    (
        "휴지통으로 옮기지 않았습니다",
        "Not moved to the recycle bin",
    ),
    ("HOME 폴더를 알 수 없습니다", "The HOME folder is not known"),
    (
        "휴지통에 같은 이름의 파일이 있습니다",
        "The recycle bin has a file of the same name",
    ),
    // 12-19 i18n-text
    ("행 {rows}개 · 열 {cols}개", "{rows} rows · {cols} columns"),
    ("숫자 열", "Number columns"),
    ("날짜 열", "Date columns"),
    ("글·분류 열", "Text and category columns"),
    ("열", "Column"),
    ("값 수", "Count"),
    ("빈 칸", "Blank"),
    ("고유", "Unique"),
    ("최소", "Min"),
    ("최대", "Max"),
    ("합계", "Sum"),
    ("평균", "Mean"),
    ("중앙값", "Median"),
    ("표준편차", "Std dev"),
    ("처음", "First"),
    ("마지막", "Last"),
    ("기간(일)", "Span (days)"),
    ("많이 나온 값", "Most common values"),
    ("행", "Rows"),
    ("숫자", "Number"),
    ("참/거짓", "True/false"),
    ("글", "Text"),
    ("빈 열", "Empty"),
    (
        "모두 다름 (식별자일 수 있음)",
        "All different (may be an identifier)",
    ),
    (
        "- {col}: {count}개 ({lo} 미만 또는 {hi} 초과)",
        "- {col}: {count} (below {lo} or above {hi})",
    ),
    (
        "이상치 (사분위 범위 1.5배 밖)",
        "Outliers (outside 1.5 × the interquartile range)",
    ),
    (
        "상관 (피어슨 r, 강한 순)",
        "Correlations (Pearson r, strongest first)",
    ),
    (
        "[없는 열: {missing}] (있는 열: {have})",
        "[Column not found: {missing}] (available: {have})",
    ),
    ("앞 {n}행", "First {n} rows"),
    (
        "(열 {total}개 중 앞 {cols}개만 보임)",
        "(first {cols} of {total} columns shown)",
    ),
    ("(빈 칸)", "(blank)"),
    ("묶음: {col} (묶음 {n}개)", "Groups by {col} ({n} groups)"),
    ("{h} 합계", "{h} sum"),
    ("{h} 평균", "{h} mean"),
    (
        "(묶음 {n}개 중 행이 많은 {max}개만 보임)",
        "(the {max} largest of {n} groups shown)",
    ),
    ("[읽지 못한 파일]", "[Files not read]"),
    ("{name}: 표를 찾지 못했습니다", "{name}: no table found"),
    (
        "분석할 표가 없습니다. CSV·TSV·xlsx·JSON 파일을 첨부하거나 표가 담긴 입력을 연결하세요",
        "No table to analyze. Attach a CSV, TSV, xlsx or JSON file, or link an input that holds a table",
    ),
    ("파일을 찾지 못했습니다 ({e})", "File not found ({e})"),
    ("파일이 {n}MB보다 큽니다", "The file is larger than {n} MB"),
    (
        "파일을 읽지 못했습니다 ({e})",
        "Could not read the file ({e})",
    ),
    (
        "[표 {total}개 중 앞 {max}개만 분석했습니다]",
        "[Only the first {max} of {total} tables were analyzed]",
    ),
    ("열{n}", "Column {n}"),
    ("데이터", "Data"),
    ("표 {n}", "Table {n}"),
    ("본문", "Text"),
    ("{title} (계속)", "{title} (continued)"),
    ("[저장됨] {path}", "[Saved] {path}"),
    ("[보냄: {sent}]", "[Sent: {sent}]"),
    ("대기 완료 ({time})", "Done waiting ({time})"),
    (" · 스킬 {names}", " · skills {names}"),
    ("[에이전트 {n}단계{skills}]", "[Agent: {n} steps{skills}]"),
    ("[파일]", "[Files]"),
    ("라이트", "Light"),
    ("다크", "Dark"),
    ("미드나이트", "Midnight"),
    ("코발트", "Cobalt"),
    ("오션", "Ocean"),
    ("선셋", "Sunset"),
    ("사쿠라", "Sakura"),
    ("라벤더", "Lavender"),
    ("민트", "Mint"),
    ("샌드", "Sand"),
    ("페이퍼", "Paper"),
    ("슬레이트", "Slate"),
    ("에메랄드", "Emerald"),
    ("골드", "Gold"),
    ("그레이프", "Grape"),
    ("커피", "Coffee"),
    ("아크틱", "Arctic"),
    ("코랄", "Coral"),
    ("모노", "Mono"),
    ("고대비", "High Contrast"),
    ("로즈", "Rose"),
    ("스카이", "Sky"),
    ("메도우", "Meadow"),
    ("피치", "Peach"),
    ("틸", "Teal"),
    ("인디고", "Indigo"),
    ("아이보리", "Ivory"),
    ("더스크", "Dusk"),
    ("스톰", "Storm"),
    ("차콜", "Charcoal"),
    ("오로라", "Aurora"),
    ("네뷸라", "Nebula"),
    ("루비", "Ruby"),
    ("자수정", "Amethyst"),
    ("비취", "Jade"),
    ("샴페인 골드", "Champagne Gold"),
    ("오팔", "Opal"),
    ("토파즈", "Topaz"),
    ("은하수", "Galaxy"),
    ("홀로그램", "Hologram"),
    ("플라밍고", "Flamingo"),
    ("용암", "Lava"),
    ("심해", "Deep Sea"),
    ("벨벳", "Velvet"),
    ("티타늄", "Titanium"),
    ("열대", "Tropical"),
    ("흑진주", "Black Pearl"),
    ("그라디언트 디자인", "Gradient designs"),
    (
        "그라디언트 디자인을 입혔습니다. 설정 › 화면에서 20가지 중에 고르거나 이전 테마로 되돌릴 수 있습니다.",
        "The app now wears a gradient design. Pick one of 20, or go back to your earlier theme, in Settings › View.",
    ),
    ("거절됨", "Rejected"),
    ("건너뜀", "Skipped"),
    ("결론", "Conclusion"),
    ("핵심 요점", "Key points"),
    ("사실 확인", "Fact check"),
    ("맞음", "confirmed"),
    ("다름 ⚠", "contradicted ⚠"),
    ("확인 불가", "unverified"),
    ("인사이트", "Insights"),
    ("확신도", "Confidence"),
    ("위험과 기회", "Risks and opportunities"),
    ("더 알아볼 것", "To look into"),
    ("덧붙일 점", "Remarks"),
    ("빠진 관점", "Missing viewpoints"),
    ("다음 단계", "Next steps"),
    ("핵심 요약", "Executive summary"),
    ("주요 결과", "Findings"),
    ("핵심 수치", "Key figures"),
    ("위험과 과제", "Risks and issues"),
    ("권고 사항", "Recommendations"),
    ("확인이 필요한 점", "To be confirmed"),
    ("사실 확인 표", "Fact-check table"),
    ("주장", "Claim"),
    ("판정", "Verdict"),
    ("총평", "Summary"),
    ("같은 점", "Where they agree"),
    ("다른 점", "Where they differ"),
    ("종합", "Combined answer"),
    ("원인", "Cause"),
    ("고치는 방법", "How to fix it"),
    ("다시 실행 전 확인", "Before running again"),
    ("달라진 점", "What changed"),
    ("영향", "What it means"),
    ("확인할 것", "To check"),
    ("답", "Answer"),
    ("판단 근거", "Basis"),
    ("(없음)", "(none)"),
    ("(출력 없음)", "(no output)"),
    (
        "[오류] 요청 시간이 초과되었습니다.",
        "[error] request timed out.",
    ),
    ("＋ 노드 추가", "+ Add node"),
    ("＋ 컨텍스트", "+ Context"),
    ("▶ ON 전체 실행", "▶ Run all ON"),
    ("▶ 실행", "▶ Run"),
    ("● 키 OK", "● Key OK"),
    ("○ 키 없음", "○ No key"),
    ("→ 연결", "→ Link"),
    ("· 끊김", "· off"),
    ("· 세션 키: 없음", "· session key: none"),
    ("· 세션 키: 입력됨", "· session key: set"),
    ("· 연결됨", "· connected"),
    ("· 연결 중…", "· connecting…"),
    ("API 키", "API key"),
    ("API 설정 저장", "Save API settings"),
    ("API 설정 초기화", "Reset API settings"),
    (
        "API 설정을 기본값으로 되돌렸습니다.",
        "API settings reset to defaults.",
    ),
    ("✨ 블루프린트", "✨ Blueprint"),
    (
        "블루프린트 — 프롬프트로 노드 만들기",
        "Blueprint — create nodes from a prompt",
    ),
    (
        "뺀 노드를 반영하면 확인할 점 {n}개",
        "{n} things to check with the nodes left out",
    ),
    (
        "큰 계획은 수정 답이 잘릴 수 있습니다. 실패하면 설명을 고쳐 다시 만드세요.",
        "A revision of a large plan may come back cut off. If it fails, edit the description and plan again.",
    ),
    (
        "메모지를 추가했습니다. 확대하면 입력할 수 있습니다.",
        "Note added. Zoom in to type in it.",
    ),
    (
        "순환이 생기는 캔버스 연결 {n}개는 건너뛰었습니다.",
        "{n} canvas links were skipped: they would close a loop.",
    ),
    ("시간 초과", "Timed out"),
    ("작업이 중단됨", "The job stopped"),
    ("잘라내기", "Cut"),
    ("전체 선택", "Select all"),
    ("선택한 노드 {n}개", "{n} selected nodes"),
    ("선택 켜기/끄기", "Turn selection on/off"),
    ("선택을 그룹으로 묶기", "Group the selection"),
    ("선택 복사", "Copy selection"),
    ("이 노드", "This node"),
    ("■ 실행 취소", "■ Stop run"),
    ("끄기 (OFF)", "Turn off (OFF)"),
    ("켜기 (ON)", "Turn on (ON)"),
    ("펼치기", "Expand"),
    ("제목만 보기", "Title only"),
    ("칸 맞춤", "Cell alignment"),
    ("메모지", "Note"),
    ("텍스트", "Text"),
    (
        "이 노드의 모드는 그림을 받지 않습니다. 일반 노드에 연결하세요.",
        "This node's mode takes no pictures. Link it to a normal node.",
    ),
    (
        "글 파일을 메모지로 가져왔습니다: {name}",
        "Text file brought in as a note: {name}",
    ),
    ("줄마다 합치기", "Merge each row"),
    ("이 행 전체 합치기", "Merge this whole row"),
    ("범위 고르기", "Select cells"),
    ("이 행 고르기", "Select this row"),
    ("이 열 고르기", "Select this column"),
    ("표 전체 고르기", "Select the whole table"),
    (
        "오른쪽 버튼으로 칸을 끌어도 고릅니다",
        "You can also drag over cells with the right button",
    ),
    ("제목 편집", "Edit title"),
    ("→ 연결 시작", "→ Start link"),
    ("입력 연결 모두 끊기", "Remove all input links"),
    ("출력 창으로 보기", "Open output window"),
    ("제목 복사", "Copy title"),
    ("메모 편집", "Edit memo"),
    ("배경색", "Background"),
    ("이 노드 보기 (100%)", "Show this node (100%)"),
    (
        "드래그: 이동 · 우클릭: 색·복제·삭제",
        "Drag: move · right-click: color, duplicate, delete",
    ),
    ("글자 서식", "Text format"),
    ("굵게", "Bold"),
    ("기울임", "Italic"),
    ("밑줄", "Underline"),
    ("취소선", "Strikethrough"),
    ("크기", "Size"),
    ("글자색", "Text color"),
    ("글자 크기 줄이기", "Smaller text"),
    ("글자 크기 키우기", "Larger text"),
    ("글꼴", "Font"),
    ("글꼴 검색", "Search fonts"),
    ("글꼴 목록을 읽는 중…", "Reading installed fonts…"),
    ("기본 글꼴", "Default font"),
    (
        "이 PC에 없는 글꼴입니다: {name}",
        "Not installed on this PC: {name}",
    ),
    ("기본값으로", "Reset to default"),
    ("메모지 복제", "Duplicate note"),
    ("글 복사", "Copy text"),
    ("메모지 삭제", "Delete note"),
    ("메모를 입력하세요", "Type a note"),
    ("메모지 글을 복사했습니다.", "Note text copied."),
    ("메모지를 삭제했습니다.", "Note deleted."),
    ("여기에 메모지 추가", "Add a note here"),
    ("CSV 파일로 저장…", "Save as CSV file…"),
    (
        "{n}행 숨김 · 표 메뉴 «정렬·거르기»에서 해제",
        "{n} rows hidden · clear them in the table menu's «Sort & filter»",
    ),
    (
        "«{name}» 열의 작은 값부터 정렬했습니다. Ctrl+Z로 되돌립니다.",
        "Sorted by «{name}», smallest first. Ctrl+Z undoes it.",
    ),
    (
        "«{name}» 열의 큰 값부터 정렬했습니다. Ctrl+Z로 되돌립니다.",
        "Sorted by «{name}», largest first. Ctrl+Z undoes it.",
    ),
    (
        "«{title}» 노드의 프롬프트에 붙이기",
        "Add to the prompt of «{title}»",
    ),
    ("«{value}»인 행만 보기", "Show only rows with «{value}»"),
    (
        "«{value}»인 행만 보입니다 ({n}행 숨김). 표 메뉴의 «거르기 해제»로 모두 봅니다.",
        "Showing only rows with «{value}» ({n} hidden). «Clear filter» in the table menu shows them all.",
    ),
    ("가운데", "Center"),
    ("거르기 해제", "Clear filter"),
    (
        "거르기를 해제한 뒤 칸을 합칠 수 있습니다.",
        "Clear the filter before merging cells.",
    ),
    (
        "고른 노드의 프롬프트에 붙이기",
        "Add to the selected node's prompt",
    ),
    ("내보내기·AI로", "Export & AI"),
    ("노드 하나를 먼저 고르세요", "Select one node first"),
    ("노드·메모·표 검색", "Search nodes, notes and tables"),
    (
        "다른 합친 칸과 겹쳐 합칠 수 없습니다.",
        "These cells overlap other merged cells, so they cannot be merged.",
    ),
    (
        "다음 표를 바탕으로 답하세요.",
        "Answer based on the following table.",
    ),
    ("아래 계산 줄", "Total row"),
    ("아래에 행 {n}개 추가", "Insert {n} rows below"),
    ("엑셀 파일로 저장…", "Save as Excel file…"),
    (
        "여러 행을 합친 칸이 있으면 거를 수 없습니다.",
        "A table with cells merged across rows cannot be filtered.",
    ),
    ("열 {n}개 삭제", "Delete {n} columns"),
    ("열 너비 같게", "Equal column widths"),
    ("열 너비를 글에 맞추기", "Fit column widths to the text"),
    ("열 맞춤", "Column alignment"),
    ("열을 오른쪽으로", "Move column right"),
    ("열을 왼쪽으로", "Move column left"),
    ("오른쪽에 열 {n}개 추가", "Insert {n} columns to the right"),
    ("왼쪽에 열 {n}개 추가", "Insert {n} columns to the left"),
    ("위에 행 {n}개 추가", "Insert {n} rows above"),
    (
        "이 노드의 출력에 표가 없습니다.",
        "This node's output has no table.",
    ),
    ("이 표로 새 노드 만들기", "New node from this table"),
    ("일치하는 항목 없음", "No matches"),
    ("자동 (숫자는 오른쪽)", "Auto (numbers to the right)"),
    ("작은 값부터 정렬", "Sort smallest first"),
    ("정렬·거르기", "Sort & filter"),
    ("첫 행은 머리글", "First row is a header"),
    (
        "출력의 표를 캔버스에 놓기",
        "Put the output's table on the canvas",
    ),
    ("칸", "Cells"),
    (
        "칸 {n}개를 복사했습니다. 엑셀에 붙여 넣을 수 있습니다.",
        "Copied {n} cells. You can paste them into Excel.",
    ),
    ("칸 {n}개를 비웠습니다.", "Cleared {n} cells."),
    ("칸 {n}개를 합쳤습니다.", "Merged {n} cells."),
    ("칸 나누기", "Unmerge cells"),
    ("칸 비우기", "Clear cells"),
    ("칸 색", "Cell color"),
    ("칸 색 없애기", "Remove cell color"),
    ("칸 안에서 줄 바꾸기", "Wrap text in cells"),
    ("칸 합치기", "Merge cells"),
    ("큰 값부터 정렬", "Sort largest first"),
    ("텍스트:", "Text:"),
    (
        "파일에서 표 가져오기 (CSV·엑셀)…",
        "Import a table from a file (CSV, Excel)…",
    ),
    ("표", "Table"),
    ("표 {r}행 × {c}열", "Table, {r} rows × {c} columns"),
    ("표 모양", "Table layout"),
    ("표 파일", "Table files"),
    ("표:", "Table:"),
    (
        "표로 만들 칸이 없습니다.",
        "There are no cells to make a table from.",
    ),
    (
        "표를 «{title}» 노드의 프롬프트 끝에 붙였습니다.",
        "Added the table to the end of the prompt of «{title}».",
    ),
    (
        "표를 가져오지 못했습니다: {e}",
        "Could not import the table: {e}",
    ),
    (
        "표를 가져왔습니다: {name} ({r}행 × {c}열)",
        "Imported a table: {name} ({r} rows × {c} columns)",
    ),
    (
        "표를 새 노드의 프롬프트로 넣었습니다. 지시를 덧붙여 실행하세요.",
        "Put the table into a new node's prompt. Add your instructions and run it.",
    ),
    (
        "표를 저장하지 못했습니다: {e}",
        "Could not save the table: {e}",
    ),
    (
        "표를 파일로 저장했습니다: {name}",
        "Saved the table to a file: {name}",
    ),
    (
        "합친 칸이 걸쳐 있어 옮길 수 없습니다.",
        "Merged cells reach across it, so it cannot be moved.",
    ),
    (
        "합친 칸이 있는 행은 정렬할 수 없습니다.",
        "Rows with merged cells cannot be sorted.",
    ),
    ("행 {n}개 삭제", "Delete {n} rows"),
    ("행·열 옮기기", "Move row or column"),
    ("행을 아래로", "Move row down"),
    ("행을 위로", "Move row up"),
    (
        "캔버스 이미지를 이미 저장하는 중입니다.",
        "A canvas picture is already being saved.",
    ),
    ("캔버스를 찍는 중…", "Taking a picture of the canvas…"),
    (
        "캔버스 이미지를 저장했습니다: {name} ({w}×{h})",
        "Canvas picture saved: {name} ({w}×{h})",
    ),
    (
        "캔버스 이미지 저장 실패: {e}",
        "Could not save the canvas picture: {e}",
    ),
    (
        "캔버스가 보이지 않아 찍을 수 없습니다.",
        "The canvas is not showing, so no picture can be taken.",
    ),
    (
        "캔버스를 찍지 못했습니다. 창을 최소화하지 않은 채로 다시 해 보세요.",
        "Could not take a picture of the canvas. Try again with the window not minimized.",
    ),
    ("캔버스 이미지를 저장하는 중…", "Saving the canvas picture…"),
    ("캔버스를 이미지로 저장", "Save canvas as picture"),
    ("보이는 화면 그대로", "As shown"),
    ("전체가 보이게 맞춰서", "Fitted to show everything"),
    ("캔버스 이미지 저장", "Save canvas picture"),
    ("전체 캔버스 이미지 저장", "Save whole canvas picture"),
    (
        "보이는 캔버스를 그대로 PNG로 · 확대 바·미니맵은 빼고",
        "The canvas as shown, as a PNG · without the zoom bar and minimap",
    ),
    (
        "노드·메모·표가 모두 보이게 맞춘 뒤 찍고, 보던 화면으로 돌아옵니다",
        "Fits every node, note and table into view, takes the picture, then goes back to your view",
    ),
    (
        "보이는 곳에 바탕 없는 글 · 캔버스 우클릭으로도",
        "Text with no paper where you are looking · also from the canvas right-click menu",
    ),
    (
        "보이는 곳에 3×3 표 · 크기는 캔버스 우클릭에서 고르기",
        "A 3×3 table where you are looking · pick its size from the canvas right-click menu",
    ),
    ("여기에 텍스트 추가", "Add text here"),
    ("웹 영상", "Web video"),
    (
        "영상에서 알고 싶은 것 (비우면 요약):",
        "What to find out from the video (empty: a summary):",
    ),
    (
        "예: 핵심 주장과 근거를 시각과 함께 정리해 주세요",
        "E.g. list the main claims and their evidence, with times",
    ),
    (
        "영상 링크가 없습니다. 카드에 링크를 넣으세요.",
        "There is no video link. Put one in the card.",
    ),
    (
        "영상 정보를 읽지 못했습니다: {why}",
        "Could not read about the video: {why}",
    ),
    (
        "이 페이지에서 AI가 볼 수 있는 영상 파일을 찾지 못했고, 읽을 글도 거의 없습니다.",
        "This page has no video file the AI can watch, and hardly any text to read.",
    ),
    (
        "※ 영상을 직접 보지 않고 페이지의 제목·설명 글만 읽고 쓴 답입니다.",
        "※ The video itself was not watched: this answer rests on the page's title and description only.",
    ),
    ("영상을 받는 중… {n}MB", "Fetching the video… {n} MB"),
    (
        "영상 파일이 너무 큽니다 (한도 {max}MB).",
        "The video file is too large (limit {max} MB).",
    ),
    (
        "영상을 Gemini에 올리는 중…",
        "Uploading the video to Gemini…",
    ),
    (
        "Gemini가 올린 영상을 처리하지 못했습니다 (FAILED)",
        "Gemini could not process the uploaded video (FAILED)",
    ),
    (
        "비공개이거나 없는 영상입니다 ({e})",
        "The video is private or does not exist ({e})",
    ),
    ("웹 영상 추가", "Add web video"),
    ("여기에 웹 영상 추가", "Add web video here"),
    (
        "유튜브 같은 영상 링크를 넣어 앱에서 보고, 프롬프트로 내용을 분석합니다",
        "Put in a video link, such as YouTube's: watch it in the app and analyze it with a prompt",
    ),
    (
        "영상 링크 붙여넣기 (유튜브·비메오·TED·mp4…)",
        "Paste a video link (YouTube, Vimeo, TED, mp4…)",
    ),
    (
        "영상 링크를 아래에 붙여 넣으세요",
        "Paste a video link below",
    ),
    ("영상 보기", "Watch video"),
    ("영상 정보를 가져오는 중…", "Reading about the video…"),
    (
        "Gemini가 영상을 직접 보고 답합니다",
        "Gemini watches the video and answers",
    ),
    (
        "영상은 보지 않고 페이지 글만 읽습니다",
        "Reads the page's text, not the video",
    ),
    ("+ 분석", "+ Ask"),
    (
        "이 영상에 대해 묻는 프롬프트 노드를 이어 붙입니다. 여러 개를 붙여 서로 다른 AI와 질문을 쓸 수 있습니다",
        "Links a prompt node to ask about this video. Add several to use different AIs and questions",
    ),
    (
        "{eye} 모델이 영상을 보고, {ai} 모델이 답합니다",
        "{eye} watches the video, {ai} answers",
    ),
    (
        "장면 그림과 말소리로 분석합니다",
        "Analyzes the scenes and the speech",
    ),
    (
        "장면 그림으로 분석합니다 (말소리 제외)",
        "Analyzes the scenes (without the speech)",
    ),
    (
        "말소리를 받아 적어 분석합니다",
        "Analyzes the speech, written down",
    ),
    (
        "붙여 넣은 대본으로 분석합니다",
        "Analyzes the transcript you pasted",
    ),
    (
        "데모 답입니다. AI를 연결하면 영상을 분석합니다",
        "Demo answers. Connect an AI to have the video analyzed",
    ),
    ("대본 넣기", "Add transcript"),
    (
        "Gemini 키나 대본이 있어야 분석합니다",
        "Needs a Gemini key or a transcript",
    ),
    ("대본", "Transcript"),
    ("영상 분석", "Video analysis"),
    (
        "영상 분석 노드를 이어 붙였습니다. 질문을 고쳐 실행하면 영상부터 살펴봅니다.",
        "Linked a video analysis node. Edit its question and run it: the video is looked at first.",
    ),
    ("말소리", "Speech"),
    (
        "이 영상을 분석하려면 Gemini 키를 설정하거나 '대본 넣기'로 대본을 붙여 넣으세요.",
        "To analyze this video, set a Gemini key or paste its transcript with 'Add transcript'.",
    ),
    (
        "{eye} 모델이 영상을 보는 중…",
        "{eye} is watching the video…",
    ),
    (
        "영상에서 장면을 꺼내는 중…",
        "Taking the scenes out of the video…",
    ),
    (
        "말소리를 받아 적는 중… {n}/{all}",
        "Writing down the speech… {n}/{all}",
    ),
    (
        "볼 구간이 영상이 끝난 뒤입니다 (영상 길이 {long}).",
        "The part to watch starts after the video ends (its length is {long}).",
    ),
    (
        "이 PC에서 영상의 장면을 꺼내지 못했습니다.",
        "This PC could not take the scenes out of the video.",
    ),
    (
        "이 PC에서 영상의 소리를 꺼내지 못했습니다",
        "This PC could not take the sound out of the video",
    ),
    (
        "※ 말소리는 듣지 못하고 장면 그림만 보고 쓴 답입니다.",
        "※ The speech was not heard: this answer rests on the pictures of the scenes only.",
    ),
    (
        "※ 말소리를 끝까지 받아 적지 못했습니다: {why}",
        "※ The speech could not be written down to its end: {why}",
    ),
    (
        "※ 장면은 보지 못하고 말소리만 받아 적어 쓴 답입니다.",
        "※ The scenes were not seen: this answer rests on the speech only.",
    ),
    (
        "말소리가 없는 영상입니다. 그림을 보는 AI를 고르세요.",
        "Nobody speaks in this video. Pick an AI that takes pictures.",
    ),
    (
        "{run} 실행 · {line} 줄 바꿈",
        "{run} runs · {line} new line",
    ),
    ("다른 창 위에 항상 두기", "Keep above other windows"),
    (
        "다른 프로그램 위에 떠 있는 작은 창에서 바로 묻거나 노드를 실행하고 결과를 봅니다",
        "Ask right away or run a node, and read the result, in a small window above other programs",
    ),
    ("다음 답", "Next answer"),
    ("무엇이든 물어보세요", "Ask anything"),
    (
        "물어볼 것을 적고 Enter를 누르세요. 답이 여기에 나옵니다.",
        "Type a question and press Enter. The answer appears here.",
    ),
    (
        "바로 물어보거나, 캔버스의 노드를 골라 실행합니다",
        "Ask right away, or pick a node of the canvas to run",
    ),
    ("바탕화면 위젯", "Desktop widget"),
    ("빠른 질문", "Quick question"),
    (
        "실행하면 결과가 여기에 나옵니다",
        "Run it and the result appears here",
    ),
    ("위젯 닫기", "Close widget"),
    ("이전 답", "Previous answer"),
    ("중지했습니다", "Stopped"),
    (
        "질문과 답을 캔버스에 노드로 넣기",
        "Put the question and answer on the canvas as a node",
    ),
    (
        "캔버스에 '{title}' 노드로 넣었습니다.",
        "Added to the canvas as the node '{title}'.",
    ),
    (
        "캔버스에 노드가 없습니다",
        "There are no nodes on the canvas",
    ),
    ("캔버스에서 보기", "Show on the canvas"),
    (
        "큰 창 내려놓기 (위젯만 남김)",
        "Minimize the main window (keep only the widget)",
    ),
    ("큰 창 열기", "Open the main window"),
    (
        "항상 위에 있음 · 누르면 풉니다",
        "Always on top · click to turn off",
    ),
    (
        "TED는 영상을 AI에 쓰는 것을 허락하지 않아 보기만 합니다.",
        "TED does not allow its videos to be used with AI, so this one can only be watched.",
    ),
    (
        "이 영상을 분석하려면 '대본 넣기'로 대본을 붙여 넣으세요.",
        "To analyze this video, paste its transcript with 'Add transcript'.",
    ),
    ("대본이 있어야 분석합니다", "Needs a transcript to analyze"),
    (
        "가지고 있거나 써도 되는 대본을 붙여 넣으면 어떤 AI로도 분석합니다",
        "Paste a transcript you own or may use, and any AI can analyze it",
    ),
    (
        "권리가 있거나 허락받은 영상과 대본만 넣으세요.",
        "Use only videos and transcripts you have the rights to or permission for.",
    ),
    (
        "YouTube 영상은 YouTube 서비스 약관에 따라 재생합니다. 재생하면 YouTube와 Google이 시청 정보를 받습니다.",
        "YouTube videos play under the YouTube Terms of Service. When you play one, YouTube and Google receive viewing data.",
    ),
    ("YouTube 약관", "YouTube terms"),
    ("Google 개인정보처리방침", "Google Privacy Policy"),
    ("동의하고 재생", "Agree and play"),
    (
        "DuckDuckGo는 키 없이 씁니다. 공식 API가 아니라 결과 페이지를 읽으므로 개인이 가볍게 쓸 때만 고르세요. 업무나 많은 검색에는 키가 있는 검색 API를 쓰세요.",
        "DuckDuckGo needs no key. It has no official API: its results page is read, so pick it for light personal use only. For work or many searches, use a search API with a key.",
    ),
    (
        "무료 등급 키로 보낸 내용은 Google이 제품 개선에 쓰고 사람이 볼 수 있습니다. 개인정보나 비밀은 넣지 마세요.",
        "Google may use what you send with a free-tier key to improve its products, and people may read it. Leave out personal or secret information.",
    ),
    (
        "AI가 만든 파일의 속성에는 'AI-generated' 표시를 넣습니다.",
        "Files made by AI are marked 'AI-generated' in their properties.",
    ),
    ("이용 안내와 개인정보", "Use and privacy"),
    (
        "저작권, 영상 사이트의 약관, AI 표시, 데이터가 가는 곳",
        "Copyright, video sites' terms, AI marks, where data goes",
    ),
    ("볼 구간", "Part to watch"),
    ("끝", "End"),
    (
        "분:초로 적습니다 (예: 1:30). 비우면 처음부터 끝까지 봅니다",
        "As minutes:seconds (e.g. 1:30). Empty: from start to end",
    ),
    ("브라우저에서 열기", "Open in browser"),
    (
        "웹 영상 노드를 추가했습니다. 링크를 붙여 넣으세요.",
        "Added a web video node. Paste a link.",
    ),
    (
        "웹 영상 노드를 만들었습니다. ▶를 누르면 앱에서 보고, 실행하면 내용을 분석합니다.",
        "Made a web video node. ▶ plays it in the app; running it analyzes the video.",
    ),
    (
        "앱 안에서 재생하지 못해 브라우저로 열었습니다: {why}",
        "Could not play it in the app, so it was opened in the browser: {why}",
    ),
    ("재생기를 여는 중…", "Opening the player…"),
    ("여기에 표 추가", "Add a table here"),
    ("텍스트 추가", "Add text"),
    ("표 추가", "Add table"),
    (
        "텍스트를 추가했습니다. 바로 입력하세요.",
        "Text added. Type away.",
    ),
    (
        "텍스트를 추가했습니다. 확대하면 입력할 수 있습니다.",
        "Text added. Zoom in to type in it.",
    ),
    (
        "표를 추가했습니다. 칸을 눌러 입력하고, Tab으로 다음 칸으로 갑니다.",
        "Table added. Click a cell to type in it; Tab goes to the next cell.",
    ),
    (
        "표를 추가했습니다. 확대하면 입력할 수 있습니다.",
        "Table added. Zoom in to type in it.",
    ),
    ("텍스트를 입력하세요", "Type text"),
    (
        "드래그: 이동 · 우클릭: 서식·복제·삭제",
        "Drag: move · Right-click: format, duplicate, delete",
    ),
    (
        "드래그: 이동 · 우클릭: 행·열·복사·삭제",
        "Drag: move · Right-click: rows, columns, copy, delete",
    ),
    ("텍스트 복제", "Duplicate text"),
    ("텍스트 삭제", "Delete text"),
    ("텍스트를 삭제했습니다.", "Text deleted."),
    ("텍스트를 복사했습니다.", "Text copied."),
    ("위에 행 추가", "Insert row above"),
    ("아래에 행 추가", "Insert row below"),
    ("왼쪽에 열 추가", "Insert column left"),
    ("오른쪽에 열 추가", "Insert column right"),
    ("행 삭제", "Delete row"),
    ("열 삭제", "Delete column"),
    ("표 복사 (엑셀용)", "Copy table (for Excel)"),
    ("Markdown 표로 복사", "Copy as Markdown table"),
    ("표 복제", "Duplicate table"),
    ("표 삭제", "Delete table"),
    ("표를 삭제했습니다.", "Table deleted."),
    (
        "표를 복사했습니다. 엑셀에 붙여 넣을 수 있습니다.",
        "Table copied. You can paste it into Excel.",
    ),
    (
        "표를 Markdown으로 복사했습니다.",
        "Table copied as Markdown.",
    ),
    (
        "붙여 넣었습니다: {r}행 × {c}열",
        "Pasted: {r} rows × {c} columns",
    ),
    ("표 {c}열 × {r}행", "Table: {c} columns × {r} rows"),
    ("크기를 고르세요", "Pick a size"),
    ("여기에 이미지 추가", "Add a picture here"),
    ("음성·동영상 파일 추가", "Add audio or video file"),
    ("파일만…", "File only…"),
    ("분석 프롬프트와 함께…", "With an analysis prompt…"),
    ("내용 분석", "Content analysis"),
    (
        "분석 프롬프트를 연결했습니다. 실행하면 받아 적은 글을 분석합니다.",
        "Linked an analysis prompt. Run it to analyze the transcript.",
    ),
    ("음성·동영상 파일", "Audio and video files"),
    ("소리 꺼내는 중", "taking the sound out"),
    ("이미지 추가", "Add picture"),
    (
        "파일에서 고르기 · 캡처한 화면은 캔버스에서 Ctrl+V",
        "Pick a file · paste a screenshot on the canvas with Ctrl+V",
    ),
    (
        "이미지를 추가했습니다. 끌어서 옮기고, 모서리를 끌어 크기를 바꾸세요.",
        "Picture added. Drag it to move it, and drag its corner to resize it.",
    ),
    (
        "이미지를 넣지 못했습니다: {e}",
        "Could not add the picture: {e}",
    ),
    (
        "파일이 너무 큽니다 (64MB까지)",
        "The file is too large (64 MB at most)",
    ),
    (
        "그림 파일이 아닙니다 (PNG·JPG·GIF·WebP·BMP)",
        "Not a picture file (PNG, JPG, GIF, WebP, BMP)",
    ),
    (
        "그림이 너무 큽니다 (한 변 16,384px까지)",
        "The picture is too large (16,384 px per side at most)",
    ),
    ("이미지를 바꿨습니다.", "Picture replaced."),
    ("이미지 바꾸기", "Replace picture"),
    ("원래 비율로", "Original proportions"),
    ("이미지 복제", "Duplicate picture"),
    ("이미지 삭제", "Delete picture"),
    ("이미지를 삭제했습니다.", "Picture deleted."),
    ("이미지를 찾을 수 없습니다", "Picture not found"),
    ("다시 실행", "Redo"),
    ("100% 보기", "Zoom to 100%"),
    ("미니맵 보기", "Show minimap"),
    (
        "메모지를 추가했습니다. 바로 입력하세요.",
        "Note added. Type away.",
    ),
    ("{s}초", "{s}s"),
    ("계획 미리보기", "Plan preview"),
    ("{kept}/{total}개 사용", "{kept}/{total} used"),
    ("이름:", "Name:"),
    ("그룹 제목이 됩니다", "Becomes the group title"),
    ("확인할 점 {n}개", "{n} things to check"),
    (
        "끄면 이 노드를 빼고 앞뒤를 이어 줍니다",
        "Off: leaves this node out and links its neighbours",
    ),
    ("캔버스 연결", "Canvas links"),
    ("프롬프트·메모", "Prompt & memo"),
    ("그룹으로 묶기", "Wrap in a group"),
    ("추가한 뒤 바로 실행", "Run after adding"),
    ("캔버스에 추가 ({n}개)", "Add to canvas ({n})"),
    ("버리기", "Discard"),
    (
        "예: 3번 뒤에 검수 단계를 넣어 줘",
        "E.g.: add a review step after node 3",
    ),
    ("수정 요청", "Request changes"),
    (
        "지금 계획과 요청을 함께 보내 고친 계획을 받습니다",
        "Sends the plan with your request and gets a revised plan",
    ),
    (
        "API 없이 불러와 미리보기로 엽니다 (Mock에서도 됩니다)",
        "Loads into the preview without an API (works with Mock too)",
    ),
    ("기본 제공", "Built-in"),
    ("불러오기", "Load"),
    ("저장한 계획", "Saved plans"),
    (
        "저장할 이름 (비우면 계획 이름)",
        "Name to save (empty: the plan's name)",
    ),
    ("미리보기 저장", "Save preview"),
    ("파일로 내보내기", "Export to file"),
    ("파일에서 가져오기", "Import from file"),
    ("고칠 내용을 입력하세요.", "Describe what to change."),
    ("계획을 고치는 중…", "Revising the plan…"),
    (
        "답을 읽지 못해 한 번 더 요청하는 중… ({e})",
        "Could not read the answer, asking once more… ({e})",
    ),
    (
        "{n}개 노드 계획을 만들었습니다. 확인한 뒤 캔버스에 추가하세요.",
        "Planned {n} nodes. Check them, then add them to the canvas.",
    ),
    (
        "{n}개 노드 계획을 만들었습니다 (확인할 점 {w}개). 확인한 뒤 캔버스에 추가하세요.",
        "Planned {n} nodes ({w} things to check). Check them, then add them to the canvas.",
    ),
    ("블루프린트", "Blueprint"),
    ("불러오지 못했습니다: {e}", "Could not load: {e}"),
    (
        "라이브러리에 저장했습니다: {name}",
        "Saved to the library: {name}",
    ),
    ("저장하지 못했습니다: {e}", "Could not save: {e}"),
    ("파일로 내보냈습니다: {path}", "Exported: {path}"),
    (
        "기사 요약 → 영어 번역 → 검수",
        "Article summary → English translation → review",
    ),
    (
        "웹 조사 → 정리 → 보고서",
        "Web research → key points → report",
    ),
    (
        "아이디어 → 장단점 → 실행 계획",
        "Ideas → pros & cons → action plan",
    ),
    (
        "초안 3개 → 평가로 최선 고르기",
        "Three drafts → a judge picks the best",
    ),
    (
        "이메일 초안 → 다듬기 → 승인",
        "Email draft → polish → approval",
    ),
    ("자동", "Auto"),
    ("개", ""),
    ("노드 만들기", "Create nodes"),
    ("이미 생성 중입니다.", "Already creating."),
    ("{n}개 노드를 만들었습니다.", "Created {n} nodes."),
    ("블루프린트 해석 실패: {e}", "Blueprint parse failed: {e}"),
    (
        "블루프린트 시간 초과. 다시 시도하세요.",
        "Blueprint timed out. Try again.",
    ),
    ("블루프린트 작업이 중단됨", "Blueprint job interrupted"),
    ("이 PC에 키 저장", "Remember key on this PC"),
    ("초기화 확인", "Confirm reset"),
    (
        "한 번 더 누르면 API 설정이 초기화됩니다.",
        "Press again to reset API settings.",
    ),
    ("· 저장된 키: 없음", "· saved key: none"),
    ("· 저장된 키: 있음", "· saved key: set"),
    ("저장된 키 지우기", "Delete saved key"),
    (
        "이 제공자의 키만 지웁니다. 다른 제공자의 키는 그대로입니다.",
        "Deletes only this provider's key. The other providers' keys stay.",
    ),
    (
        "이 제공자의 저장된 키를 지웠습니다.",
        "Deleted this provider's saved key.",
    ),
    ("MCP 서버 (stdio)", "MCP servers (stdio)"),
    ("MCP 연결", "MCP"),
    (
        "Mock은 네트워크 없이 데모 출력을 만듭니다. 실제 호출은 Meta·Claude·Gemini·DeepSeek·OpenAI 중 하나를 선택하세요.",
        "Mock generates demo output offline. Select Meta, Claude, Gemini, DeepSeek or OpenAI for real calls.",
    ),
    ("OFF — 전체 실행 제외", "OFF — excluded from batch run"),
    (
        "같은 이름의 서버가 이미 있습니다.",
        "A server with this name already exists.",
    ),
    ("개별 출력:", "Output:"),
    ("결과 패널 닫기", "Hide results"),
    (
        "결과는 노드의 컨텍스트로 첨부되어 다음 생성에 함께 전송됩니다.",
        "Results are attached as node context and sent with the next generation.",
    ),
    (
        "공백으로 구분, 공백 든 경로는 큰따옴표로 감싸기, 예: -y @modelcontextprotocol/server-x",
        "Space-separated; wrap paths with spaces in double quotes, e.g. -y @modelcontextprotocol/server-x",
    ),
    (
        "저장 파일을 읽지 못해 따로 보관했습니다: {path} ({e})",
        "Couldn't read the save file, so it was set aside: {path} ({e})",
    ),
    (
        "저장 파일을 읽지 못해 백업에서 불러왔습니다. 읽지 못한 파일은 따로 보관했습니다: {path} ({e})",
        "Couldn't read the save file, so the backup was loaded. The unreadable file was set aside: {path} ({e})",
    ),
    (
        "저장 파일을 읽지 못했고 따로 보관하지도 못해 자동 저장을 멈췄습니다: {path} ({e})",
        "Couldn't read the save file or set it aside, so autosave is stopped: {path} ({e})",
    ),
    // The message box when the window cannot open (main.rs).
    (
        "Symphony Canvas 창을 열지 못했습니다.",
        "Symphony Canvas could not open its window.",
    ),
    (
        "이 PC의 그래픽 드라이버가 앱이 그리는 데 쓰는 OpenGL 2.0 이상을 주지 않습니다. 그래픽 드라이버를 업데이트하거나, 원격 데스크톱·가상 머신이면 3D 가속을 켠 뒤 다시 시작하세요.",
        "This PC's graphics driver does not provide OpenGL 2.0 or later, which the app draws with. Update the graphics driver (in a remote desktop or a virtual machine, turn on 3D acceleration) and start again.",
    ),
    (
        "Arm 프로세서(Snapdragon 등) PC라면 Microsoft Store에서 'OpenCL, OpenGL, and Vulkan Compatibility Pack'(apps.microsoft.com/detail/9nqpsl29bfff)을 설치한 뒤 다시 실행하세요.",
        "On a PC with an Arm processor (such as Snapdragon), install 'OpenCL, OpenGL, and Vulkan Compatibility Pack' from the Microsoft Store (apps.microsoft.com/detail/9nqpsl29bfff), then start the app again.",
    ),
    ("자세한 내용: {e}", "Details: {e}"),
    ("기록: {path}", "Log: {path}"),
    ("기능", "Tools"),
    ("닫기", "Close"),
    ("도구 목록 새로고침", "Refresh tools"),
    ("도구 실행", "Run tool"),
    ("도구", "Tool"),
    ("명령", "Command"),
    ("모델:", "Model:"),
    ("모든 출력을 지웠습니다.", "Cleared all outputs."),
    ("바둑판 정렬", "Tile"),
    ("복제", "Clone"),
    (
        "빈 곳 드래그: 캔버스 이동 · 설정에서 AI·MCP 연결",
        "Drag background: pan canvas · AI/MCP in Settings",
    ),
    ("빈 곳 드래그: 캔버스 이동", "Drag background: pan canvas"),
    ("삭제", "Delete"),
    ("상태:", "Status:"),
    (
        "새 노드를 추가했습니다. 타이틀바로 이동하세요.",
        "Node added. Drag it by the title bar.",
    ),
    ("생성 중…", "Generating…"),
    (
        "서버 명령어·인자만 저장됩니다. 도구 결과는 노드의 컨텍스트로 첨부됩니다.",
        "Only server commands/args are stored. Tool results attach as context.",
    ),
    ("서버 추가:", "Add server:"),
    ("서버", "Server"),
    (
        "서버를 추가했습니다. 연결을 눌러보세요.",
        "Server added. Press Connect.",
    ),
    ("설정", "Settings"),
    (
        "세션 키 입력 — 메모리에만 보관",
        "Session key — memory only",
    ),
    ("실행 모드:", "Run mode:"),
    (
        "실행되면 여기에 실시간으로 모입니다",
        "Outputs gather here live",
    ),
    (
        "실행을 누르면 여기 출력이 표시됩니다.",
        "Press Run to show output here.",
    ),
    ("언어 모델", "Language model"),
    ("여기에 프롬프트를 입력하세요…", "Type a prompt here…"),
    ("연결 모드를 취소했습니다.", "Link mode cancelled."),
    (
        "연결 성공: 모델이 응답했습니다.",
        "Connected: the model responded.",
    ),
    ("연결 실패: 시간 초과", "Connection failed: timed out"),
    ("연결 실패: 작업이 중단됨", "Connection failed: job aborted"),
    ("연결 취소", "Cancel link"),
    ("연결 테스트 중…", "Testing…"),
    ("연결 테스트", "Test connection"),
    ("연결", "Connect"),
    (
        "연결된 MCP 서버가 없습니다. 설정 → MCP 연결에서 서버를 연결하세요.",
        "No MCP server connected. Connect one under Settings → MCP.",
    ),
    (
        "연결된 서버의 도구가 여기에 표시됩니다.",
        "Connected tools appear here.",
    ),
    ("연결을 끊었습니다.", "Unlinked."),
    (
        "연결할 노드의 타이틀바를 클릭하세요 (다시 누르면 취소).",
        "Click a node's title bar to link (click again to cancel).",
    ),
    (
        "우선순위: 세션 키 > 저장된 키 > {env} 환경 변수.",
        "Priority: session key > saved key > {env} env var.",
    ),
    ("최신 모델", "Latest models"),
    (
        "Claude는 온도(temperature)를 받지 않습니다. 노드의 온도 설정은 무시됩니다.",
        "Claude takes no temperature; the nodes' temperature setting is ignored.",
    ),
    (
        "DeepSeek 추론(생각) 켜기",
        "Turn on DeepSeek reasoning (thinking)",
    ),
    // Settings › Model › speech (speech_ui.rs).
    (
        "음성 → 텍스트 (녹음 받아 적기)",
        "Speech to text (transcribing recordings)",
    ),
    ("준비됨", "ready"),
    ("키 없음", "no key"),
    (" · 한국어 미지원", " · no Korean"),
    (
        "엔진별 설정·키 (Gnani.ai 음성 포함)",
        "Engine settings and keys (Gnani.ai speech too)",
    ),
    ("기본 엔진:", "Default engine:"),
    ("말하는 언어:", "Spoken language:"),
    (
        "ISO 639-1 (ko·en·ja…). OpenAI·Gemini·ElevenLabs·RTZR whisper에 보냅니다. CLOVA와 Gnani는 아래 각자의 언어를 씁니다",
        "ISO 639-1 (ko, en, ja …). Sent to OpenAI, Gemini, ElevenLabs and RTZR whisper. CLOVA and Gnani use their own language below",
    ),
    ("화자 구분", "Tell speakers apart"),
    (
        "녹취록을 '화자 1: …' 줄로 나눕니다 (OpenAI는 화자를 나누지 않습니다)",
        "Splits the transcript into '화자 1: …' (speaker) lines (OpenAI does not tell speakers apart)",
    ),
    (
        "녹음은 고른 회사의 서버로 올라갑니다. 다른 사람이 만든 캔버스는 올리기 전에 묻습니다.",
        "Recordings are uploaded to the chosen company's servers. A canvas someone else made asks before uploading.",
    ),
    (
        "다른 사람의 목소리가 담긴 녹음은 동의를 받은 것만 올리세요. 동의 없는 녹음은 여러 나라에서 불법입니다.",
        "Upload recordings of other people only with their consent. Recording without it is against the law in many countries.",
    ),
    (
        "프롬프트와 입력 글의 앞 500자가 그림을 만드는 외부 서비스 Pollinations.ai로 나갑니다. 개인정보나 비밀은 넣지 마세요.",
        "The first 500 characters of the prompt and its inputs go to Pollinations.ai, the outside service that makes the picture. Leave out personal or secret information.",
    ),
    (
        "RTZR (리턴제로) — 한국어 특화",
        "RTZR (ReturnZero) — Korean first",
    ),
    ("분야:", "Domain:"),
    (
        "시간당 약 1,000원(처음 600분 무료) · 4시간·2GB까지 · 키는 이 PC에 암호화해 보관하고 내보내기·공유에서 뺍니다.",
        "About KRW 1,000 an hour (first 600 minutes free) · up to 4 h and 2 GB · the credentials are kept encrypted on this PC and left out of exports and sharing.",
    ),
    (
        "Naver CLOVA Speech (장문 인식)",
        "Naver CLOVA Speech (long-form recognition)",
    ),
    ("언어:", "Language:"),
    (
        "콘솔 빌더 › 설정 › 연동 정보의 값입니다. 한국 리전 전용 · 2GB·6시간까지 · 단가는 문서에 없어 비용을 계산하지 않습니다.",
        "The values from the console's Builder › Settings › Integration. Korea region only · up to 2 GB and 6 h · the price is not published, so no cost is computed.",
    ),
    (
        "언어 모델 설정의 OpenAI 키를 씁니다 · 분당 $0.0045 · 25MB까지(긴 WAV는 나눠 보냄) · 화자를 나누지 않습니다.",
        "Uses the OpenAI key from the language model settings · $0.0045 a minute · up to 25 MB (long WAVs are sent in pieces) · no speaker labels.",
    ),
    (
        "무료 · 45초에 한 장 · 768픽셀까지",
        "Free · one picture every 45 seconds · up to 768 pixels",
    ),
    (
        "프롬프트, 입력 글, 함께 보내는 그림이 {engine}로 나갑니다. 한 장에 약 {usd}입니다.",
        "The prompt, its inputs and the pictures sent along go to {engine}. About {usd} a picture.",
    ),
    (
        "글이 Google Gemini로 나갑니다. 소리 10분에 약 {usd}입니다. 듣는 사람에게 AI 목소리라고 알려 주세요.",
        "The text goes to Google Gemini. About {usd} for 10 minutes of sound. Tell listeners that the voice is AI.",
    ),
    (
        "언어 모델 설정의 Gemini 키를 씁니다 · 1분에 약 $0.0032 · 15분이 넘거나 길이를 모르는 녹음의 화자 구분은 언어 모델이 합니다 · 20MB가 넘으면 Files API로 올린 뒤 지웁니다.",
        "Uses the Gemini key from the language model settings · about $0.0032 a minute · speakers in recordings over 15 minutes or of unknown length are told apart by the language model · over 20 MB the file goes through the Files API and is deleted after.",
    ),
    (
        "그림·음성 모델 (언어 모델 설정의 키 사용)",
        "Picture and voice models (with the language model settings' keys)",
    ),
    ("그림 엔진:", "Picture engine:"),
    ("비율:", "Shape:"),
    ("품질:", "Quality:"),
    ("투명 배경", "Transparent background"),
    (
        "연결된 노드의 그림도 보내기",
        "Also send linked nodes' pictures",
    ),
    (
        "이 카드의 그림을 프롬프트대로 고치기",
        "Change this card's picture as the prompt says",
    ),
    ("둘째 목소리:", "Second voice:"),
    (
        "둘째 목소리를 고르면 두 사람의 대화로 읽습니다. 글을 '이름: 말' 줄로 쓰세요.",
        "With a second voice the text is read as a talk of two people. Write it as 'name: words' lines.",
    ),
    ("말투 (예: 차분하게):", "Tone (e.g. calm):"),
    // ElevenLabs (settings and an audio node).
    (
        "글과 녹음이 ElevenLabs로 나갑니다 · 읽기 1,000자에 약 {read}, 받아 적기 1시간에 약 {hear} · 키는 이 PC에 암호화해 보관하고 내보내기·공유에서 뺍니다.",
        "Text and recordings go to ElevenLabs · about {read} for 1,000 characters read, about {hear} for an hour transcribed · the key is kept encrypted on this PC and left out of exports and sharing.",
    ),
    ("목소리 불러오기", "Load voices"),
    ("목소리 {n}개를 불러왔습니다.", "Voices loaded: {n}."),
    ("목소리 ID:", "Voice ID:"),
    (
        "목소리 설정 직접 조절 (끄면 ElevenLabs에 저장된 값)",
        "Adjust the voice here (off: as saved at ElevenLabs)",
    ),
    ("안정감:", "Stability:"),
    (
        "생성형 AI로 글, 그림, 목소리를 만드는 앱입니다. AI의 답은 틀릴 수 있으니 중요한 내용은 확인하세요.",
        "This app makes text, pictures and voices with generative AI. AI answers can be wrong: check what matters.",
    ),
    (
        "Brave 약관은 검색 결과를 저장하거나 AI 모델을 학습시키는 데 쓰는 것을 금지합니다. '{mode}' 노드의 결과는 캔버스에 저장되니, 남겨 둘 결과에는 다른 검색을 쓰세요.",
        "Brave's terms do not allow storing its results or using them to train AI models. What a '{mode}' node finds is saved with the canvas, so use another search for results you keep.",
    ),
    (
        "Serper는 Google과 관계없는 회사이며 Google 검색 결과를 모아 보내 줍니다. 찾은 글과 그림의 권리는 그 사이트에 있습니다.",
        "Serper is not affiliated with Google; it collects Google's search results and sends them. The rights in what is found belong to those sites.",
    ),
    (
        "ElevenLabs 무료 요금제로 만든 목소리는 상업적으로 쓸 수 없습니다.",
        "Voices made on ElevenLabs' free plan may not be used commercially.",
    ),
    (
        "글이 ElevenLabs로 나갑니다. 1,000자에 약 {usd}입니다. 듣는 사람에게 AI 목소리라고 알려 주세요.",
        "The text goes to ElevenLabs. About {usd} for 1,000 characters. Tell listeners that the voice is AI.",
    ),
    (
        "글에 [whispers], [laughs] 같은 태그를 넣으면 그대로 연기합니다.",
        "Tags in the text such as [whispers] or [laughs] are acted out.",
    ),
    (
        "{where}의 ElevenLabs에 API 키를 넣으면 계정의 목소리를 고를 수 있습니다.",
        "Enter an API key under ElevenLabs in {where} to pick from your account's voices.",
    ),
    ("미리 듣기", "Listen"),
    (
        "Gnani.ai 음성 (읽기·받아 적기)",
        "Gnani.ai speech (reading out and transcribing)",
    ),
    (
        "Gnani.ai는 한국어를 지원하지 않습니다 (인도 언어와 en-IN만). 한국어 녹음은 RTZR·CLOVA·OpenAI·Gemini를 쓰세요.",
        "Gnani.ai does not support Korean (Indian languages and en-IN only). For Korean recordings use RTZR, CLOVA, OpenAI or Gemini.",
    ),
    (
        "Gnani 키는 위 '언어 모델'의 API 키 칸을 씁니다.",
        "The Gnani key is the API key box of 'Language model' above.",
    ),
    ("Gnani API 키:", "Gnani API key:"),
    (
        "· Gnani 키: 있음 (언어 모델과 같은 키)",
        "· Gnani key: set (same key as the language model)",
    ),
    ("· Gnani 키: 없음", "· Gnani key: none"),
    ("읽기 모델:", "Voice model:"),
    ("목소리:", "Voice:"),
    ("읽기 언어:", "Reading language:"),
    ("속도:", "Speed:"),
    ("받아 적기 모델:", "Transcript model:"),
    ("받아 적기 언어:", "Transcript language:"),
    ("형식:", "Format:"),
    (
        "화자 수 (화자 구분 시):",
        "Speakers (when telling them apart):",
    ),
    (
        "키 하나로 언어 모델·읽기·받아 적기를 함께 씁니다. 요청은 1초에 1건, 동시에 1건만 보냅니다 · 무료 요금제는 하루 10만 토큰 · 읽기 1만 자당 ₹18 · 받아 적기 시간당 ₹20 (원화·달러 비용에는 들어가지 않습니다).",
        "One key serves the language model, reading out and transcripts. Requests go one a second, one at a time · the Free plan has 100K tokens a day · reading INR 18 per 10,000 characters · transcripts INR 20 an hour (not part of the USD cost shown).",
    ),
    ("추론 강도:", "Reasoning level:"),
    ("복사했습니다: {text}", "Copied: {text}"),
    ("맵 크기 제한 없음", "Unlimited map size"),
    ("알 수 없는 모드", "Unknown mode"),
    ("토큰", "Tokens"),
    ("JSON 추출", "Extract JSON"),
    ("데이터 분석", "Data analysis"),
    ("데이터 분석 + 답변", "Data analysis + answer"),
    (
        "분석 옵션 (선택 — 묶기: 열 · 열: 열1, 열2):",
        "Options (optional — group: column · columns: col1, col2):",
    ),
    (
        "질문 (계산한 통계로 답합니다 · 묶기: 열):",
        "Question (answered from the computed statistics · group: column):",
    ),
    (
        "예: 묶기: 지역\n열: 매출, 수량",
        "e.g. group: region\ncolumns: sales, units",
    ),
    (
        "예: 지역별 매출에서 눈에 띄는 점은?\n묶기: 지역",
        "e.g. What stands out in sales by region?\ngroup: region",
    ),
    ("분석할 파일 없음", "No files to analyze"),
    (
        "CSV·TSV·xlsx·JSON 파일을 골라 분석합니다. 파일을 카드에 끌어다 놓아도 됩니다",
        "Pick CSV, TSV, xlsx or JSON files to analyze. You can also drop files on the card",
    ),
    (
        "데이터 분석 노드를 만들었습니다. 실행하면 파일의 통계를 계산합니다.",
        "Made a data analysis node. Run it to compute the files' statistics.",
    ),
    (
        "녹음 파일(wav·mp3·m4a 등)을 골라 받아 적습니다. 카드에 끌어다 놓아도 됩니다",
        "Pick recordings (wav, mp3, m4a …) to transcribe. You can also drop them on the card",
    ),
    (
        "음성 → 텍스트 노드를 만들었습니다. 실행하면 녹음을 받아 적습니다.",
        "Made a speech-to-text node. Run it to transcribe the recordings.",
    ),
    (
        "음성 파일입니다 — 음성 → 텍스트 노드에 넣으세요",
        "This is a recording — give it to a speech-to-text node",
    ),
    (
        "음성 → 텍스트 노드는 녹음 파일만 받습니다",
        "A speech-to-text node takes recordings only",
    ),
    ("템플릿", "Template"),
    ("합치기", "Merge"),
    ("정규식", "Regex"),
    ("대기", "Wait"),
    (
        "추출할 필드 (한 줄에 하나 — 이름: 설명):",
        "Fields to extract (one per line — name: description):",
    ),
    (
        "템플릿 ({{1}}·{{제목}}·{{input}}·{{제목.필드}}):",
        "Template ({{1}}·{{title}}·{{input}}·{{title.field}}):",
    ),
    (
        "머리말 (선택 — 비우면 입력만 이어 붙임):",
        "Heading (optional — empty joins the inputs only):",
    ),
    (
        "정규식 (둘째 줄에 => 바꿀 글):",
        "Regex (line 2: => replacement):",
    ),
    (
        "대기 (90 · 5m · 2h · 14:30):",
        "Wait (90 · 5m · 2h · 14:30):",
    ),
    (
        "파이썬 코드… 앞 노드 출력은 INPUT(합친 글)·INPUTS(목록)",
        "Python code… upstream outputs are INPUT (joined) and INPUTS (list)",
    ),
    (
        "예: 회사명: 계약 상대 회사\n금액 (number): 계약 총액",
        "e.g. company: the other party\namount (number): contract total",
    ),
    (
        "예: {{요약}}을 바탕으로 {{1.회사명}}에 보낼 메일",
        "e.g. An email to {{1.company}} based on {{summary}}",
    ),
    ("예: 세 가지 초안", "e.g. Three drafts"),
    ("예: [\\w.]+@[\\w.]+", "e.g. [\\w.]+@[\\w.]+"),
    ("예: 5m", "e.g. 5m"),
    ("노드 '{title}' 실행 중…", "Running node '{title}'…"),
    (
        " (가격 미상 모델 제외)",
        " (models without a known price left out)",
    ),
    (
        "입력 {input} (캐시 읽기 {read} · 캐시 쓰기 {write}) · 출력 {output} (추론 {reasoning})\n비용은 {date} 기준 공개 단가로 낸 추정치입니다. 가격을 모르는 모델은 —로 표시합니다.",
        "Input {input} (cache read {read} · cache write {write}) · output {output} (reasoning {reasoning})\nCost is an estimate from public prices as of {date}. Models without a known price show —.",
    ),
    ("모든 앞 노드", "All upstream nodes"),
    ("바로 앞 노드만", "Directly linked only"),
    (
        "이 노드가 받을 앞 노드 출력: 모든 앞 노드는 긴 체인의 첫 글까지 따라옵니다",
        "Which upstream outputs this node gets: all upstream carries a long chain's first text along",
    ),
    (
        "노드 '{title}': 이 버전이 모르는 모드({mode})라 실행할 수 없습니다.",
        "Node '{title}': this version does not know the mode ({mode}), so it cannot run.",
    ),
    (
        "켜면 카드를 캔버스 어디에나 둘 수 있습니다. 끄면 아래 크기의 맵 안에 가둡니다.",
        "On: cards can go anywhere on the canvas. Off: they stay inside a map of the size below.",
    ),
    ("모델 기본값", "Model default"),
    ("낮음", "Low"),
    ("중간", "Medium"),
    ("높음", "High"),
    (
        "Gemini 3 이상은 추론을 끌 수 없고, 추론도 최대 토큰을 씁니다. 온도(temperature)는 보내지 않습니다.",
        "Gemini 3 and later cannot turn reasoning off, and reasoning uses the max tokens too. No temperature is sent.",
    ),
    (
        "요청마다 store:false를 보내 Google 쪽 요청 기록 저장을 끕니다.",
        "Every request sends store:false so Google does not log it.",
    ),
    (
        "추론은 출력 한도를 먼저 씁니다. 켜면 최대 토큰을 넉넉히 주세요.",
        "Reasoning uses the output limit first. With it on, give a generous max tokens.",
    ),
    (
        "키는 제공자마다 따로 보관되며, 다른 제공자로 보내지지 않습니다.",
        "Keys are kept per provider and never sent to another provider.",
    ),
    (
        "저장된 키는 설정 파일에 평문으로 보관됩니다.",
        "Saved keys are stored in plain text in the settings file.",
    ),
    (
        "이 서버의 도구 목록이 없습니다. 설정에서 새로고침하세요.",
        "No tools for this server. Refresh in Settings.",
    ),
    ("이름", "Name"),
    ("이름과 명령어를 입력하세요.", "Enter a name and a command."),
    (
        "이미 실행 중인 작업이 있습니다.",
        "A job is already running.",
    ),
    ("이전 작업을 불러왔습니다.", "Restored previous work."),
    ("맑은고딕", "Malgun Gothic"),
    ("아이디어 1", "Idea 1"),
    ("아이디어 2", "Idea 2"),
    ("끄기 예시", "OFF example"),
    (
        "신상품 네이밍 아이디어 5개를 짧게 제안해줘.",
        "Suggest 5 short name ideas for a new product.",
    ),
    (
        "출근길 10분 운동 루틴을 요일별로 짜줘.",
        "Plan a 10-minute commute workout routine for each weekday.",
    ),
    (
        "이 노드는 OFF라서 전체 실행에서 제외됩니다.",
        "This node is OFF, so Run all skips it.",
    ),
    ("인자 (JSON 객체):", "Args (JSON object):"),
    ("인자", "Args"),
    ("입력 ←", "Input ←"),
    ("작업을 취소했습니다.", "Job cancelled."),
    ("작업 중…", "Working…"),
    ("전체 결과 보기", "Show results"),
    ("전체 결과", "All results"),
    ("전체 결과를 복사했습니다.", "Copied all results."),
    ("전체 복사", "Copy all"),
    (
        "전체 실행 완료. 오른쪽 '결과'에서 모아보세요.",
        "Batch complete. See them together under Results on the right.",
    ),
    ("제공자", "Provider"),
    ("제목", "Title"),
    ("초", "s"),
    ("추가", "Add"),
    ("출력 복사", "Copy"),
    ("출력 지우기", "Clear outputs"),
    ("출력을 클립보드에 복사했습니다.", "Copied to clipboard."),
    ("취소", "Cancel"),
    ("새창으로 열기", "Open in new window"),
    ("전체 결과 — 전문", "Full results — full text"),
    ("라이브 결과", "Live results"),
    ("라이브 결과창 열기", "Open live results"),
    // Memory reads that find nothing; answers lost to thinking
    ("(기억 없음: {spec})", "(no memory: {spec})"),
    (
        "기억이 없으면 빈 채로 계속",
        "Go on when there is no memory",
    ),
    (
        "첫 실행처럼 아직 기억이 없을 때 실패하지 않고 '(기억 없음)'을 다음 노드에 넘깁니다. 이번 실행에서 같은 이름을 쓰는 노드가 있으면 그 노드가 끝날 때까지 기다립니다",
        "When there is no memory yet (a first run), passes '(no memory)' on instead of failing. A node writing the same name in this run is waited for first",
    ),
    (
        " (출력 {n}토큰을 쓰고도 답이 없었습니다)",
        " ({n} output tokens used without an answer)",
    ),
    // Live results AI, second round (liveai.rs, liveground.rs)
    ("AI 사실 확인", "AI fact check"),
    ("AI 교차 확인", "AI cross-check"),
    ("AI 오류 진단", "AI error diagnosis"),
    ("AI 변화 요약", "AI changes summary"),
    (
        "주장을 하나씩 따로 검색해 맞음·다름·확인 불가를 표로 (호출이 더 많음)",
        "Looks each claim up on its own: confirmed, contradicted or unverified, as a table (more calls)",
    ),
    (
        "두 번째 AI도 답하게 해 같은 점·다른 점을 가립니다 (비용 약 3배)",
        "A second AI answers too, then where they agree and differ (about 3× the cost)",
    ),
    (
        "실패·건너뜀의 원인과 고치는 방법 (앱이 찾은 사실 + AI 설명)",
        "Why it failed or was skipped and how to fix it (the app's findings + an AI explanation)",
    ),
    (
        "지난 실행과 달라진 줄만 모아 무엇이 왜 바뀌었는지",
        "Only the lines that changed since the last run: what changed and why it matters",
    ),
    ("확인할 주장을 고르는 중…", "Picking the claims to check…"),
    ("내 문서에서 찾는 중…", "Searching your documents…"),
    ("두 AI가 각각 답하는 중…", "Both AIs are answering…"),
    ("두 답을 견주는 중…", "Comparing the two answers…"),
    (
        "교차 확인할 두 번째 AI가 없습니다",
        "There is no second AI for the cross-check",
    ),
    (
        "사실 확인을 못 했습니다: 견줄 근거가 하나도 없습니다 ({why}). 결과는 자기 자신의 근거가 될 수 없습니다.",
        "No fact check: there is no source to check against ({why}). A result is no source for itself.",
    ),
    ("웹 근거가 꺼져 있습니다", "Web sources are off"),
    (
        "DuckDuckGo가 잠시 검색을 막았습니다(짧은 시간에 검색이 많음). 몇 분 뒤 다시 하거나 설정 > 웹·파일에서 키가 있는 검색 API를 고르세요",
        "DuckDuckGo is blocking searches for a while (too many in a short time). Try again in a few minutes, or pick a search API with a key in Settings > Web and files",
    ),
    (
        "두 AI 중 하나가 답하지 못했습니다",
        "One of the two AIs did not answer",
    ),
    ("이번 실행 결과 ({n}개)", "This run's results ({n})"),
    (
        "네트워크 문제입니다: 인터넷 연결, 프록시·방화벽, 설정의 엔드포인트 주소를 확인하세요.",
        "A network problem: check the internet connection, the proxy or firewall, and the endpoint address in the settings.",
    ),
    (
        "보안 연결(TLS·인증서) 문제입니다: PC의 날짜·시간, 회사 프록시의 인증서, 엔드포인트 주소(https)를 확인하세요.",
        "A secure connection (TLS, certificate) problem: check the PC's date and time, a company proxy's certificate, and the endpoint address (https).",
    ),
    (
        "공급자 쪽 오류(5xx·과부하)입니다: 이 PC의 설정 문제가 아닙니다. 잠시 뒤 다시 실행하거나 대체 모델을 지정하세요.",
        "An error on the provider's side (5xx, overloaded), not this PC's settings. Run again later or set a fallback model.",
    ),
    (
        "요청이 모델의 컨텍스트 길이를 넘었습니다: 앞 노드 결과·첨부·지식 묶음을 줄이거나, 더 긴 컨텍스트의 모델을 고르세요.",
        "The request is longer than the model's context: send less from earlier nodes, attachments or the knowledge base, or pick a model with a longer context.",
    ),
    ("AI 이어 묻기", "AI follow-up"),
    (
        "앞 답에 이어 질문하고, 결과와 근거로 답을 받습니다",
        "Ask on from an earlier answer, answered from the result and sources",
    ),
    ("이어 묻기", "Ask on"),
    (
        "이 답에 이어 질문합니다. 같은 결과와 근거로 답합니다.",
        "Ask a question on from this answer. It is answered from the same result and sources.",
    ),
    ("이 답에 이어 물을 것", "What to ask on from this answer"),
    ("보내기", "Send"),
    ("고정", "Pin"),
    ("고정 풀기", "Unpin"),
    (
        "고정한 답은 최근 {n}개 한도에서 빠지지 않고, 전체 실행을 새로 하거나 앱을 다시 켜도 남습니다.",
        "A pinned answer is kept past the limit of the latest {n}. It also stays when you run everything anew or restart the app.",
    ),
    (
        "인용 확인: 없는 출처 번호 {nums} — 그 부분은 근거가 없습니다",
        "Citation check: no source has the number {nums}; that part has no basis",
    ),
    (
        "인용 확인: 답이 쓰지 않은 출처 {nums}",
        "Citation check: sources the answer does not use {nums}",
    ),
    ("이전 답과 비교", "Compare with the answer before"),
    ("이전 답과 같습니다.", "The same as the answer before."),
    (
        "가격 모르는 모델 포함",
        "includes models with no known price",
    ),
    ("멈춘 요청은 추정치", "stopped requests are estimated"),
    (
        "이번 세션 AI 분석: 요청 {n}개 · 토큰 {tokens} · {usd}",
        "AI analysis this session: {n} requests · {tokens} tokens · {usd}",
    ),
    ("내 디자인", "My designs"),
    ("바꾸기 전 디자인으로 되돌리기", "Back to the design before"),
    (
        "방금 고르기 전에 쓰던 디자인으로 돌아갑니다.",
        "Goes back to the design in use before the last pick.",
    ),
    ("디자인 이름", "Design name"),
    ("이 디자인 저장", "Save this design"),
    (
        "지금 디자인을 이 이름으로 둡니다. 같은 이름이면 바꿉니다.",
        "Keeps the design in use under this name. The same name replaces it.",
    ),
    ("내 디자인에서 빼기", "Remove from my designs"),
    (
        "이 이름의 디자인을 목록에서 뺍니다. 지금 보고서의 모양은 그대로입니다.",
        "Takes this named design off the list. The report keeps its look.",
    ),
    (
        "같은 이름의 파일이 있어 새 이름으로 저장합니다: {name}",
        "A file of that name is there, so it is saved under a new name: {name}",
    ),
    (
        "앞의 저장이 끝나면 다시 저장할 수 있습니다.",
        "You can save again once the save before ends.",
    ),
    (
        "(앞부분만 들어갔습니다. 전체 답은 클립보드에 있으니 여기에 붙여 넣으세요.)",
        "(Only the start fits here. The whole answer is on the clipboard: paste it here.)",
    ),
    (
        "메일 앱을 열었습니다. 답이 길어 앞부분만 들어갔고, 전체는 클립보드에 복사했습니다.",
        "Opened the mail app. The answer is long, so only its start went in; the whole of it is on the clipboard.",
    ),
    (
        "AI 요약을 시작하지 않았습니다: {why}",
        "The AI summary did not start: {why}",
    ),
    (
        "두 AI 중 하나가 답하지 못했습니다: {why}",
        "One of the two AIs did not answer: {why}",
    ),
    (
        "AI 분석이 쓴 비용이 실행 예산에 닿아 멈췄습니다",
        "The AI analysis stopped: what it used reached the run budget",
    ),
    (
        "'{model}'의 가격을 몰라 실행 예산을 확인할 수 없습니다. 한 번 더 누르면 예산 확인 없이 시작합니다.",
        "The price of '{model}' is unknown, so the run budget cannot be checked. Press again to start without the check.",
    ),
    ("내 문서 (지식 묶음)", "Your documents (knowledge base)"),
    (
        "공급자 자체 검색 (Claude·Gemini)",
        "Provider's own search (Claude, Gemini)",
    ),
    (
        "앱 대신 Claude 웹 검색·Gemini Google 검색이 근거를 찾고 인용합니다. 다른 공급자는 앱 검색을 씁니다. 검색 요금은 공급자가 따로 받습니다.",
        "Claude web search or Gemini Google Search finds and cites the sources instead of the app. Other providers use the app's search. The provider bills its searches apart.",
    ),
    ("실행이 끝나면 AI 요약 자동", "AI summary after each run"),
    (
        "전체·선택 실행이 끝날 때마다 전체 결과를 AI로 요약합니다 (비용이 듭니다).",
        "Summarizes all results with AI whenever a run of all or selected nodes ends (it costs).",
    ),
    ("고른 부분 ({n}자)", "Selected part ({n} characters)"),
    ("고른 부분 {kind}", "{kind} of the selection"),
    ("고른 부분", "selection"),
    ("고른 부분이 없습니다.", "Nothing is selected."),
    (
        "지난 실행과 달라진 결과가 없습니다.",
        "No result changed since the last run.",
    ),
    ("규칙 (모델 없음)", "rules (no model)"),
    (
        "같은 요청의 답이 있어 다시 보여 줍니다. 새로 받으려면 '다시 만들기'를 누르세요.",
        "The same request has an answer: shown again. Press 'Again' for a new one.",
    ),
    (
        "예상 비용 ${cost}이(가) 실행 예산 ${budget}을(를) 넘어 시작하지 않았습니다.",
        "Not started: the estimated ${cost} is over the run budget of ${budget}.",
    ),
    (
        "교차 확인할 두 번째 AI가 없습니다. 설정 > AI에서 다른 공급자의 키를 넣으세요.",
        "There is no second AI for the cross-check. Enter another provider's key in Settings > AI.",
    ),
    ("문서를 저장했습니다: {path}", "Saved the document: {path}"),
    ("AI 요약을 시작했습니다.", "AI summary started."),
    (
        "AI 결과를 노드로 추가했습니다.",
        "Added the AI result as a node.",
    ),
    ("문서를 만드는 중…", "Making the document…"),
    ("공급자 자체 검색", "provider's own search"),
    ("오래됨", "old"),
    (
        "Markdown·Word·PowerPoint·한글(.hwpx)·PDF·웹 페이지·텍스트",
        "Markdown, Word, PowerPoint, Hanword (.hwpx), PDF, web page or text",
    ),
    ("노드로", "As node"),
    (
        "이 답을 캔버스에 노드로 추가합니다. 웹 글이 들어간 답은 외부 글 표시가 붙어, 뒤의 부작용 노드가 승인을 기다립니다.",
        "Adds this answer to the canvas as a node. An answer with web text carries the outside-text mark, so side-effect nodes after it wait for approval.",
    ),
    ("다시 만들기", "Again"),
    ("같은 요청을 새로 보냅니다.", "Sends the same request anew."),
    ("AI 분석 설정", "AI analysis settings"),
    (
        "쓰지 않을 사이트 (쉼표·줄로 나눔, 하위 도메인 포함):",
        "Sites never used (comma or line separated, subdomains included):",
    ),
    (
        "한 사이트에서는 최대 {n}쪽만 씁니다. 검색·페이지는 6시간 동안 다시 씁니다.",
        "At most {n} pages a site. Searches and pages are reused for 6 hours.",
    ),
    (
        "기억: {key} (외부 글 포함)",
        "Memory: {key} (holds outside text)",
    ),
    ("기억: {key}", "Memory: {key}"),
    (
        "노드 '{title}': 모드 {mode}, 모델 {model}, 최대 토큰 {max}",
        "Node '{title}': mode {mode}, model {model}, max tokens {max}",
    ),
    (
        "지정 안 함 (Claude 기본 16000)",
        "not set (Claude default 16000)",
    ),
    (
        "건너뛴 까닭이 된 앞 노드를 찾지 못했습니다(이미 다시 실행됐을 수 있습니다).",
        "No failed node above was found (it may have run again since).",
    ),
    (
        "이번 실행의 비용·토큰 상한에 닿아 건너뛰었습니다. 설정 > 실행의 상한을 올리거나 비우고 이 노드부터 다시 실행하세요.",
        "Skipped because this run reached its spending or token limit. Raise or clear the limit in Settings > Run and run again from this node.",
    ),
    (
        "앞 노드 '{title}'을(를) 사람이 거절하거나 취소해서 이 노드를 건너뛰었습니다: {why}",
        "A person rejected or cancelled the earlier node '{title}', so this node was skipped: {why}",
    ),
    (
        "앞 노드 '{title}'이(가) 실패해서 이 노드를 건너뛰었습니다: {error}",
        "Skipped because node '{title}' above failed: {error}",
    ),
    (
        "이 캔버스에는 기억 '{key}'를 쓰는 노드가 없습니다. 기억 쓰기 노드를 만들거나 이름을 맞추세요.",
        "No node on this canvas writes memory '{key}'. Add a memory write node or match the name.",
    ),
    (
        "기억 '{key}'는 '{title}'이(가) 씁니다. 그 노드가 끝나기 전에 읽었거나 그 노드가 실패·건너뜀이었습니다. 이제 실행은 쓰기를 기다립니다.",
        "Memory '{key}' is written by '{title}'. It was read before that node finished, or that node failed or was skipped. Runs now wait for the write.",
    ),
    (
        "기억 '{key}'를 쓰는 '{title}'은(는) 이 노드 뒤에 있어서, 이 노드는 지난 실행의 기억을 읽습니다. 첫 실행에는 아직 없습니다.",
        "'{title}', which writes memory '{key}', comes after this node: this node reads the last run's memory, which a first run does not have yet.",
    ),
    (
        "고치기: 노드의 '기억이 없으면 빈 채로 계속'을 켜면 첫 실행에도 멈추지 않습니다.",
        "Fix: turn on the node's 'Go on when there is no memory' so a first run does not stop.",
    ),
    (
        "출력 한도에 닿아 답이 비었습니다: 생각(추론)에 한도를 다 썼습니다. 최대 토큰을 늘리거나(예: 32000) 노력(effort)을 낮추세요. 앱은 이미 한 번 낮은 노력으로 다시 물었습니다.",
        "The output limit ran out with no answer: thinking used it all. Raise max tokens (e.g. 32000) or lower the effort. The app already asked once more with low effort.",
    ),
    (
        "최대 토큰이 이 모델이 낼 수 있는 양보다 큽니다. 노드의 최대 토큰을 오류에 적힌 최댓값 이하로 낮추거나 비우세요.",
        "Max tokens is more than this model can write. Lower the node's max tokens to the maximum the error names, or leave it empty.",
    ),
    (
        "이번 실패에 쓴 토큰: 입력 {input}, 출력 {output}",
        "Tokens this failure used: input {input}, output {output}",
    ),
    (
        "키 문제입니다: 설정 > AI에서 이 공급자의 키를 넣거나 확인하세요.",
        "A key problem: enter or check this provider's key in Settings > AI.",
    ),
    (
        "요청 한도(429)입니다: 잠시 뒤 다시 실행하거나 설정의 동시 실행 수를 줄이세요.",
        "Rate limited (429): run again in a while or lower the parallel runs in the settings.",
    ),
    (
        "설정 > 실행에서 파일 노드가 쓸 폴더를 고르세요.",
        "Pick the folder file nodes use in Settings > Run.",
    ),
    (
        "시간 초과입니다: 노드의 제한 시간이나 설정의 요청 시간을 늘리세요.",
        "Timed out: raise the node's time limit or the request time in the settings.",
    ),
    // Live results AI (liveai.rs)
    ("AI 요약", "AI summary"),
    ("AI 인사이트", "AI insights"),
    ("AI 첨언", "AI remarks"),
    ("AI 보고서", "AI report"),
    (
        "결론과 핵심 요점, 웹 근거로 사실 확인",
        "Conclusion and key points, fact-checked against web sources",
    ),
    (
        "숨은 패턴·위험·기회를 근거·확신도와 함께",
        "Hidden patterns, risks and opportunities, with basis and confidence",
    ),
    (
        "전문가 관점의 덧붙임·빠진 관점·다음 단계",
        "An expert's remarks, missing viewpoints and next steps",
    ),
    (
        "요약·주요 결과·수치 표·위험·권고·출처를 갖춘 공유용 보고서",
        "A report to share: summary, findings, figures, risks, recommendations, sources",
    ),
    ("시작하는 중…", "Starting…"),
    ("검색어를 만드는 중…", "Writing search queries…"),
    ("웹에서 근거를 찾는 중…", "Searching the web for sources…"),
    ("근거 페이지를 읽는 중…", "Reading the source pages…"),
    ("답을 쓰는 중…", "Writing the answer…"),
    (
        "다른 AI 분석이 진행 중입니다.",
        "Another AI analysis is running.",
    ),
    ("웹 근거", "Web sources"),
    (
        "설정 > 웹·파일의 검색 API로 근거를 찾아 출처 번호를 붙입니다. 끄면 결과만 보고 답합니다.",
        "Finds sources with the search API of Settings > Web and files and cites them by number. Off: answers from the result alone.",
    ),
    ("AI 분석", "AI analysis"),
    ("출처", "Sources"),
    ("Google 검색 제안", "Google Search suggestions"),
    (
        "웹 근거 사용 (인터넷 검색 RAG)",
        "Use web sources (internet search RAG)",
    ),
    ("전체 결과 복사", "Copy all results"),
    (
        "일부만 복사: 끌어서 고른 뒤 Ctrl+C",
        "Copy a part: drag to select, then Ctrl+C",
    ),
    ("AI ▼", "AI ▼"),
    (
        "분석할 결과가 없습니다. 먼저 노드를 실행하세요.",
        "There is no result to analyze. Run a node first.",
    ),
    (
        "AI 키가 없습니다. 설정 > AI에서 키를 입력하세요.",
        "No AI key. Enter one in Settings > AI.",
    ),
    (
        "AI 분석을 시작하지 못했습니다.",
        "Could not start the AI analysis.",
    ),
    ("{kind} 중: {subject}", "{kind}: {subject}…"),
    ("{kind} 완료: {subject}", "{kind} done: {subject}"),
    ("{kind} 실패: {subject}", "{kind} failed: {subject}"),
    ("{kind}을(를) 멈췄습니다.", "Stopped {kind}."),
    (
        "저장할 AI 결과가 지워졌습니다.",
        "The AI result to save was removed.",
    ),
    ("중지", "Stop"),
    ("웹 근거 안 씀", "no web sources"),
    ("웹 근거 {n}개", "{n} web sources"),
    ("웹 검색 실패: {e}", "web search failed: {e}"),
    ("[오류]", "[Error]"),
    (
        "Markdown·Word(.docx)·웹 페이지(.html)·텍스트",
        "Markdown, Word (.docx), web page (.html) or text",
    ),
    ("지우기", "Remove"),
    ("Symphony Canvas AI 결과", "Symphony Canvas AI result"),
    ("취소됨", "Cancelled"),
    ("검색 결과가 없습니다", "No search results"),
    ("작업이 중단되었습니다", "The job stopped"),
    ("보기:", "View:"),
    ("필터:", "Filter:"),
    ("노드별", "Per node"),
    ("합침", "Combined"),
    ("전체", "All"),
    ("실행 중", "Running"),
    ("오류만", "Errors only"),
    ("자동 스크롤", "Auto-scroll"),
    ("자동 줄바꿈", "Word wrap"),
    ("파이썬", "Python"),
    ("파이썬 코드:", "Python code:"),
    (
        "노드 '{title}' 파이썬 실행 중…",
        "Node '{title}' running Python…",
    ),
    ("결과 알람", "Result alarms"),
    (
        "전체·선택 실행이 끝나면 켜진 채널로 결과 요약을 보냅니다.",
        "Sends a result summary to enabled channels when a batch finishes.",
    ),
    ("텔레그램 봇", "Telegram bot"),
    ("봇 토큰", "Bot token"),
    ("챗 ID", "Chat ID"),
    ("디스코드 웹훅", "Discord webhook"),
    ("웹훅 주소", "Webhook URL"),
    ("왓츠앱 Cloud API", "WhatsApp Cloud API"),
    ("발신 번호 ID", "Sender number ID"),
    ("수신 번호", "Recipient number"),
    (
        "알람 키·주소는 설정 파일에 평문으로 보관됩니다.",
        "Alarm keys and URLs are stored in plain text in the config file.",
    ),
    ("테스트 알람", "Test alarm"),
    ("알람 전송 중…", "Sending alarm…"),
    ("알람 전송됨: {sent}", "Alarm sent: {sent}"),
    ("알람 실패: {e}", "Alarm failed: {e}"),
    ("알람 실패: 시간 초과", "Alarm failed: timed out"),
    ("알람 실패: 작업이 중단됨", "Alarm failed: job aborted"),
    (
        "켜진 알람 채널이 없습니다. 채널을 켜고 값을 입력하세요.",
        "No alarm channel is enabled. Enable one and fill in the values.",
    ),
    (
        "Symphony Canvas 테스트 알람입니다.",
        "This is a Symphony Canvas test alarm.",
    ),
    ("이미지 표시 크기", "Image display size"),
    ("출력 이미지 높이", "Output image height"),
    (
        "결과 패널·라이브 창·출력 창의 이미지에 함께 적용됩니다.",
        "Applies to images in the results panel, live window, and output window.",
    ),
    ("글자 크기", "Font size"),
    ("고정폭", "Monospace"),
    ("복사", "Copy"),
    ("파일", "File"),
    ("새로 시작", "New"),
    ("새로 시작할까요?", "Start new?"),
    ("이 파일을 열까요?", "Open this file?"),
    ("실행에 포함", "Include in runs"),
    ("모드", "Mode"),
    ("AI", "AI"),
    ("모델", "Model"),
    (
        "끄면 전체 실행에서 이 노드를 건너뜁니다",
        "When off, full runs skip this node",
    ),
    ("실행 중지", "Stop"),
    ("화면에서 찾기", "Find on canvas"),
    (
        "캔버스를 이 노드로 옮깁니다",
        "Moves the canvas to this node",
    ),
    ("한 번 더 눌러 삭제", "Press again to delete"),
    ("입력", "Inputs"),
    ("연결된 입력이 없습니다", "No inputs connected"),
    ("연결 끊기", "Disconnect"),
    ("입력 범위", "Input scope"),
    ("첨부 파일 {n}개", "{n} attachments"),
    ("역할·스킬", "Role and skills"),
    ("샌드박스", "Sandbox"),
    ("메모·모양", "Notes and style"),
    ("실행 정보", "Run details"),
    ("실행 횟수", "Runs"),
    ("출력", "Output"),
    ("걸린 시간", "Duration"),
    ("토큰", "Tokens"),
    ("비용", "Cost"),
    ("마지막 실행", "Last run"),
    ("▶ 선택 실행", "▶ Run selected"),
    ("AI 일괄", "AI for all"),
    ("바꿀 AI 선택", "Choose AI"),
    ("정렬", "Align"),
    ("온도", "Temperature"),
    ("최대 토큰", "Max tokens"),
    ("추론 깊이", "Reasoning"),
    ("최근 쓴 모델", "Recent models"),
    ("대기 중", "Idle"),
    (
        "날짜를 읽을 수 없어 실행하지 않습니다 (YYYY-MM-DD)",
        "Date not understood, so this will not run (YYYY-MM-DD)",
    ),
    ("열기", "Open"),
    (
        "지금 캔버스가 파일 내용으로 바뀝니다. Ctrl+Z로 되돌릴 수 있습니다.",
        "This canvas will be replaced by the file. Ctrl+Z brings it back.",
    ),
    (
        "지금 캔버스가 파일 내용으로 바뀝니다. 저장하지 않은 내용이 있습니다 (바뀌기 전 캔버스는 설정 폴더에 5개까지 보관됩니다).",
        "This canvas will be replaced by the file, and it has unsaved changes (the last 5 replaced canvases are kept in the settings folder).",
    ),
    ("저장하고 열기", "Save and open"),
    ("저장 없이 열기", "Open without saving"),
    (
        "실행 중인 작업 {n}개가 멈춥니다.",
        "{n} running jobs will stop.",
    ),
    (
        "진행 중인 실행이 멈춥니다.",
        "The run in progress will stop.",
    ),
    ("다른 곳에서 바뀐 파일입니다", "The file changed elsewhere"),
    (
        "이 캔버스를 열거나 저장한 뒤 파일이 바뀌었습니다 (다른 PC, 동기화 폴더). 덮어쓰면 그 변경은 사라집니다.",
        "The file changed after this canvas opened or saved it (another PC, a synced folder). Overwriting it loses that change.",
    ),
    ("덮어쓰기", "Overwrite"),
    (
        "문서 파일이 다른 곳에서 바뀌었습니다. 덮어쓸지 골라 주세요.",
        "The document file changed elsewhere. Choose whether to overwrite it.",
    ),
    (
        "간격이 0이면 실행되지 않습니다",
        "An interval of 0 never runs",
    ),
    (
        "저장하지 않은 내용이 사라집니다.",
        "Unsaved changes will be lost.",
    ),
    ("저장하고 새로 만들기", "Save and start new"),
    ("저장하지 않고 새로 만들기", "Start new without saving"),
    ("새로 시작했습니다.", "Started a new canvas."),
    ("단축키: Ctrl+S", "Shortcut: Ctrl+S"),
    ("타이틀바 드래그: 노드 이동", "Title-bar drag: move node"),
    ("프롬프트 입력:", "Prompt:"),
    ("해제", "Disconnect"),
    ("환경변수 키: 미설정", "Env key: missing"),
    ("환경변수 키: 설정됨", "Env key: set"),
    (
        "노드 입력을 연결하면 출력이 다음 노드로 이어집니다",
        "Link a node input to chain outputs into the next node",
    ),
    ("[오류] {e}", "[error] {e}"),
    ("정말 지우기", "Really remove"),
    (
        "색인을 새 이름으로 옮기지 못했습니다: {e}",
        "Could not move the index to the new name: {e}",
    ),
    (
        "결과를 새 이름으로 옮기지 못했습니다: {e}",
        "Could not move the results to the new name: {e}",
    ),
    (
        "색인을 만드는 동안에는 이름을 바꿀 수 없습니다.",
        "The name cannot change while the index is being built.",
    ),
    (
        "'{name}'이(가) 대화상자가 열린 사이에 지워지거나 이름이 바뀌어 고른 것을 넣지 않았습니다.",
        "'{name}' was removed or renamed while the dialog was open, so the choice was not added.",
    ),
    (
        "[오류] 실행되지 않았습니다: 기다리던 앞 노드가 이 실행 밖의 작업이었습니다. 다시 실행하세요.",
        "[error] Did not run: the node it waited for was busy with work outside this run. Run it again.",
    ),
    ("'{}' 이동 중…", "Moving '{}'…"),
    ("{}자", "{} chars"),
    ("{}회", "×{}"),
    (
        "{mode_label} {started}개 실행 중 (OFF {skipped_off}개·빈 프롬프트 {skipped_empty}개 제외)",
        "{mode_label}: {started} running (OFF {skipped_off} · empty {skipped_empty} skipped)",
    ),
    ("MCP '{name}' 연결 실패: {e}", "MCP '{name}' failed: {e}"),
    ("MCP '{name}' 연결됨.", "MCP '{name}' connected."),
    (
        "MCP '{name}' 서버가 끝나 연결을 끊었습니다. 다시 연결하세요.",
        "MCP '{name}': the server ended, so it was disconnected. Connect it again.",
    ),
    ("MCP '{name}' 연결 중…", "Connecting MCP '{name}'…"),
    (
        "바꾸기 전 캔버스를 따로 보관하지 못했습니다: {e}",
        "Could not keep a copy of the canvas before it was replaced: {e}",
    ),
    (
        "지난번에 앱이 갑자기 꺼졌습니다. 마지막으로 자동 저장된 상태에서 이어집니다.",
        "The app closed unexpectedly last time. You are continuing from the last autosave.",
    ),
    (
        "저장하지 못해 닫지 않았습니다",
        "Not closed, because saving failed",
    ),
    (
        "이 캔버스의 내용은 {path}에 저장돼 있습니다.",
        "This canvas is saved in {path}.",
    ),
    (
        "이대로 닫으면 마지막 변경이 사라집니다.",
        "If you close now, your last changes are lost.",
    ),
    ("그래도 닫기", "Close anyway"),
    ("저장하는 중…", "Saving…"),
    (
        "앱이 켜지자마자 꺼지는 일이 이어져 빈 캔버스로 시작했습니다. 이전 캔버스는 여기에 그대로 있습니다: {path}",
        "The app kept closing right after it started, so it opened with an empty canvas. The previous canvas is still here: {path}",
    ),
    (
        "응답 한 줄이 너무 깁니다 ({}MB 넘음)",
        "One line of the response is too long (over {} MB)",
    ),
    (
        "서버 응답이 너무 큽니다",
        "The server's response is too large",
    ),
    (
        "[칸이 {n}개까지 있는 행이 있어 앞 {m}개만 읽었습니다]",
        "[Some rows have up to {n} cells; only the first {m} were read]",
    ),
    ("도구 목록을 불러오는 중…", "Loading tool lists…"),
    ("내보내기 실패: {e}", "Export failed: {e}"),
    ("{} 복사", "{} copy"),
    ("노드 {n}개를 모두 선택했습니다.", "Selected all {n} nodes."),
    ("노드 {n}개를 복사했습니다.", "Copied {n} nodes."),
    ("노드 {n}개를 붙여 넣었습니다.", "Pasted {n} nodes."),
    (
        "복사한 노드를 읽지 못했습니다.",
        "Could not read the copied nodes.",
    ),
    (
        "붙여 넣은 글로 노드를 만들었습니다.",
        "Made a node from the pasted text.",
    ),
    ("선택한 노드를 정렬했습니다.", "Aligned the selected nodes."),
    ("격자에 맞추기", "Snap to grid"),
    (
        "놓은 카드를 격자 칸에 맞춥니다",
        "Dropped cards snap to the grid",
    ),
    ("선택 정렬:", "Align selection:"),
    ("왼쪽", "Left"),
    ("오른쪽", "Right"),
    ("위", "Top"),
    ("아래", "Bottom"),
    ("가로 간격", "Space across"),
    ("세로 간격", "Space down"),
    ("여기에 노드 추가", "Add node here"),
    ("붙여넣기", "Paste"),
    (
        "Ctrl+V는 다른 문서에서 복사한 노드도 붙입니다",
        "Ctrl+V also pastes nodes copied from another document",
    ),
    ("모두 선택 (Ctrl+A)", "Select all (Ctrl+A)"),
    ("선택 복사 (Ctrl+C)", "Copy selection (Ctrl+C)"),
    ("선택 실행", "Run selection"),
    ("선택 맞춰 보기 (F)", "Fit selection (F)"),
    ("선택 삭제", "Delete selection"),
    ("선택 정렬", "Align selection"),
    ("웹 검색", "Web search"),
    ("웹 검색 + 답변", "Web search + answer"),
    ("웹 크롤링", "Web crawl"),
    ("검색어:", "Search query:"),
    (
        "질문 (웹에서 찾아 답합니다):",
        "Question (answered from the web):",
    ),
    ("URL (한 줄에 하나):", "URLs (one per line):"),
    (
        "예: 2026 생성형 AI 트렌드",
        "e.g. generative AI trends 2026",
    ),
    (
        "예: 올해 출시된 오픈소스 LLM 중 한국어가 강한 것은?",
        "e.g. Which open-source LLMs released this year handle Korean best?",
    ),
    ("예: https://example.com", "e.g. https://example.com"),
    ("노드 '{title}' 웹 크롤링 중…", "Node '{title}': crawling…"),
    (
        "노드 '{title}' 웹 검색 후 답하는 중…",
        "Node '{title}': searching and answering…",
    ),
    (
        "노드 '{title}' 웹 검색 중…",
        "Node '{title}': searching the web…",
    ),
    ("웹 검색·크롤링", "Web search & crawl"),
    (
        "노드 모드 '웹 검색', '웹 검색 + 답변', '웹 크롤링'에서 씁니다.",
        "Used by the node modes Web search, Web search + answer and Web crawl.",
    ),
    ("검색 API:", "Search API:"),
    ("결과 수:", "Results:"),
    (
        "API 키 (비우면 {env} 환경 변수)",
        "API key (empty: {env} env var)",
    ),
    (
        "검색 API 키는 이 PC의 사용자 계정으로 암호화(DPAPI)해 설정 파일에 보관하고, 내보내기 파일에서는 빠집니다.",
        "Search API keys are kept in the settings file encrypted for this PC's user account (DPAPI), and left out of exports.",
    ),
    ("크롤링 깊이:", "Crawl depth:"),
    (
        "0 = 적은 주소만 · 1 이상 = 같은 사이트 링크를 그만큼 따라감",
        "0 = only the listed URLs · 1+ = follow same-site links that many hops",
    ),
    ("최대 페이지:", "Max pages:"),
    (
        "답에 최신 정보가 필요하면 자동으로 웹 검색",
        "Search the web by itself when an answer needs current facts",
    ),
    (
        "키가 있는 검색 API를 고르면 작동합니다. AI가 검색이 필요하다고 보면 검색어를 그 회사로 보내고, 찾은 글로 다시 답합니다. 이때는 AI를 한 번 더 부릅니다.",
        "Works with a search API that has a key. When the AI finds that it needs a search, the search words go to that company and it answers again with what was found. That is one more AI call.",
    ),
    (
        "웹 검색을 하지 못해 검색 없이 답했습니다: {why}",
        "The web search failed, so this was answered without one: {why}",
    ),
    (
        "내부망·localhost 크롤링 허용",
        "Allow intranet / localhost crawling",
    ),
    (
        "끄면 사설·루프백 주소는 리디렉션을 거쳐도 막습니다. 사내 문서를 읽을 때만 켜세요.",
        "Off: private and loopback addresses are refused, even through redirects. Turn on only for internal docs.",
    ),
    (
        "robots.txt를 지키고, 페이지당 2MB·30초까지 읽습니다.",
        "Respects robots.txt and reads up to 2 MB / 30 s per page.",
    ),
    ("그룹 {n}", "Group {n}"),
    (
        "그룹을 만들었습니다. 제목을 끌면 함께 움직입니다.",
        "Group created. Drag its title to move it with its nodes.",
    ),
    (
        "드래그: 그룹과 안의 노드 이동 · 더블클릭: 이름 바꾸기 · 우클릭: 메뉴",
        "Drag: move the group and its nodes · Double-click: rename · Right-click: menu",
    ),
    ("이름 바꾸기", "Rename"),
    ("색:", "Color:"),
    ("안의 노드 선택", "Select nodes inside"),
    ("안의 노드 실행", "Run nodes inside"),
    ("그룹 해제", "Ungroup"),
    (
        "그룹을 해제했습니다. 노드는 그대로 남습니다.",
        "Ungrouped. The nodes stay where they are.",
    ),
    ("선택을 그룹으로 묶기 (Ctrl+G)", "Group selection (Ctrl+G)"),
    ("예약 닫기", "Close schedule"),
    ("예약 설정", "Schedule…"),
    (
        "전체 실행을 정한 시각·요일·간격에 자동으로 시작합니다",
        "Start Run all automatically at a set time, weekdays or interval",
    ),
    ("다음 {at} · {left}", "Next {at} · {left}"),
    ("예약 꺼짐", "Schedule off"),
    ("빠른 예약:", "Quick:"),
    ("10분 후", "In 10 min"),
    ("30분 후", "In 30 min"),
    ("1시간 후", "In 1 hour"),
    ("내일 이 시각", "This time tomorrow"),
    ("매일 (요일 선택)", "Daily (pick weekdays)"),
    ("며칠마다", "Every N days"),
    ("일마다 (시작 날짜부터)", "days apart (from the start date)"),
    ("요일:", "Days:"),
    ("월", "Mon"),
    ("화", "Tue"),
    ("수", "Wed"),
    ("목", "Thu"),
    ("금", "Fri"),
    ("토", "Sat"),
    ("일", "Sun"),
    ("평일", "Weekdays"),
    ("주말", "Weekend"),
    ("고급: 종료 조건", "Stop conditions"),
    ("최대 횟수:", "Max runs:"),
    ("0 = 무제한", "0 = no limit"),
    ("{done}/{max}회 실행함", "{done}/{max} runs done"),
    ("종료 날짜:", "End date:"),
    (
        "비우면 끝없이 반복합니다",
        "Leave empty to repeat without end",
    ),
    ("다음 실행 예정:", "Upcoming runs:"),
    ("곧", "soon"),
    ("{d}일 {h}시간 후", "in {d}d {h}h"),
    ("{h}시간 {m}분 후", "in {h}h {m}m"),
    ("{m}분 후", "in {m} min"),
    ("켜진 요일이 없습니다.", "No weekday is switched on."),
    (
        "정한 횟수를 모두 실행했습니다.",
        "All scheduled runs are done.",
    ),
    ("종료 날짜가 지났습니다.", "The end date has passed."),
    (
        "이미 지난 시각입니다. 시간을 다시 정하세요.",
        "That time has already passed. Pick a new time.",
    ),
    ("AI·키 설정", "AI & keys"),
    (
        "제공자·모델·API 키·MCP 설정 열기",
        "Open provider, model, API key and MCP settings",
    ),
    ("설정 열기", "Open settings"),
    ("문서 저장 실패: {e}", "Saving the document failed: {e}"),
    ("Symphony Canvas 결과", "Symphony Canvas results"),
    (
        "아직 출력이 없습니다. 노드를 실행하세요.",
        "No output yet. Run a node.",
    ),
    ("서버 실행 실패: {msg}", "Could not start the server: {msg}"),
    ("입출력 오류: {msg}", "I/O error: {msg}"),
    ("MCP 응답 시간 초과", "MCP response timed out"),
    ("프로토콜 오류: {msg}", "Protocol error: {msg}"),
    ("서버 오류({code}): {msg}", "Server error ({code}): {msg}"),
    ("도구 목록을 새로 불러왔습니다.", "Tool lists refreshed."),
    (
        "MCP '{server}'에 연결되어 있지 않습니다.",
        "MCP '{server}' is not connected.",
    ),
    ("노드 '{}' 삭제됨.", "Deleted '{}'."),
    ("노드 '{}' 실행 실패.", "'{}' failed."),
    ("노드 '{}' 실행 완료.", "'{}' done."),
    (
        "노드 '{}': 프롬프트가 비어 있습니다.",
        "'{}': prompt is empty.",
    ),
    (
        "노드 '{title}' 생성 중…({client_name})",
        "Generating '{title}'…({client_name})",
    ),
    (
        "도구 '{tool}' 결과를 컨텍스트에 추가했습니다.",
        "Added '{tool}' result to context.",
    ),
    ("도구 '{tool}' 호출 실패: {e}", "Tool '{tool}' failed: {e}"),
    (
        "도구 목록 실패({name}): {e}",
        "Tool list failed ({name}): {e}",
    ),
    ("도구 실행 — {title}", "Run tool — {title}"),
    (
        "도구 인자는 JSON 객체여야 합니다. 예: {}",
        "Tool args must be a JSON object, e.g. {}",
    ),
    ("도구 인자는", "Tool args"),
    ("도구 호출 시간 초과.", "Tool call timed out."),
    ("도구 호출 중…", "Calling tool…"),
    ("실행 모드: {}", "Run mode: {}"),
    ("연결 실패: {e}", "Connection failed: {e}"),
    ("자동 저장 실패: {e}", "Autosave failed: {e}"),
    ("작업 중단됨", "job aborted"),
    (
        "전체 {total} · ON {on_count}",
        "Total {total} · ON {on_count}",
    ),
    ("프롬프트 {}", "Prompt {}"),
    ("{} · 폰트: {name}", "{} · font: {name}"),
    ("Mock (데모)", "Mock (demo)"),
    ("다중(병렬)", "Parallel"),
    ("순차", "Sequential"),
    (
        "따로 연결된 묶음은 동시에 실행",
        "Run separate groups side by side",
    ),
    (
        "서로 연결되지 않은 노드 묶음마다 하나씩 동시에 실행합니다. 한 묶음 안에서는 순서대로 하나씩 실행합니다 (실행 슬롯 한도는 그대로).",
        "Runs one node of each group of unlinked nodes at the same time. Inside a group, nodes still run one at a time in order (the run slot limit still applies).",
    ),
    (
        "순차: 따로 연결된 묶음을 동시에 실행합니다.",
        "Sequential: separate groups run side by side.",
    ),
    (
        "순차: 전부 하나씩 실행합니다.",
        "Sequential: everything runs one at a time.",
    ),
    ("연결 순서(A→B→C)", "Chain (A→B→C)"),
    ("켜진 노드를 전부 동시에 실행", "Run all ON nodes at once"),
    (
        "캔버스 순서대로 하나씩 실행",
        "Run one at a time, canvas order",
    ),
    (
        "입력 연결을 따라 실행, 갈라진 노드는 동시에 실행, 앞 출력이 뒤 입력으로 전달",
        "Follow input links, run forks at the same time, feed outputs forward",
    ),
    ("언어", "Language"),
    ("테마", "Theme"),
    ("줌:", "Zoom:"),
    (
        "휠: 확대/축소 · 긴 글 위는 내용 스크롤",
        "Wheel: zoom · long text scrolls instead",
    ),
    (
        "Shift+드래그: 박스 선택 · 선 ×·카드 ×: 연결 끊기 · Delete: 선택 삭제",
        "Shift+drag: box select · × on link/card: unlink · Delete: remove selection",
    ),
    (
        "클릭: 연결 끊기 · 우클릭: 메뉴",
        "Click: unlink · right-click: menu",
    ),
    // 12-19 i18n-core: the second meanings of keys that had two English values (the first
    // entry won, so these never showed).
    ("연결선 끊기", "Unlink"),
    ("기본 모델로", "Default model"),
    ("인증 토큰", "Token"),
    ("양방향으로 만들기", "Make bidirectional"),
    ("단방향으로 되돌리기", "Back to one-way"),
    ("단방향으로 되돌렸습니다.", "Reverted to one-way link."),
    ("원본 실행: {t}", "Run source: {t}"),
    ("대상 실행: {t}", "Run target: {t}"),
    ("{n}개 선택됨", "{n} selected"),
    ("모두 켜기", "Enable all"),
    ("모두 끄기", "Disable all"),
    ("모두 삭제", "Delete all"),
    ("{n}개 노드 삭제됨.", "{n} nodes deleted."),
    (
        "선택 {n}개를 지우려면 Delete를 한 번 더 누르세요.",
        "Press Delete again to remove {n} selected nodes.",
    ),
    ("맞춤", "Reset"),
    ("공유:", "Share:"),
    ("메일", "Email"),
    ("메일 앱을 열었습니다.", "Opened the mail app."),
    ("메일 앱을 열지 못했습니다.", "Could not open the mail app."),
    (
        "캡션을 복사했습니다. 페이스북에 붙여넣으세요.",
        "Caption copied. Paste it on Facebook.",
    ),
    ("Threads 작성 창을 열었습니다.", "Opened Threads composer."),
    (
        "캡션을 복사했습니다. 인스타그램에 붙여넣으세요.",
        "Caption copied. Paste it on Instagram.",
    ),
    ("문서 저장", "Save doc"),
    ("문서를 저장했습니다.", "Document saved."),
    ("일반", "Normal"),
    ("에이전트", "Agent"),
    ("모드:", "Mode:"),
    ("단계", " steps"),
    ("모양", "Style"),
    ("파랑", "Blue"),
    ("초록", "Green"),
    ("노랑", "Yellow"),
    ("분홍", "Pink"),
    ("보라", "Purple"),
    ("어둡게", "Dark"),
    ("카드 배경 색상", "Card background color"),
    ("주황", "Orange"),
    ("회색", "Gray"),
    ("둥글게", "Round"),
    ("약간", "Soft"),
    ("각지게", "Sharp"),
    (
        "에이전트는 연결된 MCP 서버가 필요합니다.",
        "Agent mode needs a connected MCP server.",
    ),
    ("[에이전트 {n}단계]", "[agent: {n} steps]"),
    ("노드별 출력", "Per node"),
    ("세부 옵션", "Details"),
    ("기본값", "Default"),
    ("노드를 바둑판으로 정렬했습니다.", "Tiled the nodes."),
    ("노드를 복제했습니다.", "Node cloned."),
    ("노드를 연결했습니다.", "Nodes linked."),
    (
        "노드를 추가하고 실행을 눌러보세요.",
        "Add a node and press Run.",
    ),
    ("노드형 멀티 프롬프트", "Node-based multi prompt"),
    ("직접", "Custom"),
    ("실행", "Run"),
    ("노드", "Nodes"),
    ("화면", "Display"),
    ("편집", "Edit"),
    ("저장", "Save"),
    ("배경:", "Background:"),
    ("격자:", "Grid:"),
    ("도트", "Dots"),
    ("선", "Lines"),
    ("없음", "None"),
    ("미니맵 끄기", "Hide minimap"),
    ("미니맵 켜기", "Show minimap"),
    ("우하단 전체 지도 표시 전환", "Toggle overview map"),
    ("◀ 결과", "◀ Results"),
    ("결과 패널 열기 (Ctrl+R)", "Open results (Ctrl+R)"),
    (
        "좌우 드래그: 너비 조절 · 더블클릭: 원래대로",
        "Drag sideways: resize · double-click: reset",
    ),
    ("순환 연결은 만들 수 없습니다.", "Links cannot form a loop."),
    ("단축키: Ctrl+Enter", "Shortcut: Ctrl+Enter"),
    ("단축키: Esc", "Shortcut: Esc"),
    ("단축키: Ctrl+Z", "Shortcut: Ctrl+Z"),
    ("단축키: Ctrl+Y", "Shortcut: Ctrl+Y"),
    ("■ 전체 취소", "■ Cancel all"),
    ("되돌리기", "Undo"),
    ("다시 하기", "Redo"),
    ("되돌렸습니다.", "Undone."),
    ("다시 적용했습니다.", "Redone."),
    ("전체 {n}개 작업을 멈췄습니다.", "Stopped {n} jobs."),
    ("진행 중인 작업이 없습니다.", "No jobs running."),
    ("전체 보기", "Fit all"),
    ("모든 노드가 들어오게 맞춥니다", "Fit all nodes into view"),
    ("줌 100%·원점으로 되돌립니다", "Reset zoom and origin"),
    ("노드를 격자로 가지런히 놓습니다", "Arrange nodes in a grid"),
    ("지우기 확인", "Confirm clear"),
    ("한 번 더 누르면 지워집니다.", "Press again to clear."),
    (
        "앞 노드 '{title}'이(가) 실패해 넘겨받을 답이 없습니다.",
        "The node '{title}' before this one failed, so there is no answer to take from it.",
    ),
    ("목록 {n}개 중 {m}개 실패", "{m} of {n} list items failed"),
    (
        "[합계·평균 행 {n}개는 계산에서 뺐습니다: {names}]",
        "[{n} total or average rows were left out of the calculation: {names}]",
    ),
    (
        "가져올 수 없는 파일입니다: {names}",
        "These files cannot be brought in: {names}",
    ),
    (
        "PDF를 첨부한 노드를 만들었습니다. 물어볼 말을 적고 실행하세요.",
        "A node with the PDF attached was made. Write what to ask and run it.",
    ),
    (
        "두 번째 AI는 이 PC 밖의 {ai}입니다. 이 글을 보내려면 한 번 더 누르세요.",
        "The second AI is {ai}, outside this PC. Press once more to send this text.",
    ),
    (
        "캔버스 파일이 아닌 JSON입니다. 표로 쓰려면 창에 끌어다 놓으세요",
        "This JSON is not a canvas file. To use it as a table, drop it on the window",
    ),
    (
        "에이전트가 도구 '{tool}'을(를) 써도 되는지 묻습니다 — 창에서 답하세요.",
        "The agent asks whether it may use the tool '{tool}'. Answer in the window.",
    ),
    (
        "에이전트가 도구를 쓰려고 합니다",
        "The agent wants to use a tool",
    ),
    (
        "부르기 전에 묻도록 한 도구입니다. 넘기는 값을 확인하세요:",
        "You chose to be asked before this tool is called. Check what it is given:",
    ),
    ("이번만 허용", "Allow this once"),
    (
        "이 도구는 앞으로 묻지 않기",
        "Do not ask again for this tool",
    ),
    (
        "MCP 설정의 도구 목록에서 언제든 다시 묻게 할 수 있습니다",
        "You can have it ask again at any time in the tool list of the MCP settings",
    ),
    (
        "위젯 단축키 {key}은(는) 다른 프로그램이 쓰고 있어 듣지 못합니다. 위젯 설정에서 다른 키를 고르세요.",
        "The widget key {key} is used by another program and does not work here. Choose another key in the widget settings.",
    ),
    (
        "예상: 금액 모름 · 약 {tokens}토큰 (유료 노드 {n}개)",
        "Estimate: price unknown · about {tokens} tokens ({n} paid nodes)",
    ),
    ("읽지 못한 파일 {n}개", "{n} files could not be read"),
    (
        "[지식 묶음 '{name}'을 색인한 뒤에 바뀌거나 없어진 문서입니다: {files}. 위 내용은 바뀌기 전 것일 수 있습니다. 지식 묶음 설정에서 색인을 갱신하세요.]",
        "[These documents changed or were removed after the knowledge base '{name}' was indexed: {files}. What is above may be from before the change. Update the index in the knowledge base settings.]",
    ),
    (
        "결과가 길어 {total}개 중 {used}개를 읽었고, 긴 것은 앞부분만 읽었습니다 (전체 {whole}자 중 {sent}자).",
        "The results are long: {used} of {total} were read, and only the beginning of the long ones ({sent} of {whole} characters).",
    ),
    ("질문", "Question"),
    (
        "진행 중이던 AI 분석을 멈췄습니다 (이미 보낸 요청의 요금은 듭니다)",
        "Stopped the AI analysis that was going on (requests already sent are still billed)",
    ),
    (
        "진행 중이던 AI 분석을 멈췄습니다",
        "Stopped the AI analysis that was going on",
    ),
    (
        "내 문서는 검색하지 못해 보지 않았습니다: {e}",
        "Your documents could not be searched and were not looked at: {e}",
    ),
    (
        "[기억 하나에는 {most}자까지 들어갑니다. 앞의 {n}자는 버리고 뒤만 남겼습니다.]",
        "[A memory holds up to {most} characters. The first {n} were dropped and the end was kept.]",
    ),
    (
        "노드에 추론 깊이를 정하면 그것을 따릅니다: low는 추론 없이, medium과 high는 high로, max는 max로 보냅니다.",
        "A reasoning depth set on a node comes first: low sends no reasoning, medium and high are sent as high, max as max.",
    ),
    (
        "켜도 부르기 전에 하나씩 묻습니다. 묻지 않을 도구는 아래 도구 목록에서 고르세요",
        "When on, it still asks before each call; choose the tools it need not ask about in the tool list below",
    ),
    (
        "환경 변수의 키 {n}/{all}",
        "Keys in environment variables {n}/{all}",
    ),
    (
        "이 서버에 넘길 키만 고르세요. 다음에 연결할 때부터 넘깁니다.",
        "Choose only the keys this server is to get. They are passed from the next connection on.",
    ),
    (
        "이 PC의 환경 변수에 든 API 키는 고른 것만 서버에 넘깁니다",
        "Of the API keys in this PC's environment variables, a server gets only those you choose",
    ),
    (
        "환경 변수의 키 {n}개는 이 서버에 넘기지 않았습니다. 서버에 필요한 키라면 위에서 고르고 다시 연결하세요.",
        "{n} keys in environment variables were not passed to this server. If it needs one, choose it above and connect again.",
    ),
    (
        "에이전트가 도구를 어떻게 쓸지 하나씩 고를 수 있습니다.",
        "You can choose for each tool how the agent uses it.",
    ),
    ("바로 씀", "Use freely"),
    ("물어보고 씀", "Ask first"),
    ("쓰지 않음", "Do not use"),
    (
        "파괴적 도구를 쓰게 허용해야 고를 수 있습니다",
        "Can be chosen once destructive tools are allowed",
    ),
    (
        "API 키가 맞지 않습니다 (서버 응답 {code}). AI·키 설정에서 키를 확인하세요.",
        "The API key is not right (server answer {code}). Check the key in the AI and key settings.",
    ),
    (
        "필요할 때 웹을 검색하는 노드 {n}개는 할인 실행에서는 검색 없이 답합니다 (꼭 검색할 노드는 항상 검색하게 바꾸세요)",
        "{n} nodes that search the web when needed answer without searching in a discount run (set nodes that must search to always search)",
    ),
    (
        "[오류] {ai}가 {n}분 넘게 '요청 한도 초과'로만 답해 보내지 않았습니다. 한도가 풀린 뒤 실패한 노드만 다시 실행하세요.",
        "[Error] {ai} answered only 'request limit exceeded' for more than {n} minutes, so this was not sent. Once the limit is over, run only the failed nodes again.",
    ),
    (
        "이 답을 만든 뒤에 결과가 바뀌었습니다. 다시 만들면 지금 결과로 답합니다.",
        "The results changed after this answer was made. Made again, it answers from the results as they are now.",
    ),
    (
        "이 답을 만든 뒤에 결과가 바뀌어, 고른 부분이 지금 결과에는 없습니다.",
        "The results changed after this answer was made, and the part you picked is no longer in them.",
    ),
    (
        "옛 형식(.{old})으로는 저장할 수 없습니다. 파일 이름을 .{new}로 쓰세요",
        "The old format (.{old}) cannot be written. Name the file .{new}",
    ),
    (
        "글이 이 모델이 한 번에 읽는 양보다 깁니다 ({asked}토큰, 최대 {most}토큰). 넣는 글을 줄이거나 더 긴 글을 읽는 모델을 고르세요",
        "The text is longer than this model reads at once ({asked} tokens, at most {most}). Give it less text or choose a model that reads longer texts",
    ),
    (
        "PC가 잠들어 지나간 예약({at})을 지금 시작합니다.",
        "The PC was asleep at the scheduled time ({at}): starting that run now.",
    ),
    (
        "표 추가: {r}행 × {c}열",
        "Table added: {r} rows × {c} columns",
    ),
    ("메모 추가: {text}", "Note added: {text}"),
    (
        "표 고침: {r}행 × {c}열",
        "Table changed: {r} rows × {c} columns",
    ),
    ("메모 고침: {text}", "Note changed: {text}"),
    (
        "답이 말한 메모·표가 캔버스에 없습니다.",
        "The note or table the answer names is not on the canvas.",
    ),
    (
        "AI가 전부 읽지 않았거나 그 사이에 바뀐 메모·표는 고치지 않았습니다.",
        "Notes and tables the AI did not read in full, or that changed meanwhile, were left as they are.",
    ),
    (
        "캔버스와 파일을 묶는 중…",
        "Packing the canvas and its files…",
    ),
    (
        "캔버스와 파일 {n}개를 묶어 내보냈습니다.",
        "Exported the canvas packed with {n} files.",
    ),
    (
        "⚠ 읽지 못했거나 너무 커서 빠진 파일: {names}",
        "⚠ Files left out because they could not be read or are too large: {names}",
    ),
    (
        "묶음 안의 파일이 너무 큽니다",
        "A file in the bundle is too large",
    ),
    (
        "묶음을 새 문서로 열었습니다. 저장하면 이름을 묻습니다.",
        "Opened the bundle as a new document. Saving asks for a name.",
    ),
    (
        "그림·첨부까지 묶어 내보내기 (.zip)",
        "Export packed with pictures and attachments (.zip)",
    ),
    (
        "캔버스와 거기 쓰인 그림·소리·첨부 파일을 한 파일로 묶습니다. 받은 사람은 열기에서 그 .zip을 고르면 됩니다. 키·토큰·기억은 빠집니다",
        "Packs the canvas and the pictures, sounds and attachments it uses into one file. Whoever gets it picks that .zip in Open. Keys, tokens and memories are left out",
    ),
    (
        "노드 {n}개와 메모·표·그림 {m}개를 선택했습니다.",
        "Selected {n} nodes and {m} notes, tables or pictures.",
    ),
    (
        "노드 {n}개와 메모·표·그림 {m}개를 모두 선택했습니다.",
        "Selected all {n} nodes and {m} notes, tables or pictures.",
    ),
    (
        "노드 {n}개와 메모·표·그림 {m}개를 복사했습니다.",
        "Copied {n} nodes and {m} notes, tables or pictures.",
    ),
    (
        "노드 {n}개와 메모·표·그림 {m}개를 붙여 넣었습니다.",
        "Pasted {n} nodes and {m} notes, tables or pictures.",
    ),
    (
        "노드 {n}개와 메모·표·그림 {m}개를 삭제했습니다.",
        "Deleted {n} nodes and {m} notes, tables or pictures.",
    ),
    (
        "노드 {n}개와 메모·표·그림 {m}개를 복제했습니다.",
        "Duplicated {n} nodes and {m} notes, tables or pictures.",
    ),
    (
        "붙여 넣은 칸으로 표를 만들었습니다: {r}행 × {c}열",
        "Made a table of the pasted cells: {r} rows × {c} columns",
    ),
    ("모든 행을 보입니다.", "All rows are shown."),
    (
        "고른 값 {k}개의 행만 보입니다 ({n}행 숨김). 표 메뉴의 «거르기 해제»로 모두 봅니다.",
        "Only the rows with the {k} chosen values are shown ({n} rows hidden). «Clear filter» in the table menu shows all.",
    ),
    ("여러 값으로 거르기", "Filter by several values"),
    (
        "값이 많아 {n}개까지만 보입니다",
        "Many values: only the first {n} are listed",
    ),
    (
        "찾기: 노드 이름·답·변수·날짜",
        "Find: node name, answer, variable, date",
    ),
    ("실패만", "Failed only"),
    (
        "실패한 노드가 있는 실행과 그 노드만 보입니다",
        "Shows only the runs with a failed node, and those nodes",
    ),
    ("{n}개 중 {m}개", "{m} of {n}"),
    ("찾는 실행이 없습니다.", "No run matches."),
    (
        "숫자만 달라고 했는데 다른 글이 섞여 있습니다",
        "Only a number was asked for, but there is other text with it",
    ),
    (
        "JSON만 달라고 했는데 JSON으로 읽히지 않습니다",
        "Only JSON was asked for, but this does not read as JSON",
    ),
    (
        "부탁한 대로 JSON만 남겼습니다",
        "Only the JSON was kept, as asked",
    ),
    (
        "부탁한 대로 숫자만 남겼습니다",
        "Only the number was kept, as asked",
    ),
    ("AI가 쓴 그대로", "As the AI wrote it"),
    (
        "앞뒤에 있던 글까지 되돌리고, 이 노드의 답은 다음부터 정리하지 않습니다",
        "Brings back the text around it, and leaves this node's answers alone from now on",
    ),
    (
        "AI가 쓴 답으로 되돌렸습니다. 이 노드의 답은 이제 정리하지 않습니다.",
        "Back to the answer the AI wrote. This node's answers are no longer tidied.",
    ),
    (
        "답에서 숫자·JSON만 남기기",
        "Keep only the number or JSON of the answer",
    ),
    (
        "프롬프트가 숫자만 또는 JSON만 달라고 할 때, AI가 앞뒤에 덧붙인 풀이나 ``` 표시를 앱이 떼어 냅니다. 어느 것이 답인지 분명하지 않으면 그대로 둡니다",
        "When the prompt asks for only a number or only JSON, the app takes off the working or the ``` marks the AI put around it. If it is not clear which part is the answer, it is left as it is",
    ),
    (
        " · 출력 {n}개는 짧은 답을 부탁해 그만큼으로 가정",
        " · {n} outputs assumed short, as the prompt asks for a short answer",
    ),
    (
        "유료 노드가 많아 시작 전에 확인합니다. {line} · 한 번에 {c}개씩 약 {time}. 메뉴 → 실행에서 '그래도 실행'을 누르세요.",
        "Many paid nodes, so please confirm first. {line} · {c} at a time, about {time}. Press 'Run anyway' in Menu → Run.",
    ),
    (
        "끝까지 약 {usd} · 약 {time} 남음",
        "about {usd} by the end · about {time} left",
    ),
    ("끝까지 약 {usd}", "about {usd} by the end"),
    ("약 {time} 남음", "about {time} left"),
    (
        "끝난 노드들이 쓴 비용과 시간으로 어림한 값입니다",
        "Estimated from the cost and time of the nodes that have finished",
    ),
    (
        "한 번에 {n}개로 올리고 실행 (약 {time})",
        "Raise to {n} at a time and run (about {time})",
    ),
    (
        "설정 → AI의 동시 실행 상한과 AI 공급자별 수를 {n}개로 바꾸고 시작합니다. 요청 한도에 걸리면 앱이 한 번에 보내는 수를 저절로 줄입니다",
        "Sets the concurrency limit and the limits per AI provider in Settings → AI to {n}, then starts. If a rate limit is hit, the app sends fewer at a time by itself",
    ),
    (
        "할인 실행 (절반 요금, 최대 하루)",
        "Discount run (half price, up to a day)",
    ),
    (
        "결과 {total}개를 {parts}묶음으로 나눠 모두 읽었습니다 (전체 {whole}자).",
        "Read all {total} results in {parts} parts ({whole} characters in all).",
    ),
    (
        "결과를 {parts}묶음으로 나눠 읽었지만 {unread}묶음은 읽지 못했습니다 (전체 {whole}자 중 {sent}자).",
        "Read the results in {parts} parts, but {unread} parts could not be read ({sent} of {whole} characters).",
    ),
    (
        "모두 읽고 다시 (요청 {n}번쯤 더, 약 {usd})",
        "Read everything and answer again (about {n} more requests, about {usd})",
    ),
    (
        "모두 읽고 다시 (요청 {n}번쯤 더)",
        "Read everything and answer again (about {n} more requests)",
    ),
    (
        "지금 답은 결과의 일부만 읽었습니다. 결과를 나눠 묶음마다 요점을 적고, 그 요점으로 다시 답합니다.",
        "This answer read only a part of the results. The results are split, each part is noted down, and the answer is written again from those notes.",
    ),
    ("결과를 나눠 읽는 중…", "Reading the results in parts…"),
    ("두 번째 AI", "Second AI"),
    (
        "교차 확인과 '검토는 다른 AI에게 맡기기'에서 쓸 AI입니다. 자동이면 키를 넣은 다른 공급자 가운데 Claude, Gemini, OpenAI, DeepSeek, Meta, 이 PC의 AI 순서로 고릅니다.",
        "The AI used for cross-checking and for 'Have another AI do the review'. Automatic picks another provider that has a key, in this order: Claude, Gemini, OpenAI, DeepSeek, Meta, the AI on this PC.",
    ),
    ("결과의 그림도 보기", "Look at the results' pictures too"),
    (
        "이미지 노드가 만든 그림을 결과와 함께 AI에게 보냅니다 (최대 4장). 그림을 보지 못하는 AI에게는 보내지 않습니다.",
        "Sends the pictures made by image nodes to the AI with the results (4 at most). They are not sent to an AI that cannot see pictures.",
    ),
    (
        "고른 두 번째 AI({ai})를 지금 쓸 수 없습니다. 설정 > AI에서 키를 넣거나, AI 분석 설정에서 다른 AI를 고르세요.",
        "The second AI you chose ({ai}) cannot be used now. Enter its key in Settings > AI, or choose another AI in the AI analysis settings.",
    ),
    (
        "⚠ 이 AI는 그림을 보지 못해 결과의 그림 {total}장은 보지 않았습니다.",
        "⚠ This AI cannot see pictures, so the {total} pictures in the results were not looked at.",
    ),
    (
        "결과의 그림 {total}장도 보고 답했습니다.",
        "Answered after looking at the {total} pictures in the results too.",
    ),
    (
        "⚠ 결과의 그림 {total}장 중 {n}장만 보고 답했습니다.",
        "⚠ Answered after looking at only {n} of the {total} pictures in the results.",
    ),
    ("다른 캔버스를 열기 전", "Before another canvas was opened"),
    ("저장하기 전", "Before a save"),
    ("읽지 못한 파일", "File that could not be read"),
    ("새 버전의 파일", "File of a newer version"),
    (
        "앱이 꺼졌을 때의 캔버스",
        "Canvas as it was when the app closed",
    ),
    (
        "이미 열려 있는 문서입니다.",
        "That document is already open.",
    ),
    ("최근 파일", "Recent files"),
    (
        "파일이 없어 목록에서 뺐습니다: {path}",
        "The file is gone, so it was taken off the list: {path}",
    ),
    ("목록에서 빼기", "Take off the list"),
    ("복구용 사본", "Recovery copies"),
    (
        "다른 캔버스를 열거나 저장하기 전, 파일을 읽지 못했을 때 앱이 남겨 둔 사본입니다. 열면 저장하지 않은 새 문서가 됩니다",
        "Copies the app kept before another canvas was opened or a file was saved, and when a file could not be read. Opening one makes a new, unsaved document",
    ),
    (
        "아직 남겨 둔 사본이 없습니다.",
        "No copies have been kept yet.",
    ),
    (
        "사본을 새 문서로 열었습니다. 저장하면 이름을 묻습니다.",
        "Opened the copy as a new document. Saving asks for a name.",
    ),
    (
        "앱이 꺼져 있는 동안 지나간 예약입니다. 앱이 켜져 있어야 예약이 실행됩니다",
        "A scheduled run that went by while the app was closed. The app has to be open for a schedule to run",
    ),
    ("지금 실행", "Run now"),
    ("넘어가기", "Skip"),
    (
        "앱이 꺼져 있어 예약을 놓쳤습니다: {at}",
        "A scheduled run was missed because the app was closed: {at}",
    ),
    (
        "앱이 꺼져 있어 예약 {n}번을 놓쳤습니다 (마지막 {at})",
        "{n} scheduled runs were missed because the app was closed (the last at {at})",
    ),
    ("Windows와 함께 쓰기", "Use with Windows"),
    (
        "캔버스 파일(.symphony)을 두 번 눌러 열기",
        "Open canvas files (.symphony) with a double click",
    ),
    (
        "탐색기에서 .symphony 파일을 두 번 누르면 이 앱이 엽니다. 켜 두면 새 문서를 .symphony로 저장합니다. .json 파일은 오른쪽 단추 → 연결 프로그램에서 이 앱을 고를 수 있습니다.",
        "Double-clicking a .symphony file in File Explorer opens it in this app. While this is on, new documents are saved as .symphony. For .json files, choose this app under right click → Open with.",
    ),
    ("Windows가 시작될 때 함께 시작", "Start when Windows starts"),
    (
        "로그인하면 앱이 최소화된 채 켜져 예약과 파일 감시가 이어집니다.",
        "The app starts minimized when you sign in, so schedules and watched files keep going.",
    ),
    (
        "Windows 설정을 바꿨습니다.",
        "The Windows setting was changed.",
    ),
    (
        "Windows 설정을 바꾸지 못했습니다: {e}",
        "Could not change the Windows setting: {e}",
    ),
    (
        "이 모델의 가격을 앱이 모릅니다. 가격을 넣어야 비용과 예산 한도가 계산됩니다.",
        "The app does not know this model's price. Enter it so that cost and budget limits can be worked out.",
    ),
    ("모델 가격 직접 넣기", "Enter model prices yourself"),
    (
        "토큰 100만 개당 달러입니다. 여기 넣은 가격이 앱의 가격표보다 먼저 쓰입니다.",
        "US dollars per million tokens. Prices entered here are used before the app's own price list.",
    ),
    ("{model} 가격 넣기", "Enter the price of {model}"),
    ("설치된 모델", "Installed models"),
    (
        "날짜는 변수를 만들지 않아도 됩니다: {{var.오늘}} 2026-12-31 · {{var.지금}} 날짜와 시각 · {{var.시각}} 14-05. 파일 이름에도 쓸 수 있습니다: 보고서 {{var.오늘}}.md",
        "Dates need no variable of your own: {{var.today}} 2026-12-31 · {{var.now}} date and time · {{var.time}} 14-05. They work in file names too: report {{var.today}}.md",
    ),
    (
        "카드 이미지와 연결된 노드의 이미지를 함께 보냅니다 (최대 4장, 5MB가 넘으면 줄여서) — Claude·Gemini·deepseek-flash",
        "Sends the card's image and the images of linked nodes (4 at most; over 5 MB they are made smaller) — Claude, Gemini, deepseek-flash",
    ),
    (
        "실행할 때 AI에게 함께 보내 분석하게 합니다. 글·CSV·코드·docx·xlsx·pptx·hwpx·PDF·이미지, 최대 10개입니다. PDF는 Claude와 Gemini가 그대로 읽고, 다른 AI에는 글자만 뽑아 보냅니다",
        "Sent to the AI for analysis when the node runs. Text, CSV, code, docx, xlsx, pptx, hwpx, PDF and images, 10 at most. Claude and Gemini read a PDF as it is; other AIs get only its text",
    ),
    (
        "{}은(는) PDF를 직접 읽지 못하고, 글자만 뽑지도 못했습니다: {why} — 이 노드의 AI를 Claude나 Gemini로 바꾸세요",
        "{} cannot read PDFs directly, and the text could not be taken out either: {why}. Switch this node's AI to Claude or Gemini",
    ),
    (
        "이미지가 {most}MB보다 큽니다",
        "The image is larger than {most} MB",
    ),
    (
        "이미지를 줄이지 못했습니다",
        "The image could not be made smaller",
    ),
    (
        "아이폰 사진(HEIC)을 읽을 수 없습니다 — Microsoft Store의 'HEIF 이미지 확장'과 'HEVC 비디오 확장'을 설치하거나 JPG로 저장해 넣으세요",
        "This iPhone photo (HEIC) cannot be read: install 'HEIF Image Extensions' and 'HEVC Video Extensions' from the Microsoft Store, or save it as JPG",
    ),
    ("전체 삭제", "Delete all"),
    (
        "실행 기록 {n}개를 지웁니다. 되돌릴 수 없습니다. 지우려면 한 번 더 누르세요.",
        "This deletes {n} run records for good. Press again to delete them.",
    ),
    ("실행 기록 {n}개를 지웠습니다.", "Deleted {n} run records."),
    (
        "{n}개는 지우지 못했습니다. 다른 프로그램이 그 파일을 쓰고 있을 수 있습니다.",
        "{n} could not be deleted. Another program may be using the files.",
    ),
    ("{n}번째 줄", "Line {n}"),
    ("{a}~{b}번째 줄", "Lines {a}–{b}"),
    (
        "커서가 있는 줄이나 선택한 줄을 정렬합니다.",
        "Aligns the line with the cursor, or the selected lines.",
    ),
    ("내보내기", "Export"),
    ("가져오기", "Import"),
    ("캔버스를 JSON 파일로 저장합니다", "Save canvas as JSON"),
    ("JSON 파일에서 캔버스를 불러옵니다", "Load canvas from JSON"),
    ("캔버스를 내보냈습니다.", "Canvas exported."),
    ("캔버스를 가져왔습니다.", "Canvas imported."),
    ("가져오기 실패: {e}", "Import failed: {e}"),
    ("저장된 파일 열기", "Open saved file"),
    ("단축키: Ctrl+O", "Shortcut: Ctrl+O"),
    ("저장된 파일을 열었습니다.", "Opened saved file."),
    ("검색:", "Search:"),
    ("제목·메모 검색", "Search titles & memos"),
    ("메모:", "Memo:"),
    ("파일 추가", "Add files"),
    ("분석할 수 있는 파일", "Files it can analyze"),
    ("모든 파일", "All files"),
    (
        "외 {n}개 — 검색어를 더 입력하세요",
        "{n} more: type more to narrow it down",
    ),
    ("프롬프트가 비어 있습니다", "The prompt is empty"),
    (
        "보낼 이미지가 없습니다. 카드에 이미지를 넣거나 이미지 노드를 연결하세요",
        "No image to send. Add an image to the card or link an image node",
    ),
    ("종료 코드가 0이 아님", "Exit code was not 0"),
    (
        "합칠 입력이 없습니다. 앞 노드를 연결하고 먼저 실행하세요",
        "Nothing to merge. Link a node before this one and run it first",
    ),
    (
        "저장할 입력이 없습니다. 앞 노드를 연결하고 먼저 실행하세요",
        "Nothing to save. Link a node before this one and run it first",
    ),
    ("보낼 글이 없습니다", "No text to send"),
    ("이미지 형식을 알 수 없음", "Unknown image format"),
    (
        "검색 결과가 없습니다. 검색어를 바꿔 보세요",
        "No results. Try different search words",
    ),
    (
        "파일 노드 폴더가 없어 내려받지 않았습니다",
        "No file node folder is set, so nothing was downloaded",
    ),
    (
        "(앞부분 생략 — 전체는 새창으로 보거나 복사하세요)",
        "(start omitted: open in a new window or copy to see it all)",
    ),
    (
        "… (여기는 앞부분만 — 전체는 라이브 결과·출력 창에서 보거나 복사하세요)",
        "… (only the start shows here: see or copy it all in Live results or the output window)",
    ),
    (
        "파일 창이 이미 열려 있습니다.",
        "A file dialog is already open.",
    ),
    ("첨부 빼기", "Remove file"),
    ("첨부 {n}개", "{n} file(s) attached"),
    (
        "첨부는 한 노드에 {n}개까지입니다.",
        "A node takes up to {n} files.",
    ),
    (
        "파일 {n}개를 첨부했습니다. 실행하면 함께 분석합니다.",
        "Attached {n} file(s). They are analyzed when the node runs.",
    ),
    (
        "첨부 '{name}'이(가) 길어 앞 {kept}자만 보냈습니다 (전체 {total}자)",
        "'{name}' is long: sent the first {kept} of {total} characters",
    ),
    (
        "xlsx로 저장한 뒤 첨부하세요",
        "Save it as xlsx, then attach it",
    ),
    (
        "docx로 저장한 뒤 첨부하세요",
        "Save it as docx, then attach it",
    ),
    (
        "pptx로 저장한 뒤 첨부하세요",
        "Save it as pptx, then attach it",
    ),
    (
        "hwpx로 저장한 뒤 첨부하세요",
        "Save it as hwpx, then attach it",
    ),
    (
        "png나 jpg로 저장한 뒤 첨부하세요",
        "Save it as png or jpg, then attach it",
    ),
    (
        "압축을 풀고 파일을 첨부하세요",
        "Unzip it and attach the files",
    ),
    (
        "실행 파일은 첨부할 수 없습니다",
        "Programs can't be attached",
    ),
    ("클릭해서 편집", "Click to edit"),
    (
        "나만 보는 메모 (모델에 보내지 않음)",
        "Private note (never sent to the model)",
    ),
    ("일치하는 노드 없음", "No matches"),
    ("'{}'로 이동했습니다.", "Jumped to '{}'."),
    ("전체 보기로 맞췄습니다.", "Fitted to view."),
    ("정보", "About"),
    ("버전", "Version"),
    (
        "노드형 멀티 프롬프트 캔버스 (Meta Muse API + MCP)",
        "Node-based multi-prompt canvas (Meta Muse API + MCP)",
    ),
    ("라이선스: Apache-2.0", "License: Apache-2.0"),
    ("오픈소스 라이선스 고지", "Third-Party Notices"),
    (
        "크레이트·폰트·라이선스 검색",
        "Search crates, fonts, or licenses",
    ),
    (
        "오픈소스 라이선스 고지문을 클립보드에 복사했습니다.",
        "Copied third-party notices to the clipboard.",
    ),
    (
        "언급된 타사 상표는 호환성 표시용이며 제휴 관계가 아닙니다.",
        "Third-party trademarks indicate compatibility only; no affiliation.",
    ),
    (
        "API 키는 '이 PC에 키 저장'을 켤 때만 디스크에 저장됩니다.",
        "API keys are saved to disk only when 'Remember key on this PC' is on.",
    ),
    (
        "단축키: Ctrl+Enter 실행 · Ctrl+N 노드 · Ctrl+S 저장 · Ctrl+Z 되돌리기 · Esc 전체 취소",
        "Shortcuts: Ctrl+Enter run · Ctrl+N node · Ctrl+S save · Ctrl+Z undo · Esc cancel all",
    ),
    ("이 노드만 실행합니다", "Run only this node"),
    ("진행 중인 작업을 멈춥니다", "Stop the running job"),
    ("MCP 도구 결과를 붙입니다", "Attach an MCP tool result"),
    ("같은 설정으로 복사합니다", "Clone with the same settings"),
    (
        "출력 포트에서 드래그해도 연결됩니다",
        "You can also drag from the output port",
    ),
    ("두 번 누르면 삭제됩니다", "Press twice to delete"),
    ("이전 출력", "Previous"),
    ("이전 닫기", "Hide previous"),
    ("이전 출력:", "Previous:"),
    ("덮어쓰기 전 출력을 봅니다", "Show output before overwrite"),
    ("{}초 전", "{}s ago"),
    ("{}분 전", "{}m ago"),
    ("{}시간 전", "{}h ago"),
    ("{}일 전", "{}d ago"),
    ("저장했습니다.", "Saved."),
    ("아직 노드가 없습니다", "No nodes yet"),
    (
        "버튼을 눌러 첫 프롬프트를 만드세요",
        "Press the button to create your first prompt",
    ),
    ("＋ 첫 노드 만들기", "+ Create first node"),
    ("이미지 노드를 만들었습니다.", "Created an image node."),
    (
        "터미널에서 같은 명령을 직접 실행해 STDIO 응답을 확인하세요.",
        "Run the same command in a terminal to inspect its STDIO.",
    ),
    (
        "연결할 노드의 동그라미에 놓거나 타이틀바를 클릭하세요.",
        "Drop on another node's circle, or click its title bar.",
    ),
    (
        "입력 동그라미를 클릭하거나 타이틀바를 클릭하세요.",
        "Click an input circle or a title bar to complete the link.",
    ),
    (
        "노드 오른쪽 동그라미를 눌러 드래그하면 연결됩니다",
        "Drag from a node's right circle to link nodes",
    ),
    (
        "연결: 동그라미 드래그 · 카드의 → 연결 버튼 · L(선택 연결)",
        "Link: drag a circle · → Link button on card · L (link selection)",
    ),
    (
        "연결할 노드를 2개 이상 선택하세요.",
        "Select 2 or more nodes to link.",
    ),
    ("더 연결할 게 없습니다.", "Nothing more to link."),
    ("{n}개 연결했습니다.", "Linked {n}."),
    ("이미 연결되어 있습니다.", "Already linked."),
    ("기본", "Default"),
    ("제목만 표시 전환", "Toggle title-only view"),
    ("모두 접기", "Collapse all"),
    ("모두 펼치기", "Expand all"),
    ("모든 노드를 접었습니다.", "Collapsed all nodes."),
    ("모든 노드를 펼쳤습니다.", "Expanded all nodes."),
    ("저장 중…", "Saving…"),
    ("저장됨", "Saved"),
    ("저장되지 않은 변경 있음", "Unsaved changes"),
    (
        "드래그: 이동 · 더블클릭: 제목 편집",
        "Drag: move · double-click: rename",
    ),
    ("MCP 연결 필요", "Needs MCP connection"),
    ("이미지:", "Image:"),
    ("이미지 선택", "Choose image"),
    ("이미지 지우기", "Remove image"),
    ("대표 이미지를 설정했습니다.", "Set the node image."),
    ("(이미지를 찾을 수 없음)", "(image not found)"),
    ("보기", "Preview"),
    ("삭제 확인", "Confirm delete"),
    ("한 번 더 누르면 삭제됩니다.", "Press again to delete."),
    ("완료", "Done"),
    ("오류", "Error"),
    ("실행 중…", "Running…"),
    ("▶ 재실행", "▶ Re-run"),
    ("[취소됨] {e}", "[cancelled] {e}"),
    (
        "API 키가 없습니다. 설정에서 키를 입력하세요.",
        "No API key. Enter a key in Settings.",
    ),
    ("네트워크 오류: {e}", "Network error: {e}"),
    ("서버 오류 {code}: {body}", "Server error {code}: {body}"),
    ("응답 해석 실패: {e}", "Failed to parse response: {e}"),
    (
        "제한 시간 초과. 다시 실행하세요.",
        "Timed out. Please run again.",
    ),
    ("취소됨.", "Cancelled."),
    ("MCP 오류: {e}", "MCP error: {e}"),
    (
        "[건너뜀] 연결된 이전 노드가 실패했습니다.",
        "[skipped] a linked earlier node failed.",
    ),
    (
        "노드 '{}' 건너뜀 (이전 실패).",
        "Skipped '{}' (earlier failure).",
    ),
    (
        "전체 실행 완료 (실패 {failed}개). 오른쪽 '결과'에서 모아보세요.",
        "Batch done ({failed} failed). See them together under Results on the right.",
    ),
    (" 다시 실행해 보세요.", " Try again."),
    ("[오류] {e}{hint}", "[error] {e}{hint}"),
    ("기록", "History"),
    ("선택 노드", "Selected node"),
    ("선택 해제", "Deselect"),
    ("ON: 실행함", "ON: will run"),
    ("OFF: 건너뜀", "OFF: skipped"),
    ("너비 {pct}%", "Width {pct}%"),
    ("너비 {w}% · 높이 {h}%", "Width {w}% · Height {h}%"),
    (
        "모서리 드래그: 크기 조절 · 더블클릭: 원래대로",
        "Corner drag: resize · double-click: reset",
    ),
    (
        "가장자리 드래그: 너비 조절 · 더블클릭: 원래대로",
        "Edge drag: width · double-click: reset",
    ),
    (
        "가장자리 드래그: 높이 조절 · 더블클릭: 원래대로",
        "Edge drag: height · double-click: reset",
    ),
    ("연결 {n}개", "{n} links"),
    ("이미지", "Image"),
    ("프롬프트", "Prompt"),
    ("(이미지 불러오는 중…)", "(loading image…)"),
    ("오디오", "Audio"),
    ("음성 → 텍스트", "Speech → text"),
    (" · 녹음 {d} · {cost}", " · recording {d} · {cost}"),
    (
        "소리로 읽을 글 (쓴 그대로 읽음 · 입력이 있으면 선택):",
        "Text to say aloud (word for word · optional with inputs):",
    ),
    (
        "예: 안녕하세요, 오늘의 소식입니다. {{input}}",
        "e.g. Hello, here is today's news. {{input}}",
    ),
    (
        "인식을 도울 낱말 (선택, 한 줄에 하나):",
        "Words to expect (optional, one per line):",
    ),
    ("예: 회의록\n분기 실적", "e.g. minutes\nquarterly results"),
    ("음성 엔진:", "Voice engine:"),
    ("Windows 음성", "Windows voice"),
    ("받아 적기 엔진:", "Transcript engine:"),
    ("녹음 파일", "Recordings"),
    (
        "노드 '{title}' 받아 적는 중… ({engine})",
        "Node '{title}' transcribing… ({engine})",
    ),
    // 12-19 voice
    ("올리는 중", "uploading"),
    ("받아 적는 중", "transcribing"),
    ("동기 처리 중", "processing in one request"),
    ("{m}분 {s}초", "{m}m {s}s"),
    ("{h}시간 {m}분", "{h}h {m}m"),
    (
        "{name}: {engine} 작업 {job}의 결과를 받지 못했습니다 — {e}",
        "{name}: could not get the result of {engine} job {job} — {e}",
    ),
    (
        "연결된 오디오 노드 '{title}'에 소리 파일이 없습니다 — 그 노드를 먼저 실행하세요",
        "The linked audio node '{title}' has no sound file — run that node first",
    ),
    (
        "{name}: 이 WAV 형식(코드 {code})은 나눌 수 없습니다 — 25MB 이하로 줄이거나 RTZR·CLOVA·Gemini 엔진을 쓰세요",
        "{name}: this WAV format (code {code}) cannot be split — make it 25 MB or smaller, or use the RTZR, CLOVA or Gemini engine",
    ),
    ("녹음으로 문서 만들기", "Document from a recording"),
    (
        "음성 → 텍스트 → 회의록 정리 → 워드 저장(문서 폴더) 노드 셋을 연결해 만듭니다",
        "Adds three linked nodes: speech → text → meeting minutes → Word file (Documents folder)",
    ),
    ("녹음 → 텍스트", "Recording → text"),
    ("회의록 정리", "Meeting minutes"),
    ("회의록 저장", "Save the minutes"),
    (
        "녹음으로 문서 만들기: 첫 노드에 녹음 파일을 넣고 실행하세요. 저장은 '시스템 출력'을 켠 뒤 폴더를 승인해야 합니다.",
        "Document from a recording: put a recording on the first node and run. Saving needs 'System output' on and the folder approved.",
    ),
    ("요약", "Summarize"),
    ("영어로 번역", "Translate to EN"),
    ("한국어로 번역", "Translate to KO"),
    ("문장 다듬기", "Polish"),
    ("불릿 정리", "Bullets"),
    ("표로 정리", "Table"),
    ("아이디어 확장", "Expand ideas"),
    ("반박·비판", "Critique"),
    ("질문 만들기", "Questions"),
    ("코드 설명", "Explain code"),
    ("코드 작성", "Write code"),
    ("이메일 작성", "Email"),
    ("SNS 문구", "SNS copy"),
    ("제목 짓기", "Titles"),
    ("키워드 추출", "Keywords"),
    ("실행 계획", "Plan"),
    ("장단점 분석", "Pros & cons"),
    ("쉽게 설명", "Explain simply"),
    (
        "노드 '{title}' {kind} 생성 중…",
        "Generating {kind} for '{title}'…",
    ),
    ("[이미지 저장됨] {path}", "[image saved] {path}"),
    ("[오디오 저장됨] {path}", "[audio saved] {path}"),
    ("오디오를 재생합니다.", "Playing audio."),
    (
        "오디오를 열 수 없습니다: {path}",
        "Cannot open audio: {path}",
    ),
    ("▶ 재생", "▶ Play"),
    ("예약 실행", "Scheduled run"),
    ("예약 켜기", "Enable schedule"),
    ("날짜:", "Date:"),
    ("시간:", "Time:"),
    ("YYYY-MM-DD", "YYYY-MM-DD"),
    ("HH:MM", "HH:MM"),
    ("날짜를 비우면 오늘로 봅니다", "Empty date means today"),
    ("반복:", "Repeat:"),
    ("한 번만", "Once"),
    ("매일", "Daily"),
    ("간격 반복", "Repeat on interval"),
    ("간격:", "Every:"),
    ("시간", "hr"),
    ("분", "min"),
    ("이 노드 예약 켜기", "Enable schedule for this node"),
    ("대기:", "Wait:"),
    ("루프 횟수 (1=한 번만):", "Loop count (1=once):"),
    ("성공하면 중단", "Stop on success"),
    (
        "에러가 아닌 출력이 나오면 루프를 멈춥니다",
        "Stop looping on non-error output",
    ),
    ("출력에 포함되면 중단:", "Stop when output contains:"),
    ("예약 실행: 노드 '{title}'", "Scheduled run: node '{title}'"),
    ("{n}회 실행", "{n} runs done"),
    ("다음 실행: {at}", "Next run: {at}"),
    ("날짜·시간 형식이 틀렸습니다.", "Bad date/time format."),
    ("예약이 꺼져 있습니다.", "Schedule is off."),
    (
        "예약 시각이 되어 전체 실행을 시작합니다.",
        "Scheduled time reached. Starting batch run.",
    ),
    ("▶ 선택 {n}개 실행", "▶ Run {n} selected"),
    (
        "선택한 노드만 실행합니다 (Shift+클릭·Shift+드래그로 선택)",
        "Run only the selected nodes (Shift+click / Shift+drag to select)",
    ),
    (
        "먼저 노드를 선택하세요 (Shift+클릭·Shift+드래그).",
        "Select nodes first (Shift+click / Shift+drag).",
    ),
    (
        "선택한 노드는 실행할 게 없습니다 (OFF·빈 프롬프트·실행 중 제외).",
        "Nothing runnable in the selection (OFF, empty or busy nodes excluded).",
    ),
    (
        "선택 실행 완료. 오른쪽 '결과'에서 모아보세요.",
        "Selected run complete. See them together under Results on the right.",
    ),
    (
        "선택 실행 완료 (실패 {failed}개). 오른쪽 '결과'에서 모아보세요.",
        "Selected run done ({failed} failed). See them together under Results on the right.",
    ),
    ("← 이 노드에 연결", "← Link to this node"),
    ("누르면 바로 연결됩니다", "Click to link immediately"),
    ("편집", "Edit"),
    ("제목을 편집합니다", "Edit the title"),
    ("＋ 추가", "＋ Add"),
    ("＋ 추가 닫기", "＋ Close"),
    ("연결할 노드를 골라 잇습니다", "Pick a node to link"),
    ("전체 끊기", "Unlink all"),
    ("입력 연결을 모두 끊습니다", "Unlink all inputs"),
    ("입력 연결을 모두 끊었습니다.", "Unlinked all inputs."),
    ("× 끊기", "× Unlink"),
    ("'{title}' 연결을 끊습니다.", "Unlink '{title}'."),
    ("더 이을 노드가 없습니다", "No more nodes to link"),
    ("제목으로 찾기", "Find by title"),
    (
        "{n}개 더 있습니다. 제목으로 찾아 좁히세요.",
        "{n} more. Find by title to narrow the list.",
    ),
    ("맞는 노드가 없습니다", "No node matches"),
    (
        "어시스턴트 말투·역할 지시 (선택):",
        "Assistant tone/role instruction (optional):",
    ),
    (
        "예: 너는 친절한 한국어 튜터야.",
        "E.g.: You are a friendly Korean tutor.",
    ),
    ("이 컨텍스트를 지웁니다", "Remove this context"),
    (
        "OFF 상태입니다. 켜야 실행됩니다",
        "This node is OFF. Turn it on to run",
    ),
    ("실행 중입니다", "Running"),
    (
        "설정에서 MCP 서버를 먼저 연결하세요",
        "Connect an MCP server in Settings first",
    ),
    ("크게 보기", "Zoom"),
    (
        "출력을 큰 창으로 봅니다",
        "View the output in a large window",
    ),
    ("맵 크기:", "Map size:"),
    ("양방향으로 연결했습니다.", "Linked both ways."),
    ("설정 따름 ({})", "Follow settings ({})"),
    (
        "이 노드만 다른 AI로 실행합니다. 키·주소는 설정에서 그 공급자에 넣은 값을 씁니다",
        "Runs only this node on another AI. Uses the key and address entered for that provider in Settings",
    ),
    ("AI:", "AI:"),
    ("통과 점수:", "Pass score:"),
    (
        "최고 점수가 이보다 낮으면 입력 노드를 평가 의견과 함께 다시 실행합니다. 0이면 끔",
        "Below this best score the input nodes run again with the judge's feedback. 0 = off",
    ),
    ("재시도:", "Retries:"),
    ("AI 비교", "Compare AIs"),
    (
        "키가 있는 AI마다 복사해 함께 실행하고, 평가 노드가 점수를 매깁니다",
        "Copies this node for every AI with a key, runs them together, and a judge node scores them",
    ),
    (
        "이 노드만 쓰는 AI 공급자",
        "AI provider used by this node only",
    ),
    (
        "노드 '{title}': 평가할 입력이 없습니다. 답을 낸 노드를 연결하세요.",
        "Node '{title}': nothing to judge. Link nodes that have answers.",
    ),
    ("노드 '{title}' 평가 중…", "Judging node '{title}'…"),
    (
        "평가 {score}점 < 통과 {pass}점: {n}개 노드를 의견과 함께 다시 실행합니다 ({round}/{max})",
        "Score {score} < pass {pass}: rerunning {n} nodes with feedback ({round}/{max})",
    ),
    (
        "실행 중인 일괄 작업이 끝난 뒤 다시 시도하세요.",
        "Try again once the running batch ends.",
    ),
    (
        "AI 비교는 프롬프트가 있는 AI 답변 노드에서만 할 수 있습니다.",
        "Compare works only on AI answer nodes that have a prompt.",
    ),
    (
        "AI 비교에는 키가 있는 공급자가 2개 이상 필요합니다 (지금 {n}개). 설정에서 키를 넣으세요.",
        "Compare needs at least 2 providers with a key (now {n}). Add keys in Settings.",
    ),
    ("{} · 평가", "{} · Judge"),
    (
        "AI 비교: {n}개 노드 실행 중",
        "Compare AIs: running {n} nodes",
    ),
    (
        "AI 비교 완료. 평가 노드에서 점수를 보세요.",
        "Compare done. See the scores in the judge node.",
    ),
    (
        "AI 비교 완료 (실패 {failed}개). 평가 노드에서 점수를 보세요.",
        "Compare done ({failed} failed). See the scores in the judge node.",
    ),
    ("평가", "Judge"),
    (
        "평가 기준 (비우면 정확성·완성도·명료성):",
        "Criteria (empty: accuracy, completeness, clarity):",
    ),
    (
        "예: 사실 정확성, 근거 제시, 읽기 쉬움",
        "e.g. factual accuracy, cites evidence, easy to read",
    ),
    ("승인 대기 중", "Waiting for approval"),
    (
        "■ 중지 ({n}개 승인 대기)",
        "■ Stop ({n} waiting for approval)",
    ),
    ("이 실행에 필요한 키", "Keys this run needs"),
    (
        "이 PC 메모리에만 보관합니다. 저장하려면 위에서 그 제공자를 고른 뒤 넣으세요.",
        "Kept in memory on this PC only. To save one, pick that provider above and enter it there.",
    ),
    ("지울까요?", "Delete?"),
    ("승인 대기 {n}개 — 보기", "{n} waiting for approval — show"),
    (
        "사람의 승인을 기다리는 노드로 이동합니다. 승인하기 전에는 뒤 노드가 실행되지 않습니다.",
        "Goes to the node waiting for a person's approval. The nodes after it do not run until it is approved.",
    ),
    (
        "고친 글이 다음 노드로 갑니다",
        "The edited text goes to the next node",
    ),
    ("승인", "Approve"),
    ("거절", "Reject"),
    (
        "거절하면 뒤 노드는 실행되지 않습니다",
        "Rejecting skips the nodes after this one",
    ),
    (
        "가지: {names} — 연결선 우클릭으로 가지를 고르세요",
        "Branches: {names} — right-click a link to pick its branch",
    ),
    ("선택된 가지: {b}", "Picked branch: {b}"),
    ("분기 제외", "Branch not taken"),
    (
        "앞 조건 분기가 다른 가지를 골라 실행하지 않았습니다 (실패 아님)",
        "The branch before this picked another way, so this did not run (not a failure)",
    ),
    (
        "노드 '{title}': 승인을 기다립니다.",
        "Node '{title}': waiting for approval.",
    ),
    (
        "승인 대기: {title} — 앱에서 승인하거나 거절하세요.",
        "Approval needed: {title} — approve or reject it in the app.",
    ),
    ("사람이 거절했습니다.", "Rejected by a person."),
    (
        "노드 '{}': 선택되지 않은 가지라 건너뜁니다.",
        "Node '{}': on a branch that was not picked, left out.",
    ),
    (
        "이 연결은 '{b}' 가지일 때만 전달합니다.",
        "This link delivers only on branch '{b}'.",
    ),
    (
        "이 연결은 가지와 상관없이 전달합니다.",
        "This link always delivers.",
    ),
    ("가지: 항상 전달", "Branch: always"),
    ("가지: {b}", "Branch: {b}"),
    (
        "이 가지가 선택될 때만 대상 노드가 실행됩니다",
        "The target runs only when this branch is picked",
    ),
    ("조건 분기", "Branch"),
    ("사람 승인", "Approval"),
    (
        "가지 규칙 (한 줄에 하나 — 이름: 조건):",
        "Branch rules (one per line — name: condition):",
    ),
    (
        "승인하는 사람에게 보일 안내 (선택):",
        "Note for the approver (optional):",
    ),
    (
        "예: 긍정: 좋아\n오류: /error|실패/\n높음: score >= 8\n기타: *",
        "e.g. positive: great\nerror: /error|fail/\nhigh: score >= 8\nother: *",
    ),
    (
        "예: 고객에게 보내기 전에 금액을 확인하세요",
        "e.g. Check the amounts before it goes to the customer",
    ),
    (
        "노드 '{title}': 반복할 항목이 없습니다. 목록을 내는 노드를 연결하세요.",
        "Node '{title}': no items to map. Link a node that outputs a list.",
    ),
    (
        "노드 '{title}': 항목 {n}개 — 반복은 한 번에 {max}개까지입니다.",
        "Node '{title}': {n} items — a map runs up to {max} at a time.",
    ),
    (
        "노드 '{title}' 반복 {done}/{n}",
        "Node '{title}' map {done}/{n}",
    ),
    ("노드 '{title}' 반복 0/{n}", "Node '{title}' map 0/{n}"),
    ("반복", "Map"),
    (
        "항목마다 실행할 프롬프트 ({{item}}·{{index}}):",
        "Prompt per item ({{item}}·{{index}}):",
    ),
    (
        "예: {{item}}을 한 문장으로 소개하세요",
        "e.g. Introduce {{item}} in one sentence",
    ),
    (
        "DeepSeek 할인 시간에만 실행",
        "Run only in DeepSeek discount hours",
    ),
    (
        "평일 10–13시·15–19시(한국 시간) 피크를 피해 반값 시간으로 미룹니다. 중국 공휴일은 반영하지 않습니다",
        "Moves runs out of the weekday peaks (10–13 and 15–19 KST) to the half-price hours. Chinese public holidays are not counted",
    ),
    (
        "AI가 답하기 전에 얼마나 깊이 생각할지 정합니다. 낮추면 빠르고 싸지만 얕아집니다. low에서 DeepSeek과 이 PC의 AI(Ollama)는 생각하지 않고 바로 답합니다. Meta는 이 설정을 쓰지 않습니다",
        "How deeply the AI thinks before it answers. Lower is faster and cheaper, but shallower. At low, DeepSeek and this PC's AI (Ollama) answer without thinking. Meta does not use this setting",
    ),
    ("Claude 프롬프트 캐시", "Claude prompt cache"),
    (
        "같은 지시·자료를 되풀이하는 체인·배치에서 입력 비용을 줄입니다. 짧은 프롬프트는 캐시되지 않습니다 — 카드의 토큰 표시에서 '캐시 읽기'로 확인하세요",
        "Cuts input cost in chains and batches that repeat the same instructions and data. Short prompts are not cached — check 'cache read' in the card's token info",
    ),
    (
        "대기 (90 · 5m · 2h · 14:30 · 할인):",
        "Wait (90 · 5m · 2h · 14:30 · offpeak):",
    ),
    ("MCP 서버 (stdio·HTTP)", "MCP servers (stdio·HTTP)"),
    (
        "명령 대신 https:// 주소를 넣으면 원격 서버(Streamable HTTP)로 연결합니다. 토큰은 이 PC 사용자 암호화로 저장되고 내보내기에서 빠집니다.",
        "Put an https:// address instead of a command to reach a remote server (Streamable HTTP). Tokens are saved encrypted for this PC's user and left out of exports.",
    ),
    (
        "에이전트가 파괴적 도구도 쓰게 허용",
        "Let the agent use destructive tools",
    ),
    (
        "읽기 전용으로 표시되지 않은 도구(삭제·변경, 표시가 없는 도구 포함)입니다. 끄면 에이전트 목록에서 빠지고 호출도 거부됩니다",
        "Tools not marked read-only (delete/change, including tools with no marks). Off: they are left out of the agent's list and refused if called",
    ),
    ("선택", "optional"),
    ("⚠ 파괴적", "⚠ destructive"),
    (
        "서버가 삭제·변경하는 도구로 표시했습니다",
        "The server marks this tool as deleting or changing things",
    ),
    ("이 캔버스를 MCP 서버로", "This canvas as an MCP server"),
    (
        "켜기 (이 PC 안에서만 · 토큰 필요)",
        "On (this PC only · token required)",
    ),
    (
        "Claude Code 같은 외부 에이전트가 노드 목록을 보고, 출력을 읽고, 노드를 실행할 수 있습니다",
        "Outside agents such as Claude Code can list the nodes, read outputs and run nodes",
    ),
    ("포트", "Port"),
    ("주소:", "Address:"),
    ("토큰 복사", "Copy token"),
    ("토큰을 복사했습니다.", "Token copied."),
    ("Claude Code 연결 명령 복사", "Copy Claude Code command"),
    (
        "토큰이 들어 있습니다. 다른 사람과 공유하지 마세요",
        "It contains the token. Do not share it",
    ),
    ("연결 명령을 복사했습니다.", "Command copied."),
    ("토큰 새로 만들기", "New token"),
    (
        "이전 토큰으로 연결한 에이전트는 다시 연결해야 합니다",
        "Agents connected with the old token must connect again",
    ),
    (
        "HTTP 요청 노드도 같은 내부망 규칙을 따릅니다. 비밀 값은 {{env:SYMPHONY_이름}} 환경 변수로 넣으세요.",
        "HTTP request nodes follow the same intranet rule. Put secrets in {{env:SYMPHONY_NAME}} environment variables.",
    ),
    ("파일 노드 폴더", "File node folder"),
    ("시스템 출력", "System output"),
    ("시스템 출력 노드 허용", "Allow system output nodes"),
    (
        "저장할 파일 (문장이나 경로, 한 줄에 하나):",
        "Files to save (a sentence or a path, one per line):",
    ),
    (
        "예: 바탕화면에 회의록을 워드와 PDF로 저장해줘",
        "e.g. save report as word and pdf to desktop",
    ),
    ("저장 위치: {path}", "Save to: {path}"),
    (
        "켜면 시스템 출력 노드가 입력을 이 PC의 바탕화면·문서·다운로드나 지정한 경로에 파일로 저장합니다. 워드·엑셀·파워포인트·PDF·한글·웹페이지·CSV·JSON 등 이름의 형식대로 만듭니다. 처음 쓰는 폴더는 실행 때 승인을 받습니다.",
        "When on, system output nodes save their input as a file on this PC's Desktop, Documents, Downloads or a path you give, in the format its name asks for: Word, Excel, PowerPoint, PDF, Hanword, web page, CSV, JSON and more. A folder used for the first time asks for approval when the node runs.",
    ),
    (
        "기존 파일은 덮어쓰지 않습니다. 실행 파일 형식, 시작프로그램 폴더, 네트워크 경로는 막습니다.",
        "Existing files are never replaced. Executable file types, Startup folders and network paths are blocked.",
    ),
    (
        "승인한 폴더 (다음부터 묻지 않음):",
        "Approved folders (not asked again):",
    ),
    ("승인 취소", "Revoke"),
    (
        "묻지 않고 바로 저장 (자동 승인)",
        "Save without asking (auto-approve)",
    ),
    (
        "켜면 어느 폴더든 승인 없이 저장합니다. 다른 사람이 만든 캔버스를 실행할 때는 꺼 두세요. 막는 항목과 덮어쓰기 금지는 그대로입니다.",
        "When on, any folder is saved to without approval. Turn this off before running a canvas made by someone else. The blocked items and the no-replace rule still apply.",
    ),
    ("(꺼짐 — 폴더를 고르세요)", "(off — pick a folder)"),
    ("폴더 선택", "Pick folder"),
    ("끄기", "Turn off"),
    (
        "파일 읽기·저장 노드는 이 폴더 안만 씁니다. 저장은 기존 파일을 덮어쓰지 않고 새 이름을 붙입니다.",
        "File read/save nodes only use this folder. Saving never overwrites: a new name is used.",
    ),
    ("파일 읽기", "Read file"),
    ("파일 저장", "Save file"),
    ("HTTP 요청", "HTTP request"),
    ("알림 보내기", "Send alert"),
    (
        "읽을 파일 (허용 폴더 안, 한 줄에 하나):",
        "Files to read (inside the folder, one per line):",
    ),
    (
        "저장할 파일 이름 (허용 폴더 안):",
        "File name to save (inside the folder):",
    ),
    (
        "요청 (메서드 주소 · 헤더 · 빈 줄 · 본문):",
        "Request (method URL · headers · blank line · body):",
    ),
    (
        "알림 글 (비우면 입력 그대로, {{input}} 사용 가능):",
        "Alert text (empty: the input as is; {{input}} works):",
    ),
    ("예: 보고서/초안.md", "e.g. reports/draft.md"),
    ("예: 결과/요약.md", "e.g. results/summary.md"),
    (
        "예: POST https://hooks.example.com/x\nAuthorization: Bearer {{env:SYMPHONY_TOKEN}}\n\n{\"text\": \"{{input}}\"}",
        "e.g. POST https://hooks.example.com/x\nAuthorization: Bearer {{env:SYMPHONY_TOKEN}}\n\n{\"text\": \"{{input}}\"}",
    ),
    (
        "예: 오늘 요약: {{input}}",
        "e.g. Today's summary: {{input}}",
    ),
    ("이미지도 보내기 (비전)", "Send images too (vision)"),
    ("글 보기", "Text view"),
    ("표 보기", "Table view"),
    (
        "보고서 전체를 표로 정리해 보여 줍니다.",
        "Shows the whole report laid out as tables.",
    ),
    ("종류", "Kind"),
    ("대상", "Subject"),
    ("근거", "Grounding"),
    ("개요", "Overview"),
    ("항목", "Section"),
    ("내용", "Content"),
    ("날짜", "Date"),
    ("주소", "Address"),
    ("디자인 편집", "Edit design"),
    (
        "디자인 26종 중 고르고, 색·제목 띠·서체·크기·여백을 고칩니다. Word·PDF·웹 페이지에도 그대로 씁니다.",
        "Pick one of 26 designs and change its colours, title band, typeface, sizes and spacing. Word, PDF and web page files use it too.",
    ),
    ("편집됨", "edited"),
    ("디자인", "Design"),
    ("제목 띠 모양", "Title band"),
    ("서체 (파일)", "Typeface (files)"),
    ("줄무늬", "Stripes"),
    ("처음 디자인으로", "Back to the design"),
    (
        "고친 것을 버리고 고른 디자인으로 돌아갑니다.",
        "Drops the changes and goes back to the picked design.",
    ),
    ("앱 테마 따르기", "Follow the app theme"),
    ("채운 띠", "Filled band"),
    ("옆 막대", "Side bar"),
    ("고딕", "Sans"),
    ("명조", "Serif"),
    ("제목 띠", "Title band colour"),
    ("제목 글자", "Title text"),
    ("머리줄", "Header row"),
    ("머리줄 글자", "Header text"),
    ("항목 칸", "Section cells"),
    ("강조 표시", "Accent marks"),
    ("경고 칸", "Warning cells"),
    ("본문 글자", "Body text"),
    ("모서리 둥글기", "Corner rounding"),
    ("제목 크기 (pt)", "Title size (pt)"),
    ("본문 크기 (pt)", "Body size (pt)"),
    ("칸 여백", "Cell spacing"),
    ("코퍼릿 블루", "Corporate Blue"),
    ("이그제큐티브 네이비", "Executive Navy"),
    ("미드나잇 골드", "Midnight Gold"),
    ("에메랄드 파이낸스", "Emerald Finance"),
    ("버건디 클래식", "Burgundy Classic"),
    ("슬레이트 미니멀", "Slate Minimal"),
    ("그래파이트 모노", "Graphite Mono"),
    ("오션 틸", "Ocean Teal"),
    ("로열 퍼플", "Royal Purple"),
    ("선셋 코랄", "Sunset Coral"),
    ("포레스트", "Forest"),
    ("차콜 오렌지", "Charcoal Orange"),
    ("아이보리 클래식", "Ivory Classic"),
    ("노르딕 프로스트", "Nordic Frost"),
    ("로즈 골드", "Rose Gold"),
    ("사파이어", "Sapphire"),
    ("코퍼", "Copper"),
    ("올리브", "Olive"),
    ("인디고 테크", "Indigo Tech"),
    ("크림슨", "Crimson"),
    ("샌드 베이지", "Sand Beige"),
    ("아틱 시안", "Arctic Cyan"),
    ("플럼", "Plum"),
    ("스틸 블루", "Steel Blue"),
    ("모노 에디토리얼", "Mono Editorial"),
    ("민트 프레시", "Mint Fresh"),
    ("AI 분석 결과", "AI analysis results"),
    ("답 {n}개", "{n} answers"),
    (
        "오른쪽 패널의 AI 버튼(보고서·요약·인사이트)을 누르면 결과가 여기에 나옵니다.",
        "Results appear here when you press an AI button (report, summary, insight) in the right panel.",
    ),
    ("AI 분석 중…", "AI analysis running…"),
    ("AI 답 {n}개", "{n} AI answers"),
    ("AI 결과 창 앞으로", "Bring AI window forward"),
    ("AI 결과 창 열기", "Open AI results window"),
    (
        "보고서·요약 결과를 새 창에서 보고 Word·텍스트로 저장합니다.",
        "See report and summary results in a new window and save them as Word or text.",
    ),
    ("Word로 저장", "Save as Word"),
    (
        "이 답을 Word 문서(.docx)로 저장합니다.",
        "Saves this answer as a Word document (.docx).",
    ),
    ("텍스트로 저장", "Save as text"),
    (
        "이 답을 텍스트 파일(.txt)로 저장합니다.",
        "Saves this answer as a text file (.txt).",
    ),
    (
        "노드 '{title}': 하위 캔버스를 읽지 못했습니다 — {e}",
        "Node '{title}': could not read the sub-canvas — {e}",
    ),
    (
        "노드 '{title}' 하위 캔버스 {done}/{n}",
        "Node '{title}' sub-canvas {done}/{n}",
    ),
    (
        "노드 '{title}' 하위 캔버스 실행 중…",
        "Running node '{title}' sub-canvas…",
    ),
    ("하위 캔버스", "Sub-canvas"),
    ("캔버스 파일 경로 (.json):", "Canvas file path (.json):"),
    (
        "예: C:\\작업\\요약 파이프라인.json",
        "e.g. C:\\work\\summary pipeline.json",
    ),
    ("내 프리셋", "My presets"),
    ("프리셋으로 저장", "Save as preset"),
    (
        "이 지시를 노드 제목으로 저장해 다른 노드에 씁니다",
        "Saves this instruction under the node's title for other nodes",
    ),
    ("프리셋 '{name}'을 저장했습니다.", "Saved preset '{name}'."),
    (
        "노드의 '프리셋으로 저장'으로 역할 지시를 모아 두면 다른 노드에 한 번에 넣을 수 있습니다.",
        "Collect role instructions with a node's 'Save as preset' and put them on other nodes in one click.",
    ),
    ("AI 내장 검색", "AI built-in search"),
    (
        "질문 (AI 공급자의 웹 검색으로 답합니다):",
        "Question (answered with the AI provider's own web search):",
    ),
    (
        "비우면 꺼집니다. 노드 실행마다 스팬 하나(모델·토큰·시간, GenAI 규약)를 보냅니다. 프롬프트와 출력은 보내지 않습니다.",
        "Empty turns it off. Each node run sends one span (model, tokens, time; GenAI conventions). Prompts and outputs are not sent.",
    ),
    ("OpenTelemetry", "OpenTelemetry"),
    ("스킬:", "Skills:"),
    (
        "누르면 이 노드에서 뺍니다",
        "Click to remove it from this node",
    ),
    ("+ 스킬", "+ Skill"),
    (
        "설정 → MCP 연결 → 스킬에서 승인하세요",
        "Approve skills in Settings → MCP → Skills",
    ),
    (
        "Claude가 코드 실행 샌드박스에서 돌리는 스킬(pptx·xlsx·docx·pdf 또는 올린 스킬). 만든 파일은 파일 노드 폴더에 저장됩니다",
        "Skills Claude runs in its code-execution sandbox (pptx, xlsx, docx, pdf or uploaded ones). Files they make are saved to the file-node folder",
    ),
    ("스킬 A/B", "Skill A/B"),
    (
        "스킬 있음/없음으로 함께 실행하고 평가 노드가 점수를 매깁니다 (결과는 benchmark.json)",
        "Runs with and without the skills side by side; a judge node scores them (result in benchmark.json)",
    ),
    ("스킬 초안", "Skill draft"),
    (
        "우승 답과 평가 기준으로 SKILL.md 초안을 만듭니다 (승인 전에는 쓰이지 않음)",
        "Drafts a SKILL.md from the winning answer and the criteria (not used until approved)",
    ),
    ("스킬 (Agent Skills)", "Skills (Agent Skills)"),
    (
        "SKILL.md 폴더입니다. 승인한 스킬만 노드에 붙고, 파일이 하나라도 바뀌면 다시 승인해야 합니다. 스크립트는 이 PC에서 실행하지 않습니다.",
        "SKILL.md folders. Only approved skills go on nodes, and any changed file needs a new approval. Scripts never run on this PC.",
    ),
    ("~/.agents/skills 읽기", "Read ~/.agents/skills"),
    ("~/.claude/skills 읽기", "Read ~/.claude/skills"),
    ("폴더 추가", "Add folder"),
    ("다시 찾기", "Rescan"),
    ("앱 스킬 폴더 열기", "Open app skills folder"),
    ("찾은 스킬이 없습니다.", "No skills found."),
    ("스크립트형", "needs scripts"),
    ("코디네이터형", "coordinator"),
    ("다른 제품용", "other product"),
    (
        "fork: 캔버스로 펼쳐 쓰세요",
        "fork: spread it into a canvas",
    ),
    ("캔버스 스킬", "canvas skill"),
    ("초안", "draft"),
    ("승인됨", "approved"),
    ("철회", "Revoke"),
    ("바뀜 — 다시 승인", "Changed — approve again"),
    ("캔버스로 펼치기", "Spread into canvas"),
    ("하위 캔버스로 넣기", "Add as sub-canvas"),
    ("트리거 평가", "Trigger eval"),
    ("올리기 확인", "Confirm upload"),
    ("Claude에 올리기", "Upload to Claude"),
    (
        "Claude 워크스페이스에 올립니다. 같은 워크스페이스의 모든 API 키가 읽고 지울 수 있습니다",
        "Uploads to the Claude workspace. Every API key of that workspace can read and delete it",
    ),
    ("스킬 이름", "Skill name"),
    (
        "선택한 노드를 스킬로 저장",
        "Save selected nodes as a skill",
    ),
    (
        "선택이 없으면 캔버스 전체를 SKILL.md + assets/canvas.json으로 저장합니다",
        "Without a selection the whole canvas is saved as SKILL.md + assets/canvas.json",
    ),
    ("한 번 더 누르면 올립니다.", "Click again to upload."),
    (
        "유료 호출 약 {n}번 · {usd}. 시작하려면 한 번 더 누르세요.",
        "About {n} paid calls · {usd}. Press again to start.",
    ),
    ("스킬로 저장했습니다: {dir}", "Saved as a skill: {dir}"),
    (
        "노드 '{title}': 샌드박스 스킬은 Claude 노드에서만 됩니다.",
        "Node '{title}': sandbox skills work only on Claude nodes.",
    ),
    (
        "샌드박스 스킬 '{name}'을 모릅니다: pptx·xlsx·docx·pdf이거나 설정 → 스킬에서 Claude에 올린 스킬이어야 합니다.",
        "Unknown sandbox skill '{name}': use pptx, xlsx, docx, pdf or a skill uploaded to Claude in Settings → Skills.",
    ),
    (
        "노드 '{title}' Claude 샌드박스에서 실행 중…",
        "Running node '{title}' in the Claude sandbox…",
    ),
    (
        "스킬 '{name}'을 찾을 수 없습니다",
        "Skill '{name}' was not found",
    ),
    (
        "스킬 '{name}'이 승인되지 않았거나 승인 뒤에 바뀌었습니다. 설정 → 스킬에서 승인하세요",
        "Skill '{name}' is not approved or changed after approval. Approve it in Settings → Skills",
    ),
    (
        "스킬 '{name}'은 스크립트를 실행해야 해서 노드에 붙일 수 없습니다 (Claude 샌드박스 스킬로 쓰세요)",
        "Skill '{name}' needs to run scripts, so it cannot go on a node (use it as a Claude sandbox skill)",
    ),
    (
        "스킬 '{name}'은 다른 제품용입니다 ({compat})",
        "Skill '{name}' is for another product ({compat})",
    ),
    (
        "스킬 '{name}'은 승인된 지침형 스킬이어야 합니다.",
        "Skill '{name}' must be an approved instruction skill.",
    ),
    ("내보낼 노드가 없습니다.", "No nodes to export."),
    (
        "승인된 캔버스 스킬만 하위 캔버스로 넣을 수 있습니다.",
        "Only approved canvas skills can be added as a sub-canvas.",
    ),
    (
        "스킬 A/B는 스킬이 붙은 노드에서만 할 수 있습니다.",
        "Skill A/B works only on nodes with skills.",
    ),
    ("{} · 스킬 없음", "{} · without skill"),
    ("{} · 스킬 있음", "{} · with skill"),
    ("{} · 스킬 평가", "{} · skill judge"),
    ("과제 달성, 정확성, 명료성", "task done, accuracy, clarity"),
    (
        "스킬 '{skill}': 있음 {with}점 · 없음 {without}점 (차이 {delta:+})",
        "Skill '{skill}': with {with} · without {without} (delta {delta:+})",
    ),
    (
        "스킬 '{skill}': 평가 점수를 읽지 못했습니다",
        "Skill '{skill}': could not read the scores",
    ),
    (
        "다른 스킬 작업이 진행 중입니다.",
        "Another skill job is running.",
    ),
    ("먼저 평가 노드를 실행하세요.", "Run the judge node first."),
    ("스킬 초안을 만드는 중…", "Drafting a skill…"),
    (
        "스킬 초안을 저장했습니다(승인 전): {dir}",
        "Saved a skill draft (not approved): {dir}",
    ),
    (
        "트리거 평가 '{name}': {report}",
        "Trigger eval '{name}': {report}",
    ),
    (
        "Claude에 올렸습니다: {name} → {id}",
        "Uploaded to Claude: {name} → {id}",
    ),
    ("스킬 작업 실패: {e}", "Skill job failed: {e}"),
    (
        "서버 스킬 '{name}'을 읽었습니다.",
        "Read server skill '{name}'.",
    ),
    (
        "서버 스킬 '{name}'을 쓸 수 없습니다: {e}",
        "Cannot use server skill '{name}': {e}",
    ),
    (
        "트리거 평가에는 evals/eval_queries.json([{query, should_trigger}])이 필요합니다.",
        "Trigger eval needs evals/eval_queries.json ([{query, should_trigger}]).",
    ),
    (
        "트리거 평가는 네이티브 도구 호출이 되는 공급자(Claude·Gemini·DeepSeek)에서만 됩니다.",
        "Trigger eval works only with native tool calling (Claude, Gemini, DeepSeek).",
    ),
    ("트리거 평가 중…", "Running trigger eval…"),
    (
        "승인된 폴더 스킬만 올릴 수 있습니다.",
        "Only approved folder skills can be uploaded.",
    ),
    (
        "이름에 anthropic·claude가 들어간 스킬은 Claude에 올릴 수 없습니다.",
        "Skills named with anthropic or claude cannot be uploaded to Claude.",
    ),
    ("Claude에 올리는 중…", "Uploading to Claude…"),
    (
        "에이전트는 연결된 MCP 서버나 승인된 스킬이 필요합니다.",
        "An agent needs a connected MCP server or an approved skill.",
    ),
    ("오류 시", "on error"),
    ("재시도 {n}초", "retry in {n}s"),
    (
        "일시적인 오류라 잠시 뒤 자동으로 다시 시도합니다",
        "A passing error: it tries again by itself shortly",
    ),
    (
        "바뀐 것이 없어 지난 답을 다시 썼습니다",
        "Nothing changed, so the last answer was reused",
    ),
    ("뒤 노드까지 실행", "Also run the nodes after it"),
    (
        "예약 시각마다 이 노드와 그 뒤에 연결된 노드를 함께 실행합니다",
        "Each scheduled time runs this node and the nodes linked after it",
    ),
    ("▶ 여기부터 아래로", "▶ From here down"),
    (
        "이 노드와 그 뒤 노드를 실행합니다",
        "Runs this node and the nodes after it",
    ),
    ("▶ 여기까지", "▶ Up to here"),
    (
        "앞 노드들부터 이 노드까지 실행합니다",
        "Runs the nodes before this one, then this one",
    ),
    ("건너뛰기", "Skip"),
    ("답한 입력만으로 실행", "Run on the inputs that answered"),
    (
        "실패 내용까지 받아 실행",
        "Run with the failure notices too",
    ),
    (
        "[오류] 실행 변수 '{name}'가 없습니다. 메뉴 → 실행 → 실행 변수에서 만드세요.",
        "[error] There is no run variable '{name}'. Add it in Menu → Run → Run variables.",
    ),
    ("중단됨", "Interrupted"),
    ("입력 실패", "On fail"),
    (
        "입력 노드가 실패했을 때: 건너뜀(기본) · 답한 입력만으로 실행 · 실패 내용까지 받아 실행",
        "When an input node failed: skip (default) · run on the inputs that answered · run with the failure notices too",
    ),
    ("재시도", "Retries"),
    ("회", "×"),
    (
        "요청 한도(429)·서버 오류·네트워크·시간 초과일 때 잠시 기다렸다가 다시 시도합니다. 파일 쓰기·전송·POST처럼 두 번 하면 안 되는 노드는 기본 0회",
        "On a rate limit (429), server error, network error or time-out it waits a little and tries again. Nodes that must not act twice (file writes, sending, POST) default to 0",
    ),
    ("제한 시간", "Time limit"),
    ("설정 따름", "From settings"),
    (
        "이 노드만의 제한 시간(초). 0이면 설정의 값을 씁니다",
        "This node's own time limit in seconds. 0 uses the one in settings",
    ),
    (
        "파일이 바뀌면 실행 (뒤 노드까지)",
        "Run when the files change (and the nodes after it)",
    ),
    (
        "읽는 파일의 크기나 수정 시각이 바뀌면 이 노드와 그 뒤 노드를 실행합니다 (몇 초마다 확인)",
        "When a file it reads changes size or time, runs this node and the nodes after it (checked every few seconds)",
    ),
    ("일괄 실행", "Batch runs"),
    ("동시 실행 상한", "Run at once, at most"),
    (
        "모델·웹·프로세스처럼 밖으로 나가는 작업을 한 번에 몇 개까지 돌릴지 (템플릿 같은 로컬 단계와 데모는 세지 않음)",
        "How many jobs that go out (models, web, processes) a batch runs at once (local steps like templates and the demo do not count)",
    ),
    ("AI 공급자별", "per AI provider"),
    (
        "공급자 하나에 동시에 보내는 요청 수 (요청 한도 429를 피함)",
        "Requests sent to one provider at once (keeps clear of 429 rate limits)",
    ),
    (
        "바뀐 것만 실행 (같은 입력이면 지난 답 재사용)",
        "Run only what changed (reuse the last answer for the same input)",
    ),
    (
        "프롬프트·모델·입력·첨부가 지난 성공 실행과 같으면 다시 부르지 않습니다. 웹·파일·에이전트·전송 노드는 항상 실행하고, 노드를 직접 실행하면 항상 새로 부릅니다",
        "When prompt, model, inputs and attachments are the same as the last good run, it does not call again. Web, file, agent and sending nodes always run, and running a node yourself always calls anew",
    ),
    ("실행당 비용 상한 $", "Spend per run, at most $"),
    ("토큰 상한", "Token limit"),
    (
        "0이면 제한 없음. 상한에 닿으면 남은 유료 노드를 건너뜁니다 (가격을 모르는 모델은 토큰 상한으로만 막힘).",
        "0 means no limit. At the limit the paid nodes left are skipped (a model without a known price is held only by the token limit).",
    ),
    ("실행 기록 보관", "Keep run records"),
    (
        "최근 실행을 몇 개까지 남길지. 0이면 기록하지 않고, 앱이 꺼진 실행도 이어서 할 수 없습니다",
        "How many recent runs to keep. 0 writes none, and a run the app closed during cannot be taken up again",
    ),
    ("개 (0 = 끔)", "(0 = off)"),
    ("▶ 실패한 것만 다시 ({n})", "▶ Run the failed again ({n})"),
    (
        "직전 실행에서 실패·건너뜀·중단된 노드만 다시 실행합니다 (성공한 앞 노드의 답을 그대로 씀)",
        "Runs again only the nodes the last run failed, skipped or stopped (the good answers before them are used as they are)",
    ),
    ("실행 기록", "Run records"),
    (
        "지난 실행의 결과·비용을 보고 되돌립니다",
        "See past runs' results and cost, and put them back",
    ),
    ("실행 변수 ({n})", "Run variables ({n})"),
    (
        "프롬프트의 {{var.이름}}을 실행할 때 채웁니다",
        "Fills {{var.name}} in prompts when a run starts",
    ),
    (
        "{when}에 시작한 실행이 끝나지 않았습니다 ({done}/{n} 완료).",
        "The run started {when} did not finish ({done}/{n} done).",
    ),
    ("중단된 실행", "Interrupted run"),
    (
        "이어서 하면 끝난 노드의 답은 두고 나머지만 실행합니다. 꺼질 때 파일을 쓰거나 보내던 노드는 다시 하지 않고 '결과 모름'으로 남깁니다.",
        "Going on keeps the answers of the finished nodes and runs the rest. A node that was writing or sending when the app went away is not repeated; it is left as 'result unknown'.",
    ),
    ("이어서 실행", "Go on"),
    ("실행 변수", "Run variables"),
    (
        "프롬프트·역할 지시에 {{var.이름}}으로 쓰면 실행할 때 값이 들어갑니다. 앞 노드의 출력 안에 있는 {{var.…}}은 채우지 않습니다.",
        "Write {{var.name}} in a prompt or instructions and the value goes in when a run starts. A {{var.…}} inside an earlier node's output is not filled.",
    ),
    (
        "변수는 캔버스와 함께 저장됩니다. 이름에 key·token·secret이 들어가면 내보낼 때 값을 지웁니다.",
        "Variables are saved with the canvas. A name with key, token or secret in it has its value removed on export.",
    ),
    ("값", "Value"),
    ("＋ 변수 추가", "＋ Add variable"),
    (
        "빨간 이름은 쓸 수 없습니다 (글자·숫자·_·-·. 만, 띄어쓰기 없이).",
        "A red name cannot be used (letters, digits, _ - . only, no spaces).",
    ),
    (
        "설정에서 실행 기록 보관이 꺼져 있습니다.",
        "Keeping run records is off in settings.",
    ),
    ("{n}개", "{n}"),
    ("새로 고침", "Refresh"),
    ("아직 기록된 실행이 없습니다.", "No runs recorded yet."),
    (" · 실패 {n}", " · {n} failed"),
    ("왼쪽에서 실행을 고르세요.", "Pick a run on the left."),
    ("이 실행의 답으로 되돌리기", "Put this run's answers back"),
    (
        "같은 노드(번호·제목)에 이 실행의 출력을 다시 넣습니다. Ctrl+Z로 취소할 수 있습니다",
        "Puts this run's outputs back on the same nodes (number and title). Ctrl+Z undoes it",
    ),
    ("재사용", "reused"),
    ("실패", "failed"),
    (" · 재시도 {n}", " · {n} retries"),
    (" · 지난 실행과 다름", " · differs from the run before"),
    (
        "실행 기록에서 노드 {n}개의 답을 되돌렸습니다.",
        "Put back the answers of {n} nodes from the run record.",
    ),
    (
        "이 연결은 앞 노드가 실패했을 때만 전달합니다 (오류 처리 경로).",
        "This link delivers only when the earlier node failed (an error path).",
    ),
    (
        "이 연결은 다시 보통 연결입니다.",
        "This link is a plain one again.",
    ),
    (
        "실패했을 때만 전달 (오류 처리)",
        "Deliver only on failure (error handling)",
    ),
    (
        "앞 노드가 실패하면 이 연결로 오류 내용을 넘기고 대상 노드를 실행합니다. 성공하면 대상은 건너뜁니다",
        "When the earlier node fails, this link passes the error on and runs the target node. On success the target is skipped",
    ),
    (
        "켜진 노드를 전부 동시에 실행 (승인·분기·대기·평가와 그 뒤 노드는 입력을 기다림)",
        "Runs every node that is on at once (approvals, branches, waits, judges and the nodes after them wait for their inputs)",
    ),
    ("재시도 대기", "Waiting to retry"),
    ("재사용됨", "Reused"),
    ("실행 정책", "How it runs"),
    (
        "노드 '{title}': {e} — {secs}초 뒤 다시 시도합니다 ({n}/{max})",
        "Node '{title}': {e} — trying again in {secs}s ({n}/{max})",
    ),
    (" (자동 재시도 {n}회 뒤)", " (after {n} automatic retries)"),
    ("[거절됨] {e}", "[rejected] {e}"),
    (
        "[건너뜀] 앞 노드에서 사람이 거절했습니다.",
        "[skipped] a person rejected an earlier node.",
    ),
    ("거절 {n}개", "{n} rejected"),
    ("재사용 {n}개", "{n} reused"),
    (
        "[건너뜀] 이번 실행의 비용 상한(${cap})에 닿았습니다 (사용 ${spent}).",
        "[skipped] this run reached its spending limit (${cap}; spent ${spent}).",
    ),
    (
        "[건너뜀] 이번 실행의 토큰 상한({cap})에 닿았습니다 (사용 {spent}).",
        "[skipped] this run reached its token limit ({cap}; used {spent}).",
    ),
    (
        "노드 '{}': 바뀐 것이 없어 지난 답을 다시 씁니다.",
        "Node '{}': nothing changed, so the last answer is reused.",
    ),
    (
        "실행할 노드가 없습니다 (OFF·빈 프롬프트·실행 중 제외).",
        "Nothing to run (OFF, empty prompts and running nodes are left out).",
    ),
    (
        "다시 실행할 실패 노드가 없습니다.",
        "No failed nodes to run again.",
    ),
    (
        "예약 실행: 노드 '{title}'와 그 뒤 노드",
        "Scheduled run: node '{title}' and the nodes after it",
    ),
    (
        "파일이 바뀌어 실행합니다: {titles}",
        "Files changed, running: {titles}",
    ),
    (
        "[오류] 앱이 이 노드를 실행하던 중에 꺼져 결과를 모릅니다. 확인한 뒤 직접 실행하세요.",
        "[error] The app went away while this node ran, so its result is unknown. Check, then run it yourself.",
    ),
    (
        "노드 '{title}': 실행하기 전에 확인을 기다립니다.",
        "Node '{title}': waiting for a check before it runs.",
    ),
    (
        "확인 대기: {title} — 앱에서 승인하거나 거절하세요.",
        "Check needed: {title} — approve or reject it in the app.",
    ),
    ("실행 전 확인", "Check before running"),
    (
        "승인하면 이 노드가 실행되고, 거절하면 뒤 노드는 실행되지 않습니다",
        "Approving runs this node; rejecting skips the nodes after it",
    ),
    ("외부 글이 와도 실행", "Run even with outside text"),
    (
        "웹·HTTP·에이전트에서 온 글이 입력에 섞여도 묻지 않고 실행합니다 (그 글을 쓴 사람이 이 노드를 조종할 수 있음)",
        "Runs without asking even when text from the web, HTTP or an agent is in its inputs (whoever wrote that text can steer this node)",
    ),
    (
        "외부 글이 섞이면 실행 전에 묻기",
        "Ask before running with outside text",
    ),
    (
        "웹·HTTP·에이전트에서 온 글이 입력에 있으면 HTTP·알림·파이썬·에이전트·시스템 출력 노드가 승인을 기다립니다 (승인 노드를 거친 글은 묻지 않음)",
        "When text from the web, HTTP or an agent is in the inputs, HTTP, notification, Python, agent and system output nodes wait for approval (text that went through an approval node does not ask)",
    ),
    (
        "파이썬에 환경 변수 전부 넘기기",
        "Give Python every environment variable",
    ),
    (
        "끄면 파이썬은 실행에 필요한 것(PATH·TEMP·PYTHON… 등)만 받고, 셸에 있는 API 키 같은 값은 받지 않습니다",
        "Off: Python gets only what it needs to start (PATH, TEMP, PYTHON… and so on), not values such as API keys in the shell",
    ),
    ("다른 곳에서 온 캔버스", "Canvas from elsewhere"),
    (
        "파이썬·HTTP·파일 쓰기·알림·에이전트·하위 캔버스 노드는 처음 실행할 때 묻습니다",
        "Python, HTTP, file write, notification, agent and sub-canvas nodes ask the first time they run",
    ),
    ("이 캔버스 믿기", "Trust this canvas"),
    (
        "노드의 코드와 주소를 확인한 뒤에 누르세요",
        "Press after checking the nodes' code and addresses",
    ),
    (
        "다른 곳에서 온 캔버스의 노드입니다. 승인하면 이 캔버스를 믿고 실행합니다.",
        "This node is from a canvas that came from elsewhere. Approving trusts this canvas and runs it.",
    ),
    (
        "노드 '{from}'에서 온 외부 글이 입력에 섞여 있습니다. 승인하면 이번에 한 번 실행합니다.",
        "Outside text from node '{from}' is in its inputs. Approving runs it this once.",
    ),
    ("실행할 내용 ({mode}):", "What it runs ({mode}):"),
    ("받은 입력:", "What it is given:"),
    (
        "유료 AI 노드가 없어 비용이 들지 않습니다",
        "No paid AI nodes: it costs nothing",
    ),
    (
        "예상: 약 {usd} · 약 {tokens}토큰 (유료 노드 {n}개)",
        "Estimate: about {usd} · about {tokens} tokens ({n} paid nodes)",
    ),
    (
        " · 입력 {n}개는 공급자가 셈",
        " · {n} inputs counted by the provider",
    ),
    (
        " · 출력 {n}개는 지난 기록이 없어 {guess}토큰으로 가정",
        " · {n} outputs have no past runs, assumed {guess} tokens",
    ),
    (
        " · {n}개는 가격을 몰라 금액에 없음",
        " · {n} with no known price are not in the amount",
    ),
    (
        " · 반복 {n}개는 항목 수를 몰라 1회로 셈",
        " · {n} maps counted once (item count not known yet)",
    ),
    ("{n}토큰", "{n} tokens"),
    (
        "예상 비용(약 {usd}, 약 {tokens}토큰)이 실행당 상한 {limit}을 넘어 시작하지 않았습니다. 메뉴 → 실행에서 '그래도 실행'을 누르거나 상한을 올리세요.",
        "The estimate (about {usd}, about {tokens} tokens) is over the per-run limit {limit}, so the run did not start. Press 'Run anyway' in Menu → Run, or raise the limit.",
    ),
    (
        "예상 비용이 상한을 넘어 멈춘 실행이 있습니다",
        "A run is held: its estimate is over the limit",
    ),
    ("그래도 실행", "Run anyway"),
    (
        "멈춘 실행을 시작합니다. 실행 중에 상한에 닿으면 남은 유료 노드는 여전히 건너뜁니다",
        "Starts the held run. Reaching the limit while it runs still skips the paid nodes left",
    ),
    ("예상 비용", "Estimate cost"),
    (
        "켜진 노드를 지금 실행하면 대략 얼마가 드는지 (Claude 노드의 입력은 Claude가 무료로 셈)",
        "Roughly what running the nodes that are on would cost now (Claude counts its nodes' input for free)",
    ),
    ("녹화에서 재생 {n}개", "{n} replayed from the record"),
    (
        "노드 '{}': 녹화된 답을 다시 씁니다.",
        "Node '{}': using the recorded answer again.",
    ),
    (
        "[오류] 녹화에 이 입력의 답이 없어 실행하지 않았습니다 (녹화만 쓰는 재생).",
        "[error] The record has no answer for this input, so it did not run (replay from the record only).",
    ),
    ("이 기록으로 재생 실행", "Replay this run"),
    (
        "켜진 노드를 실행하되, 받은 것이 이 기록 때와 같은 노드는 기록된 답을 씁니다 (호출·전송·파일 쓰기 없음). 바뀐 노드만 실제로 실행합니다",
        "Runs the nodes that are on, but a node given the same as in this run uses the recorded answer (no call, no sending, no file write). Only what changed runs for real",
    ),
    ("녹화만 쓰기", "Record only"),
    (
        "켜면 기록에 없는 노드도 실제로 실행하지 않고 실패로 남깁니다 (돈이 들지 않는 시연·시험)",
        "On: a node the record has no answer for is not run for real either; it is left failed (demos and tests that cost nothing)",
    ),
    ("Ollama (이 PC)", "Ollama (this PC)"),
    (
        "Ollama의 자체 API(/api/chat)로 이 PC의 모델을 부릅니다. 키가 필요 없고 비용이 들지 않습니다. 요청마다 프롬프트 길이에 맞는 문맥 창(num_ctx)을 보냅니다 — OpenAI 호환 주소(/v1)는 이 값을 무시해 긴 입력이 잘립니다.",
        "Calls a model on this PC through Ollama's own API (/api/chat). No key and no cost. Each request asks for a context window (num_ctx) that fits the prompt — the OpenAI-compatible address (/v1) ignores it and cuts long inputs.",
    ),
    (
        "Mock은 네트워크 없이 데모 출력을 만듭니다. 실제 호출은 Meta·Claude·Gemini·DeepSeek·OpenAI 또는 이 PC의 Ollama를 선택하세요.",
        "Mock makes demo output without the network. For real calls pick Meta, Claude, Gemini, DeepSeek, OpenAI or Ollama on this PC.",
    ),
    (
        "▶ 할인 실행 (Claude 일괄 50%)",
        "▶ Discount run (Claude batch, 50%)",
    ),
    (
        "켜진 노드를 실행하되 Claude 노드는 Message Batches로 반값에 보냅니다. 연결 단계마다 답이 오기까지 최대 24시간 걸리고, 앱을 닫았다 열어도 이어서 받습니다",
        "Runs the nodes that are on, sending Claude nodes through Message Batches at half price. Each step of links can take up to 24 hours to answer, and closing and reopening the app picks the answers up",
    ),
    (
        "노드 '{title}': 할인 일괄 처리에 넣었습니다 (최대 24시간).",
        "Node '{title}': put in the discount batch (up to 24 hours).",
    ),
    (
        "승인·분기·대기·평가 노드가 있는 캔버스는 할인 실행을 할 수 없습니다 (단계마다 최대 24시간이 걸립니다).",
        "A canvas with approval, branch, wait or judge nodes cannot use a discount run (each step can take up to 24 hours).",
    ),
    (
        "할인 실행할 Claude 노드가 없습니다 (첨부·이미지·스킬이 없는 Claude AI 답변 노드만 일괄 처리됩니다).",
        "No Claude nodes for a discount run (only Claude AI answer nodes without attachments, images or skills go in a batch).",
    ),
    (
        "할인 일괄 처리 중 {done}/{total}",
        "Discount batch running {done}/{total}",
    ),
    (
        "MCP로 실행을 시작한 쪽이 준 실행 변수가 이 노드에 들어갑니다. 승인하면 이번에 한 번 실행합니다.",
        "Run variables given by whoever started this run over MCP go into this node. Approving runs it this once.",
    ),
    (
        "[잘림] Gemini가 여기서 답을 끊고 이어받기(CONTINUATION)를 요청했습니다. 카드의 '이어서 받기'를 누르거나 나누어 요청하세요.",
        "[cut] Gemini stopped the answer here and asked to continue (CONTINUATION). Press 'Get the rest' on the card, or ask in smaller parts.",
    ),
    (
        "노드형 멀티 프롬프트 캔버스 (Claude·OpenAI·Gemini·DeepSeek·Meta·Ollama + MCP)",
        "Node-based multi-prompt canvas (Claude, OpenAI, Gemini, DeepSeek, Meta, Ollama + MCP)",
    ),
    (
        "Responses API로 보냅니다. 요청마다 store:false를 보내 OpenAI 쪽 저장을 끄고, 추론 모델이라 온도는 보내지 않습니다. 노드의 추론 깊이가 reasoning.effort가 됩니다.",
        "Sent through the Responses API. Each request carries store:false so OpenAI keeps nothing, and no temperature is sent (the models reason). A node's depth becomes reasoning.effort.",
    ),
    (
        "DeepSeek 검색은 AI 공급자 DeepSeek의 키(또는 DEEPSEEK_API_KEY)를 씁니다. 답을 받은 검색 1,000회에 $0.75입니다.",
        "DeepSeek search uses the key of the DeepSeek AI provider (or DEEPSEEK_API_KEY). It costs $0.75 per 1,000 answered searches.",
    ),
    (
        "노드 '{title}': {was} 실패({e}) — {now}로 넘깁니다",
        "Node '{title}': {was} failed ({e}) — handing over to {now}",
    ),
    ("대체 {n}", "Fallback {n}"),
    ("설정의 모델", "Model in settings"),
    ("이 대체 빼기", "Remove this fallback"),
    ("+ 대체 공급자", "+ Fallback provider"),
    (
        "이 노드의 AI가 답하지 못하면(잔액·키·없는 모델·거절, 재시도 뒤에도 과부하) 다음 공급자로 넘깁니다",
        "When this node's AI cannot answer (no balance or key, a model that is gone, a refusal, or still overloaded after retries), the next provider takes over",
    ),
    ("이 PC 밖으로 보내도 됨", "May leave this PC"),
    (
        "이 노드는 이 PC의 모델로 돕니다. 끄면 유료 클라우드 대체는 건너뜁니다",
        "This node runs on a model on this PC. Off: paid cloud fallbacks are skipped",
    ),
    (
        "지난 실행은 {who}가 대신 답했습니다",
        "The last run was answered by {who} instead",
    ),
    (
        "비우면 꺼집니다. 실행마다 트레이스 하나: 실행 스팬 아래에 노드 스팬(모델·토큰·시간, GenAI 규약), 에이전트 노드 아래에 도구 호출 스팬. 프롬프트와 출력은 보내지 않습니다.",
        "Empty turns it off. One trace per run: node spans (model, tokens, time; GenAI conventions) under a run span, tool call spans under agent nodes. Prompts and outputs are not sent.",
    ),
    (
        "도구 인자·결과도 보내기",
        "Send tool arguments and results too",
    ),
    (
        "수집기에 보낼 헤더 (이름=값, 쉼표로 구분). 이 PC에 암호화해 두고 내보내기에는 넣지 않습니다",
        "Headers for the collector (name=value, comma-separated). Kept encrypted on this PC and never exported",
    ),
    (
        "에이전트의 도구 호출 스팬에 인자와 결과(각 4,000자까지)를 넣습니다. 비밀이 섞일 수 있습니다",
        "Puts arguments and results (up to 4,000 characters each) into the agent's tool call spans. They may hold secrets",
    ),
    ("지식 검색", "Knowledge search"),
    ("지식 검색 + 답변", "Knowledge search + answer"),
    (
        "찾을 내용 (비우면 입력 그대로, {{input}} 사용 가능):",
        "What to find (empty: the input as is; {{input}} works):",
    ),
    (
        "질문 (내 문서에서 찾아 답합니다, {{input}} 사용 가능):",
        "Question (answered from your documents; {{input}} works):",
    ),
    (
        "예: ACME 계약의 납기 조건",
        "e.g. delivery terms of the ACME contract",
    ),
    (
        "예: 지난 분기 회의에서 정한 예산은?",
        "e.g. what budget did last quarter's meeting set?",
    ),
    (
        "지식 묶음 '{name}' 색인 완료: 파일 {f}개 · 조각 {c}개 · 건너뜀 {s}개",
        "Knowledge base '{name}' indexed: {f} files · {c} chunks · {s} skipped",
    ),
    ("색인 작업이 멈췄습니다", "The indexing job stopped"),
    ("지식 묶음 '{name}': {e}", "Knowledge base '{name}': {e}"),
    // What the knowledge index and its embedding client return (knowledge.rs).
    ("저장 위치를 알 수 없습니다", "The save location is unknown"),
    (
        "{}: 이미 있는 색인을 덮어쓰지 않습니다",
        "{}: an existing index is not overwritten",
    ),
    (
        "지식 묶음 '{name}'의 색인이 없습니다. 설정에서 색인을 만드세요",
        "Knowledge base '{name}' has no index. Build it in Settings",
    ),
    (
        "색인을 읽지 못했습니다: {e}",
        "Could not read the index: {e}",
    ),
    (
        "색인 벡터를 읽지 못했습니다: {e}",
        "Could not read the index vectors: {e}",
    ),
    (
        "색인이 손상되었습니다. 다시 만드세요",
        "The index is damaged. Build it again",
    ),
    (
        "{}에는 임베딩 API가 없습니다 (Ollama·OpenAI·Gemini를 쓰세요)",
        "{} has no embedding API (use Ollama, OpenAI or Gemini)",
    ),
    ("{} 키가 없습니다", "No {} key"),
    ("임베딩 요청 실패: {e}", "Embedding request failed: {e}"),
    (
        "임베딩 API 오류({status}): {}",
        "Embedding API error ({status}): {}",
    ),
    (
        "임베딩 응답 해석 실패: {e}",
        "Could not read the embedding response: {e}",
    ),
    (
        "임베딩 응답에 벡터가 없습니다",
        "The embedding response has no vectors",
    ),
    (
        "임베딩 수가 맞지 않습니다 ({}개 보냄, {}개 받음)",
        "The embedding count does not match ({} sent, {} received)",
    ),
    (
        "임베딩 응답 형식이 다릅니다",
        "The embedding response has another shape",
    ),
    (
        "벡터 길이가 다릅니다 ({} ≠ {}). 모델을 바꿨다면 색인을 지우고 다시 만드세요",
        "The vector lengths differ ({} ≠ {}). If you changed the model, delete the index and build it again",
    ),
    (
        "색인을 만들지 못했습니다 (벡터 수가 맞지 않음)",
        "Could not build the index (the vector count does not match)",
    ),
    (
        "검색할 글이 비어 있습니다",
        "The text to search for is empty",
    ),
    (
        "지식 묶음 '{name}'에 읽은 글이 없습니다",
        "Knowledge base '{name}' has no text read yet",
    ),
    (
        "지식 묶음 '{name}'의 색인은 다른 임베딩 모델({})로 만들어졌습니다. 설정에서 색인을 다시 만드세요",
        "Knowledge base '{name}' was indexed with another embedding model ({}). Build the index again in Settings",
    ),
    (
        "임베딩 응답이 비어 있습니다",
        "The embedding response is empty",
    ),
    (
        "노드 '{title}': 지식 묶음을 고르세요 (설정 → 지식 묶음)",
        "Node '{title}': pick a knowledge base (Settings → Knowledge bases)",
    ),
    (
        "노드 '{title}' 지식 묶음 '{base}'에서 찾는 중…",
        "Node '{title}' searching knowledge base '{base}'…",
    ),
    ("지식 묶음", "Knowledge bases"),
    (
        "내 문서 폴더를 색인해 두면 '지식 검색' 노드와 에이전트가 찾아 씁니다. 글자로 읽는 파일(텍스트·코드·docx·xlsx·pptx·hwpx·PDF)만 넣습니다. 스캔한 PDF처럼 글자가 없는 파일은 건너뜁니다. 이 PC의 Ollama 모델이면 비용이 없습니다.",
        "Index your document folders and 'Knowledge search' nodes and agents search them. Only files read as text (text, code, docx, xlsx, pptx, hwpx, PDF) go in; files with no text, such as scanned PDFs, are skipped. An Ollama model on this PC costs nothing.",
    ),
    ("+ 폴더", "+ Folder"),
    ("확장자", "Extensions"),
    ("비우면 읽을 수 있는 전부", "Empty: every readable kind"),
    ("임베딩", "Embedding"),
    ("조각", "Chunk"),
    ("자", " chars"),
    (
        "색인: 파일 {f}개 · 조각 {c}개 · {model}",
        "Index: {f} files · {c} chunks · {model}",
    ),
    ("아직 색인이 없습니다", "No index yet"),
    ("색인 중 {d}/{n}", "Indexing {d}/{n}"),
    ("파일 세는 중…", "Counting files…"),
    ("멈추기", "Stop"),
    ("색인 만들기·갱신", "Build or update index"),
    ("묶음 지우기", "Remove base"),
    ("단가 모름", "price unknown"),
    (
        "'{name}': 파일 {f}개 중 {c}개를 새로 읽어 조각 {n}개(약 {tok}토큰)를 임베딩합니다. 예상 {money}",
        "'{name}': reads {c} of {f} files again and embeds {n} chunks (about {tok} tokens). Estimated {money}",
    ),
    ("시작", "Start"),
    ("+ 지식 묶음", "+ Knowledge base"),
    ("(쓰지 않음)", "(none)"),
    ("(고르세요)", "(pick one)"),
    (
        "설정 → 지식 묶음에서 폴더를 색인해 두세요",
        "Index folders under Settings → Knowledge bases",
    ),
    ("가져올 조각 수", "Passages to return"),
    (
        "실행 중에는 판을 되돌릴 수 없습니다.",
        "A version cannot be put back while something runs.",
    ),
    ("그 판을 찾지 못했습니다.", "That version was not found."),
    (
        "판 {h}로 되돌렸습니다 (되돌리기로 취소).",
        "Put version {h} back (undo takes it away).",
    ),
    (
        "다른 실행이 끝난 뒤에 시작하세요.",
        "Start it once the other run is over.",
    ),
    ("평가할 노드가 없습니다.", "There is no node to grade."),
    (
        "스위트 예상 ${usd} · {tok}토큰(행 {n}개)이 상한을 넘어 시작하지 않습니다.",
        "The suite's estimate of ${usd} · {tok} tokens ({n} rows) is over the limit, so it does not start.",
    ),
    (
        "데이터셋 {total}행 중 앞 {n}행만 평가합니다.",
        "Only the first {n} of the dataset's {total} rows are evaluated.",
    ),
    (
        "평가 스위트를 멈췄습니다: {e}",
        "The evaluation suite stopped: {e}",
    ),
    (
        "평가 '{name}': {p}/{n} 통과 · ${usd}",
        "Suite '{name}': {p}/{n} passed · ${usd}",
    ),
    (
        " · 지난번보다 좋아짐 {b} · 나빠짐 {w}",
        " · better than last time {b} · worse {w}",
    ),
    ("평가 스위트", "Evaluation suites"),
    (
        "데이터셋(CSV·JSONL)의 행마다 캔버스를 한 번 돌리고, 고른 노드의 답을 검사합니다. 열은 실행 변수 {{var.열}}로 들어가고, 검사에서는 {{열}}로 씁니다.",
        "Runs the canvas once per row of a dataset (CSV or JSONL) and checks the chosen node's answer. Columns go in as run variables {{var.column}}; checks name them as {{column}}.",
    ),
    (
        "'{name}' 실행 중: 행 {i}/{n}",
        "'{name}' running: row {i}/{n}",
    ),
    ("스위트 지우기", "Remove suite"),
    ("+ 평가 스위트", "+ Evaluation suite"),
    ("판 이력", "Versions"),
    (
        "실행을 시작할 때마다 캔버스(노드·연결·프롬프트·모델, 결과 제외)를 판으로 남깁니다. 판을 고르면 지금과 무엇이 다른지 보여 줍니다.",
        "Every run keeps the canvas (nodes, links, prompts, models; not results) as a version. Pick one to see what differs from now.",
    ),
    (
        "아직 남은 판이 없습니다. 한 번 실행하세요.",
        "No versions yet. Run the canvas once.",
    ),
    (" (지금)", " (now)"),
    ("그 판 → 지금", "That version → now"),
    // 12-19 documents
    (
        "프롬프트 +{plus}줄 −{minus}줄",
        "Prompt +{plus} −{minus} lines",
    ),
    ("시스템 지시", "System instructions"),
    ("연결선", "Links"),
    ("켬", "On"),
    ("끔", "Off"),
    ("세부 설정", "Other settings"),
    (
        "[문서가 너무 커서 앞 {n}MB만 읽었습니다]",
        "[The document is too large: only the first {n} MB was read]",
    ),
    (
        "읽지 못했던 저장 파일을 따로 보관하고 자동 저장을 다시 켰습니다: {path}",
        "Set the unreadable save file aside and turned autosave back on: {path}",
    ),
    (
        "실행에 영향을 주는 차이가 없습니다.",
        "Nothing that changes a run differs.",
    ),
    ("이 판으로 되돌리기", "Put this version back"),
    ("데이터셋", "Dataset"),
    ("검사할 노드", "Node to check"),
    ("마지막 노드", "Last node"),
    ("+ 검사", "+ Check"),
    (
        "검사가 없으면 노드가 실패하지 않았는지만 봅니다.",
        "With no checks, only whether the node failed counts.",
    ),
    (
        "최근: {p}/{n} 통과 · ${usd} · {tok}토큰 · 평균 {s}초 · 판 {v}",
        "Latest: {p}/{n} passed · ${usd} · {tok} tokens · {s}s on average · version {v}",
    ),
    (
        "(끝까지 돌지 않고 멈춘 실행)",
        "(stopped before the last row)",
    ),
    (
        "지난번 대비: 좋아짐 {b} · 나빠짐 {w} · 같음 {s}",
        "Against last time: better {b} · worse {w} · same {s}",
    ),
    ("포함", "Contains"),
    ("포함하지 않음", "Does not contain"),
    ("(검사 값이 비었습니다)", "(the value to check is empty)"),
    ("같음", "Equals"),
    ("올바른 JSON", "Valid JSON"),
    ("최대 글자 수", "At most N characters"),
    ("실패하지 않음", "Did not fail"),
    (
        "실행할 때의 캔버스를 비교하고 되돌립니다",
        "Compare the canvas as it was at each run, and put one back",
    ),
    (
        "데이터셋의 행마다 돌려 답을 검사하고 지난번과 비교합니다",
        "Run once per dataset row, check the answers, compare with last time",
    ),
    (
        "MCP '{server}'가 묻습니다 — 창에서 답하세요.",
        "MCP '{server}' is asking — answer in the window.",
    ),
    ("MCP 서버의 질문", "Question from an MCP server"),
    ("'{server}' 서버가 묻습니다", "The server '{server}' asks"),
    ("기다리는 질문 {n}개 더", "{n} more questions waiting"),
    (
        "이 페이지에서 진행하라고 합니다:",
        "It asks you to continue on this page:",
    ),
    ("페이지 열기", "Open the page"),
    ("다 했습니다", "Done"),
    (
        "비밀번호·API 키·카드 번호는 여기에 넣지 마세요 (서버는 그런 것을 이 양식으로 물으면 안 됩니다).",
        "Do not type passwords, API keys or card numbers here (a server must not ask for those in this form).",
    ),
    ("보내기", "Send"),
    (
        "기억할 이름(키)을 프롬프트 첫 줄에 쓰세요",
        "Write the name (key) to remember under in the prompt",
    ),
    (
        "기억할 입력이 비어 있습니다",
        "There is no input to remember",
    ),
    ("[기억함] {key} ({n}자)", "[Remembered] {key} ({n} chars)"),
    (
        "기억에 그런 것이 없습니다: {spec}",
        "Nothing like that in memory: {spec}",
    ),
    ("캔버스 기억", "Canvas memory"),
    (
        "'기억 쓰기' 노드와 에이전트가 남긴 것입니다. 다음 실행에서 '기억 읽기' 노드가 꺼내 씁니다. ⚠ 표시는 웹·HTTP·에이전트 글에서 온 것이라, 그것을 읽은 노드 뒤의 전송·실행 노드는 승인을 기다립니다.",
        "What 'memory write' nodes and agents kept. 'Memory read' nodes take it out in later runs. ⚠ marks text from the web, HTTP or an agent: sending and acting nodes after a node that read it wait for approval.",
    ),
    ("아직 기억이 없습니다.", "Nothing remembered yet."),
    (
        "확인했음 (외부 표시 지우기)",
        "Checked (clear the outside mark)",
    ),
    ("모두 지우기", "Clear all"),
    ("기억 읽기", "Memory read"),
    ("기억 쓰기", "Memory write"),
    (
        "읽을 기억 (이름 · * 전부 · ?낱말 찾기):",
        "Memory to read (a name · * all · ?words to search):",
    ),
    (
        "기억할 이름 (+이름이면 덧붙임, 입력이 내용):",
        "Name to remember under (+name adds to it; the input is the content):",
    ),
    ("예: 보낸 소식", "e.g. sent news"),
    ("예: +보낸 소식", "e.g. +sent news"),
    ("기억 ({n})", "Memory ({n})"),
    (
        "캔버스가 실행 사이에 남긴 것을 보고 고칩니다",
        "See and edit what the canvas keeps between runs",
    ),
    (
        "기억 도구 (remember·recall)",
        "Memory tools (remember · recall)",
    ),
    (
        "에이전트가 캔버스 기억을 읽고 남깁니다. 에이전트가 남긴 것은 외부 글로 표시됩니다",
        "The agent reads and keeps canvas memory. What it keeps is marked as outside text",
    ),
    ("웹훅:", "Webhook:"),
    (
        "POST에 같은 토큰. JSON 본문의 값이 실행 변수가 되고(밖에서 온 값이라 전송 노드는 승인을 기다림), ?wait=초 로 결과까지 기다리며, Idempotency-Key 헤더가 같으면 한 번만 실행합니다.",
        "POST with the same token. The JSON body's values become run variables (values from outside, so sending nodes wait for approval); ?wait=seconds waits for the result; requests with the same Idempotency-Key header run once.",
    ),
    ("웹훅 curl 복사", "Copy webhook curl"),
    ("웹훅 명령을 복사했습니다.", "Copied the webhook command."),
    ("Claude 대화 스레드", "Claude message thread"),
    (
        "둘째 턴부터 새 턴만 보내 긴 에이전트 루프의 첫 응답이 빨라집니다. 값은 같고, 대화가 Anthropic 서버에 최대 1시간 남아 ZDR·HIPAA 대상이 아닙니다",
        "From the second turn only the new turns are sent, so long agent loops answer sooner. Same price; the conversation stays on Anthropic's servers for up to an hour, so it is not eligible for ZDR or HIPAA",
    ),
    (
        "더 강한 모델로 올림: {n}개",
        "Moved to a stronger model: {n}",
    ),
    (
        "점수가 낮으면 더 강한 모델로",
        "Low score: use a stronger model",
    ),
    (
        "다시 실행하는 입력 노드가 자기 대체 사슬의 다음 공급자·모델로 답합니다. 입력 노드의 대체 사슬에 더 강한 모델을 순서대로 넣어 두세요",
        "An input sent back answers with the next provider and model of its own fallback chain. List stronger models there, in order",
    ),
    (
        "노드 '{title}': MCP로 부른 쪽에서 승인했습니다",
        "Node '{title}': approved by the MCP caller",
    ),
    (
        "노드 '{title}': MCP로 부른 쪽에서 거절했습니다",
        "Node '{title}': rejected by the MCP caller",
    ),
    (
        "부른 쪽에서 승인 노드를 물을 수 있음",
        "Callers may ask their user to approve",
    ),
    (
        "canvas_run에 wait를 주고 부르면, 승인 노드에서 멈출 때 부른 MCP 앱(예: Claude Code)이 그쪽 사람에게 승인을 묻습니다(input_required). 외부 글 때문에 멈춘 노드와 시스템 출력은 언제나 이 앱에서만 승인합니다",
        "When canvas_run is called with wait, an approval node it stops at is asked of the calling MCP app's user (for example Claude Code) through input_required. Nodes held for outside text and system output are always approved in this app",
    ),
    (
        "앱이 닫힐 때 남은 작업 {n}개를 취소했습니다.",
        "Cancelled {n} task(s) left when the app closed.",
    ),
    (
        "실행 중입니다. 모두 취소하려면 Esc를 한 번 더 누르세요 (Shift+Esc는 바로 취소).",
        "A run is going. Press Esc again to cancel all of it (Shift+Esc cancels at once).",
    ),
    (
        "더블클릭: 열기 · 우클릭: 메뉴",
        "Double-click: open · Right-click: menu",
    ),
    (
        "저장하지 않은 변경이 있습니다 (Ctrl+S)",
        "There are unsaved changes (Ctrl+S)",
    ),
    ("○ 키 없음: {names}", "○ No key: {names}"),
    ("API 키 설정 열기", "Open API key settings"),
    (
        "문서 파일에 저장합니다 (처음이면 위치를 묻습니다) · Ctrl+S",
        "Save to the document file (asks where the first time) · Ctrl+S",
    ),
    ("다른 이름으로", "Save as"),
    (
        "다른 파일로 저장 · Ctrl+Shift+S",
        "Save to another file · Ctrl+Shift+S",
    ),
    ("저장된 파일 열기 · Ctrl+O", "Open a saved file · Ctrl+O"),
    (
        "캔버스를 비우고 새로 시작합니다 (먼저 묻습니다)",
        "Clear the canvas and start over (asks first)",
    ),
    ("실행 모드", "Run mode"),
    ("■ 중지 ({done}/{total})", "■ Stop ({done}/{total})"),
    ("■ 중지 ({n}개 실행 중)", "■ Stop ({n} running)"),
    (
        "실행 중인 노드를 모두 취소합니다 · Shift+Esc",
        "Cancel every running node · Shift+Esc",
    ),
    (
        "켜진 노드를 모두 실행 · Ctrl+Enter",
        "Run every ON node · Ctrl+Enter",
    ),
    (
        "선택한 노드만 실행합니다 (Shift+클릭·Shift+드래그로 선택) · Shift+Enter",
        "Run only the selected nodes (select with Shift+click or Shift+drag) · Shift+Enter",
    ),
    (
        "실행이 끝나거나 멈춘 뒤에 시작할 수 있습니다",
        "Can start once the current run ends or is stopped",
    ),
    ("만들기", "Create"),
    (
        "보이는 곳에 새 노드 · Ctrl+N",
        "A new node where you are looking · Ctrl+N",
    ),
    ("공유용 내보내기 (키 제외)", "Export to share (no keys)"),
    (
        "다른 사람에게 줄 JSON 파일: 키·토큰·이 PC의 폴더·기억은 빼고 저장합니다. 지금 문서 파일은 바뀌지 않습니다",
        "A JSON file to give someone: saved without keys, tokens, this PC's folders or memory. The current document file is not changed",
    ),
    ("⏸ 승인 대기", "⏸ Waiting for approval"),
    (
        "설정은 바뀌는 대로 저장됩니다.",
        "Settings are saved as they change.",
    ),
    ("언어·테마", "Language and theme"),
    ("응답 제한 시간", "Response time limit"),
    (
        "저장된 키는 이 PC의 사용자 계정으로 암호화(Windows DPAPI, macOS 키체인, Linux 키링)해 설정 파일에 보관합니다.",
        "A saved key is kept in the settings file, encrypted for this PC's user account (Windows DPAPI, macOS Keychain, Linux keyring).",
    ),
    (
        "이 PC에서 키링을 쓸 수 없어 키를 저장하지 못합니다. 이번 실행에서만 씁니다. GNOME 키링(gnome-keyring)을 설치하거나 잠금을 푼 뒤 앱을 다시 여세요.",
        "This PC's keyring cannot be used, so keys are not saved and last for this run only. Install or unlock GNOME Keyring (gnome-keyring), then open the app again.",
    ),
    (
        "알람 토큰과 디스코드 웹훅 주소는 이 PC의 사용자 계정으로 암호화(Windows DPAPI, macOS 키체인, Linux 키링)해 보관합니다. 채팅 ID와 번호는 평문입니다.",
        "Alarm tokens and the Discord webhook address are kept encrypted for this PC's user account (Windows DPAPI, macOS Keychain, Linux keyring). Chat IDs and numbers are plain text.",
    ),
    (
        "아직 믿지 않은 캔버스 파일이라 이 노드를 실행하지 않았습니다. 그 파일을 열어 내용을 확인하고, 메뉴 → 실행의 '이 캔버스 믿기'를 누른 뒤 저장하세요",
        "This node was not run: its canvas file is not trusted yet. Open that file, check what is in it, press 'Trust this canvas' under Menu → Run, then save it",
    ),
    (
        "예상 토큰(약 {tokens})이 실행당 토큰 상한({cap})을 넘어 시작하지 않았습니다.",
        "Not started: the estimated tokens (about {tokens}) are over the token limit per run ({cap}).",
    ),
    ("▶ 할인 실행 −50%", "▶ Discount run −50%"),
    ("기록·평가 ▼", "History and evals ▼"),
    ("모델·키", "Model and key"),
    ("실행·예산", "Run and budget"),
    ("웹·파일", "Web and files"),
    ("지식·스킬", "Knowledge and skills"),
    ("알림·연동", "Alerts and links"),
    ("저장했습니다: {name}", "Saved: {name}"),
    ("저장 실패: {e}", "Save failed: {e}"),
    (
        "API 키가 없어 실행하지 않았습니다: {names}. AI·키 설정에서 키를 넣으세요.",
        "Did not run: no API key for {names}. Enter one in AI & key settings.",
    ),
    (
        "API 키가 없어 실행하지 않았습니다: {names}. {where}에서 키를 넣으세요.",
        "Did not run: no API key for {names}. Enter one in {where}.",
    ),
    ("축소 · Ctrl+−", "Zoom out · Ctrl+−"),
    ("확대 · Ctrl+＋", "Zoom in · Ctrl+＋"),
    ("100%·원점", "100% · origin"),
    (
        "모든 노드가 들어오게 맞춥니다 · F",
        "Fit every node in view · F",
    ),
    (
        "제목·메모 검색 (Ctrl+F)",
        "Search titles and notes (Ctrl+F)",
    ),
    ("100%로 · Ctrl+0", "To 100% · Ctrl+0"),
    ("미니맵", "Minimap"),
    (
        "오른쪽 아래 전체 지도 켜기·끄기",
        "Show or hide the map in the bottom-right corner",
    ),
    (
        "미니맵 숨기기 (캔버스 왼쪽 아래 도구 막대에서 다시 켬)",
        "Hide the minimap (turn it back on in the bar at the canvas's bottom left)",
    ),
    ("단축키", "Shortcuts"),
    ("단축키 보기 (F1)", "Shortcuts (F1)"),
    ("파일·실행", "File and run"),
    ("문서 파일에 저장", "Save to the document file"),
    ("다른 이름으로 저장", "Save as"),
    ("켜진 노드 모두 실행", "Run every ON node"),
    ("선택한 노드 실행", "Run the selected nodes"),
    ("Esc ×2 · Shift+Esc", "Esc ×2 · Shift+Esc"),
    ("실행 모두 취소", "Cancel the whole run"),
    ("새 노드", "New node"),
    ("선택 복제", "Duplicate the selection"),
    ("선택한 노드 제목 편집", "Rename the selected node"),
    ("Delete ×2", "Delete ×2"),
    (
        "선택한 노드를 차례로 연결",
        "Link the selected nodes in order",
    ),
    ("선택을 그룹으로", "Group the selection"),
    (
        "모두 선택·복사·잘라내기·붙여넣기",
        "Select all, copy, cut, paste",
    ),
    ("되돌리기·다시 하기", "Undo, redo"),
    (
        "선택으로 이동 (없으면 전체 보기)",
        "Go to the selection (none: fit all)",
    ),
    ("확대·축소·100%", "Zoom in, out, 100%"),
    ("Ctrl+휠", "Ctrl+wheel"),
    ("포인터 자리에서 확대·축소", "Zoom at the pointer"),
    ("방향키 (Shift: 크게)", "Arrow keys (Shift: bigger steps)"),
    ("캔버스 이동", "Move the canvas"),
    (
        "빈 곳·가운데 버튼 드래그",
        "Drag empty space or with the middle button",
    ),
    ("Shift+드래그", "Shift+drag"),
    ("박스 선택", "Box select"),
    ("결과 패널 열기·닫기", "Open or close the results panel"),
    ("노드 검색", "Search nodes"),
    ("출력 동그라미 드래그", "Drag from an output circle"),
    ("연결 만들기", "Make a link"),
    ("선 가운데 클릭", "Click the middle of a link"),
    ("선 우클릭", "Right-click a link"),
    ("연결 메뉴", "Link menu"),
    ("우클릭 · Esc", "Right-click · Esc"),
    ("연결 모드 취소", "Leave link mode"),
    ("합친 결과 미리보기", "Combined results preview"),
    ("(이어짐)", "(continued)"),
    (
        "모든 노드의 출력을 제목과 함께 복사",
        "Copy every node's output with its title",
    ),
    ("새 창", "New window"),
    (
        "합친 결과를 큰 창으로",
        "The combined results in a large window",
    ),
    ("라이브 결과창", "Live results"),
    (
        "노드별 결과를 따로 띄운 창 (실행 중 실시간)",
        "A window of each node's result (live while running)",
    ),
    ("공유 ▼", "Share ▼"),
    ("저장 ▼", "Save ▼"),
    (
        "연결이 {n}단이라 할인 실행은 묶음 {n}개를 차례로 보냅니다 (묶음마다 최대 24시간). 그래도 하려면 한 번 더 누르세요.",
        "The links are {n} levels deep, so a discount run sends {n} batches one after another (each up to 24 hours). Press again to run it anyway.",
    ),
    (
        "연결 {n}단: 묶음 {n}개를 차례로 보냅니다",
        "{n} link levels: {n} batches one after another",
    ),
    (
        "{done}/{total}개까지만 만들었습니다 (다음 묶음이 두 번 실패: {e}). 나머지는 더 만들어 달라고 다시 요청하세요.",
        "Made {done}/{total} nodes only (the next part failed twice: {e}). Ask again for the rest.",
    ),
    (
        "Markdown·텍스트, 또는 표(CSV·JSON: id·상태·모델·토큰·비용·답)",
        "Markdown or text, or a table (CSV or JSON: id, status, model, tokens, cost, answer)",
    ),
    ("실패만 복사 (CSV)", "Copy failures only (CSV)"),
    (
        "실패·건너뜀 결과를 표로 복사했습니다.",
        "Copied the failed and skipped results as a table.",
    ),
    ("실패 {n}", "Failed {n}"),
    ("전체 {n}", "All {n}"),
    ("해당하는 노드가 없습니다.", "No nodes match."),
    (
        "실패·건너뜀만 봅니다 · F8: 다음 실패로",
        "Show only failed and skipped · F8: next failure",
    ),
    ("실패한 노드가 없습니다.", "No node failed."),
    ("실패 {i}/{n}", "Failure {i}/{n}"),
    ("다음 실패한 노드로", "Go to the next failed node"),
    (
        "미니맵 — 누르거나 끌어 그곳으로 갑니다",
        "Minimap — click or drag to go there",
    ),
    (
        "메일·Threads에는 앞 {n}자쯤만 들어갑니다",
        "Mail and Threads take only about the first {n} characters",
    ),
    (
        "실행 중입니다. 답이 오면 여기에 보입니다.",
        "Running. The answer shows here when it comes.",
    ),
    (
        "(앞부분만 보입니다 — 전체는 크게 보기)",
        "(Only the beginning is shown — see all with 'View large')",
    ),
    (
        "(처음 {n}자만 보입니다 — 전체는 복사하세요)",
        "(Only the first {n} characters are shown — copy to get all of it)",
    ),
    (
        "(마지막 {n}자만 보입니다 — 전체는 복사하세요)",
        "(Only the last {n} characters are shown — copy to get all of it)",
    ),
    ("이 노드의 출력을 창으로", "This node's output in a window"),
    ("출력을 복사했습니다.", "Copied the output."),
    ("화면 크기", "Interface size"),
    ("글자·버튼 크기", "Text and button size"),
    (
        "앱 전체의 글자와 버튼을 키우거나 줄입니다 (캔버스 줌과 별개)",
        "Makes all text and buttons bigger or smaller (apart from the canvas zoom)",
    ),
    ("• 문서에 저장 안 됨", "• Not saved to the document"),
    (
        "Ctrl+S로 문서 파일에 저장합니다",
        "Ctrl+S saves to the document file",
    ),
    ("줌", "Zoom"),
    ("선택 {n}", "{n} selected"),
    (
        "실행 진행 · 멈추려면 Shift+Esc",
        "Run progress · Shift+Esc stops it",
    ),
    ("승인 대기 {n}", "{n} waiting"),
    ("오류 {n}", "{n} failed"),
    ("실행 중 {n}", "{n} running"),
    ("화면 밖 노드로 이동", "Go to the node out of view"),
    ("복제·비교·연결·삭제", "Duplicate, compare, link, delete"),
    (
        "같은 설정으로 복사합니다 · Ctrl+D",
        "Copy with the same settings · Ctrl+D",
    ),
    (
        "드래그: 이동 · 더블클릭: 제목 편집 (F2)",
        "Drag: move · Double-click: rename (F2)",
    ),
    (
        "일괄 실행이 이미 진행 중입니다. 끝나거나 멈춘 뒤 다시 실행하세요.",
        "A batch run is already going. Run again once it ends or is stopped.",
    ),
    ("더보기 ▼", "More ▼"),
    (
        "사실 확인·두 AI 비교·바뀐 점, AI 분석 설정",
        "Fact check, two AIs, what changed; AI analysis settings",
    ),
    ("노드 {n}개", "{n} nodes"),
    (
        "AI 답은 최근 {n}개만 둡니다. 가장 오래된 답을 비웠습니다 (저장한 파일은 그대로).",
        "Only the latest {n} AI answers are kept. The oldest was cleared (files you saved stay).",
    ),
    (
        "두 번 누르면 이 답을 지웁니다",
        "Press twice to delete this answer",
    ),
    (
        "한 번 더 누르면 이 AI 답을 지웁니다.",
        "Press again to delete this AI answer.",
    ),
    (
        "파일 창이 이미 열려 있습니다. 작업 표시줄이나 Alt+Tab으로 앞으로 가져오세요.",
        "A file window is already open. Bring it forward from the taskbar or with Alt+Tab.",
    ),
    ("이 폴더 빼기", "Remove this folder"),
    ("이 기억 지우기", "Delete this memory"),
    ("이 스킬 폴더 빼기", "Remove this skill folder"),
    ("이 검사 지우기", "Delete this check"),
    ("데이터셋 파일 고르기", "Pick the dataset file"),
    // What reading an evaluation dataset returns (evals.rs).
    ("데이터셋 파일을 고르세요", "Pick a dataset file"),
    (
        "데이터셋을 읽지 못했습니다: {e}",
        "Could not read the dataset: {e}",
    ),
    ("데이터셋에 행이 없습니다", "The dataset has no rows"),
    ("데이터셋이 비어 있습니다", "The dataset is empty"),
    (
        "{}번째 줄이 JSON이 아닙니다: {e}",
        "Line {} is not JSON: {e}",
    ),
    ("{}번째 줄이 객체가 아닙니다", "Line {} is not an object"),
    ("글자 작게", "Smaller text"),
    ("글자 크게", "Bigger text"),
    ("자동 승인됨", "Auto-approved"),
    (
        "사람이 아니라 설정(설정 → 사용자 승인)이 이번 실행을 승인했습니다",
        "The settings (Settings → Approvals) approved this run, not a person",
    ),
    (
        "노드 '{title}': 설정대로 자동 승인했습니다.",
        "Node '{title}': approved automatically, as the settings say.",
    ),
    (
        "노드 '{title}': 답이 없어 설정대로 자동 승인했습니다.",
        "Node '{title}': nobody answered, so it was approved automatically as the settings say.",
    ),
    ("{n}초 뒤 자동 승인", "Auto-approve in {n} s"),
    (
        "설정 → 사용자 승인에서 정한 대로, 그때까지 아무도 답하지 않으면 승인합니다",
        "As set in Settings → Approvals: approved if nobody answers by then",
    ),
    ("자동 승인 멈춤", "Stop auto-approve"),
    (
        "이번 승인은 사람이 답할 때까지 기다립니다",
        "This approval waits for a person to answer",
    ),
    ("사용자 승인", "Approvals"),
    (
        "승인 노드와 실행 전 확인은 사람이 답할 때까지 기다립니다. 예약 실행처럼 아무도 화면을 보지 않을 때는 여기서 자동 승인을 켤 수 있습니다.",
        "Approval nodes and checks before a run wait until a person answers. For runs nobody watches, such as scheduled ones, auto-approval can be turned on here.",
    ),
    ("자동 승인", "Auto-approve"),
    ("승인 노드", "Approval nodes"),
    ("묻기", "Ask"),
    (
        "사람이 승인하거나 거절할 때까지 기다립니다",
        "Waits until a person approves or rejects",
    ),
    (
        "승인 카드를 보여 주고 알림도 보냅니다. 그 시간 안에 아무도 답하지 않으면 받은 글을 그대로 넘깁니다",
        "Shows the approval card and sends the alarm. If nobody answers in that time, the text it got goes on unchanged",
    ),
    ("바로 자동 승인", "Approve at once"),
    (
        "묻지 않고 받은 글을 그대로 다음 노드로 넘깁니다. 승인 노드가 없는 것과 같습니다",
        "Passes the text it got to the next node without asking, as if there were no approval node",
    ),
    ("외부 글 확인", "Outside-text checks"),
    (
        "외부 글이나 MCP로 받은 실행 변수가 들어간 HTTP·알림·파이썬·에이전트 노드를, 그 시간 안에 아무도 거절하지 않으면 실행합니다",
        "Runs an HTTP, notification, Python or agent node given outside text or run variables from an MCP caller if nobody rejects it in that time",
    ),
    (
        "위의 '외부 글이 섞이면 실행 전에 묻기'가 꺼져 있어 묻지 않고 실행합니다",
        "'Ask before running with outside text' above is off, so these run without asking",
    ),
    ("기다리는 시간", "Wait"),
    (
        "'초 뒤 자동 승인'이 사람의 답을 기다리는 시간 (5초 ~ 24시간)",
        "How long 'auto-approve in … s' waits for a person (5 s to 24 hours)",
    ),
    (
        "다른 사람이 만든 캔버스를 실행할 때는 꺼 두세요. 기다리는 동안 카드의 '자동 승인 멈춤'으로 그 한 번은 사람이 답하게 할 수 있습니다.",
        "Turn this off before running a canvas made by someone else. While one waits, 'Stop auto-approve' on its card leaves that one to a person.",
    ),
    (
        "다른 곳에서 온 캔버스의 확인은 자동 승인하지 않습니다 (실행 메뉴의 '이 캔버스 믿기'로 직접). 시스템 출력 폴더의 자동 승인은 웹·파일 탭에 있습니다. 이 설정은 이 PC에만 저장되고 캔버스 파일로 옮겨 가지 않습니다.",
        "Checks for a canvas from elsewhere are never auto-approved (use 'Trust this canvas' in the run menu). Auto-approving system output folders is in the Web and files tab. These settings stay on this PC and do not travel with a canvas file.",
    ),
    // The menu's icon rail and its pages.
    ("문서 저장·열기·공유", "Save, open and share documents"),
    ("켜진 노드 실행·예약·비용", "Run ON nodes, schedule, cost"),
    ("노드와 노드 묶음 만들기", "Make nodes and sets of nodes"),
    ("줌·패널·배경·격자", "Zoom, panels, background, grid"),
    ("노드 찾기와 정렬", "Find and arrange nodes"),
    ("되돌리기와 출력 정리", "Undo and clear outputs"),
    (
        "AI·키·연결과 앱 설정",
        "AI, keys, connections and app settings",
    ),
    (
        "제공자·모델·API 키·음성·프리셋",
        "Provider, model, API key, speech, presets",
    ),
    (
        "동시 실행 한도·예산·재시도",
        "Concurrency limits, budget, retries",
    ),
    (
        "사람의 확인을 기다리는 노드와 자동 승인",
        "Nodes that wait for a person, and auto-approval",
    ),
    (
        "웹 검색·크롤링·파일 폴더·시스템 출력",
        "Web search, crawling, file folders, system output",
    ),
    ("지식 베이스와 스킬", "Knowledge bases and skills"),
    (
        "결과 알림과 OpenTelemetry",
        "Result alerts and OpenTelemetry",
    ),
    (
        "MCP 서버와 캔버스 서버",
        "MCP servers and the canvas server",
    ),
    ("언어·테마·이미지 크기", "Language, theme, image size"),
    (
        "다시 누르면 페이지를 접습니다",
        "Click again to fold the page",
    ),
    ("문서", "Document"),
    ("공유", "Share"),
    ("예약", "Schedule"),
    ("비용·기록", "Cost and records"),
    ("새로 만들기", "Create"),
    ("노드 추가", "Add node"),
    ("도움말", "Tips"),
    ("패널", "Panels"),
    ("배경·격자", "Background and grid"),
    ("맵", "Map"),
    ("검색", "Search"),
    ("정렬·접기", "Arrange and fold"),
    ("되돌릴 수 있는 단계 {n}개", "{n} steps to undo"),
    (
        "다른 칸에 글을 쓰고 있어 화면을 옮기지 않았습니다.",
        "You are writing in another box, so the view was not moved.",
    ),
    (
        "모든 노드의 출력을 지웁니다 (두 번 눌러 확인)",
        "Clears every node's output (press twice to confirm)",
    ),
    ("앱", "App"),
    (
        "버전·라이선스·오픈 소스 고지",
        "Version, license, open-source notices",
    ),
    // The right rail and its pages.
    ("결과", "Results"),
    (
        "노드별 결과와 실행 상태",
        "Each node's result and run state",
    ),
    (
        "선택한 노드의 설정과 출력",
        "The selected node's settings and output",
    ),
    (
        "모든 결과를 AI로 정리·확인",
        "Sum up and check all results with AI",
    ),
    ("결과 복사·보내기·저장", "Copy, send and save the results"),
    (
        "다시 누르면 페이지를 접습니다 (Ctrl+R)",
        "Click again to fold the page (Ctrl+R)",
    ),
    ("캔버스에서 노드를 고르세요", "Pick a node on the canvas"),
    ("승인 대기", "Awaiting approval"),
    (
        "캔버스에서 노드를 고르면 여기서 편집합니다",
        "Pick a node on the canvas to edit it here",
    ),
    ("모든 결과로", "On all results"),
    ("보기·복사", "View and copy"),
    (
        "메일 앱에 결과를 담아 엽니다",
        "Opens the mail app with the results",
    ),
    (
        "Threads 작성 창에 결과를 담아 엽니다",
        "Opens a Threads post with the results",
    ),
    (
        "캡션을 복사하고 페이스북을 엽니다",
        "Copies the caption and opens Facebook",
    ),
    (
        "캡션을 복사하고 인스타그램을 엽니다",
        "Copies the caption and opens Instagram",
    ),
    (
        "실패·건너뜀 결과를 표로 복사합니다",
        "Copies failed and skipped results as a table",
    ),
    // The feature windows' shell and headers.
    ("창 닫기", "Close window"),
    ("보기 옵션", "View options"),
    ("이동", "Go to"),
    ("카드 전체 보기", "Show the whole card"),
    ("프롬프트만 보기 (심플)", "Prompt only (simple)"),
    ("심플", "Simple"),
    ("모두 심플", "All simple"),
    ("실패한 노드만 다시 실행", "Rerun failed nodes only"),
    ("새 메모지", "New note"),
    (
        "선택한 노드 프롬프트 편집",
        "Edit the selected node's prompt",
    ),
    ("명령 팔레트", "Command palette"),
    ("키 이어 누르기", "Key sequences"),
    ("글자로 노드 고르기", "Pick a node by letters"),
    ("승인 대기 노드로", "Go to a node awaiting approval"),
    ("연결된 앞 노드로", "Go to the previous linked node"),
    ("연결된 뒤 노드로", "Go to the next linked node"),
    ("가까운 노드로", "Go to the nearest node"),
    ("선택을 묶음 {n}에 저장", "Save selection to set {n}"),
    ("선택 묶음 {n} 불러오기", "Load selection set {n}"),
    ("확대", "Zoom in"),
    ("축소", "Zoom out"),
    ("노드를 하나만 선택하세요.", "Select just one node."),
    (
        "정렬할 노드를 2개 이상 선택하세요.",
        "Select two or more nodes to align.",
    ),
    (
        "승인을 기다리는 노드가 없습니다.",
        "No node is waiting for approval.",
    ),
    ("그쪽에 노드가 없습니다.", "There is no node that way."),
    (
        "묶음 {n}에 노드 {m}개를 저장했습니다.",
        "Saved {m} nodes to set {n}.",
    ),
    ("묶음 {n}은 비어 있습니다.", "Set {n} is empty."),
    ("이미지를 저장했습니다.", "Image saved."),
    (
        "이미지를 저장했습니다. 길어서 앞부분만 담았습니다.",
        "Image saved. It was long, so only the beginning is in it.",
    ),
    ("이미지 저장 실패: {e}", "Could not save the image: {e}"),
    ("이미지를 저장하는 중…", "Saving the image…"),
    (
        "Backspace: 뒤로 · Esc: 취소",
        "Backspace: back · Esc: cancel",
    ),
    ("화면에 보이는 노드가 없습니다.", "No node is in view."),
    (
        "카드에 적힌 글자를 누르세요 (Shift: 선택에 더하기 · Esc: 취소)",
        "Press the letters on a card (Shift: add to selection · Esc: cancel)",
    ),
    (
        "명령이나 노드 이름을 입력하세요",
        "Type a command or node name",
    ),
    (
        "맞는 명령이나 노드가 없습니다.",
        "No matching command or node.",
    ),
    (
        "↑↓ 고르기 · Enter 실행 · Esc 닫기 · @ 노드만 · > 명령만",
        "↑↓ choose · Enter run · Esc close · @ nodes only · > commands only",
    ),
    (
        "{keys}: 이 키는 지정할 수 없습니다.",
        "{keys}: this key cannot be assigned.",
    ),
    (
        "{keys}: 이미 '{name}'에 쓰는 키입니다.",
        "{keys}: already used for '{name}'.",
    ),
    (
        "키 단추를 누르고 새 키를 누르면 바뀝니다 (Esc: 취소)",
        "Press a key button, then the new key (Esc: cancel)",
    ),
    ("키를 누르세요…", "Press a key…"),
    ("마우스와 고정 키", "Mouse and fixed keys"),
    (
        "X 작성 창에 앞부분을 담아 엽니다 (한글 약 140자)",
        "Opens an X post with the start of the results (280 characters)",
    ),
    ("X 작성 창을 열었습니다.", "Opened an X post."),
    ("텔레그램", "Telegram"),
    ("디스코드", "Discord"),
    ("왓츠앱", "WhatsApp"),
    (
        "{name}에서 받을 대화를 고릅니다. 긴 글은 앞부분만 담기고 전체는 복사됩니다",
        "Pick the chat in {name}. A long text goes in part; all of it is copied",
    ),
    (
        "{name} 창을 열었습니다. 글이 잘렸으면 붙여넣으세요 (전체 글은 복사됨).",
        "Opened {name}. If the text is cut, paste (all of it is copied).",
    ),
    (
        "글을 복사하고 {name} 창을 엽니다",
        "Copies the text and opens {name}",
    ),
    (
        "글을 복사했습니다. {name} 대화에 붙여넣으세요.",
        "Text copied. Paste it into a {name} chat.",
    ),
    (
        "글을 복사하고 LinkedIn 작성 창을 엽니다",
        "Copies the text and opens a LinkedIn post",
    ),
    (
        "LinkedIn 작성 창을 열었습니다. 비어 있으면 붙여넣으세요 (글은 복사됨).",
        "Opened a LinkedIn post. If it is empty, paste (the text is copied).",
    ),
    ("브라우저를 열지 못했습니다.", "Could not open the browser."),
    ("이미지 저장", "Save as image"),
    (
        "제목과 답을 그림 한 장(PNG)으로 저장합니다",
        "Saves titles and answers as one picture (PNG)",
    ),
    ("단축키 없애기", "Remove shortcut"),
    ("이미지 카드로 보기", "Show as a picture card"),
    ("모두 이미지로", "All as pictures"),
    (
        "더블클릭: 실행 · 드래그: 이동 · 우클릭: 메뉴",
        "Double-click: run · Drag: move · Right-click: menu",
    ),
    ("이미지만 보기", "Show the image only"),
    ("모두 이미지만", "All image only"),
    ("심볼 선택", "Choose a symbol"),
    ("심볼 아래 텍스트", "Text under the symbol"),
    ("키보드로 하는 모든 동작", "Everything the keyboard does"),
    (
        "함께 쓰는 크레이트·글꼴의 라이선스 전문",
        "Full licenses of the crates and fonts used",
    ),
    ("{n}자", "{n} characters"),
    (
        "모든 노드의 출력을 한 글로",
        "Every node's output as one text",
    ),
    ("기록·평가", "Runs and evaluation"),
    (
        "웹·HTTP·에이전트 글에서 온 기억",
        "Came from web, HTTP or agent text",
    ),
    (
        "'기억 쓰기' 노드와 에이전트가 남긴 것입니다. 다음 실행에서 '기억 읽기' 노드가 꺼내 씁니다. 경고 표시는 웹·HTTP·에이전트 글에서 온 것이라, 그것을 읽은 노드 뒤의 전송·실행 노드는 승인을 기다립니다.",
        "Left by 'write memory' nodes and agents; 'read memory' nodes use them in the next run. The warning sign marks ones from web, HTTP or agent text: send and run nodes after a node that read one wait for approval.",
    ),
    ("출력 편집", "Edit output"),
    ("뒤 노드만 실행", "Run the nodes after"),
    (
        "승인 전에 초안을 글·표로 고칩니다",
        "Correct the draft as text or a table before approving it",
    ),
    ("고침", "Edited"),
    (
        "손으로 고친 출력입니다. AI 답은 '이전 출력'에 있고, 다시 실행하면 고친 출력이 '이전 출력'으로 옮겨집니다.",
        "Output corrected by hand. The AI's answer is under 'Previous'; running again moves the corrected output there.",
    ),
    (
        "출력을 글·표로 고칩니다",
        "Correct the output as text or a table",
    ),
    (
        "이 노드는 다시 실행하지 않고, 고친 출력으로 뒤 노드만 실행합니다",
        "Runs only the nodes after this one, on the corrected output, without running this one again",
    ),
    ("파일 다시 읽기", "Read the file back"),
    (
        "엑셀·워드에서 고친 저장 파일을 다시 읽어 이 노드의 출력으로 넣습니다",
        "Reads back the saved file changed in Excel or Word and puts it in as this node's output",
    ),
    ("열 {n}", "Column {n}"),
    ("바뀐 곳 없음", "No changes"),
    ("줄 {n}개 바뀜", "{n} lines changed"),
    ("칸 {n}개 바뀜", "{n} cells changed"),
    (
        "고치던 창을 먼저 적용하거나 닫으세요.",
        "Apply or close the correction you have open first.",
    ),
    (
        "다시 읽을 저장 파일이 없습니다.",
        "There is no saved file to read back.",
    ),
    ("다시 읽지 못했습니다: {e}", "Could not read it back: {e}"),
    (
        "저장한 파일에서 읽었습니다: {path} · {change}",
        "Read from the saved file: {path} · {change}",
    ),
    (
        "이 노드 뒤에 실행할 노드가 없습니다.",
        "No nodes come after this one.",
    ),
    ("바뀐 것이 없습니다.", "Nothing changed."),
    ("고친 출력을 넣었습니다.", "Corrected output applied."),
    (
        "고친 출력을 넣었습니다. 뒤 노드 {n}개는 고치기 전 출력으로 만들어졌습니다 — '뒤 노드만 실행'으로 다시 만드세요.",
        "Corrected output applied. {n} nodes after it were made from the output before the correction: make them again with 'Run the nodes after'.",
    ),
    (
        "고친 글을 승인 초안에 넣었습니다.",
        "Corrected text put in the approval draft.",
    ),
    (
        "승인 대기가 끝나 초안에 넣지 못했습니다.",
        "The approval is no longer waiting; the draft was not changed.",
    ),
    (
        "출력 한도에서 잘린 답 {n}개",
        "{n} answers cut off at the output limit",
    ),
    (
        "직접 고친 출력 {n}개가 새 답으로 바뀜 (카드에서 되돌리기)",
        "{n} hand-corrected outputs replaced by new answers (put back from the card)",
    ),
    ("고친 글 되돌리기", "Put my correction back"),
    (
        "실행으로 바뀐 출력 대신, 직접 고쳤던 글을 다시 넣습니다",
        "Puts the text you corrected back in place of the answer the run made",
    ),
    ("고친 글을 다시 넣었습니다.", "Your corrected text is back."),
    (
        "고치는 동안 새 답이 나와 아직 넣지 않았습니다.",
        "A new answer came while you were correcting: not applied yet.",
    ),
    (
        "고치는 동안 이 노드가 새 답을 받았습니다. 적용하면 새 답은 '이전 출력'으로 갑니다.",
        "This node got a new answer while you were correcting. Applied, your text takes its place and the new answer goes under 'Previous'.",
    ),
    ("그래도 적용", "Apply anyway"),
    ("버리고 새 답 보기", "Discard mine and open the new answer"),
    (
        "데모(Mock) 모델은 글을 고치지 못합니다. 설정에서 AI를 연결한 뒤 쓰세요.",
        "The demo (Mock) model cannot correct text. Connect an AI in Settings first.",
    ),
    (
        "AI 답이 출력 한도에서 잘려 넣지 않았습니다. 노드의 최대 토큰을 늘리거나 글을 나누어 고치세요.",
        "Not put in: the AI's answer was cut off at the output limit. Raise the node's max tokens, or correct the text in parts.",
    ),
    (
        "AI가 고친 글이 왔지만, 그동안 글을 더 고쳐서 바로 넣지 않았습니다.",
        "The AI's correction came, but you changed the text meanwhile: not put in yet.",
    ),
    ("AI가 고친 글로 바꾸기", "Replace with the AI's text"),
    ("지금 글 두기", "Keep my text"),
    (
        "보내지 않았습니다: 예상 비용(약 {usd}, 약 {tokens}토큰)이 실행당 상한을 넘습니다.",
        "Not sent: the estimate (about {usd}, about {tokens} tokens) is over the limit per run.",
    ),
    (
        "'{title}'의 답을 이어 받았습니다.",
        "Got the rest of the answer for '{title}'.",
    ),
    ("이어 받지 못했습니다: {e}", "Could not get the rest: {e}"),
    (
        "출력 한도에서 잘린 답",
        "Answer cut off at the output limit",
    ),
    (
        "모델이 최대 토큰에 닿아 글을 끝내지 못했습니다. 노드의 최대 토큰을 늘려 다시 실행하면 한 번에 받습니다.",
        "The model reached the max tokens before it finished. Raise the node's max tokens and run again to get it whole.",
    ),
    ("이어서 받기", "Get the rest"),
    (
        "끊긴 곳부터 나머지를 받아 붙입니다",
        "Asks for the rest from where it stops and joins it",
    ),
    ("AI가 고치는 중…", "The AI is correcting it…"),
    (
        "AI가 고친 글을 넣었습니다. 마음에 들지 않으면 '되돌리기'를 누르세요.",
        "The AI's correction is in. If you don't like it, press 'Undo'.",
    ),
    (
        "AI로 고치지 못했습니다: {e}",
        "The AI could not correct it: {e}",
    ),
    ("빈 응답", "Empty response"),
    ("고치기 — {title}", "Correct — {title}"),
    ("승인 초안", "Approval draft"),
    ("고친 내용을 버릴까요?", "Discard the changes?"),
    ("계속 고치기", "Keep editing"),
    ("적용", "Apply"),
    (
        "고친 글을 이 노드의 출력으로 넣습니다 (AI 답은 '이전 출력'에 남습니다)",
        "Puts the corrected text in as this node's output (the AI's answer stays under 'Previous')",
    ),
    (
        "고친 글을 승인 초안으로 넣습니다",
        "Puts the corrected text in as the approval draft",
    ),
    (
        "AI에게 고칠 내용 (예: 인상률 열을 추가해)",
        "What the AI should change (e.g. add a raise column)",
    ),
    ("AI로 고치기", "Correct with AI"),
    (
        "지금 글과 지시를 이 노드의 AI에게 보내 전체를 고쳐 받습니다",
        "Sends the text and the instruction to this node's AI and gets the whole text back corrected",
    ),
    ("표 넣기", "Insert table"),
    (
        "이 글에는 표가 없습니다. '표 넣기'로 새 표를 만들 수 있습니다.",
        "This text has no table. 'Insert table' makes a new one.",
    ),
    ("정렬한 순서로 바꾸기", "Keep this order"),
    ("정렬 해제", "Clear sort"),
    (
        "엑셀에서 복사한 범위를 칸에 붙여 넣을 수 있습니다 · Enter·↑↓로 칸 이동 · 열 이름·행 번호를 누르면 메뉴",
        "A range copied from Excel can be pasted into a cell · Enter and ↑↓ move between cells · Click a column name or row number for its menu",
    ),
    ("제목 1", "Heading 1"),
    ("제목 2", "Heading 2"),
    ("제목 3", "Heading 3"),
    ("글머리표", "Bullets"),
    ("번호 목록", "Numbered list"),
    ("구분선", "Divider"),
    ("양식 파일", "Form file"),
    ("양식 빼기", "Remove form"),
    ("양식 고르기", "Pick form"),
    ("워드·엑셀 양식", "Word or Excel form"),
    ("양식 파일을 정했습니다: {name}", "Form file set: {name}"),
    (
        "회사의 워드·엑셀 양식에 {{이름}} 자리를 두면, 저장할 글의 값으로 채운 새 파일을 만듭니다. {{input}}은 글 전체, {{본문}}은 JSON을 뺀 글, {{고객.이름}}은 글 속 JSON의 값, {{표}}는 글의 표이고, 표 한 행에 {{#항목}}…{{/항목}}을 쓰면 항목마다 그 행을 만듭니다. 양식 파일은 바뀌지 않습니다.",
        "Put {{name}} placeholders in your company's Word or Excel form and the node saves a new file with them filled from the text it saves. {{input}} is the whole text, {{body}} the text without its JSON, {{customer.name}} a value of the JSON in it, {{table}} its table; a table row holding {{#items}}…{{/items}} is made once per item. The form file is never changed.",
    ),
    (
        "기사 요약 → 번역 → 검수",
        "Article summary → translation → check",
    ),
    (
        "문의 분류 → 승인 → 답장",
        "Sort inquiries → approval → reply",
    ),
    (
        "판매 데이터 → 정확한 통계 → 해석",
        "Sales data → exact statistics → interpretation",
    ),
    (
        "메일에서 정보 뽑아 답장 채우기",
        "Pull details from an email into a reply",
    ),
    (
        "목록 펼쳐 항목마다 처리",
        "Work through a list item by item",
    ),
    ("평가하고 다시 쓰기", "Judge and rewrite"),
    ("지난번과 비교", "Compare with last time"),
    (
        "예시 기사를 요약하고 번역한 뒤 번역을 검수합니다",
        "Summarizes an example article, translates it and checks the translation",
    ),
    (
        "웹에서 근거를 찾아 불릿으로 정리하고 출처를 단 보고서를 씁니다",
        "Finds evidence on the web, lists it as bullets and writes a report with sources",
    ),
    (
        "예시 주제로 아이디어를 넓히고 비교해 실행 계획을 세웁니다",
        "Widens ideas on an example topic, compares them and makes an action plan",
    ),
    (
        "같은 제품의 홍보 문구 세 가지를 써서 평가로 가장 나은 것을 고릅니다",
        "Writes three ad copies for one product and lets a judge pick the best",
    ),
    (
        "용건으로 이메일 초안을 쓰고 다듬은 뒤 사람이 확인하고 넘깁니다",
        "Drafts an email from a request, polishes it and passes it on after a person checks it",
    ),
    (
        "받은 문의를 규칙으로 나눠 급한 것만 답장 초안을 쓰고, 보내기 전에 사람이 확인합니다",
        "Sorts an inquiry by rules, drafts a reply only to urgent ones, and a person checks it before it goes",
    ),
    (
        "표의 합계·평균을 모델 없이 정확히 계산하고, 그 숫자로만 해석합니다",
        "Works out a table's totals and averages exactly without a model, then interprets only those numbers",
    ),
    (
        "메일에서 이름·날짜·인원을 JSON으로 뽑아 정해진 확인 문자에 채웁니다",
        "Pulls the name, date and guests out of an email as JSON and fills them into a fixed confirmation",
    ),
    (
        "목록의 항목마다 같은 지시를 동시에 돌리고 결과를 표로 모읍니다",
        "Runs the same instruction on every item of a list at once and gathers the results in a table",
    ),
    (
        "초안을 평가해 통과 점수에 못 미치면 평가 의견을 붙여 다시 쓰게 합니다",
        "Judges a draft and, below the pass score, has it rewritten with the judge's feedback",
    ),
    (
        "지난 실행에서 기억한 요약과 오늘 글을 비교해 달라진 점만 뽑고, 오늘 요약을 기억합니다",
        "Compares the summary kept by the last run with today's text, picks out only what changed and keeps today's summary",
    ),
    ("바로 실행", "Runs as is"),
    ("인터넷 필요", "Needs the internet"),
    ("단계 잇기", "Chained steps"),
    ("분기", "Branching"),
    ("정확한 계산", "Exact figures"),
    ("추출", "Extraction"),
    ("항목별 반복", "One run per item"),
    ("다시 쓰기", "Rewrite"),
    ("기억", "Memory"),
    ("샘플", "Samples"),
    (
        "예시 입력으로 시작해 넣자마자 돌아갑니다. 데모(Mock)에서는 흐름은 그대로, 글은 데모 글입니다",
        "They start from an example input and run as soon as they are added. On the demo (Mock) the flow is real and the text is demo text",
    ),
    ("저장하지 않은 새 문서", "New document, not saved yet"),
    ("연결 순서", "Chain"),
    ("병렬", "Parallel"),
    ("모든 카드를", "All cards"),
    (
        "노드 만들기·찾기·정렬·되돌리기",
        "Make, find, arrange and undo nodes",
    ),
    (
        "왼쪽 메뉴를 다섯 칸으로 줄였습니다. {make}·{edit}은 이제 {node} 페이지에 있고, Alt+숫자도 새 순서를 따릅니다.",
        "The left menu now has five items. {make} and {edit} are on the {node} page now, and Alt+number follows the new order.",
    ),
    ("SNS에 올리기", "Post to a social network"),
    ("속성", "Details"),
    ("양식 값 추출", "Form values"),
    (
        "'{title}' 노드를 저장 앞에 넣었습니다. 실행하면 양식의 자리에 들어갈 값을 뽑습니다.",
        "'{title}' was put before the save. When it runs, it takes out the values for the form's placeholders.",
    ),
    ("양식을 읽는 중…", "Reading the form…"),
    ("채울 자리: {names}", "Placeholders to fill: {names}"),
    (
        "지금 들어오는 글로 모두 채워집니다",
        "The text coming in now fills them all",
    ),
    ("양식 다시 읽기", "Read the form again"),
    (
        "양식 파일을 고쳤으면 다시 읽어, 지금 들어오는 글로 채워지는지 봅니다",
        "Reads the form file again after you change it, and checks whether the text coming in now fills it",
    ),
    (
        "자리에 맞는 JSON 추출 노드 넣기",
        "Add a JSON node for these placeholders",
    ),
    (
        "양식의 자리 이름을 필드로 하는 JSON 추출 노드를 이 노드 앞에 넣습니다",
        "Puts a JSON extraction whose fields are the form's placeholder names before this node",
    ),
    (
        "양식의 '{place}' 행에 아래로 합친 칸이 있어 채우지 못합니다",
        "The form's '{place}' row has a cell joined downwards and cannot be filled",
    ),
    (
        "양식의 '{cell}' 칸에 넣을 글이 너무 깁니다 ({units}자, 엑셀 한 칸은 32,767자까지)",
        "The text for the form's '{cell}' cell is too long ({units} characters; an Excel cell holds 32,767)",
    ),
    (
        "양식의 머리글·바닥글에 넣을 글이 너무 깁니다 (255자까지)",
        "The text for the form's page header or footer is too long (255 characters at most)",
    ),
    (
        "시트 이름의 자리는 채우지 못합니다: {names}",
        "Placeholders in a sheet's name cannot be filled: {names}",
    ),
    (
        "양식의 수식을 계산하지 못했습니다",
        "The form's formulas could not be worked out",
    ),
    (
        "폴더를 읽지 못해 색인을 그대로 두었습니다: {folder} ({e})",
        "Could not read a folder, so the index is unchanged: {folder} ({e})",
    ),
    (
        "폴더에서 읽을 파일을 찾지 못해 색인을 그대로 두었습니다",
        "No readable file was found in the folders, so the index is unchanged",
    ),
    (
        "파일을 읽지 못해 이전 저장본(.bak)을 열었습니다. 원래 파일은 그대로 있고, 저장하면 새 이름을 묻습니다: {e}",
        "The file could not be read, so its earlier save (.bak) was opened. The file itself is unchanged, and saving asks for a new name: {e}",
    ),
    (
        "'{rel}': 윈도우에서 파일 이름으로 쓸 수 없습니다 (: * ? \" < > | , 끝의 점, CON·NUL 같은 이름)",
        "'{rel}': Windows cannot use this as a file name (: * ? \" < > | , a dot at the end, names like CON and NUL)",
    ),
    (
        "실패했거나 너무 길어 잘린 답 {n}개는 그대로 두었습니다.",
        "{n} answers that failed or were cut for length were left as they are.",
    ),
    (
        "평가할 노드 '{title}'이(가) 꺼져 있거나 비어 있어 시작하지 않았습니다.",
        "Not started: the node to grade, '{title}', is off or empty.",
    ),
    (
        "'{title}': 하위 캔버스의 '{file}'은(는) 그 캔버스가 있는 폴더나 파일 폴더 밖에 있어 읽지 않았습니다. 그 폴더로 옮기거나 바깥 캔버스에서 붙이세요",
        "'{title}': '{file}' in the sub-canvas is outside that canvas's folder and the file folder, so it was not read. Move it there, or attach it on the outer canvas",
    ),
    (
        "'{title}': 샌드박스 스킬은 하위 캔버스 안에서 실행할 수 없습니다",
        "'{title}': sandbox skills cannot run inside a sub-canvas",
    ),
    (
        "[잘림] 응답이 커서 앞 200KB만 받았습니다.",
        "[Cut] The response is large, so only the first 200 KB was received.",
    ),
];

fn en(key: &str) -> Option<&'static str> {
    // Built once: a frame looks up hundreds of strings. The first entry for a key wins.
    static MAP: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
        let mut map = HashMap::with_capacity(EN_TABLE.len());
        for &(k, v) in EN_TABLE.iter().chain(EN_RUNTIME) {
            map.entry(k).or_insert(v);
        }
        map
    });
    MAP.get(key).copied()
}

/// Every Korean key of the tables that starts with `prefix`: checks that must know a message
/// in every language are built from its keys (the failure marks of `node::fail_mark`).
pub(crate) fn keys_starting_with(prefix: &str) -> impl Iterator<Item = &'static str> + '_ {
    EN_TABLE
        .iter()
        .chain(EN_RUNTIME)
        .map(|&(key, _)| key)
        .filter(move |key| key.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_with_values_translate_around_the_values() {
        let en = |s: &str| translated(Lang::En, s);
        assert_eq!(
            en("입력 파일을 쓰지 못했습니다: 권한 없음"),
            "Could not write the input file: 권한 없음"
        );
        assert_eq!(
            en("report.pdf: 파일이 32MB보다 큽니다"),
            "report.pdf: the file is larger than 32 MB"
        );
        // Named and unnamed holes in one message.
        assert_eq!(
            en("서버의 MCP 버전 1.0을(를) 지원하지 않습니다 (지원: 2.0)"),
            "The server's MCP version 1.0 is not supported (supported: 2.0)"
        );
        // Unnamed holes go by position.
        assert_eq!(
            en("모르는 자리표시자: a (입력: b)"),
            "Unknown placeholder: a (inputs: b)"
        );
        // A known word in a hole reads in English too.
        assert_eq!(en("텔레그램: 전송 실패: x"), "Telegram: send failed: x");
        // A message nested in a message.
        assert_eq!(
            en("2번 노드 '요약': 순환 연결을 끊었습니다."),
            "Node 2 '요약': Broke a circular link."
        );
        assert_eq!(
            en("3번 노드 'A': 반복 프롬프트에 {{item}}이 없습니다."),
            "Node 3 'A': the repeat prompt has no {{item}}."
        );
    }

    /// I9: a name the person gave (quoted in the Korean source) stays as they wrote it in
    /// every language, also in the 12 that quote with „“, «», “” or 「」.
    #[test]
    fn a_quoted_name_is_not_translated_in_any_language() {
        // "요약" is also a key (Summarize): the node's title must not become that word.
        for lang in Lang::ALL {
            let out = translated(lang, "2번 노드 '요약': 순환 연결을 끊었습니다.");
            let head = (lang != Lang::Ko)
                .then(|| lookup(lang, "{}번 노드 '{}'"))
                .flatten()
                .unwrap_or("{}번 노드 '{}'")
                .replacen("{}", "2", 1)
                .replacen("{}", "요약", 1);
            assert!(out.starts_with(&head), "{}: {out}", lang.code());
        }
        assert_eq!(
            translated(Lang::Ru, "노드 '요약' 실행 실패."),
            "«요약»: сбой."
        );
    }

    #[test]
    fn a_message_of_another_shape_is_left_alone() {
        let en = |s: &str| translated(Lang::En, s);
        assert_eq!(en("입력 파일을"), "입력 파일을");
        assert_eq!(
            en("앞말 입력 파일을 쓰지 못했습니다: x"),
            "앞말 입력 파일을 쓰지 못했습니다: x"
        );
        assert_eq!(translated(Lang::Ko, "저장 실패: x"), "저장 실패: x");
        // Doubled braces are text: another word there is another message.
        assert_eq!(
            en("3번 노드 'A': 반복 프롬프트에 {{다른}}이 없습니다."),
            "Node 3 'A': 반복 프롬프트에 {{다른}}이 없습니다."
        );
        // Braces that are not holes are text.
        assert_eq!(
            en("{{env:…}}가 닫히지 않았습니다"),
            "{{env:…}} is not closed"
        );
    }

    #[test]
    fn every_runtime_entry_keeps_its_holes_in_english() {
        for (ko, english) in EN_RUNTIME {
            let (mut a, mut b) = (cut_at_holes(ko).holes, cut_at_holes(english).holes);
            a.sort_unstable();
            b.sort_unstable();
            assert_eq!(a, b, "{ko}");
        }
    }

    #[test]
    fn run_time_text_translates_when_known() {
        assert_eq!(
            translated(Lang::En, "프롬프트가 비어 있습니다"),
            "The prompt is empty"
        );
        assert_eq!(
            translated(Lang::Ko, "프롬프트가 비어 있습니다"),
            "프롬프트가 비어 있습니다"
        );
        assert_eq!(translated(Lang::En, "서버가 보낸 글"), "서버가 보낸 글");
    }

    /// `src` with its `#[cfg(test)]` items blanked (their lines kept, so line numbers hold):
    /// an item runs to its closing line at the attribute's indent, or is one line ending
    /// in `;`.
    fn without_test_items(src: &str) -> String {
        let lines: Vec<&str> = src.split('\n').collect();
        let mut out: Vec<&str> = Vec::with_capacity(lines.len());
        let mut i = 0;
        while i < lines.len() {
            let line = lines[i];
            if line.trim() != "#[cfg(test)]" {
                out.push(line);
                i += 1;
                continue;
            }
            let indent = line.len() - line.trim_start().len();
            out.push("");
            i += 1;
            let one_line = lines.get(i).is_some_and(|l| l.trim_end().ends_with(';'));
            while !one_line && i < lines.len() {
                let l = lines[i];
                let closes = l.len() - l.trim_start().len() == indent
                    && matches!(l.trim(), "}" | "};" | "]" | "];" | ")" | ");");
                out.push("");
                i += 1;
                if closes {
                    break;
                }
            }
            if one_line {
                out.push("");
                i += 1;
            }
        }
        out.join("\n")
    }

    /// Korean string literals in `src` that are a message: of `Err(…)`, `format!(…)`,
    /// `write!(f, …)`, `ok_or(…)`, a closure (`|| …`, `|_| …`, `|e| …`) or an error's
    /// variant (`JobError::Other(…)`), outside comments and `#[cfg(test)]` items, with
    /// their line numbers and whether they are a format string (its `{{` is one brace at
    /// run time). Escapes are read as Rust does (a `\` line break drops the indent).
    fn message_literals(src: &str) -> Vec<(String, usize, bool)> {
        let src = &without_test_items(src);
        let b = src.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            // Char literals ('"') and raw strings are not messages here; step over them.
            if b[i] == b'\'' && b.get(i + 2) == Some(&b'\'') {
                i += 3;
                continue;
            }
            if b[i] == b'\'' && b.get(i + 1) == Some(&b'\\') && b.get(i + 3) == Some(&b'\'') {
                i += 4;
                continue;
            }
            if b[i] != b'"' {
                i += 1;
                continue;
            }
            let raw = i > 0 && (b[i - 1] == b'r' || b[i - 1] == b'#');
            let (start, mut j) = (i, i + 1);
            let mut text = String::new();
            while j < b.len() && b[j] != b'"' {
                if b[j] == b'\\' && !raw {
                    match b.get(j + 1) {
                        Some(b'n') => text.push('\n'),
                        Some(b'"') => text.push('"'),
                        Some(b'\\') => text.push('\\'),
                        Some(b'\n') => {
                            j += 2;
                            while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
                                j += 1;
                            }
                            continue;
                        }
                        _ => {}
                    }
                    j += 2;
                    continue;
                }
                let ch = src[j..].chars().next().unwrap();
                text.push(ch);
                j += ch.len_utf8();
            }
            i = j + 1;
            if raw || !text.chars().any(|c| ('가'..='힣').contains(&c)) {
                continue;
            }
            let before = src[..start].trim_end();
            let format = ["format!(", "write!(f,"]
                .iter()
                .any(|opener| before.ends_with(opener));
            // `JobError::Other(`, `crate::llm::LlmError::Transport(`: an error's variant.
            let variant = before.strip_suffix('(').is_some_and(|b| {
                b.rsplit(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':'))
                    .next()
                    .is_some_and(|path| path.contains("Error::"))
            });
            if format
                || variant
                || ["Err(", "ok_or(", "||", "map_err(|_|", "map_err(|e|"]
                    .iter()
                    .any(|opener| before.ends_with(opener))
            {
                out.push((text, src[..start].matches('\n').count() + 1, format));
            }
        }
        out
    }

    /// The text `message` shows at run time with every value a plain `x`: a format
    /// string's `{{` is one brace and its `{…}` a value.
    fn filled(message: &str, format: bool) -> String {
        if !format {
            return message.to_string();
        }
        let mut out = String::new();
        let mut rest = message;
        while let Some(at) = rest.find(['{', '}']) {
            out.push_str(&rest[..at]);
            let tail = &rest[at..];
            if tail.starts_with("{{") || tail.starts_with("}}") {
                out.push_str(&tail[..1]);
                rest = &tail[2..];
            } else if let Some(close) = tail.strip_prefix('{').and_then(|t| t.find('}')) {
                out.push('x');
                rest = &tail[close + 2..];
            } else {
                out.push_str(&tail[..1]);
                rest = &tail[1..];
            }
        }
        out.push_str(rest);
        out
    }

    /// The source files the app is built from: every `src/*.rs` but the test-only modules
    /// (`#[cfg(test)] mod qc;` in main.rs).
    fn app_sources() -> Vec<(String, String)> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let read = |name: &str| {
            std::fs::read_to_string(dir.join(name))
                .unwrap()
                .replace("\r\n", "\n")
        };
        let main = read("main.rs");
        let test_only: Vec<String> = main
            .split("#[cfg(test)]\nmod ")
            .skip(1)
            .filter_map(|rest| rest.split_once(';').map(|(m, _)| format!("{m}.rs")))
            .collect();
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".rs") && !test_only.contains(n))
            .collect();
        names.sort();
        names
            .into_iter()
            .map(|n| {
                let text = read(&n);
                (n, text)
            })
            .collect()
    }

    /// Every Korean message of every source file reads in English through `translated`,
    /// the way job errors (`JobError::display`), statuses and notices reach the screen:
    /// a message without an entry showed Korean in all 33 other languages (100-odd job
    /// errors did, the scan read four files). Static and exact: a new message without an
    /// entry fails here.
    #[test]
    fn korean_messages_shown_through_translation_have_english() {
        // Text written for a model, not shown to a person.
        const FOR_THE_MODEL: &[&str] = &[
            "[{}] {} · {}–{}줄 · {:.2}\n{}",
            "\n\n[첨부 파일이 잘렸습니다: 전체 {total}자 중 앞 {room}자만 포함]",
            "\n[첨부 파일이 잘렸습니다: 전체 {total}자 중 앞 {MAX_FILE_CHARS}자만 포함]",
            "[이 스킬의 다음 절은 길이 한도로 빠졌습니다: {}]\n",
        ];
        // Not a message: text read back as it is (an attached workbook's sheet marker, a
        // transcript's speaker labels), the characters a figure may hold, and (by their
        // start, below) the XML of a generated file and the demo model's answer.
        const NOT_A_MESSAGE: &[&str] = &[
            "[시트 {name}]\n",
            "[시트 {name} (숨긴 시트)]\n",
            "[글 {name}]\n",
            "화자 {n}: {t}",
            // A number format of a workbook.
            "{code}\"원\"",
            " .,%+-−~$₩€£¥원만억천개명건배회x×()",
        ];
        let not_a_message = |m: &str| {
            NOT_A_MESSAGE.contains(&m)
                || m.starts_with('<')
                || m.starts_with("{XML_HEAD}")
                || m.starts_with("[개별 출력]")
                // What an AI is told of the web search, with a Korean example in it.
                || m.starts_with("[Web search]\nToday is")
        };
        // Other branches' items (12-19): a transcript job's progress (voice) and the lines
        // of a version comparison (documents) are to go through `t` where they are made.
        const MADE_IN_PLACE: &[&str] = &[
            "{name} · Gnani · 올리는 중",
            "{name} · Gemini · 올리는 중",
            "{name} · Gemini · 받아 적는 중",
            "{name} · RTZR · 올리는 중",
            "{name} · CLOVA · 올리는 중",
            "{name} · CLOVA · 동기 처리 중",
            "{sec}초",
            "{m}분 {sec}초",
            "{h}시간 {m}분",
            "~ '{}' → '{}': 제목",
            "~ '{name}': 모드 {} → {}",
            "~ '{name}': 프롬프트 +{plus}줄 −{minus}줄",
            "~ '{name}': 시스템 지시",
            "~ '{name}': 연결",
            "~ '{name}': 세부 설정",
        ];
        let mut missing = Vec::new();
        let mut seen = 0;
        for (file, text) in app_sources() {
            for (message, line, format) in message_literals(&text) {
                seen += 1;
                let exempt = FOR_THE_MODEL.contains(&message.as_str())
                    || MADE_IN_PLACE.contains(&message.as_str())
                    || not_a_message(&message);
                let english = translated(Lang::En, &filled(&message, format));
                let korean_left = english.chars().any(|c| ('가'..='힣').contains(&c));
                if korean_left && !exempt {
                    missing.push(format!("{file}:{line}: {message}"));
                }
            }
        }
        assert!(seen >= 300, "the scan found only {seen} messages");
        assert!(missing.is_empty(), "영어 번역이 없는 메시지: {missing:#?}");
        // A filled-in message reads in English around its values.
        assert_eq!(
            translated(Lang::En, "3번째 줄이 JSON이 아닙니다: expected value"),
            "Line 3 is not JSON: expected value"
        );
        assert_eq!(
            translated(Lang::En, "임베딩 수가 맞지 않습니다 (4개 보냄, 3개 받음)"),
            "The embedding count does not match (4 sent, 3 received)"
        );
    }

    #[test]
    fn the_message_scan_reads_rust_strings() {
        let src = "fn a() {\n    // Err(\"주석\")\n    let q = '\"';\n    return Err(\"첫째\".into());\n    x.ok_or_else(|| format!(\"둘째 {e}\"));\n    y.map(|_| \"셋째\");\n    Err(\"이어진 \\\n        글\")\n}\n";
        let found: Vec<String> = message_literals(src)
            .into_iter()
            .map(|(m, _, _)| m)
            .collect();
        assert_eq!(found, ["첫째", "둘째 {e}", "이어진 글"]);
        // An error's variant, a `map_err` closure and a `Display`; a test item is skipped,
        // the code after it is read.
        let src = "fn b() {\n    JobError::Other(\"넷째\".into());\n    r.map_err(|_| \"다섯째\");\n    write!(f, \"여섯째 {{x}} {e}\")\n}\n#[cfg(test)]\nfn fake(\n    a: u8,\n) -> R {\n    Err(\"시험\".into())\n}\n#[cfg(test)]\nuse x::y;\nfn c() {\n    crate::llm::LlmError::Transport(\"일곱째\".into());\n}\n";
        let found: Vec<(String, usize, bool)> = message_literals(src);
        let words: Vec<&str> = found.iter().map(|(m, _, _)| m.as_str()).collect();
        assert_eq!(words, ["넷째", "다섯째", "여섯째 {{x}} {e}", "일곱째"]);
        assert_eq!(found[3].1, 15, "line numbers hold past a skipped item");
        assert!(found[2].2 && !found[0].2);
        assert_eq!(filled(&found[2].0, true), "여섯째 {x} x");
        assert_eq!(
            filled("{{env:…}}가 닫히지 않았습니다", false),
            "{{env:…}}가 닫히지 않았습니다"
        );
    }

    /// A message made of known parts reads in English: a name or a service before its
    /// error, a detail after it.
    #[test]
    fn a_known_message_after_a_name_or_before_a_detail_translates() {
        let en = |s: &str| translated(Lang::En, s);
        assert_eq!(
            en("a.wav: 녹음에 소리가 없습니다 (ERROR_AUDIO_EMPTY x)"),
            "a.wav: The recording has no sound (ERROR_AUDIO_EMPTY x)"
        );
        assert_eq!(
            en("RTZR 사용량 한도를 넘었습니다 ({\"code\":\"A0001\"})"),
            "The RTZR usage limit was exceeded ({\"code\":\"A0001\"})"
        );
        assert_eq!(
            en("notes.txt: 파일이 너무 큽니다"),
            "notes.txt: The file is too large"
        );
        // Problems joined one per line (a crawl that read no page).
        assert_eq!(
            en("내부 주소라서 건너뜀: http://10.0.0.1/\nrobots.txt가 막은 페이지: http://x/"),
            "Skipped, an internal address: http://10.0.0.1/\nPage blocked by robots.txt: http://x/"
        );
        // An app hint before the server's body, as a job error shows it.
        let shown = crate::run::JobError::ApiStatus(
            429,
            "RTZR 사용량 한도를 넘었습니다 ({\"code\":\"A0001\"})".to_string(),
        )
        .display(Lang::En);
        assert!(
            shown.contains("The RTZR usage limit was exceeded ({"),
            "{shown}"
        );
        // Unknown parts are left as they are.
        assert_eq!(en("a: 모르는 말 (x)"), "a: 모르는 말 (x)");
        let de = translated(Lang::De, "a.wav: 녹음에 소리가 없습니다 (x)");
        assert!(de.starts_with("a.wav: ") && de.ends_with(" (x)"), "{de}");
        assert!(!de.chars().any(|c| ('가'..='힣').contains(&c)), "{de}");
    }

    #[test]
    fn a_first_run_reads_the_system_language_when_the_app_speaks_it() {
        for (tag, want) in [
            ("ko-KR", Lang::Ko),
            ("ko_KR.UTF-8", Lang::Ko),
            ("KO", Lang::Ko),
            ("en-US", Lang::En),
            ("ja_JP.UTF-8", Lang::Ja),
            ("zh-CN", Lang::ZhCn),
            ("zh_SG", Lang::ZhCn),
            ("zh-TW", Lang::ZhTw),
            ("zh-Hant-HK", Lang::ZhTw),
            ("pt_BR.UTF-8", Lang::Pt),
            ("nn-NO", Lang::Nb),
            ("tl-PH", Lang::Fil),
            ("sr-Cyrl-RS", Lang::Sr),
            // Languages the app does not speak, and no language, are English.
            ("hi-IN", Lang::En),
            ("ar_EG", Lang::En),
            ("C", Lang::En),
            ("", Lang::En),
        ] {
            assert_eq!(Lang::from_locale(tag), want, "{tag:?}");
        }
        // A Mac opened from the Finder: the first of its languages decides.
        let mac = "(\n    \"ko-KR\",\n    \"en-US\"\n)\n";
        assert_eq!(super::first_apple_language(mac), "ko-KR");
        assert_eq!(super::first_apple_language("(\n    en,\n    ko\n)"), "en");
        assert_eq!(super::first_apple_language("()"), "");
        // Every language reads back from its own tag.
        for lang in Lang::ALL {
            assert_eq!(Lang::from_locale(lang.code()), lang, "{lang:?}");
        }
    }

    /// Windows' language ids reach the same languages (Chinese, Croatian and Serbian by
    /// their sublanguage).
    #[test]
    fn windows_language_ids_read_as_their_languages() {
        let lang = |id: u16| Lang::from_locale(langid_tag(id));
        assert_eq!(lang(0x0412), Lang::Ko);
        assert_eq!(lang(0x0409), Lang::En);
        assert_eq!(lang(0x0804), Lang::ZhCn);
        assert_eq!(lang(0x0404), Lang::ZhTw);
        assert_eq!(lang(0x0C04), Lang::ZhTw);
        assert_eq!(lang(0x0411), Lang::Ja);
        assert_eq!(lang(0x0416), Lang::Pt);
        assert_eq!(lang(0x041A), Lang::Hr);
        assert_eq!(lang(0x0C1A), Lang::Sr);
        assert_eq!(lang(0x0439), Lang::En, "Hindi is not offered");
        // I12: the neutral Traditional Chinese is Traditional; Bosnian goes by its letters.
        assert_eq!(lang(0x7C04), Lang::ZhTw);
        assert_eq!(lang(0x0004), Lang::ZhCn);
        assert_eq!(lang(0x141A), Lang::Hr, "Bosnian (Latin)");
        assert_eq!(lang(0x781A), Lang::Hr, "Bosnian");
        assert_eq!(lang(0x201A), Lang::Sr, "Bosnian (Cyrillic)");
        assert_eq!(Lang::from_locale("bs-BA"), Lang::Hr);
        assert_eq!(Lang::from_locale("bs-Cyrl-BA"), Lang::Sr);
        // Serbian in Latin letters stays Serbian: the language, which its readers read in
        // both scripts, over the letters.
        assert_eq!(lang(0x241A), Lang::Sr, "Serbian (Latin, Serbia)");
    }

    /// Settings saved before (as "ko"/"en") still read, and every language round-trips.
    #[test]
    fn languages_save_as_their_tags() {
        assert_eq!(serde_json::from_str::<Lang>("\"ko\"").unwrap(), Lang::Ko);
        assert_eq!(serde_json::from_str::<Lang>("\"en\"").unwrap(), Lang::En);
        for lang in Lang::ALL {
            let saved = serde_json::to_string(&lang).unwrap();
            assert_eq!(saved, format!("\"{}\"", lang.code()));
            assert_eq!(serde_json::from_str::<Lang>(&saved).unwrap(), lang);
        }
    }

    /// The keys in the order of the tables, the first entry of a key winning (as the app).
    fn all_keys() -> Vec<(&'static str, &'static str)> {
        let mut seen = std::collections::HashSet::new();
        EN_TABLE
            .iter()
            .chain(EN_RUNTIME)
            .filter(|(k, _)| seen.insert(*k))
            .copied()
            .collect()
    }

    fn holes_of(s: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = s;
        while let Some(open) = rest.find('{') {
            let double = rest[open..].starts_with("{{");
            let end = if double {
                rest[open..].find("}}").map(|e| e + 2)
            } else {
                rest[open..].find('}').map(|e| e + 1)
            };
            let Some(end) = end else { break };
            let piece = &rest[open..open + end];
            let inner = piece.trim_matches(['{', '}']);
            if double || inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                out.push(piece.to_string());
            }
            rest = &rest[open + end..];
        }
        out.sort();
        out
    }

    /// The packed tables hold what the locale files say, all of it, for every language that
    /// has a file; Korean and English have none.
    #[test]
    fn the_packed_tables_are_the_locale_files() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/locales");
        for lang in Lang::ALL {
            let file = dir.join(format!("{}.json", lang.code()));
            let Some(table) = locale(lang) else {
                assert!(matches!(lang, Lang::Ko | Lang::En) && !file.exists());
                continue;
            };
            let text = std::fs::read_to_string(&file).unwrap();
            let said: HashMap<String, String> = serde_json::from_str(&text).unwrap();
            assert!(said.len() > 2000, "{lang:?}");
            for (ko, text) in &said {
                assert_eq!(table.get(ko), Some(text.as_str()), "{lang:?}: {ko}");
            }
            assert_eq!(
                table.0.iter().filter(|s| **s != "\u{1}").count(),
                said.len()
            );
        }
        // Each text once: "[저장됨]" of 34 languages, the ones that say the same together.
        let marks = in_every_language("[저장됨] {path}");
        assert!(marks.contains(&"[저장됨] {path}") && marks.contains(&"[Saved] {path}"));
        assert!(marks.len() > 20 && marks.len() <= Lang::ALL.len());
    }

    /// Every language has every key, with the English's placeholders and line breaks: a
    /// lost `{n}` would print the brace, a lost line break run two lines together.
    #[test]
    fn every_language_has_every_key_with_its_placeholders() {
        let keys = all_keys();
        for lang in Lang::ALL {
            let Some(table) = locale(lang) else {
                continue;
            };
            let mut problems = Vec::new();
            for (ko, en) in &keys {
                match table.get(ko) {
                    None => problems.push(format!("missing: {ko}")),
                    Some(text) => {
                        if holes_of(text) != holes_of(en)
                            || text.matches('\n').count() != en.matches('\n').count()
                        {
                            problems.push(format!("holes: {ko} -> {text}"));
                        }
                    }
                }
            }
            assert!(
                problems.is_empty(),
                "{lang:?}: {} problems, first {:?}",
                problems.len(),
                &problems[..problems.len().min(5)]
            );
        }
    }

    /// D1, D3: the words a node reads (`group:`, `columns:` of the data analysis, a field
    /// type such as `(number)`) stay verbatim in every language: typed as translated
    /// (`grupp:`, `(tal)`), the analysis silently left the grouping out.
    #[test]
    fn every_language_keeps_the_grammar_words() {
        let grammar = regex::Regex::new(
            r"(?:^|[\s(·—–])((?:group by|group|columns|column):)|\w (\((?:number|integer|int|boolean|bool|list|array|string|text)\)):",
        )
        .unwrap();
        let words = |text: &str| -> Vec<String> {
            grammar
                .captures_iter(text)
                .filter_map(|c| c.get(1).or(c.get(2)).map(|m| m.as_str().to_string()))
                .collect()
        };
        let mut checked = 0;
        let mut problems = Vec::new();
        for (ko, en) in all_keys() {
            let want = words(en);
            if want.is_empty() {
                continue;
            }
            checked += 1;
            for lang in Lang::ALL {
                let Some(text) = locale(lang).and_then(|table| table.get(ko)) else {
                    continue;
                };
                let lost: Vec<&String> =
                    want.iter().filter(|w| !text.contains(w.as_str())).collect();
                if !lost.is_empty() {
                    problems.push(format!("{}: {lost:?} in {text}", lang.code()));
                }
            }
        }
        assert!(checked >= 5, "only {checked} keys hold grammar words");
        assert!(problems.is_empty(), "{problems:#?}");
    }

    /// D2: a piece joined to the text before or after it (" · 입력 {n}개…") keeps the
    /// separator the English has, so it is not glued to its neighbour. Chinese and Japanese
    /// may open with a bracket instead of the space (their own typography, D5).
    #[test]
    fn fragments_keep_their_separators() {
        fn lead(s: &str) -> &str {
            let rest = s.trim_start();
            let rest = rest
                .strip_prefix(['·', '•', '—', '–', '|'])
                .map_or(rest, str::trim_start);
            &s[..s.len() - rest.len()]
        }
        fn trail(s: &str) -> &str {
            let rest = s.trim_end();
            let rest = rest
                .strip_suffix(['·', '•', '—', '–', '|'])
                .map_or(rest, str::trim_end);
            &s[rest.len()..]
        }
        let mut problems = Vec::new();
        for (ko, en) in all_keys() {
            if lead(en).is_empty() && trail(en).is_empty() {
                continue;
            }
            for lang in Lang::ALL {
                let Some(text) = locale(lang).and_then(|table| table.get(ko)) else {
                    continue;
                };
                let bracket = matches!(lang, Lang::Ja | Lang::ZhCn | Lang::ZhTw)
                    && lead(en) == " "
                    && lead(text).is_empty()
                    && text.starts_with(['（', '「', '【', '(']);
                if (lead(text) != lead(en) && !bracket) || trail(text) != trail(en) {
                    problems.push(format!("{}: {en:?} -> {text:?}", lang.code()));
                }
            }
        }
        assert!(problems.is_empty(), "{problems:#?}");
    }

    /// D4: a Korean key has one English meaning. The first entry wins, so a second
    /// ("대기" Idle beside Wait, "토큰" Token beside Tokens) was never shown.
    #[test]
    fn no_key_has_two_english_meanings() {
        let mut first: HashMap<&str, &str> = HashMap::new();
        let mut twice = Vec::new();
        for &(ko, en) in EN_TABLE.iter().chain(EN_RUNTIME) {
            match first.get(ko) {
                Some(&seen) if seen != en => twice.push(format!("{ko}: {seen:?} / {en:?}")),
                Some(_) => {}
                None => {
                    first.insert(ko, en);
                }
            }
        }
        assert!(twice.is_empty(), "{twice:#?}");
    }

    /// A language looks its keys up in its own table, fills templates with its own words,
    /// and falls back to English, then Korean, for a key it lacks.
    #[test]
    fn other_languages_translate_and_fall_back() {
        for lang in Lang::ALL
            .into_iter()
            .filter(|l| !matches!(l, Lang::Ko | Lang::En))
        {
            let saved = t(lang, "저장");
            assert!(!saved.is_empty() && saved != "저장", "{lang:?}: {saved}");
            assert_eq!(t(lang, "없는 키"), "없는 키");
        }
        assert_eq!(
            Some(t(Lang::Ja, "저장")),
            locale(Lang::Ja).unwrap().get("저장")
        );
        // A run-time message with a value, in the language's own words around the value.
        let ja = translated(Lang::Ja, "실행 모드: 순차");
        assert_ne!(ja, "실행 모드: 순차");
        assert!(!ja.contains("실행 모드"), "{ja}");
    }

    /// First run (no save file) on an English system: the app, and the sample cards it
    /// makes, start in English. A saved configuration keeps its language.
    #[test]
    fn a_first_run_starts_in_the_system_language_and_a_saved_one_keeps_its_own() {
        let path = crate::store::store_path().unwrap();
        let _ = std::fs::remove_file(&path);
        FAKE_LOCALE.with(|f| *f.borrow_mut() = Some("en-US".into()));
        let ctx = eframe::egui::Context::default();
        let app = crate::state::App::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        assert_eq!(app.config.lang, Lang::En);
        assert!(
            app.nodes
                .iter()
                .any(|n| n.title == t(Lang::En, "아이디어 1")),
            "samples in English: {:?}",
            app.nodes.iter().map(|n| &n.title).collect::<Vec<_>>()
        );
        // Saved in Korean, opened on the same English system: still Korean.
        let mut doc = app.snapshot();
        doc.config.lang = Lang::Ko;
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        crate::store::save_to(&path, &doc).unwrap();
        let again = crate::state::App::new(&eframe::CreationContext::_new_kittest(ctx));
        FAKE_LOCALE.with(|f| *f.borrow_mut() = None);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(crate::store::backup_path(&path));
        assert_eq!(again.config.lang, Lang::Ko);
    }

    /// I10: a save file that cannot be read keeps no language either: an English system
    /// starts in English (it started in Korean), its notice and samples too.
    #[test]
    fn an_unreadable_save_starts_in_the_system_language() {
        let path = crate::store::store_path().unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let _ = std::fs::remove_file(crate::store::backup_path(&path));
        std::fs::write(&path, "{\"nodes\":[{\"broken").unwrap();
        FAKE_LOCALE.with(|f| *f.borrow_mut() = Some("en-US".into()));
        let ctx = eframe::egui::Context::default();
        let app = crate::state::App::new(&eframe::CreationContext::_new_kittest(ctx));
        FAKE_LOCALE.with(|f| *f.borrow_mut() = None);
        let dir = path.parent().unwrap();
        let stem = path.file_stem().unwrap().to_string_lossy().to_string();
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with(&stem) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        assert_eq!(app.config.lang, Lang::En);
        assert!(
            !app.status.chars().any(|c| ('가'..='힣').contains(&c)),
            "{}",
            app.status
        );
        assert!(
            app.nodes
                .iter()
                .any(|n| n.title == t(Lang::En, "아이디어 1")),
            "samples in English"
        );
    }

    #[test]
    fn known_keys_translate() {
        assert_eq!(t(Lang::En, "복제"), "Clone");
        assert_eq!(t(Lang::En, "실행 모드:"), "Run mode:");
        assert_eq!(t(Lang::Ko, "복제"), "복제");
    }

    #[test]
    fn missing_key_falls_back_to_korean() {
        assert_eq!(t(Lang::En, "없는 키"), "없는 키");
    }

    #[test]
    fn templates_keep_placeholders() {
        let s = t(Lang::En, "노드 '{}' 삭제됨.").replace("{}", "A");
        assert_eq!(s, "Deleted 'A'.");
    }

    /// Check that every key used via t() across all sources has an English entry.
    /// Without an English entry the Korean shows through and hides the gap, so
    /// this test fails if even one key is missing.
    #[test]
    fn every_ui_key_has_english() {
        // Every source file, read from disk: a hand-kept list missed alarm.rs, schedule.rs,
        // media.rs and others, so their keys were never checked.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "rs"))
            .collect();
        files.sort();
        assert!(files.len() >= 20, "source scan found only {files:?}");
        let texts: Vec<String> = files
            .iter()
            // rustc reads a CRLF checkout as LF: a key broken over lines is "\n" at run time.
            .map(|p| std::fs::read_to_string(p).unwrap().replace("\r\n", "\n"))
            .collect();
        let sources: Vec<&str> = texts.iter().map(String::as_str).collect();
        // Keys intentionally left untranslated: used only by fallback-behavior tests.
        const ALLOW_UNTRANSLATED: &[&str] = &["없는 키"];
        let mut missing: Vec<String> = Vec::new();
        for src in &sources {
            for key in extract_t_keys(src) {
                if !EN_TABLE.iter().any(|(k, _)| *k == key)
                    && !ALLOW_UNTRANSLATED.contains(&key)
                    && !missing.iter().any(|m| m == key)
                {
                    missing.push(key.to_string());
                }
            }
        }
        assert!(missing.is_empty(), "영어 번역이 없는 키: {missing:?}");
    }

    /// Extract only the keys from t(first-arg, "key") calls in source.
    /// Skip t() inside strings/comments and lookalike names such as shorten(.
    fn extract_t_keys(src: &str) -> Vec<&str> {
        let b = src.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i + 1 < b.len() {
            // Raw strings (r"…", r#"…"#): their quotes are not the ends of strings. Read as
            // plain strings, a `"` inside one put the reader out of step for the rest of
            // the file, and every key after it went unchecked.
            if b[i] == b'r'
                && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_'))
                && (b[i + 1] == b'"' || b[i + 1] == b'#')
            {
                let mut j = i + 1;
                let mut hashes = 0;
                while j < b.len() && b[j] == b'#' {
                    hashes += 1;
                    j += 1;
                }
                if j < b.len() && b[j] == b'"' {
                    j += 1;
                    'raw: while j < b.len() {
                        if b[j] == b'"' && b[j + 1..].iter().take(hashes).all(|&c| c == b'#') {
                            j += 1 + hashes;
                            break 'raw;
                        }
                        j += 1;
                    }
                    i = j;
                    continue;
                }
            }
            // Character literals ('"', '\'', '가'): a quote inside one is not a string.
            // A lifetime ('a) has no closing quote and is left alone.
            if b[i] == b'\'' {
                if b[i + 1] == b'\\' {
                    // The escaped character itself may be a quote: look past it.
                    if let Some(k) = b[i + 3..].iter().take(12).position(|&c| c == b'\'') {
                        i += 4 + k;
                        continue;
                    }
                } else {
                    let len = match b[i + 1] {
                        c if c < 0x80 => 1,
                        c if c >= 0xF0 => 4,
                        c if c >= 0xE0 => 3,
                        _ => 2,
                    };
                    if b.get(i + 1 + len) == Some(&b'\'') {
                        i += 2 + len;
                        continue;
                    }
                }
            }
            // Skip string literals wholesale (including escapes).
            if b[i] == b'"' {
                let mut j = i + 1;
                while j < b.len() {
                    if b[j] == b'\\' {
                        j += 2;
                    } else if b[j] == b'"' {
                        break;
                    } else {
                        j += 1;
                    }
                }
                i = j + 1;
                continue;
            }
            // Skip single-line comments.
            if b[i] == b'/' && b[i + 1] == b'/' {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if b[i] == b't'
                && b[i + 1] == b'('
                && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_'))
            {
                // Skip the first argument and read the second-argument string.
                let mut j = i + 2;
                let mut depth = 0usize;
                let mut in_str = false;
                let mut key_start: Option<usize> = None;
                let mut key_end = 0usize;
                while j < b.len() {
                    let c = b[j];
                    if in_str {
                        if c == b'\\' {
                            j += 2;
                            continue;
                        }
                        if c == b'"' {
                            in_str = false;
                            if key_start.is_some() {
                                key_end = j;
                                break;
                            }
                        }
                        j += 1;
                        continue;
                    }
                    match c {
                        b'"' => {
                            in_str = true;
                            if depth == 0 && key_start.is_none() {
                                // Past the comma after the first argument, treat the first string as the key.
                                key_start = Some(j + 1);
                            }
                        }
                        b'(' => depth += 1,
                        b')' => {
                            if depth == 0 {
                                break;
                            }
                            depth -= 1;
                        }
                        _ => {}
                    }
                    j += 1;
                }
                // If the first argument contained a string (rare case), it is not a key.
                // Since t()'s first argument is an identifier, check that a comma
                // appeared before the string.
                if let Some(s) = key_start {
                    let before = &src[i..s];
                    if before.contains(',') {
                        out.push(&src[s..key_end]);
                    }
                }
                i = j + 1;
            } else {
                i += 1;
            }
        }
        out
    }

    /// A quote in a character literal or a raw string used to read as the start of a
    /// string and hid every key after it (38 in run.rs).
    #[test]
    fn extractor_reads_past_quote_chars_and_raw_strings() {
        let src = "let q = '\"'; let r = r#\"a \" b\"#; let e = '\\''; let k = '가';\nlet a = t(lang, \"복제\");";
        assert_eq!(extract_t_keys(src), vec!["복제"]);
    }

    #[test]
    fn extractor_finds_keys() {
        let src = "let a = t(lang, \"복제\");\nlet b = t(\n Lang::En, \"삭제\");\n// t(lang, \"주석\")\nshorten(\"x\");";
        // Skip keys inside comments.
        assert_eq!(extract_t_keys(src), vec!["복제", "삭제"]);
    }
}
