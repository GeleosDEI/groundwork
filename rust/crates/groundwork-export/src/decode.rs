//! Decoding Minecraft 1.21 Anvil chunks, block classification, and reverse
//! surface-block to [`Terrain`] mapping shared by import and merge.

use crate::chunk::{self, Blocks};
use groundwork_core::{BlockSpec, Terrain};
use groundwork_nbt::{compound, Compound, List, Tag};
use std::collections::HashMap;

const DEFAULT_MIN_SY: i32 = -4;
const DEFAULT_MAX_SY: i32 = 19;

/// Strips `[properties]` and an optional `minecraft:` prefix from a block id.
fn base_block_id(name: &str) -> &str {
    let without_props = name.split('[').next().unwrap_or(name).trim();
    without_props
        .strip_prefix("minecraft:")
        .unwrap_or(without_props)
}

/// Returns `true` for air blocks (`air`, `cave_air`, `void_air`).
pub fn is_air(name: &str) -> bool {
    matches!(base_block_id(name), "air" | "cave_air" | "void_air")
}

/// Returns `true` for fluid blocks (`water`, `lava`, `bubble_column`).
pub fn is_fluid(name: &str) -> bool {
    matches!(base_block_id(name), "water" | "lava" | "bubble_column")
}

/// Returns `true` for natural vegetation, trees, crops, aquatic plants, and snow layers.
///
/// Stripped logs/wood are excluded so player-built timber structures are treated
/// as man-made rather than natural trees.
pub fn is_vegetation_or_tree(name: &str) -> bool {
    let id = base_block_id(name);
    if id.starts_with("stripped_") {
        return false;
    }
    if id.ends_with("_leaves")
        || id.ends_with("_log")
        || id.ends_with("_wood")
        || id.ends_with("_sapling")
        || id.ends_with("_coral")
        || id.ends_with("_coral_fan")
        || id.ends_with("_coral_wall_fan")
    {
        return true;
    }
    matches!(
        id,
        // Natural stems, hyphae, giant mushrooms, roots, and tree attachments
        "crimson_stem"
            | "warped_stem"
            | "crimson_hyphae"
            | "warped_hyphae"
            | "mangrove_roots"
            | "muddy_mangrove_roots"
            | "mangrove_propagule"
            | "azalea"
            | "flowering_azalea"
            | "brown_mushroom_block"
            | "red_mushroom_block"
            | "mushroom_stem"
            | "nether_wart_block"
            | "warped_wart_block"
            | "shroomlight"
            | "bee_nest"
            // Grasses, ferns, bushes, and ground litter
            | "short_grass"
            | "tall_grass"
            | "grass"
            | "fern"
            | "large_fern"
            | "dead_bush"
            | "bush"
            | "firefly_bush"
            | "short_dry_grass"
            | "tall_dry_grass"
            | "leaf_litter"
            | "wildflowers"
            | "moss_carpet"
            | "pale_moss_carpet"
            | "snow"
            // Flowers
            | "dandelion"
            | "poppy"
            | "blue_orchid"
            | "allium"
            | "azure_bluet"
            | "red_tulip"
            | "orange_tulip"
            | "white_tulip"
            | "pink_tulip"
            | "oxeye_daisy"
            | "cornflower"
            | "lily_of_the_valley"
            | "wither_rose"
            | "torchflower"
            | "torchflower_crop"
            | "pink_petals"
            | "sunflower"
            | "lilac"
            | "rose_bush"
            | "peony"
            | "pitcher_plant"
            | "pitcher_crop"
            | "open_eyeblossom"
            | "closed_eyeblossom"
            | "cactus_flower"
            | "spore_blossom"
            // Vines, lichen, hanging plants, and dripleaves
            | "vine"
            | "weeping_vines"
            | "weeping_vines_plant"
            | "twisting_vines"
            | "twisting_vines_plant"
            | "cave_vines"
            | "cave_vines_plant"
            | "pale_hanging_moss"
            | "hanging_roots"
            | "glow_lichen"
            | "big_dripleaf"
            | "big_dripleaf_stem"
            | "small_dripleaf"
            // Mushrooms and fungi
            | "brown_mushroom"
            | "red_mushroom"
            | "crimson_fungus"
            | "warped_fungus"
            | "crimson_roots"
            | "warped_roots"
            | "nether_sprouts"
            | "nether_wart"
            | "chorus_plant"
            | "chorus_flower"
            // Crops, bamboo, cactus, sugar cane
            | "wheat"
            | "carrots"
            | "potatoes"
            | "beetroots"
            | "melon"
            | "melon_stem"
            | "attached_melon_stem"
            | "pumpkin"
            | "pumpkin_stem"
            | "attached_pumpkin_stem"
            | "sweet_berry_bush"
            | "cocoa"
            | "bamboo"
            | "bamboo_sapling"
            | "bamboo_block"
            | "cactus"
            | "sugar_cane"
            // Aquatic plants
            | "lily_pad"
            | "seagrass"
            | "tall_seagrass"
            | "kelp"
            | "kelp_plant"
            | "sea_pickle"
            // Surface natural extras
            | "fire"
            | "soul_fire"
            | "cobweb"
            | "resin_clump"
    )
}

