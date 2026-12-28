//! Editing tools and how a brush stroke applies them.

use crate::icons::Icon;
use groundwork_core::erosion::{self, ErosionOptions};
use groundwork_core::layers::DataSize;
use groundwork_core::noise::splitmix64;
use groundwork_core::ops::{self, Falloff, Shape};
use groundwork_core::{
    biomes, layers, BrushFilter, CustomBrush, CustomLayer, Dimension, MaterialTarget, Terrain,
};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Raise,
    Lower,
    Flatten,
    Smooth,
    Erode,
    Terrain,
    Layer,
    Water,
    Spawn,
    CustomLayer,
}

impl Tool {
    pub const ALL: [Tool; 10] = [
        Tool::Raise,
        Tool::Lower,
        Tool::Flatten,
        Tool::Smooth,
        Tool::Erode,
        Tool::Terrain,
        Tool::Layer,
        Tool::Water,
        Tool::Spawn,
        Tool::CustomLayer,
    ];

    pub fn icon(self) -> Icon {
        match self {
            Tool::Raise => Icon::Raise,
            Tool::Lower => Icon::Lower,
            Tool::Flatten => Icon::Flatten,
            Tool::Smooth => Icon::Smooth,
            Tool::Erode => Icon::Erode,
            Tool::Terrain => Icon::Terrain,
            Tool::Layer => Icon::Layer,
            Tool::Water => Icon::Water,
            Tool::Spawn => Icon::Spawn,
            Tool::CustomLayer => Icon::CustomLayer,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Tool::Raise => "Raise",
            Tool::Lower => "Lower",
            Tool::Flatten => "Flatten",
            Tool::Smooth => "Smooth",
            Tool::Erode => "Erode",
            Tool::Terrain => "Paint terrain",
            Tool::Layer => "Paint layer",
            Tool::Water => "Flood",
            Tool::Spawn => "Spawn point",
            Tool::CustomLayer => "Custom layers",
        }
    }

