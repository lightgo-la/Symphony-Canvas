//! Says in a file's own properties that an AI made what is in it.
//!
//! The AI laws of Korea (Framework Act on AI, article 31) and the EU (AI Act, article 50) ask
//! for it where such a result leaves the app. The words and the picture themselves stay as
//! they are: the mark is where the file's format keeps what is known about it (Word's
//! keywords, a picture's XMP), for people who look there and for programs. Plain text, code
//! and data files have no such place. A file that already says where it is from, such as a
//! picture its maker signed (C2PA) or a company's own form, is not touched: a changed byte
//! would break the signature.

use std::io::{Read as _, Write as _};

/// The mark programs look for.
pub(crate) const MARK: &str = "AI-generated";
/// The same for a person who reads the file's properties.
const NOTE: &str = "Made with generative AI in Symphony Canvas. / 생성형 AI로 만들었습니다.";
/// How the press's metadata standard (IPTC) names what a trained model made.
const SOURCE: &str = "http://cv.iptc.org/newscodes/digitalsourcetype/trainedAlgorithmicMedia";
const XMP: &str = "http://ns.adobe.com/xap/1.0/\0";
const PNG_XMP: &str = "XML:com.adobe.xmp\0";

/// `file`, one with the extension `ext`, with the mark in it. One that has no place for it, or
/// that cannot be read, comes back as it was: a mark is no reason to lose a result.
pub(crate) fn marked(ext: &str, mut file: Vec<u8>) -> Vec<u8> {
    let made = match ext.to_ascii_lowercase().as_str() {
        "docx" | "xlsx" | "pptx" => office(&file),
        "hwpx" => hanword(&file),
        "pdf" => pdf(&file),
        "html" | "htm" => page(&file),
        "rtf" => after(
            &file,
            "{\\fonttbl{\\f0 Malgun Gothic;}}",
            &format!("{{\\info{{\\keywords {MARK}}}}}"),
        ),
        "png" => png(&file),
        "jpg" | "jpeg" => jpeg(&file),
        "wav" => {
            wav(&mut file);
            None
        }
        _ => None,
    };
    made.unwrap_or(file)
}

fn find(all: &[u8], part: &[u8]) -> Option<usize> {
    all.windows(part.len()).position(|w| w == part)
}

fn rfind(all: &[u8], part: &[u8]) -> Option<usize> {
    all.windows(part.len()).rposition(|w| w == part)
}

fn put(file: &[u8], at: usize, more: &[u8]) -> Vec<u8> {
    [&file[..at], more, &file[at..]].concat()
}

/// A web page says it after what tells its letters, or where its head starts; a piece of a
/// page, as an AI writes one, before its first word (12-27, B2).
fn page(file: &[u8]) -> Option<Vec<u8>> {
    let said = format!("<meta name=\"keywords\" content=\"{MARK}\">");
    // Near the start or not at all: further on it is the document's own words. Lower case
    // of ASCII only, so every place is the same in the file.
    let head = file[..file.len().min(1024)].to_ascii_lowercase();
    if find(file, said.as_bytes()).is_some() {
        return None;
    }
    let end_of = |tag: &str, whole: bool| {
        let mut from = 0;
        while let Some(at) = find(&head[from..], tag.as_bytes()) {
            let next = from + at + tag.len();
            // `<head>`, not `<header>`.
            let is = whole || head.get(next).is_some_and(|c| !c.is_ascii_alphanumeric());
            if is {
                return find(&head[next..], b">").map(|end| next + end + 1);
            }
            from = next;
        }
        None
    };
    let start = if head.starts_with(b"\xef\xbb\xbf") {
        3
    } else {
        0
    };
    let at = end_of("<meta charset=", true)
        .or_else(|| end_of("<head", false))
        .or_else(|| end_of("<html", false))
        .or_else(|| end_of("<!doctype", false))
        .unwrap_or(start);
    let more = format!("{said}<meta name=\"description\" content=\"{NOTE}\">");
    Some(put(file, at, more.as_bytes()))
}

fn after(file: &[u8], mark: &str, more: &str) -> Option<Vec<u8>> {
    // Near the start or not at all: further on it is the document's own words.
    let head = &file[..file.len().min(1024)];
    let at = find(head, mark.as_bytes())? + mark.len();
    Some(put(file, at, more.as_bytes()))
}

