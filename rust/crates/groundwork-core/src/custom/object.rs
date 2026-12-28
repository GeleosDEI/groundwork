//! Custom object definitions and loaders for `.nbt`, `.schem`, `.schematic`, `.litematic`, `.bo2`, and `.bo3`.

use crate::custom::material::BlockSpec;
use groundwork_nbt::{Compound, Tag};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::io;
use std::path::Path;

/// Error returned while loading or parsing a [`CustomObject`].
#[derive(Debug)]
pub enum ObjectError {
    Io(io::Error),
    Nbt(groundwork_nbt::Error),
    Format(String),
    UnsupportedExtension(String),
}

impl fmt::Display for ObjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ObjectError::Io(e) => write!(f, "I/O error: {e}"),
            ObjectError::Nbt(e) => write!(f, "NBT parse error: {e}"),
            ObjectError::Format(m) => write!(f, "invalid custom object: {m}"),
            ObjectError::UnsupportedExtension(ext) => {
                write!(f, "unsupported custom object extension '{ext}'")
            }
        }
    }
}

impl std::error::Error for ObjectError {}

impl From<io::Error> for ObjectError {
    fn from(e: io::Error) -> Self {
        ObjectError::Io(e)
    }
}

impl From<groundwork_nbt::Error> for ObjectError {
    fn from(e: groundwork_nbt::Error) -> Self {
        ObjectError::Nbt(e)
    }
}

/// One non-air block inside a [`CustomObject`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectBlock {
    pub dx: i32,
    pub dy: i32,
    pub dz: i32,
    pub block: String,
}

/// Vertical placement anchor mode for a [`CustomObject`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ObjectPlacement {
    /// Place relative to the terrain surface height plus `height_offset`.
    #[default]
    RelativeToTerrain,
    /// Place at an absolute world Y level given by `height_offset`.
    FixedHeight,
}

/// Collision check mode used before placing a [`CustomObject`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CollideMode {
    /// Reject placement if any solid block in the object overlaps an existing solid block.
    #[default]
    SolidBlocks,
    /// Reject placement if any non-air block in the object overlaps an existing non-air block.
    AllBlocks,
    /// Disable collision checks and place unconditionally.
    None,
}

/// Rule controlling whether underground blocks of a [`CustomObject`] overwrite existing terrain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ReplaceUnderground {
    /// Always replace existing underground blocks.
    #[default]
    Always,
    /// Only replace existing underground blocks when the object block is solid.
    IfSolid,
    /// Never overwrite existing solid underground terrain.
    Never,
}

/// Controls the `persistent` property on leaf blocks inside a [`CustomObject`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum LeafDecayMode {
    /// Keep leaf block states exactly as exported from the source file.
    #[default]
    AsExported,
    /// Force `persistent=true` so leaves never decay.
    Persist,
    /// Force `persistent=false` so unsupported leaves decay naturally.
    Decay,
}

/// Controls how `waterlogged` properties are handled when placing a [`CustomObject`] underwater.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum WaterlogMode {
    /// Automatically waterlog compatible blocks when placed inside water.
    #[default]
    Managed,
    /// Keep `waterlogged` states exactly as exported from the source file.
    AsExported,
}

/// A placeable 3D structure (tree, rock, ruin, building) embedded directly in `.gwork` worlds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomObject {
    pub name: String,
    /// Bounding dimensions `[x, y (height), z]`.
    pub dimensions: [u32; 3],
    /// Origin offset `[x, y, z]` added to block coordinates prior to rotation and placement.
    pub offset: [i32; 3],
    pub blocks: Vec<ObjectBlock>,
    /// Relative selection weight when multiple objects share a layer.
    pub frequency: u32,
    pub random_rotation: bool,
    pub random_mirror: bool,
    pub place_on_land: bool,
    pub place_on_water: bool,
    pub extend_foundation: bool,
    /// Vertical placement anchor mode (relative to terrain or fixed Y level).
    pub placement: ObjectPlacement,
    /// Vertical offset (relative shift or absolute Y level depending on `placement`).
    pub height_offset: i32,
    /// Maximum random vertical variation (`±random_y_variation`) applied per placement.
    pub random_y_variation: u32,
    /// Allow spawning suspended in air (e.g. floating islands or clouds).
    pub place_on_air: bool,
    /// Allow spawning on the submerged floor beneath water.
    pub place_under_water: bool,
    /// Allow spawning on top of a lava surface.
    pub place_on_lava: bool,
    /// Allow spawning on the submerged floor beneath lava.
    pub place_under_lava: bool,
    /// Whether fluid blocks count as collisions during placement checks.
    pub collide_with_fluids: bool,
    /// Collision check strictness against existing world blocks.
    pub collide_mode: CollideMode,
    /// Rule for overwriting solid blocks below the surface.
    pub replace_underground: ReplaceUnderground,
    /// Policy for leaf `persistent` state on exported leaf blocks.
    pub leaf_decay: LeafDecayMode,
    /// Policy for `waterlogged` properties when placed in water.
    pub waterlogging: WaterlogMode,
    /// Optional block id (e.g. `"minecraft:sponge"`) that carves air instead of placing itself.
    pub replace_with_air: Option<String>,
}

impl Default for CustomObject {
    fn default() -> Self {
        CustomObject {
            name: String::new(),
            dimensions: [0, 0, 0],
            offset: [0, 0, 0],
            blocks: Vec::new(),
            frequency: 100,
            random_rotation: true,
            random_mirror: true,
            place_on_land: true,
            place_on_water: false,
            extend_foundation: false,
            placement: ObjectPlacement::RelativeToTerrain,
            height_offset: 0,
            random_y_variation: 0,
            place_on_air: false,
            place_under_water: false,
            place_on_lava: false,
            place_under_lava: false,
            collide_with_fluids: true,
            collide_mode: CollideMode::SolidBlocks,
            replace_underground: ReplaceUnderground::Always,
            leaf_decay: LeafDecayMode::AsExported,
            waterlogging: WaterlogMode::Managed,
            replace_with_air: None,
        }
    }
}

impl CustomObject {
    fn default_with_blocks(
        name: impl Into<String>,
        dimensions: [u32; 3],
        offset: [i32; 3],
        blocks: Vec<ObjectBlock>,
    ) -> Self {
        CustomObject {
            name: name.into(),
            dimensions,
            offset,
            blocks,
            ..CustomObject::default()
        }
    }

    /// Computes the bounding box of `blocks`, centers X and Z, and places the lowest block at `dy = 0`
    /// (matching WorldPainter's "Auto" offset button).
    pub fn auto_offset(&mut self) {
        let Some(first) = self.blocks.first() else {
            self.offset = [0, 0, 0];
            return;
        };
        let (mut min_x, mut max_x) = (first.dx, first.dx);
        let mut min_y = first.dy;
        let (mut min_z, mut max_z) = (first.dz, first.dz);
        for b in &self.blocks[1..] {
            min_x = min_x.min(b.dx);
            max_x = max_x.max(b.dx);
            min_y = min_y.min(b.dy);
            min_z = min_z.min(b.dz);
            max_z = max_z.max(b.dz);
        }
        let ox = -((min_x as i64 + max_x as i64) / 2) as i32;
        let oy = -min_y;
        let oz = -((min_z as i64 + max_z as i64) / 2) as i32;
        self.offset = [ox, oy, oz];
    }

    /// Resets the origin offset to `[0, 0, 0]`.
    pub fn zero_offset(&mut self) {
        self.offset = [0, 0, 0];
    }

    /// Loads a custom object from disk, dispatching by file extension
    /// (`.nbt`, `.schem`, `.schematic`, `.litematic`, `.bo2`, `.bo3`).
    pub fn load_file(path: impl AsRef<Path>) -> Result<Self, ObjectError> {
        let path = path.as_ref();
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("object")
            .to_owned();
        let bytes = std::fs::read(path)?;
        match ext.as_str() {
            "nbt" => Self::from_nbt_bytes(name, &bytes),
            "schem" => Self::from_schem_bytes(name, &bytes),
            "schematic" => Self::from_schematic_bytes(name, &bytes),
            "litematic" => Self::from_litematic_bytes(name, &bytes),
            "bo2" => Self::from_bo2_str(name, &String::from_utf8_lossy(&bytes)),
            "bo3" => Self::from_bo3_str(name, &String::from_utf8_lossy(&bytes)),
            other => Err(ObjectError::UnsupportedExtension(other.to_owned())),
        }
    }

