//! Non-destructive merge of a Groundwork [`World`] back into an existing
//! Minecraft Java Edition 1.21.1–1.21.11 save directory.

use crate::decode::{is_air, is_fluid, is_man_made, is_vegetation_or_tree, DecodedChunk};
use crate::level::{self, LevelDatError};
use crate::{balanced_threads, chunk, region_coords, split_region, ExportError, McVersion};
use groundwork_anvil::{region_file_name, RegionFile};
use groundwork_core::{Dimension, DimensionKind, World, TILE_SIZE};
use groundwork_nbt::{compound, Compound, List, Tag};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Options controlling how [`merge_minecraft`] modifies an existing save.
#[derive(Debug, Clone)]
pub struct MergeOptions {
    /// Overwrite non-read-only chunks completely instead of merging them.
    pub replace_chunks: bool,
    /// Apply Groundwork surface terrain, water, frost, ground cover, plants, and trees.
    pub merge_surface: bool,
    /// Overwrite underground blocks below the surface band instead of preserving existing ones.
    pub merge_underground: bool,
    /// Update chunk biomes from Groundwork instead of preserving existing 3D biomes.
    pub merge_biomes: bool,
    /// Do not preserve/shift existing above-ground trees and vegetation.
    pub clear_trees: bool,
    /// Do not preserve/shift existing above-ground man-made blocks and block entities.
    pub clear_man_made_above_ground: bool,
    /// Depth below `min(old_surface_y, new_surface_y)` treated as the surface transition band.
    pub surface_depth: i32,
    /// Copy `level.dat` and affected region files to a sibling backup directory before merging.
    pub backup: bool,
    /// Target Minecraft data version written to modified chunks.
    pub version: McVersion,
    /// Worker threads; `None` uses [`balanced_threads`].
    pub threads: Option<usize>,
}

impl Default for MergeOptions {
    fn default() -> Self {
        MergeOptions {
            replace_chunks: false,
            merge_surface: true,
            merge_underground: false,
            merge_biomes: true,
            clear_trees: false,
            clear_man_made_above_ground: false,
            surface_depth: 3,
            backup: true,
            version: McVersion::default(),
            threads: None,
        }
    }
}

/// Summary statistics returned by [`merge_minecraft`] and [`merge_minecraft_with_progress`].
#[derive(Debug, Clone, Default)]
pub struct MergeStats {
    pub chunks_merged: usize,
    pub chunks_replaced: usize,
    pub chunks_skipped_readonly: usize,
    pub chunks_added: usize,
    pub backup_dir: Option<PathBuf>,
    pub warnings: Vec<String>,
}

/// Errors returned while merging into an existing Minecraft save.
#[derive(Debug)]
pub enum MergeError {
    MissingLevelDat(PathBuf),
    InvalidLevelDat(String),
    Io(std::io::Error),
    Nbt(groundwork_nbt::Error),
    Anvil(groundwork_anvil::Error),
    Export(ExportError),
}

