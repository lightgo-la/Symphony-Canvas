//! 12-26: what the terms of the video sites and the laws on AI results ask of the app.
use super::webvideo1226::Desk;
use super::*;
use crate::node::NodeMode;
use crate::player::told;
use crate::store::Provider;
use crate::webvideo::KEPT_DAYS;
use crate::webvideo_ui::Act;

const TUBE: &str = "https://youtu.be/aqz-KE-bpKQ";
const TED: &str = "https://www.ted.com/talks/someone_on_something";
const DAILY: &str = "https://www.dailymotion.com/video/x8jnn3r";

fn today() -> u32 {
    (chrono::Utc::now().timestamp() / 86_400) as u32
}

fn add(d: &mut Desk, url: &str) -> usize {
    let id = d.app.add_video_node(url, None);
    d.told(id);
    id
}

/// YouTube's player starts only after a person agreed to its terms, once and for good.
#[test]
fn youtube_plays_after_its_terms_are_agreed_to() {
    let mut d = Desk::unseen();
    d.app.config.video_terms = false;
    d.idle();
    let id = add(&mut d, TUBE);
    d.app.video_act(id, Act::Play);
    d.idle();
    assert_eq!(told::done(), Vec::<String>::new(), "nothing opened yet");
    assert!(d.shows("YouTube 서비스 약관에 따라"));
    d.press("Google 개인정보처리방침");
    d.press("YouTube 약관");
    assert_eq!(
        crate::gui::opened_in_test(),
        [
            crate::webvideo_ui::GOOGLE_PRIVACY,
            crate::webvideo_ui::YOUTUBE_TERMS
        ]
    );
    assert!(told::done().is_empty() && !d.app.config.video_terms);
    d.press("동의하고 재생");
    let done = told::done();
    assert!(
        done.len() == 1 && done[0].starts_with("open page "),
        "{done:?}"
    );
    assert!(d.app.config.video_terms);
    // The terms stay a press away, and are not asked about again.
    assert!(d.shows("YouTube 약관"));
    d.app.video_act(id, Act::Play);
    d.idle();
    assert!(!d.shows("동의하고 재생"));
    // A canvas handed on does not carry the agreement.
    let mut doc = crate::store::StoredDoc::default();
    doc.config.video_terms = true;
    assert!(!doc.for_sharing().config.video_terms);
}

/// Another site's video asks nothing.
#[test]
fn other_players_start_at_once() {
    let mut d = Desk::unseen();
    d.app.config.video_terms = false;
    d.idle();
    let id = add(&mut d, "https://vimeo.com/1084537");
    d.app.video_act(id, Act::Play);
    d.idle();
    let done = told::done();
    assert!(
        done.len() == 1 && done[0].starts_with("open page "),
        "{done:?}"
    );
    assert!(!d.shows("YouTube 약관"));
}

/// TED's terms keep its talks from every AI: with a transcript or without, and the demo too.
#[test]
fn a_ted_talk_goes_to_no_ai() {
    let mut d = Desk::with_ais(&Provider::ALL);
    for ai in [Provider::Gemini, Provider::Claude, Provider::Mock] {
        for script in ["", "[0:10] 벌이 사라집니다."] {
            let id = add(&mut d, TED);
            let n = d.app.nodes.iter_mut().find(|n| n.id == id).unwrap();
            n.provider = Some(ai);
            n.prompt = "요약".into();
            n.video.script = script.into();
            run_node_to_end(&mut d.app, id);
            let n = d.node(id);
            assert!(n.output.contains("TED는 영상을 AI에"), "{}", n.output);
        }
    }
    let sent = d.web.requests();
    assert!(
        sent.iter().all(|r| r.method == "GET"),
        "nothing went to an AI"
    );
    d.app.config.provider = Provider::Gemini;
    d.idle();
    assert!(!d.shows("+ 분석"));
    assert!(d.shows("보기만"));
}

/// Dailymotion is not read by the app: not its name, not its page. What a person pasted is
/// analyzed, and the video opens in the browser.
#[test]
fn dailymotion_is_left_to_the_browser() {
    let mut d = Desk::with_ais(&Provider::ALL);
    let id = add(&mut d, DAILY);
    let n = d.app.nodes.iter_mut().find(|n| n.id == id).unwrap();
    (n.provider, n.prompt) = (Some(Provider::Claude), "요약".into());
    run_node_to_end(&mut d.app, id);
    assert!(
        d.node(id).output.contains("대본을 붙여"),
        "{}",
        d.node(id).output
    );
    assert!(d.web.requests().is_empty(), "nobody was asked");
    let n = d.app.nodes.iter_mut().find(|n| n.id == id).unwrap();
    n.video.script = "[0:10] 벌이 사라집니다.".into();
    run_node_to_end(&mut d.app, id);
    assert!(d.node(id).output.contains("세 가지 까닭입니다."));
    let sent = d.web.requests();
    assert!(sent.len() == 1 && sent[0].path == "/v1/messages");
    crate::gui::opened_in_test();
    d.app.video_act(id, Act::Play);
    d.idle();
    assert_eq!(crate::gui::opened_in_test(), [DAILY]);
    assert!(told::done().is_empty());
}

