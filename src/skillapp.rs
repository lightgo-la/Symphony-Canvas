//! The app side of skills: where they are found, which are approved, and what a node's
//! request carries for them.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::i18n::t;
use crate::llm::LlmRequest;
use crate::node::PromptNode;
use crate::skills::{self, Origin, Skill};
use crate::state::App;
use crate::store::Provider;

/// How a skill came to be on a run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillHow {
    /// Set on the node.
    #[default]
    Assigned,
    /// `/name` at the start of the prompt.
    Slash,
    /// The agent turned it on with `activate_skill`.
    Activated,
    /// Run by Claude in its code-execution container.
    Hosted,
}

/// One skill a run used: kept on the node and sent with its telemetry span.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SkillUse {
    pub name: String,
    /// First 12 hex digits of the manifest digest (which version ran).
    pub hash: String,
    #[serde(default, deserialize_with = "crate::store::lenient")]
    pub how: SkillHow,
    #[serde(default)]
    pub truncated: bool,
}

/// What a node's request gets from its skills.
#[derive(Clone, Debug, Default)]
pub struct SkillPrep {
    /// Skill blocks, put before the node's own system text.
    pub system_prefix: String,
    /// The prompt without its `/name`, when the prompt started with a skill command.
    pub prompt: Option<String>,
    pub uses: Vec<SkillUse>,
}

impl SkillPrep {
    /// The system text of the request: skills first (a stable prefix the prompt cache
    /// can reuse across runs), then the node's instructions.
    pub fn system(&self, own: String) -> String {
        match (self.system_prefix.is_empty(), own.trim().is_empty()) {
            (true, _) => own,
            (false, true) => self.system_prefix.clone(),
            (false, false) => format!("{}\n\n{own}", self.system_prefix),
        }
    }
}

/// Context window of a provider's models, in tokens (skills may use a quarter of it).
pub fn context_tokens(p: Provider) -> usize {
    match p {
        Provider::Claude => 200_000,
        Provider::Gemini => 1_000_000,
        Provider::DeepSeek | Provider::Meta => 128_000,
        Provider::Mock => 32_000,
        // What a local request asks for at most (`llm::ollama_num_ctx`).
        Provider::Local => 131_072,
        // Past 272K input tokens a request costs double.
        Provider::OpenAi => 272_000,
        // Evon: 64K context, 62K of it input.
        Provider::Gnani => 62_000,
    }
}

impl App {
    /// The app's own skills folder (next to the save file; a temp folder in tests).
    #[cfg(not(test))]
    pub(crate) fn app_skills_dir() -> Option<PathBuf> {
        crate::store::store_path().and_then(|p| p.parent().map(|d| d.join("skills")))
    }

    /// Tests: one folder per test thread, like the save file, so a skill one test writes
    /// or deletes is never in another test's scan.
    #[cfg(test)]
    pub(crate) fn app_skills_dir() -> Option<PathBuf> {
        crate::store::store_path().map(|p| p.with_extension("skills"))
    }

    /// Folders searched, in priority order.
    pub(crate) fn skill_roots(&self) -> Vec<(PathBuf, Origin)> {
        let mut roots = Vec::new();
        if let Some(dir) = Self::app_skills_dir() {
            roots.push((dir, Origin::App));
        }
        for d in &self.config.skill_dirs {
            if !d.trim().is_empty() {
                roots.push((PathBuf::from(d.trim()), Origin::Custom));
            }
        }
        // The home folders are never read by tests (they hold the person's real skills).
        #[cfg(not(test))]
        if let Some(home) = directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf()) {
            if self.config.skills_agents {
                roots.push((home.join(".agents").join("skills"), Origin::Agents));
            }
            if self.config.skills_claude {
                roots.push((home.join(".claude").join("skills"), Origin::Claude));
            }
        }
        roots
    }

    /// Reads the skill folders again.
    pub(crate) fn rescan_skills(&mut self) {
        let (found, notes) = skills::discover(&self.skill_roots());
        self.skills = found;
        self.skill_notes = notes;
        self.skills_loaded = true;
    }

    pub(crate) fn ensure_skills(&mut self) {
        if !self.skills_loaded {
            self.rescan_skills();
        }
    }

    /// Every known skill: folders first, then those MCP servers offer.
    pub(crate) fn all_skills(&self) -> impl Iterator<Item = &Skill> {
        self.skills.iter().chain(self.mcp_skills.iter())
    }

    pub(crate) fn skill_named(&self, name: &str) -> Option<&Skill> {
        // Names can repeat across a folder and servers: an approved one wins.
        self.all_skills()
            .find(|s| s.name == name && self.skill_approved(s))
            .or_else(|| self.all_skills().find(|s| s.name == name))
    }

    /// The skill with this name at this place (folder path or `mcp:server`).
    pub(crate) fn skill_at(&self, name: &str, location: &str) -> Option<&Skill> {
        self.all_skills()
            .find(|s| s.name == name && s.location() == location)
    }

    pub(crate) fn skill_approved(&self, skill: &Skill) -> bool {
        skills::is_approved(&self.config.skill_approvals, skill) && !skill.body.is_empty()
    }

    /// An approved skill that can sit on a node, or why not.
    pub(crate) fn node_skill(&self, name: &str) -> Result<&Skill, String> {
        let lang = self.config.lang;
        let skill = self
            .skill_named(name)
            .ok_or_else(|| t(lang, "스킬 '{name}'을 찾을 수 없습니다").replace("{name}", name))?;
        if let Some(p) = &skill.problem {
            return Err(format!("{name}: {p}"));
        }
        if !self.skill_approved(skill) {
            return Err(t(
                lang,
                "스킬 '{name}'이 승인되지 않았거나 승인 뒤에 바뀌었습니다. 설정 → 스킬에서 승인하세요",
            )
            .replace("{name}", name));
        }
        if skill.needs.scripts {
            return Err(t(
                lang,
                "스킬 '{name}'은 스크립트를 실행해야 해서 노드에 붙일 수 없습니다 (Claude 샌드박스 스킬로 쓰세요)",
            )
            .replace("{name}", name));
        }
        if skill.needs.other_product {
            return Err(t(lang, "스킬 '{name}'은 다른 제품용입니다 ({compat})")
                .replace("{name}", name)
                .replace("{compat}", &skill.compatibility));
        }
        Ok(skill)
    }

    /// The skills a node's run carries: its own, plus a `/name` command at the start of its
    /// prompt. They share a quarter of the provider's context window.
    pub(crate) fn prepare_skills(&self, node: &PromptNode) -> Result<SkillPrep, String> {
        prepare_skills_from(
            node,
            node.provider.unwrap_or(self.config.provider),
            &|name| self.node_skill(name),
            &|name| self.skill_named(name),
        )
    }

    /// Every skill by its name, or why it cannot sit on a node: for a sub-canvas, whose
    /// nodes run away from the app.
    pub(crate) fn skills_by_name(&self) -> HashMap<String, Result<Skill, String>> {
        self.all_skills()
            .map(|s| (s.name.clone(), self.node_skill(&s.name).cloned()))
            .collect()
    }
}

