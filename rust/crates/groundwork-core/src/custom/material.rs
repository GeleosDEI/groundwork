//! Block state specifications and custom mixed terrain materials.

use crate::noise::{level_for_promille, splitmix64};
use crate::terrain::Terrain;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Parsed Minecraft block state, e.g. `minecraft:oak_log[axis=y,waterlogged=false]`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BlockSpec {
    /// Namespaced block identifier (always includes a namespace, defaulting to `minecraft:`).
    pub name: String,
    /// Block state properties as `(key, value)` pairs.
    pub properties: Vec<(String, String)>,
}

impl BlockSpec {
    /// Parses a block state string, auto-prefixing `minecraft:` if no namespace is present.
    pub fn parse(spec: &str) -> Self {
        let trimmed = spec.trim();
        let (raw_name, raw_props) = match trimmed.find('[') {
            Some(idx) => {
                let props = trimmed[idx + 1..].trim_end_matches(']').trim();
                (trimmed[..idx].trim(), Some(props))
            }
            None => (trimmed, None),
        };

        let name = if raw_name.is_empty() {
            "minecraft:air".to_owned()
        } else if raw_name.contains(':') {
            raw_name.to_owned()
        } else {
            format!("minecraft:{raw_name}")
        };

        let mut properties = Vec::new();
        if let Some(props) = raw_props {
            for entry in props.split(',') {
                let entry = entry.trim();
                if entry.is_empty() {
                    continue;
                }
                if let Some((k, v)) = entry.split_once('=') {
                    let k = k.trim();
                    let v = v.trim();
                    if !k.is_empty() {
                        properties.push((k.to_owned(), v.to_owned()));
                    }
                }
            }
        }

        BlockSpec { name, properties }
    }

    /// Returns the value of property `key`, if present.
    pub fn prop(&self, key: &str) -> Option<&str> {
        self.properties
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Rotates directional block state properties clockwise by `quarter_turns` (90° steps)
    /// when looking down from +Y onto the Minecraft XZ plane (North = -Z, East = +X).
    pub fn rotate_cw(&self, quarter_turns: u8) -> Self {
        let turns = quarter_turns & 3;
        if turns == 0 || self.properties.is_empty() {
            return self.clone();
        }
        let mut out = self.clone();
        for (key, val) in &mut out.properties {
            match key.as_str() {
                "facing" => {
                    *val = rotate_cardinal(val, turns).to_owned();
                }
                "axis" => {
                    if turns % 2 == 1 {
                        *val = match val.as_str() {
                            "x" => "z".to_owned(),
                            "z" => "x".to_owned(),
                            _ => val.clone(),
                        };
                    }
                }
                "north" | "east" | "south" | "west" => {
                    *key = rotate_cardinal(key, turns).to_owned();
                }
                "rotation" => {
                    if let Ok(r) = val.parse::<u8>() {
                        *val = ((r + turns * 4) & 15).to_string();
                    }
                }
                "shape" => {
                    *val = rotate_rail_shape(val, turns).to_owned();
                }
                _ => {}
            }
        }
        out
    }

    /// Mirrors directional block state properties across the YZ plane (`dx -> -dx`,
    /// swapping East and West while keeping North and South unchanged).
    pub fn mirror_x(&self) -> Self {
        if self.properties.is_empty() {
            return self.clone();
        }
        let mut out = self.clone();
        for (key, val) in &mut out.properties {
            match key.as_str() {
                "facing" => {
                    *val = mirror_cardinal_x(val).to_owned();
                }
                "east" => {
                    *key = "west".to_owned();
                }
                "west" => {
                    *key = "east".to_owned();
                }
                "rotation" => {
                    if let Ok(r) = val.parse::<u8>() {
                        *val = ((16 - (r & 15)) & 15).to_string();
                    }
                }
                "hinge" => {
                    *val = match val.as_str() {
                        "left" => "right".to_owned(),
                        "right" => "left".to_owned(),
                        _ => val.clone(),
                    };
                }
                "shape" => {
                    *val = mirror_shape_x(val).to_owned();
                }
                _ => {}
            }
        }
        out
    }
}

impl fmt::Display for BlockSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)?;
        if !self.properties.is_empty() {
            f.write_str("[")?;
            for (i, (k, v)) in self.properties.iter().enumerate() {
                if i > 0 {
                    f.write_str(",")?;
                }
                write!(f, "{k}={v}")?;
            }
            f.write_str("]")?;
        }
        Ok(())
    }
}