/// What a site told of a video is asked for anew before its time is over, or goes.
#[test]
fn what_a_site_told_is_not_kept_for_good() {
    let mut d = Desk::new();
    let id = add(&mut d, TUBE);
    let asked = |d: &Desk| d.web.requests().len();
    assert_eq!(d.node(id).video.told_on, Some(today()));
    let first = d.node(id).image_path.clone().unwrap();
    let before = asked(&d);
    // In time, and one from before the day was written down: nobody is asked.
    for told_on in [Some(today() - KEPT_DAYS), None] {
        d.app.nodes[0].video.told_on = told_on;
        d.app.renew_videos(today());
        assert!(!d.app.videos.asks(id));
        assert_eq!(d.app.nodes[0].video.told_on, told_on.or(Some(today())));
    }
    // Past it: the new name and picture, and the old picture is gone from the disk.
    let n = &mut d.app.nodes[0];
    (n.video.told_on, n.video.title) = (Some(today() - KEPT_DAYS - 1), "옛 이름".into());
    n.title = "옛 이름".into();
    d.app.renew_videos(today());
    d.told(id);
    assert!(asked(&d) > before);
    let n = d.node(id);
    assert_eq!(
        (n.title.as_str(), n.video.told_on),
        ("큰 토끼 이야기", Some(today()))
    );
    assert!(n.image_path.is_some() && !std::path::Path::new(&first).exists());
    // The site has it no more: what it told goes; the link and a person's own words stay.
    let n = &mut d.app.nodes[0];
    n.video.url = "https://youtu.be/gone0000000".into();
    (n.video.told_on, n.video.script) = (Some(today() - 40), "대본".into());
    d.app.renew_videos(today());
    d.told(id);
    let n = d.node(id);
    assert_eq!((n.title.as_str(), n.video.title.as_str()), ("웹 영상", ""));
    assert_eq!((n.video.script.as_str(), n.video.told_on), ("대본", None));
    assert!(n.image_path.is_none() && !n.video.url.is_empty());
}

/// A canvas somebody else made asks no site by itself: what it brought just goes.
#[test]
fn an_untrusted_canvas_asks_nobody_about_old_videos() {
    let mut d = Desk::new();
    let id = add(&mut d, TUBE);
    let before = d.web.requests().len();
    let n = &mut d.app.nodes[0];
    (n.video.told_on, n.title) = (Some(today() - 40), "내가 지은 이름".into());
    d.app.untrusted = true;
    d.app.renew_videos(today());
    assert!(!d.app.videos.asks(id) && d.web.requests().len() == before);
    let n = d.node(id);
    assert_eq!(
        (n.title.as_str(), n.video.title.as_str()),
        ("내가 지은 이름", "")
    );
}

#[test]
fn old_pictures_of_videos_are_deleted() {
    let dir = crate::media::media_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let make = |name: &str, days: u64| {
        let path = dir.join(name);
        std::fs::write(&path, "x").unwrap();
        let then = std::time::SystemTime::now() - Duration::from_secs(days * 86_400);
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(then).unwrap();
        path
    };
    let tag = format!("{:?}", std::thread::current().id()).replace(['(', ')'], "");
    let old = make(&format!("video_{tag}_old.png"), 40);
    let used = make(&format!("video_{tag}_used.png"), 40);
    let new = make(&format!("video_{tag}_new.png"), 29);
    let other = make(&format!("image_{tag}_old.png"), 400);
    crate::webvideo::sweep_pictures(&dir, &[used.clone()].into());
    assert!(!old.exists());
    for kept in [used, new, other] {
        assert!(kept.exists(), "{}", kept.display());
        std::fs::remove_file(kept).unwrap();
    }
}

/// A file made from an AI's answer says so in its properties; one of a person's own words
/// or of the demo's does not.
#[test]
fn saved_files_say_that_an_ai_wrote_them() {
    let ctx = egui::Context::default();
    let made = |tag: &str, by: Option<Provider>, mode: NodeMode, between: bool| {
        let name = format!("mark_{tag}_{}", std::process::id());
        let location = format!("바탕화면/{name}/글.docx\n바탕화면/{name}/글.txt");
        let path = crate::sysout::target(&format!("바탕화면/{name}/글.docx")).unwrap();
        let mut app = system_output_app(&ctx, &location);
        app.config.system_output_auto = true;
        app.config.provider = Provider::Claude;
        (app.nodes[0].made_by, app.nodes[0].mode) = (by, mode);
        if between {
            app.add_node("틀".to_string(), "{{input}}".to_string(), true);
            app.nodes[2].mode = NodeMode::Template;
            app.nodes[2].output = "내보낼 글".into();
            app.nodes[2].add_input(1);
            app.nodes[1].inputs = vec![3];
        }
        run_node_to_end(&mut app, 2);
        assert!(
            app.nodes[1].output.contains("[저장됨]"),
            "{}",
            app.nodes[1].output
        );
        let file = std::fs::read(&path).unwrap();
        let text = std::fs::read_to_string(path.with_extension("txt")).unwrap();
        assert!(text.contains("내보낼 글") && !text.contains(crate::aimark::MARK));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        crate::aimark::tests::says("docx", &file)
    };
    use NodeMode::{Merge, Normal, Template};
    let claude = Some(Provider::Claude);
    assert!(made("ai", claude, Normal, false));
    assert!(made("far", claude, Normal, true), "through a template");
    assert!(
        made("old", None, Normal, false),
        "an answer from an earlier version"
    );
    assert!(
        made("told", claude, Template, false),
        "the assistant wrote it"
    );
    assert!(!made("hand", None, Template, false));
    assert!(!made("merge", None, Merge, false));
    assert!(!made("demo", Some(Provider::Mock), Normal, false));
}

