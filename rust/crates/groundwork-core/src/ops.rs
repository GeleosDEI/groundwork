//! Editing operations. Ports the behaviour of the core GUI tools in
//! `org.pepsoft.worldpainter.operations` (Raise/Lower, Flatten, Smooth,
//! paint terrain / layers, Flood) without the Swing dependencies.
//!
//! Every operation takes a [`Shape`] and a [`Falloff`] and returns the number
//! of columns it touched. Columns without a tile are skipped.

use crate::brush::CustomBrush;
use crate::dimension::Dimension;
pub use crate::filter::{BrushFilter, MaterialTarget};
use crate::layers::{self, DataSize, LayerDef};
use crate::noise::hash01;
use crate::terrain::Terrain;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Circle {
        x: i32,
        y: i32,
        radius: f32,
    },
    Square {
        x: i32,
        y: i32,
        radius: i32,
    },
    /// A circle with a ragged, natural outline: the edge is pushed in and
    /// out by noise fixed in world space, so overlapping dabs agree.
    Organic {
        x: i32,
        y: i32,
        radius: f32,
        seed: u64,
    },
    /// Inclusive corners.
    Rect {
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
    },
    /// A custom greyscale bitmap brush; its pixel intensities define strength
    /// directly rather than being attenuated again by `falloff`.
    Custom {
        x: i32,
        y: i32,
        radius: f32,
        rotation_deg: f32,
        brush: Arc<CustomBrush>,
    },
}

/// How strongly a brush applies away from its centre (Java `BrushShape` +
/// `Brush` intensity curves).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Falloff {
    /// Full strength everywhere.
    Constant,
    /// Linear ramp from 1 at the centre to 0 at the edge.
    Linear,
    /// Cosine ramp: flat top, smooth edges.
    Smooth,
    /// Quadratic: strong centre, quick decay.
    Spike,
}

impl Falloff {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "constant" | "flat" | "none" => Falloff::Constant,
            "linear" => Falloff::Linear,
            "smooth" | "cosine" => Falloff::Smooth,
            "spike" => Falloff::Spike,
            _ => return None,
        })
    }

    fn apply(self, d: f32) -> f32 {
        let d = d.clamp(0.0, 1.0);
        match self {
            Falloff::Constant => 1.0,
            Falloff::Linear => 1.0 - d,
            Falloff::Smooth => 0.5 + 0.5 * (d * std::f32::consts::PI).cos(),
            Falloff::Spike => (1.0 - d) * (1.0 - d),
        }
    }
}

impl Shape {
    /// Visits each column with its brush strength (0..=1, never 0).
    pub fn for_each(&self, falloff: Falloff, mut f: impl FnMut(i32, i32, f32)) {
        match self {
            &Shape::Organic { x, y, radius, seed } => {
                let r = radius.max(1.0);
                let noise = crate::noise::PerlinNoise::new(seed);
                // Features about half the radius across, scaled with the brush.
                let scale = (r as f64 / 2.0).max(4.0);
                let reach = (r * 1.45).ceil() as i32;
                for dy in -reach..=reach {
                    for dx in -reach..=reach {
                        let (wx, wy) = (x + dx, y + dy);
                        let warp =
                            noise.fbm(wx as f64 / scale, wy as f64 / scale, 4, 0.5) as f32 * 0.45;
                        let d = ((dx * dx + dy * dy) as f32).sqrt() / r + warp;
                        if d < 1.0 {
                            let s = falloff.apply(d.max(0.0));
                            if s > 0.0 {
                                f(wx, wy, s);
                            }
                        }
                    }
                }
            }
            &Shape::Circle { x, y, radius } => {
                let r = radius.max(0.0);
                let ri = r.ceil() as i32;
                for dy in -ri..=ri {
                    for dx in -ri..=ri {
                        let d = ((dx * dx + dy * dy) as f32).sqrt();
                        if d <= r {
                            let s = if r == 0.0 {
                                1.0
                            } else {
                                falloff.apply(d / (r + 0.5))
                            };
                            if s > 0.0 {
                                f(x + dx, y + dy, s);
                            }
                        }
                    }
                }
            }
            &Shape::Square { x, y, radius } => {
                let r = radius.max(0);
                for dy in -r..=r {
                    for dx in -r..=r {
                        let d = dx.abs().max(dy.abs()) as f32 / (r as f32 + 0.5);
                        let s = falloff.apply(d);
                        if s > 0.0 {
                            f(x + dx, y + dy, s);
                        }
                    }
                }
            }
            &Shape::Rect { x0, y0, x1, y1 } => {
                let (x0, x1) = (x0.min(x1), x0.max(x1));
                let (y0, y1) = (y0.min(y1), y0.max(y1));
                let (cx, cy) = ((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
                let (hw, hh) = ((x1 - x0) as f32 / 2.0 + 0.5, (y1 - y0) as f32 / 2.0 + 0.5);
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let d = ((x as f32 - cx).abs() / hw).max((y as f32 - cy).abs() / hh);
                        let s = falloff.apply(d);
                        if s > 0.0 {
                            f(x, y, s);
                        }
                    }
                }
            }
            Shape::Custom {
                x,
                y,
                radius,
                rotation_deg,
                brush,
            } => {
                let r = radius.max(0.0);
                let reach = rotated_half_extent(r, *rotation_deg);
                for dy in -reach..=reach {
                    for dx in -reach..=reach {
                        let s = brush.sample(dx as f32, dy as f32, r, *rotation_deg);
                        if s > 0.0 {
                            f(*x + dx, *y + dy, s);
                        }
                    }
                }
            }
        }
    }

