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