    /// Compact label displayed beneath the icon in the left sidebar tool grid.
    pub fn short_name(self) -> &'static str {
        match self {
            Tool::Raise => "Raise",
            Tool::Lower => "Lower",
            Tool::Flatten => "Flatten",
            Tool::Smooth => "Smooth",
            Tool::Erode => "Erode",
            Tool::Terrain => "Terrain",
            Tool::Layer => "Layer",
            Tool::Water => "Flood",
            Tool::Spawn => "Spawn",
            Tool::CustomLayer => "Custom",
        }
    }

    /// Keyboard shortcut key label (`"1"`–`"9"`, `"0"`).
    pub fn shortcut_label(self) -> &'static str {
        match self {
            Tool::Raise => "1",
            Tool::Lower => "2",
            Tool::Flatten => "3",
            Tool::Smooth => "4",
            Tool::Erode => "5",
            Tool::Terrain => "6",
            Tool::Layer => "7",
            Tool::Water => "8",
            Tool::Spawn => "9",
            Tool::CustomLayer => "0",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Tool::Raise => "Drag to raise terrain. Right-drag lowers.",
            Tool::Lower => "Drag to lower terrain. Right-drag raises.",
            Tool::Flatten => "Drag to level terrain to the height where the stroke started.",
            Tool::Smooth => "Drag to soften bumps and sharp edges.",
            Tool::Erode => "Drag to rain on the terrain: water cuts gullies into slopes and piles soil at their feet.",
            Tool::Terrain => "Drag to paint the selected terrain. Right-click picks the terrain under the cursor.",
            Tool::Layer => "Drag to paint the selected built-in layer. Right-drag erases it.",
            Tool::Water => "Click inside a basin to fill it to the water level. Right-click drains connected water.",
            Tool::Spawn => "Click to set where players spawn.",
            Tool::CustomLayer => "Drag to paint the selected custom layer. Right-drag erases it.",
        }
    }

    pub fn uses_brush(self) -> bool {
        !matches!(self, Tool::Water | Tool::Spawn)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrushShape {
    Round,
    Square,
    /// Round with a ragged, natural outline.
    Organic,
    /// Custom greyscale bitmap brush loaded from a PNG.
    Custom,
}

/// UI-friendly brush filter state so numeric values and material selections
/// persist while individual constraints are toggled on and off.
#[derive(Debug, Clone, PartialEq)]
pub struct BrushFilterState {
    pub elevation: i32,
    pub above_elevation: bool,
    pub below_elevation: bool,
    pub slope_deg: f32,
    pub above_slope: bool,
    pub below_slope: bool,
    pub only_on_enabled: bool,
    pub only_on_target: MaterialTarget,
    pub except_on_enabled: bool,
    pub except_on_target: MaterialTarget,
}

impl Default for BrushFilterState {
    fn default() -> Self {
        BrushFilterState {
            elevation: 62,
            above_elevation: false,
            below_elevation: false,
            slope_deg: 45.0,
            above_slope: false,
            below_slope: false,
            only_on_enabled: false,
            only_on_target: MaterialTarget::DryLand,
            except_on_enabled: false,
            except_on_target: MaterialTarget::Water,
        }
    }
}

impl BrushFilterState {
    /// Enables or disables the `>= elevation` check, clearing `below_elevation`
    /// when turned on so the two remain mutually exclusive.
    pub fn set_above_elevation(&mut self, enabled: bool) {
        self.above_elevation = enabled;
        if enabled {
            self.below_elevation = false;
        }
    }

    /// Enables or disables the `<= elevation` check, clearing `above_elevation`
    /// when turned on so the two remain mutually exclusive.
    pub fn set_below_elevation(&mut self, enabled: bool) {
        self.below_elevation = enabled;
        if enabled {
            self.above_elevation = false;
        }
    }

    /// Enables or disables the `>= slope_deg` check, clearing `below_slope`
    /// when turned on so the two remain mutually exclusive.
    pub fn set_above_slope(&mut self, enabled: bool) {
        self.above_slope = enabled;
        if enabled {
            self.below_slope = false;
        }
    }

    /// Enables or disables the `<= slope_deg` check, clearing `above_slope`
    /// when turned on so the two remain mutually exclusive.
    pub fn set_below_slope(&mut self, enabled: bool) {
        self.below_slope = enabled;
        if enabled {
            self.above_slope = false;
        }
    }

    /// Converts UI state into a core [`BrushFilter`].
    pub fn to_filter(&self) -> BrushFilter {
        let slope = self.slope_deg.clamp(0.0, 89.0);
        BrushFilter {
            at_or_above: self.above_elevation.then_some(self.elevation),
            at_or_below: (!self.above_elevation && self.below_elevation).then_some(self.elevation),
            above_slope_deg: self.above_slope.then_some(slope),
            below_slope_deg: (!self.above_slope && self.below_slope).then_some(slope),
            only_on: self.only_on_enabled.then_some(self.only_on_target),
            except_on: self.except_on_enabled.then_some(self.except_on_target),
        }
    }

    /// Returns `true` when at least one filter constraint is active.
    pub fn is_active(&self) -> bool {
        !self.to_filter().is_empty()
    }

    /// Counts active filter constraint groups (0..=4) for UI badge display.
    pub fn active_count(&self) -> usize {
        let f = self.to_filter();
        usize::from(f.at_or_above.is_some() || f.at_or_below.is_some())
            + usize::from(f.above_slope_deg.is_some() || f.below_slope_deg.is_some())
            + usize::from(f.only_on.is_some())
            + usize::from(f.except_on.is_some())
    }

    /// Disables all active filter toggles while preserving configured values.
    pub fn reset(&mut self) {
        self.above_elevation = false;
        self.below_elevation = false;
        self.above_slope = false;
        self.below_slope = false;
        self.only_on_enabled = false;
        self.except_on_enabled = false;
    }
}

#[derive(Debug, Clone)]
pub struct Brush {
    pub radius: f32,
    pub strength: f32,
    pub falloff: Falloff,
    pub shape: BrushShape,
    /// Selected custom bitmap brush (active when `shape == BrushShape::Custom`).
    pub custom: Option<Arc<CustomBrush>>,
    /// Clockwise rotation in degrees (`0.0..=360.0`) for custom brushes.
    pub rotation_deg: f32,
    /// Per-column mask / filter constraints applied to all brush tools.
    pub filter: BrushFilterState,
}

impl Default for Brush {
    fn default() -> Self {
        Brush {
            radius: 24.0,
            strength: 0.5,
            falloff: Falloff::Smooth,
            shape: BrushShape::Round,
            custom: None,
            rotation_deg: 0.0,
            filter: BrushFilterState::default(),
        }
    }
}

impl Brush {
    /// Builds the core [`Shape`] centred at `(x, y)`, or `None` when `Custom`
    /// is selected without a loaded bitmap brush.
    pub fn shape(&self, x: i32, y: i32) -> Option<Shape> {
        Some(match self.shape {
            BrushShape::Round => Shape::Circle {
                x,
                y,
                radius: self.radius,
            },
            BrushShape::Square => Shape::Square {
                x,
                y,
                radius: self.radius.round() as i32,
            },
            // A fixed seed keeps the outline's noise in place in the world,
            // so successive dabs of a stroke agree.
            BrushShape::Organic => Shape::Organic {
                x,
                y,
                radius: self.radius,
                seed: 0x6f72_6761_6e69,
            },
            BrushShape::Custom => Shape::Custom {
                x,
                y,
                radius: self.radius,
                rotation_deg: self.rotation_deg,
                brush: Arc::clone(self.custom.as_ref()?),
            },
        })
    }

    /// Half-extent in blocks covering all columns this brush can modify.
    fn reach(&self) -> i32 {
        match self.shape {
            BrushShape::Organic => (self.radius * 1.45).ceil() as i32 + 2,
            BrushShape::Custom => {
                let (sin, cos) = self.rotation_deg.to_radians().sin_cos();
                (self.radius * (cos.abs() + sin.abs())).ceil() as i32 + 2
            }
            BrushShape::Round | BrushShape::Square => self.radius.ceil() as i32 + 2,
        }
    }
}

/// Lightweight custom-layer descriptor needed during brush strokes without
/// borrowing `World`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomLayerPaint {
    pub key: String,
    pub data_size: DataSize,
}

