//! 54 design themes: switch accent, menu, result pane, and canvas at once. 34 are flat; 20
//! are gradients (`gradient.rs`), with white pictures on them.

use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Visuals};

/// Theme selection. Persisted to settings. Compatible with legacy values (light/dark/midnight).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Light,
    Dark,
    Midnight,
    /// The value saved before the theme was renamed.
    #[serde(rename = "metablue")]
    Cobalt,
    Ocean,
    Forest,
    Sunset,
    Sakura,
    Lavender,
    Mint,
    Sand,
    Paper,
    Slate,
    Crimson,
    Emerald,
    Gold,
    Grape,
    Coffee,
    Arctic,
    Coral,
    Mono,
    Contrast,
    Rose,
    Sky,
    Meadow,
    Peach,
    Teal,
    Indigo,
    Olive,
    Plum,
    Ivory,
    Dusk,
    Storm,
    Charcoal,
    // The gradients.
    Aurora,
    Nebula,
    RoyalPurple,
    Sapphire,
    Ruby,
    Amethyst,
    Jade,
    Champagne,
    RoseGold,
    Opal,
    Topaz,
    Galaxy,
    Hologram,
    Flamingo,
    Lava,
    DeepSea,
    Velvet,
    Titanium,
    Tropical,
    BlackPearl,
}

impl Theme {
    /// Full list of 54 (for the settings combo box), the gradients last.
    pub const ALL: [Theme; 54] = [
        Theme::Light,
        Theme::Dark,
        Theme::Midnight,
        Theme::Cobalt,
        Theme::Ocean,
        Theme::Forest,
        Theme::Sunset,
        Theme::Sakura,
        Theme::Lavender,
        Theme::Mint,
        Theme::Sand,
        Theme::Paper,
        Theme::Slate,
        Theme::Crimson,
        Theme::Emerald,
        Theme::Gold,
        Theme::Grape,
        Theme::Coffee,
        Theme::Arctic,
        Theme::Coral,
        Theme::Mono,
        Theme::Contrast,
        Theme::Rose,
        Theme::Sky,
        Theme::Meadow,
        Theme::Peach,
        Theme::Teal,
        Theme::Indigo,
        Theme::Olive,
        Theme::Plum,
        Theme::Ivory,
        Theme::Dusk,
        Theme::Storm,
        Theme::Charcoal,
        Theme::Aurora,
        Theme::Nebula,
        Theme::RoyalPurple,
        Theme::Sapphire,
        Theme::Ruby,
        Theme::Amethyst,
        Theme::Jade,
        Theme::Champagne,
        Theme::RoseGold,
        Theme::Opal,
        Theme::Topaz,
        Theme::Galaxy,
        Theme::Hologram,
        Theme::Flamingo,
        Theme::Lava,
        Theme::DeepSea,
        Theme::Velvet,
        Theme::Titanium,
        Theme::Tropical,
        Theme::BlackPearl,
    ];

    pub fn label(&self, lang: crate::i18n::Lang) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::Light => t(lang, "라이트"),
            Self::Dark => t(lang, "다크"),
            Self::Midnight => t(lang, "미드나이트"),
            Self::Cobalt => t(lang, "코발트"),
            Self::Ocean => t(lang, "오션"),
            Self::Forest => t(lang, "포레스트"),
            Self::Sunset => t(lang, "선셋"),
            Self::Sakura => t(lang, "사쿠라"),
            Self::Lavender => t(lang, "라벤더"),
            Self::Mint => t(lang, "민트"),
            Self::Sand => t(lang, "샌드"),
            Self::Paper => t(lang, "페이퍼"),
            Self::Slate => t(lang, "슬레이트"),
            Self::Crimson => t(lang, "크림슨"),
            Self::Emerald => t(lang, "에메랄드"),
            Self::Gold => t(lang, "골드"),
            Self::Grape => t(lang, "그레이프"),
            Self::Coffee => t(lang, "커피"),
            Self::Arctic => t(lang, "아크틱"),
            Self::Coral => t(lang, "코랄"),
            Self::Mono => t(lang, "모노"),
            Self::Contrast => t(lang, "고대비"),
            Self::Rose => t(lang, "로즈"),
            Self::Sky => t(lang, "스카이"),
            Self::Meadow => t(lang, "메도우"),
            Self::Peach => t(lang, "피치"),
            Self::Teal => t(lang, "틸"),
            Self::Indigo => t(lang, "인디고"),
            Self::Olive => t(lang, "올리브"),
            Self::Plum => t(lang, "플럼"),
            Self::Ivory => t(lang, "아이보리"),
            Self::Dusk => t(lang, "더스크"),
            Self::Storm => t(lang, "스톰"),
            Self::Charcoal => t(lang, "차콜"),
            Self::Aurora => t(lang, "오로라"),
            Self::Nebula => t(lang, "네뷸라"),
            Self::RoyalPurple => t(lang, "로열 퍼플"),
            Self::Sapphire => t(lang, "사파이어"),
            Self::Ruby => t(lang, "루비"),
            Self::Amethyst => t(lang, "자수정"),
            Self::Jade => t(lang, "비취"),
            Self::Champagne => t(lang, "샴페인 골드"),
            Self::RoseGold => t(lang, "로즈 골드"),
            Self::Opal => t(lang, "오팔"),
            Self::Topaz => t(lang, "토파즈"),
            Self::Galaxy => t(lang, "은하수"),
            Self::Hologram => t(lang, "홀로그램"),
            Self::Flamingo => t(lang, "플라밍고"),
            Self::Lava => t(lang, "용암"),
            Self::DeepSea => t(lang, "심해"),
            Self::Velvet => t(lang, "벨벳"),
            Self::Titanium => t(lang, "티타늄"),
            Self::Tropical => t(lang, "열대"),
            Self::BlackPearl => t(lang, "흑진주"),
        }
    }
}