fn rotate_cardinal(dir: &str, turns: u8) -> &str {
    const DIRS: [&str; 4] = ["north", "east", "south", "west"];
    match DIRS.iter().position(|&d| d == dir) {
        Some(idx) => DIRS[(idx + turns as usize) & 3],
        None => dir,
    }
}

fn mirror_cardinal_x(dir: &str) -> &str {
    match dir {
        "east" => "west",
        "west" => "east",
        other => other,
    }
}

fn rotate_rail_shape(shape: &str, turns: u8) -> &str {
    let mut s = shape;
    for _ in 0..(turns & 3) {
        s = match s {
            "north_south" => "east_west",
            "east_west" => "north_south",
            "ascending_north" => "ascending_east",
            "ascending_east" => "ascending_south",
            "ascending_south" => "ascending_west",
            "ascending_west" => "ascending_north",
            "south_east" => "south_west",
            "south_west" => "north_west",
            "north_west" => "north_east",
            "north_east" => "south_east",
            other => other,
        };
    }
    s
}

fn mirror_shape_x(shape: &str) -> &str {
    match shape {
        "ascending_east" => "ascending_west",
        "ascending_west" => "ascending_east",
        "south_east" => "south_west",
        "south_west" => "south_east",
        "north_east" => "north_west",
        "north_west" => "north_east",
        "inner_left" => "inner_right",
        "inner_right" => "inner_left",
        "outer_left" => "outer_right",
        "outer_right" => "outer_left",
        other => other,
    }
}

/// How blocks in a [`MixedMaterial`] are distributed in 3D space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum MaterialMode {
    /// Always uses the first row's block.
    #[default]
    Simple,
    /// Smooth 3D Perlin blobs of each row scaled by `MaterialRow::scale`.
    Blobs,
    /// Deterministic per-voxel weighted noise according to `occurrence`.
    Noise,
    /// Horizontal geological strata along `y` scaled by `layer_scale`.
    Layered,
}

/// One block entry inside a [`MixedMaterial`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialRow {
    /// Block state string, e.g. `"minecraft:stone"` or `"minecraft:oak_log[axis=y]"`.
    pub block: String,
    /// Relative weight / occurrence.
    pub occurrence: u32,
    /// 3D blob size in blocks (used in [`MaterialMode::Blobs`]).
    pub scale: f32,
}

/// User-defined mixed block material, equivalent to WorldPainter's `MixedMaterial`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MixedMaterial {
    pub mode: MaterialMode,
    pub rows: Vec<MaterialRow>,
    /// Average thickness (in blocks) per layer band in [`MaterialMode::Layered`].
    pub layer_scale: f32,
}

impl MixedMaterial {
    /// Creates a simple single-block material.
    pub fn simple(block: impl Into<String>) -> Self {
        MixedMaterial {
            mode: MaterialMode::Simple,
            rows: vec![MaterialRow {
                block: block.into(),
                occurrence: 1000,
                scale: 16.0,
            }],
            layer_scale: 1.0,
        }
    }

    /// Representative primary block string (falls back to `minecraft:stone` if empty).
    pub fn primary_block(&self) -> &str {
        self.rows
            .first()
            .map(|r| r.block.as_str())
            .unwrap_or("minecraft:stone")
    }

