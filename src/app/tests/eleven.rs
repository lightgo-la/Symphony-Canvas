//! ElevenLabs in the app: the key and the voices in the settings, a node read in one of
//! them, what a run costs, and what of it is written down. Its server is a stand-in.
use super::*;
use crate::ahead::Need;
use crate::node::NodeMode;
use crate::speech::fake::{Fake, Reply, wav};
use crate::speech::{SttEngine, TtsEngine};
use crate::state::SettingsTab;
use serde_json::json;

struct Bench {
    ctx: egui::Context,
    app: App,
    frame: eframe::Frame,
}

impl Bench {
    fn new() -> Bench {
        let ctx = egui::Context::default();
        let (mut app, frame) = headless_app(&ctx);
        no_network(&mut app);
        Bench { ctx, app, frame }
    }

    fn events(&mut self, events: Vec<egui::Event>) {
        run_frame(&mut self.app, &mut self.frame, &self.ctx, events);
    }

    fn settle(&mut self) {
        settle(&mut self.app, &mut self.frame, &self.ctx);
    }

    fn shows(&mut self, part: &str) -> bool {
        let Bench { ctx, app, frame } = self;
        !labels_containing(ctx, part, |ctx| App::update(app, ctx, frame)).is_empty()
    }

    /// Clicks what is named so in the window, the front one of several. (A card moved out
    /// of it has the same boxes as the panel.)
    fn press(&mut self, name: &str) {
        let found = all_widgets(&mut self.app, &mut self.frame, &self.ctx, |n| {
            n.label() == Some(name) || n.value() == Some(name)
        });
        let mut there = found.into_iter().filter(|at| screen_rect().contains(*at));
        let at = there.next().unwrap_or_else(|| panic!("no {name}"));
        click_at(&mut self.app, &mut self.frame, &self.ctx, at);
    }

    fn typed(&mut self, text: &str) {
        self.events(vec![egui::Event::Text(text.into())]);
    }

    /// Out of the box with the cursor.
    fn leave(&mut self) {
        let focused = self.ctx.memory(|m| m.focused()).expect("a box");
        self.ctx.memory_mut(|m| m.surrender_focus(focused));
        self.settle();
    }

    /// Frames until `done`.
    fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let start = std::time::Instant::now();
        while !done(&self.app) {
            assert!(start.elapsed() < Duration::from_secs(20), "never {what}");
            std::thread::sleep(Duration::from_millis(5));
            self.events(vec![]);
        }
        self.settle();
    }

    fn run(&mut self, id: usize) {
        self.app.spawn_generate(id);
        self.until("done", |a| !a.pending.contains_key(&id));
    }
}

fn voice(id: &str, name: &str) -> serde_json::Value {
    json!({"voice_id": id, "name": name, "labels": {"gender": "female"}})
}

/// The voices of whoever's key it is: Anna and Bob, of "K-2" Carol.
fn account() -> Fake {
    Fake::start(|r| match r.header("xi-api-key") {
        Some("K-1") => Reply::json(
            200,
            json!({"voices": [voice("AnnaID", "Anna"), voice("BobID", "Bob")]}),
        ),
        Some("K-2") => Reply::json(200, json!({"voices": [voice("CarolID", "Carol")]})),
        _ => Reply::json(
            401,
            json!({"detail": {"status": "invalid_api_key", "message": "Invalid API key"}}),
        ),
    })
}

/// What the free plan does not allow is said at the key too, before any node reads.
#[test]
fn the_key_says_what_the_free_plan_does_not_allow() {
    let mut b = Bench::new();
    b.app.voice_list.wanted = true;
    b.app.show_settings = true;
    b.app.settings_tab = SettingsTab::Model;
    for _ in 0..20 {
        b.settle();
    }
    assert!(b.shows("ElevenLabs · 키 없음"));
    assert!(b.shows("ElevenLabs 무료 요금제로 만든 목소리는"));
}