    pub fn area(&self) -> u64 {
        match self {
            &Shape::Organic { radius, .. } => {
                let d = 2 * (radius.max(1.0) * 1.45).ceil() as u64 + 1;
                d * d
            }
            &Shape::Circle { radius, .. } => {
                let d = 2 * radius.max(0.0).ceil() as u64 + 1;
                d * d
            }
            &Shape::Square { radius, .. } => {
                let d = 2 * radius.max(0) as u64 + 1;
                d * d
            }
            &Shape::Rect { x0, y0, x1, y1 } => {
                ((x1 - x0).unsigned_abs() as u64 + 1) * ((y1 - y0).unsigned_abs() as u64 + 1)
            }
            Shape::Custom {
                radius,
                rotation_deg,
                ..
            } => {
                let reach = rotated_half_extent(radius.max(0.0), *rotation_deg) as u64;
                let d = 2 * reach + 1;
                d * d
            }
        }
    }
}

/// Tight axis-aligned half-extent of a `[-r, r]²` square rotated by `rotation_deg`.
fn rotated_half_extent(radius: f32, rotation_deg: f32) -> i32 {
    let (sin, cos) = rotation_deg.to_radians().sin_cos();
    (radius * (cos.abs() + sin.abs())).ceil() as i32
}

/// Raises (positive `amount`) or lowers terrain by up to `amount` blocks.
pub fn raise_lower(dim: &mut Dimension, shape: Shape, falloff: Falloff, amount: f32) -> usize {
    raise_lower_filtered(dim, &shape, falloff, amount, &BrushFilter::default())
}

/// Raises or lowers terrain on columns accepted by `filter`.
pub fn raise_lower_filtered(
    dim: &mut Dimension,
    shape: &Shape,
    falloff: Falloff,
    amount: f32,
    filter: &BrushFilter,
) -> usize {
    if filter.uses_slope() {
        // Snapshot matching columns before mutating heights so slope checks
        // evaluate the pre-dab terrain consistently regardless of scan order.
        let mut columns = Vec::new();
        shape.for_each(falloff, |x, y, s| {
            if filter.matches(dim, x, y) {
                columns.push((x, y, s));
            }
        });
        for &(x, y, s) in &columns {
            if let Some(h) = dim.height_at(x, y) {
                dim.set_height_at(x, y, h + amount * s);
            }
        }
        return columns.len();
    }
    let empty = filter.is_empty();
    let mut n = 0;
    shape.for_each(falloff, |x, y, s| {
        if empty || filter.matches(dim, x, y) {
            if let Some(h) = dim.height_at(x, y) {
                dim.set_height_at(x, y, h + amount * s);
                n += 1;
            }
        }
    });
    n
}

