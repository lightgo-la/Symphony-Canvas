//! Shared GUI pieces: painted icons, cards, tiles and rows. The menu's pages and the
//! feature windows draw with these so they read as one app.
use eframe::egui::{
    self, Color32, CornerRadius, Margin, Pos2, Rect, RichText, Sense, Stroke, pos2, vec2,
};

use crate::theme::*;

/// The icons the menu draws. Painted as shapes, not font glyphs: a glyph missing from the
/// installed fonts shows as a box, and tests (which have no fonts) cannot see that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Icon {
    Folder,
    Open,
    Play,
    AddBox,
    Eye,
    Nodes,
    Pencil,
    Gear,
    Save,
    SaveAs,
    NewPage,
    Share,
    Undo,
    Redo,
    Trash,
    Sparkle,
    Mic,
    Info,
    Grid,
    Collapse,
    Expand,
    Chip,
    Gauge,
    Check,
    Globe,
    Book,
    Bell,
    Plug,
    Contrast,
    Close,
    Warn,
    Clock,
    Layers,
    Bookmark,
    ListCheck,
    Braces,
    Keyboard,
    Wrench,
    Question,
    TextFormat,
    Doc,
    Pulse,
    Chart,
    Copy,
    Mail,
    Picture,
    Chat,
    Send,
    Stop,
    Popout,
    Pin,
    PinOff,
}

