//! Exporters for user-defined custom layers: Ground Cover, Plants, and Objects.

use crate::chunk::{Blocks, Context};
use crate::underground::Columns;
use groundwork_core::dimension::split;
use groundwork_core::noise::splitmix64;
use groundwork_core::{
    layers, CustomLayer, CustomObject, CustomObjectLayer, Dimension, EdgeShape, GroundCoverLayer,
    PlantEntry, PlantKind, PlantSpecies, PlantsLayer, Tile,
};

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
            if layer.thickness > 0 {
                let water = tile.water_level(tx, ty).min(max_y - 1);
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
            } else {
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
pub(crate) fn objects(
    dim: &Dimension,
    ctx: &Context,
    blocks: &mut Blocks,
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

fn pick_weighted_object(objects: &[CustomObject], mut pick: u64) -> &CustomObject {
    for obj in objects {
        let freq = obj.frequency as u64;
        if freq == 0 {
            continue;
        }
        if pick < freq {
            return obj;
        }
        pick -= freq;
    }
    &objects[0]
}

#[allow(clippy::too_many_arguments)]
fn apply_object_layer(
    dim: &Dimension,
    layer: &CustomObjectLayer,
    key: &str,
    world_seed: u64,
    blocks: &mut Blocks,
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
            if dim.layer_value_at(layers::VOID, ax, az) == Some(1) {
                continue;
            }
            let (Some(raw_surface), Some(raw_water)) =
                (dim.int_height_at(ax, az), dim.water_level_at(ax, az))
            else {
                continue;
            };

            let h2 = splitmix64(h ^ 0x4F42_4A53_A5A5_5A5A);
            let obj = pick_weighted_object(&layer.objects, h2 % total_freq);

            let surface_y = raw_surface.clamp(min_y, max_y - 1);
            let water_level = raw_water.min(max_y - 1);
            let on_water = water_level > surface_y;
            let base_y = if on_water {
                if !obj.place_on_water {
                    continue;
                }
                water_level + 1
            } else {
                if !obj.place_on_land {
                    continue;
                }
                surface_y + 1
            };

            let h3 = splitmix64(h2 ^ 0x524F_5441_CAFE_BABE);
            let quarter_turns = if obj.random_rotation {
                (h3 & 3) as u8
            } else {
                0
            };
            let mirror_x = obj.random_mirror && ((h3 >> 2) & 1 == 1);

            let rotated = obj.rotated_blocks(quarter_turns, mirror_x);
            // Track the lowest block per chunk-local column for `extend_foundation`.
            let mut lowest: [[Option<(i32, u16)>; 16]; 16] = [[None; 16]; 16];

            for (dx, dy, dz, spec) in &rotated {
                let lx = ax + dx - x0;
                let lz = az + dz - z0;
                if !(0..16).contains(&lx) || !(0..16).contains(&lz) {
                    continue;
                }
                let wy = base_y + dy;
                let id = blocks.id_spec(spec);
                if wy >= floor_y && wy < max_y {
                    blocks.put(lx, wy, lz, id);
                }
                if obj.extend_foundation {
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