/// Full color set of one theme. Menu/result panes stay readable:
/// pastel tones for light themes, navy tones for dark themes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub dark: bool,
    pub accent: Color32,
    pub accent_dark: Color32,
    pub soft: Color32,
    pub canvas: Color32,
    pub menu: Color32,
    pub result: Color32,
    pub window: Color32,
    pub faint: Color32,
    pub brand: Color32,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub fn palette(theme: Theme) -> Palette {
    if let Some(g) = crate::gradient::of(theme) {
        return g.palette;
    }
    match theme {
        Theme::Light => Palette {
            dark: false,
            accent: rgb(0, 100, 224),
            accent_dark: rgb(0, 82, 184),
            soft: rgb(231, 240, 254),
            canvas: rgb(255, 255, 255),
            menu: rgb(186, 212, 249),
            result: rgb(233, 242, 255),
            window: rgb(255, 255, 255),
            faint: rgb(228, 233, 240),
            brand: rgb(0, 100, 224),
        },
        Theme::Dark => Palette {
            dark: true,
            accent: rgb(66, 154, 255),
            accent_dark: rgb(120, 190, 255),
            soft: rgb(28, 58, 104),
            canvas: rgb(16, 20, 28),
            menu: rgb(22, 38, 66),
            result: rgb(20, 34, 60),
            window: rgb(30, 34, 44),
            faint: rgb(44, 50, 64),
            brand: rgb(120, 190, 255),
        },
        Theme::Midnight => Palette {
            dark: true,
            accent: rgb(80, 170, 255),
            accent_dark: rgb(140, 205, 255),
            soft: rgb(24, 66, 128),
            canvas: rgb(5, 12, 24),
            menu: rgb(12, 26, 50),
            result: rgb(14, 28, 52),
            window: rgb(14, 28, 52),
            faint: rgb(20, 38, 68),
            brand: rgb(140, 205, 255),
        },
        Theme::Cobalt => Palette {
            dark: false,
            accent: rgb(0, 80, 200),
            accent_dark: rgb(0, 60, 160),
            soft: rgb(214, 230, 252),
            canvas: rgb(255, 255, 255),
            menu: rgb(150, 190, 245),
            result: rgb(224, 236, 252),
            window: rgb(255, 255, 255),
            faint: rgb(210, 224, 244),
            brand: rgb(0, 70, 180),
        },
        Theme::Ocean => Palette {
            dark: false,
            accent: rgb(0, 140, 170),
            accent_dark: rgb(0, 110, 135),
            soft: rgb(214, 242, 246),
            canvas: rgb(255, 255, 255),
            menu: rgb(170, 225, 235),
            result: rgb(228, 246, 249),
            window: rgb(255, 255, 255),
            faint: rgb(208, 232, 236),
            brand: rgb(0, 120, 150),
        },
        Theme::Forest => Palette {
            dark: false,
            accent: rgb(22, 140, 70),
            accent_dark: rgb(15, 110, 55),
            soft: rgb(218, 242, 226),
            canvas: rgb(255, 255, 255),
            menu: rgb(175, 225, 190),
            result: rgb(230, 246, 234),
            window: rgb(255, 255, 255),
            faint: rgb(212, 230, 216),
            brand: rgb(18, 120, 60),
        },
        Theme::Sunset => Palette {
            dark: false,
            accent: rgb(220, 100, 20),
            accent_dark: rgb(180, 78, 12),
            soft: rgb(252, 232, 214),
            canvas: rgb(255, 255, 255),
            menu: rgb(248, 205, 165),
            result: rgb(253, 240, 226),
            window: rgb(255, 255, 255),
            faint: rgb(240, 222, 202),
            brand: rgb(195, 85, 15),
        },
        Theme::Sakura => Palette {
            dark: false,
            accent: rgb(210, 80, 135),
            accent_dark: rgb(175, 60, 110),
            soft: rgb(250, 224, 235),
            canvas: rgb(255, 255, 255),
            menu: rgb(244, 190, 210),
            result: rgb(251, 234, 242),
            window: rgb(255, 255, 255),
            faint: rgb(238, 214, 224),
            brand: rgb(190, 65, 120),
        },
        Theme::Lavender => Palette {
            dark: false,
            accent: rgb(120, 90, 200),
            accent_dark: rgb(95, 68, 170),
            soft: rgb(232, 226, 250),
            canvas: rgb(255, 255, 255),
            menu: rgb(200, 185, 242),
            result: rgb(240, 235, 251),
            window: rgb(255, 255, 255),
            faint: rgb(222, 214, 240),
            brand: rgb(100, 72, 180),
        },
        Theme::Mint => Palette {
            dark: false,
            accent: rgb(0, 150, 130),
            accent_dark: rgb(0, 120, 105),
            soft: rgb(214, 244, 236),
            canvas: rgb(255, 255, 255),
            menu: rgb(168, 230, 214),
            result: rgb(228, 248, 242),
            window: rgb(255, 255, 255),
            faint: rgb(206, 232, 224),
            brand: rgb(0, 130, 112),
        },
        Theme::Sand => Palette {
            dark: false,
            accent: rgb(170, 120, 50),
            accent_dark: rgb(140, 96, 38),
            soft: rgb(246, 232, 208),
            canvas: rgb(255, 253, 248),
            menu: rgb(232, 208, 170),
            result: rgb(248, 240, 222),
            window: rgb(255, 253, 248),
            faint: rgb(230, 214, 186),
            brand: rgb(150, 102, 40),
        },
        Theme::Paper => Palette {
            dark: false,
            accent: rgb(130, 95, 60),
            accent_dark: rgb(105, 75, 45),
            soft: rgb(240, 230, 212),
            canvas: rgb(250, 246, 236),
            menu: rgb(226, 210, 182),
            result: rgb(244, 236, 220),
            window: rgb(250, 246, 236),
            faint: rgb(224, 208, 182),
            brand: rgb(112, 80, 48),
        },
        Theme::Slate => Palette {
            dark: true,
            accent: rgb(120, 160, 210),
            accent_dark: rgb(160, 195, 230),
            soft: rgb(48, 64, 88),
            canvas: rgb(20, 26, 36),
            menu: rgb(32, 44, 62),
            result: rgb(28, 40, 56),
            window: rgb(34, 42, 56),
            faint: rgb(52, 64, 84),
            brand: rgb(160, 195, 230),
        },
        Theme::Crimson => Palette {
            dark: true,
            accent: rgb(230, 90, 110),
            accent_dark: rgb(255, 140, 155),
            soft: rgb(88, 32, 44),
            canvas: rgb(28, 14, 18),
            menu: rgb(52, 24, 32),
            result: rgb(46, 22, 30),
            window: rgb(44, 24, 30),
            faint: rgb(66, 32, 42),
            brand: rgb(255, 150, 165),
        },
        Theme::Emerald => Palette {
            dark: true,
            accent: rgb(40, 200, 130),
            accent_dark: rgb(110, 230, 170),
            soft: rgb(24, 80, 58),
            canvas: rgb(10, 26, 20),
            menu: rgb(18, 48, 36),
            result: rgb(16, 44, 34),
            window: rgb(18, 44, 34),
            faint: rgb(28, 62, 48),
            brand: rgb(110, 230, 170),
        },
        Theme::Gold => Palette {
            dark: true,
            accent: rgb(220, 170, 60),
            accent_dark: rgb(245, 205, 120),
            soft: rgb(84, 62, 26),
            canvas: rgb(26, 20, 12),
            menu: rgb(48, 36, 20),
            result: rgb(44, 34, 20),
            window: rgb(42, 32, 20),
            faint: rgb(62, 48, 28),
            brand: rgb(245, 205, 120),
        },
        Theme::Grape => Palette {
            dark: true,
            accent: rgb(170, 120, 235),
            accent_dark: rgb(200, 160, 250),
            soft: rgb(62, 40, 96),
            canvas: rgb(20, 14, 30),
            menu: rgb(38, 26, 58),
            result: rgb(34, 24, 52),
            window: rgb(36, 26, 54),
            faint: rgb(52, 38, 78),
            brand: rgb(200, 160, 250),
        },
        Theme::Coffee => Palette {
            dark: true,
            accent: rgb(200, 150, 100),
            accent_dark: rgb(230, 185, 140),
            soft: rgb(78, 56, 38),
            canvas: rgb(24, 18, 14),
            menu: rgb(44, 32, 24),
            result: rgb(40, 30, 22),
            window: rgb(40, 30, 22),
            faint: rgb(58, 42, 30),
            brand: rgb(230, 185, 140),
        },
        Theme::Arctic => Palette {
            dark: true,
            accent: rgb(110, 210, 240),
            accent_dark: rgb(170, 230, 250),
            soft: rgb(30, 70, 92),
            canvas: rgb(12, 22, 30),
            menu: rgb(22, 42, 56),
            result: rgb(20, 38, 52),
            window: rgb(22, 40, 54),
            faint: rgb(32, 56, 72),
            brand: rgb(170, 230, 250),
        },
        Theme::Coral => Palette {
            dark: false,
            accent: rgb(225, 95, 75),
            accent_dark: rgb(190, 72, 55),
            soft: rgb(250, 226, 220),
            canvas: rgb(255, 255, 255),
            menu: rgb(244, 192, 180),
            result: rgb(251, 236, 230),
            window: rgb(255, 255, 255),
            faint: rgb(236, 210, 200),
            brand: rgb(200, 80, 60),
        },
        Theme::Mono => Palette {
            dark: false,
            accent: rgb(60, 60, 60),
            accent_dark: rgb(30, 30, 30),
            soft: rgb(232, 232, 232),
            canvas: rgb(255, 255, 255),
            menu: rgb(210, 210, 210),
            result: rgb(240, 240, 240),
            window: rgb(255, 255, 255),
            faint: rgb(220, 220, 220),
            brand: rgb(40, 40, 40),
        },
        Theme::Contrast => Palette {
            dark: false,
            accent: rgb(0, 0, 0),
            accent_dark: rgb(0, 0, 0),
            soft: rgb(255, 235, 120),
            canvas: rgb(255, 255, 255),
            menu: rgb(255, 235, 120),
            result: rgb(255, 248, 210),
            window: rgb(255, 255, 255),
            faint: rgb(230, 230, 230),
            brand: rgb(0, 0, 0),
        },
        Theme::Rose => Palette {
            dark: false,
            accent: rgb(219, 39, 119),
            accent_dark: rgb(180, 25, 95),
            soft: rgb(251, 230, 240),
            canvas: rgb(255, 255, 255),
            menu: rgb(250, 210, 225),
            result: rgb(253, 235, 242),
            window: rgb(255, 255, 255),
            faint: rgb(240, 222, 230),
            brand: rgb(219, 39, 119),
        },
        Theme::Sky => Palette {
            dark: false,
            accent: rgb(2, 132, 199),
            accent_dark: rgb(2, 105, 160),
            soft: rgb(224, 242, 254),
            canvas: rgb(255, 255, 255),
            menu: rgb(186, 230, 253),
            result: rgb(228, 244, 255),
            window: rgb(255, 255, 255),
            faint: rgb(214, 228, 240),
            brand: rgb(2, 132, 199),
        },
        Theme::Meadow => Palette {
            dark: false,
            accent: rgb(22, 140, 70),
            accent_dark: rgb(15, 110, 55),
            soft: rgb(220, 244, 228),
            canvas: rgb(255, 255, 255),
            menu: rgb(187, 240, 205),
            result: rgb(224, 250, 233),
            window: rgb(255, 255, 255),
            faint: rgb(212, 230, 218),
            brand: rgb(22, 140, 70),
        },
        Theme::Peach => Palette {
            dark: false,
            accent: rgb(220, 90, 15),
            accent_dark: rgb(180, 70, 10),
            soft: rgb(255, 236, 220),
            canvas: rgb(255, 255, 255),
            menu: rgb(252, 222, 194),
            result: rgb(255, 240, 228),
            window: rgb(255, 255, 255),
            faint: rgb(240, 224, 208),
            brand: rgb(220, 90, 15),
        },
        Theme::Teal => Palette {
            dark: false,
            accent: rgb(13, 140, 130),
            accent_dark: rgb(10, 110, 102),
            soft: rgb(210, 244, 240),
            canvas: rgb(255, 255, 255),
            menu: rgb(160, 235, 226),
            result: rgb(214, 248, 244),
            window: rgb(255, 255, 255),
            faint: rgb(206, 228, 226),
            brand: rgb(13, 140, 130),
        },
        Theme::Indigo => Palette {
            dark: false,
            accent: rgb(79, 70, 229),
            accent_dark: rgb(60, 52, 185),
            soft: rgb(229, 231, 255),
            canvas: rgb(255, 255, 255),
            menu: rgb(199, 210, 254),
            result: rgb(228, 232, 255),
            window: rgb(255, 255, 255),
            faint: rgb(216, 220, 240),
            brand: rgb(79, 70, 229),
        },
        Theme::Olive => Palette {
            dark: false,
            accent: rgb(95, 150, 15),
            accent_dark: rgb(75, 120, 10),
            soft: rgb(236, 248, 210),
            canvas: rgb(255, 255, 255),
            menu: rgb(215, 240, 160),
            result: rgb(238, 250, 214),
            window: rgb(255, 255, 255),
            faint: rgb(222, 232, 200),
            brand: rgb(95, 150, 15),
        },
        Theme::Plum => Palette {
            dark: false,
            accent: rgb(162, 28, 175),
            accent_dark: rgb(130, 20, 140),
            soft: rgb(248, 228, 252),
            canvas: rgb(255, 255, 255),
            menu: rgb(240, 205, 250),
            result: rgb(249, 232, 254),
            window: rgb(255, 255, 255),
            faint: rgb(232, 214, 238),
            brand: rgb(162, 28, 175),
        },
        Theme::Ivory => Palette {
            dark: false,
            accent: rgb(170, 115, 35),
            accent_dark: rgb(140, 92, 25),
            soft: rgb(250, 242, 224),
            canvas: rgb(255, 251, 235),
            menu: rgb(242, 226, 195),
            result: rgb(250, 240, 220),
            window: rgb(255, 253, 245),
            faint: rgb(232, 220, 196),
            brand: rgb(170, 115, 35),
        },
        Theme::Dusk => Palette {
            dark: true,
            accent: rgb(196, 132, 255),
            accent_dark: rgb(220, 175, 255),
            soft: rgb(64, 44, 100),
            canvas: rgb(24, 18, 38),
            menu: rgb(48, 32, 72),
            result: rgb(40, 28, 62),
            window: rgb(30, 24, 48),
            faint: rgb(58, 44, 88),
            brand: rgb(196, 132, 255),
        },
        Theme::Storm => Palette {
            dark: true,
            accent: rgb(96, 165, 250),
            accent_dark: rgb(140, 195, 255),
            soft: rgb(38, 62, 100),
            canvas: rgb(15, 23, 42),
            menu: rgb(35, 50, 75),
            result: rgb(28, 40, 62),
            window: rgb(30, 41, 59),
            faint: rgb(48, 64, 92),
            brand: rgb(96, 165, 250),
        },
        Theme::Charcoal => Palette {
            dark: true,
            accent: rgb(255, 180, 60),
            accent_dark: rgb(255, 205, 120),
            soft: rgb(70, 58, 40),
            canvas: rgb(12, 12, 14),
            menu: rgb(40, 40, 46),
            result: rgb(32, 32, 38),
            window: rgb(24, 24, 27),
            faint: rgb(54, 54, 60),
            brand: rgb(255, 180, 60),
        },
        // The gradients, answered above. Each by its name: a theme added without its colors
        // was the Dark one, and nothing said so.
        Theme::Aurora
        | Theme::Nebula
        | Theme::RoyalPurple
        | Theme::Sapphire
        | Theme::Ruby
        | Theme::Amethyst
        | Theme::Jade
        | Theme::Champagne
        | Theme::RoseGold
        | Theme::Opal
        | Theme::Topaz
        | Theme::Galaxy
        | Theme::Hologram
        | Theme::Flamingo
        | Theme::Lava
        | Theme::DeepSea
        | Theme::Velvet
        | Theme::Titanium
        | Theme::Tropical
        | Theme::BlackPearl => palette(Theme::Dark),
    }
}