/// Returns `true` for crafted, structural, decorative, storage, and redstone blocks
/// that indicate player-built or village/structure constructions.
///
/// Mutually exclusive with [`is_air`], [`is_fluid`], and [`is_vegetation_or_tree`],
/// and intentionally returns `false` for natural terrain blocks (including raw
/// cobblestone, stone, terracotta, sand, ores, and trees).
pub fn is_man_made(name: &str) -> bool {
    if is_air(name) || is_fluid(name) || is_vegetation_or_tree(name) {
        return false;
    }
    let id = base_block_id(name);

    // Crafted/dressed prefixes (excluding naturally generating smooth_basalt).
    if id.starts_with("stripped_")
        || id.starts_with("polished_")
        || id.starts_with("chiseled_")
        || id.starts_with("cut_")
        || id.starts_with("waxed_")
        || id.starts_with("potted_")
        || (id.starts_with("smooth_") && id != "smooth_basalt")
    {
        return true;
    }

    // Crafted/building suffixes.
    if id.ends_with("_planks")
        || id.ends_with("_bricks")
        || id.ends_with("_tiles")
        || id.ends_with("_stairs")
        || id.ends_with("_slab")
        || id.ends_with("_wall")
        || id.ends_with("_door")
        || id.ends_with("_trapdoor")
        || id.ends_with("_fence")
        || id.ends_with("_fence_gate")
        || id.ends_with("_button")
        || id.ends_with("_pressure_plate")
        || id.ends_with("_sign")
        || id.ends_with("_wool")
        || id.ends_with("_carpet")
        || id.ends_with("_concrete")
        || id.ends_with("_concrete_powder")
        || id.ends_with("_glazed_terracotta")
        || id.ends_with("_glass")
        || id.ends_with("_glass_pane")
        || id.ends_with("_bed")
        || id.ends_with("_banner")
        || id.ends_with("_candle")
        || id.ends_with("_candle_cake")
        || id.ends_with("_shulker_box")
        || id.ends_with("_rail")
        || id.ends_with("_torch")
        || id.ends_with("_lantern")
        || id.ends_with("_campfire")
        || id.ends_with("_anvil")
        || id.ends_with("_cauldron")
        || id.ends_with("_chest")
        || id.ends_with("_piston")
        || id.ends_with("_command_block")
        || id.ends_with("_copper")
        || id.ends_with("_copper_bulb")
        || id.ends_with("_copper_grate")
        || id.ends_with("_head")
        || id.ends_with("_skull")
        || id.ends_with("_mosaic")
    {
        return true;
    }

    matches!(
        id,
        // Masonry, glass, and decorative blocks
        "bricks"
            | "glass"
            | "glass_pane"
            | "tinted_glass"
            | "prismarine_bricks"
            | "dark_prismarine"
            | "purpur_block"
            | "purpur_pillar"
            | "quartz_block"
            | "quartz_pillar"
            | "copper_block"
            | "copper_bulb"
            | "copper_grate"
            | "iron_block"
            | "gold_block"
            | "diamond_block"
            | "emerald_block"
            | "lapis_block"
            | "netherite_block"
            | "coal_block"
            | "hay_block"
            | "dried_kelp_block"
            | "jack_o_lantern"
            | "bookshelf"
            | "iron_bars"
            | "chain"
            | "ladder"
            | "scaffolding"
            | "end_rod"
            | "sea_lantern"
            // Lighting and fire pits
            | "torch"
            | "lantern"
            | "campfire"
            // Storage, workstations, and utility blocks
            | "chest"
            | "shulker_box"
            | "barrel"
            | "furnace"
            | "blast_furnace"
            | "smoker"
            | "crafting_table"
            | "crafter"
            | "cartography_table"
            | "fletching_table"
            | "smithing_table"
            | "stonecutter"
            | "grindstone"
            | "loom"
            | "composter"
            | "lectern"
            | "enchanting_table"
            | "brewing_stand"
            | "anvil"
            | "cauldron"
            | "beacon"
            | "conduit"
            | "bell"
            | "jukebox"
            | "note_block"
            | "respawn_anchor"
            | "lodestone"
            | "decorated_pot"
            | "flower_pot"
            | "beehive"
            | "cake"
            | "spawner"
            | "trial_spawner"
            | "vault"
            // Rails and redstone components
            | "rail"
            | "redstone_wire"
            | "redstone_block"
            | "redstone_lamp"
            | "repeater"
            | "comparator"
            | "lever"
            | "tripwire"
            | "tripwire_hook"
            | "daylight_detector"
            | "observer"
            | "piston"
            | "piston_head"
            | "dropper"
            | "dispenser"
            | "hopper"
            | "tnt"
            | "target"
            | "lightning_rod"
            | "calibrated_sculk_sensor"
            | "command_block"
            | "structure_block"
            | "jigsaw"
            | "barrier"
    )
}

