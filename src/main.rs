//! Prompt Canvas — node-based multi-prompt canvas (Meta Muse API + MCP support).
//!
//! The API key is saved to disk only when '이 PC에 키 저장' is on.
//! When off, only the settings-window session key (memory) or the `MODEL_API_KEY` env var is used.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent;
mod alarm;
mod app;
mod askui;
mod attach;
mod blueprint;
mod cards;
mod copytext;
mod dataprof;
mod estimate;
mod evals;
mod exec;
mod filedialog;
mod filegen;
mod fonts;
mod http;
mod i18n;
mod inspector;
mod kbapp;
mod knowledge;
mod liveai;
mod liveground;
mod llm;
mod mcp;
mod mcpserve;
mod mcpwire;
mod media;
mod memofont;
mod memory;
mod node;
mod nodeimage;
mod otel;
mod panels;
mod pdftext;
mod pricing;
mod proctree;
#[cfg(test)]
mod qc;
mod reportdesign;
mod reportview;
mod run;
mod runctl;
mod runui;
mod sched;
mod schedule;
mod secret;
mod share;
mod skillapp;
mod skills;
mod state;
mod store;
mod subcanvas;
mod suiteapp;
mod sysout;
#[cfg(test)]
mod teststubs;
mod theme;
#[cfg(test)]
mod usability;
mod versions;
mod web;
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
            .with_min_inner_size([800.0, 500.0])
            .with_icon(app_icon()),
        persist_window: true,
        ..Default::default()
    };
    eframe::run_native(
        "Symphony Canvas",
        options,
        Box::new(|cc| {
            let font_name = fonts::install(&cc.egui_ctx);
            let mut app = app::App::new(cc);
            app.note_font(&font_name);
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::path_with_tools;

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
}