/// Cobalt (button/link default).
pub const COBALT: Color32 = rgb(0, 100, 224);
/// Card border.
pub const CARD_STROKE: Color32 = rgb(216, 225, 236);
/// Dark navy text.
pub const INK: Color32 = rgb(5, 5, 5);
/// Secondary text.
pub const INK_SUB: Color32 = rgb(101, 103, 107);
/// Fill of a stop button (white text 5.8:1).
pub const STOP_RED: Color32 = rgb(200, 30, 30);

/// Called at app startup and on theme change.
pub fn apply_meta_theme(ctx: &egui::Context, theme: Theme) {
    dress(ctx, theme);
    let pal = palette(theme);
    let sub = subtle_color(&pal);
    SUBTLE.store(
        u32::from_le_bytes([sub.r(), sub.g(), sub.b(), 0]),
        std::sync::atomic::Ordering::Relaxed,
    );
    if let Ok(mut fills) = FILLS.write() {
        *fills = (pal.dark, panel_fills(&pal));
    }
}

/// `theme` in this context alone. What `subtle_ink` and `legible` answer from is one for
/// the whole process: a test that wears a theme would dress those beside it.
pub(crate) fn dress(ctx: &egui::Context, theme: Theme) {
    let pal = palette(theme);
    crate::gradient::set(ctx, theme);
    let mut v = if pal.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.dark_mode = pal.dark;
    v.panel_fill = pal.canvas;
    v.window_fill = pal.window;
    v.faint_bg_color = pal.faint;
    v.extreme_bg_color = pal.faint;
    v.code_bg_color = pal.soft;
    let panels = panel_fills(&pal);
    // Body text: egui's default grays read 2.8-3.8:1 on the output fill of the dark themes.
    let body = readable_over(
        if pal.dark {
            rgb(226, 230, 238)
        } else {
            rgb(31, 41, 55)
        },
        &panels,
        4.5,
    );
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, body);
    // Links: the accent, darkened or lightened where it read under 4.5:1 (Coral, Sunset...).
    v.hyperlink_color = readable_over(pal.accent, &[pal.window, pal.menu, pal.result], 4.5);
    // Selection was `soft`, the same color as output backgrounds (code_bg): selected text
    // showed no highlight at all. Tint it with the accent and pick readable text on it.
    let sel = mix(pal.soft, pal.accent, 0.45);
    v.selection.bg_fill = sel;
    v.selection.stroke = Stroke::new(1.0_f32, on_fill(sel));
    // Checkbox / radio boxes and slider rails paint with inactive.bg_fill. As `window` they
    // vanished into the window and card fill in every theme.
    let control = mix(
        pal.window,
        if pal.dark { Color32::WHITE } else { INK },
        0.22,
    );
    if pal.dark {
        v.widgets.inactive.bg_fill = control;
        v.widgets.inactive.fg_stroke =
            Stroke::new(1.0_f32, readable_over(rgb(230, 233, 240), &[control], 4.5));
        v.widgets.hovered.bg_fill = pal.soft;
        v.widgets.hovered.fg_stroke =
            Stroke::new(1.0_f32, readable_over(rgb(240, 242, 246), &[pal.soft], 4.5));
        v.widgets.active.bg_fill = pal.soft;
        v.widgets.active.fg_stroke = v.widgets.hovered.fg_stroke;
        v.window_stroke = Stroke::new(1.0_f32, pal.faint);
    } else {
        v.widgets.inactive.bg_fill = control;
        v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, INK);
        v.widgets.hovered.bg_fill = pal.soft;
        v.widgets.hovered.fg_stroke =
            Stroke::new(1.0_f32, readable_over(pal.accent_dark, &[pal.soft], 4.5));
        v.widgets.active.bg_fill = pal.soft;
        v.widgets.active.fg_stroke = Stroke::new(1.0_f32, INK);
        v.window_stroke = Stroke::new(1.0_f32, CARD_STROKE);
    }
    // Input boxes and buttons: an edge of 3:1, where the fill alone was 1.0-1.5:1 against
    // the panel and an unfocused text box could not be told from the panel.
    let edge = readable_over(
        mix(control, if pal.dark { Color32::WHITE } else { INK }, 0.15),
        &[pal.window, pal.menu, pal.result],
        3.0,
    );
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, edge);
    v.widgets.inactive.corner_radius = CornerRadius::same(8);
    v.widgets.hovered.corner_radius = CornerRadius::same(8);
    v.widgets.active.corner_radius = CornerRadius::same(8);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(8);
    v.button_frame = true;
    if crate::gradient::of(theme).is_some() {
        // Plain buttons in the gradient's tint, not egui's grey.
        let glass = |t: f32| mix(pal.window, pal.accent_dark, t);
        v.widgets.inactive.weak_bg_fill = glass(0.14);
        v.widgets.hovered.weak_bg_fill = glass(0.26);
        v.widgets.active.weak_bg_fill = glass(0.32);
        v.widgets.open.weak_bg_fill = glass(0.20);
    }
    ctx.set_visuals(v);
}