/// `App::prepare_skills` with the app's skills looked up by `usable` (one a node may have,
/// or why not) and `named`.
pub(crate) fn prepare_skills_from<'a>(
    node: &PromptNode,
    provider: Provider,
    usable: &dyn Fn(&str) -> Result<&'a Skill, String>,
    named: &dyn Fn(&str) -> Option<&'a Skill>,
) -> Result<SkillPrep, String> {
    let mut picked: Vec<(&Skill, SkillHow, Option<String>)> = Vec::new();
    for name in &node.skills {
        picked.push((usable(name)?, SkillHow::Assigned, None));
    }
    let mut prep = SkillPrep::default();
    if let Some((name, args)) = skills::slash(&node.prompt) {
        let found = named(&name).is_some_and(|s| s.user_invocable);
        if found {
            let skill = usable(&name)?;
            if !picked.iter().any(|(s, _, _)| s.name == skill.name) {
                picked.push((skill, SkillHow::Slash, Some(args.clone())));
            }
            prep.prompt = Some(if args.trim().is_empty() {
                "Follow the skill's instructions.".to_string()
            } else {
                args
            });
        }
    }
    if picked.is_empty() {
        return Ok(prep);
    }
    let each = (context_tokens(provider) / 4 / picked.len()).max(500);
    let mut blocks = Vec::new();
    for (skill, how, args) in picked {
        let body = match &args {
            Some(a) => skills::substitute(&skill.body, a, &skill.arguments),
            None => skill.body.clone(),
        };
        let (block, truncated) = skills::prompt_block(skill, &body, each);
        blocks.push(block);
        prep.uses.push(SkillUse {
            name: skill.name.clone(),
            hash: skill.hash.chars().take(12).collect(),
            how,
            truncated,
        });
    }
    prep.system_prefix = format!(
        "The person attached these skills to this step. Follow their instructions.\n{}",
        blocks.join("\n")
    );
    Ok(prep)
}

impl App {
    /// Skills an agent node may switch on itself: approved, meant for models, not already on it.
    pub(crate) fn offered_skills(&self, node: &PromptNode) -> Vec<Skill> {
        self.skills_for_agents()
            .into_iter()
            .filter(|s| !node.skills.contains(&s.name))
            .collect()
    }

    /// The approved skills any agent may turn on.
    pub(crate) fn skills_for_agents(&self) -> Vec<Skill> {
        self.all_skills()
            .filter(|s| s.offered_to_models() && self.skill_approved(s))
            .cloned()
            .collect()
    }

    /// Approves the first skill of that name (see `approve_skill_at` for an exact one).
    pub(crate) fn approve_skill(&mut self, name: &str) {
        let location = self
            .all_skills()
            .find(|s| s.name == name)
            .map(Skill::location);
        if let Some(location) = location {
            self.approve_skill_at(name, &location);
        }
    }

    /// Approves this skill, at this place, as it is now (every file's digest).
    pub(crate) fn approve_skill_at(&mut self, name: &str, location: &str) {
        let Some(skill) = self.skill_at(name, location).cloned() else {
            return;
        };
        self.config
            .skill_approvals
            .retain(|a| !(a.name == skill.name && a.location == skill.location()));
        self.config
            .skill_approvals
            .push(skills::approval_for(&skill));
        self.mark_dirty();
    }

    pub(crate) fn revoke_skill_at(&mut self, name: &str, location: &str) {
        self.config
            .skill_approvals
            .retain(|a| !(a.name == name && a.location == location));
        self.mark_dirty();
    }

    /// Keeps what a run used on the node.
    pub(crate) fn record_skill_uses(&mut self, node_id: usize, uses: Vec<SkillUse>) {
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == node_id) {
            n.last_skills = uses;
        }
    }
}

/// What a background skill job is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkillJob {
    /// Writing a skill draft from a judged result.
    Draft(usize),
    /// Measuring how often a skill is switched on (its name, the model asked).
    Trigger(String, String),
    /// Uploading a skill to Claude (name, local digest).
    Upload(String, String),
}

/// Instructions that turn a coordinator skill into a canvas.
const SPREAD_SKILL: &str = "\n- The description is a skill's procedure. This canvas runs nodes, not sub-agents: \
turn every sub-agent or parallel worker into its own node (they read the same input), every note \
or file handed on into a link, every review step into a judge node (mode judge, criteria in its \
prompt), and the final writer into one node at the end that reads the others. Each prompt must be \
complete on its own; leave out steps that need tools this canvas lacks.";

impl App {
    /// S5: designs a canvas from a skill's procedure (the blueprint does the planning).
    pub(crate) fn spread_skill(&mut self, name: &str) {
        let lang = self.config.lang;
        let body = match self.skill_named(name) {
            Some(s) if self.skill_approved(s) && !s.needs.scripts && !s.needs.other_product => {
                s.body.clone()
            }
            _ => {
                self.blueprint_status = t(lang, "스킬 '{name}'은 승인된 지침형 스킬이어야 합니다.")
                    .replace("{name}", name);
                return;
            }
        };
        self.blueprint_text = format!("Skill \"{name}\":\n{body}");
        self.blueprint_extra = SPREAD_SKILL.to_string();
        if self.blueprint_job.is_none() {
            (self.blueprint_ai, self.blueprint_count) = (None, None);
            self.blueprint_joins.clear();
        }
        self.blueprint_open = true;
        self.spawn_blueprint();
    }

