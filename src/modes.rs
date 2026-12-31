//! What running each node mode does, told once.
//!
//! The rules about running a node (tried again by itself, run again after a crash, held for
//! a person, how many at once, what it costs, reused, sent back by a judge, allowed inside
//! a sub-canvas) all ask the same few questions about its mode. Each rule used to answer
//! them from a list of its own, and some mode was always missing from one of the lists
//! (12-24, C11). Here a mode is one line of one table, and the compiler asks for that line
//! when a mode is added: the table has no `_` arm.

use crate::node::{NodeMode, PromptNode, WebUse};

/// Who does the work of a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    /// This app, at once: text in, text out, or a file of the file folder.
    Here,
    /// This app, by waiting for a time.
    Clock,
    /// This app, by a request to an address the canvas names or through the alarm channels.
    Request,
    /// One call to the node's AI.
    Model,
    /// One call to the node's AI for each item of its input.
    ModelPerItem,
    /// Call after call to the node's AI, with tools run between them.
    ModelSteps,
    /// This app looks something up, then one call to the node's AI.
    LookUpModel,
    /// This app looks something up (the web, a knowledge base).
    LookUp,
    /// A picture, speech or speech-to-text engine, chosen apart from the node's AI.
    Engine,
    /// Another program on this PC.
    Process,
    /// Another canvas, with all its nodes.
    Canvas,
    /// A person.
    Person,
    /// Nobody: a mode this version does not know.
    Nobody,
}

/// What is there when a node has run that was not there before. Run twice, it is there twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaves {
    /// Its answer, and nothing else.
    Nothing,
    /// An entry in the canvas's own memory.
    Memory,
    /// Files on this PC.
    Files,
    /// Something a person or a service received.
    Sent,
    /// Whatever the code, the tools or the other canvas did.
    Unknown,
    /// Recordings uploaded to a service that bills by their length.
    Upload,
    /// A person was asked.
    Question,
}

/// Where the text a node is given goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goes {
    /// It stays on this PC.
    Nowhere,
    /// To the AI provider or engine the person set up.
    Provider,
    /// Its own prompt goes to a search service or to the pages it asks for; its inputs stay.
    OwnPrompt,
    /// Prompt and inputs go to an address the canvas names, a third party or people.
    Anywhere,
}

/// What becomes of the files attached to a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardFiles {
    /// The card offers none.
    None,
    /// They go to the model with the prompt.
    ToModel,
    /// The step itself reads them (statistics, recordings).
    Read,
}

/// One mode's line of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Traits {
    pub work: Work,
    pub leaves: Leaves,
    pub goes: Goes,
    /// The nodes after it must see what it decided (a person's answer, the branch taken, the
    /// end of the wait, the verdict), so they wait for it in every run mode.
    pub gate: bool,
    /// Its prompt names its inputs (`{{1}}`, `{{제목}}`) and fills them in itself.
    pub places: bool,
    /// Text someone else wrote could steer code, tools or a system file here.
    pub steered: bool,
    /// Its answer holds text someone else wrote (a web page, a tool's answer, another
    /// canvas). Files of the file folder are the person's own and do not count.
    pub outside: bool,
    /// Its answer depends on nothing but what it is given, so an unchanged run may use the
    /// last one again. Not the web (changes by the hour), files, processes, agents, people,
    /// clocks, anything that writes or sends, nor the judge (its verdict drives retries).
    pub steady: bool,
    /// Has nothing to run without a prompt.
    pub prompt: bool,
    /// Its answer comes from a model reading the prompt: a judge's words can improve a
    /// second try.
    pub feedback: bool,
    /// Its answer is prose from one call, and can be gone on with when it was cut.
    pub prose: bool,
    pub files: CardFiles,
    /// Reads as far back along its links as the card's input scope says. The others take
    /// the answers linked to them.
    pub scope: bool,
    /// Its model call takes pictures ("look at the pictures").
    pub pictures: bool,
    /// Its model call takes the card's skills.
    pub skills: bool,
    /// Can run in Claude's container with sandbox skills.
    pub sandbox: bool,
    /// Runs inside a sub-canvas: nobody is there to be asked, and nothing is kept there.
    pub nested: bool,
}