/// Points of an arc around `c` (radius `r`, angles in radians, y down).
fn arc(c: Pos2, r: f32, a0: f32, a1: f32, n: usize) -> Vec<Pos2> {
    (0..=n)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / n as f32;
            pos2(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect()
}

/// Draws `icon` inside `rect` in `color`.
pub(crate) fn paint_icon(p: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    p.extend(icon_shapes(rect, icon, color));
}

/// The shapes of `icon` drawn inside `rect`.
fn icon_shapes(rect: Rect, icon: Icon, color: Color32) -> Vec<egui::Shape> {
    let c = rect.center();
    let s = rect.width().min(rect.height()) / 2.0;
    let st = Stroke::new((s * 0.15).max(1.3), color);
    let at = |x: f32, y: f32| pos2(c.x + x * s, c.y + y * s);
    let line = |pts: Vec<Pos2>| egui::Shape::line(pts, st);
    let closed = |pts: Vec<Pos2>| egui::Shape::closed_line(pts, st);
    let filled = |pts: Vec<Pos2>| egui::Shape::convex_polygon(pts, color, Stroke::NONE);
    let floppy = |s2: f32, dx: f32, dy: f32| {
        let at = |x: f32, y: f32| pos2(c.x + (x * s2 + dx) * s, c.y + (y * s2 + dy) * s);
        vec![
            closed(vec![
                at(-0.8, -0.8),
                at(0.5, -0.8),
                at(0.8, -0.5),
                at(0.8, 0.8),
                at(-0.8, 0.8),
            ]),
            closed(vec![
                at(-0.45, -0.8),
                at(0.35, -0.8),
                at(0.35, -0.35),
                at(-0.45, -0.35),
            ]),
            closed(vec![
                at(-0.5, 0.15),
                at(0.5, 0.15),
                at(0.5, 0.8),
                at(-0.5, 0.8),
            ]),
        ]
    };
    let shapes: Vec<egui::Shape> = match icon {
        Icon::Folder => vec![closed(vec![
            at(-0.85, -0.6),
            at(-0.25, -0.6),
            at(-0.1, -0.4),
            at(0.85, -0.4),
            at(0.85, 0.7),
            at(-0.85, 0.7),
        ])],
        Icon::Open => vec![
            line(vec![
                at(0.65, -0.15),
                at(0.65, -0.4),
                at(-0.1, -0.4),
                at(-0.25, -0.6),
                at(-0.85, -0.6),
                at(-0.85, 0.7),
            ]),
            closed(vec![
                at(-0.85, 0.7),
                at(-0.55, -0.1),
                at(0.95, -0.1),
                at(0.65, 0.7),
            ]),
        ],
        Icon::Play => vec![filled(vec![at(-0.5, -0.78), at(0.8, 0.0), at(-0.5, 0.78)])],
        Icon::AddBox => vec![
            egui::Shape::rect_stroke(
                Rect::from_min_max(at(-0.8, -0.8), at(0.8, 0.8)),
                CornerRadius::same((s * 0.35) as u8),
                st,
                egui::StrokeKind::Middle,
            ),
            line(vec![at(0.0, -0.42), at(0.0, 0.42)]),
            line(vec![at(-0.42, 0.0), at(0.42, 0.0)]),
        ],
        Icon::Eye => {
            let n = 14;
            let mut pts: Vec<Pos2> = (0..=n)
                .map(|i| {
                    let f = i as f32 / n as f32;
                    at(-0.92 + 1.84 * f, -0.58 * (f * std::f32::consts::PI).sin())
                })
                .collect();
            pts.extend((1..n).rev().map(|i| {
                let f = i as f32 / n as f32;
                at(-0.92 + 1.84 * f, 0.58 * (f * std::f32::consts::PI).sin())
            }));
            vec![closed(pts), egui::Shape::circle_filled(c, s * 0.27, color)]
        }
        Icon::Nodes => vec![
            line(vec![at(-0.55, -0.5), at(0.55, -0.5)]),
            line(vec![at(-0.55, -0.5), at(0.0, 0.55)]),
            line(vec![at(0.55, -0.5), at(0.0, 0.55)]),
            egui::Shape::circle_filled(at(-0.55, -0.5), s * 0.28, color),
            egui::Shape::circle_filled(at(0.55, -0.5), s * 0.28, color),
            egui::Shape::circle_filled(at(0.0, 0.55), s * 0.28, color),
        ],
        Icon::Pencil => vec![
            closed(vec![
                at(-0.82, 0.82),
                at(-0.66, 0.34),
                at(0.44, -0.76),
                at(0.76, -0.44),
                at(-0.34, 0.66),
            ]),
            line(vec![at(0.2, -0.52), at(0.52, -0.2)]),
        ],
        Icon::Gear => {
            let mut v: Vec<egui::Shape> = (0..8)
                .map(|k| {
                    let a = k as f32 * std::f32::consts::FRAC_PI_4;
                    egui::Shape::line_segment(
                        [
                            pos2(c.x + 0.5 * s * a.cos(), c.y + 0.5 * s * a.sin()),
                            pos2(c.x + 0.9 * s * a.cos(), c.y + 0.9 * s * a.sin()),
                        ],
                        Stroke::new(s * 0.28, color),
                    )
                })
                .collect();
            v.push(egui::Shape::circle_stroke(
                c,
                s * 0.52,
                Stroke::new(s * 0.22, color),
            ));
            v
        }
        Icon::Save => floppy(1.0, 0.0, 0.0),
        Icon::SaveAs => {
            let mut v = floppy(0.72, -0.22, -0.22);
            v.push(egui::Shape::line_segment(
                [at(0.15, 0.95), at(0.95, 0.15)],
                Stroke::new(s * 0.26, color),
            ));
            v
        }
        Icon::NewPage => vec![
            closed(vec![
                at(-0.62, -0.88),
                at(0.25, -0.88),
                at(0.65, -0.48),
                at(0.65, 0.88),
                at(-0.62, 0.88),
            ]),
            line(vec![at(0.0, -0.2), at(0.0, 0.5)]),
            line(vec![at(-0.35, 0.15), at(0.35, 0.15)]),
        ],
        Icon::Share => vec![
            line(vec![
                at(-0.8, 0.1),
                at(-0.8, 0.8),
                at(0.8, 0.8),
                at(0.8, 0.1),
            ]),
            line(vec![at(0.0, 0.42), at(0.0, -0.85)]),
            line(vec![at(-0.4, -0.45), at(0.0, -0.85), at(0.4, -0.45)]),
        ],
        Icon::Undo | Icon::Redo => {
            let flip = if icon == Icon::Redo { -1.0 } else { 1.0 };
            let pi = std::f32::consts::PI;
            let pts: Vec<Pos2> = arc(at(0.05 * flip, 0.1), 0.6 * s, pi, 2.25 * pi, 14)
                .into_iter()
                .map(|p| pos2(c.x + (p.x - c.x) * flip, p.y))
                .collect();
            let tip = pos2(pts[0].x, pts[0].y + 0.12 * s);
            vec![
                line(pts),
                line(vec![
                    pos2(tip.x - 0.32 * s, tip.y - 0.32 * s),
                    tip,
                    pos2(tip.x + 0.32 * s, tip.y - 0.32 * s),
                ]),
            ]
        }
        Icon::Trash => vec![
            line(vec![at(-0.8, -0.55), at(0.8, -0.55)]),
            line(vec![
                at(-0.25, -0.55),
                at(-0.2, -0.82),
                at(0.2, -0.82),
                at(0.25, -0.55),
            ]),
            closed(vec![
                at(-0.6, -0.55),
                at(0.6, -0.55),
                at(0.45, 0.85),
                at(-0.45, 0.85),
            ]),
            line(vec![at(-0.18, -0.25), at(-0.15, 0.55)]),
            line(vec![at(0.18, -0.25), at(0.15, 0.55)]),
        ],
        Icon::Sparkle => vec![
            filled(vec![
                at(-0.2, -0.9),
                at(0.02, -0.12),
                at(-0.2, 0.66),
                at(-0.42, -0.12),
            ]),
            filled(vec![
                at(-0.95, -0.12),
                at(-0.2, -0.32),
                at(0.55, -0.12),
                at(-0.2, 0.08),
            ]),
            filled(vec![
                at(0.6, 0.25),
                at(0.7, 0.55),
                at(0.6, 0.85),
                at(0.5, 0.55),
            ]),
            filled(vec![
                at(0.3, 0.55),
                at(0.6, 0.45),
                at(0.9, 0.55),
                at(0.6, 0.65),
            ]),
        ],
        Icon::Mic => vec![
            egui::Shape::rect_stroke(
                Rect::from_min_max(at(-0.32, -0.88), at(0.32, 0.22)),
                CornerRadius::same((s * 0.32) as u8),
                st,
                egui::StrokeKind::Middle,
            ),
            line(arc(at(0.0, -0.05), 0.58 * s, 0.0, std::f32::consts::PI, 12)),
            line(vec![at(0.0, 0.53), at(0.0, 0.85)]),
            line(vec![at(-0.35, 0.85), at(0.35, 0.85)]),
        ],
        Icon::Info => vec![
            egui::Shape::circle_stroke(c, s * 0.85, st),
            egui::Shape::circle_filled(at(0.0, -0.42), s * 0.11, color),
            line(vec![at(0.0, -0.12), at(0.0, 0.5)]),
        ],
        Icon::Grid => [(-0.8, -0.8), (0.12, -0.8), (-0.8, 0.12), (0.12, 0.12)]
            .into_iter()
            .map(|(x, y)| {
                egui::Shape::rect_stroke(
                    Rect::from_min_size(at(x, y), vec2(0.68 * s, 0.68 * s)),
                    CornerRadius::same(2),
                    st,
                    egui::StrokeKind::Middle,
                )
            })
            .collect(),
        Icon::Collapse | Icon::Expand => {
            let h = if icon == Icon::Collapse { 0.32 } else { 0.62 };
            [-0.85, 0.15]
                .into_iter()
                .map(|y| {
                    let y = if icon == Icon::Collapse {
                        y + 0.15
                    } else {
                        y - 0.05
                    };
                    egui::Shape::rect_stroke(
                        Rect::from_min_size(at(-0.8, y), vec2(1.6 * s, h * s)),
                        CornerRadius::same(2),
                        st,
                        egui::StrokeKind::Middle,
                    )
                })
                .collect()
        }
        Icon::Chip => {
            let mut v = vec![egui::Shape::rect_stroke(
                Rect::from_min_max(at(-0.55, -0.55), at(0.55, 0.55)),
                CornerRadius::same(2),
                st,
                egui::StrokeKind::Middle,
            )];
            for k in [-0.3_f32, 0.0, 0.3] {
                v.push(line(vec![at(k, -0.55), at(k, -0.88)]));
                v.push(line(vec![at(k, 0.55), at(k, 0.88)]));
                v.push(line(vec![at(-0.55, k), at(-0.88, k)]));
                v.push(line(vec![at(0.55, k), at(0.88, k)]));
            }
            v
        }
        Icon::Gauge => {
            let pi = std::f32::consts::PI;
            vec![
                line(arc(at(0.0, 0.3), 0.8 * s, pi, 2.0 * pi, 16)),
                line(vec![at(0.0, 0.3), at(0.45, -0.25)]),
                egui::Shape::circle_filled(at(0.0, 0.3), s * 0.14, color),
            ]
        }
        Icon::Check => vec![
            egui::Shape::circle_stroke(c, s * 0.85, st),
            line(vec![at(-0.4, 0.02), at(-0.1, 0.32), at(0.45, -0.3)]),
        ],
        Icon::Globe => {
            let pi = std::f32::consts::PI;
            let meridian: Vec<Pos2> = (0..24)
                .map(|i| {
                    let a = i as f32 / 24.0 * 2.0 * pi;
                    at(0.38 * a.cos(), 0.85 * a.sin())
                })
                .collect();
            vec![
                egui::Shape::circle_stroke(c, s * 0.85, st),
                closed(meridian),
                line(vec![at(-0.85, 0.0), at(0.85, 0.0)]),
            ]
        }
        Icon::Book => vec![
            closed(vec![
                at(0.0, -0.6),
                at(-0.88, -0.78),
                at(-0.88, 0.62),
                at(0.0, 0.8),
            ]),
            closed(vec![
                at(0.0, -0.6),
                at(0.88, -0.78),
                at(0.88, 0.62),
                at(0.0, 0.8),
            ]),
        ],
        Icon::Bell => {
            let pi = std::f32::consts::PI;
            let mut pts = vec![at(-0.75, 0.52), at(-0.52, 0.25)];
            pts.extend(arc(at(0.0, -0.22), 0.52 * s, pi, 2.0 * pi, 12));
            pts.extend([at(0.52, 0.25), at(0.75, 0.52)]);
            vec![
                closed(pts),
                egui::Shape::circle_filled(at(0.0, 0.74), s * 0.15, color),
            ]
        }
        Icon::Plug => vec![
            line(vec![at(-0.3, -0.92), at(-0.3, -0.45)]),
            line(vec![at(0.3, -0.92), at(0.3, -0.45)]),
            closed(vec![
                at(-0.62, -0.45),
                at(0.62, -0.45),
                at(0.62, 0.05),
                at(0.2, 0.45),
                at(-0.2, 0.45),
                at(-0.62, 0.05),
            ]),
            line(vec![at(0.0, 0.45), at(0.0, 0.92)]),
        ],
        Icon::Contrast => {
            let pi = std::f32::consts::PI;
            vec![
                egui::Shape::circle_stroke(c, s * 0.85, st),
                filled(arc(c, 0.85 * s, -0.5 * pi, 0.5 * pi, 16)),
            ]
        }
        Icon::Close => vec![
            line(vec![at(-0.62, -0.62), at(0.62, 0.62)]),
            line(vec![at(0.62, -0.62), at(-0.62, 0.62)]),
        ],
        Icon::Warn => vec![
            closed(vec![at(0.0, -0.88), at(0.9, 0.78), at(-0.9, 0.78)]),
            line(vec![at(0.0, -0.32), at(0.0, 0.25)]),
            egui::Shape::circle_filled(at(0.0, 0.52), s * 0.1, color),
        ],
        Icon::Clock => vec![
            egui::Shape::circle_stroke(c, s * 0.85, st),
            line(vec![at(0.0, -0.5), at(0.0, 0.0), at(0.38, 0.25)]),
        ],
        Icon::Layers => vec![
            closed(vec![
                at(0.0, -0.85),
                at(0.88, -0.38),
                at(0.0, 0.08),
                at(-0.88, -0.38),
            ]),
            line(vec![at(-0.88, 0.05), at(0.0, 0.5), at(0.88, 0.05)]),
            line(vec![at(-0.88, 0.42), at(0.0, 0.88), at(0.88, 0.42)]),
        ],
        Icon::Bookmark => vec![closed(vec![
            at(-0.55, -0.88),
            at(0.55, -0.88),
            at(0.55, 0.88),
            at(0.0, 0.42),
            at(-0.55, 0.88),
        ])],
        Icon::ListCheck => vec![
            line(vec![at(-0.88, -0.55), at(-0.68, -0.35), at(-0.35, -0.75)]),
            line(vec![at(-0.88, 0.35), at(-0.68, 0.55), at(-0.35, 0.15)]),
            line(vec![at(-0.1, -0.52), at(0.88, -0.52)]),
            line(vec![at(-0.1, 0.38), at(0.88, 0.38)]),
        ],
        Icon::Braces => vec![
            line(vec![
                at(-0.3, -0.85),
                at(-0.55, -0.75),
                at(-0.55, -0.15),
                at(-0.85, 0.0),
                at(-0.55, 0.15),
                at(-0.55, 0.75),
                at(-0.3, 0.85),
            ]),
            line(vec![
                at(0.3, -0.85),
                at(0.55, -0.75),
                at(0.55, -0.15),
                at(0.85, 0.0),
                at(0.55, 0.15),
                at(0.55, 0.75),
                at(0.3, 0.85),
            ]),
        ],
        Icon::Keyboard => {
            let mut v = vec![egui::Shape::rect_stroke(
                Rect::from_min_max(at(-0.92, -0.55), at(0.92, 0.6)),
                CornerRadius::same(2),
                st,
                egui::StrokeKind::Middle,
            )];
            for x in [-0.55_f32, -0.18, 0.18, 0.55] {
                v.push(egui::Shape::circle_filled(at(x, -0.18), s * 0.08, color));
            }
            v.push(line(vec![at(-0.45, 0.25), at(0.45, 0.25)]));
            v
        }
        Icon::Wrench => vec![
            line(vec![at(-0.75, 0.75), at(0.1, -0.1)]),
            line(arc(at(0.38, -0.38), 0.42 * s, 2.4, 6.6, 12)),
        ],
        Icon::Question => {
            let pi = std::f32::consts::PI;
            let mut hook = arc(at(0.0, -0.28), 0.32 * s, pi, 2.4 * pi, 10);
            hook.push(at(0.0, 0.2));
            vec![
                egui::Shape::circle_stroke(c, s * 0.85, st),
                line(hook),
                egui::Shape::circle_filled(at(0.0, 0.5), s * 0.1, color),
            ]
        }
        Icon::TextFormat => vec![
            line(vec![at(-0.7, 0.4), at(0.0, -0.85), at(0.7, 0.4)]),
            line(vec![at(-0.38, -0.12), at(0.38, -0.12)]),
            line(vec![at(-0.85, 0.82), at(0.85, 0.82)]),
        ],
        Icon::Doc => vec![
            closed(vec![
                at(-0.62, -0.88),
                at(0.25, -0.88),
                at(0.65, -0.48),
                at(0.65, 0.88),
                at(-0.62, 0.88),
            ]),
            line(vec![at(-0.32, -0.15), at(0.35, -0.15)]),
            line(vec![at(-0.32, 0.18), at(0.35, 0.18)]),
            line(vec![at(-0.32, 0.5), at(0.15, 0.5)]),
        ],
        Icon::Pulse => vec![line(vec![
            at(-0.92, 0.1),
            at(-0.45, 0.1),
            at(-0.25, -0.6),
            at(0.05, 0.7),
            at(0.28, -0.2),
            at(0.45, 0.1),
            at(0.92, 0.1),
        ])],
        Icon::Copy => vec![
            egui::Shape::rect_stroke(
                Rect::from_min_max(at(-0.3, -0.3), at(0.85, 0.85)),
                CornerRadius::same(2),
                st,
                egui::StrokeKind::Middle,
            ),
            line(vec![
                at(0.3, -0.55),
                at(0.3, -0.85),
                at(-0.85, -0.85),
                at(-0.85, 0.3),
                at(-0.55, 0.3),
            ]),
        ],
        // A speech bubble with its tail, and a spark in it.
        Icon::Chat => vec![
            closed(vec![
                at(-0.62, -0.82),
                at(0.62, -0.82),
                at(0.88, -0.56),
                at(0.88, 0.2),
                at(0.62, 0.46),
                at(-0.05, 0.46),
                at(-0.5, 0.88),
                at(-0.5, 0.46),
                at(-0.62, 0.46),
                at(-0.88, 0.2),
                at(-0.88, -0.56),
            ]),
            filled(vec![at(0.0, -0.62), at(0.13, -0.18), at(-0.13, -0.18)]),
            filled(vec![at(0.0, 0.26), at(-0.13, -0.18), at(0.13, -0.18)]),
            filled(vec![at(-0.44, -0.18), at(0.0, -0.31), at(0.0, -0.05)]),
            filled(vec![at(0.44, -0.18), at(0.0, -0.05), at(0.0, -0.31)]),
        ],
        Icon::Send => vec![
            line(vec![at(0.0, 0.8), at(0.0, -0.72)]),
            line(vec![at(-0.58, -0.16), at(0.0, -0.78), at(0.58, -0.16)]),
        ],
        Icon::Stop => vec![filled(vec![
            at(-0.55, -0.55),
            at(0.55, -0.55),
            at(0.55, 0.55),
            at(-0.55, 0.55),
        ])],
        // A window with an arrow out of its corner.
        Icon::Popout => vec![
            line(vec![
                at(0.0, -0.62),
                at(-0.82, -0.62),
                at(-0.82, 0.82),
                at(0.62, 0.82),
                at(0.62, 0.0),
            ]),
            line(vec![at(-0.12, 0.12), at(0.85, -0.85)]),
            line(vec![at(0.3, -0.85), at(0.85, -0.85), at(0.85, -0.3)]),
        ],
        // A drawing pin, stuck in and lying loose.
        Icon::Pin => vec![
            filled(vec![
                at(-0.42, -0.82),
                at(0.42, -0.82),
                at(0.3, 0.0),
                at(-0.3, 0.0),
            ]),
            line(vec![at(-0.62, 0.12), at(0.62, 0.12)]),
            line(vec![at(0.0, 0.12), at(0.0, 0.88)]),
        ],
        Icon::PinOff => vec![
            closed(vec![
                at(-0.42, -0.82),
                at(0.42, -0.82),
                at(0.3, 0.0),
                at(-0.3, 0.0),
            ]),
            line(vec![at(-0.62, 0.12), at(0.62, 0.12)]),
            line(vec![at(0.0, 0.12), at(0.0, 0.88)]),
        ],
        Icon::Mail => vec![
            egui::Shape::rect_stroke(
                Rect::from_min_max(at(-0.9, -0.62), at(0.9, 0.62)),
                CornerRadius::same(2),
                st,
                egui::StrokeKind::Middle,
            ),
            line(vec![at(-0.9, -0.62), at(0.0, 0.1), at(0.9, -0.62)]),
        ],
        Icon::Picture => vec![
            egui::Shape::rect_stroke(
                Rect::from_min_max(at(-0.9, -0.72), at(0.9, 0.72)),
                CornerRadius::same(2),
                st,
                egui::StrokeKind::Middle,
            ),
            egui::Shape::circle_filled(at(-0.42, -0.28), s * 0.16, color),
            line(vec![
                at(-0.9, 0.5),
                at(-0.3, 0.1),
                at(0.0, 0.35),
                at(0.4, -0.15),
                at(0.9, 0.4),
            ]),
        ],
        Icon::Chart => vec![
            line(vec![at(-0.85, -0.85), at(-0.85, 0.85), at(0.88, 0.85)]),
            filled(vec![
                at(-0.55, 0.85),
                at(-0.55, 0.1),
                at(-0.25, 0.1),
                at(-0.25, 0.85),
            ]),
            filled(vec![
                at(0.0, 0.85),
                at(0.0, -0.5),
                at(0.3, -0.5),
                at(0.3, 0.85),
            ]),
            filled(vec![
                at(0.52, 0.85),
                at(0.52, -0.1),
                at(0.8, -0.1),
                at(0.8, 0.85),
            ]),
        ],
    };
    shapes
}

/// `text` fitted to `max_w` at `size` or smaller (down to `TEXT_FIT_MIN`), then cut with
/// "…": a rail's short label ("Αποτελέσματα", "Programmazione") must not run past it.
pub(crate) fn fit_text(
    painter: &egui::Painter,
    text: &str,
    max_w: f32,
    size: f32,
) -> (String, f32) {
    let font = egui::FontId::proportional;
    let mut s = size;
    while s > TEXT_FIT_MIN && text_width(painter, text, &font(s)) > max_w {
        s -= 0.5;
    }
    (cut_text(painter, text, max_w, &font(s)), s)
}

pub(crate) fn text_width(painter: &egui::Painter, text: &str, font: &egui::FontId) -> f32 {
    painter
        .layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE)
        .size()
        .x
}

