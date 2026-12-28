//! Ready sentences for a prompt.
//!
//! Eighteen of the modes were one and the same call to an AI with another sentence before
//! the prompt, and nobody saw that sentence: a card said "Email" and showed half of what was
//! asked. The sentence goes into the prompt now, where it can be read and changed, and the
//! list of modes is that much shorter (12-28). Cards made in one of those modes run as they
//! did, and can be turned into plain ones (`PromptNode::unfold`).

use eframe::egui;

use crate::i18n::{Lang, t};
use crate::node::{NodeMode, PromptNode, WebUse};
use crate::state::App;
use crate::store::UserPreset;

/// The sentences by what they are for, in the order of the menu.
const GROUPS: &[&[NodeMode]] = &[
    &[
        NodeMode::Summarize,
        NodeMode::Bullets,
        NodeMode::Table,
        NodeMode::Keywords,
        NodeMode::Title,
    ],
    &[
        NodeMode::TranslateEn,
        NodeMode::TranslateKo,
        NodeMode::Polish,
        NodeMode::Eli5,
    ],
    &[
        NodeMode::Expand,
        NodeMode::Critique,
        NodeMode::Questions,
        NodeMode::Plan,
        NodeMode::ProsCons,
    ],
    &[NodeMode::Email, NodeMode::Sns],
    &[NodeMode::ExplainCode, NodeMode::WriteCode],
];

/// Every ready sentence, by the mode it was.
pub(crate) fn ready() -> impl Iterator<Item = NodeMode> {
    GROUPS.iter().flat_map(|g| g.iter().copied())
}

/// A row of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    Ready(NodeMode),
    /// One of the person's own presets, by its place.
    Mine(usize),
    /// Keeps the prompt as it is now as a preset.
    Keep,
}

impl Pick {
    /// The sentence it puts in (none for `Keep`).
    pub(crate) fn sentence(self, lang: Lang, presets: &[UserPreset]) -> Option<String> {
        match self {
            Self::Ready(mode) => mode.system_preset_in(lang),
            Self::Mine(at) => presets.get(at).map(|p| p.system.clone()),
            Self::Keep => None,
        }
    }
}

/// `prompt` with `sentence` at its head. A ready sentence that stands there untouched gives
/// way to it: picked one after the other, they would pile up. What the person wrote stays.
pub(crate) fn put(prompt: &str, sentence: &str, lang: Lang) -> String {
    let sentence = sentence.trim();
    if sentence.is_empty() {
        return prompt.to_string();
    }
    // A skill is called by its name at the very start.
    if let Some((name, rest)) = crate::skills::slash(prompt) {
        return format!("/{name} {}", put(&rest, sentence, lang));
    }
    let body = without_ready(prompt, lang);
    if body.contains(sentence) {
        return prompt.to_string();
    }
    let body = body.trim_start_matches(['\r', '\n']);
    if body.trim().is_empty() {
        format!("{sentence}\n\n")
    } else {
        format!("{sentence}\n\n{body}")
    }
}

/// `prompt` without the ready sentence it begins with, when nothing else is on that line.
fn without_ready(prompt: &str, lang: Lang) -> &str {
    let start = prompt.trim_start();
    let left = ready()
        .filter_map(|mode| mode.system_preset_in(lang))
        .find_map(|s| start.strip_prefix(s.as_str()))
        .filter(|left| left.is_empty() || left.starts_with(['\r', '\n']));
    left.unwrap_or(prompt)
}

/// `mode` as it is now: what is not in the list any more, as what took its place. A plain
/// card that always searches is called `WebAnswer` in plans and by the assistant.
pub(crate) fn now(mode: NodeMode) -> NodeMode {
    match mode {
        NodeMode::AiSearch => NodeMode::WebAnswer,
        _ if ready().any(|m| m == mode) => NodeMode::Normal,
        _ => mode,
    }
}

/// The words for a mode that a plan or the assistant wrote.
pub(crate) fn shown(mode: NodeMode, lang: Lang) -> String {
    match now(mode) {
        NodeMode::WebAnswer => format!(
            "{} · {}: {}",
            t(lang, NodeMode::Normal.label()),
            t(lang, "웹 검색"),
            WebUse::Always.label(lang)
        ),
        mode => t(lang, mode.label()).to_string(),
    }
}