    /// Deterministically evaluates which block string occupies voxel `(x, y, z)`.
    pub fn sample(&self, x: i32, y: i32, z: i32, seed: u64) -> &str {
        if self.rows.is_empty() {
            return "minecraft:stone";
        }
        if self.rows.len() == 1 || self.mode == MaterialMode::Simple {
            return &self.rows[0].block;
        }

        let total: u64 = self.rows.iter().map(|r| r.occurrence as u64).sum();
        if total == 0 {
            return &self.rows[0].block;
        }

        match self.mode {
            MaterialMode::Simple => &self.rows[0].block,
            MaterialMode::Noise => {
                let pick = voxel_hash(seed, x, y, z) % total;
                pick_weighted(&self.rows, pick)
            }
            MaterialMode::Blobs => {
                let mut remaining = total;
                // Evaluate rows from last to second with exact conditional probabilities
                // against independent smooth 3D gradient fields, falling back to the base row.
                for (i, row) in self.rows.iter().enumerate().skip(1).rev() {
                    let occ = row.occurrence as u64;
                    if occ == 0 {
                        continue;
                    }
                    if occ >= remaining {
                        return &row.block;
                    }
                    let prob = occ as f32 / remaining as f32;
                    let threshold = level_for_promille(prob * 1000.0);
                    let scale = (row.scale as f64).max(1.0);
                    let row_seed =
                        splitmix64(seed ^ ((i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)));
                    let n = stateless_noise3(
                        row_seed,
                        x as f64 / scale,
                        y as f64 / scale,
                        z as f64 / scale,
                    );
                    if n > threshold {
                        return &row.block;
                    }
                    remaining -= occ;
                }
                self.rows
                    .iter()
                    .find(|r| r.occurrence > 0)
                    .map(|r| r.block.as_str())
                    .unwrap_or(&self.rows[0].block)
            }
            MaterialMode::Layered => {
                let active_rows = self.rows.iter().filter(|r| r.occurrence > 0).count().max(1);
                let period = active_rows as f64 * (self.layer_scale as f64).max(0.5);
                let phase = (splitmix64(seed) >> 40) as f64 / (1u64 << 24) as f64 * period;
                let pos = (y as f64 + 0.5 + phase).rem_euclid(period) / period;
                let pick = ((pos * total as f64).floor() as u64).min(total - 1);
                pick_weighted(&self.rows, pick)
            }
        }
    }
}

fn pick_weighted(rows: &[MaterialRow], mut pick: u64) -> &str {
    for row in rows {
        let occ = row.occurrence as u64;
        if occ == 0 {
            continue;
        }
        if pick < occ {
            return &row.block;
        }
        pick -= occ;
    }
    &rows[0].block
}

fn voxel_hash(seed: u64, x: i32, y: i32, z: i32) -> u64 {
    splitmix64(
        seed ^ (x as u32 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (y as u32 as u64)
                .rotate_left(21)
                .wrapping_mul(0xBF58_476D_1CE4_E5B9)
            ^ (z as u32 as u64)
                .rotate_left(42)
                .wrapping_mul(0x94D0_49BB_1331_11EB),
    )
}

/// Stateless 3D Perlin gradient noise with the exact same `grad3`, quintic fade,
/// and `[-0.5, 0.5]` amplitude distribution as [`crate::noise::PerlinNoise::noise3`],
/// avoiding per-call permutation table allocation.
fn stateless_noise3(seed: u64, x: f64, y: f64, z: f64) -> f32 {
    let (xf, yf, zf) = (x.floor(), y.floor(), z.floor());
    let (xi, yi, zi) = (xf as i32, yf as i32, zf as i32);
    let (dx, dy, dz) = (x - xf, y - yf, z - zf);
    let (u, v, w) = (fade(dx), fade(dy), fade(dz));

    let corner = |ix: i32, iy: i32, iz: i32, gx: f64, gy: f64, gz: f64| -> f64 {
        let h = (voxel_hash(seed, ix, iy, iz) & 0xFF) as u8;
        grad3(h, gx, gy, gz)
    };

    let c000 = corner(xi, yi, zi, dx, dy, dz);
    let c100 = corner(xi + 1, yi, zi, dx - 1.0, dy, dz);
    let c010 = corner(xi, yi + 1, zi, dx, dy - 1.0, dz);
    let c110 = corner(xi + 1, yi + 1, zi, dx - 1.0, dy - 1.0, dz);
    let c001 = corner(xi, yi, zi + 1, dx, dy, dz - 1.0);
    let c101 = corner(xi + 1, yi, zi + 1, dx - 1.0, dy, dz - 1.0);
    let c011 = corner(xi, yi + 1, zi + 1, dx, dy - 1.0, dz - 1.0);
    let c111 = corner(xi + 1, yi + 1, zi + 1, dx - 1.0, dy - 1.0, dz - 1.0);

    let n = lerp(
        w,
        lerp(v, lerp(u, c000, c100), lerp(u, c010, c110)),
        lerp(v, lerp(u, c001, c101), lerp(u, c011, c111)),
    );
    (n * 0.5) as f32
}

#[inline]
fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn lerp(t: f64, a: f64, b: f64) -> f64 {
    a + t * (b - a)
}

#[inline]
fn grad3(hash: u8, x: f64, y: f64, z: f64) -> f64 {
    let h = hash & 15;
    let u = if h < 8 { x } else { y };
    let v = if h < 4 {
        y
    } else if h == 12 || h == 14 {
        x
    } else {
        z
    };
    (if h & 1 == 0 { u } else { -u }) + (if h & 2 == 0 { v } else { -v })
}

/// Configuration for one of the 96 custom terrain slots (`Terrain::Custom1..=Custom96`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomTerrain {
    /// Slot index in `1..=96` matching `Terrain::Custom1..=Custom96`.
    pub slot: u8,
    pub name: String,
    /// Preview colour used on the 2D map and UI swatches.
    pub colour: [u8; 3],
    pub material: MixedMaterial,
    /// WorldPainter biome id used when automatic biomes are active.
    pub default_biome: u8,
}

