//! The look of AI reports — in the AI window, Word, PDF and web page files: ready-made
//! designs to start from and an editor for every part of one (colours, the title band,
//! typeface, corners, sizes, cell room, stripes).

use eframe::egui::{self, Color32};

use crate::i18n::{Lang, t};
use crate::theme::Palette;

/// How the title band is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Band {
    /// A filled band, the title on it.
    #[default]
    Solid,
    /// No fill: the title over a thick rule.
    Rule,
    /// A tinted band with a thick bar on its left.
    Side,
}

impl Band {
    pub const ALL: [Band; 3] = [Band::Solid, Band::Rule, Band::Side];

    pub fn label(self) -> &'static str {
        match self {
            Band::Solid => "채운 띠",
            Band::Rule => "밑줄",
            Band::Side => "옆 막대",
        }
    }
}

/// The typeface of the files (the window keeps the app's).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Typeface {
    #[default]
    Gothic,
    Myeongjo,
}

impl Typeface {
    pub fn label(self) -> &'static str {
        match self {
            Typeface::Gothic => "고딕",
            Typeface::Myeongjo => "명조",
        }
    }

    /// The Word font name.
    pub fn word(self) -> &'static str {
        match self {
            Typeface::Gothic => "Malgun Gothic",
            Typeface::Myeongjo => "Batang",
        }
    }

    /// The CSS font list.
    pub fn css(self) -> &'static str {
        match self {
            Typeface::Gothic => "'Malgun Gothic','Apple SD Gothic Neo',sans-serif",
            Typeface::Myeongjo => "'Batang','바탕','AppleMyungjo',serif",
        }
    }
}

/// Every part of a report's look. Colours are sRGB.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Design {
    /// The ready-made design it started from.
    #[serde(default, deserialize_with = "crate::store::lenient")]
    pub preset: Preset,
    pub band: [u8; 3],
    pub band_text: [u8; 3],
    /// The report table's header row and the number badges.
    pub header: [u8; 3],
    pub header_text: [u8; 3],
    /// Section names, fact names and the inner tables' headers.
    pub tint: [u8; 3],
    /// Bars, bullets, sub-headings and links of the design.
    pub mark: [u8; 3],
    pub stripe: [u8; 3],
    pub line: [u8; 3],
    pub warn: [u8; 3],
    pub text: [u8; 3],
    #[serde(default, deserialize_with = "crate::store::lenient")]
    pub band_kind: Band,
    #[serde(default, deserialize_with = "crate::store::lenient")]
    pub typeface: Typeface,
    /// Corner rounding (points).
    #[serde(default = "default_radius")]
    pub radius: u8,
    /// Title and body sizes in the files (points); the window scales the title alike.
    #[serde(default = "default_title")]
    pub title_pt: f32,
    #[serde(default = "default_body")]
    pub body_pt: f32,
    /// Room inside each cell (points, up and down; sideways a little more).
    #[serde(default = "default_pad")]
    pub pad: f32,
    #[serde(default = "default_true")]
    pub stripes: bool,
}

fn default_radius() -> u8 {
    8
}
pub(crate) fn default_title() -> f32 {
    20.0
}
pub(crate) fn default_body() -> f32 {
    10.5
}
pub(crate) fn default_pad() -> f32 {
    7.0
}
fn default_true() -> bool {
    true
}

pub fn c32(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

pub fn hex(c: [u8; 3]) -> String {
    format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

fn rgb(hex: u32) -> [u8; 3] {
    [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8]
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])]
}

const WHITE: [u8; 3] = [255, 255, 255];

impl Design {
    /// Follows the app's theme: its accent (deeper on dark themes) on white paper.
    pub fn auto(pal: &Palette) -> Self {
        let a = pal.accent;
        let accent = [a.r(), a.g(), a.b()];
        // Deeper where white does not read on it. A gradient's accent is deep already: once
        // more, the band was nearly black (12-24, D7).
        let fill = if pal.dark && crate::theme::contrast(Color32::WHITE, a) < 4.5 {
            mix(accent, [0, 0, 0], 0.38)
        } else {
            accent
        };
        Self::from_accent(fill, accent, Preset::Auto)
    }

