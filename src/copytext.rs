//! Right-click on text, anywhere in the app: plain text (labels, outputs, titles) is
//! copied; a text field gets its cut / copy / paste menu; controls (buttons, checkboxes,
//! sliders, ...) are left alone, so a click on one never overwrites the clipboard.
//! Widgets with a right-click menu of their own (node cards, the canvas, links, groups,
//! notes) open that menu instead.
//!
//! egui keeps no readable record of what a widget says, except in the AccessKit tree it
//! builds for screen readers, and that tree exists only while AccessKit is on. So a right
//! click turns it on for the next frame (unless a screen reader already has it on), reads
//! the topmost widget under the pointer, and turns it back off.

use eframe::egui;
use egui::accesskit::Role;

/// A right click waiting for a frame in which the AccessKit tree is built.
#[derive(Clone, Copy, Debug)]
pub struct CopyProbe {
    pos: egui::Pos2,
    /// AccessKit was off and this probe switched it on, so it switches it off again.
    enabled_by_us: bool,
    frames_left: u8,
}

/// What a right click landed on.
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    /// Plain text, for the caller to copy (all of it, or the part selected).
    Text(String),
    /// An editable text field: its menu opens there.
    Field {
        id: egui::Id,
        at: egui::Pos2,
        /// The field's whole text (empty for a password field).
        text: String,
        secret: bool,
    },
}

/// Call once per frame after all UI is built. `right_click` is where an unclaimed right
/// click landed this frame. Returns what it landed on, once known.
pub fn handle(
    ctx: &egui::Context,
    probe: &mut Option<CopyProbe>,
    right_click: Option<egui::Pos2>,
) -> Option<Hit> {
    if let Some(pos) = right_click {
        let on = accesskit_on(ctx);
        // A second click while a probe still waits: AccessKit is on because of that probe,
        // so it is still ours to switch off.
        let ours = !on || probe.is_some_and(|p| p.enabled_by_us);
        *probe = Some(CopyProbe {
            pos,
            enabled_by_us: ours,
            frames_left: 3,
        });
        if !on {
            // The tree for this frame is already gone; read it next frame.
            ctx.enable_accesskit();
            ctx.request_repaint();
            return None;
        }
    }
    let mut p = (*probe)?;
    if !accesskit_on(ctx) {
        p.frames_left = p.frames_left.saturating_sub(1);
        if p.frames_left == 0 {
            finish(ctx, probe);
        } else {
            *probe = Some(p);
            ctx.request_repaint();
        }
        return None;
    }
    // A widget with a menu of its own (node card, canvas, link, group, note) opened it on
    // this click: that menu is the answer.
    let hit = if egui::Popup::is_any_open(ctx) {
        None
    } else {
        hit_at(ctx, p.pos)
    };
    finish(ctx, probe);
    hit
}

fn finish(ctx: &egui::Context, probe: &mut Option<CopyProbe>) {
    if probe.take().is_some_and(|p| p.enabled_by_us) {
        ctx.disable_accesskit();
    }
}

/// Whether this frame builds an AccessKit tree (the probe node is otherwise unused).
fn accesskit_on(ctx: &egui::Context) -> bool {
    ctx.accesskit_node_builder(egui::Id::unique("copytext-probe"), |_| ())
        .is_some()
}

/// Controls: their caption is not text to copy.
fn is_control(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::CheckBox
            | Role::RadioButton
            | Role::ComboBox
            | Role::Slider
            | Role::SpinButton
            | Role::ColorWell
            | Role::MenuItem
            | Role::Tab
    )
}

/// Text of the topmost text-bearing widget at `pos` (labels, outputs, titles; not
/// controls, not text fields).
#[cfg(test)]
pub(crate) fn text_at(ctx: &egui::Context, pos: egui::Pos2) -> Option<String> {
    match hit_at(ctx, pos) {
        Some(Hit::Text(text)) => Some(text),
        _ => None,
    }
}

