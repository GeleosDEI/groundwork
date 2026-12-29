//! Custom pickers with colour swatches and search.

use crate::icons::{self, Icon};
use crate::theme;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Rect, Rounding, Sense, Stroke, Vec2,
};
use groundwork_core::layers::{self, OverlayPattern, OverlayStyle};
use groundwork_core::render::{terrain_colour, terrain_colour_custom};
use groundwork_core::terrain::Fidelity;
use groundwork_core::{biomes, CustomTerrain, MaterialTarget, Terrain};

pub fn search_box(ui: &mut egui::Ui, filter: &mut String, hint: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        icons::draw_inline(ui, Icon::Search, 14.0, theme::MUTED);
        const EDIT_MARGIN: egui::Margin = egui::Margin::symmetric(4.0, 2.0);
        let inner_w = (ui.available_width() - EDIT_MARGIN.sum().x).max(24.0);
        ui.add(
            egui::TextEdit::singleline(filter)
                .hint_text(hint)
                .margin(EDIT_MARGIN)
                .desired_width(inner_w),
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

/// User action triggered from the custom terrains section of [`terrain_picker_with_custom`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerrainPickerAction {
    None,
    NewCustom,
    EditCustom(u8),
}

pub fn terrain_picker(
    ui: &mut egui::Ui,
    id: &str,
    selected: &mut Terrain,
    filter: &mut String,
    height: f32,
) {
    let _ = terrain_picker_with_custom(ui, id, selected, filter, height, &[], false);
}

/// Terrain picker showing user-defined custom terrains (with optional create/edit
/// controls) above the 66 built-in terrains, all searchable together.
pub fn terrain_picker_with_custom(
    ui: &mut egui::Ui,
    id: &str,
    selected: &mut Terrain,
    filter: &mut String,
    height: f32,
    custom_terrains: &[CustomTerrain],
    allow_manage: bool,
) -> TerrainPickerAction {
    let mut action = TerrainPickerAction::None;
    search_box(ui, filter, "Search terrain");
    let needle = filter.trim().to_lowercase();
    let min_h = (height - 40.0).max(160.0).min(height);
    egui::ScrollArea::vertical()
        .id_salt(id)
        .min_scrolled_height(min_h)
        .max_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;

            if allow_manage || !custom_terrains.is_empty() {
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new("CUSTOM TERRAINS")
                        .small()
                        .strong()
                        .color(theme::MUTED),
                );
                let matching_custom: Vec<&CustomTerrain> = custom_terrains
                    .iter()
                    .filter(|ct| {
                        needle.is_empty()
                            || ct.name.to_lowercase().contains(&needle)
                            || ct.material.primary_block().to_lowercase().contains(&needle)
                            || format!("custom {}", ct.slot).contains(&needle)
                    })
                    .collect();

                let list_w = ui.available_width();
                for ct in matching_custom {
                    let Some(terrain) = ct.terrain() else {
                        continue;
                    };
                    let is_selected = *selected == terrain;
                    if allow_manage {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let edit_w = 24.0;
                            let row_w = (list_w - edit_w - 4.0).max(80.0);
                            if custom_terrain_row(
                                ui,
                                row_w,
                                is_selected,
                                colour(ct.colour),
                                &ct.name,
                                &format!("#{}", ct.slot),
                            )
                            .clicked()
                            {
                                *selected = terrain;
                            }
                            if icons::square_icon_button(
                                ui,
                                Icon::Edit,
                                12.0,
                                vec2(edit_w, 26.0),
                                6.0,
                                false,
                            )
                            .on_hover_text(format!("Edit \"{}\"", ct.name))
                            .clicked()
                            {
                                action = TerrainPickerAction::EditCustom(ct.slot);
                            }
                        });
                    } else if row(
                        ui,
                        is_selected,
                        Some(colour(ct.colour)),
                        &ct.name,
                        &format!("#{}", ct.slot),
                    )
                    .clicked()
                    {
                        *selected = terrain;
                    }
                }

                if allow_manage {
                    ui.add_space(3.0);
                    let slots_available = custom_terrains.len() < 96;
                    let btn = ui
                        .add_enabled(
                            slots_available,
                            egui::Button::new("+ New Custom Terrain")
                                .min_size(vec2(ui.available_width(), 26.0)),
                        )
                        .on_hover_text(if slots_available {
                            "Create a custom terrain material (slots 1–96)"
                        } else {
                            "All 96 custom terrain slots are in use"
                        });
                    if btn.clicked() {
                        action = TerrainPickerAction::NewCustom;
                    }
                }

                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("BUILT-IN TERRAINS")
                        .small()
                        .strong()
                        .color(theme::MUTED),
                );
            }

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
    action
}

