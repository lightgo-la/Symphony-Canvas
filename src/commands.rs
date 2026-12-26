//! Every function the keyboard reaches, in one table: its name, its keys, its place in the
//! leader sequences, and what it does. The keys, the command palette, the which-key panel
//! and the shortcut window (F1) all read this table, so none of them can fall behind.
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use eframe::egui::{self, Key};

use crate::i18n::{Lang, t};
use crate::menupage::MenuPage;
use crate::node::{AlignOp, CardView};
use crate::rightpage::RightPage;
use crate::state::{App, SettingsTab};
use crate::store::RunMode;

/// Which way to the next card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dir {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cmd {
    // File
    Save,
    SaveAs,
    Open,
    NewDoc,
    Export,
    SaveResults,
    SaveImage,
    SaveCanvas,
    SaveCanvasWhole,
    // Run
    RunAll,
    RunSelected,
    RunFailed,
    RunFrom,
    RunAfter,
    RunDiscounted,
    Estimate,
    CancelAll,
    Mode(RunMode),
    // Node
    NewNode,
    /// The assistant's widget.
    Assist,
    /// The small window on the desktop.
    Widget,
    Blueprint,
    /// Loads built-in plan n (`samples::BUILTIN`) into the blueprint preview.
    Sample(u8),
    Recording,
    Note,
    Text,
    Table,
    Image,
    Voice,
    Video,
    Duplicate,
    Rename,
    EditPrompt,
    Toggle,
    Simple,
    Picture,
    ImageOnly,
    Delete,
    Link,
    Group,
    SelectAll,
    Undo,
    Redo,
    // Go
    Palette,
    Leader,
    Hint,
    Find,
    ShowSelection,
    FitAll,
    NextFailed,
    Waiting,
    Upstream,
    Downstream,
    Near(Dir),
    SlotSave(u8),
    SlotLoad(u8),
    // View
    Page(MenuPage),
    Right(RightPage),
    Results,
    Minimap,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ZoomHome,
    Tile,
    CollapseAll,
    ExpandAll,
    SimpleAll,
    PictureAll,
    ImageOnlyAll,
    // Records and evaluation
    History,
    Versions,
    Memory,
    Suites,
    Vars,
    LiveWindow,
    // Align the selection
    Align(AlignOp),
    // Settings
    Settings,
    Tab(SettingsTab),
    Shortcuts,
    About,
    Notices,
}

/// The sections of the shortcut window, and the first key after the leader key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    File,
    Run,
    Node,
    Go,
    View,
    Records,
    Align,
    Settings,
}

impl Group {
    pub(crate) const ALL: [Group; 8] = [
        Group::File,
        Group::Run,
        Group::Node,
        Group::Go,
        Group::View,
        Group::Records,
        Group::Align,
        Group::Settings,
    ];

    pub(crate) fn key(self) -> char {
        match self {
            Group::File => 'F',
            Group::Run => 'R',
            Group::Node => 'N',
            Group::Go => 'G',
            Group::View => 'V',
            Group::Records => 'W',
            Group::Align => 'A',
            Group::Settings => 'S',
        }
    }

    pub(crate) fn label(self, lang: Lang) -> &'static str {
        match self {
            Group::File => t(lang, "파일"),
            Group::Run => t(lang, "실행"),
            Group::Node => t(lang, "노드"),
            Group::Go => t(lang, "이동"),
            Group::View => t(lang, "화면"),
            Group::Records => t(lang, "기록·평가"),
            Group::Align => t(lang, "선택 정렬"),
            Group::Settings => t(lang, "설정"),
        }
    }
}

/// Where a key works. A key with neither Ctrl nor Alt (F keys aside) is narrower still,
/// whatever its command: see `App::key_allowed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    /// Even while typing and behind a dialog (saving).
    Always,
    /// While typing too, but not behind a dialog (the palette, the pages).
    Anywhere,
    /// Not while typing; a dialog may be open (help, settings).
    Help,
    /// On the canvas: not while typing, behind a dialog or with the pointer on a window.
    Canvas,
    /// On the canvas with no widget holding the keyboard.
    Plain,
}

/// One key with the modifiers it is pressed with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Chord {
    pub key: Key,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

/// Keys only Shift types: the Shift is part of the key, not a modifier of its own.
fn typed_with_shift(key: Key) -> bool {
    matches!(
        key,
        Key::Plus
            | Key::Questionmark
            | Key::Exclamationmark
            | Key::Colon
            | Key::Pipe
            | Key::OpenCurlyBracket
            | Key::CloseCurlyBracket
    )
}

impl Chord {
    pub(crate) fn pressed(key: Key, m: egui::Modifiers) -> Chord {
        Chord {
            key,
            ctrl: m.ctrl || m.command,
            alt: m.alt,
            shift: m.shift && !typed_with_shift(key),
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Chord> {
        let mut parts: Vec<&str> = text.split('+').collect();
        let name = parts.pop()?;
        let key = Key::from_name(name).or_else(|| {
            Key::ALL
                .iter()
                .copied()
                .find(|k| k.name().eq_ignore_ascii_case(name))
        })?;
        let mut chord = Chord {
            key,
            ctrl: false,
            alt: false,
            shift: false,
        };
        // As a person writes them in the settings file too: "ctrl+s".
        for part in parts {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => chord.ctrl = true,
                "alt" => chord.alt = true,
                "shift" => chord.shift = true,
                _ => return None,
            }
        }
        Some(chord)
    }

    fn with_key(self, name: &str) -> String {
        let mut out = String::new();
        for (on, word) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            if on {
                out.push_str(word);
            }
        }
        out + name
    }

    /// As saved in the settings.
    pub(crate) fn name(self) -> String {
        self.with_key(self.key.name())
    }

    /// As shown to the person ("Ctrl+＋", "Alt+←").
    pub(crate) fn shown(self) -> String {
        self.with_key(match self.key {
            Key::Plus => "＋",
            Key::ArrowLeft => "←",
            Key::ArrowRight => "→",
            Key::ArrowUp => "↑",
            Key::ArrowDown => "↓",
            key => key.symbol_or_name(),
        })
    }

    pub(crate) fn is_function_key(self) -> bool {
        let name = self.key.name();
        name.len() > 1 && name.starts_with('F') && name[1..].bytes().all(|b| b.is_ascii_digit())
    }

    /// Pressing it types a character or acts on the focused widget.
    pub(crate) fn is_plain(self) -> bool {
        !self.ctrl && !self.alt && !self.is_function_key()
    }

    /// Keys no command may take: the clipboard's arrive as events, not keys, and the rest
    /// drive the canvas, the widgets or the window itself.
    pub(crate) fn reserved(self) -> bool {
        let clipboard = self.ctrl && matches!(self.key, Key::C | Key::X | Key::V)
            || matches!(self.key, Key::Copy | Key::Cut | Key::Paste | Key::Insert)
            || self.shift && self.key == Key::Delete;
        let arrows = matches!(
            self.key,
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown
        ) && !self.alt;
        let window = self.alt && matches!(self.key, Key::F4 | Key::Space);
        clipboard || arrows || window || matches!(self.key, Key::Escape | Key::Tab)
    }
}

fn parse_all(text: &str) -> Vec<Chord> {
    text.split_whitespace().filter_map(Chord::parse).collect()
}

/// How keys read in a hint: the first of them, or all in a list. `Equals` is only the
/// unshifted "+" key, so it is never shown beside it.
pub(crate) fn chords_shown(chords: &[Chord]) -> String {
    let plus = chords.iter().any(|c| c.key == Key::Plus);
    let names: Vec<String> = chords
        .iter()
        .filter(|c| !(plus && c.key == Key::Equals))
        .map(|c| c.shown())
        .collect();
    names.join(" · ")
}

pub(crate) struct Spec {
    pub cmd: Cmd,
    /// What the settings file calls it.
    pub id: String,
    pub group: Group,
    pub keys: Vec<Chord>,
    pub scope: Scope,
    /// A held key repeats it (undo, zoom).
    pub repeat: bool,
    /// Its key after the leader key and the group's.
    pub leader: Option<char>,
}