/// `plan` with every node in a mode of the list, as it will be on the canvas: what a person
/// checks is what they get. (Plans saved earlier, and models that know the old words.)
pub(crate) fn settle(plan: &mut crate::blueprint::BlueprintPlan, lang: Lang) {
    for node in &mut plan.nodes {
        let was = node.mode;
        node.mode = now(was);
        if node.mode == NodeMode::Normal
            && was != NodeMode::Normal
            && node.system.trim().is_empty()
            && let Some(sentence) = was.system_preset_in(lang)
        {
            node.prompt = put(&node.prompt, &sentence, lang);
        }
    }
}

impl PromptNode {
    /// Its mode as plans and the assistant are told it.
    pub(crate) fn told_mode(&self) -> NodeMode {
        if self.searches_always() {
            NodeMode::WebAnswer
        } else {
            self.mode
        }
    }

    /// Its mode is not in the list any more, and a plain card does the same.
    pub(crate) fn unfolds(&self) -> bool {
        matches!(self.mode, NodeMode::WebAnswer | NodeMode::AiSearch)
            || ready().any(|m| m == self.mode)
    }

    /// Makes a plain card of it that asks for the same thing: the sentence its mode sent
    /// unseen goes into the prompt, and a mode that searched first becomes the setting.
    pub(crate) fn unfold(&mut self, lang: Lang) {
        if !self.unfolds() {
            return;
        }
        let was = self.mode;
        self.set_mode(NodeMode::Normal);
        if matches!(was, NodeMode::WebAnswer | NodeMode::AiSearch) {
            self.web_use = WebUse::Always;
            return;
        }
        // A role written by hand went in place of the sentence.
        if self.system.trim().is_empty()
            && let Some(sentence) = was.system_preset_in(lang)
        {
            self.prompt = put(&self.prompt, &sentence, lang);
        }
        // These work on the text they are given, and never asked for a search.
        if !was.may_look_up() {
            self.web_use = WebUse::Off;
        }
    }

    /// Takes the mode a plan or the assistant wrote: one that is not in the list any more
    /// as what it is now.
    pub(crate) fn take_mode(&mut self, mode: NodeMode, lang: Lang) {
        // Told to be a plain one, it was one that always searches.
        if self.searches_always() && now(mode) != NodeMode::WebAnswer {
            self.web_use = WebUse::Auto;
        }
        self.set_mode(mode);
        self.unfold(lang);
    }
}

/// The rows of the menu. `keep`: there is a prompt to keep as a preset.
pub(crate) fn menu(
    ui: &mut egui::Ui,
    lang: Lang,
    presets: &[UserPreset],
    keep: bool,
) -> Option<Pick> {
    let mut picked = None;
    let mut row = |ui: &mut egui::Ui, name: &str, sentence: &str, pick: Pick| {
        let row = ui.button(name).on_hover_text(sentence);
        if row.clicked() {
            picked = Some(pick);
            ui.close();
        }
    };
    // The desktop widget is a small window: the last row has to fit under the list there.
    let room = ui.ctx().content_rect().height() - 110.0;
    egui::ScrollArea::vertical()
        .max_height(room.clamp(120.0, 480.0))
        .show(ui, |ui| {
            for (i, group) in GROUPS.iter().enumerate() {
                if i > 0 {
                    ui.separator();
                }
                for mode in *group {
                    let sentence = mode.system_preset_in(lang).unwrap_or_default();
                    row(ui, t(lang, mode.label()), &sentence, Pick::Ready(*mode));
                }
            }
            if !presets.is_empty() {
                ui.separator();
                ui.label(crate::theme::subtle(t(lang, "내 프리셋")));
                for (i, p) in presets.iter().enumerate() {
                    row(ui, &p.name, &p.system, Pick::Mine(i));
                }
            }
        });
    ui.separator();
    let save = egui::Button::new(t(lang, "지금 프롬프트를 내 프리셋으로 저장"))
        .wrap_mode(egui::TextWrapMode::Extend);
    if ui.add_enabled(keep, save).clicked() {
        picked = Some(Pick::Keep);
        ui.close();
    }
    picked
}