    /// Parses a Minecraft Structure `.nbt` file (gzip, zlib, or uncompressed).
    pub fn from_nbt_bytes(name: impl Into<String>, bytes: &[u8]) -> Result<Self, ObjectError> {
        let (_, root) = groundwork_nbt::from_bytes(bytes)?;

        // Read palette (either `palette` or the first entry of `palettes`).
        let palette_list = root
            .get("palette")
            .and_then(Tag::as_list)
            .or_else(|| {
                root.get("palettes")
                    .and_then(Tag::as_list)
                    .and_then(|ps| ps.items.first())
                    .and_then(Tag::as_list)
            })
            .ok_or_else(|| ObjectError::Format("structure NBT missing 'palette'".into()))?;

        let mut palette = Vec::with_capacity(palette_list.items.len());
        for entry in &palette_list.items {
            let comp = entry
                .as_compound()
                .ok_or_else(|| ObjectError::Format("palette entry is not a compound".into()))?;
            let block_name = comp
                .get("Name")
                .and_then(Tag::as_str)
                .ok_or_else(|| ObjectError::Format("palette entry missing 'Name'".into()))?;
            let mut spec = BlockSpec::parse(block_name);
            if let Some(props) = comp.get("Properties").and_then(Tag::as_compound) {
                let mut pairs: Vec<(String, String)> = props
                    .iter()
                    .filter_map(|(k, v)| tag_as_prop_string(v).map(|val| (k.clone(), val)))
                    .collect();
                pairs.sort_by(|a, b| a.0.cmp(&b.0));
                spec.properties = pairs;
            }
            palette.push(spec);
        }

        let blocks_list = root
            .get("blocks")
            .and_then(Tag::as_list)
            .ok_or_else(|| ObjectError::Format("structure NBT missing 'blocks'".into()))?;

        let mut blocks = Vec::new();
        for item in &blocks_list.items {
            let comp = item
                .as_compound()
                .ok_or_else(|| ObjectError::Format("block entry is not a compound".into()))?;
            let state = comp
                .get("state")
                .and_then(Tag::as_i64)
                .ok_or_else(|| ObjectError::Format("block entry missing 'state'".into()))?
                as usize;
            let Some(spec) = palette.get(state) else {
                continue;
            };
            if is_air_block(&spec.name) {
                continue;
            }
            let pos = comp
                .get("pos")
                .and_then(Tag::as_list)
                .ok_or_else(|| ObjectError::Format("block entry missing 'pos'".into()))?;
            if pos.items.len() != 3 {
                return Err(ObjectError::Format("block 'pos' must have 3 coords".into()));
            }
            let dx = pos.items[0].as_i64().unwrap_or(0) as i32;
            let dy = pos.items[1].as_i64().unwrap_or(0) as i32;
            let dz = pos.items[2].as_i64().unwrap_or(0) as i32;
            blocks.push(ObjectBlock {
                dx,
                dy,
                dz,
                block: spec.to_string(),
            });
        }

        let dimensions = if let Some(size) = root.get("size").and_then(Tag::as_list) {
            if size.items.len() == 3 {
                [
                    size.items[0].as_i64().unwrap_or(0).max(0) as u32,
                    size.items[1].as_i64().unwrap_or(0).max(0) as u32,
                    size.items[2].as_i64().unwrap_or(0).max(0) as u32,
                ]
            } else {
                bounds_dimensions(&blocks)
            }
        } else {
            bounds_dimensions(&blocks)
        };

        let offset = [-(dimensions[0] as i32 / 2), 0, -(dimensions[2] as i32 / 2)];
        Ok(Self::default_with_blocks(name, dimensions, offset, blocks))
    }

    /// Parses a Sponge Schematic `.schem` file (v2 and v3).
    pub fn from_schem_bytes(name: impl Into<String>, bytes: &[u8]) -> Result<Self, ObjectError> {
        let (_, outer) = groundwork_nbt::from_bytes(bytes)?;
        // Sponge v3 nests all fields inside a root `Schematic` compound.
        let root: &Compound = outer
            .get("Schematic")
            .and_then(Tag::as_compound)
            .unwrap_or(&outer);

        let width = read_dim(root, "Width")?;
        let height = read_dim(root, "Height")?;
        let length = read_dim(root, "Length")?;

        // Locate palette + varint block data (v3 uses `Blocks.Palette`/`Blocks.Data`,
        // v2 stores `Palette`/`BlockData` directly on the root compound).
        let (palette_comp, data_bytes) = if let Some(blocks_comp) =
            root.get("Blocks").and_then(Tag::as_compound)
        {
            let p = blocks_comp
                .get("Palette")
                .and_then(Tag::as_compound)
                .ok_or_else(|| {
                    ObjectError::Format("Sponge v3 schematic missing 'Blocks.Palette'".into())
                })?;
            let d = match blocks_comp.get("Data") {
                Some(Tag::ByteArray(b)) => b,
                _ => {
                    return Err(ObjectError::Format(
                        "Sponge v3 schematic missing 'Blocks.Data'".into(),
                    ))
                }
            };
            (p, d)
        } else {
            let p = root
                .get("Palette")
                .and_then(Tag::as_compound)
                .ok_or_else(|| ObjectError::Format("Sponge schematic missing 'Palette'".into()))?;
            let d = match root.get("BlockData") {
                Some(Tag::ByteArray(b)) => b,
                _ => {
                    return Err(ObjectError::Format(
                        "Sponge schematic missing 'BlockData'".into(),
                    ))
                }
            };
            (p, d)
        };

        let mut reverse_palette: HashMap<u32, String> = HashMap::with_capacity(palette_comp.len());
        for (state, id_tag) in palette_comp {
            if let Some(id) = id_tag.as_i64() {
                if id >= 0 {
                    reverse_palette.insert(id as u32, BlockSpec::parse(state).to_string());
                }
            }
        }

        let offset = read_schem_offset(root, width, length);

        let total = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(length as usize);
        let raw_bytes: Vec<u8> = data_bytes.iter().map(|&b| b as u8).collect();
        let indices = decode_varints(&raw_bytes, total)?;

        let mut blocks = Vec::new();
        let (w, l) = (width as usize, length as usize);
        for (idx, state_id) in indices.into_iter().enumerate() {
            let Some(block_str) = reverse_palette.get(&state_id) else {
                continue;
            };
            if is_air_block(block_str) {
                continue;
            }
            let x = (idx % w) as i32;
            let z = ((idx / w) % l) as i32;
            let y = (idx / (w * l)) as i32;
            blocks.push(ObjectBlock {
                dx: x,
                dy: y,
                dz: z,
                block: block_str.clone(),
            });
        }

        Ok(Self::default_with_blocks(
            name,
            [width, height, length],
            offset,
            blocks,
        ))
    }

    /// Parses a legacy MCEdit `.schematic` NBT file and upgrades legacy block IDs to 1.21 states.
    pub fn from_schematic_bytes(
        name: impl Into<String>,
        bytes: &[u8],
    ) -> Result<Self, ObjectError> {
        let (_, root) = groundwork_nbt::from_bytes(bytes)?;
        let width = read_dim(&root, "Width")?;
        let height = read_dim(&root, "Height")?;
        let length = read_dim(&root, "Length")?;

        let raw_blocks = match root.get("Blocks") {
            Some(Tag::ByteArray(b)) => b,
            _ => {
                return Err(ObjectError::Format(
                    "MCEdit schematic missing 'Blocks' byte array".into(),
                ))
            }
        };
        let raw_data = match root.get("Data") {
            Some(Tag::ByteArray(b)) => Some(b),
            _ => None,
        };
        let add_blocks = match root.get("AddBlocks") {
            Some(Tag::ByteArray(b)) => Some(b),
            _ => None,
        };

        let offset = match (
            root.get("WEOffsetX").and_then(Tag::as_i64),
            root.get("WEOffsetY").and_then(Tag::as_i64),
            root.get("WEOffsetZ").and_then(Tag::as_i64),
        ) {
            (Some(ox), Some(oy), Some(oz)) => [ox as i32, oy as i32, oz as i32],
            _ => [-(width as i32 / 2), 0, -(length as i32 / 2)],
        };

        let (w, l) = (width as usize, length as usize);
        let total = w.saturating_mul(height as usize).saturating_mul(l);
        let count = total.min(raw_blocks.len());
        let mut blocks = Vec::new();
        for (i, &raw_block) in raw_blocks.iter().enumerate().take(count) {
            let low = raw_block as u8 as u16;
            let high = add_blocks
                .and_then(|ab| ab.get(i / 2))
                .map(|&b| {
                    let u = b as u8;
                    if i % 2 == 0 {
                        ((u >> 4) & 0x0F) as u16
                    } else {
                        (u & 0x0F) as u16
                    }
                })
                .unwrap_or(0);
            let id = low | (high << 8);
            if id == 0 {
                continue;
            }
            let data = raw_data
                .and_then(|d| d.get(i))
                .map(|&b| (b as u8) & 0x0F)
                .unwrap_or(0);
            let Some(block_str) = legacy_id_to_modern(id, data) else {
                continue;
            };
            let x = (i % w) as i32;
            let z = ((i / w) % l) as i32;
            let y = (i / (w * l)) as i32;
            blocks.push(ObjectBlock {
                dx: x,
                dy: y,
                dz: z,
                block: block_str,
            });
        }

        Ok(Self::default_with_blocks(
            name,
            [width, height, length],
            offset,
            blocks,
        ))
    }

