//! What a model of one's own needs: the names the server on this PC answers to, and a price
//! for a model the app has none of.

use crate::i18n::t;
use crate::state::App;
use crate::store::Provider;
use crate::theme::subtle;
use eframe::egui;
use std::time::Duration;

/// USD per million tokens of a model, as the person typed them in.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ModelPrice {
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub input: f64,
    #[serde(default)]
    pub output: f64,
}

/// The models the server at `endpoint` has: Ollama's own list, else the one the others keep
/// (LM Studio, llama.cpp).
fn installed(endpoint: &str) -> Vec<String> {
    let ask = |path: &str, list: &str, name: &str| -> Option<Vec<String>> {
        let mut url = reqwest::Url::parse(endpoint).ok()?;
        url.set_path(path);
        url.set_query(None);
        let client = crate::http::api_client(Duration::from_secs(3)).ok()?;
        let got = client.get(url).send().ok()?.error_for_status().ok()?;
        let text = crate::aside::read_first(got, 2 * 1024 * 1024);
        let v: serde_json::Value = serde_json::from_slice(&text).ok()?;
        let names = v[list].as_array()?.iter();
        let mut names: Vec<String> = names
            .filter_map(|m| m[name].as_str().map(str::to_string))
            .collect();
        names.sort();
        Some(names)
    };
    ask("/api/tags", "models", "name")
        .or_else(|| ask("/v1/models", "data", "id"))
        .unwrap_or_default()
}

impl App {
    /// The models the picker offers: on this PC, those that are there.
    pub(crate) fn models_offered(&mut self, ctx: &egui::Context) -> Vec<String> {
        let provider = self.config.provider;
        if provider == Provider::Local {
            let endpoint = self.config.endpoint.clone();
            let of = endpoint.clone();
            // The tests ask nobody but a server of their own.
            let ask = !cfg!(test) || endpoint != provider.default_endpoint();
            let every = Duration::from_secs(10);
            let there = ask.then(|| {
                let had = &mut self.ways.models;
                had.aside(&endpoint, every, ctx, move || installed(&of))
            });
            let there = there.flatten().filter(|m| !m.is_empty());
            if let Some(there) = there {
                return there.to_vec();
            }
        }
        provider.models().iter().map(|m| m.to_string()).collect()
    }

    /// Prices of the models the app has none of (or an older one).
    pub(crate) fn own_prices(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        let model = self.config.model.trim().to_string();
        let now = chrono::Utc::now();
        let unknown = !model.is_empty()
            && self.config.provider.bills()
            && crate::pricing::rate(&model, 0, now).is_none();
        if unknown {
            ui.label(subtle(t(
                lang,
                "이 모델의 가격을 앱이 모릅니다. 가격을 넣어야 비용과 예산 한도가 계산됩니다.",
            )));
        }
        let mut changed = false;
        let title = t(lang, "모델 가격 직접 넣기");
        egui::CollapsingHeader::new(title)
            .id_salt("own-prices")
            .default_open(unknown || !self.config.prices.is_empty())
            .show(ui, |ui| {
                ui.label(subtle(t(
                    lang,
                    "토큰 100만 개당 달러입니다. 여기 넣은 가격이 앱의 가격표보다 먼저 쓰입니다.",
                )));
                let mut gone = None;
                for (i, p) in self.config.prices.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        let name = egui::TextEdit::singleline(&mut p.model).desired_width(180.0);
                        changed |= ui.add(name.hint_text(t(lang, "모델"))).changed();
                        for (what, usd) in [("입력", &mut p.input), ("출력", &mut p.output)] {
                            ui.label(t(lang, what));
                            let field = egui::DragValue::new(usd).range(0.0..=1_000.0);
                            changed |= ui.add(field.speed(0.01).prefix("$")).changed();
                        }
                        if ui
                            .small_button("×")
                            .on_hover_text(t(lang, "삭제"))
                            .clicked()
                        {
                            gone = Some(i);
                        }
                    });
                }
                if let Some(i) = gone {
                    self.config.prices.remove(i);
                    changed = true;
                }
                let there = self.config.prices.iter().any(|p| p.model.trim() == model);
                let add = t(lang, "{model} 가격 넣기").replace("{model}", &model);
                if !there && !model.is_empty() && ui.small_button(add).clicked() {
                    let known = crate::pricing::rate(&model, 0, now);
                    let (input, output) = known.map_or((0.0, 0.0), |r| (r.input, r.output));
                    self.config.prices.push(ModelPrice {
                        model: model.clone(),
                        input,
                        output,
                    });
                    changed = true;
                }
            });
        if changed {
            crate::pricing::set_own(&self.config.prices);
            self.mark_dirty();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_models_of_the_server_are_listed() {
        let serve = |answers: Vec<(&'static str, &'static str)>| {
            let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = server.local_addr().unwrap().port();
            std::thread::spawn(move || {
                use std::io::{Read as _, Write as _};
                for stream in server.incoming().take(answers.len()) {
                    let mut stream = stream.unwrap();
                    let mut buf = [0u8; 2048];
                    let n = stream.read(&mut buf).unwrap();
                    let asked = String::from_utf8_lossy(&buf[..n]).to_string();
                    let (_, body) = (answers.iter())
                        .find(|(path, _)| asked.starts_with(&format!("GET {path} ")))
                        .unwrap_or(&("", ""));
                    let status = if body.is_empty() {
                        "404 Not Found"
                    } else {
                        "200 OK"
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
            });
            format!("http://127.0.0.1:{port}/v1/chat/completions?x=1")
        };
        let ollama = r#"{"models":[{"name":"qwen4:8b"},{"name":"gemma4:e4b"}]}"#;
        assert_eq!(
            installed(&serve(vec![("/api/tags", ollama)])),
            ["gemma4:e4b", "qwen4:8b"]
        );
        let other = r#"{"data":[{"id":"my-model"}]}"#;
        assert_eq!(
            installed(&serve(vec![("/v1/models", other), ("", "")])),
            ["my-model"]
        );
        assert!(installed("not an address").is_empty());
    }
}
