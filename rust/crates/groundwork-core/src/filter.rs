//! WorldPainter-style brush filters restricting editing operations by height,
//! slope, terrain, fluid state, or painted layers.

use crate::dimension::Dimension;
use crate::layers;
use crate::ops::Mask;
use crate::terrain::Terrain;

/// A column material or layer predicate used by [`BrushFilter::only_on`] and
/// [`BrushFilter::except_on`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaterialTarget {
    /// Column whose surface terrain equals the given [`Terrain`].
    Terrain(Terrain),
    /// Column whose ground is at or above its water level (`water_level <= int_height`).
    DryLand,
    /// Column flooded with water (`water_level > int_height` and not lava).
    Water,
    /// Column flooded with lava (`water_level > int_height` and `FloodWithLava` set).
    Lava,
    /// Column where the named layer (case-insensitive id) has a non-default value.
    Layer(&'static str),
}

impl MaterialTarget {
    /// Returns whether the column at `(x, y)` matches this material target.
    pub fn matches(self, dim: &Dimension, x: i32, y: i32) -> bool {
        match self {
            MaterialTarget::Terrain(t) => dim.terrain_at(x, y) == Some(t),
            MaterialTarget::DryLand => match (dim.int_height_at(x, y), dim.water_level_at(x, y)) {
                (Some(h), Some(w)) => w <= h,
                _ => false,
            },
            MaterialTarget::Water => match (dim.int_height_at(x, y), dim.water_level_at(x, y)) {
                (Some(h), Some(w)) => {
                    w > h && dim.layer_value_at(layers::FLOOD_WITH_LAVA, x, y) != Some(1)
                }
                _ => false,
            },
            MaterialTarget::Lava => match (dim.int_height_at(x, y), dim.water_level_at(x, y)) {
                (Some(h), Some(w)) => {
                    w > h && dim.layer_value_at(layers::FLOOD_WITH_LAVA, x, y) == Some(1)
                }
                _ => false,
            },
            MaterialTarget::Layer(id) => {
                if let Some(layer) = layers::find(id) {
                    dim.layer_value_at(layer, x, y)
                        .is_some_and(|v| v != layer.default)
                } else {
                    dim.custom_layer_value_at(id, 0, x, y)
                        .is_some_and(|v| v != 0)
                }
            }
        }
    }
}

/// Per-column filter for brush operations. Every populated condition must hold
/// for a column to be affected.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BrushFilter {
    /// Inclusive minimum block height (`int_height >= y`).
    pub at_or_above: Option<i32>,
    /// Inclusive maximum block height (`int_height <= y`).
    pub at_or_below: Option<i32>,
    /// Inclusive minimum slope in degrees (`slope >= tan(deg)`).
    pub above_slope_deg: Option<f32>,
    /// Inclusive maximum slope in degrees (`slope <= tan(deg)`).
    pub below_slope_deg: Option<f32>,
    /// Only affect columns matching this material target.
    pub only_on: Option<MaterialTarget>,
    /// Skip columns matching this material target.
    pub except_on: Option<MaterialTarget>,
}

impl BrushFilter {
    /// Returns `true` when no filter constraints are active.
    pub fn is_empty(&self) -> bool {
        self.at_or_above.is_none()
            && self.at_or_below.is_none()
            && self.above_slope_deg.is_none()
            && self.below_slope_deg.is_none()
            && self.only_on.is_none()
            && self.except_on.is_none()
    }

    /// Returns `true` if either slope constraint is set.
    pub(crate) fn uses_slope(&self) -> bool {
        self.above_slope_deg.is_some() || self.below_slope_deg.is_some()
    }

