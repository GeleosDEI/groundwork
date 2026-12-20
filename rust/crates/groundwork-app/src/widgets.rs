//! Custom pickers with colour swatches and search.

use crate::icons::{self, Icon};
use crate::theme;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Rect, Rounding, Sense, Stroke, Vec2,
};
use groundwork_core::layers::{OverlayPattern, OverlayStyle};
use groundwork_core::render::terrain_colour;
use groundwork_core::terrain::Fidelity;
use groundwork_core::{biomes, Terrain};

fn search_box(ui: &mut egui::Ui, filter: &mut String, hint: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        icons::draw_inline(ui, Icon::Search, 14.0, theme::MUTED);
        ui.add(
            egui::TextEdit::singleline(filter)
                .hint_text(hint)
                .desired_width(ui.available_width()),
        );
    });
}

/// One selectable row: optional swatch, label, trailing note.
fn row(
    ui: &mut egui::Ui,
    selected: bool,
    swatch: Option<Color32>,
    label: &str,
    note: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    let painter = ui.painter();
    if selected {
        painter.rect(
            rect,
            Rounding::same(7.0),
            theme::ACCENT_DIM,
            Stroke::new(1.0f32, theme::ACCENT),
        );
    } else if response.hovered() {
        painter.rect_filled(rect, Rounding::same(7.0), theme::SURFACE_HOVER);
    }
    let mut x = rect.left() + 8.0;
    if let Some(colour) = swatch {
        let sw =
            egui::Rect::from_center_size(egui::pos2(x + 8.0, rect.center().y), vec2(16.0, 16.0));
        painter.rect(
            sw,
            Rounding::same(4.0),
            colour,
            Stroke::new(1.0f32, Color32::from_white_alpha(30)),
        );
        x += 24.0;
    }
    painter.text(
        egui::pos2(x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.5),
        theme::TEXT,
    );
    if !note.is_empty() {
        painter.text(
            egui::pos2(rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            note,
            FontId::proportional(11.0),
            theme::MUTED,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn colour(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

pub fn terrain_picker(
    ui: &mut egui::Ui,
    id: &str,
    selected: &mut Terrain,
    filter: &mut String,
    height: f32,
) {
    search_box(ui, filter, "Search terrain");
    let needle = filter.to_lowercase();
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for info in Terrain::all() {
                if info.fidelity == Fidelity::Custom
                    || (!needle.is_empty() && !info.name.to_lowercase().contains(&needle))
                {
                    continue;
                }
                let note = if info.fidelity == Fidelity::Mixed {
                    "mix"
                } else {
                    ""
                };
                let response = row(
                    ui,
                    *selected == info.terrain,
                    Some(colour(terrain_colour(info.terrain))),
                    info.name,
                    note,
                );
                if response.clicked() {
                    *selected = info.terrain;
                }
            }
        });
}

/// Biome chooser: the current choice up top, then search and every
/// Minecraft biome once under its current name, grouped, with the colour the
/// biome view uses.
pub fn biome_picker(ui: &mut egui::Ui, selected: &mut u8, filter: &mut String) {
    let current = (*selected != biomes::BIOME_AUTO)
        .then(|| biomes::modern_id(*selected))
        .flatten();
    // The selected biome, large.
    egui::Frame::none()
        .fill(theme::BG)
        .rounding(Rounding::same(8.0))
        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                match current {
                    Some(_) => ui.painter().rect(
                        rect,
                        Rounding::same(5.0),
                        colour(biomes::colour(*selected)),
                        Stroke::new(1.0f32, Color32::from_white_alpha(40)),
                    ),
                    None => ui.painter().rect_stroke(
                        rect,
                        Rounding::same(5.0),
                        Stroke::new(1.0f32, theme::MUTED),
                    ),
                };
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let name = current
                        .and_then(|_| biomes::display_name(*selected))
                        .unwrap_or("Automatic");
                    ui.label(egui::RichText::new(name).strong());
                    let detail = current.unwrap_or("chosen from terrain, water and snow");
                    ui.label(egui::RichText::new(detail).small().color(theme::MUTED));
                });
            });
        });
    ui.add_space(4.0);
    search_box(ui, filter, "Search biomes");
    let needle = filter.trim().to_lowercase();
    let is_selected = |e: &biomes::Entry| current == Some(e.minecraft_id);
    // Tall inner list (doubled from 380px to 760px max) with a generous
    // min_scrolled_height so the outer inspector ScrollArea cannot crush it
    // down to a tiny strip on standard 900p/1080p viewports.
    egui::ScrollArea::vertical()
        .id_salt("biomes")
        .min_scrolled_height(420.0)
        .max_height(760.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let auto_matches = needle.is_empty() || "automatic".contains(&needle);
            if auto_matches
                && row(
                    ui,
                    *selected == biomes::BIOME_AUTO,
                    None,
                    "Automatic",
                    "from terrain",
                )
                .clicked()
            {
                *selected = biomes::BIOME_AUTO;
            }
            let matches = |e: &biomes::Entry| {
                needle.is_empty()
                    || e.name.to_lowercase().contains(&needle)
                    || e.minecraft_id.contains(&needle.replace(' ', "_"))
            };
            for category in biomes::Category::ALL {
                let entries: Vec<&biomes::Entry> = biomes::catalogue()
                    .iter()
                    .filter(|e| e.category == category && matches(e))
                    .collect();
                if entries.is_empty() {
                    continue;
                }
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(category.name().to_uppercase())
                        .small()
                        .strong()
                        .color(theme::MUTED),
                );
                for e in entries {
                    if row(
                        ui,
                        is_selected(e),
                        Some(colour(biomes::colour(e.id))),
                        &e.name,
                        "",
                    )
                    .clicked()
                    {
                        *selected = e.id;
                    }
                }
            }
        });
}