    /// S7: saves the selected nodes (or the whole canvas) as a skill: a SKILL.md that
    /// describes the pipeline, and the canvas itself in `assets/canvas.json`.
    /// Also returns the nodes and variables in it that seem to hold a key.
    pub(crate) fn export_canvas_skill(
        &mut self,
        title: &str,
    ) -> Result<(PathBuf, Vec<String>), String> {
        let lang = self.config.lang;
        let picked: Vec<PromptNode> = if self.selected.is_empty() {
            self.nodes.clone()
        } else {
            self.nodes
                .iter()
                .filter(|n| self.selected.contains(&n.id))
                .cloned()
                .collect()
        };
        if picked.is_empty() {
            return Err(t(lang, "내보낼 노드가 없습니다.").to_string());
        }
        let ids: Vec<usize> = picked.iter().map(|n| n.id).collect();
        let mut nodes: Vec<PromptNode> = picked
            .into_iter()
            .map(|mut n| {
                n.inputs.retain(|i| ids.contains(i));
                n.prune_branches();
                n.output.clear();
                n.prev_output = None;
                n.output_edited = false;
                n.kept_edit = None;
                n.said = None;
                n
            })
            .collect();
        let (x0, y0) = nodes.iter().fold((f32::MAX, f32::MAX), |(x, y), n| {
            (x.min(n.pos[0]), y.min(n.pos[1]))
        });
        for n in &mut nodes {
            n.pos = [n.pos[0] - x0 + 40.0, n.pos[1] - y0 + 40.0];
        }
        let order = crate::node::topo_order(&nodes, &ids);
        let steps: Vec<String> = order
            .iter()
            .filter_map(|id| nodes.iter().find(|n| n.id == *id))
            .enumerate()
            .map(|(i, n)| {
                let inputs: Vec<String> = n
                    .inputs
                    .iter()
                    .filter_map(|s| nodes.iter().find(|m| m.id == *s).map(|m| m.title.clone()))
                    .collect();
                let prompt: String = n.prompt.chars().take(300).collect();
                format!(
                    "{}. **{}** ({}){} — {}",
                    i + 1,
                    n.title,
                    crate::blueprint::mode_name_of(n),
                    if inputs.is_empty() {
                        String::new()
                    } else {
                        format!(", reads: {}", inputs.join(", "))
                    },
                    prompt.replace('\n', " ")
                )
            })
            .collect();
        // What the steps read besides each other goes along: the variables they name, and
        // the tables and notes linked to them. Without those the saved canvas stopped at the
        // first `{{var.…}}` and answered without its table.
        let linked: std::collections::HashSet<usize> =
            nodes.iter().flat_map(|n| &n.note_inputs).copied().collect();
        let notes: Vec<_> = self
            .notes
            .iter()
            .filter(|n| linked.contains(&n.id))
            .cloned()
            .collect();
        let named = |name: &str| {
            let texts = nodes.iter().flat_map(|n| [&n.prompt, &n.system]);
            let mut holes = texts.flat_map(|text| text.split("{{").skip(1));
            holes.any(|rest| {
                let hole = rest.split_once("}}").map(|(hole, _)| hole.trim());
                let var = hole.and_then(|h| h.strip_prefix("var."));
                var.is_some_and(|var| var.trim() == name.trim())
            })
        };
        let vars: Vec<_> = self
            .vars
            .iter()
            .filter(|v| named(&v.name))
            .cloned()
            .collect();
        let asked: Vec<String> = vars.iter().map(|v| v.name.clone()).collect();
        let doc = crate::store::StoredDoc {
            next_id: ids.iter().max().map_or(1, |m| m + 1),
            nodes,
            notes,
            vars,
            ..Default::default()
        }
        .for_sharing();
        let name = skills::slugify(title);
        let description = format!(
            "Symphony Canvas pipeline '{}' in {} steps. Use it when the task is: {}",
            title.trim(),
            steps.len(),
            steps
                .first()
                .map(|s| s.chars().take(300).collect::<String>())
                .unwrap_or_default()
        );
        let description: String = description.chars().take(1000).collect();
        let fill = if asked.is_empty() {
            String::new()
        } else {
            format!(
                "Fill in first (`{{{{var.name}}}}` in the steps): {}.\n\n",
                asked.join(", ")
            )
        };
        let body = format!(
            "# {}\n\nRun these steps in order; each step reads the outputs named after \"reads\".\n\n{}\n\n\
             {fill}In Symphony Canvas, import this skill and add it as a sub-canvas node: `assets/canvas.json`.",
            title.trim(),
            steps.join("\n")
        );
        let md = skills::skill_md(
            &name,
            &description,
            &[("symphony-canvas", "1".to_string())],
            &body,
        );
        let root = Self::app_skills_dir().ok_or("스킬 폴더를 정할 수 없습니다")?;
        let dir =
            skills::write_skill(&root, &name, &md, &[("assets/canvas.json", doc.to_json()?)])?;
        self.rescan_skills();
        // Made here from the person's own canvas: approved as written.
        if let Some(made) = self
            .skills
            .iter()
            .find(|s| s.dir.as_deref() == Some(dir.as_path()))
            .cloned()
        {
            self.approve_skill(&made.name);
        }
        // What the person typed goes as it is: a key in it is told, as for an exported file.
        Ok((dir, crate::store::holds_credentials(&doc)))
    }

