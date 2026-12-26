//! Symbol pictures: a colored badge for every kind of node, shown where a node is drawn as
//! its picture and has none of its own, and the set a person picks one from. Drawn, not
//! stored: sharp at any zoom, and nothing to ship or load.
use eframe::egui::{self, Color32, Pos2, Rect, Shape, pos2, vec2};

use crate::gui::Icon;
use crate::node::{NodeAccent, NodeMode, PromptNode};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Symbol {
    pub(crate) icon: Icon,
    /// A few letters in the corner, for kinds that share an icon. Often empty.
    pub(crate) mark: &'static str,
    pub(crate) color: [u8; 3],
}

const fn sym(icon: Icon, r: u8, g: u8, b: u8) -> Symbol {
    Symbol {
        icon,
        mark: "",
        color: [r, g, b],
    }
}

impl Symbol {
    const fn mark(mut self, mark: &'static str) -> Self {
        self.mark = mark;
        self
    }
}

/// The symbols to pick from. The name is what a document keeps: never rename one.
pub(crate) const PICKS: [(&str, Symbol); 36] = [
    ("sparkle", sym(Icon::Sparkle, 37, 99, 235)),
    ("chip", sym(Icon::Chip, 109, 40, 217)),
    ("picture", sym(Icon::Picture, 219, 39, 119)),
    ("mic", sym(Icon::Mic, 225, 29, 72)),
    ("braces", sym(Icon::Braces, 51, 65, 85)),
    ("chart", sym(Icon::Chart, 5, 122, 85)),
    ("text", sym(Icon::TextFormat, 67, 56, 202)),
    ("layers", sym(Icon::Layers, 14, 116, 144)),
    ("clock", sym(Icon::Clock, 180, 83, 9)),
    ("list", sym(Icon::ListCheck, 21, 128, 61)),
    ("nodes", sym(Icon::Nodes, 126, 34, 206)),
    ("check", sym(Icon::Check, 21, 128, 61)),
    ("folder", sym(Icon::Folder, 202, 100, 4)),
    ("save", sym(Icon::Save, 3, 105, 161)),
    ("plug", sym(Icon::Plug, 190, 24, 93)),
    ("bell", sym(Icon::Bell, 194, 65, 12)),
    ("grid", sym(Icon::Grid, 15, 118, 110)),
    ("question", sym(Icon::Question, 124, 58, 237)),
    ("mail", sym(Icon::Mail, 2, 132, 199)),
    ("share", sym(Icon::Share, 192, 38, 211)),
    ("globe", sym(Icon::Globe, 8, 145, 178)),
    ("book", sym(Icon::Book, 146, 64, 14)),
    ("bookmark", sym(Icon::Bookmark, 185, 28, 28)),
    ("doc", sym(Icon::Doc, 71, 85, 105)),
    ("pencil", sym(Icon::Pencil, 161, 98, 7)),
    ("gear", sym(Icon::Gear, 82, 82, 91)),
    ("wrench", sym(Icon::Wrench, 120, 53, 15)),
    ("eye", sym(Icon::Eye, 79, 70, 229)),
    ("pulse", sym(Icon::Pulse, 220, 38, 38)),
    ("gauge", sym(Icon::Gauge, 13, 148, 136)),
    ("play", sym(Icon::Play, 29, 78, 216)),
    ("info", sym(Icon::Info, 30, 64, 175)),
    ("warn", sym(Icon::Warn, 161, 73, 7)),
    ("contrast", sym(Icon::Contrast, 24, 24, 27)),
    ("keyboard", sym(Icon::Keyboard, 63, 63, 70)),
    ("trash", sym(Icon::Trash, 127, 29, 29)),
];