    /// Parses a Litematica `.litematic` file (gzip-compressed NBT with one or more `Regions`).
    pub fn from_litematic_bytes(
        name: impl Into<String>,
        bytes: &[u8],
    ) -> Result<Self, ObjectError> {
        let (_, root) = groundwork_nbt::from_bytes(bytes)?;
        let regions = root
            .get("Regions")
            .and_then(Tag::as_compound)
            .ok_or_else(|| ObjectError::Format("litematic missing 'Regions' compound".into()))?;

        let mut blocks = Vec::new();

        for (region_name, region_tag) in regions {
            let region = region_tag.as_compound().ok_or_else(|| {
                ObjectError::Format(format!(
                    "litematic region '{region_name}' is not a compound"
                ))
            })?;

            let [px, py, pz] = read_xyz_compound(region, "Position")?;
            let [sx, sy, sz] = read_xyz_compound(region, "Size")?;
            if sx == 0 || sy == 0 || sz == 0 {
                continue;
            }

            let abs_w = sx.unsigned_abs() as usize;
            let abs_h = sy.unsigned_abs() as usize;
            let abs_l = sz.unsigned_abs() as usize;

            // Litematica stores BlockStates indexed 0..abs(size) from the minimum corner:
            // when a size component is negative, the region spans `pos + size + 1 ..= pos`.
            let origin_x = if sx >= 0 { px } else { px + sx + 1 };
            let origin_y = if sy >= 0 { py } else { py + sy + 1 };
            let origin_z = if sz >= 0 { pz } else { pz + sz + 1 };

            let palette_list = region
                .get("BlockStatePalette")
                .and_then(Tag::as_list)
                .ok_or_else(|| {
                    ObjectError::Format(format!(
                        "litematic region '{region_name}' missing 'BlockStatePalette'"
                    ))
                })?;

            let mut palette = Vec::with_capacity(palette_list.items.len());
            for entry in &palette_list.items {
                let comp = entry.as_compound().ok_or_else(|| {
                    ObjectError::Format("litematic palette entry is not a compound".into())
                })?;
                let block_name = comp.get("Name").and_then(Tag::as_str).ok_or_else(|| {
                    ObjectError::Format("litematic palette entry missing 'Name'".into())
                })?;
                let mut spec = BlockSpec::parse(block_name);
                if let Some(props) = comp.get("Properties").and_then(Tag::as_compound) {
                    let mut pairs: Vec<(String, String)> = props
                        .iter()
                        .filter_map(|(k, v)| tag_as_prop_string(v).map(|val| (k.clone(), val)))
                        .collect();
                    pairs.sort_by(|a, b| a.0.cmp(&b.0));
                    spec.properties = pairs;
                }
                palette.push(spec);
            }

            if palette.is_empty() {
                continue;
            }

            let longs = match region.get("BlockStates") {
                Some(Tag::LongArray(arr)) => arr,
                _ => {
                    return Err(ObjectError::Format(format!(
                        "litematic region '{region_name}' missing 'BlockStates' long array"
                    )))
                }
            };

            // Litematica tightly bit-packs palette indices across 64-bit longs (minimum 2 bits).
            let bits = (usize::BITS - palette.len().saturating_sub(1).leading_zeros()) as usize;
            let bits = bits.max(2);
            if bits >= 64 {
                return Err(ObjectError::Format(format!(
                    "litematic palette too large ({} entries)",
                    palette.len()
                )));
            }
            let mask: u64 = (1u64 << bits) - 1;

            let total = abs_w
                .checked_mul(abs_h)
                .and_then(|v| v.checked_mul(abs_l))
                .ok_or_else(|| ObjectError::Format("litematic region volume overflow".into()))?;
            let required_longs = total
                .checked_mul(bits)
                .ok_or_else(|| ObjectError::Format("litematic bit length overflow".into()))?
                .div_ceil(64);
            if longs.len() < required_longs {
                return Err(ObjectError::Format(format!(
                    "litematic region '{region_name}' BlockStates too short ({} longs, need {required_longs})",
                    longs.len()
                )));
            }

            for ly in 0..abs_h {
                for lz in 0..abs_l {
                    let row_base = (ly * abs_l + lz) * abs_w;
                    for lx in 0..abs_w {
                        let index = row_base + lx;
                        let bit_idx = index * bits;
                        let start_long = bit_idx / 64;
                        let start_bit = bit_idx % 64;
                        let end_long = (bit_idx + bits - 1) / 64;

                        let state_id = if start_long == end_long {
                            ((longs[start_long] as u64) >> start_bit) & mask
                        } else {
                            let lo = (longs[start_long] as u64) >> start_bit;
                            let hi = (longs[end_long] as u64) << (64 - start_bit);
                            (lo | hi) & mask
                        } as usize;

                        let Some(spec) = palette.get(state_id) else {
                            continue;
                        };
                        if is_air_block(&spec.name) {
                            continue;
                        }
                        blocks.push(ObjectBlock {
                            dx: origin_x + lx as i32,
                            dy: origin_y + ly as i32,
                            dz: origin_z + lz as i32,
                            block: spec.to_string(),
                        });
                    }
                }
            }
        }

        // Normalize minimum coordinate across all regions to (0, 0, 0).
        if let Some(first) = blocks.first() {
            let (mut min_x, mut min_y, mut min_z) = (first.dx, first.dy, first.dz);
            for b in &blocks[1..] {
                min_x = min_x.min(b.dx);
                min_y = min_y.min(b.dy);
                min_z = min_z.min(b.dz);
            }
            if min_x != 0 || min_y != 0 || min_z != 0 {
                for b in &mut blocks {
                    b.dx -= min_x;
                    b.dy -= min_y;
                    b.dz -= min_z;
                }
            }
        }

        let dimensions = bounds_dimensions(&blocks);
        let mut obj = Self::default_with_blocks(name, dimensions, [0, 0, 0], blocks);
        obj.auto_offset();
        Ok(obj)
    }

    /// Parses a TerrainControl `.bo2` text object (`[DATA]` lines: `x,z,y:blockId[.data]`).
    pub fn from_bo2_str(name: impl Into<String>, text: &str) -> Result<Self, ObjectError> {
        let mut in_data = false;
        let mut blocks = Vec::new();
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                in_data = line.eq_ignore_ascii_case("[DATA]");
                continue;
            }
            if !in_data {
                continue;
            }
            let Some((coords, mat_raw)) = line.split_once(':') else {
                continue;
            };
            let parts: Vec<&str> = coords.split(',').collect();
            if parts.len() != 3 {
                continue;
            }
            // BO2 stores horizontal coordinates first, vertical last: x,z,y.
            let (Ok(dx), Ok(dz), Ok(dy)) = (
                parts[0].trim().parse::<i32>(),
                parts[1].trim().parse::<i32>(),
                parts[2].trim().parse::<i32>(),
            ) else {
                continue;
            };
            // Strip optional BO2 branch syntax after `#`.
            let mat = mat_raw.split('#').next().unwrap_or("").trim();
            if let Some(block) = parse_legacy_or_modern_material(mat) {
                blocks.push(ObjectBlock { dx, dy, dz, block });
            }
        }
        let dimensions = bounds_dimensions(&blocks);
        Ok(Self::default_with_blocks(
            name,
            dimensions,
            [0, 0, 0],
            blocks,
        ))
    }

    /// Parses an OpenTerrainGenerator `.bo3` text object (`Block(x,y,z,MATERIAL)` lines).
    pub fn from_bo3_str(name: impl Into<String>, text: &str) -> Result<Self, ObjectError> {
        let mut blocks = Vec::new();
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
                continue;
            }
            let inner = if let Some(rest) = strip_prefix_ignore_ascii_case(line, "Block(") {
                rest.strip_suffix(')')
            } else if let Some(rest) = strip_prefix_ignore_ascii_case(line, "B(") {
                rest.strip_suffix(')')
            } else if let Some(rest) = strip_prefix_ignore_ascii_case(line, "RandomBlock(") {
                rest.strip_suffix(')')
            } else {
                None
            };
            let Some(args_str) = inner else {
                continue;
            };
            let args = split_respecting_brackets(args_str);
            if args.len() < 4 {
                continue;
            }
            let (Ok(dx), Ok(dy), Ok(dz)) = (
                args[0].trim().parse::<i32>(),
                args[1].trim().parse::<i32>(),
                args[2].trim().parse::<i32>(),
            ) else {
                continue;
            };
            let mat = args[3].trim();
            if let Some(block) = parse_legacy_or_modern_material(mat) {
                blocks.push(ObjectBlock { dx, dy, dz, block });
            }
        }
        let dimensions = bounds_dimensions(&blocks);
        Ok(Self::default_with_blocks(
            name,
            dimensions,
            [0, 0, 0],
            blocks,
        ))
    }

    /// Yields every block shifted by `self.offset`, optionally mirrored across X, and rotated
    /// clockwise by `quarter_turns` (90° steps around Y), with directional block states updated.
    pub fn rotated_blocks(
        &self,
        quarter_turns: u8,
        mirror_x: bool,
    ) -> Vec<(i32, i32, i32, BlockSpec)> {
        let turns = quarter_turns & 3;
        self.blocks
            .iter()
            .map(|b| {
                let mut dx = b.dx + self.offset[0];
                let dy = b.dy + self.offset[1];
                let dz = b.dz + self.offset[2];
                let mut spec = BlockSpec::parse(&b.block);

                if mirror_x {
                    dx = -dx;
                    spec = spec.mirror_x();
                }

                let (rx, rz) = match turns {
                    1 => (-dz, dx),
                    2 => (-dx, -dz),
                    3 => (dz, -dx),
                    _ => (dx, dz),
                };
                spec = spec.rotate_cw(turns);
                (rx, dy, rz, spec)
            })
            .collect()
    }
}