/// One call to the node's AI, with every option of a call.
const MODEL: Traits = Traits {
    work: Work::Model,
    leaves: Leaves::Nothing,
    goes: Goes::Provider,
    gate: false,
    places: false,
    steered: false,
    outside: false,
    steady: true,
    prompt: true,
    feedback: true,
    prose: true,
    files: CardFiles::ToModel,
    scope: true,
    pictures: true,
    skills: true,
    sandbox: true,
    nested: true,
};

/// A step without the node's AI.
const STEP: Traits = Traits {
    work: Work::Here,
    leaves: Leaves::Nothing,
    goes: Goes::Nowhere,
    gate: false,
    places: false,
    steered: false,
    outside: false,
    steady: false,
    prompt: true,
    feedback: false,
    prose: false,
    files: CardFiles::None,
    scope: false,
    pictures: false,
    skills: false,
    sandbox: false,
    nested: true,
};

impl NodeMode {
    /// This mode's line of the table.
    pub const fn traits(self) -> Traits {
        match self {
            NodeMode::Normal
            | NodeMode::Summarize
            | NodeMode::TranslateEn
            | NodeMode::TranslateKo
            | NodeMode::Polish
            | NodeMode::Bullets
            | NodeMode::Table
            | NodeMode::Expand
            | NodeMode::Critique
            | NodeMode::Questions
            | NodeMode::ExplainCode
            | NodeMode::WriteCode
            | NodeMode::Email
            | NodeMode::Sns
            | NodeMode::Title
            | NodeMode::Keywords
            | NodeMode::Plan
            | NodeMode::ProsCons
            | NodeMode::Eli5 => MODEL,
            // JSON in a given shape: a container's free text is not that.
            NodeMode::Extract => Traits {
                prose: false,
                sandbox: false,
                ..MODEL
            },
            // Its files are read again each run: a file changes under its name.
            NodeMode::DataAnswer => Traits {
                steady: false,
                prompt: false,
                ..MODEL
            },
            // The answer ends in its sources; the search is the provider's own tool, which
            // a container run does not carry.
            NodeMode::AiSearch => Traits {
                outside: true,
                steady: false,
                prose: false,
                sandbox: false,
                ..MODEL
            },
            NodeMode::Judge => Traits {
                gate: true,
                steady: false,
                prompt: false,
                feedback: false,
                prose: false,
                files: CardFiles::None,
                scope: false,
                pictures: false,
                skills: false,
                sandbox: false,
                ..MODEL
            },
            NodeMode::Map => Traits {
                work: Work::ModelPerItem,
                feedback: false,
                prose: false,
                files: CardFiles::None,
                scope: false,
                pictures: false,
                sandbox: false,
                ..MODEL
            },
            NodeMode::Agent => Traits {
                work: Work::ModelSteps,
                leaves: Leaves::Unknown,
                steered: true,
                outside: true,
                steady: false,
                prose: false,
                files: CardFiles::None,
                pictures: false,
                sandbox: false,
                ..MODEL
            },
            NodeMode::WebAnswer => Traits {
                work: Work::LookUpModel,
                goes: Goes::OwnPrompt,
                outside: true,
                steady: false,
                prose: false,
                files: CardFiles::None,
                pictures: false,
                sandbox: false,
                ..MODEL
            },
            // Its link goes to the video's site, all it says to the node's AI. The files
            // attached go along with the video.
            NodeMode::WebVideo => Traits {
                work: Work::LookUpModel,
                outside: true,
                steady: false,
                prompt: false,
                prose: false,
                sandbox: false,
                ..MODEL
            },
            NodeMode::KnowledgeAnswer => Traits {
                work: Work::LookUpModel,
                places: true,
                steady: false,
                prompt: false,
                prose: false,
                files: CardFiles::None,
                pictures: false,
                sandbox: false,
                ..MODEL
            },
            NodeMode::WebSearch | NodeMode::WebCrawl => Traits {
                work: Work::LookUp,
                goes: Goes::OwnPrompt,
                outside: true,
                ..STEP
            },
            NodeMode::Knowledge => Traits {
                work: Work::LookUp,
                places: true,
                prompt: false,
                ..STEP
            },
            // The free service gets the prompt and the inputs in its address.
            NodeMode::Image => Traits {
                work: Work::Engine,
                goes: Goes::Anywhere,
                places: true,
                scope: true,
                ..STEP
            },
            NodeMode::Audio => Traits {
                work: Work::Engine,
                goes: Goes::Provider,
                places: true,
                scope: true,
                ..STEP
            },
            // The upload is approved for the canvas it is on.
            NodeMode::Transcribe => Traits {
                work: Work::Engine,
                leaves: Leaves::Upload,
                goes: Goes::Provider,
                prompt: false,
                files: CardFiles::Read,
                nested: false,
                ..STEP
            },
            NodeMode::Python => Traits {
                work: Work::Process,
                leaves: Leaves::Unknown,
                steered: true,
                scope: true,
                ..STEP
            },
            NodeMode::Template => Traits {
                places: true,
                steady: true,
                ..STEP
            },
            NodeMode::Regex => Traits {
                steady: true,
                ..STEP
            },
            NodeMode::Merge => Traits {
                steady: true,
                prompt: false,
                ..STEP
            },
            NodeMode::Branch => Traits { gate: true, ..STEP },
            NodeMode::FileRead | NodeMode::MemoryRead => STEP,
            NodeMode::DataProfile => Traits {
                prompt: false,
                files: CardFiles::Read,
                ..STEP
            },
            NodeMode::Wait => Traits {
                work: Work::Clock,
                gate: true,
                ..STEP
            },
            // Nothing a sub-canvas remembers would be kept.
            NodeMode::MemoryWrite => Traits {
                leaves: Leaves::Memory,
                nested: false,
                ..STEP
            },
            // A new file in the folder the person chose, never over another.
            NodeMode::FileWrite => Traits {
                leaves: Leaves::Files,
                places: true,
                ..STEP
            },
            NodeMode::SystemWrite => Traits {
                leaves: Leaves::Files,
                steered: true,
                nested: false,
                ..STEP
            },
            NodeMode::Http => Traits {
                work: Work::Request,
                leaves: Leaves::Sent,
                goes: Goes::Anywhere,
                places: true,
                outside: true,
                ..STEP
            },
            NodeMode::Notify => Traits {
                work: Work::Request,
                leaves: Leaves::Sent,
                goes: Goes::Anywhere,
                places: true,
                prompt: false,
                ..STEP
            },
            NodeMode::Approve => Traits {
                work: Work::Person,
                leaves: Leaves::Question,
                gate: true,
                prompt: false,
                nested: false,
                ..STEP
            },
            // It runs whatever its file holds, notifications and POSTs included.
            NodeMode::SubCanvas => Traits {
                work: Work::Canvas,
                leaves: Leaves::Unknown,
                goes: Goes::Provider,
                outside: true,
                ..STEP
            },
            NodeMode::Unknown => Traits {
                work: Work::Nobody,
                nested: false,
                ..STEP
            },
        }
    }

