//! Korean font setup: loads OS system fonts and registers them with egui.
//!
//! Uses the runtime environment's system fonts instead of bundling font files in the repo.
//! Windows: probes Malgun Gothic (malgun.ttf), then Noto Sans CJK, in order.
//! macOS: Apple SD Gothic Neo, which every Mac has.
//! Linux: Noto Sans CJK (Ubuntu's own Korean font), then Nanum Gothic.

use eframe::egui::{Context, FontData, FontDefinitions, FontFamily, FontId, TextStyle};

/// Returns the installed font name, or `"기본"` on failure. The Korean UI's fonts (tests
/// that draw text).
#[cfg_attr(not(test), allow(dead_code))]
pub fn install(ctx: &Context) -> String {
    install_for(ctx, crate::i18n::Lang::Ko)
}

/// The fonts drawn before egui's own for the UI in `lang`, first to last, as
/// (key, name, font):
/// - a Chinese or Japanese UI: its own system font (Han characters take that language's
///   shapes), then the Korean font for Hangul;
/// - Korean and English: the Korean font (its Latin is the app's usual look);
/// - every other language: a Latin/Greek/Cyrillic font with Vietnamese marks, ə and ʻ
///   (Segoe UI), so a word is not drawn from two fonts, then the Korean font;
/// - last, a Chinese font unless one is already in: the language list shows "简体中文"
///   whatever the UI's language. And the Latin font, for the list's "Tiếng Việt".
pub(crate) fn font_chain(lang: crate::i18n::Lang) -> Vec<(String, String, FontData)> {
    use crate::i18n::Lang;
    let mut chain: Vec<(String, String, FontData)> = Vec::new();
    let cjk = find_cjk_font(lang, false);
    let latin_first = cjk.is_none() && !matches!(lang, Lang::Ko | Lang::En);
    if let Some((label, bytes)) = cjk {
        chain.push(("app-cjk".to_string(), label, bytes));
    }
    if latin_first && let Some((label, bytes)) = find_latin_font(false) {
        chain.push(("app-latin".to_string(), label, bytes));
    }
    if let Some((label, bytes)) = find_system_font() {
        chain.push(("app-korean".to_string(), label, bytes));
    }
    // A Japanese or Traditional Chinese UI's own font may draw the list's Chinese already:
    // then the Chinese font, some 20 MB, is not read for it.
    let han_missing = Lang::ALL
        .iter()
        .flat_map(|l| l.label().chars())
        .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
        .any(|c| !chain_has(&chain, c));
    if lang != Lang::ZhCn
        && han_missing
        && let Some((label, bytes)) = find_cjk_font(Lang::ZhCn, false)
    {
        chain.push(("app-han".to_string(), label, bytes));
    }
    if !latin_first && let Some((label, bytes)) = find_latin_font(false) {
        chain.push(("app-latin".to_string(), label, bytes));
    }
    chain
}

/// Whether a font of `chain` draws `c`.
fn chain_has(chain: &[(String, String, FontData)], c: char) -> bool {
    use skrifa::MetadataProvider as _;
    chain.iter().any(|(_, _, font)| {
        skrifa::FontRef::from_index(font.bytes(), font.index)
            .ok()
            .and_then(|face| face.charmap().map(c))
            .is_some_and(|glyph| glyph.to_u32() != 0)
    })
}