impl App {
    /// A row picked in a card's right-click menu.
    pub(crate) fn pick_phrase(&mut self, id: usize, pick: Pick) {
        if pick == Pick::Keep {
            self.keep_prompt(id);
            return;
        }
        let lang = self.config.lang;
        let Some(sentence) = pick.sentence(lang, &self.config.presets) else {
            return;
        };
        self.push_undo();
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
            n.prompt = put(&n.prompt, &sentence, lang);
            self.touched.insert(id);
        }
        self.mark_dirty();
    }

    /// Keeps a card's prompt as a preset named after the card.
    pub(crate) fn keep_prompt(&mut self, id: usize) {
        let kept = self.nodes.iter().find(|n| n.id == id);
        if let Some((title, prompt)) = kept.map(|n| (n.title.clone(), n.prompt.clone())) {
            self.keep_preset(&title, &prompt);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(mode: NodeMode, prompt: &str) -> PromptNode {
        let mut n = PromptNode::new(1, "n".into(), prompt.into(), true, [0.0, 0.0]);
        n.mode = mode;
        n
    }

    /// Every mode is in the list, or in the menu of sentences, or a setting of one that is.
    #[test]
    fn no_mode_is_lost() {
        for mode in NodeMode::ALL {
            let listed = NodeMode::PICK.contains(&mode);
            let sentence = ready().any(|m| m == mode);
            let setting = NodeMode::PICK.contains(&mode.picked_as()) && mode.picked_as() != mode;
            let searches = matches!(mode, NodeMode::WebAnswer | NodeMode::AiSearch);
            let ways = [listed, sentence, setting, searches];
            assert_eq!(ways.iter().filter(|w| **w).count(), 1, "{mode:?}: {ways:?}");
        }
        assert_eq!(ready().count(), 18);
        for mode in ready() {
            assert!(mode.is_plain_call(), "{mode:?}");
            for lang in Lang::ALL {
                assert!(mode.system_preset_in(lang).is_some(), "{mode:?}");
            }
        }
    }

    #[test]
    fn a_sentence_goes_before_what_is_written() {
        let ko = |m: NodeMode| m.system_preset_in(Lang::Ko).unwrap();
        let short = ko(NodeMode::Summarize);
        let mail = ko(NodeMode::Email);
        assert_eq!(put("", &short, Lang::Ko), format!("{short}\n\n"));
        let one = put("회의록 원문", &short, Lang::Ko);
        assert_eq!(one, format!("{short}\n\n회의록 원문"));
        // Twice is once, and another takes its place.
        assert_eq!(put(&one, &short, Lang::Ko), one);
        assert_eq!(put(&one, &mail, Lang::Ko), format!("{mail}\n\n회의록 원문"));
        // Changed by hand, it is the person's own text.
        let own = one.replace("3줄", "5줄");
        assert_eq!(put(&own, &mail, Lang::Ko), format!("{mail}\n\n{own}"));
        let glued = format!("{short} 표도 넣고.");
        assert_eq!(put(&glued, &mail, Lang::Ko), format!("{mail}\n\n{glued}"));
        // A skill called at the start is still called.
        assert_eq!(
            put("/brief 3분기", &short, Lang::Ko),
            format!("/brief {short}\n\n3분기")
        );
        assert_eq!(put("그대로", "  ", Lang::Ko), "그대로");
    }

    /// A card of a mode that left the list asks for the same thing as a plain one.
    #[test]
    fn an_unfolded_card_asks_the_same() {
        for lang in [Lang::Ko, Lang::En] {
            for mode in ready() {
                let mut n = card(mode, "본문");
                n.unfold(lang);
                assert_eq!(n.mode, NodeMode::Normal);
                let sentence = mode.system_preset_in(lang).unwrap();
                assert_eq!(n.prompt, format!("{sentence}\n\n본문"));
                assert_eq!(n.may_look_up(), mode.may_look_up(), "{mode:?}");
                assert!(!n.searches_always());
                // A role of its own was sent in place of the sentence.
                let mut own = card(mode, "본문");
                own.system = "너는 편집자야.".into();
                own.unfold(lang);
                assert_eq!((own.mode, own.prompt.as_str()), (NodeMode::Normal, "본문"));
            }
        }
        for mode in [NodeMode::WebAnswer, NodeMode::AiSearch] {
            let mut n = card(mode, "오늘 환율");
            n.unfold(Lang::Ko);
            assert_eq!((n.mode, n.prompt.as_str()), (NodeMode::Normal, "오늘 환율"));
            assert!(n.searches_always());
        }
        // The rest stay what they are.
        for mode in NodeMode::PICK {
            let mut n = card(mode, "x");
            assert!(!n.unfolds(), "{mode:?}");
            n.unfold(Lang::Ko);
            assert_eq!((n.mode, n.prompt.as_str()), (mode, "x"));
        }
    }
}
