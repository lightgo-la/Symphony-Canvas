//! Settings, about, and tool windows.

use std::time::{Duration, Instant};

use eframe::egui;

use crate::agent::ToolRule;
use crate::gui::OwnUndo as _;
use crate::i18n::{Lang, t};
use crate::mcp::McpServerConfig;
use crate::state::{App, SettingsTab};
use crate::store::Provider;
use crate::theme::{
    COBALT, Theme, bold, output_frame, output_text, palette, section_title, subtle,
    text_scroll_source, theme_button,
};

/// One-click blueprint descriptions (i18n keys).
/// A click in the skill settings, applied after the list is drawn.
enum SkillUi {
    /// (name, location): names can repeat across folders and servers.
    Approve(String, String),
    Revoke(String, String),
    Spread(String),
    AddCanvas(String),
    Trigger(String),
    Upload(String),
    Rescan,
    Export,
    AddDir,
    RemoveDir(usize),
}

/// Where the source is (`Cargo.toml`).
pub(crate) const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
/// Who licenses it, and where to write.
const LICENSOR: &str = "yhlee / lightgo1230@gmail.com";

/// The blueprint window as it first opens.
const BLUEPRINT_SIZE: [f32; 2] = [580.0, 620.0];

/// A row of a list pressed anywhere on it, as the menus' rows are: `add` draws what it says.
fn pick_row(
    ui: &mut egui::Ui,
    pal: &crate::theme::Palette,
    salt: impl std::hash::Hash + std::fmt::Debug,
    name: &str,
    enabled: bool,
    add: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let row = ui.scope_builder(egui::UiBuilder::new().id_salt(salt).sense(sense), |ui| {
        let resp = ui.response();
        let ink = if !enabled {
            0.0
        } else if resp.is_pointer_button_down_on() {
            0.22
        } else if resp.hovered() || resp.has_focus() {
            0.1
        } else {
            0.0
        };
        egui::Frame::new()
            .fill(crate::theme::mix(pal.window, pal.accent, ink))
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                // A press on the words is a press on the row.
                ui.style_mut().interaction.selectable_labels = false;
                add(ui);
            });
    });
    let resp = row.response;
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Said before anything is made (Korea's AI Basic Act, article 31): on the first canvas and
/// in the About window.
pub(crate) const MADE_BY_AI: &str = "생성형 AI로 글, 그림, 목소리를 만드는 앱입니다. AI의 답은 틀릴 수 있으니 중요한 내용은 확인하세요.";

/// What the terms of a search API ask of the person using it.
pub(crate) const BRAVE_TERMS: &str = "Brave 약관은 검색 결과를 저장하거나 AI 모델을 학습시키는 데 쓰는 것을 금지합니다. '{mode}' 노드의 결과는 캔버스에 저장되니, 남겨 둘 결과에는 다른 검색을 쓰세요.";
pub(crate) const SERPER_TERMS: &str = "Serper는 Google과 관계없는 회사이며 Google 검색 결과를 모아 보내 줍니다. 찾은 글과 그림의 권리는 그 사이트에 있습니다.";

const AUTO_WEB_HINT: &str = "키가 있는 검색 API를 고르면 작동합니다. AI가 검색이 필요하다고 보면 검색어를 그 회사로 보내고, 찾은 글로 다시 답합니다. 이때는 AI를 한 번 더 부릅니다.";

/// What to know about copyright, AI results and personal data, in Korean and English.
pub(crate) const USE_NOTES: [&str; 2] = [include_str!("legal/ko.md"), include_str!("legal/en.md")];
/// Its row in the About window, and its window's title.
const USE_ROW: (&str, &str) = (
    "이용 안내와 개인정보",
    "저작권, 영상 사이트의 약관, AI 표시, 데이터가 가는 곳",
);

impl App {
    /// Settings → skills: folders, the skills found, approval and the skill tools.
    pub(crate) fn settings_skills(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        self.ensure_skills();
        let mut todo: Vec<SkillUi> = Vec::new();
        ui.label(section_title(t(lang, "스킬 (Agent Skills)")));
        ui.label(subtle(t(
            lang,
            "SKILL.md 폴더입니다. 승인한 스킬만 노드에 붙고, 파일이 하나라도 바뀌면 다시 승인해야 합니다. 스크립트는 이 PC에서 실행하지 않습니다.",
        )));
        ui.horizontal_wrapped(|ui| {
            let mut changed = ui
                .checkbox(
                    &mut self.config.skills_agents,
                    t(lang, "~/.agents/skills 읽기"),
                )
                .changed();
            changed |= ui
                .checkbox(
                    &mut self.config.skills_claude,
                    t(lang, "~/.claude/skills 읽기"),
                )
                .changed();
            if changed {
                self.mark_dirty();
                todo.push(SkillUi::Rescan);
            }
            if ui.button(t(lang, "폴더 추가")).clicked() {
                todo.push(SkillUi::AddDir);
            }
            if ui.button(t(lang, "다시 찾기")).clicked() {
                todo.push(SkillUi::Rescan);
            }
            if let Some(dir) = Self::app_skills_dir()
                && ui.button(t(lang, "앱 스킬 폴더 열기")).clicked()
            {
                let _ = std::fs::create_dir_all(&dir);
                crate::gui::open_external(&dir);
            }
        });
        for (i, d) in self.config.skill_dirs.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(subtle(d));
                if ui
                    .small_button("×")
                    .on_hover_text(t(lang, "이 스킬 폴더 빼기"))
                    .clicked()
                {
                    todo.push(SkillUi::RemoveDir(i));
                }
            });
        }
        for note in &self.skill_notes {
            ui.label(subtle(crate::i18n::translated(lang, note)));
        }
        let armed = self
            .upload_armed
            .as_ref()
            .filter(|(_, at)| at.elapsed() < std::time::Duration::from_secs(6))
            .map(|(n, _)| n.clone());
        egui::ScrollArea::vertical()
            .id_salt("skill-list")
            .max_height(260.0)
            .show(ui, |ui| {
                if self.skills.is_empty() && self.mcp_skills.is_empty() {
                    ui.label(subtle(t(lang, "찾은 스킬이 없습니다.")));
                }
                for s in self.skills.iter().chain(self.mcp_skills.iter()) {
                    let approved = crate::skills::is_approved(&self.config.skill_approvals, s);
                    let was = self
                        .config
                        .skill_approvals
                        .iter()
                        .any(|a| a.name == s.name && a.location == s.location());
                    ui.horizontal_wrapped(|ui| {
                        let mut about = s.description.clone();
                        if !s.license.is_empty() {
                            about.push_str(&format!("\n\nlicense: {}", s.license));
                        }
                        if !s.compatibility.is_empty() {
                            about.push_str(&format!("\ncompatibility: {}", s.compatibility));
                        }
                        ui.label(egui::RichText::new(&s.name).strong())
                            .on_hover_text(about);
                        ui.label(subtle(format!("{} · ~{} tok", s.origin.label(), s.tokens())));
                        let warn = crate::theme::warn_ink(ui);
                        let mut badge = |text: &str| {
                            ui.label(egui::RichText::new(text).small().color(warn));
                        };
                        if let Some(p) = &s.problem {
                            badge(p);
                        }
                        if s.needs.scripts {
                            badge(t(lang, "스크립트형"));
                        }
                        if s.needs.subagents {
                            badge(t(lang, "코디네이터형"));
                        }
                        if s.needs.other_product {
                            badge(t(lang, "다른 제품용"));
                        }
                        if s.context_fork {
                            badge(t(lang, "fork: 캔버스로 펼쳐 쓰세요"));
                        }
                        if s.metadata.contains_key("symphony-canvas") {
                            badge(t(lang, "캔버스 스킬"));
                        }
                        if s.metadata.contains_key("symphony-draft") {
                            badge(t(lang, "초안"));
                        }
                        if approved {
                            ui.label(egui::RichText::new(t(lang, "승인됨")).small().strong());
                            if ui.small_button(t(lang, "철회")).clicked() {
                                todo.push(SkillUi::Revoke(s.name.clone(), s.location()));
                            }
                        } else if s.problem.is_none() {
                            let label = if was { t(lang, "바뀜 — 다시 승인") } else { t(lang, "승인") };
                            if ui.small_button(label).clicked() {
                                todo.push(SkillUi::Approve(s.name.clone(), s.location()));
                            }
                        }
                        if approved
                            && !s.needs.scripts
                            && !s.needs.other_product
                            && ui
                                .small_button(t(lang, "캔버스로 펼치기"))
                                .on_hover_text(t(lang, "AI가 이 스킬의 절차를 노드 그래프로 만듭니다"))
                                .clicked()
                        {
                            todo.push(SkillUi::Spread(s.name.clone()));
                        }
                        if approved && s.canvas_file().is_some() && ui.small_button(t(lang, "하위 캔버스로 넣기")).clicked() {
                            todo.push(SkillUi::AddCanvas(s.name.clone()));
                        }
                        if approved && s.files.iter().any(|f| f.rel.ends_with("eval_queries.json")) && ui.small_button(t(lang, "트리거 평가")).clicked() {
                            todo.push(SkillUi::Trigger(s.name.clone()));
                        }
                        if approved && s.dir.is_some() {
                            let up = if armed.as_deref() == Some(s.name.as_str()) {
                                t(lang, "올리기 확인")
                            } else {
                                t(lang, "Claude에 올리기")
                            };
                            if ui
                                .small_button(up)
                                .on_hover_text(t(
                                    lang,
                                    "Claude 워크스페이스에 올립니다. 같은 워크스페이스의 모든 API 키가 읽고 지울 수 있습니다",
                                ))
                                .clicked()
                            {
                                todo.push(SkillUi::Upload(s.name.clone()));
                            }
                        }
                    });
                }
            });
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.skill_export_title)
                    .desired_width(160.0)
                    .hint_text(t(lang, "스킬 이름")),
            );
            if ui
                .button(t(lang, "선택한 노드를 스킬로 저장"))
                .on_hover_text(t(
                    lang,
                    "선택이 없으면 캔버스 전체를 SKILL.md + assets/canvas.json으로 저장합니다",
                ))
                .clicked()
            {
                todo.push(SkillUi::Export);
            }
        });
        if !self.skill_report.is_empty() {
            ui.label(&self.skill_report);
        }
        if self.trigger_check(false) && ui.button(t(lang, "취소")).clicked() {
            self.trigger_check(true);
        }
        for action in todo {
            match action {
                SkillUi::Approve(n, at) => self.approve_and_fetch(&n, &at),
                SkillUi::Revoke(n, at) => self.revoke_skill_at(&n, &at),
                SkillUi::Spread(n) => self.spread_skill(&n),
                SkillUi::AddCanvas(n) => {
                    self.add_skill_canvas(&n);
                }
                SkillUi::Trigger(n) => self.spawn_trigger_eval(&n),
                SkillUi::Upload(n) => {
                    if armed.as_deref() == Some(n.as_str()) {
                        self.upload_armed = None;
                        self.spawn_skill_upload(&n);
                    } else {
                        self.upload_armed = Some((n, std::time::Instant::now()));
                        self.skill_report = t(lang, "한 번 더 누르면 올립니다.").to_string();
                    }
                }
                SkillUi::Rescan => self.rescan_skills(),
                SkillUi::Export => {
                    let title = if self.skill_export_title.trim().is_empty() {
                        "canvas".to_string()
                    } else {
                        self.skill_export_title.trim().to_string()
                    };
                    self.skill_report = match self.export_canvas_skill(&title) {
                        Ok((dir, keys)) => {
                            let done = t(lang, "스킬로 저장했습니다: {dir}")
                                .replace("{dir}", &dir.display().to_string());
                            if keys.is_empty() {
                                done
                            } else {
                                let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
                                let note = t(
                                    lang,
                                    "키나 비밀번호처럼 보이는 글이 든 노드가 있으니 넘기기 전에 확인하세요: {names}",
                                )
                                .replace("{names}", &crate::state::some_names(&keys));
                                format!("{done} {note}")
                            }
                        }
                        Err(e) => e,
                    };
                }
                SkillUi::AddDir => {
                    self.file_dialogs
                        .ask(crate::filedialog::FileFor::SkillDir, self.config.lang);
                }
                SkillUi::RemoveDir(i) => {
                    if i < self.config.skill_dirs.len() {
                        self.config.skill_dirs.remove(i);
                        self.mark_dirty();
                        self.rescan_skills();
                    }
                }
            }
        }
    }
}

impl App {
    /// Records the modal window's previous-frame rect into the overlay staging.
    /// Keeps wheel/pinch zoom from reaching the canvas behind the modal.
    pub(crate) fn stage_modal_rect(&mut self, ctx: &egui::Context, id: &str) {
        if let Some(r) = ctx.memory(|m| m.area_rect(egui::Id::unique(id))) {
            self.overlay_staging
                .push([r.min.x, r.min.y, r.max.x, r.max.y]);
        }
    }

