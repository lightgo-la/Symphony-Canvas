//! A company form's places in the inspector: which ones it has, whether what the node gets
//! now fills them all, and an extraction node made for them. All of it was found out by
//! running the canvas and reading the error.

use crate::i18n::t;
use crate::node::{NodeMode, PromptNode};
use std::sync::{Arc, mpsc};

/// A place in a form: its name, and the repeated row's list it stands in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) name: String,
    pub(crate) list: Option<String>,
}

/// What was found in a form.
pub(crate) struct Seen {
    pub(crate) places: Vec<Place>,
    /// With what the node gets now: filled, with the places that stay blank, or why not.
    /// None: nothing comes in yet.
    pub(crate) filled: Option<Result<Vec<String>, String>>,
}

type Found = Arc<Result<Seen, String>>;

/// The last look at the selected node's form.
#[derive(Default)]
pub(crate) struct FormLook {
    /// The node and its form.
    of: (usize, String),
    /// What came in then.
    key: u64,
    again: u64,
    rx: Option<mpsc::Receiver<Result<Seen, String>>>,
    seen: Option<Found>,
}

/// The places in a text of a form, in order; those between `{{#list}}` and `{{/list}}` are
/// the list's.
fn places_in(words: &[String]) -> Vec<Place> {
    let mut out: Vec<Place> = Vec::new();
    for text in words {
        let mut list: Option<String> = None;
        for (_, _, name) in crate::formfill::places(text) {
            let place = match crate::formfill::mark(&name) {
                Some((true, of)) => {
                    list = Some(of.to_string());
                    // The list itself, for a row that has nothing else.
                    Place {
                        name: String::new(),
                        list: list.clone(),
                    }
                }
                Some((false, _)) => {
                    list = None;
                    continue;
                }
                None if name.is_empty() => continue,
                None => Place {
                    name,
                    list: list.clone(),
                },
            };
            if !out.contains(&place) {
                out.push(place);
            }
        }
    }
    out
}

/// The places as a person reads them: `고객, 항목(품목·수량), 본문`.
pub(crate) fn listed(places: &[Place]) -> String {
    let mut out: Vec<String> = Vec::new();
    for p in places {
        match &p.list {
            None => out.push(p.name.clone()),
            Some(list) if p.name.is_empty() => {
                let fields: Vec<&str> = places
                    .iter()
                    .filter(|f| f.list.as_ref() == Some(list) && !f.name.is_empty())
                    .map(|f| f.name.as_str())
                    .collect();
                out.push(if fields.is_empty() {
                    list.clone()
                } else {
                    format!("{list}({})", fields.join("·"))
                });
            }
            Some(_) => {}
        }
    }
    out.join(", ")
}

/// A place filled with the whole text or its table, not with a value.
fn whole(name: &str) -> bool {
    matches!(
        name,
        "input" | "입력" | "본문" | "body" | "표" | "table" | "Table"
    )
}

/// The value a place names, without the document number before it (`{{1.고객}}`).
fn field(name: &str) -> Option<&str> {
    let (head, rest) = name.split_once('.').unwrap_or((name, ""));
    let name = if head.trim().is_empty() || head.trim().parse::<usize>().is_ok() {
        rest.trim()
    } else {
        name
    };
    (!name.is_empty() && !whole(name) && name != "this").then_some(name)
}

