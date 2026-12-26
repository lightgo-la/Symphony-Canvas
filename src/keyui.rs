//! The keyboard's own screens: the command palette, the leader key's panel of next keys,
//! the letters on the cards, and the shortcut window where keys are changed. What the keys
//! do is `commands.rs`.
use eframe::egui::{
    self, Align2, CornerRadius, FontId, Key, Margin, Rect, RichText, Sense, Stroke, pos2, vec2,
};

use crate::commands::{Chord, Cmd, Group, KeyMap, Scope, Spec, TABLE, chords_shown};
use crate::gui::{Icon, Shell, fit_text};
use crate::i18n::t;
use crate::state::App;
use crate::theme::*;
use crate::winreg::Win;

/// Commands kept at the top of an empty palette.
const RECENT: usize = 5;
/// Most rows the palette lists.
const PALETTE_ROWS: usize = 200;
const PALETTE_ROW_H: f32 = 30.0;
/// The letters on the cards, the home row first.
const HINT_KEYS: &[u8; 26] = b"ASDFGHJKLQWERTYUIOPZXCVBNM";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hit {
    Command(Cmd),
    Node(usize),
}

#[derive(Default)]
pub(crate) struct Finder {
    pub(crate) query: String,
    /// The query `hits` were found for; `None` before the first search.
    found_for: Option<String>,
    pub(crate) hits: Vec<Hit>,
    pub(crate) at: usize,
    /// The picked row moved by key: bring it into view.
    follow: bool,
    /// Its search has had the cursor: a text box that takes it afterwards was clicked.
    had_cursor: bool,
}

pub(crate) struct Hints {
    typed: String,
    /// Node id and its letters.
    pub(crate) labels: Vec<(usize, String)>,
}

/// What the keyboard is in the middle of.
#[derive(Default)]
pub(crate) struct KeyUi {
    pub(crate) map: KeyMap,
    pub(crate) palette: Option<Finder>,
    /// The leader key was pressed: waiting for a group, or for a key in one.
    pub(crate) leader: Option<Option<Group>>,
    pub(crate) hints: Option<Hints>,
    /// The shortcut window waits for this command's new key.
    pub(crate) capture: Option<Cmd>,
    /// Why the last key was not taken.
    pub(crate) capture_note: String,
    filter: String,
    recent: Vec<Cmd>,
    /// A node whose prompt gets the cursor once it is drawn, and the frames left to wait.
    pub(crate) prompt_focus: Option<(usize, u8)>,
    /// A key that ran a command and is still held: its auto-repeat is no one's, or a held
    /// Enter typed new lines into the prompt it had just opened.
    held: Option<Key>,
}

impl KeyUi {
    pub(crate) fn open_palette(&mut self) {
        self.palette = Some(Finder::default());
        self.leader = None;
        self.hints = None;
    }

    pub(crate) fn start_leader(&mut self) {
        self.leader = Some(None);
    }

    fn in_mode(&self) -> bool {
        self.leader.is_some() || self.hints.is_some() || self.capture.is_some()
    }
}

/// Takes a key press out of the frame, so nothing after this reads it as well.
fn eat(ctx: &egui::Context, key: Key) {
    take_presses(ctx, key, false);
}

/// Takes the presses of `key` (only its auto-repeats, when `repeats`) out of the frame, with
/// the text each typed: egui-winit sends that right after the key, leaving it out only with
/// Ctrl, and a text box in focus took it (Alt+1 opened a page and typed "1"). What an IME
/// composes comes as `Event::Ime` and stays.
fn take_presses(ctx: &egui::Context, key: Key, repeats: bool) {
    ctx.input_mut(|i| {
        let mut after_it = false;
        i.events.retain(|e| {
            let it = matches!(e, egui::Event::Key { key: k, pressed: true, repeat, .. }
                if *k == key && (*repeat || !repeats));
            let keep = !it && !(after_it && matches!(e, egui::Event::Text(_)));
            after_it = it;
            keep
        });
    });
}

fn is_modifier(key: Key) -> bool {
    ["Shift", "Control", "Alt", "Super"]
        .iter()
        .any(|m| key.name().starts_with(m))
}

/// The letter or digit a key types.
fn key_char(key: Key) -> Option<char> {
    let mut chars = key.name().chars();
    let c = chars.next()?;
    (chars.next().is_none() && c.is_ascii_alphanumeric()).then_some(c.to_ascii_uppercase())
}

/// Letters for `n` cards, none the start of another: one each up to 26, then two.
fn hint_labels(n: usize) -> Vec<String> {
    let key = |i: usize| HINT_KEYS[i] as char;
    if n <= HINT_KEYS.len() {
        return (0..n).map(|i| key(i).to_string()).collect();
    }
    let most = HINT_KEYS.len() * HINT_KEYS.len();
    (0..n.min(most))
        .map(|i| format!("{}{}", key(i / HINT_KEYS.len()), key(i % HINT_KEYS.len())))
        .collect()
}

