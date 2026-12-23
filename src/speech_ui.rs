//! Settings and node controls for speech: the speech-to-text engines (RTZR, CLOVA Speech,
//! OpenAI, Gemini, Gnani), Gemini's and Gnani's voices, and the picture engines.

use crate::i18n::t;
use crate::node::{NodeMode, PromptNode};
use crate::picture::{self, Aspect, ImageEngine, ImageQuality, ImageSize};
use crate::speech::{self, SttEngine, TtsEngine};
use crate::state::App;
use crate::store::{Provider, ProviderProfile};
use crate::theme::{section_title, subtle};
use eframe::egui;

/// Said wherever a recording is picked to be sent: whose voices are in it.
pub(crate) const CONSENT: &str = "다른 사람의 목소리가 담긴 녹음은 동의를 받은 것만 올리세요. 동의 없는 녹음은 여러 나라에서 불법입니다.";

/// Gnani does not read or write Korean; said wherever a Gnani language is picked.
const NO_KOREAN: &str = "Gnani.ai는 한국어를 지원하지 않습니다 (인도 언어와 en-IN만). 한국어 녹음은 RTZR·CLOVA·OpenAI·Gemini를 쓰세요.";

/// Said on an image node on the free service (`picture` sends them).
pub(crate) const SENT_OUT: &str = "프롬프트와 입력 글의 앞 500자가 그림을 만드는 외부 서비스 Pollinations.ai로 나갑니다. 개인정보나 비밀은 넣지 마세요.";

/// Said on an image node on a paid engine.
pub(crate) const PICTURE_PAID: &str =
    "프롬프트, 입력 글, 함께 보내는 그림이 {engine}로 나갑니다. 한 장에 약 {usd}입니다.";

/// Said on an audio node read by Gemini.
pub(crate) const VOICE_PAID: &str = "글이 Google Gemini로 나갑니다. 소리 10분에 약 {usd}입니다. 듣는 사람에게 AI 목소리라고 알려 주세요.";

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
        ui.separator();
        ui.label(section_title(t(
            lang,
            "그림·음성 모델 (언어 모델 설정의 키 사용)",
        )));
        let (image, voice) = (
            &mut self.config.image_models,
            &mut self.config.speech.gemini_voice,
        );
        for (what, salt, value, options) in [
            (
                format!("Gemini · {}:", t(lang, "이미지")),
                "gemini-image-model",
                &mut image.gemini_model,
                &picture::GEMINI_MODELS[..],
            ),
            (
                format!("OpenAI · {}:", t(lang, "이미지")),
                "openai-image-model",
                &mut image.openai_model,
                &picture::OPENAI_MODELS[..],
            ),
            (
                format!("Gemini · {}:", t(lang, "오디오")),
                "gemini-voice-model",
                &mut voice.model,
                &crate::voice::MODELS[..],
            ),
            (
                t(lang, "목소리:").to_string(),
                "gemini-voice",
                &mut voice.voice,
                &crate::voice::VOICES[..],
            ),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.label(what);
                combo(ui, salt, value, options);
            });
        }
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
                            .hint_text(crate::transcribe::GEMINI_TRANSCRIBE),
                    );
                });
                ui.label(subtle(t(
                    lang,
                    "언어 모델 설정의 Gemini 키를 씁니다 · 1분에 약 $0.0032 · 15분이 넘거나 길이를 모르는 녹음의 화자 구분은 언어 모델이 합니다 · 20MB가 넘으면 Files API로 올린 뒤 지웁니다.",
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

/// A box to pick one of a few values.
fn pick<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    value: &mut T,
    options: &[T],
    name: impl Fn(T) -> String,
) {
    egui::ComboBox::from_id_salt(salt)
        .selected_text(name(*value))
        .show_ui(ui, |ui| {
            for o in options {
                ui.selectable_value(value, *o, name(*o));
            }
        });
}

/// An image node's engine and what that engine takes.
fn picture_fields(
    ui: &mut egui::Ui,
    cfg: &crate::store::AppConfig,
    node: &mut PromptNode,
    salt: (&str, usize),
) {
    let lang = cfg.lang;
    let o = &mut node.image;
    ui.horizontal_wrapped(|ui| {
        ui.label(t(lang, "그림 엔진:"));
        pick(
            ui,
            (salt, "engine"),
            &mut o.engine,
            &ImageEngine::ALL,
            |e| e.label().to_string(),
        );
    });
    // A row each: side by side the name stayed behind when its box went to the next line.
    ui.horizontal_wrapped(|ui| {
        ui.label(t(lang, "비율:"));
        pick(ui, (salt, "aspect"), &mut o.aspect, &Aspect::ALL, |a| {
            a.text().unwrap_or_else(|| t(lang, "자동").to_string())
        });
    });
    if o.engine == ImageEngine::Pollinations {
        ui.label(subtle(t(lang, "무료 · 45초에 한 장 · 768픽셀까지")));
        ui.label(subtle(t(lang, SENT_OUT)));
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("{}:", t(lang, "크기")));
        pick(ui, (salt, "size"), &mut o.size, &ImageSize::ALL, |s| {
            s.text().to_string()
        });
    });
    if o.engine == ImageEngine::OpenAi {
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "품질:"));
            pick(
                ui,
                (salt, "quality"),
                &mut o.quality,
                &ImageQuality::ALL,
                |q| {
                    let name = match q {
                        ImageQuality::Low => t(lang, "낮음"),
                        ImageQuality::Medium => t(lang, "중간"),
                        ImageQuality::High => t(lang, "높음"),
                    };
                    name.to_string()
                },
            );
        });
    }
    ui.checkbox(&mut o.transparent, t(lang, "투명 배경"));
    ui.checkbox(&mut o.references, t(lang, "연결된 노드의 그림도 보내기"));
    ui.checkbox(
        &mut o.refine,
        t(lang, "이 카드의 그림을 프롬프트대로 고치기"),
    );
    let usd = picture::expected(o, cfg.image_models.model(o.engine), 0).1;
    let usd = crate::pricing::format_cost(usd);
    ui.label(subtle(
        t(lang, PICTURE_PAID)
            .replace("{engine}", o.engine.label())
            .replace("{usd}", &usd),
    ));
}