/// The table. Order is the order of the lists.
pub(crate) static TABLE: LazyLock<Vec<Spec>> = LazyLock::new(|| {
    use Scope::*;
    let mut out: Vec<Spec> = Vec::new();
    let mut add = |group, cmd, id: &str, keys: &str, scope, leader: &str| {
        out.push(Spec {
            cmd,
            id: id.to_string(),
            group,
            keys: parse_all(keys),
            scope,
            repeat: matches!(
                cmd,
                Cmd::Undo | Cmd::Redo | Cmd::ZoomIn | Cmd::ZoomOut | Cmd::Near(_)
            ),
            leader: leader.chars().next(),
        });
    };
    let g = Group::File;
    add(g, Cmd::Save, "save", "Ctrl+S", Always, "S");
    add(g, Cmd::SaveAs, "save-as", "Ctrl+Shift+S", Always, "A");
    add(g, Cmd::Open, "open", "Ctrl+O", Canvas, "O");
    add(g, Cmd::NewDoc, "new-document", "", Canvas, "N");
    add(g, Cmd::Export, "export", "", Canvas, "E");
    add(g, Cmd::SaveResults, "save-results", "", Canvas, "R");
    add(g, Cmd::SaveImage, "save-image", "", Canvas, "I");
    add(g, Cmd::SaveCanvas, "save-canvas-image", "", Canvas, "C");
    add(
        g,
        Cmd::SaveCanvasWhole,
        "save-whole-canvas-image",
        "",
        Canvas,
        "W",
    );

    let g = Group::Run;
    add(g, Cmd::RunAll, "run-all", "Ctrl+Enter F5", Canvas, "R");
    add(
        g,
        Cmd::RunSelected,
        "run-selected",
        "Shift+Enter F6",
        Plain,
        "S",
    );
    add(g, Cmd::RunFailed, "run-failed", "", Canvas, "F");
    add(g, Cmd::RunFrom, "run-from", "", Canvas, "H");
    add(g, Cmd::RunAfter, "run-after", "", Canvas, "A");
    add(g, Cmd::RunDiscounted, "run-discounted", "", Canvas, "D");
    add(g, Cmd::Estimate, "estimate", "", Canvas, "E");
    add(g, Cmd::CancelAll, "cancel-all", "", Canvas, "X");
    for (mode, id, key) in [
        (RunMode::Chain, "mode-chain", "1"),
        (RunMode::Parallel, "mode-parallel", "2"),
        (RunMode::Sequential, "mode-sequential", "3"),
    ] {
        add(g, Cmd::Mode(mode), id, "", Canvas, key);
    }

    let g = Group::Node;
    add(g, Cmd::NewNode, "new-node", "Ctrl+N", Canvas, "N");
    add(g, Cmd::Assist, "assist", "Ctrl+J", Anywhere, "J");
    add(g, Cmd::Widget, "widget", "F9", Anywhere, "");
    add(g, Cmd::Blueprint, "blueprint", "", Canvas, "B");
    for n in 0..crate::samples::BUILTIN.len() as u8 {
        add(
            g,
            Cmd::Sample(n),
            &format!("sample-{}", n + 1),
            "",
            Canvas,
            "",
        );
    }
    add(g, Cmd::Recording, "recording", "", Canvas, "V");
    add(g, Cmd::Note, "note", "", Canvas, "M");
    add(g, Cmd::Text, "text", "", Canvas, "W");
    add(g, Cmd::Table, "table", "", Canvas, "C");
    add(g, Cmd::Image, "image", "", Canvas, "F");
    add(g, Cmd::Voice, "voice", "", Canvas, "");
    add(g, Cmd::Video, "video", "", Canvas, "");
    add(g, Cmd::Duplicate, "duplicate", "Ctrl+D", Canvas, "D");
    add(g, Cmd::Rename, "rename", "F2", Plain, "T");
    add(g, Cmd::EditPrompt, "edit-prompt", "Enter", Plain, "P");
    add(g, Cmd::Toggle, "toggle", "E", Plain, "E");
    add(g, Cmd::Simple, "simple", "S F7", Plain, "S");
    add(g, Cmd::Picture, "picture", "I", Plain, "I");
    add(g, Cmd::ImageOnly, "image-only", "O", Plain, "O");
    add(g, Cmd::Delete, "delete", "Delete", Plain, "X");
    add(g, Cmd::Link, "link", "L", Plain, "L");
    add(g, Cmd::Group, "group", "Ctrl+G", Canvas, "G");
    add(g, Cmd::SelectAll, "select-all", "Ctrl+A", Canvas, "A");
    add(g, Cmd::Undo, "undo", "Ctrl+Z", Canvas, "U");
    add(g, Cmd::Redo, "redo", "Ctrl+Y Ctrl+Shift+Z", Canvas, "R");

    let g = Group::Go;
    add(
        g,
        Cmd::Palette,
        "palette",
        "Ctrl+K Ctrl+Shift+P",
        Anywhere,
        "",
    );
    add(g, Cmd::Leader, "leader", "Space", Plain, "");
    add(g, Cmd::Hint, "hint", "G", Plain, "G");
    add(g, Cmd::Find, "find", "Ctrl+F", Canvas, "F");
    add(g, Cmd::ShowSelection, "show-selection", "F", Plain, "S");
    add(g, Cmd::FitAll, "fit-all", "Shift+F", Plain, "A");
    add(g, Cmd::NextFailed, "next-failed", "F8", Plain, "E");
    add(g, Cmd::Waiting, "waiting", "", Canvas, "W");
    add(g, Cmd::Upstream, "upstream", "OpenBracket", Plain, "P");
    add(g, Cmd::Downstream, "downstream", "CloseBracket", Plain, "N");
    for (dir, id, key, leader) in [
        (Dir::Left, "near-left", "Alt+ArrowLeft", "H"),
        (Dir::Down, "near-down", "Alt+ArrowDown", "J"),
        (Dir::Up, "near-up", "Alt+ArrowUp", "K"),
        (Dir::Right, "near-right", "Alt+ArrowRight", "L"),
    ] {
        add(g, Cmd::Near(dir), id, key, Canvas, leader);
    }
    for n in 1..=9u8 {
        add(
            g,
            Cmd::SlotLoad(n),
            &format!("slot-{n}"),
            &n.to_string(),
            Plain,
            "",
        );
    }
    for n in 1..=9u8 {
        add(
            g,
            Cmd::SlotSave(n),
            &format!("slot-save-{n}"),
            &format!("Ctrl+{n}"),
            Canvas,
            "",
        );
    }

    let g = Group::View;
    for (i, page) in MenuPage::ALL.into_iter().enumerate() {
        let n = (i + 1).to_string();
        let id = format!("page-{page:?}").to_lowercase();
        add(g, Cmd::Page(page), &id, &format!("Alt+{n}"), Anywhere, &n);
    }
    for (page, key) in RightPage::ALL.into_iter().zip(["Q", "W", "E", "R"]) {
        let id = format!("right-{page:?}").to_lowercase();
        add(
            g,
            Cmd::Right(page),
            &id,
            &format!("Alt+{key}"),
            Anywhere,
            key,
        );
    }
    add(g, Cmd::Results, "results", "Ctrl+R", Canvas, "O");
    add(g, Cmd::Minimap, "minimap", "", Canvas, "M");
    add(
        g,
        Cmd::ZoomIn,
        "zoom-in",
        "Ctrl+Plus Ctrl+Equals",
        Canvas,
        "I",
    );
    add(g, Cmd::ZoomOut, "zoom-out", "Ctrl+Minus", Canvas, "U");
    add(g, Cmd::ZoomReset, "zoom-reset", "Ctrl+0", Canvas, "0");
    add(g, Cmd::ZoomHome, "zoom-home", "", Canvas, "");
    add(g, Cmd::Tile, "tile", "", Canvas, "T");
    add(g, Cmd::CollapseAll, "collapse-all", "", Canvas, "C");
    add(g, Cmd::ExpandAll, "expand-all", "", Canvas, "X");
    add(g, Cmd::SimpleAll, "simple-all", "Shift+S", Plain, "P");
    add(g, Cmd::PictureAll, "picture-all", "Shift+I", Plain, "G");
    add(
        g,
        Cmd::ImageOnlyAll,
        "image-only-all",
        "Shift+O",
        Plain,
        "H",
    );

    let g = Group::Records;
    add(g, Cmd::History, "history", "", Canvas, "H");
    add(g, Cmd::Versions, "versions", "", Canvas, "V");
    add(g, Cmd::Memory, "memory", "", Canvas, "M");
    add(g, Cmd::Suites, "suites", "", Canvas, "S");
    add(g, Cmd::Vars, "vars", "", Canvas, "B");
    add(g, Cmd::LiveWindow, "live-window", "", Canvas, "L");

    let g = Group::Align;
    for (op, id, key) in [
        (AlignOp::Left, "align-left", "L"),
        (AlignOp::Right, "align-right", "R"),
        (AlignOp::Top, "align-top", "T"),
        (AlignOp::Bottom, "align-bottom", "B"),
        (AlignOp::SpreadX, "spread-x", "H"),
        (AlignOp::SpreadY, "spread-y", "V"),
    ] {
        add(g, Cmd::Align(op), id, "", Canvas, key);
    }

    let g = Group::Settings;
    add(g, Cmd::Settings, "settings", "Ctrl+Comma", Help, "S");
    for (i, tab) in SettingsTab::ALL.into_iter().enumerate() {
        let id = format!("settings-{tab:?}").to_lowercase();
        add(g, Cmd::Tab(tab), &id, "", Canvas, &(i + 1).to_string());
    }
    add(g, Cmd::Shortcuts, "shortcuts", "F1", Help, "K");
    add(g, Cmd::About, "about", "", Canvas, "I");
    add(g, Cmd::Notices, "notices", "", Canvas, "N");
    out
});

