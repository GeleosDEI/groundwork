//! `level.dat` for Minecraft 1.21. Equivalent of `Java118Level` for the
//! settings the Rust model has so far.

use crate::{Error, McVersion, Outside};
use groundwork_core::{DimensionKind, GameMode, World};
use groundwork_nbt::{compound, Compound, List, Tag, TAG_COMPOUND, TAG_STRING};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// NBT format version of Anvil level.dat files.
const ANVIL_VERSION: i32 = 19133;

/// Metadata extracted from an existing Minecraft `level.dat`.
#[derive(Debug, Clone)]
pub(crate) struct LevelMeta {
    pub name: String,
    pub seed: u64,
    pub spawn: (i32, i32),
    pub game_mode: GameMode,
    pub allow_cheats: bool,
    pub map_features: bool,
}

/// Errors encountered while reading or updating `level.dat`.
pub(crate) enum LevelDatError {
    Missing(PathBuf),
    Invalid(String),
    Nbt(groundwork_nbt::Error),
}

/// Reads metadata from `save_dir/level.dat`.
pub(crate) fn read_level_dat(save_dir: &Path) -> Result<LevelMeta, LevelDatError> {
    let path = save_dir.join("level.dat");
    if !path.is_file() {
        return Err(LevelDatError::Missing(path));
    }
    let (_, root) = groundwork_nbt::read_file(&path).map_err(LevelDatError::Nbt)?;
    let data = root
        .get("Data")
        .and_then(Tag::as_compound)
        .ok_or_else(|| LevelDatError::Invalid("level.dat is missing a Data compound".into()))?;

    let fallback_name = save_dir
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Imported World");
    let name = data
        .get("LevelName")
        .and_then(Tag::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_name)
        .to_owned();

    let world_gen = data.get("WorldGenSettings").and_then(Tag::as_compound);
    let seed = world_gen
        .and_then(|wg| wg.get("seed"))
        .and_then(Tag::as_i64)
        .or_else(|| data.get("RandomSeed").and_then(Tag::as_i64))
        .unwrap_or(0) as u64;

    let hardcore = data
        .get("hardcore")
        .and_then(Tag::as_i64)
        .is_some_and(|v| v != 0);
    let game_type = data.get("GameType").and_then(Tag::as_i64).unwrap_or(0);
    let game_mode = if hardcore {
        GameMode::Hardcore
    } else {
        match game_type {
            1 => GameMode::Creative,
            2 => GameMode::Adventure,
            3 => GameMode::Spectator,
            _ => GameMode::Survival,
        }
    };

    let allow_cheats = data
        .get("allowCommands")
        .and_then(Tag::as_i64)
        .is_some_and(|v| v != 0);

    let map_features = world_gen
        .and_then(|wg| wg.get("generate_features"))
        .and_then(Tag::as_i64)
        .or_else(|| data.get("MapFeatures").and_then(Tag::as_i64))
        .is_none_or(|v| v != 0);

    // Support both Minecraft 1.21.9+ (`spawn.pos: IntArray[x, y, z]`) and legacy `SpawnX`/`SpawnZ`.
    let spawn = data
        .get("spawn")
        .and_then(Tag::as_compound)
        .and_then(|s| s.get("pos"))
        .and_then(|t| match t {
            Tag::IntArray(pos) if pos.len() >= 3 => Some((pos[0], pos[2])),
            _ => None,
        })
        .unwrap_or_else(|| {
            let sx = data.get("SpawnX").and_then(Tag::as_i64).unwrap_or(0) as i32;
            let sz = data.get("SpawnZ").and_then(Tag::as_i64).unwrap_or(0) as i32;
            (sx, sz)
        });

    Ok(LevelMeta {
        name,
        seed,
        spawn,
        game_mode,
        allow_cheats,
        map_features,
    })
}

/// Updates spawn coordinates in an existing `level.dat` when `world.spawn` falls
/// inside an Overworld tile, preserving all other existing `level.dat` fields.
pub(crate) fn update_level_dat_spawn(world: &World, save_dir: &Path) -> Result<(), LevelDatError> {
    let path = save_dir.join("level.dat");
    if !path.is_file() {
        return Err(LevelDatError::Missing(path));
    }
    let (root_name, mut root) = groundwork_nbt::read_file(&path).map_err(LevelDatError::Nbt)?;
    let data = root
        .get_mut("Data")
        .and_then(|t| match t {
            Tag::Compound(c) => Some(c),
            _ => None,
        })
        .ok_or_else(|| LevelDatError::Invalid("level.dat is missing a Data compound".into()))?;

    let spawn_y = world.dimension(DimensionKind::Overworld).and_then(|d| {
        let (x, z) = world.spawn;
        let ground = d.int_height_at(x, z)?;
        let water = d.water_level_at(x, z)?;
        Some((ground.max(water) + 1).clamp(d.min_height, d.max_height - 1))
    });

    if let Some(sy) = spawn_y {
        let (sx, sz) = world.spawn;
        data.insert("SpawnX".into(), Tag::Int(sx));
        data.insert("SpawnY".into(), Tag::Int(sy));
        data.insert("SpawnZ".into(), Tag::Int(sz));
        if let Some(Tag::Compound(spawn_tag)) = data.get_mut("spawn") {
            if matches!(spawn_tag.get("pos"), Some(Tag::IntArray(_))) {
                spawn_tag.insert("pos".into(), Tag::IntArray(vec![sx, sy, sz]));
            }
        }
    }

    groundwork_nbt::write_file(&path, &root_name, &root, groundwork_nbt::Compression::Gzip)
        .map_err(LevelDatError::Nbt)?;
    Ok(())
}

