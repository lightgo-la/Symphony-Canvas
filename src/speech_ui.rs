//! Settings and node controls for speech: the speech-to-text engines (RTZR, CLOVA Speech,
//! OpenAI, Gemini, Gnani) and Gnani's voices.

use crate::i18n::{Lang, t};
use crate::node::{NodeMode, PromptNode};
use crate::speech::{self, SttEngine, TtsEngine};
use crate::state::App;
use crate::store::{Provider, ProviderProfile};
use crate::theme::{section_title, subtle};
use eframe::egui;

/// Said wherever a recording is picked to be sent: whose voices are in it.
pub(crate) const CONSENT: &str = "다른 사람의 목소리가 담긴 녹음은 동의를 받은 것만 올리세요. 동의 없는 녹음은 여러 나라에서 불법입니다.";

/// Gnani does not read or write Korean; said wherever a Gnani language is picked.
const NO_KOREAN: &str = "Gnani.ai는 한국어를 지원하지 않습니다 (인도 언어와 en-IN만). 한국어 녹음은 RTZR·CLOVA·OpenAI·Gemini를 쓰세요.";

fn combo(ui: &mut egui::Ui, salt: &str, value: &mut String, options: &[&str]) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(salt)
        .selected_text(value.as_str())
        .show_ui(ui, |ui| {
            for o in options {
                if ui.selectable_label(value == o, *o).clicked() {
                    *value = o.to_string();
                    changed = true;
                }
            }
        });
    changed
}

fn secret_field(ui: &mut egui::Ui, value: &mut String, hint: &str) {
    ui.add(
        egui::TextEdit::singleline(value)
            .password(true)
            .desired_width(320.0)
            .hint_text(hint),
    );
}

impl App {
    /// Whether an engine has what it needs to run (a key, or credentials).
    pub(crate) fn stt_ready(&self, engine: SttEngine) -> bool {
        let s = &self.config.speech;
        match engine {
            SttEngine::Rtzr => {
                !s.rtzr.client_id.trim().is_empty() && !s.rtzr.client_secret.trim().is_empty()
            }
            SttEngine::Clova => {
                !s.clova.invoke_url.trim().is_empty() && !s.clova.secret_key.trim().is_empty()
            }
            SttEngine::OpenAi => self.provider_ready(Provider::OpenAi),
            SttEngine::Gemini => self.provider_ready(Provider::Gemini),
            SttEngine::Gnani => self.provider_ready(Provider::Gnani),
        }
    }

    /// The Gnani key box when Gnani is not the active language model (one key serves
    /// the language model, speech and transcripts). Kept in memory; with "save key on this
    /// PC" on it goes into Gnani's profile, encrypted like the other keys.
    fn gnani_key_field(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        if self.config.provider == Provider::Gnani {
            ui.label(subtle(t(
                lang,
                "Gnani 키는 위 '언어 모델'의 API 키 칸을 씁니다.",
            )));
            return;
        }
        ui.horizontal(|ui| {
            ui.label(t(lang, "Gnani API 키:"));
            let key = self.session_keys.entry(Provider::Gnani).or_default();
            secret_field(ui, key, t(lang, "세션 키 입력 — 메모리에만 보관"));
        });
        let typed = self
            .session_keys
            .get(&Provider::Gnani)
            .map(|k| k.trim().to_string())
            .unwrap_or_default();
        if self.config.remember_key && !typed.is_empty() {
            let at = self
                .config
                .profiles
                .iter()
                .position(|p| p.provider == Provider::Gnani);
            match at {
                Some(i) if self.config.profiles[i].saved_key != typed => {
                    self.config.profiles[i].saved_key = typed;
                }
                Some(_) => {}
                None => self.config.profiles.push(ProviderProfile {
                    provider: Provider::Gnani,
                    endpoint: Provider::Gnani.default_endpoint().to_string(),
                    model: Provider::Gnani.default_model().to_string(),
                    saved_key: typed,
                }),
            }
        }
        ui.label(subtle(if self.provider_ready(Provider::Gnani) {
            t(lang, "· Gnani 키: 있음 (언어 모델과 같은 키)")
        } else {
            t(lang, "· Gnani 키: 없음")
        }));
    }

