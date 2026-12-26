//! Every feature window in one table: its id, whether it is a dialog or a side window,
//! whether Esc closes it, and how to tell it is open and close it. Four string tables used
//! to say this, and a new window had to be added to each.
use crate::state::App;

/// One feature window. The id is what the window and its layer are made from
/// (`egui::Id::unique(id)`), so it must stay the same string the shell is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Win {
    Settings,
    About,
    NewConfirm,
    OpenConfirm,
    OverwriteConfirm,
    Blueprint,
    Tool,
    CombinedZoom,
    Palette,
    Shortcuts,
    Notices,
    History,
    Vars,
    Suites,
    Versions,
    Memory,
    McpAsk,
    Resume,
    Assist,
    CloseFailed,
    Player,
}

/// A dialog keeps the canvas from taking input; a side window floats beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Dialog,
    Side,
}

impl Win {
    pub(crate) const ALL: [Win; 21] = [
        Win::Settings,
        Win::About,
        Win::NewConfirm,
        Win::OpenConfirm,
        Win::OverwriteConfirm,
        Win::Blueprint,
        Win::Tool,
        Win::CombinedZoom,
        Win::Palette,
        Win::Shortcuts,
        Win::Notices,
        Win::History,
        Win::Vars,
        Win::Suites,
        Win::Versions,
        Win::Memory,
        Win::McpAsk,
        Win::Resume,
        Win::Assist,
        Win::CloseFailed,
        Win::Player,
    ];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Win::Settings => "modal-settings",
            Win::About => "modal-about",
            Win::NewConfirm => "modal-new-confirm",
            Win::OpenConfirm => "modal-open-confirm",
            Win::OverwriteConfirm => "modal-overwrite-confirm",
            Win::Blueprint => "modal-blueprint",
            Win::Tool => "modal-tool",
            Win::CombinedZoom => "modal-combined-zoom",
            Win::Palette => "modal-palette",
            Win::Shortcuts => "shortcuts-window",
            Win::Notices => "notices-window",
            Win::History => "modal-history",
            Win::Vars => "modal-vars",
            Win::Suites => "suites-window",
            Win::Versions => "versions-window",
            Win::Memory => "memory-window",
            Win::McpAsk => "mcp-ask",
            Win::Resume => "modal-resume",
            Win::Assist => "assist-window",
            Win::CloseFailed => "modal-close-failed",
            Win::Player => "player-window",
        }
    }

    pub(crate) fn kind(self) -> Kind {
        match self {
            Win::Settings
            | Win::About
            | Win::NewConfirm
            | Win::OpenConfirm
            | Win::OverwriteConfirm
            | Win::Blueprint
            | Win::Tool
            | Win::CombinedZoom
            | Win::CloseFailed
            | Win::Palette => Kind::Dialog,
            _ => Kind::Side,
        }
    }

    /// A question from an MCP server and the offer to resume a run are answered with their
    /// own buttons: Esc passes them by (and can still cancel the run they hold up). The
    /// assistant stays open beside the work: Esc is the canvas's, and closes it only with
    /// the pointer on it (`App::assist_takes_esc`).
    pub(crate) fn esc_closes(self) -> bool {
        !matches!(self, Win::McpAsk | Win::Resume | Win::Assist)
    }

    pub(crate) fn is_open(self, app: &App) -> bool {
        match self {
            Win::Settings => app.show_settings,
            Win::About => app.show_about,
            Win::NewConfirm => app.new_confirm_open,
            Win::OpenConfirm => app.pending_open.is_some(),
            Win::OverwriteConfirm => app.overwrite_confirm.is_some(),
            Win::Blueprint => app.blueprint_open,
            Win::Tool => app.tool_menu_for.is_some(),
            Win::CombinedZoom => app.show_combined_zoom,
            Win::Palette => app.keys.palette.is_some(),
            Win::Shortcuts => app.shortcuts_open,
            Win::Notices => app.notices_open,
            Win::History => app.runctl.history_open,
            Win::Vars => app.runctl.vars_open,
            Win::Suites => app.suites_open,
            Win::Versions => app.versions_open,
            Win::Memory => app.memory_open,
            Win::McpAsk => !app.asks.queue.is_empty(),
            Win::Resume => app.runctl.resume.is_some(),
            Win::Assist => app.assist.open && !app.assist.window,
            Win::CloseFailed => app.close_failed.is_some(),
            Win::Player => app.videos.playing.is_some(),
        }
    }

    /// Closes it as its own close button would. The two Esc passes by are left open.
    pub(crate) fn close(self, app: &mut App) {
        match self {
            Win::Settings => app.show_settings = false,
            Win::About => app.show_about = false,
            Win::NewConfirm => app.new_confirm_open = false,
            Win::OpenConfirm => app.pending_open = None,
            Win::OverwriteConfirm => app.overwrite_confirm = None,
            Win::Blueprint => app.blueprint_open = false,
            Win::Tool => app.tool_menu_for = None,
            Win::CombinedZoom => app.show_combined_zoom = false,
            Win::Palette => app.keys.palette = None,
            Win::Shortcuts => app.shortcuts_open = false,
            Win::Notices => app.notices_open = false,
            Win::History => {
                // Its records hold every node's output: let them go, as its ✕ does.
                app.runctl.history_open = false;
                app.runctl.history = None;
                app.runctl.history_whole = None;
            }
            Win::Vars => app.runctl.vars_open = false,
            Win::Suites => app.suites_open = false,
            Win::Versions => app.versions_open = false,
            Win::Memory => app.memory_open = false,
            Win::Assist => app.assist.open = false,
            Win::CloseFailed => app.close_failed = None,
            Win::Player => app.videos.playing = None,
            Win::McpAsk | Win::Resume => {}
        }
    }

    /// The open window Esc closes that is drawn in front of all the others, dialog or side
    /// window: the shortcut window opened over the settings is closed first.
    pub(crate) fn esc_front(app: &App, ctx: &eframe::egui::Context) -> Option<Win> {
        ctx.memory(|m| {
            let layers: Vec<eframe::egui::LayerId> = m.layer_ids().collect();
            layers.iter().rev().find_map(|l| {
                Win::ALL.into_iter().find(|w| {
                    l.id == eframe::egui::Id::unique(w.id()) && w.esc_closes() && w.is_open(app)
                })
            })
        })
    }

    /// Brings it in front of the other windows: a button that opens a window already open
    /// behind another left it hidden there.
    pub(crate) fn raise(self, ctx: &eframe::egui::Context) {
        ctx.move_to_top(eframe::egui::LayerId::new(
            eframe::egui::Order::Foreground,
            eframe::egui::Id::unique(self.id()),
        ));
    }

    /// The open window of `kind` drawn in front (that Esc may close when `esc_only`).
    pub(crate) fn front(
        app: &App,
        ctx: &eframe::egui::Context,
        kind: Kind,
        esc_only: bool,
    ) -> Option<Win> {
        let wanted = |w: &Win| w.kind() == kind && (!esc_only || w.esc_closes()) && w.is_open(app);
        ctx.memory(|m| {
            let layers: Vec<eframe::egui::LayerId> = m.layer_ids().collect();
            layers.iter().rev().find_map(|l| {
                Win::ALL
                    .into_iter()
                    .find(|w| l.id == eframe::egui::Id::unique(w.id()) && wanted(w))
            })
        })
    }

    /// Opens it for a test, with what it needs to show. `false` for the two that wait on
    /// outside work (an MCP question, an interrupted run).
    #[cfg(test)]
    pub(crate) fn open_for_test(self, app: &mut App) -> bool {
        let file = std::env::temp_dir().join("symphony-winreg-test.json");
        match self {
            Win::Settings => app.show_settings = true,
            Win::About => app.show_about = true,
            Win::NewConfirm => app.new_confirm_open = true,
            Win::OpenConfirm => app.pending_open = Some(file),
            Win::OverwriteConfirm => app.overwrite_confirm = Some(file),
            Win::Blueprint => app.blueprint_open = true,
            Win::Tool => {
                if app.nodes.is_empty() {
                    app.add_node("n".to_string(), "p".to_string(), true);
                }
                app.tool_menu_for = Some(app.nodes[0].id);
            }
            Win::CombinedZoom => app.show_combined_zoom = true,
            Win::Palette => app.keys.open_palette(),
            Win::Shortcuts => app.shortcuts_open = true,
            Win::Notices => app.notices_open = true,
            Win::History => app.runctl.history_open = true,
            Win::Vars => app.runctl.vars_open = true,
            Win::Suites => app.suites_open = true,
            Win::Versions => app.versions_open = true,
            Win::Memory => app.memory_open = true,
            Win::Assist => app.open_assist(),
            Win::CloseFailed => app.close_failed = Some("자동 저장 실패".to_string()),
            Win::Player => {
                let id = app.add_video_node("https://youtu.be/aqz-KE-bpKQ", None);
                app.play_video(id);
            }
            Win::McpAsk | Win::Resume => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ids are unique, and every window the shell draws is in the table (or is the one
    /// format window Esc handles on its own): a window left out could not be closed by Esc.
    #[test]
    fn every_shell_window_is_registered() {
        let ids: Vec<&str> = Win::ALL.iter().map(|w| w.id()).collect();
        let mut sorted = ids.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), ids.len(), "duplicate ids");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            // This file names the call in its own scan.
            if path.extension().is_none_or(|x| x != "rs") || path.ends_with("winreg.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path)
                .unwrap()
                .replace("\r\n", "\n");
            let mut rest = text.as_str();
            while let Some(at) = rest.find("Shell::new(") {
                rest = &rest[at + "Shell::new(".len()..];
                let open = rest.find('"').unwrap();
                let close = rest[open + 1..].find('"').unwrap();
                found.push(rest[open + 1..open + 1 + close].to_string());
            }
        }
        assert!(found.len() >= 17, "the scan found only {found:?}");
        for id in &found {
            if id == "{id}" || id == "memo-format" {
                continue;
            }
            assert!(
                ids.contains(&id.as_str()),
                "{id} is drawn but not registered"
            );
        }
    }
}