/// `text`, cut with "…" where it is wider than `max_w`.
pub(crate) fn cut_text(
    painter: &egui::Painter,
    text: &str,
    max_w: f32,
    font: &egui::FontId,
) -> String {
    if text_width(painter, text, font) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    (1..chars.len())
        .rev()
        .map(|keep| chars[..keep].iter().collect::<String>() + "…")
        .find(|cut| text_width(painter, cut, font) <= max_w)
        .unwrap_or_else(|| "…".to_string())
}

/// Words a number field shows in place of its 0 ("as in the settings"), no wider than what
/// is left of the row: the field takes its text's whole width.
pub(crate) fn field_words(ui: &egui::Ui, text: &str) -> String {
    let font = ui.style().drag_value_text_style.resolve(ui.style());
    let room = ui.available_width() - 2.0 * ui.spacing().button_padding.x - 2.0;
    cut_text(ui.painter(), text, room, &font)
}

/// The smallest a fitted label gets before it is cut.
const TEXT_FIT_MIN: f32 = 9.0;

/// The keyboard focus of a painted widget: a ring in the text colour just outside it. egui
/// draws focus only on its own widgets, so Tab moved onto a tile, row or rail button nobody
/// could see, and Space or Enter then pressed it.
pub(crate) fn focus_ring(ui: &egui::Ui, resp: &egui::Response, rect: Rect, radius: u8) {
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(radius.saturating_add(1)),
            Stroke::new(2.0, ui.visuals().text_color()),
            egui::StrokeKind::Outside,
        );
    }
}

/// A button of an icon rail: a picture over a short name, with a dot in its corner when
/// something waits on its page. Both rails draw theirs with it.
pub(crate) struct RailButton<'a> {
    pub(crate) icon: Icon,
    /// Its name for screen readers, and what is written on it.
    pub(crate) label: &'a str,
    pub(crate) text: &'a str,
    pub(crate) open: bool,
    /// Its page has nothing to show now.
    pub(crate) dim: bool,
    pub(crate) badge: Option<Color32>,
}

impl RailButton<'_> {
    /// `rail` is the rail's own fill.
    pub(crate) fn show(self, ui: &mut egui::Ui, pal: &Palette, rail: Color32) -> egui::Response {
        let Self { open, dim, .. } = self;
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, open, self.label));
        if !ui.is_rect_visible(rect) {
            return resp;
        }
        let painter = ui.painter();
        let on_gradient = crate::gradient::here(ui.ctx()).is_some();
        let ink = if on_gradient {
            crate::gradient::rail_plate(painter, rect, open, &resp);
            Color32::WHITE.gamma_multiply(if dim && !open { 0.6 } else { 1.0 })
        } else {
            let fill = if open {
                pal.accent
            } else if resp.is_pointer_button_down_on() {
                mix(rail, pal.accent, 0.35)
            } else if resp.hovered() {
                mix(rail, pal.accent, 0.18)
            } else {
                rail
            };
            painter.rect_filled(rect, CornerRadius::same(10), fill);
            if open {
                on_fill(pal.accent)
            } else {
                let ink = legible_on(ui.visuals().text_color(), fill);
                if dim { ink.gamma_multiply(0.5) } else { ink }
            }
        };
        let center = pos2(rect.center().x, rect.top() + 17.0);
        let icon = Rect::from_center_size(center, vec2(20.0, 20.0));
        paint_icon(painter, icon, self.icon, ink);
        // Fitted to the rail: long words (Greek, German, Finnish) ran past it.
        let (text, size) = fit_text(painter, self.text, rect.width() - 4.0, TEXT_SMALL - 1.0);
        painter.text(
            pos2(rect.center().x, rect.bottom() - 9.0),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::proportional(size),
            ink,
        );
        if let Some(dot) = self.badge {
            let at = pos2(icon.right() + 3.0, icon.top() + 1.0);
            if open {
                painter.circle_filled(at, 5.0, on_fill(pal.accent));
            } else if on_gradient {
                // On a white dot of its own: a failure's red was under 3:1 on eleven of the
                // designs (12-24, D4).
                painter.circle_filled(at, 6.5, Color32::WHITE);
                if dot != pal.accent {
                    painter.circle_filled(at, 4.5, readable_over(dot, &[Color32::WHITE], 3.5));
                }
            } else {
                painter.circle_filled(at, 5.0, dot);
            }
        }
        focus_ring(ui, &resp, rect, 10);
        resp
    }
}

/// How a tile reads: plain, a warning (loses work), or the page's primary action.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    Plain,
    Warn,
    /// What it opens is open now.
    Open,
}

const TILE_TEXT: f32 = 13.5;
const TILE_PAD: f32 = 8.0;
const TILE_ICON: f32 = 22.0;
const TILE_GAP: f32 = 6.0;
/// The narrowest a tile is laid out: below it the tiles of a row stack.
const TILE_MIN_W: f32 = 72.0;

/// The label of a tile, centered and wrapped to its width.
fn tile_galley(ui: &egui::Ui, w: f32, label: &str, color: Color32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(
        label.to_string(),
        egui::FontId::proportional(TILE_TEXT),
        color,
        (w - TILE_PAD * 2.0).max(10.0),
    );
    job.halign = egui::Align::Center;
    ui.painter().layout_job(job)
}

fn tile_height(ui: &egui::Ui, w: f32, label: &str) -> f32 {
    TILE_PAD * 2.0 + TILE_ICON + 6.0 + tile_galley(ui, w, label, Color32::WHITE).size().y
}