    /// S7: adds a sub-canvas node that runs a canvas skill.
    pub(crate) fn add_skill_canvas(&mut self, name: &str) -> bool {
        let lang = self.config.lang;
        let Some(skill) = self.skill_named(name).cloned() else {
            return false;
        };
        let Some(file) = skill.canvas_file().filter(|_| self.skill_approved(&skill)) else {
            self.status =
                t(lang, "승인된 캔버스 스킬만 하위 캔버스로 넣을 수 있습니다.").to_string();
            return false;
        };
        let id = self.next_id;
        self.add_node(skill.name.clone(), format!("\"{}\"", file.display()), true);
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
            n.mode = crate::node::NodeMode::SubCanvas;
        }
        self.selected = [id].into_iter().collect();
        true
    }

    /// S8: runs the node with and without its skills side by side and lets a judge score
    /// them; the criteria come from the first skill's `evals.json` when it has one.
    pub(crate) fn compare_skill(&mut self, id: usize) {
        let lang = self.config.lang;
        let Some(src) = self.nodes.iter().find(|n| n.id == id).cloned() else {
            return;
        };
        if self.batch.is_active() {
            self.status = t(lang, "실행 중인 일괄 작업이 끝난 뒤 다시 시도하세요.").to_string();
            return;
        }
        let Some(first) = src.skills.first().cloned() else {
            self.status = t(lang, "스킬 A/B는 스킬이 붙은 노드에서만 할 수 있습니다.").to_string();
            return;
        };
        if let Err(e) = self.prepare_skills(&src) {
            self.status = e;
            return;
        }
        if self.held_for_blanks(&[id]) {
            return;
        }
        let criteria = self
            .skill_named(&first)
            .map(skills::read_evals)
            .unwrap_or_default()
            .into_iter()
            .flat_map(|c| c.assertions)
            .take(8)
            .collect::<Vec<_>>();
        self.push_undo();
        let size = src.canvas_size(self.zoom);
        let row_y = src.pos[1] + size[1] + 60.0;
        let mut without = src.cloned_with_id(self.next_id, [src.pos[0], row_y]);
        self.next_id += 1;
        without.title = t(lang, "{} · 스킬 없음").replace("{}", &src.title);
        without.skills.clear();
        let mut with = src.cloned_with_id(self.next_id, [src.pos[0] + size[0] + 30.0, row_y]);
        self.next_id += 1;
        with.title = t(lang, "{} · 스킬 있음").replace("{}", &src.title);
        let mut judge = PromptNode::new(
            self.next_id,
            t(lang, "{} · 스킬 평가").replace("{}", &src.title),
            if criteria.is_empty() {
                t(lang, "과제 달성, 정확성, 명료성").to_string()
            } else {
                criteria.join("\n")
            },
            true,
            [src.pos[0], row_y + size[1] + 60.0],
        );
        self.next_id += 1;
        judge.mode = crate::node::NodeMode::Judge;
        judge.inputs = vec![without.id, with.id];
        let ids = vec![without.id, with.id, judge.id];
        self.skill_ab.push((judge.id, without.id, with.id, first));
        self.nodes.push(without);
        self.nodes.push(with);
        self.nodes.push(judge);
        self.selected = ids.iter().copied().collect();
        self.mark_dirty();
        self.start_batch(ids, crate::state::BatchScope::Compare, 0, 0);
    }

    /// After a comparison batch: the skill A/B result in words, plus `benchmark.json` in the
    /// skill's workspace (with/without mean score, tokens, seconds, delta).
    pub(crate) fn finish_skill_ab(&mut self) -> Option<String> {
        let lang = self.config.lang;
        let runs = std::mem::take(&mut self.skill_ab);
        let mut lines = Vec::new();
        for (judge, without, with, skill) in runs {
            let node = |id: usize| self.nodes.iter().find(|n| n.id == id);
            let (Some(j), Some(a), Some(b)) = (node(judge), node(without), node(with)) else {
                continue;
            };
            let verdict = crate::exec::json_value(&j.output);
            let score_of = |title: &str| -> Option<f64> {
                verdict.as_ref()?["scores"]
                    .as_array()?
                    .iter()
                    .find(|s| s["title"] == title)?["score"]
                    .as_f64()
            };
            let (sa, sb) = (score_of(&a.title), score_of(&b.title));
            let tokens = |n: &PromptNode| n.last_usage.map(|u| u.prompt() + u.output);
            let bench = serde_json::json!({
                "skill_name": skill,
                "with_skill": {"score": sb, "tokens": tokens(b), "time_seconds": b.last_secs},
                "without_skill": {"score": sa, "tokens": tokens(a), "time_seconds": a.last_secs},
                "delta": {"score": sb.zip(sa).map(|(x, y)| x - y)},
            });
            if let Some(root) = Self::app_skills_dir()
                .and_then(|d| d.parent().map(|p| p.join("skill-workspaces").join(&skill)))
            {
                let mut n = 1;
                while root.join(format!("iteration-{n}")).exists() {
                    n += 1;
                }
                let dir = root.join(format!("iteration-{n}"));
                if std::fs::create_dir_all(&dir).is_ok() {
                    let _ = std::fs::write(
                        dir.join("benchmark.json"),
                        serde_json::to_string_pretty(&bench).unwrap_or_default(),
                    );
                }
            }
            lines.push(match (sa, sb) {
                (Some(x), Some(y)) => t(
                    lang,
                    "스킬 '{skill}': 있음 {with}점 · 없음 {without}점 (차이 {delta:+})",
                )
                .replace("{skill}", &skill)
                .replace("{with}", &format!("{y:.1}"))
                .replace("{without}", &format!("{x:.1}"))
                .replace("{delta:+}", &format!("{:+.1}", y - x)),
                _ => t(lang, "스킬 '{skill}': 평가 점수를 읽지 못했습니다")
                    .replace("{skill}", &skill),
            });
        }
        (!lines.is_empty()).then(|| lines.join(" · "))
    }

    /// S13: drafts a skill from a judge node's winner (unapproved until the person approves).
    pub(crate) fn spawn_skill_draft(&mut self, judge_id: usize) {
        let lang = self.config.lang;
        if self.skill_job.is_some() {
            self.status = t(lang, "다른 스킬 작업이 진행 중입니다.").to_string();
            return;
        }
        let Some(judge) = self.nodes.iter().find(|n| n.id == judge_id).cloned() else {
            return;
        };
        let Some(v) = crate::exec::json_value(&judge.output) else {
            self.status = t(lang, "먼저 평가 노드를 실행하세요.").to_string();
            return;
        };
        let winner_title = v["winner_title"].as_str().unwrap_or("").to_string();
        let best = v["best_output"].as_str().unwrap_or("").to_string();
        let task = self
            .nodes
            .iter()
            .find(|n| judge.inputs.contains(&n.id) && n.title == winner_title)
            .map(|n| n.prompt.clone())
            .unwrap_or_default();
        let schema = serde_json::json!({
            "type": "object",
            "properties": {
                "name": {"type": "string"},
                "description": {"type": "string"},
                "instructions": {"type": "string"},
                "assertions": {"type": "array", "items": {"type": "string"}}
            },
            "required": ["name", "description", "instructions", "assertions"],
            "additionalProperties": false
        });
        let prompt = format!(
            "Write an Agent Skill that makes answers to tasks like this one as good as the best answer below.\n\
             Generalize: do not copy facts of this answer, write the method and the reasons. Keep it short.\n\
             name: lowercase-hyphen, at most 40 chars. description: when to use it, at most 600 chars.\n\
             instructions: Markdown with # headings. assertions: 3-6 checkable statements about a good answer.\n\n\
             Task:\n{task}\n\nJudging criteria:\n{}\n\nBest answer:\n{best}",
            judge.prompt
        );
        let provider = self.node_provider(&judge);
        let model = self.node_model(&judge);
        let sent = crate::estimate::rough_tokens(&prompt);
        if let Some(over) =
            self.call_over_limit(provider, &model, sent, crate::estimate::OUTPUT_GUESS)
        {
            self.status = over;
            return;
        }
        let client = self.client_for(provider);
        let req = LlmRequest::new(prompt, vec![], model).with_schema(schema);
        let root = Self::app_skills_dir();
        let rx = crate::run::spawn_job_pub("job-skill-draft".to_string(), move || {
            let out = match crate::llm::full_retrying(&*client, &req) {
                Ok(out) => out,
                Err(e) => return crate::run::JobResult::Error(crate::run::JobError::from(e)),
            };
            // Paid for, usable or not.
            let failed = |e: crate::run::JobError| {
                crate::run::JobResult::Error(match out.usage {
                    Some(u) => crate::run::JobError::Spent(Box::new(e), u),
                    None => e,
                })
            };
            let Some(v) = crate::exec::json_value(&out.text) else {
                return failed(crate::run::JobError::Parse("초안 JSON이 없습니다".into()));
            };
            let name = skills::slugify(v["name"].as_str().unwrap_or("draft"));
            let md = skills::skill_md(
                &name,
                v["description"].as_str().unwrap_or(""),
                &[("symphony-draft", "1".to_string())],
                v["instructions"].as_str().unwrap_or(""),
            );
            let assertions: Vec<String> = v["assertions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| a.as_str().map(str::to_string))
                .collect();
            let evals = serde_json::json!({"skill_name": name, "evals": [
                {"id": 1, "prompt": task, "expected_output": "", "assertions": assertions}
            ]});
            let Some(root) = root else {
                return failed(crate::run::JobError::Other("스킬 폴더 없음".into()));
            };
            match skills::write_skill(
                &root,
                &name,
                &md,
                &[(
                    "evals/evals.json",
                    serde_json::to_string_pretty(&evals).unwrap_or_default(),
                )],
            ) {
                Ok(dir) => crate::run::JobResult::Llm {
                    text: dir.display().to_string(),
                    usage: out.usage,
                    model: req.model.clone(),
                },
                Err(e) => failed(crate::run::JobError::Other(e)),
            }
        });
        self.skill_job = Some((
            crate::run::PendingJob::simple(rx, self.timeout()),
            SkillJob::Draft(judge_id),
        ));
        self.status = t(lang, "스킬 초안을 만드는 중…").to_string();
    }

    /// Polls the background skill job.
    pub(crate) fn poll_skill_job(&mut self) {
        let lang = self.config.lang;
        let Some((job, kind)) = self.skill_job.take() else {
            return;
        };
        let result = match job.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) if job.started.elapsed() <= job.timeout => {
                self.skill_job = Some((job, kind));
                return;
            }
            Err(_) => crate::run::JobResult::Error(crate::run::JobError::Timeout),
        };
        // What a draft cost is on the judge it was drawn from.
        if let SkillJob::Draft(judge) = &kind {
            let spent = match &result {
                crate::run::JobResult::Llm { usage, .. } => *usage,
                crate::run::JobResult::Error(e) => e.billed(),
                _ => None,
            };
            let model = self.nodes.iter().find(|n| n.id == *judge);
            if let (Some(u), Some(model)) = (spent, model.map(|n| self.node_model(n))) {
                let cost = crate::pricing::cost(&model, &u, chrono::Utc::now());
                self.add_node_spend(*judge, u, cost);
            }
        }
        // What a trigger check cost, finished or not, is said with its result.
        let mut cost = String::new();
        if let SkillJob::Trigger(_, model) = &kind {
            let spent = match &result {
                crate::run::JobResult::Llm { usage, .. } => *usage,
                crate::run::JobResult::Error(e) => e.billed(),
                _ => None,
            };
            if let Some(u) = spent.filter(|u| u.calls > 0) {
                let usd = crate::pricing::cost(model, &u, chrono::Utc::now());
                cost = format!(
                    " · {} · {}",
                    crate::pricing::format_tokens(&u),
                    crate::pricing::format_cost(usd)
                );
            }
        }
        let text = match result {
            crate::run::JobResult::Text(t)
            | crate::run::JobResult::Llm { text: t, .. }
            | crate::run::JobResult::Priced { text: t, .. } => Ok(t),
            crate::run::JobResult::Error(e) => Err(e.display(lang)),
        };
        match (kind, text) {
            (SkillJob::Draft(_), Ok(dir)) => {
                self.rescan_skills();
                self.skill_report =
                    t(lang, "스킬 초안을 저장했습니다(승인 전): {dir}").replace("{dir}", &dir);
            }
            (SkillJob::Trigger(name, _), Ok(report)) => {
                self.skill_report = t(lang, "트리거 평가 '{name}': {report}")
                    .replace("{name}", &name)
                    .replace("{report}", &crate::i18n::translated(lang, &report));
            }
            (SkillJob::Upload(name, hash), Ok(skill_id)) => {
                self.config.skill_uploads.retain(|u| u.name != name);
                self.config.skill_uploads.push(crate::store::SkillUpload {
                    name: name.clone(),
                    hash,
                    skill_id: skill_id.clone(),
                });
                self.mark_dirty();
                self.skill_report = t(lang, "Claude에 올렸습니다: {name} → {id}")
                    .replace("{name}", &name)
                    .replace("{id}", &skill_id);
            }
            (_, Err(e)) => {
                self.skill_report = t(lang, "스킬 작업 실패: {e}").replace("{e}", &e);
            }
        }
        self.skill_report.push_str(&cost);
        self.status = self.skill_report.clone();
    }

    /// Whether a trigger check runs, and with `stop` tells it to end: the call out now is the
    /// last, and what was paid is still told.
    pub(crate) fn trigger_check(&self, stop: bool) -> bool {
        let Some((job, SkillJob::Trigger(..))) = &self.skill_job else {
            return false;
        };
        if stop && let Some(flag) = &job.cancel {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        true
    }
}

