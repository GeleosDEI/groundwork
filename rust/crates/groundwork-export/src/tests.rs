use super::*;
use groundwork_core::generate::{generate, GenerateOptions};
use groundwork_core::layers::{DataSize, OverlayPattern};
use groundwork_core::{
    biomes, layers, ops, CaveFillMode, CaveLayer, CeilingMode, CollideMode, CustomLayer,
    CustomObject, CustomObjectLayer, CustomTerrain, EdgeShape, FloorMode, GroundCoverLayer,
    LeafDecayMode, MaterialMode, MaterialRow, MixedMaterial, ObjectBlock, ObjectPlacement,
    OreDistribution, OreEntry, OresLayer, PlantEntry, PlantSpecies, PlantsLayer,
    ReplaceUnderground, Terrain, WaterlogMode,
};
use groundwork_nbt::Tag;
use std::collections::BTreeMap;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("groundwork-export-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Decodes the block name and properties at `(x, y, z)` local to a chunk from its NBT.
fn block_state_at(
    chunk: &groundwork_nbt::Compound,
    x: i32,
    y: i32,
    z: i32,
) -> (String, BTreeMap<String, String>) {
    let sections = chunk["sections"].as_list().unwrap();
    let section = sections
        .items
        .iter()
        .map(|s| s.as_compound().unwrap())
        .find(|s| s["Y"] == Tag::Byte(y.div_euclid(16) as i8))
        .unwrap();
    let states = section["block_states"].as_compound().unwrap();
    let palette = &states["palette"].as_list().unwrap().items;
    let index = match states.get("data") {
        None => 0,
        Some(Tag::LongArray(data)) => {
            let bits = (usize::BITS - (palette.len() - 1).leading_zeros()).max(4) as usize;
            let per_long = 64 / bits;
            let i = (y.rem_euclid(16) * 256 + z * 16 + x) as usize;
            ((data[i / per_long] as u64 >> ((i % per_long) * bits)) & ((1 << bits) - 1)) as usize
        }
        other => panic!("unexpected data tag {other:?}"),
    };
    let entry = palette[index].as_compound().unwrap();
    let name = entry["Name"].as_str().unwrap().to_owned();
    let mut props = BTreeMap::new();
    if let Some(p) = entry.get("Properties").and_then(Tag::as_compound) {
        for (k, v) in p {
            props.insert(k.clone(), v.as_str().unwrap().to_owned());
        }
    }
    (name, props)
}

/// Decodes the block name at `(x, y, z)` local to a chunk from its NBT.
fn block_at(chunk: &groundwork_nbt::Compound, x: i32, y: i32, z: i32) -> String {
    block_state_at(chunk, x, y, z).0
}

#[test]
fn exports_a_loadable_world_layout() {
    let opts = GenerateOptions {
        width_tiles: 2,
        length_tiles: 1,
        hilliness: 0.0,
        base_height: 70.0,
        water_level: 62,
        terrain: Terrain::BareGrass,
        seed: 99,
        ..Default::default()
    };
    let mut dim = generate(&opts).unwrap();
    // A frozen lake at the origin and a sand patch.
    ops::flatten(
        &mut dim,
        ops::Shape::Square {
            x: 8,
            y: 8,
            radius: 4,
        },
        ops::Falloff::Constant,
        Some(55.0),
    );
    ops::flood(&mut dim, 8, 8, 62, false, 10_000).unwrap();
    ops::paint_layer(
        &mut dim,
        ops::Shape::Square {
            x: 8,
            y: 8,
            radius: 6,
        },
        ops::Falloff::Constant,
        layers::FROST,
        1,
    );
    ops::paint_terrain(
        &mut dim,
        ops::Shape::Rect {
            x0: 20,
            y0: 0,
            x1: 20,
            y1: 0,
        },
        ops::Falloff::Constant,
        Terrain::Sand,
    );
    let mut world = World::new("Export test", 99, dim);
    world.spawn = (30, 30);

    let dir = temp_dir("basic");
    let report = export(&world, &dir, &ExportOptions::default()).unwrap();
    assert_eq!(report.chunks, 2 * 64);
    assert_eq!(report.regions, 2); // tiles -1 and 0 fall in regions -1 and 0

    let (_, level) = groundwork_nbt::read_file(dir.join("level.dat")).unwrap();
    let data = level["Data"].as_compound().unwrap();
    assert_eq!(data["LevelName"].as_str(), Some("Export test"));
    assert_eq!(data["SpawnY"], Tag::Int(71));

    let mut region =
        groundwork_anvil::RegionFile::open_read_only(dir.join("region").join("r.0.0.mca")).unwrap();
    assert_eq!(region.chunk_count(), 64);
    let chunk = region.read_chunk(0, 0).unwrap().unwrap();
    assert_eq!(chunk["Status"].as_str(), Some("minecraft:full"));
    assert_eq!(chunk["yPos"], Tag::Int(-4));
    assert_eq!(chunk["sections"].as_list().unwrap().items.len(), 24);

    assert_eq!(block_at(&chunk, 0, -64, 0), "minecraft:bedrock");
    assert_eq!(block_at(&chunk, 0, -10, 0), "minecraft:deepslate");
    assert_eq!(block_at(&chunk, 0, 70, 0), "minecraft:grass_block");
    // Only the exposed surface block gets grass_block; subsurface top-layer blocks use dirt.
    assert_eq!(block_at(&chunk, 0, 69, 0), "minecraft:dirt");
    assert_eq!(block_at(&chunk, 0, 60, 0), "minecraft:stone");
    assert_eq!(block_at(&chunk, 0, 71, 0), "minecraft:air");
    // Lake: dirt bottom (grass converted), water, ice on top, snow on the shore.
    assert_eq!(block_at(&chunk, 8, 55, 8), "minecraft:dirt");
    assert_eq!(block_at(&chunk, 8, 60, 8), "minecraft:water");
    assert_eq!(block_at(&chunk, 8, 62, 8), "minecraft:ice");
    assert_eq!(block_at(&chunk, 14, 71, 14), "minecraft:snow");
    assert_eq!(block_at(&chunk, 15, 71, 15), "minecraft:air");
    // Biome: frozen lake columns get frozen_ocean, the rest plains.
    let biomes = chunk["sections"].as_list().unwrap().items[0]
        .as_compound()
        .unwrap()["biomes"]
        .as_compound()
        .unwrap();
    let names: Vec<_> = biomes["palette"]
        .as_list()
        .unwrap()
        .items
        .iter()
        .map(|t| t.as_str().unwrap())
        .collect();
    assert!(names.contains(&"minecraft:plains"), "{names:?}");
    assert!(
        names.contains(&"minecraft:frozen_ocean") || names.contains(&"minecraft:snowy_plains"),
        "{names:?}"
    );

    let sand_chunk = region.read_chunk(1, 0).unwrap().unwrap();
    assert_eq!(block_at(&sand_chunk, 4, 70, 0), "minecraft:sand");

    // Refuses to overwrite without permission.
    assert!(matches!(
        export(&world, &dir, &ExportOptions::default()),
        Err(Error::Refused(_))
    ));
    let again = ExportOptions {
        overwrite: true,
        ..Default::default()
    };
    assert!(export(&world, &dir, &again).is_ok());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn void_layer_and_warnings() {
    let mut dim = generate(&GenerateOptions {
        width_tiles: 1,
        length_tiles: 1,
        terrain: Terrain::Custom1,
        ..Default::default()
    })
    .unwrap();
    // A 1×1 world is tile (0,0); void out its first chunk.
    ops::paint_layer(
        &mut dim,
        ops::Shape::Rect {
            x0: 0,
            y0: 0,
            x1: 15,
            y1: 15,
        },
        ops::Falloff::Constant,
        layers::VOID,
        1,
    );
    let world = World::new("Void", 1, dim);
    let dir = temp_dir("void");
    let report = export(
        &world,
        &dir,
        &ExportOptions {
            outside: Outside::Void,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        report.warnings.iter().any(|w| w.contains("Custom 1")),
        "{:?}",
        report.warnings
    );
    let mut region =
        groundwork_anvil::RegionFile::open_read_only(dir.join("region").join("r.0.0.mca")).unwrap();
    let chunk = region.read_chunk(0, 0).unwrap().unwrap();
    assert_eq!(block_at(&chunk, 0, -64, 0), "minecraft:air");
    assert_eq!(block_at(&chunk, 15, 64, 15), "minecraft:air");
    let next = region.read_chunk(1, 0).unwrap().unwrap();
    assert_eq!(block_at(&next, 0, -64, 0), "minecraft:bedrock");
    let (_, level) = groundwork_nbt::read_file(dir.join("level.dat")).unwrap();
    let gen = &level["Data"].as_compound().unwrap()["WorldGenSettings"]
        .as_compound()
        .unwrap()["dimensions"]
        .as_compound()
        .unwrap()["minecraft:overworld"]
        .as_compound()
        .unwrap()["generator"];
    assert_eq!(
        gen.as_compound().unwrap()["type"].as_str(),
        Some("minecraft:flat")
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn forests_and_1_21_11_format() {
    let opts = GenerateOptions {
        width_tiles: 1,
        length_tiles: 1,
        hilliness: 0.0,
        base_height: 70.0,
        terrain: Terrain::Grass,
        seed: 5,
        ..Default::default()
    };
    let mut dim = generate(&opts).unwrap();
    let all = ops::Shape::Rect {
        x0: 0,
        y0: 0,
        x1: 127,
        y1: 127,
    };
    ops::paint_layer(&mut dim, all, ops::Falloff::Constant, layers::DECIDUOUS, 15);
    let world = World::new("Forest", 5, dim);
    let dir = temp_dir("forest");
    export(&world, &dir, &ExportOptions::default()).unwrap();

    let (_, level) = groundwork_nbt::read_file(dir.join("level.dat")).unwrap();
    let data = level["Data"].as_compound().unwrap();
    assert_eq!(data["DataVersion"], Tag::Int(4671));
    assert_eq!(
        data["Version"].as_compound().unwrap()["Name"].as_str(),
        Some("1.21.11")
    );

    let mut region =
        groundwork_anvil::RegionFile::open_read_only(dir.join("region").join("r.0.0.mca")).unwrap();
    let (mut logs, mut leaves) = (0, 0);
    for cz in 0..8 {
        for cx in 0..8 {
            let chunk = region.read_chunk(cx, cz).unwrap().unwrap();
            assert_eq!(chunk["DataVersion"], Tag::Int(4671));
            for section in &chunk["sections"].as_list().unwrap().items {
                let palette = &section.as_compound().unwrap()["block_states"]
                    .as_compound()
                    .unwrap()["palette"];
                for entry in &palette.as_list().unwrap().items {
                    let entry = entry.as_compound().unwrap();
                    let name = entry["Name"].as_str().unwrap();
                    if name.ends_with("_log") {
                        logs += 1;
                    }
                    if name.ends_with("_leaves") {
                        leaves += 1;
                        let props = entry["Properties"].as_compound().unwrap();
                        assert_eq!(props["persistent"].as_str(), Some("true"));
                    }
                }
            }
        }
    }
    // Every chunk of a dense forest should have trees in it.
    assert!(logs >= 64 && leaves >= 64, "logs {logs}, leaves {leaves}");
    // A trunk sits directly on the grass.
    let chunk = region.read_chunk(3, 3).unwrap().unwrap();
    let column_has_log =
        (0..16).any(|x| (0..16).any(|z| block_at(&chunk, x, 71, z).ends_with("_log")));
    assert!(column_has_log);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn endless_ocean_outside() {
    let dim = generate(&GenerateOptions {
        width_tiles: 1,
        length_tiles: 1,
        ..Default::default()
    })
    .unwrap();
    let world = World::new("Sea", 1, dim);
    let dir = temp_dir("ocean");
    export(
        &world,
        &dir,
        &ExportOptions {
            outside: Outside::Ocean,
            version: McVersion::V1_21_1,
            ..Default::default()
        },
    )
    .unwrap();
    let (_, level) = groundwork_nbt::read_file(dir.join("level.dat")).unwrap();
    let data = level["Data"].as_compound().unwrap();
    assert_eq!(data["DataVersion"], Tag::Int(3955));
    let generator = data["WorldGenSettings"].as_compound().unwrap()["dimensions"]
        .as_compound()
        .unwrap()["minecraft:overworld"]
        .as_compound()
        .unwrap()["generator"]
        .as_compound()
        .unwrap();
    let settings = generator["settings"].as_compound().unwrap();
    assert_eq!(settings["biome"].as_str(), Some("minecraft:ocean"));
    // Layers stack from y=-64; the water must top out at sea level, y=62.
    let total: i64 = settings["layers"]
        .as_list()
        .unwrap()
        .items
        .iter()
        .map(|l| l.as_compound().unwrap()["height"].as_i64().unwrap())
        .sum();
    assert_eq!(-64 + total - 1, 62);
    std::fs::remove_dir_all(&dir).ok();
}

/// Counts blocks by name over the whole of one chunk.
fn count_blocks(chunk: &groundwork_nbt::Compound, pred: impl Fn(&str) -> bool) -> usize {
    let mut n = 0;
    for y in -64..320 {
        for z in 0..16 {
            for x in 0..16 {
                if pred(&block_at(chunk, x, y, z)) {
                    n += 1;
                }
            }
        }
    }
    n
}

#[test]
fn ores_and_caverns() {
    let flat = GenerateOptions {
        width_tiles: 1,
        length_tiles: 1,
        hilliness: 0.0,
        base_height: 100.0,
        water_level: -64,
        terrain: Terrain::Stone,
        seed: 11,
        ..Default::default()
    };
    // Default: Resources level 8 everywhere, no caverns.
    let world = World::new("Ores", 11, generate(&flat).unwrap());
    let dir = temp_dir("ores");
    export(&world, &dir, &ExportOptions::default()).unwrap();
    let mut region =
        groundwork_anvil::RegionFile::open_read_only(dir.join("region").join("r.0.0.mca")).unwrap();
    let (mut ores, mut deep_ores, mut dirt, mut rock) = (0, 0, 0, 0);
    for (cx, cz) in [(1, 1), (4, 2), (6, 6)] {
        let chunk = region.read_chunk(cx, cz).unwrap().unwrap();
        ores += count_blocks(&chunk, |b| b.ends_with("_ore") && !b.contains("deepslate"));
        deep_ores += count_blocks(&chunk, |b| {
            b.starts_with("minecraft:deepslate_") && b.ends_with("_ore")
        });
        dirt += count_blocks(&chunk, |b| b == "minecraft:dirt");
        rock += count_blocks(&chunk, |b| {
            matches!(
                b,
                "minecraft:stone"
                    | "minecraft:deepslate"
                    | "minecraft:granite"
                    | "minecraft:diorite"
                    | "minecraft:andesite"
                    | "minecraft:tuff"
                    | "minecraft:calcite"
            )
        });
    }
    let solid = (ores + deep_ores + dirt + rock) as f32;
    // Built-in ores (~1-6%) plus natural MC 1.21 Overworld dirt pockets (~0.1-3%).
    assert!(
        ores > 0 && deep_ores > 0 && dirt > 0,
        "ores {ores}, deepslate ores {deep_ores}, dirt {dirt}"
    );
    let (ore_share, dirt_share) = ((ores + deep_ores) as f32 / solid, dirt as f32 / solid);
    assert!((0.005..0.06).contains(&ore_share), "ore share {ore_share}");
    assert!(
        (0.001..0.05).contains(&dirt_share),
        "dirt share {dirt_share}"
    );
    std::fs::remove_dir_all(&dir).ok();

    // Caverns at full strength hollow out a good part of the rock, but never
    // break the surface or the bedrock floor.
    let mut dim = generate(&flat).unwrap();
    dim.resources_level = 0;
    dim.caverns_level = 15;
    let world = World::new("Caves", 11, dim);
    let dir = temp_dir("caves");
    export(&world, &dir, &ExportOptions::default()).unwrap();
    let mut region =
        groundwork_anvil::RegionFile::open_read_only(dir.join("region").join("r.0.0.mca")).unwrap();
    let chunk = region.read_chunk(3, 3).unwrap().unwrap();
    let hollow = (-60..90)
        .flat_map(|y| (0..16).map(move |x| (x, y)))
        .filter(|&(x, y)| block_at(&chunk, x, y, 5) == "minecraft:air")
        .count();
    assert!(hollow > 200, "only {hollow} hollow blocks");
    for x in 0..16 {
        for z in 0..16 {
            assert_eq!(block_at(&chunk, x, -64, z), "minecraft:bedrock");
            assert_eq!(block_at(&chunk, x, 100, z), "minecraft:stone");
        }
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn default_export_is_gentle_on_the_cpu() {
    let balanced = balanced_threads();
    assert!((1..=6).contains(&balanced), "{balanced}");
    assert!(balanced <= all_threads());
    // Exports without an explicit thread count use the balanced default.
    assert_eq!(ExportOptions::default().threads, None);
}

#[test]
fn custom_terrain_exports_mixed_material_and_biome() {
    let mut dim = generate(&GenerateOptions {
        width_tiles: 1,
        length_tiles: 1,
        hilliness: 0.0,
        base_height: 70.0,
        water_level: -64,
        terrain: Terrain::Custom1,
        seed: 42,
        ..Default::default()
    })
    .unwrap();
    dim.resources_level = 0;
    dim.top_layer_depth = 4;

    // Leave slot 2 undefined on one column to confirm fallback warning still fires.
    dim.set_terrain_at(20, 0, Terrain::Custom2);

    let material = MixedMaterial {
        mode: MaterialMode::Noise,
        rows: vec![
            MaterialRow {
                block: "minecraft:oak_log[axis=y]".into(),
                occurrence: 500,
                scale: 1.0,
            },
            MaterialRow {
                block: "minecraft:calcite".into(),
                occurrence: 500,
                scale: 1.0,
            },
        ],
        layer_scale: 1.0,
    };
    let mut world = World::new("CustomTerrain", 42, dim);
    world.set_custom_terrain(CustomTerrain {
        slot: 1,
        name: "Marble Log Mix".into(),
        colour: [200, 200, 200],
        material: material.clone(),
        // Desert biome id = 2.
        default_biome: 2,
    });

    let dir = temp_dir("custom-terrain");
    let report = export(&world, &dir, &ExportOptions::default()).unwrap();

    // Slot 1 is configured so it must not warn; undefined slot 2 must warn.
    assert!(
        !report.warnings.iter().any(|w| w.contains("Custom 1")),
        "unexpected warning for defined slot 1: {:?}",
        report.warnings
    );
    assert!(
        report.warnings.iter().any(|w| w.contains("Custom 2")),
        "expected warning for undefined slot 2: {:?}",
        report.warnings
    );

    let mut region =
        groundwork_anvil::RegionFile::open_read_only(dir.join("region").join("r.0.0.mca")).unwrap();
    let chunk = region.read_chunk(0, 0).unwrap().unwrap();

    // Verify sampled blocks and block-state properties match MixedMaterial::sample.
    let mut saw_log = false;
    let mut saw_calcite = false;
    for lz in 0..8 {
        for lx in 0..8 {
            for y in 67..=70 {
                let expected = material.sample(lx, y, lz, 42);
                let (name, props) = block_state_at(&chunk, lx, y, lz);
                if expected.starts_with("minecraft:oak_log") {
                    assert_eq!(name, "minecraft:oak_log");
                    assert_eq!(props.get("axis").map(String::as_str), Some("y"));
                    saw_log = true;
                } else {
                    assert_eq!(name, "minecraft:calcite");
                    assert!(props.is_empty());
                    saw_calcite = true;
                }
            }
            // Well below top_layer_depth remains subsurface stone.
            assert_eq!(block_at(&chunk, lx, 55, lz), "minecraft:stone");
        }
    }
    assert!(saw_log && saw_calcite, "expected both mixed blocks");

    // Verify CustomTerrain::default_biome was used when biome is BIOME_AUTO.
    let biomes_tag = chunk["sections"].as_list().unwrap().items[0]
        .as_compound()
        .unwrap()["biomes"]
        .as_compound()
        .unwrap();
    let biome_names: Vec<_> = biomes_tag["palette"]
        .as_list()
        .unwrap()
        .items
        .iter()
        .map(|t| t.as_str().unwrap())
        .collect();
    assert_eq!(biome_names, vec![biomes::modern_id(2).unwrap()]);

    // Undefined Custom 2 column at (20, 0) falls back to stone.
    let chunk1 = region.read_chunk(1, 0).unwrap().unwrap();
    assert_eq!(block_at(&chunk1, 4, 70, 0), "minecraft:stone");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn custom_ground_cover_positive_negative_and_edge_taper() {
    let mut dim = generate(&GenerateOptions {
        width_tiles: 1,
        length_tiles: 1,
        hilliness: 0.0,
        base_height: 70.0,
        water_level: -64,
        terrain: Terrain::Stone,
        seed: 7,
        ..Default::default()
    })
    .unwrap();
    dim.resources_level = 0;

    // Positive ground cover with linear edge taper over a 10x10 patch in chunk (0, 0).
    let pos_layer = CustomLayer::GroundCover(GroundCoverLayer {
        id: "snow_cap".into(),
        name: "Snow Cap".into(),
        colour: [255, 255, 255],
        pattern: OverlayPattern::SolidTint,
        material: MixedMaterial::simple("minecraft:snow_block"),
        thickness: 4,
        edge_shape: EdgeShape::Linear,
        edge_width: 3,
    });
    let pos_key = pos_layer.layer_key();
    for z in 2..=12 {
        for x in 2..=12 {
            dim.set_custom_layer_value_at(&pos_key, DataSize::Bit, 0, x, z, 1);
        }
    }

    // Negative ground cover digging 3 blocks into terrain in chunk (1, 0), sheer edge.
    let neg_layer = CustomLayer::GroundCover(GroundCoverLayer {
        id: "red_cut".into(),
        name: "Red Cut".into(),
        colour: [180, 40, 40],
        pattern: OverlayPattern::SolidTint,
        material: MixedMaterial::simple("minecraft:red_terracotta"),
        thickness: -3,
        edge_shape: EdgeShape::Sheer,
        edge_width: 0,
    });
    let neg_key = neg_layer.layer_key();
    for z in 2..=6 {
        for x in 18..=22 {
            dim.set_custom_layer_value_at(&neg_key, DataSize::Bit, 0, x, z, 1);
        }
    }

    // Deep negative ground cover near bedrock must never erase y = -64 bedrock.
    dim.set_height_at(35, 3, -62.0);
    let deep_layer = CustomLayer::GroundCover(GroundCoverLayer {
        id: "deep_cut".into(),
        name: "Deep Cut".into(),
        colour: [50, 50, 50],
        pattern: OverlayPattern::SolidTint,
        material: MixedMaterial::simple("minecraft:obsidian"),
        thickness: -10,
        edge_shape: EdgeShape::Sheer,
        edge_width: 0,
    });
    dim.set_custom_layer_value_at(&deep_layer.layer_key(), DataSize::Bit, 0, 35, 3, 1);

    let mut world = World::new("GroundCover", 7, dim);
    world.add_custom_layer(pos_layer);
    world.add_custom_layer(neg_layer);
    world.add_custom_layer(deep_layer);

    let dir = temp_dir("ground-cover");
    export(&world, &dir, &ExportOptions::default()).unwrap();

    let mut region =
        groundwork_anvil::RegionFile::open_read_only(dir.join("region").join("r.0.0.mca")).unwrap();
    let chunk0 = region.read_chunk(0, 0).unwrap().unwrap();

    // Unpainted column outside the patch is untouched.
    assert_eq!(block_at(&chunk0, 0, 70, 0), "minecraft:stone");
    assert_eq!(block_at(&chunk0, 0, 71, 0), "minecraft:air");

    // Interior of positive patch at (7, 7) has full thickness 4 above y=70 (71..=74).
    for y in 71..=74 {
        assert_eq!(block_at(&chunk0, 7, y, 7), "minecraft:snow_block");
    }
    assert_eq!(block_at(&chunk0, 7, 75, 7), "minecraft:air");

    // Edge column at (2, 7) (distance 1 from unpainted (1, 7)) tapers to thickness 1.
    assert_eq!(block_at(&chunk0, 2, 71, 7), "minecraft:snow_block");
    assert_eq!(block_at(&chunk0, 2, 72, 7), "minecraft:air");

    // Negative ground cover replaces y=70, 69, 68 and leaves y=67 stone & y=71 air.
    let chunk1 = region.read_chunk(1, 0).unwrap().unwrap();
    assert_eq!(block_at(&chunk1, 4, 71, 4), "minecraft:air");
    for y in 68..=70 {
        assert_eq!(block_at(&chunk1, 4, y, 4), "minecraft:red_terracotta");
    }
    assert_eq!(block_at(&chunk1, 4, 67, 4), "minecraft:stone");

    // Deep negative ground cover stops above bedrock at y=-64.
    let chunk2 = region.read_chunk(2, 0).unwrap().unwrap();
    assert_eq!(block_at(&chunk2, 3, -62, 3), "minecraft:obsidian");
    assert_eq!(block_at(&chunk2, 3, -63, 3), "minecraft:obsidian");
    assert_eq!(block_at(&chunk2, 3, -64, 3), "minecraft:bedrock");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn custom_plants_all_kinds_and_clear_existing() {
    let mut dim = generate(&GenerateOptions {
        width_tiles: 1,
        length_tiles: 1,
        hilliness: 0.0,
        base_height: 70.0,
        water_level: -64,
        terrain: Terrain::BareGrass,
        seed: 13,
        ..Default::default()
    })
    .unwrap();
    dim.resources_level = 0;

    // Create a pond in chunk (1, 0) with floor at y=60, water surface at y=65.
    for z in 0..16 {
        for x in 16..32 {
            dim.set_height_at(x, z, 60.0);
            dim.set_water_level_at(x, z, 65);
        }
    }

    // 1. Single crop with fixed age=5 at (2, 2).
    let wheat_layer = CustomLayer::Plants(PlantsLayer {
        id: "wheat".into(),
        name: "Wheat".into(),
        colour: [200, 180, 50],
        pattern: OverlayPattern::Stipple,
        plants: vec![PlantEntry {
            species: PlantSpecies::Wheat,
            weight: 10,
            min_growth: 5,
            max_growth: 5,
        }],
        clear_existing: false,
    });
    dim.set_custom_layer_value_at(&wheat_layer.layer_key(), DataSize::Nibble, 0, 2, 2, 15);

    // 2. Double plant (Sunflower) at (4, 2).
    let sunflower_layer = CustomLayer::Plants(PlantsLayer {
        id: "sunflowers".into(),
        name: "Sunflowers".into(),
        colour: [255, 220, 0],
        pattern: OverlayPattern::Stipple,
        plants: vec![PlantEntry {
            species: PlantSpecies::Sunflower,
            weight: 10,
            min_growth: 0,
            max_growth: 0,
        }],
        clear_existing: false,
    });
    dim.set_custom_layer_value_at(&sunflower_layer.layer_key(), DataSize::Nibble, 0, 4, 2, 15);

    // 3. Stack plant (SugarCane) with height 3 at (6, 2).
    let cane_layer = CustomLayer::Plants(PlantsLayer {
        id: "cane".into(),
        name: "Sugar Cane".into(),
        colour: [100, 220, 100],
        pattern: OverlayPattern::Stipple,
        plants: vec![PlantEntry {
            species: PlantSpecies::SugarCane,
            weight: 10,
            min_growth: 3,
            max_growth: 3,
        }],
        clear_existing: false,
    });
    dim.set_custom_layer_value_at(&cane_layer.layer_key(), DataSize::Nibble, 0, 6, 2, 15);

    // 4. Floating plant (LilyPad) on pond at (18, 2).
    let lily_layer = CustomLayer::Plants(PlantsLayer {
        id: "lilies".into(),
        name: "Lilies".into(),
        colour: [30, 140, 30],
        pattern: OverlayPattern::Stipple,
        plants: vec![PlantEntry {
            species: PlantSpecies::LilyPad,
            weight: 10,
            min_growth: 0,
            max_growth: 0,
        }],
        clear_existing: false,
    });
    dim.set_custom_layer_value_at(&lily_layer.layer_key(), DataSize::Nibble, 0, 18, 2, 15);

    // 5. Underwater Kelp stacked to water level (depth 5) at (20, 2) and Seagrass at (22, 2).
    let kelp_layer = CustomLayer::Plants(PlantsLayer {
        id: "kelp".into(),
        name: "Kelp".into(),
        colour: [20, 110, 60],
        pattern: OverlayPattern::Stipple,
        plants: vec![PlantEntry {
            species: PlantSpecies::Kelp,
            weight: 10,
            min_growth: 5,
            max_growth: 8,
        }],
        clear_existing: false,
    });
    dim.set_custom_layer_value_at(&kelp_layer.layer_key(), DataSize::Nibble, 0, 20, 2, 15);

    let seagrass_layer = CustomLayer::Plants(PlantsLayer {
        id: "seagrass".into(),
        name: "Seagrass".into(),
        colour: [40, 160, 80],
        pattern: OverlayPattern::Stipple,
        plants: vec![PlantEntry {
            species: PlantSpecies::Seagrass,
            weight: 10,
            min_growth: 0,
            max_growth: 0,
        }],
        clear_existing: false,
    });
    dim.set_custom_layer_value_at(&seagrass_layer.layer_key(), DataSize::Nibble, 0, 22, 2, 15);

    // 6. clear_existing wipes built-in Grass surface vegetation on painted columns.
    for z in 8..16 {
        for x in 0..16 {
            dim.set_terrain_at(x, z, Terrain::Grass);
        }
    }
    let clear_layer = CustomLayer::Plants(PlantsLayer {
        id: "clear_only".into(),
        name: "Clear Vegetation".into(),
        colour: [255, 0, 0],
        pattern: OverlayPattern::Stipple,
        plants: Vec::new(),
        clear_existing: true,
    });
    for z in 8..16 {
        for x in 0..16 {
            dim.set_custom_layer_value_at(&clear_layer.layer_key(), DataSize::Nibble, 0, x, z, 15);
        }
    }

    let mut world = World::new("Plants", 13, dim);
    for layer in [
        wheat_layer,
        sunflower_layer,
        cane_layer,
        lily_layer,
        kelp_layer,
        seagrass_layer,
        clear_layer,
    ] {
        world.add_custom_layer(layer);
    }

    let dir = temp_dir("custom-plants");
    export(&world, &dir, &ExportOptions::default()).unwrap();

    let mut region =
        groundwork_anvil::RegionFile::open_read_only(dir.join("region").join("r.0.0.mca")).unwrap();
    let chunk0 = region.read_chunk(0, 0).unwrap().unwrap();
    let chunk1 = region.read_chunk(1, 0).unwrap().unwrap();

    // Single crop with age=5.
    let (name, props) = block_state_at(&chunk0, 2, 71, 2);
    assert_eq!(name, "minecraft:wheat");
    assert_eq!(props.get("age").map(String::as_str), Some("5"));

    // Double sunflower with lower/upper halves.
    let (lo_name, lo_props) = block_state_at(&chunk0, 4, 71, 2);
    let (hi_name, hi_props) = block_state_at(&chunk0, 4, 72, 2);
    assert_eq!(lo_name, "minecraft:sunflower");
    assert_eq!(lo_props.get("half").map(String::as_str), Some("lower"));
    assert_eq!(hi_name, "minecraft:sunflower");
    assert_eq!(hi_props.get("half").map(String::as_str), Some("upper"));

    // Stack sugar cane of height 3.
    for y in 71..=73 {
        assert_eq!(block_at(&chunk0, 6, y, 2), "minecraft:sugar_cane");
    }
    assert_eq!(block_at(&chunk0, 6, 74, 2), "minecraft:air");

    // Floating lily pad at water_level + 1 = 66.
    assert_eq!(block_at(&chunk1, 2, 65, 2), "minecraft:water");
    assert_eq!(block_at(&chunk1, 2, 66, 2), "minecraft:lily_pad");

    // Underwater kelp clipped to water_level = 65: stems at 61..=64, tip at 65, air at 66.
    for y in 61..=64 {
        assert_eq!(block_at(&chunk1, 4, y, 2), "minecraft:kelp_plant");
    }
    assert_eq!(block_at(&chunk1, 4, 65, 2), "minecraft:kelp");
    assert_eq!(block_at(&chunk1, 4, 66, 2), "minecraft:air");

    // Underwater seagrass at surface_y + 1 = 61.
    assert_eq!(block_at(&chunk1, 6, 61, 2), "minecraft:seagrass");
    assert_eq!(block_at(&chunk1, 6, 62, 2), "minecraft:water");

    // clear_existing removed all vanilla grass/flowers in z=8..16.
    for z in 8..16 {
        for x in 0..16 {
            assert_eq!(block_at(&chunk0, x, 71, z), "minecraft:air");
            assert_eq!(block_at(&chunk0, x, 72, z), "minecraft:air");
        }
    }

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn custom_objects_cross_chunk_rotation_and_extend_foundation() {
    let mut dim = generate(&GenerateOptions {
        width_tiles: 1,
        length_tiles: 1,
        hilliness: 0.0,
        base_height: 70.0,
        water_level: -64,
        terrain: Terrain::Stone,
        seed: 21,
        ..Default::default()
    })
    .unwrap();
    dim.resources_level = 0;

    // Create a 4-block drop-off across the chunk (0,0) -> (1,0) boundary at x >= 16, z = 4.
    for z in 0..16 {
        for x in 16..24 {
            dim.set_height_at(x, z, 66.0);
        }
    }

    // Object anchored at (15, 4) spanning dx = 0..=2 into chunk (1, 0), with extend_foundation
    // and directional oak_stairs + an overhanging block at dy = 2 that must NOT extend down.
    let bridge = CustomObject {
        name: "Bridge".into(),
        dimensions: [3, 3, 1],
        offset: [0, 0, 0],
        blocks: vec![
            ObjectBlock {
                dx: 0,
                dy: 0,
                dz: 0,
                block: "minecraft:stone_bricks".into(),
            },
            ObjectBlock {
                dx: 1,
                dy: 0,
                dz: 0,
                block: "minecraft:oak_stairs[facing=east,half=bottom]".into(),
            },
            ObjectBlock {
                dx: 2,
                dy: 2,
                dz: 0,
                block: "minecraft:oak_planks".into(),
            },
        ],
        frequency: 100,
        random_rotation: false,
        random_mirror: false,
        place_on_land: true,
        place_on_water: false,
        extend_foundation: true,
        ..CustomObject::default()
    };

    let bridge_layer = CustomLayer::Objects(CustomObjectLayer {
        id: "bridges".into(),
        name: "Bridges".into(),
        colour: [120, 120, 120],
        pattern: OverlayPattern::Stipple,
        objects: vec![bridge],
        sparsity: 1,
    });
    dim.set_custom_layer_value_at(&bridge_layer.layer_key(), DataSize::Nibble, 0, 15, 4, 15);

    // Second layer with random_rotation enabled on a 6x6 patch to confirm rotated stairs
    // produce multiple distinct `facing` block-state properties in the exported chunks.
    let marker = CustomObject {
        name: "RotatedStair".into(),
        dimensions: [1, 1, 1],
        offset: [0, 0, 0],
        blocks: vec![ObjectBlock {
            dx: 0,
            dy: 0,
            dz: 0,
            block: "minecraft:birch_stairs[facing=north,half=bottom]".into(),
        }],
        frequency: 100,
        random_rotation: true,
        random_mirror: false,
        place_on_land: true,
        place_on_water: false,
        extend_foundation: false,
        ..CustomObject::default()
    };
    let rot_layer = CustomLayer::Objects(CustomObjectLayer {
        id: "rotated".into(),
        name: "Rotated".into(),
        colour: [200, 150, 80],
        pattern: OverlayPattern::Stipple,
        objects: vec![marker],
        sparsity: 1,
    });
    for z in 20..26 {
        for x in 2..8 {
            dim.set_custom_layer_value_at(&rot_layer.layer_key(), DataSize::Nibble, 0, x, z, 15);
        }
    }

    let mut world = World::new("CustomObjects", 21, dim);
    world.add_custom_layer(bridge_layer);
    world.add_custom_layer(rot_layer);

    let dir = temp_dir("custom-objects");
    export(&world, &dir, &ExportOptions::default()).unwrap();

    let mut region =
        groundwork_anvil::RegionFile::open_read_only(dir.join("region").join("r.0.0.mca")).unwrap();
    let chunk0 = region.read_chunk(0, 0).unwrap().unwrap();
    let chunk1 = region.read_chunk(1, 0).unwrap().unwrap();

    // Anchor block in chunk (0, 0) at local (15, 71, 4).
    assert_eq!(block_at(&chunk0, 15, 71, 4), "minecraft:stone_bricks");

    // Cross-chunk block in chunk (1, 0) at local (0, 71, 4) preserves stairs properties.
    let (stair_name, stair_props) = block_state_at(&chunk1, 0, 71, 4);
    assert_eq!(stair_name, "minecraft:oak_stairs");
    assert_eq!(stair_props.get("facing").map(String::as_str), Some("east"));
    assert_eq!(stair_props.get("half").map(String::as_str), Some("bottom"));

    // extend_foundation fills air from y=70 down to y=67 with the lowest block and stops at y=66 stone.
    for y in 67..=70 {
        let (name, props) = block_state_at(&chunk1, 0, y, 4);
        assert_eq!(name, "minecraft:oak_stairs", "missing foundation at y={y}");
        assert_eq!(props.get("facing").map(String::as_str), Some("east"));
    }
    assert_eq!(block_at(&chunk1, 0, 66, 4), "minecraft:stone");

    // Overhanging block at dx=2, dy=2 -> local (1, 73, 4) has min_dy > 0 so no foundation below it.
    assert_eq!(block_at(&chunk1, 1, 73, 4), "minecraft:oak_planks");
    assert_eq!(block_at(&chunk1, 1, 72, 4), "minecraft:air");
    assert_eq!(block_at(&chunk1, 1, 70, 4), "minecraft:air");

    // Verify random rotation produced multiple distinct `facing` directions in chunk (0, 1).
    let chunk_rot = region.read_chunk(0, 1).unwrap().unwrap();
    let mut facings = std::collections::BTreeSet::new();
    for lz in 4..10 {
        for lx in 2..8 {
            let (name, props) = block_state_at(&chunk_rot, lx, 71, lz);
            assert_eq!(name, "minecraft:birch_stairs");
            facings.insert(props["facing"].clone());
        }
    }
    assert!(
        facings.len() >= 3,
        "expected rotated stairs to cover multiple directions, got {facings:?}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// Helper that modifies specific blocks and optional block_entities inside an
/// existing exported chunk in `r.0.0.mca`, preserving all other chunk data.
fn patch_chunk(
    save_dir: &Path,
    cx: i32,
    cz: i32,
    edits: &[(i32, i32, i32, &str)],
    block_entities: Option<Vec<groundwork_nbt::Compound>>,
    inhabited_time: Option<i64>,
) {
    let path = save_dir.join("region").join("r.0.0.mca");
    let mut region = groundwork_anvil::RegionFile::open(&path).unwrap();
    let mut nbt = region.read_chunk(cx, cz).unwrap().unwrap();
    let mut decoded = crate::decode::DecodedChunk::decode(&nbt);
    for &(lx, y, lz, spec) in edits {
        let id = decoded.blocks.id(spec);
        decoded.blocks.put(lx, y, lz, id);
    }
    let min_y = decoded.min_y;
    let max_y = decoded.max_y;
    let mut sections = Vec::new();
    for sy in min_y.div_euclid(16)..=(max_y - 1).div_euclid(16) {
        let start = ((sy * 16 - min_y) * 256) as usize;
        let indices = &decoded.blocks.data()[start..start + 4096];
        sections.push(groundwork_nbt::compound! {
            "Y" => sy as i8,
            "block_states" => crate::chunk::block_container(&decoded.blocks, indices),
            "biomes" => decoded.section_biome_container(sy),
        });
    }
    nbt.insert(
        "sections".into(),
        Tag::List(groundwork_nbt::List::compounds(sections)),
    );
    if let Some(bes) = block_entities {
        nbt.insert(
            "block_entities".into(),
            Tag::List(groundwork_nbt::List::compounds(bes)),
        );
    }
    if let Some(t) = inhabited_time {
        nbt.insert("InhabitedTime".into(), Tag::Long(t));
    }
    region.write_chunk(cx, cz, &nbt).unwrap();
    region.flush().unwrap();
}

#[test]
fn export_import_round_trip_preserves_terrain_water_lava_frost_biomes_and_meta() {
    let mut dim = generate(&GenerateOptions {
        width_tiles: 1,
        length_tiles: 1,
        hilliness: 0.0,
        base_height: 70.0,
        water_level: -64,
        terrain: Terrain::BareGrass,
        seed: 12345,
        ..Default::default()
    })
    .unwrap();
    dim.resources_level = 0;

    // Raised grass hill at (2, 2).
    dim.set_height_at(2, 2, 78.0);
    dim.set_layer_value_at(layers::BIOME, 2, 2, biomes::find("plains").unwrap());

    // Desert sand patch covering a 4x4 biome cell (16..20, 0..4).
    let desert = biomes::find("desert").unwrap();
    for z in 0..4 {
        for x in 16..20 {
            dim.set_height_at(x, z, 72.0);
            dim.set_terrain_at(x, z, Terrain::Sand);
            dim.set_layer_value_at(layers::BIOME, x, z, desert);
        }
    }

    // Frozen lake at (32..36, 0..4): floor 55, water 62, FROST = 1 (ice on top of water).
    for z in 0..4 {
        for x in 32..36 {
            dim.set_height_at(x, z, 55.0);
            dim.set_water_level_at(x, z, 62);
            dim.set_layer_value_at(layers::FROST, x, z, 1);
        }
    }
    // Snowy shore at (36, 0): dry land with snow layer.
    dim.set_layer_value_at(layers::FROST, 36, 0, 1);

    // Lava pool at (48..52, 0..4): floor 58, lava 64.
    for z in 0..4 {
        for x in 48..52 {
            dim.set_height_at(x, z, 58.0);
            dim.set_water_level_at(x, z, 64);
            dim.set_layer_value_at(layers::FLOOD_WITH_LAVA, x, z, 1);
        }
    }

    // Diverse surface terrains at (64..73, 0).
    let terrains = [
        Terrain::RedSand,
        Terrain::HardenedClay,
        Terrain::OrangeStainedClay,
        Terrain::Moss,
        Terrain::PaleMoss,
        Terrain::GrassPath,
        Terrain::DeepSnow,
        Terrain::Deepslate,
        Terrain::Permadirt,
    ];
    for (i, &t) in terrains.iter().enumerate() {
        dim.set_terrain_at(64 + i as i32, 0, t);
    }

    // Forest in chunk (0, 2) so trees grow on top of y=70 grass; import must recover y=70.
    for z in 32..48 {
        for x in 0..16 {
            dim.set_layer_value_at(layers::DECIDUOUS, x, z, 15);
        }
    }

    // Void chunk at (7, 7) -> world (112..128, 112..128).
    for z in 112..128 {
        for x in 112..128 {
            dim.set_layer_value_at(layers::VOID, x, z, 1);
        }
    }

    let mut world = World::new("RoundTrip", 12345, dim);
    world.spawn = (40, 24);
    world.game_mode = groundwork_core::GameMode::Creative;
    world.allow_cheats = true;

    let dir = temp_dir("roundtrip");
    export(&world, &dir, &ExportOptions::default()).unwrap();

    let progress_hits = std::sync::atomic::AtomicUsize::new(0);
    let (imported, stats) =
        import_minecraft_with_progress(&dir, &ImportOptions::default(), |done, total| {
            assert_eq!(done, 1);
            assert_eq!(total, 1);
            progress_hits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        })
        .unwrap();

    assert_eq!(progress_hits.load(std::sync::atomic::Ordering::Relaxed), 1);
    assert_eq!(stats.chunks_imported, 64);
    assert_eq!(stats.tiles_created, 1);
    assert_eq!(stats.read_only_chunks, 0);
    assert_eq!(imported.name, "RoundTrip");
    assert_eq!(imported.seed, 12345);
    assert_eq!(imported.spawn, (40, 24));
    assert_eq!(imported.game_mode, groundwork_core::GameMode::Creative);
    assert!(imported.allow_cheats);
    assert_eq!(imported.imported_from.as_deref(), Some(dir.as_path()));

    let idim = imported.dimension(DimensionKind::Overworld).unwrap();
    assert_eq!(idim.resources_level, 0);
    assert_eq!(idim.caverns_level, 0);

    // Grass hill & plains biome.
    assert_eq!(idim.int_height_at(2, 2), Some(78));
    assert_eq!(idim.terrain_at(2, 2), Some(Terrain::Grass));
    assert_eq!(
        idim.layer_value_at(layers::BIOME, 2, 2),
        Some(biomes::find("plains").unwrap())
    );

    // Desert sand & biome.
    assert_eq!(idim.int_height_at(17, 1), Some(72));
    assert_eq!(idim.terrain_at(17, 1), Some(Terrain::Sand));
    assert_eq!(idim.layer_value_at(layers::BIOME, 17, 1), Some(desert));

    // Frozen lake: dirt bottom at 55, water surface at 62, frost enabled.
    assert_eq!(idim.int_height_at(33, 1), Some(55));
    assert_eq!(idim.water_level_at(33, 1), Some(62));
    assert_eq!(idim.layer_value_at(layers::FROST, 33, 1), Some(1));
    assert_eq!(idim.layer_value_at(layers::FLOOD_WITH_LAVA, 33, 1), Some(0));
    // Snowy shore: dry land at 70 with frost enabled.
    assert_eq!(idim.int_height_at(36, 0), Some(70));
    assert_eq!(idim.water_level_at(36, 0), Some(-64));
    assert_eq!(idim.layer_value_at(layers::FROST, 36, 0), Some(1));

    // Lava pool: height 58, lava level 64, FLOOD_WITH_LAVA = 1.
    assert_eq!(idim.int_height_at(49, 1), Some(58));
    assert_eq!(idim.water_level_at(49, 1), Some(64));
    assert_eq!(idim.layer_value_at(layers::FLOOD_WITH_LAVA, 49, 1), Some(1));

    // Diverse surface terrains round-trip accurately.
    for (i, &expected) in terrains.iter().enumerate() {
        assert_eq!(
            idim.terrain_at(64 + i as i32, 0),
            Some(expected),
            "terrain mismatch at index {i}"
        );
    }

    // Forest columns recover the underlying y=70 grass height (trees skipped).
    for z in 32..48 {
        for x in 0..16 {
            assert_eq!(idim.int_height_at(x, z), Some(70));
            assert_eq!(idim.terrain_at(x, z), Some(Terrain::Grass));
        }
    }

    // Void chunk preserved.
    assert_eq!(idim.layer_value_at(layers::VOID, 115, 115), Some(1));
    assert_eq!(idim.layer_value_at(layers::VOID, 2, 2), Some(0));

    // Verify 1.21.9+ `spawn.pos` compound is also parsed when present in level.dat.
    let (root_name, mut level_nbt) = groundwork_nbt::read_file(dir.join("level.dat")).unwrap();
    if let Some(Tag::Compound(data)) = level_nbt.get_mut("Data") {
        data.shift_remove("SpawnX");
        data.shift_remove("SpawnY");
        data.shift_remove("SpawnZ");
        data.insert(
            "spawn".into(),
            Tag::Compound(groundwork_nbt::compound! {
                "pos" => vec![12i32, 75, -8],
            }),
        );
    }
    groundwork_nbt::write_file(
        dir.join("level.dat"),
        &root_name,
        &level_nbt,
        groundwork_nbt::Compression::Gzip,
    )
    .unwrap();
    let (imported2, _) = import_minecraft(&dir, &ImportOptions::default()).unwrap();
    assert_eq!(imported2.spawn, (12, -8));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn import_read_only_modes_detect_man_made_blocks() {
    let mut dim = generate(&GenerateOptions {
        width_tiles: 1,
        length_tiles: 1,
        hilliness: 0.0,
        base_height: 70.0,
        water_level: -64,
        terrain: Terrain::BareGrass,
        seed: 77,
        ..Default::default()
    })
    .unwrap();
    dim.resources_level = 0;

    let world = World::new("ManMadeTest", 77, dim);
    let dir = temp_dir("readonly-modes");
    export(&world, &dir, &ExportOptions::default()).unwrap();

    // Chunk (1, 1): above-ground house with oak_planks + chest.
    patch_chunk(
        &dir,
        1,
        1,
        &[
            (4, 71, 4, "minecraft:oak_planks"),
            (5, 71, 4, "minecraft:chest[facing=north]"),
        ],
        None,
        None,
    );
    // Chunk (2, 2): underground bunker ONLY at y=20 (below y=70 surface).
    patch_chunk(
        &dir,
        2,
        2,
        &[
            (4, 20, 4, "minecraft:oak_planks"),
            (5, 20, 4, "minecraft:chest[facing=east]"),
        ],
        None,
        None,
    );

    // Default ReadOnlyMode::ManMade marks both (1, 1) and (2, 2), leaving natural chunks editable.
    let (w_mm, s_mm) = import_minecraft(&dir, &ImportOptions::default()).unwrap();
    let d_mm = w_mm.dimension(DimensionKind::Overworld).unwrap();
    assert_eq!(s_mm.read_only_chunks, 2);
    assert!(d_mm.is_chunk_read_only(1, 1));
    assert!(d_mm.is_chunk_read_only(2, 2));
    assert!(!d_mm.is_chunk_read_only(0, 0));
    assert!(!d_mm.is_chunk_read_only(3, 3));

    // ReadOnlyMode::ManMadeAboveGround marks ONLY (1, 1), NOT the underground-only bunker in (2, 2).
    let (w_ag, s_ag) = import_minecraft(
        &dir,
        &ImportOptions {
            read_only: ReadOnlyMode::ManMadeAboveGround,
            ..Default::default()
        },
    )
    .unwrap();
    let d_ag = w_ag.dimension(DimensionKind::Overworld).unwrap();
    assert_eq!(s_ag.read_only_chunks, 1);
    assert!(d_ag.is_chunk_read_only(1, 1));
    assert!(!d_ag.is_chunk_read_only(2, 2));
    assert!(!d_ag.is_chunk_read_only(0, 0));

    // ReadOnlyMode::None leaves everything editable.
    let (w_none, s_none) = import_minecraft(
        &dir,
        &ImportOptions {
            read_only: ReadOnlyMode::None,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(s_none.read_only_chunks, 0);
    assert!(!w_none
        .dimension(DimensionKind::Overworld)
        .unwrap()
        .is_chunk_read_only(1, 1));

    // ReadOnlyMode::All marks every chunk.
    let (w_all, s_all) = import_minecraft(
        &dir,
        &ImportOptions {
            read_only: ReadOnlyMode::All,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(s_all.read_only_chunks, 64);
    assert!(w_all
        .dimension(DimensionKind::Overworld)
        .unwrap()
        .is_chunk_read_only(0, 0));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn non_destructive_merge_preserves_readonly_underground_and_shifts_structures() {
    let mut dim = generate(&GenerateOptions {
        width_tiles: 1,
        length_tiles: 1,
        hilliness: 0.0,
        base_height: 70.0,
        water_level: -64,
        terrain: Terrain::BareGrass,
        seed: 55,
        ..Default::default()
    })
    .unwrap();
    dim.resources_level = 0;

    let world = World::new("MergeTest", 55, dim);
    let dir = temp_dir("merge-nondestructive");
    export(&world, &dir, &ExportOptions::default()).unwrap();

    // Add custom Player + GameRules tags to level.dat to verify merge preserves them.
    let (root_name, mut level_nbt) = groundwork_nbt::read_file(dir.join("level.dat")).unwrap();
    if let Some(Tag::Compound(data)) = level_nbt.get_mut("Data") {
        data.insert(
            "Player".into(),
            Tag::Compound(groundwork_nbt::compound! {
                "Health" => 20.0f32,
                "XpLevel" => 42i32,
            }),
        );
        data.insert(
            "GameRules".into(),
            Tag::Compound(groundwork_nbt::compound! {
                "keepInventory" => "true",
            }),
        );
    }
    groundwork_nbt::write_file(
        dir.join("level.dat"),
        &root_name,
        &level_nbt,
        groundwork_nbt::Compression::Gzip,
    )
    .unwrap();

    // Chunk (0, 0): will be marked ReadOnly. Place house blocks + custom InhabitedTime.
    patch_chunk(
        &dir,
        0,
        0,
        &[
            (4, 71, 4, "minecraft:oak_planks"),
            (4, 72, 4, "minecraft:chest[facing=south]"),
        ],
        None,
        Some(9999),
    );

    // Chunk (1, 0) (world x = 16..32, z = 0..16):
    // - Underground basement at y=20 with diamond_block & chest (+ block entity)
    // - Above-ground structure at y=71..72 with stairs (properties) & chest (+ block entity)
    // - Existing tree log at (10, 71, 10)
    patch_chunk(
        &dir,
        1,
        0,
        &[
            (5, 20, 5, "minecraft:diamond_block"),
            (6, 20, 5, "minecraft:chest[facing=west]"),
            (
                5,
                71,
                5,
                "minecraft:oak_stairs[facing=east,half=top,waterlogged=false]",
            ),
            (5, 72, 5, "minecraft:chest[facing=north]"),
            (10, 71, 10, "minecraft:oak_log[axis=y]"),
        ],
        Some(vec![
            groundwork_nbt::compound! {
                "id" => "minecraft:chest",
                "x" => 22i32,
                "y" => 20i32,
                "z" => 5i32,
                "CustomName" => "Basement",
            },
            groundwork_nbt::compound! {
                "id" => "minecraft:chest",
                "x" => 21i32,
                "y" => 72i32,
                "z" => 5i32,
                "CustomName" => "SurfaceLoot",
            },
        ]),
        Some(4242),
    );

    // Import with ReadOnlyMode::None so we control ReadOnly explicitly.
    let (mut imported, _) = import_minecraft(
        &dir,
        &ImportOptions {
            read_only: ReadOnlyMode::None,
            ..Default::default()
        },
    )
    .unwrap();

    let idim = imported.dimension_mut(DimensionKind::Overworld).unwrap();
    // Mark chunk (0, 0) read-only, then paint over BOTH (0, 0) and (1, 0).
    idim.mark_chunk_read_only(0, 0, true);
    for z in 0..16 {
        for x in 0..16 {
            idim.set_height_at(x, z, 95.0);
            idim.set_terrain_at(x, z, Terrain::Sand);
        }
    }
    let desert = biomes::find("desert").unwrap();
    for z in 0..16 {
        for x in 16..32 {
            idim.set_height_at(x, z, 80.0);
            idim.set_terrain_at(x, z, Terrain::RedSand);
            idim.set_layer_value_at(layers::BIOME, x, z, desert);
        }
    }
    // Add a new tile (1, 0) whose 64 chunks do not yet exist in r.0.0.mca.
    let new_tile = idim.ensure_tile(1, 0);
    for ty in 0..TILE_SIZE {
        for tx in 0..TILE_SIZE {
            new_tile.set_height(tx, ty, 66.0);
            new_tile.set_terrain(tx, ty, Terrain::Stone);
        }
    }
    imported.spawn = (21, 5);

    let stats = merge_minecraft(&imported, &dir, &MergeOptions::default()).unwrap();
    assert_eq!(stats.chunks_skipped_readonly, 1);
    assert_eq!(stats.chunks_merged, 63);
    assert_eq!(stats.chunks_added, 64);
    assert_eq!(stats.chunks_replaced, 0);

    // Verify automatic backup was created with level.dat and region file.
    let backup_dir = stats.backup_dir.as_ref().expect("backup_dir must be set");
    assert!(backup_dir.join("level.dat").is_file());
    assert!(backup_dir.join("region").join("r.0.0.mca").is_file());

    let mut region =
        groundwork_anvil::RegionFile::open_read_only(dir.join("region").join("r.0.0.mca")).unwrap();

    // ReadOnly chunk (0, 0) is 100% untouched despite painting height=95/Sand over it.
    let c0 = region.read_chunk(0, 0).unwrap().unwrap();
    assert_eq!(block_at(&c0, 4, 70, 4), "minecraft:grass_block");
    assert_eq!(block_at(&c0, 4, 71, 4), "minecraft:oak_planks");
    assert_eq!(block_at(&c0, 4, 72, 4), "minecraft:chest");
    assert_eq!(block_at(&c0, 4, 95, 4), "minecraft:air");
    assert_eq!(c0["InhabitedTime"], Tag::Long(9999));

    // Merged chunk (1, 0): raised by dy = +10 (70 -> 80) with RedSand & desert biome.
    let c1 = region.read_chunk(1, 0).unwrap().unwrap();
    assert_eq!(c1["isLightOn"], Tag::Byte(0));
    assert_eq!(c1["InhabitedTime"], Tag::Long(4242));
    assert_eq!(block_at(&c1, 5, 80, 5), "minecraft:red_sand");
    // Underground basement preserved untouched at y=20!
    assert_eq!(block_at(&c1, 5, 20, 5), "minecraft:diamond_block");
    let (ug_chest, ug_props) = block_state_at(&c1, 6, 20, 5);
    assert_eq!(ug_chest, "minecraft:chest");
    assert_eq!(ug_props.get("facing").map(String::as_str), Some("west"));

    // Above-ground stairs & chest shifted +10 (71 -> 81, 72 -> 82) with properties intact!
    let (stair_name, stair_props) = block_state_at(&c1, 5, 81, 5);
    assert_eq!(stair_name, "minecraft:oak_stairs");
    assert_eq!(stair_props.get("facing").map(String::as_str), Some("east"));
    assert_eq!(stair_props.get("half").map(String::as_str), Some("top"));
    assert_eq!(
        stair_props.get("waterlogged").map(String::as_str),
        Some("false")
    );
    let (surf_chest, surf_props) = block_state_at(&c1, 5, 82, 5);
    assert_eq!(surf_chest, "minecraft:chest");
    assert_eq!(surf_props.get("facing").map(String::as_str), Some("north"));

    // Natural tree log shifted +10 (71 -> 81).
    let (log_name, log_props) = block_state_at(&c1, 10, 81, 10);
    assert_eq!(log_name, "minecraft:oak_log");
    assert_eq!(log_props.get("axis").map(String::as_str), Some("y"));

    // Block entities: underground stayed at y=20, surface shifted from y=72 to y=82!
    let bes = c1["block_entities"].as_list().unwrap();
    assert_eq!(bes.items.len(), 2);
    let find_be = |name: &str| {
        bes.items
            .iter()
            .map(|t| t.as_compound().unwrap())
            .find(|be| be["CustomName"].as_str() == Some(name))
            .unwrap()
    };
    assert_eq!(find_be("Basement")["y"], Tag::Int(20));
    assert_eq!(find_be("SurfaceLoot")["y"], Tag::Int(82));

    // Newly added chunk (8, 0) from tile (1, 0) exists with stone at y=66.
    let c_new = region.read_chunk(8, 0).unwrap().unwrap();
    assert_eq!(block_at(&c_new, 0, 66, 0), "minecraft:stone");

    // level.dat updated spawn while preserving Player & GameRules.
    let (_, merged_level) = groundwork_nbt::read_file(dir.join("level.dat")).unwrap();
    let data = merged_level["Data"].as_compound().unwrap();
    assert_eq!(data["SpawnX"], Tag::Int(21));
    assert_eq!(data["SpawnY"], Tag::Int(81));
    assert_eq!(data["SpawnZ"], Tag::Int(5));
    assert_eq!(
        data["Player"].as_compound().unwrap()["XpLevel"],
        Tag::Int(42)
    );
    assert_eq!(
        data["GameRules"].as_compound().unwrap()["keepInventory"].as_str(),
        Some("true")
    );

    std::fs::remove_dir_all(backup_dir).ok();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn merge_replace_chunks_and_clear_above_ground_options() {
    let mut dim = generate(&GenerateOptions {
        width_tiles: 1,
        length_tiles: 1,
        hilliness: 0.0,
        base_height: 70.0,
        water_level: -64,
        terrain: Terrain::BareGrass,
        seed: 88,
        ..Default::default()
    })
    .unwrap();
    dim.resources_level = 0;

    let world = World::new("MergeOptionsTest", 88, dim);
    let dir = temp_dir("merge-options");
    export(&world, &dir, &ExportOptions::default()).unwrap();

    // Populate chunk (0, 0) (to be marked read-only) and chunk (1, 0) (to be merged/replaced).
    patch_chunk(
        &dir,
        0,
        0,
        &[(2, 71, 2, "minecraft:oak_planks")],
        None,
        None,
    );
    patch_chunk(
        &dir,
        1,
        0,
        &[
            (3, 20, 3, "minecraft:diamond_block"),
            (3, 71, 3, "minecraft:oak_planks"),
            (3, 72, 3, "minecraft:chest[facing=north]"),
            (8, 71, 8, "minecraft:oak_log[axis=y]"),
        ],
        Some(vec![
            groundwork_nbt::compound! {
                "id" => "minecraft:chest",
                "x" => 19i32,
                "y" => 72i32,
                "z" => 3i32,
            },
            groundwork_nbt::compound! {
                "id" => "minecraft:chest",
                "x" => 19i32,
                "y" => 20i32,
                "z" => 4i32,
            },
        ]),
        None,
    );

    let (mut imported, _) = import_minecraft(
        &dir,
        &ImportOptions {
            read_only: ReadOnlyMode::None,
            ..Default::default()
        },
    )
    .unwrap();
    let idim = imported.dimension_mut(DimensionKind::Overworld).unwrap();
    idim.mark_chunk_read_only(0, 0, true);
    for z in 0..16 {
        for x in 16..32 {
            idim.set_height_at(x, z, 75.0);
            idim.set_terrain_at(x, z, Terrain::Sand);
        }
    }

    // 1. Merge with clear_man_made_above_ground + clear_trees (backup: false).
    let stats1 = merge_minecraft(
        &imported,
        &dir,
        &MergeOptions {
            clear_man_made_above_ground: true,
            clear_trees: true,
            backup: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(stats1.backup_dir.is_none());
    assert_eq!(stats1.chunks_skipped_readonly, 1);
    assert_eq!(stats1.chunks_merged, 63);

    {
        let mut region =
            groundwork_anvil::RegionFile::open_read_only(dir.join("region").join("r.0.0.mca"))
                .unwrap();
        let c1 = region.read_chunk(1, 0).unwrap().unwrap();
        // Surface is Sand at 75; above-ground planks, chest, and log were cleared.
        assert_eq!(block_at(&c1, 3, 75, 3), "minecraft:sand");
        assert_eq!(block_at(&c1, 3, 76, 3), "minecraft:air");
        assert_eq!(block_at(&c1, 3, 77, 3), "minecraft:air");
        assert_eq!(block_at(&c1, 8, 76, 8), "minecraft:air");
        // Underground diamond_block and underground block_entity survived.
        assert_eq!(block_at(&c1, 3, 20, 3), "minecraft:diamond_block");
        let bes = c1["block_entities"].as_list().unwrap();
        assert_eq!(bes.items.len(), 1);
        assert_eq!(bes.items[0].as_compound().unwrap()["y"], Tag::Int(20));
    }

    // 2. Merge with replace_chunks: true completely regenerates non-read-only chunks
    //    (wiping underground diamond_block) while still skipping ReadOnly chunk (0, 0).
    let stats2 = merge_minecraft(
        &imported,
        &dir,
        &MergeOptions {
            replace_chunks: true,
            backup: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(stats2.chunks_skipped_readonly, 1);
    assert_eq!(stats2.chunks_replaced, 63);
    assert_eq!(stats2.chunks_merged, 0);

    {
        let mut region =
            groundwork_anvil::RegionFile::open_read_only(dir.join("region").join("r.0.0.mca"))
                .unwrap();
        // ReadOnly chunk (0, 0) is still untouched.
        let c0 = region.read_chunk(0, 0).unwrap().unwrap();
        assert_eq!(block_at(&c0, 2, 71, 2), "minecraft:oak_planks");
        // Replaced chunk (1, 0) has fresh stone at y=20 and empty block_entities.
        let c1 = region.read_chunk(1, 0).unwrap().unwrap();
        assert_eq!(block_at(&c1, 3, 20, 3), "minecraft:stone");
        assert!(c1["block_entities"].as_list().unwrap().items.is_empty());
    }

    // 3. Error cases: missing level.dat and missing region files.
    let empty_dir = temp_dir("empty-save");
    std::fs::create_dir_all(&empty_dir).unwrap();
    assert!(matches!(
        import_minecraft(&empty_dir, &ImportOptions::default()),
        Err(ImportError::MissingLevelDat(_))
    ));
    assert!(matches!(
        merge_minecraft(&imported, &empty_dir, &MergeOptions::default()),
        Err(MergeError::MissingLevelDat(_))
    ));
    std::fs::copy(dir.join("level.dat"), empty_dir.join("level.dat")).unwrap();
    assert!(matches!(
        import_minecraft(&empty_dir, &ImportOptions::default()),
        Err(ImportError::NoRegionFiles(_))
    ));

    std::fs::remove_dir_all(&empty_dir).ok();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn smooth_snow_emits_graduated_layers_or_flat_snow() {
    let make_dim = || {
        let mut dim = generate(&GenerateOptions {
            width_tiles: 1,
            length_tiles: 1,
            hilliness: 0.0,
            base_height: 70.0,
            water_level: -64,
            terrain: Terrain::BareGrass,
            seed: 31,
            ..Default::default()
        })
        .unwrap();
        dim.resources_level = 0;

        // Dry frosted columns at z = 2 with varying sub-block fractional heights.
        let heights = [70.0_f32, 70.25, 70.5, 70.875];
        for (i, &h) in heights.iter().enumerate() {
            let x = 2 + i as i32;
            dim.set_height_at(x, 2, h);
            dim.set_layer_value_at(layers::FROST, x, 2, 1);
        }
        // Snowy Terrain::Snow columns at z = 4 (without FROST layer) with fractional heights.
        for (i, &h) in heights.iter().enumerate() {
            let x = 2 + i as i32;
            dim.set_height_at(x, 4, h);
            dim.set_terrain_at(x, 4, Terrain::Snow);
        }
        dim
    };

    // 1. smooth_snow = false preserves flat `minecraft:snow` with no `layers` property.
    let mut flat_world = World::new("FlatSnow", 31, make_dim());
    flat_world.smooth_snow = false;
    let flat_dir = temp_dir("smooth-snow-off");
    export(&flat_world, &flat_dir, &ExportOptions::default()).unwrap();
    {
        let mut region =
            groundwork_anvil::RegionFile::open_read_only(flat_dir.join("region").join("r.0.0.mca"))
                .unwrap();
        let chunk = region.read_chunk(0, 0).unwrap().unwrap();
        // 70.0 -> int_height 70, snow at 71; 70.875 -> int_height 71, snow at 72.
        for (x, sy) in [(2, 71), (3, 71), (4, 72), (5, 72)] {
            for z in [2, 4] {
                let (name, props) = block_state_at(&chunk, x, sy, z);
                assert_eq!(name, "minecraft:snow", "at ({x}, {sy}, {z})");
                assert!(props.is_empty(), "expected flat snow, got {props:?}");
            }
        }
    }
    std::fs::remove_dir_all(&flat_dir).ok();

    // 2. smooth_snow = true emits `minecraft:snow[layers=1..=8]` for both FROST and Terrain::Snow.
    let mut smooth_world = World::new("SmoothSnow", 31, make_dim());
    smooth_world.smooth_snow = true;
    let smooth_dir = temp_dir("smooth-snow-on");
    export(&smooth_world, &smooth_dir, &ExportOptions::default()).unwrap();
    {
        let mut region = groundwork_anvil::RegionFile::open_read_only(
            smooth_dir.join("region").join("r.0.0.mca"),
        )
        .unwrap();
        let chunk = region.read_chunk(0, 0).unwrap().unwrap();
        // frac 0.0 -> layers=1, 0.25 -> layers=3, 0.5 -> layers=5, 0.875 -> layers=8.
        let expected = [(2, 71, "1"), (3, 71, "3"), (4, 72, "5"), (5, 72, "8")];
        for (x, sy, layers_str) in expected {
            for z in [2, 4] {
                let (name, props) = block_state_at(&chunk, x, sy, z);
                assert_eq!(name, "minecraft:snow", "at ({x}, {sy}, {z})");
                assert_eq!(
                    props.get("layers").map(String::as_str),
                    Some(layers_str),
                    "smooth snow layers mismatch at ({x}, {sy}, {z})"
                );
            }
        }
    }
    std::fs::remove_dir_all(&smooth_dir).ok();
}

#[test]
fn cave_layer_carving_materials_flooding_and_3d_biome() {
    let mut dim = generate(&GenerateOptions {
        width_tiles: 1,
        length_tiles: 1,
        hilliness: 0.0,
        base_height: 80.0,
        water_level: -64,
        terrain: Terrain::BareGrass,
        seed: 73,
        ..Default::default()
    })
    .unwrap();
    dim.resources_level = 0;

    // Cave 1 in chunk (0, 0) crossing border into (1, 0): sheer walls (width 0),
    // floor=20..ceiling=32, flooded with water up to y=24, floor/ceiling/wall materials,
    // light fill above water, and 3D lush_caves biome!
    let lush_caves = biomes::find("lush_caves").unwrap();
    let mut cave1 = CaveLayer::new("grotto", "Lush Grotto");
    cave1.floor_mode = FloorMode::FixedLevel;
    cave1.floor_level = 20;
    cave1.ceiling_mode = CeilingMode::FixedLevel;
    cave1.ceiling_level = 32;
    cave1.wall_bottom_width = 0;
    cave1.wall_top_width = 0;
    cave1.floor_material = Some(MixedMaterial::simple("minecraft:moss_block"));
    cave1.ceiling_material = Some(MixedMaterial::simple("minecraft:dripstone_block"));
    cave1.wall_material = Some(MixedMaterial::simple("minecraft:amethyst_block"));
    cave1.flood = true;
    cave1.flood_level = 24;
    cave1.flood_with_lava = false;
    cave1.fill = CaveFillMode::Light(12);
    cave1.biome = lush_caves;

    let cave1_layer = CustomLayer::Cave(cave1);
    let cave1_key = cave1_layer.layer_key();
    for z in 4..=11 {
        for x in 8..=15 {
            dim.set_custom_layer_value_at(&cave1_key, DataSize::Bit, 0, x, z, 1);
        }
    }

    // Cave 2 in chunk (2, 0): lava-flooded cavern near bedrock with CaveAir fill.
    let mut cave2 = CaveLayer::new("magma_pit", "Magma Pit");
    cave2.floor_mode = FloorMode::FixedLevel;
    cave2.floor_level = -64; // must clamp to -63 so y=-64 bedrock stays intact
    cave2.ceiling_mode = CeilingMode::FixedLevel;
    cave2.ceiling_level = -56;
    cave2.wall_bottom_width = 0;
    cave2.wall_top_width = 0;
    cave2.flood = true;
    cave2.flood_level = -60;
    cave2.flood_with_lava = true;
    cave2.fill = CaveFillMode::CaveAir;

    let cave2_layer = CustomLayer::Cave(cave2);
    let cave2_key = cave2_layer.layer_key();
    for z in 4..=8 {
        for x in 36..=40 {
            dim.set_custom_layer_value_at(&cave2_key, DataSize::Bit, 0, x, z, 1);
        }
    }

    // Cave 3 in chunk (3, 0): lake on surface (terrain=60, water=68) breached by cave
    // with remove_water_or_lava = true.
    for z in 4..=8 {
        for x in 52..=56 {
            dim.set_height_at(x, z, 60.0);
            dim.set_water_level_at(x, z, 68);
        }
    }
    let mut cave3 = CaveLayer::new("drained", "Drained Breach");
    cave3.floor_mode = FloorMode::FixedLevel;
    cave3.floor_level = 50;
    cave3.ceiling_mode = CeilingMode::FixedLevel;
    cave3.ceiling_level = 64;
    cave3.wall_bottom_width = 0;
    cave3.wall_top_width = 0;
    cave3.remove_water_or_lava = true;
    cave3.fill = CaveFillMode::Air;
    let cave3_layer = CustomLayer::Cave(cave3);
    let cave3_key = cave3_layer.layer_key();
    for z in 5..=7 {
        for x in 53..=55 {
            dim.set_custom_layer_value_at(&cave3_key, DataSize::Bit, 0, x, z, 1);
        }
    }

    let mut world = World::new("CaveTest", 73, dim);
    world.add_custom_layer(cave1_layer);
    world.add_custom_layer(cave2_layer);
    world.add_custom_layer(cave3_layer);

    let dir = temp_dir("cave-layer");
    export(&world, &dir, &ExportOptions::default()).unwrap();

    let mut region =
        groundwork_anvil::RegionFile::open_read_only(dir.join("region").join("r.0.0.mca")).unwrap();

    // Verify Cave 1 in chunk (0, 0).
    let chunk0 = region.read_chunk(0, 0).unwrap().unwrap();
    // Floor coating at y = 19, water flooding 20..=24, light[level=12] 25..=32, ceiling coating 33.
    assert_eq!(block_at(&chunk0, 10, 19, 6), "minecraft:moss_block");
    assert_eq!(block_at(&chunk0, 10, 20, 6), "minecraft:water");
    assert_eq!(block_at(&chunk0, 10, 24, 6), "minecraft:water");
    let (light_name, light_props) = block_state_at(&chunk0, 10, 28, 6);
    assert_eq!(light_name, "minecraft:light");
    assert_eq!(light_props.get("level").map(String::as_str), Some("12"));
    assert_eq!(block_at(&chunk0, 10, 33, 6), "minecraft:dripstone_block");
    // Uncarved wall immediately west of cave at x = 7 is coated with amethyst_block.
    assert_eq!(block_at(&chunk0, 7, 26, 6), "minecraft:amethyst_block");
    // Uncarved wall across the east chunk border in chunk (1, 0) at lx = 0 is ALSO coated!
    let chunk1 = region.read_chunk(1, 0).unwrap().unwrap();
    assert_eq!(block_at(&chunk1, 0, 26, 6), "minecraft:amethyst_block");

    // 3D Cave Biome: inside cave (y = 26) is lush_caves; surface above (y = 80) stays plains!
    let decoded0 = crate::decode::DecodedChunk::decode(&chunk0);
    assert_eq!(decoded0.biome_at(10, 26, 6), "minecraft:lush_caves");
    assert_eq!(decoded0.biome_at(10, 80, 6), "minecraft:plains");
    assert_eq!(decoded0.biome_at(2, 26, 2), "minecraft:plains");

    // Verify Cave 2: bedrock protected, lava at -63..-60, cave_air at -59..-56.
    let chunk2 = region.read_chunk(2, 0).unwrap().unwrap();
    assert_eq!(block_at(&chunk2, 6, -64, 6), "minecraft:bedrock");
    assert_eq!(block_at(&chunk2, 6, -63, 6), "minecraft:lava");
    assert_eq!(block_at(&chunk2, 6, -60, 6), "minecraft:lava");
    assert_eq!(block_at(&chunk2, 6, -58, 6), "minecraft:cave_air");

    // Verify Cave 3: water above the breached cave column is drained to air.
    let chunk3 = region.read_chunk(3, 0).unwrap().unwrap();
    assert_eq!(block_at(&chunk3, 6, 55, 6), "minecraft:air");
    assert_eq!(block_at(&chunk3, 6, 64, 6), "minecraft:air");
    assert_eq!(block_at(&chunk3, 6, 68, 6), "minecraft:air");
    // Unbreached lake column at lx = 4 (world x = 52) still has water.
    assert_eq!(block_at(&chunk3, 4, 68, 6), "minecraft:water");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn ores_layer_vanilla_preset_triangle_distribution_and_deepslate_substitution() {
    let mut dim = generate(&GenerateOptions {
        width_tiles: 1,
        length_tiles: 1,
        hilliness: 0.0,
        base_height: 110.0,
        water_level: -64,
        terrain: Terrain::Stone,
        seed: 404,
        ..Default::default()
    })
    .unwrap();
    // Disable built-in Resources so every ore block comes exclusively from CustomLayer::Ores.
    dim.resources_level = 0;

    // 1. Paint vanilla 1.21 OresLayer over the west half of tile (0, 0) (x = 0..64).
    let vanilla_ores = CustomLayer::Ores(OresLayer::new("vanilla_ores", "Vanilla 1.21 Ores"));
    let vanilla_key = vanilla_ores.layer_key();
    for z in 0..64 {
        for x in 0..64 {
            dim.set_custom_layer_value_at(&vanilla_key, DataSize::Nibble, 0, x, z, 15);
        }
    }

    // 2. Paint a dedicated Triangle-distribution ore layer over the east half (x = 64..128)
    //    spanning y = 0..=100 (midpoint = 50), plus a tuff test band via StoneMix below y = 0.
    let tri_ores = CustomLayer::Ores(OresLayer {
        id: "tri_gold".into(),
        name: "Triangle Gold".into(),
        colour: [255, 220, 40],
        pattern: OverlayPattern::Stipple,
        entries: vec![OreEntry {
            block: "minecraft:gold_ore".into(),
            deepslate_block: Some("minecraft:deepslate_gold_ore".into()),
            colour: [255, 220, 40],
            intensity: 40.0,
            variation: 10.0,
            vein_size: 8,
            min_y: 10,
            max_y: 90,
            distribution: OreDistribution::Triangle,
        }],
    });
    let tri_key = tri_ores.layer_key();
    for z in 0..64 {
        for x in 64..128 {
            dim.set_custom_layer_value_at(&tri_key, DataSize::Nibble, 0, x, z, 15);
        }
    }

    let mut world = World::new("CustomOres", 404, dim);
    world.add_custom_layer(vanilla_ores);
    world.add_custom_layer(tri_ores);

    let dir = temp_dir("custom-ores");
    export(&world, &dir, &ExportOptions::default()).unwrap();

    let mut region =
        groundwork_anvil::RegionFile::open_read_only(dir.join("region").join("r.0.0.mca")).unwrap();

    // Verify vanilla preset produces both normal and deepslate ores and never breaks bedrock.
    let (mut stone_ores, mut deepslate_ores) = (0usize, 0usize);
    for cz in 0..4 {
        for cx in 0..4 {
            let chunk = region.read_chunk(cx, cz).unwrap().unwrap();
            for z in 0..16 {
                for x in 0..16 {
                    assert_eq!(block_at(&chunk, x, -64, z), "minecraft:bedrock");
                }
            }
            stone_ores += count_blocks(&chunk, |b| b.ends_with("_ore") && !b.contains("deepslate"));
            deepslate_ores += count_blocks(&chunk, |b| {
                b.starts_with("minecraft:deepslate_") && b.ends_with("_ore")
            });
        }
    }
    assert!(
        stone_ores > 100 && deepslate_ores > 100,
        "expected abundant vanilla ores: stone={stone_ores}, deepslate={deepslate_ores}"
    );

    // Unpainted far chunk (7, 7) has zero ores.
    let unpainted = region.read_chunk(7, 7).unwrap().unwrap();
    assert_eq!(count_blocks(&unpainted, |b| b.ends_with("_ore")), 0);

    // Verify Triangle distribution (min=10, max=90, midpoint=50) peaks around center vs edges.
    let (mut edge_gold, mut mid_gold) = (0usize, 0usize);
    for cz in 0..4 {
        for cx in 4..8 {
            let chunk = region.read_chunk(cx, cz).unwrap().unwrap();
            for y in 10..=90 {
                for z in 0..16 {
                    for x in 0..16 {
                        if block_at(&chunk, x, y, z) == "minecraft:gold_ore" {
                            if (35..=65).contains(&y) {
                                mid_gold += 1;
                            } else if !(25..=75).contains(&y) {
                                edge_gold += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(
        mid_gold > edge_gold * 2,
        "triangle distribution should concentrate near midpoint: mid={mid_gold}, edge={edge_gold}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// Builds a minimal valid gzipped `.litematic` payload containing a 2×2×1 structure
/// (one oak_log and one stair with facing=east).
fn build_test_litematic_bytes() -> Vec<u8> {
    use groundwork_nbt::{compound, to_bytes, Compression, List};

    // Palette: 0 = air, 1 = oak_log[axis=y], 2 = stone_brick_stairs[facing=east,half=bottom]
    let palette = List::compounds(vec![
        compound! { "Name" => "minecraft:air" },
        compound! {
            "Name" => "minecraft:oak_log",
            "Properties" => compound! { "axis" => "y" },
        },
        compound! {
            "Name" => "minecraft:stone_brick_stairs",
            "Properties" => compound! { "facing" => "east", "half" => "bottom" },
        },
    ]);

    // Size (2, 2, 1) -> 4 blocks in Y->Z->X order:
    // idx 0 (0,0,0) = 1 (oak_log), idx 1 (1,0,0) = 2 (stairs),
    // idx 2 (0,1,0) = 1 (oak_log), idx 3 (1,1,0) = 0 (air).
    // 2 bits per block -> bits [1, 2, 1, 0] = 1 | (2 << 2) | (1 << 4) | (0 << 6) = 0b00_01_10_01 = 25.
    let block_states = Tag::LongArray(vec![25i64]);

    let region = compound! {
        "Position" => compound! { "x" => 0i32, "y" => 0i32, "z" => 0i32 },
        "Size" => compound! { "x" => 2i32, "y" => 2i32, "z" => 1i32 },
        "BlockStatePalette" => palette,
        "BlockStates" => block_states,
    };
    let root = compound! {
        "Version" => 6i32,
        "Regions" => compound! { "Main" => region },
    };
    to_bytes("", &root, Compression::Gzip).unwrap()
}

#[test]
fn custom_objects_expanded_attributes_litematic_and_cross_chunk_leaf_decay_bfs() {
    let mut dim = generate(&GenerateOptions {
        width_tiles: 1,
        length_tiles: 1,
        hilliness: 0.0,
        base_height: 70.0,
        water_level: -64,
        terrain: Terrain::Stone,
        seed: 515,
        ..Default::default()
    })
    .unwrap();
    dim.resources_level = 0;

    // 1. Cross-chunk LeafDecayMode::Decay tree anchored at (15, 6) in chunk (0, 0):
    //    - Trunk at dx=0, dy=0..=2 (oak_log)
    //    - Branching leaves crossing into chunk (1, 0) at dy=2: dx=1 (dist 1), dx=2 (dist 2), dx=3 (dist 3)
    //    - Detached leaf at dx=5, dy=2 (dist 7, separated by air at dx=4)
    let decay_tree = CustomObject {
        name: "DecayTree".into(),
        dimensions: [6, 3, 1],
        offset: [0, 0, 0],
        blocks: vec![
            ObjectBlock {
                dx: 0,
                dy: 0,
                dz: 0,
                block: "minecraft:oak_log[axis=y]".into(),
            },
            ObjectBlock {
                dx: 0,
                dy: 1,
                dz: 0,
                block: "minecraft:oak_log[axis=y]".into(),
            },
            ObjectBlock {
                dx: 0,
                dy: 2,
                dz: 0,
                block: "minecraft:oak_log[axis=y]".into(),
            },
            ObjectBlock {
                dx: 1,
                dy: 2,
                dz: 0,
                block: "minecraft:oak_leaves[persistent=true,distance=7]".into(),
            },
            ObjectBlock {
                dx: 2,
                dy: 2,
                dz: 0,
                block: "minecraft:oak_leaves[persistent=true,distance=7]".into(),
            },
            ObjectBlock {
                dx: 3,
                dy: 2,
                dz: 0,
                block: "minecraft:oak_leaves[persistent=true,distance=7]".into(),
            },
            ObjectBlock {
                dx: 5,
                dy: 2,
                dz: 0,
                block: "minecraft:oak_leaves[persistent=true,distance=1]".into(),
            },
        ],
        random_rotation: false,
        random_mirror: false,
        leaf_decay: LeafDecayMode::Decay,
        ..CustomObject::default()
    };
    let decay_layer = CustomLayer::Objects(CustomObjectLayer {
        id: "decay_trees".into(),
        name: "Decay Trees".into(),
        colour: [40, 180, 40],
        pattern: OverlayPattern::Stipple,
        objects: vec![decay_tree],
        sparsity: 1,
    });
    dim.set_custom_layer_value_at(&decay_layer.layer_key(), DataSize::Nibble, 0, 15, 6, 15);

    // 2. LeafDecayMode::Persist shrub at (4, 6) in chunk (0, 0).
    let persist_shrub = CustomObject {
        name: "PersistShrub".into(),
        dimensions: [1, 1, 1],
        offset: [0, 0, 0],
        blocks: vec![ObjectBlock {
            dx: 0,
            dy: 0,
            dz: 0,
            block: "minecraft:spruce_leaves[persistent=false]".into(),
        }],
        random_rotation: false,
        random_mirror: false,
        leaf_decay: LeafDecayMode::Persist,
        ..CustomObject::default()
    };
    let persist_layer = CustomLayer::Objects(CustomObjectLayer {
        id: "persist_shrubs".into(),
        name: "Persist Shrubs".into(),
        colour: [20, 120, 60],
        pattern: OverlayPattern::Stipple,
        objects: vec![persist_shrub],
        sparsity: 1,
    });
    dim.set_custom_layer_value_at(&persist_layer.layer_key(), DataSize::Nibble, 0, 4, 6, 15);

    // 3. Underwater pond in chunk (2, 0) (x = 32..48, z = 0..16, floor=60, water=66)
    //    testing WaterlogMode::Managed vs WaterlogMode::AsExported with place_under_water.
    for z in 0..16 {
        for x in 32..48 {
            dim.set_height_at(x, z, 60.0);
            dim.set_water_level_at(x, z, 66);
        }
    }
    let managed_wl = CustomObject {
        name: "ManagedWaterlog".into(),
        dimensions: [1, 1, 1],
        offset: [0, 0, 0],
        blocks: vec![ObjectBlock {
            dx: 0,
            dy: 0,
            dz: 0,
            block: "minecraft:oak_stairs[facing=north,half=bottom]".into(),
        }],
        random_rotation: false,
        random_mirror: false,
        place_on_land: false,
        place_under_water: true,
        waterlogging: WaterlogMode::Managed,
        ..CustomObject::default()
    };
    let managed_wl_layer = CustomLayer::Objects(CustomObjectLayer {
        id: "wl_managed".into(),
        name: "WL Managed".into(),
        colour: [40, 100, 220],
        pattern: OverlayPattern::Stipple,
        objects: vec![managed_wl],
        sparsity: 1,
    });
    dim.set_custom_layer_value_at(
        &managed_wl_layer.layer_key(),
        DataSize::Nibble,
        0,
        36,
        6,
        15,
    );

    let verbatim_wl = CustomObject {
        name: "VerbatimWaterlog".into(),
        dimensions: [1, 1, 1],
        offset: [0, 0, 0],
        blocks: vec![ObjectBlock {
            dx: 0,
            dy: 0,
            dz: 0,
            block: "minecraft:oak_stairs[facing=north,half=bottom,waterlogged=false]".into(),
        }],
        random_rotation: false,
        random_mirror: false,
        place_on_land: false,
        place_under_water: true,
        waterlogging: WaterlogMode::AsExported,
        ..CustomObject::default()
    };
    let verbatim_wl_layer = CustomLayer::Objects(CustomObjectLayer {
        id: "wl_verbatim".into(),
        name: "WL Verbatim".into(),
        colour: [40, 150, 220],
        pattern: OverlayPattern::Stipple,
        objects: vec![verbatim_wl],
        sparsity: 1,
    });
    dim.set_custom_layer_value_at(
        &verbatim_wl_layer.layer_key(),
        DataSize::Nibble,
        0,
        40,
        6,
        15,
    );

    // 4. ReplaceUnderground::Never + replace_with_air + FixedHeight in chunk (3, 0).
    //    - ReplaceUnderground::Never at (52, 6): root at dy=-1 must NOT overwrite y=70 stone,
    //      while cap at dy=0 places emerald_block at y=71.
    let no_ug = CustomObject {
        name: "NoUnderground".into(),
        dimensions: [1, 2, 1],
        offset: [0, 0, 0],
        blocks: vec![
            ObjectBlock {
                dx: 0,
                dy: -1,
                dz: 0,
                block: "minecraft:gold_block".into(),
            },
            ObjectBlock {
                dx: 0,
                dy: 0,
                dz: 0,
                block: "minecraft:emerald_block".into(),
            },
        ],
        random_rotation: false,
        random_mirror: false,
        replace_underground: ReplaceUnderground::Never,
        ..CustomObject::default()
    };
    let no_ug_layer = CustomLayer::Objects(CustomObjectLayer {
        id: "no_ug".into(),
        name: "No UG".into(),
        colour: [180, 180, 40],
        pattern: OverlayPattern::Stipple,
        objects: vec![no_ug],
        sparsity: 1,
    });
    dim.set_custom_layer_value_at(&no_ug_layer.layer_key(), DataSize::Nibble, 0, 52, 6, 15);

    //    - replace_with_air: sponge at dy=-1 carves air into y=70 stone (ReplaceUnderground::Always).
    let carver = CustomObject {
        name: "AirCarver".into(),
        dimensions: [1, 2, 1],
        offset: [0, 0, 0],
        blocks: vec![
            ObjectBlock {
                dx: 0,
                dy: -1,
                dz: 0,
                block: "minecraft:sponge".into(),
            },
            ObjectBlock {
                dx: 0,
                dy: 0,
                dz: 0,
                block: "minecraft:diamond_block".into(),
            },
        ],
        random_rotation: false,
        random_mirror: false,
        replace_underground: ReplaceUnderground::Always,
        replace_with_air: Some("minecraft:sponge".into()),
        ..CustomObject::default()
    };
    let carver_layer = CustomLayer::Objects(CustomObjectLayer {
        id: "carver".into(),
        name: "Carver".into(),
        colour: [220, 220, 80],
        pattern: OverlayPattern::Stipple,
        objects: vec![carver],
        sparsity: 1,
    });
    dim.set_custom_layer_value_at(&carver_layer.layer_key(), DataSize::Nibble, 0, 56, 6, 15);

    //    - FixedHeight object at (60, 6) placed at absolute y = 100.
    let floating = CustomObject {
        name: "FloatingBeacon".into(),
        dimensions: [1, 1, 1],
        offset: [0, 0, 0],
        blocks: vec![ObjectBlock {
            dx: 0,
            dy: 0,
            dz: 0,
            block: "minecraft:glowstone".into(),
        }],
        random_rotation: false,
        random_mirror: false,
        placement: ObjectPlacement::FixedHeight,
        height_offset: 100,
        place_on_air: true,
        ..CustomObject::default()
    };
    let floating_layer = CustomLayer::Objects(CustomObjectLayer {
        id: "floating".into(),
        name: "Floating".into(),
        colour: [255, 255, 160],
        pattern: OverlayPattern::Stipple,
        objects: vec![floating],
        sparsity: 1,
    });
    dim.set_custom_layer_value_at(&floating_layer.layer_key(), DataSize::Nibble, 0, 60, 6, 15);

    // 5. Parsed `.litematic` object exported in chunk (4, 0) at (68, 6).
    let mut litematic_obj =
        CustomObject::from_litematic_bytes("TestLitematic", &build_test_litematic_bytes()).unwrap();
    litematic_obj.zero_offset();
    litematic_obj.random_rotation = false;
    litematic_obj.random_mirror = false;
    let litematic_layer = CustomLayer::Objects(CustomObjectLayer {
        id: "litematic".into(),
        name: "Litematic".into(),
        colour: [160, 80, 220],
        pattern: OverlayPattern::Stipple,
        objects: vec![litematic_obj],
        sparsity: 1,
    });
    dim.set_custom_layer_value_at(&litematic_layer.layer_key(), DataSize::Nibble, 0, 68, 6, 15);

    // 6. CollideMode::SolidBlocks prevents overlapping placement when two layers target (74, 6).
    let first_pillar = CustomObject {
        name: "FirstPillar".into(),
        dimensions: [1, 1, 1],
        offset: [0, 0, 0],
        blocks: vec![ObjectBlock {
            dx: 0,
            dy: 0,
            dz: 0,
            block: "minecraft:iron_block".into(),
        }],
        random_rotation: false,
        random_mirror: false,
        collide_mode: CollideMode::None,
        ..CustomObject::default()
    };
    let second_pillar = CustomObject {
        name: "SecondPillar".into(),
        dimensions: [1, 1, 1],
        offset: [0, 0, 0],
        blocks: vec![ObjectBlock {
            dx: 0,
            dy: 0,
            dz: 0,
            block: "minecraft:redstone_block".into(),
        }],
        random_rotation: false,
        random_mirror: false,
        collide_mode: CollideMode::SolidBlocks,
        ..CustomObject::default()
    };
    let first_layer = CustomLayer::Objects(CustomObjectLayer {
        id: "pillar_1".into(),
        name: "Pillar 1".into(),
        colour: [200, 200, 200],
        pattern: OverlayPattern::Stipple,
        objects: vec![first_pillar],
        sparsity: 1,
    });
    let second_layer = CustomLayer::Objects(CustomObjectLayer {
        id: "pillar_2".into(),
        name: "Pillar 2".into(),
        colour: [200, 40, 40],
        pattern: OverlayPattern::Stipple,
        objects: vec![second_pillar],
        sparsity: 1,
    });
    dim.set_custom_layer_value_at(&first_layer.layer_key(), DataSize::Nibble, 0, 74, 6, 15);
    dim.set_custom_layer_value_at(&second_layer.layer_key(), DataSize::Nibble, 0, 74, 6, 15);

    let mut world = World::new("ExpandedObjects", 515, dim);
    for layer in [
        decay_layer,
        persist_layer,
        managed_wl_layer,
        verbatim_wl_layer,
        no_ug_layer,
        carver_layer,
        floating_layer,
        litematic_layer,
        first_layer,
        second_layer,
    ] {
        world.add_custom_layer(layer);
    }

    let dir = temp_dir("expanded-objects");
    export(&world, &dir, &ExportOptions::default()).unwrap();

    let mut region =
        groundwork_anvil::RegionFile::open_read_only(dir.join("region").join("r.0.0.mca")).unwrap();
    let chunk0 = region.read_chunk(0, 0).unwrap().unwrap();
    let chunk1 = region.read_chunk(1, 0).unwrap().unwrap();
    let chunk2 = region.read_chunk(2, 0).unwrap().unwrap();
    let chunk3 = region.read_chunk(3, 0).unwrap().unwrap();
    let chunk4 = region.read_chunk(4, 0).unwrap().unwrap();

    // Verify cross-chunk LeafDecayMode::Decay BFS distances!
    assert_eq!(block_at(&chunk0, 15, 73, 6), "minecraft:oak_log");
    for (lx, expected_dist) in [(0, "1"), (1, "2"), (2, "3"), (4, "7")] {
        let (name, props) = block_state_at(&chunk1, lx, 73, 6);
        assert_eq!(name, "minecraft:oak_leaves", "at chunk1 lx={lx}");
        assert_eq!(
            props.get("persistent").map(String::as_str),
            Some("false"),
            "leaf must have persistent=false at lx={lx}"
        );
        assert_eq!(
            props.get("distance").map(String::as_str),
            Some(expected_dist),
            "unexpected BFS distance at lx={lx}"
        );
    }

    // Verify LeafDecayMode::Persist.
    let (p_name, p_props) = block_state_at(&chunk0, 4, 71, 6);
    assert_eq!(p_name, "minecraft:spruce_leaves");
    assert_eq!(p_props.get("persistent").map(String::as_str), Some("true"));

    // Verify WaterlogMode::Managed vs AsExported underwater (y = 61 inside water 61..=66).
    let (mw_name, mw_props) = block_state_at(&chunk2, 4, 61, 6);
    assert_eq!(mw_name, "minecraft:oak_stairs");
    assert_eq!(
        mw_props.get("waterlogged").map(String::as_str),
        Some("true")
    );
    let (vw_name, vw_props) = block_state_at(&chunk2, 8, 61, 6);
    assert_eq!(vw_name, "minecraft:oak_stairs");
    assert_eq!(
        vw_props.get("waterlogged").map(String::as_str),
        Some("false")
    );

    // Verify ReplaceUnderground::Never, replace_with_air, and FixedHeight in chunk (3, 0).
    assert_eq!(block_at(&chunk3, 4, 70, 6), "minecraft:stone"); // root skipped
    assert_eq!(block_at(&chunk3, 4, 71, 6), "minecraft:emerald_block");
    assert_eq!(block_at(&chunk3, 8, 70, 6), "minecraft:air"); // sponge carved air
    assert_eq!(block_at(&chunk3, 8, 71, 6), "minecraft:diamond_block");
    assert_eq!(block_at(&chunk3, 12, 100, 6), "minecraft:glowstone"); // FixedHeight = 100
    assert_eq!(block_at(&chunk3, 12, 71, 6), "minecraft:air");

    // Verify .litematic export and CollideMode::SolidBlocks in chunk (4, 0).
    assert_eq!(block_at(&chunk4, 4, 71, 6), "minecraft:oak_log");
    assert_eq!(block_at(&chunk4, 4, 72, 6), "minecraft:oak_log");
    let (ls_name, ls_props) = block_state_at(&chunk4, 5, 71, 6);
    assert_eq!(ls_name, "minecraft:stone_brick_stairs");
    assert_eq!(ls_props.get("facing").map(String::as_str), Some("east"));
    // Second pillar collided with iron_block under CollideMode::SolidBlocks and was rejected.
    assert_eq!(block_at(&chunk4, 10, 71, 6), "minecraft:iron_block");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn no_floating_ores_or_springs_in_caves() {
    let make_base = || {
        let mut dim = generate(&GenerateOptions {
            width_tiles: 1,
            length_tiles: 1,
            hilliness: 0.0,
            base_height: 100.0,
            water_level: -64,
            terrain: Terrain::Stone,
            seed: 909,
            ..Default::default()
        })
        .unwrap();
        dim.caverns_level = 15;

        // Large custom cave chamber spanning y = 20..=36 across chunks (0..2, 0..2).
        let mut upper_cave = CaveLayer::new("upper_chamber", "Upper Chamber");
        upper_cave.floor_mode = FloorMode::FixedLevel;
        upper_cave.floor_level = 20;
        upper_cave.ceiling_mode = CeilingMode::FixedLevel;
        upper_cave.ceiling_level = 36;
        upper_cave.wall_bottom_width = 0;
        upper_cave.wall_top_width = 0;
        upper_cave.fill = CaveFillMode::CaveAir;
        let upper_layer = CustomLayer::Cave(upper_cave);
        let upper_key = upper_layer.layer_key();

        // Deep custom cave chamber in deepslate spanning y = -40..=-24.
        let mut deep_cave = CaveLayer::new("deep_chamber", "Deep Chamber");
        deep_cave.floor_mode = FloorMode::FixedLevel;
        deep_cave.floor_level = -40;
        deep_cave.ceiling_mode = CeilingMode::FixedLevel;
        deep_cave.ceiling_level = -24;
        deep_cave.wall_bottom_width = 0;
        deep_cave.wall_top_width = 0;
        deep_cave.fill = CaveFillMode::CaveAir;
        let deep_layer = CustomLayer::Cave(deep_cave);
        let deep_key = deep_layer.layer_key();

        for z in 4..28 {
            for x in 4..28 {
                dim.set_custom_layer_value_at(&upper_key, DataSize::Bit, 0, x, z, 1);
                dim.set_custom_layer_value_at(&deep_key, DataSize::Bit, 0, x, z, 1);
            }
        }
        (dim, upper_layer, deep_layer)
    };

    // Baseline export: caves ONLY (no built-in resources, no custom ores).
    let (mut dim_caves, upper1, deep1) = make_base();
    dim_caves.resources_level = 0;
    let mut world_caves = World::new("CavesOnly", 909, dim_caves);
    world_caves.add_custom_layer(upper1);
    world_caves.add_custom_layer(deep1);
    let dir_caves = temp_dir("floating-ores-caves-only");
    export(&world_caves, &dir_caves, &ExportOptions::default()).unwrap();

    // Full export: SAME caves + max Resources + high-intensity CustomLayer::Ores
    // (including non-"_ore" blocks that previously floated inside caverns).
    let (mut dim_full, upper2, deep2) = make_base();
    dim_full.resources_level = 15;
    let dense_ores = CustomLayer::Ores(OresLayer {
        id: "dense_custom_ores".into(),
        name: "Dense Custom Ores".into(),
        colour: [255, 140, 40],
        pattern: OverlayPattern::Stipple,
        entries: vec![
            OreEntry {
                block: "minecraft:raw_iron_block".into(),
                deepslate_block: Some("minecraft:ancient_debris".into()),
                colour: [200, 140, 100],
                intensity: 80.0,
                variation: 0.0,
                vein_size: 16,
                min_y: -60,
                max_y: 90,
                distribution: OreDistribution::Uniform,
            },
            OreEntry {
                block: "minecraft:diamond_ore".into(),
                deepslate_block: Some("minecraft:deepslate_diamond_ore".into()),
                colour: [80, 230, 230],
                intensity: 80.0,
                variation: 0.0,
                vein_size: 12,
                min_y: -60,
                max_y: 90,
                distribution: OreDistribution::Uniform,
            },
        ],
    });
    let ore_key = dense_ores.layer_key();
    for z in 0..48 {
        for x in 0..48 {
            dim_full.set_custom_layer_value_at(&ore_key, DataSize::Nibble, 0, x, z, 15);
        }
    }
    let mut world_full = World::new("CavesAndOres", 909, dim_full);
    world_full.add_custom_layer(upper2);
    world_full.add_custom_layer(deep2);
    world_full.add_custom_layer(dense_ores);
    let dir_full = temp_dir("floating-ores-full");
    export(&world_full, &dir_full, &ExportOptions::default()).unwrap();

    let mut reg_caves =
        groundwork_anvil::RegionFile::open_read_only(dir_caves.join("region").join("r.0.0.mca"))
            .unwrap();
    let mut reg_full =
        groundwork_anvil::RegionFile::open_read_only(dir_full.join("region").join("r.0.0.mca"))
            .unwrap();

    let is_ore_or_custom = |b: &str| {
        b.ends_with("_ore") || b == "minecraft:raw_iron_block" || b == "minecraft:ancient_debris"
    };

    let (mut carved_air_count, mut custom_ore_count, mut builtin_ore_count) =
        (0usize, 0usize, 0usize);
    for cz in 0..3 {
        for cx in 0..3 {
            let base_chunk = reg_caves.read_chunk(cx, cz).unwrap().unwrap();
            let full_chunk = reg_full.read_chunk(cx, cz).unwrap().unwrap();
            let base_dec = crate::decode::DecodedChunk::decode(&base_chunk);
            let full_dec = crate::decode::DecodedChunk::decode(&full_chunk);

            for y in -63..95 {
                for lz in 0..16 {
                    for lx in 0..16 {
                        let base_b = base_dec
                            .blocks
                            .get(lx, y, lz)
                            .map(|id| base_dec.blocks.name(id))
                            .unwrap_or("minecraft:air");
                        let full_b = full_dec
                            .blocks
                            .get(lx, y, lz)
                            .map(|id| full_dec.blocks.name(id))
                            .unwrap_or("minecraft:air");

                        // Any voxel carved to air/cave_air by caves MUST stay air/cave_air
                        // (zero ores, zero water/lava springs floating in carved caves).
                        if matches!(base_b, "minecraft:air" | "minecraft:cave_air") {
                            carved_air_count += 1;
                            assert!(
                                !is_ore_or_custom(full_b)
                                    && !matches!(full_b, "minecraft:water" | "minecraft:lava"),
                                "floating block {full_b} found in carved cave air at chunk ({cx},{cz}) local ({lx},{y},{lz})"
                            );
                        }

                        if matches!(
                            full_b,
                            "minecraft:raw_iron_block" | "minecraft:ancient_debris"
                        ) {
                            custom_ore_count += 1;
                        } else if full_b.ends_with("_ore") {
                            builtin_ore_count += 1;
                        }

                        // Every underground water/lava spring must be enclosed (no adjacent cave air).
                        if matches!(full_b, "minecraft:water" | "minecraft:lava") {
                            for (dx, dy, dz) in [
                                (1, 0, 0),
                                (-1, 0, 0),
                                (0, 1, 0),
                                (0, -1, 0),
                                (0, 0, 1),
                                (0, 0, -1),
                            ] {
                                if let Some(nb_id) = full_dec.blocks.get(lx + dx, y + dy, lz + dz) {
                                    let nb = full_dec.blocks.name(nb_id);
                                    assert!(
                                        !matches!(nb, "minecraft:air" | "minecraft:cave_air"),
                                        "unsupported fluid {full_b} adjacent to {nb} at ({lx},{y},{lz})"
                                    );
                                }
                            }
                        }

                        // Custom cave interior chambers must remain 100% clean cave_air.
                        let (wx, wz) = (cx * 16 + lx, cz * 16 + lz);
                        if (4..28).contains(&wx)
                            && (4..28).contains(&wz)
                            && ((20..=36).contains(&y) || (-40..=-24).contains(&y))
                        {
                            assert_eq!(
                                full_b, "minecraft:cave_air",
                                "custom cave chamber contaminated at ({wx},{y},{wz})"
                            );
                        }
                    }
                }
            }
        }
    }

    assert!(
        carved_air_count > 5_000,
        "expected large carved caves, got {carved_air_count}"
    );
    assert!(
        custom_ore_count > 500,
        "expected abundant custom ores, got {custom_ore_count}"
    );
    assert!(
        builtin_ore_count > 500,
        "expected abundant built-in ores, got {builtin_ore_count}"
    );

    std::fs::remove_dir_all(&dir_caves).ok();
    std::fs::remove_dir_all(&dir_full).ok();
}

#[test]
fn natural_overworld_underground_geology_and_amethyst_geodes() {
    // 2×1 tiles = 128 chunks so ~1-in-24 amethyst geodes appear reliably (~5 expected).
    let mut dim = generate(&GenerateOptions {
        width_tiles: 2,
        length_tiles: 1,
        hilliness: 0.0,
        base_height: 110.0,
        water_level: -64,
        terrain: Terrain::Stone,
        seed: 2026,
        ..Default::default()
    })
    .unwrap();
    // Disable Resources so every underground rock/soil/geode block comes purely from natural geology.
    dim.resources_level = 0;

    let world = World::new("NaturalGeology", 2026, dim);
    let dir = temp_dir("natural-geology");
    export(&world, &dir, &ExportOptions::default()).unwrap();

    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut deepslate_by_y = [0usize; 10]; // y = 0..=9
    let mut stone_by_y = [0usize; 10];
    let mut granite_upper = 0usize;
    let mut granite_lower = 0usize;
    let mut tuff_above_deepslate = 0usize;
    let mut underground_grass_block = 0usize;
    let mut crystal_with_valid_facing = 0usize;

    for rx in [-1, 0] {
        let mut region = groundwork_anvil::RegionFile::open_read_only(
            dir.join("region")
                .join(groundwork_anvil::region_file_name(rx, 0)),
        )
        .unwrap();
        let cx_range = if rx == -1 { 24..32 } else { 0..8 };
        for cz in 0..8 {
            for cx in cx_range.clone() {
                let chunk = region.read_chunk(cx, cz).unwrap().unwrap();
                let dec = crate::decode::DecodedChunk::decode(&chunk);
                for y in -64..=105 {
                    for lz in 0..16 {
                        for lx in 0..16 {
                            let id = dec.blocks.get(lx, y, lz).unwrap();
                            let spec = dec.blocks.spec(id);
                            let name = spec.name.as_str();
                            *counts.entry(name.to_owned()).or_insert(0) += 1;

                            if (0..=9).contains(&y) {
                                if name == "minecraft:deepslate" {
                                    deepslate_by_y[y as usize] += 1;
                                } else if name == "minecraft:stone" {
                                    stone_by_y[y as usize] += 1;
                                }
                            }
                            if y == -64 {
                                assert_eq!(name, "minecraft:bedrock", "bedrock must remain intact");
                            }
                            if name == "minecraft:granite" {
                                if y >= 64 {
                                    granite_upper += 1;
                                } else if y <= 60 {
                                    granite_lower += 1;
                                }
                            }
                            if name == "minecraft:tuff" && y > 7 {
                                tuff_above_deepslate += 1;
                            }
                            if name == "minecraft:grass_block" {
                                underground_grass_block += 1;
                            }
                            if matches!(
                                name,
                                "minecraft:amethyst_cluster"
                                    | "minecraft:large_amethyst_bud"
                                    | "minecraft:medium_amethyst_bud"
                                    | "minecraft:small_amethyst_bud"
                            ) {
                                let facing = spec
                                    .prop("facing")
                                    .expect("amethyst crystal must specify facing property");
                                let (ox, oy, oz) = match facing {
                                    "up" => (0, -1, 0),
                                    "down" => (0, 1, 0),
                                    "north" => (0, 0, 1),
                                    "south" => (0, 0, -1),
                                    "east" => (-1, 0, 0),
                                    "west" => (1, 0, 0),
                                    other => panic!("invalid crystal facing {other}"),
                                };
                                // When parent is inside the same chunk, confirm it is budding_amethyst.
                                if let Some(parent_id) = dec.blocks.get(lx + ox, y + oy, lz + oz) {
                                    assert_eq!(
                                        dec.blocks.name(parent_id),
                                        "minecraft:budding_amethyst",
                                        "crystal with facing={facing} must attach to budding_amethyst"
                                    );
                                }
                                crystal_with_valid_facing += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    // 1. Vanilla MC 1.18–1.21 deepslate gradient: y=0 is 100% deepslate (0 stone),
    //    y=1..=7 blends probabilistically, y>=8 is 0 deepslate.
    assert_eq!(stone_by_y[0], 0, "y=0 must have zero stone");
    assert!(deepslate_by_y[0] > 10_000, "y=0 must be deepslate");
    for y in 1..=7 {
        assert!(
            deepslate_by_y[y] > 0 && stone_by_y[y] > 0,
            "y={y} must blend deepslate ({}) and stone ({})",
            deepslate_by_y[y],
            stone_by_y[y]
        );
    }
    assert!(
        deepslate_by_y[1] > deepslate_by_y[7],
        "deepslate share must decrease from y=1 ({}) to y=7 ({})",
        deepslate_by_y[1],
        deepslate_by_y[7]
    );
    assert_eq!(deepslate_by_y[8], 0, "y=8 must have zero deepslate");
    assert_eq!(deepslate_by_y[9], 0, "y=9 must have zero deepslate");

    // 2. All natural Overworld rock & soil pockets exist; tuff stays in deepslate layer; zero grass_block.
    for required in [
        "minecraft:granite",
        "minecraft:diorite",
        "minecraft:andesite",
        "minecraft:tuff",
        "minecraft:calcite",
        "minecraft:dirt",
        "minecraft:gravel",
    ] {
        assert!(
            counts.get(required).copied().unwrap_or(0) > 500,
            "expected abundant {required}, got {:?}",
            counts.get(required)
        );
    }
    assert!(
        granite_upper > 0 && granite_lower > granite_upper,
        "granite should be sparse upper ({granite_upper}) and common lower ({granite_lower})"
    );
    assert_eq!(
        tuff_above_deepslate, 0,
        "tuff pockets should stay strictly within deepslate/transition y <= 7"
    );
    assert_eq!(
        underground_grass_block, 0,
        "underground dirt pockets must never use grass_block"
    );

    // 3. Amethyst geodes: all shell layers + budding amethyst + inward-facing crystals.
    for geode_block in [
        "minecraft:smooth_basalt",
        "minecraft:calcite",
        "minecraft:amethyst_block",
        "minecraft:budding_amethyst",
        "minecraft:cave_air",
        "minecraft:amethyst_cluster",
    ] {
        assert!(
            counts.get(geode_block).copied().unwrap_or(0) > 0,
            "expected amethyst geode block {geode_block}, counts={counts:?}"
        );
    }
    assert!(
        crystal_with_valid_facing > 0,
        "expected amethyst crystals with valid facing attached to budding_amethyst"
    );

    std::fs::remove_dir_all(&dir).ok();

    // 4. Custom subsurface block (non-stone) is unaffected by Overworld stone geology.
    let mut custom_dim = generate(&GenerateOptions {
        width_tiles: 1,
        length_tiles: 1,
        hilliness: 0.0,
        base_height: 80.0,
        water_level: -64,
        terrain: Terrain::Sandstone,
        seed: 2026,
        ..Default::default()
    })
    .unwrap();
    custom_dim.subsurface_block = "minecraft:sandstone".into();
    custom_dim.resources_level = 0;
    let custom_world = World::new("CustomSubsurface", 2026, custom_dim);
    let custom_dir = temp_dir("custom-subsurface-geology");
    export(&custom_world, &custom_dir, &ExportOptions::default()).unwrap();
    let mut creg =
        groundwork_anvil::RegionFile::open_read_only(custom_dir.join("region").join("r.0.0.mca"))
            .unwrap();
    let cchunk = creg.read_chunk(0, 0).unwrap().unwrap();
    assert_eq!(count_blocks(&cchunk, |b| b == "minecraft:deepslate"), 0);
    assert_eq!(count_blocks(&cchunk, |b| b == "minecraft:granite"), 0);
    assert_eq!(count_blocks(&cchunk, |b| b == "minecraft:tuff"), 0);
    assert_eq!(count_blocks(&cchunk, |b| b == "minecraft:smooth_basalt"), 0);
    assert_eq!(block_at(&cchunk, 4, -10, 4), "minecraft:sandstone");
    std::fs::remove_dir_all(&custom_dir).ok();
}

#[test]
fn no_stacked_or_buried_grass_block_layers() {
    let mut dim = generate(&GenerateOptions {
        width_tiles: 1,
        length_tiles: 1,
        hilliness: 0.0,
        base_height: 70.0,
        water_level: -64,
        terrain: Terrain::Grass,
        seed: 314,
        ..Default::default()
    })
    .unwrap();
    dim.resources_level = 0;
    dim.top_layer_depth = 5;

    // Assign distinct strips inside chunk (0, 0) and (1, 0):
    // x = 0..2: Terrain::Grass
    // x = 2..4: Terrain::BareGrass
    // x = 4..6: Terrain::Podzol
    // x = 6..8: Terrain::Mycelium
    // x = 8..10: Terrain::GrassPath
    // x = 10..12: Terrain::Custom1 (MixedMaterial::simple("minecraft:grass_block"))
    // x = 12..14: Terrain::Grass + GroundCover(grass_block, thickness = +3)
    // x = 14..16: Terrain::Grass + GroundCover(stone, thickness = +2)
    // x = 16..24: Terrain::Beaches & x = 24..30: Terrain::BareBeaches
    // x = 30..32: Terrain::Stone + GroundCover(grass_block, thickness = -3)
    for z in 0..16 {
        for x in 2..4 {
            dim.set_terrain_at(x, z, Terrain::BareGrass);
        }
        for x in 4..6 {
            dim.set_terrain_at(x, z, Terrain::Podzol);
        }
        for x in 6..8 {
            dim.set_terrain_at(x, z, Terrain::Mycelium);
        }
        for x in 8..10 {
            dim.set_terrain_at(x, z, Terrain::GrassPath);
        }
        for x in 10..12 {
            dim.set_terrain_at(x, z, Terrain::Custom1);
        }
        for x in 16..24 {
            dim.set_terrain_at(x, z, Terrain::Beaches);
        }
        for x in 24..30 {
            dim.set_terrain_at(x, z, Terrain::BareBeaches);
        }
        for x in 30..32 {
            dim.set_terrain_at(x, z, Terrain::Stone);
        }
    }

    let grass_cover = CustomLayer::GroundCover(GroundCoverLayer {
        id: "grass_stack".into(),
        name: "Grass Stack".into(),
        colour: [80, 180, 60],
        pattern: OverlayPattern::SolidTint,
        material: MixedMaterial::simple("minecraft:grass_block"),
        thickness: 3,
        edge_shape: EdgeShape::Sheer,
        edge_width: 0,
    });
    let stone_cover = CustomLayer::GroundCover(GroundCoverLayer {
        id: "stone_cap".into(),
        name: "Stone Cap".into(),
        colour: [130, 130, 130],
        pattern: OverlayPattern::SolidTint,
        material: MixedMaterial::simple("minecraft:stone"),
        thickness: 2,
        edge_shape: EdgeShape::Sheer,
        edge_width: 0,
    });
    let neg_grass_cover = CustomLayer::GroundCover(GroundCoverLayer {
        id: "neg_grass".into(),
        name: "Negative Grass".into(),
        colour: [60, 160, 60],
        pattern: OverlayPattern::SolidTint,
        material: MixedMaterial::simple("minecraft:grass_block"),
        thickness: -3,
        edge_shape: EdgeShape::Sheer,
        edge_width: 0,
    });

    for z in 0..16 {
        for x in 12..14 {
            dim.set_custom_layer_value_at(&grass_cover.layer_key(), DataSize::Bit, 0, x, z, 1);
        }
        for x in 14..16 {
            dim.set_custom_layer_value_at(&stone_cover.layer_key(), DataSize::Bit, 0, x, z, 1);
        }
        for x in 30..32 {
            dim.set_custom_layer_value_at(&neg_grass_cover.layer_key(), DataSize::Bit, 0, x, z, 1);
        }
    }

    let mut world = World::new("NoStackedGrass", 314, dim);
    world.set_custom_terrain(CustomTerrain {
        slot: 1,
        name: "Custom Grass".into(),
        colour: [90, 170, 50],
        material: MixedMaterial::simple("minecraft:grass_block"),
        default_biome: 1,
    });
    world.add_custom_layer(grass_cover);
    world.add_custom_layer(stone_cover);
    world.add_custom_layer(neg_grass_cover);

    let dir = temp_dir("no-stacked-grass");
    export(&world, &dir, &ExportOptions::default()).unwrap();

    let mut region =
        groundwork_anvil::RegionFile::open_read_only(dir.join("region").join("r.0.0.mca")).unwrap();
    let chunk0 = region.read_chunk(0, 0).unwrap().unwrap();
    let chunk1 = region.read_chunk(1, 0).unwrap().unwrap();

    // Built-in surface terrains + CustomTerrain: turf ONLY at y=70, dirt at y=66..=69.
    let expected_top = [
        (0, "minecraft:grass_block"),  // Terrain::Grass
        (2, "minecraft:grass_block"),  // Terrain::BareGrass
        (4, "minecraft:podzol"),       // Terrain::Podzol
        (6, "minecraft:mycelium"),     // Terrain::Mycelium
        (8, "minecraft:dirt_path"),    // Terrain::GrassPath
        (10, "minecraft:grass_block"), // CustomTerrain(grass_block)
    ];
    for (lx, top_block) in expected_top {
        assert_eq!(block_at(&chunk0, lx, 70, 4), top_block, "lx={lx} top");
        for y in 66..=69 {
            assert_eq!(
                block_at(&chunk0, lx, y, 4),
                "minecraft:dirt",
                "lx={lx} y={y} must be dirt, not stacked turf"
            );
        }
    }

    // GroundCover(grass_block, thickness = +3) over Terrain::Grass:
    // y=73 is grass_block; y=72, 71, AND buried original surface y=70 (+ 66..=69) are all dirt!
    assert_eq!(block_at(&chunk0, 12, 73, 4), "minecraft:grass_block");
    for y in 66..=72 {
        assert_eq!(
            block_at(&chunk0, 12, y, 4),
            "minecraft:dirt",
            "stacked grass GroundCover y={y} must be dirt"
        );
    }

    // GroundCover(stone, thickness = +2) over Terrain::Grass:
    // y=71..=72 are stone, and the buried original grass_block at y=70 becomes dirt!
    assert_eq!(block_at(&chunk0, 14, 72, 4), "minecraft:stone");
    assert_eq!(block_at(&chunk0, 14, 71, 4), "minecraft:stone");
    for y in 66..=70 {
        assert_eq!(
            block_at(&chunk0, 14, y, 4),
            "minecraft:dirt",
            "buried grass under solid GroundCover y={y} must be dirt"
        );
    }

    // Beaches & BareBeaches in chunk (1, 0) lx=0..14: never place grass_block below y=70.
    for lz in 0..16 {
        for lx in 0..14 {
            for y in 65..70 {
                assert_ne!(
                    block_at(&chunk1, lx, y, lz),
                    "minecraft:grass_block",
                    "beach column ({lx},{y},{lz}) must never have buried grass_block"
                );
            }
        }
    }

    // Negative GroundCover(grass_block, thickness = -3) over Stone at lx=14..16 in chunk (1, 0):
    assert_eq!(block_at(&chunk1, 14, 70, 4), "minecraft:grass_block");
    assert_eq!(block_at(&chunk1, 14, 69, 4), "minecraft:dirt");
    assert_eq!(block_at(&chunk1, 14, 68, 4), "minecraft:dirt");
    assert_eq!(block_at(&chunk1, 14, 67, 4), "minecraft:stone");

    std::fs::remove_dir_all(&dir).ok();
}