    /// A design of one accent: the band and header in it, tints of it elsewhere.
    pub fn from_accent(fill: [u8; 3], mark: [u8; 3], preset: Preset) -> Self {
        Self {
            preset,
            band: fill,
            band_text: WHITE,
            header: fill,
            header_text: WHITE,
            tint: mix(WHITE, fill, 0.14),
            mark,
            stripe: mix(WHITE, fill, 0.04),
            line: mix(WHITE, [60, 70, 90], 0.25),
            warn: rgb(0xFDE3D0),
            text: rgb(0x1F2937),
            band_kind: Band::Solid,
            typeface: Typeface::Gothic,
            radius: default_radius(),
            title_pt: default_title(),
            body_pt: default_body(),
            pad: default_pad(),
            stripes: true,
        }
    }

    /// The design differs from the ready-made one it started from.
    pub fn edited(&self) -> bool {
        // A kept design that started from the app's theme is a copy frozen as edited: it
        // no longer follows the theme. Shown as "follow the app's theme" with no way
        // back, a theme change silently stopped reaching reports.
        self.preset == Preset::Auto || *self != self.preset.design()
    }
}

/// The ready-made designs.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Preset {
    /// The app's theme.
    #[default]
    Auto,
    CorporateBlue,
    ExecutiveNavy,
    MidnightGold,
    EmeraldFinance,
    BurgundyClassic,
    SlateMinimal,
    GraphiteMono,
    OceanTeal,
    RoyalPurple,
    SunsetCoral,
    Forest,
    CharcoalOrange,
    IvoryClassic,
    NordicFrost,
    RoseGold,
    Sapphire,
    Copper,
    Olive,
    IndigoTech,
    Crimson,
    Sand,
    ArcticCyan,
    Plum,
    SteelBlue,
    MonoEditorial,
    MintFresh,
}

/// One design's values, briefly: band, band text, header, header text, tint, mark,
/// stripe, line, warn, text, band kind, typeface, corners.
#[allow(clippy::too_many_arguments)]
fn make(
    preset: Preset,
    band: u32,
    band_text: u32,
    header: u32,
    header_text: u32,
    tint: u32,
    mark: u32,
    stripe: u32,
    line: u32,
    kind: Band,
    face: Typeface,
    radius: u8,
) -> Design {
    Design {
        preset,
        band: rgb(band),
        band_text: rgb(band_text),
        header: rgb(header),
        header_text: rgb(header_text),
        tint: rgb(tint),
        mark: rgb(mark),
        stripe: rgb(stripe),
        line: rgb(line),
        warn: rgb(0xFDE3D0),
        text: rgb(0x1F2937),
        band_kind: kind,
        typeface: face,
        radius,
        title_pt: default_title(),
        body_pt: default_body(),
        pad: default_pad(),
        stripes: true,
    }
}

