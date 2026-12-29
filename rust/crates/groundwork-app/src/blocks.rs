//! IDE-style Minecraft 1.21 block ID autocomplete catalogue, matcher, and egui widget.

use crate::theme;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Margin, Rect, Rounding, Sense, Stroke, TextFormat,
    TextStyle,
};
use std::hash::Hash;

/// Maximum number of suggestions shown in the floating autocomplete popup.
const MAX_POPUP_SUGGESTIONS: usize = 8;

/// Sorted static catalogue of Minecraft 1.21 Java Edition bare block IDs (without `"minecraft:"`).
pub const VANILLA_BLOCKS: &[&str] = &[
    "acacia_door",
    "acacia_fence",
    "acacia_fence_gate",
    "acacia_leaves",
    "acacia_log",
    "acacia_planks",
    "acacia_sapling",
    "acacia_slab",
    "acacia_stairs",
    "acacia_trapdoor",
    "acacia_wood",
    "air",
    "allium",
    "amethyst_block",
    "amethyst_cluster",
    "ancient_debris",
    "andesite",
    "andesite_slab",
    "andesite_stairs",
    "andesite_wall",
    "anvil",
    "azalea",
    "azalea_leaves",
    "azure_bluet",
    "bamboo",
    "bamboo_block",
    "bamboo_door",
    "bamboo_fence",
    "bamboo_fence_gate",
    "bamboo_mosaic",
    "bamboo_mosaic_slab",
    "bamboo_mosaic_stairs",
    "bamboo_planks",
    "bamboo_slab",
    "bamboo_stairs",
    "bamboo_trapdoor",
    "barrel",
    "barrier",
    "basalt",
    "beacon",
    "bedrock",
    "bee_nest",
    "beehive",
    "beetroots",
    "bell",
    "big_dripleaf",
    "birch_door",
    "birch_fence",
    "birch_fence_gate",
    "birch_leaves",
    "birch_log",
    "birch_planks",
    "birch_sapling",
    "birch_slab",
    "birch_stairs",
    "birch_trapdoor",
    "birch_wood",
    "black_carpet",
    "black_concrete",
    "black_concrete_powder",
    "black_glazed_terracotta",
    "black_stained_glass",
    "black_stained_glass_pane",
    "black_terracotta",
    "black_wool",
    "blackstone",
    "blackstone_slab",
    "blackstone_stairs",
    "blackstone_wall",
    "blast_furnace",
    "blue_carpet",
    "blue_concrete",
    "blue_concrete_powder",
    "blue_glazed_terracotta",
    "blue_ice",
    "blue_orchid",
    "blue_stained_glass",
    "blue_stained_glass_pane",
    "blue_terracotta",
    "blue_wool",
    "bone_block",
    "bookshelf",
    "brain_coral",
    "brain_coral_block",
    "brain_coral_fan",
    "brewing_stand",
    "brick_slab",
    "brick_stairs",
    "brick_wall",
    "bricks",
    "brown_carpet",
    "brown_concrete",
    "brown_concrete_powder",
    "brown_glazed_terracotta",
    "brown_mushroom",
    "brown_mushroom_block",
    "brown_stained_glass",
    "brown_stained_glass_pane",
    "brown_terracotta",
    "brown_wool",
    "bubble_coral",
    "bubble_coral_block",
    "bubble_coral_fan",
    "budding_amethyst",
    "cactus",
    "calcite",
    "calibrated_sculk_sensor",
    "campfire",
    "candle",
    "carrots",
    "cartography_table",
    "carved_pumpkin",
    "cauldron",
    "cave_air",
    "chain",
    "cherry_door",
    "cherry_fence",
    "cherry_fence_gate",
    "cherry_leaves",
    "cherry_log",
    "cherry_planks",
    "cherry_sapling",
    "cherry_slab",
    "cherry_stairs",
    "cherry_trapdoor",
    "cherry_wood",
    "chest",
    "chiseled_bookshelf",
    "chiseled_copper",
    "chiseled_deepslate",
    "chiseled_nether_bricks",
    "chiseled_polished_blackstone",
    "chiseled_quartz_block",
    "chiseled_red_sandstone",
    "chiseled_resin_bricks",
    "chiseled_sandstone",
    "chiseled_stone_bricks",
    "chiseled_tuff",
    "chiseled_tuff_bricks",
    "chorus_flower",
    "chorus_plant",
    "clay",
    "closed_eyeblossom",
    "coal_block",
    "coal_ore",
    "coarse_dirt",
    "cobbled_deepslate",
    "cobbled_deepslate_slab",
    "cobbled_deepslate_stairs",
    "cobbled_deepslate_wall",
    "cobblestone",
    "cobblestone_slab",
    "cobblestone_stairs",
    "cobblestone_wall",
    "cobweb",
    "cocoa",
    "composter",
    "conduit",
    "copper_block",
    "copper_bulb",
    "copper_door",
    "copper_grate",
    "copper_ore",
    "copper_trapdoor",
    "cornflower",
    "cracked_deepslate_bricks",
    "cracked_deepslate_tiles",
    "cracked_nether_bricks",
    "cracked_polished_blackstone_bricks",
    "cracked_stone_bricks",
    "crafting_table",
    "creaking_heart",
    "crimson_door",
    "crimson_fence",
    "crimson_fence_gate",
    "crimson_fungus",
    "crimson_hyphae",
    "crimson_nylium",
    "crimson_planks",
    "crimson_roots",
    "crimson_slab",
    "crimson_stairs",
    "crimson_stem",
    "crimson_trapdoor",
    "crying_obsidian",
    "cut_copper",
    "cut_copper_slab",
    "cut_copper_stairs",
    "cut_red_sandstone",
    "cut_sandstone",
    "cyan_carpet",
    "cyan_concrete",
    "cyan_concrete_powder",
    "cyan_glazed_terracotta",
    "cyan_stained_glass",
    "cyan_stained_glass_pane",
    "cyan_terracotta",
    "cyan_wool",
    "dandelion",
    "dark_oak_door",
    "dark_oak_fence",
    "dark_oak_fence_gate",
    "dark_oak_leaves",
    "dark_oak_log",
    "dark_oak_planks",
    "dark_oak_sapling",
    "dark_oak_slab",
    "dark_oak_stairs",
    "dark_oak_trapdoor",
    "dark_oak_wood",
    "dark_prismarine",
    "dead_brain_coral_block",
    "dead_bubble_coral_block",
    "dead_bush",
    "dead_fire_coral_block",
    "dead_horn_coral_block",
    "dead_tube_coral_block",
    "decorated_pot",
    "deepslate",
    "deepslate_brick_slab",
    "deepslate_brick_stairs",
    "deepslate_brick_wall",
    "deepslate_bricks",
    "deepslate_coal_ore",
    "deepslate_copper_ore",
    "deepslate_diamond_ore",
    "deepslate_emerald_ore",
    "deepslate_gold_ore",
    "deepslate_iron_ore",
    "deepslate_lapis_ore",
    "deepslate_redstone_ore",
    "deepslate_tile_slab",
    "deepslate_tile_stairs",
    "deepslate_tile_wall",
    "deepslate_tiles",
    "diamond_block",
    "diamond_ore",
    "diorite",
    "diorite_slab",
    "diorite_stairs",
    "diorite_wall",
    "dirt",
    "dirt_path",
    "dragon_egg",
    "dried_kelp_block",
    "dripstone_block",
    "emerald_block",
    "emerald_ore",
    "enchanting_table",
    "end_portal_frame",
    "end_rod",
    "end_stone",
    "end_stone_brick_slab",
    "end_stone_brick_stairs",
    "end_stone_brick_wall",
    "end_stone_bricks",
    "ender_chest",
    "exposed_chiseled_copper",
    "exposed_copper",
    "exposed_copper_bulb",
    "exposed_copper_grate",
    "exposed_cut_copper",
    "exposed_cut_copper_slab",
    "exposed_cut_copper_stairs",
    "farmland",
    "fern",
    "fire_coral",
    "fire_coral_block",
    "fire_coral_fan",
    "fletching_table",
    "flower_pot",
    "flowering_azalea",
    "flowering_azalea_leaves",
    "frosted_ice",
    "furnace",
    "gilded_blackstone",
    "glass",
    "glass_pane",
    "glow_lichen",
    "glowstone",
    "gold_block",
    "gold_ore",
    "granite",
    "granite_slab",
    "granite_stairs",
    "granite_wall",
    "grass_block",
    "gravel",
    "gray_carpet",
    "gray_concrete",
    "gray_concrete_powder",
    "gray_glazed_terracotta",
    "gray_stained_glass",
    "gray_stained_glass_pane",
    "gray_terracotta",
    "gray_wool",
    "green_carpet",
    "green_concrete",
    "green_concrete_powder",
    "green_glazed_terracotta",
    "green_stained_glass",
    "green_stained_glass_pane",
    "green_terracotta",
    "green_wool",
    "grindstone",
    "hanging_roots",
    "hay_block",
    "heavy_core",
    "honey_block",
    "honeycomb_block",
    "horn_coral",
    "horn_coral_block",
    "horn_coral_fan",
    "ice",
    "iron_bars",
    "iron_block",
    "iron_door",
    "iron_ore",
    "iron_trapdoor",
    "jack_o_lantern",
    "jukebox",
    "jungle_door",
    "jungle_fence",
    "jungle_fence_gate",
    "jungle_leaves",
    "jungle_log",
    "jungle_planks",
    "jungle_sapling",
    "jungle_slab",
    "jungle_stairs",
    "jungle_trapdoor",
    "jungle_wood",
    "kelp",
    "ladder",
    "lantern",
    "lapis_block",
    "lapis_ore",
    "large_amethyst_bud",
    "large_fern",
    "lava",
    "lectern",
    "light",
    "light_blue_carpet",
    "light_blue_concrete",
    "light_blue_concrete_powder",
    "light_blue_glazed_terracotta",
    "light_blue_stained_glass",
    "light_blue_stained_glass_pane",
    "light_blue_terracotta",
    "light_blue_wool",
    "light_gray_carpet",
    "light_gray_concrete",
    "light_gray_concrete_powder",
    "light_gray_glazed_terracotta",
    "light_gray_stained_glass",
    "light_gray_stained_glass_pane",
    "light_gray_terracotta",
    "light_gray_wool",
    "lightning_rod",
    "lilac",
    "lily_of_the_valley",
    "lily_pad",
    "lime_carpet",
    "lime_concrete",
    "lime_concrete_powder",
    "lime_glazed_terracotta",
    "lime_stained_glass",
    "lime_stained_glass_pane",
    "lime_terracotta",
    "lime_wool",
    "lodestone",
    "loom",
    "magenta_carpet",
    "magenta_concrete",
    "magenta_concrete_powder",
    "magenta_glazed_terracotta",
    "magenta_stained_glass",
    "magenta_stained_glass_pane",
    "magenta_terracotta",
    "magenta_wool",
    "magma_block",
    "mangrove_door",
    "mangrove_fence",
    "mangrove_fence_gate",
    "mangrove_leaves",
    "mangrove_log",
    "mangrove_planks",
    "mangrove_propagule",
    "mangrove_roots",
    "mangrove_slab",
    "mangrove_stairs",
    "mangrove_trapdoor",
    "mangrove_wood",
    "medium_amethyst_bud",
    "melon",
    "moss_block",
    "moss_carpet",
    "mossy_cobblestone",
    "mossy_cobblestone_slab",
    "mossy_cobblestone_stairs",
    "mossy_cobblestone_wall",
    "mossy_stone_brick_slab",
    "mossy_stone_brick_stairs",
    "mossy_stone_brick_wall",
    "mossy_stone_bricks",
    "mud",
    "mud_brick_slab",
    "mud_brick_stairs",
    "mud_brick_wall",
    "mud_bricks",
    "muddy_mangrove_roots",
    "mushroom_stem",
    "mycelium",
    "nether_brick_fence",
    "nether_brick_slab",
    "nether_brick_stairs",
    "nether_brick_wall",
    "nether_bricks",
    "nether_gold_ore",
    "nether_quartz_ore",
    "nether_sprouts",
    "nether_wart",
    "nether_wart_block",
    "netherite_block",
    "netherrack",
    "note_block",
    "oak_door",
    "oak_fence",
    "oak_fence_gate",
    "oak_leaves",
    "oak_log",
    "oak_planks",
    "oak_sapling",
    "oak_slab",
    "oak_stairs",
    "oak_trapdoor",
    "oak_wood",
    "obsidian",
    "ochre_froglight",
    "open_eyeblossom",
    "orange_carpet",
    "orange_concrete",
    "orange_concrete_powder",
    "orange_glazed_terracotta",
    "orange_stained_glass",
    "orange_stained_glass_pane",
    "orange_terracotta",
    "orange_tulip",
    "orange_wool",
    "oxeye_daisy",
    "oxidized_chiseled_copper",
    "oxidized_copper",
    "oxidized_copper_bulb",
    "oxidized_copper_grate",
    "oxidized_cut_copper",
    "oxidized_cut_copper_slab",
    "oxidized_cut_copper_stairs",
    "packed_ice",
    "packed_mud",
    "pale_hanging_moss",
    "pale_moss_block",
    "pale_moss_carpet",
    "pale_oak_door",
    "pale_oak_fence",
    "pale_oak_fence_gate",
    "pale_oak_leaves",
    "pale_oak_log",
    "pale_oak_planks",
    "pale_oak_sapling",
    "pale_oak_slab",
    "pale_oak_stairs",
    "pale_oak_trapdoor",
    "pale_oak_wood",
    "pearlescent_froglight",
    "peony",
    "pink_carpet",
    "pink_concrete",
    "pink_concrete_powder",
    "pink_glazed_terracotta",
    "pink_petals",
    "pink_stained_glass",
    "pink_stained_glass_pane",
    "pink_terracotta",
    "pink_tulip",
    "pink_wool",
    "pitcher_plant",
    "podzol",
    "pointed_dripstone",
    "polished_andesite",
    "polished_basalt",
    "polished_blackstone",
    "polished_blackstone_brick_slab",
    "polished_blackstone_brick_stairs",
    "polished_blackstone_brick_wall",
    "polished_blackstone_bricks",
    "polished_deepslate",
    "polished_deepslate_slab",
    "polished_deepslate_stairs",
    "polished_deepslate_wall",
    "polished_diorite",
    "polished_granite",
    "polished_tuff",
    "polished_tuff_slab",
    "polished_tuff_stairs",
    "polished_tuff_wall",
    "poppy",
    "potatoes",
    "powder_snow",
    "prismarine",
    "prismarine_bricks",
    "prismarine_slab",
    "prismarine_stairs",
    "prismarine_wall",
    "pumpkin",
    "purple_carpet",
    "purple_concrete",
    "purple_concrete_powder",
    "purple_glazed_terracotta",
    "purple_stained_glass",
    "purple_stained_glass_pane",
    "purple_terracotta",
    "purple_wool",
    "purpur_block",
    "purpur_pillar",
    "purpur_slab",
    "purpur_stairs",
    "quartz_block",
    "quartz_bricks",
    "quartz_pillar",
    "quartz_slab",
    "quartz_stairs",
    "raw_copper_block",
    "raw_gold_block",
    "raw_iron_block",
    "red_carpet",
    "red_concrete",
    "red_concrete_powder",
    "red_glazed_terracotta",
    "red_mushroom",
    "red_mushroom_block",
    "red_nether_bricks",
    "red_sand",
    "red_sandstone",
    "red_sandstone_slab",
    "red_sandstone_stairs",
    "red_sandstone_wall",
    "red_stained_glass",
    "red_stained_glass_pane",
    "red_terracotta",
    "red_tulip",
    "red_wool",
    "redstone_block",
    "redstone_lamp",
    "redstone_ore",
    "redstone_torch",
    "reinforced_deepslate",
    "resin_block",
    "resin_brick_slab",
    "resin_brick_stairs",
    "resin_brick_wall",
    "resin_bricks",
    "resin_clump",
    "respawn_anchor",
    "rooted_dirt",
    "rose_bush",
    "sand",
    "sandstone",
    "sandstone_slab",
    "sandstone_stairs",
    "sandstone_wall",
    "scaffolding",
    "sculk",
    "sculk_catalyst",
    "sculk_sensor",
    "sculk_shrieker",
    "sculk_vein",
    "sea_lantern",
    "sea_pickle",
    "seagrass",
    "short_grass",
    "shroomlight",
    "shulker_box",
    "slime_block",
    "small_amethyst_bud",
    "small_dripleaf",
    "smithing_table",
    "smoker",
    "smooth_basalt",
    "smooth_quartz",
    "smooth_red_sandstone",
    "smooth_sandstone",
    "smooth_stone",
    "smooth_stone_slab",
    "snow",
    "snow_block",
    "soul_campfire",
    "soul_lantern",
    "soul_sand",
    "soul_soil",
    "soul_torch",
    "spawner",
    "sponge",
    "spore_blossom",
    "spruce_door",
    "spruce_fence",
    "spruce_fence_gate",
    "spruce_leaves",
    "spruce_log",
    "spruce_planks",
    "spruce_sapling",
    "spruce_slab",
    "spruce_stairs",
    "spruce_trapdoor",
    "spruce_wood",
    "stone",
    "stone_brick_slab",
    "stone_brick_stairs",
    "stone_brick_wall",
    "stone_bricks",
    "stone_slab",
    "stone_stairs",
    "stonecutter",
    "stripped_acacia_log",
    "stripped_bamboo_block",
    "stripped_birch_log",
    "stripped_cherry_log",
    "stripped_crimson_stem",
    "stripped_dark_oak_log",
    "stripped_jungle_log",
    "stripped_mangrove_log",
    "stripped_oak_log",
    "stripped_pale_oak_log",
    "stripped_spruce_log",
    "stripped_warped_stem",
    "structure_void",
    "sugar_cane",
    "sunflower",
    "suspicious_gravel",
    "suspicious_sand",
    "sweet_berry_bush",
    "tall_grass",
    "tall_seagrass",
    "target",
    "terracotta",
    "tinted_glass",
    "tnt",
    "torch",
    "torchflower",
    "trapped_chest",
    "trial_spawner",
    "tube_coral",
    "tube_coral_block",
    "tube_coral_fan",
    "tuff",
    "tuff_brick_slab",
    "tuff_brick_stairs",
    "tuff_brick_wall",
    "tuff_bricks",
    "tuff_slab",
    "tuff_stairs",
    "tuff_wall",
    "twisting_vines",
    "vault",
    "verdant_froglight",
    "vine",
    "void_air",
    "warped_door",
    "warped_fence",
    "warped_fence_gate",
    "warped_fungus",
    "warped_hyphae",
    "warped_nylium",
    "warped_planks",
    "warped_roots",
    "warped_slab",
    "warped_stairs",
    "warped_stem",
    "warped_trapdoor",
    "warped_wart_block",
    "water",
    "waxed_copper_block",
    "waxed_exposed_copper",
    "waxed_oxidized_copper",
    "waxed_weathered_copper",
    "weathered_chiseled_copper",
    "weathered_copper",
    "weathered_copper_bulb",
    "weathered_copper_grate",
    "weathered_cut_copper",
    "weathered_cut_copper_slab",
    "weathered_cut_copper_stairs",
    "weeping_vines",
    "wet_sponge",
    "wheat",
    "white_carpet",
    "white_concrete",
    "white_concrete_powder",
    "white_glazed_terracotta",
    "white_stained_glass",
    "white_stained_glass_pane",
    "white_terracotta",
    "white_tulip",
    "white_wool",
    "wither_rose",
    "yellow_carpet",
    "yellow_concrete",
    "yellow_concrete_powder",
    "yellow_glazed_terracotta",
    "yellow_stained_glass",
    "yellow_stained_glass_pane",
    "yellow_terracotta",
    "yellow_wool",
];

