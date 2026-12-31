//! Prompt Canvas — node-based multi-prompt canvas (Meta Muse API + MCP support).
//!
//! The API key is saved to disk only when '이 PC에 키 저장' is on.
//! When off, only the settings-window session key (memory) or the `MODEL_API_KEY` env var is used.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent;
mod ahead;
mod aimark;
mod alarm;
mod app;
mod aside;
mod askui;
mod assist;
mod assistnotes;
mod assistui;
mod attach;
mod autoweb;
mod blueprint;
#[cfg(test)]
mod bugs1222;
mod bundle;
mod canvasimage;
mod canvasshot;
mod cardparts;
mod cards;
mod charts;
mod checked;
mod closing;
mod commands;
mod copytext;
mod dataprof;
mod deskwidget;
mod editwin;
mod eleven;
mod estimate;
mod evals;
mod exec;
mod factcheck;
mod figures;
mod filedialog;
mod filegen;
mod filmframes;
mod filmsound;
mod flow;
mod fonts;
mod formcheck;
mod formfill;
mod formsheet;
mod frame;
mod gnani;
mod gradient;
mod gui;
#[cfg_attr(not(windows), allow(dead_code))]
mod hotkey;
mod http;
mod i18n;
mod inspector;
mod instance;
mod kbapp;
mod keyui;
mod knowledge;
mod liveai;
mod liveground;
mod liveparts;
mod llm;
mod mcp;
mod mcpserve;
mod mcpwire;
mod mdtext;
mod media;
mod memofont;
mod memory;
mod menupage;
mod modelpick;
mod modes;
mod newer;
mod node;
mod nodeimage;
mod nodeopts;
mod notelink;
mod officeread;
mod otel;
mod panels;
mod pdftext;
mod photo;
mod phrases;
mod picked;
mod picture;
mod player;
mod pricing;
mod proctree;
#[cfg(test)]
mod qc;
mod recent;
mod reportdesign;
mod reportview;
mod research;
mod resultimage;
mod retry;
mod review;
mod rightpage;
mod run;
mod runctl;
mod runui;
mod samples;
mod sched;
mod schedule;
mod secret;
mod selfupdate;
mod shape;
mod share;
mod sheetcalc;
#[cfg(windows)]
mod shellreg;
mod skillapp;
mod skills;
mod speech;
mod speech_ui;
mod state;
mod store;
mod subcanvas;
mod suiteapp;
mod symbols;
mod sysout;
mod tabledata;
mod tables;
mod tableview;
#[cfg(test)]
mod teststubs;
mod theme;
mod tidy;
mod toast;
mod transcribe;
#[cfg(test)]
mod usability;
mod versions;
mod videowatch;
mod voice;
mod web;
mod webvideo;
mod webvideo_ui;
mod widgettalk;
mod winkeep;
mod winreg;
mod writeon;
mod zoom;

/// The PATH an app started from the Finder gets has only the system's own folders: `npx`,
/// `uvx` and Homebrew's Python, which work in the Terminal, were not found. The usual places
/// are added before `/usr/bin`, whose `python3` is a stub that asks to install Xcode's tools.
/// A Linux desktop's menu starts apps without what `~/.bashrc` adds, so there too.
#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn path_with_tools(path: &str, home: &str, homebrew: &str) -> String {
    let mut dirs: Vec<String> = path
        .split(':')
        .filter(|d| !d.is_empty())
        .map(String::from)
        .collect();
    let mut at = dirs
        .iter()
        .position(|d| d == "/usr/bin")
        .unwrap_or(dirs.len());
    let usual = [
        homebrew.to_string(),
        "/usr/local/bin".to_string(),
        format!("{home}/.local/bin"),
        format!("{home}/.cargo/bin"),
        format!("{home}/.volta/bin"),
        format!("{home}/.bun/bin"),
    ];
    for dir in usual {
        if !dirs.contains(&dir) {
            dirs.insert(at, dir);
            at += 1;
        }
    }
    dirs.join(":")
}