impl CustomLayerPaint {
    pub fn from_layer(layer: &CustomLayer) -> Self {
        CustomLayerPaint {
            key: layer.layer_key(),
            data_size: layer.data_size(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PaintSettings {
    pub terrain: Terrain,
    pub terrain_filter: String,
    /// Active built-in layer index in `layers::ALL` for [`Tool::Layer`].
    pub built_in_layer: usize,
    /// Active custom layer identifier for [`Tool::CustomLayer`].
    pub custom_layer_id: Option<String>,
    pub biome: u8,
    pub biome_filter: String,
    pub water_level: i32,
    pub lava: bool,
    /// Strength for 0–15 layers (forests, ores, caverns, custom objects/plants/ores).
    pub layer_strength: u8,
}

impl Default for PaintSettings {
    fn default() -> Self {
        PaintSettings {
            terrain: Terrain::Sand,
            terrain_filter: String::new(),
            built_in_layer: 0,
            custom_layer_id: None,
            biome: 1,
            biome_filter: String::new(),
            water_level: 62,
            lava: false,
            layer_strength: 8,
        }
    }
}

impl PaintSettings {
    pub fn built_in_layer_def(&self) -> Option<&'static layers::LayerDef> {
        layers::ALL.get(self.built_in_layer).copied()
    }
}

/// Per-stroke state, reset when the mouse button is released.
#[derive(Debug, Default)]
pub struct StrokeState {
    pub flatten_target: Option<f32>,
    pub smooth_budget: f32,
    /// Frames of erosion so far, so each frame's rain falls differently.
    pub erode_frames: u64,
}

/// Applies one frame of a brush tool. `inverse` is the right mouse button.
/// Returns the block area that changed, if any.
#[allow(clippy::too_many_arguments)]
pub fn apply(
    tool: Tool,
    dim: &mut Dimension,
    x: i32,
    y: i32,
    dt: f32,
    inverse: bool,
    brush: &Brush,
    paint: &PaintSettings,
    active_custom_layer: Option<&CustomLayerPaint>,
    stroke: &mut StrokeState,
) -> Option<(i32, i32, i32, i32)> {
    let shape = brush.shape(x, y)?;
    let filter = brush.filter.to_filter();
    let r = brush.reach();
    let area = Some((x - r, y - r, x + r, y + r));
    match tool {
        Tool::Raise | Tool::Lower => {
            let sign = if (tool == Tool::Lower) != inverse {
                -1.0
            } else {
                1.0
            };
            // Up to 60 blocks per second at full strength.
            let amount = sign * brush.strength.powi(2) * 60.0 * dt;
            (ops::raise_lower_filtered(dim, &shape, brush.falloff, amount, &filter) > 0)
                .then_some(())?;
            area
        }
        Tool::Flatten => {
            let target = match stroke.flatten_target {
                Some(t) => t,
                None => {
                    let t = dim.height_at(x, y)?;
                    stroke.flatten_target = Some(t);
                    t
                }
            };
            (ops::flatten_filtered(dim, &shape, brush.falloff, Some(target), &filter) > 0)
                .then_some(())?;
            area
        }
        Tool::Smooth => {
            stroke.smooth_budget += brush.strength * 30.0 * dt;
            let mut changed = false;
            while stroke.smooth_budget >= 1.0 {
                stroke.smooth_budget -= 1.0;
                changed |= ops::smooth_filtered(dim, &shape, brush.falloff, 1, &filter) > 0;
            }
            changed.then_some(())?;
            area
        }
        Tool::Erode => {
            stroke.erode_frames += 1;
            let opts = ErosionOptions {
                // Two drops per column per second at full power.
                droplets: brush.strength * 2.0 * dt,
                seed: splitmix64(
                    dim.seed ^ stroke.erode_frames ^ ((x as u32 as u64) << 32 | y as u32 as u64),
                ),
                threads: None,
            };
            (erosion::erode_shape_filtered(dim, &shape, brush.falloff, &opts, &filter) > 0)
                .then_some(())?;
            // Account for organic/rotated reach plus droplet travel margin.
            let r = r.max((brush.radius * 1.45).ceil() as i32) + 6;
            Some((x - r, y - r, x + r, y + r))
        }
        Tool::Terrain => {
            (ops::paint_terrain_filtered(dim, &shape, brush.falloff, paint.terrain, &filter) > 0)
                .then_some(())?;
            area
        }
        Tool::Layer => {
            let layer = paint.built_in_layer_def()?;
            let value = match (inverse, layer.id == layers::BIOME.id) {
                (true, true) => biomes::BIOME_AUTO,
                (true, false) => 0,
                (false, true) => paint.biome,
                (false, false) if layer.size == DataSize::Nibble => paint.layer_strength,
                (false, false) => layer.size.max_value(),
            };
            // Biomes paint as solid areas: dithered edges would scatter odd
            // biome cells along every border.
            let falloff = if layer.id == layers::BIOME.id {
                ops::Falloff::Constant
            } else {
                brush.falloff
            };
            (ops::paint_layer_filtered(dim, &shape, falloff, layer, value, &filter) > 0)
                .then_some(())?;
            area
        }
        Tool::CustomLayer => {
            let custom = active_custom_layer?;
            let value = if inverse {
                0
            } else {
                match custom.data_size {
                    DataSize::Bit => 1,
                    DataSize::Nibble => paint.layer_strength.clamp(1, 15),
                    DataSize::Byte => paint.layer_strength,
                }
            };
            (ops::paint_custom_layer_filtered(
                dim,
                &shape,
                brush.falloff,
                &custom.key,
                custom.data_size,
                0,
                value,
                &filter,
            ) > 0)
                .then_some(())?;
            area
        }
        Tool::Water | Tool::Spawn => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use groundwork_core::generate::{generate, GenerateOptions};
    use groundwork_core::render::column_biome;

    #[test]
    fn painting_a_biome_changes_it() {
        let mut dim = generate(&GenerateOptions {
            width_tiles: 1,
            length_tiles: 1,
            ..Default::default()
        })
        .unwrap();
        let cherry = biomes::find("cherry_grove").unwrap();
        let paint = PaintSettings {
            built_in_layer: layers::ALL
                .iter()
                .position(|l| l.id == layers::BIOME.id)
                .unwrap(),
            biome: cherry,
            ..PaintSettings::default()
        };
        let brush = Brush::default();
        let mut stroke = StrokeState::default();
        let area = apply(
            Tool::Layer,
            &mut dim,
            64,
            64,
            0.016,
            false,
            &brush,
            &paint,
            None,
            &mut stroke,
        );
        assert!(area.is_some(), "the stroke reported no change");
        assert_eq!(column_biome(&dim, 64, 64), Some(cherry));
    }

    #[test]
    fn filter_state_height_is_mutually_exclusive_and_persists_value() {
        let mut state = BrushFilterState {
            elevation: 84,
            ..Default::default()
        };
        assert_eq!(state.to_filter(), BrushFilter::default());
        assert!(!state.is_active());
        assert_eq!(state.active_count(), 0);

        state.set_above_elevation(true);
        assert!(state.above_elevation);
        assert!(!state.below_elevation);
        assert_eq!(state.to_filter().at_or_above, Some(84));
        assert_eq!(state.to_filter().at_or_below, None);
        assert_eq!(state.active_count(), 1);

        // Checking Below unchecks Above while keeping elevation = 84.
        state.set_below_elevation(true);
        assert!(!state.above_elevation);
        assert!(state.below_elevation);
        assert_eq!(state.elevation, 84);
        assert_eq!(state.to_filter().at_or_above, None);
        assert_eq!(state.to_filter().at_or_below, Some(84));

        // Unchecking Below disables height filtering while keeping elevation = 84.
        state.set_below_elevation(false);
        assert!(!state.above_elevation);
        assert!(!state.below_elevation);
        assert_eq!(state.elevation, 84);
        assert!(state.to_filter().is_empty());
    }

    #[test]
    fn filter_state_slope_is_mutually_exclusive_and_clamped() {
        let mut state = BrushFilterState {
            slope_deg: 35.5,
            ..Default::default()
        };
        state.set_above_slope(true);
        assert_eq!(state.to_filter().above_slope_deg, Some(35.5));
        assert_eq!(state.to_filter().below_slope_deg, None);

        state.set_below_slope(true);
        assert!(!state.above_slope);
        assert!(state.below_slope);
        assert_eq!(state.to_filter().above_slope_deg, None);
        assert_eq!(state.to_filter().below_slope_deg, Some(35.5));

        state.slope_deg = 120.0;
        assert_eq!(state.to_filter().below_slope_deg, Some(89.0));

        state.set_below_slope(false);
        assert!(state.to_filter().is_empty());
    }

    #[test]
    fn filter_state_only_on_and_except_on_are_independent() {
        let mut state = BrushFilterState {
            only_on_enabled: true,
            only_on_target: MaterialTarget::DryLand,
            except_on_enabled: true,
            except_on_target: MaterialTarget::Layer(layers::FROST.id),
            ..Default::default()
        };
        let filter = state.to_filter();
        assert_eq!(filter.only_on, Some(MaterialTarget::DryLand));
        assert_eq!(filter.except_on, Some(MaterialTarget::Layer("Frost")));
        assert!(state.is_active());
        assert_eq!(state.active_count(), 2);

        // Switching to a specific terrain and resetting disables all toggles while keeping targets.
        state.only_on_target = MaterialTarget::Terrain(Terrain::Grass);
        state.set_above_elevation(true);
        state.set_above_slope(true);
        assert_eq!(state.active_count(), 4);

        state.reset();
        assert!(!state.is_active());
        assert_eq!(state.active_count(), 0);
        assert!(state.to_filter().is_empty());
        assert_eq!(
            state.only_on_target,
            MaterialTarget::Terrain(Terrain::Grass)
        );
        assert_eq!(state.except_on_target, MaterialTarget::Layer("Frost"));
    }

    #[test]
    fn filtered_terrain_tool_respects_brush_filter() {
        let mut dim = Dimension::new(groundwork_core::DimensionKind::Overworld, -64, 320, 1);
        let tile = dim.ensure_tile(0, 0);
        for y in 0..groundwork_core::TILE_SIZE {
            for x in 0..groundwork_core::TILE_SIZE {
                tile.set_height(x, y, if x < 64 { 50.0 } else { 80.0 });
                tile.set_water_level(x, y, 40);
                tile.set_terrain(x, y, Terrain::Grass);
            }
        }
        let mut brush = Brush {
            radius: 10.0,
            falloff: Falloff::Constant,
            ..Default::default()
        };
        brush.filter.elevation = 70;
        brush.filter.set_above_elevation(true);

        let paint = PaintSettings {
            terrain: Terrain::Sand,
            ..Default::default()
        };
        let mut stroke = StrokeState::default();
        let area = apply(
            Tool::Terrain,
            &mut dim,
            64,
            64,
            0.016,
            false,
            &brush,
            &paint,
            None,
            &mut stroke,
        );
        assert!(area.is_some());
        assert_eq!(dim.terrain_at(60, 64), Some(Terrain::Grass));
        assert_eq!(dim.terrain_at(68, 64), Some(Terrain::Sand));
    }

    #[test]
    fn custom_brush_without_loaded_bitmap_is_noop() {
        let mut dim = Dimension::new(groundwork_core::DimensionKind::Overworld, -64, 320, 1);
        dim.ensure_tile(0, 0);
        let brush = Brush {
            shape: BrushShape::Custom,
            custom: None,
            ..Default::default()
        };
        let paint = PaintSettings::default();
        let mut stroke = StrokeState::default();
        assert!(apply(
            Tool::Raise,
            &mut dim,
            64,
            64,
            0.05,
            false,
            &brush,
            &paint,
            None,
            &mut stroke,
        )
        .is_none());
    }

    #[test]
    fn painting_and_erasing_custom_layers_via_tools_apply() {
        use groundwork_core::layers::OverlayPattern;
        use groundwork_core::{CustomObjectLayer, EdgeShape, GroundCoverLayer, MixedMaterial};

        let mut dim = Dimension::new(groundwork_core::DimensionKind::Overworld, -64, 320, 1);
        let tile = dim.ensure_tile(0, 0);
        for y in 0..groundwork_core::TILE_SIZE {
            for x in 0..groundwork_core::TILE_SIZE {
                tile.set_height(x, y, 64.0);
                tile.set_water_level(x, y, 62);
            }
        }

        let brush = Brush {
            radius: 6.0,
            falloff: Falloff::Constant,
            ..Default::default()
        };
        let mut stroke = StrokeState::default();

        // Nibble custom layer (Objects): paints layer_strength, right-drag erases to 0.
        let obj_layer = CustomLayer::Objects(CustomObjectLayer {
            id: "ruins".into(),
            name: "Ruins".into(),
            colour: [0xcc, 0x88, 0x44],
            pattern: OverlayPattern::Stipple,
            objects: Vec::new(),
            sparsity: groundwork_core::custom::DEFAULT_OBJECT_SPARSITY,
        });
        let obj_paint_ref = CustomLayerPaint::from_layer(&obj_layer);
        let paint_obj = PaintSettings {
            custom_layer_id: Some("ruins".into()),
            layer_strength: 11,
            ..Default::default()
        };

        assert!(apply(
            Tool::CustomLayer,
            &mut dim,
            64,
            64,
            0.016,
            false,
            &brush,
            &paint_obj,
            Some(&obj_paint_ref),
            &mut stroke,
        )
        .is_some());
        assert_eq!(
            dim.custom_layer_value_at("custom:ruins", 0, 64, 64),
            Some(11)
        );

        assert!(apply(
            Tool::CustomLayer,
            &mut dim,
            64,
            64,
            0.016,
            true,
            &brush,
            &paint_obj,
            Some(&obj_paint_ref),
            &mut stroke,
        )
        .is_some());
        assert_eq!(
            dim.custom_layer_value_at("custom:ruins", 0, 64, 64),
            Some(0)
        );

        // Bit custom layer (GroundCover): paints 1 regardless of layer_strength, right-drag erases to 0.
        let gc_layer = CustomLayer::GroundCover(GroundCoverLayer {
            id: "moss_blanket".into(),
            name: "Moss".into(),
            colour: [0x44, 0xaa, 0x44],
            pattern: OverlayPattern::SolidTint,
            material: MixedMaterial::simple("minecraft:moss_block"),
            thickness: 2,
            edge_shape: EdgeShape::Smooth,
            edge_width: 3,
        });
        let gc_paint_ref = CustomLayerPaint::from_layer(&gc_layer);
        let paint_gc = PaintSettings {
            custom_layer_id: Some("moss_blanket".into()),
            layer_strength: 12,
            ..Default::default()
        };

        assert!(apply(
            Tool::CustomLayer,
            &mut dim,
            32,
            32,
            0.016,
            false,
            &brush,
            &paint_gc,
            Some(&gc_paint_ref),
            &mut stroke,
        )
        .is_some());
        assert_eq!(
            dim.custom_layer_value_at("custom:moss_blanket", 0, 32, 32),
            Some(1)
        );

        assert!(apply(
            Tool::CustomLayer,
            &mut dim,
            32,
            32,
            0.016,
            true,
            &brush,
            &paint_gc,
            Some(&gc_paint_ref),
            &mut stroke,
        )
        .is_some());
        assert_eq!(
            dim.custom_layer_value_at("custom:moss_blanket", 0, 32, 32),
            Some(0)
        );
    }

    #[test]
    fn painting_and_erasing_read_only_layer_and_filtering_on_it() {
        let mut dim = Dimension::new(groundwork_core::DimensionKind::Overworld, -64, 320, 1);
        let tile = dim.ensure_tile(0, 0);
        for y in 0..groundwork_core::TILE_SIZE {
            for x in 0..groundwork_core::TILE_SIZE {
                tile.set_height(x, y, 64.0);
                tile.set_terrain(x, y, Terrain::Grass);
            }
        }

        let ro_idx = layers::ALL
            .iter()
            .position(|l| l.id == layers::READ_ONLY.id)
            .expect("ReadOnly layer should be in layers::ALL");
        let paint_ro = PaintSettings {
            built_in_layer: ro_idx,
            ..Default::default()
        };
        let brush = Brush {
            radius: 4.0,
            falloff: Falloff::Constant,
            ..Default::default()
        };
        let mut stroke = StrokeState::default();

        // Paint ReadOnly on (64, 64).
        assert!(apply(
            Tool::Layer,
            &mut dim,
            64,
            64,
            0.016,
            false,
            &brush,
            &paint_ro,
            None,
            &mut stroke,
        )
        .is_some());
        assert_eq!(dim.layer_value_at(layers::READ_ONLY, 64, 64), Some(1));

        // Using Except-on ReadOnly skips the protected column while painting outside it.
        let mut filtered_brush = Brush {
            radius: 10.0,
            falloff: Falloff::Constant,
            ..Default::default()
        };
        filtered_brush.filter.except_on_enabled = true;
        filtered_brush.filter.except_on_target = MaterialTarget::Layer(layers::READ_ONLY.id);
        let paint_sand = PaintSettings {
            terrain: Terrain::Sand,
            ..Default::default()
        };
        assert!(apply(
            Tool::Terrain,
            &mut dim,
            64,
            64,
            0.016,
            false,
            &filtered_brush,
            &paint_sand,
            None,
            &mut stroke,
        )
        .is_some());
        assert_eq!(dim.terrain_at(64, 64), Some(Terrain::Grass));
        assert_eq!(dim.terrain_at(72, 64), Some(Terrain::Sand));

        // Right-drag clears ReadOnly back to 0.
        assert!(apply(
            Tool::Layer,
            &mut dim,
            64,
            64,
            0.016,
            true,
            &brush,
            &paint_ro,
            None,
            &mut stroke,
        )
        .is_some());
        assert_eq!(dim.layer_value_at(layers::READ_ONLY, 64, 64), Some(0));
    }

    #[test]
    fn custom_layer_tool_paints_and_erases_cave_and_ores_layers() {
        use groundwork_core::{CaveLayer, OresLayer};

        assert_eq!(Tool::ALL.len(), 10);
        assert_eq!(Tool::ALL[9], Tool::CustomLayer);
        assert_eq!(Tool::CustomLayer.icon(), Icon::CustomLayer);
        assert_eq!(Tool::CustomLayer.shortcut_label(), "0");
        assert!(Tool::CustomLayer.uses_brush());

        let mut dim = Dimension::new(groundwork_core::DimensionKind::Overworld, -64, 320, 1);
        let tile = dim.ensure_tile(0, 0);
        for y in 0..groundwork_core::TILE_SIZE {
            for x in 0..groundwork_core::TILE_SIZE {
                tile.set_height(x, y, 64.0);
            }
        }

        let brush = Brush {
            radius: 5.0,
            falloff: Falloff::Constant,
            ..Default::default()
        };
        let mut stroke = StrokeState::default();

        // Cave custom layer (Bit): Tool::CustomLayer paints 1 and right-drag erases to 0.
        let cave = CustomLayer::Cave(CaveLayer::new("grotto", "Grotto"));
        let cave_ref = CustomLayerPaint::from_layer(&cave);
        let paint_cave = PaintSettings {
            custom_layer_id: Some("grotto".into()),
            layer_strength: 12,
            ..Default::default()
        };
        assert!(apply(
            Tool::CustomLayer,
            &mut dim,
            40,
            40,
            0.016,
            false,
            &brush,
            &paint_cave,
            Some(&cave_ref),
            &mut stroke,
        )
        .is_some());
        assert_eq!(
            dim.custom_layer_value_at("custom:grotto", 0, 40, 40),
            Some(1)
        );
        assert!(apply(
            Tool::CustomLayer,
            &mut dim,
            40,
            40,
            0.016,
            true,
            &brush,
            &paint_cave,
            Some(&cave_ref),
            &mut stroke,
        )
        .is_some());
        assert_eq!(
            dim.custom_layer_value_at("custom:grotto", 0, 40, 40),
            Some(0)
        );

        // Ores custom layer (Nibble): Tool::CustomLayer paints layer_strength and right-drag clears.
        let ores = CustomLayer::Ores(OresLayer::new("deep_ores", "Deep Ores"));
        let ores_ref = CustomLayerPaint::from_layer(&ores);
        let paint_ores = PaintSettings {
            custom_layer_id: Some("deep_ores".into()),
            layer_strength: 13,
            ..Default::default()
        };
        assert!(apply(
            Tool::CustomLayer,
            &mut dim,
            80,
            80,
            0.016,
            false,
            &brush,
            &paint_ores,
            Some(&ores_ref),
            &mut stroke,
        )
        .is_some());
        assert_eq!(
            dim.custom_layer_value_at("custom:deep_ores", 0, 80, 80),
            Some(13)
        );
        assert!(apply(
            Tool::CustomLayer,
            &mut dim,
            80,
            80,
            0.016,
            true,
            &brush,
            &paint_ores,
            Some(&ores_ref),
            &mut stroke,
        )
        .is_some());
        assert_eq!(
            dim.custom_layer_value_at("custom:deep_ores", 0, 80, 80),
            Some(0)
        );
    }
}