/// Maps a vanilla Minecraft surface block identifier to the closest [`Terrain`].
pub fn terrain_for_block(name: &str) -> Terrain {
    match base_block_id(name) {
        "grass_block" => Terrain::Grass,
        "dirt" | "rooted_dirt" | "farmland" => Terrain::Dirt,
        "coarse_dirt" => Terrain::Permadirt,
        "podzol" => Terrain::Podzol,
        "sand" | "suspicious_sand" => Terrain::Sand,
        "red_sand" => Terrain::RedSand,
        "sandstone" => Terrain::Sandstone,
        "red_sandstone" => Terrain::RedSandstone,
        "stone" => Terrain::Stone,
        "deepslate" => Terrain::Deepslate,
        "granite" => Terrain::Granite,
        "diorite" => Terrain::Diorite,
        "andesite" => Terrain::Andesite,
        "tuff" => Terrain::Tuff,
        "calcite" => Terrain::Calcite,
        "gravel" | "suspicious_gravel" => Terrain::Gravel,
        "clay" => Terrain::Clay,
        "mud" | "packed_mud" => Terrain::Mud,
        "mycelium" => Terrain::Mycelium,
        "moss_block" => Terrain::Moss,
        "pale_moss_block" => Terrain::PaleMoss,
        "dirt_path" => Terrain::GrassPath,
        "terracotta" => Terrain::HardenedClay,
        "white_terracotta" => Terrain::WhiteStainedClay,
        "orange_terracotta" => Terrain::OrangeStainedClay,
        "magenta_terracotta" => Terrain::MagentaStainedClay,
        "light_blue_terracotta" => Terrain::LightBlueStainedClay,
        "yellow_terracotta" => Terrain::YellowStainedClay,
        "lime_terracotta" => Terrain::LimeStainedClay,
        "pink_terracotta" => Terrain::PinkStainedClay,
        "gray_terracotta" => Terrain::GreyStainedClay,
        "light_gray_terracotta" => Terrain::LightGreyStainedClay,
        "cyan_terracotta" => Terrain::CyanStainedClay,
        "purple_terracotta" => Terrain::PurpleStainedClay,
        "blue_terracotta" => Terrain::BlueStainedClay,
        "brown_terracotta" => Terrain::BrownStainedClay,
        "green_terracotta" => Terrain::GreenStainedClay,
        "red_terracotta" => Terrain::RedStainedClay,
        "black_terracotta" => Terrain::BlackStainedClay,
        "snow_block" | "powder_snow" => Terrain::DeepSnow,
        "cobblestone" => Terrain::Cobblestone,
        "mossy_cobblestone" => Terrain::MossyCobblestone,
        "obsidian" | "crying_obsidian" => Terrain::Obsidian,
        "bedrock" => Terrain::Bedrock,
        "netherrack" => Terrain::Netherrack,
        "soul_sand" => Terrain::SoulSand,
        "soul_soil" => Terrain::SoulSoil,
        "basalt" | "smooth_basalt" => Terrain::Basalt,
        "blackstone" => Terrain::Blackstone,
        "end_stone" => Terrain::EndStone,
        "magma_block" => Terrain::Magma,
        "warped_nylium" => Terrain::WarpedNylium,
        "crimson_nylium" => Terrain::CrimsonNylium,
        _ => Terrain::Stone,
    }
}