    /// Exactly one model call with the node's own prompt: nothing looked up before it,
    /// nothing done with its answer after it.
    pub(crate) fn is_plain_call(self) -> bool {
        self.traits() == MODEL
    }

    /// Whether the node needs a prompt to run (a merge node works on its inputs alone).
    pub fn needs_prompt(&self) -> bool {
        self.traits().prompt
    }

    /// Modes whose answer comes from a model reading the prompt, so a judge's feedback
    /// can improve a second try.
    pub fn takes_feedback(&self) -> bool {
        self.traits().feedback
    }

    /// Modes that take files from the card: the ones whose model reads them, and the steps
    /// that read them themselves.
    pub fn takes_files(&self) -> bool {
        self.traits().files != CardFiles::None
    }

    /// Flow gates: the nodes after one wait for it in every run mode.
    pub fn is_gate(&self) -> bool {
        self.traits().gate
    }

    /// Its answer can rest on facts of today, so its AI may ask for a web search
    /// (`autoweb`). Not one that works on the text it is given, nor one with a search or a
    /// form of its own.
    pub(crate) fn may_look_up(self) -> bool {
        matches!(
            self,
            Self::Normal
                | Self::Bullets
                | Self::Table
                | Self::Expand
                | Self::Critique
                | Self::Questions
                | Self::WriteCode
                | Self::Email
                | Self::Sns
                | Self::Plan
                | Self::ProsCons
                | Self::Eli5
        )
    }

    /// Its prompt is words for an AI, so a ready sentence can go into it (`phrases`).
    pub(crate) fn takes_phrases(self) -> bool {
        self.is_plain_call()
            || matches!(
                self,
                Self::Agent
                    | Self::Map
                    | Self::AiSearch
                    | Self::WebAnswer
                    | Self::KnowledgeAnswer
                    | Self::DataAnswer
            )
    }