/// The symbol that stands for a kind of node. No two share an icon and its mark: the color
/// alone does not tell them apart, and the person may change it.
pub(crate) fn of_mode(mode: NodeMode) -> Symbol {
    use NodeMode as M;
    match mode {
        M::Normal => sym(Icon::Sparkle, 37, 99, 235),
        M::Agent => sym(Icon::Chip, 109, 40, 217),
        M::Image => sym(Icon::Picture, 219, 39, 119),
        M::Audio => sym(Icon::Pulse, 225, 29, 72),
        M::Transcribe => sym(Icon::Mic, 159, 18, 57),
        M::Python => sym(Icon::Braces, 30, 96, 145).mark("Py"),
        M::Extract => sym(Icon::Braces, 51, 65, 85),
        M::DataProfile => sym(Icon::Chart, 5, 122, 85),
        M::DataAnswer => sym(Icon::Chart, 15, 82, 186).mark("A"),
        M::Template => sym(Icon::Doc, 67, 56, 202),
        M::Merge => sym(Icon::Layers, 14, 116, 144),
        M::Regex => sym(Icon::Wrench, 120, 53, 15),
        M::Wait => sym(Icon::Clock, 180, 83, 9),
        M::Judge => sym(Icon::Gauge, 13, 120, 110),
        M::Branch => sym(Icon::Nodes, 161, 98, 7).mark("?"),
        M::Approve => sym(Icon::Check, 21, 128, 61),
        M::Map => sym(Icon::Redo, 3, 105, 161),
        M::FileRead => sym(Icon::Open, 202, 100, 4),
        M::FileWrite => sym(Icon::Save, 3, 105, 161),
        M::SystemWrite => sym(Icon::SaveAs, 71, 85, 105),
        M::Http => sym(Icon::Plug, 190, 24, 93),
        M::Notify => sym(Icon::Bell, 194, 65, 12),
        M::SubCanvas => sym(Icon::Nodes, 126, 34, 206),
        M::Summarize => sym(Icon::Collapse, 37, 99, 235),
        M::TranslateEn => sym(Icon::Globe, 29, 78, 216).mark("EN"),
        M::TranslateKo => sym(Icon::Globe, 185, 28, 28).mark("KO"),
        M::Polish => sym(Icon::Pencil, 124, 58, 237),
        M::Bullets => sym(Icon::ListCheck, 71, 85, 105),
        M::Table => sym(Icon::Grid, 15, 118, 110),
        M::Expand => sym(Icon::Expand, 5, 122, 85),
        M::Critique => sym(Icon::Warn, 185, 28, 28),
        M::Questions => sym(Icon::Question, 124, 58, 237),
        M::ExplainCode => sym(Icon::Braces, 124, 58, 237).mark("?"),
        M::WriteCode => sym(Icon::Braces, 21, 128, 61).mark("+"),
        M::Email => sym(Icon::Mail, 2, 115, 175),
        M::Sns => sym(Icon::Share, 192, 38, 211),
        M::Title => sym(Icon::TextFormat, 67, 56, 202),
        M::Keywords => sym(Icon::Bookmark, 161, 98, 7).mark("#"),
        M::Plan => sym(Icon::ListCheck, 21, 128, 61).mark("1"),
        M::ProsCons => sym(Icon::Contrast, 51, 65, 85),
        M::Eli5 => sym(Icon::Info, 194, 65, 12),
        M::WebSearch => sym(Icon::Globe, 8, 125, 155),
        M::WebAnswer => sym(Icon::Globe, 5, 122, 85).mark("A"),
        M::WebCrawl => sym(Icon::Globe, 146, 64, 14).mark("URL"),
        M::AiSearch => sym(Icon::Globe, 126, 34, 206).mark("AI"),
        M::WebVideo => sym(Icon::Play, 190, 18, 60),
        M::Knowledge => sym(Icon::Book, 146, 64, 14),
        M::KnowledgeAnswer => sym(Icon::Book, 5, 122, 85).mark("A"),
        M::MemoryRead => sym(Icon::Bookmark, 37, 99, 235),
        M::MemoryWrite => sym(Icon::Bookmark, 185, 28, 28).mark("+"),
        M::Unknown => sym(Icon::Question, 82, 82, 91),
    }
}

/// A node's symbol: the picked one, or its kind's. A color picked for the node recolors it
/// (blue is what every node starts with, so it is no pick).
pub(crate) fn of_node(node: &PromptNode) -> Symbol {
    let mut symbol = PICKS
        .iter()
        .find(|(name, _)| *name == node.symbol)
        .map_or_else(|| of_mode(node.mode), |(_, s)| *s);
    if node.accent != NodeAccent::Blue {
        let (r, g, b) = node.accent.rgb();
        symbol.color = [r, g, b];
    }
    symbol
}

/// The outline of a rounded square, clockwise from the top left corner.
fn outline(r: Rect, round: f32) -> Vec<Pos2> {
    const STEPS: usize = 8;
    let corners = [
        (pos2(r.left() + round, r.top() + round), 180.0_f32),
        (pos2(r.right() - round, r.top() + round), 270.0),
        (pos2(r.right() - round, r.bottom() - round), 0.0),
        (pos2(r.left() + round, r.bottom() - round), 90.0),
    ];
    corners
        .into_iter()
        .flat_map(|(c, from)| {
            (0..=STEPS).map(move |i| {
                let a = (from + 90.0 * i as f32 / STEPS as f32).to_radians();
                c + vec2(a.cos(), a.sin()) * round
            })
        })
        .collect()
}

/// The largest font size of a badge's letters.
const MARK_MAX: f32 = 160.0;

