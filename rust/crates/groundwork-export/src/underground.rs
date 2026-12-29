//! Underground geology, caves, and ores.
//!
//! Pipeline order invoked from [`crate::chunk::build_blocks`]:
//! 1. [`geology_rock_pockets`] — natural MC 1.21 Overworld rock/soil pockets
//!    (`granite`, `diorite`, `andesite`, `tuff`, `calcite`, `dirt`, `gravel`),
//!    placed BEFORE caves so caves carve naturally through them and BEFORE ores
//!    so all stone variants host ores.
//! 2. [`caverns`] (followed by [`crate::custom::caves`]) — carves all built-in
//!    and custom caves cleanly through underground rock/dirt/gravel.
//! 3. [`resources`] (followed by [`crate::custom::ores`]) — places ore veins
//!    and enclosed springs ONLY into existing solid host rock, making floating
//!    ore blocks inside carved caves impossible.
//! 4. [`geology_geodes`] — rare MC 1.21 Overworld amethyst geodes placed after
//!    rock blobs, caves, and ores when safely underground and anchored in rock.

use crate::chunk::{Blocks, Context};
use groundwork_core::noise::{splitmix64, PerlinNoise, MEDIUM_BLOBS, SMALL_BLOBS};
use groundwork_core::{layers, CustomLayer, Dimension, DimensionKind};

const STONE: &str = "minecraft:stone";

/// Returns true when natural MC 1.21 Overworld underground geology should run
/// (Overworld with standard stone subsurface, leaving Nether/End/custom worlds untouched).
pub(crate) fn is_overworld_stone_geology(dim: &Dimension) -> bool {
    dim.kind == DimensionKind::Overworld && dim.subsurface_block == STONE
}

struct Ore {
    block: &'static str,
    deepslate: Option<&'static str>,
    /// Blocks per thousand at Resources level 8.
    promille: f32,
    min_y: i32,
    max_y: i32,
    /// Pocket radius range in blocks.
    radius: (f32, f32),
}

/// WorldPainter's `DIM_NORMAL` defaults, in its order.
const ORES: [Ore; 12] = [
    Ore {
        block: "minecraft:dirt",
        deepslate: None,
        promille: 57.0,
        min_y: 0,
        max_y: i32::MAX,
        radius: (2.0, 4.0),
    },
    Ore {
        block: "minecraft:gravel",
        deepslate: None,
        promille: 28.0,
        min_y: i32::MIN,
        max_y: i32::MAX,
        radius: (2.0, 4.0),
    },
    Ore {
        block: "minecraft:gold_ore",
        deepslate: Some("minecraft:deepslate_gold_ore"),
        promille: 1.0,
        min_y: i32::MIN,
        max_y: 31,
        radius: (1.0, 1.8),
    },
    Ore {
        block: "minecraft:iron_ore",
        deepslate: Some("minecraft:deepslate_iron_ore"),
        promille: 6.0,
        min_y: i32::MIN,
        max_y: i32::MAX,
        radius: (1.0, 2.0),
    },
    Ore {
        block: "minecraft:coal_ore",
        deepslate: Some("minecraft:deepslate_coal_ore"),
        promille: 10.0,
        min_y: 0,
        max_y: i32::MAX,
        radius: (1.2, 2.2),
    },
    Ore {
        block: "minecraft:lapis_ore",
        deepslate: Some("minecraft:deepslate_lapis_ore"),
        promille: 1.0,
        min_y: i32::MIN,
        max_y: 31,
        radius: (1.0, 1.6),
    },
    Ore {
        block: "minecraft:diamond_ore",
        deepslate: Some("minecraft:deepslate_diamond_ore"),
        promille: 1.0,
        min_y: i32::MIN,
        max_y: 15,
        radius: (0.8, 1.4),
    },
    Ore {
        block: "minecraft:redstone_ore",
        deepslate: Some("minecraft:deepslate_redstone_ore"),
        promille: 8.0,
        min_y: i32::MIN,
        max_y: 15,
        radius: (1.0, 1.8),
    },
    Ore {
        block: "minecraft:water",
        deepslate: None,
        promille: 1.0,
        min_y: i32::MIN,
        max_y: i32::MAX,
        radius: (1.0, 2.0),
    },
    Ore {
        block: "minecraft:lava",
        deepslate: None,
        promille: 2.0,
        min_y: i32::MIN,
        max_y: 15,
        radius: (1.0, 2.0),
    },
    Ore {
        block: "minecraft:emerald_ore",
        deepslate: Some("minecraft:deepslate_emerald_ore"),
        promille: 1.0,
        min_y: 64,
        max_y: i32::MAX,
        radius: (0.8, 1.2),
    },
    Ore {
        block: "minecraft:copper_ore",
        deepslate: Some("minecraft:deepslate_copper_ore"),
        promille: 6.0,
        min_y: 0,
        max_y: 88,
        radius: (1.0, 2.0),
    },
];