/// Installs `font_chain(lang)` with a bold face of the same kind. Returns the first font's
/// name, or `"기본"` when none was found.
pub fn install_for(ctx: &Context, lang: crate::i18n::Lang) -> String {
    let (fonts, name) = definitions(lang);
    ctx.set_fonts(fonts);
    #[cfg(not(test))]
    crate::theme::BOLD_FACE.store(true, std::sync::atomic::Ordering::Relaxed);

    // Default sizes for readability: 15px body, stronger heading hierarchy.
    ctx.all_styles_mut(|style| {
        style.text_styles.insert(
            TextStyle::Body,
            FontId::new(crate::theme::TEXT_BODY, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(crate::theme::TEXT_BODY, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(crate::theme::TEXT_HEADING, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new(crate::theme::TEXT_MONO, FontFamily::Monospace),
        );
        // egui's 9 px made error lines, badges and "retry in N s" hard to read.
        style.text_styles.insert(
            TextStyle::Small,
            FontId::new(crate::theme::TEXT_SMALL, FontFamily::Proportional),
        );
    });
    name
}

/// The fonts of `install_for` and the first one's name.
pub(crate) fn definitions(lang: crate::i18n::Lang) -> (FontDefinitions, String) {
    let mut fonts = FontDefinitions::default();
    // Read side by side: one after another, their files (50 MB) held the first window for
    // 150 ms after a restart.
    let (chain, emoji, bold_face, cjk_bold, latin_bold) = std::thread::scope(|s| {
        let emoji = crate::aside::spawn_in(s, find_emoji_font);
        let bold = crate::aside::spawn_in(s, find_bold_font);
        let cjk = crate::aside::spawn_in(s, || find_cjk_font(lang, true));
        let latin = crate::aside::spawn_in(s, || {
            use crate::i18n::Lang;
            let own = !matches!(lang, Lang::Ko | Lang::En);
            own.then(|| find_latin_font(true)).flatten()
        });
        let chain = font_chain(lang);
        (
            chain,
            emoji.and_then(|h| h.join().ok().flatten()),
            bold.and_then(|h| h.join().ok().flatten()),
            cjk.and_then(|h| h.join().ok().flatten()),
            latin.and_then(|h| h.join().ok().flatten()),
        )
    });
    let latin_first = chain.first().is_some_and(|(key, ..)| key == "app-latin");
    // A Korean or English UI is drawn in the Korean font: without it (no Malgun Gothic) the
    // chain started with the Chinese or Latin font, which have no Hangul, and the notice
    // that the default font is in use never came.
    let main = if matches!(lang, crate::i18n::Lang::Ko | crate::i18n::Lang::En) {
        chain.iter().find(|(key, ..)| key == "app-korean")
    } else {
        chain.first()
    };
    let name = main.map_or_else(|| "기본".to_string(), |(_, label, _)| label.clone());
    for (i, (key, _, font)) in chain.into_iter().enumerate() {
        fonts.font_data.insert(key.clone(), font.into());
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(i, key.clone());
        // Monospace keeps its fixed-width font first and only falls back for these; put
        // first, a proportional font would also draw all Latin text.
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push(key);
    }
    // Last of all, what none of those draw: an AI's answers are full of newer emoji (🟢, 🥇,
    // 🧠), and each was a box.
    if let Some((_, font)) = emoji {
        fonts.font_data.insert("app-emoji".to_string(), font.into());
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            let list = fonts.families.entry(family).or_default();
            list.push("app-emoji".to_string());
        }
    }
    // A bold face for titles and primary buttons: egui's `strong` only changes the color.
    // Falls back to the regular list, so a glyph missing in it still comes from there.
    let mut bold = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if let Some(font) = bold_face {
        fonts
            .font_data
            .insert("app-korean-bold".to_string(), font.into());
        bold.insert(0, "app-korean-bold".to_string());
    }
    if let Some((_, font)) = cjk_bold {
        fonts
            .font_data
            .insert("app-cjk-bold".to_string(), font.into());
        bold.insert(0, "app-cjk-bold".to_string());
    }
    if latin_first && let Some((_, font)) = latin_bold {
        fonts
            .font_data
            .insert("app-latin-bold".to_string(), font.into());
        bold.insert(0, "app-latin-bold".to_string());
    }
    fonts
        .families
        .insert(FontFamily::Name(crate::theme::BOLD_FAMILY.into()), bold);
    (fonts, name)
}

/// Apple SD Gothic Neo in `weight` (400 regular, 700 bold). One file holds every weight, some
/// 40 MB of it, so it is read once and both faces point into it.
#[cfg(target_os = "macos")]
fn apple_gothic(weight: f32) -> Option<FontData> {
    use skrifa::MetadataProvider as _;
    static FILE: std::sync::LazyLock<Vec<u8>> = std::sync::LazyLock::new(|| {
        std::fs::read("/System/Library/Fonts/AppleSDGothicNeo.ttc").unwrap_or_default()
    });
    let bytes: &'static [u8] = &FILE;
    let count = match skrifa::raw::FileRef::new(bytes).ok()? {
        skrifa::raw::FileRef::Collection(faces) => faces.len(),
        skrifa::raw::FileRef::Font(_) => 1,
    };
    let index = (0..count).find(|i| {
        skrifa::FontRef::from_index(bytes, *i).is_ok_and(|face| {
            face.attributes().weight.value() == weight && face.charmap().map('가').is_some()
        })
    })?;
    let mut font = FontData::from_static(bytes);
    font.index = index;
    Some(font)
}

/// The Korean fonts of Linux, best first: name, regular and bold file below a font folder.
/// Distributions put the same file in different places.
#[cfg(target_os = "linux")]
const LINUX_FONTS: [(&str, &str, &str); 11] = [
    // Ubuntu, Debian
    (
        "Noto Sans CJK KR",
        "opentype/noto/NotoSansCJK-Regular.ttc",
        "opentype/noto/NotoSansCJK-Bold.ttc",
    ),
    // Arch
    (
        "Noto Sans CJK KR",
        "noto-cjk/NotoSansCJK-Regular.ttc",
        "noto-cjk/NotoSansCJK-Bold.ttc",
    ),
    // Fedora, RHEL 10
    (
        "Noto Sans CJK KR",
        "google-noto-sans-cjk-fonts/NotoSansCJK-Regular.ttc",
        "google-noto-sans-cjk-fonts/NotoSansCJK-Bold.ttc",
    ),
    // RHEL 9
    (
        "Noto Sans CJK KR",
        "google-noto-cjk/NotoSansCJK-Regular.ttc",
        "google-noto-cjk/NotoSansCJK-Bold.ttc",
    ),
    // Alpine
    (
        "Noto Sans CJK KR",
        "noto/NotoSansCJK-Regular.ttc",
        "noto/NotoSansCJK-Bold.ttc",
    ),
    (
        "Noto Sans CJK KR",
        "NotoSansCJK-Regular.ttc",
        "NotoSansCJK-Bold.ttc",
    ),
    (
        "Noto Sans KR",
        "NotoSansKR-Regular.otf",
        "NotoSansKR-Bold.otf",
    ),
    (
        "Noto Sans KR",
        "NotoSansKR-Regular.ttf",
        "NotoSansKR-Bold.ttf",
    ),
    (
        "Noto Sans KR",
        "NotoSansCJKkr-Regular.otf",
        "NotoSansCJKkr-Bold.otf",
    ),
    (
        "Nanum Gothic",
        "truetype/nanum/NanumGothic.ttf",
        "truetype/nanum/NanumGothicBold.ttf",
    ),
    ("Nanum Gothic", "NanumGothic.ttf", "NanumGothicBold.ttf"),
];

/// The first of `LINUX_FONTS` installed. The bold face is that of the same font.
#[cfg(target_os = "linux")]
fn linux_korean(bold: bool) -> Option<(String, FontData)> {
    use skrifa::MetadataProvider as _;
    let dirs = crate::memofont::font_dirs();
    LINUX_FONTS.iter().find_map(|(label, regular, heavy)| {
        dirs.iter().find_map(|dir| {
            let file = font_file(&dir.join(if bold { heavy } else { regular }))?;
            let bytes: &[u8] = &file;
            let count = match skrifa::raw::FileRef::new(bytes).ok()? {
                skrifa::raw::FileRef::Collection(faces) => faces.len(),
                skrifa::raw::FileRef::Font(_) => 1,
            };
            // The collection holds the same letters as Japan, Korea and China draw them.
            let hangul = |i: &u32| {
                skrifa::FontRef::from_index(bytes, *i)
                    .is_ok_and(|face| face.charmap().map('가').is_some())
            };
            let korean = |i: &u32| {
                skrifa::FontRef::from_index(bytes, *i).is_ok_and(|face| {
                    face.localized_strings(skrifa::string::StringId::FAMILY_NAME)
                        .any(|name| name.to_string().starts_with("Noto Sans CJK KR"))
                })
            };
            let index = (0..count)
                .filter(hangul)
                .find(korean)
                .or_else(|| (0..count).find(hangul))?;
            Some((label.to_string(), FontData::from_blob(file.clone(), index)))
        })
    })
}

/// A font file's bytes, shared. While a chain (the UI's, a PNG's) holds a file, the next
/// chain gets the same bytes: each language change and each PNG read every file of its
/// chain again, tens of MB on the UI thread. A file no chain holds any more is let go, so
/// only the current chain's fonts stay in memory.
fn font_file(path: &std::path::Path) -> Option<std::sync::Arc<Vec<u8>>> {
    use std::sync::{Arc, Weak};
    type Files = std::collections::HashMap<std::path::PathBuf, Weak<Vec<u8>>>;
    static FILES: std::sync::LazyLock<std::sync::Mutex<Files>> =
        std::sync::LazyLock::new(Default::default);
    #[cfg(test)]
    if path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| tests::HIDDEN.with_borrow(|hidden| hidden.contains(&n)))
    {
        return None;
    }
    let mut files = FILES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(bytes) = files.get(path).and_then(Weak::upgrade) {
        return Some(bytes);
    }
    let bytes = Arc::new(std::fs::read(path).ok().filter(|b| !b.is_empty())?);
    files.retain(|_, held| held.strong_count() > 0);
    files.insert(path.to_path_buf(), Arc::downgrade(&bytes));
    Some(bytes)
}

/// The face of a font file to use: in a collection, the first face whose family name starts
/// with `family` and has `probe`, else the first face with `probe`, else the first face.
fn pick_face(file: std::sync::Arc<Vec<u8>>, family: &str, probe: char) -> FontData {
    use skrifa::MetadataProvider as _;
    let bytes: &[u8] = &file;
    let count = match skrifa::raw::FileRef::new(bytes) {
        Ok(skrifa::raw::FileRef::Collection(faces)) => faces.len(),
        _ => 1,
    };
    let has = |i: &u32| {
        skrifa::FontRef::from_index(bytes, *i).is_ok_and(|face| face.charmap().map(probe).is_some())
    };
    let named = |i: &u32| {
        skrifa::FontRef::from_index(bytes, *i).is_ok_and(|face| {
            face.localized_strings(skrifa::string::StringId::FAMILY_NAME)
                .any(|name| name.to_string().starts_with(family))
        })
    };
    let index = (0..count)
        .filter(has)
        .find(named)
        .or_else(|| (0..count).find(has))
        .unwrap_or(0);
    FontData::from_blob(file.clone(), index)
}

/// The first of `files` (below a font folder of the system) that reads, as (label, font).
fn first_font(files: &[(&str, &str)], family: &str, probe: char) -> Option<(String, FontData)> {
    let dirs = crate::memofont::font_dirs();
    files.iter().find_map(|(label, file)| {
        dirs.iter().find_map(|dir| {
            let bytes = font_file(&dir.join(file))?;
            Some((label.to_string(), pick_face(bytes, family, probe)))
        })
    })
}

/// The system font of a Chinese or Japanese UI (`None` for other languages): Microsoft
/// YaHei, JhengHei and Yu Gothic on Windows, Hiragino and Heiti on macOS, Noto Sans CJK on
/// Linux (the collection's face of that language).
fn find_cjk_font(lang: crate::i18n::Lang, bold: bool) -> Option<(String, FontData)> {
    use crate::i18n::Lang;
    // The Noto collection's file below each distribution's font folder.
    const NOTO_DIRS: [&str; 6] = [
        "opentype/noto/",
        "noto-cjk/",
        "google-noto-sans-cjk-fonts/",
        "google-noto-cjk/",
        "noto/",
        "",
    ];
    let (family, probe, files): (&str, char, &[(&str, &str)]) = match (lang, bold) {
        (Lang::ZhCn, false) => (
            "Noto Sans CJK SC",
            '简',
            &[
                ("Microsoft YaHei", "msyh.ttc"),
                ("SimSun", "simsun.ttc"),
                ("Hiragino Sans GB", "Hiragino Sans GB.ttc"),
                ("Heiti SC", "STHeiti Light.ttc"),
            ],
        ),
        (Lang::ZhCn, true) => (
            "Noto Sans CJK SC",
            '简',
            &[
                ("Microsoft YaHei Bold", "msyhbd.ttc"),
                ("Heiti SC", "STHeiti Medium.ttc"),
            ],
        ),
        (Lang::ZhTw, false) => (
            "Noto Sans CJK TC",
            '體',
            &[
                ("Microsoft JhengHei", "msjh.ttc"),
                ("Heiti TC", "STHeiti Light.ttc"),
            ],
        ),
        (Lang::ZhTw, true) => (
            "Noto Sans CJK TC",
            '體',
            &[
                ("Microsoft JhengHei Bold", "msjhbd.ttc"),
                ("Heiti TC", "STHeiti Medium.ttc"),
            ],
        ),
        (Lang::Ja, false) => (
            "Noto Sans CJK JP",
            'あ',
            &[
                ("Yu Gothic", "YuGothM.ttc"),
                ("Meiryo", "meiryo.ttc"),
                ("MS Gothic", "msgothic.ttc"),
                ("Hiragino Sans", "ヒラギノ角ゴシック W3.ttc"),
            ],
        ),
        (Lang::Ja, true) => (
            "Noto Sans CJK JP",
            'あ',
            &[
                ("Yu Gothic Bold", "YuGothB.ttc"),
                ("Hiragino Sans", "ヒラギノ角ゴシック W6.ttc"),
            ],
        ),
        _ => return None,
    };
    if let Some(found) = first_font(files, family, probe) {
        return Some(found);
    }
    let file = if bold {
        "NotoSansCJK-Bold.ttc"
    } else {
        "NotoSansCJK-Regular.ttc"
    };
    let noto: Vec<(&str, String)> = NOTO_DIRS
        .iter()
        .map(|dir| (family, format!("{dir}{file}")))
        .collect();
    let noto: Vec<(&str, &str)> = noto.iter().map(|(l, f)| (*l, f.as_str())).collect();
    first_font(&noto, family, probe)
}

/// A font with Latin (Vietnamese marks, ə, ʻ, ș), Greek and Cyrillic: Segoe UI on Windows,
/// Arial Unicode on macOS, Noto Sans or DejaVu Sans on Linux.
fn find_latin_font(bold: bool) -> Option<(String, FontData)> {
    let files: &[(&str, &str)] = if bold {
        &[
            ("Segoe UI", "segoeuib.ttf"),
            ("Noto Sans", "truetype/noto/NotoSans-Bold.ttf"),
            ("Noto Sans", "google-noto/NotoSans-Bold.ttf"),
            ("Noto Sans", "noto/NotoSans-Bold.ttf"),
            ("DejaVu Sans", "truetype/dejavu/DejaVuSans-Bold.ttf"),
            ("DejaVu Sans", "dejavu-sans-fonts/DejaVuSans-Bold.ttf"),
            ("DejaVu Sans", "dejavu/DejaVuSans-Bold.ttf"),
            ("DejaVu Sans", "TTF/DejaVuSans-Bold.ttf"),
        ]
    } else {
        &[
            ("Segoe UI", "segoeui.ttf"),
            ("Arial Unicode", "Arial Unicode.ttf"),
            ("Noto Sans", "truetype/noto/NotoSans-Regular.ttf"),
            ("Noto Sans", "google-noto/NotoSans-Regular.ttf"),
            ("Noto Sans", "noto/NotoSans-Regular.ttf"),
            ("DejaVu Sans", "truetype/dejavu/DejaVuSans.ttf"),
            ("DejaVu Sans", "dejavu-sans-fonts/DejaVuSans.ttf"),
            ("DejaVu Sans", "dejavu/DejaVuSans.ttf"),
            ("DejaVu Sans", "TTF/DejaVuSans.ttf"),
        ]
    };
    first_font(files, "", 'ế')
}

/// A font that draws emoji as outlines: Segoe UI Emoji (its plain shapes) or Segoe UI Symbol
/// on Windows, Noto Sans Symbols 2 or Symbola on Linux. The Mac's emoji are pictures, which
/// egui does not draw.
fn find_emoji_font() -> Option<(String, FontData)> {
    let files = [
        ("Segoe UI Emoji", "seguiemj.ttf"),
        ("Segoe UI Symbol", "seguisym.ttf"),
        (
            "Noto Sans Symbols 2",
            "truetype/noto/NotoSansSymbols2-Regular.ttf",
        ),
        (
            "Noto Sans Symbols 2",
            "google-noto/NotoSansSymbols2-Regular.ttf",
        ),
        ("Noto Sans Symbols 2", "noto/NotoSansSymbols2-Regular.ttf"),
        ("Symbola", "truetype/ancient-scripts/Symbola_hint.ttf"),
    ];
    // (A green circle.)
    let (label, font) = first_font(&files, "", '\u{1F7E2}')?;
    // As large as the letters beside them, and in their line: Segoe's stood over it (its
    // ascent is that of its small letters).
    let (scale, down) = if label == "Segoe UI Emoji" {
        (0.85, 0.16)
    } else {
        (0.9, 0.0)
    };
    let tweak = eframe::egui::FontTweak {
        scale,
        y_offset_factor: down,
        ..Default::default()
    };
    Some((label, font.tweak(tweak)))
}

/// The bold face of the Korean font (Malgun Gothic, Apple SD Gothic Neo, Noto Sans CJK), when
/// the system has it.
fn find_bold_font() -> Option<FontData> {
    #[cfg(target_os = "windows")]
    {
        let windir = std::env::var("WINDIR").ok()?;
        let path = std::path::Path::new(&windir)
            .join("Fonts")
            .join("malgunbd.ttf");
        font_file(&path).map(|bytes| FontData::from_blob(bytes, 0))
    }
    #[cfg(target_os = "macos")]
    {
        apple_gothic(700.0)
    }
    #[cfg(target_os = "linux")]
    {
        linux_korean(true).map(|(_, font)| font)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

fn find_system_font() -> Option<(String, FontData)> {
    #[cfg(target_os = "macos")]
    if let Some(font) = apple_gothic(400.0) {
        return Some(("Apple SD Gothic Neo".to_string(), font));
    }
    #[cfg(target_os = "linux")]
    if let Some(found) = linux_korean(false) {
        return Some(found);
    }
    let candidates: Vec<(String, std::path::PathBuf)> = {
        let mut list = Vec::new();
        #[cfg(target_os = "windows")]
        {
            if let Ok(windir) = std::env::var("WINDIR") {
                list.push((
                    "맑은고딕".to_string(),
                    std::path::Path::new(&windir)
                        .join("Fonts")
                        .join("malgun.ttf"),
                ));
            }
        }
        // Environments with Noto Sans CJK installed (covers filename variants).
        for dir in [
            #[cfg(target_os = "windows")]
            std::env::var("WINDIR").map_or_else(
                |_| String::new(),
                |w| {
                    std::path::Path::new(&w)
                        .join("Fonts")
                        .to_string_lossy()
                        .into_owned()
                },
            ),
            #[cfg(not(target_os = "windows"))]
            "/System/Library/Fonts".to_string(),
        ] {
            if dir.is_empty() {
                continue;
            }
            for file in [
                "NotoSansKR-Regular.otf",
                "NotoSansKR-Regular.ttf",
                "NotoSansCJKkr-Regular.otf",
            ] {
                list.push((
                    "Noto Sans KR".to_string(),
                    std::path::Path::new(&dir).join(file),
                ));
            }
        }
        list
    };
    candidates
        .into_iter()
        .find_map(|(label, path)| Some((label, FontData::from_blob(font_file(&path)?, 0))))
}

#[cfg(test)]
mod tests {
    use super::*;

    std::thread_local! {
        /// Font files this test thread's system does not have.
        pub(super) static HIDDEN: std::cell::RefCell<Vec<&'static str>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }

    /// I11: a chain built while another holds the same file shares its bytes (a language
    /// change, a PNG) instead of reading the file again.
    #[test]
    #[cfg(target_os = "windows")]
    fn a_font_file_is_read_once_while_a_chain_holds_it() {
        use crate::i18n::Lang;
        let ptr = |defs: &FontDefinitions, key: &str| defs.font_data[key].bytes().as_ptr();
        let (ui, _) = definitions(Lang::Ko);
        let (png, _) = definitions(Lang::Ko);
        let (ja, _) = definitions(Lang::Ja);
        for key in ["app-korean", "app-korean-bold", "app-latin"] {
            assert_eq!(ptr(&ui, key), ptr(&png, key), "{key} read again");
        }
        assert_eq!(ptr(&ui, "app-korean"), ptr(&ja, "app-korean"));
        // Microsoft JhengHei draws the language list's "简体中文" too: no second Chinese font
        // (YaHei, some 20 MB) is read for a Traditional Chinese UI.
        let keys: Vec<String> = font_chain(Lang::ZhTw)
            .into_iter()
            .map(|(k, ..)| k)
            .collect();
        assert!(!keys.contains(&"app-han".to_string()), "{keys:?}");
    }

    /// I13: without Malgun Gothic a Korean or English UI says it is on the default font
    /// (the Chinese or Latin font that came first has no Hangul).
    #[test]
    #[cfg(target_os = "windows")]
    fn a_missing_korean_font_is_noticed() {
        use crate::i18n::Lang;
        assert_eq!(definitions(Lang::Ko).1, "맑은고딕");
        HIDDEN.with_borrow_mut(|h| h.push("malgun.ttf"));
        let (ko, en, de) = (
            definitions(Lang::Ko).1,
            definitions(Lang::En).1,
            definitions(Lang::De).1,
        );
        HIDDEN.with_borrow_mut(Vec::clear);
        assert_eq!((ko.as_str(), en.as_str()), ("기본", "기본"));
        // A UI drawn in its own font is not on the default one.
        assert_eq!(de, "Segoe UI");
    }

    fn covered(fonts: &[(String, Vec<u8>, u32)], c: char) -> bool {
        use skrifa::MetadataProvider as _;
        fonts.iter().any(|(_, bytes, index)| {
            skrifa::FontRef::from_index(bytes, *index)
                .ok()
                .and_then(|f| f.charmap().map(c))
                .is_some_and(|g| g.to_u32() != 0)
        })
    }

    /// The app's code before its tests: what can reach the screen.
    fn app_code(text: &str) -> &str {
        match text
            .find("#[cfg(test)]\nmod tests")
            .or_else(|| text.find("#[cfg(test)]\r\nmod tests"))
        {
            Some(i) => &text[..i],
            None => text,
        }
    }

    /// Every character the app's code writes (comments aside) is in a font of its
    /// proportional text. "AI ▾" and the small "✕" buttons were boxes on the real screen:
    /// only the monospace font (Hack) has them, and the headless tests never paint glyphs.
    #[test]
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    fn every_character_of_the_app_has_a_glyph() {
        // The Korean UI's fonts: the app's own strings show in it (the language list too).
        let fonts = chain_for(crate::i18n::Lang::Ko);
        let korean = if cfg!(windows) {
            "맑은고딕"
        } else if cfg!(target_os = "linux") {
            // Ubuntu's package fonts-noto-cjk.
            "Noto Sans CJK KR"
        } else {
            "Apple SD Gothic Neo"
        };
        assert_eq!(fonts[0].0, korean, "the Korean font comes first");
        assert!(find_bold_font().is_some(), "and has a bold face");
        // The check itself: an unassigned code point is covered by no font, a Korean one is.
        // (A monospace-only glyph such as ▾ is no control: Linux's Latin font has it.)
        assert!(!covered(&fonts, '\u{0378}') && covered(&fonts, '\u{25BC}'));
        assert!(covered(&fonts, '가') && covered(&fonts, '×'));
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut missing = std::collections::BTreeMap::<char, String>::new();
        let mut files = 0;
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_none_or(|x| x != "rs") {
                continue;
            }
            files += 1;
            let text = std::fs::read_to_string(&p).unwrap();
            for (n, line) in app_code(&text).lines().enumerate() {
                if line.trim_start().starts_with("//") {
                    continue;
                }
                for c in line
                    .chars()
                    .filter(|c| !c.is_ascii() && !covered(&fonts, *c))
                {
                    missing.entry(c).or_insert_with(|| {
                        format!("{}:{}", p.file_name().unwrap().to_string_lossy(), n + 1)
                    });
                }
            }
        }
        assert!(files > 50, "read {files} files");
        let list: Vec<String> = missing
            .iter()
            .map(|(c, at)| format!("U+{:04X} {c} at {at}", *c as u32))
            .collect();
        assert!(list.is_empty(), "drawn as boxes: {list:#?}");
    }

    /// The fonts `install_for(lang)` puts before egui's own, in its order.
    fn chain_for(lang: crate::i18n::Lang) -> Vec<(String, Vec<u8>, u32)> {
        let mut out: Vec<(String, Vec<u8>, u32)> = font_chain(lang)
            .into_iter()
            .map(|(_, label, font)| (label, (*font.font).as_ref().to_vec(), font.index))
            .collect();
        let defs = FontDefinitions::default();
        for name in &defs.families[&FontFamily::Proportional] {
            let data = &defs.font_data[name];
            out.push((name.clone(), (*data.font).as_ref().to_vec(), data.index));
        }
        out
    }

    /// Every character of every translation, and every language's own name in the picker,
    /// is in a font of that language's chain: Vietnamese tone marks, Greek, Cyrillic, ə,
    /// oʻ, and the Han characters of Chinese and Japanese.
    #[test]
    #[cfg(target_os = "windows")]
    fn every_language_has_its_glyphs() {
        use crate::i18n::Lang;
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/locales");
        let names: String = Lang::ALL.iter().map(|l| l.label()).collect();
        let mut missing = Vec::new();
        for lang in Lang::ALL {
            let fonts = chain_for(lang);
            let mut text = names.clone();
            if !matches!(lang, Lang::Ko | Lang::En) {
                text.push_str(
                    &std::fs::read_to_string(dir.join(format!("{}.json", lang.code()))).unwrap(),
                );
            }
            let mut seen = std::collections::BTreeSet::new();
            for c in text.chars().filter(|c| !c.is_ascii() && !c.is_whitespace()) {
                if seen.insert(c) && !covered(&fonts, c) {
                    missing.push(format!("{lang:?} U+{:04X} {c}", c as u32));
                }
            }
        }
        assert!(missing.is_empty(), "drawn as boxes: {missing:#?}");
    }

    /// The emoji an AI writes in its answers are drawn, whatever the UI's language, in its
    /// titles and in code too; and only what no other font has comes from the emoji font.
    #[test]
    #[cfg(target_os = "windows")]
    fn the_emoji_of_an_answer_are_drawn() {
        use crate::i18n::Lang;
        for lang in [Lang::Ko, Lang::De, Lang::Ja] {
            let (fonts, _) = definitions(lang);
            for family in [
                FontFamily::Proportional,
                FontFamily::Monospace,
                FontFamily::Name(crate::theme::BOLD_FAMILY.into()),
            ] {
                let list = &fonts.families[&family];
                assert_eq!(list.last().map(String::as_str), Some("app-emoji"));
                let drawn: Vec<(String, Vec<u8>, u32)> = list
                    .iter()
                    .map(|name| {
                        let data = &fonts.font_data[name];
                        (name.clone(), data.bytes().to_vec(), data.index)
                    })
                    .collect();
                let missing: String = "✅❌📌💡🚀🎯📊⭐🟢🟡🟠🥇🥈🥉🧠🧩🧪🤔🤝🤖🪄🛒🧾"
                    .chars()
                    .filter(|c| !covered(&drawn, *c))
                    .collect();
                assert_eq!(missing, "", "{lang:?} {family:?}");
            }
        }
    }

    /// Emoji stand in the line beside its letters, and a line is not higher for one.
    #[test]
    #[cfg(target_os = "windows")]
    fn an_emoji_stands_in_its_line() {
        use eframe::egui::epaint::text::{Fonts, TextOptions};
        for (lang, letter) in [(crate::i18n::Lang::Ko, '가'), (crate::i18n::Lang::De, 'H')] {
            let mut fonts = Fonts::new(TextOptions::default(), definitions(lang).0);
            let mut fonts = fonts.with_pixels_per_point(1.0);
            for size in [12.0_f32, 15.0, 24.0] {
                let mut line = |text: String| {
                    let ink = eframe::egui::Color32::WHITE;
                    let g = fonts.layout_no_wrap(text, FontId::proportional(size), ink);
                    let drawn = g.rows[0].glyphs.last().unwrap();
                    let top = drawn.pos.y + drawn.uv_rect.offset.y;
                    (g.size().y, top, top + drawn.uv_rect.size.y)
                };
                let (high, top, bottom) = line(letter.to_string());
                for emoji in ['\u{1F7E2}', '\u{1F947}', '\u{1F9E0}'] {
                    let (h, t, b) = line(format!("{letter}{emoji}"));
                    let at = format!("{emoji} in {lang:?} at {size}: {t}..{b} of {h}");
                    assert_eq!(h, high, "{at}");
                    assert!(t >= 0.0 && b <= h && b - t > size * 0.7, "{at}");
                    let off = (t + b - top - bottom) / 2.0;
                    assert!(off.abs() < size * 0.12, "{at}, letters {top}..{bottom}");
                }
            }
        }
    }

    #[test]
    fn the_tests_of_a_file_are_left_out() {
        let text = "fn a() { \"▾\" }\n#[cfg(test)]\nmod tests {\n \"✕\"\n}\n";
        assert_eq!(app_code(text), "fn a() { \"▾\" }\n");
        assert_eq!(
            app_code(&text.replace('\n', "\r\n")),
            "fn a() { \"▾\" }\r\n"
        );
        assert_eq!(app_code("fn b() {}"), "fn b() {}");
    }
}