/// Asked for a key, the person types it and leaves the box: the voices are there, the first
/// one reads, and nothing was pressed.
#[test]
fn a_key_brings_the_accounts_voices() {
    let fake = account();
    let mut b = Bench::new();
    b.app.config.speech.eleven.base_url = fake.base.clone();
    b.app.add_node("읽기".into(), "안녕".into(), true);
    b.app.nodes[0].mode = NodeMode::Audio;
    b.app.nodes[0].tts_engine = TtsEngine::ElevenLabs;
    b.app.run_batch();
    assert!(b.app.pending.is_empty() && !b.app.batch.is_active());
    assert!(b.app.status.contains("ElevenLabs"), "{}", b.app.status);
    assert!(b.app.show_settings && b.app.settings_tab == SettingsTab::Model);
    for _ in 0..20 {
        b.settle();
    }
    assert!(b.shows("ElevenLabs · 키 없음"));
    assert!(b.shows("ElevenLabs 무료 요금제로 만든 목소리는"));
    b.typed("K-1");
    assert_eq!(
        b.app.config.speech.eleven.api_key, "K-1",
        "the cursor is in its box"
    );
    assert!(fake.requests().is_empty(), "not at every letter");
    b.leave();
    b.until("voices", |a| !a.config.speech.eleven.voices.is_empty());
    assert_eq!(b.app.config.speech.eleven.voice, "AnnaID");
    assert!(b.shows("목소리 2개를 불러왔습니다."));
    assert!(b.shows("ElevenLabs · 준비됨"));
    assert!(b.app.missing_needs(&[1]).is_empty());
    // The box entered and left with the same key asks nothing.
    b.app
        .open_settings_for(&[Need::Speech(SttEngine::ElevenLabs)]);
    b.settle();
    b.leave();
    assert!(b.app.config.speech.eleven.api_key == "K-1" && fake.requests().len() == 1);
}

/// Pressed for again: a voice that is gone from the account gives way to one that is there,
/// one the person typed the ID of stays, and a refused key says so.
#[test]
fn the_voices_are_read_again() {
    let fake = account();
    let mut b = Bench::new();
    let cfg = &mut b.app.config.speech.eleven;
    cfg.base_url = fake.base.clone();
    cfg.api_key = "K-2".into();
    cfg.voice = "AnnaID".into();
    cfg.voices = vec![crate::eleven::Voice {
        id: "AnnaID".into(),
        name: "Anna".into(),
        ..Default::default()
    }];
    b.app
        .open_settings_for(&[Need::Speech(SttEngine::ElevenLabs)]);
    for _ in 0..20 {
        b.settle();
    }
    b.press("목소리 불러오기");
    b.until("Carol", |a| {
        a.config.speech.eleven.voices[0].name == "Carol"
    });
    assert_eq!(b.app.config.speech.eleven.voice, "CarolID");
    b.app.config.speech.eleven.voice = "TypedID".into();
    b.press("목소리 불러오기");
    b.until("asked", |_| fake.requests().len() == 2);
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(5));
        b.events(vec![]);
    }
    assert_eq!(b.app.config.speech.eleven.voice, "TypedID");
    b.app.config.speech.eleven.api_key = "K-9".into();
    b.press("목소리 불러오기");
    for _ in 0..400 {
        std::thread::sleep(Duration::from_millis(5));
        b.events(vec![]);
        if fake.requests().len() == 3 && b.shows("키를 확인하세요") {
            break;
        }
    }
    assert!(b.shows("키를 확인하세요"), "why none came");
    assert_eq!(
        b.app.config.speech.eleven.voices.len(),
        1,
        "the old list stays"
    );
}

/// The key changed while its voices were on their way: the ones shown are those of the key
/// that is there, one request at a time. A voice picked that is still there stays.
#[test]
fn a_key_changed_meanwhile_brings_its_own_voices() {
    let hold = std::sync::Arc::new(std::sync::Mutex::new(()));
    let (gate, held) = (std::sync::Arc::clone(&hold), hold.lock().unwrap());
    let fake = Fake::start(move |r| {
        let _until = gate.lock();
        let all = match r.header("xi-api-key") {
            Some("K-1") => json!([voice("AnnaID", "Anna"), voice("BobID", "Bob")]),
            _ => json!([voice("CarolID", "Carol")]),
        };
        Reply::json(200, json!({ "voices": all }))
    });
    let mut b = Bench::new();
    let cfg = &mut b.app.config.speech.eleven;
    cfg.base_url = fake.base.clone();
    cfg.api_key = "K-1".into();
    b.app.look_for_voices();
    b.app.look_for_voices();
    b.until("asked", |_| !fake.requests().is_empty());
    b.app.config.speech.eleven.api_key = "K-2".into();
    drop(held);
    b.until("voices", |a| !a.config.speech.eleven.voices.is_empty());
    let cfg = &mut b.app.config.speech.eleven;
    assert_eq!(cfg.voices[0].name, "Carol");
    assert_eq!((cfg.voice.as_str(), fake.requests().len()), ("CarolID", 2));
    cfg.api_key = "K-1".into();
    b.app.look_for_voices();
    b.until("Anna", |a| a.config.speech.eleven.voices.len() == 2);
    b.app.config.speech.eleven.voice = "BobID".into();
    b.app.config.speech.eleven.voices.pop();
    b.app.config.speech.eleven.voices[0].id = "BobID".into();
    b.app.look_for_voices();
    b.until("both", |a| a.config.speech.eleven.voices.len() == 2);
    assert_eq!(b.app.config.speech.eleven.voice, "BobID");
}