/// Unpacks non-spanning 64-bit paletted entries (exact inverse of `chunk::pack`).
pub(crate) fn unpack_indices(data: &[i64], count: usize, bits: u32) -> Vec<u16> {
    if bits == 0 || data.is_empty() {
        return vec![0; count];
    }
    let per_long = (64 / bits) as usize;
    let mask = if bits >= 64 {
        u64::MAX
    } else {
        (1u64 << bits) - 1
    };
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let long_idx = i / per_long;
        let shift = ((i % per_long) as u32) * bits;
        let val = data
            .get(long_idx)
            .map_or(0, |&word| ((word as u64 >> shift) & mask) as u16);
        out.push(val);
    }
    out
}

/// Converts an Anvil `block_states.palette` entry into a [`BlockSpec`], preserving
/// both block name and all state properties.
fn block_spec_from_nbt(entry: &Compound) -> BlockSpec {
    let raw_name = entry
        .get("Name")
        .and_then(Tag::as_str)
        .unwrap_or("minecraft:air");
    let name = if raw_name.contains(':') {
        raw_name.to_owned()
    } else {
        format!("minecraft:{raw_name}")
    };
    let mut properties = Vec::new();
    if let Some(props) = entry.get("Properties").and_then(Tag::as_compound) {
        for (k, v) in props {
            if let Some(s) = v.as_str() {
                properties.push((k.clone(), s.to_owned()));
            }
        }
        if properties.len() > 1 {
            properties.sort();
        }
    }
    BlockSpec { name, properties }
}

/// Surface reconstruction summary for a single `(lx, lz)` column of a chunk.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ColumnSurface {
    /// Highest natural terrain block Y (or fallback solid Y if only man-made blocks exist).
    pub ground_y: Option<i32>,
    /// Palette id of the surface block at `ground_y` inside `DecodedChunk::blocks`.
    pub surface_block_id: u16,
    /// Highest surface water/ice or lava Y above `ground_y`, if submerged.
    pub water_level: Option<i32>,
    /// `true` when the surface fluid is lava rather than water.
    pub lava: bool,
    /// `true` when snow layer or ice sits at/above the surface.
    pub frost: bool,
    /// `true` when any man-made block sits above natural terrain (or replaces the surface).
    pub man_made_above_ground: bool,
    /// `true` when the entire column contains only air.
    pub is_void: bool,
}

