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

fn app_icon() -> std::sync::Arc<eframe::egui::IconData> {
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
    let options = eframe::NativeOptions {
        // The first start fills the screen: at 1100x700 the two panels left the canvas
        // 516 px. After that the window's size, place and panel widths come back as they
        // were left (eframe's persistence).
        viewport: eframe::egui::ViewportBuilder::default()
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