fn app_icon() -> std::sync::Arc<eframe::egui::IconData> {
    // An empty one keeps the app bundle's icon in the Dock.
    if cfg!(target_os = "macos") {
        return std::sync::Arc::new(eframe::egui::IconData::default());
    }
    let bytes = include_bytes!("../assets/icon.png");
    match eframe::icon_data::from_png_bytes(bytes) {
        Ok(icon) => std::sync::Arc::new(icon),
        Err(e) => {
            eprintln!("window icon skipped: {e}");
            std::sync::Arc::new(eframe::egui::IconData::default())
        }
    }
}

fn main() -> eframe::Result<()> {
    // The app started again to read one PDF (see pdftext): no window, just its text.
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 3 && args[1] == pdftext::FLAG {
        std::process::exit(pdftext::child(&args[2]));
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    if let Ok(home) = std::env::var("HOME") {
        let path = std::env::var("PATH").unwrap_or_default();
        let homebrew = if cfg!(target_os = "macos") {
            "/opt/homebrew/bin"
        } else {
            "/home/linuxbrew/.linuxbrew/bin"
        };
        // SAFETY: the first thing the app does, with no other thread yet to read it.
        unsafe { std::env::set_var("PATH", path_with_tools(&path, &home, homebrew)) };
    }
    // A release build has no console and aborts on a panic: without this a crash left
    // nothing behind. The hook still runs before the abort.
    install_crash_log();
    selfupdate::wait_for_the_old_one(&args);
    // One copy per save file (checked after the PDF reader above, which is this exe run as
    // a child while the app is open): a second copy shows the first and leaves.
    let _instance = match store::store_path() {
        Some(store) => match instance::acquire_for(&store) {
            instance::Start::First(lock) => {
                closing::began(&store);
                Some(lock)
            }
            instance::Start::AlreadyRunning => {
                if let Some(file) = recent::asked_file(&args) {
                    recent::leave_request(&file);
                }
                if !instance::show_other_copy() {
                    instance::say_already_running();
                }
                return Ok(());
            }
        },
        None => None,
    };
    let viewport = eframe::egui::ViewportBuilder::default();
    // The name of the .desktop file: the dock finds the app's icon and name by it.
    #[cfg(target_os = "linux")]
    let viewport = viewport.with_app_id("symphony-canvas");
    let options = eframe::NativeOptions {
        // The first start fills the screen: at 1100x700 the two panels left the canvas
        // 516 px. After that the window's size, place and panel widths come back as they
        // were left (eframe's persistence).
        viewport: viewport
            .with_inner_size([1360.0, 840.0])
            .with_maximized(true)
            .with_min_inner_size(rightpage::MIN_WINDOW)
            .with_icon(app_icon()),
        persist_window: true,
        ..Default::default()
    };
    let started = eframe::run_native(
        "Symphony Canvas",
        options,
        Box::new(move |cc| {
            let mut app = app::App::new(cc);
            // The fonts of the saved language (a Chinese or Japanese UI has its own).
            let font_name = fonts::install_for(&cc.egui_ctx, app.config.lang);
            app.fonts_lang = Some(app.config.lang);
            app.note_font(&font_name);
            app.after_update();
            if winkeep::opened_too_small(cc.storage) {
                use eframe::egui::ViewportCommand;
                let size = eframe::egui::vec2(1360.0, 840.0);
                cc.egui_ctx
                    .send_viewport_cmd(ViewportCommand::InnerSize(size));
                cc.egui_ctx
                    .send_viewport_cmd(ViewportCommand::Maximized(true));
            }
            if let Some(file) = recent::asked_file(&args) {
                app.open_asked(file);
            }
            if args.iter().any(|a| a == recent::MINIMIZED) {
                let minimized = eframe::egui::ViewportCommand::Minimized(true);
                cc.egui_ctx.send_viewport_cmd(minimized);
            }
            Ok(Box::new(app))
        }),
    );
    // The Windows exe has no console, so without this a PC whose graphics driver has no
    // OpenGL (many with an Arm processor) saw the app end without a word.
    if let Err(e) = &started {
        // Told here, and no fault of the canvas.
        closing::ended();
        report_startup_failure(&e.to_string());
    }
    started
}

/// A file next to the save file (where a person or support finds the app's things).
fn log_path(name: &str) -> Option<std::path::PathBuf> {
    Some(store::store_path()?.parent()?.join(name))
}

/// Adds `text` with the time to the log at `path`, keeping the file small (a crash loop
/// must not fill the disk): past 256 KB it starts over.
fn append_log(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let restart = std::fs::metadata(path).is_ok_and(|m| m.len() > 256 * 1024);
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(!restart)
        .write(true)
        .truncate(restart)
        .open(path)?;
    writeln!(
        file,
        "[{}] {} {}\n{text}\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION")
    )
}

