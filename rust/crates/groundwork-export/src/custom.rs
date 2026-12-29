//! Exporters for user-defined custom layers: Ores, Caves, Ground Cover, Plants, and Objects.

use crate::chunk::{Biomes3D, Blocks, Context};
use crate::underground::Columns;
use groundwork_core::dimension::split;
use groundwork_core::noise::splitmix64;
use groundwork_core::{
    biomes, layers, BlockSpec, CaveFillMode, CaveLayer, CollideMode, CustomLayer, CustomObject,
    CustomObjectLayer, Dimension, EdgeShape, GroundCoverLayer, LeafDecayMode, ObjectPlacement,
    OreDistribution, OreEntry, OresLayer, PlantEntry, PlantKind, PlantSpecies, PlantsLayer,
    ReplaceUnderground, Tile, WaterlogMode,
};
use std::collections::{BTreeSet, HashMap, VecDeque};

/// Maximum search radius for ground cover edge tapering.
const MAX_EDGE_WIDTH: u32 = 32;
/// Maximum cross-chunk scan margin for custom objects.
const MAX_OBJECT_REACH: i32 = 64;
/// Maximum downward extension depth for `CustomObject::extend_foundation`.
const MAX_FOUNDATION_DEPTH: i32 = 32;

/// Stable FNV-1a 64-bit hash used to salt per-layer RNG streams from `layer.id`.
fn fnv1a64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in s.as_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Deterministic per-column hash for a custom layer, independent of chunk boundaries.
fn layer_column_hash(seed: u64, layer_salt: u64, x: i32, z: i32) -> u64 {
    splitmix64(seed ^ layer_salt ^ (((x as u32 as u64) << 32) | (z as u32 as u64)))
}

/// Strips `[properties]` and any leading `minecraft:` namespace from a block state string.
fn strip_mc(name: &str) -> &str {
    let base = name.split('[').next().unwrap_or(name).trim();
    base.strip_prefix("minecraft:").unwrap_or(base)
}

/// Canonicalizes a block name to `namespace:id` without properties.
fn canonical_block_name(raw: &str) -> String {
    let base = raw.split('[').next().unwrap_or(raw).trim();
    if base.is_empty() {
        "minecraft:air".to_owned()
    } else if base.contains(':') {
        base.to_owned()
    } else {
        format!("minecraft:{base}")
    }
}

fn is_air_name(name: &str) -> bool {
    matches!(strip_mc(name), "air" | "cave_air" | "void_air")
}

fn is_fluid_name(name: &str) -> bool {
    matches!(strip_mc(name), "water" | "lava" | "bubble_column")
}

fn is_fluid_or_ice(name: &str) -> bool {
    matches!(strip_mc(name), "water" | "lava" | "bubble_column" | "ice")
}

/// Returns true for blocks considered solid for object collision, turf burying, and underground rules.
pub(crate) fn is_solid_block(name: &str) -> bool {
    let id = strip_mc(name);
    !is_air_name(name)
        && !is_fluid_name(name)
        && !is_surface_vegetation(name)
        && !matches!(id, "snow" | "fire" | "soul_fire" | "light")
}

/// Returns true for solid non-bedrock terrain blocks that cave floor/ceiling/wall materials may coat.
fn is_cave_coatable_solid(name: &str) -> bool {
    strip_mc(name) != "bedrock" && is_solid_block(name)
}

/// Natural underground stone blocks replaceable by [`OresLayer`] veins.
fn is_ore_host_stone(name: &str) -> bool {
    crate::underground::is_ore_host_rock(name)
}

/// Host blocks that trigger automatic `OreEntry::deepslate_block` substitution.
fn is_deepslate_host(name: &str) -> bool {
    matches!(strip_mc(name), "deepslate" | "tuff")
}

fn is_leaf_block(name: &str) -> bool {
    strip_mc(name).ends_with("_leaves")
}

/// Wood/log blocks that anchor leaf decay distance (`distance=1` on adjacent leaves).
fn is_log_or_wood_block(name: &str) -> bool {
    let id = strip_mc(name);
    id.ends_with("_log")
        || id.ends_with("_wood")
        || id.ends_with("_stem")
        || id.ends_with("_hyphae")
        || matches!(
            id,
            "mangrove_roots" | "muddy_mangrove_roots" | "bamboo_block" | "stripped_bamboo_block"
        )
}

/// Returns true for Minecraft 1.21 blocks that support the `waterlogged` block state property.
fn is_waterloggable(name: &str) -> bool {
    let id = strip_mc(name);
    if id.ends_with("_leaves")
        || id.ends_with("_stairs")
        || id.ends_with("_slab")
        || id.ends_with("_fence")
        || id.ends_with("_wall")
        || id.ends_with("_trapdoor")
        || id.ends_with("_sign")
        || id.ends_with("_hanging_sign")
        || id.ends_with("_wall_sign")
        || id.ends_with("_wall_hanging_sign")
        || id.ends_with("_coral")
        || id.ends_with("_coral_fan")
        || id.ends_with("_coral_wall_fan")
        || id.ends_with("_candle")
        || id.ends_with("_amethyst_bud")
        || id.ends_with("_pane")
        || id.ends_with("_grate")
    {
        return true;
    }
    matches!(
        id,
        "chest"
            | "trapped_chest"
            | "ender_chest"
            | "lantern"
            | "soul_lantern"
            | "chain"
            | "iron_bars"
            | "glass_pane"
            | "ladder"
            | "scaffolding"
            | "sea_pickle"
            | "conduit"
            | "campfire"
            | "soul_campfire"
            | "lightning_rod"
            | "pointed_dripstone"
            | "small_dripleaf"
            | "big_dripleaf"
            | "big_dripleaf_stem"
            | "glow_lichen"
            | "hanging_roots"
            | "mangrove_roots"
            | "mangrove_propagule"
            | "amethyst_cluster"
            | "sculk_sensor"
            | "calibrated_sculk_sensor"
            | "sculk_shrieker"
            | "sculk_vein"
            | "decorated_pot"
            | "heavy_core"
            | "bell"
            | "rail"
            | "powered_rail"
            | "detector_rail"
            | "activator_rail"
    )
}

/// Inserts or updates a single block-state property on `spec`.
fn set_block_prop(spec: &mut BlockSpec, key: &str, value: impl Into<String>) {
    if let Some((_, existing)) = spec.properties.iter_mut().find(|(k, _)| k == key) {
        *existing = value.into();
    } else {
        spec.properties.push((key.to_owned(), value.into()));
    }
}

/// Deterministic PRNG used for 3×3-chunk custom ore pocket generation.
struct OreRng(u64);