impl App {
    /// Skills the canvas server offers: the app folder's approved, problem-free skills.
    fn served_skills(&self) -> Vec<Skill> {
        self.skills
            .iter()
            .filter(|s| s.origin == Origin::App && self.skill_approved(s))
            .cloned()
            .collect()
    }

    /// S10: one Skills-extension method for the canvas MCP server, as a JSON result.
    pub(crate) fn serve_skill_method(
        &self,
        method: &str,
        params: &serde_json::Value,
    ) -> Result<String, String> {
        let served = self.served_skills();
        let cached = |mut v: serde_json::Value| {
            v["ttlMs"] = 300_000.into();
            v["cacheScope"] = "public".into();
            v
        };
        let result = match method {
            "skills/list" => cached(serde_json::json!({
                "skills": served.iter().filter_map(|s| skills::mcp_entry(s).ok()).collect::<Vec<_>>()
            })),
            "skills/get" => {
                let uri = params["uri"].as_str().unwrap_or("");
                let skill = served
                    .iter()
                    .find(|s| s.uri("SKILL.md") == uri)
                    .ok_or_else(|| format!("Unknown skill: {uri}"))?;
                cached(serde_json::json!({"skill": skills::mcp_entry(skill)?}))
            }
            "resources/list" => serde_json::json!({
                "resources": served
                    .iter()
                    .flat_map(|s| s.files.iter().map(move |f| serde_json::json!({
                        "uri": s.uri(&f.rel),
                        "name": format!("{}/{}", s.name, f.rel),
                    })))
                    .collect::<Vec<_>>()
            }),
            _ => skills::mcp_read(&served, params["uri"].as_str().unwrap_or(""))?,
        };
        serde_json::to_string(&result).map_err(|e| e.to_string())
    }

    /// Approves a skill; one from an MCP server then has its SKILL.md read and checked
    /// against the approved manifest (nothing is read before approval).
    pub(crate) fn approve_and_fetch(&mut self, name: &str, location: &str) {
        self.approve_skill_at(name, location);
        self.fetch_mcp_skill(name, location, false);
    }

    /// Reads again the skills of server `server` that are approved as they are now: a new
    /// connection knows their names only, and they showed as approved but did not run.
    pub(crate) fn read_approved_skills(&mut self, server: &str) {
        let from = Origin::Mcp(server.to_string());
        let approvals = &self.config.skill_approvals;
        let again: Vec<(String, String)> = self
            .mcp_skills
            .iter()
            .filter(|s| s.origin == from && s.body.is_empty() && skills::is_approved(approvals, s))
            .map(|s| (s.name.clone(), s.location()))
            .collect();
        for (name, location) in again {
            self.fetch_mcp_skill(&name, &location, true);
        }
    }