/// That generative AI makes the results is said before any is made: on a canvas just
/// begun, and in the About window.
#[test]
fn the_app_says_first_that_ai_makes_its_results() {
    let mut d = Desk::new();
    let said = crate::panels::MADE_BY_AI;
    assert!(d.app.nodes.len() < 4 && d.shows(said));
    while d.app.nodes.len() < 4 {
        d.app.add_node("a".to_string(), "p".to_string(), true);
    }
    d.idle();
    assert!(!d.shows(said), "the tips are gone from a fuller canvas");
    d.app.show_about = true;
    d.idle();
    assert!(d.shows(said));
}

/// What a search API's terms ask is said where the API is picked.
#[test]
fn a_search_api_says_what_its_terms_ask() {
    use crate::web::SearchProvider;
    let mut d = Desk::new();
    d.app.show_settings = true;
    d.app.settings_tab = crate::state::SettingsTab::WebFiles;
    for p in SearchProvider::ALL {
        d.app.config.search_provider = p;
        d.idle();
        assert_eq!(d.shows("Brave 약관은"), p == SearchProvider::Brave);
        assert_eq!(
            d.shows("Google과 관계없는 회사"),
            p == SearchProvider::Serper
        );
        assert_eq!(
            d.shows("공식 API가 아니라"),
            p == SearchProvider::DuckDuckGo
        );
    }
    d.app.config.search_provider = SearchProvider::Brave;
    d.idle();
    assert!(d.shows("'웹 검색' 노드의 결과는"));
}

/// The notes on use and privacy are a press away, in both languages.
#[test]
fn the_notes_on_use_are_in_the_about_window() {
    let mut d = Desk::new();
    d.app.show_about = true;
    d.idle();
    d.press("이용 안내와 개인정보");
    assert!(d.app.notices_open && d.app.notices_use && !d.app.show_about);
    assert!(d.shows("법률 자문이 아닙니다"));
    d.app.config.lang = crate::i18n::Lang::En;
    d.idle();
    assert!(d.shows("They are not legal advice"));
    d.press("Third-Party Notices");
    assert!(!d.app.notices_use);
    // The command goes to the licenses.
    (d.app.notices_open, d.app.notices_use) = (false, true);
    d.app.run_command(crate::commands::Cmd::Notices, true);
    assert!(d.app.notices_open && !d.app.notices_use);
}

/// Both say the same: as many headings and points, and every address.
#[test]
fn the_notes_say_the_same_in_both_languages() {
    let [ko, en] = crate::panels::USE_NOTES;
    let shape = |text: &str| {
        let count = |mark: &str| text.lines().filter(|l| l.starts_with(mark)).count();
        let links: Vec<_> = regex::Regex::new(r"https://[\w./-]+[\w/]")
            .unwrap()
            .find_iter(text)
            .map(|m| m.as_str().to_string())
            .collect();
        let points: Vec<_> = text
            .split("\n## ")
            .map(|s| s.lines().filter(|l| l.starts_with("- ")).count())
            .collect();
        (count("# "), count("## "), points, links)
    };
    assert_eq!(shape(ko), shape(en));
    let hancom = "본 제품은 한컴의 HWP 문서 파일(.hwp) 공개 문서를 참고하여 개발하였습니다.";
    for text in [
        ko,
        en,
        include_str!("../../../NOTICE"),
        include_str!("../../../README.md"),
    ] {
        assert!(text.contains(hancom));
    }
    // Every company that something of a person's may go to.
    let voice = ["RTZR", "NAVER CLOVA", "ElevenLabs", "Pollinations.ai"];
    let ai = [
        "Anthropic",
        "OpenAI",
        "Google",
        "DeepSeek",
        "Meta",
        "Gnani.ai",
        "Ollama",
    ];
    let search = ["DuckDuckGo", "Brave", "Tavily", "Serper", "GitHub"];
    for name in voice.iter().chain(&ai).chain(&search) {
        assert!(ko.contains(name) && en.contains(name), "{name}");
    }
}