/// One square action tile: an icon over its name. `h` is the row's height, so tiles in a
/// row line up whatever their labels wrap to.
pub(crate) fn tile(
    ui: &mut egui::Ui,
    pal: &Palette,
    (w, h): (f32, f32),
    icon: Icon,
    label: &str,
    tone: Tone,
    enabled: bool,
) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        let fill = if !enabled {
            pal.soft
        } else if resp.is_pointer_button_down_on() {
            mix(pal.soft, pal.accent, 0.32)
        } else if resp.hovered() {
            mix(pal.soft, pal.accent, 0.16)
        } else if tone == Tone::Open {
            mix(pal.soft, pal.accent, 0.22)
        } else {
            pal.soft
        };
        let edge = if (resp.hovered() && enabled) || tone == Tone::Open {
            pal.accent
        } else {
            mix(pal.faint, pal.accent, 0.2)
        };
        let ink = match tone {
            Tone::Warn => warn_ink(ui),
            Tone::Plain | Tone::Open => ui.visuals().text_color(),
        };
        let ink = legible_on(ink, fill);
        let ink = if enabled {
            ink
        } else {
            ink.gamma_multiply(0.45)
        };
        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(10),
            fill,
            Stroke::new(1.0, edge),
            egui::StrokeKind::Inside,
        );
        let icon_rect = Rect::from_center_size(
            pos2(rect.center().x, rect.top() + TILE_PAD + TILE_ICON / 2.0),
            vec2(TILE_ICON, TILE_ICON),
        );
        let icon_ink = if tone != Tone::Warn && enabled {
            if crate::gradient::here(ui.ctx()).is_some_and(|g| g.palette.dark) {
                Color32::WHITE
            } else {
                legible_on(pal.accent, fill)
            }
        } else {
            ink
        };
        paint_icon(painter, icon_rect, icon, icon_ink);
        let galley = tile_galley(ui, w, label, ink);
        let top = icon_rect.bottom() + 6.0;
        let x = rect.center().x - galley.rect.center().x;
        painter.galley(pos2(x, top), galley, ink);
        focus_ring(ui, &resp, rect, 10);
    }
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Lays out `n` tiles in rows as wide as the space allows; `add(ui, i, size)` adds tile `i`.
pub(crate) fn tile_rows(
    ui: &mut egui::Ui,
    labels: &[&str],
    mut add: impl FnMut(&mut egui::Ui, usize, (f32, f32)),
) {
    let avail = ui.available_width();
    let cols = (((avail + TILE_GAP) / (TILE_MIN_W + TILE_GAP)).floor() as usize)
        .clamp(1, labels.len().max(1));
    let w = ((avail - TILE_GAP * (cols as f32 - 1.0)) / cols as f32).floor();
    for (row, chunk) in labels.chunks(cols).enumerate() {
        let h = chunk
            .iter()
            .map(|l| tile_height(ui, w, l))
            .fold(0.0_f32, f32::max);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = TILE_GAP;
            for (k, _) in chunk.iter().enumerate() {
                add(ui, row * cols + k, (w, h));
            }
        });
        ui.add_space(TILE_GAP - ui.spacing().item_spacing.y);
    }
}

/// A full-width action row: an icon plate, a name and a line saying what it does.
pub(crate) fn action_row(
    ui: &mut egui::Ui,
    pal: &Palette,
    icon: Icon,
    title: &str,
    detail: &str,
    selected: bool,
) -> egui::Response {
    let w = ui.available_width();
    let plate = 34.0;
    let text_w = (w - TILE_PAD * 2.0 - plate - 10.0).max(20.0);
    let ink = ui.visuals().text_color();
    let title_g = egui::WidgetText::from(bold(RichText::new(title).size(TEXT_BODY - 0.5)))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Wrap),
            text_w,
            egui::TextStyle::Body,
        );
    let detail_g = egui::WidgetText::from(RichText::new(detail).size(TEXT_SMALL)).into_galley(
        ui,
        Some(egui::TextWrapMode::Wrap),
        text_w,
        egui::TextStyle::Body,
    );
    let text_h = title_g.size().y + 2.0 + detail_g.size().y;
    let h = text_h.max(plate) + TILE_PAD * 2.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    if ui.is_rect_visible(rect) {
        let fill = if resp.is_pointer_button_down_on() {
            mix(pal.window, pal.accent, 0.22)
        } else if selected {
            mix(pal.window, pal.accent, 0.14)
        } else if resp.hovered() {
            mix(pal.window, pal.accent, 0.08)
        } else {
            pal.window
        };
        let edge = if selected || resp.hovered() {
            pal.accent
        } else {
            mix(pal.faint, pal.accent, 0.2)
        };
        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(10),
            fill,
            Stroke::new(1.0, edge),
            egui::StrokeKind::Inside,
        );
        let plate_rect = Rect::from_min_size(
            pos2(rect.left() + TILE_PAD, rect.center().y - plate / 2.0),
            vec2(plate, plate),
        );
        crate::gradient::fill_rect(painter, plate_rect, 8, pal.accent);
        paint_icon(painter, plate_rect.shrink(8.0), icon, on_fill(pal.accent));
        let x = plate_rect.right() + 10.0;
        let top = rect.center().y - text_h / 2.0;
        let detail_y = top + title_g.size().y + 2.0;
        painter.galley(pos2(x, top), title_g, legible_on(ink, fill));
        painter.galley(pos2(x, detail_y), detail_g, legible_on(subtle_ink(), fill));
        focus_ring(ui, &resp, rect, 10);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A radio choice as a full-width row.
pub(crate) fn choice_row(
    ui: &mut egui::Ui,
    pal: &Palette,
    selected: bool,
    label: &str,
) -> egui::Response {
    let w = ui.available_width();
    let g = egui::WidgetText::from(RichText::new(label).size(TEXT_BODY - 1.0)).into_galley(
        ui,
        Some(egui::TextWrapMode::Wrap),
        (w - 40.0).max(20.0),
        egui::TextStyle::Body,
    );
    let h = g.size().y.max(18.0) + 12.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, label));
    if ui.is_rect_visible(rect) {
        let fill = if selected {
            mix(pal.window, pal.accent, 0.14)
        } else if resp.hovered() {
            mix(pal.window, pal.accent, 0.07)
        } else {
            pal.window
        };
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(8), fill);
        let dot = pos2(rect.left() + 16.0, rect.center().y);
        let ring = legible_on(pal.accent, fill);
        painter.circle_stroke(dot, 7.0, Stroke::new(1.5, ring));
        if selected {
            painter.circle_filled(dot, 4.0, ring);
        }
        let ink = legible_on(ui.visuals().text_color(), fill);
        painter.galley(
            pos2(rect.left() + 32.0, rect.center().y - g.size().y / 2.0),
            g,
            ink,
        );
        focus_ring(ui, &resp, rect, 8);
    }
    resp
}

/// The height of one row of a menu page.
pub(crate) const MENU_ROW_H: f32 = 32.0;
const MENU_ROW_PAD: f32 = 8.0;
const MENU_ROW_ICON: f32 = 16.0;
const MENU_ROW_GAP: f32 = 8.0;
const MENU_ROW_TEXT: f32 = TEXT_BODY - 1.0;

/// A small grey heading over a group of rows on a page: the page is one surface, with no
/// cards inside it.
pub(crate) fn menu_section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(8.0);
    ui.add(
        egui::Label::new(bold(RichText::new(title).size(TEXT_SMALL)).color(subtle_ink()))
            .truncate(),
    );
    ui.add_space(1.0);
}

/// One action on a page: a grey line icon, its name and, at the right end, a value (a
/// shortcut, a count, a state, "›"). What it does is its tooltip: always spelled out under
/// each name, the settings page ran 300 px past an 840 px window.
#[must_use = "a row does nothing until shown"]
pub(crate) struct MenuRow<'a> {
    icon: Icon,
    label: &'a str,
    value: &'a str,
    tip: &'a str,
    tone: Tone,
    enabled: bool,
}

impl<'a> MenuRow<'a> {
    pub(crate) fn new(icon: Icon, label: &'a str) -> Self {
        Self {
            icon,
            label,
            value: "",
            tip: "",
            tone: Tone::Plain,
            enabled: true,
        }
    }

    /// The value at the right end. It gives way first when the name needs the room.
    pub(crate) fn value(mut self, value: &'a str) -> Self {
        self.value = value;
        self
    }

    pub(crate) fn tip(mut self, tip: &'a str) -> Self {
        self.tip = tip;
        self
    }

    /// Loses work, or something is wrong: in the warning colour.
    pub(crate) fn warn(mut self) -> Self {
        self.tone = Tone::Warn;
        self
    }

    /// What it opens is open now: a light accent fill and a bar at the left.
    pub(crate) fn open(mut self, open: bool) -> Self {
        if open {
            self.tone = Tone::Open;
        }
        self
    }

    pub(crate) fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Whether the value fits beside the whole name in `width`.
    fn value_fits(ui: &egui::Ui, width: f32, label: &str, value: &str) -> bool {
        if value.is_empty() {
            return false;
        }
        let room = width - MENU_ROW_PAD * 2.0 - MENU_ROW_ICON - MENU_ROW_GAP;
        let w = |text: &str, size: f32| {
            egui::WidgetText::from(RichText::new(text).size(size))
                .into_galley(
                    ui,
                    Some(egui::TextWrapMode::Extend),
                    f32::INFINITY,
                    egui::TextStyle::Body,
                )
                .size()
                .x
        };
        w(label, MENU_ROW_TEXT) + MENU_ROW_GAP + w(value, TEXT_SMALL) <= room
    }

