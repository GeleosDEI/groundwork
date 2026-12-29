//! Builds the NBT for one 1.18+ chunk from a tile.

use crate::materials::{smooth_snow_block, Materials, Plant};
use groundwork_core::dimension::split;
use groundwork_core::noise::hash01;
use groundwork_core::{
    biomes, layers, BlockSpec, CustomLayer, CustomTerrain, Dimension, Tile, World,
};
use groundwork_nbt::{compound, Compound, List, Tag, TAG_COMPOUND};
use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;

const AIR: &str = "minecraft:air";
const STONE: &str = "minecraft:stone";

/// Returns true for surface-only turf blocks (`grass_block`, `podzol`,
/// `mycelium`, `dirt_path`) that become `minecraft:dirt` whenever buried
/// beneath another solid block.
pub(crate) fn is_surface_turf(name: &str) -> bool {
    let base = name.split('[').next().unwrap_or(name).trim();
    let id = base.strip_prefix("minecraft:").unwrap_or(base);
    matches!(id, "grass_block" | "podzol" | "mycelium" | "dirt_path")
}

/// Returns true for turf blocks (`grass_block`, `mycelium`) that turn into
/// `minecraft:dirt` when submerged under water or lava.
pub(crate) fn is_submerged_turf(name: &str) -> bool {
    let base = name.split('[').next().unwrap_or(name).trim();
    let id = base.strip_prefix("minecraft:").unwrap_or(base);
    matches!(id, "grass_block" | "mycelium")
}

/// Per-dimension state shared by every chunk of an export.
pub struct Context<'a> {
    pub data_version: i32,
    pub world_seed: u64,
    pub smooth_snow: bool,
    pub materials: Materials,
    pub caverns: groundwork_core::noise::PerlinNoise,
    /// Lookup table indexed by custom terrain slot (`1..=96`).
    custom_terrains: [Option<&'a CustomTerrain>; 97],
    pub custom_layers: &'a [CustomLayer],
}

impl<'a> Context<'a> {
    pub fn new(world: &'a World, dim: &Dimension, data_version: i32) -> Self {
        let mut custom_terrains = [None; 97];
        for ct in &world.custom_terrains {
            if (1..=96).contains(&ct.slot) {
                custom_terrains[ct.slot as usize] = Some(ct);
            }
        }
        Context {
            data_version,
            world_seed: world.seed,
            smooth_snow: world.smooth_snow,
            materials: Materials::new(dim.seed),
            // CavernsExporter seeds its noise with the world seed plus this.
            caverns: groundwork_core::noise::PerlinNoise::new(dim.seed.wrapping_add(53_123_467)),
            custom_terrains,
            custom_layers: &world.custom_layers,
        }
    }

    /// Returns the configured [`CustomTerrain`] for slot `1..=96`, if present.
    pub fn custom_terrain(&self, slot: u8) -> Option<&'a CustomTerrain> {
        self.custom_terrains.get(slot as usize).copied().flatten()
    }
}

/// Air, small plants, and snow layers that trees may grow through.
fn replaceable(name: &str) -> bool {
    let id = name.split('[').next().unwrap_or(name);
    matches!(
        id,
        "minecraft:air"
            | "minecraft:cave_air"
            | "minecraft:void_air"
            | "minecraft:snow"
            | "minecraft:short_grass"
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
            | "minecraft:sunflower"
            | "minecraft:lilac"
            | "minecraft:rose_bush"
            | "minecraft:peony"
    )
}

/// Chunk-wide block palette plus per-block indices into it. Palette entries
/// store parsed [`BlockSpec`] values so both block identifiers and dynamic
/// state properties serialize cleanly to Anvil `block_states`.
pub(crate) struct Blocks {
    palette: Vec<BlockSpec>,
    /// Canonical block-state string -> palette index for O(1) interning.
    index: HashMap<String, u16>,
    /// Per palette entry: may trees overwrite it?
    replaceable: Vec<bool>,
    min_y: i32,
    data: Vec<u16>,
}