/// Moves terrain towards `target` (default: the height at the shape's
/// first column / centre). With [`Falloff::Constant`] the area becomes flat.
pub fn flatten(dim: &mut Dimension, shape: Shape, falloff: Falloff, target: Option<f32>) -> usize {
    flatten_filtered(dim, &shape, falloff, target, &BrushFilter::default())
}

/// Moves terrain towards `target` on columns accepted by `filter`.
pub fn flatten_filtered(
    dim: &mut Dimension,
    shape: &Shape,
    falloff: Falloff,
    target: Option<f32>,
    filter: &BrushFilter,
) -> usize {
    let target = match target.or_else(|| {
        let (x, y) = centre(shape);
        dim.height_at(x, y)
    }) {
        Some(t) => t,
        None => return 0,
    };
    if filter.uses_slope() {
        let mut columns = Vec::new();
        shape.for_each(falloff, |x, y, s| {
            if filter.matches(dim, x, y) {
                columns.push((x, y, s));
            }
        });
        for &(x, y, s) in &columns {
            if let Some(h) = dim.height_at(x, y) {
                dim.set_height_at(x, y, h + (target - h) * s);
            }
        }
        return columns.len();
    }
    let empty = filter.is_empty();
    let mut n = 0;
    shape.for_each(falloff, |x, y, s| {
        if empty || filter.matches(dim, x, y) {
            if let Some(h) = dim.height_at(x, y) {
                dim.set_height_at(x, y, h + (target - h) * s);
                n += 1;
            }
        }
    });
    n
}

/// Smooths terrain with repeated 3×3 box blurs blended by brush strength.
pub fn smooth(dim: &mut Dimension, shape: Shape, falloff: Falloff, iterations: u32) -> usize {
    smooth_filtered(dim, &shape, falloff, iterations, &BrushFilter::default())
}

/// Smooths terrain on columns accepted by `filter`.
pub fn smooth_filtered(
    dim: &mut Dimension,
    shape: &Shape,
    falloff: Falloff,
    iterations: u32,
    filter: &BrushFilter,
) -> usize {
    let empty = filter.is_empty();
    let mut columns = Vec::new();
    shape.for_each(falloff, |x, y, s| {
        if dim.contains(x, y) && (empty || filter.matches(dim, x, y)) {
            columns.push((x, y, s));
        }
    });
    for _ in 0..iterations.max(1) {
        let blurred: Vec<f32> = columns
            .iter()
            .map(|&(x, y, _)| {
                let (mut sum, mut count) = (0.0, 0.0);
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        if let Some(h) = dim.height_at(x + dx, y + dy) {
                            sum += h;
                            count += 1.0;
                        }
                    }
                }
                sum / count
            })
            .collect();
        for (&(x, y, s), b) in columns.iter().zip(blurred) {
            let h = dim.height_at(x, y).unwrap();
            dim.set_height_at(x, y, h + (b - h) * s);
        }
    }
    columns.len()
}

/// Dithered painting: partial strength paints a matching fraction of columns,
/// like Java's random-threshold painting but deterministic.
fn dither(seed: u64, x: i32, y: i32, strength: f32) -> bool {
    strength >= 1.0 || hash01(seed, x, y) < strength
}

/// Which columns a paint operation may change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mask {
    #[default]
    All,
    /// Only columns whose ground is above their water level, so painting
    /// land doesn't spill onto the sea floor or lakes.
    DryLand,
}

pub fn paint_terrain(
    dim: &mut Dimension,
    shape: Shape,
    falloff: Falloff,
    terrain: Terrain,
) -> usize {
    paint_terrain_filtered(dim, &shape, falloff, terrain, &BrushFilter::default())
}

pub fn paint_terrain_masked(
    dim: &mut Dimension,
    shape: Shape,
    falloff: Falloff,
    terrain: Terrain,
    mask: Mask,
) -> usize {
    paint_terrain_filtered(dim, &shape, falloff, terrain, &BrushFilter::from(mask))
}