fn tag_as_prop_string(tag: &Tag) -> Option<String> {
    Some(match tag {
        Tag::String(s) => s.clone(),
        Tag::Byte(v) => v.to_string(),
        Tag::Short(v) => v.to_string(),
        Tag::Int(v) => v.to_string(),
        Tag::Long(v) => v.to_string(),
        Tag::Float(v) => v.to_string(),
        Tag::Double(v) => v.to_string(),
        _ => return None,
    })
}

fn read_dim(root: &Compound, key: &str) -> Result<u32, ObjectError> {
    let v = root
        .get(key)
        .and_then(Tag::as_i64)
        .ok_or_else(|| ObjectError::Format(format!("schematic missing '{key}'")))?;
    if v < 0 {
        return Err(ObjectError::Format(format!(
            "negative dimension '{key}'={v}"
        )));
    }
    Ok(v as u32)
}

fn read_xyz_compound(parent: &Compound, key: &str) -> Result<[i32; 3], ObjectError> {
    let comp = parent
        .get(key)
        .and_then(Tag::as_compound)
        .ok_or_else(|| ObjectError::Format(format!("litematic region missing '{key}'")))?;
    let x = comp
        .get("x")
        .and_then(Tag::as_i64)
        .ok_or_else(|| ObjectError::Format(format!("litematic '{key}' missing 'x'")))?
        as i32;
    let y = comp
        .get("y")
        .and_then(Tag::as_i64)
        .ok_or_else(|| ObjectError::Format(format!("litematic '{key}' missing 'y'")))?
        as i32;
    let z = comp
        .get("z")
        .and_then(Tag::as_i64)
        .ok_or_else(|| ObjectError::Format(format!("litematic '{key}' missing 'z'")))?
        as i32;
    Ok([x, y, z])
}

fn read_schem_offset(root: &Compound, width: u32, length: u32) -> [i32; 3] {
    if let Some(Tag::IntArray(arr)) = root.get("Offset") {
        if arr.len() == 3 {
            return [arr[0], arr[1], arr[2]];
        }
    }
    if let Some(meta) = root.get("Metadata").and_then(Tag::as_compound) {
        if let (Some(ox), Some(oy), Some(oz)) = (
            meta.get("WEOffsetX").and_then(Tag::as_i64),
            meta.get("WEOffsetY").and_then(Tag::as_i64),
            meta.get("WEOffsetZ").and_then(Tag::as_i64),
        ) {
            return [ox as i32, oy as i32, oz as i32];
        }
    }
    [-(width as i32 / 2), 0, -(length as i32 / 2)]
}

fn decode_varints(bytes: &[u8], expected: usize) -> Result<Vec<u32>, ObjectError> {
    let mut out = Vec::with_capacity(expected.min(1 << 20));
    let mut i = 0;
    while i < bytes.len() && out.len() < expected {
        let mut value = 0u32;
        let mut shift = 0u32;
        loop {
            if i >= bytes.len() {
                return Err(ObjectError::Format(
                    "truncated varint in schematic BlockData".into(),
                ));
            }
            let byte = bytes[i];
            i += 1;
            value |= ((byte & 0x7F) as u32) << shift;
            if byte & 0x80 == 0 {
                break;
            }
            shift += 7;
            if shift >= 35 {
                return Err(ObjectError::Format(
                    "varint overflow in schematic BlockData".into(),
                ));
            }
        }
        out.push(value);
    }
    Ok(out)
}

fn bounds_dimensions(blocks: &[ObjectBlock]) -> [u32; 3] {
    let Some(first) = blocks.first() else {
        return [0, 0, 0];
    };
    let (mut min_x, mut max_x) = (first.dx, first.dx);
    let (mut min_y, mut max_y) = (first.dy, first.dy);
    let (mut min_z, mut max_z) = (first.dz, first.dz);
    for b in &blocks[1..] {
        min_x = min_x.min(b.dx);
        max_x = max_x.max(b.dx);
        min_y = min_y.min(b.dy);
        max_y = max_y.max(b.dy);
        min_z = min_z.min(b.dz);
        max_z = max_z.max(b.dz);
    }
    [
        (max_x - min_x + 1) as u32,
        (max_y - min_y + 1) as u32,
        (max_z - min_z + 1) as u32,
    ]
}

fn is_air_block(name_or_state: &str) -> bool {
    let base = name_or_state
        .split('[')
        .next()
        .unwrap_or(name_or_state)
        .trim();
    matches!(
        base.strip_prefix("minecraft:").unwrap_or(base),
        "air" | "cave_air" | "void_air" | "structure_void"
    )
}

fn strip_prefix_ignore_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