    /// Takes a run slot: work that goes out (a model, the web, a process), not a local step
    /// or a person. HTTP and notify go out too: 500 of them in parallel were 500 requests
    /// (or messages) at once.
    pub fn takes_slot(&self) -> bool {
        !matches!(
            self.traits().work,
            Work::Here | Work::Clock | Work::Person | Work::Nobody
        )
    }

    /// Calls the node's AI provider, so it counts against that provider's slots. Images and
    /// speech go to an engine of their own (`PromptNode::media_provider`).
    pub fn calls_provider(&self) -> bool {
        self.asks_model() || self.traits().work == Work::Canvas
    }

    /// Asks the node's AI itself, so the card's AI, model, temperature, length, effort, role
    /// and fallback chain are read. Of a sub-canvas only its AI is: the nodes in it that pick
    /// none run on it, and have the rest of their own.
    pub fn asks_model(&self) -> bool {
        matches!(
            self.traits().work,
            Work::Model | Work::ModelPerItem | Work::ModelSteps | Work::LookUpModel
        )
    }

    /// Its AI gets what the node reads beside the prompt: a place for it in the prompt
    /// (`{{input}}`) is never filled, and the AI saw the braces.
    pub(crate) fn reads_beside_prompt(&self) -> bool {
        let t = self.traits();
        self.asks_model() && !t.places && t.work != Work::ModelPerItem
    }

    /// Ends in a time of its own making, so a limit means something: a person takes as long
    /// as they take, and a wait as long as it says.
    pub fn takes_time_limit(&self) -> bool {
        !matches!(self.traits().work, Work::Person | Work::Clock)
    }

    /// Modes this app runs itself (`run::run_local` and the memory steps), without a model.
    pub fn is_local(&self) -> bool {
        matches!(self.traits().work, Work::Here | Work::Clock | Work::Request)
    }
}

impl PromptNode {
    /// The table's line for this node: its mode's, with what its own settings change. An
    /// HTTP node that only reads leaves nothing behind. A node with sandbox skills has
    /// Claude run code on what it is given and saves the files that makes in the file
    /// folder: it was on none of the lists, and a canvas from elsewhere saved files with it
    /// unasked (12-24, A7).
    pub fn traits(&self) -> Traits {
        let mut t = self.mode.traits();
        // As a mode of its own was that searched before each answer: the words go to a search
        // service, and the answer is of today and of pages someone else wrote.
        if self.searches_always() {
            t.goes = Goes::OwnPrompt;
            t.outside = true;
            t.steady = false;
            t.prose = false;
            t.sandbox = false;
        }
        if self.mode == NodeMode::Http
            && crate::exec::parse_http(&self.prompt)
                .is_ok_and(|spec| matches!(spec.method.as_str(), "GET" | "HEAD"))
        {
            t.leaves = Leaves::Nothing;
        }
        if self.in_sandbox() {
            t.leaves = Leaves::Files;
            t.steered = true;
            t.prose = false;
        }
        t
    }

    /// Runs in Claude's container with sandbox skills. A mode that cannot (an extraction, an
    /// agent) runs as itself and leaves them out: they took its place, and an extraction
    /// answered in free text (12-24, C4).
    pub fn in_sandbox(&self) -> bool {
        !self.sandbox_skills().is_empty()
    }

    /// The web is searched before each of its answers.
    pub fn searches_always(&self) -> bool {
        self.web_use == WebUse::Always && self.mode.may_look_up()
    }

    /// Its AI may ask for a web search (`autoweb`), or has one made each time.
    pub fn may_look_up(&self) -> bool {
        self.web_use != WebUse::Off && self.mode.may_look_up()
    }

    /// Brings in text someone else wrote.
    pub fn brings_outside_text(&self) -> bool {
        self.traits().outside
    }

    /// Output that depends only on what the node is given.
    pub fn reusable(&self) -> bool {
        self.traits().steady
    }

    /// The sandbox skills it runs with: none in a mode that leaves them out, nor where the
    /// web is searched first (a container run does not carry the search).
    pub fn sandbox_skills(&self) -> &[String] {
        if self.mode.traits().sandbox && !self.searches_always() {
            &self.hosted_skills
        } else {
            &[]
        }
    }