impl App {
    /// Every key press of the frame, through the command table.
    pub(crate) fn run_shortcuts(&mut self, ctx: &egui::Context) {
        self.keys.map.follow(&self.config.keymap);
        self.end_stale_key_modes(ctx);
        if let Some(key) = self.keys.held {
            if ctx.input(|i| i.key_down(key)) {
                take_presses(ctx, key, true);
            } else {
                self.keys.held = None;
            }
        }
        if self.keys.capture.is_some() {
            self.capture_clipboard_keys(ctx);
        }
        let presses: Vec<(Key, egui::Modifiers, bool)> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        repeat,
                        modifiers,
                        ..
                    } => Some((*key, *modifiers, *repeat)),
                    _ => None,
                })
                .collect()
        });
        for (key, modifiers, repeat) in presses {
            if is_modifier(key) {
                continue;
            }
            let chord = Chord::pressed(key, modifiers);
            if self.keys.in_mode() {
                // A key with Ctrl or Alt (or an F key) is no letter of the leader's or the
                // cards': it ends their wait and is its own command (Ctrl+S saves). A new
                // key being picked takes any.
                if self.keys.capture.is_some() || chord.is_plain() {
                    eat(ctx, key);
                    if !repeat {
                        self.keys.held = Some(key);
                        self.mode_key(key, chord);
                    }
                    continue;
                }
                self.keys.leader = None;
                self.keys.hints = None;
            }
            let Some(spec) = self.keys.map.command_of(chord) else {
                continue;
            };
            if repeat && !spec.repeat {
                continue;
            }
            // The palette's own key closes it again; one without Ctrl or Alt is typed into
            // its search instead (the search always has the cursor).
            if spec.cmd == Cmd::Palette && self.keys.palette.is_some() {
                if chord.is_plain() && crate::app::text_focused(ctx) {
                    continue;
                }
                eat(ctx, key);
                self.close_palette(ctx);
                continue;
            }
            if !self.key_allowed(ctx, spec, chord) {
                continue;
            }
            // A text box in focus would act on it too (Ctrl+K cuts to the line's end).
            if matches!(spec.scope, Scope::Always | Scope::Anywhere) {
                eat(ctx, key);
            }
            if !spec.repeat {
                self.keys.held = Some(key);
            }
            if matches!(spec.cmd, Cmd::RunSelected | Cmd::Simple) {
                self.pick_card_typed_in(ctx);
            }
            self.run_command(spec.cmd, true);
        }
    }

    /// The card whose prompt has the cursor becomes the selection, unless it is in it: a
    /// click into a prompt does not pick its card, and another one picked before was run.
    fn pick_card_typed_in(&mut self, ctx: &egui::Context) {
        let Some(focused) = ctx.memory(|m| m.focused()) else {
            return;
        };
        let typed_in = self
            .nodes
            .iter()
            .map(|n| n.id)
            .find(|id| egui::Id::unique(("card-prompt", *id)) == focused);
        if let Some(id) = typed_in.filter(|id| !self.selected.contains(id)) {
            self.selected.clear();
            self.selected.insert(id);
        }
    }

    /// Ctrl+C, X and V come as clipboard events, not keys: while a new key is picked they
    /// are said to be refused like any reserved key, and copy, cut or paste nothing (with
    /// the pointer on the canvas, the selected cards were cut).
    fn capture_clipboard_keys(&mut self, ctx: &egui::Context) {
        let mut pressed: Vec<Key> = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                let key = match e {
                    egui::Event::Copy => Key::C,
                    egui::Event::Cut => Key::X,
                    egui::Event::Paste(_) | egui::Event::PasteImage(_) => Key::V,
                    _ => return true,
                };
                pressed.push(key);
                false
            });
        });
        for key in pressed {
            let chord = Chord {
                key,
                ctrl: true,
                alt: false,
                shift: false,
            };
            self.mode_key(key, chord);
        }
    }

    /// Whether a command's key counts here and now.
    fn key_allowed(&self, ctx: &egui::Context, spec: &Spec, chord: Chord) -> bool {
        let typing = crate::app::text_focused(ctx);
        // A dialog in front owns the keys: Delete, Ctrl+Z or arrows must not change the
        // canvas behind it.
        let canvas = !typing && !self.modal_open() && !self.pointer_over_window(ctx);
        // Single keys only when no widget has the keyboard: with a button focused by Tab,
        // Enter pressed the button and ran the command at once.
        let free = canvas && ctx.memory(|m| m.focused()).is_none();
        if chord.is_plain() {
            // A letter over picked table cells is typed into them (`table_range_keys` ran
            // before this): it also switched the selected card off (12-23, u1).
            let cells = self.table_sel.is_some() || self.note_cell_focus;
            return free && !cells && !egui::Popup::is_any_open(ctx);
        }
        if chord.is_function_key() && spec.cmd.while_typing() {
            return !self.modal_open();
        }
        match spec.scope {
            Scope::Always => true,
            Scope::Anywhere => !self.modal_open(),
            Scope::Help => !typing,
            Scope::Canvas => canvas,
            Scope::Plain => free,
        }
    }

    /// Leaves a mode whose ground is gone: a click, a text box, a dialog, another window.
    fn end_stale_key_modes(&mut self, ctx: &egui::Context) {
        let typing = crate::app::text_focused(ctx);
        let (clicked, focused) = ctx.input(|i| (i.pointer.any_pressed(), i.focused));
        if typing || clicked || !focused || self.modal_open() {
            self.keys.leader = None;
            self.keys.hints = None;
        }
        // Letters no card in sight wears can no longer be pressed: the view moved away
        // (no click ends that) or their cards are gone.
        let unseen = self.keys.hints.as_ref().is_some_and(|h| {
            !h.labels.iter().any(|(id, _)| {
                self.nodes
                    .iter()
                    .any(|n| n.id == *id && self.hint_spot(n).is_some())
            })
        });
        if unseen {
            self.keys.hints = None;
            self.status = t(self.config.lang, "화면에 보이는 노드가 없습니다.").to_string();
        }
        // A click outside the shortcut window leaves the key being picked: the next key
        // pressed on the canvas was taken as the new key without a word.
        let outside = clicked
            && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| {
                !ctx.memory(|m| m.area_rect(egui::Id::unique(Win::Shortcuts.id())))
                    .is_some_and(|r| r.contains(p))
            });
        if typing || !focused || !self.shortcuts_open || outside {
            self.keys.capture = None;
        }
        if !self.shortcuts_open {
            self.keys.capture_note.clear();
        }
    }

    fn mode_key(&mut self, key: Key, chord: Chord) {
        if let Some(cmd) = self.keys.capture {
            if key == Key::Escape {
                self.keys.capture = None;
                self.keys.capture_note.clear();
            } else {
                match self.set_key(cmd, chord) {
                    Ok(()) => {
                        self.keys.capture = None;
                        self.keys.capture_note.clear();
                    }
                    Err(why) => self.keys.capture_note = why,
                }
            }
        } else if self.keys.hints.is_some() {
            self.hint_key(key, chord.shift);
        } else {
            self.leader_key(key);
        }
    }

    // ── The leader key ──

    fn leader_key(&mut self, key: Key) {
        let Some(level) = self.keys.leader else {
            return;
        };
        match key {
            Key::Escape => self.keys.leader = None,
            // One step back.
            Key::Backspace => self.keys.leader = level.map(|_| None),
            Key::Space if level.is_none() => self.keys.open_palette(),
            _ => {
                let Some(c) = key_char(key) else {
                    return;
                };
                // A key that leads nowhere changes nothing: the panel still says which do.
                match level {
                    None => {
                        if let Some(group) = Group::ALL.into_iter().find(|g| g.key() == c) {
                            self.keys.leader = Some(Some(group));
                        }
                    }
                    Some(group) => {
                        let hit = TABLE
                            .iter()
                            .find(|s| s.group == group && s.leader == Some(c));
                        if let Some(spec) = hit {
                            self.keys.leader = None;
                            self.run_command(spec.cmd, false);
                        }
                    }
                }
            }
        }
    }

    fn draw_leader_panel(&self, ctx: &egui::Context) {
        let Some(level) = self.keys.leader else {
            return;
        };
        let lang = self.config.lang;
        let pal = palette(self.config.theme);
        // (key, what it does, the key it has without the leader)
        let rows: Vec<(String, String, String)> = match level {
            None => Group::ALL
                .iter()
                .map(|g| {
                    (
                        g.key().to_string(),
                        g.label(lang).to_string(),
                        String::new(),
                    )
                })
                .chain([(
                    "Space".to_string(),
                    Cmd::Palette.title(lang),
                    chords_shown(
                        &self.keys.map.keys_of(Cmd::Palette)
                            [..1.min(self.keys.map.keys_of(Cmd::Palette).len())],
                    ),
                )])
                .collect(),
            Some(group) => TABLE
                .iter()
                .filter(|s| s.group == group)
                .filter_map(|s| {
                    let keys = self.keys.map.keys_of(s.cmd);
                    Some((
                        s.leader?.to_string(),
                        s.cmd.title(lang),
                        keys.first().map(|c| c.shown()).unwrap_or_default(),
                    ))
                })
                .collect(),
        };
        let Some(c) = self.central_rect else {
            return;
        };
        let room = (c[2] - c[0] - 40.0).max(160.0);
        let columns = ((room / 250.0) as usize).clamp(1, 4);
        let cell = vec2((room / columns as f32).min(290.0), 26.0);
        let lines = rows.len().div_ceil(columns);
        egui::Area::new(egui::Id::unique("leader-panel"))
            .order(egui::Order::Foreground)
            .interactable(false)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(pos2((c[0] + c[2]) / 2.0, c[3] - 14.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(pal.window)
                    .stroke(Stroke::new(1.0, mix(pal.faint, pal.accent, 0.4)))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        let head = match level {
                            None => Cmd::Leader.title(lang),
                            Some(g) => format!("{} {}", g.key(), g.label(lang)),
                        };
                        ui.label(bold(RichText::new(head).size(TEXT_BODY)));
                        ui.add_space(4.0);
                        // Down each column first: the table's order reads top to bottom.
                        let size = vec2(cell.x * columns as f32, cell.y * lines as f32);
                        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                        for (i, (key, what, own)) in rows.iter().enumerate() {
                            let at = rect.min
                                + vec2(cell.x * (i / lines) as f32, cell.y * (i % lines) as f32);
                            let row = Rect::from_min_size(at, cell);
                            let resp =
                                ui.interact(row, ui.scope_id().with(("leader", i)), Sense::hover());
                            resp.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::Role::Label, true, what)
                            });
                            paint_key_row(ui, &pal, row, key, what, own);
                        }
                        ui.add_space(4.0);
                        ui.label(subtle(t(lang, "Backspace: 뒤로 · Esc: 취소")));
                    });
            });
    }

    // ── Letters on the cards ──

    /// Where a card is on screen, whether or not it was laid out last frame.
    fn card_rect(&self, n: &crate::node::PromptNode) -> Rect {
        let [w, h] = n.canvas_size(self.zoom);
        Rect::from_min_size(
            pos2(
                self.canvas[0] + n.pos[0] * self.zoom,
                self.canvas[1] + n.pos[1] * self.zoom,
            ),
            vec2(w * self.zoom, h * self.zoom),
        )
    }

    /// The corner of a card its letters go on, when that is in sight.
    fn hint_spot(&self, n: &crate::node::PromptNode) -> Option<egui::Pos2> {
        let c = self.central_rect?;
        let canvas = Rect::from_min_max(pos2(c[0], c[1]), pos2(c[2], c[3]));
        let seen = self.card_rect(n).intersect(canvas);
        (seen.width() > 8.0 && seen.height() > 8.0).then(|| seen.min + vec2(2.0, 2.0))
    }

    pub(crate) fn start_hints(&mut self) {
        let lang = self.config.lang;
        let mut spots: Vec<(usize, egui::Pos2)> = self
            .nodes
            .iter()
            .filter_map(|n| Some((n.id, self.hint_spot(n)?)))
            .filter(|(_, p)| {
                !self
                    .overlay_rects
                    .iter()
                    .any(|&r| crate::zoom::point_in_rect([p.x, p.y], r))
            })
            .collect();
        if spots.is_empty() {
            self.status = t(lang, "화면에 보이는 노드가 없습니다.").to_string();
            return;
        }
        // As read: rows from the top, each from the left.
        spots.sort_by(|a, b| {
            let row = |p: egui::Pos2| (p.y / 40.0).round();
            row(a.1)
                .total_cmp(&row(b.1))
                .then(a.1.x.total_cmp(&b.1.x))
                .then(a.0.cmp(&b.0))
        });
        let labels = hint_labels(spots.len());
        self.keys.hints = Some(Hints {
            typed: String::new(),
            labels: spots.into_iter().map(|(id, _)| id).zip(labels).collect(),
        });
        self.status = t(
            lang,
            "카드에 적힌 글자를 누르세요 (Shift: 선택에 더하기 · Esc: 취소)",
        )
        .to_string();
    }

    fn hint_key(&mut self, key: Key, add: bool) {
        let Some(hints) = self.keys.hints.as_mut() else {
            return;
        };
        match key {
            Key::Escape => self.keys.hints = None,
            Key::Backspace => {
                if hints.typed.pop().is_none() {
                    self.keys.hints = None;
                }
            }
            _ => {
                let Some(c) = key_char(key) else {
                    return;
                };
                let typed = format!("{}{c}", hints.typed);
                if let Some((id, _)) = hints.labels.iter().find(|(_, l)| *l == typed) {
                    let id = *id;
                    self.keys.hints = None;
                    if add {
                        // The view stays: the next card to add is on it.
                        if !self.selected.insert(id) {
                            self.selected.remove(&id);
                        }
                        self.status = t(self.config.lang, "선택 {n}")
                            .replace("{n}", &self.selected.len().to_string());
                    } else {
                        self.go_to(id);
                    }
                } else if hints.labels.iter().any(|(_, l)| l.starts_with(&typed)) {
                    hints.typed = typed;
                }
            }
        }
    }

    fn draw_hints(&self, ctx: &egui::Context) {
        let (Some(hints), Some(c)) = (&self.keys.hints, self.central_rect) else {
            return;
        };
        let pal = palette(self.config.theme);
        let painter = ctx
            .layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                egui::Id::unique("card-letters"),
            ))
            .with_clip_rect(Rect::from_min_max(pos2(c[0], c[1]), pos2(c[2], c[3])));
        let by_id: std::collections::HashMap<usize, &crate::node::PromptNode> =
            self.nodes.iter().map(|n| (n.id, n)).collect();
        for (id, label) in &hints.labels {
            let Some(left) = label.strip_prefix(hints.typed.as_str()) else {
                continue;
            };
            let Some(at) = by_id.get(id).and_then(|n| self.hint_spot(n)) else {
                continue;
            };
            let ink = on_fill(pal.accent);
            let g = painter.layout_no_wrap(left.to_string(), FontId::monospace(TEXT_SECTION), ink);
            let plate = Rect::from_min_size(at, g.size() + vec2(12.0, 4.0));
            painter.rect(
                plate,
                CornerRadius::same(6),
                pal.accent,
                Stroke::new(1.5, ink),
                egui::StrokeKind::Inside,
            );
            painter.galley(plate.min + vec2(6.0, 2.0), g, ink);
        }
    }

    /// What the keys draw over the canvas, and the cursor on its way to a prompt. After the
    /// cards: a text box given the focus before it would take the Enter that asked for it.
    pub(crate) fn render_key_modes(&mut self, ctx: &egui::Context) {
        self.draw_leader_panel(ctx);
        self.draw_hints(ctx);
        if let Some((id, frames)) = self.keys.prompt_focus {
            let field = egui::Id::unique(("card-prompt", id));
            let settled = self.refocus.is_none();
            if settled && ctx.read_response(field).is_some() {
                ctx.memory_mut(|m| m.request_focus(field));
                self.keys.prompt_focus = None;
            } else {
                self.keys.prompt_focus = frames.checked_sub(1).map(|left| (id, left));
                ctx.request_repaint();
            }
        }
    }

    // ── The command palette ──

    fn close_palette(&mut self, ctx: &egui::Context) {
        self.keys.palette = None;
        // Its text box is gone, but egui would hold the focus for one frame more.
        ctx.memory_mut(|m| m.surrender_focus(palette_field()));
        // Nor does its place cover the canvas any more: a command it runs ("letters on the
        // cards") must not leave out the cards under it.
        if let Some(r) = ctx.memory(|m| m.area_rect(egui::Id::unique(Win::Palette.id()))) {
            let same = |o: &[f32; 4]| {
                [r.min.x, r.min.y, r.max.x, r.max.y]
                    .iter()
                    .zip(o)
                    .all(|(a, b)| (a - b).abs() < 1.0)
            };
            self.overlay_rects.retain(|o| !same(o));
            self.overlay_staging.retain(|o| !same(o));
        }
    }

    fn palette_hits(&self, query: &str) -> Vec<Hit> {
        let lang = self.config.lang;
        let query = query.trim();
        let (query, commands, nodes) = match query.chars().next() {
            Some('@') => (&query[1..], false, true),
            Some('>') => (&query[1..], true, false),
            _ => (query, true, !query.is_empty()),
        };
        let listed = |cmd: Cmd| cmd != Cmd::Palette;
        let mut scored: Vec<(i32, Hit)> = Vec::new();
        if commands {
            if query.trim().is_empty() {
                let recent = self.keys.recent.iter().copied();
                let rest = TABLE
                    .iter()
                    .map(|s| s.cmd)
                    .filter(|c| !self.keys.recent.contains(c));
                return recent
                    .chain(rest)
                    .filter(|c| listed(*c))
                    .map(Hit::Command)
                    .collect();
            }
            for s in TABLE.iter().filter(|s| listed(s.cmd)) {
                if let Some(score) = crate::commands::command_score(query, s.cmd, lang) {
                    scored.push((score, Hit::Command(s.cmd)));
                }
            }
        }
        if nodes {
            for n in &self.nodes {
                if let Some(score) = crate::commands::match_score(query, &n.title) {
                    scored.push((score, Hit::Node(n.id)));
                }
            }
        }
        // Stable: equals stay in the table's and the canvas's order.
        scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        scored
            .into_iter()
            .take(PALETTE_ROWS)
            .map(|(_, hit)| hit)
            .collect()
    }

    pub(crate) fn render_palette(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.keys.palette.take() else {
            return;
        };
        let lang = self.config.lang;
        let pal = palette(self.config.theme);
        // Another text box was clicked: the person went there. Taking the cursor back each
        // frame left nothing else to type in, and Enter there would run the picked command.
        let elsewhere = ctx.memory(|m| m.focused()).is_some_and(|id| {
            id != palette_field() && egui::TextEdit::load_state(ctx, id).is_some()
        });
        if p.had_cursor && elsewhere {
            self.close_palette(ctx);
            return;
        }
        self.stage_modal_rect(ctx, "modal-palette");
        // Shift+Esc stops a run here too, the palette staying: its search keeps the cursor
        // (egui lets go of it only on a plain Esc), so the canvas's Esc never sees it.
        let running = !self.pending.is_empty() || self.batch.is_active();
        if running && ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, Key::Escape)) {
            self.esc_armed = None;
            self.cancel_all();
        }
        // Before the text box: there the arrows move the cursor and Enter leaves the field.
        let none = egui::Modifiers::NONE;
        let (down, up, page_down, page_up, enter, esc) = ctx.input_mut(|i| {
            (
                i.count_and_consume_key(none, Key::ArrowDown),
                i.count_and_consume_key(none, Key::ArrowUp),
                i.count_and_consume_key(none, Key::PageDown),
                i.count_and_consume_key(none, Key::PageUp),
                i.consume_key(none, Key::Enter),
                i.consume_key(none, Key::Escape),
            )
        });
        if esc {
            self.close_palette(ctx);
            return;
        }
        // The query as typed up to the last frame; what this frame types is found below.
        if p.found_for.as_ref() != Some(&p.query) {
            p.hits = self.palette_hits(&p.query);
            p.found_for = Some(p.query.clone());
        }
        let last = p.hits.len().saturating_sub(1);
        let steps = down + page_down * 8;
        let back = up + page_up * 8;
        if steps > 0 || back > 0 {
            // One step past an end goes round; a page stops there.
            p.at = match (p.at + steps).checked_sub(back) {
                None if up == 1 && p.at == 0 => last,
                None => 0,
                Some(at) if at > last && down == 1 && p.at == last => 0,
                Some(at) => at.min(last),
            };
            p.follow = true;
        }
        if enter {
            // Held, its repeats would type into a prompt the command opens.
            self.keys.held = Some(Key::Enter);
        }
        let mut picked = enter.then(|| p.hits.get(p.at).copied()).flatten();
        let mut open = true;
        let screen = ctx.content_rect();
        let list_h = (screen.height() * 0.5).clamp(90.0, 360.0);
        Shell::new(
            "modal-palette",
            Icon::Keyboard,
            &Cmd::Palette.title(lang),
            lang,
            self.config.theme,
        )
        .size(560.0, 420.0)
        .fixed()
        .confirm()
        .show(ctx, &mut open, |ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut p.query)
                    .id(palette_field())
                    .desired_width(f32::INFINITY)
                    .hint_text(t(lang, "명령이나 노드 이름을 입력하세요")),
            );
            // Nothing else here takes typing, so it keeps the cursor after a click too.
            if field.has_focus() {
                p.had_cursor = true;
            } else {
                field.request_focus();
            }
            if field.changed() {
                p.hits = self.palette_hits(&p.query);
                p.found_for = Some(p.query.clone());
                p.at = 0;
                p.follow = true;
            }
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt("palette-list")
                .max_height(list_h)
                .min_scrolled_height(list_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if p.hits.is_empty() {
                        ui.label(subtle(t(lang, "맞는 명령이나 노드가 없습니다.")));
                    }
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (i, hit) in p.hits.iter().enumerate() {
                        let resp = self.palette_row(ui, &pal, *hit, i == p.at);
                        if i == p.at && std::mem::take(&mut p.follow) {
                            resp.scroll_to_me(None);
                        }
                        if resp.clicked() {
                            p.at = i;
                            picked = Some(*hit);
                        }
                    }
                });
            ui.add_space(4.0);
            // What stops the picked command, or how the keys work here.
            let why = match p.hits.get(p.at) {
                Some(Hit::Command(cmd)) => self.why_not(*cmd),
                _ => None,
            };
            let line = why.unwrap_or_else(|| {
                t(
                    lang,
                    "↑↓ 고르기 · Enter 실행 · Esc 닫기 · @ 노드만 · > 명령만",
                )
            });
            ui.label(subtle(line));
        });
        match picked {
            // Not now: the line below the list says why.
            Some(Hit::Command(cmd)) if self.why_not(cmd).is_some() => {
                self.keys.palette = open.then_some(p);
            }
            Some(hit) => {
                self.close_palette(ctx);
                match hit {
                    Hit::Command(cmd) => {
                        self.keys.recent.retain(|c| *c != cmd);
                        self.keys.recent.insert(0, cmd);
                        self.keys.recent.truncate(RECENT);
                        self.run_command(cmd, false);
                    }
                    Hit::Node(id) => self.go_to(id),
                }
            }
            None if open => self.keys.palette = Some(p),
            None => self.close_palette(ctx),
        }
    }

    fn palette_row(
        &self,
        ui: &mut egui::Ui,
        pal: &Palette,
        hit: Hit,
        picked: bool,
    ) -> egui::Response {
        let lang = self.config.lang;
        let (title, keys, ready) = match hit {
            Hit::Command(cmd) => {
                let keys = self.keys.map.keys_of(cmd);
                let shown = match (keys.first(), cmd.sequence()) {
                    (Some(c), _) => c.shown(),
                    (None, Some([a, b])) => format!("{} {a} {b}", self.leader_name()),
                    (None, None) => String::new(),
                };
                (cmd.title(lang), shown, self.why_not(cmd).is_none())
            }
            Hit::Node(id) => {
                let title = self
                    .nodes
                    .iter()
                    .find(|n| n.id == id)
                    .map(|n| n.title.replace(['\r', '\n'], " "))
                    .unwrap_or_default();
                (title, format!("{} #{id}", t(lang, "노드")), true)
            }
        };
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(vec2(w, PALETTE_ROW_H), Sense::click());
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::ListItem, ready, picked, &title)
        });
        if ui.is_rect_visible(rect) {
            let under = pal.window;
            let fill = if picked {
                mix(under, pal.accent, 0.22)
            } else if resp.hovered() {
                mix(under, pal.accent, 0.08)
            } else {
                under
            };
            let painter = ui.painter();
            painter.rect_filled(rect, CornerRadius::same(7), fill);
            let soft = legible_on(subtle_ink(), fill);
            let ink = if ready {
                legible_on(ui.visuals().text_color(), fill)
            } else {
                soft
            };
            let keys_g = painter.layout_no_wrap(keys, FontId::proportional(TEXT_SMALL), soft);
            let keys_w = keys_g.size().x;
            let y = rect.center().y;
            painter.galley(
                pos2(rect.right() - 10.0 - keys_w, y - keys_g.size().y / 2.0),
                keys_g,
                soft,
            );
            let (text, size) = fit_text(painter, &title, w - keys_w - 34.0, TEXT_BODY - 0.5);
            painter.text(
                pos2(rect.left() + 10.0, y),
                Align2::LEFT_CENTER,
                text,
                FontId::proportional(size),
                ink,
            );
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    /// The leader key as shown before a sequence.
    fn leader_name(&self) -> String {
        self.keys
            .map
            .keys_of(Cmd::Leader)
            .first()
            .map_or("–".to_string(), |c| c.shown())
    }

    /// The keys that reach a command now, for a sentence that names them: its first key, or
    /// its leader sequence when it has none.
    pub(crate) fn key_name_of(&self, cmd: Cmd) -> Option<String> {
        if let Some(c) = self.keys.map.keys_of(cmd).first() {
            return Some(c.shown());
        }
        let leader = self.keys.map.keys_of(Cmd::Leader).first()?;
        let [a, b] = cmd.sequence()?;
        Some(format!("{} {a} {b}", leader.shown()))
    }

    // ── Changing keys ──

    /// Gives a command a new key in place of those it had.
    pub(crate) fn set_key(&mut self, cmd: Cmd, chord: Chord) -> Result<(), String> {
        let lang = self.config.lang;
        if chord.reserved() {
            return Err(
                t(lang, "{keys}: 이 키는 지정할 수 없습니다.").replace("{keys}", &chord.shown())
            );
        }
        if let Some(other) = self.keys.map.command_of(chord)
            && other.cmd != cmd
        {
            return Err(t(lang, "{keys}: 이미 '{name}'에 쓰는 키입니다.")
                .replace("{keys}", &chord.shown())
                .replace("{name}", &other.cmd.title(lang)));
        }
        self.store_keys(cmd, Some(&[chord]));
        Ok(())
    }

    /// Writes a command's keys to the settings; `None` goes back to the table's.
    fn store_keys(&mut self, cmd: Cmd, keys: Option<&[Chord]>) {
        let spec = cmd.spec();
        match keys {
            Some(keys) if keys != spec.keys => {
                let names: Vec<String> = keys.iter().map(|c| c.name()).collect();
                self.config.keymap.insert(spec.id.clone(), names.join(" "));
            }
            _ => {
                self.config.keymap.remove(&spec.id);
            }
        }
        self.keys.map.follow(&self.config.keymap);
        self.mark_dirty();
    }

    /// Puts a command's own keys back, unless another command was given one meanwhile.
    pub(crate) fn reset_key(&mut self, cmd: Cmd) -> Result<(), String> {
        let lang = self.config.lang;
        for chord in &cmd.spec().keys {
            if let Some(other) = self.keys.map.command_of(*chord)
                && other.cmd != cmd
            {
                return Err(t(lang, "{keys}: 이미 '{name}'에 쓰는 키입니다.")
                    .replace("{keys}", &chord.shown())
                    .replace("{name}", &other.cmd.title(lang)));
            }
        }
        self.store_keys(cmd, None);
        Ok(())
    }

    /// Every command with its keys (F1), each changed by pressing a new one, and what the
    /// mouse does.
    pub(crate) fn render_shortcuts(&mut self, ctx: &egui::Context) {
        if !self.shortcuts_open {
            return;
        }
        enum Act {
            Capture(Cmd),
            Stop,
            Clear(Cmd),
            Reset(Cmd),
            ResetAll,
        }
        let lang = self.config.lang;
        let mut open = true;
        let mut act = None;
        let mut filter = std::mem::take(&mut self.keys.filter);
        self.stage_modal_rect(ctx, "shortcuts-window");
        Shell::new(
            "shortcuts-window",
            Icon::Keyboard,
            t(lang, "단축키"),
            lang,
            self.config.theme,
        )
        .subtitle(t(lang, "키보드로 하는 모든 동작"))
        .size(580.0, 600.0)
        .min_size(380.0, 260.0)
        .show(ctx, &mut open, |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut filter)
                        .desired_width((ui.available_width() - 150.0).max(80.0))
                        .hint_text(t(lang, "검색")),
                );
                if ui
                    .add_enabled(
                        !self.config.keymap.is_empty(),
                        egui::Button::new(t(lang, "기본값으로")),
                    )
                    .clicked()
                {
                    act = Some(Act::ResetAll);
                }
            });
            if self.keys.capture_note.is_empty() {
                ui.add(
                    egui::Label::new(subtle(t(
                        lang,
                        "키 단추를 누르고 새 키를 누르면 바뀝니다 (Esc: 취소)",
                    )))
                    .wrap(),
                );
            } else {
                ui.add(
                    egui::Label::new(RichText::new(&self.keys.capture_note).color(warn_ink(ui)))
                        .wrap(),
                );
            }
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt("shortcut-list")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let wanted = |cmd: Cmd, keys: &str| {
                        crate::commands::command_score(&filter, cmd, lang).is_some()
                            || keys.to_lowercase().contains(&filter.trim().to_lowercase())
                    };
                    for group in Group::ALL {
                        let rows: Vec<(&Spec, String)> = TABLE
                            .iter()
                            .filter(|s| s.group == group)
                            .map(|s| (s, chords_shown(self.keys.map.keys_of(s.cmd))))
                            .filter(|(s, keys)| wanted(s.cmd, keys))
                            .collect();
                        if rows.is_empty() {
                            continue;
                        }
                        ui.label(section_title(group.label(lang)));
                        for (spec, keys) in rows {
                            let cmd = spec.cmd;
                            let capturing = self.keys.capture == Some(cmd);
                            ui.horizontal(|ui| {
                                let title = cmd.title(lang);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let face = if capturing {
                                            t(lang, "키를 누르세요…").to_string()
                                        } else if keys.is_empty() {
                                            "–".to_string()
                                        } else {
                                            keys
                                        };
                                        let button = ui.add(
                                            egui::Button::new(RichText::new(face).monospace())
                                                .selected(capturing)
                                                .min_size(vec2(84.0, 0.0)),
                                        );
                                        // Named after its command: ninety buttons all
                                        // called by their key say nothing read aloud.
                                        let spoken = format!("{title}: {}", t(lang, "단축키"));
                                        button.widget_info(|| {
                                            egui::WidgetInfo::labeled(
                                                egui::Role::Button,
                                                true,
                                                &spoken,
                                            )
                                        });
                                        if button.clicked() {
                                            act = Some(if capturing {
                                                Act::Stop
                                            } else {
                                                Act::Capture(cmd)
                                            });
                                        }
                                        if capturing
                                            && ui.small_button(t(lang, "단축키 없애기")).clicked()
                                        {
                                            act = Some(Act::Clear(cmd));
                                        }
                                        if self.keys.map.is_own(cmd)
                                            && ui.small_button(t(lang, "기본값")).clicked()
                                        {
                                            act = Some(Act::Reset(cmd));
                                        }
                                        if let Some([a, b]) = cmd.sequence() {
                                            ui.label(subtle(format!(
                                                "{} {a} {b}",
                                                self.leader_name()
                                            )));
                                        }
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.add(egui::Label::new(&title).truncate())
                                                    .on_hover_text(&title);
                                            },
                                        );
                                    },
                                );
                            });
                        }
                        ui.add_space(6.0);
                    }
                    if filter.trim().is_empty() {
                        let leader = self
                            .keys
                            .map
                            .keys_of(Cmd::Leader)
                            .first()
                            .map(|c| c.shown());
                        fixed_keys(ui, lang, leader);
                    }
                });
        });
        self.keys.filter = filter;
        if act.is_some() {
            self.keys.capture_note.clear();
        }
        let done = match act {
            None => Ok(()),
            Some(Act::Capture(cmd)) => {
                self.keys.capture = Some(cmd);
                Ok(())
            }
            Some(Act::Stop) => {
                self.keys.capture = None;
                Ok(())
            }
            Some(Act::Clear(cmd)) => {
                self.store_keys(cmd, Some(&[]));
                self.keys.capture = None;
                Ok(())
            }
            Some(Act::Reset(cmd)) => {
                self.keys.capture = None;
                self.reset_key(cmd)
            }
            Some(Act::ResetAll) => {
                self.config.keymap.clear();
                self.keys.capture = None;
                self.keys.map.follow(&self.config.keymap);
                self.mark_dirty();
                Ok(())
            }
        };
        if let Err(why) = done {
            self.keys.capture_note = why;
        }
        if !open {
            self.shortcuts_open = false;
        }
    }
}

