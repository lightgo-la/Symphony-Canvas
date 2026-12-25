//! 12-25: recordings and videos added from the canvas menu, alone or with a prompt that
//! analyzes what is heard in them.
use super::canvas_tables::right_click;
use super::*;
use crate::commands::Cmd;
use crate::filedialog::FileFor;
use crate::menupage::MenuPage;
use crate::node::{InputScope, NodeMode};

fn click_name(app: &mut App, frame: &mut eframe::Frame, ctx: &egui::Context, name: &str) {
    let at = any_widget(app, frame, ctx, |n| n.label() == Some(name))
        .unwrap_or_else(|| panic!("no widget named {name}"));
    press(app, frame, ctx, at);
    run_frame(app, frame, ctx, vec![left_button(at, false)]);
}

fn asked_by_the_menu(item: &str, analyze: bool) {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    let c = app.central_rect.unwrap();
    let at = egui::pos2((c[0] + c[2]) / 2.0, (c[1] + c[3]) / 2.0);
    right_click(&mut app, &mut frame, &ctx, at);
    let menu_at = app.menu_at;
    assert!(menu_at.is_some(), "no canvas menu");
    let name = any_widget(&mut app, &mut frame, &ctx, |n| {
        n.label()
            .is_some_and(|l| l.starts_with("음성·동영상 파일 추가"))
    })
    .expect("no menu for it");
    press(&mut app, &mut frame, &ctx, name);
    run_frame(&mut app, &mut frame, &ctx, vec![left_button(name, false)]);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    click_name(&mut app, &mut frame, &ctx, item);
    assert_eq!(
        app.file_dialogs.asked(),
        Some(&FileFor::CanvasVoice(menu_at, analyze))
    );
}

#[test]
fn the_canvas_menu_asks_for_a_recording_with_a_prompt() {
    asked_by_the_menu("분석 프롬프트와 함께…", true);
}

#[test]
fn the_canvas_menu_asks_for_a_recording_alone() {
    asked_by_the_menu("파일만…", false);
}

#[test]
fn the_node_page_and_the_palette_ask_for_a_recording() {
    let ctx = egui::Context::default();
    let (mut app, mut frame) = headless_app(&ctx);
    run_frame(&mut app, &mut frame, &ctx, vec![]);
    open_page(&mut app, &mut frame, &ctx, MenuPage::Node);
    click_name(&mut app, &mut frame, &ctx, "음성·동영상 파일 추가");
    let asks = FileFor::CanvasVoice(None, true);
    assert_eq!(app.file_dialogs.asked(), Some(&asks));
    app.file_dialogs.forget();
    app.run_command(Cmd::Voice, true);
    assert_eq!(app.file_dialogs.asked(), Some(&asks));
}

#[test]
fn a_picked_recording_comes_linked_to_its_prompt_in_one_undo_step() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    let files = ["C:/녹음/회의.m4a", "C:/녹음/발표.mp4"].map(std::path::PathBuf::from);
    let (nodes, steps) = (app.nodes.len(), app.undo.len());
    app.use_picked(
        FileFor::CanvasVoice(Some([40.0, 60.0]), true),
        &files[0],
        files.to_vec(),
    );
    let [voice, ask] = &app.nodes[nodes..] else {
        panic!("{} nodes", app.nodes.len() - nodes);
    };
    assert_eq!(
        (voice.mode, voice.pos),
        (NodeMode::Transcribe, [40.0, 60.0])
    );
    assert_eq!(voice.attachments.len(), 2);
    assert_eq!(ask.mode, NodeMode::Normal);
    assert_eq!(ask.inputs, [voice.id]);
    assert_eq!(ask.input_scope, InputScope::Direct);
    assert!(ask.prompt.contains("녹취록을 분석"));
    // No place left to fill in: a run would wait at one.
    assert!(!ask.prompt.contains('['));
    assert!(app.next_id > ask.id);
    assert!(app.status.starts_with("분석 프롬프트를 연결했습니다"));
    assert_eq!(app.undo.len(), steps + 1);
    app.undo();
    assert_eq!(app.nodes.len(), nodes);
}

/// Alone, it is linked into a prompt the person already has.
#[test]
fn a_recording_alone_can_be_linked_into_any_prompt() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    app.add_node("질문".into(), "누가 반대했나요?".into(), true);
    let prompt = app.nodes.last().unwrap().id;
    let count = app.nodes.len();
    app.add_voice_files(vec!["C:/녹음/회의.mp4".into()], None, false);
    assert_eq!(app.nodes.len(), count + 1);
    let voice = app.nodes.last().unwrap().id;
    app.complete_link(voice, prompt, app.config.lang);
    let node = app.nodes.iter().find(|n| n.id == prompt).unwrap();
    assert_eq!(node.inputs, [voice], "{}", app.status);
}

#[test]
fn a_file_that_is_no_recording_adds_nothing() {
    let ctx = egui::Context::default();
    let (mut app, _frame) = headless_app(&ctx);
    let (nodes, steps) = (app.nodes.len(), app.undo.len());
    app.add_voice_files(vec!["C:/a.txt".into()], None, true);
    assert_eq!((app.nodes.len(), app.undo.len()), (nodes, steps));
    assert!(app.status.contains("녹음 파일만"), "{}", app.status);
    // One among them is told, and the rest are taken.
    app.add_voice_files(vec!["C:/a.txt".into(), "C:/b.mp3".into()], None, true);
    assert_eq!(app.nodes[nodes].attachments, ["C:/b.mp3"]);
    assert!(app.status.starts_with("a.txt:"), "{}", app.status);
}