/// The active theme's panel fills (and whether it is dark), set by `apply_meta_theme`:
/// what `legible` keeps its text readable against.
static FILLS: std::sync::RwLock<(bool, [Color32; 6])> = std::sync::RwLock::new((
    false,
    [
        rgb(255, 255, 255),
        rgb(246, 248, 251),
        rgb(250, 251, 253),
        rgb(231, 240, 253),
        rgb(255, 255, 255),
        rgb(228, 233, 240),
    ],
));

/// `pref` moved toward the readable end (white on dark fills, ink on light ones) only as far
/// as needed to reach `ratio` against every fill, so it keeps as much of its hue as it can.
pub fn readable_over(pref: Color32, fills: &[Color32], ratio: f32) -> Color32 {
    let dark = fills.first().is_some_and(|f| luminance(*f) < 0.3);
    let ink = if dark { Color32::WHITE } else { INK };
    let mut t = 0.0_f32;
    loop {
        let c = mix(pref, ink, t);
        if t >= 1.0 || fills.iter().all(|f| contrast(c, *f) >= ratio) {
            return c;
        }
        t = (t + 0.05).min(1.0);
    }
}

/// The fills text is drawn on in a theme: window, menu, result, output, canvas, faint.
pub fn panel_fills(pal: &Palette) -> [Color32; 6] {
    [
        pal.window, pal.menu, pal.result, pal.soft, pal.canvas, pal.faint,
    ]
}