/// What the topmost widget at `pos` is: text to copy, a text field, or nothing (a
/// control, a window frame, empty space).
///
/// Only the topmost layer with any widget at `pos` is searched, so text covered by a card
/// or a window is not picked. (`Context::layer_id_at` can't be used: it skips Areas that
/// are not egui-interactable, and the canvas cards are such Areas.)
pub(crate) fn hit_at(ctx: &egui::Context, pos: egui::Pos2) -> Option<Hit> {
    enum Step {
        Hit(Hit),
        Stop,
        Skip,
    }
    let mut layers: Vec<egui::LayerId> = ctx.memory(|m| m.layer_ids().collect());
    layers.reverse();
    // A card panned under a panel stops taking input there; its unclipped container widgets
    // would still make it the topmost layer and hide the panel's text.
    layers.retain(|l| egui::AreaState::load(ctx, l.id).is_none_or(|a| a.interactable));
    layers.push(egui::LayerId::background());
    let under: Vec<egui::Id> = ctx.viewport(|v| {
        layers
            .iter()
            .map(|&layer| {
                v.this_pass
                    .widgets
                    .get_layer(layer)
                    // The clipped rect: a menu button running on under the canvas is not here.
                    .filter(|w| w.interact_rect.contains(pos))
                    .map(|w| w.id)
                    .collect::<Vec<_>>()
            })
            .find(|ids| !ids.is_empty())
            .unwrap_or_default()
    });
    for id in under.into_iter().rev() {
        let step = ctx.accesskit_node_builder(id, |node| {
            let role = node.role();
            if role == Role::Window {
                return Step::Skip;
            }
            if matches!(
                role,
                Role::TextInput
                    | Role::MultilineTextInput
                    | Role::PasswordInput
                    | Role::SearchInput
            ) {
                let secret = role == Role::PasswordInput;
                return Step::Hit(Hit::Field {
                    id,
                    at: pos,
                    text: if secret {
                        String::new()
                    } else {
                        node.value().unwrap_or_default().to_string()
                    },
                    secret,
                });
            }
            if is_control(role) {
                return Step::Stop;
            }
            match node
                .value()
                .or_else(|| node.label())
                .map(str::trim)
                .filter(|t| !t.is_empty())
            {
                Some(text) => Step::Hit(Hit::Text(text.to_string())),
                None => Step::Skip,
            }
        });
        match step {
            Some(Step::Hit(hit)) => return Some(hit),
            Some(Step::Stop) => return None,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn right_click(pos: egui::Pos2) -> Vec<egui::Event> {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        vec![egui::Event::PointerMoved(pos), button(true), button(false)]
    }

    /// One frame of a window holding a label, a button, a password field and a text field.
    /// Returns the hit and whether AccessKit was still on in this frame's output.
    fn frame(
        ctx: &egui::Context,
        probe: &mut Option<CopyProbe>,
        events: Vec<egui::Event>,
        rects: &mut Vec<egui::Rect>,
    ) -> (Option<Hit>, bool) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events,
            ..Default::default()
        };
        let mut hit = None;
        let out = crate::theme::test_pass(ctx, input, |ctx| {
            crate::theme::central(ctx, |ui| {
                rects.clear();
                rects.push(ui.label("복사할 설명 글").rect);
                rects.push(ui.button("▶ 실행").rect);
                let mut secret = "sk-secret".to_string();
                rects.push(
                    ui.add(egui::TextEdit::singleline(&mut secret).password(true))
                        .rect,
                );
                let mut text = "편집할 글".to_string();
                rects.push(ui.add(egui::TextEdit::singleline(&mut text)).rect);
            });
            let click = ctx
                .input(|i| i.pointer.secondary_clicked())
                .then(|| ctx.input(|i| i.pointer.interact_pos()))
                .flatten();
            hit = handle(ctx, probe, click);
        });
        (hit, out.platform_output.accesskit_update.is_some())
    }

    fn hit_on(ctx: &egui::Context, which: usize) -> Option<Hit> {
        let mut probe = None;
        let mut rects = Vec::new();
        frame(ctx, &mut probe, vec![], &mut rects);
        let pos = rects[which].center();
        let (first, _) = frame(ctx, &mut probe, right_click(pos), &mut rects);
        if first.is_some() {
            return first;
        }
        frame(ctx, &mut probe, vec![], &mut rects).0
    }

    fn copy_at(ctx: &egui::Context, which: usize) -> Option<String> {
        match hit_on(ctx, which) {
            Some(Hit::Text(text)) => Some(text),
            _ => None,
        }
    }

    /// Text is copied; a button's caption is not (it would overwrite the clipboard).
    #[test]
    fn right_click_copies_text_but_not_buttons() {
        assert_eq!(
            copy_at(&egui::Context::default(), 0).as_deref(),
            Some("복사할 설명 글")
        );
        assert_eq!(hit_on(&egui::Context::default(), 1), None);
    }

    /// A text field opens its menu (with its text); a password field opens it without.
    #[test]
    fn text_fields_open_their_menu() {
        match hit_on(&egui::Context::default(), 3) {
            Some(Hit::Field { text, secret, .. }) => {
                assert_eq!(text, "편집할 글");
                assert!(!secret);
            }
            other => panic!("expected a field, got {other:?}"),
        }
        match hit_on(&egui::Context::default(), 2) {
            Some(Hit::Field { text, secret, .. }) => {
                assert!(text.is_empty() && secret, "a password is never read out");
            }
            other => panic!("expected a field, got {other:?}"),
        }
    }

    /// Text under a window is covered: a right click on the window's empty space copies
    /// nothing, not the label beneath it.
    #[test]
    fn covered_text_is_not_copied() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        // On the label row (the label starts at the panel margin, 8 px).
        let pos = egui::pos2(60.0, 14.0);
        let mut got = Some(String::new());
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            };
            let _ = crate::theme::test_pass(&ctx, input, |ctx| {
                crate::theme::central_panel(ctx, |ui| {
                    ui.label("아래에 깔린 긴 설명 글 아래에 깔린 긴 설명 글");
                });
                egui::Window::new("창")
                    .fixed_pos(egui::pos2(20.0, 0.0))
                    .fixed_size(egui::vec2(300.0, 200.0))
                    .title_bar(false)
                    .show(ctx, |ui| {
                        ui.add_space(150.0);
                        ui.label("창 안의 글");
                    });
                got = text_at(ctx, pos);
            });
        }
        assert_eq!(got, None);
    }

    /// Text clipped out of view (a menu row running on under the canvas) is not there to
    /// copy; the visible part still is.
    #[test]
    fn clipped_text_is_not_copied() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut got = (None, None);
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            };
            let _ = crate::theme::test_pass(&ctx, input, |ctx| {
                crate::theme::central_panel(ctx, |ui| {
                    ui.set_clip_rect(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(60.0, 600.0),
                    ));
                    ui.label("잘려서 보이지 않는 아주 긴 메뉴 설명 글");
                });
                got = (
                    text_at(ctx, egui::pos2(30.0, 14.0)),
                    text_at(ctx, egui::pos2(150.0, 14.0)),
                );
            });
        }
        assert_eq!(
            got.0.as_deref(),
            Some("잘려서 보이지 않는 아주 긴 메뉴 설명 글")
        );
        assert_eq!(got.1, None, "copied text that is clipped away");
    }

    /// QA U7: a second right click while the first one's probe still waits does not leave
    /// AccessKit on for good.
    #[test]
    fn quick_second_click_still_switches_accesskit_off() {
        let ctx = egui::Context::default();
        let mut probe = None;
        let mut rects = Vec::new();
        frame(&ctx, &mut probe, vec![], &mut rects);
        let pos = rects[0].center();
        frame(&ctx, &mut probe, right_click(pos), &mut rects);
        frame(&ctx, &mut probe, right_click(pos), &mut rects);
        for _ in 0..4 {
            frame(&ctx, &mut probe, vec![], &mut rects);
        }
        let (_, on) = frame(&ctx, &mut probe, vec![], &mut rects);
        assert!(!on, "AccessKit was left on");
        assert!(probe.is_none());
    }

    /// The probe switches AccessKit off again, but never one a screen reader turned on.
    #[test]
    fn accesskit_left_as_it_was() {
        let ctx = egui::Context::default();
        copy_at(&ctx, 0);
        let mut probe = None;
        let (_, on) = frame(&ctx, &mut probe, vec![], &mut Vec::new());
        assert!(!on, "the probe left AccessKit running");

        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        assert_eq!(copy_at(&ctx, 0).as_deref(), Some("복사할 설명 글"));
        let (_, on) = frame(&ctx, &mut probe, vec![], &mut Vec::new());
        assert!(on, "the probe switched off a screen reader's AccessKit");
    }
}