impl Preset {
    pub const ALL: [Preset; 27] = [
        Preset::Auto,
        Preset::CorporateBlue,
        Preset::ExecutiveNavy,
        Preset::MidnightGold,
        Preset::EmeraldFinance,
        Preset::BurgundyClassic,
        Preset::SlateMinimal,
        Preset::GraphiteMono,
        Preset::OceanTeal,
        Preset::RoyalPurple,
        Preset::SunsetCoral,
        Preset::Forest,
        Preset::CharcoalOrange,
        Preset::IvoryClassic,
        Preset::NordicFrost,
        Preset::RoseGold,
        Preset::Sapphire,
        Preset::Copper,
        Preset::Olive,
        Preset::IndigoTech,
        Preset::Crimson,
        Preset::Sand,
        Preset::ArcticCyan,
        Preset::Plum,
        Preset::SteelBlue,
        Preset::MonoEditorial,
        Preset::MintFresh,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Preset::Auto => "앱 테마 따르기",
            Preset::CorporateBlue => "코퍼릿 블루",
            Preset::ExecutiveNavy => "이그제큐티브 네이비",
            Preset::MidnightGold => "미드나잇 골드",
            Preset::EmeraldFinance => "에메랄드 파이낸스",
            Preset::BurgundyClassic => "버건디 클래식",
            Preset::SlateMinimal => "슬레이트 미니멀",
            Preset::GraphiteMono => "그래파이트 모노",
            Preset::OceanTeal => "오션 틸",
            Preset::RoyalPurple => "로열 퍼플",
            Preset::SunsetCoral => "선셋 코랄",
            Preset::Forest => "포레스트",
            Preset::CharcoalOrange => "차콜 오렌지",
            Preset::IvoryClassic => "아이보리 클래식",
            Preset::NordicFrost => "노르딕 프로스트",
            Preset::RoseGold => "로즈 골드",
            Preset::Sapphire => "사파이어",
            Preset::Copper => "코퍼",
            Preset::Olive => "올리브",
            Preset::IndigoTech => "인디고 테크",
            Preset::Crimson => "크림슨",
            Preset::Sand => "샌드 베이지",
            Preset::ArcticCyan => "아틱 시안",
            Preset::Plum => "플럼",
            Preset::SteelBlue => "스틸 블루",
            Preset::MonoEditorial => "모노 에디토리얼",
            Preset::MintFresh => "민트 프레시",
        }
    }

    /// The design's values (Auto: the default light theme's; the app fills in its own).
    pub fn design(self) -> Design {
        use Band::*;
        use Typeface::*;
        let p = self;
        match self {
            Preset::Auto => Design::from_accent(rgb(0x0064E0), rgb(0x0064E0), p),
            Preset::CorporateBlue => make(
                p, 0x0B5CD5, 0xFFFFFF, 0x0B5CD5, 0xFFFFFF, 0xE6EFFC, 0x0B5CD5, 0xF5F8FE, 0xC9D6EA,
                Solid, Gothic, 10,
            ),
            Preset::ExecutiveNavy => make(
                p, 0x13294B, 0xFFFFFF, 0x13294B, 0xFFFFFF, 0xE8ECF3, 0xB8902F, 0xF7F8FA, 0xCBD2DD,
                Solid, Gothic, 4,
            ),
            Preset::MidnightGold => make(
                p, 0x111111, 0xE3C77A, 0x1C1C1C, 0xE3C77A, 0xF4EFE2, 0xB8902F, 0xFBF9F3, 0xD9D2BF,
                Solid, Myeongjo, 0,
            ),
            Preset::EmeraldFinance => make(
                p, 0x0F6B4F, 0xFFFFFF, 0x0F6B4F, 0xFFFFFF, 0xE4F2EC, 0x0F6B4F, 0xF5FAF8, 0xC4DDD3,
                Solid, Gothic, 8,
            ),
            Preset::BurgundyClassic => make(
                p, 0x6D1A2C, 0xFFFFFF, 0x6D1A2C, 0xFFFFFF, 0xF5E7EA, 0x8E2A3F, 0xFBF6F7, 0xDDC6CB,
                Solid, Myeongjo, 2,
            ),
            Preset::SlateMinimal => make(
                p, 0x334155, 0x0F172A, 0xF1F5F9, 0x0F172A, 0xF8FAFC, 0x334155, 0xFBFCFD, 0xE2E8F0,
                Rule, Gothic, 0,
            ),
            Preset::GraphiteMono => make(
                p, 0x2B2B2B, 0xFFFFFF, 0x3A3A3A, 0xFFFFFF, 0xEFEFEF, 0x2B2B2B, 0xF7F7F7, 0xD4D4D4,
                Solid, Gothic, 0,
            ),
            Preset::OceanTeal => make(
                p, 0x0E7C86, 0xFFFFFF, 0x0E7C86, 0xFFFFFF, 0xE3F3F4, 0x0E7C86, 0xF4FAFA, 0xC3E0E2,
                Solid, Gothic, 12,
            ),
            Preset::RoyalPurple => make(
                p, 0x4B2A86, 0xFFFFFF, 0x4B2A86, 0xFFFFFF, 0xEEE8F7, 0x6B46C1, 0xF9F7FC, 0xD6CCE8,
                Solid, Gothic, 10,
            ),
            Preset::SunsetCoral => {
                let mut d = make(
                    p, 0xE4572E, 0xFFFFFF, 0xE4572E, 0xFFFFFF, 0xFCEAE4, 0xE4572E, 0xFEF7F4,
                    0xF0D0C5, Solid, Gothic, 14,
                );
                // Its tints are close to the usual warning colour.
                d.warn = rgb(0xFFE9A8);
                d
            }
            Preset::Forest => make(
                p, 0x2D4A2B, 0xFFFFFF, 0x2D4A2B, 0xFFFFFF, 0xE8EFE6, 0x5B8C3A, 0xF6F9F5, 0xCBD8C7,
                Solid, Gothic, 6,
            ),
            Preset::CharcoalOrange => make(
                p, 0x262A30, 0xFFFFFF, 0x262A30, 0xFFFFFF, 0xF2F3F5, 0xF28C28, 0xFAFAFB, 0xD5D8DD,
                Side, Gothic, 4,
            ),
            Preset::IvoryClassic => make(
                p, 0xF6F1E7, 0x3B2F2F, 0xEDE4D3, 0x3B2F2F, 0xF8F3EA, 0x8B5E34, 0xFCFAF5, 0xDCCFB8,
                Side, Myeongjo, 0,
            ),
            Preset::NordicFrost => make(
                p, 0xE9F1F7, 0x1D3557, 0x1D3557, 0xFFFFFF, 0xF1F6FA, 0x457B9D, 0xF8FBFD, 0xD3E1EC,
                Side, Gothic, 8,
            ),
            Preset::RoseGold => make(
                p, 0xB76E79, 0xFFFFFF, 0xB76E79, 0xFFFFFF, 0xF7EBED, 0xB76E79, 0xFCF7F8, 0xE8D3D6,
                Solid, Gothic, 16,
            ),
            Preset::Sapphire => make(
                p, 0x0F4C81, 0xFFFFFF, 0x0F4C81, 0xFFFFFF, 0xE5EEF6, 0x1D6FB8, 0xF5F9FC, 0xC6D7E7,
                Solid, Gothic, 6,
            ),
            Preset::Copper => make(
                p, 0x8C4A2F, 0xFFFFFF, 0x8C4A2F, 0xFFFFFF, 0xF5EAE4, 0xB87333, 0xFCF8F5, 0xE3D0C4,
                Solid, Myeongjo, 4,
            ),
            Preset::Olive => make(
                p, 0x556B2F, 0xFFFFFF, 0x556B2F, 0xFFFFFF, 0xEEF1E5, 0x6B8E23, 0xF9FAF5, 0xD5DCC3,
                Solid, Gothic, 6,
            ),
            Preset::IndigoTech => make(
                p, 0x312E81, 0xFFFFFF, 0x4338CA, 0xFFFFFF, 0xEEF2FF, 0x6366F1, 0xF8F9FF, 0xD6DAF5,
                Solid, Gothic, 12,
            ),
            Preset::Crimson => make(
                p, 0x9B1B30, 0xFFFFFF, 0x9B1B30, 0xFFFFFF, 0xF8E8EB, 0xC8102E, 0xFDF6F7, 0xE9CDD2,
                Solid, Gothic, 4,
            ),
            Preset::Sand => make(
                p, 0xC2A878, 0x2E2A24, 0xE8DCC4, 0x2E2A24, 0xF5EFE3, 0x8A6D3B, 0xFBF8F2, 0xE2D6BF,
                Solid, Myeongjo, 10,
            ),
            Preset::ArcticCyan => make(
                p, 0x0891B2, 0xFFFFFF, 0x0891B2, 0xFFFFFF, 0xE0F4F9, 0x0891B2, 0xF3FBFD, 0xBFE3EC,
                Solid, Gothic, 14,
            ),
            Preset::Plum => make(
                p, 0x5B2A4D, 0xFFFFFF, 0x5B2A4D, 0xFFFFFF, 0xF3E9F0, 0x8E4585, 0xFBF7FA, 0xE0CEDB,
                Solid, Gothic, 8,
            ),
            Preset::SteelBlue => make(
                p, 0x415A77, 0xFFFFFF, 0x415A77, 0xFFFFFF, 0xE9EEF3, 0x778DA9, 0xF7F9FB, 0xD0D9E3,
                Solid, Gothic, 6,
            ),
            Preset::MonoEditorial => make(
                p, 0x111111, 0x111111, 0x111111, 0xFFFFFF, 0xF5F5F5, 0x111111, 0xFAFAFA, 0xE5E5E5,
                Rule, Myeongjo, 0,
            ),
            Preset::MintFresh => make(
                p, 0x2BB673, 0xFFFFFF, 0x1E8E5A, 0xFFFFFF, 0xE6F7EE, 0x2BB673, 0xF5FCF8, 0xC8EBD7,
                Solid, Gothic, 16,
            ),
        }
    }
}