/// Decoded 1.21 Anvil chunk preserving full [`BlockSpec`] states and 3D biomes.
pub(crate) struct DecodedChunk {
    pub min_y: i32,
    pub max_y: i32,
    pub blocks: Blocks,
    biome_palette: Vec<String>,
    /// 64 biome palette indices per section, ordered `by * 16 + bz * 4 + bx`.
    biome_data: Vec<u16>,
}

impl DecodedChunk {
    /// Decodes `sections` from a Minecraft 1.21 Anvil chunk root compound.
    pub fn decode(chunk: &Compound) -> Self {
        let sections = chunk
            .get("sections")
            .and_then(Tag::as_list)
            .map(|l| l.items.as_slice())
            .unwrap_or(&[]);

        // Inspect actual section Y bounds from sections carrying block or biome data
        // (ignoring skylight-only padding sections above/below build height).
        let mut min_sy = i32::MAX;
        let mut max_sy = i32::MIN;
        for item in sections {
            let Some(sec) = item.as_compound() else {
                continue;
            };
            if sec.get("block_states").is_none() && sec.get("biomes").is_none() {
                continue;
            }
            if let Some(sy) = sec.get("Y").and_then(Tag::as_i64) {
                let sy = (sy as i32).clamp(-128, 127);
                min_sy = min_sy.min(sy);
                max_sy = max_sy.max(sy);
            }
        }
        if min_sy > max_sy {
            min_sy = DEFAULT_MIN_SY;
            max_sy = DEFAULT_MAX_SY;
        }

        let min_y = min_sy * 16;
        let max_y = (max_sy + 1) * 16;
        let section_count = (max_sy - min_sy + 1) as usize;

        let mut blocks = Blocks::new(min_y, max_y);
        let mut biome_palette = vec!["minecraft:plains".to_owned()];
        let mut biome_index = HashMap::new();
        biome_index.insert("minecraft:plains".to_owned(), 0u16);
        let mut biome_data = vec![0u16; section_count * 64];

        for item in sections {
            let Some(sec) = item.as_compound() else {
                continue;
            };
            let Some(sy) = sec.get("Y").and_then(Tag::as_i64) else {
                continue;
            };
            let sy = sy as i32;
            if sy < min_sy || sy > max_sy {
                continue;
            }
            let sec_offset = (sy - min_sy) as usize;

            // Decode block_states.
            if let Some(states) = sec.get("block_states").and_then(Tag::as_compound) {
                if let Some(palette_list) = states.get("palette").and_then(Tag::as_list) {
                    let local_to_global: Vec<u16> = palette_list
                        .items
                        .iter()
                        .map(|entry| {
                            entry
                                .as_compound()
                                .map(|c| blocks.id_spec(&block_spec_from_nbt(c)))
                                .unwrap_or(0)
                        })
                        .collect();
                    if !local_to_global.is_empty() {
                        let base = sec_offset * 4096;
                        if local_to_global.len() == 1 {
                            blocks.data_mut()[base..base + 4096].fill(local_to_global[0]);
                        } else if let Some(Tag::LongArray(data)) = states.get("data") {
                            let bits = chunk::bits_for(local_to_global.len()).max(4);
                            let unpacked = unpack_indices(data, 4096, bits);
                            let dst = &mut blocks.data_mut()[base..base + 4096];
                            for (slot, local_idx) in dst.iter_mut().zip(unpacked) {
                                *slot = local_to_global
                                    .get(local_idx as usize)
                                    .copied()
                                    .unwrap_or(0);
                            }
                        } else {
                            // Missing data array with multi-entry palette: fall back to palette[0].
                            blocks.data_mut()[base..base + 4096].fill(local_to_global[0]);
                        }
                    }
                }
            }

            // Decode 4×4×4 biomes.
            if let Some(biomes_tag) = sec.get("biomes").and_then(Tag::as_compound) {
                if let Some(palette_list) = biomes_tag.get("palette").and_then(Tag::as_list) {
                    let local_biomes: Vec<u16> = palette_list
                        .items
                        .iter()
                        .map(|entry| {
                            let raw = entry.as_str().unwrap_or("minecraft:plains");
                            let canonical = if raw.contains(':') {
                                raw.to_owned()
                            } else {
                                format!("minecraft:{raw}")
                            };
                            if let Some(&id) = biome_index.get(&canonical) {
                                id
                            } else {
                                let id = biome_palette.len() as u16;
                                biome_palette.push(canonical.clone());
                                biome_index.insert(canonical, id);
                                id
                            }
                        })
                        .collect();
                    if !local_biomes.is_empty() {
                        let base = sec_offset * 64;
                        if local_biomes.len() == 1 {
                            biome_data[base..base + 64].fill(local_biomes[0]);
                        } else if let Some(Tag::LongArray(data)) = biomes_tag.get("data") {
                            let bits = chunk::bits_for(local_biomes.len()).max(1);
                            let unpacked = unpack_indices(data, 64, bits);
                            let dst = &mut biome_data[base..base + 64];
                            for (slot, local_idx) in dst.iter_mut().zip(unpacked) {
                                *slot = local_biomes.get(local_idx as usize).copied().unwrap_or(0);
                            }
                        } else {
                            biome_data[base..base + 64].fill(local_biomes[0]);
                        }
                    }
                }
            }
        }

        DecodedChunk {
            min_y,
            max_y,
            blocks,
            biome_palette,
            biome_data,
        }
    }

