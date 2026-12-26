//! Settings and node controls for speech: the speech-to-text engines (RTZR, CLOVA Speech,
//! OpenAI, Gemini, ElevenLabs, Gnani), the voices of Gemini, ElevenLabs and Gnani, and the
//! picture engines.

use crate::eleven::{self, ElevenConfig, Voice};
use crate::gui::OwnUndo as _;
use crate::i18n::t;
use crate::node::{NodeMode, PromptNode};
use crate::picture::{self, Aspect, ImageEngine, ImageQuality, ImageSize};
use crate::run::JobError;
use crate::speech::{self, SttEngine, TtsEngine};
use crate::state::{App, SettingsTab};
use crate::store::{Provider, ProviderProfile};
use crate::theme::{section_title, subtle};
use eframe::egui;
use std::sync::mpsc;

/// Said wherever a recording is picked to be sent: whose voices are in it.
pub(crate) const CONSENT: &str = "다른 사람의 목소리가 담긴 녹음은 동의를 받은 것만 올리세요. 동의 없는 녹음은 여러 나라에서 불법입니다.";

/// Gnani does not read or write Korean; said wherever a Gnani language is picked.
const NO_KOREAN: &str = "Gnani.ai는 한국어를 지원하지 않습니다 (인도 언어와 en-IN만). 한국어 녹음은 RTZR·CLOVA·OpenAI·Gemini를 쓰세요.";

/// Said on an image node on the free service (`picture` sends them).
pub(crate) const SENT_OUT: &str = "프롬프트와 입력 글의 앞 500자가 그림을 만드는 외부 서비스 Pollinations.ai로 나갑니다. 개인정보나 비밀은 넣지 마세요.";

/// Said on an image node on a paid engine.
pub(crate) const PICTURE_PAID: &str =
    "프롬프트, 입력 글, 함께 보내는 그림이 {engine}로 나갑니다. 한 장에 약 {usd}입니다.";

/// Said where an AI makes a file (`aimark`).
pub(crate) const MARKED: &str = "AI가 만든 파일의 속성에는 'AI-generated' 표시를 넣습니다.";

/// Said on an audio node read by Gemini.
pub(crate) const VOICE_PAID: &str = "글이 Google Gemini로 나갑니다. 소리 10분에 약 {usd}입니다. 듣는 사람에게 AI 목소리라고 알려 주세요.";

/// What a second voice does.
const TALK: &str = "둘째 목소리를 고르면 두 사람의 대화로 읽습니다. 글을 '이름: 말' 줄로 쓰세요.";

/// Said on an audio node read by ElevenLabs.
pub(crate) const ELEVEN_PAID: &str = "글이 ElevenLabs로 나갑니다. 1,000자에 약 {usd}입니다. 듣는 사람에게 AI 목소리라고 알려 주세요.";

/// ElevenLabs' terms, section 1(c): said where its voices are picked and at its key.
pub(crate) const ELEVEN_FREE: &str =
    "ElevenLabs 무료 요금제로 만든 목소리는 상업적으로 쓸 수 없습니다.";

/// The ElevenLabs account's voices, as the settings ask for them.
#[derive(Default)]
pub(crate) struct VoiceList {
    asked: Option<mpsc::Receiver<Result<Vec<Voice>, JobError>>>,
    /// What the last look came to: how many there are, or why none came.
    came: Option<Result<usize, JobError>>,
    /// The key of the last look. Another one is looked up by itself.
    with: String,
    /// "No key" leads here: the part opens, with the cursor in its key box.
    pub(crate) wanted: bool,
}

/// A price as a service's own list has it.
fn dollars(usd: Option<f64>) -> String {
    usd.map_or_else(|| "—".to_string(), |usd| format!("${usd:.2}"))
}

/// A box to pick one of the account's voices. `none`: what no choice reads as.
fn voice_box(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    value: &mut String,
    voices: &[Voice],
    none: &str,
) {
    let shown = match value.trim() {
        "" => none,
        id => eleven::name_of(voices, id),
    };
    egui::ComboBox::from_id_salt(salt)
        .selected_text(shown)
        .truncate()
        .show_ui(ui, |ui| {
            ui.selectable_value(value, String::new(), none);
            for v in voices {
                let mut text = v.name.clone();
                if !v.about.is_empty() {
                    text = format!("{text} · {}", v.about);
                }
                ui.selectable_value(value, v.id.clone(), text);
            }
        });
}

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

