//! Text out of a PDF, read in a child process.
//!
//! The PDF parsers on crates.io can panic (or run on and on) on a damaged file, and the
//! release build aborts on panic. So the app starts itself again with `--pdf-text <file>`:
//! that child parses the file and prints its text. A crash, a runaway or a time-out costs
//! only the child, and its whole process tree ends with the job it was put in.

use std::path::Path;
use std::time::Duration;

/// First argument that makes the app a PDF reader instead of a window.
pub const FLAG: &str = "--pdf-text";
/// Larger files are skipped: the parser keeps the whole document in memory.
pub(crate) const MAX_PDF_BYTES: u64 = 64 * 1024 * 1024;
/// Memory the reader child may use: a small hostile PDF can ask the parser for gigabytes
/// (an object stream that inflates without end), and the OS ends the child at this.
const CHILD_MEMORY: usize = 1024 * 1024 * 1024;
/// More text than this is cut (a scanned book's worth of text).
const MAX_TEXT_BYTES: usize = 8 * 1024 * 1024;
/// A child still parsing after this is ended.
const WAIT: Duration = Duration::from_secs(60);

/// The child's side, called from `main` before any window: prints the file's text and
/// returns the exit code.
pub fn child(path: &str) -> i32 {
    use std::io::Write as _;
    match std::fs::read(path)
        .map_err(|e| e.to_string())
        .and_then(|b| parse(&b))
    {
        Ok(text) => {
            let mut out = std::io::stdout().lock();
            if out
                .write_all(text.as_bytes())
                .and_then(|_| out.flush())
                .is_err()
            {
                return 2;
            }
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

fn parse(bytes: &[u8]) -> Result<String, String> {
    pdf_extract::extract_text_from_mem(bytes).map_err(|e| e.to_string())
}

/// The text of a PDF that came from the web, read from a file of its own that is gone
/// after. A few at once at most: each reader may take a gigabyte, and a fact check asks for
/// a page of each claim at the same time.
pub(crate) fn extract_bytes(bytes: &[u8], wait: Duration) -> Result<String, String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    static READERS: [std::sync::Mutex<()>; 2] =
        [std::sync::Mutex::new(()), std::sync::Mutex::new(())];
    struct Gone(std::path::PathBuf);
    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let _turn = READERS[n as usize % READERS.len()]
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let name = format!("symphony-webpdf-{}-{n}.pdf", std::process::id());
    let file = Gone(std::env::temp_dir().join(name));
    std::fs::write(&file.0, bytes).map_err(|e| e.to_string())?;
    extract_within(&file.0, wait)
}

/// The text of the PDF at `path`, or why there is none.
pub fn extract(path: &Path) -> Result<String, String> {
    extract_within(path, WAIT)
}

fn extract_within(path: &Path, wait: Duration) -> Result<String, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_PDF_BYTES {
        return Err(format!(
            "PDF가 {}MB보다 큽니다",
            MAX_PDF_BYTES / 1024 / 1024
        ));
    }
    let mut text = read_text(path, wait)?.replace('\u{0}', "");
    if text.len() > MAX_TEXT_BYTES {
        let mut end = MAX_TEXT_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    if text.trim().is_empty() {
        // A scan has pictures of pages, not text.
        return Err("PDF에 글자가 없습니다(스캔한 문서일 수 있습니다)".to_string());
    }
    Ok(text)
}

/// Tests run in a harness that cannot become the child, and unwind on panic: the parser
/// runs on a thread of its own there, with the same time limit.
#[cfg(test)]
fn read_text(path: &Path, wait: Duration) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let got = std::panic::catch_unwind(|| parse(&bytes))
            .unwrap_or_else(|_| Err("PDF를 읽다가 멈췄습니다(손상된 파일)".to_string()));
        let _ = tx.send(got);
    });
    rx.recv_timeout(wait)
        .unwrap_or_else(|_| Err("PDF를 읽는 데 너무 오래 걸립니다".to_string()))
}

#[cfg(not(test))]
fn read_text(path: &Path, wait: Duration) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    in_child(&exe, path, wait)
}