/// "Done" text for a theme of these fills.
pub fn ok_ink_in(dark: bool, fills: &[Color32]) -> Color32 {
    readable_over(
        if dark {
            rgb(74, 222, 128)
        } else {
            rgb(21, 128, 61)
        },
        fills,
        4.5,
    )
}

/// Error text for a theme of these fills.
pub fn err_ink_in(dark: bool, fills: &[Color32]) -> Color32 {
    readable_over(
        if dark {
            rgb(248, 113, 113)
        } else {
            rgb(185, 28, 28)
        },
        fills,
        4.5,
    )
}

/// `pref` made readable (4.5:1) on every panel of the active theme.
pub fn legible(pref: Color32) -> Color32 {
    let fills = FILLS.read().map(|f| f.1).unwrap_or([Color32::WHITE; 6]);
    readable_over(pref, &fills, 4.5)
}

/// "Done" text in the active theme.
pub fn ok_ink() -> Color32 {
    let (dark, fills) = FILLS
        .read()
        .map(|f| *f)
        .unwrap_or((false, [Color32::WHITE; 6]));
    ok_ink_in(dark, &fills)
}

/// Error text in the active theme.
pub fn err_ink() -> Color32 {
    let (dark, fills) = FILLS
        .read()
        .map(|f| *f)
        .unwrap_or((false, [Color32::WHITE; 6]));
    err_ink_in(dark, &fills)
}

/// Text on a fill of its own (a pill, a chip): `pref` if it reads there, else closer to ink.
pub fn legible_on(pref: Color32, fill: Color32) -> Color32 {
    readable_over(pref, &[fill], 4.5)
}

/// WCAG relative luminance (0 = black, 1 = white).
fn luminance(c: Color32) -> f32 {
    let lin = |v: u8| {
        let s = v as f32 / 255.0;
        if s <= 0.039_28 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

/// WCAG contrast ratio between two colors (1..=21).
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Warning text: a dark amber on light themes, where the usual one read about 3:1.
pub fn warn_ink(ui: &egui::Ui) -> Color32 {
    legible(if ui.visuals().dark_mode {
        WARN_ON_DARK
    } else {
        rgb(180, 83, 9)
    })
}

/// The warning color on something dark, whatever the design: a card's gradient bar is.
pub const WARN_ON_DARK: Color32 = rgb(251, 191, 36);

/// Text color for a filled button: white, unless the fill is light enough that near-black reads better
/// (light accents such as Arctic or Gold made white labels about 2:1).
pub fn on_fill(fill: Color32) -> Color32 {
    if contrast(Color32::WHITE, fill) >= contrast(INK, fill) {
        Color32::WHITE
    } else {
        INK
    }
}

/// Theme accent button (bold text in white or ink, whichever reads on the accent).
pub fn theme_button(ui: &mut egui::Ui, text: &str, accent: Color32) -> egui::Response {
    crate::gradient::button(ui, accent, |ui, fill| {
        ui.add(egui::Button::new(RichText::new(text).color(on_fill(accent)).strong()).fill(fill))
    })
}

/// HUD panel frame: flat fill + 1px hairline + square corners.
/// Accents via an inner accent bar instead of a thick outline.
pub fn hud_panel_frame(fill: Color32, edge: Color32) -> egui::Frame {
    egui::Frame::default()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, edge))
        .corner_radius(CornerRadius::ZERO)
        .inner_margin(Margin::same(10))
}

/// HUD hairline: thin divider + short left accent tick.
pub fn hud_rule(ui: &mut egui::Ui, accent: Color32) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 10.0), egui::Sense::hover());
    let base = ui.visuals().widgets.noninteractive.bg_stroke.color;
    let y = rect.center().y;
    if crate::gradient::here(ui.ctx()).is_some_and(|g| g.palette.accent == accent) {
        let line = egui::Rect::from_min_max(
            egui::pos2(rect.min.x, y - 1.25),
            egui::pos2(rect.max.x, y + 1.25),
        );
        crate::gradient::fill_rect(ui.painter(), line, 1, accent);
        return;
    }
    ui.painter().line_segment(
        [
            egui::Pos2::new(rect.min.x, y),
            egui::Pos2::new(rect.max.x, y),
        ],
        Stroke::new(1.0_f32, base),
    );
    ui.painter().line_segment(
        [
            egui::Pos2::new(rect.min.x, y),
            egui::Pos2::new(rect.min.x + 28.0, y),
        ],
        Stroke::new(2.5_f32, accent),
    );
}

/// Status pill chip. Placed inline, side by side.
pub fn pill(ui: &mut egui::Ui, text: impl Into<String>, fill: Color32, fg: Color32) {
    let text: String = text.into();
    // Never wrap inside a pill: in a narrow menu "키 없음" broke into one glyph per line.
    let galley = egui::WidgetText::from(RichText::new(&text).size(TEXT_SMALL).strong().color(fg))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Body,
        );
    let padding = egui::vec2(9.0, 3.0);
    // One widget of known size: a frame opens before its size is known, so a wrapping row
    // could not move it to the next line.
    let (rect, resp) = ui.allocate_exact_size(galley.size() + padding * 2.0, egui::Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &text));
    ui.painter().rect_filled(rect, CornerRadius::same(10), fill);
    ui.painter().galley(rect.min + padding, galley, fg);
}

/// Full-width HUD primary button.
pub fn hud_button(ui: &mut egui::Ui, text: &str, fill: Color32) -> egui::Response {
    crate::gradient::button(ui, fill, |ui, under| {
        ui.add_sized(
            [ui.available_width(), 30.0],
            egui::Button::new(bold(RichText::new(text).color(on_fill(fill))))
                .fill(under)
                .stroke(Stroke::new(1.0_f32, under)),
        )
    })
}