    /// The app changed its look for the person: said on the canvas until it is read, with
    /// the old look a click away. In the status line alone it was gone after a few seconds,
    /// and who had picked the light theme on purpose had to find where to put it back
    /// (12-24, D1, D2).
    pub(crate) fn render_design_note(&mut self, ctx: &egui::Context) {
        use crate::gui::Weight::{Plain, Primary};
        let lang = self.config.lang;
        let Some(cr) = self
            .central_rect
            .filter(|_| self.config.design_note && !self.shooting)
        else {
            return;
        };
        if self.modal_open() {
            return;
        }
        let pal = palette(self.config.theme);
        let mut close = false;
        let mut back = false;
        let mut choose = false;
        let width = (cr[2] - cr[0] - 24.0).clamp(220.0, 440.0);
        let shown = egui::Area::new(egui::Id::unique("design-note"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(egui::pos2((cr[0] + cr[2]) / 2.0, cr[3] - 54.0))
            .show(ctx, |ui| {
                egui::Frame::default()
                    .fill(pal.window)
                    .stroke(ui.visuals().widgets.inactive.bg_stroke)
                    .shadow(ui.visuals().popup_shadow)
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(width);
                        ui.label(t(lang, crate::state::DESIGN_NOTE));
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            let press = |ui: &mut egui::Ui, text: &'static str, weight| {
                                crate::gui::weighted_button(ui, &pal, t(lang, text), weight, true)
                                    .clicked()
                            };
                            close |= press(ui, "이대로 쓰기", Primary);
                            choose |= press(ui, "디자인 고르기", Plain);
                            back |= press(ui, "이전 테마로", Plain);
                        });
                    });
            });
        let r = shown.response.rect;
        self.overlay_staging
            .push([r.min.x, r.min.y, r.max.x, r.max.y]);
        if back {
            self.config.theme = crate::theme::Theme::Light;
            self.mark_dirty();
        }
        if choose {
            self.settings_tab = SettingsTab::View;
            self.show_settings = true;
        }
        if close || back || choose {
            self.config.design_note = false;
            self.dirty = true;
        }
    }

    pub(crate) fn render_settings(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;

        if !self.show_settings {
            return;
        }
        // Open modals only: records the previous-frame rect as an overlay (to block wheel zoom).
        self.stage_modal_rect(ctx, "modal-settings");
        let mut open = true;
        // The shell keeps it inside the screen; the body scrolls below the tabs.
        crate::gui::Shell::new(
            "modal-settings",
            crate::gui::Icon::Gear,
            t(lang, "설정"),
            lang,
            self.config.theme,
        )
        .subtitle(t(lang, "AI·키·연결과 앱 설정"))
        .size(520.0, 580.0)
        .min_size(380.0, 300.0)
        .show(ctx, &mut open, |ui| {
            // One tab per kind of setting: the AI tab held eleven sections in one scroll.
            crate::menupage::settings_tab_strip(
                ui,
                lang,
                self.config.theme,
                &mut self.settings_tab,
            );
            ui.add_space(4.0);
            ui.separator();
            // Scrolls so content is not clipped on small screens; each tab keeps its own place
            // (they shared one, so a tab opened as far down as the last one was scrolled).
            egui::ScrollArea::vertical()
                .id_salt(("settings-tab-scroll", self.settings_tab))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    self.settings_tab_body(ui, self.settings_tab, ctx);
                    ui.add_space(6.0);
                    ui.label(subtle(t(lang, "설정은 바뀌는 대로 저장됩니다.")));
                });
        });
        self.show_settings = open;
    }

    /// One tab of the settings window, and the change check that saves it.
    pub(crate) fn settings_tab_body(
        &mut self,
        ui: &mut egui::Ui,
        tab: SettingsTab,
        ctx: &egui::Context,
    ) {
        // Marks dirty only on change: avoids disk writes while the window sits open.
        // Only input can change a setting; idle frames skip formatting the whole config.
        let input = ui.input(|i| !i.events.is_empty() || i.pointer.any_down());
        let before = input.then(|| (format!("{:?}", self.config), self.session_key.clone()));
        match tab {
            SettingsTab::Model => {
                self.settings_model(ui);
                ui.separator();
                self.settings_speech(ui);
                ui.separator();
                self.settings_presets(ui);
            }
            SettingsTab::Run => self.settings_run(ui),
            SettingsTab::Approvals => self.settings_approvals(ui),
            SettingsTab::WebFiles => {
                self.settings_web_files(ui);
                // The AI analysis settings (sites to leave out) were only in the live results
                // window, once an analysis had run.
                ui.separator();
                self.render_live_ai_settings(ui);
            }
            SettingsTab::Knowledge => {
                self.knowledge_settings(ui);
                ui.separator();
                self.settings_skills(ui);
            }
            SettingsTab::Alerts => {
                self.settings_alarm(ui);
                ui.separator();
                self.settings_otel(ui);
            }
            SettingsTab::Mcp => self.settings_mcp(ui),
            SettingsTab::View => self.settings_view(ui, ctx),
        }
        self.sync_saved_key();
        if before.is_some_and(|b| (format!("{:?}", self.config), self.session_key.clone()) != b) {
            self.mark_dirty();
        }
    }

    /// Every tab but MCP, one after another: what the tests of the settings drive.
    #[cfg(test)]
    pub(crate) fn settings_ai(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        for tab in SettingsTab::ALL {
            if tab != SettingsTab::Mcp {
                self.settings_tab_body(ui, tab, &ctx);
            }
        }
    }

    /// Settings › View: language, theme, image size.
    pub(crate) fn settings_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.settings_looks(ui, ctx);
        #[cfg(windows)]
        self.windows_settings(ui);
    }

    fn settings_looks(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let lang = self.config.lang;
        ui.label(section_title(t(lang, "언어·테마")));
        ui.horizontal(|ui| {
            ui.label(t(lang, "언어"));
            let prev_lang = self.config.lang;
            egui::ComboBox::from_id_salt("app-lang")
                .selected_text(self.config.lang.label())
                .height(360.0)
                .show_ui(ui, |ui| {
                    // Each language in its own name and script.
                    for each in Lang::ALL {
                        ui.selectable_value(&mut self.config.lang, each, each.label());
                    }
                });
            ui.label(t(lang, "테마"));
            let prev_theme = self.config.theme;
            // The plain ones, light and dark apart, each with its look; the gradients are
            // picked by their pictures below. All 54 stood here in one list of names, the
            // gradients at its end and once more below (12-24, D8).
            egui::ComboBox::from_id_salt("app-theme")
                .selected_text(self.config.theme.label(lang))
                .height(420.0)
                .show_ui(ui, |ui| {
                    for (dark, heading) in [
                        (false, t(lang, "밝은 테마")),
                        (true, t(lang, "어두운 테마")),
                    ] {
                        ui.label(subtle(heading));
                        for theme in Theme::ALL {
                            if crate::gradient::of(theme).is_some() || palette(theme).dark != dark {
                                continue;
                            }
                            ui.horizontal(|ui| {
                                let size = egui::vec2(34.0, 20.0);
                                let (rect, pic) =
                                    ui.allocate_exact_size(size, egui::Sense::click());
                                crate::gradient::thumb(ui.painter(), rect, theme);
                                ui.selectable_value(
                                    &mut self.config.theme,
                                    theme,
                                    theme.label(lang),
                                );
                                if pic.clicked() {
                                    self.config.theme = theme;
                                }
                            });
                        }
                    }
                });
            let (rect, _) = ui.allocate_exact_size(egui::vec2(44.0, 24.0), egui::Sense::hover());
            crate::gradient::thumb(ui.painter(), rect, self.config.theme);
            if self.config.lang != prev_lang || self.config.theme != prev_theme {
                crate::theme::apply_meta_theme(ctx, self.config.theme);
                self.mark_dirty();
            }
        });
        ui.add_space(6.0);
        ui.label(section_title(t(lang, "그라디언트 디자인")));
        ui.add_space(2.0);
        if crate::gradient::swatches(ui, lang, &mut self.config.theme) {
            crate::theme::apply_meta_theme(ctx, self.config.theme);
            self.mark_dirty();
        }
        ui.separator();
        ui.label(section_title(t(lang, "화면 크기")));
        let mut pct = (self.config.ui_scale * 100.0).round();
        if ui
            .add(
                egui::Slider::new(&mut pct, 80.0..=160.0)
                    .step_by(10.0)
                    .suffix("%")
                    .text(t(lang, "글자·버튼 크기")),
            )
            .on_hover_text(t(
                lang,
                "앱 전체의 글자와 버튼을 키우거나 줄입니다 (캔버스 줌과 별개)",
            ))
            .changed()
        {
            self.config.ui_scale = (pct / 100.0).clamp(0.8, 1.6);
        }
        ui.separator();
        ui.label(section_title(t(lang, "이미지 표시 크기")));
        ui.add(
            egui::Slider::new(&mut self.config.image_h, 80.0..=600.0)
                .suffix("px")
                .text(t(lang, "출력 이미지 높이")),
        );
        ui.label(subtle(t(
            lang,
            "결과 패널·라이브 창·출력 창의 이미지에 함께 적용됩니다.",
        )));
    }

    /// About window: shows version, license, key policy and where the source is.
    pub(crate) fn render_about(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;

        if !self.show_about {
            return;
        }
        self.stage_modal_rect(ctx, "modal-about");
        let mut open = true;
        let mut close_req = false;
        let pal = palette(self.config.theme);
        let version = format!("{} {}", t(lang, "버전"), env!("CARGO_PKG_VERSION"));
        crate::gui::Shell::new(
            "modal-about",
            crate::gui::Icon::Info,
            "Symphony Canvas",
            lang,
            self.config.theme,
        )
        .subtitle(&version)
        .size(420.0, 520.0)
        .fixed()
        .scroll()
        .show(ctx, &mut open, |ui| {
            ui.label(t(
                lang,
                "노드형 멀티 프롬프트 캔버스 (Claude·OpenAI·Gemini·DeepSeek·Meta·Ollama + MCP)",
            ));
            ui.label(subtle(t(lang, MADE_BY_AI)));
            let license = format!("{} · {LICENSOR}", t(lang, "라이선스: Apache-2.0"));
            // Selectable: the address is there to be copied.
            ui.add(egui::Label::new(subtle(&license)).selectable(true));
            ui.label(subtle(t(
                lang,
                "API 키는 '이 PC에 키 저장'을 켤 때만 디스크에 저장됩니다.",
            )));
            ui.label(subtle(t(
                lang,
                "언급된 타사 상표는 호환성 표시용이며 제휴 관계가 아닙니다.",
            )));
            ui.add_space(8.0);
            // The address itself is on the row: it can be read where no browser opens.
            if crate::gui::action_row(
                ui,
                &pal,
                crate::gui::Icon::Globe,
                "GitHub",
                REPOSITORY,
                false,
            )
            .clicked()
                && !crate::gui::open_external(REPOSITORY)
            {
                self.status = t(lang, "브라우저를 열지 못했습니다.").to_string();
            }
            ui.add_space(4.0);
            self.newer_row(ui, &pal);
            ui.add_space(4.0);
            if crate::gui::action_row(
                ui,
                &pal,
                crate::gui::Icon::Doc,
                t(lang, "오픈소스 라이선스 고지"),
                t(lang, "함께 쓰는 크레이트·글꼴의 라이선스 전문"),
                false,
            )
            .clicked()
            {
                (self.notices_open, self.notices_use) = (true, false);
                close_req = true;
            }
            ui.add_space(4.0);
            let (title, about) = USE_ROW;
            let icon = crate::gui::Icon::Doc;
            if crate::gui::action_row(ui, &pal, icon, t(lang, title), t(lang, about), false)
                .clicked()
            {
                (self.notices_open, self.notices_use) = (true, true);
                close_req = true;
            }
            ui.add_space(4.0);
            if crate::gui::action_row(
                ui,
                &pal,
                crate::gui::Icon::Keyboard,
                t(lang, "단축키 보기 (F1)"),
                t(lang, "키보드로 하는 모든 동작"),
                false,
            )
            .clicked()
            {
                self.shortcuts_open = true;
                close_req = true;
            }
            ui.add_space(4.0);
            self.feedback_rows(ui, &pal);
            if crate::gui::footer(ui, &pal, &[(t(lang, "닫기"), crate::gui::Weight::Plain)])
                .is_some()
            {
                close_req = true;
            }
        });
        if close_req {
            open = false;
        }
        self.show_about = open;
    }

    /// Words for the developer: written here, sent by the person from their own mail.
    fn feedback_rows(&mut self, ui: &mut egui::Ui, pal: &crate::theme::Palette) {
        use crate::share::FEEDBACK_MAIL;
        let lang = self.config.lang;
        if crate::gui::action_row(
            ui,
            pal,
            crate::gui::Icon::Mail,
            t(lang, "개발자에게 의견 보내기"),
            FEEDBACK_MAIL,
            self.feedback_open,
        )
        .clicked()
        {
            self.feedback_open = !self.feedback_open;
        }
        if !self.feedback_open {
            return;
        }
        ui.add_space(4.0);
        // Long words scroll in their box: it grew until the buttons were out of sight.
        egui::ScrollArea::vertical()
            .id_salt("feedback-scroll")
            .max_height(160.0)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.feedback)
                        .id(egui::Id::unique("feedback-text"))
                        .desired_rows(4)
                        .desired_width(f32::INFINITY)
                        .hint_text(t(lang, "불편한 점이나 바라는 기능을 적어 주세요")),
                );
            });
        let written = !self.feedback.trim().is_empty();
        let mut send: Option<fn(&str, &str) -> String> = None;
        ui.horizontal_wrapped(|ui| {
            let mut button = |name| ui.add_enabled(written, egui::Button::new(name)).clicked();
            if button(t(lang, "메일 앱으로 보내기")) {
                send = Some(crate::share::feedback_mailto);
            }
            if button(t(lang, "Gmail로 보내기")) {
                send = Some(crate::share::feedback_gmail);
            }
            if ui.button(t(lang, "주소 복사")).clicked() {
                ui.ctx().copy_text(FEEDBACK_MAIL.to_string());
                self.status = t(lang, "복사했습니다: {text}").replace("{text}", FEEDBACK_MAIL);
            }
        });
        ui.label(subtle(t(
            lang,
            "앱 버전과 운영체제 이름이 함께 적힙니다. 메일에서 확인하고 보내세요.",
        )));
        let Some(link) = send else {
            return;
        };
        let text = self.feedback.trim();
        let about = format!(
            "[Symphony Canvas {} · {}]",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS
        );
        let whole = format!("{about}\n\n{text}");
        // A mail link holds about 200 Korean letters: longer words go whole to the clipboard,
        // and the mail says so first.
        let cut = crate::share::percent_encode(&whole).len() > crate::share::MAIL_BODY_BYTES;
        let body = if cut {
            ui.ctx().copy_text(whole.clone());
            let note = t(
                lang,
                "(앞부분만 들어갔습니다. 전체 글은 클립보드에 있으니 여기에 붙여 넣으세요.)",
            );
            format!("{note}\n\n{whole}")
        } else {
            whole
        };
        let url = link(t(lang, "Symphony Canvas 의견"), &body);
        self.status = match (crate::gui::open_external(&url), cut) {
            (true, false) => t(lang, "메일 작성 화면을 열었습니다. 확인하고 보내세요."),
            (true, true) => t(
                lang,
                "메일 작성 화면을 열었습니다. 글이 길어 전체는 클립보드에 복사했으니 붙여 넣으세요.",
            ),
            (false, _) => t(lang, "메일 앱을 열지 못했습니다."),
        }
        .to_string();
    }

    /// Embedded third-party open-source crate and font notices viewer.
    pub(crate) fn render_notices(&mut self, ctx: &egui::Context) {
        pub(crate) const THIRD_PARTY_NOTICES: &str = include_str!("../THIRD_PARTY_NOTICES.txt");
        static LINES: std::sync::LazyLock<Vec<&'static str>> =
            std::sync::LazyLock::new(|| THIRD_PARTY_NOTICES.lines().collect());
        type Blocks = std::sync::LazyLock<Vec<crate::filegen::Block>>;
        static USE_KO: Blocks = std::sync::LazyLock::new(|| crate::filegen::blocks(USE_NOTES[0]));
        static USE_EN: Blocks = std::sync::LazyLock::new(|| crate::filegen::blocks(USE_NOTES[1]));

        if !self.notices_open {
            return;
        }
        self.stage_modal_rect(ctx, "notices-window");
        let lang = self.config.lang;
        let mut open = true;
        let (title, subtitle) = match self.notices_use {
            true => USE_ROW,
            false => (
                "오픈소스 라이선스 고지",
                "함께 쓰는 크레이트·글꼴의 라이선스 전문",
            ),
        };
        crate::gui::Shell::new(
            "notices-window",
            crate::gui::Icon::Doc,
            t(lang, title),
            lang,
            self.config.theme,
        )
        .subtitle(t(lang, subtitle))
        .size(640.0, 520.0)
        .min_size(420.0, 280.0)
        .show(ctx, &mut open, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.notices_use, true, t(lang, USE_ROW.0));
                let licenses = t(lang, "오픈소스 라이선스 고지");
                ui.selectable_value(&mut self.notices_use, false, licenses);
            });
            ui.add_space(4.0);
            if self.notices_use {
                let blocks = if lang == Lang::Ko { &USE_KO } else { &USE_EN };
                egui::ScrollArea::vertical()
                    .id_salt("use-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let pal = palette(self.config.theme);
                        crate::reportview::words(ui, &pal, 13.5, blocks);
                    });
                return;
            }
            ui.horizontal(|ui| {
                if ui.button(t(lang, "전체 복사")).clicked() {
                    ctx.copy_text(THIRD_PARTY_NOTICES.to_string());
                    self.status =
                        t(lang, "오픈소스 라이선스 고지문을 클립보드에 복사했습니다.").to_string();
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.notices_filter)
                        .id(egui::Id::unique("notices-filter"))
                        .desired_width(f32::INFINITY)
                        .hint_text(t(lang, "크레이트·폰트·라이선스 검색")),
                );
            });
            ui.separator();
            let query = self.notices_filter.trim().to_ascii_lowercase();
            let filtered: Vec<&str>;
            let shown: &[&str] = if query.is_empty() {
                &LINES
            } else {
                filtered = LINES
                    .iter()
                    .copied()
                    .filter(|line| line.to_ascii_lowercase().contains(&query))
                    .collect();
                &filtered
            };
            let row_h = ui.text_style_height(&egui::TextStyle::Monospace).max(14.0);
            egui::ScrollArea::vertical()
                .id_salt("notices-scroll")
                .auto_shrink([false, false])
                .show_rows(ui, row_h, shown.len(), |ui, range| {
                    for &line in &shown[range] {
                        ui.label(egui::RichText::new(line).monospace());
                    }
                });
        });
        if !open {
            self.notices_open = false;
        }
    }

    /// The "work will stop" line of the open and new confirmations: running jobs, ones
    /// waiting to try again, or a batch between its nodes.
    fn stop_warning(&self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        let (jobs, batch) = self.work_to_stop();
        let text = if jobs > 0 {
            t(lang, "실행 중인 작업 {n}개가 멈춥니다.").replace("{n}", &jobs.to_string())
        } else if batch {
            t(lang, "진행 중인 실행이 멈춥니다.").to_string()
        } else {
            return;
        };
        ui.label(egui::RichText::new(text).color(crate::theme::warn_ink(ui)));
    }

    /// Asks before an opened file replaces the canvas. With work no file holds, offers to
    /// save it first, as starting new does (undo alone is memory, 50 steps).
    pub(crate) fn render_open_confirm(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        let Some(path) = self.pending_open.clone() else {
            return;
        };
        self.stage_modal_rect(ctx, "modal-open-confirm");
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let unsaved = self.has_unsaved_work();
        let mut open = true;
        // Some(true): save first; Some(false): open without saving.
        let mut choice: Option<bool> = None;
        let mut cancelled = false;
        let pal = palette(self.config.theme);
        crate::gui::Shell::new(
            "modal-open-confirm",
            crate::gui::Icon::Open,
            t(lang, "이 파일을 열까요?"),
            lang,
            self.config.theme,
        )
        .size(420.0, 180.0)
        .confirm()
        .show(ctx, &mut open, |ui| {
                ui.add(egui::Label::new(bold(egui::RichText::new(name))).truncate());
                ui.label(if unsaved {
                    t(
                        lang,
                        "지금 캔버스가 파일 내용으로 바뀝니다. 저장하지 않은 내용이 있습니다 (바뀌기 전 캔버스는 설정 폴더에 5개까지 보관됩니다).",
                    )
                } else {
                    t(
                        lang,
                        "지금 캔버스가 파일 내용으로 바뀝니다. Ctrl+Z로 되돌릴 수 있습니다.",
                    )
                });
                self.stop_warning(ui);
                use crate::gui::Weight::{Danger, Plain, Primary};
                if unsaved {
                    match crate::gui::footer(
                        ui,
                        &pal,
                        &[
                            (t(lang, "저장하고 열기"), Primary),
                            (t(lang, "저장 없이 열기"), Danger),
                            (t(lang, "취소"), Plain),
                        ],
                    ) {
                        Some(0) => choice = Some(true),
                        Some(1) => choice = Some(false),
                        Some(_) => cancelled = true,
                        None => {}
                    }
                } else {
                    match crate::gui::footer(
                        ui,
                        &pal,
                        &[(t(lang, "열기"), Primary), (t(lang, "취소"), Plain)],
                    ) {
                        Some(0) => choice = Some(false),
                        Some(_) => cancelled = true,
                        None => {}
                    }
                }
            });
        match choice {
            Some(true) if !self.config.doc_path.is_empty() => {
                // Its changes go to its own file (as Ctrl+S), then the other one opens.
                let doc = std::path::PathBuf::from(&self.config.doc_path);
                if self.save_document_checked(&doc) {
                    self.pending_open = None;
                    self.open_picked(&path);
                }
            }
            Some(true) => {
                // Never saved: to a file of its own, then open (see `SaveThenOpen`).
                self.file_dialogs
                    .ask(crate::filedialog::FileFor::SaveThenOpen(path), lang);
            }
            Some(false) => {
                self.pending_open = None;
                self.open_picked(&path);
            }
            None if cancelled || !open => self.pending_open = None,
            None => {}
        }
    }

    /// Ctrl+S found the document file changed since this canvas read or wrote it.
    pub(crate) fn render_overwrite_confirm(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        let Some(path) = self.overwrite_confirm.clone() else {
            return;
        };
        self.stage_modal_rect(ctx, "modal-overwrite-confirm");
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let mut open = true;
        let (mut overwrite, mut save_as, mut cancelled) = (false, false, false);
        let pal = palette(self.config.theme);
        crate::gui::Shell::new(
            "modal-overwrite-confirm",
            crate::gui::Icon::Warn,
            t(lang, "다른 곳에서 바뀐 파일입니다"),
            lang,
            self.config.theme,
        )
        .size(440.0, 180.0)
        .confirm()
        .show(ctx, &mut open, |ui| {
                ui.add(egui::Label::new(bold(egui::RichText::new(name))).truncate());
                ui.label(t(
                    lang,
                    "이 캔버스를 열거나 저장한 뒤 파일이 바뀌었습니다 (다른 PC, 동기화 폴더). 덮어쓰면 그 변경은 사라집니다.",
                ));
                use crate::gui::Weight::{Danger, Plain, Primary};
                // The safe way out is the first choice: a copy keeps both versions.
                match crate::gui::footer(
                    ui,
                    &pal,
                    &[
                        (t(lang, "다른 이름으로 저장"), Primary),
                        (t(lang, "덮어쓰기"), Danger),
                        (t(lang, "취소"), Plain),
                    ],
                ) {
                    Some(0) => save_as = true,
                    Some(1) => overwrite = true,
                    Some(_) => cancelled = true,
                    None => {}
                }
            });
        if overwrite {
            self.overwrite_confirm = None;
            self.save_document_aside(&path);
        } else if save_as {
            self.overwrite_confirm = None;
            self.ask_save_as();
        } else if cancelled || !open {
            self.overwrite_confirm = None;
        }
    }

    pub(crate) fn render_new_confirm(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        if !self.new_confirm_open {
            return;
        }
        self.stage_modal_rect(ctx, "modal-new-confirm");
        let mut open = true;
        let mut choice: Option<bool> = None;
        let mut close_req = false;
        let pal = palette(self.config.theme);
        crate::gui::Shell::new(
            "modal-new-confirm",
            crate::gui::Icon::NewPage,
            t(lang, "새로 시작할까요?"),
            lang,
            self.config.theme,
        )
        .size(440.0, 180.0)
        .confirm()
        .show(ctx, &mut open, |ui| {
            ui.label(t(lang, "저장하지 않은 내용이 사라집니다."));
            self.stop_warning(ui);
            use crate::gui::Weight::{Danger, Plain, Primary};
            match crate::gui::footer(
                ui,
                &pal,
                &[
                    (t(lang, "저장하고 새로 만들기"), Primary),
                    (t(lang, "저장하지 않고 새로 만들기"), Danger),
                    (t(lang, "취소"), Plain),
                ],
            ) {
                Some(0) => choice = Some(true),
                Some(1) => choice = Some(false),
                Some(_) => close_req = true,
                None => {}
            }
        });
        if close_req {
            open = false;
        }
        if let Some(save_first) = choice {
            if save_first && !self.config.doc_path.is_empty() {
                // The open document is where its changes go (as Ctrl+S): asking for a name
                // wrote a second file and left the document without them.
                let path = std::path::PathBuf::from(&self.config.doc_path);
                if self.save_document_checked(&path) {
                    self.new_confirm_open = false;
                    self.reset_workspace();
                }
            } else if save_first {
                // To a file of its own: the autosave file is overwritten by the new
                // canvas half a second later, so saving there would keep nothing.
                self.file_dialogs
                    .ask(crate::filedialog::FileFor::SaveThenNew, lang);
            } else {
                self.new_confirm_open = false;
                self.reset_workspace();
            }
        }
        if !open {
            self.new_confirm_open = false;
        }
    }

    /// Settings › Model: provider, endpoint, model, key.
    pub(crate) fn settings_model(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        ui.label(section_title(t(lang, "언어 모델")));
        let mut chosen = self.config.provider;
        egui::ComboBox::from_label(t(lang, "제공자"))
            .selected_text(self.config.provider.label(lang))
            .show_ui(ui, |ui| {
                for p in Provider::ALL {
                    ui.selectable_value(&mut chosen, p, p.label(lang));
                }
            });
        if chosen != self.config.provider {
            self.switch_provider(chosen);
        }
        let provider = self.config.provider;
        if provider.is_remote() {
            ui.horizontal(|ui| {
                ui.label(t(lang, "주소:"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.config.endpoint)
                        .desired_width(380.0)
                        .hint_text(provider.default_endpoint()),
                )
                .own_undo();
            });
            ui.horizontal(|ui| {
                ui.label(t(lang, "모델:"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.config.model)
                        .desired_width(220.0)
                        .hint_text(provider.default_model()),
                )
                .own_undo();
                // On this PC, the models that are there; else the newest of the provider.
                let label = if provider == Provider::Local {
                    t(lang, "설치된 모델")
                } else {
                    t(lang, "최신 모델")
                };
                egui::ComboBox::from_id_salt("provider-models")
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        for m in self.models_offered(&ui.ctx().clone()) {
                            if ui.selectable_label(self.config.model == m, &m).clicked() {
                                self.config.model = m;
                            }
                        }
                    });
            });
            self.own_prices(ui);
            match provider {
                Provider::Claude => {
                    ui.label(subtle(t(
                        lang,
                        "Claude는 온도(temperature)를 받지 않습니다. 노드의 온도 설정은 무시됩니다.",
                    )));
                    ui.checkbox(
                        &mut self.config.claude_cache,
                        t(lang, "Claude 프롬프트 캐시"),
                    )
                    .on_hover_text(t(
                        lang,
                        "같은 지시·자료를 되풀이하는 체인·배치에서 입력 비용을 줄입니다. 짧은 프롬프트는 캐시되지 않습니다 — 카드의 토큰 표시에서 '캐시 읽기'로 확인하세요",
                    ));
                }
                Provider::Gemini => {
                    ui.horizontal(|ui| {
                        ui.label(t(lang, "추론 강도:"));
                        let levels = [
                            ("", t(lang, "모델 기본값")),
                            ("low", t(lang, "낮음")),
                            ("medium", t(lang, "중간")),
                            ("high", t(lang, "높음")),
                        ];
                        let current = levels
                            .iter()
                            .find(|(v, _)| *v == self.config.gemini_thinking)
                            .map_or(levels[0].1, |(_, label)| *label);
                        egui::ComboBox::from_id_salt("gemini-thinking")
                            .selected_text(current)
                            .show_ui(ui, |ui| {
                                for (value, label) in levels {
                                    if ui
                                        .selectable_label(
                                            self.config.gemini_thinking == value,
                                            label,
                                        )
                                        .clicked()
                                    {
                                        self.config.gemini_thinking = value.to_string();
                                    }
                                }
                            });
                    });
                    ui.label(subtle(t(
                        lang,
                        "Gemini 3 이상은 추론을 끌 수 없고, 추론도 최대 토큰을 씁니다. 온도(temperature)는 보내지 않습니다.",
                    )));
                    ui.label(subtle(t(
                        lang,
                        "요청마다 store:false를 보내 Google 쪽 요청 기록 저장을 끕니다.",
                    )));
                }
                Provider::OpenAi => {
                    ui.label(subtle(t(
                        lang,
                        "Responses API로 보냅니다. 요청마다 store:false를 보내 OpenAI 쪽 저장을 끄고, 추론 모델이라 온도는 보내지 않습니다. 노드의 추론 깊이가 reasoning.effort가 됩니다.",
                    )));
                }
                Provider::DeepSeek => {
                    ui.checkbox(
                        &mut self.config.deepseek_thinking,
                        t(lang, "DeepSeek 추론(생각) 켜기"),
                    );
                    ui.label(subtle(t(
                        lang,
                        "추론은 출력 한도를 먼저 씁니다. 켜면 최대 토큰을 넉넉히 주세요.",
                    )));
                    ui.label(subtle(t(
                        lang,
                        "노드에 추론 깊이를 정하면 그것을 따릅니다: low는 추론 없이, medium과 high는 high로, max는 max로 보냅니다.",
                    )));
                }
                _ => {}
            }
            ui.add(
                egui::Slider::new(&mut self.config.timeout_secs, 10..=600)
                    .suffix(t(lang, "초"))
                    .text(t(lang, "응답 제한 시간")),
            );
            // A model on this PC takes no key.
            if provider.bills() {
                ui.separator();
                ui.label(section_title(t(lang, "API 키")));
                let key_field = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.session_key)
                            .password(true)
                            .desired_width(420.0)
                            .hint_text(t(lang, "세션 키 입력 — 메모리에만 보관")),
                    )
                    .own_undo();
                // Opened from "no key": the cursor waits in the key box (when it is this
                // provider that has none; another's box is below).
                if (self.key_missing.is_empty() || self.key_missing.contains(&provider))
                    && std::mem::take(&mut self.focus_key_field)
                {
                    key_field.request_focus();
                }
                // Refused for want of this key: what runs without one is a press away.
                if self.key_missing.contains(&provider) {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(subtle(t(lang, "키가 없어도 데모로 흐름을 볼 수 있습니다.")));
                        if ui.small_button(t(lang, "데모로 바꾸기")).clicked() {
                            self.switch_provider(Provider::Mock);
                            // Cards that pick an AI of their own still want its key: their
                            // boxes stay, under "keys this run needs".
                            let on: Vec<usize> = self
                                .nodes
                                .iter()
                                .filter(|n| n.enabled)
                                .map(|n| n.id)
                                .collect();
                            let still = self.missing_needs(&on);
                            self.key_missing
                                .retain(|p| still.iter().any(|n| n.provider() == Some(*p)));
                        }
                    });
                }
                if provider == Provider::Gemini {
                    ui.label(subtle(t(
                        lang,
                        "무료 등급 키로 보낸 내용은 Google이 제품 개선에 쓰고 사람이 볼 수 있습니다. 개인정보나 비밀은 넣지 마세요.",
                    )));
                }
                ui.checkbox(&mut self.config.remember_key, t(lang, "이 PC에 키 저장"));
                ui.label(subtle(
                    t(lang, "우선순위: 세션 키 > 저장된 키 > {env} 환경 변수.")
                        .replace("{env}", provider.key_env()),
                ));
                ui.label(subtle(t(
                    lang,
                    "키는 제공자마다 따로 보관되며, 다른 제공자로 보내지지 않습니다.",
                )));
                ui.label(subtle(t(
                    lang,
                    "저장된 키는 이 PC의 사용자 계정으로 암호화(Windows DPAPI, macOS 키체인, Linux 키링)해 설정 파일에 보관합니다.",
                )));
                if self.config.remember_key && !crate::secret::can_save() {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        t(
                            lang,
                            "이 PC에서 키링을 쓸 수 없어 키를 저장하지 못합니다. 이번 실행에서만 씁니다. GNOME 키링(gnome-keyring)을 설치하거나 잠금을 푼 뒤 앱을 다시 여세요.",
                        ),
                    );
                }
                let (env_text, _) = Self::key_status_text(lang, provider.key_env());
                ui.horizontal(|ui| {
                    ui.label(subtle(env_text));
                    ui.label(subtle(if self.session_key.trim().is_empty() {
                        t(lang, "· 세션 키: 없음")
                    } else {
                        t(lang, "· 세션 키: 입력됨")
                    }));
                    ui.label(subtle(if self.config.saved_key.trim().is_empty() {
                        t(lang, "· 저장된 키: 없음")
                    } else {
                        t(lang, "· 저장된 키: 있음")
                    }));
                    // Taking one key off this PC used to mean unticking "save key", which
                    // dropped every provider's.
                    if !self.config.saved_key.trim().is_empty()
                        && ui
                            .small_button(t(lang, "저장된 키 지우기"))
                            .on_hover_text(t(
                                lang,
                                "이 제공자의 키만 지웁니다. 다른 제공자의 키는 그대로입니다.",
                            ))
                            .clicked()
                    {
                        self.forget_saved_key();
                    }
                });
            } else {
                ui.label(subtle(t(
                    lang,
                    "Ollama의 자체 API(/api/chat)로 이 PC의 모델을 부릅니다. 키가 필요 없고 비용이 들지 않습니다. 요청마다 프롬프트 길이에 맞는 문맥 창(num_ctx)을 보냅니다 — OpenAI 호환 주소(/v1)는 이 값을 무시해 긴 입력이 잘립니다.",
                )));
            }
            ui.horizontal(|ui| {
                if theme_button(
                    ui,
                    t(lang, "연결 테스트"),
                    palette(self.config.theme).accent,
                )
                .clicked()
                {
                    self.spawn_conn_test();
                }
                if self.test_job.is_some() {
                    ui.spinner();
                }
            });
            if !self.test_status.is_empty() {
                ui.label(&self.test_status);
            }
        } else {
            ui.label(subtle(
                t(lang, "Mock은 네트워크 없이 데모 출력을 만듭니다. 실제 호출은 Meta·Claude·Gemini·DeepSeek·OpenAI 또는 이 PC의 Ollama를 선택하세요."),
            ));
        }
        // Keys a refused run asked for, of providers other than this one: the box below
        // is this provider's alone, so "no key" for Claude used to land in DeepSeek's.
        let ready: Vec<Provider> = self
            .key_missing
            .iter()
            .copied()
            .filter(|p| self.provider_ready(*p))
            .collect();
        self.key_missing.retain(|p| !ready.contains(p));
        let others: Vec<Provider> = self
            .key_missing
            .iter()
            .copied()
            .filter(|p| *p != provider)
            .collect();
        if !others.is_empty() {
            ui.separator();
            ui.label(section_title(t(lang, "이 실행에 필요한 키")));
            ui.label(subtle(t(
                lang,
                "이 PC 메모리에만 보관합니다. 저장하려면 위에서 그 제공자를 고른 뒤 넣으세요.",
            )));
            let mut focus =
                !self.key_missing.contains(&provider) && std::mem::take(&mut self.focus_key_field);
            for p in others {
                ui.horizontal(|ui| {
                    ui.label(p.label(lang));
                    let key = self.session_keys.entry(p).or_default();
                    let field = ui
                        .add(
                            egui::TextEdit::singleline(key)
                                .password(true)
                                .desired_width(320.0)
                                .hint_text(t(lang, "세션 키 입력 — 메모리에만 보관")),
                        )
                        .own_undo();
                    if std::mem::take(&mut focus) {
                        field.request_focus();
                    }
                });
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            // Settings save as they change; a reset is the one thing here that loses
            // something, so it is a plain button in the warning color, not the accent.
            let armed = self
                .confirm_api_reset
                .is_some_and(|at| at.elapsed() <= Duration::from_secs(4));
            if ui
                .button(
                    egui::RichText::new(if armed {
                        t(lang, "초기화 확인")
                    } else {
                        t(lang, "API 설정 초기화")
                    })
                    .color(crate::theme::warn_ink(ui)),
                )
                .clicked()
            {
                if armed {
                    self.reset_api_settings();
                    self.confirm_api_reset = None;
                    self.status = t(lang, "API 설정을 기본값으로 되돌렸습니다.").to_string();
                } else {
                    self.confirm_api_reset = Some(Instant::now());
                    self.status = t(lang, "한 번 더 누르면 API 설정이 초기화됩니다.").to_string();
                }
            }
        });
    }

    /// Settings › Web and files: search, crawling, file folders, system output.
    pub(crate) fn settings_web_files(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        ui.label(section_title(t(lang, "웹 검색·크롤링")));
        ui.label(subtle(t(
            lang,
            "노드 모드 '웹 검색', '웹 검색 + 답변', '웹 크롤링'에서 씁니다.",
        )));
        ui.horizontal(|ui| {
            ui.label(t(lang, "검색 API:"));
            let before = self.config.search_provider;
            egui::ComboBox::from_id_salt("search-provider")
                .selected_text(self.config.search_provider.label())
                .show_ui(ui, |ui| {
                    for p in crate::web::SearchProvider::ALL {
                        ui.selectable_value(&mut self.config.search_provider, p, p.label());
                    }
                });
            if self.config.search_provider != before {
                self.mark_dirty();
            }
            ui.label(t(lang, "결과 수:"));
            if ui
                .add(egui::DragValue::new(&mut self.config.search_max).range(1.0..=20.0))
                .changed()
            {
                self.mark_dirty();
            }
        });
        let provider = self.config.search_provider;
        if let Some(key) = self.config.search_key_mut() {
            let changed = ui
                .add(
                    egui::TextEdit::singleline(key)
                        .password(true)
                        .desired_width(320.0)
                        .hint_text(
                            t(lang, "API 키 (비우면 {env} 환경 변수)")
                                .replace("{env}", provider.key_env()),
                        ),
                )
                .own_undo()
                .changed();
            if changed {
                self.mark_dirty();
            }
            ui.label(subtle(t(
                lang,
                "검색 API 키는 이 PC의 사용자 계정으로 암호화(DPAPI)해 설정 파일에 보관하고, 내보내기 파일에서는 빠집니다.",
            )));
            let mode = t(lang, "웹 검색");
            match provider {
                crate::web::SearchProvider::Brave => {
                    ui.label(subtle(t(lang, BRAVE_TERMS).replace("{mode}", mode)));
                }
                crate::web::SearchProvider::Serper => {
                    ui.label(subtle(t(lang, SERPER_TERMS)));
                }
                _ => {}
            }
        } else if provider == crate::web::SearchProvider::DeepSeek {
            ui.label(subtle(t(
                lang,
                "DeepSeek 검색은 AI 공급자 DeepSeek의 키(또는 DEEPSEEK_API_KEY)를 씁니다. 답을 받은 검색 1,000회에 $0.75입니다.",
            )));
        } else {
            ui.label(subtle(t(
                lang,
                "DuckDuckGo는 키 없이 씁니다. 공식 API가 아니라 결과 페이지를 읽으므로 개인이 가볍게 쓸 때만 고르세요. 업무나 많은 검색에는 키가 있는 검색 API를 쓰세요.",
            )));
        }
        let with_key = provider.needs_key();
        if ui
            .add_enabled(
                with_key,
                egui::Checkbox::new(
                    &mut self.config.auto_web,
                    t(lang, "답에 최신 정보가 필요하면 자동으로 웹 검색"),
                ),
            )
            .changed()
        {
            self.mark_dirty();
        }
        ui.label(subtle(t(lang, AUTO_WEB_HINT)));
        ui.horizontal(|ui| {
            ui.label(t(lang, "크롤링 깊이:"));
            if ui
                .add(egui::DragValue::new(&mut self.config.crawl_depth).range(0.0..=3.0))
                .on_hover_text(t(
                    lang,
                    "0 = 적은 주소만 · 1 이상 = 같은 사이트 링크를 그만큼 따라감",
                ))
                .changed()
            {
                self.mark_dirty();
            }
            ui.label(t(lang, "최대 페이지:"));
            if ui
                .add(egui::DragValue::new(&mut self.config.crawl_max_pages).range(1.0..=30.0))
                .changed()
            {
                self.mark_dirty();
            }
        });
        if ui
            .checkbox(
                &mut self.config.crawl_allow_private,
                t(lang, "내부망·localhost 크롤링 허용"),
            )
            .on_hover_text(t(
                lang,
                "끄면 사설·루프백 주소는 리디렉션을 거쳐도 막습니다. 사내 문서를 읽을 때만 켜세요.",
            ))
            .changed()
        {
            self.mark_dirty();
        }
        ui.label(subtle(t(
            lang,
            "robots.txt를 지키고, 페이지당 2MB·30초까지 읽습니다.",
        )));
        ui.label(subtle(t(
            lang,
            "HTTP 요청 노드도 같은 내부망 규칙을 따릅니다. 비밀 값은 {{env:SYMPHONY_이름}} 환경 변수로 넣으세요.",
        )));
        ui.separator();
        ui.label(section_title(t(lang, "파일 노드 폴더")));
        ui.horizontal(|ui| {
            let shown = if self.config.file_dir.trim().is_empty() {
                t(lang, "(꺼짐 — 폴더를 고르세요)").to_string()
            } else {
                self.config.file_dir.clone()
            };
            ui.label(subtle(shown));
            if ui.button(t(lang, "폴더 선택")).clicked() {
                self.file_dialogs
                    .ask(crate::filedialog::FileFor::FileNodeDir, lang);
            }
            if !self.config.file_dir.is_empty() && ui.button(t(lang, "끄기")).clicked() {
                self.config.file_dir.clear();
                self.mark_dirty();
            }
        });
        ui.label(subtle(t(
            lang,
            "파일 읽기·저장 노드는 이 폴더 안만 씁니다. 저장은 기존 파일을 덮어쓰지 않고 새 이름을 붙입니다.",
        )));
        ui.separator();
        self.settings_made_files(ui);
        ui.separator();
        ui.label(section_title(t(lang, "시스템 출력")));
        if ui
            .checkbox(
                &mut self.config.system_output,
                t(lang, "시스템 출력 노드 허용"),
            )
            .changed()
        {
            self.mark_dirty();
        }
        ui.label(subtle(t(
            lang,
            "켜면 시스템 출력 노드가 입력을 이 PC의 바탕화면·문서·다운로드나 지정한 경로에 파일로 저장합니다. 워드·엑셀·파워포인트·PDF·한글·웹페이지·CSV·JSON 등 이름의 형식대로 만듭니다. 처음 쓰는 폴더는 실행 때 승인을 받습니다.",
        )));
        ui.label(subtle(t(
            lang,
            "기존 파일은 덮어쓰지 않습니다. 실행 파일 형식, 시작프로그램 폴더, 네트워크 경로는 막습니다.",
        )));
        let allowed = self.config.system_output;
        if ui
            .add_enabled(
                allowed,
                egui::Checkbox::new(
                    &mut self.config.system_output_auto,
                    t(lang, "묻지 않고 바로 저장 (자동 승인)"),
                ),
            )
            .changed()
        {
            self.mark_dirty();
        }
        ui.label(subtle(t(
            lang,
            "켜면 어느 폴더든 승인 없이 저장합니다. 다른 사람이 만든 캔버스를 실행할 때는 꺼 두세요. 막는 항목과 덮어쓰기 금지는 그대로입니다.",
        )));
        if !self.config.system_output_folders.is_empty() {
            ui.label(subtle(t(lang, "승인한 폴더 (다음부터 묻지 않음):")));
            let mut revoked = None;
            for (i, folder) in self.config.system_output_folders.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(folder.as_str());
                    if ui.small_button(t(lang, "승인 취소")).clicked() {
                        revoked = Some(i);
                    }
                });
            }
            if let Some(i) = revoked {
                self.config.system_output_folders.remove(i);
                self.mark_dirty();
            }
        }
    }

    /// Settings › Alerts and links: OpenTelemetry.
    pub(crate) fn settings_otel(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        ui.label(section_title(t(lang, "OpenTelemetry")));
        if ui
            .add(
                egui::TextEdit::singleline(&mut self.config.otel_endpoint)
                    .desired_width(300.0)
                    .hint_text("http://localhost:4318/v1/traces"),
            )
            .changed()
        {
            self.mark_dirty();
        }
        // A hosted collector's auth, kept like the other tokens (never in a shared file).
        if ui
            .add(
                egui::TextEdit::singleline(&mut self.config.otel_headers)
                    .desired_width(300.0)
                    .password(true)
                    .hint_text("authorization=Bearer …"),
            )
            .on_hover_text(t(
                lang,
                "수집기에 보낼 헤더 (이름=값, 쉼표로 구분). 이 PC에 암호화해 두고 내보내기에는 넣지 않습니다",
            ))
            .changed()
        {
            self.mark_dirty();
        }
        ui.label(subtle(t(
            lang,
            "비우면 꺼집니다. 실행마다 트레이스 하나: 실행 스팬 아래에 노드 스팬(모델·토큰·시간, GenAI 규약), 에이전트 노드 아래에 도구 호출 스팬. 프롬프트와 출력은 보내지 않습니다.",
        )));
        if ui
            .checkbox(
                &mut self.config.otel_content,
                t(lang, "도구 인자·결과도 보내기"),
            )
            .on_hover_text(t(
                lang,
                "에이전트의 도구 호출 스팬에 인자와 결과(각 4,000자까지)를 넣습니다. 비밀이 섞일 수 있습니다",
            ))
            .changed()
        {
            self.mark_dirty();
        }
    }

    /// Settings › Model: the role presets kept from nodes.
    pub(crate) fn settings_presets(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        ui.label(section_title(t(lang, "내 프리셋")));
        if self.config.presets.is_empty() {
            ui.label(subtle(t(
                lang,
                "노드의 '프리셋으로 저장'으로 역할 지시를 모아 두면 다른 노드에 한 번에 넣을 수 있습니다.",
            )));
        }
        let mut drop_preset: Option<usize> = None;
        for (i, p) in self.config.presets.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&p.name).strong());
                let head: String = p.system.chars().take(40).collect();
                ui.label(subtle(head)).on_hover_text(&p.system);
                if ui.small_button(t(lang, "삭제")).clicked() {
                    drop_preset = Some(i);
                }
            });
        }
        if let Some(i) = drop_preset {
            self.config.presets.remove(i);
            self.mark_dirty();
        }
    }

    /// Settings › Alerts and links: where a finished run's summary goes.
    pub(crate) fn settings_alarm(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        ui.label(section_title(t(lang, "결과 알람")));
        ui.label(subtle(t(
            lang,
            "전체·선택 실행이 끝나면 켜진 채널로 결과 요약을 보냅니다.",
        )));
        let a = &mut self.config.alarm;
        ui.checkbox(&mut a.telegram_on, t(lang, "텔레그램 봇"));
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "봇 토큰"));
            ui.add(
                egui::TextEdit::singleline(&mut a.telegram_token)
                    .password(true)
                    .desired_width(280.0)
                    .hint_text("123456:ABC…"),
            );
            ui.label(t(lang, "챗 ID"));
            ui.add(
                egui::TextEdit::singleline(&mut a.telegram_chat)
                    .desired_width(120.0)
                    .hint_text("123456789"),
            );
        });
        ui.checkbox(&mut a.discord_on, t(lang, "디스코드 웹훅"));
        ui.horizontal(|ui| {
            ui.label(t(lang, "웹훅 주소"));
            ui.add(
                egui::TextEdit::singleline(&mut a.discord_webhook)
                    .desired_width(420.0)
                    .hint_text("https://discord.com/api/webhooks/…"),
            );
        });
        ui.checkbox(&mut a.wa_on, t(lang, "왓츠앱 Cloud API"));
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "인증 토큰"));
            ui.add(
                egui::TextEdit::singleline(&mut a.wa_token)
                    .password(true)
                    .desired_width(200.0),
            );
            ui.label(t(lang, "발신 번호 ID"));
            ui.add(egui::TextEdit::singleline(&mut a.wa_phone_id).desired_width(120.0));
            ui.label(t(lang, "수신 번호"));
            ui.add(
                egui::TextEdit::singleline(&mut a.wa_to)
                    .desired_width(120.0)
                    .hint_text("821012345678"),
            );
        });
        ui.label(subtle(t(
            lang,
            "알람 토큰과 디스코드 웹훅 주소는 이 PC의 사용자 계정으로 암호화(Windows DPAPI, macOS 키체인, Linux 키링)해 보관합니다. 채팅 ID와 번호는 평문입니다.",
        )));
        ui.horizontal(|ui| {
            if theme_button(
                ui,
                t(lang, "테스트 알람"),
                palette(self.config.theme).accent,
            )
            .clicked()
            {
                self.send_alarm_test();
            }
            if self.alarm_job.is_some() {
                ui.spinner();
            }
        });
        if !self.alarm_status.is_empty() {
            ui.label(&self.alarm_status);
        }
    }

    pub(crate) fn settings_mcp(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;

        ui.label(section_title(t(lang, "MCP 서버 (stdio·HTTP)")));
        ui.label(subtle(t(
            lang,
            "명령 대신 https:// 주소를 넣으면 원격 서버(Streamable HTTP)로 연결합니다. 토큰은 이 PC 사용자 암호화로 저장되고 내보내기에서 빠집니다.",
        )));
        if ui
            .checkbox(
                &mut self.config.agent_destructive,
                t(lang, "에이전트가 파괴적 도구도 쓰게 허용"),
            )
            .on_hover_text(format!(
                "{}\n\n{}",
                t(
                    lang,
                    "읽기 전용으로 표시되지 않은 도구(삭제·변경, 표시가 없는 도구 포함)입니다. 끄면 에이전트 목록에서 빠지고 호출도 거부됩니다",
                ),
                t(
                    lang,
                    "켜도 부르기 전에 하나씩 묻습니다. 묻지 않을 도구는 아래 도구 목록에서 고르세요",
                ),
            ))
            .changed()
        {
            self.mark_dirty();
        }

        let mut connect_req: Option<String> = None;
        let mut remove_req: Option<String> = None;
        let mut disconnected = false;
        let env_keys = self.env_keys.get_or_init(crate::mcp::keys_in_env).clone();
        let mut give_env: Option<(String, String, bool)> = None;
        for srv in &self.servers {
            let connected = self.mcp.is_connected(&srv.name);
            let connecting = self.mcp_connecting.contains_key(&srv.name);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(&srv.name).strong());
                ui.label(subtle(format!("{} {}", srv.command, srv.args.join(" "))));
                if let Some(client) = connected.then(|| self.mcp.get(&srv.name)).flatten() {
                    ui.label(subtle(format!("MCP {}", client.protocol_version())));
                }
                ui.label(subtle(if connected {
                    t(lang, "· 연결됨")
                } else if connecting {
                    t(lang, "· 연결 중…")
                } else {
                    t(lang, "· 끊김")
                }));
                if connected {
                    if ui.button(t(lang, "해제")).clicked() {
                        self.mcp.disconnect(&srv.name);
                        self.config.mcp_auto.retain(|n| *n != srv.name);
                        self.dirty = true;
                        disconnected = true;
                    }
                } else if ui
                    .add_enabled(!connecting, egui::Button::new(t(lang, "연결")))
                    .clicked()
                {
                    connect_req = Some(srv.name.clone());
                }
                if ui.button(t(lang, "삭제")).clicked() {
                    remove_req = Some(srv.name.clone());
                }
                if !srv.is_http() && !env_keys.is_empty() {
                    let given = env_keys.iter().filter(|n| srv.gets_env(n)).count();
                    let label = t(lang, "환경 변수의 키 {n}/{all}")
                        .replace("{n}", &given.to_string())
                        .replace("{all}", &env_keys.len().to_string());
                    ui.menu_button(label, |ui| {
                        ui.label(subtle(t(
                            lang,
                            "이 서버에 넘길 키만 고르세요. 다음에 연결할 때부터 넘깁니다.",
                        )));
                        for name in &env_keys {
                            let mut on = srv.gets_env(name);
                            if ui.checkbox(&mut on, name).changed() {
                                give_env = Some((srv.name.clone(), name.clone(), on));
                            }
                        }
                    })
                    .response
                    .on_hover_text(t(
                        lang,
                        "이 PC의 환경 변수에 든 API 키는 고른 것만 서버에 넘깁니다",
                    ));
                }
            });
            // Per-server last error plus a troubleshooting hint
            if let Some(err) = self.mcp_errors.get(&srv.name) {
                ui.label(
                    egui::RichText::new(err)
                        .color(crate::theme::warn_ink(ui))
                        .small(),
                );
                ui.label(subtle(t(
                    lang,
                    "터미널에서 같은 명령을 직접 실행해 STDIO 응답을 확인하세요.",
                )));
                let kept = if srv.is_http() {
                    0
                } else {
                    env_keys.iter().filter(|n| !srv.gets_env(n)).count()
                };
                if kept > 0 {
                    ui.label(subtle(
                        t(
                            lang,
                            "환경 변수의 키 {n}개는 이 서버에 넘기지 않았습니다. 서버에 필요한 키라면 위에서 고르고 다시 연결하세요.",
                        )
                        .replace("{n}", &kept.to_string()),
                    ));
                }
            }
        }
        if let Some((server, name, on)) = give_env
            && let Some(srv) = self.servers.iter_mut().find(|s| s.name == server)
        {
            srv.pass_env.retain(|n| !n.eq_ignore_ascii_case(&name));
            if on {
                srv.pass_env.push(name);
            }
            self.mark_dirty();
        }
        if disconnected {
            // Its tools must leave the list (and the agent catalog) with it.
            self.prune_tools();
        }
        if let Some(name) = connect_req {
            self.mcp_connect(&name);
        }
        if let Some(name) = remove_req {
            self.mcp.disconnect(&name);
            self.servers.retain(|s| s.name != name);
            self.config.mcp_auto.retain(|n| *n != name);
            // A connect still in flight is dropped too; its server dies with the client.
            self.mcp_connecting.remove(&name);
            self.prune_tools();
            self.mark_dirty();
        }

        ui.separator();
        ui.label(t(lang, "서버 추가:"));
        ui.horizontal(|ui| {
            ui.label(t(lang, "이름"));
            ui.add(egui::TextEdit::singleline(&mut self.new_srv_name).desired_width(110.0));
            ui.label(t(lang, "명령"));
            ui.add(
                egui::TextEdit::singleline(&mut self.new_srv_cmd)
                    .desired_width(150.0)
                    .hint_text("npx / python"),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t(lang, "인자"));
            ui.add(
                egui::TextEdit::singleline(&mut self.new_srv_args)
                    .desired_width(300.0)
                    .hint_text(t(
                        lang,
                        "공백으로 구분, 공백 든 경로는 큰따옴표로 감싸기, 예: -y @modelcontextprotocol/server-x",
                    )),
            );
            if self.new_srv_cmd.trim().starts_with("http") {
                ui.label(t(lang, "인증 토큰"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_srv_auth)
                        .password(true)
                        .desired_width(120.0)
                        .hint_text(t(lang, "선택")),
                );
            }
            if ui.button(t(lang, "추가")).clicked() {
                let name = self.new_srv_name.trim().to_string();
                let cmd = self.new_srv_cmd.trim().to_string();
                if name.is_empty() || cmd.is_empty() {
                    self.mcp_status = t(lang, "이름과 명령어를 입력하세요.").to_string();
                } else if self.servers.iter().any(|s| s.name == name) {
                    self.mcp_status = t(lang, "같은 이름의 서버가 이미 있습니다.").to_string();
                } else {
                    self.servers.push(McpServerConfig {
                        name,
                        command: cmd,
                        args: crate::mcp::split_args(&self.new_srv_args),
                        auth: std::mem::take(&mut self.new_srv_auth).trim().to_string(),
                        pass_env: Vec::new(),
                    });
                    self.new_srv_name.clear();
                    self.new_srv_cmd.clear();
                    self.new_srv_args.clear();
                    self.mcp_status =
                        t(lang, "서버를 추가했습니다. 연결을 눌러보세요.").to_string();
                    self.mark_dirty();
                }
            }
        });

        ui.separator();
        ui.label(section_title(t(lang, "이 캔버스를 MCP 서버로")));
        let mut serve = self.config.mcp_serve;
        if ui
            .checkbox(&mut serve, t(lang, "켜기 (이 PC 안에서만 · 토큰 필요)"))
            .on_hover_text(t(
                lang,
                "Claude Code 같은 외부 에이전트가 노드 목록을 보고, 출력을 읽고, 노드를 실행할 수 있습니다",
            ))
            .changed()
        {
            self.config.mcp_serve = serve;
            self.canvas_server_error.clear();
            self.mark_dirty();
        }
        ui.horizontal(|ui| {
            ui.label(t(lang, "포트"));
            let mut port = self.config.mcp_serve_port;
            if ui
                .add(egui::DragValue::new(&mut port).range(1024.0..=65535.0))
                .changed()
            {
                self.config.mcp_serve_port = port;
                self.canvas_server_error.clear();
                self.mark_dirty();
            }
        });
        if !self.canvas_server_error.is_empty() {
            // The server's message is Korean source text: shown in the UI language.
            ui.label(
                egui::RichText::new(crate::i18n::translated(lang, &self.canvas_server_error))
                    .color(crate::theme::warn_ink(ui))
                    .small(),
            );
        }
        if ui
            .checkbox(
                &mut self.config.mcp_approvals,
                t(lang, "부른 쪽에서 승인 노드를 물을 수 있음"),
            )
            .on_hover_text(t(
                lang,
                "canvas_run에 wait를 주고 부르면, 승인 노드에서 멈출 때 부른 MCP 앱(예: Claude Code)이 그쪽 사람에게 승인을 묻습니다(input_required). 외부 글 때문에 멈춘 노드와 시스템 출력은 언제나 이 앱에서만 승인합니다",
            ))
            .changed()
        {
            self.mark_dirty();
        }
        if let Some(server) = &self.canvas_server {
            let url = format!("http://127.0.0.1:{}/mcp", server.port);
            ui.label(subtle(format!("{} {url}", t(lang, "주소:"))));
            let hook = format!("http://127.0.0.1:{}/hook", server.port);
            ui.label(subtle(format!("{} {hook}", t(lang, "웹훅:"))));
            ui.label(subtle(t(
                lang,
                "POST에 같은 토큰. JSON 본문의 값이 실행 변수가 되고(밖에서 온 값이라 전송 노드는 승인을 기다림), ?wait=초 로 결과까지 기다리며, Idempotency-Key 헤더가 같으면 한 번만 실행합니다.",
            )));
            let curl = format!(
                "curl -X POST \"{hook}?wait=60\" -H \"Authorization: Bearer {}\" -H \"Content-Type: application/json\" -d \"{{}}\"",
                self.config.mcp_serve_token
            );
            let command = format!(
                "claude mcp add --transport http symphony-canvas {url} --header \"Authorization: Bearer {}\"",
                self.config.mcp_serve_token
            );
            ui.horizontal(|ui| {
                if ui.button(t(lang, "토큰 복사")).clicked() {
                    ui.ctx().copy_text(self.config.mcp_serve_token.clone());
                    self.mcp_status = t(lang, "토큰을 복사했습니다.").to_string();
                }
                if ui
                    .button(t(lang, "웹훅 curl 복사"))
                    .on_hover_text(t(lang, "토큰이 들어 있습니다. 다른 사람과 공유하지 마세요"))
                    .clicked()
                {
                    ui.ctx().copy_text(curl.clone());
                    self.mcp_status = t(lang, "웹훅 명령을 복사했습니다.").to_string();
                }
                if ui
                    .button(t(lang, "Claude Code 연결 명령 복사"))
                    .on_hover_text(t(lang, "토큰이 들어 있습니다. 다른 사람과 공유하지 마세요"))
                    .clicked()
                {
                    ui.ctx().copy_text(command);
                    self.mcp_status = t(lang, "연결 명령을 복사했습니다.").to_string();
                }
                if ui
                    .button(t(lang, "토큰 새로 만들기"))
                    .on_hover_text(t(
                        lang,
                        "이전 토큰으로 연결한 에이전트는 다시 연결해야 합니다",
                    ))
                    .clicked()
                {
                    self.config.mcp_serve_token = crate::mcpserve::new_token();
                    self.canvas_server = None;
                    self.mark_dirty();
                }
            });
        }

        ui.separator();
        ui.horizontal(|ui| {
            if ui.button(t(lang, "도구 목록 새로고침")).clicked() {
                self.refresh_tools();
            }
            if !self.mcp_status.is_empty() {
                ui.label(subtle(&self.mcp_status));
            }
        });
        let mut said: Option<(String, ToolRule)> = None;
        egui::ScrollArea::vertical()
            .max_height(220.0)
            .show(ui, |ui| {
                if self.mcp_tools.is_empty() {
                    ui.label(subtle(t(lang, "연결된 서버의 도구가 여기에 표시됩니다.")));
                } else {
                    ui.label(subtle(t(
                        lang,
                        "에이전트가 도구를 어떻게 쓸지 하나씩 고를 수 있습니다.",
                    )));
                }
                for tool in &self.mcp_tools {
                    let key = crate::run::tool_key(&tool.server, &tool.name);
                    let rule = self.agent_rule(tool);
                    let closed = tool.destructive && !self.config.agent_destructive;
                    ui.horizontal_wrapped(|ui| {
                        let name = |rule| match rule {
                            ToolRule::Free => t(lang, "바로 씀"),
                            ToolRule::Ask => t(lang, "물어보고 씀"),
                            ToolRule::Never => t(lang, "쓰지 않음"),
                        };
                        ui.add_enabled_ui(!closed, |ui| {
                            egui::ComboBox::from_id_salt(("agent-tool", key.as_str()))
                                .selected_text(name(rule))
                                .width(104.0)
                                .show_ui(ui, |ui| {
                                    for r in [ToolRule::Free, ToolRule::Ask, ToolRule::Never] {
                                        if ui.selectable_label(r == rule, name(r)).clicked() {
                                            said = Some((key.clone(), r));
                                        }
                                    }
                                })
                                .response
                                .on_disabled_hover_text(t(
                                    lang,
                                    "파괴적 도구를 쓰게 허용해야 고를 수 있습니다",
                                ));
                        });
                        ui.label(
                            egui::RichText::new(format!("{}/{}", tool.server, tool.name))
                                .strong()
                                .color(COBALT),
                        );
                        if tool.destructive {
                            ui.label(
                                egui::RichText::new(t(lang, "⚠ 파괴적"))
                                    .small()
                                    .color(crate::theme::warn_ink(ui)),
                            )
                            .on_hover_text(t(lang, "서버가 삭제·변경하는 도구로 표시했습니다"));
                        }
                        if !tool.description.is_empty() {
                            ui.label(subtle(&tool.description));
                        }
                    });
                }
            });
        if let Some((key, rule)) = said {
            self.config.agent_tools.insert(key, rule);
            self.mark_dirty();
        }
    }

    pub(crate) fn render_tool_window(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;

        let Some(node_id) = self.tool_menu_for else {
            return;
        };
        if !self.nodes.iter().any(|n| n.id == node_id) {
            self.tool_menu_for = None;
            return;
        }
        let title = self
            .nodes
            .iter()
            .find(|n| n.id == node_id)
            .map(|n| n.title.clone())
            .unwrap_or_default();
        self.stage_modal_rect(ctx, "modal-tool");
        let mut open = true;
        let pal = palette(self.config.theme);
        crate::gui::Shell::new(
            "modal-tool",
            crate::gui::Icon::Wrench,
            t(lang, "도구 실행"),
            lang,
            self.config.theme,
        )
        .subtitle(&title)
        .size(440.0, 340.0)
        .min_size(340.0, 220.0)
        // A long tool description or arguments grew it past the screen, its buttons below.
        .scroll()
        .show(ctx, &mut open, |ui| {
            let connected = self.mcp.connected_names();
            if connected.is_empty() {
                ui.label(subtle(t(
                    lang,
                    "연결된 MCP 서버가 없습니다. 설정 → MCP 연결에서 서버를 연결하세요.",
                )));
                return;
            }
            if self.tool_server.is_empty() || !connected.contains(&self.tool_server) {
                self.tool_server = connected[0].clone();
                self.tool_name.clear();
            }
            let names: Vec<String> = self
                .mcp_tools
                .iter()
                .filter(|t| t.server == self.tool_server)
                .map(|t| t.name.clone())
                .collect();
            if !names.is_empty() && (self.tool_name.is_empty() || !names.contains(&self.tool_name))
            {
                self.tool_name = names[0].clone();
            }
            // A label column and a field column, as a form.
            egui::Grid::new("tool-form")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label(t(lang, "서버"));
                    egui::ComboBox::from_id_salt("tool-server")
                        .selected_text(&self.tool_server)
                        .show_ui(ui, |ui| {
                            for name in &connected {
                                ui.selectable_value(&mut self.tool_server, name.clone(), name);
                            }
                        });
                    ui.end_row();
                    if !names.is_empty() {
                        ui.label(t(lang, "도구"));
                        egui::ComboBox::from_id_salt("tool-name")
                            .selected_text(&self.tool_name)
                            .show_ui(ui, |ui| {
                                for name in &names {
                                    ui.selectable_value(&mut self.tool_name, name.clone(), name);
                                }
                            });
                        ui.end_row();
                    }
                });
            if names.is_empty() {
                ui.label(subtle(t(
                    lang,
                    "이 서버의 도구 목록이 없습니다. 설정에서 새로고침하세요.",
                )));
            } else if let Some(desc) = self
                .mcp_tools
                .iter()
                .find(|t| t.server == self.tool_server && t.name == self.tool_name)
                .map(|t| t.description.clone())
                && !desc.is_empty()
            {
                ui.label(subtle(&desc));
            }
            ui.add_space(4.0);
            ui.label(t(lang, "인자 (JSON 객체):"));
            ui.add(
                egui::TextEdit::multiline(&mut self.tool_args)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .code_editor()
                    .hint_text("{}"),
            );
            ui.label(subtle(t(
                lang,
                "결과는 노드의 컨텍스트로 첨부되어 다음 생성에 함께 전송됩니다.",
            )));
            use crate::gui::Weight::{Plain, Primary};
            match crate::gui::footer(
                ui,
                &pal,
                &[(t(lang, "도구 실행"), Primary), (t(lang, "닫기"), Plain)],
            ) {
                Some(0) => {
                    if self.spawn_tool_call(
                        node_id,
                        self.tool_server.clone(),
                        self.tool_name.clone(),
                        self.tool_args.clone(),
                    ) {
                        self.tool_menu_for = None;
                    }
                }
                Some(_) => self.tool_menu_for = None,
                None => {}
            }
        });
        if !open {
            self.tool_menu_for = None;
        }
    }

    /// Where a window of `size` first opens over the canvas: at the side that covers fewer
    /// cards, clear of the menu and the results. In the middle it hid what it adds to.
    fn free_side(&self, size: [f32; 2]) -> egui::Pos2 {
        let Some([left, top, right, bottom]) = self.central_rect else {
            return egui::pos2(80.0, 80.0);
        };
        let at = |x: f32| {
            let min = egui::pos2(x.max(left + 12.0), top + 12.0);
            let max = egui::pos2(min.x + size[0], (min.y + size[1]).min(bottom));
            egui::Rect::from_min_max(min, max)
        };
        let covered = |window: egui::Rect| -> f32 {
            self.nodes
                .iter()
                .filter_map(|n| n.last_rect)
                .map(|r| egui::Rect::from_min_max([r[0], r[1]].into(), [r[2], r[3]].into()))
                .map(|card| window.intersect(card))
                .filter(|hit| hit.is_positive())
                .map(|hit| hit.area())
                .sum()
        };
        let sides = [at(right - size[0] - 12.0), at(left + 12.0)];
        if covered(sides[1]) < covered(sides[0]) {
            sides[1].min
        } else {
            sides[0].min
        }
    }

    /// The window of plans: the samples and the saved ones, which load without a model, and
    /// the plan being checked, one of those or one the assistant had made.
    pub(crate) fn render_blueprint_window(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        if !self.blueprint_open {
            return;
        }
        self.stage_modal_rect(ctx, "modal-blueprint");
        if self.blueprint_job.is_some() {
            // The elapsed seconds tick on even when nothing moves.
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        let mut open = true;
        crate::gui::Shell::new(
            "modal-blueprint",
            crate::gui::Icon::Layers,
            t(lang, "샘플·보관함"),
            lang,
            self.config.theme,
        )
        .size(BLUEPRINT_SIZE[0], BLUEPRINT_SIZE[1])
        .min_size(380.0, 300.0)
        .at(self.free_side(BLUEPRINT_SIZE))
        .show(ctx, &mut open, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("blueprint-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    self.blueprint_progress_ui(ui);
                    if self.blueprint_preview.is_some() {
                        self.blueprint_preview_ui(ui);
                        ui.separator();
                    }
                    self.blueprint_library_ui(ui);
                });
        });
        if !open {
            self.blueprint_open = false;
        }
    }

    /// How the plan being made goes, with a button to stop it, and what came of the last one.
    fn blueprint_progress_ui(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        if let Some(job) = &self.blueprint_job {
            let spent = job.started.elapsed().as_secs().to_string();
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(subtle(t(lang, "{s}초").replace("{s}", &spent)));
                if ui.button(t(lang, "취소")).clicked() {
                    self.cancel_blueprint();
                }
            });
        }
        if !self.blueprint_status.is_empty() {
            ui.label(&self.blueprint_status);
        }
    }

    /// The plan before it goes on the canvas: leave nodes out, edit titles, prompts and
    /// memos, see what may not run, ask for changes, then add it.
    fn blueprint_preview_ui(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        let busy = self.blueprint_job.is_some();
        let amber = crate::theme::warn_ink(ui);
        let mut add = false;
        let mut discard = false;
        let mut revise = false;
        let mut kept = 0;
        if let Some(crate::state::BlueprintPreview {
            serial,
            plan,
            keep,
            env,
            ..
        }) = self.blueprint_preview.as_mut()
        {
            kept = keep.iter().filter(|k| **k).count();
            let total = plan.nodes.len();
            // A plan that is being changed on request comes back whole, in place of this one:
            // what was written in it meanwhile was gone (12-27, D11).
            ui.add_enabled_ui(!busy, |ui| {
                ui.horizontal(|ui| {
                    ui.label(section_title(t(lang, "계획 미리보기")));
                    ui.label(subtle(
                        t(lang, "{kept}/{total}개 사용")
                            .replace("{kept}", &kept.to_string())
                            .replace("{total}", &plan.nodes.len().to_string()),
                    ));
                });
                ui.horizontal(|ui| {
                    ui.label(t(lang, "이름:"));
                    ui.add(
                        egui::TextEdit::singleline(&mut plan.title)
                            .id_salt(("plan-title", *serial))
                            .desired_width(240.0)
                            .hint_text(t(lang, "그룹 제목이 됩니다")),
                    )
                    .own_undo();
                });
                if !plan.warnings.is_empty() {
                    egui::CollapsingHeader::new(
                        egui::RichText::new(
                            t(lang, "확인할 점 {n}개")
                                .replace("{n}", &plan.warnings.len().to_string()),
                        )
                        .color(amber),
                    )
                    .id_salt("blueprint-warnings")
                    .default_open(true)
                    .show(ui, |ui| {
                        for w in &plan.warnings {
                            let w = crate::i18n::translated(lang, w);
                            ui.label(egui::RichText::new(format!("• {w}")).color(amber));
                        }
                    });
                }
                // With nodes left out, the plan that would be added is checked again (numbers as
                // it would be added).
                if kept < total {
                    let rest = crate::blueprint::keep_only(plan, keep);
                    let mut notes = rest.warnings.clone();
                    notes.extend(crate::blueprint::check_plan(&rest, env));
                    if !notes.is_empty() {
                        egui::CollapsingHeader::new(
                            egui::RichText::new(
                                t(lang, "뺀 노드를 반영하면 확인할 점 {n}개")
                                    .replace("{n}", &notes.len().to_string()),
                            )
                            .color(amber),
                        )
                        .id_salt("blueprint-kept-warnings")
                        .default_open(true)
                        .show(ui, |ui| {
                            for w in &notes {
                                let w = crate::i18n::translated(lang, w);
                                ui.label(egui::RichText::new(format!("• {w}")).color(amber));
                            }
                        });
                    }
                }
                // Rows out of sight with a known height take their space only: a plan of
                // hundreds of nodes laid out every row's fields every frame.
                let view = ui.clip_rect().expand(200.0);
                let heights = &mut self.blueprint_row_heights;
                for (i, node) in plan.nodes.iter_mut().enumerate() {
                    let top = ui.cursor().min.y;
                    if let Some(h) = heights.get(&i).copied()
                        && (top + h < view.min.y || top > view.max.y)
                    {
                        // Measured with the gap after it, which the space gets again.
                        let gap = ui.spacing().item_spacing.y;
                        ui.allocate_space(egui::vec2(ui.available_width(), (h - gap).max(0.0)));
                        continue;
                    }
                    ui.horizontal(|ui| {
                        if let Some(k) = keep.get_mut(i) {
                            ui.checkbox(k, "")
                                .on_hover_text(t(lang, "끄면 이 노드를 빼고 앞뒤를 이어 줍니다"));
                        }
                        ui.label(egui::RichText::new(format!("{}.", i + 1)).strong());
                        ui.add(
                            egui::TextEdit::singleline(&mut node.title)
                                .id_salt(("plan-node", *serial, i))
                                .desired_width(150.0),
                        )
                        .own_undo();
                        ui.label(subtle(crate::phrases::shown(node.mode, lang)));
                        if !node.inputs.is_empty() {
                            let from: Vec<String> =
                                node.inputs.iter().map(|s| (s + 1).to_string()).collect();
                            ui.label(subtle(format!("← {}", from.join(", "))));
                        }
                        if !node.existing_inputs.is_empty() || !node.feeds.is_empty() {
                            ui.label(subtle(t(lang, "캔버스 연결")))
                                .on_hover_text(format!(
                                    "← {:?} · → {:?}",
                                    node.existing_inputs, node.feeds
                                ));
                        }
                    });
                    egui::CollapsingHeader::new(t(lang, "프롬프트·메모"))
                        .id_salt(("blueprint-node", i))
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut node.prompt)
                                    .id_salt(("plan-prompt", *serial, i))
                                    .desired_rows(3)
                                    .desired_width(f32::INFINITY),
                            )
                            .own_undo();
                            ui.add(
                                egui::TextEdit::singleline(&mut node.memo)
                                    .id_salt(("plan-memo", *serial, i))
                                    .desired_width(f32::INFINITY)
                                    .hint_text(t(lang, "메모:")),
                            )
                            .own_undo();
                        });
                    heights.insert(i, ui.cursor().min.y - top);
                }
            });
        }
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.blueprint_group, t(lang, "그룹으로 묶기"));
            ui.checkbox(
                &mut self.blueprint_run_after,
                t(lang, "추가한 뒤 바로 실행"),
            );
        });
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    kept > 0 && !busy,
                    egui::Button::new(
                        egui::RichText::new(
                            t(lang, "캔버스에 추가 ({n}개)").replace("{n}", &kept.to_string()),
                        )
                        .strong(),
                    ),
                )
                .clicked()
            {
                add = true;
            }
            if ui.button(t(lang, "버리기")).clicked() {
                discard = true;
            }
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.blueprint_feedback)
                    .desired_width(300.0)
                    .hint_text(t(lang, "예: 3번 뒤에 검수 단계를 넣어 줘")),
            );
            if ui
                .add_enabled(!busy, egui::Button::new(t(lang, "수정 요청")))
                .on_hover_text(t(lang, "지금 계획과 요청을 함께 보내 고친 계획을 받습니다"))
                .clicked()
            {
                revise = true;
            }
        });
        // A revision comes back whole, in one answer: a long plan may not fit.
        if kept > 16 {
            ui.label(subtle(t(
                lang,
                "큰 계획은 수정 답이 잘릴 수 있습니다. 실패하면 설명을 고쳐 다시 만드세요.",
            )));
        }
        if add {
            self.add_blueprint_preview();
        }
        if discard {
            self.blueprint_preview = None;
        }
        if revise {
            self.spawn_blueprint_revise();
        }
    }

    /// Built-in and saved plans (loaded without a model), saving the preview, and plan
    /// files.
    fn blueprint_library_ui(&mut self, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        enum Pick {
            Sample(usize),
            Load(usize),
            Delete(String),
            Save,
            Export,
            Import,
            Ask,
            Recording,
        }
        let mut pick = None;
        let saved = self.blueprint_library().clone();
        // Gone, a plan is on no undo list: it takes two presses (12-27, D10).
        let sure_for = std::time::Duration::from_secs(4);
        let armed = self.plan_armed.as_ref();
        let armed = armed.filter(|(_, at)| at.elapsed() < sure_for);
        let armed = armed.map(|(name, _)| name.clone());
        let has_preview = self.blueprint_preview.is_some();
        // A request's answer would replace what is loaded now.
        let idle = self.blueprint_job.is_none();
        let pal = palette(self.config.theme);
        ui.label(subtle(t(
            lang,
            "API 없이 불러와 미리보기로 엽니다 (Mock에서도 됩니다)",
        )));
        ui.label(subtle(t(
            lang,
            "예시 입력으로 시작해 넣자마자 돌아갑니다. 데모(Mock)에서는 흐름은 그대로, 글은 데모 글입니다",
        )));
        ui.horizontal_wrapped(|ui| {
            // What is not here, the assistant makes.
            if ui
                .button(t(lang, "AI와 대화로 만들기"))
                .on_hover_text(t(
                    lang,
                    "AI와 대화하면서 노드·프롬프트·연결·설정을 만들고 고칩니다",
                ))
                .clicked()
            {
                pick = Some(Pick::Ask);
            }
            if ui
                .button(t(lang, "녹음으로 문서 만들기"))
                .on_hover_text(t(
                    lang,
                    "음성 → 텍스트 → 회의록 정리 → 워드 저장(문서 폴더) 노드 셋을 연결해 만듭니다",
                ))
                .clicked()
            {
                pick = Some(Pick::Recording);
            }
        });
        ui.label(egui::RichText::new(t(lang, "기본 제공")).strong());
        for (i, b) in crate::samples::BUILTIN.iter().enumerate() {
            let name = t(lang, b.name);
            let row = pick_row(ui, &pal, ("sample", i), name, idle, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(name).strong());
                    let ready = match b.ready {
                        crate::samples::Ready::Now => ui.visuals().weak_text_color(),
                        crate::samples::Ready::Internet => ui.visuals().warn_fg_color,
                    };
                    ui.label(
                        egui::RichText::new(t(lang, b.ready.label()))
                            .small()
                            .color(ready),
                    );
                    for tag in b.tags {
                        let tag = format!("#{}", t(lang, tag));
                        ui.label(egui::RichText::new(tag).small());
                    }
                });
                ui.label(subtle(t(lang, b.about)));
            });
            if row.clicked() {
                pick = Some(Pick::Sample(i));
            }
        }
        if !saved.is_empty() {
            ui.label(egui::RichText::new(t(lang, "저장한 계획")).strong());
            for (i, s) in saved.iter().enumerate() {
                let right = egui::Layout::right_to_left(egui::Align::Center);
                let size = egui::vec2(ui.available_width(), 32.0);
                ui.allocate_ui_with_layout(size, right, |ui| {
                    let sure = armed.as_ref() == Some(&s.name);
                    let label = t(lang, if sure { "정말 지우기" } else { "삭제" });
                    if ui.small_button(label).clicked() {
                        pick = Some(Pick::Delete(s.name.clone()));
                    }
                    let left = egui::Layout::top_down(egui::Align::Min);
                    ui.with_layout(left, |ui| {
                        let row = pick_row(ui, &pal, ("saved", i), &s.name, idle, |ui| {
                            ui.add(egui::Label::new(&s.name).truncate());
                        });
                        if row.clicked() {
                            pick = Some(Pick::Load(i));
                        }
                    });
                });
            }
        }
        ui.add_enabled_ui(has_preview, |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.blueprint_save_name)
                        .desired_width(180.0)
                        .hint_text(t(lang, "저장할 이름 (비우면 계획 이름)")),
                );
                if ui.button(t(lang, "미리보기 저장")).clicked() {
                    pick = Some(Pick::Save);
                }
                if ui.button(t(lang, "파일로 내보내기")).clicked() {
                    pick = Some(Pick::Export);
                }
            });
        });
        if ui
            .add_enabled(idle, egui::Button::new(t(lang, "파일에서 가져오기")))
            .clicked()
        {
            pick = Some(Pick::Import);
        }
        match pick {
            Some(Pick::Sample(i)) => self.load_sample(i),
            Some(Pick::Load(i)) => {
                if let Some(s) = saved.get(i) {
                    self.load_plan(&s.name, &s.plan, s.foreign);
                }
            }
            Some(Pick::Delete(name)) if armed.as_ref() == Some(&name) => {
                self.plan_armed = None;
                self.blueprint_status.clear();
                self.delete_saved_blueprint(&name);
            }
            Some(Pick::Delete(name)) => {
                self.plan_armed = Some((name, std::time::Instant::now()));
                self.blueprint_status = t(lang, "한 번 더 누르면 삭제됩니다.").to_string();
                ui.ctx().request_repaint_after(sure_for);
            }
            Some(Pick::Save) => self.save_blueprint_preview(),
            Some(Pick::Export) => self.export_blueprint_preview(),
            Some(Pick::Import) => self.import_blueprint_file(),
            Some(Pick::Ask) => {
                self.open_assist();
                crate::winreg::Win::Assist.raise(ui.ctx());
            }
            Some(Pick::Recording) => self.lay_recording_doc(),
            None => {}
        }
    }

    /// Opens the node output standalone (OS) window. Called directly by the zoom button.
    pub(crate) fn open_output_window(&mut self, node_id: usize) {
        self.raise_output_window = self.output_window.is_some();
        self.output_window = Some(node_id);
    }

    /// Standalone output window contents: shows the full node text in a large scroll view.
    pub(crate) fn render_output_window(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let lang = self.config.lang;
        let Some(id) = self.output_window else {
            return;
        };
        let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
            self.output_window = None;
            return;
        };
        // Up to the window's cap each frame (the whole output was cloned and laid out every
        // frame); "copy" reads the node's full text.
        let title = node.title.clone();
        let (shown, note) = crate::cards::window_cut(lang, &node.output, false);
        let (output, note) = (shown.to_string(), note);
        let image_path = node.image_path.clone();
        let pal = palette(self.config.theme);
        let chars = t(lang, "{n}자").replace("{n}", &node.output.chars().count().to_string());
        crate::gui::window_header(ui, &pal, crate::gui::Icon::Doc, &title, &chars, |_| {});
        // View options: font size and monospace. Shares settings with the live results view.
        let text_cfg_before = (self.config.text_size, self.config.text_mono);
        ui.horizontal_wrapped(|ui| {
            ui.label(subtle(t(lang, "글자 크기")));
            ui.add(egui::Slider::new(&mut self.config.text_size, 10.0..=28.0).suffix("px"));
            ui.checkbox(&mut self.config.text_mono, t(lang, "고정폭"));
        });
        if (self.config.text_size, self.config.text_mono) != text_cfg_before {
            self.mark_dirty();
        }
        // Shows a representative/generated image above the output when present (same spec as the results panel).
        if let Some(path) = image_path {
            match self.node_textures.load(ctx, id, &path) {
                crate::nodeimage::NodeImage::Ready(tex) => {
                    output_frame(ctx).show(ui, |ui| {
                        ui.add(
                            egui::Image::new(&tex)
                                .max_width(ui.available_width())
                                .max_height(self.config.image_h),
                        );
                    });
                }
                crate::nodeimage::NodeImage::Loading => {
                    ui.label(subtle(t(lang, "(이미지 불러오는 중…)")));
                }
                crate::nodeimage::NodeImage::Missing => {
                    ui.label(subtle(t(lang, "(이미지를 찾을 수 없음)")));
                }
            }
        }
        // Buttons first: the text area takes all remaining height, so a row placed after it
        // ended up below the window's bottom edge.
        ui.horizontal(|ui| {
            if theme_button(ui, t(lang, "출력 복사"), pal.accent).clicked() {
                if let Some(n) = self.nodes.iter().find(|n| n.id == id) {
                    ctx.copy_text(n.output.clone());
                }
                self.status = t(lang, "출력을 클립보드에 복사했습니다.").to_string();
            }
            if ui
                .button(t(lang, "편집"))
                .on_hover_text(t(lang, "출력을 글·표로 고칩니다"))
                .clicked()
            {
                self.open_edit(crate::editwin::Target::Output(id));
            }
            if ui.button(t(lang, "닫기")).clicked() {
                self.output_window = None;
            }
        });
        if let Some(n) = self.nodes.iter().find(|n| n.id == id) {
            crate::gui::suggestion_chips(ui, lang, &n.output);
        }
        ui.separator();
        let body = output_text(&output, self.config.text_size, self.config.text_mono);
        output_frame(ctx).show(ui, |ui| {
            egui::ScrollArea::both()
                .auto_shrink([false, false])
                .scroll_source(text_scroll_source())
                .show(ui, |ui| {
                    let label = ui.add(egui::Label::new(body).wrap().selectable(true));
                    if let Some(note) = &note {
                        ui.label(subtle(note.as_str()));
                    }
                    // A right click copies all of it, not only what the window shows.
                    if label.secondary_clicked()
                        && let Some(full) = self
                            .nodes
                            .iter()
                            .find(|n| n.id == id)
                            .map(|n| n.output.clone())
                        && let Some(note) = crate::cards::right_click_copied(&label, &full, lang)
                    {
                        self.status = note;
                    }
                });
        });
    }

    /// Combined-results zoom window: shows the merged full output in a large scroll view.
    pub(crate) fn render_combined_zoom(&mut self, ctx: &egui::Context) {
        let lang = self.config.lang;
        if !self.show_combined_zoom {
            return;
        }
        // Joined once per change and laid out up to its cap; "copy all" takes everything.
        let all = crate::cards::cached_combined(ctx, &self.nodes, lang);
        let (text, note) = crate::cards::window_cut(lang, &all, false);
        self.stage_modal_rect(ctx, "modal-combined-zoom");
        let mut open = true;
        let mut close_clicked = false;
        crate::gui::Shell::new(
            "modal-combined-zoom",
            crate::gui::Icon::Doc,
            t(lang, "전체 결과 — 전문"),
            lang,
            self.config.theme,
        )
        .subtitle(t(lang, "모든 노드의 출력을 한 글로"))
        .size(640.0, 460.0)
        .min_size(360.0, 240.0)
        .show(ctx, &mut open, |ui| {
            // Keeps content inside the scroll area so the window does not fill the screen.
            // Users resize freely by dragging corners (no max size).
            egui::ScrollArea::both()
                .auto_shrink([false, false])
                .max_height((ui.available_height() - 40.0).max(120.0))
                .show(ui, |ui| {
                    ui.add(egui::Label::new(text).wrap().selectable(true));
                    if let Some(note) = &note {
                        ui.label(subtle(note.as_str()));
                    }
                });
            ui.horizontal(|ui| {
                if ui.button(t(lang, "전체 복사")).clicked() {
                    ctx.copy_text(all.to_string());
                    self.status = t(lang, "전체 결과를 복사했습니다.").to_string();
                }
                if ui.button(t(lang, "닫기")).clicked() {
                    close_clicked = true;
                }
            });
        });
        if !open || close_clicked {
            self.show_combined_zoom = false;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_license_and_third_party_notices_are_complete() {
        let license = include_str!("../LICENSE");
        assert!(license.contains("Apache License"));
        assert!(license.contains("Version 2.0"));
        assert_eq!(env!("CARGO_PKG_LICENSE"), "Apache-2.0");
        // One address everywhere: the About window, the notices and the README.
        assert_eq!(
            super::REPOSITORY,
            "https://github.com/lightgo-la/Symphony-Canvas"
        );

        let notices = include_str!("../THIRD_PARTY_NOTICES.txt");
        let line = format!("Repository: {}", super::REPOSITORY);
        assert!(notices.lines().any(|l| l == line));
        assert!(include_str!("../README.md").contains(&format!("{}.git", super::REPOSITORY)));
        for required in [
            "UBUNTU FONT LICENCE Version 1.0",
            "SIL OPEN FONT LICENSE Version 1.1",
            "BITSTREAM VERA LICENSE",
            "Mozilla Public License Version 2.0",
            "option-ext v0.2.0",
            "self_cell v1.3.0",
            "aws-lc-sys",
            "encoding_rs",
            "Adobe Glyph List",
            "https://github.com/kohler/lcdf-typetools",
            "https://github.com/michal-h21/htfgen",
            "UNICODE LICENSE V3",
            "Copyright 2011 Canonical Ltd.",
            "Copyright 2013 Google Inc.",
            "Copyright 2002-2019 Adobe",
            "Redistributions in binary form must reproduce the above copyright",
            "Copyright 2015-2016 Brian Smith.",
            "Steven G. Kargl",
            "The Rust Project Developers",
            "LLVM Exceptions to the Apache 2.0 License",
            "GNU LESSER GENERAL PUBLIC LICENSE",
            "wayland-client v0.31.15",
            "windows_aarch64_msvc v0.52.6",
            "windows_x86_64_msvc v0.52.6",
            "Microsoft Edge WebView2 SDK v1.0.3650.58",
            "webview2-com-sys v0.39.1",
            "wry v0.58.2",
        ] {
            assert!(
                notices.contains(required),
                "missing required notice section: {required}"
            );
        }
    }
}