impl Cmd {
    pub(crate) fn spec(self) -> &'static Spec {
        TABLE
            .iter()
            .find(|s| s.cmd == self)
            .expect("every command is in the table")
    }

    pub(crate) fn title(self, lang: Lang) -> String {
        let of = |head: &'static str, name: &str| format!("{}: {name}", t(lang, head));
        let plain = match self {
            Cmd::Save => t(lang, "문서 파일에 저장"),
            Cmd::SaveAs => t(lang, "다른 이름으로 저장"),
            Cmd::Open => t(lang, "열기"),
            Cmd::NewDoc => t(lang, "새로 시작"),
            Cmd::Export => t(lang, "공유용 내보내기 (키 제외)"),
            Cmd::SaveResults => t(lang, "문서 저장"),
            Cmd::SaveImage => t(lang, "이미지 저장"),
            Cmd::SaveCanvas => t(lang, "캔버스 이미지 저장"),
            Cmd::SaveCanvasWhole => t(lang, "전체 캔버스 이미지 저장"),
            Cmd::RunAll => t(lang, "켜진 노드 모두 실행"),
            Cmd::RunSelected => t(lang, "선택한 노드 실행"),
            Cmd::RunFailed => t(lang, "실패한 노드만 다시 실행"),
            Cmd::RunFrom => t(lang, "▶ 여기부터 아래로"),
            Cmd::RunAfter => t(lang, "뒤 노드만 실행"),
            Cmd::RunDiscounted => t(lang, "▶ 할인 실행 −50%"),
            Cmd::Estimate => t(lang, "예상 비용"),
            Cmd::CancelAll => t(lang, "실행 모두 취소"),
            Cmd::Mode(mode) => return of("실행 모드", mode.label(lang)),
            Cmd::NewNode => t(lang, "새 노드"),
            Cmd::Assist => t(lang, "AI 어시스트"),
            Cmd::Widget => t(lang, "바탕화면 위젯"),
            Cmd::Blueprint => t(lang, "블루프린트"),
            Cmd::Sample(n) => {
                let name = crate::samples::BUILTIN
                    .get(n as usize)
                    .map_or("", |b| t(lang, b.name));
                return of("샘플", name);
            }
            Cmd::Recording => t(lang, "녹음으로 문서 만들기"),
            Cmd::Note => t(lang, "새 메모지"),
            Cmd::Text => t(lang, "텍스트 추가"),
            Cmd::Table => t(lang, "표 추가"),
            Cmd::Image => t(lang, "이미지 추가"),
            Cmd::Voice => t(lang, "음성·동영상 파일 추가"),
            Cmd::Video => t(lang, "웹 영상 추가"),
            Cmd::Duplicate => t(lang, "선택 복제"),
            Cmd::Rename => t(lang, "선택한 노드 제목 편집"),
            Cmd::EditPrompt => t(lang, "선택한 노드 프롬프트 편집"),
            Cmd::Toggle => t(lang, "선택 켜기/끄기"),
            Cmd::Simple => t(lang, "프롬프트만 보기 (심플)"),
            Cmd::Picture => t(lang, "이미지 카드로 보기"),
            Cmd::ImageOnly => t(lang, "이미지만 보기"),
            Cmd::Delete => t(lang, "선택 삭제"),
            Cmd::Link => t(lang, "선택한 노드를 차례로 연결"),
            Cmd::Group => t(lang, "선택을 그룹으로"),
            Cmd::SelectAll => t(lang, "전체 선택"),
            Cmd::Undo => t(lang, "되돌리기"),
            Cmd::Redo => t(lang, "다시 하기"),
            Cmd::Palette => t(lang, "명령 팔레트"),
            Cmd::Leader => t(lang, "키 이어 누르기"),
            Cmd::Hint => t(lang, "글자로 노드 고르기"),
            Cmd::Find => t(lang, "노드·메모·표 검색"),
            Cmd::ShowSelection => t(lang, "선택으로 이동 (없으면 전체 보기)"),
            Cmd::FitAll => t(lang, "전체 보기"),
            Cmd::NextFailed => t(lang, "다음 실패한 노드로"),
            Cmd::Waiting => t(lang, "승인 대기 노드로"),
            Cmd::Upstream => t(lang, "연결된 앞 노드로"),
            Cmd::Downstream => t(lang, "연결된 뒤 노드로"),
            Cmd::Near(dir) => {
                let arrow = match dir {
                    Dir::Left => "←",
                    Dir::Right => "→",
                    Dir::Up => "↑",
                    Dir::Down => "↓",
                };
                return format!("{} {arrow}", t(lang, "가까운 노드로"));
            }
            Cmd::SlotSave(n) => {
                return t(lang, "선택을 묶음 {n}에 저장").replace("{n}", &n.to_string());
            }
            Cmd::SlotLoad(n) => {
                return t(lang, "선택 묶음 {n} 불러오기").replace("{n}", &n.to_string());
            }
            Cmd::Page(page) => return of("왼쪽", page.label(lang)),
            Cmd::Right(page) => return of("오른쪽", page.label(lang)),
            Cmd::Results => t(lang, "결과 패널 열기·닫기"),
            Cmd::Minimap => t(lang, "미니맵"),
            Cmd::ZoomIn => t(lang, "확대"),
            Cmd::ZoomOut => t(lang, "축소"),
            Cmd::ZoomReset => t(lang, "100% 보기"),
            Cmd::ZoomHome => t(lang, "100%·원점"),
            Cmd::Tile => t(lang, "바둑판 정렬"),
            Cmd::CollapseAll => t(lang, "모두 접기"),
            Cmd::ExpandAll => t(lang, "모두 펼치기"),
            Cmd::SimpleAll => t(lang, "모두 심플"),
            Cmd::PictureAll => t(lang, "모두 이미지로"),
            Cmd::ImageOnlyAll => t(lang, "모두 이미지만"),
            Cmd::History => t(lang, "실행 기록"),
            Cmd::Versions => t(lang, "판 이력"),
            Cmd::Memory => t(lang, "캔버스 기억"),
            Cmd::Suites => t(lang, "평가 스위트"),
            Cmd::Vars => t(lang, "실행 변수"),
            Cmd::LiveWindow => t(lang, "라이브 결과창"),
            Cmd::Align(op) => {
                let side = match op {
                    AlignOp::Left => t(lang, "왼쪽"),
                    AlignOp::Right => t(lang, "오른쪽"),
                    AlignOp::Top => t(lang, "위"),
                    AlignOp::Bottom => t(lang, "아래"),
                    AlignOp::SpreadX => t(lang, "가로 간격"),
                    AlignOp::SpreadY => t(lang, "세로 간격"),
                };
                return of("선택 정렬", side);
            }
            Cmd::Settings => t(lang, "설정"),
            Cmd::Tab(tab) => return of("설정", tab.label(lang)),
            Cmd::Shortcuts => t(lang, "단축키"),
            Cmd::About => t(lang, "정보"),
            Cmd::Notices => t(lang, "오픈소스 라이선스 고지"),
        };
        plain.to_string()
    }

    /// The leader sequence that reaches it, as its keys.
    pub(crate) fn sequence(self) -> Option<[char; 2]> {
        let spec = self.spec();
        spec.leader.map(|c| [spec.group.key(), c])
    }
}