    pub(crate) fn show(self, ui: &mut egui::Ui, pal: &Palette) -> egui::Response {
        let w = ui.available_width();
        let show_value = Self::value_fits(ui, w, self.label, self.value);
        let sense = if self.enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, resp) = ui.allocate_exact_size(vec2(w, MENU_ROW_H), sense);
        let open = self.tone == Tone::Open;
        let mut cut = false;
        let (enabled, label) = (self.enabled, self.label);
        resp.widget_info(|| {
            if open {
                egui::WidgetInfo::selected(egui::Role::Button, enabled, true, label)
            } else {
                egui::WidgetInfo::labeled(egui::Role::Button, enabled, label)
            }
        });
        if ui.is_rect_visible(rect) {
            let under = pal.result;
            let fill = if !self.enabled {
                under
            } else if resp.is_pointer_button_down_on() {
                mix(under, pal.accent, 0.22)
            } else if open {
                mix(under, pal.accent, 0.14)
            } else if resp.hovered() || resp.has_focus() {
                mix(under, pal.accent, 0.08)
            } else {
                under
            };
            let painter = ui.painter();
            if fill != under {
                painter.rect_filled(rect, CornerRadius::same(8), fill);
            }
            if open {
                let bar =
                    Rect::from_min_size(rect.min + vec2(0.0, 6.0), vec2(3.0, rect.height() - 12.0));
                painter.rect_filled(bar, CornerRadius::same(2), pal.accent);
            }
            let ink = match self.tone {
                Tone::Warn => warn_ink(ui),
                Tone::Plain | Tone::Open => ui.visuals().text_color(),
            };
            let fade = |c: Color32| {
                if self.enabled {
                    legible_on(c, fill)
                } else {
                    legible_on(c, fill).gamma_multiply(0.45)
                }
            };
            let icon_ink = match self.tone {
                Tone::Warn => fade(ink),
                Tone::Plain | Tone::Open => fade(subtle_ink()),
            };
            let icon = Rect::from_min_size(
                pos2(
                    rect.left() + MENU_ROW_PAD,
                    rect.center().y - MENU_ROW_ICON / 2.0,
                ),
                vec2(MENU_ROW_ICON, MENU_ROW_ICON),
            );
            if let Some(g) = crate::gradient::here(ui.ctx()) {
                // A white picture on a plate of the gradient (amber for a warning).
                let dim = if self.enabled { 1.0 } else { 0.45 };
                let plate = icon.expand(4.0);
                if self.tone == Tone::Warn {
                    let amber = Color32::from_rgb(180, 83, 9).gamma_multiply(dim);
                    painter.rect_filled(plate, CornerRadius::same(7), amber);
                } else {
                    painter.add(g.shape(plate, 7.0, 7.0, dim));
                }
                paint_icon(
                    painter,
                    icon.shrink(1.0),
                    self.icon,
                    Color32::WHITE.gamma_multiply(dim),
                );
            } else {
                paint_icon(painter, icon, self.icon, icon_ink);
            }
            let text_left = icon.right() + MENU_ROW_GAP;
            let mut right = rect.right() - MENU_ROW_PAD;
            if show_value {
                let g = egui::WidgetText::from(RichText::new(self.value).size(TEXT_SMALL))
                    .into_galley(
                        ui,
                        Some(egui::TextWrapMode::Extend),
                        f32::INFINITY,
                        egui::TextStyle::Body,
                    );
                let at = pos2(right - g.size().x, rect.center().y - g.size().y / 2.0);
                right = at.x - MENU_ROW_GAP;
                painter.galley(at, g, fade(subtle_ink()));
            }
            let g = egui::WidgetText::from(RichText::new(self.label).size(MENU_ROW_TEXT))
                .into_galley(
                    ui,
                    Some(egui::TextWrapMode::Truncate),
                    (right - text_left).max(10.0),
                    egui::TextStyle::Body,
                );
            cut = g.elided;
            painter.galley(
                pos2(text_left, rect.center().y - g.size().y / 2.0),
                g,
                fade(ink),
            );
            focus_ring(ui, &resp, rect, 8);
        }
        // A value with no room, and a name cut short, are read on hover.
        let mut tip = self.tip.to_string();
        if cut {
            tip = if tip.is_empty() {
                self.label.to_string()
            } else {
                format!("{}\n{tip}", self.label)
            };
        }
        if !show_value && !self.value.is_empty() {
            tip = if tip.is_empty() {
                self.value.to_string()
            } else {
                format!("{tip} · {}", self.value)
            };
        }
        let resp = if tip.is_empty() {
            resp
        } else if self.enabled {
            resp.on_hover_text(tip)
        } else {
            resp.on_disabled_hover_text(tip)
        };
        if self.enabled {
            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        } else {
            resp
        }
    }
}

/// An on/off setting as a row: its name, and a switch at the right end. The response is
/// marked changed when it flipped.
pub(crate) fn switch_row(
    ui: &mut egui::Ui,
    pal: &Palette,
    on: &mut bool,
    label: &str,
    tip: &str,
) -> egui::Response {
    let w = ui.available_width();
    let (rect, mut resp) = ui.allocate_exact_size(vec2(w, MENU_ROW_H), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let state = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, state, label));
    let mut cut = false;
    if ui.is_rect_visible(rect) {
        let under = pal.result;
        let fill = if resp.hovered() || resp.has_focus() {
            mix(under, pal.accent, 0.08)
        } else {
            under
        };
        let painter = ui.painter();
        if fill != under {
            painter.rect_filled(rect, CornerRadius::same(8), fill);
        }
        let track = Rect::from_min_size(
            pos2(rect.right() - MENU_ROW_PAD - 30.0, rect.center().y - 8.0),
            vec2(30.0, 16.0),
        );
        let track_fill = if state {
            pal.accent
        } else {
            mix(pal.faint, ui.visuals().text_color(), 0.25)
        };
        crate::gradient::fill_rect(painter, track, 8, track_fill);
        let knob_x = if state {
            track.right() - 8.0
        } else {
            track.left() + 8.0
        };
        painter.circle_filled(pos2(knob_x, track.center().y), 6.0, Color32::WHITE);
        let g = egui::WidgetText::from(RichText::new(label).size(MENU_ROW_TEXT)).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (track.left() - MENU_ROW_GAP - rect.left() - MENU_ROW_PAD).max(10.0),
            egui::TextStyle::Body,
        );
        cut = g.elided;
        painter.galley(
            pos2(
                rect.left() + MENU_ROW_PAD,
                rect.center().y - g.size().y / 2.0,
            ),
            g,
            legible_on(ui.visuals().text_color(), fill),
        );
        focus_ring(ui, &resp, rect, 8);
    }
    let tip = match (cut, tip.is_empty()) {
        (true, true) => label.to_string(),
        (true, false) => format!("{label}\n{tip}"),
        (false, _) => tip.to_string(),
    };
    let resp = if tip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tip)
    };
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// How much a button weighs in a row of choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Weight {
    /// The expected, safe choice: filled with the accent.
    Primary,
    /// Loses something: outlined in the warning color.
    Danger,
    Plain,
}

/// A button of the given weight, 30 px tall like the rest of a footer.
pub(crate) fn weighted_button(
    ui: &mut egui::Ui,
    pal: &Palette,
    text: &str,
    weight: Weight,
    enabled: bool,
) -> egui::Response {
    if weight == Weight::Primary {
        return crate::gradient::button(ui, pal.accent, |ui, fill| {
            let label = bold(RichText::new(text).color(on_fill(pal.accent)));
            let button = egui::Button::new(label)
                .fill(fill)
                .stroke(Stroke::new(1.0, fill));
            ui.add_enabled(enabled, button.min_size(vec2(0.0, 30.0)))
        });
    }
    let button = match weight {
        Weight::Danger => {
            let ink = warn_ink(ui);
            egui::Button::new(RichText::new(text).color(ink)).stroke(Stroke::new(1.3, ink))
        }
        Weight::Primary | Weight::Plain => egui::Button::new(text),
    };
    ui.add_enabled(enabled, button.min_size(vec2(0.0, 30.0)))
}

/// A row of choices at the foot of a window, the first one rightmost (where the eye ends),
/// wrapping onto more rows when the window is narrow. The index of the one clicked.
pub(crate) fn footer(
    ui: &mut egui::Ui,
    pal: &Palette,
    buttons: &[(&str, Weight)],
) -> Option<usize> {
    ui.add_space(10.0);
    let mut hit = None;
    let gap = 8.0;
    let pad = ui.spacing().button_padding.x * 2.0 + 4.0;
    let widths: Vec<f32> = buttons
        .iter()
        .map(|(text, _)| {
            egui::WidgetText::from(bold(RichText::new(*text)))
                .into_galley(
                    ui,
                    Some(egui::TextWrapMode::Extend),
                    f32::INFINITY,
                    egui::TextStyle::Button,
                )
                .size()
                .x
                + pad
        })
        .collect();
    let total = widths.iter().sum::<f32>() + gap * (buttons.len().saturating_sub(1)) as f32;
    let room = ui.available_width();
    if total <= room {
        // One row of known height, right-aligned: a wrapping right-to-left layout took the
        // whole height of the window and lost its last buttons.
        ui.allocate_ui_with_layout(
            vec2(room, 30.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (i, (text, weight)) in buttons.iter().enumerate() {
                    if weighted_button(ui, pal, text, *weight, true).clicked() {
                        hit = Some(i);
                    }
                }
            },
        );
    } else {
        // Too narrow for a row: one full-width button under another, the first on top.
        for (i, (text, weight)) in buttons.iter().enumerate() {
            let resp = ui
                .allocate_ui_with_layout(
                    vec2(room, 30.0),
                    egui::Layout::top_down_justified(egui::Align::Center),
                    |ui| weighted_button(ui, pal, text, *weight, true),
                )
                .inner;
            if resp.clicked() {
                hit = Some(i);
            }
        }
    }
    hit
}

/// A square button showing only an icon; `label` is its accessible name and tooltip.
pub(crate) fn icon_button(
    ui: &mut egui::Ui,
    pal: &Palette,
    icon: Icon,
    label: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if ui.is_rect_visible(rect) {
        let under = ui.visuals().window_fill;
        let fill = if resp.is_pointer_button_down_on() {
            mix(under, pal.accent, 0.3)
        } else if resp.hovered() {
            mix(under, pal.accent, 0.15)
        } else {
            under
        };
        ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
        let ink = legible_on(ui.visuals().text_color(), fill);
        paint_icon(ui.painter(), rect.shrink(7.0), icon, ink);
        focus_ring(ui, &resp, rect, 8);
    }
    resp.on_hover_text(label)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// One row of a list beside its details: a title, a line under it, and a mark for the one
/// picked.
pub(crate) fn list_row(
    ui: &mut egui::Ui,
    pal: &Palette,
    selected: bool,
    title: &str,
    detail: &str,
) -> egui::Response {
    let w = ui.available_width();
    let text_w = (w - 20.0).max(20.0);
    let title_g = egui::WidgetText::from(bold(RichText::new(title).size(TEXT_BODY - 1.0)))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            text_w,
            egui::TextStyle::Body,
        );
    let detail_g = (!detail.is_empty()).then(|| {
        egui::WidgetText::from(RichText::new(detail).size(TEXT_SMALL)).into_galley(
            ui,
            Some(egui::TextWrapMode::Wrap),
            text_w,
            egui::TextStyle::Body,
        )
    });
    let h = title_g.size().y + detail_g.as_ref().map_or(0.0, |g| g.size().y + 2.0) + 12.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, selected, title));
    if ui.is_rect_visible(rect) {
        let under = ui.visuals().window_fill;
        let fill = if selected {
            mix(under, pal.accent, 0.16)
        } else if resp.hovered() {
            mix(under, pal.accent, 0.07)
        } else {
            under
        };
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(8), fill);
        if selected {
            let bar =
                Rect::from_min_size(rect.min + vec2(0.0, 6.0), vec2(3.0, rect.height() - 12.0));
            painter.rect_filled(bar, CornerRadius::same(2), pal.accent);
        }
        let x = rect.left() + 12.0;
        let top = rect.top() + 6.0;
        let ink = legible_on(ui.visuals().text_color(), fill);
        let title_h = title_g.size().y;
        painter.galley(pos2(x, top), title_g, ink);
        if let Some(g) = detail_g {
            painter.galley(
                pos2(x, top + title_h + 2.0),
                g,
                legible_on(subtle_ink(), fill),
            );
        }
        focus_ring(ui, &resp, rect, 8);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A window of its own beside the big one, drawn by `draw` on `fill`.