#[cfg(test)]
impl Design {
    /// The design a new install has, for tests.
    pub fn plain() -> Design {
        current(
            &None,
            &crate::theme::palette(crate::theme::Theme::default()),
        )
    }
}

/// The design in use: the one kept in the settings, or the app theme's.
pub fn current(kept: &Option<Design>, pal: &Palette) -> Design {
    kept.clone().unwrap_or_else(|| Design::auto(pal))
}

/// A row of small colour swatches showing a design.
fn swatches(ui: &mut egui::Ui, d: &Design) {
    for c in [d.band, d.header, d.mark, d.tint] {
        let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 12.0), egui::Sense::hover());
        ui.painter().rect_filled(r, 2.0, c32(c));
    }
}

/// A design the person named and kept.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SavedDesign {
    pub name: String,
    pub design: Design,
}

/// The editor's own state between frames.
#[derive(Clone, Debug, Default)]
pub struct EditorState {
    /// The design before a pick replaced an edited or named one: one step back.
    pub before: Option<Option<Design>>,
    /// The name typed for "save this design".
    pub name: String,
}

/// The design editor: a ready-made design to start from, then every part of it. Returns
/// whether the kept design changed.
pub fn editor(
    ui: &mut egui::Ui,
    lang: Lang,
    kept: &mut Option<Design>,
    pal: &Palette,
    saved: &mut Vec<SavedDesign>,
    st: &mut EditorState,
) -> bool {
    let was = kept.clone();
    let changed = editor_parts(ui, lang, kept, pal, saved, st);
    // A pick that threw away edits (or a named design) can be taken back: a click in the
    // list lost an hour's colours without a word.
    let lost = was
        .as_ref()
        .is_some_and(|d| d.edited() || saved.iter().any(|s| s.design == *d));
    // A pick, not an edit: the design is now a ready-made one, a named one or the theme.
    let picked = kept.as_ref().is_none_or(|k| {
        saved.iter().any(|s| s.design == *k) || Preset::ALL.iter().any(|p| p.design() == *k)
    });
    if changed && lost && picked && *kept != was {
        st.before = Some(was);
    }
    changed
}

