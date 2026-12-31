//! The app side of knowledge bases: the embedder a base uses, building its index in the
//! background (counted first, and confirmed when it costs money), the settings section,
//! and the knowledge nodes' jobs.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::gui::OwnUndo as _;
use crate::i18n::t;
use crate::knowledge::{self, HttpEmbedder, KbConfig, Plan};
use crate::llm::{ContextBlock, LlmRequest};
use crate::node::NodeMode;
use crate::run::{JobError, JobKind, JobResult, PendingJob, spawn_job_pub as spawn_job};
use crate::state::App;

/// What a background knowledge job reports.
/// Files that could not be read, shown by name below a base.
const UNREAD_SHOWN: usize = 50;

pub(crate) enum KbMsg {
    Planned(Result<Plan, String>),
    Progress(usize, usize),
    Built(Result<(usize, usize, usize), String>),
}

/// A plan or a build of one base, running in the background.
pub(crate) struct KbJob {
    pub name: String,
    pub rx: mpsc::Receiver<KbMsg>,
    pub cancel: Arc<AtomicBool>,
    pub progress: (usize, usize),
    pub building: bool,
}

/// Default instructions of a knowledge answer node (in Korean on a Korean screen).
pub(crate) const ANSWER_SYSTEM: &str = "참고 자료(번호가 붙은 문서 조각)만 근거로 답하고, 쓴 자료의 번호를 [1]처럼 붙이세요. 자료에 없는 내용이면 없다고 말하세요.";

/// The default instructions for the screen's language, as the mode presets
/// (`Lang::instruction`): they were translated into each language while the presets went
/// in Korean.
pub(crate) fn answer_system(lang: crate::i18n::Lang) -> String {
    lang.instruction(
        ANSWER_SYSTEM,
        "Answer only from the reference material (the numbered document passages), and mark the passages you use like [1]. Say so when the material does not hold the answer.",
        true,
    )
}