/// An audio node read by the voice picked on it, and a node after it that writes the
/// recording down: with one key, priced before and after.
#[test]
fn elevenlabs_reads_and_hears_on_the_canvas() {
    let fake = Fake::start(|r| {
        if r.path.starts_with("/v1/text-to-speech/") {
            Reply::bytes(200, "audio/pcm", vec![0; 9_600]).with("request-id", "r1")
        } else {
            let word = json!({"type": "word", "text": "안녕하세요", "speaker_id": "speaker_0"});
            Reply::json(
                200,
                json!({"text": "안녕하세요", "words": [word], "audio_duration_secs": 3600.0}),
            )
        }
    });
    let mut b = Bench::new();
    let cfg = &mut b.app.config.speech;
    cfg.stt_engine = SttEngine::ElevenLabs;
    cfg.eleven.base_url = fake.base.clone();
    cfg.eleven.api_key = "K-1".into();
    cfg.eleven.voice = "AnnaID".into();
    b.app
        .add_node("읽기".into(), "안녕하세요. ".repeat(20), true);
    b.app.nodes[0].mode = NodeMode::Audio;
    b.app.nodes[0].tts_engine = TtsEngine::ElevenLabs;
    b.app.nodes[0].eleven.voice = "BobID".into();
    b.app.add_node("받아 적기".into(), String::new(), true);
    b.app.nodes[1].mode = NodeMode::Transcribe;
    b.app.nodes[1].add_input(1);
    let est = b.app.estimate_run(&[1]);
    let guess = est.nodes[0]
        .usd
        .unwrap_or_else(|| panic!("{:?}", est.nodes));
    // The recording is not made yet: how long it is nobody knows.
    assert_eq!(b.app.estimate_run(&[1, 2]).unpriced(), 1);
    b.run(1);
    assert_eq!(b.app.estimate_run(&[2]).unpriced(), 0);
    let said = &b.app.nodes[0];
    let audio = said
        .audio_path
        .clone()
        .unwrap_or_else(|| panic!("{}", said.output));
    let chars = fake.requests()[0].json()["text"]
        .as_str()
        .unwrap()
        .chars()
        .count();
    let cost = said.last_cost.expect("no cost on the card");
    assert!((cost - 0.08 * chars as f64 / 1000.0).abs() < 1e-9, "{cost}");
    assert!((guess - cost).abs() < 0.0005, "guessed {guess}, was {cost}");
    let head = std::fs::read(&audio).unwrap();
    assert_eq!(crate::speech::wav_info_bytes(&head).unwrap().rate, 24_000);
    b.run(2);
    assert_eq!(b.app.nodes[1].output, "안녕하세요");
    assert!((b.app.nodes[1].last_cost.unwrap() - 0.20).abs() < 1e-9);
    assert_eq!(
        fake.paths(),
        [
            "POST /v1/text-to-speech/BobID?output_format=pcm_24000",
            "POST /v1/speech-to-text"
        ]
    );
    let _ = std::fs::remove_file(&audio);
}