struct RockPocket {
    block: &'static str,
    /// Expected pockets per chunk across `[min_y, max_y]`.
    count_per_chunk: f32,
    min_y: i32,
    max_y: i32,
    /// Target ellipsoid volume in blocks `(min, max)`.
    vein_size: (u32, u32),
    /// Horizontal stretch factor (`> 1.0` flattens pockets into mineral strips).
    horiz_stretch: f32,
    /// Restricts replacement to deepslate host blocks when true.
    deepslate_only: bool,
}

/// Vanilla Minecraft 1.21 Overworld underground rock and soil pockets.
const ROCK_POCKETS: [RockPocket; 10] = [
    // Granite: upper sparse (64..128) + lower common (0..60)
    RockPocket {
        block: "minecraft:granite",
        count_per_chunk: 1.0 / 6.0,
        min_y: 64,
        max_y: 128,
        vein_size: (48, 64),
        horiz_stretch: 1.0,
        deepslate_only: false,
    },
    RockPocket {
        block: "minecraft:granite",
        count_per_chunk: 2.0,
        min_y: 0,
        max_y: 60,
        vein_size: (48, 64),
        horiz_stretch: 1.0,
        deepslate_only: false,
    },
    // Diorite: upper sparse (64..128) + lower common (0..60)
    RockPocket {
        block: "minecraft:diorite",
        count_per_chunk: 1.0 / 6.0,
        min_y: 64,
        max_y: 128,
        vein_size: (48, 64),
        horiz_stretch: 1.0,
        deepslate_only: false,
    },
    RockPocket {
        block: "minecraft:diorite",
        count_per_chunk: 2.0,
        min_y: 0,
        max_y: 60,
        vein_size: (48, 64),
        horiz_stretch: 1.0,
        deepslate_only: false,
    },
    // Andesite: upper sparse (64..128) + lower common (0..60)
    RockPocket {
        block: "minecraft:andesite",
        count_per_chunk: 1.0 / 6.0,
        min_y: 64,
        max_y: 128,
        vein_size: (48, 64),
        horiz_stretch: 1.0,
        deepslate_only: false,
    },
    RockPocket {
        block: "minecraft:andesite",
        count_per_chunk: 2.0,
        min_y: 0,
        max_y: 60,
        vein_size: (48, 64),
        horiz_stretch: 1.0,
        deepslate_only: false,
    },
    // Tuff: common in deepslate layer (-64..0)
    RockPocket {
        block: "minecraft:tuff",
        count_per_chunk: 2.0,
        min_y: -64,
        max_y: 0,
        vein_size: (48, 64),
        horiz_stretch: 1.0,
        deepslate_only: true,
    },
    // Calcite: flattened mineral strips/pockets (0..64)
    RockPocket {
        block: "minecraft:calcite",
        count_per_chunk: 1.5,
        min_y: 0,
        max_y: 64,
        vein_size: (20, 32),
        horiz_stretch: 1.45,
        deepslate_only: false,
    },
    // Underground dirt pockets (0..160) — pure dirt, never grass_block
    RockPocket {
        block: "minecraft:dirt",
        count_per_chunk: 7.0,
        min_y: 0,
        max_y: 160,
        vein_size: (28, 38),
        horiz_stretch: 1.0,
        deepslate_only: false,
    },
    // Underground gravel pockets (-64..320)
    RockPocket {
        block: "minecraft:gravel",
        count_per_chunk: 14.0,
        min_y: -64,
        max_y: 320,
        vein_size: (28, 38),
        horiz_stretch: 1.0,
        deepslate_only: false,
    },
];

/// Solid underground host rock blocks that built-in and custom ores may replace.
/// Never matches `air`, `cave_air`, `water`, or `lava`.
pub(crate) fn is_ore_host_rock(name: &str) -> bool {
    let id = name.split('[').next().unwrap_or(name);
    matches!(
        id,
        "minecraft:stone"
            | "minecraft:deepslate"
            | "minecraft:tuff"
            | "minecraft:granite"
            | "minecraft:diorite"
            | "minecraft:andesite"
            | "minecraft:calcite"
            | "minecraft:netherrack"
            | "minecraft:blackstone"
            | "minecraft:end_stone"
    )
}