// ── Office and Hanword files ───────────────────────────────────────

type Archive<'a> = zip::ZipArchive<std::io::Cursor<&'a [u8]>>;

/// The package again with `change` made to some of its parts, and `more` added.
fn repacked(
    file: &[u8],
    change: impl Fn(&str, String) -> Option<String>,
    changed: &[&str],
    more: Option<(&str, String)>,
) -> Option<Vec<u8>> {
    let mut from: Archive = zip::ZipArchive::new(std::io::Cursor::new(file)).ok()?;
    let mut to = zip::ZipWriter::new(std::io::Cursor::new(Vec::with_capacity(file.len() + 1024)));
    let packed = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for i in 0..from.len() {
        let mut part = from.by_index(i).ok()?;
        let name = part.name().ok()?.into_owned();
        if changed.contains(&name.as_str()) {
            let mut text = String::new();
            part.read_to_string(&mut text).ok()?;
            to.start_file(name.as_str(), packed).ok()?;
            to.write_all(change(&name, text)?.as_bytes()).ok()?;
        } else {
            to.raw_copy_file(part).ok()?;
        }
    }
    if let Some((name, text)) = more {
        to.start_file(name, packed).ok()?;
        to.write_all(text.as_bytes()).ok()?;
    }
    Some(to.finish().ok()?.into_inner())
}

/// `more` before the last `end` of `text`.
fn before(text: &str, end: &str, more: &str) -> Option<String> {
    let at = text.rfind(end)?;
    Some(format!("{}{more}{}", &text[..at], &text[at..]))
}

fn office(file: &[u8]) -> Option<Vec<u8>> {
    const CORE: &str = "docProps/core.xml";
    const TYPES: &str = "[Content_Types].xml";
    const RELS: &str = "_rels/.rels";
    let parts: Archive = zip::ZipArchive::new(std::io::Cursor::new(file)).ok()?;
    if parts
        .file_names()
        .any(|n| n.is_ok_and(|n| n.eq_ignore_ascii_case(CORE)))
    {
        return None;
    }
    let core = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><cp:keywords>{MARK}</cp:keywords><dc:description>{NOTE}</dc:description></cp:coreProperties>"
    );
    let change = |name: &str, text: String| {
        if name == TYPES {
            before(
                &text,
                "</Types>",
                "<Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>",
            )
        } else {
            before(
                &text,
                "</Relationships>",
                "<Relationship Id=\"rIdCore\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>",
            )
        }
    };
    repacked(file, change, &[TYPES, RELS], Some((CORE, core)))
}

fn hanword(file: &[u8]) -> Option<Vec<u8>> {
    const EMPTY: &str = "<opf:metadata/>";
    let change = |_: &str, text: String| {
        let full = format!(
            "<opf:metadata><opf:title/><opf:language>ko</opf:language><opf:meta name=\"description\" content=\"text\">{NOTE}</opf:meta><opf:meta name=\"keyword\" content=\"text\">{MARK}</opf:meta></opf:metadata>"
        );
        // One that says something already is a person's own form.
        text.contains(EMPTY).then(|| text.replacen(EMPTY, &full, 1))
    };
    repacked(file, change, &["Contents/content.hpf"], None)
}

// ── PDF ────────────────────────────────────────────────────────────

/// `key`'s `12 0 R` in a PDF dictionary.
fn reference(dict: &str, key: &str) -> Option<(usize, usize)> {
    let mut words = dict[dict.find(key)? + key.len()..].split_ascii_whitespace();
    let at = (words.next()?.parse().ok()?, words.next()?.parse().ok()?);
    words.next()?.starts_with('R').then_some(at)
}