/// The voice, style and second speaker of an audio node read by Gemini.
fn voice_fields(
    ui: &mut egui::Ui,
    cfg: &crate::store::AppConfig,
    node: &mut PromptNode,
    salt: (&str, usize),
) {
    let lang = cfg.lang;
    let v = &mut node.voice;
    let voices = |ui: &mut egui::Ui, key: &str, value: &mut String, none: &str| {
        let shown = if value.is_empty() {
            none
        } else {
            value.as_str()
        };
        egui::ComboBox::from_id_salt((salt, key))
            .selected_text(shown)
            .show_ui(ui, |ui| {
                ui.selectable_value(value, String::new(), none);
                for name in crate::voice::VOICES {
                    ui.selectable_value(value, name.to_string(), name);
                }
            });
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(t(lang, "목소리:"));
        voices(ui, "voice", &mut v.voice, t(lang, "설정 따름"));
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(t(lang, "둘째 목소리:"));
        voices(ui, "second", &mut v.second, t(lang, "없음"));
    })
    .response
    .on_hover_text(t(
        lang,
        "둘째 목소리를 고르면 두 사람의 대화로 읽습니다. 글을 '이름: 말' 줄로 쓰세요.",
    ));
    ui.horizontal_wrapped(|ui| {
        ui.label(t(lang, "말투 (예: 차분하게):"));
        ui.add(
            egui::TextEdit::singleline(&mut v.style)
                .id_salt((salt, "style"))
                .desired_width(180.0),
        );
    });
    // Ten minutes at 25 tokens a second.
    let used = crate::llm::Usage {
        calls: 1,
        output: 15_000,
        ..Default::default()
    };
    let usd = crate::pricing::cost(&cfg.speech.gemini_voice.model, &used, chrono::Utc::now());
    ui.label(subtle(
        t(lang, VOICE_PAID).replace("{usd}", &crate::pricing::format_cost(usd)),
    ));
}

/// The engine rows of an image, audio or speech-to-text node. True when they changed.
pub(crate) fn engine_fields(
    ui: &mut egui::Ui,
    cfg: &crate::store::AppConfig,
    node: &mut PromptNode,
    salt: (&str, usize),
) -> bool {
    let lang = cfg.lang;
    let before = node.engines();
    match node.mode {
        NodeMode::Image => picture_fields(ui, cfg, node, salt),
        NodeMode::Audio => {
            // Wrapped: in some languages the two were wider than the side page.
            ui.horizontal_wrapped(|ui| {
                ui.label(t(lang, "음성 엔진:"));
                egui::ComboBox::from_id_salt((salt, "tts-engine"))
                    .selected_text(match node.tts_engine {
                        TtsEngine::Windows => t(lang, "Windows 음성"),
                        TtsEngine::Gnani => "Gnani.ai",
                        TtsEngine::Gemini => "Google Gemini",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut node.tts_engine,
                            TtsEngine::Windows,
                            t(lang, "Windows 음성"),
                        );
                        ui.selectable_value(
                            &mut node.tts_engine,
                            TtsEngine::Gemini,
                            "Google Gemini",
                        );
                        ui.selectable_value(&mut node.tts_engine, TtsEngine::Gnani, "Gnani.ai");
                    });
            });
            if node.tts_engine == TtsEngine::Gnani {
                ui.label(subtle(t(lang, NO_KOREAN)));
            }
            if node.tts_engine == TtsEngine::Gemini {
                voice_fields(ui, cfg, node, salt);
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
    node.engines() != before
}