    /// Settings › Model › speech: the transcript engines and Gnani's voices.
    pub(crate) fn settings_speech(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        ui.label(section_title(t(lang, "음성 → 텍스트 (녹음 받아 적기)")));
        let ready: Vec<(SttEngine, bool)> = SttEngine::ALL
            .iter()
            .map(|e| (*e, self.stt_ready(*e)))
            .collect();
        let mark = |ok: bool| {
            if ok {
                t(lang, "준비됨")
            } else {
                t(lang, "키 없음")
            }
        };
        // One row here; the engines' own settings fold below it (the settings window is
        // long enough already).
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "기본 엔진:"));
            let s = &mut self.config.speech;
            egui::ComboBox::from_id_salt("stt-default-engine")
                .selected_text(s.stt_engine.label())
                .show_ui(ui, |ui| {
                    for (e, ok) in &ready {
                        let mut text = format!("{} · {}", e.label(), mark(*ok));
                        if !e.korean() {
                            text.push_str(t(lang, " · 한국어 미지원"));
                        }
                        ui.selectable_value(&mut s.stt_engine, *e, text);
                    }
                });
            ui.label(t(lang, "말하는 언어:"));
            ui.add(
                egui::TextEdit::singleline(&mut self.config.speech.stt_language)
                    .desired_width(60.0)
                    .hint_text("ko"),
            )
            .on_hover_text(t(
                lang,
                "ISO 639-1 (ko·en·ja…). OpenAI·Gemini·RTZR whisper에 보냅니다. CLOVA와 Gnani는 아래 각자의 언어를 씁니다",
            ));
            ui.checkbox(&mut self.config.speech.stt_diarize, t(lang, "화자 구분"))
                .on_hover_text(t(
                    lang,
                    "녹취록을 '화자 1: …' 줄로 나눕니다 (OpenAI는 화자를 나누지 않습니다)",
                ));
        });
        egui::CollapsingHeader::new(t(lang, "엔진별 설정·키 (Gnani.ai 음성 포함)"))
            .id_salt("stt-engines")
            .show(ui, |ui| self.speech_engines(ui));
    }

    /// The engines' own settings and keys, and Gnani's voices.
    fn speech_engines(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        let ready: Vec<(SttEngine, bool)> = SttEngine::ALL
            .iter()
            .map(|e| (*e, self.stt_ready(*e)))
            .collect();
        let mark = |ok: bool| {
            if ok {
                t(lang, "준비됨")
            } else {
                t(lang, "키 없음")
            }
        };
        ui.label(subtle(t(
            lang,
            "녹음은 고른 회사의 서버로 올라갑니다. 다른 사람이 만든 캔버스는 올리기 전에 묻습니다.",
        )));
        ui.label(subtle(t(lang, CONSENT)));
        for (e, ok) in ready {
            ui.label(subtle(format!("{} — {}", e.label(), mark(ok))));
        }

        egui::CollapsingHeader::new(t(lang, "RTZR (리턴제로) — 한국어 특화"))
            .id_salt("stt-rtzr")
            .show(ui, |ui| {
                let r = &mut self.config.speech.rtzr;
                ui.horizontal(|ui| {
                    ui.label(t(lang, "주소:"));
                    ui.add(
                        egui::TextEdit::singleline(&mut r.base_url)
                            .desired_width(260.0)
                            .hint_text(speech::RTZR_BASE),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("client_id");
                    secret_field(ui, &mut r.client_id, "client_id");
                });
                ui.horizontal(|ui| {
                    ui.label("client_secret");
                    secret_field(ui, &mut r.client_secret, "client_secret");
                });
                ui.horizontal(|ui| {
                    ui.label(t(lang, "모델:"));
                    combo(ui, "rtzr-model", &mut r.model, &["sommers", "whisper"]);
                    ui.label(t(lang, "분야:"));
                    combo(ui, "rtzr-domain", &mut r.domain, &["GENERAL", "CALL"]);
                });
                ui.label(subtle(t(
                    lang,
                    "시간당 약 1,000원(처음 600분 무료) · 4시간·2GB까지 · 키는 이 PC에 암호화해 보관하고 내보내기·공유에서 뺍니다.",
                )));
            });

        egui::CollapsingHeader::new(t(lang, "Naver CLOVA Speech (장문 인식)"))
            .id_salt("stt-clova")
            .show(ui, |ui| {
                let c = &mut self.config.speech.clova;
                ui.horizontal(|ui| {
                    ui.label("Invoke URL");
                    secret_field(ui, &mut c.invoke_url, "https://clovaspeech-gw.ncloud.com/external/v1/…");
                });
                ui.horizontal(|ui| {
                    ui.label("Secret Key");
                    secret_field(ui, &mut c.secret_key, "Secret Key");
                });
                ui.horizontal(|ui| {
                    ui.label(t(lang, "언어:"));
                    combo(
                        ui,
                        "clova-lang",
                        &mut c.language,
                        &["ko-KR", "en-US", "enko", "ja", "zh-cn", "zh-tw"],
                    );
                });
                ui.label(subtle(t(
                    lang,
                    "콘솔 빌더 › 설정 › 연동 정보의 값입니다. 한국 리전 전용 · 2GB·6시간까지 · 단가는 문서에 없어 비용을 계산하지 않습니다.",
                )));
            });

        egui::CollapsingHeader::new("OpenAI")
            .id_salt("stt-openai")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t(lang, "모델:"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.config.speech.openai_model)
                            .desired_width(180.0)
                            .hint_text("gpt-transcribe"),
                    );
                });
                ui.label(subtle(t(
                    lang,
                    "언어 모델 설정의 OpenAI 키를 씁니다 · 분당 $0.0045 · 25MB까지(긴 WAV는 나눠 보냄) · 화자를 나누지 않습니다.",
                )));
            });

        egui::CollapsingHeader::new("Google Gemini")
            .id_salt("stt-gemini")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t(lang, "모델:"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.config.speech.gemini_model)
                            .desired_width(180.0)
                            .hint_text(t(lang, "비우면 언어 모델 설정의 Gemini 모델")),
                    );
                });
                ui.label(subtle(t(
                    lang,
                    "언어 모델 설정의 Gemini 키를 씁니다 · 오디오 1초에 32토큰으로 과금 · 20MB가 넘으면 Files API로 올린 뒤 지웁니다.",
                )));
            });

        ui.separator();
        ui.label(section_title(t(lang, "Gnani.ai 음성 (읽기·받아 적기)")));
        ui.label(egui::RichText::new(t(lang, NO_KOREAN)).color(crate::theme::warn_ink(ui)));
        self.gnani_key_field(ui);
        let g = &mut self.config.speech.gnani;
        ui.horizontal(|ui| {
            ui.label(t(lang, "주소:"));
            ui.add(
                egui::TextEdit::singleline(&mut g.base_url)
                    .desired_width(260.0)
                    .hint_text(speech::GNANI_BASE),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "읽기 모델:"));
            combo(
                ui,
                "gnani-tts-model",
                &mut g.tts_model,
                &speech::GNANI_TTS_MODELS,
            );
            ui.label(t(lang, "목소리:"));
            let voices = speech::gnani_voices(&g.tts_model);
            combo(ui, "gnani-tts-voice", &mut g.tts_voice, &voices);
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "읽기 언어:"));
            combo(
                ui,
                "gnani-tts-lang",
                &mut g.tts_language,
                &speech::GNANI_TTS_LANGUAGES,
            );
            ui.label(t(lang, "속도:"));
            let range = if g.tts_model == "timbre-v2.5" {
                0.85..=1.15
            } else {
                0.8..=1.2
            };
            ui.add(egui::Slider::new(&mut g.tts_speed, range).step_by(0.05));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "받아 적기 모델:"));
            combo(
                ui,
                "gnani-stt-model",
                &mut g.stt_model,
                &speech::GNANI_STT_MODELS,
            );
            ui.label(t(lang, "받아 적기 언어:"));
            combo(
                ui,
                "gnani-stt-lang",
                &mut g.stt_language,
                &speech::GNANI_STT_LANGUAGES,
            );
            ui.label(t(lang, "형식:"));
            combo(
                ui,
                "gnani-stt-format",
                &mut g.stt_format,
                &speech::GNANI_STT_FORMATS,
            );
        });
        ui.horizontal(|ui| {
            ui.label(t(lang, "화자 수 (화자 구분 시):"));
            ui.add(egui::DragValue::new(&mut g.speakers).range(1..=8));
        });
        g.sanitize();
        ui.label(subtle(t(
            lang,
            "키 하나로 언어 모델·읽기·받아 적기를 함께 씁니다. 요청은 1초에 1건, 동시에 1건만 보냅니다 · 무료 요금제는 하루 10만 토큰 · 읽기 1만 자당 ₹18 · 받아 적기 시간당 ₹20 (원화·달러 비용에는 들어가지 않습니다).",
        )));
    }
}

