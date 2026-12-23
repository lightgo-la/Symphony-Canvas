//! The 20 gradient designs: three rich colors that run over the two rails, the canvas, the
//! cards' title bars, the main buttons and the plates under pictures. What is drawn on a
//! gradient (pictures, titles) is white, so every color is deep enough for white to read.
use std::sync::OnceLock;

use eframe::egui::{self, Color32, CornerRadius, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

use crate::theme::{Palette, Theme, contrast, mix};

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// The designs, in the order of the picker. The colors are darkened as far as white needs.
const DESIGNS: [(Theme, [Color32; 3]); 20] = [
    (
        Theme::Aurora,
        [rgb(0, 168, 150), rgb(40, 110, 230), rgb(150, 60, 230)],
    ),
    (
        Theme::Nebula,
        [rgb(90, 50, 220), rgb(190, 40, 190), rgb(240, 70, 110)],
    ),
    (
        Theme::RoyalPurple,
        [rgb(60, 30, 150), rgb(112, 50, 210), rgb(170, 80, 240)],
    ),
    (
        Theme::Sapphire,
        [rgb(16, 40, 130), rgb(25, 90, 220), rgb(20, 160, 230)],
    ),
    (
        Theme::Ruby,
        [rgb(110, 10, 50), rgb(200, 20, 60), rgb(240, 80, 70)],
    ),
    (
        Theme::Amethyst,
        [rgb(80, 60, 200), rgb(150, 80, 220), rgb(220, 90, 200)],
    ),
    (
        Theme::Jade,
        [rgb(0, 80, 80), rgb(0, 135, 105), rgb(70, 170, 70)],
    ),
    (
        Theme::Champagne,
        [rgb(95, 65, 30), rgb(165, 115, 40), rgb(210, 165, 90)],
    ),
    (
        Theme::RoseGold,
        [rgb(120, 50, 70), rgb(185, 95, 95), rgb(220, 150, 115)],
    ),
    (
        Theme::Opal,
        [rgb(60, 130, 200), rgb(120, 100, 210), rgb(215, 100, 160)],
    ),
    (
        Theme::Topaz,
        [rgb(170, 70, 10), rgb(215, 120, 10), rgb(200, 60, 60)],
    ),
    (
        Theme::Galaxy,
        [rgb(25, 25, 90), rgb(75, 45, 170), rgb(20, 130, 190)],
    ),
    (
        Theme::Hologram,
        [rgb(0, 160, 200), rgb(130, 80, 240), rgb(240, 50, 160)],
    ),
    (
        Theme::Flamingo,
        [rgb(200, 50, 120), rgb(240, 80, 110), rgb(245, 130, 80)],
    ),
    (
        Theme::Lava,
        [rgb(90, 15, 20), rgb(205, 45, 20), rgb(245, 130, 20)],
    ),
    (
        Theme::DeepSea,
        [rgb(5, 50, 90), rgb(0, 105, 140), rgb(0, 160, 150)],
    ),
    (
        Theme::Velvet,
        [rgb(75, 10, 60), rgb(145, 25, 95), rgb(190, 45, 80)],
    ),
    (
        Theme::Titanium,
        [rgb(50, 60, 75), rgb(95, 110, 130), rgb(130, 135, 160)],
    ),
    (
        Theme::Tropical,
        [rgb(0, 140, 130), rgb(60, 160, 60), rgb(230, 130, 30)],
    ),
    (
        Theme::BlackPearl,
        [rgb(20, 22, 30), rgb(65, 70, 95), rgb(115, 95, 125)],
    ),
];

/// How well white reads on every color of a gradient.
const WHITE_ON: f32 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Gradient {
    pub(crate) palette: Palette,
    stops: [Color32; 3],
}

/// The gradient themes, in the order of the picker.
pub(crate) fn themes() -> impl Iterator<Item = Theme> {
    DESIGNS.iter().map(|(theme, _)| *theme)
}

/// A theme's gradient. Worked out once: a palette is asked for many times a frame.
pub(crate) fn of(theme: Theme) -> Option<&'static Gradient> {
    static MADE: OnceLock<[Gradient; 20]> = OnceLock::new();
    let at = DESIGNS.iter().position(|(t, _)| *t == theme)?;
    Some(&MADE.get_or_init(|| DESIGNS.map(|(_, stops)| Gradient::new(stops)))[at])
}