/// With an input an audio node needs no words of its own, and says none: not its title, and
/// no empty line. Without one it has nothing to read, and does not run.
#[test]
fn an_audio_node_reads_what_it_is_given() {
    let fake = Fake::start(|_| Reply::bytes(200, "audio/pcm", vec![0; 9_600]));
    let mut b = Bench::new();
    let cfg = &mut b.app.config.speech.eleven;
    cfg.base_url = fake.base.clone();
    cfg.api_key = "K-1".into();
    cfg.voice = "AnnaID".into();
    b.app.add_node("대본".into(), "써".into(), true);
    b.app.nodes[0].output = "오늘의 소식입니다.".into();
    b.app.add_node("읽기".into(), String::new(), true);
    b.app.nodes[1].mode = NodeMode::Audio;
    b.app.nodes[1].tts_engine = TtsEngine::ElevenLabs;
    assert!(b.app.nodes[1].lacks_prompt());
    b.app.spawn_generate(2);
    assert!(b.app.pending.is_empty() && fake.requests().is_empty());
    b.app.nodes[1].add_input(1);
    let guess = b.app.estimate_run(&[2]).nodes[0].usd.unwrap();
    b.run(2);
    assert_eq!(fake.requests()[0].json()["text"], "오늘의 소식입니다.");
    let cost = b.app.nodes[1].last_cost.unwrap();
    assert!(
        cost > 0.0 && (guess - cost).abs() < 0.0001,
        "{guess} {cost}"
    );
    // Among words of its own, where they say; a place for nothing is told, not read out.
    b.app.nodes[1].prompt = "안녕하세요. {{1}} 감사합니다.".into();
    b.run(2);
    assert_eq!(
        fake.requests()[1].json()["text"],
        "안녕하세요. 오늘의 소식입니다. 감사합니다."
    );
    let made = b.app.nodes[1].audio_path.clone();
    b.app.nodes[1].prompt = "{{2}}".into();
    b.run(2);
    let said = b.app.nodes[1].output.clone();
    assert!(said.contains("모르는 자리표시자: {{2}}"), "{said}");
    assert_eq!(fake.requests().len(), 2);
    let _ = std::fs::remove_file(made.unwrap());
    // A variable is no place for what it reads. Where a picture was saved is not said.
    b.app.vars = vec![crate::store::RunVar {
        name: "who".into(),
        value: "민수".into(),
    }];
    b.app.nodes[1].prompt = "{{var.who}}님,".into();
    let says = |b: &Bench| b.app.media_text_of(&b.app.nodes[1]).unwrap();
    assert_eq!(says(&b), "민수님,\n오늘의 소식입니다.");
    let picture = crate::media::media_dir().join("a.png");
    b.app.nodes[0].output = format!("[그림] {}", picture.display());
    b.app.nodes[1].prompt = "보세요.{{1}}".into();
    assert_eq!(says(&b), "보세요.");
}

/// A script that is not written yet is priced in the language it was asked for in: a token
/// is about a letter of Korean, and four of English.
#[test]
fn a_script_to_come_is_priced_in_its_language() {
    let mut b = Bench::new();
    b.app.config.speech.eleven.api_key = "K-1".into();
    b.app.add_node("대본".into(), String::new(), true);
    b.app.nodes[0].provider = Some(crate::store::Provider::Claude);
    b.app.add_node("읽기".into(), String::new(), true);
    b.app.nodes[1].mode = NodeMode::Audio;
    b.app.nodes[1].tts_engine = TtsEngine::ElevenLabs;
    b.app.nodes[1].add_input(1);
    let mut usd = |asked: &str| {
        b.app.nodes[0].prompt = asked.into();
        let est = b.app.estimate_run(&[1, 2]);
        let read = est.nodes.iter().find(|n| n.id == 2).unwrap();
        read.usd.unwrap()
    };
    let korean = usd("커피 소식을 전하는 대본을 쓰세요");
    let english = usd("Write a short script with the news of coffee");
    assert!(korean > 0.0 && english > 2.0 * korean, "{korean} {english}");
}