/// Suggests up to `limit` vanilla Minecraft 1.21 bare block IDs matching `input`,
/// ranked like an IDE:
/// 1. Exact bare match
/// 2. Prefix match on the bare name
/// 3. Word/underscore segment prefix match (including multi-token queries like `"deep iron"`)
/// 4. Substring match
///
/// Ties break by shorter block ID length, then alphabetical order.
/// Returns an empty list if `input` specifies a non-`minecraft:` namespace (e.g. `"modid:foo"`).
pub fn suggest_blocks(input: &str, limit: usize) -> Vec<&'static str> {
    if limit == 0 {
        return Vec::new();
    }

    // Strip any trailing `[prop=val]` block-state suffix before matching.
    let base = input.split_once('[').map_or(input, |(before, _)| before);
    let trimmed = base.trim().to_ascii_lowercase();

    let (bare_query, explicit_minecraft_ns) = if let Some((ns, rest)) = trimmed.split_once(':') {
        if ns != "minecraft" {
            return Vec::new();
        }
        (rest.trim(), true)
    } else {
        (trimmed.as_str(), false)
    };

    if bare_query.is_empty() {
        if explicit_minecraft_ns {
            return VANILLA_BLOCKS.iter().copied().take(limit).collect();
        }
        return Vec::new();
    }

    let tokens: Vec<&str> = bare_query.split_whitespace().collect();
    if tokens.is_empty() {
        return Vec::new();
    }

    let mut ranked: Vec<(u8, usize, &'static str)> = Vec::new();
    for &block in VANILLA_BLOCKS {
        if let Some(tier) = match_rank(block, &tokens) {
            ranked.push((tier, block.len(), block));
        }
    }

    ranked.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(b.2)));
    ranked.truncate(limit);
    ranked.into_iter().map(|(_, _, b)| b).collect()
}