    /// Whether the node's prompt takes its inputs by name (`{{1}}`, `{{제목}}`). Its run
    /// variables go in with them, in one pass: filled before, a value was read again for
    /// inputs.
    pub fn fills_places(&self) -> bool {
        self.mode.traits().places
    }

    /// Running it twice could do a thing twice: write a file, send a message, call a
    /// changing HTTP method, run code, let an agent use its tools, upload the recordings
    /// again, or ask a person again. A memory step writes within the canvas, at once.
    pub fn has_side_effects(&self) -> bool {
        !matches!(self.traits().leaves, Leaves::Nothing | Leaves::Memory)
    }

    /// Acts on this PC or the outside when it runs (writes, sends, runs code or tools), so a
    /// canvas from elsewhere asks once before it does. An approval node only waits; an HTTP
    /// GET is in too, since its address can carry what the canvas read from this PC out.
    pub fn needs_trust(&self) -> bool {
        let t = self.traits();
        (self.has_side_effects() && t.leaves != Leaves::Question) || t.goes == Goes::Anywhere
    }

    /// Where text from outside, steered by whoever wrote it, can do harm: send it out
    /// (HTTP of any method, a GET's address carries data too; a notification; an image
    /// request, which puts the prompt and the inputs in a third-party service's address)
    /// or drive code, tools or a system file.
    pub fn is_taint_sink(&self) -> bool {
        let t = self.traits();
        t.goes == Goes::Anywhere || t.steered
    }