    /// Returns the full [`BlockSpec`] at chunk-local `(lx, y, lz)`, if in bounds.
    pub fn block_spec(&self, lx: i32, y: i32, lz: i32) -> Option<&BlockSpec> {
        self.blocks.get(lx, y, lz).map(|id| self.blocks.spec(id))
    }

    /// Returns the biome string at chunk-local `(lx, y, lz)`, clamping `y` to decoded bounds.
    pub fn biome_at(&self, lx: i32, y: i32, lz: i32) -> &str {
        let clamped_y = y.clamp(self.min_y, self.max_y - 1);
        let sy = clamped_y.div_euclid(16);
        let min_sy = self.min_y.div_euclid(16);
        let ly = clamped_y.rem_euclid(16);
        let idx = ((sy - min_sy) as usize) * 64
            + ((ly / 4) as usize) * 16
            + ((lz.clamp(0, 15) / 4) as usize) * 4
            + (lx.clamp(0, 15) / 4) as usize;
        let palette_id = self.biome_data.get(idx).copied().unwrap_or(0) as usize;
        self.biome_palette
            .get(palette_id)
            .map(String::as_str)
            .unwrap_or("minecraft:plains")
    }

    /// Re-encodes this chunk's decoded 3D biomes for section `sy` into an Anvil `biomes` tag.
    pub fn section_biome_container(&self, sy: i32) -> Compound {
        let min_sy = self.min_y.div_euclid(16);
        let max_sy = (self.max_y - 1).div_euclid(16);
        let clamped_sy = sy.clamp(min_sy, max_sy);
        let base = ((clamped_sy - min_sy) as usize) * 64;
        let slice = &self.biome_data[base..base + 64];

        let mut local_palette: Vec<u16> = Vec::new();
        let mut remap: HashMap<u16, u16> = HashMap::new();
        let mut packed: Vec<u16> = Vec::with_capacity(64);
        for &global_id in slice {
            let local_id = *remap.entry(global_id).or_insert_with(|| {
                local_palette.push(global_id);
                (local_palette.len() - 1) as u16
            });
            packed.push(local_id);
        }

        let names = local_palette.iter().map(|&id| {
            self.biome_palette
                .get(id as usize)
                .map(String::as_str)
                .unwrap_or("minecraft:plains")
        });
        let mut c = compound! { "palette" => List::strings(names) };
        if local_palette.len() > 1 {
            let bits = chunk::bits_for(local_palette.len()).max(1);
            c.insert(
                "data".into(),
                Tag::LongArray(chunk::pack(packed.into_iter(), bits)),
            );
        }
        c
    }