fn editor_parts(
    ui: &mut egui::Ui,
    lang: Lang,
    kept: &mut Option<Design>,
    pal: &Palette,
    saved: &mut Vec<SavedDesign>,
    st: &mut EditorState,
) -> bool {
    let mut changed = false;
    let mut d = current(kept, pal);
    let named: Option<String> = saved
        .iter()
        .find(|s| Some(&s.design) == kept.as_ref())
        .map(|s| s.name.clone());
    let shown = if kept.is_none() {
        t(lang, Preset::Auto.label()).to_string()
    } else if let Some(n) = &named {
        n.clone()
    } else if d.edited() {
        format!("{} ({})", t(lang, d.preset.label()), t(lang, "편집됨"))
    } else {
        t(lang, d.preset.label()).to_string()
    };
    ui.label(egui::RichText::new(t(lang, "디자인")).strong());
    egui::ComboBox::from_id_salt("report-preset")
        .selected_text(shown)
        .width(ui.available_width() - 8.0)
        .height(520.0)
        .show_ui(ui, |ui| {
            for p in Preset::ALL {
                ui.horizontal(|ui| {
                    if p != Preset::Auto {
                        swatches(ui, &p.design());
                    }
                    let on =
                        named.is_none() && kept.as_ref().map_or(Preset::Auto, |k| k.preset) == p;
                    if ui.selectable_label(on, t(lang, p.label())).clicked() {
                        *kept = (p != Preset::Auto).then(|| p.design());
                        changed = true;
                    }
                });
            }
            if !saved.is_empty() {
                ui.separator();
                ui.label(egui::RichText::new(t(lang, "내 디자인")).strong());
                for s in saved.iter() {
                    ui.horizontal(|ui| {
                        swatches(ui, &s.design);
                        let on = Some(&s.design) == kept.as_ref();
                        if ui.selectable_label(on, &s.name).clicked() {
                            *kept = Some(s.design.clone());
                            changed = true;
                        }
                    });
                }
            }
        });
    if let Some(before) = st.before.clone() {
        let back = ui
            .button(t(lang, "바꾸기 전 디자인으로 되돌리기"))
            .on_hover_text(t(lang, "방금 고르기 전에 쓰던 디자인으로 돌아갑니다."));
        if back.clicked() {
            *kept = before;
            st.before = None;
            return true;
        }
    }
    // Named designs: kept with the settings, picked from the list above.
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut st.name)
                .hint_text(t(lang, "디자인 이름"))
                .desired_width(140.0),
        );
        let name = st.name.trim().to_string();
        let save = ui
            .add_enabled(
                !name.is_empty(),
                egui::Button::new(t(lang, "이 디자인 저장")),
            )
            .on_hover_text(t(
                lang,
                "지금 디자인을 이 이름으로 둡니다. 같은 이름이면 바꿉니다.",
            ));
        if save.clicked() {
            let design = current(kept, pal);
            match saved.iter_mut().find(|s| s.name == name) {
                Some(s) => s.design = design.clone(),
                None => saved.push(SavedDesign {
                    name,
                    design: design.clone(),
                }),
            }
            *kept = Some(design);
            st.name.clear();
            changed = true;
        }
        if let Some(i) = named
            .as_ref()
            .and_then(|n| saved.iter().position(|s| s.name == *n))
            && ui
                .button(t(lang, "내 디자인에서 빼기"))
                .on_hover_text(t(
                    lang,
                    "이 이름의 디자인을 목록에서 뺍니다. 지금 보고서의 모양은 그대로입니다.",
                ))
                .clicked()
        {
            saved.remove(i);
            changed = true;
        }
    });
    if changed {
        return true;
    }
    ui.add_space(6.0);
    let mut edit = false;
    egui::Grid::new("report-design-colours")
        .num_columns(2)
        .spacing([10.0, 4.0])
        .show(ui, |ui| {
            let mut colour = |ui: &mut egui::Ui, label: &'static str, c: &mut [u8; 3]| {
                ui.label(t(lang, label));
                let mut v = *c;
                if egui::color_picker::color_edit_button_srgb(ui, &mut v).changed() {
                    *c = v;
                    edit = true;
                }
                ui.end_row();
            };
            colour(ui, "제목 띠", &mut d.band);
            colour(ui, "제목 글자", &mut d.band_text);
            colour(ui, "머리줄", &mut d.header);
            colour(ui, "머리줄 글자", &mut d.header_text);
            colour(ui, "항목 칸", &mut d.tint);
            colour(ui, "강조 표시", &mut d.mark);
            colour(ui, "줄무늬", &mut d.stripe);
            colour(ui, "선", &mut d.line);
            colour(ui, "경고 칸", &mut d.warn);
            colour(ui, "본문 글자", &mut d.text);
        });
    ui.add_space(6.0);
    ui.label(t(lang, "제목 띠 모양"));
    ui.horizontal_wrapped(|ui| {
        for b in Band::ALL {
            if ui
                .selectable_label(d.band_kind == b, t(lang, b.label()))
                .clicked()
            {
                d.band_kind = b;
                edit = true;
            }
        }
    });
    ui.label(t(lang, "서체 (파일)"));
    ui.horizontal(|ui| {
        for f in [Typeface::Gothic, Typeface::Myeongjo] {
            if ui
                .selectable_label(d.typeface == f, t(lang, f.label()))
                .clicked()
            {
                d.typeface = f;
                edit = true;
            }
        }
    });
    let mut slider = |ui: &mut egui::Ui, label: &'static str, add: egui::Slider| {
        ui.label(t(lang, label));
        if ui.add(add).changed() {
            edit = true;
        }
    };
    slider(
        ui,
        "모서리 둥글기",
        egui::Slider::new(&mut d.radius, 0..=20),
    );
    slider(
        ui,
        "제목 크기 (pt)",
        egui::Slider::new(&mut d.title_pt, 14.0..=32.0).step_by(0.5),
    );
    slider(
        ui,
        "본문 크기 (pt)",
        egui::Slider::new(&mut d.body_pt, 8.0..=14.0).step_by(0.5),
    );
    slider(
        ui,
        "칸 여백",
        egui::Slider::new(&mut d.pad, 3.0..=14.0).step_by(0.5),
    );
    if ui.checkbox(&mut d.stripes, t(lang, "줄무늬")).changed() {
        edit = true;
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if kept.is_some()
            && d.edited()
            && ui
                .button(t(lang, "처음 디자인으로"))
                .on_hover_text(t(lang, "고친 것을 버리고 고른 디자인으로 돌아갑니다."))
                .clicked()
        {
            if d.preset == Preset::Auto {
                // Back to following the theme, not to the theme's colours of today.
                *kept = None;
                changed = true;
            } else {
                d = d.preset.design();
                edit = true;
            }
        }
        if kept.is_some() && ui.button(t(lang, "앱 테마 따르기")).clicked() {
            *kept = None;
            changed = true;
        }
    });
    if changed {
        return true;
    }
    if edit {
        *kept = Some(d);
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// More than twenty ready-made designs, each its own (no two share band, header and
    /// mark colours) and each unedited as made.
    #[test]
    fn there_are_more_than_twenty_ready_made_designs_and_each_is_its_own() {
        let made: Vec<Preset> = Preset::ALL
            .into_iter()
            .filter(|p| *p != Preset::Auto)
            .collect();
        assert!(made.len() >= 20, "{}", made.len());
        let mut seen = std::collections::HashSet::new();
        for p in &made {
            let d = p.design();
            assert_eq!(d.preset, *p);
            assert!(!d.edited(), "{p:?} is itself");
            assert!(
                seen.insert((d.band, d.header, d.mark)),
                "{p:?} repeats another"
            );
        }
        let mut d = Preset::Sapphire.design();
        d.radius = 1;
        assert!(d.edited());
        // A12 (2026-11-25): a copy of the theme's design, once kept, is an edited one.
        let mut theme = Design::auto(&crate::theme::palette(crate::theme::Theme::default()));
        theme.radius = 1;
        assert_eq!(theme.preset, Preset::Auto);
        assert!(theme.edited());
    }

    /// 2026-12-24, D7: white reads on every gradient design's accent already, so the band is
    /// that colour (once more darkened it was nearly black). A bright accent of a flat dark
    /// theme is still made deep enough to be written on.
    #[test]
    fn the_band_of_a_theme_is_deepened_only_where_white_needs_it() {
        let white_on = |c: [u8; 3]| {
            crate::theme::contrast(Color32::WHITE, Color32::from_rgb(c[0], c[1], c[2]))
        };
        let mut deepened = 0;
        for theme in crate::theme::Theme::ALL {
            let pal = crate::theme::palette(theme);
            let accent = [pal.accent.r(), pal.accent.g(), pal.accent.b()];
            let band = Design::auto(&pal).band;
            if crate::gradient::of(theme).is_some() {
                assert_eq!(band, accent, "{theme:?}");
            }
            if band != accent {
                deepened += 1;
                assert!(white_on(band) > white_on(accent), "{theme:?}");
            }
        }
        assert!(deepened > 0);
    }

    /// A design kept in the settings reads back the same; an older one without the newer
    /// parts gets their defaults.
    #[test]
    fn a_design_round_trips_and_old_ones_get_defaults() {
        let d = Preset::IvoryClassic.design();
        let back: Design = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(back, d);
        let old = r#"{"band":[1,2,3],"band_text":[1,2,3],"header":[1,2,3],"header_text":[1,2,3],"tint":[1,2,3],"mark":[1,2,3],"stripe":[1,2,3],"line":[1,2,3],"warn":[1,2,3],"text":[1,2,3]}"#;
        let d: Design = serde_json::from_str(old).unwrap();
        assert_eq!(
            (d.radius, d.title_pt, d.pad, d.stripes),
            (8, 20.0, 7.0, true)
        );
        assert_eq!(d.band_kind, Band::Solid);
    }
}