/// One key of the leader panel: a key cap, what it does, and its own key at the right.
fn paint_key_row(ui: &egui::Ui, pal: &Palette, row: Rect, key: &str, what: &str, own: &str) {
    let painter = ui.painter();
    let ink = legible_on(ui.visuals().text_color(), pal.window);
    let soft = legible_on(subtle_ink(), pal.window);
    let on_cap = on_fill(pal.accent);
    let cap_g = painter.layout_no_wrap(key.to_string(), FontId::monospace(TEXT_BODY - 1.0), on_cap);
    let cap_w = cap_g.size().x.max(14.0) + 10.0;
    let cap = Rect::from_center_size(
        pos2(row.left() + cap_w / 2.0, row.center().y),
        vec2(cap_w, 21.0),
    );
    painter.rect_filled(cap, CornerRadius::same(5), pal.accent);
    painter.galley(cap.center() - cap_g.size() / 2.0, cap_g, on_cap);
    let own_g = painter.layout_no_wrap(own.to_string(), FontId::proportional(TEXT_SMALL), soft);
    let own_x = row.right() - own_g.size().x - 12.0;
    let own_y = row.center().y - own_g.size().y / 2.0;
    painter.galley(pos2(own_x, own_y), own_g, soft);
    let left = cap.right() + 8.0;
    let (text, size) = fit_text(painter, what, own_x - 8.0 - left, TEXT_BODY - 1.0);
    painter.text(
        pos2(left, row.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(size),
        ink,
    );
}

fn palette_field() -> egui::Id {
    egui::Id::unique("palette-query")
}

/// The mouse and the keys no command has. `leader`: the leader key now, which Space follows
/// for the palette.
fn fixed_keys(ui: &mut egui::Ui, lang: crate::i18n::Lang, leader: Option<String>) {
    let clip = format!(
        "{} · {} · {}",
        t(lang, "복사"),
        t(lang, "잘라내기"),
        t(lang, "붙여넣기")
    );
    let palette = leader.map(|l| format!("{l} Space"));
    let title = Cmd::Palette.title(lang);
    let mut rows: Vec<(&str, &str)> = vec![
        ("Ctrl+C · Ctrl+X · Ctrl+V", &clip),
        (t(lang, "Esc ×2 · Shift+Esc"), t(lang, "실행 모두 취소")),
        (t(lang, "방향키 (Shift: 크게)"), t(lang, "캔버스 이동")),
        (t(lang, "Ctrl+휠"), t(lang, "포인터 자리에서 확대·축소")),
        (t(lang, "빈 곳·가운데 버튼 드래그"), t(lang, "캔버스 이동")),
        (t(lang, "Shift+드래그"), t(lang, "박스 선택")),
        (t(lang, "출력 동그라미 드래그"), t(lang, "연결 만들기")),
        (t(lang, "선 가운데 클릭"), t(lang, "연결선 끊기")),
        (t(lang, "선 우클릭"), t(lang, "연결 메뉴")),
        (t(lang, "우클릭 · Esc"), t(lang, "연결 모드 취소")),
    ];
    if let Some(keys) = &palette {
        rows.push((keys, &title));
    }
    ui.label(section_title(t(lang, "마우스와 고정 키")));
    egui::Grid::new("fixed-keys")
        .num_columns(2)
        .spacing([16.0, 4.0])
        .show(ui, |ui| {
            for (keys, what) in rows {
                ui.label(RichText::new(keys).monospace());
                ui.label(what);
                ui.end_row();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Taking a key takes the text it typed and nothing else: what an IME composed, other
    /// keys and their text stay. Taking only repeats leaves the first press (K1, K11).
    #[test]
    fn a_key_taken_takes_its_text_and_nothing_else() {
        let ctx = egui::Context::default();
        let key = |key: Key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::ALT,
        };
        let text = |s: &str| egui::Event::Text(s.to_string());
        let events = vec![
            key(Key::Num1),
            text("1"),
            egui::Event::Ime(egui::ImeEvent::Commit("한".to_string())),
            key(Key::B),
            text("b"),
            text("x"),
        ];
        let mut left = Vec::new();
        let raw = egui::RawInput {
            events,
            ..Default::default()
        };
        crate::theme::test_pass(&ctx, raw, |ctx| {
            eat(ctx, Key::Num1);
            left = ctx.input(|i| i.events.clone());
        });
        let shown: Vec<String> = left.iter().map(|e| format!("{e:?}")).collect();
        assert_eq!(left.len(), 4, "{shown:?}");
        assert!(matches!(left[0], egui::Event::Ime(_)), "{shown:?}");
        assert!(
            matches!(left[1], egui::Event::Key { key: Key::B, .. }),
            "{shown:?}"
        );
        assert_eq!(left[2], text("b"));
        assert_eq!(left[3], text("x"));
        // Held: the second press is a repeat, and only it goes.
        let raw = egui::RawInput {
            events: vec![
                key(Key::Enter),
                key(Key::P),
                text("p"),
                key(Key::P),
                text("p"),
            ],
            ..Default::default()
        };
        crate::theme::test_pass(&ctx, raw, |ctx| {
            take_presses(ctx, Key::P, true);
            left = ctx.input(|i| i.events.clone());
        });
        assert_eq!(left.len(), 3, "{left:?}");
        assert!(matches!(
            left[1],
            egui::Event::Key {
                key: Key::P,
                repeat: false,
                ..
            }
        ));
        assert_eq!(left[2], text("p"));
    }
}