/// A card made an audio card reads what is linked to it: with a search before the script,
/// the pages found were read out first, and paid for. Another mode gets its scope back.
#[test]
fn an_audio_card_reads_what_is_linked_to_it() {
    use crate::node::InputScope;
    let _tall = TallWindow::new();
    let mut b = Bench::new();
    for (title, output) in [("조사", "찾은 글"), ("대본", "오늘의 소식")] {
        b.app.add_node(title.into(), "p".into(), true);
        b.app.nodes.last_mut().unwrap().output = output.into();
    }
    b.app.nodes[1].add_input(1);
    inspector_on(&mut b.app, &mut b.frame, &b.ctx);
    b.app.nodes[2].add_input(2);
    b.app.nodes[2].prompt.clear();
    for card in &mut b.app.nodes {
        card.pos = [-6000.0, 0.0];
    }
    b.settle();
    b.press("일반");
    b.press("오디오");
    let card = &b.app.nodes[2];
    assert_eq!(
        (card.mode, card.input_scope),
        (NodeMode::Audio, InputScope::Direct)
    );
    assert_eq!(b.app.media_text_of(card).unwrap(), "오늘의 소식");
    // Asked for, all of it is read.
    b.app.nodes[2].input_scope = InputScope::All;
    let all = b.app.media_text_of(&b.app.nodes[2]).unwrap();
    assert_eq!(all, "찾은 글\n오늘의 소식");
    let card = &mut b.app.nodes[2];
    card.set_mode(NodeMode::Normal);
    assert_eq!(card.input_scope, InputScope::All);
    card.input_scope = InputScope::Direct;
    card.set_mode(NodeMode::Audio);
    card.set_mode(NodeMode::Audio);
    card.set_mode(NodeMode::Table);
    assert_eq!(card.input_scope, InputScope::Direct);
    let card = &mut b.app.nodes[0];
    card.set_mode(NodeMode::Audio);
    assert_eq!(card.input_scope, InputScope::Direct);
    card.set_mode(NodeMode::Normal);
    assert_eq!(card.input_scope, InputScope::All, "as it was");
}

/// The whole way with the real service, for a person with a key (it costs a few cents): a
/// meeting read by ElevenLabs, written down by it, and made minutes of by a model on this
/// PC. `SYMPHONY_TALK` is the file with what is said, of two people as `name: words`;
/// what comes of it goes to the folder `SYMPHONY_OUT`.
#[test]
#[ignore]
fn live_minutes_with_elevenlabs() {
    let set = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    let talk = std::fs::read_to_string(set("SYMPHONY_TALK")).unwrap();
    let out = std::path::PathBuf::from(set("SYMPHONY_OUT"));
    let (key, two) = (set("ELEVENLABS_API_KEY"), talk.contains(": "));
    let mut b = Bench::new();
    b.app.config.provider = crate::store::Provider::Local;
    b.app.config.endpoint = "http://127.0.0.1:11434/api/chat".to_string();
    b.app.config.model = std::env::var("SYMPHONY_OLLAMA_MODEL").unwrap_or("gemma4:e4b".to_string());
    let cfg = &mut b.app.config.speech;
    cfg.stt_engine = SttEngine::ElevenLabs;
    cfg.stt_diarize = two;
    // Named, or a test reaches no server.
    cfg.eleven.base_url = "https://api.elevenlabs.io/".to_string();
    cfg.eleven.api_key = key.clone();
    let there = crate::eleven::voices(&cfg.eleven, &key, "ko", &|| false).unwrap();
    let named = |name: &str| {
        let voice = there.iter().find(|v| v.name.starts_with(name));
        voice.unwrap_or(&there[0]).id.clone()
    };
    let (man, woman) = (named("George"), named("Sarah"));
    eprintln!(
        "voices: {}; {} / {}",
        there.len(),
        cfg.eleven.model,
        cfg.eleven.stt_model
    );
    b.app.nodes.clear();
    b.app.next_id = 1;
    b.app.add_node("회의 녹음".into(), talk.trim().into(), true);
    let voice = &mut b.app.nodes[0];
    voice.set_mode(NodeMode::Audio);
    voice.tts_engine = TtsEngine::ElevenLabs;
    voice.eleven.voice = man;
    voice.eleven.second = if two { woman } else { String::new() };
    let [hear, minutes, save] = b.app.add_recording_doc_template(None);
    b.app.delete_nodes(&[save]);
    let card = b.app.nodes.iter_mut().find(|n| n.id == hear).unwrap();
    card.add_input(1);
    let est = b.app.estimate_run(&[1, hear, minutes]);
    for g in &est.nodes {
        eprintln!("guess [{}] {} {:?}", g.id, g.model, g.usd);
    }
    let started = std::time::Instant::now();
    b.app.run_batch();
    while b.app.batch.is_active() || !b.app.pending.is_empty() {
        assert!(started.elapsed() < Duration::from_secs(900), "no end");
        std::thread::sleep(Duration::from_millis(50));
        b.app.poll_jobs();
    }
    for n in &b.app.nodes {
        let took = n.last_secs.unwrap_or(0.0);
        eprintln!(
            "\n[{}] {} {took:.1}s {:?}\n{}",
            n.id, n.title, n.last_cost, n.output
        );
    }
    let text = |id: usize| {
        let card = b.app.nodes.iter().find(|n| n.id == id).unwrap();
        assert!(
            !crate::node::is_failed_output(&card.output),
            "{}",
            card.output
        );
        card.output.clone()
    };
    std::fs::copy(
        b.app.nodes[0].audio_path.as_ref().unwrap(),
        out.join("회의.wav"),
    )
    .unwrap();
    std::fs::write(out.join("받아쓰기.txt"), text(hear)).unwrap();
    std::fs::write(out.join("회의록.md"), text(minutes)).unwrap();
    let word = out.join("회의록.docx");
    let design = b.app.file_design();
    let ko = crate::i18n::Lang::Ko;
    crate::sysout::save_all_form(
        ko,
        &[word],
        &text(minutes),
        "회의록",
        &design,
        (None, false),
    )
    .unwrap();
}

