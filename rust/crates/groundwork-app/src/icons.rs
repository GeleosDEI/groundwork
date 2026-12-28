//! Cross-platform procedural vector icons rendered with `egui::Painter`.
//!
//! Drawing UI and tool icons as vector primitives keeps them crisp at any DPI
//! and avoids relying on OS-specific emoji or symbol fonts that render as
//! missing-glyph boxes on Linux and macOS.

use crate::theme;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Response, Rounding, Sense,
    Shape, Stroke, Ui, Vec2,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    // Brand
    Brand,
    // Tools
    Raise,
    Lower,
    Flatten,
    Smooth,
    Erode,
    Terrain,
    Layer,
    CustomLayer,
    Water,
    Spawn,
    // Top bar & actions
    New,
    Open,
    Import,
    Save,
    World,
    Merge,
    Export,
    Undo,
    Redo,
    // Brush shapes
    ShapeRound,
    ShapeSquare,
    ShapeOrganic,
    ShapeCustom,
    // Layers
    Frost,
    Void,
    Lava,
    Deciduous,
    Pine,
    Ores,
    Caverns,
    Lock,
    Biome,
    // View, search & status
    Dry,
    FitView,
    ZoomIn,
    ZoomOut,
    Search,
    Pin,
    Height,
    HeightMap,
    Filter,
    Reload,
    // Presets & export borders
    PresetIslands,
    PresetContinent,
    PresetMountains,
    PresetFlat,
    OutsideVanilla,
    OutsideOcean,
    // Toasts
    Info,
    Success,
    Warning,
    // Actions
    Edit,
    Close,
}