/// Paints a symbol as a square badge in the middle of `r`: its color, lighter at the top,
/// and the sign on it. `dim` below 1 fades it (a node that is off).
pub(crate) fn paint(p: &egui::Painter, r: Rect, symbol: Symbol, dim: f32) {
    let side = r.width().min(r.height());
    let r = Rect::from_center_size(r.center(), vec2(side, side));
    let [cr, cg, cb] = symbol.color;
    let base = Color32::from_rgb(cr, cg, cb);
    let top = base.lerp_to_gamma(Color32::WHITE, 0.22);
    let bottom = base.lerp_to_gamma(Color32::BLACK, 0.14);
    let edge = outline(r, side * 0.22);
    let mut mesh = egui::Mesh::default();
    // A fan from the middle: the color is linear in height, so it has no seams.
    let mut vertex = |at: Pos2| {
        let down = ((at.y - r.top()) / side.max(1.0)).clamp(0.0, 1.0);
        mesh.colored_vertex(at, top.lerp_to_gamma(bottom, down).gamma_multiply(dim));
    };
    vertex(r.center());
    edge.iter().for_each(|at| vertex(*at));
    let n = edge.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(Shape::mesh(mesh));
    // The mesh has hard edges; this line smooths them.
    p.add(Shape::closed_line(
        edge,
        egui::Stroke::new((side * 0.012).clamp(0.75, 2.0), bottom.gamma_multiply(dim)),
    ));
    let sign = side * 0.54;
    crate::gui::paint_icon(
        p,
        Rect::from_center_size(r.center(), vec2(sign, sign)),
        symbol.icon,
        Color32::WHITE.gamma_multiply(dim),
    );
    // A glyph is drawn into the font texture at its size: on a node many screens wide that
    // took seconds and the whole texture.
    let size = (side * 0.17).min(MARK_MAX);
    // Too small to read, it would only be a speck.
    if symbol.mark.is_empty() || size < 5.0 {
        return;
    }
    let galley = p.layout_no_wrap(
        symbol.mark.to_string(),
        egui::FontId::proportional(size),
        bottom.gamma_multiply(dim),
    );
    let pill = vec2((galley.size().x + size * 0.6).max(size * 1.35), size * 1.35);
    let pad = side * 0.08;
    let at = Rect::from_min_size(r.left_bottom() + vec2(pad, -pad - pill.y), pill);
    p.rect_filled(at, pill.y / 2.0, Color32::WHITE.gamma_multiply(dim));
    let ink = bottom.gamma_multiply(dim);
    p.galley(at.center() - galley.size() / 2.0, galley, ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The letters stop growing with the badge, which may be many screens wide.
    #[test]
    fn a_huge_badge_asks_for_no_huge_glyph() {
        let ctx = egui::Context::default();
        let symbol = of_mode(NodeMode::WebCrawl);
        assert!(!symbol.mark.is_empty());
        for side in [100.0, 2_000.0, 100_000.0] {
            let r = Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(side));
            let mut out = ctx.run_ui(Default::default(), |ui| paint(ui.painter(), r, symbol, 1.0));
            out.textures_delta.clear();
            let sizes: Vec<f32> = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.job.sections[0].format.font_id.size),
                    _ => None,
                })
                .collect();
            assert_eq!(sizes, [(side * 0.17).min(MARK_MAX)], "{side}");
        }
    }

    #[test]
    fn every_kind_of_node_has_a_symbol_of_its_own() {
        for (i, a) in NodeMode::ALL.iter().enumerate() {
            for b in &NodeMode::ALL[i + 1..] {
                let (x, y) = (of_mode(*a), of_mode(*b));
                assert_ne!((x.icon, x.mark), (y.icon, y.mark), "{a:?} and {b:?}");
            }
        }
    }

    /// The sign is white: it has to stand out (3:1, as for any graphic) on the lightest
    /// part of every badge it crosses.
    #[test]
    fn the_sign_reads_on_every_color() {
        let all = NodeMode::ALL.iter().map(|m| of_mode(*m));
        for s in all.chain(PICKS.iter().map(|(_, s)| *s)) {
            let [r, g, b] = s.color;
            let light = Color32::from_rgb(r, g, b).lerp_to_gamma(Color32::WHITE, 0.14);
            let ratio = crate::theme::contrast(Color32::WHITE, light);
            assert!(ratio >= 3.0, "{s:?}: {ratio}");
        }
    }

    #[test]
    fn a_picked_symbol_and_color_win() {
        let mut n = PromptNode::new(1, "n".into(), String::new(), true, [0.0, 0.0]);
        n.mode = NodeMode::Email;
        assert_eq!(of_node(&n), of_mode(NodeMode::Email));
        n.symbol = "gear".into();
        assert_eq!(of_node(&n).icon, Icon::Gear);
        n.accent = NodeAccent::Custom([1, 2, 3]);
        assert_eq!(of_node(&n).color, [1, 2, 3]);
        // From a newer version: the kind's own.
        n.symbol = "no-such".into();
        assert_eq!(of_node(&n).icon, Icon::Mail);
        for (i, (name, _)) in PICKS.iter().enumerate() {
            assert!(PICKS[i + 1..].iter().all(|(other, _)| other != name));
        }
    }
}
