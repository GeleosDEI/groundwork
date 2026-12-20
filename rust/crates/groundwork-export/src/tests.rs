use super::*;
use groundwork_core::generate::{generate, GenerateOptions};
use groundwork_core::layers::{DataSize, OverlayPattern};
use groundwork_core::{
    biomes, layers, ops, CustomLayer, CustomObject, CustomObjectLayer, CustomTerrain, EdgeShape,
    GroundCoverLayer, MaterialMode, MaterialRow, MixedMaterial, ObjectBlock, PlantEntry,
    PlantSpecies, PlantsLayer, Terrain,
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
    // Like Java, Bare Grass uses grass for its whole top layer.
    assert_eq!(block_at(&chunk, 0, 69, 0), "minecraft:grass_block");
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
            b == "minecraft:stone" || b == "minecraft:deepslate"
        });
    }
    let solid = (ores + deep_ores + dirt + rock) as f32;
    // WorldPainter's table gives ~3% ores and ~5.7% dirt in the rock.
    assert!(
        ores > 0 && deep_ores > 0,
        "ores {ores}, deepslate ores {deep_ores}"
    );
    let (ore_share, dirt_share) = ((ores + deep_ores) as f32 / solid, dirt as f32 / solid);
    assert!((0.005..0.06).contains(&ore_share), "ore share {ore_share}");
    assert!((0.02..0.1).contains(&dirt_share), "dirt share {dirt_share}");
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