/// Paints `terrain` onto columns inside `shape` that satisfy `filter`.
pub fn paint_terrain_filtered(
    dim: &mut Dimension,
    shape: &Shape,
    falloff: Falloff,
    terrain: Terrain,
    filter: &BrushFilter,
) -> usize {
    let seed = dim.seed ^ 0x7465_7272;
    let empty = filter.is_empty();
    let mut n = 0;
    shape.for_each(falloff, |x, y, s| {
        if dither(seed, x, y, s)
            && (empty || filter.matches(dim, x, y))
            && dim.set_terrain_at(x, y, terrain)
        {
            n += 1;
        }
    });
    n
}

/// Sets a layer value. For bit layers partial strength is dithered; for
/// nibble/byte layers other than Biome the value is scaled by strength.
pub fn paint_layer(
    dim: &mut Dimension,
    shape: Shape,
    falloff: Falloff,
    layer: &LayerDef,
    value: u8,
) -> usize {
    paint_layer_filtered(dim, &shape, falloff, layer, value, &BrushFilter::default())
}

pub fn paint_layer_masked(
    dim: &mut Dimension,
    shape: Shape,
    falloff: Falloff,
    layer: &LayerDef,
    value: u8,
    mask: Mask,
) -> usize {
    paint_layer_filtered(dim, &shape, falloff, layer, value, &BrushFilter::from(mask))
}

/// Sets a layer value on columns inside `shape` that satisfy `filter`.
pub fn paint_layer_filtered(
    dim: &mut Dimension,
    shape: &Shape,
    falloff: Falloff,
    layer: &LayerDef,
    value: u8,
    filter: &BrushFilter,
) -> usize {
    let scaled = layer.size == DataSize::Nibble
        || (layer.size == DataSize::Byte && layer.id != layers::BIOME.id);
    paint_layer_inner(dim, shape, falloff, scaled, value, filter, |d, x, y, v| {
        d.set_layer_value_at(layer, x, y, v)
    })
}

/// Sets a custom layer value (stored under string `key`, e.g. `"custom:<id>"`) on
/// columns inside `shape` that satisfy `filter`.
#[allow(clippy::too_many_arguments)]
pub fn paint_custom_layer_filtered(
    dim: &mut Dimension,
    shape: &Shape,
    falloff: Falloff,
    key: &str,
    data_size: DataSize,
    default: u8,
    value: u8,
    filter: &BrushFilter,
) -> usize {
    let scaled = data_size != DataSize::Bit;
    paint_layer_inner(dim, shape, falloff, scaled, value, filter, |d, x, y, v| {
        d.set_custom_layer_value_at(key, data_size, default, x, y, v)
    })
}

fn paint_layer_inner(
    dim: &mut Dimension,
    shape: &Shape,
    falloff: Falloff,
    scaled: bool,
    value: u8,
    filter: &BrushFilter,
    mut set_value: impl FnMut(&mut Dimension, i32, i32, u8) -> bool,
) -> usize {
    let seed = dim.seed ^ 0x6c61_7965;
    let empty = filter.is_empty();
    let mut n = 0;
    shape.for_each(falloff, |x, y, s| {
        let applied = if scaled {
            Some(((value as f32) * s).round() as u8)
        } else if dither(seed, x, y, s) {
            Some(value)
        } else {
            None
        };
        if let Some(v) = applied.filter(|_| empty || filter.matches(dim, x, y)) {
            if set_value(dim, x, y, v) {
                n += 1;
            }
        }
    });
    n
}

/// Sets the water level of every column in the shape, regardless of terrain.
pub fn set_water_level(dim: &mut Dimension, shape: Shape, level: i32, lava: bool) -> usize {
    set_water_level_filtered(dim, &shape, level, lava, &BrushFilter::default())
}