    /// `again`: approved before; only read after a new connection.
    fn fetch_mcp_skill(&mut self, name: &str, location: &str, again: bool) {
        let Some(skill) = self
            .mcp_skills
            .iter()
            .find(|s| s.name == name && s.location() == location)
            .cloned()
        else {
            return;
        };
        let Origin::Mcp(server) = &skill.origin else {
            return;
        };
        let Some(client) = self.mcp.get(server) else {
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let uri = skill.uri("SKILL.md");
        let timeout = self.mcp_timeout();
        let owned = (name.to_string(), location.to_string());
        let _ = std::thread::Builder::new()
            .name("mcp-skill-fetch".to_string())
            .spawn(move || {
                let got = client
                    .read_resource(&uri, timeout)
                    .map_err(|e| e.to_string());
                let _ = tx.send((owned, again, got));
            });
        self.mcp_skill_fetch.push(rx);
    }

    pub(crate) fn poll_mcp_skill_fetch(&mut self) {
        let lang = self.config.lang;
        let mut keep = Vec::new();
        for rx in std::mem::take(&mut self.mcp_skill_fetch) {
            match rx.try_recv() {
                // Not read this time (the server is slow, the line went): the approval holds,
                // and the next connection reads it.
                Ok(((name, _), true, Err(e))) => {
                    self.skill_report = t(lang, "서버 스킬 '{name}'을 쓸 수 없습니다: {e}")
                        .replace("{name}", &name)
                        .replace("{e}", &e);
                }
                Ok(((name, location), again, got)) => {
                    let outcome = got.and_then(|text| {
                        let skill = self
                            .mcp_skills
                            .iter_mut()
                            .find(|s| s.name == name && s.location() == location)
                            .ok_or_else(|| "server skill is gone".to_string())?;
                        skills::accept_mcp_body(skill, &text)
                    });
                    self.skill_report = match outcome {
                        Ok(()) if again => continue,
                        Ok(()) => {
                            t(lang, "서버 스킬 '{name}'을 읽었습니다.").replace("{name}", &name)
                        }
                        Err(e) => {
                            self.revoke_skill_at(&name, &location);
                            t(lang, "서버 스킬 '{name}'을 쓸 수 없습니다: {e}")
                                .replace("{name}", &name)
                                .replace("{e}", &e)
                        }
                    };
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => keep.push(rx),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            }
        }
        self.mcp_skill_fetch = keep;
    }

    /// S9: how often the models switch a skill on for its `eval_queries.json` (3 runs each).
    pub(crate) fn spawn_trigger_eval(&mut self, name: &str) {
        let lang = self.config.lang;
        if self.skill_job.is_some() {
            self.skill_report = t(lang, "다른 스킬 작업이 진행 중입니다.").to_string();
            return;
        }
        let Some(target) = self.skill_named(name).cloned() else {
            return;
        };
        let queries = skills::read_trigger_queries(&target);
        if queries.is_empty() {
            self.skill_report = t(
                lang,
                "트리거 평가에는 evals/eval_queries.json([{query, should_trigger}])이 필요합니다.",
            )
            .to_string();
            return;
        }
        let client = self.build_client();
        if !client.supports_tools() {
            self.skill_report = t(
                lang,
                "트리거 평가는 네이티브 도구 호출이 되는 공급자(Claude·Gemini·DeepSeek)에서만 됩니다.",
            )
            .to_string();
            return;
        }
        let mut offered: Vec<Skill> = self
            .all_skills()
            .filter(|s| s.offered_to_models() && self.skill_approved(s))
            .cloned()
            .collect();
        if !offered.iter().any(|s| s.name == target.name) {
            offered.push(target.clone());
        }
        let model = self.config.model.clone();
        // Three paid calls for each query: held to the limit of a run, and asked for twice.
        let provider = self.config.provider;
        if provider.bills() {
            let calls = queries.len() as u64 * 3;
            let list: u64 = offered
                .iter()
                .map(|s| crate::estimate::rough_tokens(&s.description) + 20)
                .sum();
            let asked: u64 = queries
                .iter()
                .map(|q| crate::estimate::rough_tokens(&q.query))
                .sum();
            let (input, output) = (asked * 3 + (list + 200) * calls, 200 * calls);
            if let Some(over) = self.call_over_limit(provider, &model, input, output) {
                self.skill_report = over;
                return;
            }
            let armed = self
                .trigger_armed
                .take()
                .is_some_and(|(n, at)| n == name && at.elapsed() < crate::run::PRESS_AGAIN);
            if !armed {
                self.trigger_armed = Some((name.to_string(), std::time::Instant::now()));
                let used = crate::llm::Usage {
                    calls,
                    input,
                    output,
                    ..Default::default()
                };
                let usd = crate::pricing::cost(&model, &used, chrono::Utc::now());
                self.skill_report = paid_calls_ask(lang, calls, usd);
                return;
            }
        }
        let target_name = target.name.clone();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (stopped, used_model) = (stop.clone(), model.clone());
        let rx = crate::run::spawn_job_pub("job-skill-trigger".to_string(), move || {
            let mut spent = crate::llm::Usage::default();
            let got = trigger_report(
                &*client,
                &model,
                &offered,
                &target_name,
                &queries,
                &stopped,
                &mut spent,
            );
            match got {
                Ok(text) => crate::run::JobResult::Llm {
                    text,
                    usage: Some(spent),
                    model,
                },
                Err(e) => crate::run::JobResult::Error(
                    crate::run::JobError::Other(e).after((spent.calls > 0).then_some(spent)),
                ),
            }
        });
        let timeout = self.timeout().saturating_mul(10);
        let mut job = crate::run::PendingJob::simple(rx, timeout);
        job.cancel = Some(stop);
        self.skill_job = Some((job, SkillJob::Trigger(name.to_string(), used_model)));
        self.skill_report = t(lang, "트리거 평가 중…").to_string();
    }
}

/// What is asked before many paid calls start.
pub(crate) fn paid_calls_ask(lang: crate::i18n::Lang, calls: u64, usd: Option<f64>) -> String {
    t(
        lang,
        "유료 호출 약 {n}번 · {usd}. 시작하려면 한 번 더 누르세요.",
    )
    .replace("{n}", &calls.to_string())
    .replace("{usd}", &crate::pricing::format_cost(usd))
}

/// Runs each query 3 times with only the skill tool on offer and counts how often the model
/// switches `target` on. A query passes when "on at least half the time" matches
/// `should_trigger`. `spent`: what the calls used, those before an error or `stop` too.
pub fn trigger_report(
    client: &dyn crate::llm::LlmClient,
    model: &str,
    offered: &[Skill],
    target: &str,
    queries: &[skills::TriggerQuery],
    stop: &std::sync::atomic::AtomicBool,
    spent: &mut crate::llm::Usage,
) -> Result<String, String> {
    struct NoTools;
    impl crate::agent::ToolBackend for NoTools {
        fn catalog(&self) -> Vec<crate::agent::AgentTool> {
            Vec::new()
        }
        fn call(
            &self,
            _: &str,
            _: &str,
            _: serde_json::Value,
            _: std::time::Duration,
        ) -> Result<String, String> {
            Err("no tools".to_string())
        }
    }
    use crate::agent::ToolBackend as _;
    let backend = crate::agent::SkillBackend::new(&NoTools, offered.to_vec());
    let specs: Vec<crate::llm::ToolSpec> = backend
        .catalog()
        .into_iter()
        .filter(|t| t.name == "activate_skill")
        .map(|t| crate::llm::ToolSpec {
            name: t.name,
            description: t.description,
            schema: t.schema,
        })
        .collect();
    let (mut passed, mut pos, mut tp, mut neg, mut fp) = (0, 0, 0, 0, 0);
    for q in queries {
        let mut hits = 0;
        for _ in 0..3 {
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                return Err("작업을 취소했습니다.".to_string());
            }
            let req = LlmRequest::new(q.query.clone(), vec![], model.to_string()).with_options(
                None,
                Some(1024),
                "Use activate_skill when one of the skills matches the task; otherwise just answer."
                    .to_string(),
            );
            let turn = client
                .chat_tools(&req, &[], &specs)
                .map_err(|e| e.to_string())?;
            if let Some(used) = &turn.usage {
                spent.add(used);
            }
            if turn
                .calls
                .iter()
                .any(|c| c.name == "activate_skill" && c.args["name"] == target)
            {
                hits += 1;
            }
        }
        let on = hits * 2 >= 3;
        if on == q.should_trigger {
            passed += 1;
        }
        if q.should_trigger {
            pos += 1;
            tp += usize::from(on);
        } else {
            neg += 1;
            fp += usize::from(on);
        }
    }
    Ok(format!(
        "통과 {passed}/{} · 켜야 할 질의 {tp}/{pos} 켬 · 켜지 말아야 할 질의 {fp}/{neg} 잘못 켬",
        queries.len()
    ))
}

impl App {
    /// S11: uploads an approved folder skill to Claude (workspace-wide there) as a new skill,
    /// or as a new version when it was uploaded before.
    pub(crate) fn spawn_skill_upload(&mut self, name: &str) {
        let lang = self.config.lang;
        if self.skill_job.is_some() {
            self.skill_report = t(lang, "다른 스킬 작업이 진행 중입니다.").to_string();
            return;
        }
        let Some(skill) = self.skill_named(name).cloned() else {
            return;
        };
        if !self.skill_approved(&skill) || skill.dir.is_none() {
            self.skill_report = t(lang, "승인된 폴더 스킬만 올릴 수 있습니다.").to_string();
            return;
        }
        if skill.name.contains("anthropic") || skill.name.contains("claude") {
            self.skill_report = t(
                lang,
                "이름에 anthropic·claude가 들어간 스킬은 Claude에 올릴 수 없습니다.",
            )
            .to_string();
            return;
        }
        let mut files = Vec::new();
        for f in &skill.files {
            match skills::read_file(&skill, &f.rel)
                .map(String::into_bytes)
                .or_else(|_| {
                    // Binary files: still checked against the manifest.
                    let dir = skill.dir.as_ref().ok_or_else(String::new)?;
                    let bytes = std::fs::read(dir.join(&f.rel)).map_err(|e| e.to_string())?;
                    (skills::sha256_hex(&bytes) == f.sha256)
                        .then_some(bytes)
                        .ok_or_else(|| format!("{} changed", f.rel))
                }) {
                Ok(bytes) => files.push((f.rel.clone(), bytes)),
                Err(e) => {
                    self.skill_report = e;
                    return;
                }
            }
        }
        let existing = self
            .config
            .skill_uploads
            .iter()
            .find(|u| u.name == skill.name)
            .map(|u| u.skill_id.clone());
        let (endpoint, _, _) = self.config.connection_for(Provider::Claude);
        let client =
            crate::llm::ClaudeClient::new(endpoint, self.key_for(Provider::Claude), self.timeout());
        let skill_name = skill.name.clone();
        let rx = crate::run::spawn_job_pub("job-skill-upload".to_string(), move || {
            match client.upload_skill(&skill_name, &files, existing.as_deref()) {
                Ok(id) => crate::run::JobResult::Text(id),
                Err(e) => crate::run::JobResult::Error(crate::run::JobError::from(e)),
            }
        });
        self.skill_job = Some((
            crate::run::PendingJob::simple(rx, self.timeout()),
            SkillJob::Upload(skill.name.clone(), skill.hash.clone()),
        ));
        self.skill_report = t(lang, "Claude에 올리는 중…").to_string();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::NodeMode;

    fn app_with_skill(md: &str) -> (App, PathBuf) {
        let ctx = eframe::egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&cc);
        app.nodes.clear();
        app.next_id = 1;
        app.config = crate::store::AppConfig {
            provider: Provider::Mock,
            ..Default::default()
        };
        // The clock alone can give two tests started together the same folder, and one of
        // them rewrites and deletes its SKILL.md: a counter keeps every folder its own.
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "symphony-skillapp-{}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("brief")).unwrap();
        std::fs::write(root.join("brief/SKILL.md"), md).unwrap();
        app.config.skill_dirs = vec![root.display().to_string()];
        app.rescan_skills();
        (app, root)
    }