impl fmt::Display for MergeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MergeError::MissingLevelDat(p) => {
                write!(f, "missing level.dat at {}", p.display())
            }
            MergeError::InvalidLevelDat(m) => write!(f, "invalid level.dat: {m}"),
            MergeError::Io(e) => write!(f, "I/O error: {e}"),
            MergeError::Nbt(e) => write!(f, "{e}"),
            MergeError::Anvil(e) => write!(f, "{e}"),
            MergeError::Export(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for MergeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            MergeError::Io(e) => Some(e),
            MergeError::Nbt(e) => Some(e),
            MergeError::Anvil(e) => Some(e),
            MergeError::Export(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for MergeError {
    fn from(e: std::io::Error) -> Self {
        MergeError::Io(e)
    }
}

impl From<groundwork_nbt::Error> for MergeError {
    fn from(e: groundwork_nbt::Error) -> Self {
        MergeError::Nbt(e)
    }
}

impl From<groundwork_anvil::Error> for MergeError {
    fn from(e: groundwork_anvil::Error) -> Self {
        MergeError::Anvil(e)
    }
}

impl From<ExportError> for MergeError {
    fn from(e: ExportError) -> Self {
        MergeError::Export(e)
    }
}

impl From<LevelDatError> for MergeError {
    fn from(e: LevelDatError) -> Self {
        match e {
            LevelDatError::Missing(p) => MergeError::MissingLevelDat(p),
            LevelDatError::Invalid(m) => MergeError::InvalidLevelDat(m),
            LevelDatError::Nbt(e) => MergeError::Nbt(e),
        }
    }
}

#[derive(Default)]
struct RegionCounts {
    merged: usize,
    replaced: usize,
    skipped_readonly: usize,
    added: usize,
}

/// Merges `world`'s Overworld into an existing Minecraft save directory.
pub fn merge_minecraft(
    world: &World,
    save_dir: &Path,
    opts: &MergeOptions,
) -> Result<MergeStats, MergeError> {
    merge_minecraft_with_progress(world, save_dir, opts, |_, _| {})
}

/// Like [`merge_minecraft`], invoking `on_progress(regions_done, regions_total)`
/// as each affected region file completes.
pub fn merge_minecraft_with_progress<F: Fn(usize, usize) + Send + Sync>(
    world: &World,
    save_dir: &Path,
    opts: &MergeOptions,
    on_progress: F,
) -> Result<MergeStats, MergeError> {
    // Validate level.dat before creating backups or modifying any region files.
    let _ = level::read_level_dat(save_dir)?;

    let Some(dim) = world.dimension(DimensionKind::Overworld) else {
        return Ok(MergeStats::default());
    };

    let (vanilla_min, vanilla_max) = dim.kind.vanilla_height_range();
    let (min_y, max_y) = (
        dim.min_height.max(vanilla_min),
        dim.max_height.min(vanilla_max),
    );
    let warnings = Mutex::new(Vec::new());
    if (min_y, max_y) != (dim.min_height, dim.max_height) {
        warnings.lock().unwrap().push(format!(
            "{:?}: world height {}..{} exceeds vanilla range {}..{}; blocks outside it were not merged",
            dim.kind, dim.min_height, dim.max_height, vanilla_min, vanilla_max
        ));
    }

    let regions = region_coords(dim);
    let region_dir = save_dir.join("region");

    let backup_dir = if opts.backup {
        Some(create_backup(save_dir, &region_dir, &regions)?)
    } else {
        None
    };

    std::fs::create_dir_all(&region_dir)?;

    let total_regions = regions.len();
    let threads = opts
        .threads
        .unwrap_or_else(balanced_threads)
        .clamp(1, total_regions.max(1));
    let ctx = chunk::Context::new(world, dim, opts.version.data_version());
    let next = Mutex::new(regions.iter());
    let totals = Mutex::new(RegionCounts::default());
    let first_error: Mutex<Option<MergeError>> = Mutex::new(None);
    let done = AtomicUsize::new(0);

    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let Some(&(rx, rz)) = next.lock().unwrap().next() else {
                    break;
                };
                if first_error.lock().unwrap().is_some() {
                    break;
                }
                match merge_region(
                    dim,
                    &region_dir,
                    rx,
                    rz,
                    min_y,
                    max_y,
                    &ctx,
                    opts,
                    &warnings,
                ) {
                    Ok(counts) => {
                        let mut t = totals.lock().unwrap();
                        t.merged += counts.merged;
                        t.replaced += counts.replaced;
                        t.skipped_readonly += counts.skipped_readonly;
                        t.added += counts.added;
                        drop(t);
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

    level::update_level_dat_spawn(world, save_dir)?;

    let totals = totals.into_inner().unwrap();
    let mut warnings = warnings.into_inner().unwrap();
    warnings.sort();
    warnings.dedup();

    Ok(MergeStats {
        chunks_merged: totals.merged,
        chunks_replaced: totals.replaced,
        chunks_skipped_readonly: totals.skipped_readonly,
        chunks_added: totals.added,
        backup_dir,
        warnings,
    })
}

/// Copies `level.dat` and every existing affected region file to a sibling
/// `<save_name>.backup-<unix_timestamp>` directory before modifying anything.
fn create_backup(
    save_dir: &Path,
    region_dir: &Path,
    regions: &[(i32, i32)],
) -> Result<PathBuf, MergeError> {
    let parent = save_dir.parent().unwrap_or_else(|| Path::new("."));
    let save_name = save_dir
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("world");
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());

    let mut suffix = 0u32;
    let backup_dir = loop {
        let name = if suffix == 0 {
            format!("{save_name}.backup-{ts}")
        } else {
            format!("{save_name}.backup-{ts}-{suffix}")
        };
        let candidate = parent.join(name);
        match std::fs::create_dir(&candidate) {
            Ok(()) => break candidate,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                suffix += 1;
            }
            Err(e) => return Err(MergeError::Io(e)),
        }
    };

    std::fs::copy(save_dir.join("level.dat"), backup_dir.join("level.dat"))?;

    let backup_region_dir = backup_dir.join("region");
    let mut created_region_dir = false;
    for &(rx, rz) in regions {
        let file_name = region_file_name(rx, rz);
        let src = region_dir.join(&file_name);
        if src.is_file() {
            if !created_region_dir {
                std::fs::create_dir_all(&backup_region_dir)?;
                created_region_dir = true;
            }
            std::fs::copy(&src, backup_region_dir.join(&file_name))?;
        }
    }

    Ok(backup_dir)
}

#[allow(clippy::too_many_arguments)]
fn merge_region(
    dim: &Dimension,
    region_dir: &Path,
    rx: i32,
    rz: i32,
    min_y: i32,
    max_y: i32,
    ctx: &chunk::Context,
    opts: &MergeOptions,
    warnings: &Mutex<Vec<String>>,
) -> Result<RegionCounts, MergeError> {
    let chunks_per_tile = TILE_SIZE / 16;
    let mut counts = RegionCounts::default();

    // Avoid opening/creating a region file if every chunk in it is read-only.
    let mut has_writable = false;
    let mut readonly_total = 0usize;
    for ty in rz * 4..rz * 4 + 4 {
        for tx in rx * 4..rx * 4 + 4 {
            if dim.tile(tx, ty).is_none() {
                continue;
            }
            for cz in 0..chunks_per_tile {
                for cx in 0..chunks_per_tile {
                    let chunk_x = tx * chunks_per_tile + cx;
                    let chunk_z = ty * chunks_per_tile + cz;
                    if dim.is_chunk_read_only(chunk_x, chunk_z) {
                        readonly_total += 1;
                    } else {
                        has_writable = true;
                    }
                }
            }
        }
    }
    if !has_writable {
        counts.skipped_readonly = readonly_total;
        return Ok(counts);
    }

    let path = region_dir.join(region_file_name(rx, rz));
    let mut region = RegionFile::open(&path)?;

    for ty in rz * 4..rz * 4 + 4 {
        for tx in rx * 4..rx * 4 + 4 {
            let Some(tile) = dim.tile(tx, ty) else {
                continue;
            };
            for cz in 0..chunks_per_tile {
                for cx in 0..chunks_per_tile {
                    let chunk_x = tx * chunks_per_tile + cx;
                    let chunk_z = ty * chunks_per_tile + cz;
                    if dim.is_chunk_read_only(chunk_x, chunk_z) {
                        counts.skipped_readonly += 1;
                        continue;
                    }

                    let (rcx, rcz) = (split_region(chunk_x), split_region(chunk_z));
                    if !region.contains_chunk(rcx, rcz) {
                        let nbt =
                            chunk::build(dim, tile, chunk_x, chunk_z, min_y, max_y, ctx, warnings);
                        region.write_chunk(rcx, rcz, &nbt)?;
                        counts.added += 1;
                        continue;
                    }

                    if opts.replace_chunks {
                        let nbt =
                            chunk::build(dim, tile, chunk_x, chunk_z, min_y, max_y, ctx, warnings);
                        region.write_chunk(rcx, rcz, &nbt)?;
                        counts.replaced += 1;
                        continue;
                    }

                    let Some(mut existing_nbt) = region.read_chunk(rcx, rcz)? else {
                        let nbt =
                            chunk::build(dim, tile, chunk_x, chunk_z, min_y, max_y, ctx, warnings);
                        region.write_chunk(rcx, rcz, &nbt)?;
                        counts.added += 1;
                        continue;
                    };

                    let built = chunk::build_blocks(
                        dim, tile, chunk_x, chunk_z, min_y, max_y, ctx, warnings,
                    );
                    merge_chunk_nbt(
                        &mut existing_nbt,
                        &built,
                        chunk_x,
                        chunk_z,
                        min_y,
                        max_y,
                        opts,
                    );
                    region.write_chunk(rcx, rcz, &existing_nbt)?;
                    counts.merged += 1;
                }
            }
        }
    }

    region.flush()?;
    Ok(counts)
}

/// Merges `built` Groundwork chunk data into `existing_nbt` in place, preserving
/// untouched underground blocks, above-ground man-made structures, block entities,
/// and non-block chunk metadata.
fn merge_chunk_nbt(
    existing_nbt: &mut Compound,
    built: &chunk::BuiltChunk,
    chunk_x: i32,
    chunk_z: i32,
    min_y: i32,
    max_y: i32,
    opts: &MergeOptions,
) {
    let existing = DecodedChunk::decode(existing_nbt);
    let mut merged = chunk::Blocks::new(min_y, max_y);
    let surface_depth = opts.surface_depth.max(0);

    let mut old_surfaces = [[min_y; 16]; 16];
    let mut delta_ys = [[0i32; 16]; 16];

    for lz in 0..16 {
        for lx in 0..16 {
            let col = existing.analyze_column(lx, lz);
            let old_surface_y = col.ground_y.unwrap_or(min_y);
            let new_surface_y = built.surface_heights[lz as usize][lx as usize];
            let dy = new_surface_y - old_surface_y;
            let is_void = built.is_void[lz as usize][lx as usize];

            old_surfaces[lz as usize][lx as usize] = old_surface_y;
            delta_ys[lz as usize][lx as usize] = dy;

            let underground_top = old_surface_y.min(new_surface_y) - surface_depth;

            // Step 1: Fill underground and surface terrain bands.
            for y in min_y..max_y {
                let use_new = if y < underground_top {
                    opts.merge_underground
                } else {
                    opts.merge_surface
                };
                if use_new {
                    if let Some(id) = built.blocks.get(lx, y, lz) {
                        let spec = built.blocks.spec(id);
                        let dst_id = merged.id_spec(spec);
                        merged.put(lx, y, lz, dst_id);
                    }
                } else if let Some(spec) = existing.block_spec(lx, y, lz) {
                    let dst_id = merged.id_spec(spec);
                    merged.put(lx, y, lz, dst_id);
                }
            }

            // Step 2: Shift preserved above-ground man-made blocks and trees/vegetation.
            if opts.merge_surface && !is_void {
                let scan_start = (old_surface_y + 1).max(existing.min_y);
                for y in scan_start..existing.max_y {
                    let Some(spec) = existing.block_spec(lx, y, lz) else {
                        continue;
                    };
                    if is_air(&spec.name) || is_fluid(&spec.name) {
                        continue;
                    }
                    let target_y = y + dy;
                    if !(min_y..max_y).contains(&target_y) {
                        continue;
                    }
                    if is_man_made(&spec.name) {
                        if !opts.clear_man_made_above_ground {
                            let dst_id = merged.id_spec(spec);
                            merged.put(lx, target_y, lz, dst_id);
                        }
                    } else if is_vegetation_or_tree(&spec.name) && !opts.clear_trees {
                        let target_is_air = merged
                            .get(lx, target_y, lz)
                            .is_some_and(|cur| is_air(merged.name(cur)));
                        if target_is_air {
                            let dst_id = merged.id_spec(spec);
                            merged.put(lx, target_y, lz, dst_id);
                        }
                    }
                }
            }
        }
    }

    // Step 3: Shift or drop block_entities above the old surface.
    shift_block_entities(
        existing_nbt,
        chunk_x,
        chunk_z,
        min_y,
        max_y,
        &old_surfaces,
        &delta_ys,
        &built.is_void,
        opts,
    );

    // Step 4: Re-encode sections while preserving all other root NBT fields.
    let new_biome_tag = opts
        .merge_biomes
        .then(|| chunk::biome_container(&built.column_biomes));
    let mut sections = Vec::new();
    for sy in min_y.div_euclid(16)..=(max_y - 1).div_euclid(16) {
        let start = ((sy * 16 - min_y) * 256) as usize;
        let indices = &merged.data()[start..start + 4096];
        let biomes_tag = match &new_biome_tag {
            Some(tag) => tag.clone(),
            None => existing.section_biome_container(sy),
        };
        sections.push(compound! {
            "Y" => sy as i8,
            "block_states" => chunk::block_container(&merged, indices),
            "biomes" => biomes_tag,
        });
    }

    existing_nbt.insert("DataVersion".into(), Tag::Int(opts.version.data_version()));
    existing_nbt.insert("xPos".into(), Tag::Int(chunk_x));
    existing_nbt.insert("yPos".into(), Tag::Int(min_y.div_euclid(16)));
    existing_nbt.insert("zPos".into(), Tag::Int(chunk_z));
    existing_nbt.insert("Status".into(), Tag::String("minecraft:full".into()));
    existing_nbt.insert("isLightOn".into(), Tag::from(false));
    existing_nbt.insert("sections".into(), Tag::List(List::compounds(sections)));
    // Drop stale heightmaps so Minecraft recomputes them on next load.
    existing_nbt.shift_remove("Heightmaps");
}

#[allow(clippy::too_many_arguments)]
fn shift_block_entities(
    existing_nbt: &mut Compound,
    chunk_x: i32,
    chunk_z: i32,
    min_y: i32,
    max_y: i32,
    old_surfaces: &[[i32; 16]; 16],
    delta_ys: &[[i32; 16]; 16],
    is_void: &[[bool; 16]; 16],
    opts: &MergeOptions,
) {
    let Some(Tag::List(list)) = existing_nbt.get_mut("block_entities") else {
        return;
    };
    let old_items = std::mem::take(&mut list.items);
    let mut kept = Vec::with_capacity(old_items.len());

    for item in old_items {
        let Tag::Compound(mut be) = item else {
            kept.push(item);
            continue;
        };
        let (Some(bx), Some(by), Some(bz)) = (
            be.get("x").and_then(Tag::as_i64),
            be.get("y").and_then(Tag::as_i64),
            be.get("z").and_then(Tag::as_i64),
        ) else {
            kept.push(Tag::Compound(be));
            continue;
        };
        let lx = bx as i32 - chunk_x * 16;
        let lz = bz as i32 - chunk_z * 16;
        let by = by as i32;

        if (0..16).contains(&lx) && (0..16).contains(&lz) {
            let old_sy = old_surfaces[lz as usize][lx as usize];
            if opts.merge_surface && by > old_sy {
                if opts.clear_man_made_above_ground || is_void[lz as usize][lx as usize] {
                    continue;
                }
                let new_y = by + delta_ys[lz as usize][lx as usize];
                if !(min_y..max_y).contains(&new_y) {
                    continue;
                }
                be.insert("y".into(), Tag::Int(new_y));
            }
        }
        kept.push(Tag::Compound(be));
    }

    list.items = kept;
}