/// The panic's message, place and thread, plus a backtrace.
fn crash_text(info: &std::panic::PanicHookInfo<'_>) -> String {
    let message = info
        .payload()
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| info.payload().downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "(no message)".to_string());
    let place = info
        .location()
        .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
        .unwrap_or_default();
    let thread = std::thread::current();
    crash_entry(
        thread.name().unwrap_or("?"),
        &place,
        &message,
        &std::backtrace::Backtrace::force_capture().to_string(),
    )
}

fn crash_entry(thread: &str, place: &str, message: &str, backtrace: &str) -> String {
    format!("panic in thread '{thread}' at {place}: {message}\n{backtrace}")
}

fn install_crash_log() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(path) = log_path("crash.log") {
            let _ = append_log(&path, &crash_text(info));
        }
        previous(info);
    }));
}

/// What a person reads when the window cannot open. The usual cause on Windows is a
/// graphics driver without OpenGL 2 (a remote desktop, a virtual machine, a very old
/// driver): the window used to just not appear, with no word why.
fn startup_failure_text(
    lang: i18n::Lang,
    error: &str,
    log: Option<&std::path::Path>,
    windows: bool,
) -> String {
    use i18n::t;
    let lower = error.to_lowercase();
    let graphics = [
        "opengl",
        "glutin",
        "wgl",
        "egl",
        "pixel format",
        "no suitable",
        "gl context",
    ]
    .iter()
    .any(|w| lower.contains(w));
    let mut text = t(lang, "Symphony Canvas 창을 열지 못했습니다.").to_string();
    text.push_str("\n\n");
    if graphics {
        text.push_str(t(
            lang,
            "이 PC의 그래픽 드라이버가 앱이 그리는 데 쓰는 OpenGL 2.0 이상을 주지 않습니다. 그래픽 드라이버를 업데이트하거나, 원격 데스크톱·가상 머신이면 3D 가속을 켠 뒤 다시 시작하세요.",
        ));
        text.push_str("\n\n");
        // Many PCs with an Arm processor have no OpenGL driver at all; the Store has one.
        if windows {
            text.push_str(t(
                lang,
                "Arm 프로세서(Snapdragon 등) PC라면 Microsoft Store에서 'OpenCL, OpenGL, and Vulkan Compatibility Pack'(apps.microsoft.com/detail/9nqpsl29bfff)을 설치한 뒤 다시 실행하세요.",
            ));
            text.push_str("\n\n");
        }
    }
    text.push_str(&t(lang, "자세한 내용: {e}").replace("{e}", error));
    if let Some(log) = log {
        text.push_str("\n\n");
        text.push_str(&t(lang, "기록: {path}").replace("{path}", &log.display().to_string()));
    }
    text
}