    /// 12-26, B11: a paid provider's check says how many calls it makes and waits for a
    /// second press; over the run limit it does not start at all.
    #[test]
    fn a_paid_trigger_check_asks_first() {
        let (mut app, root) = app_with_skill("---\nname: brief\ndescription: d\n---\nBody");
        std::fs::create_dir_all(root.join("brief/evals")).unwrap();
        std::fs::write(
            root.join("brief/evals/eval_queries.json"),
            r#"[{"query":"a","should_trigger":true},{"query":"b","should_trigger":false}]"#,
        )
        .unwrap();
        app.rescan_skills();
        app.config.provider = Provider::Claude;
        app.config.model = "claude-sonnet-5-5".to_string();
        app.spawn_trigger_eval("brief");
        let asked = app.skill_report.clone();
        let waits = app.skill_job.is_none() && app.trigger_armed.is_some();
        app.trigger_armed = None;
        app.config.budget_usd = 0.000_001;
        app.spawn_trigger_eval("brief");
        let held = app.skill_job.is_none() && app.trigger_armed.is_none();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            waits && asked.contains("6번") && asked.contains('$'),
            "{asked}"
        );
        assert!(held, "{}", app.skill_report);
    }

    /// S9: trigger evaluation counts how often the model turns the skill on (3 runs a query).
    #[test]
    fn trigger_report_counts_activations() {
        /// Turns the skill on for "brief" queries, and on 2 of 3 tries for "sometimes".
        struct Picky {
            tries: std::sync::atomic::AtomicUsize,
        }
        impl crate::llm::LlmClient for Picky {
            fn name(&self) -> &str {
                "picky"
            }
            fn generate(&self, _: &LlmRequest) -> Result<String, crate::llm::LlmError> {
                Ok(String::new())
            }
            fn supports_tools(&self) -> bool {
                true
            }
            fn chat_tools(
                &self,
                req: &LlmRequest,
                _: &[crate::llm::ToolStep],
                tools: &[crate::llm::ToolSpec],
            ) -> Result<crate::llm::ToolTurn, crate::llm::LlmError> {
                assert_eq!(tools.len(), 1);
                assert_eq!(tools[0].name, "activate_skill");
                let sometimes = req.prompt.contains("sometimes")
                    && self
                        .tries
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                        % 3
                        != 2;
                let calls = if req.prompt.contains("brief") || sometimes {
                    vec![crate::llm::ToolCall {
                        id: "1".into(),
                        name: "activate_skill".into(),
                        args: serde_json::json!({"name": "brief"}),
                    }]
                } else {
                    vec![]
                };
                Ok(crate::llm::ToolTurn {
                    text: String::new(),
                    calls,
                    raw: serde_json::Value::Null,
                    usage: Some(crate::llm::Usage::default()),
                    stop: String::new(),
                })
            }
        }
        let skill = skills::skill_from_parts(
            "---\nname: brief\ndescription: d\n---\nx",
            vec![],
            None,
            Origin::App,
        );
        let q = |query: &str, should: bool| skills::TriggerQuery {
            query: query.to_string(),
            should_trigger: should,
        };
        let picky = Picky {
            tries: std::sync::atomic::AtomicUsize::new(0),
        };
        // Stopped before it began: nothing is asked.
        let mut spent = crate::llm::Usage::default();
        let stopped = std::sync::atomic::AtomicBool::new(true);
        let none = trigger_report(
            &picky,
            "m",
            &[],
            "brief",
            &[q("write a brief", true)],
            &stopped,
            &mut spent,
        );
        assert!(none.is_err());
        assert_eq!(picky.tries.load(std::sync::atomic::Ordering::Relaxed), 0);
        let report = trigger_report(
            &picky,
            "m",
            &[skill],
            "brief",
            &[
                q("write a brief", true),
                q("brief poem", false),
                q("hello", false),
                q("sometimes", true),
            ],
            &std::sync::atomic::AtomicBool::new(false),
            &mut spent,
        )
        .unwrap();
        assert_eq!(spent.calls, 12, "four queries, three times each");
        // "sometimes" is on 2 of 3 times: at least half, so it counts as on.
        assert!(report.starts_with("통과 3/4"), "{report}");
        assert!(
            report.contains("2/2 켬") && report.contains("1/2 잘못 켬"),
            "{report}"
        );
    }