/// Computes the ranking tier (lower is better) for `block` against lowercased query `tokens`.
fn match_rank(block: &str, tokens: &[&str]) -> Option<u8> {
    if tokens.len() == 1 {
        let q = tokens[0];
        if block == q {
            return Some(0);
        }
        if block.starts_with(q) {
            return Some(1);
        }
        if segment_prefix_match(block, q) {
            return Some(2);
        }
        if block.contains(q) {
            return Some(4);
        }
        return None;
    }

    // Multi-token query (e.g. "deep iron" -> "deepslate_iron_ore"):
    // Prefer all tokens matching underscore segments in order, then any order, then substrings.
    let segments: Vec<&str> = block.split('_').collect();
    if multi_token_ordered_segment_prefix(&segments, tokens) {
        return Some(2);
    }
    if tokens
        .iter()
        .all(|t| segments.iter().any(|seg| seg.starts_with(t)))
    {
        return Some(3);
    }
    if tokens.iter().all(|t| block.contains(t)) {
        return Some(4);
    }
    None
}

/// Returns `true` if any underscore-delimited segment of `block` starts with `q`,
/// or (for queries containing `_`) if `q` starts on an underscore boundary.
fn segment_prefix_match(block: &str, q: &str) -> bool {
    if q.contains('_') {
        let mut search_from = 0;
        while let Some(pos) = block[search_from..].find('_') {
            let start = search_from + pos + 1;
            if block[start..].starts_with(q) {
                return true;
            }
            search_from = start;
        }
        false
    } else {
        block.split('_').any(|seg| seg.starts_with(q))
    }
}