fn slot() -> egui::Id {
    egui::Id::unique("gradient-theme")
}

/// Makes `theme` the one drawn in this context (`apply_meta_theme` does).
pub(crate) fn set(ctx: &egui::Context, theme: Theme) {
    ctx.data_mut(|d| d.insert_temp(slot(), theme));
}

/// The gradient of the theme drawn in this context, if it is one.
pub(crate) fn here(ctx: &egui::Context) -> Option<&'static Gradient> {
    of(ctx.data(|d| d.get_temp::<Theme>(slot()))?)
}

/// `c` darkened until white reads on it.
fn deep(c: Color32) -> Color32 {
    let mut t = 0.0;
    loop {
        let d = mix(c, Color32::BLACK, t);
        if t >= 1.0 || contrast(Color32::WHITE, d) >= WHITE_ON {
            return d;
        }
        t += 0.02;
    }
}

impl Gradient {
    fn new(stops: [Color32; 3]) -> Self {
        let stops = stops.map(deep);
        let [a, b, _] = stops;
        let night = rgb(8, 9, 18);
        // A dark middle color (black pearl) is lifted to be seen on the panels.
        let mut accent = b;
        while contrast(accent, night) < 3.2 && contrast(Color32::WHITE, accent) > 4.6 {
            accent = mix(accent, Color32::WHITE, 0.04);
        }
        let light = mix(b, Color32::WHITE, 0.5);
        Self {
            stops,
            palette: Palette {
                dark: true,
                accent,
                accent_dark: light,
                soft: mix(night, b, 0.30),
                canvas: mix(night, b, 0.16),
                menu: mix(night, a, 0.34),
                result: mix(night, a, 0.20),
                window: mix(rgb(19, 21, 33), b, 0.12),
                faint: mix(rgb(25, 28, 41), b, 0.18),
                brand: light,
            },
        }
    }

    /// The color at `t` (0 to 1) along the gradient.
    fn at(&self, t: f32) -> Color32 {
        let [a, b, c] = self.stops;
        let t = t.clamp(0.0, 1.0) * 2.0;
        if t <= 1.0 {
            mix(a, b, t)
        } else {
            mix(b, c, t - 1.0)
        }
    }

    /// Of a node that is off: sunk most of the way into the card.
    pub(crate) fn faded(&self) -> Self {
        Self {
            stops: self.stops.map(|c| mix(c, self.palette.window, 0.65)),
            ..*self
        }
    }

    /// `rect` filled from its top left to its bottom right, its upper and lower corners
    /// rounded by `top` and `bottom`. `dim` below 1 fades it.
    pub(crate) fn shape(&self, rect: Rect, top: f32, bottom: f32, dim: f32) -> Shape {
        const ROWS: usize = 8;
        const ARC: usize = 6;
        let (w, h) = (rect.width(), rect.height());
        if !(w > 0.0 && h > 0.0) {
            return Shape::Noop;
        }
        let most = (w / 2.0).min(h / 2.0).max(0.0);
        let (top, bottom) = (top.min(most), bottom.min(most));
        // Columns close together over the corners, a few between them.
        let round = top.max(bottom);
        let mut xs = vec![0.0];
        for i in 1..=ARC {
            let a = i as f32 / ARC as f32 * std::f32::consts::FRAC_PI_2;
            xs.push(round * (1.0 - a.cos()));
        }
        for i in 1..ROWS {
            xs.push(round + (w - 2.0 * round) * i as f32 / ROWS as f32);
        }
        for i in (0..=ARC).rev() {
            let a = i as f32 / ARC as f32 * std::f32::consts::FRAC_PI_2;
            xs.push(w - round * (1.0 - a.cos()));
        }
        // How far in from the edge a corner of radius `r` starts, `x` from the nearer side.
        let inset = |x: f32, r: f32| {
            let d = (r - x.min(w - x)).max(0.0);
            r - (r * r - d * d).max(0.0).sqrt()
        };
        let mut mesh = egui::Mesh::default();
        for x in &xs {
            let (y0, y1) = (inset(*x, top), h - inset(*x, bottom));
            for j in 0..=ROWS {
                let y = y0 + (y1 - y0) * j as f32 / ROWS as f32;
                let color = self.at((x + y) / (w + h)).gamma_multiply(dim);
                mesh.colored_vertex(rect.min + vec2(*x, y), color);
            }
        }
        grid(&mut mesh, xs.len(), ROWS + 1);
        Shape::mesh(mesh)
    }