/// Whether `fonts::install` registered a bold face. Never set in tests: their contexts may
/// not have it, and an unbound font family panics.
pub static BOLD_FACE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The font family name of the bold face.
pub const BOLD_FAMILY: &str = "bold";

/// Bold text where a bold face is installed; egui's `strong` alone only changes the color.
pub fn bold(rt: RichText) -> RichText {
    if BOLD_FACE.load(std::sync::atomic::Ordering::Relaxed) {
        rt.family(egui::FontFamily::Name(BOLD_FAMILY.into()))
    } else {
        rt.strong()
    }
}

/// Inspector card frame: one step above the background + rounded corners.
pub fn hud_card_frame(fill: Color32, edge: Color32) -> egui::Frame {
    egui::Frame::default()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, edge))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(8))
}

/// The text sizes, in one place (px): small (chips, badges), body (and buttons),
/// section titles, the brand, headings. Anything else is a glyph sized for its shape.
pub const TEXT_SMALL: f32 = 12.5;
pub const TEXT_BODY: f32 = 15.0;
pub const TEXT_SECTION: f32 = 17.0;
pub const TEXT_BRAND: f32 = 19.0;
pub const TEXT_HEADING: f32 = 22.0;
pub const TEXT_MONO: f32 = 14.0;

/// Brand logo plate: accent square + one contrasting glyph.
pub fn logo_plate(ui: &mut egui::Ui, accent: Color32, glyph: &str) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::hover());
    crate::gradient::fill_rect(ui.painter(), rect, 9, accent);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        glyph,
        egui::FontId::proportional(TEXT_BRAND),
        on_fill(accent),
    );
}

/// Linear blend of two colors (`t` = 0 → a, 1 → b).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    Color32::from_rgb(
        mix_u8(a.r(), b.r(), t),
        mix_u8(a.g(), b.g(), t),
        mix_u8(a.b(), b.b(), t),
    )
}

/// Styled card frame. Blends a touch of accent into the border.
pub fn card_frame_styled(ctx: &egui::Context, accent: Color32, radius: u8) -> egui::Frame {
    let visuals = ctx.global_style().visuals.clone();
    let base = visuals.window_stroke.color;
    let mixed = Color32::from_rgb(
        mix_u8(base.r(), accent.r(), 0.35),
        mix_u8(base.g(), accent.g(), 0.35),
        mix_u8(base.b(), accent.b(), 0.35),
    );
    egui::Frame::default()
        .fill(visuals.window_fill)
        .stroke(Stroke::new(visuals.window_stroke.width.max(1.0), mixed))
        .corner_radius(CornerRadius::same(radius))
        .inner_margin(Margin::same(10))
        .shadow(visuals.window_shadow)
}

fn mix_u8(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t)
        .round()
        .clamp(0.0, 255.0) as u8
}

/// Output area frame.
pub fn output_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::default()
        .fill(ctx.global_style().visuals.code_bg_color)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(8))
}

/// Section subtitle: above body text (15 px), not below it. Color comes from the theme.
pub fn section_title(text: &str) -> RichText {
    bold(RichText::new(text).size(TEXT_SECTION))
}

/// Helper text. Mid gray readable on both light and dark themes.
/// Scroll setup for text selection: drag yields to selection; scroll via wheel/scrollbar.
/// With drag-scroll on, dragging pans the view so text cannot be selected.
pub fn text_scroll_source() -> egui::containers::scroll_area::ScrollSource {
    egui::containers::scroll_area::ScrollSource {
        drag: egui::containers::scroll_area::DragScroll::Never,
        ..Default::default()
    }
}

/// Output text: shared body for the live/output windows. Size/monospace come from settings.
pub fn output_text(text: &str, size: f32, mono: bool) -> RichText {
    let rt = RichText::new(text).size(size.clamp(8.0, 72.0));
    if mono { rt.monospace() } else { rt }
}

pub fn subtle(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).color(subtle_ink())
}

/// The color `subtle` text gets here (a card color of its own may change it).
pub fn subtle_ink() -> Color32 {
    SUBTLE_HERE.with(|c| c.get()).unwrap_or_else(theme_subtle)
}

/// The theme's secondary-text color.
fn theme_subtle() -> Color32 {
    let [r, g, b, _] = SUBTLE
        .load(std::sync::atomic::Ordering::Relaxed)
        .to_le_bytes();
    Color32::from_rgb(r, g, b)
}

thread_local! {
    /// Secondary-text color while drawing on a fill of its own (a card's background color).
    static SUBTLE_HERE: std::cell::Cell<Option<Color32>> = const { std::cell::Cell::new(None) };
}

/// Draws `f` with secondary text readable on `fill` (`None`: the theme's own). The theme's
/// gray stays when it reads well enough there; else a softened `ink` (the text color picked
/// for that fill), or `ink` itself when even that is too faint. The color chosen holds for
/// all of `f`: the gray was read again inside, and a theme set in between (another test's,
/// on its own thread) put an unchecked gray on the card.
pub fn with_subtle_on<R>(fill: Option<(Color32, Color32)>, f: impl FnOnce() -> R) -> R {
    let here = fill.map(|(fill, ink)| {
        let base = theme_subtle();
        if contrast(base, fill) >= 4.5 {
            return base;
        }
        let soft = mix(ink, fill, 0.3);
        if contrast(soft, fill) >= 4.5 {
            soft
        } else {
            ink
        }
    });
    let before = SUBTLE_HERE.with(|c| c.replace(here));
    let out = f();
    SUBTLE_HERE.with(|c| c.set(before));
    out
}

/// White secondary text until it is dropped: on a gradient bar.
pub struct WhiteSubtle(Option<Color32>);

impl WhiteSubtle {
    pub fn on() -> Self {
        Self(SUBTLE_HERE.with(|c| c.replace(Some(Color32::WHITE))))
    }
}

impl Drop for WhiteSubtle {
    fn drop(&mut self) {
        SUBTLE_HERE.with(|c| c.set(self.0));
    }
}

/// Secondary-text color for the active theme, set by `apply_meta_theme`. A fixed gray 136
/// read at 2.3:1 on the light menu fills.
static SUBTLE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x0088_8888);

/// The palest gray (toward the text color) that keeps 4.5:1 on every panel fill of a theme.
pub fn subtle_color(pal: &Palette) -> Color32 {
    // The output fill too: hints inside a result read 2.9-4.1:1 there.
    let fills = [pal.window, pal.menu, pal.result, pal.canvas, pal.soft];
    let ink = if pal.dark { Color32::WHITE } else { INK };
    let base = mix(pal.menu, pal.window, 0.5);
    let mut t = 0.4;
    loop {
        let c = mix(base, ink, t);
        if t >= 1.0 || fills.iter().all(|f| contrast(c, *f) >= 4.5) {
            return c;
        }
        t += 0.05;
    }
}