/// Paints `icon` scaled cleanly inside `rect`.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let p = |u: f32, v: f32| {
        pos2(
            rect.left() + u * rect.width(),
            rect.top() + v * rect.height(),
        )
    };
    let s = rect.width().min(rect.height());
    let stroke = Stroke::new((s * 0.11).clamp(1.3, 2.4), color);
    let thin = Stroke::new((s * 0.085).clamp(1.1, 1.8), color);

    match icon {
        Icon::Brand => {
            let outer = vec![p(0.50, 0.06), p(0.94, 0.50), p(0.50, 0.94), p(0.06, 0.50)];
            painter.add(Shape::convex_polygon(outer, color, Stroke::NONE));
            let inner = vec![p(0.50, 0.25), p(0.75, 0.50), p(0.50, 0.75), p(0.25, 0.50)];
            painter.add(Shape::convex_polygon(
                inner,
                Color32::from_white_alpha(65),
                Stroke::NONE,
            ));
        }

        Icon::Raise => {
            painter.line_segment([p(0.50, 0.80), p(0.50, 0.20)], stroke);
            painter.add(Shape::line(
                vec![p(0.24, 0.46), p(0.50, 0.18), p(0.76, 0.46)],
                stroke,
            ));
            painter.line_segment([p(0.20, 0.88), p(0.80, 0.88)], thin);
        }

        Icon::Lower => {
            painter.line_segment([p(0.50, 0.20), p(0.50, 0.80)], stroke);
            painter.add(Shape::line(
                vec![p(0.24, 0.54), p(0.50, 0.82), p(0.76, 0.54)],
                stroke,
            ));
            painter.line_segment([p(0.20, 0.12), p(0.80, 0.12)], thin);
        }

        Icon::Flatten => {
            // Horizontal level bar with inward arrows on both ends.
            painter.line_segment([p(0.14, 0.50), p(0.86, 0.50)], stroke);
            painter.add(Shape::line(
                vec![p(0.32, 0.30), p(0.14, 0.50), p(0.32, 0.70)],
                stroke,
            ));
            painter.add(Shape::line(
                vec![p(0.68, 0.30), p(0.86, 0.50), p(0.68, 0.70)],
                stroke,
            ));
        }

        Icon::Smooth => {
            let pts: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let t = i as f32 / 12.0;
                    let y = 0.50 - 0.24 * (t * std::f32::consts::TAU).sin();
                    p(0.10 + t * 0.80, y)
                })
                .collect();
            painter.add(Shape::line(pts, stroke));
        }

        Icon::Erode => {
            // Flowing rain/erosion waves: two crisp wavy currents.
            for base_y in [0.36_f32, 0.66_f32] {
                let pts: Vec<Pos2> = (0..=12)
                    .map(|i| {
                        let t = i as f32 / 12.0;
                        let y = base_y - 0.10 * (t * std::f32::consts::TAU).sin();
                        p(0.10 + t * 0.80, y)
                    })
                    .collect();
                painter.add(Shape::line(pts, stroke));
            }
        }

        Icon::Terrain => {
            // Angled paintbrush: handle top-right to ferrule, tapered bristle tip bottom-left.
            painter.line_segment(
                [p(0.84, 0.16), p(0.42, 0.58)],
                Stroke::new((s * 0.14).clamp(1.6, 3.0), color),
            );
            let tip = vec![p(0.45, 0.55), p(0.34, 0.80), p(0.16, 0.86), p(0.24, 0.64)];
            painter.add(Shape::convex_polygon(tip, color, Stroke::NONE));
        }

        Icon::Layer => {
            // Two stacked isometric layer diamonds.
            let top = vec![p(0.50, 0.14), p(0.88, 0.36), p(0.50, 0.58), p(0.12, 0.36)];
            painter.add(Shape::convex_polygon(top, color.gamma_multiply(0.25), thin));
            painter.add(Shape::line(
                vec![p(0.14, 0.54), p(0.50, 0.74), p(0.86, 0.54)],
                thin,
            ));
            painter.add(Shape::line(
                vec![p(0.14, 0.69), p(0.50, 0.89), p(0.86, 0.69)],
                thin,
            ));
        }

        Icon::CustomLayer => {
            // Stacked custom layer diamond shifted slightly down-left with a crisp '+' badge top-right.
            let top = vec![p(0.42, 0.24), p(0.76, 0.44), p(0.42, 0.64), p(0.08, 0.44)];
            painter.add(Shape::convex_polygon(top, color.gamma_multiply(0.30), thin));
            painter.add(Shape::line(
                vec![p(0.10, 0.62), p(0.42, 0.80), p(0.74, 0.62)],
                thin,
            ));
            painter.add(Shape::line(
                vec![p(0.10, 0.75), p(0.42, 0.93), p(0.74, 0.75)],
                thin,
            ));
            // Top-right '+' custom indicator.
            painter.line_segment([p(0.78, 0.10), p(0.78, 0.34)], stroke);
            painter.line_segment([p(0.66, 0.22), p(0.90, 0.22)], stroke);
        }

        Icon::Water => {
            // Classic teardrop silhouette.
            let tip = vec![p(0.50, 0.12), p(0.76, 0.58), p(0.24, 0.58)];
            painter.add(Shape::convex_polygon(tip, color, Stroke::NONE));
            painter.circle_filled(p(0.50, 0.63), s * 0.26, color);
        }

        Icon::Dry => {
            // Crossed-out water droplet for hiding water in the viewport.
            let drop_col = color.gamma_multiply(0.55);
            let tip = vec![p(0.50, 0.14), p(0.74, 0.56), p(0.26, 0.56)];
            painter.add(Shape::convex_polygon(tip, drop_col, Stroke::NONE));
            painter.circle_filled(p(0.50, 0.61), s * 0.24, drop_col);
            painter.line_segment([p(0.16, 0.84), p(0.84, 0.16)], stroke);
        }

        Icon::Spawn => {
            // Vertical flagpole + crisp pennant.
            painter.line_segment([p(0.26, 0.14), p(0.26, 0.88)], stroke);
            let flag = vec![p(0.28, 0.16), p(0.84, 0.34), p(0.28, 0.54)];
            painter.add(Shape::convex_polygon(flag, color, Stroke::NONE));
        }

        Icon::New | Icon::ZoomIn => {
            painter.line_segment([p(0.50, 0.18), p(0.50, 0.82)], stroke);
            painter.line_segment([p(0.18, 0.50), p(0.82, 0.50)], stroke);
        }

        Icon::ZoomOut => {
            painter.line_segment([p(0.18, 0.50), p(0.82, 0.50)], stroke);
        }

        Icon::Open => {
            // Folder outline with top-left tab.
            painter.add(Shape::line(
                vec![
                    p(0.12, 0.26),
                    p(0.42, 0.26),
                    p(0.50, 0.36),
                    p(0.88, 0.36),
                    p(0.88, 0.80),
                    p(0.12, 0.80),
                    p(0.12, 0.26),
                ],
                thin,
            ));
        }

        Icon::Import => {
            // Downward arrow into an open tray.
            painter.line_segment([p(0.50, 0.14), p(0.50, 0.64)], stroke);
            painter.add(Shape::line(
                vec![p(0.30, 0.44), p(0.50, 0.66), p(0.70, 0.44)],
                stroke,
            ));
            painter.add(Shape::line(
                vec![p(0.16, 0.62), p(0.16, 0.84), p(0.84, 0.84), p(0.84, 0.62)],
                thin,
            ));
        }

        Icon::Merge => {
            // Two branches converging into one trunk.
            let node_r = (s * 0.10).max(1.4);
            painter.line_segment([p(0.28, 0.24), p(0.28, 0.76)], stroke);
            painter.add(Shape::line(
                vec![p(0.72, 0.28), p(0.72, 0.48), p(0.54, 0.62), p(0.28, 0.68)],
                thin,
            ));
            painter.circle_filled(p(0.28, 0.22), node_r, color);
            painter.circle_filled(p(0.72, 0.26), node_r, color);
            painter.circle_filled(p(0.28, 0.78), node_r, color);
        }

        Icon::Save => {
            // Floppy disk outline with top slot and bottom label box.
            painter.add(Shape::line(
                vec![
                    p(0.16, 0.16),
                    p(0.70, 0.16),
                    p(0.84, 0.30),
                    p(0.84, 0.84),
                    p(0.16, 0.84),
                    p(0.16, 0.16),
                ],
                thin,
            ));
            painter.rect_stroke(Rect::from_min_max(p(0.32, 0.16), p(0.64, 0.40)), 0.0, thin);
            painter.rect_stroke(Rect::from_min_max(p(0.28, 0.56), p(0.72, 0.84)), 0.0, thin);
        }

        Icon::World | Icon::OutsideVanilla => {
            // Globe: outer circle, equator, and vertical meridian lines.
            let c = p(0.50, 0.50);
            let r = s * 0.38;
            painter.circle_stroke(c, r, thin);
            painter.line_segment([p(0.12, 0.50), p(0.88, 0.50)], thin);
            painter.line_segment([p(0.50, 0.12), p(0.50, 0.88)], thin);
            // Curved left/right meridians via 5-point polylines.
            for sign in [-1.0_f32, 1.0_f32] {
                let pts: Vec<Pos2> = (0..=8)
                    .map(|i| {
                        let a =
                            -std::f32::consts::FRAC_PI_2 + (i as f32 / 8.0) * std::f32::consts::PI;
                        pos2(c.x + sign * r * 0.48 * a.cos(), c.y + r * a.sin())
                    })
                    .collect();
                painter.add(Shape::line(pts, thin));
            }
        }

        Icon::Export => {
            // Pickaxe: diagonal handle + curved two-tip head.
            painter.line_segment([p(0.20, 0.82), p(0.72, 0.30)], stroke);
            painter.add(Shape::line(
                vec![p(0.28, 0.18), p(0.56, 0.22), p(0.78, 0.44), p(0.82, 0.72)],
                stroke,
            ));
        }

        Icon::Undo => {
            // Counter-clockwise return arrow.
            painter.add(Shape::line(
                vec![
                    p(0.24, 0.38),
                    p(0.62, 0.38),
                    p(0.78, 0.46),
                    p(0.82, 0.60),
                    p(0.76, 0.74),
                    p(0.60, 0.80),
                    p(0.42, 0.80),
                ],
                stroke,
            ));
            painter.add(Shape::line(
                vec![p(0.40, 0.22), p(0.20, 0.38), p(0.40, 0.54)],
                stroke,
            ));
        }

        Icon::Redo => {
            // Clockwise forward arrow (mirror of Undo).
            painter.add(Shape::line(
                vec![
                    p(0.76, 0.38),
                    p(0.38, 0.38),
                    p(0.22, 0.46),
                    p(0.18, 0.60),
                    p(0.24, 0.74),
                    p(0.40, 0.80),
                    p(0.58, 0.80),
                ],
                stroke,
            ));
            painter.add(Shape::line(
                vec![p(0.60, 0.22), p(0.80, 0.38), p(0.60, 0.54)],
                stroke,
            ));
        }

        Icon::ShapeRound => {
            painter.circle_filled(p(0.50, 0.50), s * 0.34, color);
        }

        Icon::ShapeSquare => {
            let r = Rect::from_center_size(p(0.50, 0.50), Vec2::splat(s * 0.64));
            painter.rect_filled(r, Rounding::same((s * 0.10).max(1.5)), color);
        }

        Icon::ShapeOrganic => {
            // Soft organic cloud/blob made of overlapping circles.
            painter.circle_filled(p(0.34, 0.56), s * 0.20, color);
            painter.circle_filled(p(0.52, 0.42), s * 0.23, color);
            painter.circle_filled(p(0.68, 0.56), s * 0.19, color);
            painter.circle_filled(p(0.50, 0.62), s * 0.19, color);
        }

        Icon::ShapeCustom => {
            // Framed bitmap stamp: outer square with inner mountain silhouette.
            let frame = Rect::from_min_max(p(0.14, 0.14), p(0.86, 0.86));
            painter.rect_stroke(frame, Rounding::same(2.0), thin);
            let peak = vec![p(0.24, 0.76), p(0.46, 0.36), p(0.68, 0.76)];
            painter.add(Shape::convex_polygon(peak, color, Stroke::NONE));
            painter.circle_filled(p(0.68, 0.34), s * 0.08, color);
        }

        Icon::Filter => {
            // Funnel silhouette for brush mask / filter.
            painter.add(Shape::line(
                vec![
                    p(0.14, 0.20),
                    p(0.86, 0.20),
                    p(0.58, 0.52),
                    p(0.58, 0.82),
                    p(0.42, 0.74),
                    p(0.42, 0.52),
                    p(0.14, 0.20),
                ],
                thin,
            ));
        }

        Icon::Reload => {
            // Circular refresh arrow.
            let c = p(0.50, 0.50);
            let r = s * 0.34;
            let pts: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let a = -0.35 + (i as f32 / 12.0) * (std::f32::consts::TAU * 0.78);
                    pos2(c.x + r * a.cos(), c.y + r * a.sin())
                })
                .collect();
            painter.add(Shape::line(pts, thin));
            painter.add(Shape::line(
                vec![p(0.66, 0.14), p(0.84, 0.26), p(0.70, 0.42)],
                thin,
            ));
        }

        Icon::Frost => {
            // 6-point snowflake star.
            let c = p(0.50, 0.50);
            let r = s * 0.38;
            for k in 0..3 {
                let a = (k as f32) * std::f32::consts::FRAC_PI_3;
                let dx = r * a.cos();
                let dy = r * a.sin();
                painter.line_segment([pos2(c.x - dx, c.y - dy), pos2(c.x + dx, c.y + dy)], thin);
            }
            painter.circle_filled(c, s * 0.10, color);
        }

        Icon::Void => {
            // Dark framed void square with a diagonal slash.
            let r = Rect::from_center_size(p(0.50, 0.50), Vec2::splat(s * 0.68));
            painter.rect_filled(r, Rounding::same(2.0), Color32::from_rgb(0x0a, 0x0c, 0x10));
            painter.rect_stroke(r, Rounding::same(2.0), thin);
            painter.line_segment(
                [
                    r.left_bottom() + vec2(2.0, -2.0),
                    r.right_top() + vec2(-2.0, 2.0),
                ],
                thin,
            );
        }

        Icon::Lava => {
            // Flame silhouette.
            let outer = vec![
                p(0.52, 0.10),
                p(0.76, 0.46),
                p(0.74, 0.72),
                p(0.50, 0.88),
                p(0.26, 0.72),
                p(0.28, 0.46),
            ];
            painter.add(Shape::convex_polygon(outer, color, Stroke::NONE));
            let core = vec![p(0.50, 0.44), p(0.62, 0.68), p(0.50, 0.80), p(0.38, 0.68)];
            painter.add(Shape::convex_polygon(
                core,
                Color32::from_rgba_unmultiplied(255, 235, 160, 180),
                Stroke::NONE,
            ));
        }

        Icon::Deciduous => {
            // Round canopy tree + trunk.
            painter.line_segment([p(0.50, 0.56), p(0.50, 0.88)], stroke);
            painter.circle_filled(p(0.50, 0.36), s * 0.22, color);
            painter.circle_filled(p(0.33, 0.46), s * 0.16, color);
            painter.circle_filled(p(0.67, 0.46), s * 0.16, color);
        }

        Icon::Pine => {
            // Tiered conifer + trunk.
            painter.line_segment([p(0.50, 0.72), p(0.50, 0.90)], stroke);
            let upper = vec![p(0.50, 0.12), p(0.74, 0.50), p(0.26, 0.50)];
            let lower = vec![p(0.50, 0.34), p(0.82, 0.76), p(0.18, 0.76)];
            painter.add(Shape::convex_polygon(upper, color, Stroke::NONE));
            painter.add(Shape::convex_polygon(lower, color, Stroke::NONE));
        }

        Icon::Ores => {
            // Faceted gem / ore crystal.
            let gem = vec![
                p(0.30, 0.18),
                p(0.70, 0.18),
                p(0.88, 0.42),
                p(0.50, 0.86),
                p(0.12, 0.42),
            ];
            painter.add(Shape::convex_polygon(gem, color, Stroke::NONE));
            painter.line_segment(
                [p(0.16, 0.42), p(0.84, 0.42)],
                Stroke::new(1.0_f32, theme::BG),
            );
        }

        Icon::Caverns => {
            // Mountain silhouette with dark arched cavern opening.
            let rock = vec![p(0.12, 0.84), p(0.36, 0.24), p(0.64, 0.24), p(0.88, 0.84)];
            painter.add(Shape::convex_polygon(rock, color, Stroke::NONE));
            let arch = vec![
                p(0.34, 0.84),
                p(0.36, 0.56),
                p(0.50, 0.44),
                p(0.64, 0.56),
                p(0.66, 0.84),
            ];
            painter.add(Shape::convex_polygon(arch, theme::BG, Stroke::NONE));
        }

        Icon::Lock => {
            // Padlock: U-shaped shackle over a rounded body with a keyhole cutout.
            let shackle_c = p(0.50, 0.32);
            let shackle_r = s * 0.18;
            let mut shackle = Vec::with_capacity(11);
            shackle.push(pos2(
                shackle_c.x - shackle_r,
                rect.top() + 0.48 * rect.height(),
            ));
            for i in 0..=8 {
                let a = std::f32::consts::PI + (i as f32 / 8.0) * std::f32::consts::PI;
                shackle.push(pos2(
                    shackle_c.x + shackle_r * a.cos(),
                    shackle_c.y + shackle_r * a.sin(),
                ));
            }
            shackle.push(pos2(
                shackle_c.x + shackle_r,
                rect.top() + 0.48 * rect.height(),
            ));
            painter.add(Shape::line(shackle, stroke));

            let body = Rect::from_min_max(p(0.18, 0.46), p(0.82, 0.88));
            painter.rect_filled(body, Rounding::same((s * 0.12).max(1.5)), color);
            painter.circle_filled(p(0.50, 0.63), (s * 0.075).max(1.1), theme::BG);
            painter.line_segment(
                [p(0.50, 0.66), p(0.50, 0.77)],
                Stroke::new((s * 0.08).max(1.1), theme::BG),
            );
        }

        Icon::Biome => {
            // Leaf silhouette with diagonal central vein.
            let leaf = vec![
                p(0.82, 0.18),
                p(0.74, 0.60),
                p(0.42, 0.82),
                p(0.18, 0.76),
                p(0.26, 0.40),
            ];
            painter.add(Shape::convex_polygon(leaf, color, Stroke::NONE));
            painter.line_segment(
                [p(0.18, 0.84), p(0.68, 0.34)],
                Stroke::new(1.1_f32, theme::BG),
            );
        }

        Icon::FitView => {
            // Four framing corners.
            let c = 0.20;
            let e = 0.38;
            painter.add(Shape::line(vec![p(c, e), p(c, c), p(e, c)], thin));
            painter.add(Shape::line(
                vec![p(1.0 - e, c), p(1.0 - c, c), p(1.0 - c, e)],
                thin,
            ));
            painter.add(Shape::line(
                vec![p(c, 1.0 - e), p(c, 1.0 - c), p(e, 1.0 - c)],
                thin,
            ));
            painter.add(Shape::line(
                vec![
                    p(1.0 - e, 1.0 - c),
                    p(1.0 - c, 1.0 - c),
                    p(1.0 - c, 1.0 - e),
                ],
                thin,
            ));
        }

        Icon::Search => {
            painter.circle_stroke(p(0.43, 0.43), s * 0.25, thin);
            painter.line_segment([p(0.62, 0.62), p(0.84, 0.84)], stroke);
        }

        Icon::Pin => {
            // Target / coordinate crosshair.
            let c = p(0.50, 0.50);
            painter.circle_stroke(c, s * 0.26, thin);
            painter.line_segment([p(0.50, 0.12), p(0.50, 0.30)], thin);
            painter.line_segment([p(0.50, 0.70), p(0.50, 0.88)], thin);
            painter.line_segment([p(0.12, 0.50), p(0.30, 0.50)], thin);
            painter.line_segment([p(0.70, 0.50), p(0.88, 0.50)], thin);
        }

        Icon::Height | Icon::HeightMap | Icon::PresetMountains => {
            // Twin mountain peaks.
            painter.add(Shape::line(
                vec![
                    p(0.08, 0.80),
                    p(0.36, 0.24),
                    p(0.56, 0.62),
                    p(0.70, 0.38),
                    p(0.92, 0.80),
                ],
                stroke,
            ));
            painter.line_segment([p(0.08, 0.80), p(0.92, 0.80)], thin);
        }

        Icon::PresetIslands => {
            // Small island rising from a wavy sea line.
            let island = vec![p(0.24, 0.64), p(0.48, 0.32), p(0.76, 0.64)];
            painter.add(Shape::convex_polygon(island, color, Stroke::NONE));
            let wave: Vec<Pos2> = (0..=10)
                .map(|i| {
                    let t = i as f32 / 10.0;
                    p(
                        0.10 + t * 0.80,
                        0.74 - 0.06 * (t * std::f32::consts::TAU).sin(),
                    )
                })
                .collect();
            painter.add(Shape::line(wave, thin));
        }

        Icon::PresetContinent => {
            // Folded map outline.
            painter.add(Shape::line(
                vec![
                    p(0.14, 0.26),
                    p(0.38, 0.18),
                    p(0.62, 0.26),
                    p(0.86, 0.18),
                    p(0.86, 0.74),
                    p(0.62, 0.82),
                    p(0.38, 0.74),
                    p(0.14, 0.82),
                    p(0.14, 0.26),
                ],
                thin,
            ));
            painter.line_segment([p(0.38, 0.18), p(0.38, 0.74)], thin);
            painter.line_segment([p(0.62, 0.26), p(0.62, 0.82)], thin);
        }

        Icon::PresetFlat => {
            // Flat plateau horizon.
            painter.line_segment([p(0.12, 0.62), p(0.88, 0.62)], stroke);
            painter.line_segment([p(0.22, 0.76), p(0.78, 0.76)], thin);
        }

        Icon::OutsideOcean => {
            for base_y in [0.38_f32, 0.64_f32] {
                let pts: Vec<Pos2> = (0..=12)
                    .map(|i| {
                        let t = i as f32 / 12.0;
                        p(
                            0.10 + t * 0.80,
                            base_y - 0.08 * (t * std::f32::consts::TAU).sin(),
                        )
                    })
                    .collect();
                painter.add(Shape::line(pts, thin));
            }
        }

        Icon::Info => {
            painter.circle_stroke(p(0.50, 0.50), s * 0.40, thin);
            painter.circle_filled(p(0.50, 0.32), (s * 0.07).max(1.2), color);
            painter.line_segment([p(0.50, 0.46), p(0.50, 0.72)], stroke);
        }

        Icon::Success => {
            painter.add(Shape::line(
                vec![p(0.18, 0.52), p(0.42, 0.76), p(0.84, 0.26)],
                stroke,
            ));
        }

        Icon::Warning => {
            painter.add(Shape::line(
                vec![p(0.50, 0.14), p(0.88, 0.82), p(0.12, 0.82), p(0.50, 0.14)],
                thin,
            ));
            painter.line_segment([p(0.50, 0.36), p(0.50, 0.58)], stroke);
            painter.circle_filled(p(0.50, 0.70), (s * 0.065).max(1.2), color);
        }

        Icon::Edit => {
            // Angled pencil from top-right down to bottom-left tip.
            painter.line_segment([p(0.76, 0.24), p(0.32, 0.68)], stroke);
            let tip = vec![p(0.32, 0.68), p(0.20, 0.80), p(0.38, 0.74)];
            painter.add(Shape::convex_polygon(tip, color, Stroke::NONE));
            painter.line_segment([p(0.64, 0.18), p(0.82, 0.36)], thin);
        }

        Icon::Close => {
            painter.line_segment([p(0.24, 0.24), p(0.76, 0.76)], stroke);
            painter.line_segment([p(0.76, 0.24), p(0.24, 0.76)], stroke);
        }
    }
}