fn secret_field(ui: &mut egui::Ui, value: &mut String, hint: &str) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(value)
            .password(true)
            .desired_width(320.0)
            .hint_text(hint),
    )
    .own_undo()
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
            SttEngine::ElevenLabs => s.eleven.key().is_some(),
            SttEngine::Gnani => self.provider_ready(Provider::Gnani),
        }
    }

    /// Asks ElevenLabs, on a thread, which voices the account has.
    pub(crate) fn look_for_voices(&mut self) {
        let cfg = self.config.speech.eleven.clone();
        let Some(key) = cfg.key().filter(|_| self.voice_list.asked.is_none()) else {
            return;
        };
        self.voice_list.with.clone_from(&key);
        let lang = crate::transcribe::iso639(self.config.lang.code()).unwrap_or_default();
        let (tx, rx) = mpsc::channel();
        let started = std::thread::Builder::new()
            .name("elevenlabs-voices".into())
            .spawn(move || {
                let _ = tx.send(eleven::voices(&cfg, &key, &lang, &|| false));
            });
        self.voice_list.came = started.err().map(|e| Err(JobError::Other(e.to_string())));
        self.voice_list.asked = self.voice_list.came.is_none().then_some(rx);
    }

    /// Takes in the voices once they came.
    pub(crate) fn poll_voices(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.voice_list.asked else {
            return;
        };
        let answer = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err(JobError::Cancelled),
            Ok(answer) => answer,
        };
        self.voice_list.asked = None;
        let cfg = &mut self.config.speech.eleven;
        // The key was changed meanwhile: they are another account's.
        if cfg.key().as_ref() != Some(&self.voice_list.with) {
            return self.look_for_voices();
        }
        self.voice_list.came = Some(answer.map(|voices| {
            let has = |all: &[Voice]| all.iter().any(|v| v.id == cfg.voice);
            // One picked from the list that is not on the new one: another account's, or
            // one the service took away. A typed ID was on neither.
            if cfg.voice.trim().is_empty() || (has(&cfg.voices) && !has(&voices)) {
                cfg.voice = voices.first().map(|v| v.id.clone()).unwrap_or_default();
            }
            cfg.voices = voices;
            cfg.voices.len()
        }));
        self.mark_dirty();
    }

    /// Settings › Model › ElevenLabs: one key for its voices and its transcripts.
    fn settings_eleven(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        let state = if self.stt_ready(SttEngine::ElevenLabs) {
            t(lang, "준비됨")
        } else {
            t(lang, "키 없음")
        };
        egui::CollapsingHeader::new(format!("ElevenLabs · {state}"))
            .id_salt("eleven")
            .open(self.voice_list.wanted.then_some(true))
            .show(ui, |ui| self.eleven_fields(ui));
    }

    fn eleven_fields(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        let asking = self.voice_list.asked.is_some();
        let ready = self.stt_ready(SttEngine::ElevenLabs);
        let cfg = &mut self.config.speech.eleven;
        let hour = eleven::hearing_usd(3600.0, false);
        ui.label(subtle(
            t(
                lang,
                "글과 녹음이 ElevenLabs로 나갑니다 · 읽기 1,000자에 약 {read}, 받아 적기 1시간에 약 {hear} · 키는 이 PC에 암호화해 보관하고 내보내기·공유에서 뺍니다.",
            )
            .replace("{read}", &dollars(eleven::usd_per_1000(&cfg.model)))
            .replace("{hear}", &dollars(Some(hour))),
        ));
        ui.label(subtle(t(lang, ELEVEN_FREE)));
        let mut look = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{}:", t(lang, "API 키")));
            if ui.link("elevenlabs.io").clicked() {
                crate::gui::open_external(eleven::KEY_PAGE);
            }
        });
        let hint = t(lang, "API 키 (비우면 {env} 환경 변수)").replace("{env}", eleven::KEY_ENV);
        let field = secret_field(ui, &mut cfg.api_key, &hint);
        // Asked for by a run without a key. Kept until the box is there: the part opens in
        // the frame after.
        if std::mem::take(&mut self.voice_list.wanted) {
            field.request_focus();
            field.scroll_to_me(Some(egui::Align::Center));
        }
        // A key just typed or pasted: its voices without another press.
        if field.lost_focus() {
            look = cfg.key().is_some_and(|key| key != self.voice_list.with);
        }
        let ElevenConfig { voice, voices, .. } = cfg;
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "목소리:"));
            voice_box(ui, "eleven-voice", voice, voices, t(lang, "자동"));
            let sample = voices.iter().find(|v| v.id == *voice);
            if let Some(sample) = sample.filter(|v| !v.sample.is_empty())
                && ui.small_button(t(lang, "미리 듣기")).clicked()
            {
                crate::gui::open_external(&sample.sample);
            }
            let button = egui::Button::new(t(lang, "목소리 불러오기")).small();
            look |= ui.add_enabled(ready && !asking, button).clicked();
        });
        let said = match (asking, &self.voice_list.came) {
            (true, _) => t(lang, "확인하는 중…").to_string(),
            (false, Some(Ok(0))) => t(lang, eleven::NO_VOICES).to_string(),
            (false, Some(Ok(n))) => {
                t(lang, "목소리 {n}개를 불러왔습니다.").replace("{n}", &n.to_string())
            }
            (false, Some(Err(e))) => e.display(lang),
            (false, None) => String::new(),
        };
        if !said.is_empty() {
            ui.label(subtle(said));
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "목소리 ID:"));
            ui.add(egui::TextEdit::singleline(voice).desired_width(220.0));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "읽기 모델:"));
            combo(ui, "eleven-model", &mut cfg.model, &eleven::MODELS);
        });
        let acts = eleven::acts(&cfg.model);
        let mut own = cfg.stability.is_some();
        let text = t(lang, "목소리 설정 직접 조절 (끄면 ElevenLabs에 저장된 값)");
        if ui.checkbox(&mut own, text).changed() {
            cfg.stability = own.then_some(0.5);
            cfg.speed = own.then_some(1.0);
        }
        if let Some(steady) = &mut cfg.stability {
            ui.horizontal_wrapped(|ui| {
                ui.label(t(lang, "안정감:"));
                let step = if acts { 0.5 } else { 0.05 };
                ui.add(egui::Slider::new(steady, 0.0..=1.0).step_by(step));
            });
        }
        if let Some(speed) = cfg.speed.as_mut().filter(|_| !acts) {
            ui.horizontal_wrapped(|ui| {
                ui.label(t(lang, "속도:"));
                ui.add(egui::Slider::new(speed, 0.7..=1.2).step_by(0.05));
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "받아 적기 모델:"));
            combo(
                ui,
                "eleven-stt-model",
                &mut cfg.stt_model,
                &eleven::HEARING_MODELS,
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "주소:"));
            ui.add(
                egui::TextEdit::singleline(&mut cfg.base_url)
                    .desired_width(260.0)
                    .hint_text(eleven::BASE),
            );
        });
        if look {
            self.look_for_voices();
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
                "ISO 639-1 (ko·en·ja…). OpenAI·Gemini·ElevenLabs·RTZR whisper에 보냅니다. CLOVA와 Gnani는 아래 각자의 언어를 씁니다",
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
        self.settings_eleven(ui);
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
        ui.label(subtle(t(lang, MARKED)));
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
    ui.label(subtle(t(lang, MARKED)));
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
    .on_hover_text(t(lang, TALK));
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
    ui.label(subtle(t(lang, MARKED)));
}