/// The PDF with its properties written anew after its end, as the format provides for: what
/// was there stays as it was.
fn pdf(file: &[u8]) -> Option<Vec<u8>> {
    let end = rfind(file, b"startxref")?;
    let table: usize = std::str::from_utf8(&file[end + 9..])
        .ok()?
        .split_ascii_whitespace()
        .next()?
        .parse()
        .ok()?;
    if !file.get(table..)?.starts_with(b"xref") {
        return None;
    }
    let trailer = table + find(&file[table..], b"trailer")? + 7;
    let trailer = String::from_utf8_lossy(&file[trailer..end]).into_owned();
    let root = reference(&trailer, "/Root")?;
    let size = trailer[trailer.find("/Size")? + 5..]
        .split(|c: char| !c.is_ascii_digit())
        .find(|w| !w.is_empty())?;
    let size: usize = size.parse().ok()?;
    let mark = format!("/Keywords ({MARK})\n/Subject (Made with generative AI in Symphony Canvas)");
    let (n, generation, info) = match reference(&trailer, "/Info") {
        None => (size, 0, format!("<<{mark}>>").into_bytes()),
        Some((n, generation)) => {
            let head = format!("\n{n} {generation} obj");
            let from = rfind(file, head.as_bytes())? + head.len();
            let body = &file[from..from + find(&file[from..], b"endobj")?];
            if find(body, b"/Keywords").is_some() {
                return None;
            }
            let at = rfind(body, b">>")?;
            let mark = format!("\n{mark}\n");
            (
                n,
                generation,
                put(body.trim_ascii_end(), at, mark.as_bytes()),
            )
        }
    };
    let mut out = file.to_vec();
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    let at = out.len();
    out.extend(format!("{n} {generation} obj\n").as_bytes());
    out.extend(info.trim_ascii());
    out.extend(b"\nendobj\n");
    let next = out.len();
    out.extend(
        format!(
            "xref\n0 1\n0000000000 65535 f \n{n} 1\n{at:010} {generation:05} n \ntrailer\n<</Size {}\n/Root {} {} R\n/Info {n} {generation} R\n/Prev {table}>>\nstartxref\n{next}\n%%EOF\n",
            size.max(n + 1),
            root.0,
            root.1
        )
        .as_bytes(),
    );
    Some(out)
}

// ── Pictures ───────────────────────────────────────────────────────

fn xmp() -> String {
    format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:Iptc4xmpExt=\"http://iptc.org/std/Iptc4xmpExt/2008-02-29/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" Iptc4xmpExt:DigitalSourceType=\"{SOURCE}\"><dc:subject><rdf:Bag><rdf:li>{MARK}</rdf:li></rdf:Bag></dc:subject></rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end=\"r\"?>"
    )
}

/// The check sum of a PNG's piece.
fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |mut sum, b| {
        sum ^= u32::from(*b);
        for _ in 0..8 {
            sum = (sum >> 1) ^ (0xEDB8_8320 & (sum & 1).wrapping_neg());
        }
        sum
    })
}

fn png(file: &[u8]) -> Option<Vec<u8>> {
    let mut at = 8;
    let mut second = None;
    // Up to the picture itself: a signature (`caBX`) and XMP come before it.
    loop {
        let size = u32::from_be_bytes(file.get(at..at + 4)?.try_into().ok()?) as usize;
        let kind = file.get(at + 4..at + 8)?;
        let body = file.get(at + 8..at.checked_add(size)?.checked_add(8)?)?;
        match kind {
            b"IDAT" => break,
            b"caBX" => return None,
            b"iTXt" if body.starts_with(PNG_XMP.as_bytes()) => return None,
            _ => {}
        }
        at += size + 12;
        second.get_or_insert(at);
    }
    let mut piece = b"iTXt".to_vec();
    piece.extend(PNG_XMP.as_bytes());
    // Not packed, in no language, under no other name.
    piece.extend([0; 4]);
    piece.extend(xmp().as_bytes());
    let mut whole = ((piece.len() - 4) as u32).to_be_bytes().to_vec();
    whole.extend(&piece);
    whole.extend(crc(&piece).to_be_bytes());
    Some(put(file, second?, &whole))
}

fn jpeg(file: &[u8]) -> Option<Vec<u8>> {
    let mut at = 2;
    let mut first = 2;
    loop {
        let head = file.get(at..at + 4)?;
        let size = usize::from(u16::from_be_bytes([head[2], head[3]]));
        let body = file.get(at + 4..at + 2 + size)?;
        match (head[0], head[1]) {
            (0xFF, 0xDA) => break,
            // A signature (C2PA), or XMP of its own.
            (0xFF, 0xEB) => return None,
            (0xFF, 0xE1) if body.starts_with(XMP.as_bytes()) => return None,
            // JFIF has to stay the first.
            (0xFF, 0xE0) if at == 2 => first = at + 2 + size,
            (0xFF, _) => {}
            _ => return None,
        }
        at += 2 + size;
    }
    let body = format!("{XMP}{}", xmp());
    let mut piece = vec![0xFF, 0xE1];
    piece.extend(((body.len() + 2) as u16).to_be_bytes());
    piece.extend(body.as_bytes());
    Some(put(file, first, &piece))
}