/// Allocates a square slot and draws `icon` inline.
pub fn draw_inline(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if ui.is_rect_visible(rect) {
        paint(ui.painter(), rect, icon, color);
    }
    response
}

/// A standard rounded button with a vector icon on the left and a text label.
pub fn icon_button(ui: &mut Ui, icon: Icon, label: &str, selected: bool) -> Response {
    let font = FontId::proportional(14.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, Color32::WHITE);
    let icon_size = 15.0;
    let gap = 7.0;
    let pad = ui.spacing().button_padding;
    let width = pad.x * 2.0 + icon_size + gap + galley.size().x;
    let height = ui
        .spacing()
        .interact_size
        .y
        .max(galley.size().y + pad.y * 2.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        let (fill, stroke, fg) = button_colors(ui, &response, selected, enabled);
        ui.painter().rect(rect, Rounding::same(8.0), fill, stroke);
        let icon_rect = Rect::from_center_size(
            pos2(rect.left() + pad.x + icon_size * 0.5, rect.center().y),
            Vec2::splat(icon_size),
        );
        paint(
            ui.painter(),
            icon_rect,
            icon,
            if selected && enabled {
                theme::ACCENT
            } else {
                fg
            },
        );
        ui.painter().text(
            pos2(icon_rect.right() + gap, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(14.0),
            fg,
        );
    }
    if ui.is_enabled() {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// The emerald primary call-to-action button with a vector icon.
pub fn primary_icon_button(ui: &mut Ui, icon: Icon, label: &str) -> Response {
    let font = FontId::proportional(14.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, theme::BG);
    let icon_size = 15.0;
    let gap = 7.0;
    let pad = ui.spacing().button_padding;
    let width = pad.x * 2.0 + icon_size + gap + galley.size().x;
    let height = ui
        .spacing()
        .interact_size
        .y
        .max(galley.size().y + pad.y * 2.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        let fill = if !enabled {
            theme::ACCENT.gamma_multiply(0.35)
        } else if response.is_pointer_button_down_on() {
            theme::ACCENT.gamma_multiply(0.85)
        } else if response.hovered() {
            Color32::from_rgb(0x46, 0xdf, 0xa8)
        } else {
            theme::ACCENT
        };
        let fg = if enabled {
            theme::BG
        } else {
            theme::BG.gamma_multiply(0.6)
        };
        ui.painter().rect_filled(rect, Rounding::same(8.0), fill);
        let icon_rect = Rect::from_center_size(
            pos2(rect.left() + pad.x + icon_size * 0.5, rect.center().y),
            Vec2::splat(icon_size),
        );
        paint(ui.painter(), icon_rect, icon, fg);
        // Slightly bold primary label via egui RichText galley.
        let text = egui::RichText::new(label).strong().color(fg);
        let layout = egui::WidgetText::from(text).into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Button,
        );
        let text_pos = pos2(
            icon_rect.right() + gap,
            rect.center().y - layout.size().y * 0.5,
        );
        ui.painter().galley(text_pos, layout, fg);
    }
    if ui.is_enabled() {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// An icon-only square/rectangular button (tool palette, undo/redo, zoom HUD).
pub fn square_icon_button(
    ui: &mut Ui,
    icon: Icon,
    icon_size: f32,
    button_size: Vec2,
    rounding: f32,
    selected: bool,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(button_size, Sense::click());
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        let (fill, stroke, fg) = button_colors(ui, &response, selected, enabled);
        ui.painter()
            .rect(rect, Rounding::same(rounding), fill, stroke);
        let icon_color = if selected && enabled {
            theme::ACCENT
        } else {
            fg
        };
        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(icon_size));
        paint(ui.painter(), icon_rect, icon, icon_color);
    }
    if ui.is_enabled() {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Selectable pill/row with a vector icon and text label.
pub fn icon_selectable(
    ui: &mut Ui,
    selected: bool,
    icon: Icon,
    icon_color: Option<Color32>,
    label: &str,
) -> Response {
    let font = FontId::proportional(13.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), theme::TEXT);
    let icon_size = 14.0;
    let gap = 7.0;
    let pad_x = 8.0;
    let width = pad_x * 2.0 + icon_size + gap + galley.size().x;
    let height = 26.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        if selected {
            ui.painter().rect(
                rect,
                Rounding::same(7.0),
                theme::ACCENT_DIM,
                Stroke::new(1.0_f32, theme::ACCENT),
            );
        } else if response.hovered() && enabled {
            ui.painter()
                .rect_filled(rect, Rounding::same(7.0), theme::SURFACE_HOVER);
        }
        let fg = if !enabled {
            theme::MUTED.gamma_multiply(0.55)
        } else if selected || response.hovered() {
            Color32::WHITE
        } else {
            theme::TEXT
        };
        let ic = match icon_color {
            Some(c) if enabled => c,
            Some(c) => c.gamma_multiply(0.45),
            None if selected && enabled => theme::ACCENT,
            None => fg,
        };
        let icon_rect = Rect::from_center_size(
            pos2(rect.left() + pad_x + icon_size * 0.5, rect.center().y),
            Vec2::splat(icon_size),
        );
        paint(ui.painter(), icon_rect, icon, ic);
        ui.painter().text(
            pos2(icon_rect.right() + gap, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            fg,
        );
    }
    if ui.is_enabled() {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Full-width selectable row with a vector icon and clipped text label, suitable
/// for narrow sidebar lists.
pub fn icon_selectable_row(
    ui: &mut Ui,
    selected: bool,
    icon: Icon,
    icon_color: Option<Color32>,
    label: &str,
) -> Response {
    let width = ui.available_width().max(80.0);
    let height = 26.0;
    let icon_size = 14.0;
    let gap = 7.0;
    let pad_x = 8.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        if selected {
            ui.painter().rect(
                rect,
                Rounding::same(7.0),
                theme::ACCENT_DIM,
                Stroke::new(1.0_f32, theme::ACCENT),
            );
        } else if response.hovered() && enabled {
            ui.painter()
                .rect_filled(rect, Rounding::same(7.0), theme::SURFACE_HOVER);
        }
        let fg = if !enabled {
            theme::MUTED.gamma_multiply(0.55)
        } else if selected || response.hovered() {
            Color32::WHITE
        } else {
            theme::TEXT
        };
        let ic = match icon_color {
            Some(c) if enabled => c,
            Some(c) => c.gamma_multiply(0.45),
            None if selected && enabled => theme::ACCENT,
            None => fg,
        };
        let icon_rect = Rect::from_center_size(
            pos2(rect.left() + pad_x + icon_size * 0.5, rect.center().y),
            Vec2::splat(icon_size),
        );
        paint(ui.painter(), icon_rect, icon, ic);
        let text_rect = Rect::from_min_max(
            pos2(icon_rect.right() + gap, rect.top()),
            pos2(
                (rect.right() - 6.0).max(icon_rect.right() + gap),
                rect.bottom(),
            ),
        );
        ui.painter().with_clip_rect(text_rect).text(
            pos2(text_rect.left(), rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.0),
            fg,
        );
    }
    if ui.is_enabled() {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Compact tool button with vector icon above a short label for the left sidebar grid.
pub fn tool_grid_button(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    selected: bool,
    size: Vec2,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        let (fill, stroke, fg) = button_colors(ui, &response, selected, enabled);
        ui.painter().rect(rect, Rounding::same(8.0), fill, stroke);
        let icon_rect = Rect::from_center_size(
            pos2(rect.center().x, rect.top() + rect.height() * 0.36),
            Vec2::splat(17.0),
        );
        paint(
            ui.painter(),
            icon_rect,
            icon,
            if selected && enabled {
                theme::ACCENT
            } else {
                fg
            },
        );
        ui.painter().with_clip_rect(rect.shrink(2.0)).text(
            pos2(rect.center().x, rect.bottom() - 9.5),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(10.5),
            if selected && enabled {
                Color32::WHITE
            } else {
                fg
            },
        );
    }
    if ui.is_enabled() {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Stacked icon-above-label card button used for New World landscape presets.
pub fn preset_card_button(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    selected: bool,
    size: Vec2,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        let (fill, stroke, fg) = button_colors(ui, &response, selected, enabled);
        ui.painter().rect(rect, Rounding::same(8.0), fill, stroke);
        let icon_rect = Rect::from_center_size(
            pos2(rect.center().x, rect.top() + rect.height() * 0.36),
            Vec2::splat(20.0),
        );
        paint(
            ui.painter(),
            icon_rect,
            icon,
            if selected && enabled {
                theme::ACCENT
            } else {
                fg
            },
        );
        ui.painter().text(
            pos2(rect.center().x, rect.bottom() - 14.0),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(13.0),
            fg,
        );
    }
    if ui.is_enabled() {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

fn button_colors(
    ui: &Ui,
    response: &Response,
    selected: bool,
    enabled: bool,
) -> (Color32, Stroke, Color32) {
    let _ = ui;
    if !enabled {
        return (
            theme::PANEL,
            Stroke::new(1.0_f32, theme::BORDER.gamma_multiply(0.6)),
            theme::MUTED.gamma_multiply(0.55),
        );
    }
    if selected || response.is_pointer_button_down_on() {
        (
            theme::ACCENT_DIM,
            Stroke::new(1.0_f32, theme::ACCENT),
            Color32::WHITE,
        )
    } else if response.hovered() {
        (
            theme::CONTROL_HOVER,
            Stroke::new(1.0_f32, Color32::from_rgb(0x3a, 0x41, 0x50)),
            Color32::WHITE,
        )
    } else {
        (
            theme::CONTROL,
            Stroke::new(1.0_f32, theme::BORDER),
            theme::TEXT,
        )
    }
}