/// The keys a command has now: the person's, or the table's.
#[derive(Default)]
pub(crate) struct KeyMap {
    /// The settings the rest was made from.
    made_from: Option<BTreeMap<String, String>>,
    own: HashMap<&'static str, Vec<Chord>>,
}

impl KeyMap {
    pub(crate) fn keys_of(&self, cmd: Cmd) -> &[Chord] {
        let spec = cmd.spec();
        self.own.get(spec.id.as_str()).unwrap_or(&spec.keys)
    }

    pub(crate) fn is_own(&self, cmd: Cmd) -> bool {
        self.own.contains_key(cmd.spec().id.as_str())
    }

    /// The command a key belongs to. One the person chose wins over the table's, so a key
    /// a later version gives to something new does not take theirs away.
    pub(crate) fn command_of(&self, chord: Chord) -> Option<&'static Spec> {
        let mut fallback = None;
        for spec in TABLE.iter() {
            match self.own.get(spec.id.as_str()) {
                Some(keys) if keys.contains(&chord) => return Some(spec),
                None if fallback.is_none() && spec.keys.contains(&chord) => fallback = Some(spec),
                _ => {}
            }
        }
        fallback
    }

    /// Reads the settings again when they changed.
    pub(crate) fn follow(&mut self, saved: &BTreeMap<String, String>) {
        if self.made_from.as_ref() == Some(saved) {
            return;
        }
        // Keys none of which can be read keep the table's: "" is "no key", a typo is not.
        self.own = TABLE
            .iter()
            .filter_map(|s| {
                let text = saved.get(&s.id)?;
                let keys = parse_all(text);
                (!keys.is_empty() || text.trim().is_empty()).then_some((s.id.as_str(), keys))
            })
            .collect();
        self.made_from = Some(saved.clone());
        let mut swaps: Vec<(String, String)> = Vec::new();
        for spec in TABLE.iter() {
            let Some(keys) = self.own.get(spec.id.as_str()) else {
                continue;
            };
            let now = keys.first().map_or("–".to_string(), |c| c.shown());
            for old in &spec.keys {
                let old = old.shown();
                if old != now {
                    swaps.push((old, now.clone()));
                }
            }
        }
        // The longest first: "Ctrl+Shift+S" before "Shift+S".
        swaps.sort_by_key(|(old, _)| std::cmp::Reverse(old.len()));
        ANY_SWAP.set(!swaps.is_empty());
        SWAPS.with_borrow_mut(|s| *s = swaps);
        SWAPPED.with_borrow_mut(HashMap::clear);
    }
}

/// Keys the person gave the make or edit page (a rail of seven pages) go to the node page
/// that holds both now; with no id in the table they were dropped without a word. A key
/// the person gave the node page itself wins. True when anything moved.
pub(crate) fn adopt_old_page_keys(saved: &mut BTreeMap<String, String>) -> bool {
    let make = saved.remove("page-make");
    let edit = saved.remove("page-edit");
    let moved = make.is_some() || edit.is_some();
    if let Some(keys) = make.or(edit) {
        saved.entry("page-node".to_string()).or_insert(keys);
    }
    moved
}

thread_local! {
    /// The table's keys and what the person put in their place, for the hints that name
    /// them ("... · Ctrl+S"). Of the UI thread: only it draws hints.
    static SWAPS: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
    static ANY_SWAP: Cell<bool> = const { Cell::new(false) };
    static SWAPPED: RefCell<HashMap<&'static str, &'static str>> = RefCell::new(HashMap::new());
}

/// `text` with every key the person changed shown as it is now.
pub(crate) fn with_current_keys(text: &str) -> Option<String> {
    if !ANY_SWAP.get() {
        return None;
    }
    SWAPS.with_borrow(|swaps| swap_keys(text, swaps))
}