impl App {
    /// The base at `i` was renamed from `old` (its field was left): the name is kept
    /// unique and not empty, the nodes that used the old name use the new one, and the
    /// index moves with it. Found by name, a renamed base had "no index yet" and its nodes
    /// failed with "choose a knowledge base".
    pub(crate) fn rename_kb(&mut self, i: usize, old: &str) {
        let lang = self.config.lang;
        let Some(typed) = self
            .config
            .knowledge
            .get(i)
            .map(|k| k.name.trim().to_string())
        else {
            return;
        };
        if typed.is_empty() {
            self.config.knowledge[i].name = old.to_string();
            return;
        }
        // Its build writes the index under the name it started with.
        if typed != old && self.kb_job.as_ref().is_some_and(|j| j.name == old) {
            self.config.knowledge[i].name = old.to_string();
            self.status = t(lang, "색인을 만드는 동안에는 이름을 바꿀 수 없습니다.").to_string();
            return;
        }
        // Case apart is no difference: on Windows "Docs" and "docs" are one index file.
        let taken = |n: &str, kbs: &[KbConfig]| {
            kbs.iter()
                .enumerate()
                .any(|(j, k)| j != i && k.name.to_lowercase() == n.to_lowercase())
        };
        let mut name = typed.clone();
        let mut n = 2;
        while taken(&name, &self.config.knowledge) {
            name = format!("{typed} {n}");
            n += 1;
        }
        self.config.knowledge[i].name = name.clone();
        if name == old {
            return;
        }
        for node in self.nodes.iter_mut().filter(|n| n.knowledge == old) {
            node.knowledge = name.clone();
        }
        // Other canvases, sub-canvas files and undo steps keep the old name: it stays
        // this base's.
        for kb in &mut self.config.knowledge {
            kb.aliases.retain(|a| *a != name && a != old);
        }
        self.config.knowledge[i].aliases.push(old.to_string());
        let others: Vec<&str> = self
            .config
            .knowledge
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, k)| k.name.as_str())
            .collect();
        if let Err(e) = knowledge::rename_index(old, &name, &others) {
            self.status = t(lang, "색인을 새 이름으로 옮기지 못했습니다: {e}")
                .replace("{e}", &crate::i18n::translated(lang, &e));
        }
        self.mark_dirty();
    }

    /// The embedding client of a base: its provider's endpoint and key from the settings.
    pub(crate) fn embedder_for(&self, kb: &KbConfig) -> HttpEmbedder {
        HttpEmbedder {
            provider: kb.provider,
            endpoint: self.config.connection_for(kb.provider).0,
            key: self.key_for(kb.provider),
            model: kb.model(),
            timeout: self.timeout(),
            stop: None,
        }
    }

    /// The bases whose counts are shown, by name. A name being typed counts as the name it
    /// had: each key changed the cache key and loaded every index again on this thread.
    pub(crate) fn kb_count_names(&self) -> Vec<String> {
        let editing = match &self.name_edit {
            Some(("kb", i, old)) => Some((*i, old.as_str())),
            _ => None,
        };
        self.config
            .knowledge
            .iter()
            .enumerate()
            .map(|(i, k)| match editing {
                Some((at, old)) if at == i => old.to_string(),
                _ => k.name.clone(),
            })
            .collect()
    }

    pub(crate) fn kb_named(&self, name: &str) -> Option<&KbConfig> {
        let name = name.trim();
        (!name.is_empty())
            .then(|| {
                let kbs = &self.config.knowledge;
                kbs.iter()
                    .find(|k| k.name == name)
                    .or_else(|| kbs.iter().find(|k| k.aliases.iter().any(|a| a == name)))
            })
            .flatten()
    }

    /// Counts what building the base would embed (step one of "build").
    pub(crate) fn kb_plan(&mut self, name: &str) {
        if self.kb_job.is_some() {
            return;
        }
        let Some(cfg) = self.kb_named(name).cloned() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("kb-plan".to_string())
            .spawn(move || {
                // Its own index, or (made another way) that one for telling "no files left".
                let old = knowledge::known(&cfg).or_else(|| knowledge::load(&cfg.name).ok());
                let _ = tx.send(KbMsg::Planned(knowledge::plan(&cfg, old.as_ref())));
            });
        self.kb_job = Some(KbJob {
            name: name.to_string(),
            rx,
            cancel: Arc::new(AtomicBool::new(false)),
            progress: (0, 0),
            building: false,
        });
        self.kb_plan_shown = None;
    }

    /// Builds the base in the background (step two).
    pub(crate) fn kb_build(&mut self, name: &str) {
        if self.kb_job.is_some() {
            return;
        }
        let Some(cfg) = self.kb_named(name).cloned() else {
            return;
        };
        let mut embedder = self.embedder_for(&cfg);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        embedder.stop = Some(cancel.clone());
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("kb-build".to_string())
            .spawn(move || {
                let progress = {
                    let tx = tx.clone();
                    move |d: usize, n: usize| {
                        let _ = tx.send(KbMsg::Progress(d, n));
                    }
                };
                let out = knowledge::build(&cfg, &embedder, &stop, &progress)
                    .map(|i| (i.files.len(), i.chunks.len(), i.skipped.len()));
                let _ = tx.send(KbMsg::Built(out));
            });
        self.kb_job = Some(KbJob {
            name: name.to_string(),
            rx,
            cancel,
            progress: (0, 0),
            building: true,
        });
        self.kb_plan_shown = None;
    }

    /// The app closes: a build stops where it is and keeps what it has (paid for). A request
    /// on its way is waited for a few seconds only; what was finished before it is on the disk.
    pub(crate) fn end_kb_job(&mut self) {
        let Some(job) = self.kb_job.take().filter(|j| j.building) else {
            return;
        };
        job.cancel.store(true, Ordering::Relaxed);
        let until = Instant::now() + Duration::from_secs(10);
        while let Ok(KbMsg::Progress(..)) = job
            .rx
            .recv_timeout(until.saturating_duration_since(Instant::now()))
        {}
    }

    /// Takes what the knowledge job reported. A free plan goes straight on to building; a
    /// paid one waits for the person.
    pub(crate) fn poll_kb_job(&mut self) {
        let lang = self.config.lang;
        let Some(job) = self.kb_job.as_mut() else {
            return;
        };
        let finished;
        loop {
            match job.rx.try_recv() {
                Ok(KbMsg::Progress(d, n)) => job.progress = (d, n),
                Ok(KbMsg::Planned(plan)) => {
                    finished = Some(plan.map(Some));
                    break;
                }
                Ok(KbMsg::Built(out)) => {
                    finished = Some(out.map(|(f, c, s)| {
                        self.status = t(
                            lang,
                            "지식 묶음 '{name}' 색인 완료: 파일 {f}개 · 조각 {c}개 · 건너뜀 {s}개",
                        )
                        .replace("{name}", &job.name)
                        .replace("{f}", &f.to_string())
                        .replace("{c}", &c.to_string())
                        .replace("{s}", &s.to_string());
                        None
                    }));
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    finished = Some(Err("색인 작업이 멈췄습니다".to_string()));
                    break;
                }
            }
        }
        let name = job.name.clone();
        self.kb_job = None;
        self.seen.kb_counts.clear();
        match finished {
            Some(Ok(Some(plan))) => {
                let paid = self
                    .kb_named(&name)
                    .and_then(|kb| plan.usd(kb))
                    .is_none_or(|usd| usd > 0.0);
                if plan.chunks == 0 || !paid {
                    self.kb_build(&name);
                } else {
                    self.kb_plan_shown = Some((name, plan));
                }
            }
            Some(Err(e)) => {
                self.status = t(lang, "지식 묶음 '{name}': {e}")
                    .replace("{name}", &name)
                    .replace("{e}", &crate::i18n::translated(lang, &e));
            }
            _ => {}
        }
    }

    /// Knowledge nodes: search the base, then (answer mode) let the model answer from the
    /// passages.
    pub(crate) fn spawn_knowledge(&mut self, node_id: usize) {
        let lang = self.config.lang;
        if self.pending.contains_key(&node_id) {
            return;
        }
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id).cloned() else {
            return;
        };
        let Some(kb) = self.kb_named(&node.knowledge).cloned() else {
            self.status = t(
                lang,
                "노드 '{title}': 지식 묶음을 고르세요 (설정 → 지식 묶음)",
            )
            .replace("{title}", &node.title);
            return;
        };
        let answer = node.mode == NodeMode::KnowledgeAnswer;
        let prep = if answer {
            match self.prepare_skills(&node) {
                Ok(prep) => prep,
                Err(e) => {
                    self.status = format!("{}: {e}", node.title);
                    return;
                }
            }
        } else {
            Default::default()
        };
        let inputs = crate::node::direct_inputs(&node, &self.nodes);
        // A `/skill` before the question is not looked for in the documents.
        let spec = prep.prompt.as_deref().unwrap_or(&node.prompt).trim();
        let query = if spec.is_empty() {
            crate::exec::joined(&inputs)
        } else if spec.contains("{{") {
            match crate::exec::render_template_vars(spec, &inputs, &self.active_vars()) {
                Ok(q) => q,
                Err(e) => {
                    self.status = format!("{}: {}", node.title, crate::i18n::translated(lang, &e));
                    return;
                }
            }
        } else {
            spec.to_string()
        };
        let embedder = self.embedder_for(&kb);
        let k = node.knowledge_k.clamp(1, 20) as usize;
        let timeout = self.node_timeout(&node);
        let job: Box<dyn FnOnce() -> JobResult + Send> = if answer {
            let client = self.node_client(&node);
            let mut context = crate::node::ancestor_context(&node, &self.nodes);
            context.extend(node.context.iter().cloned());
            crate::run::push_feedback(&node, &mut context);
            let system = if node.system.trim().is_empty() {
                answer_system(lang)
            } else {
                node.system.clone()
            };
            let system = prep.system(system);
            self.record_skill_uses(node_id, prep.uses);
            let prompt = crate::run::feedback_prompt_on(&node, &query);
            let model_name = self.node_model(&node);
            self.note_model(model_name.clone());
            let (temperature, max_tokens) = (node.temperature, node.max_tokens);
            let effort = node.effort.map(|e| e.key());
            let base = kb.name.clone();
            Box::new(move || {
                let (found, old) = match knowledge::query(&base, &embedder, &query, k) {
                    Ok(found) => found,
                    Err(e) => return JobResult::Error(JobError::Other(e)),
                };
                let note = knowledge::outdated_note(lang, &base, &old);
                context.push(ContextBlock::new(format!("knowledge:{base}"), found));
                let req = LlmRequest::new(prompt, context, model_name)
                    .with_options(temperature, max_tokens, system)
                    .with_effort(effort);
                let answer = crate::llm::full_retrying(&*client, &req).map(|mut out| {
                    if let Some(note) = note {
                        out.text = format!("{}\n\n{note}", out.text.trim_end());
                    }
                    out
                });
                JobResult::from_llm(answer, &req.model)
            })
        } else {
            let base = kb.name.clone();
            Box::new(
                move || match knowledge::query(&base, &embedder, &query, k) {
                    Ok((found, old)) => {
                        let note = knowledge::outdated_note(lang, &base, &old);
                        JobResult::Text(
                            [Some(found), note]
                                .into_iter()
                                .flatten()
                                .collect::<Vec<_>>()
                                .join("\n\n"),
                        )
                    }
                    Err(e) => JobResult::Error(JobError::Other(e)),
                },
            )
        };
        let rx = spawn_job(format!("job-knowledge-{node_id}"), job);
        self.pending.insert(
            node_id,
            PendingJob {
                rx,
                progress: None,
                started: Instant::now(),
                // The lookup, the answer, and a second answer when the first is thought out.
                timeout: timeout.saturating_mul(3),
                kind: JobKind::Exec,
                cancel: None,
            },
        );
        self.status = t(lang, "노드 '{title}' 지식 묶음 '{base}'에서 찾는 중…")
            .replace("{title}", &node.title)
            .replace("{base}", &kb.name);
    }

    /// Settings section: the bases, their folders and embedding model, and building.
    pub(crate) fn knowledge_settings(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        ui.label(crate::theme::section_title(t(lang, "지식 묶음")));
        ui.label(crate::theme::subtle(t(
            lang,
            "내 문서 폴더를 색인해 두면 '지식 검색' 노드와 에이전트가 찾아 씁니다. 글자로 읽는 파일(텍스트·코드·docx·xlsx·pptx·hwpx·PDF)만 넣습니다. 스캔한 PDF처럼 글자가 없는 파일은 건너뜁니다. 이 PC의 Ollama 모델이면 비용이 없습니다.",
        )));
        let mut remove = None;
        let mut pick_for = None;
        let mut act: Option<(&'static str, String)> = None;
        let busy = self
            .kb_job
            .as_ref()
            .map(|j| (j.name.clone(), j.progress, j.building));
        // The counts, not the index: loading it read and parsed every chunk and vector,
        // every frame the section was open.
        let names = self.kb_count_names();
        let counts = self
            .seen
            .kb_counts
            .get(&names.join("\u{1f}"), Duration::from_secs(3), || {
                names.iter().map(|n| knowledge::counts(n)).collect()
            });
        let confirm = self.confirm_remove;
        let mut name_event: Option<(usize, bool, String)> = None;
        let mut arm_remove = None;
        for (i, kb) in self.config.knowledge.iter_mut().enumerate() {
            let mut changed = false;
            egui::CollapsingHeader::new(format!("{} — {}", kb.name, kb.provider.short()))
                .id_salt(("kb", i))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(t(lang, "이름"));
                        let field = ui.add(
                            egui::TextEdit::singleline(&mut kb.name)
                                .id(egui::Id::unique(("kb-name", i)))
                                .desired_width(160.0),
                        );
                        changed |= field.changed();
                        // The rename is carried out when the field is left (see below).
                        if field.gained_focus() {
                            name_event = Some((i, true, kb.name.clone()));
                        } else if field.lost_focus() {
                            name_event = Some((i, false, kb.name.clone()));
                        }
                    });
                    let mut drop = None;
                    for (fi, f) in kb.folders.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            changed |= ui
                                .add(egui::TextEdit::singleline(f).desired_width(280.0))
                                .own_undo()
                                .changed();
                            if ui
                                .small_button("×")
                                .on_hover_text(t(lang, "이 폴더 빼기"))
                                .clicked()
                            {
                                drop = Some(fi);
                            }
                        });
                    }
                    if let Some(fi) = drop {
                        kb.folders.remove(fi);
                        changed = true;
                    }
                    ui.horizontal(|ui| {
                        if ui.button(t(lang, "+ 폴더")).clicked() {
                            pick_for = Some(i);
                        }
                        ui.label(t(lang, "확장자"));
                        changed |= ui
                            .add(
                                egui::TextEdit::singleline(&mut kb.exts)
                                    .desired_width(120.0)
                                    .hint_text(t(lang, "비우면 읽을 수 있는 전부")),
                            )
                            .own_undo()
                            .changed();
                    });
                    ui.horizontal(|ui| {
                        ui.label(t(lang, "임베딩"));
                        egui::ComboBox::from_id_salt(("kb-provider", i))
                            .selected_text(kb.provider.short())
                            .show_ui(ui, |ui| {
                                for p in knowledge::EMBEDDERS {
                                    changed |= ui
                                        .selectable_value(&mut kb.provider, p, p.label(lang))
                                        .changed();
                                }
                            });
                        changed |= ui
                            .add(
                                egui::TextEdit::singleline(&mut kb.model)
                                    .desired_width(160.0)
                                    .hint_text(knowledge::default_model(kb.provider)),
                            )
                            .own_undo()
                            .changed();
                        ui.label(t(lang, "조각"));
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut kb.chunk_chars)
                                    .range(300..=6000)
                                    .suffix(t(lang, "자")),
                            )
                            .changed();
                    });
                    match counts.get(i).and_then(Option::as_ref) {
                        Some((files, chunks, model, unread)) => {
                            ui.label(crate::theme::subtle(
                                t(lang, "색인: 파일 {f}개 · 조각 {c}개 · {model}")
                                    .replace("{f}", &files.to_string())
                                    .replace("{c}", &chunks.to_string())
                                    .replace("{model}", model),
                            ));
                            if !unread.is_empty() {
                                let head = t(lang, "읽지 못한 파일 {n}개")
                                    .replace("{n}", &unread.len().to_string());
                                egui::CollapsingHeader::new(crate::theme::subtle(head))
                                    .id_salt(("kb-unread", i))
                                    .show(ui, |ui| {
                                        for (path, why) in unread.iter().take(UNREAD_SHOWN) {
                                            let why = crate::i18n::translated(lang, why);
                                            let name = crate::attach::file_name(path);
                                            ui.label(crate::theme::subtle(format!(
                                                "{name} — {why}"
                                            )))
                                            .on_hover_text(path);
                                        }
                                        if unread.len() > UNREAD_SHOWN {
                                            let more = unread.len() - UNREAD_SHOWN;
                                            ui.label(crate::theme::subtle(
                                                t(lang, "외 {n}개")
                                                    .replace("{n}", &more.to_string()),
                                            ));
                                        }
                                    });
                            }
                        }
                        None => {
                            ui.label(crate::theme::subtle(t(lang, "아직 색인이 없습니다")));
                        }
                    }
                    ui.horizontal(|ui| match &busy {
                        Some((name, (d, n), building)) if *name == kb.name => {
                            ui.spinner();
                            ui.label(if *building {
                                t(lang, "색인 중 {d}/{n}")
                                    .replace("{d}", &d.to_string())
                                    .replace("{n}", &n.to_string())
                            } else {
                                t(lang, "파일 세는 중…").to_string()
                            });
                            if ui.button(t(lang, "멈추기")).clicked() {
                                act = Some(("stop", kb.name.clone()));
                            }
                        }
                        _ => {
                            if ui
                                .add_enabled(
                                    busy.is_none() && !kb.folders.is_empty(),
                                    egui::Button::new(t(lang, "색인 만들기·갱신")),
                                )
                                .clicked()
                            {
                                act = Some(("plan", kb.name.clone()));
                            }
                            // Twice: a base and its folders go with no undo.
                            let armed = confirm == Some(("kb", i));
                            let label = if armed {
                                "정말 지우기"
                            } else {
                                "묶음 지우기"
                            };
                            if ui.button(t(lang, label)).clicked() {
                                if armed {
                                    remove = Some(i);
                                } else {
                                    arm_remove = Some(i);
                                }
                            }
                        }
                    });
                });
            if changed {
                self.dirty = true;
            }
        }
        if let Some((name, plan)) = self.kb_plan_shown.clone() {
            let kb = self.kb_named(&name).cloned();
            ui.group(|ui| {
                let money = kb
                    .as_ref()
                    .and_then(|kb| plan.usd(kb))
                    .map(|u| format!("${u:.4}"))
                    .unwrap_or_else(|| t(lang, "단가 모름").to_string());
                ui.label(
                    t(lang, "'{name}': 파일 {f}개 중 {c}개를 새로 읽어 조각 {n}개(약 {tok}토큰)를 임베딩합니다. 예상 {money}")
                        .replace("{name}", &name)
                        .replace("{f}", &plan.files.to_string())
                        .replace("{c}", &plan.changed.to_string())
                        .replace("{n}", &plan.chunks.to_string())
                        .replace("{tok}", &plan.tokens.to_string())
                        .replace("{money}", &money),
                );
                ui.horizontal(|ui| {
                    if ui.button(t(lang, "시작")).clicked() {
                        act = Some(("build", name.clone()));
                    }
                    if ui.button(t(lang, "취소")).clicked() {
                        self.kb_plan_shown = None;
                    }
                });
            });
        }
        if ui.button(t(lang, "+ 지식 묶음")).clicked() {
            let mut n = 1;
            while self
                .config
                .knowledge
                .iter()
                .any(|k| k.name == format!("docs{n}"))
            {
                n += 1;
            }
            self.config
                .knowledge
                .push(KbConfig::new(&format!("docs{n}")));
            self.dirty = true;
        }
        // The name left this frame is settled first: a pick or a remove clicked in the
        // same frame works on the name as renamed.
        match name_event {
            Some((i, true, old)) => self.name_edit = Some(("kb", i, old)),
            Some((i, false, _)) => {
                if let Some(("kb", at, old)) = self.name_edit.take()
                    && at == i
                {
                    self.rename_kb(i, &old);
                }
            }
            None => {}
        }
        if let Some(name) = pick_for
            .and_then(|i| self.config.knowledge.get(i))
            .map(|k| k.name.clone())
        {
            self.file_dialogs
                .ask(crate::filedialog::FileFor::KnowledgeDir(name), lang);
        }
        if let Some(i) = arm_remove {
            self.confirm_remove = Some(("kb", i));
        }
        if let Some(i) = remove {
            let gone = self.config.knowledge.remove(i);
            knowledge::remove_index(&gone.name);
            self.seen.kb_counts.clear();
            self.confirm_remove = None;
            self.name_edit = None;
            self.dirty = true;
        }
        match act {
            Some(("plan", name)) => self.kb_plan(&name),
            Some(("build", name)) => self.kb_build(&name),
            Some(("stop", _)) => {
                if let Some(job) = &self.kb_job {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            }
            _ => {}
        }
    }
}