///
/// eframe 0.37 draws a big window that is put away outside its event loop, where no window can
/// be made, and egui panics on one that is new then. Such a window is asked for as a deferred
/// one, which eframe makes after the frame, and is drawn from the next frame on.
pub(crate) fn own_window(
    ctx: &egui::Context,
    id: egui::ViewportId,
    window: egui::ViewportBuilder,
    fill: Color32,
    draw: impl FnMut(&mut egui::Ui, egui::ViewportClass),
) {
    let (away, made) = ctx.input(|i| {
        let away = i.viewport().visible() == Some(false);
        (away, i.raw.viewports.contains_key(&id))
    });
    if away && !made && !ctx.embed_viewports() {
        ctx.show_viewport_deferred(id, window, move |ui, _class| {
            ui.painter().rect_filled(ui.max_rect(), 0.0, fill);
        });
        ctx.request_repaint();
        return;
    }
    ctx.show_viewport_immediate(id, window, draw);
}

/// The body frame of a separate OS window: the fill, with room around the content (the
/// old square frame drew a hard accent border on the window's own edge).
pub(crate) fn os_frame(fill: Color32) -> egui::Frame {
    egui::Frame::new().fill(fill).inner_margin(Margin::same(14))
}

/// The least room a window header leaves its title beside the controls.
const HEADER_TITLE_MIN: f32 = 120.0;

/// The header of a window drawn in its own body (the OS windows): an icon plate, a title
/// and a line under it, then a hairline. `right` adds controls at the right end.
pub(crate) fn window_header(
    ui: &mut egui::Ui,
    pal: &Palette,
    icon: Icon,
    title: &str,
    subtitle: &str,
    right: impl FnOnce(&mut egui::Ui),
) {
    // The controls first, from the right end, and the title in what they leave: laid out
    // after a title that took the row, they were drawn over it (a long language at the
    // window's least width). Too wide to leave the title some room, they go on a row of
    // their own under it (their width is the last pass's).
    let id = ui.scope_id().with("window-header-controls");
    let controls_w: f32 = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(0.0);
    let gap = ui.spacing().item_spacing.x;
    let one_row = ui.available_width() >= 32.0 + 2.0 * gap + controls_w + HEADER_TITLE_MIN;
    let mut right = Some(right);
    let mut measured = controls_w;
    let mut controls = |ui: &mut egui::Ui| {
        if let Some(right) = right.take() {
            measured = ui.scope(right).response.rect.width();
        }
    };
    let titles = |ui: &mut egui::Ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(
                egui::Label::new(bold(RichText::new(title).size(TEXT_SECTION + 1.0))).truncate(),
            );
            if !subtitle.is_empty() {
                ui.add(egui::Label::new(subtle(subtitle).size(TEXT_SMALL)).truncate());
            }
        });
    };
    ui.horizontal(|ui| {
        let (plate, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
        crate::gradient::fill_rect(ui.painter(), plate, 9, pal.accent);
        paint_icon(ui.painter(), plate.shrink(7.5), icon, on_fill(pal.accent));
        if one_row {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                controls(ui);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), titles);
            });
        } else {
            titles(ui);
        }
    });
    if !one_row {
        // A row as tall as the controls (alone in the body, the layout took all of it).
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                controls(ui);
            });
        });
    }
    if (measured - controls_w).abs() > 0.5 {
        ui.ctx().data_mut(|d| d.insert_temp(id, measured));
        ui.ctx().request_discard("window header controls measured");
    }
    ui.add_space(6.0);
    let w = ui.available_width();
    let (line, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
    crate::gradient::hairline(ui.painter(), line, pal);
    ui.add_space(6.0);
}

/// One choice of several, as joined segments. True when the choice changed.
pub(crate) fn segmented<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    pal: &Palette,
    value: &mut T,
    items: &[(T, &str)],
) -> bool {
    segmented_with_tips(ui, pal, value, items, &[])
}

/// `segmented`, with a tooltip for each choice. Too wide for the room (a long language on
/// a narrow page), the choices are rows one under another: in one line the last ones ran
/// past the page's edge.
pub(crate) fn segmented_with_tips<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    pal: &Palette,
    value: &mut T,
    items: &[(T, &str)],
    tips: &[&str],
) -> bool {
    let mut changed = false;
    let galleys: Vec<_> = items
        .iter()
        .map(|(_, label)| {
            egui::WidgetText::from(RichText::new(*label).size(TEXT_SMALL + 0.5)).into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Body,
            )
        })
        .collect();
    let h = galleys.iter().map(|g| g.size().y).fold(16.0_f32, f32::max) + 10.0;
    let w: f32 = galleys.iter().map(|g| g.size().x + 20.0).sum();
    if w > ui.available_width() {
        for (i, (item, label)) in items.iter().enumerate() {
            let on = *value == *item;
            let resp = choice_row(ui, pal, on, label);
            let resp = match tips.get(i).filter(|t| !t.is_empty()) {
                Some(tip) => resp.on_hover_text(*tip),
                None => resp,
            };
            if resp.clicked() && !on {
                *value = *item;
                changed = true;
            }
        }
        return changed;
    }
    let (outer, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    ui.painter()
        .rect_filled(outer, CornerRadius::same(8), pal.soft);
    let mut x = outer.left();
    for (i, ((item, label), g)) in items.iter().zip(galleys).enumerate() {
        let seg = Rect::from_min_size(pos2(x, outer.top()), vec2(g.size().x + 20.0, h));
        x = seg.right();
        let resp = ui.interact(seg, ui.scope_id().with(("segment", *label)), Sense::click());
        let on = *value == *item;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, *label));
        let fill = if on {
            pal.accent
        } else if resp.hovered() {
            mix(pal.soft, pal.accent, 0.16)
        } else {
            pal.soft
        };
        if on || resp.hovered() {
            crate::gradient::fill_rect(ui.painter(), seg.shrink(2.0), 6, fill);
        }
        let ink = if on {
            on_fill(pal.accent)
        } else {
            legible_on(ui.visuals().text_color(), fill)
        };
        let size = g.size();
        ui.painter().galley(seg.center() - size / 2.0, g, ink);
        focus_ring(ui, &resp, seg.shrink(2.0), 6);
        let resp = match tips.get(i).filter(|t| !t.is_empty()) {
            Some(tip) => resp.on_hover_text(*tip),
            None => resp,
        };
        if resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
            && !on
        {
            *value = *item;
            changed = true;
        }
    }
    changed
}