impl Blocks {
    pub(crate) fn new(min_y: i32, max_y: i32) -> Self {
        let air = BlockSpec::parse(AIR);
        let mut index = HashMap::new();
        index.insert(AIR.to_owned(), 0);
        Blocks {
            palette: vec![air],
            index,
            replaceable: vec![true],
            min_y,
            data: vec![0; ((max_y - min_y) * 256) as usize],
        }
    }

    pub(crate) fn palette_len(&self) -> usize {
        self.palette.len()
    }

    pub(crate) fn data(&self) -> &[u16] {
        &self.data
    }

    pub(crate) fn data_mut(&mut self) -> &mut [u16] {
        &mut self.data
    }

    /// Interns a block state string (e.g. `"minecraft:oak_log[axis=y]"`) into
    /// the chunk palette, preserving any state properties.
    pub(crate) fn id(&mut self, spec_str: &str) -> u16 {
        if let Some(&id) = self.index.get(spec_str) {
            return id;
        }
        let spec = BlockSpec::parse(spec_str);
        self.id_spec(&spec)
    }

    /// Interns a parsed [`BlockSpec`] into the chunk palette, canonicalizing
    /// namespace and property order so equivalent states share one entry.
    pub(crate) fn id_spec(&mut self, spec: &BlockSpec) -> u16 {
        let mut canonical = spec.clone();
        if canonical.name.is_empty() {
            canonical.name = AIR.to_owned();
        } else if !canonical.name.contains(':') {
            canonical.name = format!("minecraft:{}", canonical.name);
        }
        if canonical.properties.len() > 1 {
            canonical.properties.sort();
        }
        let key = canonical.to_string();
        if let Some(&id) = self.index.get(&key) {
            return id;
        }
        let id = self.palette.len() as u16;
        self.replaceable.push(replaceable(&canonical.name));
        self.palette.push(canonical);
        self.index.insert(key, id);
        id
    }

    /// Base block identifier (without `[properties]`) for a palette entry.
    pub(crate) fn name(&self, id: u16) -> &str {
        &self.palette[id as usize].name
    }

    /// Full parsed [`BlockSpec`] (name and properties) for a palette entry.
    pub(crate) fn spec(&self, id: u16) -> &BlockSpec {
        &self.palette[id as usize]
    }

    /// The block at chunk-local coordinates, if inside the chunk.
    pub(crate) fn get(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        let max_y = self.min_y + (self.data.len() / 256) as i32;
        ((0..16).contains(&x) && (0..16).contains(&z) && (self.min_y..max_y).contains(&y))
            .then(|| self.data[(((y - self.min_y) * 256) + z * 16 + x) as usize])
    }

    /// Overwrites a block at chunk-local coordinates (which must be inside).
    pub(crate) fn put(&mut self, x: i32, y: i32, z: i32, id: u16) {
        self.set(x, y, z, id);
    }

    fn set(&mut self, x: i32, y: i32, z: i32, id: u16) {
        self.data[(((y - self.min_y) * 256) + z * 16 + x) as usize] = id;
    }

    /// Places a block only where there is air or a small plant, so trees
    /// never cut into terrain or water. Coordinates are chunk-local;
    /// out-of-range ones are ignored.
    pub(crate) fn set_if_air(&mut self, x: i32, y: i32, z: i32, id: u16) {
        let max_y = self.min_y + (self.data.len() / 256) as i32;
        if (0..16).contains(&x) && (0..16).contains(&z) && (self.min_y..max_y).contains(&y) {
            let i = (((y - self.min_y) * 256) + z * 16 + x) as usize;
            if self.replaceable[self.data[i] as usize] {
                self.data[i] = id;
            }
        }
    }
}

/// Per-4×4×4-cell 3D biome grid for a chunk, allowing vertical biome overrides
/// (such as custom cave biomes) on top of column-wide surface biomes.
pub(crate) struct Biomes3D {
    min_sy: i32,
    num_sections: usize,
    /// Flat array indexed by `((sy - min_sy) * 64) + by * 16 + bz * 4 + bx`.
    cells: Vec<u8>,
}

