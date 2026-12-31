//! The parts of a frame, in the order `App::frame_ui` runs them.

use eframe::egui;

use std::time::Duration;

use crate::app::{App, ESC_AGAIN, STATUS_FRESH, ai_window_size, key_once, text_focused};
use crate::i18n::t;
use crate::node::{PORT_HIT, blocked_cycle, in_port, input_port_target, is_mutual_only};
use crate::theme::*;
use crate::zoom::{anchored_canvas, clamp_zoom, point_in_rect};

impl App {
    /// The theme, the interface size, the window title and the fonts, where they changed
    /// since the last frame.
    pub(crate) fn frame_settings(&mut self, ctx: &egui::Context) {
        // Restore/import/settings can change the theme without a context at hand.
        if self.applied_theme != Some(self.config.theme) {
            crate::theme::apply_meta_theme(ctx, self.config.theme);
            self.applied_theme = Some(self.config.theme);
        }
        // The interface size from the settings (egui's own Ctrl+/- zoom is off: those keys
        // zoom the canvas).
        let scale = self.config.ui_scale.clamp(0.8, 1.6);
        if (ctx.zoom_factor() - scale).abs() > 0.001 {
            ctx.set_zoom_factor(scale);
        }
        // The title bar names the document file and marks unsaved changes.
        let title = self.window_title();
        if title != self.shown_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.shown_title = title;
        }
        // The app has its own Ctrl+Plus/Minus/0 canvas zoom; egui's built-in one would
        // also rescale the whole UI on the same keys.
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        // A Chinese or Japanese UI draws with its own fonts: picked when the language changes.
        // Not in tests: their contexts have no fonts, and loading them each time is slow.
        #[cfg(not(test))]
        if self.fonts_lang != Some(self.config.lang) {
            crate::fonts::install_for(ctx, self.config.lang);
            self.fonts_lang = Some(self.config.lang);
        }
    }

    /// A new or opened document forgets the widgets of the one before it.
    pub(crate) fn forget_widgets(&mut self, ctx: &egui::Context) {
        // A new or opened document starts with fresh widget memory: ids are per node id, and
        // node ids restart at 1, so old text-edit undo history and open sections carried over.
        if std::mem::take(&mut self.reset_ui_memory) {
            // The videos asked about and playing were the other document's.
            self.videos = Default::default();
            // Panels are the user's layout, not the document's (and the widths chosen).
            let salts = [crate::cards::MENU_PANEL_ID, crate::cards::RESULTS_PANEL_ID];
            let keep: Vec<_> = salts
                .into_iter()
                .map(|salt| crate::cards::panel_id(ctx, salt))
                .filter_map(|id| Some((id, egui::containers::panel::PanelState::load(ctx, id)?)))
                .collect();
            let chosen: Vec<(egui::Id, [f32; 2])> = salts
                .into_iter()
                .map(|salt| crate::rightpage::chosen_width_id(ctx, salt))
                .filter_map(|id| Some((id, ctx.data_mut(|d| d.get_persisted(id))?)))
                .collect();
            let folds = crate::cards::layout_folds(ctx);
            ctx.data_mut(|d| {
                d.clear();
                for (id, state) in keep {
                    d.insert_persisted(id, state);
                }
                for (id, width) in chosen {
                    d.insert_persisted(id, width);
                }
            });
            for fold in folds {
                fold.store(ctx);
            }
        }
    }

    /// A link drawn from port to port. Gives back whether a press landed on a port, and
    /// where on the canvas a file dropped now would land.
    pub(crate) fn port_drag(
        &mut self,
        ctx: &egui::Context,
        menu_open_at_start: bool,
    ) -> (bool, Option<egui::Pos2>) {
        let lang = self.config.lang;
        // ── Port drag-linking: press/drop detection (judged before cards) ──
        let pointer_down = ctx.input(|i| i.pointer.primary_down());
        let hover_now = ctx.pointer_hover_pos();
        let mut press_on_port = false;
        // Ports hidden under the side panels or a modal must not arm linking (previous-frame rects).
        let on_grip = [
            crate::cards::menu_grip_id(),
            crate::cards::results_grip_id(),
        ]
        .into_iter()
        .filter_map(|id| ctx.read_response(id))
        .any(|g| g.hovered() || g.dragged());
        let on_canvas = |p: egui::Pos2| {
            !on_grip
                && self
                    .central_rect
                    .is_some_and(|r| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3])
                && !self
                    .overlay_rects
                    .iter()
                    .any(|&r| point_in_rect([p.x, p.y], r))
        };
        // A press that lands on an open menu belongs to the menu.
        let port_press = (pointer_down && !self.was_down && !menu_open_at_start)
            .then(|| hover_now.filter(|p| on_canvas(*p)))
            .flatten()
            .and_then(|p| self.port_press_target(p).map(|id| (id, p)));
        // Hidden cards under a panel or dialog are not drop targets.
        let release_on_canvas = ctx.pointer_latest_pos().is_some_and(on_canvas);
        let file_drop_pos = ctx.pointer_hover_pos().filter(|p| on_canvas(*p));
        if let Some((id, p)) = port_press {
            // Fresh press: start linking when over an output port
            self.linking = Some(id);
            self.press_pos = Some(p);
            press_on_port = true;
            self.status = t(lang, "입력 동그라미를 클릭하거나 타이틀바를 클릭하세요.").to_string();
        }
        if !pointer_down && self.was_down {
            // Release: if it was a drag (moved 6px or more), try linking at the drop position
            if let (Some(src_id), Some(press), Some(p)) =
                (self.linking, self.press_pos, ctx.pointer_latest_pos())
            {
                if press.distance(p) > 6.0 {
                    let target = self.link_drop_target(src_id, p);
                    if let Some(dst) = target.filter(|_| release_on_canvas) {
                        let dup = self
                            .nodes
                            .iter()
                            .any(|n| n.id == dst && n.inputs.contains(&src_id));
                        if let Some(note) = crate::notelink::note_of(src_id) {
                            self.link_note(note, dst);
                        } else if blocked_cycle(&self.nodes, dst, src_id) {
                            self.status = t(lang, "순환 연결은 만들 수 없습니다.").to_string();
                        } else if dup {
                            self.status = t(lang, "이미 연결되어 있습니다.").to_string();
                        } else {
                            let mutual = is_mutual_only(&self.nodes, dst, src_id);
                            self.push_undo();
                            if let Some(node) = self.nodes.iter_mut().find(|n| n.id == dst) {
                                node.add_input(src_id);
                            }
                            self.status = if mutual {
                                t(lang, "양방향으로 연결했습니다.").to_string()
                            } else {
                                t(lang, "노드를 연결했습니다.").to_string()
                            };
                            self.mark_dirty();
                        }
                    } else {
                        self.status = t(lang, "연결 모드를 취소했습니다.").to_string();
                    }
                    self.linking = None;
                } else if let Some(dst) =
                    input_port_target(&self.nodes, src_id, [p.x, p.y]).filter(|_| release_on_canvas)
                {
                    // Finished with a click over an input port: complete the link
                    // (output port click → input port click).
                    self.complete_link(src_id, dst, lang);
                }
                self.press_pos = None;
            } else if let (Some(src_id), Some(p)) = (self.linking, ctx.pointer_latest_pos()) {
                // Ended with a click while armed via a button or similar: complete the link if over an input port.
                if let Some(dst) =
                    input_port_target(&self.nodes, src_id, [p.x, p.y]).filter(|_| release_on_canvas)
                {
                    self.complete_link(src_id, dst, lang);
                }
                self.press_pos = None;
            } else {
                self.press_pos = None;
            }
        }
        (press_on_port, file_drop_pos)
    }

    /// The node a link from `src_id` dropped at `p` goes to.
    fn link_drop_target(&self, src_id: usize, p: egui::Pos2) -> Option<usize> {
        // Priority 1: another node's input port (topmost card first) that no card
        // above it covers at the drop point.
        for (i, node) in self.nodes.iter().enumerate().rev() {
            if node.id == src_id || crate::node::port_hidden(&self.nodes, i, [p.x, p.y]) {
                continue;
            }
            if let Some(r) = node.last_rect {
                let ip = in_port(r);
                if p.distance(egui::Pos2::new(ip[0], ip[1])) < PORT_HIT + 6.0 {
                    return Some(node.id);
                }
            }
        }
        // Priority 2: another node's card body (topmost card first)
        for node in self.nodes.iter().rev() {
            if node.id == src_id {
                continue;
            }
            if let Some(r) = node.last_rect {
                let rect = egui::Rect::from_min_max(
                    egui::Pos2::new(r[0], r[1]),
                    egui::Pos2::new(r[2], r[3]),
                );
                if rect.contains(p) {
                    return Some(node.id);
                }
            }
        }
        None
    }

    /// Ctrl+C, X and V on the canvas.
    pub(crate) fn canvas_clipboard(&mut self, ctx: &egui::Context) {
        // ── Clipboard on the canvas: Ctrl+C / X / V arrive as events, not keys ──
        // Skipped while typing, or when text is selected in an output (that copy is the text's).
        // egui 0.37 reports a selection in any window and keeps a closed window's: back in
        // this one, what was selected elsewhere is let go, or cards could not be copied.
        let focused = ctx.input(|i| i.focused);
        if focused && !self.window_focused {
            ctx.plugin::<egui::text_selection::LabelSelectionState>()
                .lock()
                .clear_selection();
        }
        self.window_focused = focused;
        let label_selection = ctx
            .plugin::<egui::text_selection::LabelSelectionState>()
            .lock()
            .has_selection();
        // Not while a new key is picked either: there Ctrl+X is a key refused, not a cut.
        if !text_focused(ctx)
            && !self.modal_open()
            && !self.pointer_over_window(ctx)
            && self.keys.capture.is_none()
        {
            let events = ctx.input(|i| i.events.clone());
            for ev in events {
                match ev {
                    // Clicking any output leaves an empty text cursor, so only Copy and Cut
                    // yield to it: there is nothing for that text to do with a paste.
                    egui::Event::Copy | egui::Event::Cut if label_selection => {}
                    egui::Event::Copy => {
                        if let Some(text) = self.copy_selection() {
                            ctx.copy_text(text);
                        }
                    }
                    egui::Event::Cut => {
                        if let Some(text) = self.copy_selection() {
                            ctx.copy_text(text);
                            let ids: Vec<usize> = self.selected.iter().copied().collect();
                            self.delete_picked(&ids, &self.notes_picked());
                            self.selected.clear();
                        }
                    }
                    egui::Event::Paste(text) => {
                        // At the pointer when it is over the canvas.
                        let at = ctx.pointer_hover_pos().and_then(|p| {
                            self.central_rect
                                .filter(|c| {
                                    p.x >= c[0] && p.x <= c[2] && p.y >= c[1] && p.y <= c[3]
                                })
                                .map(|_| self.to_canvas([p.x, p.y]))
                        });
                        self.paste_text(&text, at);
                    }
                    // A copied picture or screenshot (the clipboard had no text): a picture
                    // note, at the pointer when it is over the canvas.
                    egui::Event::PasteImage(img) => {
                        let at = ctx.pointer_hover_pos().and_then(|p| {
                            self.central_rect
                                .filter(|c| {
                                    p.x >= c[0] && p.x <= c[2] && p.y >= c[1] && p.y <= c[3]
                                })
                                .map(|_| self.to_canvas([p.x, p.y]))
                        });
                        self.paste_image_note(&img, at);
                    }
                    _ => {}
                }
            }
        }
    }

    /// The canvas moved with the middle button.
    pub(crate) fn middle_drag(&mut self, ctx: &egui::Context) {
        // Middle-button drag pans from anywhere on the canvas, cards included.
        if ctx.input(|i| i.pointer.middle_down()) && !self.modal_open() {
            let over_canvas = ctx.pointer_hover_pos().is_some_and(|p| {
                self.central_rect
                    .is_some_and(|c| p.x >= c[0] && p.x <= c[2] && p.y >= c[1] && p.y <= c[3])
            });
            // A drag that began on a window over the canvas is the window's.
            let began = egui::Id::unique("middle-pan-on-canvas");
            if ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Middle)) {
                let mine = !self.pointer_over_window(ctx);
                ctx.data_mut(|d| d.insert_temp(began, mine));
            }
            let mine = ctx.data(|d| d.get_temp::<bool>(began)).unwrap_or(true);
            let d = ctx.input(|i| i.pointer.delta());
            if over_canvas && mine && d != egui::Vec2::ZERO {
                self.canvas[0] += d.x;
                self.canvas[1] += d.y;
                self.mark_view_moved();
            }
        }
    }

    /// Esc, a right click that ends link mode, and the arrow keys.
    pub(crate) fn esc_and_arrows(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        // ── Esc, right-click and the arrows (untouched while typing) ──
        if !text_focused(ctx) {
            // A dialog in front owns the keys: arrows must not change the canvas behind it.
            let canvas_keys = !self.modal_open() && !self.pointer_over_window(ctx);
            // Only when no widget has the keyboard: with a button focused by Tab, an arrow
            // moved the focus and the canvas at once.
            let plain_keys = canvas_keys && ctx.memory(|m| m.focused()).is_none();
            // egui already dropped text focus on this Esc, so ask whether a field had it last frame:
            // Esc that leaves a prompt box must not cancel the running batch.
            // Esc that closes a dropdown or menu (still open as of last frame) is not a cancel.
            // Held Esc must not close the dialog and then cancel the batch behind it.
            let esc = key_once(ctx, egui::Key::Escape)
                && self.editing_title.is_none()
                && !self.typing_prev
                && !egui::Popup::is_any_open(ctx);
            let running = !self.pending.is_empty() || self.batch.is_active();
            // The Esc press's own modifiers: the frame's modifier state can lag a press.
            let shift = ctx.input(|i| {
                i.events.iter().any(|e| {
                    matches!(e, egui::Event::Key {
                        key: egui::Key::Escape,
                        pressed: true,
                        modifiers,
                        ..
                    } if modifiers.shift)
                })
            });
            if esc && running && shift {
                // Shift+Esc stops the run at once, whatever windows are open, as the stop
                // button and the status line say: it used to close one window per press.
                // Nothing else takes this press (the palette would close too).
                self.esc_armed = None;
                self.cancel_all();
                ctx.input_mut(|i| {
                    i.events.retain(|e| {
                        !matches!(
                            e,
                            egui::Event::Key {
                                key: egui::Key::Escape,
                                pressed: true,
                                ..
                            }
                        )
                    });
                });
            } else if esc && self.assist_takes_esc(ctx) {
                self.assist.open = false;
            } else if esc && (self.modal_open() || self.closable_side_window_open()) {
                // With a window open, Esc closes the one in front instead of cancelling the
                // batch behind it, whether dialog or side window.
                match crate::winreg::Win::esc_front(self, ctx) {
                    Some(w) => w.close(self),
                    None if self.modal_open() => self.close_front_modal(ctx),
                    None => self.close_front_side_window(ctx),
                }
            } else if esc && self.memo_format.is_some() {
                self.memo_format = None;
            } else if esc {
                // Esc undoes the smallest thing first: link mode, then the selection. Stopping
                // a paid run takes Shift+Esc or a second Esc: one key used to cancel a 100-node
                // run when all that was meant was to deselect.
                if self.linking.is_some() {
                    self.linking = None;
                    self.status = t(lang, "연결 모드를 취소했습니다.").to_string();
                } else if !self.selected.is_empty()
                    || self.band_start.is_some()
                    || self.note_sel.is_some()
                    || !self.picked.is_empty()
                {
                    // Deselecting first even when armed: a click on a card between the two
                    // presses meant this Esc for the selection, not for the run.
                    self.esc_armed = None;
                    self.selected.clear();
                    self.drop_notes();
                    self.band_start = None;
                } else if running && self.esc_armed.is_some_and(|at| at.elapsed() < ESC_AGAIN) {
                    self.esc_armed = None;
                    self.cancel_all();
                } else if running {
                    self.esc_armed = Some(std::time::Instant::now());
                    self.status = t(
                        lang,
                        "실행 중입니다. 모두 취소하려면 Esc를 한 번 더 누르세요 (Shift+Esc는 바로 취소).",
                    )
                    .to_string();
                }
            }
            // Right-click also cancels link mode.
            if ctx.input(|i| i.pointer.secondary_clicked()) && self.linking.is_some() {
                self.linking = None;
                self.status = t(lang, "연결 모드를 취소했습니다.").to_string();
            }
            // Arrow keys pan the canvas (larger step with Shift)
            // Alt+arrow goes to the next card instead.
            if plain_keys && !ctx.input(|i| i.modifiers.alt) {
                let pan = if ctx.input(|i| i.modifiers.shift) {
                    200.0
                } else {
                    40.0
                };
                let mut moved = false;
                if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
                    self.canvas[0] += pan;
                    moved = true;
                }
                if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
                    self.canvas[0] -= pan;
                    moved = true;
                }
                if ctx.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                    self.canvas[1] += pan;
                    moved = true;
                }
                if ctx.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                    self.canvas[1] -= pan;
                    moved = true;
                }
                if moved {
                    self.mark_view_moved();
                }
            }
        }
    }

    /// Pinch and Ctrl+wheel.
    pub(crate) fn pinch_zoom(&mut self, ctx: &egui::Context) {
        // ── Pinch / Ctrl+wheel smooth zoom (cursor-anchored, excluding overlays) ──
        // Kept outside the keyboard gate so it works while typing.
        // Plain wheel (raw) is handled on the card side and left alone here.
        {
            let zf = ctx.input(|i| i.zoom_delta());
            if (zf - 1.0).abs() > 0.0001 {
                let anchor = ctx
                    .pointer_hover_pos()
                    .map_or_else(|| self.zoom_center(), |m| [m.x, m.y]);
                let over_overlay = ctx.pointer_hover_pos().is_some_and(|m| {
                    self.overlay_rects
                        .iter()
                        .any(|&r| point_in_rect([m.x, m.y], r))
                });
                let in_canvas = ctx.pointer_hover_pos().is_some_and(|m| {
                    self.central_rect
                        .is_some_and(|r| m.x >= r[0] && m.x <= r[2] && m.y >= r[1] && m.y <= r[3])
                });
                if in_canvas && !over_overlay {
                    let floor = self.zoom_floor().min(self.zoom);
                    let new_zoom = clamp_zoom(self.zoom * zf).max(floor);
                    self.canvas = anchored_canvas(self.canvas, anchor, self.zoom, new_zoom);
                    self.zoom = new_zoom;
                    self.mark_view_moved();
                }
                // Request repaint so residual smoothing applies on the next frame too.
                ctx.request_repaint();
            }
        }
    }

    /// Files dropped on the window at `file_drop_pos` (`None`: not known where).
    pub(crate) fn take_dropped_files(
        &mut self,
        ctx: &egui::Context,
        file_drop_pos: Option<egui::Pos2>,
    ) {
        let lang = self.config.lang;
        // ── File drag-and-drop: attach images to nodes ──
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        // A canvas file saved by the app opens like "Open" (asking first when it would
        // replace the cards), unless it lands on a card that takes files: there a .json is
        // data, as before.
        let on_file_card = file_drop_pos.is_some_and(|pos| {
            self.nodes
                .iter()
                .rev()
                .find(|n| {
                    n.last_rect
                        .is_some_and(|r| point_in_rect([pos.x, pos.y], r))
                })
                .is_some_and(|n| n.mode.takes_files())
        });
        let canvas_file = (!on_file_card)
            .then(|| {
                dropped
                    .iter()
                    .filter_map(|f| f.path().to_str().map(str::to_string))
                    .find(|p| crate::state::is_canvas_file(p))
            })
            .flatten();
        if let Some(path) = &canvas_file {
            self.request_open(std::path::PathBuf::from(path));
        }
        // Tables, then recordings: each kind has a card of its own.
        let kinds: [fn(&str) -> bool; 2] = [crate::dataprof::is_data_file, crate::speech::is_audio];
        let mut step = 0.0_f32;
        for kind in kinds {
            let files: Vec<String> = dropped
                .iter()
                .filter_map(|f| f.path().to_str().map(str::to_string))
                .filter(|p| kind(p) && Some(p) != canvas_file.as_ref())
                .collect();
            if files.is_empty() {
                continue;
            }
            let at = file_drop_pos.map(|pos| {
                [
                    (pos.x - self.canvas[0]) / self.zoom,
                    (pos.y - self.canvas[1]) / self.zoom,
                ]
            });
            let hit = file_drop_pos.and_then(|pos| {
                self.nodes
                    .iter()
                    .rev()
                    .find(|n| {
                        n.last_rect.is_some_and(|r| {
                            pos.x >= r[0] && pos.x <= r[2] && pos.y >= r[1] && pos.y <= r[3]
                        })
                    })
                    .map(|n| n.id)
            });
            // A spreadsheet that fits a table is one, ready to be linked into a node.
            let onto = hit.filter(|id| {
                self.nodes
                    .iter()
                    .any(|n| n.id == *id && n.mode.takes_files())
            });
            let mut left = Vec::new();
            for file in files {
                let at = at.map(|[x, y]| [x + step, y + step]);
                if onto.is_none()
                    && !(at.is_none() && self.data_node_waits())
                    && self.drop_as_table(&file, at)
                {
                    step += 36.0;
                } else {
                    left.push(file);
                }
            }
            if !left.is_empty() {
                self.drop_data_files(left, hit, at);
            }
        }
        // winit on Windows doesn't report where a file was dropped, and no pointer moves arrive
        // during an OS drag, so the position is often unknown. Then never guess a card (the one
        // at the canvas center got the image): make a new card in a free spot instead.
        let drop_at = file_drop_pos;
        let mut made = 0.0_f32;
        // Files nothing is made of: said, or the drop looked as if it had not been seen.
        let mut refused: Vec<String> = Vec::new();
        for file in &dropped {
            if let Some(path) = file.path().to_str() {
                let lower = path.to_lowercase();
                let is_img = ["png", "jpg", "jpeg", "webp", "bmp", "gif", "heic", "heif"]
                    .iter()
                    .any(|e| lower.ends_with(&format!(".{e}")));
                // A text or document: the picker's kinds only (a program dropped by mistake
                // is no text).
                let taken = Some(path) == canvas_file.as_deref()
                    || crate::dataprof::is_data_file(path)
                    || crate::speech::is_audio(path);
                let is_text = !is_img
                    && !taken
                    && !lower.ends_with(".pdf")
                    && crate::attach::PICKER_EXTENSIONS
                        .iter()
                        .any(|e| lower.ends_with(&format!(".{e}")));
                if !is_img && !is_text && !taken {
                    if lower.ends_with(".pdf") {
                        self.drop_pdf(path, drop_at, made);
                        made += 1.0;
                    } else {
                        let name = crate::attach::file_name(path);
                        refused.push(match crate::attach::unread(path) {
                            Some(why) => format!("{name}: {}", t(lang, why)),
                            None => name,
                        });
                    }
                }
                if !is_img && !is_text {
                    continue;
                }
                // Topmost card first, like every other hit test.
                let hit = drop_at.and_then(|pos| {
                    self.nodes.iter().rev().find(|n| {
                        n.last_rect.is_some_and(|r| {
                            pos.x >= r[0] && pos.x <= r[2] && pos.y >= r[1] && pos.y <= r[3]
                        })
                    })
                });
                let hit = hit.map(|n| n.id);
                // Several files fan out instead of stacking exactly on each other.
                let at = drop_at.map(|pos| {
                    [
                        (pos.x - self.canvas[0]) / self.zoom + made * 36.0,
                        (pos.y - self.canvas[1]) / self.zoom + made * 36.0,
                    ]
                });
                if is_text {
                    self.drop_text_file(path, hit, at);
                    made += 1.0;
                } else if let Some(target) = hit {
                    self.set_card_image(target, std::path::Path::new(path));
                } else {
                    // A picture of its own, to be linked into any node (one undo step).
                    self.add_image_note(std::path::Path::new(path), at);
                    made += 1.0;
                }
            }
        }
        if !refused.is_empty() {
            let names: Vec<&str> = refused.iter().map(String::as_str).collect();
            self.status = t(lang, "가져올 수 없는 파일입니다: {names}")
                .replace("{names}", &crate::state::some_names(&names));
        }
    }

    /// A PDF dropped on the window: attached to the node it lands on, or to a new one that
    /// asks about it. The AIs read it as it is; there is no text of it to make a note of.
    fn drop_pdf(&mut self, path: &str, drop_at: Option<egui::Pos2>, made: f32) {
        let lang = self.config.lang;
        let takes = |n: &crate::node::PromptNode| {
            n.mode.takes_files() && n.mode != crate::node::NodeMode::Transcribe
        };
        let onto = drop_at.and_then(|pos| {
            self.nodes.iter().rev().find(|n| {
                n.last_rect
                    .is_some_and(|r| point_in_rect([pos.x, pos.y], r))
            })
        });
        if let Some(id) = onto.filter(|n| takes(n)).map(|n| n.id) {
            self.push_undo();
            self.attach_files(id, vec![path.to_string()]);
            return;
        }
        let id = self.next_id;
        // add_node takes the undo snapshot itself.
        self.add_node(crate::attach::file_name(path), String::new(), true);
        let place = drop_at.map(|pos| {
            [
                (pos.x - self.canvas[0]) / self.zoom + made * 36.0,
                (pos.y - self.canvas[1]) / self.zoom + made * 36.0,
            ]
        });
        if let (Some(place), Some(node)) = (place, self.nodes.iter_mut().find(|n| n.id == id)) {
            node.pos = place;
        }
        self.attach_files(id, vec![path.to_string()]);
        self.status = t(
            lang,
            "PDF를 첨부한 노드를 만들었습니다. 물어볼 말을 적고 실행하세요.",
        )
        .to_string();
        self.mark_dirty();
    }

    /// The status bar. Gives back the waiting node its button asked to be shown.
    pub(crate) fn status_bar(&mut self, root: &mut egui::Ui) -> Option<usize> {
        let lang = self.config.lang;
        // ── Bottom status bar ── (before every other panel: egui gives the central panel
        // whatever is left, so a bar added after it was drawn over the canvas and the cards)
        // ─────────────────────────────────────
        let mut show_waiting = None;
        egui::Panel::bottom("status_bar").show(root, |ui| {
            ui.horizontal(|ui| {
                // A node waiting for a person, in plain sight whatever the zoom: zoomed
                // out, a card is a tile with no buttons, and a run waited 12 hours on one.
                let waiting = self.waiting_for_person();
                if !waiting.is_empty() {
                    let amber = crate::theme::warn_ink(ui);
                    let label = t(lang, "승인 대기 {n}개 — 보기")
                        .replace("{n}", &waiting.len().to_string());
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(label)
                                    .color(crate::theme::on_fill(amber))
                                    .strong(),
                            )
                            .fill(amber),
                        )
                        .on_hover_text(t(
                            lang,
                            "사람의 승인을 기다리는 노드로 이동합니다. 승인하기 전에는 뒤 노드가 실행되지 않습니다.",
                        ))
                        .clicked()
                    {
                        // The next one after the one already shown.
                        let at = waiting
                            .iter()
                            .position(|id| self.selected.len() == 1 && self.selected.contains(id));
                        show_waiting = Some(waiting[at.map_or(0, |i| (i + 1) % waiting.len())]);
                    }
                }
                // The fixed fields from the right first, so a long message is what gets
                // cut, not "saved" and the run's progress.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(subtle(if self.dirty {
                        t(lang, "저장 중…")
                    } else {
                        t(lang, "저장됨")
                    }));
                    if !self.config.doc_path.is_empty() && self.doc_dirty {
                        ui.label(
                            egui::RichText::new(t(lang, "• 문서에 저장 안 됨"))
                                .color(crate::theme::warn_ink(ui)),
                        )
                        .on_hover_text(t(lang, "Ctrl+S로 문서 파일에 저장합니다"));
                    }
                    ui.separator();
                    ui.label(subtle(format!("{}%", (self.zoom * 100.0).round() as i32)))
                        .on_hover_text(t(lang, "줌"));
                    if !self.selected.is_empty() {
                        ui.label(subtle(
                            t(lang, "선택 {n}").replace("{n}", &self.selected.len().to_string()),
                        ));
                    }
                    if self.batch.is_active() {
                        let queue = self.batch.queue().to_vec();
                        let total = queue.len().max(1);
                        let done = self.batch.done_count().min(total);
                        // Only what this run finished: a card keeps its last run's usage until
                        // its new answer comes, so at 0/100 the queue showed the last run's cost.
                        if let Some(cost) =
                            crate::run::usage_compact(&self.nodes, self.batch.done())
                        {
                            ui.label(subtle(cost));
                        }
                        if let Some(ahead) = self.run_outlook() {
                            ui.label(subtle(ahead)).on_hover_text(t(
                                lang,
                                "끝난 노드들이 쓴 비용과 시간으로 어림한 값입니다",
                            ));
                        }
                        ui.add(
                            egui::ProgressBar::new(done as f32 / total as f32)
                                .desired_width(120.0)
                                .text(format!("{done}/{total}")),
                        )
                        .on_hover_text(t(lang, "실행 진행 · 멈추려면 Shift+Esc"));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.label(subtle(t(lang, "상태:")));
                        // A message fades after a while, so an old one does not read as news.
                        if self.status != self.status_seen {
                            self.status_seen = self.status.clone();
                            self.status_at = std::time::Instant::now();
                        }
                        // One line: a copied multi-line text would otherwise grow the bar.
                        let line = self.status.replace(['\r', '\n'], " ");
                        let text = if self.status_at.elapsed() > STATUS_FRESH {
                            subtle(line)
                        } else {
                            egui::RichText::new(line)
                        };
                        ui.add(egui::Label::new(text).truncate())
                            .on_hover_text(self.status.clone());
                    });
                });
            });
        });
        show_waiting
    }

    /// The windows of their own beside the main one, except the assistant's.
    pub(crate) fn os_windows(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        // ── OS-independent windows: same Context, so the main theme applies as-is ──
        if self.show_results_window {
            crate::gui::own_window(
                ctx,
                egui::ViewportId(egui::Id::unique("results_window")),
                egui::ViewportBuilder::default()
                    .with_title(t(lang, "라이브 결과"))
                    .with_inner_size([560.0, 460.0]),
                palette(self.config.theme).result,
                |vui, _class| {
                    let vctx = &vui.ctx().clone();
                    let pal = palette(self.config.theme);
                    let inner = crate::liveai::esc_is_inner(vctx);
                    egui::CentralPanel::default()
                        .frame(crate::gui::os_frame(pal.result))
                        .show(vui, |ui| {
                            self.render_results_window(vctx, ui);
                        });
                    self.results_window_keys(vctx, inner);
                },
            );
        }
        if self.output_window.is_some() {
            let title = self
                .nodes
                .iter()
                .find(|n| Some(n.id) == self.output_window)
                .map(|n| n.title.clone())
                .unwrap_or_default();
            crate::gui::own_window(
                ctx,
                egui::ViewportId(egui::Id::unique("node_output_window")),
                egui::ViewportBuilder::default()
                    .with_title(title)
                    .with_inner_size([520.0, 420.0]),
                palette(self.config.theme).window,
                |vui, _class| {
                    let vctx = &vui.ctx().clone();
                    let pal = palette(self.config.theme);
                    let inner = crate::liveai::esc_is_inner(vctx);
                    egui::CentralPanel::default()
                        .frame(crate::gui::os_frame(pal.window))
                        .show(vui, |ui| {
                            self.render_output_window(vctx, ui);
                        });
                    self.output_window_keys(vctx, inner);
                },
            );
        }
        if self.edit_win.is_some() {
            let title = self.edit_window_title();
            crate::gui::own_window(
                ctx,
                egui::ViewportId(egui::Id::unique("edit_window")),
                egui::ViewportBuilder::default()
                    .with_title(title)
                    .with_inner_size(ai_window_size(ctx))
                    .with_min_inner_size([560.0, 380.0]),
                palette(self.config.theme).window,
                |vui, _class| {
                    let vctx = &vui.ctx().clone();
                    let pal = palette(self.config.theme);
                    let inner = crate::liveai::esc_is_inner(vctx);
                    egui::CentralPanel::default()
                        .frame(crate::gui::os_frame(pal.window))
                        .show(vui, |ui| {
                            self.render_edit_window(vctx, ui);
                        });
                    self.edit_window_keys(vctx, inner);
                },
            );
        }
        // The AI analyses started from the right panel (report, summary, …).
        if self.live_ai.window {
            crate::gui::own_window(
                ctx,
                egui::ViewportId(egui::Id::unique("live_ai_window")),
                egui::ViewportBuilder::default()
                    .with_title(t(lang, "AI 분석 결과"))
                    // Room for a four-column table beside the design editor, but never past
                    // the screen (900x720 opened larger than an 800x500 main window).
                    .with_inner_size(ai_window_size(ctx))
                    .with_min_inner_size([520.0, 380.0]),
                palette(self.config.theme).window,
                |vui, _class| {
                    let vctx = &vui.ctx().clone();
                    let pal = palette(self.config.theme);
                    // Esc closes what is on top first: an open menu or colour picker, a
                    // field being typed in, then the design editor, then the window. It
                    // shut the whole window from a menu (read before drawing: the menu
                    // has closed itself by the end of the frame).
                    let inner = crate::liveai::esc_is_inner(vctx);
                    egui::CentralPanel::default()
                        .frame(crate::gui::os_frame(pal.window))
                        .show(vui, |ui| {
                            self.render_live_ai_window(vctx, ui);
                        });
                    if std::mem::take(&mut self.live_ai.raise) {
                        vctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                    let (close, esc) = vctx.input(|i| {
                        (
                            i.viewport().close_requested(),
                            i.key_pressed(egui::Key::Escape),
                        )
                    });
                    if close {
                        self.live_ai.window = false;
                    } else if esc {
                        self.live_ai.escape(inner);
                    }
                },
            );
        }
    }

    /// Confirmations asked for and not given.
    pub(crate) fn expire_confirms(&mut self, ctx: &egui::Context) {
        // Delete/clear confirm arming expires after 4 seconds.
        if let Some((_, at)) = self.confirm_delete
            && at.elapsed() > Duration::from_secs(4)
        {
            self.confirm_delete = None;
        }
        if let Some((_, at)) = self.confirm_note_delete
            && at.elapsed() > Duration::from_secs(4)
        {
            self.confirm_note_delete = None;
        }
        if let Some((_, at)) = &self.confirm_multi_delete
            && at.elapsed() > Duration::from_secs(4)
        {
            self.confirm_multi_delete = None;
        }
        if let Some(at) = self.confirm_clear
            && at.elapsed() > Duration::from_secs(4)
        {
            self.confirm_clear = None;
        }
        if let Some(at) = self.confirm_api_reset
            && at.elapsed() > Duration::from_secs(4)
        {
            self.confirm_api_reset = None;
        }
        // Wake when an armed confirm expires, or its button keeps saying "confirm".
        let armed = [
            self.confirm_delete.map(|(_, at)| at),
            self.confirm_note_delete.map(|(_, at)| at),
            self.confirm_multi_delete.as_ref().map(|(_, at)| *at),
            self.confirm_clear,
            self.confirm_api_reset,
        ];
        if let Some(left) = armed
            .iter()
            .flatten()
            .map(|at| Duration::from_secs(4).saturating_sub(at.elapsed()))
            .min()
        {
            ctx.request_repaint_after(left + Duration::from_millis(50));
        }
    }

    /// A right click on text. `spent`: it only ended link mode or closed a menu.
    pub(crate) fn right_click_text(&mut self, ctx: &egui::Context, spent: bool) {
        let lang = self.config.lang;
        // Right click: text is copied, a text field opens its menu (see copytext).
        self.render_text_menu(ctx);
        let right_click = ctx
            .input(|i| {
                i.pointer
                    .secondary_clicked()
                    .then(|| i.pointer.interact_pos())
            })
            .flatten()
            .filter(|_| !spent);
        // (A part selected in an output is copied with Ctrl+C; egui reports a selection on
        // any press on a label, the right one included, so it can't be told apart here.)
        match crate::copytext::handle(ctx, &mut self.copy_probe, right_click) {
            Some(crate::copytext::Hit::Text(text)) => {
                ctx.copy_text(text.clone());
                let preview: String = text.chars().take(40).collect();
                let more = if text.chars().count() > 40 { "…" } else { "" };
                self.status =
                    t(lang, "복사했습니다: {text}").replace("{text}", &format!("{preview}{more}"));
            }
            Some(crate::copytext::Hit::Field {
                id,
                at,
                text,
                secret,
            }) => {
                let sel = self
                    .text_sel
                    .filter(|(field, _)| *field == id)
                    .map(|(_, range)| range);
                self.text_menu = Some(crate::state::TextMenu {
                    field: id,
                    at,
                    text,
                    secret,
                    sel,
                    opened: ctx.cumulative_pass_nr(),
                });
            }
            None => {}
        }
    }
}