/// Returns `true` if each token matches the prefix of a subsequent underscore segment in order.
fn multi_token_ordered_segment_prefix(segments: &[&str], tokens: &[&str]) -> bool {
    let mut seg_idx = 0;
    for &token in tokens {
        let mut matched = false;
        while seg_idx < segments.len() {
            let candidate = segments[seg_idx];
            seg_idx += 1;
            if candidate.starts_with(token) {
                matched = true;
                break;
            }
        }
        if !matched {
            return false;
        }
    }
    true
}

/// Formats `"minecraft:<bare_block>"` while preserving any trailing `[...]` block-state suffix
/// from `current`.
pub fn apply_completion(current: &str, bare_block: &str) -> String {
    let bare = bare_block.strip_prefix("minecraft:").unwrap_or(bare_block);
    if let Some(bracket_idx) = current.find('[') {
        let props = current[bracket_idx..].trim_end();
        format!("minecraft:{bare}{props}")
    } else {
        format!("minecraft:{bare}")
    }
}

/// Returns the remaining suffix of `bare_block` to render as inline ghost text when
/// `bare_block` (or `"minecraft:" + bare_block`) starts with the user's trimmed lowercase
/// input and no `[` block-state suffix is present yet.
pub fn ghost_suffix<'a>(current: &str, bare_block: &'a str) -> Option<&'a str> {
    if current.contains('[') {
        return None;
    }
    let trimmed = current.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let prefix = if let Some((ns, rest)) = lower.split_once(':') {
        if ns != "minecraft" {
            return None;
        }
        rest
    } else {
        lower.as_str()
    };

    if bare_block.starts_with(prefix) {
        bare_block.get(prefix.len()..).filter(|s| !s.is_empty())
    } else {
        None
    }
}