/// Rock blocks that caverns may hollow out.
pub(crate) fn is_rock(name: &str) -> bool {
    let id = name.split('[').next().unwrap_or(name);
    is_ore_host_rock(id) || id == "minecraft:basalt"
}

/// Host rock blocks that trigger deepslate ore variants (`deepslate_*_ore`).
fn is_deepslate_host(name: &str) -> bool {
    let id = name.split('[').next().unwrap_or(name);
    matches!(id, "minecraft:deepslate" | "minecraft:tuff")
}

/// Per-column facts the column pass leaves for the underground passes.
pub(crate) struct Columns {
    /// Highest block below the top layer, per local (x, z); below the world
    /// floor for columns that get nothing (void).
    pub rock_top: [[i32; 16]; 16],
    pub height: [[i32; 16]; 16],
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(splitmix64(seed))
    }
    fn next(&mut self) -> u64 {
        self.0 = splitmix64(self.0);
        self.0
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
}

/// Places natural Minecraft 1.21 Overworld rock and soil pockets (granite,
/// diorite, andesite, tuff, calcite, dirt, gravel) via fast deterministic
/// 3×3-chunk ellipsoids. Runs BEFORE caves so caves carve naturally through them.
pub(crate) fn geology_rock_pockets(
    dim: &Dimension,
    blocks: &mut Blocks,
    columns: &Columns,
    chunk_x: i32,
    chunk_z: i32,
    min_y: i32,
    max_y: i32,
) {
    if !is_overworld_stone_geology(dim) {
        return;
    }
    let min_valid_y = min_y + i32::from(dim.bedrock);
    let (x0, z0) = (chunk_x * 16, chunk_z * 16);

    for ncz in chunk_z - 1..=chunk_z + 1 {
        for ncx in chunk_x - 1..=chunk_x + 1 {
            let top = top_of_chunk(dim, ncx, ncz);
            if top < min_valid_y {
                continue;
            }
            for (k, spec) in ROCK_POCKETS.iter().enumerate() {
                if spec.min_y > top || spec.max_y < min_valid_y {
                    continue;
                }
                let mut rng = Rng::new(
                    dim.seed
                        ^ 0x6E01_0617_0000_0001
                        ^ ((ncx as u32 as u64) << 32)
                        ^ (ncz as u32 as u64)
                        ^ (k as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15),
                );
                let count = spec.count_per_chunk.floor() as u32
                    + u32::from(rng.unit() < spec.count_per_chunk.fract());
                let span = (spec.max_y - spec.min_y + 1) as f32;

                for _ in 0..count {
                    let px = ncx * 16 + (rng.unit() * 16.0) as i32;
                    let pz = ncz * 16 + (rng.unit() * 16.0) as i32;
                    let py = spec.min_y + (rng.unit() * span) as i32;

                    let size = rng.range(spec.vein_size.0 as f32, spec.vein_size.1 as f32);
                    let base_r = ((3.0 * size) / (4.0 * std::f32::consts::PI)).cbrt();
                    let hs = spec.horiz_stretch;
                    let radii = [
                        base_r * hs * rng.range(0.8, 1.2),
                        (base_r / (hs * hs)).max(0.85) * rng.range(0.7, 1.1),
                        base_r * hs * rng.range(0.8, 1.2),
                    ];
                    let reach = radii.iter().fold(0.0f32, |a, &b| a.max(b)).ceil() as i32;

                    let cx = px - x0;
                    let cz = pz - z0;
                    if cx + reach < 0
                        || cx - reach > 15
                        || cz + reach < 0
                        || cz - reach > 15
                        || py - reach > top
                        || py + reach < min_valid_y
                        || py - reach >= max_y
                    {
                        continue;
                    }

                    place_rock_pocket(
                        blocks,
                        columns,
                        spec,
                        (cx, py, cz),
                        radii,
                        reach,
                        min_valid_y,
                    );
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn place_rock_pocket(
    blocks: &mut Blocks,
    columns: &Columns,
    spec: &RockPocket,
    (cx, cy, cz): (i32, i32, i32),
    radii: [f32; 3],
    reach: i32,
    min_valid_y: i32,
) {
    let id = blocks.id(spec.block);
    for lx in (cx - reach).max(0)..=(cx + reach).min(15) {
        let dx_n = (lx - cx) as f32 / radii[0];
        let dx2 = dx_n * dx_n;
        for lz in (cz - reach).max(0)..=(cz + reach).min(15) {
            let rock_top = columns.rock_top[lz as usize][lx as usize];
            let y0 = (cy - reach).max(min_valid_y);
            let y1 = (cy + reach).min(rock_top);
            if y0 > y1 {
                continue;
            }
            let dz_n = (lz - cz) as f32 / radii[2];
            let dxz2 = dx2 + dz_n * dz_n;
            if dxz2 > 1.0 {
                continue;
            }
            for y in y0..=y1 {
                let dy_n = (y - cy) as f32 / radii[1];
                if dxz2 + dy_n * dy_n > 1.0 {
                    continue;
                }
                let Some(existing) = blocks.get(lx, y, lz) else {
                    continue;
                };
                let name = blocks.name(existing);
                let allowed = if spec.deepslate_only {
                    name == "minecraft:deepslate"
                } else {
                    name == "minecraft:stone" || name == "minecraft:deepslate"
                };
                if allowed {
                    blocks.put(lx, y, lz, id);
                }
            }
        }
    }
}

/// Evaluates whether WorldPainter's built-in `Caverns` formula carves `(wx, y, wz)`.
fn is_cavern_carved_at(
    dim: &Dimension,
    noise: &PerlinNoise,
    wx: i32,
    y: i32,
    wz: i32,
    min_y: i32,
    ceiling: i32,
) -> bool {
    const CAVERN_CHANCE: f32 = 0.5;
    if y <= min_y || y > ceiling {
        return false;
    }
    let level = dim
        .caverns_level
        .max(dim.layer_value_at(layers::CAVERNS, wx, wz).unwrap_or(0));
    if level == 0 {
        return false;
    }
    let below_surface = ceiling - y;
    let above_floor = y - 1 - min_y;
    let edge = below_surface.min(above_floor).min(10);
    let bias = CAVERN_CHANCE * (0.1 * (10 - edge) as f32).max(1.0 - level as f32 / 15.0);
    let likelihood = noise.noise3(
        wx as f64 / MEDIUM_BLOBS,
        wz as f64 / MEDIUM_BLOBS,
        y as f64 / SMALL_BLOBS,
    ) + 0.5
        - bias;
    likelihood > CAVERN_CHANCE
}

/// Hollows out caverns, as `CavernsExporter` does. Runs BEFORE ore generation
/// so ores never float in carved air.
pub(crate) fn caverns(
    dim: &Dimension,
    noise: &PerlinNoise,
    blocks: &mut Blocks,
    columns: &Columns,
    chunk_x: i32,
    chunk_z: i32,
    min_y: i32,
) {
    let air = blocks.id("minecraft:air");
    for z in 0..16 {
        for x in 0..16 {
            let (wx, wz) = (chunk_x * 16 + x, chunk_z * 16 + z);
            let level = dim
                .caverns_level
                .max(dim.layer_value_at(layers::CAVERNS, wx, wz).unwrap_or(0));
            if level == 0 {
                continue;
            }
            // Java keeps at least three blocks of top layer over caves.
            let ceiling = columns.rock_top[z as usize][x as usize]
                .min(columns.height[z as usize][x as usize] - 3);
            for y in (min_y + 1..=ceiling).rev() {
                if is_cavern_carved_at(dim, noise, wx, y, wz, min_y, ceiling) {
                    if let Some(existing) = blocks.get(x, y, z) {
                        let name = blocks.name(existing);
                        let carveable = name != "minecraft:bedrock"
                            && (is_rock(name)
                                || name == "minecraft:dirt"
                                || name == "minecraft:gravel"
                                || name == dim.subsurface_block);
                        if carveable {
                            blocks.put(x, y, z, air);
                        }
                    }
                }
            }
        }
    }
}

/// Adds ore, water, and lava pockets (plus dirt/gravel in non-Overworld-stone
/// worlds where [`geology_rock_pockets`] does not run). Runs AFTER all caves
/// so pockets only overwrite existing solid host rock and never float in air.
pub(crate) fn resources(
    dim: &Dimension,
    blocks: &mut Blocks,
    columns: &Columns,
    chunk_x: i32,
    chunk_z: i32,
    min_y: i32,
) {
    let skip_geology_soil = is_overworld_stone_geology(dim);
    let min_valid_y = min_y + i32::from(dim.bedrock);
    let has_layer = |cx: i32, cz: i32| {
        (0..2).any(|i| {
            (0..2).any(|j| {
                dim.layer_value_at(layers::RESOURCES, cx * 16 + i * 15, cz * 16 + j * 15)
                    .unwrap_or(0)
                    > 0
            })
        })
    };
    // Pockets reach up to ~5 blocks, so neighbouring chunks' pockets can
    // cross into this one; every chunk generates the same pockets for a
    // given chunk position, so the halves line up.
    for ncz in chunk_z - 1..=chunk_z + 1 {
        for ncx in chunk_x - 1..=chunk_x + 1 {
            if dim.resources_level == 0 && !has_layer(ncx, ncz) {
                continue;
            }
            let top = top_of_chunk(dim, ncx, ncz);
            for (k, ore) in ORES.iter().enumerate() {
                // Natural Overworld geology already placed vanilla dirt and gravel pockets.
                if skip_geology_soil && matches!(ore.block, "minecraft:dirt" | "minecraft:gravel") {
                    continue;
                }
                let (lo, hi) = (ore.min_y.max(min_y + 1), ore.max_y.min(top));
                if hi < lo {
                    continue;
                }
                let mut rng = Rng::new(
                    dim.seed
                        ^ (ncx as u32 as u64) << 32
                        ^ (ncz as u32 as u64)
                        ^ (k as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15),
                );
                let mean_r = (ore.radius.0 + ore.radius.1) / 2.0;
                let pocket_volume = 4.0 / 3.0 * std::f32::consts::PI * mean_r.powi(3);
                // Pockets for the richest level (15); each is kept with
                // probability level / 15, so level 8 gives Java's amount.
                let expected = ore.promille / 1000.0 * 256.0 * (hi - lo + 1) as f32 / pocket_volume
                    * 15.0
                    / 8.0;
                let count = expected as u32 + (rng.unit() < expected.fract()) as u32;
                for _ in 0..count {
                    let (px, pz) = (
                        ncx * 16 + rng.range(0.0, 16.0) as i32,
                        ncz * 16 + rng.range(0.0, 16.0) as i32,
                    );
                    let py = lo + rng.range(0.0, (hi - lo + 1) as f32) as i32;
                    let r = rng.range(ore.radius.0, ore.radius.1);
                    let radii = [
                        r * rng.range(0.7, 1.3),
                        r * rng.range(0.6, 1.0),
                        r * rng.range(0.7, 1.3),
                    ];
                    let keep = rng.unit();
                    let level = dim
                        .resources_level
                        .max(dim.layer_value_at(layers::RESOURCES, px, pz).unwrap_or(0));
                    if keep >= level as f32 / 15.0 {
                        continue;
                    }
                    pocket(
                        blocks,
                        columns,
                        ore,
                        (px - chunk_x * 16, py, pz - chunk_z * 16),
                        radii,
                        min_valid_y,
                    );
                }
            }
        }
    }
}

/// Rough top of the terrain in a chunk, from five sample columns.
fn top_of_chunk(dim: &Dimension, cx: i32, cz: i32) -> i32 {
    [(0, 0), (15, 0), (0, 15), (15, 15), (8, 8)]
        .iter()
        .filter_map(|&(i, j)| dim.int_height_at(cx * 16 + i, cz * 16 + j))
        .max()
        .unwrap_or(i32::MIN)
}

fn pocket(
    blocks: &mut Blocks,
    columns: &Columns,
    ore: &Ore,
    (cx, cy, cz): (i32, i32, i32),
    radii: [f32; 3],
    min_valid_y: i32,
) {
    let reach = radii.iter().fold(0.0f32, |a, &b| a.max(b)).ceil() as i32;
    if cx + reach < 0 || cx - reach > 15 || cz + reach < 0 || cz - reach > 15 {
        return;
    }
    let id = blocks.id(ore.block);
    let deepslate_id = ore.deepslate.map(|d| blocks.id(d));
    let is_fluid_spring = matches!(ore.block, "minecraft:water" | "minecraft:lava");

    // Confine fluid springs to interior chunk columns so all 6 neighbors are
    // locally verifiable and springs can never hang exposed in a cave ceiling/wall.
    let (min_xz, max_xz) = if is_fluid_spring { (1, 14) } else { (0, 15) };

    for x in (cx - reach).max(min_xz)..=(cx + reach).min(max_xz) {
        for z in (cz - reach).max(min_xz)..=(cz + reach).min(max_xz) {
            let rock_top = columns.rock_top[z as usize][x as usize];
            let y_lo = (cy - reach).max(min_valid_y);
            let y_hi = (cy + reach).min(if is_fluid_spring {
                rock_top - 1
            } else {
                rock_top
            });
            for y in y_lo..=y_hi {
                let d = ((x - cx) as f32 / radii[0]).powi(2)
                    + ((y - cy) as f32 / radii[1]).powi(2)
                    + ((z - cz) as f32 / radii[2]).powi(2);
                if d > 1.0 {
                    continue;
                }
                let Some(existing) = blocks.get(x, y, z) else {
                    continue;
                };
                let name = blocks.name(existing);
                if !is_ore_host_rock(name) {
                    continue;
                }
                if is_fluid_spring && !is_fully_enclosed_for_fluid(blocks, x, y, z, ore.block) {
                    continue;
                }
                let new = match deepslate_id {
                    Some(deep) if is_deepslate_host(name) => deep,
                    _ => id,
                };
                blocks.put(x, y, z, new);
            }
        }
    }
}

/// Returns true if all 6 neighbors of `(x, y, z)` are solid host rock or the
/// same fluid, ensuring underground water/lava pockets never hang in cave air.
fn is_fully_enclosed_for_fluid(blocks: &Blocks, x: i32, y: i32, z: i32, fluid_block: &str) -> bool {
    const DIRS: [(i32, i32, i32); 6] = [
        (1, 0, 0),
        (-1, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ];
    for (dx, dy, dz) in DIRS {
        let Some(nb_id) = blocks.get(x + dx, y + dy, z + dz) else {
            return false;
        };
        let nb = blocks.name(nb_id);
        if !is_ore_host_rock(nb) && nb != fluid_block {
            return false;
        }
    }
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GeodeVoxel {
    Outside,
    SmoothBasalt,
    Calcite,
    Amethyst,
    BuddingAmethyst,
    InteriorAir,
}

#[derive(Debug, Clone, Copy)]
struct GeodeCrack {
    cx: f32,
    cy: f32,
    cz: f32,
    r_sq: f32,
}

/// Pure, cross-chunk-deterministic classifier for any voxel relative to a geode center.
#[allow(clippy::too_many_arguments)]
fn classify_geode_voxel(
    seed: u64,
    px: i32,
    py: i32,
    pz: i32,
    wx: i32,
    y: i32,
    wz: i32,
    outer_r: i32,
    crack: Option<GeodeCrack>,
) -> GeodeVoxel {
    let dx = (wx - px) as f32;
    let dy = (y - py) as f32;
    let dz = (wz - pz) as f32;
    let dist_sq = dx * dx + dy * dy + dz * dz;
    let r = outer_r as f32;
    let outer_limit = r + 0.15;
    if dist_sq > outer_limit * outer_limit {
        return GeodeVoxel::Outside;
    }
    if let Some(c) = crack {
        let cdx = dx - c.cx;
        let cdy = dy - c.cy;
        let cdz = dz - c.cz;
        if cdx * cdx + cdy * cdy + cdz * cdz <= c.r_sq {
            return GeodeVoxel::InteriorAir;
        }
    }
    let dist = dist_sq.sqrt();
    if dist < r - 2.6 {
        GeodeVoxel::InteriorAir
    } else if dist < r - 1.7 {
        // ~8.33% (1 in 12) budding amethyst, ~91.67% amethyst block (matches vanilla MC 1.21).
        let h = splitmix64(
            seed ^ 0xB0DD_1660_ABCD_EF01
                ^ ((wx as u32 as u64) << 32)
                ^ (wz as u32 as u64)
                ^ ((y as u32 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)),
        );
        if h.is_multiple_of(12) {
            GeodeVoxel::BuddingAmethyst
        } else {
            GeodeVoxel::Amethyst
        }
    } else if dist < r - 0.85 {
        GeodeVoxel::Calcite
    } else {
        GeodeVoxel::SmoothBasalt
    }
}

/// Checks whether a candidate geode at `(px, py, pz)` with `outer_r` is safely
/// underground (`<= surface_y - 10`), above bedrock, and anchored in solid rock
/// (not open ocean/sky, built-in caverns, or user-painted custom caves).
/// Purely deterministic from `dim` and `ctx` so all neighboring chunks agree.
fn geode_location_valid(
    dim: &Dimension,
    ctx: &Context,
    (px, py, pz): (i32, i32, i32),
    outer_r: i32,
    min_y: i32,
    max_y: i32,
) -> bool {
    let min_allowed_y = min_y + i32::from(dim.bedrock) + 1;
    if py - outer_r < min_allowed_y || py + outer_r >= max_y {
        return false;
    }

    let probes = [
        (px, pz),
        (px + outer_r, pz),
        (px - outer_r, pz),
        (px, pz + outer_r),
        (px, pz - outer_r),
    ];
    for (qx, qz) in probes {
        if dim.layer_value_at(layers::VOID, qx, qz) == Some(1) {
            return false;
        }
        let Some(surface_y) = dim.int_height_at(qx, qz) else {
            return false;
        };
        let clamped_surface = surface_y.clamp(min_y, max_y - 1);
        if py + outer_r > clamped_surface - 10 {
            return false;
        }
    }

    // Confirm center is anchored in solid rock rather than floating inside a built-in cavern.
    let center_surface = dim
        .int_height_at(px, pz)
        .unwrap_or(min_y)
        .clamp(min_y, max_y - 1);
    let cavern_ceiling = center_surface - dim.top_layer_depth.max(3);
    if is_cavern_carved_at(dim, &ctx.caverns, px, py, pz, min_y, cavern_ceiling) {
        return false;
    }

    // Avoid colliding with user-painted CustomLayer::Cave regions.
    for custom in ctx.custom_layers {
        let CustomLayer::Cave(cave) = custom else {
            continue;
        };
        let key = custom.layer_key();
        for (qx, qz) in probes {
            if dim.custom_layer_value_at(&key, 0, qx, qz).unwrap_or(0) == 0 {
                continue;
            }
            let Some(raw_surface) = dim.int_height_at(qx, qz) else {
                continue;
            };
            let surface_y = raw_surface.clamp(min_y, max_y - 1);
            if let Some((floor_y, ceil_y)) =
                cave.eval_column(qx, qz, surface_y, 100.0, ctx.world_seed)
            {
                if py + outer_r >= floor_y - 1 && py - outer_r <= ceil_y + 1 {
                    return false;
                }
            }
        }
    }

    true
}

/// Places rare Minecraft 1.21 Overworld amethyst geodes (`y = -58..=30`, ~1 in
/// 24 chunks, radius `4..=6`) with smooth basalt outer shell, calcite middle
/// shell, amethyst/budding_amethyst inner shell, hollow `cave_air` interior
/// (with optional side crack), and inward-facing amethyst crystals on exposed
/// faces of `budding_amethyst`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn geology_geodes(
    dim: &Dimension,
    ctx: &Context,
    blocks: &mut Blocks,
    columns: &Columns,
    chunk_x: i32,
    chunk_z: i32,
    min_y: i32,
    max_y: i32,
) {
    if !is_overworld_stone_geology(dim) {
        return;
    }
    let min_allowed_y = min_y + i32::from(dim.bedrock) + 1;
    let (x0, z0) = (chunk_x * 16, chunk_z * 16);

    for ncz in chunk_z - 1..=chunk_z + 1 {
        for ncx in chunk_x - 1..=chunk_x + 1 {
            let mut rng = Rng::new(
                dim.seed
                    ^ 0xA3E7_4157_0000_0001
                    ^ ((ncx as u32 as u64) << 32)
                    ^ (ncz as u32 as u64),
            );
            // ~1 in 24 chunks, matching vanilla MC 1.21 amethyst geode rarity.
            if rng.unit() >= 1.0 / 24.0 {
                continue;
            }
            let px = ncx * 16 + ((rng.unit() * 16.0) as i32).clamp(0, 15);
            let pz = ncz * 16 + ((rng.unit() * 16.0) as i32).clamp(0, 15);
            let py = -58 + ((rng.unit() * (30 - (-58) + 1) as f32) as i32).clamp(0, 88);
            let outer_r = 4 + (rng.next() % 3) as i32; // 4..=6 blocks

            // Optional side crack (90% chance, biased horizontally like vanilla geodes).
            let crack = if rng.unit() < 0.90 {
                let angle = rng.unit() * std::f32::consts::TAU;
                let dy = rng.range(-0.35, 0.35);
                let horiz = (1.0 - dy * dy).sqrt();
                let dist = (outer_r as f32 - 1.4).max(2.0);
                let cr = rng.range(1.5, 2.0);
                Some(GeodeCrack {
                    cx: angle.cos() * horiz * dist,
                    cy: dy * dist,
                    cz: angle.sin() * horiz * dist,
                    r_sq: cr * cr,
                })
            } else {
                None
            };

            let reach = outer_r + 1;
            let cx = px - x0;
            let cz = pz - z0;
            if cx + reach < 0 || cx - reach > 15 || cz + reach < 0 || cz - reach > 15 {
                continue;
            }

            if !geode_location_valid(dim, ctx, (px, py, pz), outer_r, min_y, max_y) {
                continue;
            }

            let smooth_basalt_id = blocks.id("minecraft:smooth_basalt");
            let calcite_id = blocks.id("minecraft:calcite");
            let amethyst_id = blocks.id("minecraft:amethyst_block");
            let budding_id = blocks.id("minecraft:budding_amethyst");
            let cave_air_id = blocks.id("minecraft:cave_air");

            // Neighbor offset from crystal voxel to parent budding_amethyst -> crystal facing.
            const CRYSTAL_DIRS: [(i32, i32, i32, &str); 6] = [
                (0, -1, 0, "up"),
                (0, 1, 0, "down"),
                (0, 0, 1, "north"),
                (0, 0, -1, "south"),
                (-1, 0, 0, "east"),
                (1, 0, 0, "west"),
            ];

            for lx in (cx - reach).max(0)..=(cx + reach).min(15) {
                let wx = x0 + lx;
                for lz in (cz - reach).max(0)..=(cz + reach).min(15) {
                    let wz = z0 + lz;
                    let max_col_y = (columns.height[lz as usize][lx as usize] - 6).min(max_y - 1);
                    let y0 = (py - reach).max(min_allowed_y);
                    let y1 = (py + reach).min(max_col_y);
                    for y in y0..=y1 {
                        if blocks
                            .get(lx, y, lz)
                            .is_some_and(|id| blocks.name(id) == "minecraft:bedrock")
                        {
                            continue;
                        }
                        match classify_geode_voxel(dim.seed, px, py, pz, wx, y, wz, outer_r, crack)
                        {
                            GeodeVoxel::Outside => {}
                            GeodeVoxel::SmoothBasalt => blocks.put(lx, y, lz, smooth_basalt_id),
                            GeodeVoxel::Calcite => blocks.put(lx, y, lz, calcite_id),
                            GeodeVoxel::Amethyst => blocks.put(lx, y, lz, amethyst_id),
                            GeodeVoxel::BuddingAmethyst => blocks.put(lx, y, lz, budding_id),
                            GeodeVoxel::InteriorAir => {
                                // Check if any adjacent shell block is budding_amethyst to attach a crystal.
                                let mut attach_facings: [&str; 6] = [""; 6];
                                let mut n_attach = 0usize;
                                for (ox, oy, oz, facing) in CRYSTAL_DIRS {
                                    if classify_geode_voxel(
                                        dim.seed,
                                        px,
                                        py,
                                        pz,
                                        wx + ox,
                                        y + oy,
                                        wz + oz,
                                        outer_r,
                                        crack,
                                    ) == GeodeVoxel::BuddingAmethyst
                                    {
                                        attach_facings[n_attach] = facing;
                                        n_attach += 1;
                                    }
                                }
                                if n_attach > 0 {
                                    let h = splitmix64(
                                        dim.seed
                                            ^ 0xC275_7A15_1234_5678
                                            ^ ((wx as u32 as u64) << 32)
                                            ^ (wz as u32 as u64)
                                            ^ ((y as u32 as u64)
                                                .wrapping_mul(0x517C_C1B7_2722_0A95)),
                                    );
                                    let facing = attach_facings[(h as usize) % n_attach];
                                    let crystal_block = match (h >> 8) % 10 {
                                        0..=2 => Some(format!(
                                            "minecraft:amethyst_cluster[facing={facing}]"
                                        )),
                                        3..=4 => Some(format!(
                                            "minecraft:large_amethyst_bud[facing={facing}]"
                                        )),
                                        5..=6 => Some(format!(
                                            "minecraft:medium_amethyst_bud[facing={facing}]"
                                        )),
                                        7..=8 => Some(format!(
                                            "minecraft:small_amethyst_bud[facing={facing}]"
                                        )),
                                        _ => None,
                                    };
                                    if let Some(spec) = crystal_block {
                                        let cid = blocks.id(&spec);
                                        blocks.put(lx, y, lz, cid);
                                    } else {
                                        blocks.put(lx, y, lz, cave_air_id);
                                    }
                                } else {
                                    blocks.put(lx, y, lz, cave_air_id);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