/// A recording's price before it is sent: by its length, more with words to expect.
#[test]
fn a_recording_is_priced_by_its_length() {
    let dir = crate::speech::fake::TempDir::new("eleven_price");
    let mut b = Bench::new();
    b.app.config.speech.eleven.api_key = "K-1".into();
    b.app.add_node("받아 적기".into(), String::new(), true);
    b.app.nodes[0].mode = NodeMode::Transcribe;
    b.app.nodes[0].stt_engine = Some(SttEngine::ElevenLabs);
    let file = dir.file("a.wav", &wav(8_000, 90.0));
    b.app.nodes[0].attachments = vec![file];
    let usd = |b: &Bench| b.app.estimate_run(&[1]).nodes[0].usd.unwrap();
    assert!((usd(&b) - 0.20 * 90.0 / 3600.0).abs() < 1e-9, "{}", usd(&b));
    b.app.nodes[0].prompt = "가온누리".into();
    assert!((usd(&b) - 0.25 * 90.0 / 3600.0).abs() < 1e-9, "{}", usd(&b));
}

/// 12-24: with a speech key saved, no record fitted (the key is encrypted anew each time it
/// is written), and a replay bought the sound and the transcript again.
#[test]
fn a_saved_speech_key_does_not_stop_a_replay() {
    let mut b = Bench::new();
    let cfg = &mut b.app.config.speech;
    cfg.rtzr.client_secret = "R-SECRET".into();
    cfg.eleven.api_key = "K-1".into();
    b.app.add_node("a".into(), "글".into(), true);
    let key = |b: &Bench| b.app.replay_key(1).unwrap();
    for (mode, reads, hears) in [
        (NodeMode::Audio, TtsEngine::Gemini, SttEngine::Rtzr),
        (NodeMode::Audio, TtsEngine::ElevenLabs, SttEngine::Rtzr),
        (NodeMode::Transcribe, TtsEngine::Windows, SttEngine::Rtzr),
        (
            NodeMode::Transcribe,
            TtsEngine::Windows,
            SttEngine::ElevenLabs,
        ),
    ] {
        b.app.nodes[0].mode = mode;
        b.app.nodes[0].tts_engine = reads;
        b.app.nodes[0].stt_engine = Some(hears);
        let was = key(&b);
        assert_eq!(key(&b), was, "{mode:?} {reads:?} {hears:?}");
        // Another key, or the voices read again, make no other sound.
        let before = b.app.config.speech.clone();
        b.app.config.speech.eleven.api_key = "K-2".into();
        b.app.config.speech.eleven.voices = vec![Default::default()];
        assert_eq!(key(&b), was, "{mode:?} {reads:?} {hears:?}: another key");
        // What it is read with does, for a node it reads.
        let eleven = reads == TtsEngine::ElevenLabs || hears == SttEngine::ElevenLabs;
        b.app.config.speech.eleven.model = "eleven_v3".into();
        assert_eq!(
            key(&b) != was,
            eleven,
            "{mode:?} {reads:?} {hears:?}: the model"
        );
        b.app.config.speech = before;
        b.app.nodes[0].eleven.voice = "BobID".into();
        assert_eq!(
            key(&b) != was,
            reads == TtsEngine::ElevenLabs,
            "{mode:?}: the voice"
        );
        b.app.nodes[0].eleven = Default::default();
    }
}