impl Biomes3D {
    /// Initializes every vertical 4×4×4 cell from the 4×4 column biomes.
    pub(crate) fn from_columns(min_y: i32, max_y: i32, columns: &[[u8; 4]; 4]) -> Self {
        let min_sy = min_y.div_euclid(16);
        let max_sy = (max_y - 1).div_euclid(16);
        let num_sections = (max_sy - min_sy + 1).max(0) as usize;
        let mut cells = Vec::with_capacity(num_sections * 64);
        for _ in 0..num_sections {
            for _by in 0..4 {
                for row in columns {
                    cells.extend_from_slice(row);
                }
            }
        }
        Biomes3D {
            min_sy,
            num_sections,
            cells,
        }
    }

    /// Sets the biome for one 4×4×4 cell (`bx, bz` in `0..4`, `cell_y = y.div_euclid(4)`).
    pub(crate) fn set_biome_3d(&mut self, bx: usize, cell_y: i32, bz: usize, biome_id: u8) {
        if bx >= 4 || bz >= 4 {
            return;
        }
        let sy = cell_y.div_euclid(4);
        let rel_sy = sy - self.min_sy;
        if rel_sy < 0 || rel_sy as usize >= self.num_sections {
            return;
        }
        let by = cell_y.rem_euclid(4) as usize;
        let idx = (rel_sy as usize) * 64 + by * 16 + bz * 4 + bx;
        self.cells[idx] = biome_id;
    }

    /// Encodes the 64 biome cells of section `sy` into an Anvil `biomes` container.
    pub(crate) fn section_container(&self, sy: i32) -> Compound {
        let rel_sy = (sy - self.min_sy).clamp(0, self.num_sections.saturating_sub(1) as i32);
        let base = (rel_sy as usize) * 64;
        let slice = &self.cells[base..base + 64];
        biome_cells_container(slice)
    }
}