    /// The canvas's color at a place (0 to 1 each way): night, with the gradient glowing
    /// through it from two corners.
    fn canvas_at(&self, u: f32, v: f32) -> Color32 {
        let night = rgb(8, 9, 18);
        let base = mix(night, self.at((u + v) / 2.0), 0.26);
        let glow = |x: f32, y: f32| {
            let d = ((u - x).powi(2) + (v - y).powi(2)).sqrt() / 0.75;
            let k = (1.0 - d).clamp(0.0, 1.0);
            k * k * (3.0 - 2.0 * k) * 0.45
        };
        let lit = mix(base, self.stops[0], glow(0.05, 0.0));
        mix(lit, self.stops[2], glow(1.0, 1.0))
    }

    /// The background of the canvas.
    pub(crate) fn canvas(&self, rect: Rect) -> Shape {
        const N: usize = 24;
        let mut mesh = egui::Mesh::default();
        for i in 0..=N {
            for j in 0..=N {
                let (u, v) = (i as f32 / N as f32, j as f32 / N as f32);
                let at = pos2(
                    rect.left() + rect.width() * u,
                    rect.top() + rect.height() * v,
                );
                mesh.colored_vertex(at, self.canvas_at(u, v));
            }
        }
        grid(&mut mesh, N + 1, N + 1);
        Shape::mesh(mesh)
    }
}

/// The triangles of a grid of vertices, laid column by column.
fn grid(mesh: &mut egui::Mesh, cols: usize, rows: usize) {
    for i in 0..cols - 1 {
        for j in 0..rows - 1 {
            let a = (i * rows + j) as u32;
            let b = a + rows as u32;
            mesh.add_triangle(a, a + 1, b);
            mesh.add_triangle(b, a + 1, b + 1);
        }
    }
}

/// A light line inside the edge, as on glass; it also smooths the mesh's hard corners.
fn glass_edge(painter: &egui::Painter, rect: Rect, radius: u8, alpha: u8) {
    painter.rect_stroke(
        rect,
        CornerRadius::same(radius),
        Stroke::new(1.0, Color32::from_white_alpha(alpha)),
        StrokeKind::Inside,
    );
}

/// `rect` in `fill`; the accent of a gradient theme is drawn as the gradient.
pub(crate) fn fill_rect(painter: &egui::Painter, rect: Rect, radius: u8, fill: Color32) {
    match here(painter.ctx()).filter(|g| g.palette.accent == fill) {
        Some(g) => {
            let round = f32::from(radius);
            painter.add(g.shape(rect, round, round, 1.0));
            if rect.height() > 6.0 {
                glass_edge(painter, rect, radius, 56);
            }
        }
        None => {
            painter.rect_filled(rect, CornerRadius::same(radius), fill);
        }
    }
}

/// A button of the accent. `add` draws it with the fill it is given: in a gradient theme
/// none, with the gradient put under it.
pub(crate) fn button(
    ui: &mut egui::Ui,
    fill: Color32,
    add: impl FnOnce(&mut egui::Ui, Color32) -> egui::Response,
) -> egui::Response {
    let Some(g) = here(ui.ctx()).filter(|g| g.palette.accent == fill) else {
        return add(ui, fill);
    };
    let under = ui.painter().add(Shape::Noop);
    let resp = add(ui, Color32::TRANSPARENT);
    let dim = if resp.enabled() { 1.0 } else { 0.4 };
    let round = f32::from(ui.visuals().widgets.inactive.corner_radius.nw);
    let mut shapes = vec![g.shape(resp.rect, round, round, dim)];
    if resp.enabled() && (resp.hovered() || resp.has_focus()) {
        shapes.push(Shape::Rect(egui::epaint::RectShape::filled(
            resp.rect,
            CornerRadius::same(round as u8),
            Color32::from_black_alpha(44),
        )));
    }
    ui.painter().set(under, Shape::Vec(shapes));
    if resp.enabled() {
        glass_edge(ui.painter(), resp.rect, round as u8, 72);
    }
    resp
}

/// A node's color. Blue is what every node starts with, so it is no pick: the gradient's
/// own color then.
pub(crate) fn node_accent(ctx: &egui::Context, accent: crate::node::NodeAccent) -> Color32 {
    match here(ctx) {
        Some(g) if accent == crate::node::NodeAccent::Blue => g.palette.accent,
        _ => {
            let (r, g, b) = accent.rgb();
            rgb(r, g, b)
        }
    }
}