    /// Sends its own prompt (run variables filled in) to a third-party service other than
    /// the chosen AI provider: a search API, or the pages it fetches. Its inputs do not go
    /// along, so only a caller's values hold it.
    pub fn sends_own_prompt_out(&self) -> bool {
        // A video node with no link in its box looks for one in its prompt.
        let named = self.mode == NodeMode::WebVideo && self.video.url.trim().is_empty();
        named || self.traits().goes == Goes::OwnPrompt
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(mode: NodeMode) -> PromptNode {
        let mut n = PromptNode::new(1, "n".into(), "p".into(), true, [0.0, 0.0]);
        n.mode = mode;
        n
    }

    /// Every mode, the unknown one too.
    fn every() -> impl Iterator<Item = NodeMode> {
        NodeMode::ALL.into_iter().chain([NodeMode::Unknown])
    }

    /// The lines of the table agree with themselves: what must follow from one answer
    /// follows, for every mode there is.
    #[test]
    fn every_mode_answers_the_questions_consistently() {
        for mode in every() {
            let t = mode.traits();
            let calls = mode.calls_provider();
            // Only a model call has a model call's options.
            let asks = t.feedback || t.prose || t.pictures || t.skills || t.sandbox;
            assert!(
                calls || !(asks || t.files == CardFiles::ToModel),
                "{mode:?}: options of a call it does not make"
            );
            assert!(
                t.work != Work::Canvas || !t.skills,
                "{mode:?}: the canvas inside has its own"
            );
            // The input scope says what goes with a prompt somewhere: a model, an engine, code.
            assert!(
                !t.scope || mode.asks_model() || matches!(t.work, Work::Engine | Work::Process),
                "{mode:?}: an input scope nothing reads"
            );
            // What an unchanged run hands back must not have done anything.
            assert!(
                !t.steady
                    || (t.leaves == Leaves::Nothing && !t.outside && t.goes != Goes::Anywhere),
                "{mode:?}: reused, though it does something or changes by itself"
            );
            // Prose is one call's answer.
            assert!(!t.prose || t.work == Work::Model, "{mode:?}");
            // Code, tools and what they did are not known beforehand.
            assert!(
                t.leaves != Leaves::Unknown || t.steered || t.work == Work::Canvas,
                "{mode:?}: does unknown things, and outside text is not looked at"
            );
            // Nobody is there to ask inside a sub-canvas.
            assert!(!(t.leaves == Leaves::Question && t.nested), "{mode:?}");
            let n = node(mode);
            assert_eq!(
                n.retry_limit() == 0,
                n.has_side_effects(),
                "{mode:?}: tried again by itself"
            );
            // Text goes out, or something is left: a canvas from elsewhere asks first.
            let acts = t.goes == Goes::Anywhere
                || matches!(
                    t.leaves,
                    Leaves::Files | Leaves::Sent | Leaves::Unknown | Leaves::Upload
                );
            assert_eq!(n.needs_trust(), acts, "{mode:?}");
        }
    }

    /// The modes by what each rule says of them, written out: a change of the table that
    /// moves one shows here.
    #[test]
    fn the_rules_name_the_modes_they_did() {
        use NodeMode as M;
        let which = |f: &dyn Fn(&PromptNode) -> bool| -> Vec<NodeMode> {
            every().filter(|m| f(&node(*m))).collect()
        };
        let sorted = |mut v: Vec<NodeMode>| {
            v.sort_by_key(|m| format!("{m:?}"));
            v
        };
        let is = |f: &dyn Fn(&PromptNode) -> bool, want: &[NodeMode]| {
            assert_eq!(sorted(which(f)), sorted(want.to_vec()));
        };
        is(
            &|n| n.has_side_effects(),
            &[
                M::FileWrite,
                M::SystemWrite,
                M::Notify,
                M::Python,
                M::Agent,
                M::Approve,
                M::Transcribe,
                M::SubCanvas,
                M::Http,
            ],
        );
        is(
            &|n| !n.mode.needs_prompt(),
            &[
                M::Merge,
                M::Transcribe,
                M::Judge,
                M::Approve,
                M::Notify,
                M::Knowledge,
                M::KnowledgeAnswer,
                M::DataProfile,
                M::DataAnswer,
                M::WebVideo,
            ],
        );
        is(
            &|n| n.is_taint_sink(),
            &[
                M::Http,
                M::Notify,
                M::Python,
                M::Agent,
                M::SystemWrite,
                M::Image,
            ],
        );
        is(
            &PromptNode::brings_outside_text,
            &[
                M::WebSearch,
                M::WebAnswer,
                M::WebCrawl,
                M::AiSearch,
                M::Http,
                M::Agent,
                M::SubCanvas,
                M::WebVideo,
            ],
        );
        is(
            &|n| n.sends_own_prompt_out(),
            &[M::WebSearch, M::WebAnswer, M::WebCrawl, M::WebVideo],
        );
        is(
            &|n| n.mode.is_local(),
            &[
                M::MemoryRead,
                M::MemoryWrite,
                M::DataProfile,
                M::Template,
                M::Merge,
                M::Regex,
                M::Wait,
                M::Branch,
                M::FileRead,
                M::FileWrite,
                M::SystemWrite,
                M::Http,
                M::Notify,
            ],
        );
        is(
            &|n| n.mode.is_gate(),
            &[M::Approve, M::Branch, M::Wait, M::Judge],
        );
        is(
            &|n| n.fills_places(),
            &[
                M::FileWrite,
                M::Http,
                M::Template,
                M::Notify,
                M::Knowledge,
                M::KnowledgeAnswer,
                M::Image,
                M::Audio,
            ],
        );
        is(
            &|n| !n.mode.traits().nested,
            &[
                M::Approve,
                M::SystemWrite,
                M::MemoryWrite,
                M::Transcribe,
                M::Unknown,
            ],
        );
        // An answer of the web is asked for again (12-24, A6).
        assert!(!M::WebAnswer.traits().steady && !M::KnowledgeAnswer.traits().steady);
        assert!(M::Summarize.traits().steady && M::Map.traits().steady);
    }

    /// An HTTP node by its method, and a node with sandbox skills: the node's own settings
    /// change its line (12-24, A7).
    #[test]
    fn a_nodes_own_settings_change_its_line() {
        let mut http = node(NodeMode::Http);
        http.prompt = "GET https://example.com".into();
        assert!(!http.has_side_effects() && http.needs_trust() && http.is_taint_sink());
        http.prompt = "POST https://example.com\n\nx".into();
        assert!(http.has_side_effects());
        let mut boxed = node(NodeMode::Normal);
        assert!(!boxed.has_side_effects() && !boxed.needs_trust() && !boxed.is_taint_sink());
        boxed.hosted_skills = vec!["pptx".into()];
        assert!(boxed.in_sandbox());
        assert!(boxed.has_side_effects() && boxed.needs_trust() && boxed.is_taint_sink());
        assert_eq!(boxed.retry_limit(), 0);
        // Left over from another mode, they change nothing.
        boxed.mode = NodeMode::Extract;
        assert!(!boxed.in_sandbox() && !boxed.needs_trust() && boxed.retry_limit() == 2);
    }
}