impl CustomTerrain {
    /// Returns the matching [`Terrain::Custom1`]..=[`Terrain::Custom96`] enum variant.
    pub fn terrain(&self) -> Option<Terrain> {
        Terrain::from_custom_slot(self.slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn block_spec_parses_and_formats() {
        let a = BlockSpec::parse("oak_log[axis=y,waterlogged=false]");
        assert_eq!(a.name, "minecraft:oak_log");
        assert_eq!(
            a.properties,
            vec![
                ("axis".to_owned(), "y".to_owned()),
                ("waterlogged".to_owned(), "false".to_owned()),
            ]
        );
        assert_eq!(a.prop("axis"), Some("y"));
        assert_eq!(a.to_string(), "minecraft:oak_log[axis=y,waterlogged=false]");

        let b = BlockSpec::parse("minecraft:stone");
        assert_eq!(b.name, "minecraft:stone");
        assert!(b.properties.is_empty());
        assert_eq!(b.to_string(), "minecraft:stone");

        let c = BlockSpec::parse("modid:custom_block[powered=true]");
        assert_eq!(c.name, "modid:custom_block");
        assert_eq!(c.prop("powered"), Some("true"));
    }

    #[test]
    fn block_spec_rotates_and_mirrors_directional_properties() {
        // facing + axis
        let stairs = BlockSpec::parse("oak_stairs[facing=north,half=bottom,shape=outer_left]");
        assert_eq!(stairs.rotate_cw(1).prop("facing"), Some("east"));
        assert_eq!(stairs.rotate_cw(2).prop("facing"), Some("south"));
        assert_eq!(stairs.rotate_cw(3).prop("facing"), Some("west"));
        assert_eq!(stairs.rotate_cw(4), stairs);

        let east_stairs = stairs.rotate_cw(1);
        let mirrored = east_stairs.mirror_x();
        assert_eq!(mirrored.prop("facing"), Some("west"));
        assert_eq!(mirrored.prop("shape"), Some("outer_right"));
        assert_eq!(mirrored.mirror_x(), east_stairs);

        // axis
        let log_x = BlockSpec::parse("oak_log[axis=x]");
        assert_eq!(log_x.rotate_cw(1).prop("axis"), Some("z"));
        assert_eq!(log_x.rotate_cw(2).prop("axis"), Some("x"));
        assert_eq!(log_x.mirror_x().prop("axis"), Some("x"));

        let log_y = BlockSpec::parse("oak_log[axis=y]");
        assert_eq!(log_y.rotate_cw(1).prop("axis"), Some("y"));

        // fence/wall/vine cardinal keys
        let fence = BlockSpec::parse("oak_fence[north=true,east=false,south=false,west=false]");
        let r1 = fence.rotate_cw(1);
        assert_eq!(r1.prop("east"), Some("true"));
        assert_eq!(r1.prop("north"), Some("false"));
        let mr = r1.mirror_x();
        assert_eq!(mr.prop("west"), Some("true"));
        assert_eq!(mr.prop("east"), Some("false"));

        // sign rotation 0..15
        let sign = BlockSpec::parse("oak_sign[rotation=2]");
        assert_eq!(sign.rotate_cw(1).prop("rotation"), Some("6"));
        assert_eq!(sign.rotate_cw(4).prop("rotation"), Some("2"));
        assert_eq!(sign.mirror_x().prop("rotation"), Some("14"));
        assert_eq!(sign.mirror_x().mirror_x().prop("rotation"), Some("2"));
    }

    #[test]
    fn mixed_material_all_four_modes() {
        // Simple mode always returns row 0.
        let simple = MixedMaterial {
            mode: MaterialMode::Simple,
            rows: vec![
                MaterialRow {
                    block: "minecraft:stone".into(),
                    occurrence: 500,
                    scale: 8.0,
                },
                MaterialRow {
                    block: "minecraft:granite".into(),
                    occurrence: 500,
                    scale: 8.0,
                },
            ],
            layer_scale: 1.0,
        };
        for x in 0..20 {
            assert_eq!(simple.sample(x, 64, x, 42), "minecraft:stone");
        }

        // Noise mode matches weights deterministically.
        let noise = MixedMaterial {
            mode: MaterialMode::Noise,
            rows: vec![
                MaterialRow {
                    block: "minecraft:stone".into(),
                    occurrence: 700,
                    scale: 1.0,
                },
                MaterialRow {
                    block: "minecraft:andesite".into(),
                    occurrence: 300,
                    scale: 1.0,
                },
            ],
            layer_scale: 1.0,
        };
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for x in 0..50 {
            for z in 0..40 {
                let b = noise.sample(x, 64, z, 99);
                assert_eq!(b, noise.sample(x, 64, z, 99));
                *counts.entry(b).or_default() += 1;
            }
        }
        let stone = counts["minecraft:stone"];
        let andesite = counts["minecraft:andesite"];
        assert!((1250..1550).contains(&stone), "stone={stone}");
        assert!((450..750).contains(&andesite), "andesite={andesite}");

        // Blobs mode produces coherent clusters with expected proportions.
        let blobs = MixedMaterial {
            mode: MaterialMode::Blobs,
            rows: vec![
                MaterialRow {
                    block: "minecraft:stone".into(),
                    occurrence: 500,
                    scale: 8.0,
                },
                MaterialRow {
                    block: "minecraft:granite".into(),
                    occurrence: 300,
                    scale: 8.0,
                },
                MaterialRow {
                    block: "minecraft:diorite".into(),
                    occurrence: 200,
                    scale: 8.0,
                },
            ],
            layer_scale: 1.0,
        };
        let mut bcounts: HashMap<&str, usize> = HashMap::new();
        let mut same_neighbour = 0usize;
        let mut pairs = 0usize;
        for x in 0..64 {
            for z in 0..64 {
                let b = blobs.sample(x, 64, z, 7);
                *bcounts.entry(b).or_default() += 1;
                if x > 0 {
                    pairs += 1;
                    if blobs.sample(x - 1, 64, z, 7) == b {
                        same_neighbour += 1;
                    }
                }
            }
        }
        assert!(bcounts["minecraft:stone"] > 800, "{bcounts:?}");
        assert!(bcounts["minecraft:granite"] > 400, "{bcounts:?}");
        assert!(bcounts["minecraft:diorite"] > 200, "{bcounts:?}");
        // Spatial coherence: neighbours should agree far more often than random noise.
        assert!(
            same_neighbour as f32 / pairs as f32 > 0.75,
            "blobs not coherent: {same_neighbour}/{pairs}"
        );

        // Layered mode forms horizontal bands independent of (x, z) and cycling over y.
        let layered = MixedMaterial {
            mode: MaterialMode::Layered,
            rows: vec![
                MaterialRow {
                    block: "minecraft:red_terracotta".into(),
                    occurrence: 500,
                    scale: 1.0,
                },
                MaterialRow {
                    block: "minecraft:orange_terracotta".into(),
                    occurrence: 300,
                    scale: 1.0,
                },
                MaterialRow {
                    block: "minecraft:yellow_terracotta".into(),
                    occurrence: 200,
                    scale: 1.0,
                },
            ],
            layer_scale: 2.0,
        };
        let mut seen = HashMap::new();
        for y in 0..18 {
            let b0 = layered.sample(0, y, 0, 123);
            let b1 = layered.sample(42, y, -17, 123);
            assert_eq!(b0, b1, "layered bands should be horizontal at y={y}");
            *seen.entry(b0).or_insert(0usize) += 1;
        }
        assert_eq!(seen.len(), 3, "all three strata should appear: {seen:?}");
    }
}