/// A count over its name, as a tile that can be picked (a results filter). `ink` colours
/// the count (red for failures). `label` is the accessible name ("실패 2").
#[allow(clippy::too_many_arguments)]
pub(crate) fn stat_tile(
    ui: &mut egui::Ui,
    pal: &Palette,
    w: f32,
    count: &str,
    name: &str,
    label: &str,
    ink: Option<Color32>,
    selected: bool,
) -> egui::Response {
    let count_g = egui::WidgetText::from(bold(RichText::new(count).size(TEXT_HEADING)))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Body,
        );
    let name_g = egui::WidgetText::from(RichText::new(name).size(TEXT_SMALL)).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        (w - 12.0).max(10.0),
        egui::TextStyle::Body,
    );
    let h = count_g.size().y + name_g.size().y + 14.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    if ui.is_rect_visible(rect) {
        let fill = if selected {
            mix(pal.soft, pal.accent, 0.22)
        } else if resp.hovered() {
            mix(pal.soft, pal.accent, 0.12)
        } else {
            pal.soft
        };
        let edge = if selected {
            pal.accent
        } else {
            mix(pal.faint, pal.accent, 0.2)
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(10),
            fill,
            Stroke::new(1.0, edge),
            egui::StrokeKind::Inside,
        );
        let text = ui.visuals().text_color();
        let count_ink = legible_on(ink.unwrap_or(text), fill);
        let (cs, ns) = (count_g.size(), name_g.size());
        let top = rect.top() + 7.0;
        ui.painter()
            .galley(pos2(rect.center().x - cs.x / 2.0, top), count_g, count_ink);
        ui.painter().galley(
            pos2(rect.center().x - ns.x / 2.0, top + cs.y),
            name_g,
            legible_on(subtle_ink(), fill),
        );
        focus_ring(ui, &resp, rect, 10);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// An on/off chip with an icon. True when clicked.
pub(crate) fn toggle_chip(
    ui: &mut egui::Ui,
    pal: &Palette,
    on: bool,
    icon: Icon,
    label: &str,
) -> egui::Response {
    let g = egui::WidgetText::from(RichText::new(label).size(TEXT_SMALL + 0.5)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let size = vec2(g.size().x + 16.0 + 6.0 + 18.0, g.size().y.max(16.0) + 10.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, label));
    if ui.is_rect_visible(rect) {
        let fill = if on {
            pal.accent
        } else if resp.hovered() {
            mix(pal.soft, pal.accent, 0.16)
        } else {
            pal.soft
        };
        let ink = if on {
            on_fill(pal.accent)
        } else {
            legible_on(ui.visuals().text_color(), fill)
        };
        crate::gradient::fill_rect(ui.painter(), rect, 8, fill);
        let icon_rect = Rect::from_center_size(
            pos2(rect.left() + 9.0 + 8.0, rect.center().y),
            vec2(15.0, 15.0),
        );
        paint_icon(ui.painter(), icon_rect, icon, ink);
        let gs = g.size();
        ui.painter().galley(
            pos2(icon_rect.right() + 6.0, rect.center().y - gs.y / 2.0),
            g,
            ink,
        );
        focus_ring(ui, &resp, rect, 8);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The Google Search suggestions an answer carries (`llm::suggestions_in`), as chips next to
/// it, outside its scroll: Google asks that they stay in sight with the answer and open the
/// results page at once. Draws nothing for any other answer.
pub(crate) fn suggestion_chips(ui: &mut egui::Ui, lang: crate::i18n::Lang, output: &str) {
    let found = crate::llm::suggestions_in(output);
    if found.is_empty() {
        return;
    }
    ui.label(subtle(crate::i18n::t(lang, "Google 검색 제안")));
    ui.horizontal_wrapped(|ui| {
        for (words, url) in found {
            let font = egui::TextStyle::Button.resolve(ui.style());
            let text = ui
                .painter()
                .layout_no_wrap(words.to_string(), font, Color32::PLACEHOLDER);
            let width = text.size().x + 2.0 * ui.spacing().button_padding.x;
            // The next row when it does not fit here; cut only when a whole row is too short.
            if width > ui.available_size_before_wrap().x {
                ui.end_row();
            }
            let chip = egui::Button::new(words)
                .corner_radius(CornerRadius::same(12))
                .wrap_mode(egui::TextWrapMode::Truncate);
            if ui.add(chip).on_hover_text(words).clicked() {
                open_external(url);
            }
        }
    });
}

/// A feature window, all built the same way: above the cards, inside the screen, with a
/// header of an icon, a title and a line saying what it is for, and a close button.
pub(crate) struct Shell<'a> {
    id: &'static str,
    icon: Icon,
    title: &'a str,
    subtitle: Option<&'a str>,
    size: egui::Vec2,
    min: Option<egui::Vec2>,
    resizable: bool,
    scroll: bool,
    closable: bool,
    confirm: bool,
    pos: Option<Pos2>,
    lang: crate::i18n::Lang,
    theme: Theme,
}

impl<'a> Shell<'a> {
    pub(crate) fn new(
        id: &'static str,
        icon: Icon,
        title: &'a str,
        lang: crate::i18n::Lang,
        theme: Theme,
    ) -> Self {
        Self {
            id,
            icon,
            title,
            subtitle: None,
            size: vec2(440.0, 320.0),
            min: None,
            resizable: true,
            scroll: false,
            closable: true,
            confirm: false,
            pos: None,
            lang,
            theme,
        }
    }

    pub(crate) fn subtitle(mut self, text: &'a str) -> Self {
        self.subtitle = (!text.is_empty()).then_some(text);
        self
    }

    pub(crate) fn size(mut self, w: f32, h: f32) -> Self {
        self.size = vec2(w, h);
        self
    }

    pub(crate) fn min_size(mut self, w: f32, h: f32) -> Self {
        self.min = Some(vec2(w, h));
        self
    }

    pub(crate) fn fixed(mut self) -> Self {
        self.resizable = false;
        self
    }

    /// The body scrolls inside the window (for bodies with no scroll area of their own).
    pub(crate) fn scroll(mut self) -> Self {
        self.scroll = true;
        self
    }

    /// No close button: the window waits for an answer.
    pub(crate) fn no_close(mut self) -> Self {
        self.closable = false;
        self
    }

    /// A question to answer: fixed width, in the middle of the screen.
    pub(crate) fn confirm(mut self) -> Self {
        self.confirm = true;
        self.resizable = false;
        self
    }

    pub(crate) fn at(mut self, pos: Pos2) -> Self {
        self.pos = Some(pos);
        self
    }

    /// Shows the window while `open`; the close button sets it false.
    pub(crate) fn show<R>(
        self,
        ctx: &egui::Context,
        open: &mut bool,
        add: impl FnOnce(&mut egui::Ui) -> R,
    ) -> Option<R> {
        if !*open {
            return None;
        }
        let pal = palette(self.theme);
        let screen = ctx.content_rect();
        // Inside the screen at the smallest window (800x500), whatever was asked for.
        let max = vec2(
            (screen.width() - 24.0).max(240.0),
            (screen.height() - 24.0).max(160.0),
        );
        let style = ctx.global_style();
        let frame = egui::Frame::window(&style)
            .fill(pal.window)
            .stroke(Stroke::new(1.0, mix(pal.faint, pal.accent, 0.3)))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::same(14));
        let mut win = egui::Window::new(self.title)
            .id(egui::Id::unique(self.id))
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .frame(frame);
        if self.resizable {
            win = win
                .resizable(true)
                .max_size(max)
                .default_size(self.size.min(max));
            if let Some(min) = self.min {
                win = win.min_size(min.min(max));
            }
        } else {
            // As tall as its content (up to the screen), and of a set width: a right-aligned
            // footer would stretch it, and a set height hid the footer below a scroll.
            let w = self.size.x.min(max.x);
            win = win.auto_sized().max_size(max).min_width(w).max_width(w);
        }
        if self.confirm {
            // Its top middle, not its centre: the height is only known after the first
            // frames, and a centred dialog moved under the pointer while it settled.
            win = win.pivot(egui::Align2::CENTER_TOP).default_pos(pos2(
                screen.center().x,
                screen.top() + screen.height() * 0.22,
            ));
        } else if let Some(pos) = self.pos {
            win = win.default_pos(pos);
        }
        if self.scroll {
            win = win.vscroll(true);
        }
        let mut close = false;
        let (title, subtitle, icon, closable, lang) = (
            self.title,
            self.subtitle,
            self.icon,
            self.closable,
            self.lang,
        );
        let shown = win.show(ctx, |ui| {
            ui.horizontal(|ui| {
                let (plate, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                crate::gradient::fill_rect(ui.painter(), plate, 9, pal.accent);
                paint_icon(ui.painter(), plate.shrink(7.5), icon, on_fill(pal.accent));
                // Painted, not labels: a drag on the header moves the window.
                let room = if closable { 36.0 } else { 0.0 };
                let text_w = (ui.available_width() - room).max(60.0);
                let title_g =
                    egui::WidgetText::from(bold(RichText::new(title).size(TEXT_SECTION + 1.0)))
                        .into_galley(
                            ui,
                            Some(egui::TextWrapMode::Wrap),
                            text_w,
                            egui::TextStyle::Body,
                        );
                let sub_g = subtitle.map(|s| {
                    egui::WidgetText::from(RichText::new(s).size(TEXT_SMALL)).into_galley(
                        ui,
                        Some(egui::TextWrapMode::Wrap),
                        text_w,
                        egui::TextStyle::Body,
                    )
                });
                let text_h = title_g.size().y + sub_g.as_ref().map_or(0.0, |g| g.size().y + 1.0);
                let (rect, head) =
                    ui.allocate_exact_size(vec2(text_w, text_h.max(32.0)), Sense::hover());
                head.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, title));
                let top = rect.center().y - text_h / 2.0;
                let title_h = title_g.size().y;
                let ink = legible_on(ui.visuals().text_color(), pal.window);
                ui.painter().galley(pos2(rect.left(), top), title_g, ink);
                if let Some(g) = sub_g {
                    ui.painter().galley(
                        pos2(rect.left(), top + title_h + 1.0),
                        g,
                        legible_on(subtle_ink(), pal.window),
                    );
                }
                if closable
                    && icon_button(ui, &pal, Icon::Close, crate::i18n::t(lang, "창 닫기")).clicked()
                {
                    close = true;
                }
            });
            ui.add_space(6.0);
            let w = ui.available_width();
            let (line, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
            crate::gradient::hairline(ui.painter(), line, &pal);
            ui.add_space(6.0);
            add(ui)
        });
        if close {
            *open = false;
        }
        shown.and_then(|r| r.inner)
    }
}

/// Undo in a text box that can come to show something else. egui keeps the earlier texts by
/// the box's place on the screen: with another provider, row or document under it, Ctrl+Z
/// brought the other's words in (an API key too).
pub(crate) trait OwnUndo {
    /// Forgets the earlier texts while the keyboard is elsewhere, so that the box is entered
    /// with none. (Only looking for `gained_focus` missed a box the app itself puts the
    /// keyboard in: that shows on the next frame, when it is no news any more.)
    fn own_undo(self) -> Self;
}

impl OwnUndo for egui::Response {
    fn own_undo(self) -> Self {
        if !self.has_focus() || self.gained_focus() {
            forget_undo(&self.ctx, self.id);
        }
        self
    }
}

/// Forgets the earlier texts of the text box `id`.
pub(crate) fn forget_undo(ctx: &egui::Context, id: egui::Id) {
    if let Some(mut state) = egui::text_edit::TextEditState::load(ctx, id) {
        state.clear_undoer();
        state.store(ctx, id);
    }
}

/// Opens a link, a file or a folder in the program the system has for it, without waiting
/// for that program. `open::that` waited for its launcher on the UI thread: on a Windows
/// Server with no mail program, PowerShell's `Start-Process` of a `mailto:` link never came
/// back and the window froze with it. Tests start no program; `opened_in_test` gives what
/// would have opened.
pub(crate) fn open_external(target: impl AsRef<std::ffi::OsStr>) -> bool {
    #[cfg(test)]
    {
        let target = target.as_ref().to_string_lossy().into_owned();
        OPENED.with_borrow_mut(|opened| opened.push(target));
        true
    }
    #[cfg(not(test))]
    {
        open::that_detached(target).is_ok()
    }
}

#[cfg(test)]
thread_local! {
    static OPENED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// What `open_external` was asked to open on this thread since the last call.
#[cfg(test)]
pub(crate) fn opened_in_test() -> Vec<String> {
    OPENED.with_borrow_mut(std::mem::take)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICONS: [Icon; 46] = [
        Icon::Copy,
        Icon::Mail,
        Icon::Picture,
        Icon::Close,
        Icon::Warn,
        Icon::Clock,
        Icon::Layers,
        Icon::Bookmark,
        Icon::ListCheck,
        Icon::Braces,
        Icon::Keyboard,
        Icon::Wrench,
        Icon::Question,
        Icon::TextFormat,
        Icon::Doc,
        Icon::Pulse,
        Icon::Chart,
        Icon::Folder,
        Icon::Open,
        Icon::Play,
        Icon::AddBox,
        Icon::Eye,
        Icon::Nodes,
        Icon::Pencil,
        Icon::Gear,
        Icon::Save,
        Icon::SaveAs,
        Icon::NewPage,
        Icon::Share,
        Icon::Undo,
        Icon::Redo,
        Icon::Trash,
        Icon::Sparkle,
        Icon::Mic,
        Icon::Info,
        Icon::Grid,
        Icon::Collapse,
        Icon::Expand,
        Icon::Chip,
        Icon::Gauge,
        Icon::Check,
        Icon::Globe,
        Icon::Book,
        Icon::Bell,
        Icon::Plug,
        Icon::Contrast,
    ];

    /// Too narrow for a row, a footer stacks its buttons (first on top) and each one still
    /// answers with its own index. The tests' contexts have no CJK font, so the windows'
    /// own footers fit a row there and never took this path.
    #[test]
    fn a_narrow_footer_stacks_its_buttons_and_each_still_answers() {
        let ctx = egui::Context::default();
        let pal = palette(Theme::Light);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 400.0));
        let top = pos2(20.0, 20.0);
        let labels = [
            ("A long first choice", Weight::Primary),
            ("A long second choice", Weight::Danger),
            ("Cancel", Weight::Plain),
        ];
        let pass = |events: Vec<egui::Event>| {
            let mut hit = None;
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = crate::theme::test_pass(&ctx, raw, |ctx| {
                egui::Area::new(egui::Id::unique("footer-test"))
                    .fixed_pos(top)
                    .show(ctx, |ui| {
                        ui.set_max_width(110.0);
                        ui.set_min_width(110.0);
                        hit = footer(ui, &pal, &labels);
                    });
            });
            hit
        };
        let click = |at: Pos2| {
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            pass(vec![egui::Event::PointerMoved(at)]);
            pass(vec![button(true)]);
            pass(vec![button(false)])
        };
        pass(vec![]);
        pass(vec![]);
        let row = 30.0 + ctx.global_style().spacing.item_spacing.y;
        // Under the 10 px gap above the footer, one row per button.
        for i in 0..labels.len() {
            let at = pos2(top.x + 55.0, top.y + 10.0 + 15.0 + i as f32 * row);
            assert_eq!(click(at), Some(i), "row {i}");
        }
    }

    /// One pass of an area `width` wide at (20, 20) on a 400 px screen.
    fn narrow_pass(
        ctx: &egui::Context,
        width: f32,
        events: Vec<egui::Event>,
        mut add: impl FnMut(&mut egui::Ui),
    ) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 400.0))),
            events,
            ..Default::default()
        };
        let _ = crate::theme::test_pass(ctx, raw, |ctx| {
            egui::Area::new(egui::Id::unique("narrow-test"))
                .fixed_pos(pos2(20.0, 20.0))
                .show(ctx, |ui| {
                    ui.set_max_width(width);
                    ui.set_min_width(width);
                    add(ui);
                });
        });
    }

    /// A click at `at`: the pointer moves there, then presses, then lets go, a pass each.
    fn click_events(at: Pos2) -> [Vec<egui::Event>; 3] {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        [
            vec![egui::Event::PointerMoved(at)],
            vec![button(true)],
            vec![button(false)],
        ]
    }

    /// Choices too wide for their room are rows one under another, within it, and a click
    /// on a row picks it; with room they stay one row.
    #[test]
    fn a_narrow_choice_stacks_its_segments() {
        let ctx = egui::Context::default();
        let pal = palette(Theme::Light);
        let items = [
            (0, "First choice"),
            (1, "Second choice"),
            (2, "Third choice"),
        ];
        let mut value = 0;
        let mut rect = Rect::NOTHING;
        for _ in 0..2 {
            narrow_pass(&ctx, 360.0, vec![], |ui| {
                rect = ui
                    .scope(|ui| segmented(ui, &pal, &mut value, &items))
                    .response
                    .rect;
            });
        }
        let one_row = rect.height();
        assert!(rect.width() <= 360.0, "{rect:?}");
        for _ in 0..2 {
            narrow_pass(&ctx, 110.0, vec![], |ui| {
                rect = ui
                    .scope(|ui| segmented(ui, &pal, &mut value, &items))
                    .response
                    .rect;
            });
        }
        assert!(rect.width() <= 110.5, "past the room: {rect:?}");
        assert!(rect.height() > one_row * 2.0, "not stacked: {rect:?}");
        let gap = ctx.global_style().spacing.item_spacing.y;
        let row = (rect.height() + gap) / 3.0;
        let second = pos2(rect.center().x, rect.top() + row * 1.5 - gap / 2.0);
        for events in click_events(second) {
            narrow_pass(&ctx, 110.0, events, |ui| {
                segmented(ui, &pal, &mut value, &items);
            });
        }
        assert_eq!(value, 1, "{second:?} in {rect:?}");
    }

    /// A row's value (a shortcut, a count) gives way before its name does.
    #[test]
    fn a_menu_row_gives_up_its_value_before_its_name() {
        let ctx = egui::Context::default();
        narrow_pass(&ctx, 300.0, vec![], |ui| {
            assert!(MenuRow::value_fits(ui, 300.0, "Save", "Ctrl+S"));
            assert!(!MenuRow::value_fits(
                ui,
                140.0,
                "Save under another name",
                "Ctrl+Shift+S"
            ));
            assert!(!MenuRow::value_fits(ui, 300.0, "Save", ""));
        });
    }

    /// Text of every galley one pass of `narrow_pass` drew (a tooltip's too).
    fn narrow_texts(
        ctx: &egui::Context,
        width: f32,
        events: Vec<egui::Event>,
        mut add: impl FnMut(&mut egui::Ui),
    ) -> Vec<String> {
        fn walk(shape: &egui::Shape, texts: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => texts.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, texts)),
                _ => {}
            }
        }
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 400.0))),
            events,
            ..Default::default()
        };
        let out = crate::theme::test_pass(ctx, raw, |ctx| {
            egui::Area::new(egui::Id::unique("narrow-test"))
                .fixed_pos(pos2(20.0, 20.0))
                .show(ctx, |ui| {
                    ui.set_max_width(width);
                    ui.set_min_width(width);
                    add(ui);
                });
        });
        let mut texts = Vec::new();
        for cs in &out.shapes {
            walk(&cs.shape, &mut texts);
        }
        texts
    }

    /// What a row could not show is read on hover: a value with no room, and the whole of
    /// a name cut short; with room for both, the tip alone.
    #[test]
    fn a_row_tells_on_hover_what_it_could_not_show() {
        let pal = palette(Theme::Light);
        let drawn = |width: f32, label: &str, value: &str| -> Vec<String> {
            let ctx = egui::Context::default();
            ctx.all_styles_mut(|s| {
                s.interaction.tooltip_delay = 0.0;
                s.interaction.show_tooltips_only_when_still = false;
            });
            let at = pos2(30.0, 20.0 + MENU_ROW_H / 2.0);
            let mut texts = Vec::new();
            for events in [vec![], vec![egui::Event::PointerMoved(at)], vec![], vec![]] {
                texts = narrow_texts(&ctx, width, events, |ui| {
                    let _ = MenuRow::new(Icon::Save, label)
                        .value(value)
                        .tip("Saves it")
                        .show(ui, &pal);
                });
            }
            texts
        };
        let wide = drawn(300.0, "Save", "Ctrl+S");
        assert!(wide.iter().any(|t| t == "Saves it"), "no tooltip: {wide:?}");
        let narrow = drawn(150.0, "Save as", "Ctrl+Shift+S");
        assert!(
            narrow
                .iter()
                .any(|t| t.ends_with("Saves it · Ctrl+Shift+S")),
            "the hidden value is not in the tooltip: {narrow:?}"
        );
        let cut = drawn(90.0, "Save under another name", "");
        assert!(
            cut.iter()
                .any(|t| t.starts_with("Save under another name\nSaves it")),
            "the cut name is not in the tooltip: {cut:?}"
        );
    }

    /// A switch row flips its setting on a click and says it changed.
    #[test]
    fn a_switch_row_flips_on_a_click() {
        let ctx = egui::Context::default();
        let pal = palette(Theme::Light);
        let mut on = false;
        let mut changed = false;
        let at = pos2(120.0, 20.0 + MENU_ROW_H / 2.0);
        let [moved, down, up] = click_events(at);
        for events in [vec![], vec![], moved, down, up] {
            narrow_pass(&ctx, 200.0, events, |ui| {
                changed |= switch_row(ui, &pal, &mut on, "Snap to grid", "").changed();
            });
        }
        assert!(on && changed);
    }

    /// A rail label fits its width: a short one is left as it is, a long one gets smaller,
    /// and one too long even at the least size is cut with "…".
    #[test]
    fn rail_labels_fit_their_width() {
        let ctx = egui::Context::default();
        let _ = crate::theme::test_pass(&ctx, egui::RawInput::default(), |ctx| {
            let p = ctx.layer_painter(egui::LayerId::background());
            let width = |t: &str, s: f32| {
                p.layout_no_wrap(t.to_string(), egui::FontId::proportional(s), Color32::WHITE)
                    .size()
                    .x
            };
            assert_eq!(fit_text(&p, "Run", 46.0, 11.5), ("Run".to_string(), 11.5));
            let (text, size) = fit_text(&p, "Επεξεργασία", 46.0, 11.5);
            assert!(width(&text, size) <= 46.0, "{text} at {size}");
            assert!(size < 11.5);
            let (cut, at) = fit_text(&p, "Programmazione avanzata dei nodi", 46.0, 11.5);
            assert!(cut.ends_with('…') && width(&cut, at) <= 46.0, "{cut}");
            assert_eq!(at, TEXT_FIT_MIN);
        });
    }

    /// Every icon draws something, and nothing past its box (a stroke's half-width aside).
    #[test]
    fn every_icon_paints_inside_its_box() {
        for size in [20.0_f32, 24.0, 34.0] {
            let rect = Rect::from_min_size(pos2(100.0, 100.0), vec2(size, size));
            let slack = rect.expand(size * 0.15 + 1.0);
            for icon in ICONS {
                let shapes = icon_shapes(rect, icon, Color32::BLACK);
                assert!(!shapes.is_empty(), "{icon:?} drew nothing");
                for shape in &shapes {
                    let b = shape.visual_bounding_rect();
                    assert!(b.is_positive(), "{icon:?} has an empty shape");
                    assert!(slack.contains_rect(b), "{icon:?} at {size} spills: {b:?}");
                }
            }
        }
    }
}
