//! Import an existing Minecraft Java Edition 1.21.1–1.21.11 save directory into
//! a Groundwork [`World`].

use crate::balanced_threads;
use crate::decode::{terrain_for_block, DecodedChunk};
use crate::level::{self, LevelDatError};
use groundwork_anvil::RegionFile;
use groundwork_core::dimension::split;
use groundwork_core::{biomes, layers, Dimension, DimensionKind, Terrain, World};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Controls which imported chunks are automatically protected with [`layers::READ_ONLY`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReadOnlyMode {
    /// Leave all imported chunks editable.
    None,
    /// Protect chunks containing any man-made block anywhere in the chunk.
    #[default]
    ManMade,
    /// Protect chunks containing man-made blocks above (or replacing) natural ground.
    ManMadeAboveGround,
    /// Protect every imported chunk.
    All,
}

/// Options for [`import_minecraft`] and [`import_minecraft_with_progress`].
#[derive(Debug, Clone)]
pub struct ImportOptions {
    pub read_only: ReadOnlyMode,
    /// Worker threads; `None` uses [`balanced_threads`].
    pub threads: Option<usize>,
}

impl Default for ImportOptions {
    fn default() -> Self {
        ImportOptions {
            read_only: ReadOnlyMode::ManMade,
            threads: None,
        }
    }
}

/// Summary statistics returned after importing a Minecraft save.
#[derive(Debug, Clone, Default)]
pub struct ImportStats {
    pub chunks_imported: usize,
    pub tiles_created: usize,
    pub read_only_chunks: usize,
    pub warnings: Vec<String>,
}

/// Errors returned while importing a Minecraft save directory.
#[derive(Debug)]
pub enum ImportError {
    MissingLevelDat(PathBuf),
    InvalidLevelDat(String),
    NoRegionFiles(PathBuf),
    Io(std::io::Error),
    Nbt(groundwork_nbt::Error),
    Anvil(groundwork_anvil::Error),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImportError::MissingLevelDat(p) => {
                write!(f, "missing level.dat at {}", p.display())
            }
            ImportError::InvalidLevelDat(m) => write!(f, "invalid level.dat: {m}"),
            ImportError::NoRegionFiles(p) => {
                write!(f, "no Anvil region (.mca) files found in {}", p.display())
            }
            ImportError::Io(e) => write!(f, "I/O error: {e}"),
            ImportError::Nbt(e) => write!(f, "{e}"),
            ImportError::Anvil(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ImportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ImportError::Io(e) => Some(e),
            ImportError::Nbt(e) => Some(e),
            ImportError::Anvil(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for ImportError {
    fn from(e: std::io::Error) -> Self {
        ImportError::Io(e)
    }
}

impl From<groundwork_nbt::Error> for ImportError {
    fn from(e: groundwork_nbt::Error) -> Self {
        ImportError::Nbt(e)
    }
}

impl From<groundwork_anvil::Error> for ImportError {
    fn from(e: groundwork_anvil::Error) -> Self {
        ImportError::Anvil(e)
    }
}

impl From<LevelDatError> for ImportError {
    fn from(e: LevelDatError) -> Self {
        match e {
            LevelDatError::Missing(p) => ImportError::MissingLevelDat(p),
            LevelDatError::Invalid(m) => ImportError::InvalidLevelDat(m),
            LevelDatError::Nbt(e) => ImportError::Nbt(e),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ImportedColumn {
    height: i32,
    water_level: Option<i32>,
    lava: bool,
    frost: bool,
    is_void: bool,
    terrain: Terrain,
    biome_id: Option<u8>,
}

impl Default for ImportedColumn {
    fn default() -> Self {
        ImportedColumn {
            height: -64,
            water_level: None,
            lava: false,
            frost: false,
            is_void: true,
            terrain: Terrain::Stone,
            biome_id: None,
        }
    }
}

struct ImportedChunk {
    chunk_x: i32,
    chunk_z: i32,
    read_only: bool,
    columns: [[ImportedColumn; 16]; 16],
}

/// Imports an existing Minecraft 1.21 save directory into a Groundwork [`World`].
pub fn import_minecraft(
    save_dir: &Path,
    opts: &ImportOptions,
) -> Result<(World, ImportStats), ImportError> {
    import_minecraft_with_progress(save_dir, opts, |_, _| {})
}

/// Like [`import_minecraft`], invoking `on_progress(regions_done, regions_total)`
/// as each Overworld region file completes.
pub fn import_minecraft_with_progress<F: Fn(usize, usize) + Send + Sync>(
    save_dir: &Path,
    opts: &ImportOptions,
    on_progress: F,
) -> Result<(World, ImportStats), ImportError> {
    let meta = level::read_level_dat(save_dir)?;
    let region_dir = save_dir.join("region");
    let region_files = scan_region_files(&region_dir)?;

    let total_regions = region_files.len();
    let threads = opts
        .threads
        .unwrap_or_else(balanced_threads)
        .clamp(1, total_regions.max(1));

    let next = Mutex::new(region_files.iter());
    let imported: Mutex<Vec<ImportedChunk>> = Mutex::new(Vec::new());
    let warnings: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let first_error: Mutex<Option<ImportError>> = Mutex::new(None);
    let done = AtomicUsize::new(0);

    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let Some(&(rx, rz, ref path)) = next.lock().unwrap().next() else {
                    break;
                };
                if first_error.lock().unwrap().is_some() {
                    break;
                }
                match import_region(path, rx, rz, opts.read_only, &warnings) {
                    Ok(mut chunks) => {
                        if !chunks.is_empty() {
                            imported.lock().unwrap().append(&mut chunks);
                        }
                        let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
                        on_progress(finished, total_regions);
                    }
                    Err(e) => {
                        first_error.lock().unwrap().get_or_insert(e);
                    }
                }
            });
        }
    });

    if let Some(err) = first_error.into_inner().unwrap() {
        return Err(err);
    }

    let mut chunks = imported.into_inner().unwrap();
    chunks.sort_unstable_by_key(|c| (c.chunk_z, c.chunk_x));

    let (min_y, max_y) = DimensionKind::Overworld.vanilla_height_range();
    let mut dim = Dimension::new(DimensionKind::Overworld, min_y, max_y, meta.seed);
    // Disable automatic underground generation so re-merging preserves existing
    // caves and ores unless the user explicitly raises these sliders.
    dim.resources_level = 0;
    dim.caverns_level = 0;

    let mut chunks_imported = 0usize;
    let mut read_only_chunks = 0usize;

    for chunk in &chunks {
        let (tx, lx0) = split(chunk.chunk_x * 16);
        let (ty, ly0) = split(chunk.chunk_z * 16);
        let tile = dim.ensure_tile(tx, ty);
        for (lz, row) in chunk.columns.iter().enumerate() {
            for (lx, col) in row.iter().enumerate() {
                let (tlx, tly) = (lx0 + lx as i32, ly0 + lz as i32);
                if col.is_void {
                    tile.set_layer_value(layers::VOID, tlx, tly, 1);
                } else {
                    tile.set_height(tlx, tly, col.height as f32);
                    tile.set_terrain(tlx, tly, col.terrain);
                    if let Some(wl) = col.water_level {
                        tile.set_water_level(tlx, tly, wl);
                        if col.lava {
                            tile.set_layer_value(layers::FLOOD_WITH_LAVA, tlx, tly, 1);
                        }
                    } else {
                        tile.set_water_level(tlx, tly, min_y);
                    }
                    if col.frost {
                        tile.set_layer_value(layers::FROST, tlx, tly, 1);
                    }
                }
                if let Some(biome_id) = col.biome_id {
                    tile.set_layer_value(layers::BIOME, tlx, tly, biome_id);
                }
            }
        }
        if chunk.read_only {
            dim.mark_chunk_read_only(chunk.chunk_x, chunk.chunk_z, true);
            read_only_chunks += 1;
        }
        chunks_imported += 1;
    }

    dim.compact();
    let tiles_created = dim.tile_count();

    let mut world = World::new(meta.name, meta.seed, dim);
    world.spawn = meta.spawn;
    world.game_mode = meta.game_mode;
    world.allow_cheats = meta.allow_cheats;
    world.map_features = meta.map_features;
    world.imported_from = Some(save_dir.to_path_buf());

    let mut warnings = warnings.into_inner().unwrap();
    warnings.sort();
    warnings.dedup();

    Ok((
        world,
        ImportStats {
            chunks_imported,
            tiles_created,
            read_only_chunks,
            warnings,
        },
    ))
}

/// Scans `region_dir` for `r.<rx>.<rz>.mca` files, sorted by `(rx, rz)`.
fn scan_region_files(region_dir: &Path) -> Result<Vec<(i32, i32, PathBuf)>, ImportError> {
    if !region_dir.is_dir() {
        return Err(ImportError::NoRegionFiles(region_dir.to_path_buf()));
    }
    let mut files = Vec::new();
    for entry in std::fs::read_dir(region_dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Some((rx, rz)) = parse_mca_filename(name) {
            files.push((rx, rz, path));
        }
    }
    if files.is_empty() {
        return Err(ImportError::NoRegionFiles(region_dir.to_path_buf()));
    }
    files.sort_unstable_by_key(|&(rx, rz, _)| (rx, rz));
    Ok(files)
}

fn parse_mca_filename(name: &str) -> Option<(i32, i32)> {
    let mut parts = name.split('.');
    if parts.next()? != "r" {
        return None;
    }
    let rx: i32 = parts.next()?.parse().ok()?;
    let rz: i32 = parts.next()?.parse().ok()?;
    if parts.next()? != "mca" || parts.next().is_some() {
        return None;
    }
    Some((rx, rz))
}

/// Decodes every present chunk in one Anvil region file.
fn import_region(
    path: &Path,
    rx: i32,
    rz: i32,
    read_only_mode: ReadOnlyMode,
    warnings: &Mutex<Vec<String>>,
) -> Result<Vec<ImportedChunk>, ImportError> {
    let mut region = RegionFile::open_read_only(path)?;
    let mut out = Vec::new();
    let mut local_warnings = Vec::new();

    for local_cz in 0..32 {
        for local_cx in 0..32 {
            if !region.contains_chunk(local_cx, local_cz) {
                continue;
            }
            let chunk_x = rx * 32 + local_cx;
            let chunk_z = rz * 32 + local_cz;
            let nbt = match region.read_chunk(local_cx, local_cz) {
                Ok(Some(c)) => c,
                Ok(None) => continue,
                Err(e) => {
                    local_warnings.push(format!(
                        "skipped unreadable chunk ({chunk_x}, {chunk_z}): {e}"
                    ));
                    continue;
                }
            };
            if nbt.get("sections").is_none() {
                continue;
            }

            let decoded = DecodedChunk::decode(&nbt);
            let mut columns = [[ImportedColumn::default(); 16]; 16];
            let mut any_man_made_above_ground = false;

            for (lz, row) in columns.iter_mut().enumerate() {
                for (lx, cell) in row.iter_mut().enumerate() {
                    let col = decoded.analyze_column(lx as i32, lz as i32);
                    if col.man_made_above_ground {
                        any_man_made_above_ground = true;
                    }
                    let surface_y = col.ground_y.unwrap_or(decoded.min_y);
                    let biome_sample_y = if col.is_void {
                        64.clamp(decoded.min_y, decoded.max_y - 1)
                    } else {
                        col.water_level.unwrap_or(surface_y).max(surface_y)
                    };
                    let biome_name = decoded.biome_at(lx as i32, biome_sample_y, lz as i32);
                    let biome_id = biomes::find(biome_name);

                    let terrain = if col.is_void {
                        Terrain::Stone
                    } else {
                        terrain_for_block(decoded.blocks.name(col.surface_block_id))
                    };

                    *cell = ImportedColumn {
                        height: surface_y,
                        water_level: col.water_level,
                        lava: col.lava,
                        frost: col.frost,
                        is_void: col.is_void,
                        terrain,
                        biome_id,
                    };
                }
            }

            let read_only = match read_only_mode {
                ReadOnlyMode::None => false,
                ReadOnlyMode::All => true,
                ReadOnlyMode::ManMade => decoded.has_any_man_made(),
                ReadOnlyMode::ManMadeAboveGround => any_man_made_above_ground,
            };

            out.push(ImportedChunk {
                chunk_x,
                chunk_z,
                read_only,
                columns,
            });
        }
    }

    if !local_warnings.is_empty() {
        warnings.lock().unwrap().extend(local_warnings);
    }
    Ok(out)
}