/// Intermediate generated chunk data before Anvil section serialization.
pub(crate) struct BuiltChunk {
    pub blocks: Blocks,
    pub biomes: Biomes3D,
    pub surface_heights: [[i32; 16]; 16],
    pub is_void: [[bool; 16]; 16],
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_blocks(
    dim: &Dimension,
    tile: &Tile,
    chunk_x: i32,
    chunk_z: i32,
    min_y: i32,
    max_y: i32,
    ctx: &Context,
    warnings: &Mutex<Vec<String>>,
) -> BuiltChunk {
    let mut blocks = Blocks::new(min_y, max_y);
    let mut columns = crate::underground::Columns {
        rock_top: [[min_y - 1; 16]; 16],
        height: [[min_y; 16]; 16],
    };
    let mut column_biomes = [[0u8; 4]; 4];
    let mut is_void = [[false; 16]; 16];
    let mut problems = BTreeSet::new();
    let deepslate_transition = crate::underground::is_overworld_stone_geology(dim);

    for lz in 0..16 {
        for lx in 0..16 {
            let (wx, wz) = (chunk_x * 16 + lx, chunk_z * 16 + lz);
            let (tx, ty) = (split(wx).1, split(wz).1);
            let height = tile.int_height(tx, ty).clamp(min_y, max_y - 1);
            let water = tile.water_level(tx, ty).min(max_y - 1);
            let terrain = tile.terrain(tx, ty);
            let custom_terrain = terrain
                .custom_slot()
                .and_then(|slot| ctx.custom_terrain(slot));
            let underwater = water > height;
            let frost = tile.layer_value(layers::FROST, tx, ty) == 1;
            let lava = tile.layer_value(layers::FLOOD_WITH_LAVA, tx, ty) == 1;

            if lx % 4 == 0 && lz % 4 == 0 {
                let value = tile.layer_value(layers::BIOME, tx, ty);
                column_biomes[(lz / 4) as usize][(lx / 4) as usize] = resolve_biome(
                    value,
                    custom_terrain.map(|ct| ct.default_biome),
                    biomes::Column {
                        kind: dim.kind,
                        terrain,
                        water_depth: water - height,
                        lava,
                        frost,
                        forest: layers::TREE_LAYERS
                            .iter()
                            .any(|l| tile.layer_value(l, tx, ty) > 0),
                    },
                    &mut problems,
                );
            }
            if tile.layer_value(layers::VOID, tx, ty) == 1 {
                is_void[lz as usize][lx as usize] = true;
                continue;
            }

            let (top_id, under_id) = if custom_terrain.is_some() {
                // Custom terrains sample their MixedMaterial per voxel below.
                (0u16, 0u16)
            } else {
                let info = terrain.info();
                let (top, under) = match (info.top, info.under) {
                    (Some(t), Some(u)) => (t, u),
                    _ => {
                        problems.insert(format!(
                            "{} is a custom terrain, which is not supported yet; exported as stone",
                            info.name
                        ));
                        (STONE, STONE)
                    }
                };
                // Minecraft turns submerged grass and mycelium into dirt on random
                // ticks anyway; do it up front. (Java WorldPainter leaves this to
                // the game.)
                let top = if underwater && is_submerged_turf(top) {
                    "minecraft:dirt"
                } else {
                    top
                };
                // Never stack surface-only turf blocks below y == height.
                let under = if is_surface_turf(under) {
                    "minecraft:dirt"
                } else {
                    under
                };
                (blocks.id(top), blocks.id(under))
            };

            let bedrock_id = blocks.id("minecraft:bedrock");
            let subsurface_id = blocks.id(&dim.subsurface_block);
            let deepslate_id = blocks.id("minecraft:deepslate");
            let fluid_id = blocks.id(if lava {
                "minecraft:lava"
            } else {
                "minecraft:water"
            });
            let ice_id = blocks.id("minecraft:ice");
            let snow_id = blocks.id("minecraft:snow");
            let depth_limit = dim.top_layer_depth + (hash01(dim.seed, wx, wz) * 4.0) as i32;
            columns.rock_top[lz as usize][lx as usize] = height - depth_limit;
            columns.height[lz as usize][lx as usize] = height;

            let mut surface_id = top_id;
            let dirt_id = blocks.id("minecraft:dirt");
            for y in min_y..=height {
                let id = if y == min_y && dim.bedrock {
                    bedrock_id
                } else {
                    match height - y {
                        d if d < depth_limit => {
                            if let Some(ct) = custom_terrain {
                                let sampled = ct.material.sample(wx, y, wz, ctx.world_seed);
                                if d == 0 && underwater && is_submerged_turf(sampled) {
                                    dirt_id
                                } else {
                                    blocks.id(sampled)
                                }
                            } else {
                                match ctx.materials.top_layer_block(terrain, wx, wz, y, height) {
                                    // Mixed terrains pick per block; never stack turf below surface.
                                    Some(block) if d > 0 && is_surface_turf(block) => dirt_id,
                                    Some(block)
                                        if d == 0 && underwater && is_submerged_turf(block) =>
                                    {
                                        dirt_id
                                    }
                                    Some(block) => blocks.id(block),
                                    None if d == 0 => top_id,
                                    None => under_id,
                                }
                            }
                        }
                        _ if deepslate_transition && is_deepslate(dim.seed, wx, y, wz) => {
                            deepslate_id
                        }
                        _ => subsurface_id,
                    }
                };
                if y == height {
                    surface_id = id;
                }
                blocks.set(lx, y, lz, id);
            }
            // Convert any buried grass_block/podzol/mycelium/dirt_path in CustomTerrain
            // top layers to dirt whenever covered by a solid block directly above.
            if custom_terrain.is_some() {
                let top_lo = (height - depth_limit + 1).max(min_y + i32::from(dim.bedrock));
                for y in top_lo..height {
                    if let (Some(cur), Some(above)) =
                        (blocks.get(lx, y, lz), blocks.get(lx, y + 1, lz))
                    {
                        if is_surface_turf(blocks.name(cur))
                            && crate::custom::is_solid_block(blocks.name(above))
                        {
                            blocks.set(lx, y, lz, dirt_id);
                        }
                    }
                }
            }
            if underwater {
                for y in height + 1..=water {
                    let id = if frost && !lava && y == water {
                        ice_id
                    } else {
                        fluid_id
                    };
                    blocks.set(lx, y, lz, id);
                }
            } else if frost
                && height + 1 < max_y
                && !matches!(
                    blocks.name(surface_id),
                    "minecraft:water" | "minecraft:lava"
                )
            {
                let id = if ctx.smooth_snow {
                    blocks.id(smooth_snow_block(tile.height(tx, ty)))
                } else {
                    snow_id
                };
                blocks.set(lx, height + 1, lz, id);
            }
            if !frost && !lava && custom_terrain.is_none() {
                let depth = if underwater { water - height } else { 0 };
                if let Some(mut plant) = ctx.materials.surface_plant(terrain, wx, wz, depth) {
                    if ctx.smooth_snow && plant == Plant::Single("minecraft:snow") {
                        plant = Plant::Single(smooth_snow_block(tile.height(tx, ty)));
                    }
                    place_plant(&mut blocks, lx, lz, height, max_y, plant);
                }
            }
        }
    }

    let mut biomes = Biomes3D::from_columns(min_y, max_y, &column_biomes);

    // 1. Natural Overworld underground rock/soil pockets (before caves & ores).
    crate::underground::geology_rock_pockets(
        dim,
        &mut blocks,
        &columns,
        chunk_x,
        chunk_z,
        min_y,
        max_y,
    );
    // 2. Carve ALL caves (built-in caverns + custom cave layers) before ore generation.
    crate::underground::caverns(
        dim,
        &ctx.caverns,
        &mut blocks,
        &columns,
        chunk_x,
        chunk_z,
        min_y,
    );
    crate::custom::caves(
        dim,
        ctx,
        &mut blocks,
        &columns,
        &mut biomes,
        &mut problems,
        chunk_x,
        chunk_z,
        min_y,
        max_y,
    );
    // 3. Place ALL underground ores (only into remaining solid host rock).
    crate::underground::resources(dim, &mut blocks, &columns, chunk_x, chunk_z, min_y);
    crate::custom::ores(
        dim,
        ctx,
        &mut blocks,
        &columns,
        chunk_x,
        chunk_z,
        min_y,
        max_y,
    );
    // 4. Natural Overworld amethyst geodes (after rock blobs, caves, and ores).
    crate::underground::geology_geodes(
        dim,
        ctx,
        &mut blocks,
        &columns,
        chunk_x,
        chunk_z,
        min_y,
        max_y,
    );
    crate::custom::ground_cover(
        dim,
        tile,
        ctx,
        &mut blocks,
        &mut columns,
        chunk_x,
        chunk_z,
        min_y,
        max_y,
    );
    crate::custom::plants(tile, ctx, &mut blocks, &columns, chunk_x, chunk_z, max_y);
    crate::trees::place(dim, &mut blocks, chunk_x, chunk_z, max_y);
    crate::custom::objects(
        dim,
        ctx,
        &mut blocks,
        &columns,
        chunk_x,
        chunk_z,
        min_y,
        max_y,
    );

    if !problems.is_empty() {
        warnings.lock().unwrap().extend(problems);
    }

    BuiltChunk {
        blocks,
        biomes,
        surface_heights: columns.height,
        is_void,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build(
    dim: &Dimension,
    tile: &Tile,
    chunk_x: i32,
    chunk_z: i32,
    min_y: i32,
    max_y: i32,
    ctx: &Context,
    warnings: &Mutex<Vec<String>>,
) -> Compound {
    let built = build_blocks(dim, tile, chunk_x, chunk_z, min_y, max_y, ctx, warnings);
    let mut sections = Vec::new();
    for sy in min_y.div_euclid(16)..=(max_y - 1).div_euclid(16) {
        let start = ((sy * 16 - min_y) * 256) as usize;
        let indices = &built.blocks.data()[start..start + 4096];
        sections.push(compound! {
            "Y" => sy as i8,
            "block_states" => block_container(&built.blocks, indices),
            "biomes" => built.biomes.section_container(sy),
        });
    }

    compound! {
        "DataVersion" => ctx.data_version,
        "xPos" => chunk_x,
        "yPos" => min_y.div_euclid(16),
        "zPos" => chunk_z,
        "Status" => "minecraft:full",
        "LastUpdate" => 0i64,
        "InhabitedTime" => 0i64,
        "isLightOn" => false,
        "sections" => List::compounds(sections),
        "block_entities" => List::empty(TAG_COMPOUND),
        "block_ticks" => List::empty(TAG_COMPOUND),
        "fluid_ticks" => List::empty(TAG_COMPOUND),
        "structures" => compound! { "References" => compound! {}, "starts" => compound! {} },
    }
}

fn place_plant(blocks: &mut Blocks, x: i32, z: i32, ground: i32, max_y: i32, plant: Plant) {
    let fits = |height: i32| ground + height < max_y;
    match plant {
        Plant::Single(id) if fits(1) => {
            let id = blocks.id(id);
            blocks.set(x, ground + 1, z, id);
        }
        Plant::Double(id) if fits(2) => {
            let lower = blocks.id(&format!("{id}[half=lower]"));
            let upper = blocks.id(&format!("{id}[half=upper]"));
            blocks.set(x, ground + 1, z, lower);
            blocks.set(x, ground + 2, z, upper);
        }
        Plant::Stack(id, height) if fits(height) => {
            let id = blocks.id(id);
            for y in 1..=height {
                blocks.set(x, ground + y, z, id);
            }
        }
        Plant::Kelp(height) if fits(height) => {
            let stem = blocks.id("minecraft:kelp_plant");
            let tip = blocks.id("minecraft:kelp");
            for y in 1..=height {
                blocks.set(x, ground + y, z, if y == height { tip } else { stem });
            }
        }
        _ => {}
    }
}

/// Vanilla MC 1.18–1.21 stone→deepslate gradient: `y <= 0` is 100% deepslate,
/// `y = 1..=7` blends with `(8 - y) / 8.0` chance of deepslate, `y >= 8` is stone.
fn is_deepslate(seed: u64, x: i32, y: i32, z: i32) -> bool {
    y <= 0 || (y < 8 && hash01(seed ^ 0xdee5, x ^ (y << 20), z) < (8 - y) as f32 / 8.0)
}

/// WorldPainter's Biome layer value → biome id; "auto" columns prefer a
/// configured custom terrain's default biome before WorldPainter's automatic choice.
fn resolve_biome(
    value: u8,
    custom_biome: Option<u8>,
    column: biomes::Column,
    problems: &mut BTreeSet<String>,
) -> u8 {
    const PLAINS: u8 = 1;
    let id = if value == biomes::BIOME_AUTO {
        custom_biome
            .filter(|&b| b != biomes::BIOME_AUTO)
            .unwrap_or_else(|| biomes::auto_biome(column))
    } else {
        value
    };
    if biomes::modern_id(id).is_none() {
        problems.insert(format!(
            "biome id {id} has no Minecraft 1.18+ equivalent; exported as plains"
        ));
        return PLAINS;
    }
    id
}

/// Converts a parsed [`BlockSpec`] into an Anvil `block_states` palette entry
/// (`{Name: "...", Properties?: {...}}`).
pub(crate) fn block_state_from_spec(spec: &BlockSpec) -> Compound {
    if spec.properties.is_empty() {
        compound! { "Name" => spec.name.as_str() }
    } else {
        let mut properties = Compound::new();
        for (k, v) in &spec.properties {
            properties.insert(k.clone(), Tag::String(v.clone()));
        }
        compound! { "Name" => spec.name.as_str(), "Properties" => properties }
    }
}

/// `minecraft:x[a=b,c=d]` → `{Name: "minecraft:x", Properties: {a: "b", c: "d"}}`.
#[cfg(test)]
pub(crate) fn block_state(id: &str) -> Compound {
    block_state_from_spec(&BlockSpec::parse(id))
}

pub(crate) fn bits_for(len: usize) -> u32 {
    if len <= 1 {
        0
    } else {
        usize::BITS - (len - 1).leading_zeros()
    }
}

/// Packs values into longs without spanning, as Minecraft 1.16+ expects.
pub(crate) fn pack(values: impl ExactSizeIterator<Item = u16>, bits: u32) -> Vec<i64> {
    let per_long = (64 / bits) as usize;
    let mut out = vec![0u64; values.len().div_ceil(per_long)];
    for (i, v) in values.enumerate() {
        out[i / per_long] |= (v as u64) << ((i % per_long) as u32 * bits);
    }
    out.into_iter().map(|v| v as i64).collect()
}

pub(crate) fn block_container(blocks: &Blocks, indices: &[u16]) -> Compound {
    // Section-local palette in order of first appearance.
    let mut local: Vec<u16> = Vec::new();
    let mut remap = std::collections::HashMap::new();
    let packed: Vec<u16> = indices
        .iter()
        .map(|&g| {
            *remap.entry(g).or_insert_with(|| {
                local.push(g);
                (local.len() - 1) as u16
            })
        })
        .collect();
    let palette = List::compounds(
        local
            .iter()
            .map(|&g| block_state_from_spec(blocks.spec(g)))
            .collect(),
    );
    let mut c = compound! { "palette" => palette };
    if local.len() > 1 {
        let bits = bits_for(local.len()).max(4);
        c.insert(
            "data".into(),
            Tag::LongArray(pack(packed.into_iter(), bits)),
        );
    }
    c
}

/// Encodes 64 4×4×4 biome cells (ordered `by`, `bz`, `bx`) into an Anvil `biomes` compound.
fn biome_cells_container(slice: &[u8]) -> Compound {
    let mut palette: Vec<u8> = Vec::new();
    let mut cells = Vec::with_capacity(slice.len());
    for &b in slice {
        let i = palette.iter().position(|&p| p == b).unwrap_or_else(|| {
            palette.push(b);
            palette.len() - 1
        });
        cells.push(i as u16);
    }
    let names = palette
        .iter()
        .map(|&b| biomes::modern_id(b).unwrap_or("minecraft:plains"));
    let mut c = compound! { "palette" => List::strings(names) };
    if palette.len() > 1 {
        c.insert(
            "data".into(),
            Tag::LongArray(pack(cells.into_iter(), bits_for(palette.len()))),
        );
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packing_matches_minecraft_layout() {
        // 5 bits → 12 values per long, 4 bits of padding.
        let values: Vec<u16> = (0..4096).map(|i| (i % 17) as u16).collect();
        let packed = pack(values.iter().copied(), 5);
        assert_eq!(packed.len(), 342);
        let unpack = |i: usize| ((packed[i / 12] as u64 >> ((i % 12) * 5)) & 31) as u16;
        for i in [0, 11, 12, 4095] {
            assert_eq!(unpack(i), values[i]);
        }
        assert_eq!(bits_for(1), 0);
        assert_eq!(bits_for(2), 1);
        assert_eq!(bits_for(16), 4);
        assert_eq!(bits_for(17), 5);
    }

    #[test]
    fn block_spec_palette_preserves_name_and_properties() {
        let mut blocks = Blocks::new(0, 16);
        // Equivalent specs with unsorted properties or omitted namespace deduplicate.
        let a = blocks.id("oak_log[axis=y]");
        let b = blocks.id_spec(&BlockSpec::parse("minecraft:oak_log[axis=y]"));
        assert_eq!(a, b);
        assert_eq!(blocks.name(a), "minecraft:oak_log");

        let stairs_a = blocks.id("minecraft:oak_stairs[half=top,facing=east]");
        let stairs_b = blocks.id("oak_stairs[facing=east,half=top]");
        assert_eq!(stairs_a, stairs_b);

        let nbt = block_state_from_spec(blocks.spec(stairs_a));
        assert_eq!(nbt["Name"].as_str(), Some("minecraft:oak_stairs"));
        let props = nbt["Properties"].as_compound().unwrap();
        assert_eq!(props["facing"].as_str(), Some("east"));
        assert_eq!(props["half"].as_str(), Some("top"));

        // Plain blocks omit empty Properties compound.
        let plain = block_state("minecraft:stone");
        assert_eq!(plain["Name"].as_str(), Some("minecraft:stone"));
        assert!(plain.get("Properties").is_none());
    }
}
