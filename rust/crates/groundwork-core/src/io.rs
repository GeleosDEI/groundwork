//! Saving and loading worlds.
//!
//! WorldPainter stores `.world` files as gzipped Java object serialization,
//! which cannot reasonably be read outside the JVM. Groundwork uses its own
//! format: a magic header, a format version, then a gzipped bincode encoding
//! of [`World`]. The conventional extension is `.gwork`. Importing
//! WorldPainter `.world` files is a separate, planned piece of work.

use crate::world::World;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;

const MAGIC: &[u8; 4] = b"GWRK";
/// 1: initial format. 2: dimensions gained resources and caverns levels, and
/// tiles store uniform data and heights compactly. 3: worlds gained
/// `custom_terrains` and `custom_layers`. 4: worlds gained `imported_from`.
/// 5: worlds gained `smooth_snow`, `CustomObject` gained extended placement/collision
/// attributes, and `CustomLayer` gained `Cave` and `Ores`.
const FORMAT_VERSION: u32 = 5;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Encoding(bincode::Error),
    NotAWorld,
    UnsupportedVersion(u32),
    JavaWorld,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "I/O error: {e}"),
            Error::Encoding(e) => write!(f, "corrupt world file: {e}"),
            Error::NotAWorld => write!(f, "not a Groundwork world file"),
            Error::UnsupportedVersion(v) => write!(
                f,
                "world file format version {v} is newer than this build supports"
            ),
            Error::JavaWorld => write!(
                f,
                "this is a WorldPainter .world file; importing those is not supported yet"
            ),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<bincode::Error> for Error {
    fn from(e: bincode::Error) -> Self {
        Error::Encoding(e)
    }
}