/// Dotted vertical line for section boundaries.
pub fn dotted_vline(painter: &egui::Painter, x: f32, y0: f32, y1: f32, color: Color32) {
    let mut y = y0;
    while y < y1 {
        painter.circle_filled(egui::Pos2::new(x, y), 1.4, color);
        y += 7.0;
    }
}

/// Effective canvas background: the custom color when set, else the theme palette.
pub fn canvas_color(theme: Theme, bg: crate::store::CanvasBg) -> Color32 {
    match bg {
        crate::store::CanvasBg::Theme => palette(theme).canvas,
        crate::store::CanvasBg::Custom([r, g, b]) => Color32::from_rgb(r, g, b),
    }
}

/// Grid color matched to background brightness: cool gray when light, bright slate when dark.
pub fn grid_color(bg: Color32) -> Color32 {
    let lum = 0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32;
    if lum > 128.0 {
        Color32::from_rgb(203, 213, 225)
    } else {
        Color32::from_rgb(110, 130, 160)
    }
}

/// Wheel movement this frame in points (vertical), from the raw wheel events: what
/// `InputState::raw_scroll_delta` gave before egui 0.37. Lines count as 40 points, pages
/// as the screen height. With Shift held the wheel scrolls sideways (0.32 turned it into x),
/// so there is none: Shift+wheel zoomed the canvas.
pub fn raw_wheel_y(i: &egui::InputState) -> f32 {
    if i.modifiers.shift {
        return 0.0;
    }
    i.events
        .iter()
        .filter_map(|e| match e {
            egui::Event::MouseWheel { unit, delta, .. } => Some(match unit {
                egui::MouseWheelUnit::Point => delta.y,
                egui::MouseWheelUnit::Line => delta.y * 40.0,
                egui::MouseWheelUnit::Page => delta.y * i.content_rect().height(),
            }),
            _ => None,
        })
        .sum()
}

/// Test helper: a central panel in the root `Ui` of the current pass.
#[cfg(test)]
pub(crate) fn central_panel(ctx: &egui::Context, add: impl FnOnce(&mut egui::Ui)) {
    ctx.root_ui(|root| {
        egui::CentralPanel::default().show(root, add);
    });
}

/// Test helper: `add` in a central panel on the root `Ui` (panels are shown on a `Ui` now).
#[cfg(test)]
pub(crate) fn central<R>(ctx: &egui::Context, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ctx.root_ui(|root| egui::CentralPanel::default().show(root, add).inner)
}