/// The canvas where white reads worst: what words written on the bare canvas are judged
/// against. A gradient is lightest where it glows, in two corners.
pub(crate) fn under_words(theme: Theme, bg: crate::store::CanvasBg) -> Color32 {
    let flat = crate::theme::canvas_color(theme, bg);
    let Some(g) = of(theme).filter(|_| bg == crate::store::CanvasBg::Theme) else {
        return flat;
    };
    let (a, b) = (g.canvas_at(0.05, 0.0), g.canvas_at(1.0, 1.0));
    if contrast(Color32::WHITE, a) < contrast(Color32::WHITE, b) {
        a
    } else {
        b
    }
}

/// The line under a window's title.
pub(crate) fn hairline(painter: &egui::Painter, line: Rect, pal: &Palette) {
    match here(painter.ctx()) {
        Some(g) => painter.add(g.shape(line, 0.0, 0.0, 1.0)),
        None => painter.rect_filled(line, CornerRadius::ZERO, mix(pal.faint, pal.accent, 0.25)),
    };
}

/// A page's picture beside its name: white on a plate of the gradient, else in the accent.
pub(crate) fn header_icon(ui: &egui::Ui, rect: Rect, icon: crate::gui::Icon, accent: Color32) {
    let painter = ui.painter();
    if here(ui.ctx()).is_some() {
        fill_rect(painter, rect, 7, accent);
        crate::gui::paint_icon(painter, rect.shrink(4.5), icon, Color32::WHITE);
    } else {
        crate::gui::paint_icon(painter, rect, icon, crate::theme::legible(accent));
    }
}

/// The plate of a rail's button: dark glass, so the white on it reads better, not worse.
pub(crate) fn rail_plate(painter: &egui::Painter, rect: Rect, open: bool, resp: &egui::Response) {
    let shade = if open {
        84
    } else if resp.is_pointer_button_down_on() {
        64
    } else if resp.hovered() {
        36
    } else {
        return;
    };
    painter.rect_filled(
        rect,
        CornerRadius::same(10),
        Color32::from_black_alpha(shade),
    );
    if open {
        glass_edge(painter, rect, 10, 150);
    }
}