/// Runs `exe --pdf-text <path>` and takes its text; ends it after `wait`.
fn in_child(exe: &Path, path: &Path, wait: Duration) -> Result<String, String> {
    use std::process::{Command, Stdio};
    use std::time::Instant;
    let mut cmd = Command::new(exe);
    cmd.arg(FLAG)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // CREATE_NO_WINDOW: no console flashes up per file.
    #[cfg(windows)]
    let flags = crate::proctree::NO_WINDOW;
    #[cfg(not(windows))]
    let flags = 0;
    let (mut child, _tree) =
        crate::proctree::spawn_in_tree_limited(&mut cmd, flags, Some(CHILD_MEMORY))
            .map_err(|e| e.to_string())?;
    let stdout = child.stdout.take().expect("piped");
    let stderr = child.stderr.take().expect("piped");
    // Both pipes are read to their end (past the cut into nothing), so a child with a lot
    // to say is never stuck on a full pipe.
    let reader = |name: &str| std::thread::Builder::new().name(name.to_string());
    let out = reader("pdf-out")
        .spawn(move || crate::aside::read_first(stdout, MAX_TEXT_BYTES))
        .map_err(|e| e.to_string())?;
    let err = reader("pdf-err")
        .spawn(move || {
            let said = crate::aside::read_first(stderr, 4096);
            String::from_utf8_lossy(&said).into_owned()
        })
        .map_err(|e| e.to_string())?;
    let start = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if start.elapsed() > wait => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("PDF를 읽는 데 너무 오래 걸립니다".to_string());
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let bytes = out.join().unwrap_or_default();
    if status.success() {
        return Ok(String::from_utf8_lossy(&bytes).into_owned());
    }
    // 1 is the child's own "could not read"; anything else is a crash (an abort on panic).
    let why = err.join().unwrap_or_default();
    match why.trim().lines().next() {
        Some(first) if status.code() == Some(1) => Err(format!("PDF를 읽지 못했습니다 ({first})")),
        _ => Err("PDF를 읽다가 멈췄습니다(손상된 파일)".to_string()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A one-page PDF with `line` in Helvetica, with a correct cross-reference table.
    pub(crate) fn tiny_pdf(line: &str) -> Vec<u8> {
        pdf_of(&format!("BT /F1 12 Tf 72 720 Td ({line}) Tj ET"))
    }

    /// A one-page PDF whose page draws `stream`.
    fn pdf_of(stream: &str) -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>"
                .to_string(),
            format!(
                "<< /Length {} >>\nstream\n{stream}\nendstream",
                stream.len()
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
                .to_string(),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
        for o in offsets {
            out.extend(format!("{o:010} 00000 n \n").bytes());
        }
        out.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .bytes(),
        );
        out
    }

    thread_local! {
        /// The test thread's folder, removed when the thread ends: one shared folder per
        /// run was never removed, 64 MB of it the oversized PDF.
        static DIR: crate::attach::tests::TestDir = crate::attach::tests::TestDir::new("pdf");
    }

    fn temp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        DIR.with(|dir| {
            let path = dir.0.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        })
    }

    #[test]
    fn reads_the_text_of_a_pdf() {
        let path = temp("ok.pdf", &tiny_pdf("ACME contract 300"));
        let text = extract(&path).unwrap();
        assert!(text.contains("ACME contract 300"), "{text:?}");
    }

    /// A damaged file, one with no text and one too large say why, and nothing crashes.
    #[test]
    fn a_bad_pdf_is_an_error_not_a_crash() {
        let broken = temp("broken.pdf", b"%PDF-1.7\n1 0 obj << /Type /Catalog");
        assert!(extract(&broken).is_err());
        let why = extract(&temp("crash.pdf", &crash_pdf())).unwrap_err();
        assert!(why.contains("손상된 파일"), "{why}");
        let empty = temp("empty.pdf", &tiny_pdf(""));
        let why = extract(&empty).unwrap_err();
        assert!(why.contains("글자가 없습니다"), "{why}");
        let big = temp("big.pdf", b"");
        std::fs::File::options()
            .write(true)
            .open(&big)
            .unwrap()
            .set_len(MAX_PDF_BYTES + 1)
            .unwrap();
        let why = extract(&big).unwrap_err();
        assert!(why.contains("MB"), "{why}");
    }

    /// The child's side prints the text and exits 0; a missing file exits 1.
    #[test]
    fn the_child_side_reports_by_exit_code() {
        assert_eq!(child("no/such/file.pdf"), 1);
    }

    /// The real child: the app's own executable next to this test binary (built by
    /// `cargo build`). Its text comes back, its error is quoted, and one that runs too long
    /// is ended. Run with `cargo build && cargo test -- --ignored pdftext`.
    #[test]
    #[ignore = "needs the app executable built next to the test binary"]
    fn the_app_reads_a_pdf_in_a_child_process() {
        let me = std::env::current_exe().unwrap();
        let exe = me
            .parent()
            .and_then(|d| d.parent())
            .unwrap()
            .join(format!("prompt_canvas_gui{}", std::env::consts::EXE_SUFFIX));
        assert!(exe.exists(), "build the app first: {}", exe.display());
        let ok = temp("child-ok.pdf", &tiny_pdf("Quote ZETA 42"));
        let text = in_child(&exe, &ok, WAIT).unwrap();
        assert!(text.contains("Quote ZETA 42"), "{text:?}");
        let broken = temp("child-broken.pdf", b"%PDF-1.7\n1 0 obj");
        let why = in_child(&exe, &broken, WAIT).unwrap_err();
        assert!(why.starts_with("PDF를 읽지 못했습니다 ("), "{why}");
        // The parser panics on text with no font set: only the child goes down.
        let crash = temp("child-crash.pdf", &crash_pdf());
        let why = in_child(&exe, &crash, WAIT).unwrap_err();
        assert!(why.contains("손상된 파일"), "{why}");
    }

    /// Text shown before any font is chosen: the parser unwraps a missing font and panics.
    fn crash_pdf() -> Vec<u8> {
        pdf_of("BT 72 720 Td (hello) Tj ET")
    }
}