/// Test helper: one pass whose texture updates are discarded (egui 0.37 refuses to drop
/// unapplied texture deltas; a headless test has no renderer to apply them).
#[cfg(test)]
pub(crate) fn test_pass(
    ctx: &egui::Context,
    raw: egui::RawInput,
    run: impl FnMut(&egui::Context),
) -> egui::FullOutput {
    let mut out = ctx.run_pass(raw, run);
    out.textures_delta.clear();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every theme keeps its text readable where it is drawn: body text on every panel and
    /// on the output fill, button text on button fills, links, secondary text, and input
    /// edges. Dark themes kept egui's gray body text (2.8-3.8:1 on outputs).
    #[test]
    fn every_theme_keeps_text_readable() {
        let ctx = egui::Context::default();
        let mut bad = Vec::new();
        for th in Theme::ALL {
            apply_meta_theme(&ctx, th);
            let pal = palette(th);
            let v = ctx.global_style().visuals.clone();
            let body = v.widgets.noninteractive.fg_stroke.color;
            let mut check = |what: &str, fg: Color32, bg: Color32, min: f32| {
                let c = contrast(fg, bg);
                if c < min {
                    bad.push(format!("{th:?} {what}: {c:.2}"));
                }
            };
            for (name, bg) in [
                ("window", pal.window),
                ("menu", pal.menu),
                ("result", pal.result),
                ("output", pal.soft),
                ("canvas", pal.canvas),
                ("faint", pal.faint),
            ] {
                check(&format!("body on {name}"), body, bg, 4.5);
            }
            for (name, bg) in [
                ("window", pal.window),
                ("menu", pal.menu),
                ("result", pal.result),
            ] {
                check(&format!("link on {name}"), v.hyperlink_color, bg, 4.5);
                check(
                    &format!("input edge on {name}"),
                    v.widgets.inactive.bg_stroke.color,
                    bg,
                    3.0,
                );
            }
            let sub = subtle_color(&pal);
            for (name, bg) in [
                ("output", pal.soft),
                ("menu", pal.menu),
                ("window", pal.window),
            ] {
                check(&format!("secondary on {name}"), sub, bg, 4.5);
            }
            check(
                "button text",
                v.widgets.inactive.fg_stroke.color,
                v.widgets.inactive.bg_fill,
                4.5,
            );
            check(
                "hovered button text",
                v.widgets.hovered.fg_stroke.color,
                v.widgets.hovered.bg_fill,
                4.5,
            );
            if crate::gradient::of(th).is_some() {
                for (name, w) in [
                    ("plain", v.widgets.inactive),
                    ("hovered plain", v.widgets.hovered),
                    ("pressed plain", v.widgets.active),
                    ("open", v.widgets.open),
                ] {
                    let text = w.fg_stroke.color;
                    check(&format!("{name} button"), text, w.weak_bg_fill, 4.5);
                }
            }
            // What `legible`, `ok_ink` and `err_ink` give in this theme (computed from the
            // palette here: the active theme is shared with tests running alongside).
            let fills = panel_fills(&pal);
            check(
                "brand title",
                readable_over(pal.brand, &fills, 4.5),
                pal.menu,
                4.5,
            );
            check("pill text", legible_on(INK_SUB, pal.faint), pal.faint, 4.5);
            for (name, bg) in [
                ("output", pal.soft),
                ("window", pal.window),
                ("result", pal.result),
            ] {
                check(
                    &format!("done on {name}"),
                    ok_ink_in(pal.dark, &fills),
                    bg,
                    4.5,
                );
                check(
                    &format!("error on {name}"),
                    err_ink_in(pal.dark, &fills),
                    bg,
                    4.5,
                );
            }
        }
        apply_meta_theme(&ctx, Theme::Light);
        assert!(bad.is_empty(), "{bad:#?}");
    }

    /// `readable_over` keeps a color that already reads, and moves one that does not only
    /// as far as needed.
    #[test]
    fn readable_over_moves_only_what_does_not_read() {
        let blue = Color32::from_rgb(0, 100, 224);
        assert_eq!(readable_over(blue, &[Color32::WHITE], 4.5), blue);
        let amber = Color32::from_rgb(217, 119, 6);
        let fixed = readable_over(amber, &[Color32::from_rgb(255, 244, 196)], 4.5);
        assert_ne!(fixed, amber);
        assert!(contrast(fixed, Color32::from_rgb(255, 244, 196)) >= 4.5);
        // On a dark fill it goes lighter, not darker.
        let dark = Color32::from_rgb(24, 24, 27);
        let up = readable_over(Color32::from_rgb(64, 64, 64), &[dark], 4.5);
        assert!(contrast(up, dark) >= 4.5 && up.r() > 64);
    }

    #[test]
    fn all_themes_roundtrip() {
        assert_eq!(Theme::ALL.len(), 54);
        for th in Theme::ALL {
            let s = serde_json::to_string(&th).unwrap();
            let back: Theme = serde_json::from_str(&s).unwrap();
            assert_eq!(back, th);
            assert!(!th.label(crate::i18n::Lang::Ko).is_empty());
            assert!(!th.label(crate::i18n::Lang::En).is_empty());
        }
    }

    /// No theme is named after a company, and a file saved with the old name opens with the
    /// same theme (and is saved so that an older copy of the app reads it).
    #[test]
    fn the_blue_theme_lost_its_brand_name_and_kept_its_saved_value() {
        let saved: Theme = serde_json::from_str("\"metablue\"").unwrap();
        assert_eq!(saved, Theme::Cobalt);
        assert_eq!(serde_json::to_string(&saved).unwrap(), "\"metablue\"");
        for lang in crate::i18n::Lang::ALL {
            for th in Theme::ALL {
                let name = th.label(lang).to_lowercase();
                assert!(
                    !name.contains("meta") && !name.contains("메타") && !name.contains("メタ"),
                    "{lang:?}: {name}"
                );
            }
        }
    }

    /// I8: the theme picker reads in every language (the names were Korean, else English),
    /// with 54 different names in each.
    #[test]
    fn theme_names_read_in_every_language() {
        use crate::i18n::Lang;
        for lang in Lang::ALL {
            let names: std::collections::HashSet<&str> =
                Theme::ALL.iter().map(|th| th.label(lang)).collect();
            assert_eq!(names.len(), 54, "{lang:?}: two themes share a name");
            if lang != Lang::Ko {
                for name in &names {
                    assert!(
                        !name.chars().any(|c| ('가'..='힣').contains(&c)),
                        "{lang:?}: {name}"
                    );
                }
            }
        }
        let own = |lang: Lang| {
            Theme::ALL
                .iter()
                .filter(|th| th.label(lang) != th.label(Lang::En))
                .count()
        };
        assert!(
            own(Lang::Ja) >= 50 && own(Lang::Ru) >= 50,
            "names left in English"
        );
        assert_eq!(Theme::Contrast.label(Lang::En), "High Contrast");
    }

    #[test]
    fn text_scroll_source_leaves_drag_to_selection() {
        let s = text_scroll_source();
        assert!(matches!(
            s.drag,
            egui::containers::scroll_area::DragScroll::Never
        ));
        assert!(s.mouse_wheel);
        assert!(s.scroll_bar);
    }

    #[test]
    fn old_theme_names_still_load() {
        let light: Theme = serde_json::from_str("\"light\"").unwrap();
        assert_eq!(light, Theme::Light);
        let dark: Theme = serde_json::from_str("\"dark\"").unwrap();
        assert_eq!(dark, Theme::Dark);
        let mid: Theme = serde_json::from_str("\"midnight\"").unwrap();
        assert_eq!(mid, Theme::Midnight);
    }

    #[test]
    fn canvas_helpers_behave() {
        use crate::store::CanvasBg;
        assert_eq!(
            canvas_color(Theme::Light, CanvasBg::Theme),
            palette(Theme::Light).canvas
        );
        assert_eq!(
            canvas_color(Theme::Dark, CanvasBg::Custom([1, 2, 3])),
            Color32::from_rgb(1, 2, 3)
        );
        assert_eq!(grid_color(Color32::WHITE), Color32::from_rgb(203, 213, 225));
        assert_eq!(grid_color(Color32::BLACK), Color32::from_rgb(110, 130, 160));
    }

    #[test]
    fn palettes_have_visible_accents() {
        for th in Theme::ALL {
            let p = palette(th);
            // Checks the accent does not blend into the background (luminance gap).
            let lum =
                |c: Color32| 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
            assert!(
                (lum(p.accent) - lum(p.window)).abs() > 20.0,
                "{th:?} accent too close to window"
            );
        }
    }

    #[test]
    fn secondary_text_reads_on_card_colors() {
        // QA U5: on a card color of its own, secondary text keeps 4.5:1 (the theme gray
        // when it already does), and goes back to the theme's after the card.
        for fill in [
            Color32::from_rgb(40, 44, 52),
            Color32::from_rgb(255, 244, 196),
            Color32::from_rgb(214, 230, 252),
            Color32::BLACK,
        ] {
            let ink = on_fill(fill);
            let used = with_subtle_on(Some((fill, ink)), subtle_ink);
            assert!(contrast(used, fill) >= 4.5, "{fill:?}: {used:?}");
        }
        // Back to the theme's own after the card. (The theme's gray is process-wide: a test
        // applying another theme at the same time changed it under `gray`, a false failure.)
        assert!(SUBTLE_HERE.with(|c| c.get()).is_none());
    }

    #[test]
    fn secondary_text_is_readable_on_every_panel() {
        for th in Theme::ALL {
            let pal = palette(th);
            let c = subtle_color(&pal);
            for (name, fill) in [
                ("window", pal.window),
                ("menu", pal.menu),
                ("result", pal.result),
            ] {
                let r = contrast(c, fill);
                assert!(r >= 4.5, "{th:?}: secondary text on {name} {r:.2}");
            }
        }
    }

    #[test]
    fn controls_and_selection_are_visible_in_every_theme() {
        let ctx = egui::Context::default();
        for th in Theme::ALL {
            apply_meta_theme(&ctx, th);
            let v = ctx.global_style().visuals.clone();
            // Unchecked boxes / slider rails against the window and card fill.
            let c = contrast(v.widgets.inactive.bg_fill, v.window_fill);
            assert!(c >= 1.3, "{th:?}: checkbox fill vs window {c:.2}");
            // Selected text against output (code_bg) and text-box (extreme_bg) backgrounds.
            let s = contrast(v.selection.bg_fill, v.code_bg_color);
            assert!(s >= 1.3, "{th:?}: selection vs output bg {s:.2}");
            let e = contrast(v.selection.bg_fill, v.extreme_bg_color);
            assert!(e >= 1.3, "{th:?}: selection vs text box {e:.2}");
            let tx = contrast(v.selection.stroke.color, v.selection.bg_fill);
            assert!(tx >= 3.0, "{th:?}: selected text {tx:.2}");
        }
    }

    #[test]
    fn accent_button_labels_are_readable_in_every_theme() {
        for th in Theme::ALL {
            let accent = palette(th).accent;
            let ratio = contrast(on_fill(accent), accent);
            // WCAG AA for large/bold text.
            assert!(ratio >= 3.0, "{th:?}: button label contrast {ratio:.2}");
        }
        assert!((contrast(Color32::WHITE, Color32::BLACK) - 21.0).abs() < 0.01);
    }
}