/// Sets the water level on columns inside `shape` that satisfy `filter`.
pub fn set_water_level_filtered(
    dim: &mut Dimension,
    shape: &Shape,
    level: i32,
    lava: bool,
    filter: &BrushFilter,
) -> usize {
    let empty = filter.is_empty();
    let mut n = 0;
    shape.for_each(Falloff::Constant, |x, y, _| {
        if (empty || filter.matches(dim, x, y)) && dim.set_water_level_at(x, y, level) {
            dim.set_layer_value_at(layers::FLOOD_WITH_LAVA, x, y, lava as u8);
            n += 1;
        }
    });
    n
}

/// Flood fill, like Java's `Flood` operation: starting at (`x`, `y`), raises
/// the water level of every connected column whose terrain is below `level`.
/// With `level` at or below the terrain at the start point this drains the
/// connected body of water instead. Stops after `max_columns` columns.
pub fn flood(
    dim: &mut Dimension,
    x: i32,
    y: i32,
    level: i32,
    lava: bool,
    max_columns: usize,
) -> Result<usize, String> {
    let start_height = dim
        .int_height_at(x, y)
        .ok_or("no tile at the start point")?;
    let start_water = dim.water_level_at(x, y).unwrap();
    let draining = level <= start_height;
    if draining && start_water <= start_height {
        return Err("start point is dry; nothing to drain".into());
    }

    let mut seen = HashSet::new();
    let mut queue = VecDeque::from([(x, y)]);
    let mut changed: HashMap<(i32, i32), ()> = HashMap::new();
    seen.insert((x, y));
    while let Some((cx, cy)) = queue.pop_front() {
        let (Some(h), Some(w)) = (dim.int_height_at(cx, cy), dim.water_level_at(cx, cy)) else {
            continue;
        };
        let include = if draining {
            w > h && w == start_water
        } else {
            h < level && w < level
        };
        if !include {
            continue;
        }
        if changed.len() >= max_columns {
            return Err(format!(
                "flood exceeded {max_columns} columns; is the area enclosed?"
            ));
        }
        changed.insert((cx, cy), ());
        for (nx, ny) in [(cx + 1, cy), (cx - 1, cy), (cx, cy + 1), (cx, cy - 1)] {
            if seen.insert((nx, ny)) {
                queue.push_back((nx, ny));
            }
        }
    }
    let new_level = if draining { dim.min_height } else { level };
    for &(cx, cy) in changed.keys() {
        dim.set_water_level_at(cx, cy, new_level);
        dim.set_layer_value_at(layers::FLOOD_WITH_LAVA, cx, cy, (lava && !draining) as u8);
    }
    Ok(changed.len())
}