pub fn write_level_dat(
    world: &World,
    dir: &Path,
    spawn_y: i32,
    outside: Outside,
    version: McVersion,
) -> Result<(), Error> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let (game_type, hardcore) = match world.game_mode {
        GameMode::Survival => (0i32, false),
        GameMode::Creative => (1, false),
        GameMode::Adventure => (2, false),
        GameMode::Spectator => (3, false),
        GameMode::Hardcore => (0, true),
    };
    let seed = world.seed as i64;

    let overworld_generator = match outside {
        Outside::Vanilla => {
            noise_generator("minecraft:overworld", multi_noise("minecraft:overworld"))
        }
        // The "The Void" superflat preset.
        // Bedrock, stone up to y=31, a sand floor at 32 and water up to 62.
        Outside::Ocean => compound! {
            "type" => "minecraft:flat",
            "settings" => compound! {
                "biome" => "minecraft:ocean",
                "features" => false,
                "lakes" => false,
                "layers" => List::compounds(vec![
                    compound! { "block" => "minecraft:bedrock", "height" => 1i32 },
                    compound! { "block" => "minecraft:stone", "height" => 95i32 },
                    compound! { "block" => "minecraft:sand", "height" => 1i32 },
                    compound! { "block" => "minecraft:water", "height" => 30i32 },
                ]),
                "structure_overrides" => List::empty(TAG_STRING),
            },
        },
        Outside::Void => compound! {
            "type" => "minecraft:flat",
            "settings" => compound! {
                "biome" => "minecraft:the_void",
                "features" => false,
                "lakes" => false,
                "layers" => List::compounds(vec![compound! { "block" => "minecraft:air", "height" => 1i32 }]),
                "structure_overrides" => List::empty(TAG_STRING),
            },
        },
    };

    let data = compound! {
        "DataVersion" => version.data_version(),
        "version" => ANVIL_VERSION,
        "Version" => compound! {
            "Id" => version.data_version(),
            "Name" => version.name(),
            "Series" => "main",
            "Snapshot" => false,
        },
        "LevelName" => world.name.as_str(),
        "GameType" => game_type,
        "hardcore" => hardcore,
        "allowCommands" => world.allow_cheats,
        "Difficulty" => if hardcore { 3i8 } else { 2i8 },
        "initialized" => true,
        "LastPlayed" => now,
        "Time" => 0i64,
        "DayTime" => 0i64,
        "SpawnX" => world.spawn.0,
        "SpawnY" => spawn_y,
        "SpawnZ" => world.spawn.1,
        "SpawnAngle" => 0f32,
        "raining" => false,
        "rainTime" => 0i32,
        "thundering" => false,
        "thunderTime" => 0i32,
        "clearWeatherTime" => 0i32,
        "WasModded" => false,
        "ServerBrands" => List::strings(["Groundwork"]),
        "DataPacks" => compound! {
            "Enabled" => List::strings(["vanilla"]),
            "Disabled" => List::empty(TAG_STRING),
        },
        "GameRules" => compound! {},
        "WorldGenSettings" => compound! {
            "seed" => seed,
            "generate_features" => world.map_features,
            "bonus_chest" => false,
            "dimensions" => compound! {
                "minecraft:overworld" => compound! {
                    "type" => "minecraft:overworld",
                    "generator" => overworld_generator,
                },
                "minecraft:the_nether" => compound! {
                    "type" => "minecraft:the_nether",
                    "generator" => noise_generator("minecraft:nether", multi_noise("minecraft:nether")),
                },
                "minecraft:the_end" => compound! {
                    "type" => "minecraft:the_end",
                    "generator" => noise_generator("minecraft:end", compound! { "type" => "minecraft:the_end" }),
                },
            },
        },
        "ScheduledEvents" => List::empty(TAG_COMPOUND),
    };
    let root = compound! { "Data" => Tag::Compound(data) };
    groundwork_nbt::write_file(
        dir.join("level.dat"),
        "",
        &root,
        groundwork_nbt::Compression::Gzip,
    )?;
    Ok(())
}

fn noise_generator(settings: &str, biome_source: Compound) -> Compound {
    compound! { "type" => "minecraft:noise", "settings" => settings, "biome_source" => biome_source }
}

fn multi_noise(preset: &str) -> Compound {
    compound! { "type" => "minecraft:multi_noise", "preset" => preset }
}