/// `with_current_keys` for a UI string: each is made once per change of the keys.
pub(crate) fn current_keys_in(text: &'static str) -> &'static str {
    if !ANY_SWAP.get() {
        return text;
    }
    if let Some(done) = SWAPPED.with_borrow(|m| m.get(text).copied()) {
        return done;
    }
    let done = with_current_keys(text).map_or(text, |s| &*s.leak());
    SWAPPED.with_borrow_mut(|m| m.insert(text, done));
    done
}

/// All swaps at once, left to right: two commands that traded keys must not trade back. A
/// bare word ("Delete", "F" in a sentence) is no key: only the whole text, one after "· ",
/// or one with a modifier or a function key is.
fn swap_keys(text: &str, swaps: &[(String, String)]) -> Option<String> {
    let joins = |c: char| c.is_ascii_alphanumeric() || c == '+';
    let mut out = String::new();
    let mut rest = text;
    let mut changed = false;
    'next: while let Some(c) = rest.chars().next() {
        let before = text[..text.len() - rest.len()].chars().next_back();
        if !before.is_some_and(joins) {
            for (old, now) in swaps {
                let Some(after) = rest.strip_prefix(old.as_str()) else {
                    continue;
                };
                let alone = after.is_empty() && out.is_empty();
                let end = after.is_empty() && text.ends_with(&format!("· {old}"));
                let clear = old.contains('+')
                    || Chord::parse(old).is_some_and(|c| c.is_function_key())
                    || alone
                    || end;
                if clear && !after.chars().next().is_some_and(joins) {
                    out.push_str(now);
                    rest = after;
                    changed = true;
                    continue 'next;
                }
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    changed.then_some(out)
}

impl Cmd {
    /// Pressed with a function key these work while typing too: a prompt just written is run
    /// or shown simple without leaving its box.
    pub(crate) fn while_typing(self) -> bool {
        matches!(self, Cmd::RunAll | Cmd::RunSelected | Cmd::Simple)
    }
}

impl App {
    /// Why a command cannot do anything now, if so.
    pub(crate) fn why_not(&self, cmd: Cmd) -> Option<&'static str> {
        let lang = self.config.lang;
        let picked = self.selected.len();
        let none =
            || (picked == 0).then(|| t(lang, "먼저 노드를 선택하세요 (Shift+클릭·Shift+드래그)."));
        match cmd {
            Cmd::RunSelected
            | Cmd::Duplicate
            | Cmd::Toggle
            | Cmd::Simple
            | Cmd::Picture
            | Cmd::ImageOnly
            | Cmd::Group
            | Cmd::SlotSave(_) => none(),
            Cmd::Delete => none().filter(|_| self.note_sel.is_none()),
            Cmd::Rename
            | Cmd::EditPrompt
            | Cmd::RunFrom
            | Cmd::RunAfter
            | Cmd::Upstream
            | Cmd::Downstream => {
                none().or_else(|| (picked > 1).then(|| t(lang, "노드를 하나만 선택하세요.")))
            }
            Cmd::Link => (picked < 2).then(|| t(lang, "연결할 노드를 2개 이상 선택하세요.")),
            Cmd::Align(_) => (picked < 2).then(|| t(lang, "정렬할 노드를 2개 이상 선택하세요.")),
            Cmd::RunFailed => {
                let any = self.runctl.last_batch.as_ref().is_some_and(|b| {
                    b.failed
                        .iter()
                        .any(|id| self.nodes.iter().any(|n| n.id == *id))
                });
                (!any).then(|| t(lang, "실패한 노드가 없습니다."))
            }
            Cmd::NextFailed => self
                .failed_nodes()
                .is_empty()
                .then(|| t(lang, "실패한 노드가 없습니다.")),
            Cmd::SaveResults | Cmd::SaveImage => self
                .nodes
                .iter()
                .all(|n| n.output.trim().is_empty())
                .then(|| t(lang, "아직 출력이 없습니다. 노드를 실행하세요.")),
            Cmd::Waiting => self
                .waiting_for_person()
                .is_empty()
                .then(|| t(lang, "승인을 기다리는 노드가 없습니다.")),
            _ => None,
        }
    }

    /// Does what the command says. `toggles`: its own key was pressed, so a page that is
    /// open folds (picked from a list, it is meant to be seen).
    pub(crate) fn run_command(&mut self, cmd: Cmd, toggles: bool) {
        let lang = self.config.lang;
        if let Some(why) = self.why_not(cmd) {
            self.status = why.to_string();
            return;
        }
        let one = || self.selected.iter().copied().min();
        match cmd {
            Cmd::Save => self.save_document(),
            Cmd::SaveAs => self.ask_save_as(),
            Cmd::Open => self.open_file_dialog(),
            Cmd::NewDoc => self.new_confirm_open = true,
            Cmd::Export => self
                .file_dialogs
                .ask(crate::filedialog::FileFor::ExportCanvas, lang),
            Cmd::SaveResults => self
                .file_dialogs
                .ask(crate::filedialog::FileFor::SaveResults, lang),
            Cmd::SaveImage => self
                .file_dialogs
                .ask(crate::filedialog::FileFor::SaveResultImage, lang),
            Cmd::SaveCanvas => self.ask_canvas_picture(false),
            Cmd::SaveCanvasWhole => self.ask_canvas_picture(true),
            Cmd::RunAll => {
                self.run_batch();
            }
            Cmd::RunSelected => self.run_selected(),
            Cmd::RunFailed => {
                self.run_failed_again();
            }
            Cmd::RunFrom => {
                if let Some(id) = one() {
                    self.run_from(id);
                }
            }
            Cmd::RunAfter => {
                if let Some(id) = one() {
                    self.run_after(id);
                }
            }
            Cmd::RunDiscounted => self.run_discounted(),
            Cmd::Estimate => {
                self.spawn_estimate();
                // Shown on the run page, which may be folded: it opens, and the status line
                // says it too (from a key the command did nothing to be seen).
                self.menu_page = Some(crate::menupage::MenuPage::Run);
                if let Some(est) = &self.runctl.estimate {
                    self.status = est.line(lang);
                }
            }
            Cmd::CancelAll => self.cancel_all(),
            Cmd::Mode(mode) => {
                self.config.mode = mode;
                self.status = t(lang, "실행 모드: {}").replace("{}", mode.label(lang));
                self.mark_dirty();
            }
            Cmd::NewNode => self.add_node_in_view(self.next_prompt_title(), String::new()),
            Cmd::Assist if toggles => self.toggle_assist(),
            Cmd::Assist => self.open_assist(),
            Cmd::Widget if toggles => self.toggle_widget(),
            Cmd::Widget => self.open_widget(),
            Cmd::Blueprint => {
                self.blueprint_open = true;
                self.blueprint_status.clear();
            }
            Cmd::Sample(n) => self.load_sample(n as usize),
            Cmd::Recording => {
                let [first, ..] = self.add_recording_doc_template(None);
                if let Some(pos) = self.nodes.iter().find(|n| n.id == first).map(|n| n.pos) {
                    self.reveal(pos);
                }
            }
            Cmd::Note => {
                self.add_note(None);
            }
            Cmd::Text => {
                self.add_text_box(None);
            }
            Cmd::Table => {
                self.add_table_note(None, 3, 3);
            }
            Cmd::Image => self
                .file_dialogs
                .ask(crate::filedialog::FileFor::CanvasImage(None), lang),
            Cmd::Voice => self
                .file_dialogs
                .ask(crate::filedialog::FileFor::CanvasVoice(None, true), lang),
            Cmd::Video => {
                self.add_video_node("", None);
            }
            Cmd::Duplicate => {
                let ids = self.selected_in_order();
                self.clone_nodes(&ids);
            }
            Cmd::Rename => {
                self.editing_title = one();
                // A step of its own once the name changes: undone, it took the move before
                // it along (12-22, L13).
                self.settle_text_undo(true, false);
                // A zoomed-out tile has no title box: the view goes to the card first.
                if self.zoom < crate::node::LAYOUT_ZOOM_FLOOR
                    && let Some(id) = self.editing_title
                {
                    self.zoom_to_card(id);
                }
                // Without it the box opened unfocused: typing went to canvas shortcuts and
                // Esc could neither close it nor anything else.
                self.title_focus_pending = true;
            }
            Cmd::EditPrompt => {
                if let Some(id) = one() {
                    self.edit_prompt(id);
                }
            }
            Cmd::Toggle => {
                self.push_undo();
                for n in self.nodes.iter_mut() {
                    if self.selected.contains(&n.id) {
                        n.enabled = !n.enabled;
                    }
                }
                self.mark_dirty();
            }
            Cmd::Simple => self.show_as(false, CardView::Prompt),
            Cmd::Picture => self.show_as(false, CardView::Picture),
            Cmd::ImageOnly => self.show_as(false, CardView::Image),
            Cmd::Delete => self.delete_selected(lang),
            Cmd::Link => self.link_selected(),
            Cmd::Group => {
                self.group_selected();
            }
            Cmd::SelectAll => self.select_all(),
            Cmd::Undo => self.undo(),
            Cmd::Redo => self.redo(),
            Cmd::Palette => self.keys.open_palette(),
            Cmd::Leader => self.keys.start_leader(),
            Cmd::Hint => self.start_hints(),
            Cmd::Find => self.focus_search = true,
            // One selected node centers on it; several are fitted into view together.
            Cmd::ShowSelection => match self.selected_in_order().as_slice() {
                [] => self.fit_view(),
                [one] => self.focus_node(*one),
                many => {
                    self.fit_nodes(many);
                }
            },
            Cmd::FitAll => self.fit_view(),
            Cmd::NextFailed => self.focus_next_failed(),
            Cmd::Waiting => {
                let waiting = self.waiting_for_person();
                // The next one after the one already shown.
                let at = waiting
                    .iter()
                    .position(|id| self.selected.len() == 1 && self.selected.contains(id));
                self.show_waiting_node(waiting[at.map_or(0, |i| (i + 1) % waiting.len())]);
            }
            Cmd::Upstream | Cmd::Downstream => {
                if let Some(id) = one() {
                    self.go_along_link(id, cmd == Cmd::Downstream);
                }
            }
            Cmd::Near(dir) => self.go_near(dir),
            Cmd::SlotSave(n) => self.save_slot(n),
            Cmd::SlotLoad(n) => self.load_slot(n),
            Cmd::Page(page) => {
                let fold = toggles && self.menu_page == Some(page);
                self.menu_page = (!fold).then_some(page);
            }
            Cmd::Right(page) => {
                let open = self.results_open && self.results_tab == page;
                self.results_open = !(toggles && open);
                self.results_tab = page;
            }
            Cmd::Results => self.results_open = !self.results_open,
            Cmd::Minimap => self.show_minimap = !self.show_minimap,
            Cmd::ZoomIn => self.zoom_step(1.2),
            Cmd::ZoomOut => self.zoom_step(1.0 / 1.2),
            Cmd::ZoomReset => self.zoom_reset(),
            Cmd::ZoomHome => self.zoom_home(),
            Cmd::Tile => self.tile_nodes(),
            Cmd::CollapseAll => self.fold_all(true),
            Cmd::ExpandAll => self.fold_all(false),
            Cmd::SimpleAll => self.show_as(true, CardView::Prompt),
            Cmd::PictureAll => self.show_as(true, CardView::Picture),
            Cmd::ImageOnlyAll => self.show_as(true, CardView::Image),
            Cmd::History => {
                self.runctl.history_open = true;
                self.runctl.history = None;
            }
            Cmd::Versions => self.versions_open = true,
            Cmd::Memory => self.memory_open = true,
            Cmd::Suites => self.suites_open = true,
            Cmd::Vars => self.runctl.vars_open = true,
            Cmd::LiveWindow => {
                self.show_results_window = true;
                self.raise_results_window = true;
            }
            Cmd::Align(op) => self.align_selected(op),
            Cmd::Settings => self.show_settings = !self.show_settings,
            Cmd::Tab(tab) => {
                self.settings_tab = tab;
                self.show_settings = true;
            }
            Cmd::Shortcuts => self.shortcuts_open = !self.shortcuts_open,
            Cmd::About => self.show_about = true,
            Cmd::Notices => (self.notices_open, self.notices_use) = (true, false),
        }
    }

    pub(crate) fn selected_in_order(&self) -> Vec<usize> {
        let mut ids: Vec<usize> = self.selected.iter().copied().collect();
        ids.sort_unstable();
        ids
    }

    /// Folds every card to its title, or opens them all.
    pub(crate) fn fold_all(&mut self, fold: bool) {
        let lang = self.config.lang;
        self.push_undo();
        for n in self.nodes.iter_mut() {
            n.title_only = fold;
        }
        self.mark_dirty();
        self.status = if fold {
            t(lang, "모든 노드를 접었습니다.")
        } else {
            t(lang, "모든 노드를 펼쳤습니다.")
        }
        .to_string();
    }

    /// Shows the cards (all, or the selected) that way; when they all are already, as whole
    /// cards again.
    fn show_as(&mut self, all: bool, view: CardView) {
        let ids: std::collections::HashSet<usize> = self
            .nodes
            .iter()
            .map(|n| n.id)
            .filter(|id| all || self.selected.contains(id))
            .collect();
        if ids.is_empty() {
            return;
        }
        let change = self
            .nodes
            .iter()
            .any(|n| ids.contains(&n.id) && (n.title_only || n.view() != view));
        let view = if change { view } else { CardView::Whole };
        self.push_undo();
        for n in self.nodes.iter_mut().filter(|n| ids.contains(&n.id)) {
            n.set_view(view);
        }
        self.mark_dirty();
    }

    /// Links the selected nodes one after the other, in id order.
    fn link_selected(&mut self) {
        let lang = self.config.lang;
        let ids: Vec<usize> = self.selected.iter().copied().collect();
        let mut planned: Vec<(usize, usize)> = Vec::new();
        for (src, dst) in crate::node::chain_pairs(ids) {
            let exists = self
                .nodes
                .iter()
                .any(|n| n.id == dst && n.inputs.contains(&src));
            if !exists && !crate::node::blocked_cycle(&self.nodes, dst, src) {
                planned.push((src, dst));
            }
        }
        if planned.is_empty() {
            self.status = t(lang, "더 연결할 게 없습니다.").to_string();
            return;
        }
        self.push_undo();
        for (src, dst) in &planned {
            if let Some(n) = self.nodes.iter_mut().find(|n| n.id == *dst) {
                n.add_input(*src);
            }
        }
        self.status = t(lang, "{n}개 연결했습니다.").replace("{n}", &planned.len().to_string());
        self.mark_dirty();
    }

    /// Selects one card and brings it to the middle.
    pub(crate) fn go_to(&mut self, id: usize) {
        self.selected.clear();
        self.selected.insert(id);
        self.focus_node(id);
    }

    /// Puts the cursor in a node's prompt, opening the card and zooming in as needed.
    fn edit_prompt(&mut self, id: usize) {
        if self
            .nodes
            .iter()
            .any(|n| n.id == id && (n.title_only || n.picture_only))
        {
            self.push_undo();
            if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
                let view = match n.view() {
                    CardView::Prompt => CardView::Prompt,
                    _ => CardView::Whole,
                };
                n.set_view(view);
            }
            self.mark_dirty();
        }
        let in_view = self.nodes.iter().find(|n| n.id == id).is_some_and(|n| {
            matches!((n.last_rect, self.central_rect), (Some(r), Some(c))
                if r[0] >= c[0] && r[1] >= c[1] && r[0] < c[2] - 80.0 && r[1] < c[3] - 120.0)
        });
        if self.zoom < crate::node::LAYOUT_ZOOM_FLOOR || !in_view {
            self.show_waiting_node(id);
        }
        self.keys.prompt_focus = Some((id, PROMPT_WAIT));
    }

    /// The next node along a link: the topmost, where there are several.
    fn go_along_link(&mut self, id: usize, down: bool) {
        let lang = self.config.lang;
        let inputs = self
            .nodes
            .iter()
            .find(|n| n.id == id)
            .map(|n| n.inputs.clone())
            .unwrap_or_default();
        let next = self
            .nodes
            .iter()
            .filter(|n| {
                n.id != id
                    && if down {
                        n.inputs.contains(&id)
                    } else {
                        inputs.contains(&n.id)
                    }
            })
            .min_by(|a, b| a.pos[1].total_cmp(&b.pos[1]).then(a.id.cmp(&b.id)))
            .map(|n| n.id);
        match next {
            Some(next) => self.go_to(next),
            None => self.status = t(lang, "그쪽에 노드가 없습니다.").to_string(),
        }
    }

    /// The nearest card on one side of the selected one; with none selected, the card
    /// nearest the middle of the view.
    fn go_near(&mut self, dir: Dir) {
        let lang = self.config.lang;
        let zoom = self.zoom;
        let middle = |n: &crate::node::PromptNode| {
            let [w, h] = n.canvas_size(zoom);
            [n.pos[0] + w / 2.0, n.pos[1] + h / 2.0]
        };
        let from = self.selected.iter().copied().min();
        let next = match from.and_then(|id| self.nodes.iter().find(|n| n.id == id)) {
            Some(start) => {
                let at = middle(start);
                let cards: Vec<(usize, [f32; 2])> = self
                    .nodes
                    .iter()
                    .filter(|n| n.id != start.id)
                    .map(|n| (n.id, middle(n)))
                    .collect();
                nearest(at, &cards, dir)
            }
            None => {
                let at = self.to_canvas(self.zoom_center());
                let off = |p: [f32; 2]| (p[0] - at[0]).hypot(p[1] - at[1]);
                self.nodes
                    .iter()
                    .min_by(|a, b| off(middle(a)).total_cmp(&off(middle(b))))
                    .map(|n| n.id)
            }
        };
        match next {
            Some(id) => self.go_to(id),
            None => self.status = t(lang, "그쪽에 노드가 없습니다.").to_string(),
        }
    }

    /// Keeps the selection under a number, with the document.
    fn save_slot(&mut self, n: u8) {
        let lang = self.config.lang;
        let ids = self.selected_in_order();
        self.status = t(lang, "묶음 {n}에 노드 {m}개를 저장했습니다.")
            .replace("{n}", &n.to_string())
            .replace("{m}", &ids.len().to_string());
        self.extras.slots.retain(|(slot, _)| *slot != n);
        self.extras.slots.push((n, ids));
        self.extras.slots.sort_by_key(|(slot, _)| *slot);
        self.mark_dirty();
    }

    /// Selects what a number keeps; pressed again, brings it into view.
    fn load_slot(&mut self, n: u8) {
        let lang = self.config.lang;
        let ids: std::collections::HashSet<usize> = self
            .extras
            .slots
            .iter()
            .filter(|(slot, _)| *slot == n)
            .flat_map(|(_, ids)| ids.iter().copied())
            .filter(|id| self.nodes.iter().any(|node| node.id == *id))
            .collect();
        if ids.is_empty() {
            self.status = t(lang, "묶음 {n}은 비어 있습니다.").replace("{n}", &n.to_string());
        } else if ids == self.selected {
            self.run_command(Cmd::ShowSelection, false);
        } else {
            self.selected = ids;
            self.status = t(lang, "선택 {n}").replace("{n}", &self.selected.len().to_string());
        }
    }
}

/// Frames a card opened or zoomed for its prompt gets before its text box must be there.
const PROMPT_WAIT: u8 = 12;

/// The card on one side of `at`: inside a quarter turn of that direction, and nearer ones
/// first, a card off the axis counting as twice as far off.
fn nearest(at: [f32; 2], cards: &[(usize, [f32; 2])], dir: Dir) -> Option<usize> {
    cards
        .iter()
        .filter_map(|(id, p)| {
            let (dx, dy) = (p[0] - at[0], p[1] - at[1]);
            let (along, across) = match dir {
                Dir::Right => (dx, dy.abs()),
                Dir::Left => (-dx, dy.abs()),
                Dir::Down => (dy, dx.abs()),
                Dir::Up => (-dy, dx.abs()),
            };
            (along > 1.0 && across <= along).then_some((*id, along + across * 2.0))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
        .map(|(id, _)| id)
}

// ── Finding by name ──

/// Korean initial consonants, in Unicode order.
const INITIALS: [char; 19] = [
    'ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄸ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅃ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅉ', 'ㅊ', 'ㅋ',
    'ㅌ', 'ㅍ', 'ㅎ',
];
/// Final consonants as initials, by final index (0: none; clusters are left out).
const FINALS: [char; 28] = [
    ' ', 'ㄱ', 'ㄲ', ' ', 'ㄴ', ' ', ' ', 'ㄷ', 'ㄹ', ' ', ' ', ' ', ' ', ' ', ' ', ' ', 'ㅁ',
    'ㅂ', ' ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
];
const SYLLABLES: std::ops::RangeInclusive<char> = '가'..='힣';

/// One typed character against one of the name: the same, a consonant against a syllable
/// that starts with it (ㅈ finds 저), or a syllable still being typed (저 finds 정).
fn char_matches(typed: char, name: char) -> bool {
    if typed == name {
        return true;
    }
    if !SYLLABLES.contains(&name) {
        return false;
    }
    let code = name as u32 - 0xAC00;
    if SYLLABLES.contains(&typed) {
        let typed = typed as u32 - 0xAC00;
        return typed.is_multiple_of(28) && typed / 28 == code / 28;
    }
    INITIALS[(code / 588) as usize] == typed
}

fn folded(text: &str) -> Vec<char> {
    text.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// How well `query` names `name` (higher is better), or `None`. At the start, then at the
/// start of a word, then anywhere, then its letters in order.
pub(crate) fn match_score(query: &str, name: &str) -> Option<i32> {
    let typed = folded(query);
    if typed.is_empty() {
        return Some(0);
    }
    let mut best = score_of(&typed, name);
    // While 저장 is typed the last syllable passes through 젖: its final may be the next
    // syllable's initial.
    if let Some((&last, head)) = typed.split_last()
        && SYLLABLES.contains(&last)
    {
        let tail = (last as u32 - 0xAC00) % 28;
        let next = FINALS[tail as usize];
        if next != ' ' {
            let mut split = head.to_vec();
            split.extend(char::from_u32(last as u32 - tail));
            split.push(next);
            best = best.max(score_of(&split, name).map(|s| s - 1));
        }
    }
    best
}

fn score_of(typed: &[char], name: &str) -> Option<i32> {
    let mut chars: Vec<char> = Vec::new();
    let mut word_start: Vec<bool> = Vec::new();
    let mut fresh = true;
    for c in name.chars() {
        if c.is_whitespace() {
            fresh = true;
            continue;
        }
        for low in c.to_lowercase() {
            chars.push(low);
            word_start.push(fresh);
        }
        fresh = !c.is_alphanumeric();
    }
    let shorter = -(chars.len().min(200) as i32);
    let at = |i: usize| {
        chars.len() >= i + typed.len()
            && typed
                .iter()
                .zip(&chars[i..])
                .all(|(q, n)| char_matches(*q, *n))
    };
    if at(0) {
        return Some(4000 + shorter);
    }
    if (1..chars.len()).any(|i| word_start[i] && at(i)) {
        return Some(3000 + shorter);
    }
    if (1..chars.len()).any(at) {
        return Some(2000 + shorter);
    }
    // Letters in order, only from a few on: one or two would match nearly every name.
    if typed.len() < 3 {
        return None;
    }
    let mut left = typed.iter();
    let mut want = left.next();
    for c in &chars {
        if want.is_some_and(|q| char_matches(*q, *c)) {
            want = left.next();
        }
    }
    want.is_none().then_some(1000 + shorter)
}

/// A command by its name in the UI's language, in Korean or in English, or by its id.
pub(crate) fn command_score(query: &str, cmd: Cmd, lang: Lang) -> Option<i32> {
    let own = match_score(query, &cmd.title(lang)).map(|s| s + 10);
    let grouped = format!("{} {}", cmd.spec().group.label(lang), cmd.title(lang));
    [
        match_score(query, &cmd.title(Lang::Ko)),
        match_score(query, &cmd.title(Lang::En)),
        match_score(query, &cmd.spec().id),
        match_score(query, &grouped).map(|s| s - 500),
    ]
    .into_iter()
    .flatten()
    .chain(own)
    .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key given the make or the edit page opens the node page; one given the node page
    /// itself wins; with neither, nothing changes.
    #[test]
    fn old_page_keys_go_to_the_node_page() {
        let mut saved: BTreeMap<String, String> =
            [("page-make".to_string(), "Ctrl+M".to_string())].into();
        assert!(adopt_old_page_keys(&mut saved));
        assert_eq!(saved.get("page-node").map(String::as_str), Some("Ctrl+M"));
        assert!(!saved.contains_key("page-make"));
        let mut both: BTreeMap<String, String> = [
            ("page-edit".to_string(), "Ctrl+E".to_string()),
            ("page-node".to_string(), "Ctrl+J".to_string()),
        ]
        .into();
        assert!(adopt_old_page_keys(&mut both));
        assert_eq!(both.get("page-node").map(String::as_str), Some("Ctrl+J"));
        assert_eq!(both.len(), 1);
        let mut none: BTreeMap<String, String> = [("save".to_string(), "F5".to_string())].into();
        assert!(!adopt_old_page_keys(&mut none));
        assert_eq!(none.len(), 1);
        // Alt+3 is the node page now, Alt+5 the settings.
        use crate::menupage::MenuPage;
        assert_eq!(MenuPage::ALL[2], MenuPage::Node);
        assert_eq!(MenuPage::ALL[4], MenuPage::Settings);
        // A layout kept by the seven-page rail: make, node and edit all open the node page.
        assert_eq!(MenuPage::from_old_rail(2), Some(MenuPage::Node));
        assert_eq!(MenuPage::from_old_rail(4), Some(MenuPage::Node));
        assert_eq!(MenuPage::from_old_rail(5), Some(MenuPage::View));
        assert_eq!(MenuPage::from_old_rail(6), Some(MenuPage::Settings));
        assert_eq!(MenuPage::from_old_rail(7), None);
    }

    #[test]
    fn ids_keys_and_sequences_are_unique() {
        let mut ids = std::collections::HashSet::new();
        let mut keys = HashMap::new();
        let mut sequences = HashMap::new();
        for s in TABLE.iter() {
            assert!(ids.insert(&s.id), "two commands are '{}'", s.id);
            for c in &s.keys {
                assert!(!c.reserved(), "{} has the reserved {}", s.id, c.name());
                assert_eq!(Chord::parse(&c.name()), Some(*c), "{}", c.name());
                if let Some(other) = keys.insert(*c, &s.id) {
                    panic!("{} is {other}'s and {}'s", c.name(), s.id);
                }
            }
            if let Some(q) = s.cmd.sequence() {
                assert!(q[1].is_ascii_uppercase() || q[1].is_ascii_digit());
                if let Some(other) = sequences.insert(q, &s.id) {
                    panic!("{q:?} is {other}'s and {}'s", s.id);
                }
            }
        }
        let mut groups: Vec<char> = Group::ALL.iter().map(|g| g.key()).collect();
        groups.sort_unstable();
        groups.dedup();
        assert_eq!(groups.len(), Group::ALL.len());
    }

    /// A key spelled wrong in the table would parse to nothing and be silently missing.
    #[test]
    fn the_table_has_the_keys_it_names() {
        let total: usize = TABLE.iter().map(|s| s.keys.len()).sum();
        // 9 + 9 slots, 5 + 4 pages, 4 directions, and the single commands' keys.
        assert_eq!(total, 18 + 9 + 4 + 45);
        let shown = |cmd: Cmd| chords_shown(&cmd.spec().keys);
        assert_eq!(shown(Cmd::ZoomIn), "Ctrl+＋");
        assert_eq!(shown(Cmd::ZoomOut), "Ctrl+−");
        assert_eq!(shown(Cmd::Redo), "Ctrl+Y · Ctrl+Shift+Z");
        assert_eq!(shown(Cmd::Settings), "Ctrl+,");
        assert_eq!(shown(Cmd::Upstream), "[");
    }

    #[test]
    fn a_name_is_found_by_its_initials_its_parts_and_while_being_typed() {
        for q in [
            "저장",
            "ㅈㅈ",
            "문서",
            "ㅁㅅ",
            "저",
            "젖",
            "저자",
            "문서저장",
        ] {
            assert!(match_score(q, "문서 파일에 저장").is_some(), "{q}");
        }
        // 젖 is 저장 on its way, not a match by accident.
        assert!(match_score("젖", "저녁").is_none());
        assert!(match_score("ㅈㅈ", "자동 저장") > match_score("ㅈㅈ", "문서 파일에 저장"));
        assert!(match_score("run", "Run every ON node") > match_score("run", "Rerun"));
        assert!(match_score("rsn", "Run the selected nodes").is_some());
        assert!(match_score("zz", "Run the selected nodes").is_none());
        assert_eq!(match_score("  ", "x"), Some(0));
    }

    #[test]
    fn commands_are_found_in_either_language() {
        for lang in [Lang::Ko, Lang::En, Lang::Ja] {
            for q in ["되돌리기", "undo", "ㄷㄷㄹㄱ"] {
                assert!(command_score(q, Cmd::Undo, lang).is_some(), "{lang:?} {q}");
            }
        }
        let best = |q: &str| {
            TABLE
                .iter()
                .filter_map(|s| Some((command_score(q, s.cmd, Lang::Ko)?, s.cmd)))
                .max_by_key(|(score, _)| *score)
                .unwrap()
                .1
        };
        assert_eq!(best("블루"), Cmd::Blueprint);
        assert_eq!(best("미니맵"), Cmd::Minimap);
        assert_eq!(best("판 이력"), Cmd::Versions);
    }

    /// Titles are looked up by value, so the source scan for missing translations cannot
    /// see them all.
    #[test]
    fn every_title_is_translated() {
        for s in TABLE.iter() {
            for lang in Lang::ALL.into_iter().filter(|l| *l != Lang::Ko) {
                let title = s.cmd.title(lang);
                assert!(
                    !title
                        .chars()
                        .any(|c| SYLLABLES.contains(&c) || INITIALS.contains(&c)),
                    "{lang:?} {}: {title}",
                    s.id
                );
            }
        }
    }

    fn map(of: &[(&str, &str)]) -> KeyMap {
        let saved = of
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        let mut map = KeyMap::default();
        map.follow(&saved);
        map
    }

    #[test]
    fn the_persons_keys_win_and_hints_show_them() {
        let keys = map(&[
            ("save", "Ctrl+Shift+S"),
            ("save-as", "Ctrl+S"),
            ("run-all", "F5"),
            ("show-selection", ""),
        ]);
        let of = |s: &str| keys.command_of(Chord::parse(s).unwrap()).map(|s| s.cmd);
        assert_eq!(of("Ctrl+S"), Some(Cmd::SaveAs));
        assert_eq!(of("Ctrl+Shift+S"), Some(Cmd::Save));
        assert_eq!(of("F5"), Some(Cmd::RunAll));
        assert_eq!(of("Ctrl+Enter"), None, "the old key still works");
        assert_eq!(of("F"), None);
        // One given to another command stays with it when the app comes to use it (12-26: F9).
        let keys = map(&[("undo", "F9")]);
        let undo = keys.command_of(Chord::parse("F9").unwrap());
        assert_eq!(undo.map(|s| s.cmd), Some(Cmd::Undo));
        let keys = map(&[
            ("save", "Ctrl+Shift+S"),
            ("save-as", "Ctrl+S"),
            ("run-all", "F5"),
            ("show-selection", ""),
        ]);
        assert!(keys.command_of(Chord::parse("F9").unwrap()).is_some());
        // Traded keys are traded once, and only whole keys are.
        assert_eq!(
            current_keys_in("다른 파일로 저장 · Ctrl+Shift+S"),
            "다른 파일로 저장 · Ctrl+S"
        );
        assert_eq!(current_keys_in("(Ctrl+S)"), "(Ctrl+Shift+S)");
        assert_eq!(current_keys_in("Run · Ctrl+Enter"), "Run · F5");
        assert_eq!(current_keys_in("Fit all · F"), "Fit all · –");
        assert_eq!(current_keys_in("F keys · File"), "F keys · File");
        assert_eq!(current_keys_in("단축키: Ctrl+Z"), "단축키: Ctrl+Z");
        // Back to the table's keys, the hints are too.
        map(&[]);
        assert_eq!(current_keys_in("(Ctrl+S)"), "(Ctrl+S)");
    }

    #[test]
    fn a_word_in_a_sentence_is_not_a_key() {
        map(&[("delete", "Ctrl+Delete")]);
        assert_eq!(
            current_keys_in("Delete the selection"),
            "Delete the selection"
        );
        assert_eq!(with_current_keys("Delete").as_deref(), Some("Ctrl+Delete"));
        map(&[]);
    }

    /// Keys written by hand in the settings file: another case is read, and keys that cannot
    /// be read leave the table's instead of none (K8). An empty entry is still "no key".
    #[test]
    fn keys_the_file_spells_wrong_keep_the_tables() {
        let keys = map(&[("save", "ctrl+s"), ("open", "nonsense"), ("find", "")]);
        let of = |s: &str| keys.command_of(Chord::parse(s).unwrap()).map(|s| s.cmd);
        assert_eq!(of("Ctrl+S"), Some(Cmd::Save));
        assert_eq!(of("Ctrl+O"), Some(Cmd::Open));
        assert!(!keys.is_own(Cmd::Open));
        assert_eq!(of("Ctrl+F"), None, "an empty entry is no key");
        assert_eq!(Chord::parse("shift+ALT+f1"), Chord::parse("Alt+Shift+F1"));
        map(&[]);
    }

    /// A key chosen by the person stays theirs when the table has it for something else.
    #[test]
    fn a_chosen_key_beats_the_tables() {
        let keys = map(&[("vars", "Ctrl+N")]);
        let hit = keys.command_of(Chord::parse("Ctrl+N").unwrap()).unwrap();
        assert_eq!(hit.cmd, Cmd::Vars);
    }

    #[test]
    fn the_nearest_card_lies_that_way() {
        let cards = [
            (1, [100.0, 0.0]),
            (2, [80.0, 70.0]),
            (3, [0.0, 50.0]),
            (4, [-300.0, 20.0]),
            (5, [200.0, 0.0]),
        ];
        let go = |dir| nearest([0.0, 0.0], &cards, dir);
        assert_eq!(go(Dir::Right), Some(1));
        assert_eq!(go(Dir::Down), Some(3));
        assert_eq!(go(Dir::Left), Some(4));
        assert_eq!(go(Dir::Up), None);
    }

    #[test]
    fn reserved_keys() {
        for (text, reserved) in [
            ("Ctrl+C", true),
            ("Ctrl+Alt+X", true),
            ("Shift+Delete", true),
            ("ArrowLeft", true),
            ("Alt+ArrowLeft", false),
            ("Escape", true),
            ("Alt+F4", true),
            ("C", false),
            ("Ctrl+Space", false),
        ] {
            assert_eq!(Chord::parse(text).unwrap().reserved(), reserved, "{text}");
        }
    }
}