/// The window did not open: say why in a message box (there is no console) and keep it
/// in a log.
fn report_startup_failure(error: &str) {
    let log = log_path("startup-error.log").filter(|p| append_log(p, error).is_ok());
    let text = startup_failure_text(
        i18n::Lang::of_system(),
        error,
        log.as_deref(),
        cfg!(windows),
    );
    eprintln!("{text}");
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Symphony Canvas")
        .set_description(text)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Graphics failures say what to do; any failure gives its details and the log's place.
    #[test]
    fn a_failed_start_says_why_and_where_the_log_is() {
        let log = std::path::Path::new("C:/x/startup-error.log");
        let gl = startup_failure_text(
            i18n::Lang::En,
            "Glutin error: no suitable OpenGL config found",
            Some(log),
            true,
        );
        assert!(
            gl.contains("OpenGL 2.0") && gl.contains("graphics driver"),
            "{gl}"
        );
        assert!(gl.contains("no suitable OpenGL config found"));
        assert!(gl.contains("startup-error.log"));
        // On Windows an Arm PC is told where its OpenGL driver is.
        assert!(
            gl.contains("Compatibility Pack")
                && gl.contains("apps.microsoft.com/detail/9nqpsl29bfff"),
            "{gl}"
        );
        let other = startup_failure_text(i18n::Lang::En, "something else", None, true);
        assert!(!other.contains("OpenGL") && other.contains("something else"));
        let ko = startup_failure_text(i18n::Lang::Ko, "wgl failed", None, true);
        assert!(
            ko.contains("그래픽 드라이버") && ko.contains("Arm 프로세서"),
            "{ko}"
        );
        // The Store has nothing for a Mac or Linux.
        let mac = startup_failure_text(i18n::Lang::En, "glutin: no config", None, false);
        assert!(mac.contains("OpenGL") && !mac.contains("Microsoft Store") && !mac.contains("Arm"));
    }

    const BREW: &str = "/opt/homebrew/bin";

    #[test]
    fn tools_outside_the_finders_path_are_found() {
        assert_eq!(
            path_with_tools("/usr/bin:/bin:/usr/sbin:/sbin", "/Users/a", BREW),
            "/opt/homebrew/bin:/usr/local/bin:/Users/a/.local/bin:/Users/a/.cargo/bin:\
             /Users/a/.volta/bin:/Users/a/.bun/bin:/usr/bin:/bin:/usr/sbin:/sbin"
        );
        // A Terminal's own order stays: its virtual environment first, nothing twice.
        let shell = "/venv/bin:/usr/local/bin:/opt/homebrew/bin:/usr/bin";
        let path = path_with_tools(shell, "/Users/a", BREW);
        assert!(path.starts_with("/venv/bin:/usr/local/bin:/opt/homebrew/bin:/Users/a/"));
        assert!(path.ends_with(":/usr/bin"));
        assert_eq!(path.matches("/opt/homebrew/bin").count(), 1);
    }

    /// The log keeps what was added, and starts over past its size instead of growing.
    #[test]
    fn the_log_appends_and_stays_small() {
        let dir = std::env::temp_dir().join(format!("pc_startlog_{}", std::process::id()));
        let path = dir.join("startup-error.log");
        append_log(&path, "first").unwrap();
        append_log(&path, "second").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("first") && text.contains("second"));
        std::fs::write(&path, "x".repeat(300 * 1024)).unwrap();
        append_log(&path, "after").unwrap();
        let small = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            small.len() < 1024 && small.contains("after"),
            "{}",
            small.len()
        );
    }

    /// A panic's log entry has its thread, place, message and backtrace. (The hook itself
    /// is not installed in tests: it is global and would take other tests' panics.)
    #[test]
    fn a_crash_entry_names_the_panic() {
        let text = crash_entry("main", "src/app.rs:10:5", "boom 42", "0: frame");
        assert!(
            text.contains("'main'") && text.contains("src/app.rs:10:5"),
            "{text}"
        );
        assert!(text.contains("boom 42") && text.ends_with("0: frame"));
    }
}