/// The voices of an audio node read by ElevenLabs.
fn eleven_voice_fields(
    ui: &mut egui::Ui,
    cfg: &crate::store::AppConfig,
    node: &mut PromptNode,
    salt: (&str, usize),
) {
    let lang = cfg.lang;
    let ElevenConfig { voices, model, .. } = &cfg.speech.eleven;
    let v = &mut node.eleven;
    if voices.is_empty() {
        let place = format!("{} → {}", t(lang, "설정"), SettingsTab::Model.label(lang));
        ui.label(subtle(
            t(
                lang,
                "{where}의 ElevenLabs에 API 키를 넣으면 계정의 목소리를 고를 수 있습니다.",
            )
            .replace("{where}", &place),
        ));
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(t(lang, "목소리:"));
        voice_box(
            ui,
            (salt, "eleven-voice"),
            &mut v.voice,
            voices,
            t(lang, "설정 따름"),
        );
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(t(lang, "둘째 목소리:"));
        voice_box(
            ui,
            (salt, "eleven-second"),
            &mut v.second,
            voices,
            t(lang, "없음"),
        );
    })
    .response
    .on_hover_text(t(lang, TALK));
    if eleven::acts(model) {
        ui.label(subtle(t(
            lang,
            "글에 [whispers], [laughs] 같은 태그를 넣으면 그대로 연기합니다.",
        )));
    }
    let usd = dollars(eleven::usd_per_1000(model));
    ui.label(subtle(t(lang, ELEVEN_PAID).replace("{usd}", &usd)));
    ui.label(subtle(t(lang, ELEVEN_FREE)));
    ui.label(subtle(t(lang, MARKED)));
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
                pick(
                    ui,
                    (salt, "tts-engine"),
                    &mut node.tts_engine,
                    &TtsEngine::ALL,
                    |e| e.label(lang).to_string(),
                );
            });
            if node.tts_engine == TtsEngine::Gnani {
                ui.label(subtle(t(lang, NO_KOREAN)));
            }
            if node.tts_engine == TtsEngine::Gemini {
                voice_fields(ui, cfg, node, salt);
            }
            if node.tts_engine == TtsEngine::ElevenLabs {
                eleven_voice_fields(ui, cfg, node, salt);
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