    #[test]
    fn nodes_carry_only_approved_unchanged_skills() {
        let (mut app, root) = app_with_skill(
            "---\nname: brief\ndescription: Executive briefs\narguments: [topic]\n---\n# Brief\nLead with the conclusion about $topic.",
        );
        app.add_node("n".to_string(), "write".to_string(), true);
        app.nodes[0].skills = vec!["brief".to_string()];
        let node = app.nodes[0].clone();
        assert!(app.prepare_skills(&node).unwrap_err().contains("승인"));
        app.approve_skill("brief");
        let prep = app.prepare_skills(&node).unwrap();
        assert!(prep.system_prefix.contains("<skill name=\"brief\">"));
        assert_eq!(prep.uses[0].how, SkillHow::Assigned);
        assert_eq!(
            prep.system("own".to_string()).rsplit("\n\n").next(),
            Some("own")
        );
        // A changed file voids the approval.
        std::fs::write(
            root.join("brief/SKILL.md"),
            "---\nname: brief\ndescription: Executive briefs\n---\nchanged",
        )
        .unwrap();
        app.rescan_skills();
        assert!(app.prepare_skills(&node).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn slash_command_runs_a_skill_with_arguments() {
        let (mut app, root) = app_with_skill(
            "---\nname: brief\ndescription: d\narguments: [topic]\n---\nAbout $topic: $ARGUMENTS",
        );
        app.approve_skill("brief");
        app.add_node("n".to_string(), "/brief sales Q3".to_string(), true);
        let prep = app.prepare_skills(&app.nodes[0].clone()).unwrap();
        assert_eq!(prep.prompt.as_deref(), Some("sales Q3"));
        assert!(
            prep.system_prefix.contains("About sales: sales Q3"),
            "{}",
            prep.system_prefix
        );
        assert_eq!(prep.uses[0].how, SkillHow::Slash);
        // Not a known skill: the prompt goes as written.
        app.nodes[0].prompt = "/etc/hosts 읽어 줘".to_string();
        let prep = app.prepare_skills(&app.nodes[0].clone()).unwrap();
        assert!(prep.prompt.is_none() && prep.uses.is_empty());
        // The run sends the skill as system text and records it on the node.
        app.nodes[0].prompt = "/brief sales".to_string();
        app.nodes[0].mode = NodeMode::Normal;
        app.spawn_generate(1);
        assert!(app.pending.contains_key(&1));
        assert_eq!(app.nodes[0].last_skills[0].name, "brief");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn b48_a_skill_written_anew_is_a_new_request() {
        let (mut app, root) = app_with_skill("---\nname: brief\ndescription: d\n---\n본문 하나");
        app.approve_skill("brief");
        app.add_node("n".to_string(), "/brief sales".to_string(), true);
        let before = app.node_fingerprint(1);
        for a in &mut app.config.skill_approvals {
            a.hash = "another".into();
        }
        let after = app.node_fingerprint(1);
        let _ = std::fs::remove_dir_all(&root);
        assert!(before.is_some(), "setup");
        assert_ne!(before, after);
    }

    #[test]
    fn b06_a_map_sends_the_skill_and_not_its_name() {
        use crate::speech::fake::{Fake, Reply};
        let web = Fake::start(|_| {
            let text = serde_json::json!([{"type": "text", "text": "답"}]);
            let usage = serde_json::json!({"input_tokens": 1, "output_tokens": 1});
            Reply::json(
                200,
                serde_json::json!({"id": "m", "type": "message", "role": "assistant", "model": "claude-haiku-5-5", "content": text, "stop_reason": "end_turn", "usage": usage}),
            )
        });
        let (mut app, root) =
            app_with_skill("---\nname: brief\ndescription: d\n---\n본문 $ARGUMENTS");
        app.approve_skill("brief");
        app.config.profiles.push(crate::store::ProviderProfile {
            provider: Provider::Claude,
            endpoint: format!("{}/v1/messages", web.base),
            model: "claude-haiku-5-5".to_string(),
            saved_key: "test-key".to_string(),
        });
        app.add_node("목록".to_string(), "p".to_string(), true);
        app.nodes[0].output = "사과\n배".to_string();
        app.add_node("n".to_string(), "/brief {{item}}".to_string(), true);
        app.nodes[1].mode = NodeMode::Map;
        app.nodes[1].provider = Some(Provider::Claude);
        app.nodes[1].inputs = vec![1];
        app.spawn_map(2);
        let job = app
            .pending
            .remove(&2)
            .unwrap_or_else(|| panic!("{}", app.status));
        let _ = job.rx.recv_timeout(std::time::Duration::from_secs(30));
        let _ = std::fs::remove_dir_all(&root);
        let sent: Vec<String> = web
            .requests()
            .iter()
            .map(|r| r.json().to_string())
            .collect();
        assert_eq!(sent.len(), 2);
        for (item, s) in ["사과", "배"].iter().zip(&sent) {
            assert!(s.contains("본문") && !s.contains("/brief"), "{item}: {s}");
        }
    }

    #[test]
    fn b34_a_slash_command_is_no_discount_batch() {
        let (mut app, root) =
            app_with_skill("---\nname: brief\ndescription: d\n---\n본문 $ARGUMENTS");
        app.approve_skill("brief");
        app.add_node("n".to_string(), "/brief sales".to_string(), true);
        app.nodes[0].provider = Some(crate::store::Provider::Claude);
        let node = app.nodes[0].clone();
        assert!(app.prepare_skills(&node).unwrap().prompt.is_some(), "setup");
        let sent_as_typed = app.batchable(&node);
        let _ = std::fs::remove_dir_all(&root);
        assert!(!sent_as_typed);
    }

    #[test]
    fn script_and_other_product_skills_stay_off_nodes() {
        let (mut app, root) = app_with_skill(
            "---\nname: brief\ndescription: d\ncompatibility: Claude Code with the Chrome extension\n---\nx",
        );
        app.approve_skill("brief");
        assert!(app.node_skill("brief").unwrap_err().contains("다른 제품"));
        assert!(
            app.offered_skills(&PromptNode::new(
                1,
                "a".into(),
                "b".into(),
                true,
                [0.0, 0.0]
            ))
            .is_empty()
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