/// A row of mutually exclusive pill buttons.
pub fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, options: &[(T, &str)]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let width =
            (ui.available_width() - 4.0 * (options.len() as f32 - 1.0)) / options.len() as f32;
        for &(option, label) in options {
            let button = egui::Button::new(label)
                .selected(*value == option)
                .min_size(vec2(width, 28.0));
            if ui.add(button).clicked() {
                *value = option;
            }
        }
    });
}

/// A row of mutually exclusive pill buttons with procedural vector icons.
pub fn segmented_icons<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    value: &mut T,
    options: &[(T, Icon, &str)],
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let width =
            (ui.available_width() - 4.0 * (options.len() as f32 - 1.0)) / options.len() as f32;
        let font = FontId::proportional(13.0);
        let icon_size = 13.0;
        let gap = 5.0;
        for &(option, icon, label) in options {
            let selected = *value == option;
            let (rect, response) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
            if ui.is_rect_visible(rect) {
                let (fill, stroke, fg) = if selected {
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
                };
                ui.painter().rect(rect, Rounding::same(8.0), fill, stroke);
                let galley = ui
                    .painter()
                    .layout_no_wrap(label.to_owned(), font.clone(), fg);
                let content_w = icon_size + gap + galley.size().x;
                let start_x = rect.center().x - content_w * 0.5;
                let icon_rect = Rect::from_center_size(
                    pos2(start_x + icon_size * 0.5, rect.center().y),
                    Vec2::splat(icon_size),
                );
                icons::paint(
                    ui.painter(),
                    icon_rect,
                    icon,
                    if selected { theme::ACCENT } else { fg },
                );
                ui.painter().text(
                    pos2(icon_rect.right() + gap, rect.center().y),
                    Align2::LEFT_CENTER,
                    label,
                    font.clone(),
                    fg,
                );
            }
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                *value = option;
            }
        }
    });
}

/// Draws a miniature pattern swatch and short legend matching `style` so users
/// can recognise painted non-surface overlays (such as Ores and Caverns) on
/// the Terrain map view.
pub fn overlay_legend(ui: &mut egui::Ui, style: OverlayStyle) {
    let accent = colour(style.colour);
    let label = match style.pattern {
        OverlayPattern::Stipple => "Map overlay: stipple (Terrain view)",
        OverlayPattern::DiagonalHatch => "Map overlay: diagonal hatch (Terrain view)",
        OverlayPattern::CrossHatch => "Map overlay: cross-hatch (Terrain view)",
        OverlayPattern::SolidTint => "Map overlay: colour tint (Terrain view)",
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
        if ui.is_rect_visible(rect) {
            let p = ui.painter();
            let rounding = Rounding::same(4.0);
            // Muted terrain backdrop with the overlay's subtle base wash.
            p.rect_filled(rect, rounding, Color32::from_rgb(0x4b, 0x70, 0x35));
            p.rect_filled(rect, rounding, accent.gamma_multiply(0.28));
            let inset = rect.shrink(2.5);
            let stroke = Stroke::new(1.5_f32, accent);
            match style.pattern {
                OverlayPattern::Stipple => {
                    for (u, v) in [
                        (0.20, 0.22),
                        (0.75, 0.28),
                        (0.45, 0.52),
                        (0.22, 0.78),
                        (0.78, 0.75),
                    ] {
                        p.circle_filled(
                            pos2(
                                inset.left() + u * inset.width(),
                                inset.top() + v * inset.height(),
                            ),
                            1.5,
                            accent,
                        );
                    }
                }
                OverlayPattern::DiagonalHatch => {
                    p.line_segment(
                        [
                            inset.left_top() + vec2(0.0, 5.5),
                            inset.left_top() + vec2(5.5, 0.0),
                        ],
                        stroke,
                    );
                    p.line_segment([inset.left_bottom(), inset.right_top()], stroke);
                    p.line_segment(
                        [
                            inset.right_bottom() - vec2(5.5, 0.0),
                            inset.right_bottom() - vec2(0.0, 5.5),
                        ],
                        stroke,
                    );
                }
                OverlayPattern::CrossHatch => {
                    p.line_segment([inset.left_bottom(), inset.right_top()], stroke);
                    p.line_segment([inset.left_top(), inset.right_bottom()], stroke);
                }
                OverlayPattern::SolidTint => {
                    p.rect_filled(inset, Rounding::same(2.0), accent.gamma_multiply(0.65));
                }
            }
            p.rect_stroke(
                rect,
                rounding,
                Stroke::new(1.0_f32, Color32::from_white_alpha(45)),
            );
        }
        ui.label(egui::RichText::new(label).small().color(theme::TEXT));
    });
}