    /// Evaluates all configured constraints against column `(x, y)`.
    /// Returns `false` if `(x, y)` has no tile.
    pub fn matches(&self, dim: &Dimension, x: i32, y: i32) -> bool {
        let Some(h) = dim.int_height_at(x, y) else {
            return false;
        };
        if let Some(min_y) = self.at_or_above {
            if h < min_y {
                return false;
            }
        }
        if let Some(max_y) = self.at_or_below {
            if h > max_y {
                return false;
            }
        }
        if self.above_slope_deg.is_some() || self.below_slope_deg.is_some() {
            let Some(slope) = dim.slope_at(x, y) else {
                return false;
            };
            // Compare in degrees via atan in f64 to avoid tan(90°) singularities
            // and float rounding mismatches at exact angles such as 45°.
            let slope_deg = (slope as f64).atan().to_degrees() as f32;
            if let Some(min_deg) = self.above_slope_deg {
                if slope_deg < min_deg {
                    return false;
                }
            }
            if let Some(max_deg) = self.below_slope_deg {
                if slope_deg > max_deg {
                    return false;
                }
            }
        }
        if let Some(target) = self.only_on {
            if !target.matches(dim, x, y) {
                return false;
            }
        }
        if let Some(target) = self.except_on {
            if target.matches(dim, x, y) {
                return false;
            }
        }
        true
    }
}