impl OreRng {
    fn new(seed: u64) -> Self {
        OreRng(splitmix64(seed))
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

/// Applies all [`CustomLayer::Ores`] layers via deterministic 3×3-chunk pocket generation.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ores(
    dim: &Dimension,
    ctx: &Context,
    blocks: &mut Blocks,
    columns: &Columns,
    chunk_x: i32,
    chunk_z: i32,
    min_y: i32,
    max_y: i32,
) {
    for custom in ctx.custom_layers {
        let CustomLayer::Ores(layer) = custom else {
            continue;
        };
        let key = custom.layer_key();
        apply_ores_layer(
            dim,
            layer,
            &key,
            ctx.world_seed,
            blocks,
            columns,
            chunk_x,
            chunk_z,
            min_y,
            max_y,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_ores_layer(
    dim: &Dimension,
    layer: &OresLayer,
    key: &str,
    world_seed: u64,
    blocks: &mut Blocks,
    columns: &Columns,
    chunk_x: i32,
    chunk_z: i32,
    min_y: i32,
    max_y: i32,
) {
    if layer.entries.is_empty() {
        return;
    }

    let (x0, z0) = (chunk_x * 16, chunk_z * 16);
    let (tx0, tx1) = (split(x0 - 16).0, split(x0 + 31).0);
    let (tz0, tz1) = (split(z0 - 16).0, split(z0 + 31).0);
    let any_tile_painted = (tz0..=tz1).any(|ty| {
        (tx0..=tx1).any(|tx| {
            dim.tile(tx, ty)
                .is_some_and(|t| t.has_custom_layer_data(key))
        })
    });
    if !any_tile_painted {
        return;
    }

    let min_valid_y = min_y + i32::from(dim.bedrock);
    let salt = fnv1a64(&layer.id) ^ 0x4F52_4553_0000_0001;

    // Generate pockets in the 3×3 chunk neighborhood so veins cross chunk borders seamlessly.
    for ncz in chunk_z - 1..=chunk_z + 1 {
        for ncx in chunk_x - 1..=chunk_x + 1 {
            for (k, entry) in layer.entries.iter().enumerate() {
                if entry.intensity <= 0.0 || entry.vein_size == 0 {
                    continue;
                }
                let mut rng = OreRng::new(
                    world_seed
                        ^ salt
                        ^ ((ncx as u32 as u64) << 32)
                        ^ (ncz as u32 as u64)
                        ^ (k as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15),
                );
                let var_pct = entry.variation.clamp(0.0, 50.0) / 100.0;
                let var_factor = if var_pct > 0.0 {
                    1.0 + (rng.unit() * 2.0 - 1.0) * var_pct
                } else {
                    1.0
                };
                let expected = (entry.intensity.clamp(0.0, 100.0) * var_factor).max(0.0);
                let attempts = expected.floor() as u32 + u32::from(rng.unit() < expected.fract());

                let lo = entry.min_y.min(entry.max_y);
                let hi = entry.min_y.max(entry.max_y);
                let span = (hi - lo) as f32 + 1.0;
                let vein_size = entry.vein_size.clamp(1, 64);

                for _ in 0..attempts {
                    let px = ncx * 16 + ((rng.unit() * 16.0) as i32).clamp(0, 15);
                    let pz = ncz * 16 + ((rng.unit() * 16.0) as i32).clamp(0, 15);
                    let t = match entry.distribution {
                        OreDistribution::Uniform => rng.unit(),
                        OreDistribution::Triangle => (rng.unit() + rng.unit()) * 0.5,
                    };
                    let py = (lo + (t * span).floor() as i32).clamp(lo, hi);

                    let jx = rng.range(0.85, 1.25);
                    let jy = rng.range(0.75, 1.15);
                    let jz = rng.range(0.85, 1.25);
                    let keep = rng.unit();

                    let strength = dim.custom_layer_value_at(key, 0, px, pz).unwrap_or(0);
                    if strength == 0 || keep >= strength as f32 / 15.0 {
                        continue;
                    }
                    if dim.layer_value_at(layers::VOID, px, pz) == Some(1) {
                        continue;
                    }

                    let radii = if vein_size == 1 {
                        [0.5, 0.5, 0.5]
                    } else {
                        let base_r = ((3.0 * vein_size as f32) / (4.0 * std::f32::consts::PI))
                            .cbrt()
                            .max(0.85);
                        [base_r * jx, base_r * jy, base_r * jz]
                    };

                    place_ore_vein(
                        blocks,
                        columns,
                        entry,
                        (px - x0, py, pz - z0),
                        radii,
                        min_valid_y,
                        max_y,
                    );
                }
            }
        }
    }
}

fn place_ore_vein(
    blocks: &mut Blocks,
    columns: &Columns,
    entry: &OreEntry,
    (cx, cy, cz): (i32, i32, i32),
    radii: [f32; 3],
    min_valid_y: i32,
    max_y: i32,
) {
    let reach = radii.iter().fold(0.0f32, |a, &b| a.max(b)).ceil() as i32;
    if cx + reach < 0 || cx - reach > 15 || cz + reach < 0 || cz - reach > 15 {
        return;
    }
    if cy + reach < min_valid_y || cy - reach >= max_y {
        return;
    }

    let ore_id = blocks.id(&entry.block);
    let deepslate_id = entry.deepslate_block.as_deref().map(|d| blocks.id(d));

    for lx in (cx - reach).max(0)..=(cx + reach).min(15) {
        for lz in (cz - reach).max(0)..=(cz + reach).min(15) {
            let max_col_y = columns.height[lz as usize][lx as usize].min(max_y - 1);
            let y0 = (cy - reach).max(min_valid_y);
            let y1 = (cy + reach).min(max_col_y);
            for y in y0..=y1 {
                let d = ((lx - cx) as f32 / radii[0]).powi(2)
                    + ((y - cy) as f32 / radii[1]).powi(2)
                    + ((lz - cz) as f32 / radii[2]).powi(2);
                if d > 1.0 {
                    continue;
                }
                let Some(existing) = blocks.get(lx, y, lz) else {
                    continue;
                };
                let name = blocks.name(existing);
                if !is_ore_host_stone(name) {
                    continue;
                }
                let chosen = match deepslate_id {
                    Some(deep) if is_deepslate_host(name) => deep,
                    _ => ore_id,
                };
                blocks.put(lx, y, lz, chosen);
            }
        }
    }
}

/// Applies all [`CustomLayer::Cave`] layers to the chunk, carving tunnels/caverns,
/// coating floors/ceilings/walls, and writing 3D cave biome overrides.
#[allow(clippy::too_many_arguments)]
pub(crate) fn caves(
    dim: &Dimension,
    ctx: &Context,
    blocks: &mut Blocks,
    columns: &Columns,
    biomes_3d: &mut Biomes3D,
    problems: &mut BTreeSet<String>,
    chunk_x: i32,
    chunk_z: i32,
    min_y: i32,
    max_y: i32,
) {
    for custom in ctx.custom_layers {
        let CustomLayer::Cave(layer) = custom else {
            continue;
        };
        let key = custom.layer_key();
        apply_cave_layer(
            dim,
            layer,
            &key,
            ctx.world_seed,
            blocks,
            columns,
            biomes_3d,
            problems,
            chunk_x,
            chunk_z,
            min_y,
            max_y,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_cave_layer(
    dim: &Dimension,
    cave: &CaveLayer,
    key: &str,
    world_seed: u64,
    blocks: &mut Blocks,
    columns: &Columns,
    biomes_3d: &mut Biomes3D,
    problems: &mut BTreeSet<String>,
    chunk_x: i32,
    chunk_z: i32,
    min_y: i32,
    max_y: i32,
) {
    let (x0, z0) = (chunk_x * 16, chunk_z * 16);
    // Include a 1-block margin so wall_material coats walls bordering caves in adjacent chunks.
    let (tx0, tx1) = (split(x0 - 1).0, split(x0 + 16).0);
    let (tz0, tz1) = (split(z0 - 1).0, split(z0 + 16).0);
    let any_tile_painted = (tz0..=tz1).any(|ty| {
        (tx0..=tx1).any(|tx| {
            dim.tile(tx, ty)
                .is_some_and(|t| t.has_custom_layer_data(key))
        })
    });
    if !any_tile_painted {
        return;
    }

    let min_valid_y = min_y + i32::from(dim.bedrock);
    let max_valid_y = max_y - 1;
    if min_valid_y > max_valid_y {
        return;
    }

    let max_wall = cave
        .wall_bottom_width
        .max(cave.wall_top_width)
        .min(MAX_EDGE_WIDTH) as i32;

    // Precompute carved (floor_y, ceiling_y, edge_dist) across an 18×18 grid (-1..=16).
    let mut spans: [[Option<(i32, i32, f32)>; 18]; 18] = [[None; 18]; 18];
    let mut any_carved = false;
    for (gz, row) in spans.iter_mut().enumerate() {
        let wz = z0 + gz as i32 - 1;
        for (gx, slot) in row.iter_mut().enumerate() {
            let wx = x0 + gx as i32 - 1;
            if dim.custom_layer_value_at(key, 0, wx, wz).unwrap_or(0) == 0 {
                continue;
            }
            if dim.layer_value_at(layers::VOID, wx, wz) == Some(1) {
                continue;
            }
            let Some(raw_surface) = dim.int_height_at(wx, wz) else {
                continue;
            };
            let surface_y = raw_surface.clamp(min_y, max_y - 1);
            let edge_dist = if max_wall > 0 {
                nearest_unpainted_distance(dim, key, wx, wz, max_wall)
                    .unwrap_or((max_wall + 1) as f32)
            } else {
                1.0
            };
            let Some((raw_floor, raw_ceil)) =
                cave.eval_column(wx, wz, surface_y, edge_dist, world_seed)
            else {
                continue;
            };
            if raw_ceil < min_valid_y || raw_floor > max_valid_y {
                continue;
            }
            let floor_y = raw_floor.clamp(min_valid_y, max_valid_y);
            let ceiling_y = raw_ceil.clamp(min_valid_y, max_valid_y);
            if floor_y <= ceiling_y {
                *slot = Some((floor_y, ceiling_y, edge_dist));
                any_carved = true;
            }
        }
    }
    if !any_carved {
        return;
    }

    let resolved_biome = if cave.biome == biomes::BIOME_AUTO {
        None
    } else if biomes::modern_id(cave.biome).is_some() {
        Some(cave.biome)
    } else {
        problems.insert(format!(
            "cave biome id {} has no Minecraft 1.18+ equivalent; exported as plains",
            cave.biome
        ));
        Some(1)
    };

    let air_id = blocks.id("minecraft:air");
    let flood_id = if cave.flood {
        Some(blocks.id(if cave.flood_with_lava {
            "minecraft:lava"
        } else {
            "minecraft:water"
        }))
    } else {
        None
    };
    let fixed_fill_id = match &cave.fill {
        CaveFillMode::CaveAir => Some(blocks.id("minecraft:cave_air")),
        CaveFillMode::Air => Some(air_id),
        CaveFillMode::Light(lvl) => {
            let clamped = (*lvl).min(15);
            Some(blocks.id(&format!("minecraft:light[level={clamped}]")))
        }
        CaveFillMode::Custom(_) => None,
    };

    // Pass 1: Carve cave interior, handle fluid clearing/flooding, and apply 3D cave biome.
    for lz in 0..16i32 {
        let wz = z0 + lz;
        for lx in 0..16i32 {
            let wx = x0 + lx;
            let Some((floor_y, ceiling_y, _)) = spans[(lz + 1) as usize][(lx + 1) as usize] else {
                continue;
            };
            let surface_y = columns.height[lz as usize][lx as usize];

            // Clear surface fluids above a breached cave when `remove_water_or_lava` is enabled.
            if cave.remove_water_or_lava {
                let breaches_fluid = ceiling_y >= surface_y
                    || blocks
                        .get(lx, ceiling_y, lz)
                        .is_some_and(|id| is_fluid_or_ice(blocks.name(id)))
                    || blocks
                        .get(lx, ceiling_y + 1, lz)
                        .is_some_and(|id| is_fluid_or_ice(blocks.name(id)));
                if breaches_fluid {
                    let mut y = ceiling_y + 1;
                    while y < max_y {
                        let Some(id) = blocks.get(lx, y, lz) else {
                            break;
                        };
                        if !is_fluid_or_ice(blocks.name(id)) {
                            break;
                        }
                        blocks.put(lx, y, lz, air_id);
                        y += 1;
                    }
                }
            }

            // Clear floating surface snow/plants when the cave breaches the surface.
            if ceiling_y >= surface_y {
                let mut y = ceiling_y + 1;
                while y < max_y {
                    let Some(id) = blocks.get(lx, y, lz) else {
                        break;
                    };
                    let name = blocks.name(id);
                    if !is_surface_vegetation(name) && strip_mc(name) != "snow" {
                        break;
                    }
                    blocks.put(lx, y, lz, air_id);
                    y += 1;
                }
            }

            for y in floor_y..=ceiling_y {
                if let Some(fid) = flood_id {
                    if y <= cave.flood_level {
                        blocks.put(lx, y, lz, fid);
                        continue;
                    }
                }
                if !cave.remove_water_or_lava
                    && blocks
                        .get(lx, y, lz)
                        .is_some_and(|id| is_fluid_or_ice(blocks.name(id)))
                {
                    continue;
                }
                let fill_id = match fixed_fill_id {
                    Some(id) => id,
                    None => match &cave.fill {
                        CaveFillMode::Custom(mat) => {
                            let sampled = mat.sample(wx, y, wz, world_seed);
                            blocks.id(sampled)
                        }
                        _ => air_id,
                    },
                };
                blocks.put(lx, y, lz, fill_id);
            }

            if let Some(biome_id) = resolved_biome {
                let bx = (lx / 4) as usize;
                let bz = (lz / 4) as usize;
                for cell_y in floor_y.div_euclid(4)..=ceiling_y.div_euclid(4) {
                    biomes_3d.set_biome_3d(bx, cell_y, bz, biome_id);
                }
            }
        }
    }

    // Pass 2: Coat wall, floor, and ceiling materials onto bordering solid terrain blocks.
    if cave.wall_material.is_none()
        && cave.floor_material.is_none()
        && cave.ceiling_material.is_none()
    {
        return;
    }

    for lz in 0..16i32 {
        let wz = z0 + lz;
        let gz = (lz + 1) as usize;
        for lx in 0..16i32 {
            let wx = x0 + lx;
            let gx = (lx + 1) as usize;
            let own = spans[gz][gx];

            if let Some(ref wall_mat) = cave.wall_material {
                let neighbors = [
                    spans[gz][gx - 1],
                    spans[gz][gx + 1],
                    spans[gz - 1][gx],
                    spans[gz + 1][gx],
                ];
                let mut n_lo = i32::MAX;
                let mut n_hi = i32::MIN;
                for n in neighbors.into_iter().flatten() {
                    n_lo = n_lo.min(n.0);
                    n_hi = n_hi.max(n.1);
                }
                if n_lo <= n_hi {
                    for y in n_lo.max(min_valid_y)..=n_hi.min(max_valid_y) {
                        if own.is_some_and(|(fy, cy, _)| y >= fy && y <= cy) {
                            continue;
                        }
                        let borders_carved = neighbors
                            .into_iter()
                            .flatten()
                            .any(|(nf, nc, _)| y >= nf && y <= nc);
                        if !borders_carved {
                            continue;
                        }
                        if blocks
                            .get(lx, y, lz)
                            .is_some_and(|id| is_cave_coatable_solid(blocks.name(id)))
                        {
                            let sampled = wall_mat.sample(wx, y, wz, world_seed);
                            let id = blocks.id(sampled);
                            blocks.put(lx, y, lz, id);
                        }
                    }
                }
                // Coat tapered bottom/top wall slopes when within the wall width band.
                if let Some((floor_y, ceiling_y, edge_dist)) = own {
                    if cave.wall_bottom_width > 0
                        && edge_dist <= cave.wall_bottom_width as f32
                        && floor_y > min_valid_y
                        && blocks
                            .get(lx, floor_y - 1, lz)
                            .is_some_and(|id| is_cave_coatable_solid(blocks.name(id)))
                    {
                        let sampled = wall_mat.sample(wx, floor_y - 1, wz, world_seed);
                        let id = blocks.id(sampled);
                        blocks.put(lx, floor_y - 1, lz, id);
                    }
                    if cave.wall_top_width > 0
                        && edge_dist <= cave.wall_top_width as f32
                        && ceiling_y + 1 < max_y
                        && blocks
                            .get(lx, ceiling_y + 1, lz)
                            .is_some_and(|id| is_cave_coatable_solid(blocks.name(id)))
                    {
                        let sampled = wall_mat.sample(wx, ceiling_y + 1, wz, world_seed);
                        let id = blocks.id(sampled);
                        blocks.put(lx, ceiling_y + 1, lz, id);
                    }
                }
            }

            if let Some(ref floor_mat) = cave.floor_material {
                if let Some((floor_y, _, _)) = own {
                    let fy = floor_y - 1;
                    if fy >= min_valid_y
                        && blocks
                            .get(lx, fy, lz)
                            .is_some_and(|id| is_cave_coatable_solid(blocks.name(id)))
                    {
                        let sampled = floor_mat.sample(wx, fy, wz, world_seed);
                        let id = blocks.id(sampled);
                        blocks.put(lx, fy, lz, id);
                    }
                }
            }

            if let Some(ref ceil_mat) = cave.ceiling_material {
                if let Some((_, ceiling_y, _)) = own {
                    let cy = ceiling_y + 1;
                    if cy < max_y
                        && blocks
                            .get(lx, cy, lz)
                            .is_some_and(|id| is_cave_coatable_solid(blocks.name(id)))
                    {
                        let sampled = ceil_mat.sample(wx, cy, wz, world_seed);
                        let id = blocks.id(sampled);
                        blocks.put(lx, cy, lz, id);
                    }
                }
            }
        }
    }
}

/// Returns true if `name` is a built-in or custom surface plant block.
fn is_surface_vegetation(name: &str) -> bool {
    let id = name.split('[').next().unwrap_or(name);
    matches!(
        id,
        "minecraft:short_grass"
            | "minecraft:tall_grass"
            | "minecraft:fern"
            | "minecraft:large_fern"
            | "minecraft:dead_bush"
            | "minecraft:dandelion"
            | "minecraft:poppy"
            | "minecraft:blue_orchid"
            | "minecraft:allium"
            | "minecraft:azure_bluet"
            | "minecraft:red_tulip"
            | "minecraft:orange_tulip"
            | "minecraft:white_tulip"
            | "minecraft:pink_tulip"
            | "minecraft:oxeye_daisy"
            | "minecraft:cornflower"
            | "minecraft:lily_of_the_valley"
            | "minecraft:wither_rose"
            | "minecraft:torchflower"
            | "minecraft:pink_petals"
            | "minecraft:sunflower"
            | "minecraft:lilac"
            | "minecraft:rose_bush"
            | "minecraft:peony"
            | "minecraft:pitcher_plant"
            | "minecraft:brown_mushroom"
            | "minecraft:red_mushroom"
            | "minecraft:wheat"
            | "minecraft:carrots"
            | "minecraft:potatoes"
            | "minecraft:beetroots"
            | "minecraft:bamboo"
            | "minecraft:sugar_cane"
            | "minecraft:cactus"
            | "minecraft:sweet_berry_bush"
            | "minecraft:seagrass"
            | "minecraft:tall_seagrass"
            | "minecraft:kelp"
            | "minecraft:kelp_plant"
            | "minecraft:lily_pad"
            | "minecraft:crimson_fungus"
            | "minecraft:warped_fungus"
            | "minecraft:crimson_roots"
            | "minecraft:warped_roots"
            | "minecraft:nether_sprouts"
            | "minecraft:open_eyeblossom"
            | "minecraft:closed_eyeblossom"
    )
}

/// Blocks that `extend_foundation` may replace on its way down to solid ground.
fn is_foundation_passable(name: &str) -> bool {
    let id = name.split('[').next().unwrap_or(name);
    matches!(
        id,
        "minecraft:air"
            | "minecraft:cave_air"
            | "minecraft:void_air"
            | "minecraft:water"
            | "minecraft:lava"
            | "minecraft:snow"
    ) || is_surface_vegetation(id)
}

/// Clears a vertical run of surface vegetation starting at `surface_y + 1`,
/// restoring water where submerged and air above water.
fn clear_vegetation_column(
    blocks: &mut Blocks,
    lx: i32,
    lz: i32,
    surface_y: i32,
    water_level: i32,
    lava: bool,
    max_y: i32,
) {
    let air_id = blocks.id("minecraft:air");
    let water_id = blocks.id("minecraft:water");
    let mut y = surface_y + 1;
    while y < max_y {
        let Some(existing) = blocks.get(lx, y, lz) else {
            break;
        };
        if !is_surface_vegetation(blocks.name(existing)) {
            break;
        }
        let replacement = if !lava && y <= water_level {
            water_id
        } else {
            air_id
        };
        blocks.put(lx, y, lz, replacement);
        y += 1;
    }
}

/// Applies all [`CustomLayer::GroundCover`] layers to the chunk.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ground_cover(
    dim: &Dimension,
    tile: &Tile,
    ctx: &Context,
    blocks: &mut Blocks,
    columns: &mut Columns,
    chunk_x: i32,
    chunk_z: i32,
    min_y: i32,
    max_y: i32,
) {
    for custom in ctx.custom_layers {
        let CustomLayer::GroundCover(layer) = custom else {
            continue;
        };
        let key = custom.layer_key();
        apply_ground_cover_layer(
            dim,
            tile,
            layer,
            &key,
            ctx.world_seed,
            blocks,
            columns,
            chunk_x,
            chunk_z,
            min_y,
            max_y,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_ground_cover_layer(
    dim: &Dimension,
    tile: &Tile,
    layer: &GroundCoverLayer,
    key: &str,
    world_seed: u64,
    blocks: &mut Blocks,
    columns: &mut Columns,
    chunk_x: i32,
    chunk_z: i32,
    min_y: i32,
    max_y: i32,
) {
    if layer.thickness == 0 || !tile.has_custom_layer_data(key) {
        return;
    }
    let floor_y = if dim.bedrock { min_y + 1 } else { min_y };
    let taper_radius = if layer.edge_width > 0 && layer.edge_shape != EdgeShape::Sheer {
        layer.edge_width.min(MAX_EDGE_WIDTH) as i32
    } else {
        0
    };
    let full_thickness = layer.thickness.abs();

    for lz in 0..16 {
        for lx in 0..16 {
            let (wx, wz) = (chunk_x * 16 + lx, chunk_z * 16 + lz);
            let (tx, ty) = (split(wx).1, split(wz).1);
            if tile.layer_value(layers::VOID, tx, ty) == 1 {
                continue;
            }
            if tile.custom_layer_value(key, 0, tx, ty) == 0 {
                continue;
            }

            let eff_thickness = if taper_radius > 0 {
                let dist = nearest_unpainted_distance(dim, key, wx, wz, taper_radius);
                match dist {
                    Some(d) => {
                        let t = (d / (layer.edge_width as f32 + 1.0)).clamp(0.0, 1.0);
                        (full_thickness as f32 * layer.edge_shape.profile(t)).round() as i32
                    }
                    None => full_thickness,
                }
            } else {
                full_thickness
            };
            if eff_thickness <= 0 {
                continue;
            }

            let surface_y = columns.height[lz as usize][lx as usize];
            let water = tile.water_level(tx, ty).min(max_y - 1);
            let dirt_id = blocks.id("minecraft:dirt");
            if layer.thickness > 0 {
                let lava = tile.layer_value(layers::FLOOD_WITH_LAVA, tx, ty) == 1;
                clear_vegetation_column(blocks, lx, lz, surface_y, water, lava, max_y);
                let mut new_top = surface_y;
                for step in 1..=eff_thickness {
                    let y = surface_y + step;
                    if y >= max_y {
                        break;
                    }
                    if y < min_y {
                        continue;
                    }
                    let block = layer.material.sample(wx, y, wz, world_seed);
                    let id = blocks.id(block);
                    blocks.put(lx, y, lz, id);
                    new_top = y;
                }
                columns.height[lz as usize][lx as usize] = new_top;
                // Convert any buried grass/podzol/mycelium/dirt_path (including the
                // original surface block beneath solid ground cover) into dirt.
                for y in surface_y.max(min_y)..=new_top {
                    let Some(cur) = blocks.get(lx, y, lz) else {
                        continue;
                    };
                    let cur_name = blocks.name(cur);
                    let buried = blocks
                        .get(lx, y + 1, lz)
                        .is_some_and(|above| is_solid_block(blocks.name(above)));
                    if (buried && crate::chunk::is_surface_turf(cur_name))
                        || (water > y && crate::chunk::is_submerged_turf(cur_name))
                    {
                        blocks.put(lx, y, lz, dirt_id);
                    }
                }
            } else {
                let mut lowest_y = surface_y;
                for step in 0..eff_thickness {
                    let y = surface_y - step;
                    if y < floor_y {
                        break;
                    }
                    if y >= max_y {
                        continue;
                    }
                    let block = layer.material.sample(wx, y, wz, world_seed);
                    let id = blocks.id(block);
                    blocks.put(lx, y, lz, id);
                    lowest_y = y;
                }
                // Convert any buried turf within or directly below the dug cover to dirt.
                let scan_lo = (lowest_y - 1).max(min_y);
                let scan_hi = surface_y.min(max_y - 1);
                for y in scan_lo..=scan_hi {
                    let Some(cur) = blocks.get(lx, y, lz) else {
                        continue;
                    };
                    let cur_name = blocks.name(cur);
                    let buried = blocks
                        .get(lx, y + 1, lz)
                        .is_some_and(|above| is_solid_block(blocks.name(above)));
                    if (buried && crate::chunk::is_surface_turf(cur_name))
                        || (water > y && crate::chunk::is_submerged_turf(cur_name))
                    {
                        blocks.put(lx, y, lz, dirt_id);
                    }
                }
            }
        }
    }
}

/// Returns the Euclidean distance from `(wx, wz)` to the nearest unpainted or
/// Void column within `radius`, or `None` if all columns within `radius` are painted.
fn nearest_unpainted_distance(
    dim: &Dimension,
    key: &str,
    wx: i32,
    wz: i32,
    radius: i32,
) -> Option<f32> {
    let r_sq = radius * radius;
    let mut best_sq = i32::MAX;
    for dz in -radius..=radius {
        let dz_sq = dz * dz;
        if dz_sq >= best_sq {
            continue;
        }
        for dx in -radius..=radius {
            if dx == 0 && dz == 0 {
                continue;
            }
            let d_sq = dx * dx + dz_sq;
            if d_sq > r_sq || d_sq >= best_sq {
                continue;
            }
            let (nx, nz) = (wx + dx, wz + dz);
            let unpainted = match dim.custom_layer_value_at(key, 0, nx, nz) {
                Some(0) => true,
                Some(_) => dim.layer_value_at(layers::VOID, nx, nz) == Some(1),
                None => false,
            };
            if unpainted {
                best_sq = d_sq;
            }
        }
    }
    (best_sq < i32::MAX).then(|| (best_sq as f32).sqrt())
}

/// Applies all [`CustomLayer::Plants`] layers to the chunk.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plants(
    tile: &Tile,
    ctx: &Context,
    blocks: &mut Blocks,
    columns: &Columns,
    chunk_x: i32,
    chunk_z: i32,
    max_y: i32,
) {
    for custom in ctx.custom_layers {
        let CustomLayer::Plants(layer) = custom else {
            continue;
        };
        let key = custom.layer_key();
        apply_plants_layer(
            tile,
            layer,
            &key,
            ctx.world_seed,
            blocks,
            columns,
            chunk_x,
            chunk_z,
            max_y,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_plants_layer(
    tile: &Tile,
    layer: &PlantsLayer,
    key: &str,
    world_seed: u64,
    blocks: &mut Blocks,
    columns: &Columns,
    chunk_x: i32,
    chunk_z: i32,
    max_y: i32,
) {
    if !tile.has_custom_layer_data(key) {
        return;
    }
    let total_weight: u64 = layer.plants.iter().map(|p| p.weight as u64).sum();
    if total_weight == 0 && !layer.clear_existing {
        return;
    }
    let salt = fnv1a64(&layer.id) ^ 0x504C_414E_5453_0001;

    for lz in 0..16 {
        for lx in 0..16 {
            let (wx, wz) = (chunk_x * 16 + lx, chunk_z * 16 + lz);
            let (tx, ty) = (split(wx).1, split(wz).1);
            if tile.layer_value(layers::VOID, tx, ty) == 1 {
                continue;
            }
            let strength = tile.custom_layer_value(key, 0, tx, ty);
            if strength == 0 {
                continue;
            }

            let surface_y = columns.height[lz as usize][lx as usize];
            let water = tile.water_level(tx, ty).min(max_y - 1);
            let lava = tile.layer_value(layers::FLOOD_WITH_LAVA, tx, ty) == 1;
            let frost = tile.layer_value(layers::FROST, tx, ty) == 1;
            let underwater = water > surface_y;

            if layer.clear_existing {
                clear_vegetation_column(blocks, lx, lz, surface_y, water, lava, max_y);
            }
            if total_weight == 0 || lava {
                continue;
            }

            let h = layer_column_hash(world_seed, salt, wx, wz);
            let roll = (h & 0xFFFF) as f32 / 65536.0;
            // Nibble 1..=15 scales linearly up to 100% coverage at strength 15.
            if roll >= strength as f32 / 15.0 {
                continue;
            }

            let h2 = splitmix64(h ^ 0x504C_4E54_1234_5678);
            let entry = pick_weighted_plant(&layer.plants, h2 % total_weight);
            let h3 = splitmix64(h2 ^ 0x4752_4F57_9ABC_DEF0);
            place_custom_plant(
                blocks, lx, lz, surface_y, water, underwater, frost, max_y, entry, h3,
            );
        }
    }
}

fn pick_weighted_plant(entries: &[PlantEntry], mut pick: u64) -> &PlantEntry {
    for entry in entries {
        let w = entry.weight as u64;
        if w == 0 {
            continue;
        }
        if pick < w {
            return entry;
        }
        pick -= w;
    }
    &entries[0]
}

#[allow(clippy::too_many_arguments)]
fn place_custom_plant(
    blocks: &mut Blocks,
    lx: i32,
    lz: i32,
    surface_y: i32,
    water: i32,
    underwater: bool,
    frost: bool,
    max_y: i32,
    entry: &PlantEntry,
    growth_hash: u64,
) {
    let species = entry.species;
    let block_id = species.block_id();

    match species.kind() {
        PlantKind::Single => {
            if underwater || surface_y + 1 >= max_y {
                return;
            }
            let max_g = species.max_growth();
            let id = if species == PlantSpecies::PinkPetals {
                let lo = entry.min_growth.min(max_g);
                let hi = entry.max_growth.min(max_g).max(lo);
                let amount = lo + (growth_hash % (hi - lo + 1) as u64) as u8 + 1;
                blocks.id(&format!("{block_id}[flower_amount={amount}]"))
            } else if max_g > 0 {
                let lo = entry.min_growth.min(max_g);
                let hi = entry.max_growth.min(max_g).max(lo);
                let age = lo + (growth_hash % (hi - lo + 1) as u64) as u8;
                blocks.id(&format!("{block_id}[age={age}]"))
            } else {
                blocks.id(block_id)
            };
            blocks.put(lx, surface_y + 1, lz, id);
        }
        PlantKind::Double => {
            if underwater || surface_y + 2 >= max_y {
                return;
            }
            let lower = blocks.id(&format!("{block_id}[half=lower]"));
            let upper = blocks.id(&format!("{block_id}[half=upper]"));
            blocks.put(lx, surface_y + 1, lz, lower);
            blocks.put(lx, surface_y + 2, lz, upper);
        }
        PlantKind::Stack => {
            if underwater || surface_y + 1 >= max_y {
                return;
            }
            let lo = (entry.min_growth as i32).max(1);
            let hi = (entry.max_growth as i32).max(lo);
            let height = lo + (growth_hash % (hi - lo + 1) as u64) as i32;
            let id = blocks.id(block_id);
            for step in 1..=height {
                let y = surface_y + step;
                if y >= max_y {
                    break;
                }
                blocks.put(lx, y, lz, id);
            }
        }
        PlantKind::Floating => {
            if !underwater || frost || water + 1 >= max_y {
                return;
            }
            let id = blocks.id(block_id);
            blocks.put(lx, water + 1, lz, id);
        }
        PlantKind::Underwater => {
            if !underwater {
                return;
            }
            let water_depth = water - surface_y;
            match species {
                PlantSpecies::Kelp => {
                    let min_h = (entry.min_growth as i32).max(1);
                    let max_h = if entry.max_growth > 0 {
                        (entry.max_growth as i32).max(min_h)
                    } else {
                        water_depth
                    };
                    let height = (min_h + (growth_hash % (max_h - min_h + 1) as u64) as i32)
                        .min(water_depth);
                    let stem = blocks.id("minecraft:kelp_plant");
                    let tip = blocks.id("minecraft:kelp");
                    for step in 1..=height {
                        let y = surface_y + step;
                        if y >= max_y {
                            break;
                        }
                        blocks.put(lx, y, lz, if step == height { tip } else { stem });
                    }
                }
                PlantSpecies::TallSeagrass => {
                    if water_depth < 2 || surface_y + 2 >= max_y {
                        return;
                    }
                    let lower = blocks.id("minecraft:tall_seagrass[half=lower]");
                    let upper = blocks.id("minecraft:tall_seagrass[half=upper]");
                    blocks.put(lx, surface_y + 1, lz, lower);
                    blocks.put(lx, surface_y + 2, lz, upper);
                }
                _ => {
                    if surface_y + 1 >= max_y {
                        return;
                    }
                    let id = blocks.id(block_id);
                    blocks.put(lx, surface_y + 1, lz, id);
                }
            }
        }
    }
}

/// Applies all [`CustomLayer::Objects`] layers to the chunk, scanning anchors
/// across chunk borders so objects cross chunks seamlessly.
#[allow(clippy::too_many_arguments)]
pub(crate) fn objects(
    dim: &Dimension,
    ctx: &Context,
    blocks: &mut Blocks,
    columns: &Columns,
    chunk_x: i32,
    chunk_z: i32,
    min_y: i32,
    max_y: i32,
) {
    for custom in ctx.custom_layers {
        let CustomLayer::Objects(layer) = custom else {
            continue;
        };
        let key = custom.layer_key();
        apply_object_layer(
            dim,
            layer,
            &key,
            ctx.world_seed,
            blocks,
            columns,
            chunk_x,
            chunk_z,
            min_y,
            max_y,
        );
    }
}

/// Maximum horizontal distance from `(0, 0)` that any block of `obj` can reach
/// under arbitrary 90-degree rotations and X mirroring.
fn object_horizontal_reach(obj: &CustomObject) -> i32 {
    obj.blocks
        .iter()
        .map(|b| {
            (b.dx + obj.offset[0])
                .abs()
                .max((b.dz + obj.offset[2]).abs())
        })
        .max()
        .unwrap_or(0)
}

fn pick_weighted_object(objects: &[CustomObject], mut pick: u64) -> (usize, &CustomObject) {
    for (idx, obj) in objects.iter().enumerate() {
        let freq = obj.frequency as u64;
        if freq == 0 {
            continue;
        }
        if pick < freq {
            return (idx, obj);
        }
        pick -= freq;
    }
    (0, &objects[0])
}

/// Computes exact 6-neighbor Manhattan BFS leaf decay distances (`1..=7`) from all
/// log/wood blocks across the full object block map.
///
/// 6-neighbor Manhattan distance is invariant under 90° rotations and reflections, so
/// this runs once per object and indexes 1-to-1 with `obj.blocks` / `obj.rotated_blocks`.
fn compute_object_leaf_distances(obj: &CustomObject, replace_air: Option<&str>) -> Vec<u8> {
    const DIRS: [(i32, i32, i32); 6] = [
        (1, 0, 0),
        (-1, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ];

    // Last block at a coordinate wins, matching placement order.
    let mut leaves: HashMap<(i32, i32, i32), u8> = HashMap::new();
    let mut logs: Vec<(i32, i32, i32)> = Vec::new();
    let mut block_kind: HashMap<(i32, i32, i32), u8> = HashMap::with_capacity(obj.blocks.len());
    const KIND_OTHER: u8 = 0;
    const KIND_LOG: u8 = 1;
    const KIND_LEAF: u8 = 2;

    for b in &obj.blocks {
        let pos = (b.dx, b.dy, b.dz);
        let canon = canonical_block_name(&b.block);
        if replace_air == Some(canon.as_str()) {
            block_kind.insert(pos, KIND_OTHER);
        } else if is_log_or_wood_block(&canon) {
            block_kind.insert(pos, KIND_LOG);
        } else if is_leaf_block(&canon) {
            block_kind.insert(pos, KIND_LEAF);
        } else {
            block_kind.insert(pos, KIND_OTHER);
        }
    }

    for (&pos, &kind) in &block_kind {
        match kind {
            KIND_LOG => logs.push(pos),
            KIND_LEAF => {
                leaves.insert(pos, 7);
            }
            _ => {}
        }
    }

    if !leaves.is_empty() && !logs.is_empty() {
        let mut queue: VecDeque<((i32, i32, i32), u8)> = VecDeque::new();
        for (lx, ly, lz) in logs {
            for (ox, oy, oz) in DIRS {
                let npos = (lx + ox, ly + oy, lz + oz);
                if let Some(dist) = leaves.get_mut(&npos) {
                    if *dist > 1 {
                        *dist = 1;
                        queue.push_back((npos, 1));
                    }
                }
            }
        }
        while let Some(((x, y, z), dist)) = queue.pop_front() {
            if dist >= 6 {
                continue;
            }
            let next = dist + 1;
            for (ox, oy, oz) in DIRS {
                let npos = (x + ox, y + oy, z + oz);
                if let Some(d) = leaves.get_mut(&npos) {
                    if *d > next {
                        *d = next;
                        queue.push_back((npos, next));
                    }
                }
            }
        }
    }

    obj.blocks
        .iter()
        .map(|b| leaves.get(&(b.dx, b.dy, b.dz)).copied().unwrap_or(7))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn apply_object_layer(
    dim: &Dimension,
    layer: &CustomObjectLayer,
    key: &str,
    world_seed: u64,
    blocks: &mut Blocks,
    columns: &Columns,
    chunk_x: i32,
    chunk_z: i32,
    min_y: i32,
    max_y: i32,
) {
    if layer.objects.is_empty() {
        return;
    }
    let total_freq: u64 = layer.objects.iter().map(|o| o.frequency as u64).sum();
    if total_freq == 0 {
        return;
    }

    let reach = layer
        .objects
        .iter()
        .map(object_horizontal_reach)
        .max()
        .unwrap_or(0)
        .clamp(0, MAX_OBJECT_REACH);
    let (x0, z0) = (chunk_x * 16, chunk_z * 16);

    // Skip this chunk immediately if no overlapping tile has any data for the layer.
    let (tx0, tx1) = (split(x0 - reach).0, split(x0 + 15 + reach).0);
    let (tz0, tz1) = (split(z0 - reach).0, split(z0 + 15 + reach).0);
    let any_tile_painted = (tz0..=tz1).any(|ty| {
        (tx0..=tx1).any(|tx| {
            dim.tile(tx, ty)
                .is_some_and(|t| t.has_custom_layer_data(key))
        })
    });
    if !any_tile_painted {
        return;
    }

    // Precompute canonical `replace_with_air` names and full-object BFS leaf distances once.
    let replace_air_names: Vec<Option<String>> = layer
        .objects
        .iter()
        .map(|o| o.replace_with_air.as_deref().map(canonical_block_name))
        .collect();
    let leaf_distances: Vec<Option<Vec<u8>>> = layer
        .objects
        .iter()
        .enumerate()
        .map(|(i, o)| {
            (o.leaf_decay == LeafDecayMode::Decay)
                .then(|| compute_object_leaf_distances(o, replace_air_names[i].as_deref()))
        })
        .collect();

    // Cache chunk-local water levels and lava flags for fast waterlogging checks.
    let mut col_water = [[min_y - 1; 16]; 16];
    let mut col_lava = [[false; 16]; 16];
    for lz in 0..16i32 {
        for lx in 0..16i32 {
            let (wx, wz) = (x0 + lx, z0 + lz);
            col_water[lz as usize][lx as usize] = dim
                .water_level_at(wx, wz)
                .map_or(min_y - 1, |w| w.min(max_y - 1));
            col_lava[lz as usize][lx as usize] =
                dim.layer_value_at(layers::FLOOD_WITH_LAVA, wx, wz) == Some(1);
        }
    }

    let sparsity = (layer.sparsity as u64).max(1);
    let floor_y = if dim.bedrock { min_y + 1 } else { min_y };
    let salt = fnv1a64(&layer.id) ^ 0x4F42_4A45_4354_0001;

    for az in (z0 - reach)..(z0 + 16 + reach) {
        for ax in (x0 - reach)..(x0 + 16 + reach) {
            let Some(strength) = dim.custom_layer_value_at(key, 0, ax, az) else {
                continue;
            };
            if strength == 0 {
                continue;
            }
            let s = strength as u64;
            let h = layer_column_hash(world_seed, salt, ax, az);
            // WorldPainter quadratic density rule: `sparsity = 1` (or <= s^2) guarantees placement.
            if h % sparsity >= s * s {
                continue;
            }

            let h2 = splitmix64(h ^ 0x4F42_4A53_A5A5_5A5A);
            let (obj_idx, obj) = pick_weighted_object(&layer.objects, h2 % total_freq);

            let is_void = dim.layer_value_at(layers::VOID, ax, az) == Some(1);
            let (Some(raw_surface), Some(raw_water)) =
                (dim.int_height_at(ax, az), dim.water_level_at(ax, az))
            else {
                continue;
            };
            let surface_y = raw_surface.clamp(min_y, max_y - 1);
            let water_level = raw_water.min(max_y - 1);
            let is_lava = dim.layer_value_at(layers::FLOOD_WITH_LAVA, ax, az) == Some(1);
            let submerged = water_level > surface_y;

            let rand_y = if obj.random_y_variation > 0 {
                let span = (obj.random_y_variation as u64) * 2 + 1;
                let h_y = splitmix64(h2 ^ 0x595F_5641_5249_4154);
                (h_y % span) as i32 - obj.random_y_variation as i32
            } else {
                0
            };

            let base_y = if is_void {
                if !obj.place_on_air {
                    continue;
                }
                match obj.placement {
                    ObjectPlacement::FixedHeight => obj.height_offset + rand_y,
                    ObjectPlacement::RelativeToTerrain => {
                        surface_y + 1 + obj.height_offset + rand_y
                    }
                }
            } else if submerged && is_lava {
                match obj.placement {
                    ObjectPlacement::FixedHeight => {
                        if !(obj.place_on_lava || obj.place_under_lava || obj.place_on_air) {
                            continue;
                        }
                        obj.height_offset + rand_y
                    }
                    ObjectPlacement::RelativeToTerrain => {
                        if obj.place_on_lava {
                            water_level + 1 + obj.height_offset + rand_y
                        } else if obj.place_under_lava {
                            surface_y + 1 + obj.height_offset + rand_y
                        } else if obj.place_on_air && obj.height_offset > 0 {
                            water_level + 1 + obj.height_offset + rand_y
                        } else {
                            continue;
                        }
                    }
                }
            } else if submerged {
                match obj.placement {
                    ObjectPlacement::FixedHeight => {
                        if !(obj.place_on_water || obj.place_under_water || obj.place_on_air) {
                            continue;
                        }
                        obj.height_offset + rand_y
                    }
                    ObjectPlacement::RelativeToTerrain => {
                        if obj.place_on_water {
                            water_level + 1 + obj.height_offset + rand_y
                        } else if obj.place_under_water {
                            surface_y + 1 + obj.height_offset + rand_y
                        } else if obj.place_on_air && obj.height_offset > 0 {
                            water_level + 1 + obj.height_offset + rand_y
                        } else {
                            continue;
                        }
                    }
                }
            } else {
                if !(obj.place_on_land || obj.place_on_air) {
                    continue;
                }
                match obj.placement {
                    ObjectPlacement::FixedHeight => obj.height_offset + rand_y,
                    ObjectPlacement::RelativeToTerrain => {
                        surface_y + 1 + obj.height_offset + rand_y
                    }
                }
            };

            let h3 = splitmix64(h2 ^ 0x524F_5441_CAFE_BABE);
            let quarter_turns = if obj.random_rotation {
                (h3 & 3) as u8
            } else {
                0
            };
            let mirror_x = obj.random_mirror && ((h3 >> 2) & 1 == 1);

            let rotated = obj.rotated_blocks(quarter_turns, mirror_x);
            let replace_air = replace_air_names[obj_idx].as_deref();
            let obj_leaf_dists = leaf_distances[obj_idx].as_deref();

            // Pre-placement collision pass across all chunk-local target coordinates.
            if obj.collide_mode != CollideMode::None {
                let mut collided = false;
                for (dx, dy, dz, spec) in &rotated {
                    if replace_air == Some(spec.name.as_str()) {
                        continue;
                    }
                    let lx = ax + dx - x0;
                    let lz = az + dz - z0;
                    if !(0..16).contains(&lx) || !(0..16).contains(&lz) {
                        continue;
                    }
                    let wy = base_y + dy;
                    if wy < floor_y || wy >= max_y {
                        continue;
                    }
                    let Some(existing_id) = blocks.get(lx, wy, lz) else {
                        continue;
                    };
                    let existing_name = blocks.name(existing_id);

                    // Fluid collision check (ignoring the fluid explicitly permitted for underwater/under-lava).
                    if obj.collide_with_fluids {
                        let existing_base = strip_mc(existing_name);
                        if (existing_base == "water" && !obj.place_under_water)
                            || (existing_base == "lava" && !obj.place_under_lava)
                        {
                            collided = true;
                            break;
                        }
                    }

                    // Above-ground block collision check (underground blocks follow `replace_underground`).
                    let col_surface = columns.height[lz as usize][lx as usize];
                    if wy > col_surface
                        && !is_air_name(existing_name)
                        && !is_fluid_name(existing_name)
                    {
                        match obj.collide_mode {
                            CollideMode::AllBlocks => {
                                collided = true;
                                break;
                            }
                            CollideMode::SolidBlocks => {
                                if is_solid_block(&spec.name) && is_solid_block(existing_name) {
                                    collided = true;
                                    break;
                                }
                            }
                            CollideMode::None => {}
                        }
                    }
                }
                if collided {
                    continue;
                }
            }

            // Track the lowest non-air block per chunk-local column for `extend_foundation`.
            let mut lowest: [[Option<(i32, u16)>; 16]; 16] = [[None; 16]; 16];

            for (block_i, (dx, dy, dz, raw_spec)) in rotated.iter().enumerate() {
                let lx = ax + dx - x0;
                let lz = az + dz - z0;
                if !(0..16).contains(&lx) || !(0..16).contains(&lz) {
                    continue;
                }
                let wy = base_y + dy;
                if wy < floor_y || wy >= max_y {
                    continue;
                }

                let mut spec = if replace_air == Some(raw_spec.name.as_str()) {
                    BlockSpec::parse("minecraft:air")
                } else {
                    raw_spec.clone()
                };

                let col_surface = columns.height[lz as usize][lx as usize];
                let existing_id = blocks.get(lx, wy, lz);
                let existing_name = existing_id.map_or("minecraft:air", |id| blocks.name(id));

                // Underground block replacement rule.
                if wy <= col_surface {
                    match obj.replace_underground {
                        ReplaceUnderground::Always => {}
                        ReplaceUnderground::IfSolid => {
                            if is_solid_block(existing_name) && !is_solid_block(&spec.name) {
                                continue;
                            }
                        }
                        ReplaceUnderground::Never => {
                            if is_solid_block(existing_name) {
                                continue;
                            }
                        }
                    }
                }

                // Leaf decay policy (`AsExported` / `Persist` / `Decay` with full-object BFS distance).
                if is_leaf_block(&spec.name) {
                    match obj.leaf_decay {
                        LeafDecayMode::AsExported => {}
                        LeafDecayMode::Persist => {
                            set_block_prop(&mut spec, "persistent", "true");
                        }
                        LeafDecayMode::Decay => {
                            let dist = obj_leaf_dists
                                .and_then(|ds| ds.get(block_i).copied())
                                .unwrap_or(7)
                                .clamp(1, 7);
                            set_block_prop(&mut spec, "persistent", "false");
                            set_block_prop(&mut spec, "distance", dist.to_string());
                        }
                    }
                }

                // Managed waterlogging when placed inside water.
                if obj.waterlogging == WaterlogMode::Managed && is_waterloggable(&spec.name) {
                    let in_water = strip_mc(existing_name) == "water"
                        || (!col_lava[lz as usize][lx as usize]
                            && wy <= col_water[lz as usize][lx as usize]
                            && wy > col_surface);
                    if in_water {
                        set_block_prop(&mut spec, "waterlogged", "true");
                    } else if spec.prop("waterlogged") == Some("true") {
                        set_block_prop(&mut spec, "waterlogged", "false");
                    }
                }

                let id = blocks.id_spec(&spec);
                blocks.put(lx, wy, lz, id);

                if obj.extend_foundation && !is_air_name(&spec.name) {
                    let slot = &mut lowest[lz as usize][lx as usize];
                    if slot.is_none_or(|(cur_dy, _)| *dy < cur_dy) {
                        *slot = Some((*dy, id));
                    }
                }
            }

            if obj.extend_foundation {
                let stop_y = (base_y - MAX_FOUNDATION_DEPTH).max(floor_y);
                for (lz, row) in lowest.iter().enumerate() {
                    for (lx, cell) in row.iter().enumerate() {
                        let Some((min_dy, fill_id)) = *cell else {
                            continue;
                        };
                        if min_dy > 0 {
                            continue;
                        }
                        let mut y = (base_y + min_dy - 1).min(max_y - 1);
                        while y >= stop_y {
                            let Some(existing) = blocks.get(lx as i32, y, lz as i32) else {
                                break;
                            };
                            if !is_foundation_passable(blocks.name(existing)) {
                                break;
                            }
                            blocks.put(lx as i32, y, lz as i32, fill_id);
                            y -= 1;
                        }
                    }
                }
            }
        }
    }
}