fn centre(shape: &Shape) -> (i32, i32) {
    match shape {
        &Shape::Circle { x, y, .. }
        | &Shape::Square { x, y, .. }
        | &Shape::Organic { x, y, .. }
        | &Shape::Custom { x, y, .. } => (x, y),
        &Shape::Rect { x0, y0, x1, y1 } => ((x0 + x1) / 2, (y0 + y1) / 2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dimension::DimensionKind;

    fn flat(height: f32) -> Dimension {
        let mut d = Dimension::new(DimensionKind::Overworld, -64, 320, 1);
        for ty in -1..1 {
            for tx in -1..1 {
                let t = d.ensure_tile(tx, ty);
                for y in 0..128 {
                    for x in 0..128 {
                        t.set_height(x, y, height);
                    }
                }
            }
        }
        d
    }

    #[test]
    fn raise_with_falloff() {
        let mut d = flat(60.0);
        let n = raise_lower(
            &mut d,
            Shape::Circle {
                x: 0,
                y: 0,
                radius: 10.0,
            },
            Falloff::Linear,
            10.0,
        );
        assert!(n > 300);
        assert!(d.height_at(0, 0).unwrap() > 69.0);
        assert!(d.height_at(9, 0).unwrap() < 62.0);
        assert_eq!(d.height_at(20, 0), Some(60.0));
    }

    #[test]
    fn flatten_and_smooth() {
        let mut d = flat(60.0);
        raise_lower(
            &mut d,
            Shape::Square {
                x: 0,
                y: 0,
                radius: 2,
            },
            Falloff::Constant,
            20.0,
        );
        smooth(
            &mut d,
            Shape::Square {
                x: 0,
                y: 0,
                radius: 6,
            },
            Falloff::Constant,
            3,
        );
        let peak = d.height_at(0, 0).unwrap();
        assert!(peak < 80.0 && peak > 60.0);
        flatten(
            &mut d,
            Shape::Rect {
                x0: -10,
                y0: -10,
                x1: 10,
                y1: 10,
            },
            Falloff::Constant,
            Some(50.0),
        );
        assert_eq!(d.height_at(0, 0), Some(50.0));
        assert_eq!(d.height_at(-10, 10), Some(50.0));
    }

    #[test]
    fn flood_fills_basin_only() {
        let mut d = flat(70.0);
        // Dig a 21×21 basin at height 50 surrounded by land at 70.
        flatten(
            &mut d,
            Shape::Square {
                x: 0,
                y: 0,
                radius: 10,
            },
            Falloff::Constant,
            Some(50.0),
        );
        let n = flood(&mut d, 0, 0, 60, false, 100_000).unwrap();
        assert_eq!(n, 21 * 21);
        assert_eq!(d.water_level_at(0, 0), Some(60));
        assert_eq!(d.water_level_at(20, 20), Some(-64));
        // Drain it again.
        assert_eq!(flood(&mut d, 0, 0, 0, false, 100_000).unwrap(), 21 * 21);
        assert_eq!(d.water_level_at(0, 0), Some(-64));
    }

    #[test]
    fn organic_brush_and_dry_land_mask() {
        let mut d = flat(60.0);
        // Water over the west half.
        set_water_level(
            &mut d,
            Shape::Rect {
                x0: -128,
                y0: -128,
                x1: -1,
                y1: 127,
            },
            70,
            false,
        );
        let organic = Shape::Organic {
            x: 0,
            y: 0,
            radius: 60.0,
            seed: 9,
        };
        let n = paint_terrain_masked(
            &mut d,
            organic,
            Falloff::Constant,
            Terrain::Sand,
            Mask::DryLand,
        );
        // Roughly half a 60-block circle, with a ragged edge.
        assert!((3000..9000).contains(&n), "{n}");
        assert_eq!(
            d.terrain_at(-10, 0),
            Some(Terrain::Grass),
            "painted under water"
        );
        assert_eq!(d.terrain_at(10, 0), Some(Terrain::Sand));
        // The outline is not a circle: along a ring at 0.9 radius some
        // columns are in and some out.
        let ring: Vec<bool> = (0..64)
            .map(|i| {
                let a = i as f32 / 64.0 * std::f32::consts::PI - std::f32::consts::FRAC_PI_2;
                let (x, y) = ((a.cos() * 54.0) as i32, (a.sin() * 54.0) as i32);
                d.terrain_at(x, y) == Some(Terrain::Sand)
            })
            .collect();
        assert!(ring.contains(&true) && ring.contains(&false), "{ring:?}");
    }

    #[test]
    fn flood_refuses_runaway() {
        let mut d = flat(50.0);
        assert!(flood(&mut d, 0, 0, 60, false, 1000).is_err());
    }

    #[test]
    fn paint_with_dither() {
        let mut d = flat(60.0);
        let n = paint_terrain(
            &mut d,
            Shape::Circle {
                x: 0,
                y: 0,
                radius: 30.0,
            },
            Falloff::Linear,
            Terrain::Sand,
        );
        assert!(n > 0 && n < 2900);
        assert_eq!(d.terrain_at(0, 0), Some(Terrain::Sand));
        paint_layer(
            &mut d,
            Shape::Rect {
                x0: 0,
                y0: 0,
                x1: 3,
                y1: 3,
            },
            Falloff::Constant,
            layers::BIOME,
            2,
        );
        assert_eq!(d.layer_value_at(layers::BIOME, 3, 3), Some(2));
    }

    fn custom_brush_from_gray(w: u32, h: u32, pixels: &[u8]) -> Arc<CustomBrush> {
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, w, h);
            enc.set_color(png::ColorType::Grayscale);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header()
                .unwrap()
                .write_image_data(pixels)
                .unwrap();
        }
        Arc::new(CustomBrush::from_png_bytes("test", &png_bytes).unwrap())
    }

    #[test]
    fn filtered_raise_flatten_smooth_water_and_paint() {
        let mut d = flat(60.0);
        // Build a stepped ramp across x in -20..=20: flat 50 on west, 45° ramp in middle, flat 80 on east.
        for y in -20..=20 {
            for x in -20..=20 {
                let h = if x < -10 {
                    50.0
                } else if x <= 10 {
                    60.0 + (x + 10) as f32
                } else {
                    80.0
                };
                d.set_height_at(x, y, h);
            }
        }
        // Mark y < 0 as Sand, y >= 0 as Grass.
        paint_terrain(
            &mut d,
            Shape::Rect {
                x0: -20,
                y0: -20,
                x1: 20,
                y1: -1,
            },
            Falloff::Constant,
            Terrain::Sand,
        );
        let all = Shape::Rect {
            x0: -20,
            y0: -20,
            x1: 20,
            y1: 20,
        };

        // Raise only steep (>= 40°) Grass columns at or above y=65.
        let steep_grass = BrushFilter {
            at_or_above: Some(65),
            above_slope_deg: Some(40.0),
            only_on: Some(MaterialTarget::Terrain(Terrain::Grass)),
            ..Default::default()
        };
        let raised = raise_lower_filtered(&mut d, &all, Falloff::Constant, 5.0, &steep_grass);
        assert!(raised > 0);
        // x=0, y=5 was height 70 on 45° ramp with Grass -> raised to 75.
        assert_eq!(d.height_at(0, 5), Some(75.0));
        // x=0, y=-5 was Sand -> untouched (still 70).
        assert_eq!(d.height_at(0, -5), Some(70.0));
        // x=-15, y=5 was flat 50 -> untouched.
        assert_eq!(d.height_at(-15, 5), Some(50.0));
        // x=15, y=5 was flat 80 -> untouched (slope 0° < 40°).
        assert_eq!(d.height_at(15, 5), Some(80.0));

        // Flatten only at_or_below 55 to height 45.
        let low_only = BrushFilter {
            at_or_below: Some(55),
            ..Default::default()
        };
        assert!(flatten_filtered(&mut d, &all, Falloff::Constant, Some(45.0), &low_only) > 0);
        assert_eq!(d.height_at(-15, 5), Some(45.0));
        assert_eq!(d.height_at(15, 5), Some(80.0));

        // Smooth only Sand columns.
        let before_grass = d.height_at(0, 5).unwrap();
        let sand_only = BrushFilter {
            only_on: Some(MaterialTarget::Terrain(Terrain::Sand)),
            ..Default::default()
        };
        assert!(smooth_filtered(&mut d, &all, Falloff::Constant, 2, &sand_only) > 0);
        assert_eq!(d.height_at(0, 5), Some(before_grass));

        // Set water level to 60 only where height <= 50.
        let basin_filter = BrushFilter {
            at_or_below: Some(50),
            ..Default::default()
        };
        assert!(set_water_level_filtered(&mut d, &all, 60, false, &basin_filter) > 0);
        assert_eq!(d.water_level_at(-15, 5), Some(60));
        assert_eq!(d.water_level_at(15, 5), Some(-64));

        // Paint layer Frost only on DryLand except Sand.
        let frost_filter = BrushFilter {
            only_on: Some(MaterialTarget::DryLand),
            except_on: Some(MaterialTarget::Terrain(Terrain::Sand)),
            ..Default::default()
        };
        assert!(
            paint_layer_filtered(
                &mut d,
                &all,
                Falloff::Constant,
                layers::FROST,
                1,
                &frost_filter
            ) > 0
        );
        assert_eq!(d.layer_value_at(layers::FROST, 15, 5), Some(1));
        assert_eq!(d.layer_value_at(layers::FROST, -15, 5), Some(0)); // underwater
        assert_eq!(d.layer_value_at(layers::FROST, 15, -5), Some(0)); // sand

        // Paint terrain Stone only where Frost layer is present.
        let on_frost = BrushFilter {
            only_on: Some(MaterialTarget::Layer("Frost")),
            ..Default::default()
        };
        assert!(
            paint_terrain_filtered(&mut d, &all, Falloff::Constant, Terrain::Rock, &on_frost) > 0
        );
        assert_eq!(d.terrain_at(15, 5), Some(Terrain::Rock));
        assert_eq!(d.terrain_at(15, -5), Some(Terrain::Sand));
    }

    #[test]
    fn custom_shape_respects_bitmap_and_rotation_bounds() {
        let mut d = flat(60.0);
        // Solid white 2×2 square brush.
        let solid = custom_brush_from_gray(2, 2, &[255, 255, 255, 255]);
        // Rotated 45° with radius 10: corners reach ~14 blocks along the axes.
        let shape = Shape::Custom {
            x: 0,
            y: 0,
            radius: 10.0,
            rotation_deg: 45.0,
            brush: solid,
        };
        let n = raise_lower(&mut d, shape.clone(), Falloff::Smooth, 10.0);
        assert!(n > 350);
        assert_eq!(d.height_at(0, 0), Some(70.0));
        // Point at (14, 0) lies inside the 45°-rotated square (14 < 10*sqrt(2) ≈ 14.14).
        assert_eq!(d.height_at(14, 0), Some(70.0));
        // Point at (15, 0) lies outside.
        assert_eq!(d.height_at(15, 0), Some(60.0));
        // Point at (10, 10) lies outside the rotated square (distance 14.14 along diagonal -> rx=1.414).
        assert_eq!(d.height_at(10, 10), Some(60.0));

        // Left-black / right-white brush rotated 90° clockwise paints South half only.
        let mut d2 = flat(60.0);
        let half = custom_brush_from_gray(2, 2, &[0, 255, 0, 255]);
        let rotated = Shape::Custom {
            x: 0,
            y: 0,
            radius: 10.0,
            rotation_deg: 90.0,
            brush: half,
        };
        raise_lower(&mut d2, rotated, Falloff::Constant, 10.0);
        assert!((d2.height_at(0, 10).unwrap() - 70.0).abs() < 0.1);
        assert_eq!(d2.height_at(0, -10), Some(60.0));
        assert!((d2.height_at(0, 0).unwrap() - 65.0).abs() < 0.1);
    }

    #[test]
    fn paint_custom_layer_supports_nibble_and_bit_with_filters() {
        let mut d = flat(60.0);
        // Put Sand on x < 0 so filter can exclude it.
        paint_terrain(
            &mut d,
            Shape::Rect {
                x0: -20,
                y0: -20,
                x1: -1,
                y1: 20,
            },
            Falloff::Constant,
            Terrain::Sand,
        );
        let grass_only = BrushFilter {
            only_on: Some(MaterialTarget::Terrain(Terrain::Grass)),
            ..Default::default()
        };
        let circle = Shape::Circle {
            x: 0,
            y: 0,
            radius: 10.0,
        };
        let touched = paint_custom_layer_filtered(
            &mut d,
            &circle,
            Falloff::Linear,
            "custom:rocks",
            DataSize::Nibble,
            0,
            15,
            &grass_only,
        );
        assert!(touched > 100);
        assert_eq!(d.custom_layer_value_at("custom:rocks", 0, 0, 0), Some(15));
        assert!(d.custom_layer_value_at("custom:rocks", 0, 8, 0).unwrap() < 15);
        assert_eq!(d.custom_layer_value_at("custom:rocks", 0, -5, 0), Some(0));

        // Bit ground-cover layer with constant falloff.
        let rect = Shape::Rect {
            x0: 2,
            y0: 2,
            x1: 5,
            y1: 5,
        };
        let cover_touched = paint_custom_layer_filtered(
            &mut d,
            &rect,
            Falloff::Constant,
            "custom:moss",
            DataSize::Bit,
            0,
            1,
            &BrushFilter::default(),
        );
        assert_eq!(cover_touched, 16);
        assert_eq!(d.custom_layer_value_at("custom:moss", 0, 3, 3), Some(1));
        assert_eq!(d.custom_layer_value_at("custom:moss", 0, 1, 1), Some(0));
    }
}