/// The fields an extraction node pulls out for these places: one a line
/// (`exec::field_schema`), as a schema where a name has a sign the lines use.
pub(crate) fn extraction(places: &[Place]) -> String {
    // (name, the field of a list's item; "" for a list of bare values)
    let mut lines: Vec<(String, Option<String>)> = Vec::new();
    for p in places {
        match &p.list {
            None => {
                if let Some(name) = field(&p.name) {
                    lines.push((name.to_string(), None));
                }
            }
            Some(list) if p.name.is_empty() => {
                let mut fields: Vec<String> = Vec::new();
                for f in places.iter().filter(|f| f.list.as_ref() == Some(list)) {
                    // A place that is the form's own elsewhere is not the item's.
                    let own = places.iter().any(|o| o.list.is_none() && o.name == f.name);
                    if let Some(name) = field(&f.name)
                        && !own
                    {
                        fields.push(name.to_string());
                    }
                }
                if fields.is_empty() {
                    lines.push((list.clone(), Some(String::new())));
                }
                lines.extend(fields.into_iter().map(|f| (list.clone(), Some(f))));
            }
            Some(_) => {}
        }
    }
    let mut seen = std::collections::HashSet::new();
    lines.retain(|l| seen.insert(l.clone()));
    let plain =
        |n: &str| !n.contains([':', '(', '{', '\n']) && !n.contains("[]") && !n.starts_with('[');
    if lines
        .iter()
        .all(|(n, f)| plain(n) && f.as_deref().is_none_or(plain))
    {
        return lines
            .into_iter()
            .map(|(name, item)| match item.as_deref() {
                None => name,
                Some("") => format!("{name} (list)"),
                Some(f) => format!("{name}[].{f}"),
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    let text = || serde_json::json!({"type": "string"});
    let mut fields = crate::exec::ClosedObject::new();
    for (name, item) in lines {
        match item.as_deref() {
            None => fields.put(&name, text()),
            Some("") => fields.put(&name, serde_json::json!({"type": "array", "items": text()})),
            Some(f) => fields.put_in_items(&name, f, text()),
        }
    }
    let schema = fields.done();
    serde_json::to_string_pretty(&schema).unwrap_or_default()
}

fn look(
    path: &str,
    input: Option<String>,
    design: &crate::reportdesign::Design,
) -> Result<Seen, String> {
    let places = places_in(&crate::formfill::form_words(path)?);
    let filled = input.map(|text| crate::formfill::fill_file(path, &text, design).map(|f| f.blank));
    Ok(Seen { places, filled })
}

impl crate::state::App {
    /// What is known of the form of the save node `id`, looked at again (on a thread of its
    /// own) when the form or what the node gets has changed.
    pub(crate) fn form_look(&mut self, ctx: &egui::Context, id: usize) -> Option<Found> {
        let node = self.nodes.iter().find(|n| n.id == id)?;
        let path = node.form_file.clone()?;
        if !matches!(node.mode, NodeMode::SystemWrite | NodeMode::FileWrite) {
            return None;
        }
        let of = (id, path);
        if self.form_seen.of != of {
            self.form_seen = FormLook {
                of,
                again: self.form_seen.again,
                ..FormLook::default()
            };
        }
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            self.form_seen.again.hash(&mut h);
            for src in crate::node::direct_input_ids(node, &self.nodes) {
                if let Some(n) = self.nodes.iter().find(|n| n.id == src) {
                    (
                        src,
                        n.output.len(),
                        n.run_count,
                        n.last_done,
                        n.output_edited,
                    )
                        .hash(&mut h);
                }
            }
            h.finish()
        };
        if let Some(rx) = &self.form_seen.rx {
            match rx.try_recv() {
                Ok(found) => {
                    self.form_seen.seen = Some(Arc::new(found));
                    self.form_seen.rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => return self.form_seen.seen.clone(),
                Err(mpsc::TryRecvError::Disconnected) => self.form_seen.rx = None,
            }
        }
        if self.form_seen.key != key {
            self.form_seen.key = key;
            let text = crate::exec::joined(&crate::node::direct_inputs(node, &self.nodes));
            let input = (!text.trim().is_empty()).then_some(text);
            let design = self.file_design();
            let path = self.form_seen.of.1.clone();
            let (tx, rx) = mpsc::channel();
            let ctx = ctx.clone();
            let started = std::thread::Builder::new()
                .name("form-look".to_string())
                .spawn(move || {
                    let _ = tx.send(look(&path, input, &design));
                    ctx.request_repaint();
                });
            if started.is_ok() {
                self.form_seen.rx = Some(rx);
            }
        }
        self.form_seen.seen.clone()
    }

    #[cfg(test)]
    pub(crate) fn form_seen_waits(&self) -> bool {
        self.form_seen.rx.is_some()
    }

    /// The form file was changed outside: it is read again.
    pub(crate) fn look_at_form_again(&mut self) {
        self.form_seen.again += 1;
    }

    /// Puts an extraction node before the save node `id`: the form's places are its fields.
    /// The save node keeps what it had where the form takes the whole text or its table.
    pub(crate) fn add_form_extraction(&mut self, id: usize) {
        let lang = self.config.lang;
        let Some(Ok(seen)) = self.form_seen.seen.as_deref() else {
            return;
        };
        if self.form_seen.of.0 != id {
            return;
        }
        let fields = extraction(&seen.places);
        let keeps = seen
            .places
            .iter()
            .any(|p| whole(&p.name) || p.name.parse::<usize>().is_ok());
        let Some(at) = self.nodes.iter().position(|n| n.id == id) else {
            return;
        };
        if fields.is_empty() {
            return;
        }
        self.push_undo();
        let size = [crate::node::TILE_W - 8.0, crate::node::TILE_H - 16.0];
        let taken: Vec<[f32; 4]> = self
            .nodes
            .iter()
            .map(|n| {
                let [w, h] = n.canvas_size(self.zoom);
                [n.pos[0], n.pos[1], n.pos[0] + w, n.pos[1] + h]
            })
            .collect();
        let save = &mut self.nodes[at];
        let pos = [save.pos[0], save.pos[1] - crate::node::TILE_H];
        let new = self.next_id;
        let title = t(lang, "양식 값 추출").to_string();
        let mut node = PromptNode::new(
            new,
            title.clone(),
            fields,
            true,
            crate::node::find_free_spot(pos, size, &taken, 16.0),
        );
        node.mode = NodeMode::Extract;
        node.inputs = save.inputs.clone();
        node.input_branch = save.input_branch.clone();
        if !keeps {
            save.inputs.clear();
            save.input_branch.clear();
        }
        save.inputs.insert(0, new);
        let pos = node.pos;
        self.nodes.push(node);
        self.next_id += 1;
        self.mark_dirty();
        self.reveal(pos);
        self.status = t(
            lang,
            "'{title}' 노드를 저장 앞에 넣었습니다. 실행하면 양식의 자리에 들어갈 값을 뽑습니다.",
        )
        .replace("{title}", &title);
    }
}

/// What was asked for in the form row's second part.
pub(crate) enum Asked {
    Again,
    Extraction,
}

/// Under the form's name: its places, whether they are filled, and what can be done.
pub(crate) fn form_ui(
    ui: &mut egui::Ui,
    lang: crate::i18n::Lang,
    found: Option<&Result<Seen, String>>,
    has_extraction: bool,
) -> Option<Asked> {
    let mut asked = None;
    let bad = |ui: &mut egui::Ui, e: &str| {
        let e = crate::i18n::translated(lang, e);
        ui.add(egui::Label::new(egui::RichText::new(e).color(crate::theme::err_ink())).wrap());
    };
    match found {
        None => {
            ui.label(crate::theme::subtle(t(lang, "양식을 읽는 중…")));
        }
        Some(Err(e)) => bad(ui, e),
        // A form with nothing to fill is said before anything runs.
        Some(Ok(seen)) if seen.places.is_empty() => {
            bad(ui, "양식에 채울 자리가 하나도 없습니다");
        }
        Some(Ok(seen)) => {
            let text = t(lang, "채울 자리: {names}").replace("{names}", &listed(&seen.places));
            ui.add(egui::Label::new(crate::theme::subtle(text)).wrap());
            match &seen.filled {
                Some(Ok(blank)) => match crate::formfill::blank_line(lang, blank) {
                    None => {
                        let ok = t(lang, "지금 들어오는 글로 모두 채워집니다");
                        ui.label(egui::RichText::new(ok).color(crate::theme::ok_ink()));
                    }
                    // Green for a form with nothing in "penalty" said it was ready to send.
                    Some(line) => {
                        let line = egui::RichText::new(line).color(crate::theme::warn_ink(ui));
                        ui.add(egui::Label::new(line).wrap()).on_hover_text(t(
                            lang,
                            "들어오는 글에 값이 없는 자리입니다. 파일에는 빈칸으로 남습니다",
                        ));
                    }
                },
                Some(Err(e)) => bad(ui, e),
                None => {}
            }
        }
    }
    ui.horizontal_wrapped(|ui| {
        if ui
            .small_button(t(lang, "양식 다시 읽기"))
            .on_hover_text(t(
                lang,
                "양식 파일을 고쳤으면 다시 읽어, 지금 들어오는 글로 채워지는지 봅니다",
            ))
            .clicked()
        {
            asked = Some(Asked::Again);
        }
        let fields = matches!(found, Some(Ok(seen)) if !extraction(&seen.places).is_empty());
        if fields
            && !has_extraction
            && ui
                .small_button(t(lang, "자리에 맞는 JSON 추출 노드 넣기"))
                .on_hover_text(t(
                    lang,
                    "양식의 자리 이름을 필드로 하는 JSON 추출 노드를 이 노드 앞에 넣습니다",
                ))
                .clicked()
        {
            asked = Some(Asked::Extraction);
        }
    });
    asked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(name: &str, list: Option<&str>) -> Place {
        Place {
            name: name.to_string(),
            list: list.map(str::to_string),
        }
    }

    #[test]
    fn a_forms_places_become_the_fields_to_pull_out() {
        let words = [
            "{{고객}} 귀하, {{1.번호}} {{고객}}".to_string(),
            "{{#항목}} {{품목}} {{수량}} {{고객}} {{/항목}} {{비고}}".to_string(),
            "{{#메모}}{{.}}{{/메모}}{{표}}{{본문}}".to_string(),
        ];
        let places = places_in(&words);
        assert_eq!(
            listed(&places),
            "고객, 1.번호, 항목(품목·수량·고객), 비고, 메모(.), 표, 본문"
        );
        let fields = extraction(&places);
        assert_eq!(
            fields,
            "고객\n번호\n항목[].품목\n항목[].수량\n비고\n메모 (list)"
        );
        let schema = crate::exec::field_schema(&fields).unwrap();
        let item = &schema["properties"]["항목"]["items"];
        assert_eq!(item["properties"]["수량"]["type"], "string");
        assert_eq!(item["required"].as_array().unwrap().len(), 2);
        assert_eq!(item["additionalProperties"], false);
        assert_eq!(schema["required"].as_array().unwrap().len(), 5);
        // A sign the lines use in a name: a schema, which means the same.
        let odd = [
            at("금액(원)", None),
            at("", Some("항목")),
            at("비고: 1", Some("항목")),
        ];
        let schema = crate::exec::field_schema(&extraction(&odd)).unwrap();
        assert_eq!(schema["properties"]["금액(원)"]["type"], "string");
        let item = &schema["properties"]["항목"]["items"]["properties"];
        assert_eq!(item["비고: 1"]["type"], "string");
        assert_eq!(schema["required"].as_array().unwrap().len(), 2);
        // Only the whole text: nothing to pull out.
        assert_eq!(extraction(&[at("본문", None), at("1", None)]), "");
    }
}