/// The speech engine row of an audio or speech-to-text node. True when it changed.
pub(crate) fn engine_fields(
    ui: &mut egui::Ui,
    lang: Lang,
    node: &mut PromptNode,
    salt: (&str, usize),
) -> bool {
    let before = (node.tts_engine, node.stt_engine);
    match node.mode {
        NodeMode::Audio => {
            // Wrapped: in some languages the two were wider than the side page.
            ui.horizontal_wrapped(|ui| {
                ui.label(t(lang, "음성 엔진:"));
                egui::ComboBox::from_id_salt((salt, "tts-engine"))
                    .selected_text(match node.tts_engine {
                        TtsEngine::Windows => t(lang, "Windows 음성"),
                        TtsEngine::Gnani => "Gnani.ai",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut node.tts_engine,
                            TtsEngine::Windows,
                            t(lang, "Windows 음성"),
                        );
                        ui.selectable_value(&mut node.tts_engine, TtsEngine::Gnani, "Gnani.ai");
                    });
            });
            if node.tts_engine == TtsEngine::Gnani {
                ui.label(subtle(t(lang, NO_KOREAN)));
            }
        }
        NodeMode::Transcribe => {
            ui.horizontal_wrapped(|ui| {
                ui.label(t(lang, "받아 적기 엔진:"));
                egui::ComboBox::from_id_salt((salt, "stt-engine"))
                    .selected_text(node.stt_engine.map_or(t(lang, "설정 따름"), |e| e.label()))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut node.stt_engine, None, t(lang, "설정 따름"));
                        for e in SttEngine::ALL {
                            ui.selectable_value(&mut node.stt_engine, Some(e), e.label());
                        }
                    });
            });
            if node.stt_engine.is_some_and(|e| !e.korean()) {
                ui.label(subtle(t(lang, NO_KOREAN)));
            }
            ui.label(subtle(t(lang, CONSENT)));
        }
        _ => {}
    }
    (node.tts_engine, node.stt_engine) != before
}