/// Custom terrain selectable row with a fixed width so an edit icon button sits alongside it.
fn custom_terrain_row(
    ui: &mut egui::Ui,
    width: f32,
    selected: bool,
    swatch: Color32,
    label: &str,
    note: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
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
    let sw = Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), vec2(16.0, 16.0));
    painter.rect(
        sw,
        Rounding::same(4.0),
        swatch,
        Stroke::new(1.0f32, Color32::from_white_alpha(30)),
    );
    let note_w = if note.is_empty() { 0.0 } else { 26.0 };
    let text_rect = Rect::from_min_max(
        pos2(sw.right() + 8.0, rect.top()),
        pos2(
            (rect.right() - 8.0 - note_w).max(sw.right() + 8.0),
            rect.bottom(),
        ),
    );
    painter.with_clip_rect(text_rect).text(
        pos2(text_rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.5),
        theme::TEXT,
    );
    if !note.is_empty() {
        painter.text(
            pos2(rect.right() - 6.0, rect.center().y),
            Align2::RIGHT_CENTER,
            note,
            FontId::proportional(11.0),
            theme::MUTED,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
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

/// Built-in paintable layers exposed in the brush filter material picker.
const FILTER_LAYERS: [(&str, &str, Icon, Color32); 7] = [
    (
        layers::FROST.id,
        "Frost",
        Icon::Frost,
        Color32::from_rgb(0x93, 0xc5, 0xfd),
    ),
    (layers::VOID.id, "Void", Icon::Void, theme::MUTED),
    (
        layers::DECIDUOUS.id,
        "Deciduous",
        Icon::Deciduous,
        Color32::from_rgb(0x4a, 0xde, 0x80),
    ),
    (
        layers::PINE.id,
        "Pine",
        Icon::Pine,
        Color32::from_rgb(0x2d, 0xd4, 0xbf),
    ),
    (
        layers::RESOURCES.id,
        "Resources",
        Icon::Ores,
        Color32::from_rgb(0xff, 0xb4, 0x14),
    ),
    (
        layers::CAVERNS.id,
        "Caverns",
        Icon::Caverns,
        Color32::from_rgb(0xe8, 0x20, 0x76),
    ),
    (
        layers::READ_ONLY.id,
        "Read-Only",
        Icon::Lock,
        Color32::from_rgb(0xc8, 0x1e, 0x1e),
    ),
];

/// Display label for a [`MaterialTarget`], resolving custom terrain names when defined.
pub fn material_target_label(target: MaterialTarget, custom_terrains: &[CustomTerrain]) -> &str {
    match target {
        MaterialTarget::DryLand => "Dry land",
        MaterialTarget::Water => "Water",
        MaterialTarget::Lava => "Lava",
        MaterialTarget::Terrain(t) => {
            if let Some(slot) = t.custom_slot() {
                if let Some(ct) = custom_terrains.iter().find(|c| c.slot == slot) {
                    return ct.name.as_str();
                }
            }
            t.info().name
        }
        MaterialTarget::Layer(id) => FILTER_LAYERS
            .iter()
            .find(|(lid, _, _, _)| lid.eq_ignore_ascii_case(id))
            .map_or(id, |(_, name, _, _)| *name),
    }
}

enum MaterialVisual {
    Swatch(Color32),
    Icon(Icon, Color32),
}

fn material_visual(target: MaterialTarget, custom_terrains: &[CustomTerrain]) -> MaterialVisual {
    match target {
        MaterialTarget::DryLand => MaterialVisual::Icon(Icon::PresetContinent, theme::ACCENT),
        MaterialTarget::Water => {
            MaterialVisual::Icon(Icon::Water, Color32::from_rgb(0x38, 0xbd, 0xf8))
        }
        MaterialTarget::Lava => {
            MaterialVisual::Icon(Icon::Lava, Color32::from_rgb(0xfb, 0x92, 0x3c))
        }
        MaterialTarget::Terrain(t) => {
            MaterialVisual::Swatch(colour(terrain_colour_custom(t, custom_terrains)))
        }
        MaterialTarget::Layer(id) => FILTER_LAYERS
            .iter()
            .find(|(lid, _, _, _)| lid.eq_ignore_ascii_case(id))
            .map_or(
                MaterialVisual::Icon(Icon::Layer, theme::MUTED),
                |(_, _, icon, col)| MaterialVisual::Icon(*icon, *col),
            ),
    }
}

fn paint_material_visual(painter: &egui::Painter, rect: Rect, visual: MaterialVisual) {
    match visual {
        MaterialVisual::Swatch(c) => {
            painter.rect(
                rect,
                Rounding::same(3.5),
                c,
                Stroke::new(1.0_f32, Color32::from_white_alpha(35)),
            );
        }
        MaterialVisual::Icon(icon, c) => {
            icons::paint(painter, rect, icon, c);
        }
    }
}

fn material_row(
    ui: &mut egui::Ui,
    selected: bool,
    target: MaterialTarget,
    custom_terrains: &[CustomTerrain],
) -> egui::Response {
    let label = material_target_label(target, custom_terrains);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    let painter = ui.painter();
    if selected {
        painter.rect(
            rect,
            Rounding::same(6.0),
            theme::ACCENT_DIM,
            Stroke::new(1.0_f32, theme::ACCENT),
        );
    } else if response.hovered() {
        painter.rect_filled(rect, Rounding::same(6.0), theme::SURFACE_HOVER);
    }
    let icon_rect =
        Rect::from_center_size(pos2(rect.left() + 15.0, rect.center().y), vec2(14.0, 14.0));
    paint_material_visual(painter, icon_rect, material_visual(target, custom_terrains));
    painter.text(
        pos2(icon_rect.right() + 7.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.0),
        if selected {
            Color32::WHITE
        } else {
            theme::TEXT
        },
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Compact dropdown trigger + searchable grouped popup for [`MaterialTarget`].
/// Returns `true` when the user chooses a target.
pub fn material_target_picker(
    ui: &mut egui::Ui,
    id_salt: &str,
    selected: &mut MaterialTarget,
    search: &mut String,
    custom_terrains: &[CustomTerrain],
) -> bool {
    let popup_id = ui.make_persistent_id(id_salt);
    let is_open = ui.memory(|m| m.is_popup_open(popup_id));
    let width = ui.available_width().max(110.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let (fill, stroke) = if is_open {
            (theme::CONTROL_HOVER, Stroke::new(1.0_f32, theme::ACCENT))
        } else if response.hovered() {
            (
                theme::CONTROL_HOVER,
                Stroke::new(1.0_f32, Color32::from_rgb(0x3a, 0x41, 0x50)),
            )
        } else {
            (theme::CONTROL, Stroke::new(1.0_f32, theme::BORDER))
        };
        p.rect(rect, Rounding::same(7.0), fill, stroke);

        let icon_rect =
            Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), vec2(13.0, 13.0));
        paint_material_visual(p, icon_rect, material_visual(*selected, custom_terrains));

        // Clip label so long terrain names never collide with the chevron.
        let text_rect = Rect::from_min_max(
            pos2(icon_rect.right() + 6.0, rect.top()),
            pos2(rect.right() - 20.0, rect.bottom()),
        );
        p.with_clip_rect(text_rect).text(
            pos2(text_rect.left(), rect.center().y),
            Align2::LEFT_CENTER,
            material_target_label(*selected, custom_terrains),
            FontId::proportional(13.0),
            theme::TEXT,
        );

        // Subtle dropdown chevron.
        let cx = rect.right() - 11.0;
        let cy = rect.center().y;
        p.add(egui::Shape::line(
            vec![
                pos2(cx - 3.5, cy - 1.5),
                pos2(cx, cy + 2.0),
                pos2(cx + 3.5, cy - 1.5),
            ],
            Stroke::new(1.3_f32, theme::MUTED),
        ));
    }

    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }

    let mut changed = false;
    egui::popup::popup_below_widget(
        ui,
        popup_id,
        &response,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_min_width(232.0);
            ui.set_max_width(248.0);
            search_box(ui, search, "Search material…");
            ui.add_space(4.0);
            let needle = search.trim().to_lowercase();
            let matches = |label: &str, alias: &str| {
                needle.is_empty()
                    || label.to_lowercase().contains(&needle)
                    || (!alias.is_empty() && alias.to_lowercase().contains(&needle))
            };

            egui::ScrollArea::vertical()
                .id_salt((id_salt, "list"))
                .min_scrolled_height(180.0)
                .max_height(280.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;

                    let fluids = [
                        (MaterialTarget::DryLand, "Dry land", "land"),
                        (MaterialTarget::Water, "Water", "fluid"),
                        (MaterialTarget::Lava, "Lava", "fluid"),
                    ];
                    let matching_fluids: Vec<_> = fluids
                        .into_iter()
                        .filter(|(_, label, alias)| matches(label, alias))
                        .collect();
                    if !matching_fluids.is_empty() {
                        ui.label(
                            egui::RichText::new("SURFACE & FLUIDS")
                                .small()
                                .strong()
                                .color(theme::MUTED),
                        );
                        for (target, _, _) in matching_fluids {
                            if material_row(ui, *selected == target, target, custom_terrains)
                                .clicked()
                            {
                                *selected = target;
                                changed = true;
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                        ui.add_space(4.0);
                    }

                    let matching_layers: Vec<_> = FILTER_LAYERS
                        .iter()
                        .filter(|(id, name, _, _)| {
                            let alias = if *id == layers::RESOURCES.id {
                                "ores"
                            } else if *id == layers::READ_ONLY.id {
                                "readonly lock protected"
                            } else {
                                ""
                            };
                            matches(name, alias)
                        })
                        .collect();
                    if !matching_layers.is_empty() {
                        ui.label(
                            egui::RichText::new("LAYERS")
                                .small()
                                .strong()
                                .color(theme::MUTED),
                        );
                        for &&(id, _, _, _) in &matching_layers {
                            let target = MaterialTarget::Layer(id);
                            if material_row(ui, *selected == target, target, custom_terrains)
                                .clicked()
                            {
                                *selected = target;
                                changed = true;
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                        ui.add_space(4.0);
                    }

                    let matching_custom_terrains: Vec<_> = custom_terrains
                        .iter()
                        .filter(|ct| matches(&ct.name, ct.material.primary_block()))
                        .collect();
                    if !matching_custom_terrains.is_empty() {
                        ui.label(
                            egui::RichText::new("CUSTOM TERRAIN")
                                .small()
                                .strong()
                                .color(theme::MUTED),
                        );
                        for ct in matching_custom_terrains {
                            if let Some(terrain) = ct.terrain() {
                                let target = MaterialTarget::Terrain(terrain);
                                if material_row(ui, *selected == target, target, custom_terrains)
                                    .clicked()
                                {
                                    *selected = target;
                                    changed = true;
                                    ui.memory_mut(|m| m.close_popup());
                                }
                            }
                        }
                        ui.add_space(4.0);
                    }

                    let matching_terrains: Vec<_> = Terrain::all()
                        .iter()
                        .filter(|info| {
                            info.fidelity != Fidelity::Custom && matches(info.name, info.id)
                        })
                        .collect();
                    if !matching_terrains.is_empty() {
                        ui.label(
                            egui::RichText::new("TERRAIN")
                                .small()
                                .strong()
                                .color(theme::MUTED),
                        );
                        for info in matching_terrains {
                            let target = MaterialTarget::Terrain(info.terrain);
                            if material_row(ui, *selected == target, target, custom_terrains)
                                .clicked()
                            {
                                *selected = target;
                                changed = true;
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                    }
                });
        },
    );
    changed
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

#[cfg(test)]
mod tests {
    use super::*;
    use groundwork_core::MixedMaterial;

    #[test]
    fn material_target_label_resolves_custom_terrain_names() {
        let custom = vec![CustomTerrain {
            slot: 2,
            name: "Volcanic Basalt".into(),
            colour: [0x33, 0x33, 0x38],
            material: MixedMaterial::simple("minecraft:basalt"),
            default_biome: 1,
        }];
        let t2 = Terrain::from_custom_slot(2).unwrap();
        let t5 = Terrain::from_custom_slot(5).unwrap();
        assert_eq!(
            material_target_label(MaterialTarget::Terrain(t2), &custom),
            "Volcanic Basalt"
        );
        assert_eq!(
            material_target_label(MaterialTarget::Terrain(t5), &custom),
            t5.info().name
        );
        assert_eq!(
            material_target_label(MaterialTarget::DryLand, &custom),
            "Dry land"
        );
        assert_eq!(
            material_target_label(MaterialTarget::Layer(layers::READ_ONLY.id), &custom),
            "Read-Only"
        );
        assert!(FILTER_LAYERS
            .iter()
            .any(|(id, _, icon, _)| *id == layers::READ_ONLY.id && *icon == Icon::Lock));
    }
}