fn split_respecting_brackets(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&s[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

/// Parses a BO2/BO3 material token: modern namespaced block states, numeric legacy
/// `id[.data]` / `id[:data]`, or legacy symbolic names like `LOG:1` / `LEAVES.2`.
fn parse_legacy_or_modern_material(raw: &str) -> Option<String> {
    let token = raw.trim();
    if token.is_empty() {
        return None;
    }

    // Modern namespaced block (e.g. `minecraft:oak_log[axis=y]`).
    if token.starts_with("minecraft:") || token.contains('[') {
        let spec = BlockSpec::parse(token);
        return (!is_air_block(&spec.name)).then(|| spec.to_string());
    }

    // Split optional `.data` or `:data` suffix for legacy materials.
    let (base, data) = if let Some((l, r)) = token.split_once('.') {
        (l.trim(), r.trim().parse::<u8>().unwrap_or(0))
    } else if let Some((l, r)) = token.split_once(':') {
        if let Ok(d) = r.trim().parse::<u8>() {
            (l.trim(), d)
        } else {
            // Non-numeric after ':' -> another namespace like `modid:block`.
            let spec = BlockSpec::parse(token);
            return (!is_air_block(&spec.name)).then(|| spec.to_string());
        }
    } else {
        (token, 0)
    };

    // Numeric legacy ID (e.g. `17`, `17.1`, `35:14`).
    if let Ok(id) = base.parse::<u16>() {
        return legacy_id_to_modern(id, data);
    }

    // Legacy symbolic name (e.g. `LOG`, `LEAVES`, `STAINED_CLAY`, `AIR`).
    if let Some(legacy_id) = legacy_name_to_id(base) {
        return legacy_id_to_modern(legacy_id, data);
    }

    // Otherwise treat as modern un-namespaced block name (lowercased).
    let lower = base.to_ascii_lowercase();
    if is_air_block(&lower) {
        return None;
    }
    Some(BlockSpec::parse(&lower).to_string())
}

fn legacy_name_to_id(name: &str) -> Option<u16> {
    Some(match name.to_ascii_uppercase().as_str() {
        "AIR" => 0,
        "STONE" => 1,
        "GRASS" => 2,
        "DIRT" => 3,
        "COBBLESTONE" => 4,
        "WOOD" | "PLANKS" => 5,
        "SAPLING" => 6,
        "BEDROCK" => 7,
        "WATER" | "STATIONARY_WATER" => 9,
        "LAVA" | "STATIONARY_LAVA" => 11,
        "SAND" => 12,
        "GRAVEL" => 13,
        "GOLD_ORE" => 14,
        "IRON_ORE" => 15,
        "COAL_ORE" => 16,
        "LOG" => 17,
        "LEAVES" => 18,
        "SPONGE" => 19,
        "GLASS" => 20,
        "LAPIS_ORE" => 21,
        "LAPIS_BLOCK" => 22,
        "SANDSTONE" => 24,
        "LONG_GRASS" | "TALLGRASS" => 31,
        "DEAD_BUSH" => 32,
        "WOOL" => 35,
        "YELLOW_FLOWER" => 37,
        "RED_ROSE" | "RED_FLOWER" => 38,
        "BROWN_MUSHROOM" => 39,
        "RED_MUSHROOM" => 40,
        "GOLD_BLOCK" => 41,
        "IRON_BLOCK" => 42,
        "DOUBLE_STEP" => 43,
        "STEP" | "STONE_SLAB" => 44,
        "BRICK" => 45,
        "TNT" => 46,
        "BOOKSHELF" => 47,
        "MOSSY_COBBLESTONE" => 48,
        "OBSIDIAN" => 49,
        "TORCH" => 50,
        "FIRE" => 51,
        "WOOD_STAIRS" => 53,
        "CHEST" => 54,
        "DIAMOND_ORE" => 56,
        "DIAMOND_BLOCK" => 57,
        "WORKBENCH" => 58,
        "CROPS" => 59,
        "SOIL" => 60,
        "FURNACE" => 61,
        "LADDER" => 65,
        "COBBLESTONE_STAIRS" => 67,
        "REDSTONE_ORE" => 73,
        "SNOW" => 78,
        "ICE" => 79,
        "SNOW_BLOCK" => 80,
        "CACTUS" => 81,
        "CLAY" => 82,
        "SUGAR_CANE_BLOCK" | "REEDS" => 83,
        "FENCE" => 85,
        "PUMPKIN" => 86,
        "NETHERRACK" => 87,
        "SOUL_SAND" => 88,
        "GLOWSTONE" => 89,
        "STAINED_GLASS" => 95,
        "SMOOTH_BRICK" | "STONEBRICK" => 98,
        "HUGE_MUSHROOM_1" => 99,
        "HUGE_MUSHROOM_2" => 100,
        "IRON_FENCE" => 101,
        "THIN_GLASS" => 102,
        "MELON_BLOCK" => 103,
        "VINE" => 106,
        "BRICK_STAIRS" => 108,
        "SMOOTH_STAIRS" => 109,
        "MYCEL" | "MYCELIUM" => 110,
        "WATER_LILY" => 111,
        "NETHER_BRICK" => 112,
        "NETHER_FENCE" => 113,
        "NETHER_BRICK_STAIRS" => 114,
        "ENDER_STONE" => 121,
        "EMERALD_ORE" => 129,
        "EMERALD_BLOCK" => 133,
        "SPRUCE_WOOD_STAIRS" => 134,
        "BIRCH_WOOD_STAIRS" => 135,
        "JUNGLE_WOOD_STAIRS" => 136,
        "COBBLE_WALL" => 139,
        "REDSTONE_BLOCK" => 152,
        "QUARTZ_ORE" => 153,
        "QUARTZ_BLOCK" => 155,
        "STAINED_CLAY" | "STAINED_HARDENED_CLAY" => 159,
        "STAINED_GLASS_PANE" => 160,
        "LEAVES_2" | "LEAVES2" => 161,
        "LOG_2" | "LOG2" => 162,
        "ACACIA_STAIRS" => 163,
        "DARK_OAK_STAIRS" => 164,
        "PRISMARINE" => 168,
        "SEA_LANTERN" => 169,
        "HAY_BLOCK" => 170,
        "HARD_CLAY" | "HARDENED_CLAY" => 172,
        "COAL_BLOCK" => 173,
        "PACKED_ICE" => 174,
        "DOUBLE_PLANT" => 175,
        "RED_SANDSTONE" => 179,
        "END_BRICKS" => 206,
        "GRASS_PATH" => 208,
        "MAGMA" => 213,
        "CONCRETE" => 251,
        "CONCRETE_POWDER" => 252,
        _ => return None,
    })
}

const COLOURS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

fn colour_block(data: u8, suffix: &str) -> String {
    format!("minecraft:{}_{suffix}", COLOURS[(data & 15) as usize])
}

/// Practical legacy block ID + metadata → Minecraft 1.21 block state table.
/// Returns `None` for air (ID 0).
fn legacy_id_to_modern(id: u16, data: u8) -> Option<String> {
    if id == 0 {
        return None;
    }
    let s: String = match id {
        1 => match data {
            1 => "minecraft:granite",
            2 => "minecraft:polished_granite",
            3 => "minecraft:diorite",
            4 => "minecraft:polished_diorite",
            5 => "minecraft:andesite",
            6 => "minecraft:polished_andesite",
            _ => "minecraft:stone",
        }
        .into(),
        2 => "minecraft:grass_block".into(),
        3 => match data {
            1 => "minecraft:coarse_dirt",
            2 => "minecraft:podzol",
            _ => "minecraft:dirt",
        }
        .into(),
        4 => "minecraft:cobblestone".into(),
        5 => match data {
            1 => "minecraft:spruce_planks",
            2 => "minecraft:birch_planks",
            3 => "minecraft:jungle_planks",
            4 => "minecraft:acacia_planks",
            5 => "minecraft:dark_oak_planks",
            _ => "minecraft:oak_planks",
        }
        .into(),
        6 => match data & 7 {
            1 => "minecraft:spruce_sapling",
            2 => "minecraft:birch_sapling",
            3 => "minecraft:jungle_sapling",
            4 => "minecraft:acacia_sapling",
            5 => "minecraft:dark_oak_sapling",
            _ => "minecraft:oak_sapling",
        }
        .into(),
        7 => "minecraft:bedrock".into(),
        8 | 9 => "minecraft:water".into(),
        10 | 11 => "minecraft:lava".into(),
        12 => if data == 1 {
            "minecraft:red_sand"
        } else {
            "minecraft:sand"
        }
        .into(),
        13 => "minecraft:gravel".into(),
        14 => "minecraft:gold_ore".into(),
        15 => "minecraft:iron_ore".into(),
        16 => "minecraft:coal_ore".into(),
        17 => {
            let wood = match data & 3 {
                1 => "spruce",
                2 => "birch",
                3 => "jungle",
                _ => "oak",
            };
            match data & 12 {
                4 => format!("minecraft:{wood}_log[axis=x]"),
                8 => format!("minecraft:{wood}_log[axis=z]"),
                12 => format!("minecraft:{wood}_wood"),
                _ => format!("minecraft:{wood}_log[axis=y]"),
            }
        }
        18 => {
            let wood = match data & 3 {
                1 => "spruce",
                2 => "birch",
                3 => "jungle",
                _ => "oak",
            };
            format!("minecraft:{wood}_leaves[persistent=true]")
        }
        19 => if data == 1 {
            "minecraft:wet_sponge"
        } else {
            "minecraft:sponge"
        }
        .into(),
        20 => "minecraft:glass".into(),
        21 => "minecraft:lapis_ore".into(),
        22 => "minecraft:lapis_block".into(),
        24 => match data {
            1 => "minecraft:chiseled_sandstone",
            2 => "minecraft:cut_sandstone",
            _ => "minecraft:sandstone",
        }
        .into(),
        31 => match data {
            0 => "minecraft:dead_bush",
            2 => "minecraft:fern",
            _ => "minecraft:short_grass",
        }
        .into(),
        32 => "minecraft:dead_bush".into(),
        35 => colour_block(data, "wool"),
        37 => "minecraft:dandelion".into(),
        38 => match data {
            1 => "minecraft:blue_orchid",
            2 => "minecraft:allium",
            3 => "minecraft:azure_bluet",
            4 => "minecraft:red_tulip",
            5 => "minecraft:orange_tulip",
            6 => "minecraft:white_tulip",
            7 => "minecraft:pink_tulip",
            8 => "minecraft:oxeye_daisy",
            _ => "minecraft:poppy",
        }
        .into(),
        39 => "minecraft:brown_mushroom".into(),
        40 => "minecraft:red_mushroom".into(),
        41 => "minecraft:gold_block".into(),
        42 => "minecraft:iron_block".into(),
        43 => match data & 7 {
            1 => "minecraft:sandstone",
            2 => "minecraft:oak_planks",
            3 => "minecraft:cobblestone",
            4 => "minecraft:bricks",
            5 => "minecraft:stone_bricks",
            6 => "minecraft:nether_bricks",
            7 => "minecraft:quartz_block",
            _ => "minecraft:smooth_stone",
        }
        .into(),
        44 => {
            let kind = match data & 7 {
                1 => "sandstone_slab",
                2 => "oak_slab",
                3 => "cobblestone_slab",
                4 => "brick_slab",
                5 => "stone_brick_slab",
                6 => "nether_brick_slab",
                7 => "quartz_slab",
                _ => "smooth_stone_slab",
            };
            let pos = if data & 8 != 0 { "top" } else { "bottom" };
            format!("minecraft:{kind}[type={pos}]")
        }
        45 => "minecraft:bricks".into(),
        46 => "minecraft:tnt".into(),
        47 => "minecraft:bookshelf".into(),
        48 => "minecraft:mossy_cobblestone".into(),
        49 => "minecraft:obsidian".into(),
        50 => "minecraft:torch".into(),
        51 => "minecraft:fire".into(),
        53 => legacy_stairs("oak_stairs", data),
        54 => "minecraft:chest".into(),
        56 => "minecraft:diamond_ore".into(),
        57 => "minecraft:diamond_block".into(),
        58 => "minecraft:crafting_table".into(),
        59 => format!("minecraft:wheat[age={}]", data & 7),
        60 => "minecraft:farmland".into(),
        61 | 62 => "minecraft:furnace".into(),
        65 => "minecraft:ladder".into(),
        67 => legacy_stairs("cobblestone_stairs", data),
        73 | 74 => "minecraft:redstone_ore".into(),
        78 => format!("minecraft:snow[layers={}]", (data & 7) + 1),
        79 => "minecraft:ice".into(),
        80 => "minecraft:snow_block".into(),
        81 => "minecraft:cactus".into(),
        82 => "minecraft:clay".into(),
        83 => "minecraft:sugar_cane".into(),
        85 => "minecraft:oak_fence".into(),
        86 => "minecraft:carved_pumpkin".into(),
        87 => "minecraft:netherrack".into(),
        88 => "minecraft:soul_sand".into(),
        89 => "minecraft:glowstone".into(),
        95 => colour_block(data, "stained_glass"),
        98 => match data {
            1 => "minecraft:mossy_stone_bricks",
            2 => "minecraft:cracked_stone_bricks",
            3 => "minecraft:chiseled_stone_bricks",
            _ => "minecraft:stone_bricks",
        }
        .into(),
        99 => "minecraft:brown_mushroom_block".into(),
        100 => "minecraft:red_mushroom_block".into(),
        101 => "minecraft:iron_bars".into(),
        102 => "minecraft:glass_pane".into(),
        103 => "minecraft:melon".into(),
        106 => "minecraft:vine".into(),
        108 => legacy_stairs("brick_stairs", data),
        109 => legacy_stairs("stone_brick_stairs", data),
        110 => "minecraft:mycelium".into(),
        111 => "minecraft:lily_pad".into(),
        112 => "minecraft:nether_bricks".into(),
        113 => "minecraft:nether_brick_fence".into(),
        114 => legacy_stairs("nether_brick_stairs", data),
        121 => "minecraft:end_stone".into(),
        129 => "minecraft:emerald_ore".into(),
        133 => "minecraft:emerald_block".into(),
        134 => legacy_stairs("spruce_stairs", data),
        135 => legacy_stairs("birch_stairs", data),
        136 => legacy_stairs("jungle_stairs", data),
        139 => if data == 1 {
            "minecraft:mossy_cobblestone_wall"
        } else {
            "minecraft:cobblestone_wall"
        }
        .into(),
        152 => "minecraft:redstone_block".into(),
        153 => "minecraft:nether_quartz_ore".into(),
        155 => match data {
            1 => "minecraft:chiseled_quartz_block",
            2 => "minecraft:quartz_pillar[axis=y]",
            3 => "minecraft:quartz_pillar[axis=x]",
            4 => "minecraft:quartz_pillar[axis=z]",
            _ => "minecraft:quartz_block",
        }
        .into(),
        159 => colour_block(data, "terracotta"),
        160 => colour_block(data, "stained_glass_pane"),
        161 => {
            let wood = if data & 1 == 1 { "dark_oak" } else { "acacia" };
            format!("minecraft:{wood}_leaves[persistent=true]")
        }
        162 => {
            let wood = if data & 1 == 1 { "dark_oak" } else { "acacia" };
            match data & 12 {
                4 => format!("minecraft:{wood}_log[axis=x]"),
                8 => format!("minecraft:{wood}_log[axis=z]"),
                12 => format!("minecraft:{wood}_wood"),
                _ => format!("minecraft:{wood}_log[axis=y]"),
            }
        }
        163 => legacy_stairs("acacia_stairs", data),
        164 => legacy_stairs("dark_oak_stairs", data),
        168 => match data {
            1 => "minecraft:prismarine_bricks",
            2 => "minecraft:dark_prismarine",
            _ => "minecraft:prismarine",
        }
        .into(),
        169 => "minecraft:sea_lantern".into(),
        170 => "minecraft:hay_block".into(),
        172 => "minecraft:terracotta".into(),
        173 => "minecraft:coal_block".into(),
        174 => "minecraft:packed_ice".into(),
        175 => match data & 7 {
            1 => "minecraft:lilac",
            2 => "minecraft:tall_grass",
            3 => "minecraft:large_fern",
            4 => "minecraft:rose_bush",
            5 => "minecraft:peony",
            _ => "minecraft:sunflower",
        }
        .into(),
        179 => match data {
            1 => "minecraft:chiseled_red_sandstone",
            2 => "minecraft:cut_red_sandstone",
            _ => "minecraft:red_sandstone",
        }
        .into(),
        206 => "minecraft:end_stone_bricks".into(),
        208 => "minecraft:dirt_path".into(),
        213 => "minecraft:magma_block".into(),
        251 => colour_block(data, "concrete"),
        252 => colour_block(data, "concrete_powder"),
        _ => "minecraft:stone".into(),
    };
    Some(s)
}

fn legacy_stairs(name: &str, data: u8) -> String {
    let facing = match data & 3 {
        0 => "east",
        1 => "west",
        2 => "south",
        _ => "north",
    };
    let half = if data & 4 != 0 { "top" } else { "bottom" };
    format!("minecraft:{name}[facing={facing},half={half}]")
}

#[cfg(test)]
mod tests {
    use super::*;
    use groundwork_nbt::{compound, to_bytes, Compression, List};

    #[test]
    fn parses_minecraft_structure_nbt() {
        let root = compound! {
            "size" => List::of(vec![Tag::Int(2), Tag::Int(2), Tag::Int(1)]).unwrap(),
            "palette" => List::compounds(vec![
                compound! { "Name" => "minecraft:air" },
                compound! {
                    "Name" => "minecraft:oak_log",
                    "Properties" => compound! { "axis" => "y" },
                },
                compound! { "Name" => "minecraft:structure_void" },
                compound! {
                    "Name" => "minecraft:oak_stairs",
                    "Properties" => compound! { "facing" => "north", "half" => "bottom" },
                },
            ]),
            "blocks" => List::compounds(vec![
                compound! {
                    "pos" => List::of(vec![Tag::Int(0), Tag::Int(0), Tag::Int(0)]).unwrap(),
                    "state" => 0i32,
                },
                compound! {
                    "pos" => List::of(vec![Tag::Int(0), Tag::Int(1), Tag::Int(0)]).unwrap(),
                    "state" => 1i32,
                },
                compound! {
                    "pos" => List::of(vec![Tag::Int(1), Tag::Int(0), Tag::Int(0)]).unwrap(),
                    "state" => 2i32,
                },
                compound! {
                    "pos" => List::of(vec![Tag::Int(1), Tag::Int(1), Tag::Int(0)]).unwrap(),
                    "state" => 3i32,
                },
            ]),
        };
        let bytes = to_bytes("", &root, Compression::Gzip).unwrap();
        let obj = CustomObject::from_nbt_bytes("mini_tree", &bytes).unwrap();
        assert_eq!(obj.name, "mini_tree");
        assert_eq!(obj.dimensions, [2, 2, 1]);
        assert_eq!(obj.blocks.len(), 2);
        assert_eq!(obj.blocks[0].block, "minecraft:oak_log[axis=y]");
        assert_eq!(
            obj.blocks[1].block,
            "minecraft:oak_stairs[facing=north,half=bottom]"
        );
    }

    #[test]
    fn parses_sponge_schem_v2_and_v3() {
        // Sponge v2 with varint palette ID >= 128 to exercise multi-byte LEB128 decoding.
        let v2 = compound! {
            "Width" => 2i16,
            "Height" => 1i16,
            "Length" => 1i16,
            "Palette" => compound! {
                "minecraft:air" => 0i32,
                "minecraft:oak_log[axis=x]" => 130i32,
            },
            // Block 0 = 0 (air), Block 1 = 130 -> varint [0x82, 0x01].
            "BlockData" => Tag::ByteArray(vec![0, 0x82u8 as i8, 0x01]),
            "Metadata" => compound! {
                "WEOffsetX" => -1i32,
                "WEOffsetY" => 0i32,
                "WEOffsetZ" => 0i32,
            },
        };
        let v2_bytes = to_bytes("Schematic", &v2, Compression::Gzip).unwrap();
        let obj2 = CustomObject::from_schem_bytes("v2_test", &v2_bytes).unwrap();
        assert_eq!(obj2.dimensions, [2, 1, 1]);
        assert_eq!(obj2.offset, [-1, 0, 0]);
        assert_eq!(obj2.blocks.len(), 1);
        assert_eq!(
            obj2.blocks[0],
            ObjectBlock {
                dx: 1,
                dy: 0,
                dz: 0,
                block: "minecraft:oak_log[axis=x]".into(),
            }
        );

        // Sponge v3 nested under root `Schematic` with `Blocks.Palette` / `Blocks.Data`.
        let v3 = compound! {
            "Schematic" => compound! {
                "Version" => 3i32,
                "Width" => 1i16,
                "Height" => 2i16,
                "Length" => 1i16,
                "Offset" => vec![0i32, -1, 0],
                "Blocks" => compound! {
                    "Palette" => compound! {
                        "minecraft:stone" => 0i32,
                        "minecraft:oak_leaves[persistent=true]" => 1i32,
                    },
                    "Data" => Tag::ByteArray(vec![0, 1]),
                },
            },
        };
        let v3_bytes = to_bytes("", &v3, Compression::Gzip).unwrap();
        let obj3 = CustomObject::from_schem_bytes("v3_test", &v3_bytes).unwrap();
        assert_eq!(obj3.dimensions, [1, 2, 1]);
        assert_eq!(obj3.offset, [0, -1, 0]);
        assert_eq!(obj3.blocks.len(), 2);
        assert_eq!(obj3.blocks[0].block, "minecraft:stone");
        assert_eq!(obj3.blocks[1].dy, 1);
        assert_eq!(
            obj3.blocks[1].block,
            "minecraft:oak_leaves[persistent=true]"
        );
    }

    #[test]
    fn parses_legacy_mcedit_schematic() {
        let root = compound! {
            "Width" => 2i16,
            "Height" => 2i16,
            "Length" => 1i16,
            // (0,0,0)=air, (1,0,0)=oak_log(17), (0,1,0)=spruce_leaves(18:1), (1,1,0)=red_wool(35:14)
            "Blocks" => Tag::ByteArray(vec![0, 17, 18, 35]),
            "Data" => Tag::ByteArray(vec![0, 0, 1, 14]),
        };
        let bytes = to_bytes("Schematic", &root, Compression::Gzip).unwrap();
        let obj = CustomObject::from_schematic_bytes("legacy", &bytes).unwrap();
        assert_eq!(obj.dimensions, [2, 2, 1]);
        assert_eq!(obj.blocks.len(), 3);
        assert_eq!(obj.blocks[0].block, "minecraft:oak_log[axis=y]");
        assert_eq!(
            obj.blocks[1].block,
            "minecraft:spruce_leaves[persistent=true]"
        );
        assert_eq!(obj.blocks[2].block, "minecraft:red_wool");
    }

    #[test]
    fn parses_bo2_and_bo3_text_formats() {
        let bo2 = r#"
[META]
version=2.0
spawnOnBlockType=2
[DATA]
# x,z,y:blockId.data
0,0,0:17.1
0,0,1:18.1
1,-2,3:35.4
0,0,2:0
"#;
        let obj2 = CustomObject::from_bo2_str("pine", bo2).unwrap();
        assert_eq!(obj2.blocks.len(), 3);
        assert_eq!(
            obj2.blocks[0],
            ObjectBlock {
                dx: 0,
                dy: 0,
                dz: 0,
                block: "minecraft:spruce_log[axis=y]".into(),
            }
        );
        assert_eq!(
            obj2.blocks[2],
            ObjectBlock {
                dx: 1,
                dy: 3,
                dz: -2,
                block: "minecraft:yellow_wool".into(),
            }
        );

        let bo3 = r#"
# OTG BO3 sample
Block(0,0,0,LOG:2)
Block(0,1,0,minecraft:birch_leaves[distance=1,persistent=true])
Block(1,0,0,AIR)
B(2,0,-1,minecraft:oak_stairs[facing=east,half=bottom])
"#;
        let obj3 = CustomObject::from_bo3_str("birch", bo3).unwrap();
        assert_eq!(obj3.blocks.len(), 3);
        assert_eq!(obj3.blocks[0].block, "minecraft:birch_log[axis=y]");
        assert_eq!(
            obj3.blocks[1].block,
            "minecraft:birch_leaves[distance=1,persistent=true]"
        );
        assert_eq!(
            obj3.blocks[2],
            ObjectBlock {
                dx: 2,
                dy: 0,
                dz: -1,
                block: "minecraft:oak_stairs[facing=east,half=bottom]".into(),
            }
        );
    }

    #[test]
    fn rotated_blocks_transforms_coords_and_states() {
        let obj = CustomObject::default_with_blocks(
            "bench",
            [3, 1, 1],
            [-1, 0, 0],
            vec![ObjectBlock {
                dx: 2,
                dy: 0,
                dz: 0,
                block: "minecraft:oak_stairs[facing=east,half=bottom]".into(),
            }],
        );
        // After offset: (1, 0, 0) facing east.
        let r0 = obj.rotated_blocks(0, false);
        assert_eq!((r0[0].0, r0[0].1, r0[0].2), (1, 0, 0));
        assert_eq!(r0[0].3.prop("facing"), Some("east"));

        // 90° CW: (1, 0, 0) -> (0, 0, 1), facing east -> south.
        let r1 = obj.rotated_blocks(1, false);
        assert_eq!((r1[0].0, r1[0].1, r1[0].2), (0, 0, 1));
        assert_eq!(r1[0].3.prop("facing"), Some("south"));

        // Mirror X: (1, 0, 0) -> (-1, 0, 0), facing east -> west.
        let rm = obj.rotated_blocks(0, true);
        assert_eq!((rm[0].0, rm[0].1, rm[0].2), (-1, 0, 0));
        assert_eq!(rm[0].3.prop("facing"), Some("west"));
    }

    #[test]
    fn load_file_dispatches_by_extension_and_rejects_unknown() {
        let dir = std::env::temp_dir().join(format!("groundwork-obj-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bo3_path = dir.join("sample_rock.bo3");
        std::fs::write(&bo3_path, "Block(0,0,0,minecraft:stone)\n").unwrap();
        let loaded = CustomObject::load_file(&bo3_path).unwrap();
        assert_eq!(loaded.name, "sample_rock");
        assert_eq!(loaded.blocks.len(), 1);

        let bad_path = dir.join("bad.txt");
        std::fs::write(&bad_path, "nope").unwrap();
        assert!(matches!(
            CustomObject::load_file(&bad_path),
            Err(ObjectError::UnsupportedExtension(ext)) if ext == "txt"
        ));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn auto_offset_and_zero_offset_behave_as_expected() {
        let mut obj = CustomObject {
            name: "pillar".into(),
            dimensions: [5, 3, 3],
            offset: [9, 9, 9],
            blocks: vec![
                ObjectBlock {
                    dx: 2,
                    dy: 4,
                    dz: -1,
                    block: "minecraft:stone".into(),
                },
                ObjectBlock {
                    dx: 6,
                    dy: 6,
                    dz: 1,
                    block: "minecraft:stone".into(),
                },
            ],
            ..CustomObject::default()
        };

        // X: -(2 + 6)/2 = -4; Y: -4; Z: -(-1 + 1)/2 = 0.
        obj.auto_offset();
        assert_eq!(obj.offset, [-4, -4, 0]);
        let shifted = obj.rotated_blocks(0, false);
        assert_eq!((shifted[0].0, shifted[0].1, shifted[0].2), (-2, 0, -1));
        assert_eq!((shifted[1].0, shifted[1].1, shifted[1].2), (2, 2, 1));

        obj.zero_offset();
        assert_eq!(obj.offset, [0, 0, 0]);

        // Empty object resets to [0, 0, 0].
        obj.blocks.clear();
        obj.offset = [3, 4, 5];
        obj.auto_offset();
        assert_eq!(obj.offset, [0, 0, 0]);
    }

    /// Helper that tightly packs palette indices into Litematica 64-bit longs across word boundaries.
    fn pack_litematic_states(indices: &[usize], bits: usize) -> Vec<i64> {
        let num_longs = (indices.len() * bits).div_ceil(64).max(1);
        let mut longs = vec![0u64; num_longs];
        let mask = (1u64 << bits) - 1;
        for (i, &val) in indices.iter().enumerate() {
            let bit_idx = i * bits;
            let start_long = bit_idx / 64;
            let start_bit = bit_idx % 64;
            let end_long = (bit_idx + bits - 1) / 64;
            let v = (val as u64) & mask;
            longs[start_long] |= v << start_bit;
            if end_long != start_long {
                longs[end_long] |= v >> (64 - start_bit);
            }
        }
        longs.into_iter().map(|v| v as i64).collect()
    }

    #[test]
    fn parses_litematic_2bit_positive_negative_and_multi_region() {
        // Region A: positive size (2, 2, 1) at Position (10, 5, 20), 2-bit palette (3 entries).
        // Linear index = (ly * abs_l + lz) * abs_w + lx:
        //   (0,0,0)=air(0), (1,0,0)=oak_log(1), (0,1,0)=cave_air(2), (1,1,0)=oak_stairs(3)
        let palette_a = List::compounds(vec![
            compound! { "Name" => "minecraft:air" },
            compound! {
                "Name" => "minecraft:oak_log",
                "Properties" => compound! { "axis" => "y" },
            },
            compound! { "Name" => "minecraft:cave_air" },
            compound! {
                "Name" => "minecraft:oak_stairs",
                "Properties" => compound! { "facing" => "east", "half" => "bottom" },
            },
        ]);
        let states_a = pack_litematic_states(&[0, 1, 2, 3], 2);
        let region_a = compound! {
            "Position" => compound! { "x" => 10i32, "y" => 5i32, "z" => 20i32 },
            "Size" => compound! { "x" => 2i32, "y" => 2i32, "z" => 1i32 },
            "BlockStatePalette" => palette_a,
            "BlockStates" => states_a,
        };

        // Region B: negative Size (-3, 1, -2) at Position (10, 5, 20).
        // Spans x = 10 + (-3) + 1 ..= 10 => 8..=10, y = 5, z = 20 + (-2) + 1 ..= 20 => 19..=20.
        // abs_w = 3, abs_h = 1, abs_l = 2 -> 6 blocks:
        //   lx=0,lz=0 -> world (8,5,19) = stone(1)
        //   lx=2,lz=1 -> world (10,5,20) = gold_block(2)
        let palette_b = List::compounds(vec![
            compound! { "Name" => "minecraft:air" },
            compound! { "Name" => "minecraft:stone" },
            compound! { "Name" => "minecraft:gold_block" },
        ]);
        // idx = (ly * 2 + lz) * 3 + lx: (0,0,0)=0, (2,0,1)=1*3+2=5
        let states_b = pack_litematic_states(&[1, 0, 0, 0, 0, 2], 2);
        let region_b = compound! {
            "Position" => compound! { "x" => 10i32, "y" => 5i32, "z" => 20i32 },
            "Size" => compound! { "x" => -3i32, "y" => 1i32, "z" => -2i32 },
            "BlockStatePalette" => palette_b,
            "BlockStates" => states_b,
        };

        let root = compound! {
            "Version" => 6i32,
            "Regions" => compound! {
                "Main" => region_a,
                "Extension" => region_b,
            },
        };
        let bytes = to_bytes("", &root, Compression::Gzip).unwrap();

        // Also test CustomObject::load_file dispatch for `.litematic`.
        let dir = std::env::temp_dir().join(format!("groundwork-lite-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("house.litematic");
        std::fs::write(&path, &bytes).unwrap();
        let obj = CustomObject::load_file(&path).unwrap();
        std::fs::remove_dir_all(&dir).ok();

        assert_eq!(obj.name, "house");
        // World positions before normalization:
        //   oak_log:    (11, 5, 20)
        //   oak_stairs: (11, 6, 20)
        //   stone:      ( 8, 5, 19)
        //   gold_block: (10, 5, 20)
        // Min corner across regions: (8, 5, 19); Max corner: (11, 6, 20) -> dims [4, 2, 2].
        assert_eq!(obj.dimensions, [4, 2, 2]);
        // auto_offset on [0..=3, 0..=1, 0..=1] -> [-(0+3)/2, 0, -(0+1)/2] = [-1, 0, 0].
        assert_eq!(obj.offset, [-1, 0, 0]);
        assert_eq!(obj.blocks.len(), 4);
        assert!(obj.blocks.contains(&ObjectBlock {
            dx: 0,
            dy: 0,
            dz: 0,
            block: "minecraft:stone".into(),
        }));
        assert!(obj.blocks.contains(&ObjectBlock {
            dx: 2,
            dy: 0,
            dz: 1,
            block: "minecraft:gold_block".into(),
        }));
        assert!(obj.blocks.contains(&ObjectBlock {
            dx: 3,
            dy: 0,
            dz: 1,
            block: "minecraft:oak_log[axis=y]".into(),
        }));
        assert!(obj.blocks.contains(&ObjectBlock {
            dx: 3,
            dy: 1,
            dz: 1,
            block: "minecraft:oak_stairs[facing=east,half=bottom]".into(),
        }));
    }

    #[test]
    fn parses_litematic_5bit_spanning_word_boundaries() {
        // 20-entry palette -> ceil(log2(20)) = 5 bits per entry.
        // 30 blocks -> 150 bits across 3 u64 longs; entries 12 (bits 60..65) and 25 (bits 125..130)
        // straddle 64-bit word boundaries.
        let mut palette_entries = vec![compound! { "Name" => "minecraft:air" }];
        for i in 1..20 {
            palette_entries.push(compound! {
                "Name" => format!("minecraft:stone_{i}"),
            });
        }
        let mut indices = vec![0usize; 30];
        indices[0] = 1;
        indices[12] = 19; // spans long 0 -> long 1
        indices[13] = 17; // starts at bit 1 of long 1
        indices[25] = 18; // spans long 1 -> long 2
        indices[29] = 15; // end of array

        let root = compound! {
            "Regions" => compound! {
                "SpanTest" => compound! {
                    "Position" => compound! { "x" => 0i32, "y" => 0i32, "z" => 0i32 },
                    "Size" => compound! { "x" => 5i32, "y" => 2i32, "z" => 3i32 },
                    "BlockStatePalette" => List::compounds(palette_entries),
                    "BlockStates" => pack_litematic_states(&indices, 5),
                },
            },
        };
        let bytes = to_bytes("", &root, Compression::Gzip).unwrap();
        let obj = CustomObject::from_litematic_bytes("span", &bytes).unwrap();

        assert_eq!(obj.blocks.len(), 5);
        // idx = (ly * 3 + lz) * 5 + lx
        // 0  -> (0, 0, 0) = stone_1
        // 12 -> ly=0, lz=2, lx=2 = stone_19
        // 13 -> ly=0, lz=2, lx=3 = stone_17
        // 25 -> ly=1, lz=2, lx=0 = stone_18
        // 29 -> ly=1, lz=2, lx=4 = stone_15
        assert!(obj.blocks.contains(&ObjectBlock {
            dx: 0,
            dy: 0,
            dz: 0,
            block: "minecraft:stone_1".into(),
        }));
        assert!(obj.blocks.contains(&ObjectBlock {
            dx: 2,
            dy: 0,
            dz: 2,
            block: "minecraft:stone_19".into(),
        }));
        assert!(obj.blocks.contains(&ObjectBlock {
            dx: 3,
            dy: 0,
            dz: 2,
            block: "minecraft:stone_17".into(),
        }));
        assert!(obj.blocks.contains(&ObjectBlock {
            dx: 0,
            dy: 1,
            dz: 2,
            block: "minecraft:stone_18".into(),
        }));
        assert!(obj.blocks.contains(&ObjectBlock {
            dx: 4,
            dy: 1,
            dz: 2,
            block: "minecraft:stone_15".into(),
        }));
    }
}