    /// Returns `true` if any actual block in this chunk satisfies [`is_man_made`].
    pub fn has_any_man_made(&self) -> bool {
        let man_made: Vec<bool> = (0..self.blocks.palette_len())
            .map(|id| is_man_made(self.blocks.name(id as u16)))
            .collect();
        if !man_made.iter().any(|&b| b) {
            return false;
        }
        self.blocks.data().iter().any(|&id| man_made[id as usize])
    }

    /// Scans column `(lx, lz)` top-down to reconstruct terrain height, fluid level,
    /// frost, void status, and above-ground man-made presence.
    pub fn analyze_column(&self, lx: i32, lz: i32) -> ColumnSurface {
        let mut highest_water: Option<i32> = None;
        let mut highest_lava: Option<i32> = None;
        let mut highest_ice: Option<i32> = None;
        let mut frost = false;
        let mut man_made_above_ground = false;
        let mut fallback_solid: Option<(i32, u16)> = None;
        let mut natural_ground: Option<(i32, u16)> = None;
        let mut saw_non_air = false;

        for y in (self.min_y..self.max_y).rev() {
            let Some(id) = self.blocks.get(lx, y, lz) else {
                continue;
            };
            let name = self.blocks.name(id);
            if is_air(name) {
                continue;
            }
            saw_non_air = true;

            let base = base_block_id(name);
            if base == "water" || base == "bubble_column" {
                if highest_water.is_none() {
                    highest_water = Some(y);
                }
                continue;
            }
            if base == "lava" {
                if highest_lava.is_none() {
                    highest_lava = Some(y);
                }
                continue;
            }
            if base == "snow" {
                frost = true;
                continue;
            }
            if base == "ice" {
                frost = true;
                if highest_ice.is_none() {
                    highest_ice = Some(y);
                }
                continue;
            }
            if is_vegetation_or_tree(name) {
                continue;
            }
            if is_man_made(name) {
                man_made_above_ground = true;
                if fallback_solid.is_none() {
                    fallback_solid = Some((y, id));
                }
                continue;
            }

            natural_ground = Some((y, id));
            break;
        }

        if !saw_non_air {
            return ColumnSurface {
                ground_y: None,
                surface_block_id: 0,
                water_level: None,
                lava: false,
                frost: false,
                man_made_above_ground: false,
                is_void: true,
            };
        }

        let (ground_y, surface_block_id) = match natural_ground.or(fallback_solid) {
            Some((y, id)) => (Some(y), id),
            None => (None, 0),
        };
        let eff_ground = ground_y.unwrap_or(self.min_y);

        // Frozen lakes have `minecraft:ice` at the top water surface; promote ice
        // above ground into the surface water level so frozen lakes round-trip cleanly.
        let effective_water = match (highest_water, highest_ice) {
            (Some(w), Some(i)) if i > w => Some(i),
            (Some(w), _) => Some(w),
            (None, Some(i)) if i > eff_ground => Some(i),
            (None, _) => None,
        };

        let (water_level, lava) = match (effective_water, highest_lava) {
            (_, Some(l)) if l > eff_ground && effective_water.is_none_or(|w| l >= w) => {
                (Some(l), true)
            }
            (Some(w), _) if w > eff_ground => (Some(w), false),
            _ => (None, false),
        };

        ColumnSurface {
            ground_y,
            surface_block_id,
            water_level,
            lava,
            frost,
            man_made_above_ground,
            is_void: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpack_inverts_pack_across_bit_widths() {
        for bits in [1u32, 2, 3, 4, 5, 6, 8] {
            let max_val = (1u16 << bits) - 1;
            let count = if bits < 4 { 64 } else { 4096 };
            let input: Vec<u16> = (0..count).map(|i| (i as u16) % (max_val + 1)).collect();
            let packed = chunk::pack(input.iter().copied(), bits);
            let unpacked = unpack_indices(&packed, count, bits);
            assert_eq!(unpacked, input, "mismatch for {bits}-bit packing");
        }
    }

    #[test]
    fn classifiers_are_disjoint_and_accurate() {
        // Air
        assert!(is_air("minecraft:air"));
        assert!(is_air("cave_air"));
        assert!(is_air("minecraft:void_air"));
        assert!(!is_air("minecraft:stone"));

        // Fluids
        assert!(is_fluid("minecraft:water[level=0]"));
        assert!(is_fluid("minecraft:lava"));
        assert!(is_fluid("bubble_column"));
        assert!(!is_fluid("minecraft:ice"));

        // Vegetation / trees
        for b in [
            "minecraft:oak_log[axis=y]",
            "minecraft:birch_leaves[persistent=true]",
            "minecraft:oak_sapling",
            "minecraft:short_grass",
            "minecraft:dandelion",
            "minecraft:snow[layers=1]",
            "minecraft:kelp_plant",
            "minecraft:sugar_cane",
            "minecraft:moss_carpet",
        ] {
            assert!(is_vegetation_or_tree(b), "expected veg: {b}");
            assert!(!is_man_made(b), "veg must not be man-made: {b}");
        }

        // Man-made blocks
        for b in [
            "minecraft:oak_planks",
            "minecraft:stone_bricks",
            "minecraft:bricks",
            "minecraft:glass",
            "minecraft:chest[facing=north]",
            "minecraft:furnace[lit=true]",
            "minecraft:oak_stairs[facing=east,half=top]",
            "minecraft:oak_door[open=false]",
            "minecraft:red_bed",
            "minecraft:torch",
            "minecraft:lantern",
            "minecraft:rail",
            "minecraft:piston",
            "minecraft:hopper",
            "minecraft:beacon",
            "minecraft:oak_sign",
            "minecraft:ladder",
            "minecraft:scaffolding",
            "minecraft:iron_bars",
            "minecraft:bookshelf",
            "minecraft:white_wool",
            "minecraft:blue_concrete",
            "minecraft:stripped_oak_log",
        ] {
            assert!(is_man_made(b), "expected man-made: {b}");
            assert!(!is_vegetation_or_tree(b), "man-made must not be veg: {b}");
        }

        // Natural terrain blocks must NOT be man-made
        for b in [
            "minecraft:grass_block",
            "minecraft:dirt",
            "minecraft:stone",
            "minecraft:deepslate",
            "minecraft:cobblestone",
            "minecraft:mossy_cobblestone",
            "minecraft:sand",
            "minecraft:terracotta",
            "minecraft:orange_terracotta",
            "minecraft:snow_block",
            "minecraft:iron_ore",
            "minecraft:bedrock",
            "minecraft:smooth_basalt",
            "minecraft:dirt_path",
        ] {
            assert!(!is_man_made(b), "natural block flagged as man-made: {b}");
        }
    }

    #[test]
    fn terrain_mapping_covers_vanilla_surface_blocks() {
        assert_eq!(terrain_for_block("minecraft:grass_block"), Terrain::Grass);
        assert_eq!(
            terrain_for_block("minecraft:coarse_dirt"),
            Terrain::Permadirt
        );
        assert_eq!(terrain_for_block("minecraft:dirt_path"), Terrain::GrassPath);
        assert_eq!(
            terrain_for_block("minecraft:terracotta"),
            Terrain::HardenedClay
        );
        assert_eq!(
            terrain_for_block("minecraft:gray_terracotta"),
            Terrain::GreyStainedClay
        );
        assert_eq!(
            terrain_for_block("minecraft:light_gray_terracotta"),
            Terrain::LightGreyStainedClay
        );
        assert_eq!(terrain_for_block("minecraft:snow_block"), Terrain::DeepSnow);
        assert_eq!(
            terrain_for_block("minecraft:powder_snow"),
            Terrain::DeepSnow
        );
        assert_eq!(
            terrain_for_block("minecraft:pale_moss_block"),
            Terrain::PaleMoss
        );
        assert_eq!(
            terrain_for_block("minecraft:unknown_mod_block"),
            Terrain::Stone
        );
    }
}