/// Transient per-widget autocomplete state stored in egui's temporary data map.
#[derive(Debug, Default, Clone)]
struct AutocompleteState {
    selected: usize,
    dismissed_for: Option<String>,
    last_text: String,
    was_open: bool,
    popup_rect: Option<Rect>,
}

/// Moves the `TextEdit` caret to the end of `text`.
fn set_cursor_to_end(ctx: &egui::Context, edit_id: egui::Id, text: &str) {
    if let Some(mut state) = egui::TextEdit::load_state(ctx, edit_id) {
        let end = egui::text::CCursor::new(text.chars().count());
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(end)));
        state.store(ctx, edit_id);
    }
}

/// Renders a single-line block ID `TextEdit` with IDE-style inline ghost completion,
/// Tab/Enter/Arrow key interception, and a floating suggestion popup.
pub fn block_id_edit(
    ui: &mut egui::Ui,
    id_salt: impl Hash,
    value: &mut String,
    hint: &str,
    width: f32,
) -> egui::Response {
    let edit_id = ui.make_persistent_id(id_salt);
    let state_id = edit_id.with("block_ac_state");
    let popup_id = edit_id.with("block_ac_popup");

    let mut ac = ui
        .ctx()
        .data(|d| d.get_temp::<AutocompleteState>(state_id))
        .unwrap_or_default();

    if ac.last_text != *value {
        ac.selected = 0;
        if ac.dismissed_for.as_deref() != Some(value.as_str()) {
            ac.dismissed_for = None;
        }
        ac.last_text = value.clone();
    }

    let mut suggestions = suggest_blocks(value, MAX_POPUP_SUGGESTIONS);
    if !suggestions.is_empty() {
        ac.selected = ac.selected.min(suggestions.len() - 1);
    } else {
        ac.selected = 0;
    }

    let had_focus = ui.memory(|m| m.has_focus(edit_id));
    let is_dismissed = ac.dismissed_for.as_deref() == Some(value.as_str());
    let popup_active = had_focus && !suggestions.is_empty() && !is_dismissed;
    // Also catch Escape when egui already surrendered focus in begin_pass while the popup was open.
    let can_dismiss_on_esc =
        !suggestions.is_empty() && !is_dismissed && (popup_active || ac.was_open);

    // Intercept Tab/Enter/Arrows/Escape BEFORE TextEdit runs so Tab accepts the completion
    // directly instead of moving focus away from the field, and Escape dismisses the popup
    // without closing the parent modal dialog.
    let mut accepted_by_key: Option<&'static str> = None;
    let mut dismissed_by_esc = false;
    if can_dismiss_on_esc
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        ac.dismissed_for = Some(value.clone());
        dismissed_by_esc = true;
    } else if popup_active {
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)) {
            ac.selected = (ac.selected + 1) % suggestions.len();
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)) {
            ac.selected = if ac.selected == 0 {
                suggestions.len() - 1
            } else {
                ac.selected - 1
            };
        }
        let tab = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab));
        let enter = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        if tab || enter {
            accepted_by_key = Some(suggestions[ac.selected]);
        }
    } else if had_focus
        && !suggestions.is_empty()
        && is_dismissed
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown))
    {
        ac.dismissed_for = None;
    }

    let mut changed_by_ac = false;
    if let Some(block) = accepted_by_key {
        *value = apply_completion(value, block);
        ac.dismissed_for = Some(value.clone());
        ac.last_text = value.clone();
        ac.selected = 0;
        changed_by_ac = true;
        set_cursor_to_end(ui.ctx(), edit_id, value);
    }

    // TextEdit::desired_width specifies the inner text area excluding its horizontal margin,
    // so subtract the margin to keep the widget's allocated outer width equal to `width`.
    const EDIT_MARGIN: Margin = Margin::symmetric(4.0, 2.0);
    let inner_width = (width - EDIT_MARGIN.sum().x).max(24.0);
    let output = egui::TextEdit::singleline(value)
        .id(edit_id)
        .hint_text(hint)
        .margin(EDIT_MARGIN)
        .desired_width(inner_width)
        .lock_focus(popup_active)
        .show(ui);
    let mut response = output.response;

    if dismissed_by_esc {
        ui.memory_mut(|m| m.request_focus(edit_id));
    } else if changed_by_ac {
        response.mark_changed();
        ui.memory_mut(|m| m.request_focus(edit_id));
        set_cursor_to_end(ui.ctx(), edit_id, value);
    } else if response.changed() {
        ac.selected = 0;
        ac.dismissed_for = None;
        ac.last_text = value.clone();
        suggestions = suggest_blocks(value, MAX_POPUP_SUGGESTIONS);
    }

    let pointer_in_popup = ac.popup_rect.is_some_and(|rect| {
        ui.ctx()
            .pointer_interact_pos()
            .is_some_and(|pos| rect.contains(pos))
    });
    let show_popup = !suggestions.is_empty()
        && ac.dismissed_for.as_deref() != Some(value.as_str())
        && (response.has_focus() || (ac.was_open && pointer_in_popup));

    // Inline ghost completion text directly after the typed text when the caret is at the end.
    if response.has_focus() && show_popup {
        let caret_at_end = output.cursor_range.is_none_or(|range| {
            let char_len = value.chars().count();
            range.primary.ccursor.index == char_len && range.secondary.ccursor.index == char_len
        });
        if caret_at_end {
            let active_block = suggestions[ac.selected.min(suggestions.len() - 1)];
            if let Some(suffix) = ghost_suffix(value, active_block) {
                let ghost_x = output.galley_pos.x + output.galley.size().x;
                if ghost_x < output.text_clip_rect.right() {
                    let font = TextStyle::Body.resolve(ui.style());
                    let ghost_color = Color32::from_rgba_unmultiplied(
                        theme::MUTED.r(),
                        theme::MUTED.g(),
                        theme::MUTED.b(),
                        135,
                    );
                    ui.painter().with_clip_rect(output.text_clip_rect).text(
                        pos2(ghost_x, output.galley_pos.y),
                        Align2::LEFT_TOP,
                        suffix,
                        font,
                        ghost_color,
                    );
                }
            }
        }
    }

    let mut next_popup_rect: Option<Rect> = None;
    if show_popup {
        let row_height = 26.0;
        let popup_width = response.rect.width().max(240.0);
        let estimated_height = suggestions.len() as f32 * (row_height + 2.0) + 10.0;
        let screen = ui.ctx().screen_rect();
        let below_y = response.rect.bottom() + 4.0;
        let popup_y = if below_y + estimated_height > screen.bottom() - 8.0
            && response.rect.top() - 4.0 - estimated_height >= screen.top()
        {
            response.rect.top() - 4.0 - estimated_height
        } else {
            below_y
        };
        let popup_pos = pos2(
            response.rect.left().min(screen.right() - popup_width - 8.0),
            popup_y,
        );

        let mut clicked_block: Option<&'static str> = None;
        let area_resp = egui::Area::new(popup_id)
            .order(egui::Order::Foreground)
            .fixed_pos(popup_pos)
            .interactable(true)
            .show(ui.ctx(), |ui| {
                egui::Frame::none()
                    .fill(theme::SURFACE)
                    .rounding(Rounding::same(10.0))
                    .stroke(Stroke::new(1.0f32, theme::BORDER))
                    .inner_margin(Margin::same(4.0))
                    .shadow(ui.style().visuals.popup_shadow)
                    .show(ui, |ui| {
                        ui.set_width(popup_width);
                        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                        let active_idx = ac.selected.min(suggestions.len() - 1);
                        for (idx, &block) in suggestions.iter().enumerate() {
                            let is_active = idx == active_idx;
                            let (row_rect, row_resp) = ui.allocate_exact_size(
                                vec2(ui.available_width(), row_height),
                                Sense::click(),
                            );
                            let painter = ui.painter();
                            if is_active {
                                painter.rect(
                                    row_rect,
                                    Rounding::same(6.0),
                                    theme::ACCENT_DIM,
                                    Stroke::new(1.0f32, theme::ACCENT),
                                );
                            } else if row_resp.hovered() {
                                painter.rect_filled(
                                    row_rect,
                                    Rounding::same(6.0),
                                    theme::SURFACE_HOVER,
                                );
                            }

                            let mut job = egui::text::LayoutJob::default();
                            let mono = FontId::monospace(12.5);
                            job.append(
                                "minecraft:",
                                0.0,
                                TextFormat::simple(mono.clone(), theme::MUTED),
                            );
                            job.append(
                                block,
                                0.0,
                                TextFormat::simple(
                                    mono,
                                    if is_active {
                                        Color32::WHITE
                                    } else {
                                        theme::TEXT
                                    },
                                ),
                            );
                            let galley = ui.fonts(|f| f.layout_job(job));
                            let text_pos = pos2(
                                row_rect.left() + 8.0,
                                row_rect.center().y - galley.size().y * 0.5,
                            );
                            painter.galley(text_pos, galley, theme::TEXT);

                            if is_active {
                                let badge_rect = Rect::from_min_max(
                                    pos2(row_rect.right() - 50.0, row_rect.center().y - 9.0),
                                    pos2(row_rect.right() - 6.0, row_rect.center().y + 9.0),
                                );
                                painter.rect(
                                    badge_rect,
                                    Rounding::same(4.0),
                                    Color32::from_rgba_unmultiplied(0x34, 0xd3, 0x99, 28),
                                    Stroke::new(1.0f32, theme::ACCENT),
                                );
                                painter.text(
                                    badge_rect.center(),
                                    Align2::CENTER_CENTER,
                                    "Tab ↹",
                                    FontId::proportional(10.5),
                                    theme::ACCENT,
                                );
                            }

                            if row_resp
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                clicked_block = Some(block);
                            }
                        }
                    });
            });

        // Keep the autocomplete popup above foreground modal dialogs.
        ui.ctx().move_to_top(area_resp.response.layer_id);
        next_popup_rect = Some(area_resp.response.rect);

        if let Some(block) = clicked_block {
            *value = apply_completion(value, block);
            ac.dismissed_for = Some(value.clone());
            ac.last_text = value.clone();
            ac.selected = 0;
            response.mark_changed();
            ui.memory_mut(|m| m.request_focus(edit_id));
            set_cursor_to_end(ui.ctx(), edit_id, value);
            next_popup_rect = None;
        }
    }

    ac.was_open = next_popup_rect.is_some();
    ac.popup_rect = next_popup_rect;
    ui.ctx().data_mut(|d| d.insert_temp(state_id, ac));

    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanilla_blocks_sorted_unique_and_valid() {
        assert!(
            VANILLA_BLOCKS.len() >= 450,
            "expected comprehensive 1.21 catalogue (>= 450 blocks), got {}",
            VANILLA_BLOCKS.len()
        );
        for window in VANILLA_BLOCKS.windows(2) {
            assert!(
                window[0] < window[1],
                "VANILLA_BLOCKS not strictly sorted/unique at {:?} >= {:?}",
                window[0],
                window[1]
            );
        }
        for &id in VANILLA_BLOCKS {
            assert!(
                !id.is_empty()
                    && !id.contains(':')
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
                "invalid bare block ID: {id:?}"
            );
        }
        // Spot-check key Minecraft 1.21 blocks across biomes and updates.
        for required in [
            "stone",
            "deepslate_iron_ore",
            "pale_oak_log",
            "resin_bricks",
            "creaking_heart",
            "tuff_bricks",
            "copper_bulb",
            "trial_spawner",
            "cherry_leaves",
            "bamboo_mosaic",
            "mangrove_propagule",
            "sculk_catalyst",
            "cave_air",
            "void_air",
            "light",
        ] {
            assert!(
                VANILLA_BLOCKS.binary_search(&required).is_ok(),
                "missing expected 1.21 block {required:?}"
            );
        }
    }

    #[test]
    fn suggest_blocks_ranks_bare_and_namespaced_queries() {
        // Exact match ranks first, then prefix matches, then segment matches, then substrings.
        let stone = suggest_blocks("stone", 40);
        assert_eq!(stone.first().copied(), Some("stone"));
        let pos_prefix = stone.iter().position(|&b| b == "stone_bricks").unwrap();
        let pos_segment = stone.iter().position(|&b| b == "end_stone").unwrap();
        let pos_substr = stone.iter().position(|&b| b == "cobblestone").unwrap();
        assert!(pos_prefix < pos_segment);
        assert!(pos_segment < pos_substr);

        let iron = suggest_blocks("iron", 8);
        assert_eq!(iron.first().copied(), Some("iron_ore"));
        let iron_pos = iron.iter().position(|&b| b == "iron_ore").unwrap();
        let deep_iron = suggest_blocks("iron", 20);
        let deep_pos = deep_iron
            .iter()
            .position(|&b| b == "deepslate_iron_ore")
            .unwrap();
        assert!(iron_pos < deep_pos);

        // Namespaced `minecraft:` and case-insensitive input behave identically to bare input.
        assert_eq!(
            suggest_blocks("minecraft:deepsl", 8),
            suggest_blocks("deepsl", 8)
        );
        assert_eq!(suggest_blocks("DEEPSL", 8), suggest_blocks("deepsl", 8));
        assert_eq!(
            suggest_blocks("minecraft:deepsl", 8).first().copied(),
            Some("deepslate")
        );

        // Bare `minecraft:` returns leading suggestions; empty input or zero limit returns none.
        assert_eq!(suggest_blocks("minecraft:", 5).len(), 5);
        assert!(suggest_blocks("", 8).is_empty());
        assert!(suggest_blocks("stone", 0).is_empty());
    }

    #[test]
    fn suggest_blocks_supports_multi_token_and_block_states() {
        let deep_iron = suggest_blocks("deep iron", 8);
        assert_eq!(deep_iron.first().copied(), Some("deepslate_iron_ore"));

        let oak_prop = suggest_blocks("oak_log[axis=y]", 5);
        assert_eq!(oak_prop.first().copied(), Some("oak_log"));

        let ns_prop = suggest_blocks("minecraft:cherry_stair[facing=north]", 5);
        assert_eq!(ns_prop.first().copied(), Some("cherry_stairs"));
    }

    #[test]
    fn suggest_blocks_ignores_non_minecraft_namespaces() {
        assert!(suggest_blocks("modid:foo", 8).is_empty());
        assert!(suggest_blocks("create:andesite", 8).is_empty());
        assert!(suggest_blocks(":stone", 8).is_empty());
    }

    #[test]
    fn apply_completion_preserves_block_state_suffix() {
        assert_eq!(
            apply_completion("deepsl", "deepslate"),
            "minecraft:deepslate"
        );
        assert_eq!(
            apply_completion("minecraft:deepsl", "deepslate"),
            "minecraft:deepslate"
        );
        assert_eq!(
            apply_completion("oak_log[axis=y]", "oak_log"),
            "minecraft:oak_log[axis=y]"
        );
        assert_eq!(
            apply_completion("oak[axis=y,waterlogged=false] ", "oak_stairs"),
            "minecraft:oak_stairs[axis=y,waterlogged=false]"
        );
    }

    #[test]
    fn ghost_suffix_handles_bare_namespaced_and_edge_cases() {
        assert_eq!(ghost_suffix("deepsl", "deepslate"), Some("ate"));
        assert_eq!(ghost_suffix("DEEPSL", "deepslate"), Some("ate"));
        assert_eq!(ghost_suffix("minecraft:deepsl", "deepslate"), Some("ate"));
        assert_eq!(ghost_suffix("minecraft:", "stone"), Some("stone"));
        assert_eq!(ghost_suffix("stone", "stone"), None);
        assert_eq!(ghost_suffix("minecraft:stone", "stone"), None);
        assert_eq!(ghost_suffix("deep iron", "deepslate_iron_ore"), None);
        assert_eq!(ghost_suffix("oak_log[axis=y]", "oak_log"), None);
        assert_eq!(ghost_suffix("modid:st", "stone"), None);
        assert_eq!(ghost_suffix("", "stone"), None);
    }

    #[test]
    fn escape_dismisses_popup_without_leaking_to_parent_modal() {
        let ctx = egui::Context::default();
        let mut value = "deepsl".to_owned();
        let mut edit_id = egui::Id::NULL;

        // Frame 1: render widget and request focus.
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let resp = block_id_edit(ui, "test_escape_field", &mut value, "hint", 200.0);
                edit_id = resp.id;
                resp.request_focus();
            });
        });
        assert!(ctx.memory(|m| m.has_focus(edit_id)));

        // Frame 2: focused frame opens the autocomplete popup.
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = block_id_edit(ui, "test_escape_field", &mut value, "hint", 200.0);
            });
        });

        let esc_event = || {
            let mut input = egui::RawInput::default();
            input.events.push(egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });
            input
        };

        // Frame 3: first Escape dismisses the popup and is consumed before the modal checks it.
        let mut esc_leaked = true;
        let _ = ctx.run(esc_event(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = block_id_edit(ui, "test_escape_field", &mut value, "hint", 200.0);
            });
            esc_leaked = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        });
        assert!(
            !esc_leaked,
            "first Escape should be consumed by autocomplete popup and not close parent modal"
        );

        // Frame 4: second Escape (popup already dismissed) reaches the parent modal.
        let mut second_esc_seen = false;
        let _ = ctx.run(esc_event(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = block_id_edit(ui, "test_escape_field", &mut value, "hint", 200.0);
            });
            second_esc_seen = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        });
        assert!(
            second_esc_seen,
            "second Escape after popup dismissal should pass through to parent modal"
        );
    }

    #[test]
    fn tab_completes_active_block_suggestion() {
        let ctx = egui::Context::default();
        let mut value = "deepsl".to_owned();

        // Frame 1: focus the widget.
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let resp = block_id_edit(ui, "test_tab_field", &mut value, "hint", 200.0);
                resp.request_focus();
            });
        });
        // Frame 2: open popup while focused.
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = block_id_edit(ui, "test_tab_field", &mut value, "hint", 200.0);
            });
        });
        // Frame 3: press Tab to accept the top suggestion ("deepslate").
        let mut tab_input = egui::RawInput::default();
        tab_input.events.push(egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: Some(egui::Key::Tab),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut changed = false;
        let _ = ctx.run(tab_input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let resp = block_id_edit(ui, "test_tab_field", &mut value, "hint", 200.0);
                changed = resp.changed();
            });
        });
        assert!(changed, "Tab completion should mark response changed");
        assert_eq!(value, "minecraft:deepslate");
    }

    #[test]
    fn block_id_edit_outer_width_matches_requested_width() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut short = "minecraft:stone".to_owned();
        let mut long =
            "minecraft:waxed_weathered_cut_copper_stairs[facing=north,waterlogged=true]".to_owned();
        let mut short_outer_w = 0.0;
        let mut long_outer_w = 0.0;

        // Measure the actual space allocated in the parent Ui (TextEdit::show returns its inner
        // rect in response.rect while allocating inner + margin in the parent Ui).
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                short_outer_w = ui
                    .horizontal(|ui| {
                        block_id_edit(ui, "short_w_test", &mut short, "hint", 180.0);
                    })
                    .response
                    .rect
                    .width();
                long_outer_w = ui
                    .horizontal(|ui| {
                        block_id_edit(ui, "long_w_test", &mut long, "hint", 260.0);
                    })
                    .response
                    .rect
                    .width();
            });
        });

        assert!(
            (short_outer_w - 180.0).abs() <= 0.5,
            "expected short block_id_edit allocated outer width ~180.0, got {short_outer_w}"
        );
        assert!(
            (long_outer_w - 260.0).abs() <= 0.5,
            "expected long block_id_edit allocated outer width ~260.0, got {long_outer_w}"
        );
    }
}
