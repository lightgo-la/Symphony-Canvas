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
    if lang != Lang::ZhCn
        && let Some((label, bytes)) = find_cjk_font(Lang::ZhCn, false)
    {
        chain.push(("app-han".to_string(), label, bytes));
    }
    if !latin_first && let Some((label, bytes)) = find_latin_font(false) {
        chain.push(("app-latin".to_string(), label, bytes));
    }
    chain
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
    let chain = font_chain(lang);
    let latin_first = chain.first().is_some_and(|(key, ..)| key == "app-latin");
    let name = chain
        .first()
        .map_or_else(|| "기본".to_string(), |(_, label, _)| label.clone());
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
    // A bold face for titles and primary buttons: egui's `strong` only changes the color.
    // Falls back to the regular list, so a glyph missing in it still comes from there.
    let mut bold = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if let Some(font) = find_bold_font() {
        fonts
            .font_data
            .insert("app-korean-bold".to_string(), font.into());
        bold.insert(0, "app-korean-bold".to_string());
    }
    if let Some((_, font)) = find_cjk_font(lang, true) {
        fonts
            .font_data
            .insert("app-cjk-bold".to_string(), font.into());
        bold.insert(0, "app-cjk-bold".to_string());
    }
    if latin_first && let Some((_, font)) = find_latin_font(true) {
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
            let bytes = std::fs::read(dir.join(regular)).ok()?;
            let bytes = if bold {
                std::fs::read(dir.join(heavy)).ok()?
            } else {
                bytes
            };
            let count = match skrifa::raw::FileRef::new(&bytes).ok()? {
                skrifa::raw::FileRef::Collection(faces) => faces.len(),
                skrifa::raw::FileRef::Font(_) => 1,
            };
            // The collection holds the same letters as Japan, Korea and China draw them.
            let hangul = |i: &u32| {
                skrifa::FontRef::from_index(&bytes, *i)
                    .is_ok_and(|face| face.charmap().map('가').is_some())
            };
            let korean = |i: &u32| {
                skrifa::FontRef::from_index(&bytes, *i).is_ok_and(|face| {
                    face.localized_strings(skrifa::string::StringId::FAMILY_NAME)
                        .any(|name| name.to_string().starts_with("Noto Sans CJK KR"))
                })
            };
            let index = (0..count)
                .filter(hangul)
                .find(korean)
                .or_else(|| (0..count).find(hangul))?;
            let mut font = FontData::from_owned(bytes);
            font.index = index;
            Some((label.to_string(), font))
        })
    })
}

/// The face of a font file to use: in a collection, the first face whose family name starts
/// with `family` and has `probe`, else the first face with `probe`, else the first face.
fn pick_face(bytes: Vec<u8>, family: &str, probe: char) -> FontData {
    use skrifa::MetadataProvider as _;
    let count = match skrifa::raw::FileRef::new(&bytes) {
        Ok(skrifa::raw::FileRef::Collection(faces)) => faces.len(),
        _ => 1,
    };
    let has = |i: &u32| {
        skrifa::FontRef::from_index(&bytes, *i)
            .is_ok_and(|face| face.charmap().map(probe).is_some())
    };
    let named = |i: &u32| {
        skrifa::FontRef::from_index(&bytes, *i).is_ok_and(|face| {
            face.localized_strings(skrifa::string::StringId::FAMILY_NAME)
                .any(|name| name.to_string().starts_with(family))
        })
    };
    let index = (0..count)
        .filter(has)
        .find(named)
        .or_else(|| (0..count).find(has))
        .unwrap_or(0);
    let mut font = FontData::from_owned(bytes);
    font.index = index;
    font
}

/// The first of `files` (below a font folder of the system) that reads, as (label, font).
fn first_font(files: &[(&str, &str)], family: &str, probe: char) -> Option<(String, FontData)> {
    let dirs = crate::memofont::font_dirs();
    files.iter().find_map(|(label, file)| {
        dirs.iter().find_map(|dir| {
            let bytes = std::fs::read(dir.join(file))
                .ok()
                .filter(|b| !b.is_empty())?;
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

/// The bold face of the Korean font (Malgun Gothic, Apple SD Gothic Neo, Noto Sans CJK), when
/// the system has it.
fn find_bold_font() -> Option<FontData> {
    #[cfg(target_os = "windows")]
    {
        let windir = std::env::var("WINDIR").ok()?;
        let path = std::path::Path::new(&windir)
            .join("Fonts")
            .join("malgunbd.ttf");
        std::fs::read(path).ok().map(FontData::from_owned)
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
    for (label, path) in candidates {
        if let Ok(bytes) = std::fs::read(&path)
            && !bytes.is_empty()
        {
            return Some((label, FontData::from_owned(bytes)));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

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