impl From<Mask> for BrushFilter {
    fn from(mask: Mask) -> Self {
        match mask {
            Mask::All => BrushFilter::default(),
            Mask::DryLand => BrushFilter {
                only_on: Some(MaterialTarget::DryLand),
                ..BrushFilter::default()
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dimension::DimensionKind;
    use crate::tile::TILE_SIZE;

    fn ramp_dim() -> Dimension {
        // 1-tile dimension where height(x, y) = x as f32 (exact 45° slope in x for 1..126).
        let mut d = Dimension::new(DimensionKind::Overworld, -64, 320, 1);
        let t = d.ensure_tile(0, 0);
        for y in 0..TILE_SIZE {
            for x in 0..TILE_SIZE {
                t.set_height(x, y, x as f32);
                t.set_water_level(x, y, -64);
                t.set_terrain(x, y, Terrain::Grass);
            }
        }
        d
    }

    #[test]
    fn empty_filter_matches_existing_columns_only() {
        let d = ramp_dim();
        let f = BrushFilter::default();
        assert!(f.is_empty());
        assert!(f.matches(&d, 10, 10));
        assert!(!f.matches(&d, -1, 0));
    }

    #[test]
    fn height_bounds_are_inclusive() {
        let d = ramp_dim();
        let f = BrushFilter {
            at_or_above: Some(40),
            at_or_below: Some(60),
            ..Default::default()
        };
        assert!(!f.is_empty());
        assert!(!f.matches(&d, 39, 5));
        assert!(f.matches(&d, 40, 5));
        assert!(f.matches(&d, 50, 5));
        assert!(f.matches(&d, 60, 5));
        assert!(!f.matches(&d, 61, 5));
    }

    #[test]
    fn slope_bounds_match_exact_and_steep_angles() {
        let mut d = Dimension::new(DimensionKind::Overworld, -64, 320, 1);
        let t = d.ensure_tile(0, 0);
        for y in 0..TILE_SIZE {
            for x in 0..TILE_SIZE {
                // Flat for x < 30, 45° ramp (slope 1.0) for 30..70, steep 2:1 (~63.4°) for >= 70.
                let h = if x < 30 {
                    50.0
                } else if x < 70 {
                    50.0 + (x - 30) as f32
                } else {
                    90.0 + ((x - 70) * 2) as f32
                };
                t.set_height(x, y, h);
            }
        }

        let flat_only = BrushFilter {
            below_slope_deg: Some(0.0),
            ..Default::default()
        };
        assert!(flat_only.matches(&d, 10, 10));
        assert!(!flat_only.matches(&d, 50, 10));

        let exact_45_above = BrushFilter {
            above_slope_deg: Some(45.0),
            ..Default::default()
        };
        assert!(!exact_45_above.matches(&d, 10, 10));
        assert!(exact_45_above.matches(&d, 50, 10));
        assert!(exact_45_above.matches(&d, 90, 10));

        let exact_45_below = BrushFilter {
            below_slope_deg: Some(45.0),
            ..Default::default()
        };
        assert!(exact_45_below.matches(&d, 10, 10));
        assert!(exact_45_below.matches(&d, 50, 10));
        assert!(!exact_45_below.matches(&d, 90, 10));

        let mid_band = BrushFilter {
            above_slope_deg: Some(30.0),
            below_slope_deg: Some(50.0),
            ..Default::default()
        };
        assert!(!mid_band.matches(&d, 10, 10));
        assert!(mid_band.matches(&d, 50, 10));
        assert!(!mid_band.matches(&d, 90, 10));

        let vertical = BrushFilter {
            above_slope_deg: Some(90.0),
            ..Default::default()
        };
        assert!(!vertical.matches(&d, 90, 10));
    }

    #[test]
    fn material_targets_terrain_fluids_and_layers() {
        let mut d = ramp_dim();
        // (10, 10): dry Grass
        // (20, 10): dry Sand
        d.set_terrain_at(20, 10, Terrain::Sand);
        // (30, 10): Water (water_level 50 > height 30)
        d.set_water_level_at(30, 10, 50);
        // (40, 10): Lava (water_level 60 > height 40, FloodWithLava = 1)
        d.set_water_level_at(40, 10, 60);
        d.set_layer_value_at(layers::FLOOD_WITH_LAVA, 40, 10, 1);
        // (50, 10): dry Grass with Frost and Deciduous and custom Biome
        d.set_layer_value_at(layers::FROST, 50, 10, 1);
        d.set_layer_value_at(layers::DECIDUOUS, 50, 10, 8);
        d.set_layer_value_at(layers::BIOME, 50, 10, 2);

        assert!(MaterialTarget::Terrain(Terrain::Grass).matches(&d, 10, 10));
        assert!(!MaterialTarget::Terrain(Terrain::Sand).matches(&d, 10, 10));
        assert!(MaterialTarget::Terrain(Terrain::Sand).matches(&d, 20, 10));

        assert!(MaterialTarget::DryLand.matches(&d, 10, 10));
        assert!(!MaterialTarget::DryLand.matches(&d, 30, 10));
        assert!(!MaterialTarget::DryLand.matches(&d, 40, 10));

        assert!(MaterialTarget::Water.matches(&d, 30, 10));
        assert!(!MaterialTarget::Water.matches(&d, 10, 10));
        assert!(!MaterialTarget::Water.matches(&d, 40, 10));

        assert!(MaterialTarget::Lava.matches(&d, 40, 10));
        assert!(!MaterialTarget::Lava.matches(&d, 30, 10));
        assert!(!MaterialTarget::Lava.matches(&d, 10, 10));

        assert!(MaterialTarget::Layer("Frost").matches(&d, 50, 10));
        assert!(MaterialTarget::Layer("frost").matches(&d, 50, 10));
        assert!(!MaterialTarget::Layer("Frost").matches(&d, 10, 10));
        assert!(MaterialTarget::Layer("Deciduous").matches(&d, 50, 10));
        assert!(MaterialTarget::Layer("Biome").matches(&d, 50, 10));
        assert!(!MaterialTarget::Layer("Biome").matches(&d, 10, 10));
        assert!(!MaterialTarget::Layer("NoSuchLayer").matches(&d, 50, 10));

        d.set_layer_value_at(layers::READ_ONLY, 50, 10, 1);
        assert!(MaterialTarget::Layer("ReadOnly").matches(&d, 50, 10));
        assert!(MaterialTarget::Layer("readonly").matches(&d, 50, 10));
        assert!(!MaterialTarget::Layer("ReadOnly").matches(&d, 10, 10));
    }

    #[test]
    fn only_on_except_on_and_from_mask() {
        let mut d = ramp_dim();
        d.set_terrain_at(20, 10, Terrain::Sand);
        d.set_water_level_at(30, 10, 50);

        let f = BrushFilter {
            at_or_above: Some(10),
            only_on: Some(MaterialTarget::DryLand),
            except_on: Some(MaterialTarget::Terrain(Terrain::Sand)),
            ..Default::default()
        };
        assert!(f.matches(&d, 10, 10)); // dry grass, h=10
        assert!(!f.matches(&d, 20, 10)); // excluded sand
        assert!(!f.matches(&d, 30, 10)); // under water
        assert!(!f.matches(&d, 5, 10)); // below height 10

        let from_all = BrushFilter::from(Mask::All);
        assert!(from_all.is_empty());
        let from_dry = BrushFilter::from(Mask::DryLand);
        assert_eq!(from_dry.only_on, Some(MaterialTarget::DryLand));
        assert!(from_dry.matches(&d, 10, 10));
        assert!(!from_dry.matches(&d, 30, 10));
    }
}