/// Saves atomically: writes a temporary file next to `path`, then renames it.
pub fn save(world: &World, path: impl AsRef<Path>) -> Result<(), Error> {
    let path = path.as_ref();
    let tmp = path.with_extension("gwork.tmp");
    {
        let mut out = BufWriter::new(File::create(&tmp)?);
        out.write_all(MAGIC)?;
        out.write_all(&FORMAT_VERSION.to_be_bytes())?;
        // bincode writes value by value; buffer in front of the compressor so
        // it gets large blocks instead of millions of tiny writes.
        let mut gz = BufWriter::with_capacity(1 << 20, GzEncoder::new(out, Compression::fast()));
        bincode::serialize_into(&mut gz, world)?;
        gz.into_inner()
            .map_err(|e| e.into_error())?
            .finish()?
            .flush()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn load(path: impl AsRef<Path>) -> Result<World, Error> {
    let mut input = BufReader::new(File::open(path)?);
    let mut header = [0u8; 8];
    input
        .read_exact(&mut header)
        .map_err(|_| Error::NotAWorld)?;
    if &header[..4] != MAGIC {
        // Java .world files are gzip streams.
        return Err(if header[..2] == [0x1f, 0x8b] {
            Error::JavaWorld
        } else {
            Error::NotAWorld
        });
    }
    let version = u32::from_be_bytes(header[4..].try_into().unwrap());
    if version == 0 || version > FORMAT_VERSION {
        return Err(Error::UnsupportedVersion(version));
    }
    let data = BufReader::with_capacity(1 << 20, GzDecoder::new(input));
    Ok(match version {
        1 => bincode::deserialize_from::<_, v1::World>(data)?.into(),
        2 => bincode::deserialize_from::<_, v2::World>(data)?.into(),
        3 => bincode::deserialize_from::<_, v3::World>(data)?.into(),
        4 => bincode::deserialize_from::<_, v4::World>(data)?.into(),
        _ => bincode::deserialize_from(data)?,
    })
}

/// The version 1 layout, kept so older files still open.
mod v1 {
    use crate::dimension::DimensionKind;
    use crate::tile::{LegacyLayer, Tile as CurrentTile};
    use crate::world::GameMode;
    use serde::Deserialize;
    use std::collections::{BTreeMap, HashMap};

    #[derive(Deserialize)]
    struct Tile {
        x: i32,
        y: i32,
        min_height: i32,
        max_height: i32,
        terrain: Vec<u8>,
        height: Vec<i32>,
        water: Vec<i32>,
        layers: BTreeMap<String, LayerBuffer>,
    }

    #[derive(Deserialize)]
    enum LayerBuffer {
        Bit(Vec<u64>),
        Nibble(Vec<u8>),
        Byte(Vec<u8>),
    }

    impl From<Tile> for CurrentTile {
        fn from(t: Tile) -> Self {
            let layers = t
                .layers
                .into_iter()
                .map(|(id, b)| {
                    let layer = match b {
                        LayerBuffer::Bit(bits) => LegacyLayer::Bit(bits),
                        LayerBuffer::Nibble(values) => LegacyLayer::Values {
                            nibble: true,
                            values,
                        },
                        LayerBuffer::Byte(values) => LegacyLayer::Values {
                            nibble: false,
                            values,
                        },
                    };
                    (id, layer)
                })
                .collect();
            CurrentTile::from_v1(
                (t.x, t.y, t.min_height, t.max_height),
                t.terrain,
                t.height,
                t.water,
                layers,
            )
        }
    }

    #[derive(Deserialize)]
    pub struct World {
        name: String,
        seed: u64,
        spawn: (i32, i32),
        game_mode: GameMode,
        allow_cheats: bool,
        map_features: bool,
        dimensions: Vec<Dimension>,
    }

    #[derive(Deserialize)]
    struct Dimension {
        kind: DimensionKind,
        min_height: i32,
        max_height: i32,
        seed: u64,
        subsurface_block: String,
        top_layer_depth: i32,
        bedrock: bool,
        tiles: HashMap<(i32, i32), Tile>,
    }

    impl From<World> for crate::world::World {
        fn from(w: World) -> Self {
            let dimensions = w
                .dimensions
                .into_iter()
                .map(|d| {
                    crate::dimension::Dimension::from_v1(
                        d.kind,
                        d.min_height,
                        d.max_height,
                        d.seed,
                        d.subsurface_block,
                        d.top_layer_depth,
                        d.bedrock,
                        d.tiles.into_iter().map(|(k, t)| (k, t.into())).collect(),
                    )
                })
                .collect();
            crate::world::World::from_parts(
                w.name,
                w.seed,
                w.spawn,
                w.game_mode,
                w.allow_cheats,
                w.map_features,
                dimensions,
            )
        }
    }
}

/// The version 2 layout, kept so v2 `.gwork` files open with empty custom collections.
mod v2 {
    use crate::dimension::Dimension;
    use crate::world::GameMode;
    use serde::Deserialize;

    #[derive(Deserialize)]
    pub struct World {
        name: String,
        seed: u64,
        spawn: (i32, i32),
        game_mode: GameMode,
        allow_cheats: bool,
        map_features: bool,
        dimensions: Vec<Dimension>,
    }

    impl From<World> for crate::world::World {
        fn from(w: World) -> Self {
            crate::world::World::from_parts(
                w.name,
                w.seed,
                w.spawn,
                w.game_mode,
                w.allow_cheats,
                w.map_features,
                w.dimensions,
            )
        }
    }
}

/// The version 3 layout, kept so v3 `.gwork` files open with `imported_from: None`
/// and v4-era `CustomObject` defaults.
mod v3 {
    use super::v4;
    use crate::custom::CustomTerrain;
    use crate::dimension::Dimension;
    use crate::world::GameMode;
    use serde::Deserialize;

    #[derive(Deserialize)]
    pub struct World {
        name: String,
        seed: u64,
        spawn: (i32, i32),
        game_mode: GameMode,
        allow_cheats: bool,
        map_features: bool,
        dimensions: Vec<Dimension>,
        custom_terrains: Vec<CustomTerrain>,
        custom_layers: Vec<v4::CustomLayer>,
    }

    impl From<World> for crate::world::World {
        fn from(w: World) -> Self {
            crate::world::World::from_v3(
                w.name,
                w.seed,
                w.spawn,
                w.game_mode,
                w.allow_cheats,
                w.map_features,
                w.dimensions,
                w.custom_terrains,
                w.custom_layers.into_iter().map(Into::into).collect(),
            )
        }
    }
}

/// The version 4 layout, kept so v3 and v4 `.gwork` files upgrade cleanly into v5
/// (`smooth_snow: false` and default values for the new [`crate::CustomObject`] fields).
mod v4 {
    use crate::custom::{
        CustomLayer as CurrentCustomLayer, CustomObject as CurrentCustomObject,
        CustomObjectLayer as CurrentCustomObjectLayer, CustomTerrain, GroundCoverLayer,
        ObjectBlock, PlantsLayer,
    };
    use crate::dimension::Dimension;
    use crate::layers::OverlayPattern;
    use crate::world::GameMode;
    use serde::Deserialize;
    use std::path::PathBuf;

    #[derive(Deserialize)]
    pub struct CustomObject {
        name: String,
        dimensions: [u32; 3],
        offset: [i32; 3],
        blocks: Vec<ObjectBlock>,
        frequency: u32,
        random_rotation: bool,
        random_mirror: bool,
        place_on_land: bool,
        place_on_water: bool,
        extend_foundation: bool,
    }

    impl From<CustomObject> for CurrentCustomObject {
        fn from(o: CustomObject) -> Self {
            CurrentCustomObject {
                name: o.name,
                dimensions: o.dimensions,
                offset: o.offset,
                blocks: o.blocks,
                frequency: o.frequency,
                random_rotation: o.random_rotation,
                random_mirror: o.random_mirror,
                place_on_land: o.place_on_land,
                place_on_water: o.place_on_water,
                extend_foundation: o.extend_foundation,
                ..CurrentCustomObject::default()
            }
        }
    }

    #[derive(Deserialize)]
    pub struct CustomObjectLayer {
        id: String,
        name: String,
        colour: [u8; 3],
        pattern: OverlayPattern,
        objects: Vec<CustomObject>,
        sparsity: u32,
    }

    impl From<CustomObjectLayer> for CurrentCustomObjectLayer {
        fn from(l: CustomObjectLayer) -> Self {
            CurrentCustomObjectLayer {
                id: l.id,
                name: l.name,
                colour: l.colour,
                pattern: l.pattern,
                objects: l.objects.into_iter().map(Into::into).collect(),
                sparsity: l.sparsity,
            }
        }
    }

    #[derive(Deserialize)]
    pub enum CustomLayer {
        Objects(CustomObjectLayer),
        GroundCover(GroundCoverLayer),
        Plants(PlantsLayer),
    }

    impl From<CustomLayer> for CurrentCustomLayer {
        fn from(l: CustomLayer) -> Self {
            match l {
                CustomLayer::Objects(o) => CurrentCustomLayer::Objects(o.into()),
                CustomLayer::GroundCover(g) => CurrentCustomLayer::GroundCover(g),
                CustomLayer::Plants(p) => CurrentCustomLayer::Plants(p),
            }
        }
    }

    #[derive(Deserialize)]
    pub struct World {
        name: String,
        seed: u64,
        spawn: (i32, i32),
        game_mode: GameMode,
        allow_cheats: bool,
        map_features: bool,
        dimensions: Vec<Dimension>,
        custom_terrains: Vec<CustomTerrain>,
        custom_layers: Vec<CustomLayer>,
        imported_from: Option<PathBuf>,
    }

    impl From<World> for crate::world::World {
        fn from(w: World) -> Self {
            crate::world::World::from_v4(
                w.name,
                w.seed,
                w.spawn,
                w.game_mode,
                w.allow_cheats,
                w.map_features,
                w.dimensions,
                w.custom_terrains,
                w.custom_layers.into_iter().map(Into::into).collect(),
                w.imported_from,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{generate, GenerateOptions};
    use crate::layers;

    #[test]
    fn round_trip() {
        let mut dim = generate(&GenerateOptions {
            width_tiles: 1,
            length_tiles: 1,
            seed: 3,
            ..Default::default()
        })
        .unwrap();
        dim.set_layer_value_at(layers::FROST, 5, 5, 1);
        let mut world = World::new("Test", 3, dim);
        world.spawn = (10, -4);
        let path =
            std::env::temp_dir().join(format!("groundwork-core-io-{}.gwork", std::process::id()));
        save(&world, &path).unwrap();
        let back = load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(back.name, "Test");
        assert_eq!(back.spawn, (10, -4));
        let (a, b) = (world.dimensions()[0].clone(), &back.dimensions()[0]);
        assert_eq!(a.height_at(17, 99), b.height_at(17, 99));
        assert_eq!(b.layer_value_at(layers::FROST, 5, 5), Some(1));
    }

    #[test]
    fn recognises_java_worlds() {
        let path =
            std::env::temp_dir().join(format!("groundwork-core-java-{}.world", std::process::id()));
        std::fs::write(&path, [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0]).unwrap();
        assert!(matches!(load(&path), Err(Error::JavaWorld)));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn opens_version_1_files() {
        use crate::dimension::DimensionKind;
        use crate::world::GameMode;
        use std::collections::{BTreeMap, HashMap};

        // The version 1 layout, field for field.
        #[derive(serde::Serialize)]
        struct V1World {
            name: String,
            seed: u64,
            spawn: (i32, i32),
            game_mode: GameMode,
            allow_cheats: bool,
            map_features: bool,
            dimensions: Vec<V1Dimension>,
        }
        #[derive(serde::Serialize)]
        enum V1Layer {
            #[allow(dead_code)]
            Bit(Vec<u64>),
            Nibble(Vec<u8>),
            Byte(Vec<u8>),
        }
        #[derive(serde::Serialize)]
        struct V1Tile {
            x: i32,
            y: i32,
            min_height: i32,
            max_height: i32,
            terrain: Vec<u8>,
            height: Vec<i32>,
            water: Vec<i32>,
            layers: BTreeMap<String, V1Layer>,
        }
        #[derive(serde::Serialize)]
        struct V1Dimension {
            kind: DimensionKind,
            min_height: i32,
            max_height: i32,
            seed: u64,
            subsurface_block: String,
            top_layer_depth: i32,
            bedrock: bool,
            tiles: HashMap<(i32, i32), V1Tile>,
        }
        let mut height = vec![0; 16384];
        height[3 | (4 << 7)] = (77 + 64) * 256;
        let tile = V1Tile {
            x: 0,
            y: 0,
            min_height: -64,
            max_height: 320,
            terrain: vec![2; 16384],
            height,
            water: vec![62 + 64; 16384],
            layers: BTreeMap::from([
                ("Biome".to_owned(), V1Layer::Byte(vec![1; 16384])),
                ("Deciduous".to_owned(), V1Layer::Nibble(vec![9; 16384])),
            ]),
        };
        let old = V1World {
            name: "Old".into(),
            seed: 9,
            spawn: (1, 2),
            game_mode: GameMode::Creative,
            allow_cheats: true,
            map_features: false,
            dimensions: vec![V1Dimension {
                kind: DimensionKind::Overworld,
                min_height: -64,
                max_height: 320,
                seed: 9,
                subsurface_block: "minecraft:andesite".into(),
                top_layer_depth: 5,
                bedrock: false,
                tiles: HashMap::from([((0, 0), tile)]),
            }],
        };
        let path = std::env::temp_dir().join(format!("groundwork-v1-{}.gwork", std::process::id()));
        {
            let mut out = File::create(&path).unwrap();
            out.write_all(MAGIC).unwrap();
            out.write_all(&1u32.to_be_bytes()).unwrap();
            let mut gz = GzEncoder::new(out, Compression::fast());
            bincode::serialize_into(&mut gz, &old).unwrap();
            gz.finish().unwrap();
        }
        let world = load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(
            (world.name.as_str(), world.spawn, world.allow_cheats),
            ("Old", (1, 2), true)
        );
        let dim = &world.dimensions()[0];
        assert_eq!(dim.subsurface_block, "minecraft:andesite");
        assert_eq!((dim.top_layer_depth, dim.bedrock), (5, false));
        assert_eq!(dim.height_at(3, 4), Some(77.0));
        assert_eq!(dim.water_level_at(100, 100), Some(62));
        assert_eq!(dim.terrain_at(9, 9), Some(crate::Terrain::Sand));
        assert_eq!(dim.layer_value_at(crate::layers::BIOME, 7, 7), Some(1));
        assert_eq!(dim.layer_value_at(crate::layers::DECIDUOUS, 7, 7), Some(9));
        // Migrated tiles come out compacted: only narrow heights remain.
        assert_eq!(
            dim.tile(0, 0).unwrap().heap_bytes(),
            16384 * 2 + "Biome".len() + "Deciduous".len()
        );
        // New settings take WorldPainter's defaults.
        assert_eq!((dim.resources_level, dim.caverns_level), (8, 0));
        assert!(world.custom_terrains.is_empty());
        assert!(world.custom_layers.is_empty());
        assert!(world.imported_from.is_none());
    }

    #[test]
    fn opens_version_2_files_and_round_trips_version_3_custom_data() {
        use crate::custom::{
            CustomLayer, CustomObject, CustomObjectLayer, CustomTerrain, EdgeShape,
            GroundCoverLayer, MaterialMode, MaterialRow, MixedMaterial, ObjectBlock, PlantEntry,
            PlantSpecies, PlantsLayer, DEFAULT_OBJECT_SPARSITY,
        };
        use crate::dimension::Dimension;
        use crate::layers::OverlayPattern;
        use crate::world::GameMode;

        #[derive(serde::Serialize)]
        struct V2World {
            name: String,
            seed: u64,
            spawn: (i32, i32),
            game_mode: GameMode,
            allow_cheats: bool,
            map_features: bool,
            dimensions: Vec<Dimension>,
        }

        let dim = generate(&GenerateOptions {
            width_tiles: 1,
            length_tiles: 1,
            seed: 11,
            ..Default::default()
        })
        .unwrap();
        let v2_world = V2World {
            name: "LegacyV2".into(),
            seed: 11,
            spawn: (4, -3),
            game_mode: GameMode::Survival,
            allow_cheats: false,
            map_features: true,
            dimensions: vec![dim.clone()],
        };
        let v2_path =
            std::env::temp_dir().join(format!("groundwork-v2-{}.gwork", std::process::id()));
        {
            let mut out = File::create(&v2_path).unwrap();
            out.write_all(MAGIC).unwrap();
            out.write_all(&2u32.to_be_bytes()).unwrap();
            let mut gz = GzEncoder::new(out, Compression::fast());
            bincode::serialize_into(&mut gz, &v2_world).unwrap();
            gz.finish().unwrap();
        }
        let migrated = load(&v2_path).unwrap();
        std::fs::remove_file(&v2_path).ok();
        assert_eq!(migrated.name, "LegacyV2");
        assert_eq!(migrated.spawn, (4, -3));
        assert!(migrated.custom_terrains.is_empty());
        assert!(migrated.custom_layers.is_empty());
        assert!(migrated.imported_from.is_none());

        // Now populate custom terrains + all 3 custom layer variants and round-trip v3.
        let mut world = World::new("CustomV3", 11, dim);
        world.set_custom_terrain(CustomTerrain {
            slot: 3,
            name: "Volcanic Basalt".into(),
            colour: [0x33, 0x22, 0x44],
            material: MixedMaterial {
                mode: MaterialMode::Blobs,
                rows: vec![
                    MaterialRow {
                        block: "minecraft:basalt".into(),
                        occurrence: 700,
                        scale: 12.0,
                    },
                    MaterialRow {
                        block: "minecraft:blackstone".into(),
                        occurrence: 300,
                        scale: 8.0,
                    },
                ],
                layer_scale: 1.0,
            },
            default_biome: 8,
        });
        assert!(
            world.add_custom_layer(CustomLayer::Objects(CustomObjectLayer {
                id: "boulders".into(),
                name: "Boulders".into(),
                colour: [0x88, 0x88, 0x99],
                pattern: OverlayPattern::Stipple,
                objects: vec![CustomObject {
                    name: "rock".into(),
                    dimensions: [1, 1, 1],
                    offset: [0, 0, 0],
                    blocks: vec![ObjectBlock {
                        dx: 0,
                        dy: 0,
                        dz: 0,
                        block: "minecraft:cobblestone".into(),
                    }],
                    frequency: 100,
                    random_rotation: true,
                    random_mirror: false,
                    place_on_land: true,
                    place_on_water: false,
                    extend_foundation: true,
                    ..CustomObject::default()
                }],
                sparsity: DEFAULT_OBJECT_SPARSITY,
            }))
        );
        assert!(
            world.add_custom_layer(CustomLayer::GroundCover(GroundCoverLayer {
                id: "moss_cap".into(),
                name: "Moss Cap".into(),
                colour: [0x44, 0x99, 0x33],
                pattern: OverlayPattern::SolidTint,
                material: MixedMaterial::simple("minecraft:moss_block"),
                thickness: 2,
                edge_shape: EdgeShape::Smooth,
                edge_width: 3,
            }))
        );
        assert!(world.add_custom_layer(CustomLayer::Plants(PlantsLayer {
            id: "meadow".into(),
            name: "Meadow".into(),
            colour: [0xff, 0xcc, 0x22],
            pattern: OverlayPattern::CrossHatch,
            plants: vec![PlantEntry {
                species: PlantSpecies::Cornflower,
                weight: 50,
                min_growth: 0,
                max_growth: 0,
            }],
            clear_existing: true,
        })));
        // Paint one custom layer column so tile persistence is exercised too.
        let key = world.custom_layer("boulders").unwrap().layer_key();
        world
            .dimension_mut(crate::DimensionKind::Overworld)
            .unwrap()
            .set_custom_layer_value_at(&key, crate::layers::DataSize::Nibble, 0, 10, 10, 12);

        let v3_path =
            std::env::temp_dir().join(format!("groundwork-v3-{}.gwork", std::process::id()));
        save(&world, &v3_path).unwrap();
        let back = load(&v3_path).unwrap();
        std::fs::remove_file(&v3_path).ok();

        assert_eq!(back.custom_terrains, world.custom_terrains);
        assert_eq!(back.custom_layers, world.custom_layers);
        assert_eq!(
            back.dimension(crate::DimensionKind::Overworld)
                .unwrap()
                .custom_layer_value_at(&key, 0, 10, 10),
            Some(12)
        );

        // Removing the custom layer strips painted tile data across dimensions.
        let mut back = back;
        assert!(back.remove_custom_layer("boulders").is_some());
        assert!(back.custom_layer("boulders").is_none());
        assert_eq!(
            back.dimension(crate::DimensionKind::Overworld)
                .unwrap()
                .custom_layer_value_at(&key, 0, 10, 10),
            Some(0)
        );
        assert!(!back
            .dimension(crate::DimensionKind::Overworld)
            .unwrap()
            .tile(0, 0)
            .unwrap()
            .has_custom_layer_data(&key));
    }

    #[test]
    fn opens_version_3_files_and_round_trips_version_4_imported_from() {
        use crate::custom::{CustomLayer, CustomTerrain, MixedMaterial};
        use crate::dimension::Dimension;
        use crate::world::GameMode;
        use std::path::PathBuf;

        #[derive(serde::Serialize)]
        struct V3World {
            name: String,
            seed: u64,
            spawn: (i32, i32),
            game_mode: GameMode,
            allow_cheats: bool,
            map_features: bool,
            dimensions: Vec<Dimension>,
            custom_terrains: Vec<CustomTerrain>,
            custom_layers: Vec<CustomLayer>,
        }

        let mut dim = generate(&GenerateOptions {
            width_tiles: 1,
            length_tiles: 1,
            seed: 19,
            ..Default::default()
        })
        .unwrap();
        dim.mark_chunk_read_only(0, 0, true);

        let custom_terrain = CustomTerrain {
            slot: 1,
            name: "Basalt".into(),
            colour: [0x22, 0x22, 0x28],
            material: MixedMaterial::simple("minecraft:basalt"),
            default_biome: 1,
        };
        let v3_world = V3World {
            name: "LegacyV3".into(),
            seed: 19,
            spawn: (8, 12),
            game_mode: GameMode::Adventure,
            allow_cheats: true,
            map_features: false,
            dimensions: vec![dim.clone()],
            custom_terrains: vec![custom_terrain.clone()],
            custom_layers: Vec::new(),
        };
        let v3_path =
            std::env::temp_dir().join(format!("groundwork-v3-mig-{}.gwork", std::process::id()));
        {
            let mut out = File::create(&v3_path).unwrap();
            out.write_all(MAGIC).unwrap();
            out.write_all(&3u32.to_be_bytes()).unwrap();
            let mut gz = GzEncoder::new(out, Compression::fast());
            bincode::serialize_into(&mut gz, &v3_world).unwrap();
            gz.finish().unwrap();
        }

        let migrated = load(&v3_path).unwrap();
        std::fs::remove_file(&v3_path).ok();
        assert_eq!(migrated.name, "LegacyV3");
        assert_eq!(migrated.spawn, (8, 12));
        assert_eq!(migrated.game_mode, GameMode::Adventure);
        assert_eq!(migrated.custom_terrains, vec![custom_terrain]);
        assert!(migrated.imported_from.is_none());
        assert!(migrated.dimensions()[0].is_chunk_read_only(0, 0));

        // Round-trip v4 with imported_from populated and ReadOnly chunks preserved.
        let mut v4_world = World::new("ImportedV4", 19, dim);
        let source = PathBuf::from("/saves/my_minecraft_map");
        v4_world.imported_from = Some(source.clone());

        let v4_path =
            std::env::temp_dir().join(format!("groundwork-v4-{}.gwork", std::process::id()));
        save(&v4_world, &v4_path).unwrap();
        let back = load(&v4_path).unwrap();
        std::fs::remove_file(&v4_path).ok();

        assert_eq!(back.imported_from, Some(source));
        assert!(back.dimensions()[0].is_chunk_read_only(0, 0));
        assert!(!back.dimensions()[0].is_chunk_read_only(1, 0));
    }

    #[test]
    fn opens_version_4_files_and_round_trips_version_5_all_layers_and_smooth_snow() {
        use crate::custom::{
            CaveFillMode, CaveLayer, CeilingMode, CollideMode, CustomLayer, CustomObject,
            CustomObjectLayer, CustomTerrain, EdgeShape, FloorMode, GroundCoverLayer,
            LeafDecayMode, MixedMaterial, NoiseVariation, ObjectBlock, ObjectPlacement, OresLayer,
            PlantEntry, PlantSpecies, PlantsLayer, ReplaceUnderground, WaterlogMode,
            DEFAULT_OBJECT_SPARSITY,
        };
        use crate::dimension::Dimension;
        use crate::layers::OverlayPattern;
        use crate::world::GameMode;
        use std::path::PathBuf;

        // Exact v4 wire layout with an embedded CustomObject using only the 10 pre-v5 fields.
        #[derive(serde::Serialize)]
        struct V4CustomObject {
            name: String,
            dimensions: [u32; 3],
            offset: [i32; 3],
            blocks: Vec<ObjectBlock>,
            frequency: u32,
            random_rotation: bool,
            random_mirror: bool,
            place_on_land: bool,
            place_on_water: bool,
            extend_foundation: bool,
        }
        #[derive(serde::Serialize)]
        struct V4CustomObjectLayer {
            id: String,
            name: String,
            colour: [u8; 3],
            pattern: OverlayPattern,
            objects: Vec<V4CustomObject>,
            sparsity: u32,
        }
        #[derive(serde::Serialize)]
        enum V4CustomLayer {
            Objects(V4CustomObjectLayer),
            #[allow(dead_code)]
            GroundCover(GroundCoverLayer),
            #[allow(dead_code)]
            Plants(PlantsLayer),
        }
        #[derive(serde::Serialize)]
        struct V4World {
            name: String,
            seed: u64,
            spawn: (i32, i32),
            game_mode: GameMode,
            allow_cheats: bool,
            map_features: bool,
            dimensions: Vec<Dimension>,
            custom_terrains: Vec<CustomTerrain>,
            custom_layers: Vec<V4CustomLayer>,
            imported_from: Option<PathBuf>,
        }

        let dim = generate(&GenerateOptions {
            width_tiles: 1,
            length_tiles: 1,
            seed: 29,
            ..Default::default()
        })
        .unwrap();

        let v4_world = V4World {
            name: "LegacyV4".into(),
            seed: 29,
            spawn: (-5, 7),
            game_mode: GameMode::Survival,
            allow_cheats: false,
            map_features: true,
            dimensions: vec![dim.clone()],
            custom_terrains: Vec::new(),
            custom_layers: vec![V4CustomLayer::Objects(V4CustomObjectLayer {
                id: "old_rocks".into(),
                name: "Old Rocks".into(),
                colour: [0x77, 0x77, 0x88],
                pattern: OverlayPattern::Stipple,
                objects: vec![V4CustomObject {
                    name: "boulder".into(),
                    dimensions: [1, 1, 1],
                    offset: [0, 0, 0],
                    blocks: vec![ObjectBlock {
                        dx: 0,
                        dy: 0,
                        dz: 0,
                        block: "minecraft:stone".into(),
                    }],
                    frequency: 75,
                    random_rotation: false,
                    random_mirror: true,
                    place_on_land: true,
                    place_on_water: true,
                    extend_foundation: true,
                }],
                sparsity: DEFAULT_OBJECT_SPARSITY,
            })],
            imported_from: Some(PathBuf::from("/saves/v4_world")),
        };

        let v4_path =
            std::env::temp_dir().join(format!("groundwork-v4-mig-{}.gwork", std::process::id()));
        {
            let mut out = File::create(&v4_path).unwrap();
            out.write_all(MAGIC).unwrap();
            out.write_all(&4u32.to_be_bytes()).unwrap();
            let mut gz = GzEncoder::new(out, Compression::fast());
            bincode::serialize_into(&mut gz, &v4_world).unwrap();
            gz.finish().unwrap();
        }

        let migrated = load(&v4_path).unwrap();
        std::fs::remove_file(&v4_path).ok();
        assert_eq!(migrated.name, "LegacyV4");
        assert!(!migrated.smooth_snow);
        assert_eq!(
            migrated.imported_from,
            Some(PathBuf::from("/saves/v4_world"))
        );
        let CustomLayer::Objects(old_layer) = migrated.custom_layer("old_rocks").unwrap() else {
            panic!("expected upgraded Objects layer");
        };
        let upgraded = &old_layer.objects[0];
        assert_eq!(upgraded.name, "boulder");
        assert_eq!(upgraded.frequency, 75);
        assert!(!upgraded.random_rotation);
        assert!(upgraded.place_on_water);
        assert!(upgraded.extend_foundation);
        // New v5 CustomObject fields take their defaults.
        assert_eq!(upgraded.placement, ObjectPlacement::RelativeToTerrain);
        assert_eq!(upgraded.height_offset, 0);
        assert_eq!(upgraded.random_y_variation, 0);
        assert!(!upgraded.place_on_air);
        assert!(!upgraded.place_under_water);
        assert!(!upgraded.place_on_lava);
        assert!(!upgraded.place_under_lava);
        assert!(upgraded.collide_with_fluids);
        assert_eq!(upgraded.collide_mode, CollideMode::SolidBlocks);
        assert_eq!(upgraded.replace_underground, ReplaceUnderground::Always);
        assert_eq!(upgraded.leaf_decay, LeafDecayMode::AsExported);
        assert_eq!(upgraded.waterlogging, WaterlogMode::Managed);
        assert_eq!(upgraded.replace_with_air, None);

        // Now build a v5 world with smooth_snow = true and all 5 CustomLayer variants.
        let mut world = World::new("Wave5World", 29, dim);
        world.smooth_snow = true;

        let mut custom_obj = CustomObject {
            name: "floating_tower".into(),
            dimensions: [1, 2, 1],
            offset: [0, 0, 0],
            blocks: vec![
                ObjectBlock {
                    dx: 0,
                    dy: 0,
                    dz: 0,
                    block: "minecraft:stone_bricks".into(),
                },
                ObjectBlock {
                    dx: 0,
                    dy: 1,
                    dz: 0,
                    block: "minecraft:oak_leaves[persistent=false]".into(),
                },
            ],
            placement: ObjectPlacement::FixedHeight,
            height_offset: 120,
            random_y_variation: 4,
            place_on_air: true,
            place_under_water: true,
            place_on_lava: false,
            place_under_lava: true,
            collide_with_fluids: false,
            collide_mode: CollideMode::AllBlocks,
            replace_underground: ReplaceUnderground::IfSolid,
            leaf_decay: LeafDecayMode::Persist,
            waterlogging: WaterlogMode::AsExported,
            replace_with_air: Some("minecraft:sponge".into()),
            ..CustomObject::default()
        };
        custom_obj.auto_offset();

        assert!(
            world.add_custom_layer(CustomLayer::Objects(CustomObjectLayer {
                id: "towers".into(),
                name: "Towers".into(),
                colour: [0x66, 0x88, 0xcc],
                pattern: OverlayPattern::Stipple,
                objects: vec![custom_obj],
                sparsity: DEFAULT_OBJECT_SPARSITY,
            }))
        );
        assert!(
            world.add_custom_layer(CustomLayer::GroundCover(GroundCoverLayer {
                id: "moss".into(),
                name: "Moss".into(),
                colour: [0x44, 0xaa, 0x44],
                pattern: OverlayPattern::SolidTint,
                material: MixedMaterial::simple("minecraft:moss_block"),
                thickness: 1,
                edge_shape: EdgeShape::Smooth,
                edge_width: 2,
            }))
        );
        assert!(world.add_custom_layer(CustomLayer::Plants(PlantsLayer {
            id: "meadow".into(),
            name: "Meadow".into(),
            colour: [0xdd, 0xaa, 0x22],
            pattern: OverlayPattern::CrossHatch,
            plants: vec![PlantEntry {
                species: PlantSpecies::Allium,
                weight: 100,
                min_growth: 0,
                max_growth: 0,
            }],
            clear_existing: false,
        })));

        let mut cave = CaveLayer::new("underdark", "Underdark");
        cave.ceiling_mode = CeilingMode::FixedDepth;
        cave.ceiling_level = 12;
        cave.ceiling_variation = NoiseVariation {
            range: 5,
            scale: 120.0,
            roughness: 4,
        };
        cave.floor_mode = FloorMode::OppositeOfTerrain;
        cave.floor_level = 24;
        cave.flood = true;
        cave.flood_level = 18;
        cave.flood_with_lava = true;
        cave.fill = CaveFillMode::Light(12);
        cave.floor_material = Some(MixedMaterial::simple("minecraft:deepslate"));
        assert!(world.add_custom_layer(CustomLayer::Cave(cave)));

        let ores = OresLayer::new("rich_ores", "Rich Ores");
        assert!(world.add_custom_layer(CustomLayer::Ores(ores)));

        let v5_path =
            std::env::temp_dir().join(format!("groundwork-v5-{}.gwork", std::process::id()));
        save(&world, &v5_path).unwrap();
        let back = load(&v5_path).unwrap();
        std::fs::remove_file(&v5_path).ok();

        assert!(back.smooth_snow);
        assert_eq!(back.custom_layers.len(), 5);
        assert_eq!(back.custom_layers, world.custom_layers);
    }
}