/// The 20 designs as pictures to pick from. True when another was picked.
pub(crate) fn swatches(ui: &mut egui::Ui, lang: crate::i18n::Lang, theme: &mut Theme) -> bool {
    const SIZE: egui::Vec2 = vec2(96.0, 54.0);
    let mut picked = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        for (each, g) in themes().filter_map(|t| Some((t, of(t)?))) {
            let name = each.label(lang);
            let on = *theme == each;
            let (rect, resp) = ui.allocate_exact_size(SIZE, egui::Sense::click());
            resp.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name)
            });
            if ui.is_rect_visible(rect) {
                let painter = ui.painter();
                painter.add(g.shape(rect, 10.0, 10.0, 1.0));
                glass_edge(painter, rect, 10, if resp.hovered() { 170 } else { 60 });
                let (text, size) = crate::gui::fit_text(
                    painter,
                    name,
                    rect.width() - 14.0,
                    crate::theme::TEXT_SMALL,
                );
                painter.text(
                    rect.left_bottom() + vec2(8.0, -7.0),
                    egui::Align2::LEFT_BOTTOM,
                    text,
                    egui::FontId::proportional(size),
                    Color32::WHITE,
                );
                let icon = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(14.0, 14.0));
                let mark = if on {
                    crate::gui::Icon::Check
                } else {
                    crate::gui::Icon::Sparkle
                };
                crate::gui::paint_icon(painter, icon, mark, Color32::WHITE);
                if on {
                    painter.rect_stroke(
                        rect,
                        CornerRadius::same(10),
                        Stroke::new(2.0, Color32::WHITE),
                        StrokeKind::Inside,
                    );
                }
                crate::gui::focus_ring(ui, &resp, rect, 10);
            }
            if resp
                .on_hover_text(name)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
                && !on
            {
                *theme = each;
                picked = true;
            }
        }
    });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    /// White pictures and small white words read on every part of every gradient, and what
    /// is written on the canvas reads on every part of it.
    #[test]
    fn white_reads_on_every_gradient() {
        let ctx = egui::Context::default();
        assert_eq!(themes().count(), 20);
        for theme in themes() {
            let g = of(theme).unwrap();
            for i in 0..=100 {
                let c = g.at(i as f32 / 100.0);
                let r = contrast(Color32::WHITE, c);
                assert!(r >= 4.5, "{theme:?} at {i}: {r:.2}");
            }
            let accent = contrast(Color32::WHITE, g.palette.accent);
            assert!(accent >= 4.5, "{theme:?} accent: {accent:.2}");
            crate::theme::apply_meta_theme(&ctx, theme);
            let visuals = ctx.global_style().visuals.clone();
            let body = visuals.widgets.noninteractive.fg_stroke.color;
            let under = under_words(theme, crate::store::CanvasBg::Theme);
            let ink = crate::theme::on_fill(under);
            let hint = crate::theme::with_subtle_on(Some((under, ink)), crate::theme::subtle_ink);
            for i in 0..=20 {
                for j in 0..=20 {
                    let c = g.canvas_at(i as f32 / 20.0, j as f32 / 20.0);
                    let r = contrast(body, c);
                    assert!(r >= 4.5, "{theme:?} canvas {i},{j}: {r:.2}");
                    let r = contrast(hint, c);
                    assert!(r >= 4.5, "{theme:?} hint {i},{j}: {r:.2}");
                }
            }
        }
    }

    /// The 20 look different from each other, and each runs through different colors.
    #[test]
    fn no_two_gradients_look_alike() {
        let far = |a: Color32, b: Color32| {
            let d = |x: u8, y: u8| (i32::from(x) - i32::from(y)).abs();
            d(a.r(), b.r()) + d(a.g(), b.g()) + d(a.b(), b.b())
        };
        let all: Vec<_> = themes().map(|t| (t, of(t).unwrap())).collect();
        for (i, (t, g)) in all.iter().enumerate() {
            assert!(far(g.stops[0], g.stops[2]) > 60, "{t:?} is one color");
            for (u, h) in &all[i + 1..] {
                let d: i32 = (0..3).map(|k| far(g.stops[k], h.stops[k])).sum();
                assert!(d > 60, "{t:?} and {u:?}: {d}");
            }
        }
    }

    /// The mesh fills its rectangle and stays in it, however small the rectangle.
    #[test]
    fn a_gradient_stays_in_its_rectangle() {
        let g = of(Theme::Aurora).unwrap();
        for size in [vec2(1.0, 1.0), vec2(56.0, 900.0), vec2(200.0, 30.0)] {
            let rect = Rect::from_min_size(pos2(10.0, 20.0), size);
            let Shape::Mesh(mesh) = g.shape(rect, 12.0, 0.0, 1.0) else {
                panic!("no mesh");
            };
            let b = mesh.calc_bounds();
            assert!(rect.expand(0.01).contains_rect(b), "{size:?}: {b:?}");
            assert!(b.expand(0.01).contains_rect(rect), "{size:?}: {b:?}");
            assert!(mesh.is_valid());
        }
        let none = Rect::from_min_size(pos2(0.0, 0.0), vec2(0.0, 5.0));
        assert_eq!(g.shape(none, 4.0, 4.0, 1.0), Shape::Noop);
    }

    /// Only a gradient theme draws gradients: the flat ones look as they did.
    #[test]
    fn a_flat_theme_draws_no_gradient() {
        let ctx = egui::Context::default();
        assert!(here(&ctx).is_none());
        crate::theme::apply_meta_theme(&ctx, Theme::Aurora);
        assert!(here(&ctx).is_some());
        crate::theme::apply_meta_theme(&ctx, Theme::Dark);
        assert!(here(&ctx).is_none());
    }

    /// A click on a picture picks its design.
    #[test]
    fn a_swatch_picks_its_design() {
        let ctx = egui::Context::default();
        let mut theme = Theme::Light;
        let at = pos2(40.0, 40.0);
        let click = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        for events in [
            vec![egui::Event::PointerMoved(at)],
            vec![click(true)],
            vec![click(false)],
        ] {
            let raw = egui::RawInput {
                events,
                ..Default::default()
            };
            crate::theme::test_pass(&ctx, raw, |ctx| {
                crate::theme::central_panel(ctx, |ui| {
                    swatches(ui, crate::i18n::Lang::En, &mut theme);
                });
            });
        }
        assert_eq!(theme, Theme::Aurora);
    }
}