/// An error that repeats a speech key shows without it, as with the other keys.
#[test]
fn a_speech_key_is_covered_in_what_is_kept() {
    let mut b = Bench::new();
    b.app.config.speech.eleven.api_key = " ELEVEN-SECRET ".into();
    b.app.config.speech.rtzr.client_secret = "RTZR-SECRET".into();
    let said = "no: ELEVEN-SECRET / RTZR-SECRET";
    let shown = crate::exec::mask_secrets(said, &b.app.known_secrets());
    assert!(!shown.contains("SECRET"), "{shown}");
}

/// The engine and the voices of a node are picked beside it, and one press is one undo step.
#[test]
fn a_node_picks_its_voice() {
    let _tall = TallWindow::new();
    let mut b = Bench::new();
    inspector_on(&mut b.app, &mut b.frame, &b.ctx);
    b.app.nodes[0].mode = NodeMode::Audio;
    b.app.nodes[0].pos = [-6000.0, 0.0];
    b.settle();
    b.press("Windows 음성");
    b.press("ElevenLabs");
    assert_eq!(b.app.nodes[0].tts_engine, TtsEngine::ElevenLabs);
    assert!(b.shows("설정 → 모델·키의 ElevenLabs에 API 키를 넣으면"));
    b.app.config.speech.eleven.voices = [("AnnaID", "Anna"), ("BobID", "Bob")]
        .map(|(id, name)| crate::eleven::Voice {
            id: id.into(),
            name: name.into(),
            about: "ko · female".into(),
            sample: String::new(),
        })
        .to_vec();
    b.settle();
    assert!(!b.shows("에 API 키를 넣으면"), "there are voices to pick");
    let steps = b.app.undo.len();
    b.press("설정 따름");
    b.press("Bob · ko · female");
    assert_eq!(b.app.nodes[0].eleven.voice, "BobID");
    assert_eq!(b.app.undo.len(), steps + 1);
    assert!(b.shows("[whispers]"), "v4 acts the tags");
    b.app.config.speech.eleven.model = "eleven_flash_v2_5".into();
    assert!(!b.shows("[whispers]") && b.shows("$0.04"));
    b.app.undo();
    assert_eq!(b.app.nodes[0].eleven.voice, "");
}

/// The settings' part in every language: nothing of it runs out of the window.
#[test]
fn the_settings_part_fits_in_every_language() {
    let _tall = TallWindow::new();
    let mut b = Bench::new();
    let cfg = &mut b.app.config.speech.eleven;
    cfg.api_key = "K-1".into();
    cfg.stability = Some(0.5);
    cfg.speed = Some(1.0);
    cfg.model = "eleven_multilingual_v2".into();
    cfg.voices = vec![crate::eleven::Voice {
        id: "AnnaID".into(),
        name: "A voice with a very long name that goes on and on".into(),
        about: "ko · female · middle aged".into(),
        sample: "https://x.example/a.mp3".into(),
    }];
    cfg.voice = "AnnaID".into();
    for lang in crate::i18n::Lang::ALL {
        b.app.config.lang = lang;
        b.app
            .open_settings_for(&[Need::Speech(SttEngine::ElevenLabs)]);
        for _ in 0..12 {
            b.settle();
        }
        let win = b
            .ctx
            .memory(|m| m.area_rect(egui::Id::unique("modal-settings")))
            .unwrap();
        for key in [
            "목소리 불러오기",
            "미리 듣기",
            "목소리 ID:",
            "안정감:",
            "목소리 설정 직접 조절 (끄면 ElevenLabs에 저장된 값)",
        ] {
            let name = crate::i18n::t(lang, key);
            let at = all_widgets(&mut b.app, &mut b.frame, &b.ctx, |n| {
                n.label() == Some(name) || n.value() == Some(name)
            });
            assert!(
                at.iter().any(|p| win.contains(*p)),
                "{lang:?} {name}: {at:?} not in {win:?}"
            );
        }
    }
}