// ── Sound ──────────────────────────────────────────────────────────

/// A WAV's own comment, after its sound.
fn wav(file: &mut Vec<u8>) {
    let whole = file.len() >= 12
        && file.starts_with(b"RIFF")
        && &file[8..12] == b"WAVE"
        && file[4..8] == ((file.len() - 8) as u32).to_le_bytes();
    if !whole {
        return;
    }
    let mut at = 12;
    while let Some(&[a, b, c, d]) = file.get(at + 4..at + 8) {
        // It says something of itself already.
        if &file[at..at + 4] == b"LIST" && file.get(at + 8..at + 12) == Some(b"INFO") {
            return;
        }
        let size = u32::from_le_bytes([a, b, c, d]) as usize;
        at += 8 + size + size % 2;
    }
    let mut said = format!("{MARK}. Made with generative AI in Symphony Canvas\0").into_bytes();
    let size = said.len() as u32;
    if file.len() % 2 == 1 {
        file.push(0);
    }
    if said.len() % 2 == 1 {
        said.push(0);
    }
    file.extend(b"LIST");
    file.extend((said.len() as u32 + 12).to_le_bytes());
    file.extend(b"INFOICMT");
    file.extend(size.to_le_bytes());
    file.extend(said);
    let all = (file.len() - 8) as u32;
    file[4..8].copy_from_slice(&all.to_le_bytes());
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::i18n::Lang;

    const TEXT: &str = "# 보고서\n\n첫 문단입니다.\n\n| 품목 | 수량 |\n|---|---|\n| 사과 | 3 |\n";

    fn made(name: &str) -> Vec<u8> {
        let design = crate::reportdesign::Design::plain();
        let path = std::path::Path::new(name);
        crate::filegen::render_as_text(Lang::Ko, path, TEXT, "보고서", &design).unwrap()
    }

    fn part(file: &[u8], name: &str) -> String {
        let mut all = zip::ZipArchive::new(std::io::Cursor::new(file)).unwrap();
        let mut text = String::new();
        let mut part = all.by_name(name).unwrap();
        part.read_to_string(&mut text).unwrap();
        text
    }

    /// Whether `file` says an AI made it.
    pub(crate) fn says(ext: &str, file: &[u8]) -> bool {
        match ext {
            "docx" | "xlsx" | "pptx" => {
                let mut all = zip::ZipArchive::new(std::io::Cursor::new(file)).unwrap();
                all.by_name("docProps/core.xml").is_ok_and(|mut p| {
                    let mut text = String::new();
                    p.read_to_string(&mut text).is_ok() && text.contains(MARK)
                })
            }
            "hwpx" => part(file, "Contents/content.hpf").contains(MARK),
            _ => find(file, MARK.as_bytes()).is_some(),
        }
    }

    #[test]
    fn office_files_say_it_in_their_properties() {
        for name in ["a.docx", "a.xlsx", "a.pptx"] {
            let plain = made(name);
            let ext = &name[2..];
            let file = marked(ext, plain.clone());
            assert!(says(ext, &file) && !says(ext, &plain), "{name}");
            assert!(part(&file, "[Content_Types].xml").contains("/docProps/core.xml"));
            assert!(part(&file, "_rels/.rels").contains("Target=\"docProps/core.xml\""));
            // Everything else is the same, and in its place.
            let mut was = zip::ZipArchive::new(std::io::Cursor::new(&plain[..])).unwrap();
            let mut now = zip::ZipArchive::new(std::io::Cursor::new(&file[..])).unwrap();
            assert_eq!(now.len(), was.len() + 1);
            for i in 0..was.len() {
                let (mut a, mut b) = (was.by_index(i).unwrap(), now.by_index(i).unwrap());
                let name = a.name().unwrap().into_owned();
                assert_eq!(b.name().unwrap(), name);
                if !["[Content_Types].xml", "_rels/.rels"].contains(&name.as_str()) {
                    let (mut x, mut y) = (Vec::new(), Vec::new());
                    a.read_to_end(&mut x).unwrap();
                    b.read_to_end(&mut y).unwrap();
                    assert_eq!(x, y, "{name}");
                }
            }
            // A file with properties of its own keeps them.
            assert_eq!(marked(ext, file.clone()), file);
        }
    }

    #[test]
    fn a_hanword_file_says_it_and_still_opens_as_one() {
        let file = marked("hwpx", made("a.hwpx"));
        assert!(says("hwpx", &file));
        // Hanword reads the type raw at the very start.
        assert_eq!(&file[30..38], b"mimetype");
        assert_eq!(&file[38..57], b"application/hwp+zip");
        assert!(part(&file, "Contents/section0.xml").contains("첫 문단입니다."));
        assert_eq!(marked("hwpx", file.clone()), file);
    }

    #[test]
    fn pages_and_rich_text_say_it() {
        for name in ["a.html", "a.rtf"] {
            let file = marked(&name[2..], made(name));
            assert!(says("", &file), "{name}");
        }
        // Words further on that look like the place are not it.
        let far = format!("{}<meta charset=\"utf-8\">", " ".repeat(2000)).into_bytes();
        let file = marked("html", far.clone());
        assert!(says("", &file) && file.ends_with(&far));
        // Said once.
        assert_eq!(marked("html", file.clone()), file);
        // No place in these.
        for name in ["a.txt", "a.md", "a.csv", "a.json", "a.py"] {
            assert_eq!(marked(&name[2..], made(name)), made(name), "{name}");
        }
    }

    /// B2 (12-27): the pages an AI writes have their own ways to start.
    #[test]
    fn any_page_says_it() {
        let after = |page: &str, start: &str| {
            let file = marked("html", page.as_bytes().to_vec());
            let text = String::from_utf8(file).unwrap();
            let rest = text.strip_prefix(start).unwrap_or_else(|| panic!("{text}"));
            assert!(rest.starts_with("<meta name=\"keywords\""), "{text}");
            assert!(rest.ends_with(&page[start.len()..]), "{text}");
        };
        after("<h1>제목</h1>", "");
        after("\u{feff}<p>x</p>", "\u{feff}");
        after("<header>x</header>", "");
        after(
            "<!DOCTYPE html>\n<html lang=\"ko\">\n<head>\n<title>t</title>",
            "<!DOCTYPE html>\n<html lang=\"ko\">\n<head>",
        );
        after(
            "<!doctype html><html><HEAD><META CHARSET=UTF-8><title>t</title>",
            "<!doctype html><html><HEAD><META CHARSET=UTF-8>",
        );
        after("<!DOCTYPE html><p>x", "<!DOCTYPE html>");
    }

    /// A PDF as Chrome's printer writes it, in short.
    fn little_pdf(info: bool) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut at = Vec::new();
        let objects = [
            "<</Title (Report)\n/Producer (Skia/PDF)>>",
            "<</Type /Catalog\n/Pages 3 0 R>>",
            "<</Type /Pages\n/Count 1\n/Kids [4 0 R]>>",
            "<</Type /Page\n/Parent 3 0 R\n/MediaBox [0 0 200 200]>>",
        ];
        for (i, o) in objects.iter().enumerate() {
            at.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let table = out.len();
        out.extend(b"xref\n0 5\n0000000000 65535 f \n");
        for a in at {
            out.extend(format!("{a:010} 00000 n \n").as_bytes());
        }
        let info = if info { "\n/Info 1 0 R" } else { "" };
        out.extend(
            format!("trailer\n<</Size 5\n/Root 2 0 R{info}>>\nstartxref\n{table}\n%%EOF")
                .as_bytes(),
        );
        out
    }

    #[test]
    fn a_pdf_says_it_after_its_end() {
        for info in [true, false] {
            let plain = little_pdf(info);
            let file = marked("pdf", plain.clone());
            assert!(file.starts_with(&plain) && says("pdf", &file), "{info}");
            // A reader finds the new properties, and the page through the old table.
            let doc = pdf_extract::Document::load_mem(&file).unwrap();
            assert_eq!(doc.get_pages().len(), 1);
            // One more object when it had none for them.
            let size = if info {
                &b"/Size 5\n"[..]
            } else {
                b"/Size 6\n"
            };
            assert!(find(&file[plain.len()..], size).is_some());
            let id = doc.trailer.get(b"Info").unwrap().as_reference().unwrap();
            let told = doc.get_dictionary(id).unwrap();
            let word = |key: &[u8]| told.get(key).ok().and_then(|v| v.as_str().ok());
            assert_eq!(word(b"Keywords"), Some(MARK.as_bytes()));
            assert_eq!(word(b"Title"), info.then_some(&b"Report"[..]));
            assert_eq!(marked("pdf", file.clone()), file, "said once");
        }
        for broken in [&b"%PDF-1.4"[..], b"%PDF startxref\n999999\n%%EOF", b""] {
            assert_eq!(marked("pdf", broken.to_vec()), broken);
        }
    }

    fn picture(format: image::ImageFormat) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let dots = image::RgbImage::from_pixel(4, 3, image::Rgb([10, 200, 30]));
        dots.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    #[test]
    fn pictures_say_it_and_stay_the_same_picture() {
        for (ext, format) in [
            ("png", image::ImageFormat::Png),
            ("jpg", image::ImageFormat::Jpeg),
        ] {
            let plain = picture(format);
            let file = marked(ext, plain.clone());
            assert!(find(&file, SOURCE.as_bytes()).is_some(), "{ext}");
            let see = |b: &[u8]| image::load_from_memory(b).unwrap().to_rgb8();
            assert_eq!(see(&file), see(&plain), "{ext}");
            assert_eq!(marked(ext, file.clone()), file, "said once");
        }
        assert_eq!(crc(b"IEND"), 0xAE42_6082);
    }

    /// Its maker's signature covers every byte.
    #[test]
    fn a_signed_picture_is_not_touched() {
        let plain = picture(image::ImageFormat::Png);
        let mut piece = 4u32.to_be_bytes().to_vec();
        piece.extend(b"caBXc2pa");
        piece.extend(crc(b"caBXc2pa").to_be_bytes());
        let signed = put(&plain, 33, &piece);
        assert_eq!(marked("png", signed.clone()), signed);
        let plain = picture(image::ImageFormat::Jpeg);
        let signed = put(&plain, 2, &[0xFF, 0xEB, 0, 4, b'J', b'P']);
        assert_eq!(marked("jpg", signed.clone()), signed);
        for broken in [&b"\x89PNG not really"[..], b"\xFF\xD8\xFF", b""] {
            assert_eq!(marked("png", broken.to_vec()), broken);
            assert_eq!(marked("jpg", broken.to_vec()), broken);
        }
    }

    #[test]
    fn a_sound_says_it_and_keeps_its_length() {
        let sound = |samples: usize| {
            let mut w = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data"
                .to_vec();
            w.extend((samples as u32).to_le_bytes());
            w.extend(vec![128; samples]);
            let all = (w.len() - 8) as u32;
            w[4..8].copy_from_slice(&all.to_le_bytes());
            w
        };
        for samples in [8000, 8001] {
            let file = marked("wav", sound(samples));
            assert!(says("wav", &file) && file.len().is_multiple_of(2));
            let told = u32::from_le_bytes(file[4..8].try_into().unwrap());
            assert_eq!(told as usize, file.len() - 8);
            let info = crate::speech::wav_info_bytes(&file).unwrap();
            assert!((info.seconds() - samples as f64 / 8000.0).abs() < 1e-6);
            assert!(marked("wav", file.clone()) == file, "said once");
        }
        // One whose length is not what it says is left alone.
        let mut odd = sound(10);
        odd.push(0);
        assert_eq!(marked("wav", odd.clone()), odd);
    }

    /// Files to open in the real programs: `SC_MARK_DIR` names a folder for them.
    #[test]
    #[ignore = "writes sample files for Office, Hanword and a PDF reader"]
    fn write_marked_samples() {
        let dir = std::path::PathBuf::from(std::env::var("SC_MARK_DIR").unwrap());
        let design = crate::reportdesign::Design::plain();
        let paths: Vec<_> = ["docx", "xlsx", "pptx", "hwpx", "pdf", "html", "rtf"]
            .iter()
            .map(|ext| dir.join(format!("mark.{ext}")))
            .collect();
        let form = (None, true);
        let said = crate::sysout::save_all_form(Lang::Ko, &paths, TEXT, "보고서", &design, form);
        println!("{said:?}");
        for (ext, format) in [
            ("png", image::ImageFormat::Png),
            ("jpg", image::ImageFormat::Jpeg),
        ] {
            std::fs::write(
                dir.join(format!("mark.{ext}")),
                marked(ext, picture(format)),
            )
            .unwrap();
        }
    }
}
