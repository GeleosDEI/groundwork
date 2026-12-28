//! MCP tool definitions and their implementations.

use crate::args::{Args, MAX_AREA};
use crate::base64;
use groundwork_core::brush;
use groundwork_core::erosion::{self, ErosionOptions};
use groundwork_core::generate::{generate, GenerateOptions};
use groundwork_core::ops::{self, Falloff, Shape};
use groundwork_core::terrain::Fidelity;
use groundwork_core::{
    biomes, layers, render, Dimension, DimensionKind, Extent, GameMode, Terrain, World,
};
use groundwork_export::{
    ExportOptions, ImportOptions, McVersion, MergeOptions, Outside, ReadOnlyMode,
};
use serde_json::{json, Map, Value};
use std::path::PathBuf;

/// Undo snapshots share unchanged tiles, so each costs only what its edit
/// touched.
const MAX_UNDO: usize = 50;
/// 80×80 tiles: a 10,240-block square world.
const MAX_TILES: u64 = 6400;
const NO_WORLD: &str = "no world is open; use create_world, open_world or import_minecraft first";

#[derive(Default)]
pub struct Server {
    world: Option<World>,
    path: Option<PathBuf>,
    undo: Vec<World>,
    dirty: bool,
}

enum Output {
    Text(String),
    Image { png: Vec<u8>, text: String },
}

fn text(v: Value) -> Output {
    Output::Text(serde_json::to_string_pretty(&v).unwrap())
}

impl Server {
    pub fn call(&mut self, name: &str, arguments: &Value) -> Value {
        let args = Args(arguments);
        match self.dispatch(name, &args) {
            Ok(Output::Text(t)) => {
                json!({ "content": [{ "type": "text", "text": t }], "isError": false })
            }
            Ok(Output::Image { png, text }) => json!({
                "content": [
                    { "type": "image", "data": base64::encode(&png), "mimeType": "image/png" },
                    { "type": "text", "text": text },
                ],
                "isError": false,
            }),
            Err(message) => {
                json!({ "content": [{ "type": "text", "text": message }], "isError": true })
            }
        }
    }

    fn dispatch(&mut self, name: &str, a: &Args) -> Result<Output, String> {
        match name {
            "create_world" => self.create_world(a),
            "open_world" => self.open_world(a),
            "save_world" => self.save_world(a),
            "world_info" => self.world_info(),
            "list_terrains" => Ok(list_terrains()),
            "list_biomes" => Ok(list_biomes()),
            "list_layers" => Ok(list_layers()),
            "list_brushes" => Ok(list_brushes()),
            "get_column" => self.get_column(a),
            "raise_lower" => {
                let (shape, falloff, amount, filter) = (
                    a.shape()?,
                    a.falloff(Falloff::Smooth)?,
                    a.req_f32("amount")?,
                    a.filter()?,
                );
                self.edit(|d| {
                    Ok(format!(
                        "changed height of {} columns",
                        ops::raise_lower_filtered(d, &shape, falloff, amount, &filter)
                    ))
                })
            }
            "flatten" => {
                let (shape, falloff, height, filter) = (
                    a.shape()?,
                    a.falloff(Falloff::Constant)?,
                    a.f32("height")?,
                    a.filter()?,
                );
                self.edit(|d| {
                    Ok(format!(
                        "flattened {} columns",
                        ops::flatten_filtered(d, &shape, falloff, height, &filter)
                    ))
                })
            }
            "smooth" => {
                let (shape, falloff, filter) =
                    (a.shape()?, a.falloff(Falloff::Smooth)?, a.filter()?);
                let iterations = a.i32("iterations")?.unwrap_or(2).clamp(1, 20) as u32;
                self.edit(|d| {
                    Ok(format!(
                        "smoothed {} columns",
                        ops::smooth_filtered(d, &shape, falloff, iterations, &filter)
                    ))
                })
            }
            "erode" => self.erode(a),
            "paint_terrain" => {
                let (shape, falloff, filter) =
                    (a.shape()?, a.falloff(Falloff::Constant)?, a.filter()?);
                let terrain = find_terrain(a.req_str("terrain")?)?;
                self.edit(|d| {
                    Ok(format!(
                        "painted {} columns with {terrain}",
                        ops::paint_terrain_filtered(d, &shape, falloff, terrain, &filter)
                    ))
                })
            }
            "paint_layer" => self.paint_layer(a),
            "flood" => {
                let (x, y, level) = (a.req_i32("x")?, a.req_i32("y")?, a.req_i32("level")?);
                let lava = a.bool("lava")?.unwrap_or(false);
                self.edit(|d| {
                    let n = ops::flood(d, x, y, level, lava, 4_000_000)?;
                    Ok(if n == 0 {
                        format!("nothing to flood: the column at {x},{y} is not below level {level} or is already flooded to it")
                    } else {
                        format!("{} {n} columns", if level <= d.int_height_at(x, y).unwrap_or(level) { "drained" } else { "flooded" })
                    })
                })
            }
            "set_water_level" => {
                let (shape, level, filter) = (a.shape()?, a.req_i32("level")?, a.filter()?);
                let lava = a.bool("lava")?.unwrap_or(false);
                self.edit(|d| {
                    Ok(format!(
                        "set water level of {} columns to {level}",
                        ops::set_water_level_filtered(d, &shape, level, lava, &filter)
                    ))
                })
            }
            "add_tiles" => self.add_tiles(a),
            "set_spawn" => {
                let (x, y) = (a.req_i32("x")?, a.req_i32("y")?);
                let world = self.world.as_mut().ok_or(NO_WORLD)?;
                if !world
                    .dimension(DimensionKind::Overworld)
                    .unwrap()
                    .contains(x, y)
                {
                    return Err(format!("{x},{y} is outside the painted area"));
                }
                world.spawn = (x, y);
                self.dirty = true;
                Ok(Output::Text(format!("spawn set to {x},{y}")))
            }
            "set_world_settings" => self.set_world_settings(a),
            "render_preview" => self.render_preview(a),
            "export_minecraft" => self.export(a),
            "import_minecraft" => self.import_minecraft(a),
            "merge_minecraft" => self.merge_minecraft(a),
            "import_height_map" => self.import_height_map(a),
            "export_height_map" => {
                let path = PathBuf::from(a.req_str("path")?);
                let dim = self
                    .world
                    .as_ref()
                    .ok_or(NO_WORLD)?
                    .dimension(DimensionKind::Overworld)
                    .unwrap();
                let png = groundwork_core::heightmap::export_png(dim)?;
                std::fs::write(&path, png)
                    .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
                let e = dim.extent().unwrap();
                Ok(Output::Text(format!(
                    "wrote a {}×{} 16-bit height map to {}; black is y={}, white y={}; its top-left pixel is x={}, y={}",
                    e.width(),
                    e.height(),
                    path.display(),
                    dim.min_height,
                    dim.max_height - 1,
                    e.x0,
                    e.y0
                )))
            }
            "undo" => {
                let previous = self.undo.pop().ok_or("nothing to undo")?;
                self.world = Some(previous);
                self.dirty = true;
                Ok(Output::Text(format!(
                    "undone; {} more step(s) available",
                    self.undo.len()
                )))
            }
            _ => Err(format!("unknown tool {name:?}")),
        }
    }

    /// Runs an edit on the overworld, keeping an undo snapshot. A failed edit
    /// leaves the world unchanged.
    fn edit(
        &mut self,
        f: impl FnOnce(&mut Dimension) -> Result<String, String>,
    ) -> Result<Output, String> {
        let world = self.world.as_mut().ok_or(NO_WORLD)?;
        let snapshot = world.clone();
        let result = f(world
            .dimension_mut(DimensionKind::Overworld)
            .expect("worlds always have an overworld"));
        match result {
            Ok(message) => {
                if self.undo.len() == MAX_UNDO {
                    self.undo.remove(0);
                }
                self.undo.push(snapshot);
                self.dirty = true;
                Ok(Output::Text(message))
            }
            Err(e) => {
                *world = snapshot;
                Err(e)
            }
        }
    }

    fn check_unsaved(&self, a: &Args) -> Result<(), String> {
        if self.dirty && !a.bool("discard_unsaved")?.unwrap_or(false) {
            return Err("the open world has unsaved changes; save_world first or pass discard_unsaved: true".into());
        }
        Ok(())
    }

    fn create_world(&mut self, a: &Args) -> Result<Output, String> {
        self.check_unsaved(a)?;
        let d = GenerateOptions::default();
        let seed = a.u64("seed")?.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |t| t.as_nanos() as u64)
        });
        let opts = GenerateOptions {
            kind: DimensionKind::Overworld,
            width_tiles: positive(a.i32("width_tiles")?, d.width_tiles, "width_tiles")?,
            length_tiles: positive(a.i32("length_tiles")?, d.length_tiles, "length_tiles")?,
            min_height: a.i32("min_height")?.unwrap_or(d.min_height),
            max_height: a.i32("max_height")?.unwrap_or(d.max_height),
            base_height: a.f32("base_height")?.unwrap_or(d.base_height),
            water_level: a.i32("water_level")?.unwrap_or(d.water_level),
            hilliness: a.f32("hilliness")?.unwrap_or(d.hilliness).max(0.0),
            feature_size: a.f32("feature_size")?.unwrap_or(d.feature_size),
            terrain: match a.str("terrain")? {
                Some(t) => find_terrain(t)?,
                None => d.terrain,
            },
            beaches: a.bool("beaches")?.unwrap_or(d.beaches),
            seed,
        };
        let tiles = opts.width_tiles as u64 * opts.length_tiles as u64;
        if tiles > MAX_TILES {
            return Err(format!("{tiles} tiles requested; the limit is {MAX_TILES} (e.g. 80×80 tiles = 10240×10240 blocks)"));
        }
        let dim = generate(&opts)?;
        let extent = dim.extent().unwrap();
        let mut world = World::new(a.req_str("name")?, seed, dim);
        world.spawn = (0, 0);
        self.world = Some(world);
        self.path = None;
        self.undo.clear();
        self.dirty = true;
        Ok(text(json!({
            "created": a.req_str("name")?,
            "seed": (seed as i64).to_string(),
            "tiles": tiles,
            "extent": extent,
            "note": "not saved yet; use save_world to keep it",
        })))
    }

    fn open_world(&mut self, a: &Args) -> Result<Output, String> {
        self.check_unsaved(a)?;
        let path = PathBuf::from(a.req_str("path")?);
        let world = groundwork_core::io::load(&path)
            .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
        let name = world.name.clone();
        self.world = Some(world);
        self.path = Some(path);
        self.undo.clear();
        self.dirty = false;
        Ok(Output::Text(format!("opened {name:?}")))
    }

    fn save_world(&mut self, a: &Args) -> Result<Output, String> {
        let path = match a.str("path")? {
            Some(p) => PathBuf::from(p),
            None => self.path.clone().ok_or(
                "this world has not been saved before; pass a path (e.g. C:/maps/island.gwork)",
            )?,
        };
        let world = self.world.as_ref().ok_or(NO_WORLD)?;
        groundwork_core::io::save(world, &path)
            .map_err(|e| format!("cannot save to {}: {e}", path.display()))?;
        self.path = Some(path.clone());
        self.dirty = false;
        Ok(Output::Text(format!("saved to {}", path.display())))
    }

    fn world_info(&self) -> Result<Output, String> {
        let world = self.world.as_ref().ok_or(NO_WORLD)?;
        let dims: Vec<Value> = world
            .dimensions()
            .iter()
            .map(|d| {
                let (low, high) = d.tiles().fold((f32::MAX, f32::MIN), |(l, h), t| {
                    (l.min(t.lowest_height()), h.max(t.highest_height()))
                });
                json!({
                    "dimension": format!("{:?}", d.kind),
                    "tiles": d.tile_count(),
                    "extent": d.extent(),
                    "build_height": [d.min_height, d.max_height],
                    "terrain_height_range": [low, high],
                    "subsurface_block": d.subsurface_block,
                })
            })
            .collect();
        Ok(text(json!({
            "name": world.name,
            "seed": (world.seed as i64).to_string(),
            "spawn": world.spawn,
            "game_mode": format!("{:?}", world.game_mode),
            "allow_cheats": world.allow_cheats,
            "map_features": world.map_features,
            "smooth_snow": world.smooth_snow,
            "file": self.path.as_ref().map(|p| p.display().to_string()),
            "imported_from": world.imported_from.as_ref().map(|p| p.display().to_string()),
            "unsaved_changes": self.dirty,
            "undo_steps": self.undo.len(),
            "dimensions": dims,
        })))
    }

    fn get_column(&self, a: &Args) -> Result<Output, String> {
        let (x, y) = (a.req_i32("x")?, a.req_i32("y")?);
        let dim = self
            .world
            .as_ref()
            .ok_or(NO_WORLD)?
            .dimension(DimensionKind::Overworld)
            .unwrap();
        let height = dim
            .height_at(x, y)
            .ok_or_else(|| format!("{x},{y} is outside the painted area"))?;
        let terrain = dim.terrain_at(x, y).unwrap();
        let mut layer_values = Map::new();
        for layer in layers::ALL {
            layer_values.insert(layer.id.into(), json!(dim.layer_value_at(layer, x, y)));
        }
        let biome = dim.layer_value_at(layers::BIOME, x, y).unwrap();
        Ok(text(json!({
            "x": x,
            "y": y,
            "height": height,
            "block_height": dim.int_height_at(x, y),
            "water_level": dim.water_level_at(x, y),
            "slope": dim.slope_at(x, y),
            "terrain": terrain.info().id,
            "layers": layer_values,
            "biome": render::column_biome(dim, x, y).and_then(biomes::modern_id),
            "biome_painted": biome != biomes::BIOME_AUTO,
        })))
    }

    fn erode(&mut self, a: &Args) -> Result<Output, String> {
        let strength = a.f32("strength")?.unwrap_or(1.0);
        if !(0.01..=8.0).contains(&strength) {
            return Err("strength must be between 0.01 and 8 raindrops per column".into());
        }
        let filter = a.filter()?;
        // No area means the whole map. An unfiltered plain rectangle uses
        // windowed erosion like the whole map; brushes and filtered areas go
        // through erode_shape_filtered so falloff and filter constraints apply.
        let rect = ["x0", "y0", "x1", "y1"].iter().any(|k| a.has(k));
        let area = if [
            "x",
            "y",
            "x0",
            "y0",
            "x1",
            "y1",
            "brush",
            "brush_name",
            "brush_path",
        ]
        .iter()
        .any(|k| a.has(k))
        {
            let default = if rect {
                Falloff::Constant
            } else {
                Falloff::Smooth
            };
            Some((a.shape()?, a.falloff(default)?))
        } else {
            None
        };
        // Each call rains differently unless a seed is given.
        let seed = a.u64("seed")?.unwrap_or(self.undo.len() as u64);
        let started = std::time::Instant::now();
        self.edit(|d| {
            let opts = ErosionOptions {
                droplets: strength,
                seed: d.seed ^ seed,
                threads: None,
            };
            let changed = match area {
                None if filter.is_empty() => erosion::erode(d, None, &opts),
                None => match d.extent() {
                    None => 0,
                    Some(e) => {
                        let whole = Shape::Rect {
                            x0: e.x0,
                            y0: e.y0,
                            x1: e.x1,
                            y1: e.y1,
                        };
                        if whole.area() > MAX_AREA {
                            return Err(format!(
                                "filtered whole-map erosion area of {} columns exceeds limit {MAX_AREA}; specify a brush or rectangle",
                                whole.area()
                            ));
                        }
                        erosion::erode_shape_filtered(d, &whole, Falloff::Constant, &opts, &filter)
                    }
                },
                Some((Shape::Rect { x0, y0, x1, y1 }, Falloff::Constant)) if filter.is_empty() => {
                    erosion::erode(d, Some(Extent { x0, y0, x1, y1 }), &opts)
                }
                Some((shape, falloff)) => {
                    erosion::erode_shape_filtered(d, &shape, falloff, &opts, &filter)
                }
            };
            Ok(format!(
                "eroded {changed} columns in {:.1}s; use render_preview to see the result, or undo to revert",
                started.elapsed().as_secs_f32()
            ))
        })
    }

    fn paint_layer(&mut self, a: &Args) -> Result<Output, String> {
        let layer_id = a.req_str("layer")?;
        let layer = layers::find(layer_id)
            .ok_or_else(|| format!("unknown layer {layer_id:?}; see list_layers"))?;
        let value = if layer.id == layers::BIOME.id {
            let biome = a.str("biome")?.ok_or(
                "painting the Biome layer requires a biome (name, minecraft id or 'auto')",
            )?;
            biomes::find(biome)
                .ok_or_else(|| format!("unknown biome {biome:?}; see list_biomes"))?
        } else {
            let v = a.i32("value")?.unwrap_or(layer.size.max_value() as i32);
            u8::try_from(v)
                .ok()
                .filter(|v| *v <= layer.size.max_value())
                .ok_or_else(|| {
                    format!(
                        "{} values range from 0 to {}",
                        layer.id,
                        layer.size.max_value()
                    )
                })?
        };
        let (shape, falloff, filter) = (a.shape()?, a.falloff(Falloff::Constant)?, a.filter()?);
        self.edit(|d| {
            Ok(format!(
                "set {} to {value} on {} columns",
                layer.id,
                ops::paint_layer_filtered(d, &shape, falloff, layer, value, &filter)
            ))
        })
    }

    fn add_tiles(&mut self, a: &Args) -> Result<Output, String> {
        let (tx0, ty0, tx1, ty1) = (
            a.req_i32("tx0")?,
            a.req_i32("ty0")?,
            a.req_i32("tx1")?,
            a.req_i32("ty1")?,
        );
        let (tx0, tx1, ty0, ty1) = (tx0.min(tx1), tx0.max(tx1), ty0.min(ty1), ty0.max(ty1));
        let height = a.f32("height")?;
        let water = a.i32("water_level")?;
        let terrain = match a.str("terrain")? {
            Some(t) => find_terrain(t)?,
            None => Terrain::Grass,
        };
        let requested = (tx1 - tx0 + 1) as u64 * (ty1 - ty0 + 1) as u64;
        self.edit(|d| {
            if d.tile_count() as u64 + requested > MAX_TILES {
                return Err(format!("would exceed the limit of {MAX_TILES} tiles"));
            }
            let (min, height) = (d.min_height, height.unwrap_or(64.0));
            let water = water.unwrap_or(min);
            let mut added = 0;
            for ty in ty0..=ty1 {
                for tx in tx0..=tx1 {
                    if d.tile(tx, ty).is_some() {
                        continue;
                    }
                    let tile = d.ensure_tile(tx, ty);
                    for ly in 0..groundwork_core::TILE_SIZE {
                        for lx in 0..groundwork_core::TILE_SIZE {
                            tile.set_height(lx, ly, height);
                            tile.set_water_level(lx, ly, water);
                            tile.set_terrain(lx, ly, terrain);
                        }
                    }
                    added += 1;
                }
            }
            Ok(format!(
                "added {added} tiles; extent is now {:?}",
                d.extent().unwrap()
            ))
        })
    }

    fn set_world_settings(&mut self, a: &Args) -> Result<Output, String> {
        let world = self.world.as_mut().ok_or(NO_WORLD)?;
        if let Some(name) = a.str("name")? {
            world.name = name.to_owned();
        }
        if let Some(mode) = a.str("game_mode")? {
            world.game_mode =
                GameMode::parse(mode).ok_or_else(|| format!("unknown game mode {mode:?}"))?;
        }
        if let Some(v) = a.bool("allow_cheats")? {
            world.allow_cheats = v;
        }
        if let Some(v) = a.bool("map_features")? {
            world.map_features = v;
        }
        // Layered snow height interpolation for snowy/frosted columns on export.
        if let Some(v) = a.bool("smooth_snow")? {
            world.smooth_snow = v;
        }
        let dim = world.dimension_mut(DimensionKind::Overworld).unwrap();
        if let Some(block) = a.str("subsurface_block")? {
            dim.subsurface_block = if block.contains(':') {
                block.to_owned()
            } else {
                format!("minecraft:{block}")
            };
        }
        if let Some(depth) = a.i32("top_layer_depth")? {
            dim.top_layer_depth = depth.clamp(0, 64);
        }
        if let Some(bedrock) = a.bool("bedrock")? {
            dim.bedrock = bedrock;
        }
        if let Some(level) = a.i32("resources_level")? {
            dim.resources_level = level.clamp(0, 15) as u8;
        }
        if let Some(level) = a.i32("caverns_level")? {
            dim.caverns_level = level.clamp(0, 15) as u8;
        }
        self.dirty = true;
        self.world_info()
    }

    fn render_preview(&self, a: &Args) -> Result<Output, String> {
        let world = self.world.as_ref().ok_or(NO_WORLD)?;
        let dim = world.dimension(DimensionKind::Overworld).unwrap();
        let scale = a.i32("scale")?.unwrap_or(1).max(1) as u32;
        let max_size = a.i32("max_size")?.unwrap_or(512).clamp(64, 2048) as u32;
        let view = match a.str("view")?.unwrap_or("terrain") {
            "terrain" => render::View::Terrain,
            "biomes" => render::View::Biomes,
            other => return Err(format!("unknown view {other:?}; use terrain or biomes")),
        };
        let hide_water = a.bool("hide_water")?.unwrap_or(false);
        let custom = render::RenderCustom {
            terrains: &world.custom_terrains,
            layers: &world.custom_layers,
            hide_water,
        };
        let (image, scale) = render::render_view_custom(
            dim,
            scale,
            max_size,
            view,
            render::LayerOverlay::default_for_view(view),
            custom,
        )
        .ok_or("the world has no tiles")?;
        let extent = dim.extent().unwrap();
        let png = image
            .to_png()
            .map_err(|e| format!("PNG encoding failed: {e}"))?;
        let water_note = if hide_water {
            "Water is hidden (dry view), frost is white, void is black."
        } else {
            "Water is blue, frost is white, void is black."
        };
        Ok(Output::Image {
            png,
            text: format!(
                "{}×{} px, 1 px = {scale} block(s). Top-left pixel is x={}, y={}; x grows right (east), y grows down (south). \
                 {water_note}",
                image.width, image.height, extent.x0, extent.y0
            ),
        })
    }

    fn import_height_map(&mut self, a: &Args) -> Result<Output, String> {
        use groundwork_core::heightmap::{import, HeightImage, ImportOptions};
        let path = PathBuf::from(a.req_str("path")?);
        let image = HeightImage::load(&path)?;
        let scale = a.f32("scale")?.unwrap_or(1.0);
        if !(0.01..=64.0).contains(&scale) {
            return Err("scale must be between 0.01 and 64 blocks per pixel".into());
        }
        let (w, h) = (image.width as f32 * scale, image.height as f32 * scale);
        let tiles = ((w / 128.0).ceil() + 1.0) as u64 * ((h / 128.0).ceil() + 1.0) as u64;
        if tiles > MAX_TILES {
            return Err(format!("a {w}×{h} block import needs about {tiles} tiles; the limit is {MAX_TILES}; use a smaller scale"));
        }
        let terrain = match a.str("terrain")? {
            Some(t) => find_terrain(t)?,
            None => Terrain::Grass,
        };
        let new_world = a.bool("new_world")?.unwrap_or(self.world.is_none());
        if new_world {
            self.check_unsaved(a)?;
            let name = a.str("name")?.map(str::to_owned).unwrap_or_else(|| {
                path.file_stem()
                    .map_or("Imported".into(), |s| s.to_string_lossy().into_owned())
            });
            let seed = a.u64("seed")?.unwrap_or(0);
            self.world = Some(World::new(
                name,
                seed,
                Dimension::new(DimensionKind::Overworld, -64, 320, seed),
            ));
            self.path = None;
            self.undo.clear();
        }
        let dim_range = {
            let d = self
                .world
                .as_ref()
                .unwrap()
                .dimension(DimensionKind::Overworld)
                .unwrap();
            (d.min_height, d.max_height)
        };
        let options = ImportOptions {
            // Centred on the origin unless placed explicitly.
            x: a.i32("x")?.unwrap_or(-(w / 2.0) as i32),
            y: a.i32("y")?.unwrap_or(-(h / 2.0) as i32),
            scale,
            low: a.f32("low")?.unwrap_or(dim_range.0 as f32),
            high: a.f32("high")?.unwrap_or((dim_range.1 - 1) as f32),
            terrain,
            water_level: a.i32("water_level")?.unwrap_or(62),
        };
        let message = format!(
            "imported {}×{} pixels as {}×{} blocks at x={}, y={}, heights {}..{}",
            image.width,
            image.height,
            w as i32,
            h as i32,
            options.x,
            options.y,
            options.low,
            options.high
        );
        self.edit(|d| {
            let n = import(d, &image, &options);
            Ok(format!("{message} ({n} columns)"))
        })
    }

    fn export(&self, a: &Args) -> Result<Output, String> {
        let world = self.world.as_ref().ok_or(NO_WORLD)?;
        let path = PathBuf::from(a.req_str("path")?);
        let outside = match a.str("outside")?.unwrap_or("vanilla") {
            "vanilla" => Outside::Vanilla,
            "void" => Outside::Void,
            "ocean" => Outside::Ocean,
            other => {
                return Err(format!(
                    "unknown outside mode {other:?}; use vanilla, void or ocean"
                ))
            }
        };
        let version = match a.str("minecraft_version")? {
            None => McVersion::default(),
            Some(v) => McVersion::parse(v).ok_or_else(|| {
                format!("unsupported Minecraft version {v:?}; use 1.21.11 or 1.21.1")
            })?,
        };
        let options = ExportOptions {
            outside,
            overwrite: a.bool("overwrite")?.unwrap_or(false),
            version,
            threads: a.i32("threads")?.map(|t| t.max(1) as usize),
        };
        let started = std::time::Instant::now();
        let report = groundwork_export::export(world, &path, &options)
            .map_err(|e| format!("export failed: {e}"))?;
        Ok(text(json!({
            "exported_to": report.path.display().to_string(),
            "minecraft_version": version.name(),
            "chunks": report.chunks,
            "region_files": report.regions,
            "seconds": (started.elapsed().as_secs_f64() * 10.0).round() / 10.0,
            "warnings": report.warnings,
        })))
    }

    fn import_minecraft(&mut self, a: &Args) -> Result<Output, String> {
        self.check_unsaved(a)?;
        let path = PathBuf::from(a.req_str("path")?);
        let read_only = match a.str("read_only")?.unwrap_or("man_made") {
            "man_made" => ReadOnlyMode::ManMade,
            "man_made_above_ground" => ReadOnlyMode::ManMadeAboveGround,
            "all" => ReadOnlyMode::All,
            "none" => ReadOnlyMode::None,
            other => {
                return Err(format!(
                    "unknown read_only mode {other:?}; use man_made, man_made_above_ground, all or none"
                ))
            }
        };
        let options = ImportOptions {
            read_only,
            threads: optional_threads(a)?,
        };
        let (world, stats) = groundwork_export::import_minecraft(&path, &options)
            .map_err(|e| format!("import failed: {e}"))?;
        let world_name = world.name.clone();
        let imported_from = world
            .imported_from
            .as_ref()
            .map(|p| p.display().to_string());
        self.world = Some(world);
        self.path = None;
        self.undo.clear();
        self.dirty = false;
        Ok(text(json!({
            "chunks_imported": stats.chunks_imported,
            "tiles_created": stats.tiles_created,
            "read_only_chunks": stats.read_only_chunks,
            "warnings": stats.warnings,
            "world_name": world_name,
            "imported_from": imported_from,
        })))
    }

    fn merge_minecraft(&self, a: &Args) -> Result<Output, String> {
        let world = self.world.as_ref().ok_or(NO_WORLD)?;
        let path = match a.str("path")? {
            Some(p) => PathBuf::from(p),
            None => world.imported_from.clone().ok_or(
                "this world was not imported from a Minecraft save; pass path to the target save directory",
            )?,
        };
        let defaults = MergeOptions::default();
        let surface_depth = a.i32("surface_depth")?.unwrap_or(defaults.surface_depth);
        if !(1..=16).contains(&surface_depth) {
            return Err("surface_depth must be between 1 and 16".into());
        }
        let version = match a.str("minecraft_version")? {
            None => defaults.version,
            Some(v) => McVersion::parse(v).ok_or_else(|| {
                format!("unsupported Minecraft version {v:?}; use 1.21.11 or 1.21.1")
            })?,
        };
        let options = MergeOptions {
            replace_chunks: a.bool("replace_chunks")?.unwrap_or(defaults.replace_chunks),
            merge_surface: a.bool("merge_surface")?.unwrap_or(defaults.merge_surface),
            merge_underground: a
                .bool("merge_underground")?
                .unwrap_or(defaults.merge_underground),
            merge_biomes: a.bool("merge_biomes")?.unwrap_or(defaults.merge_biomes),
            clear_trees: a.bool("clear_trees")?.unwrap_or(defaults.clear_trees),
            clear_man_made_above_ground: a
                .bool("clear_man_made_above_ground")?
                .unwrap_or(defaults.clear_man_made_above_ground),
            surface_depth,
            backup: a.bool("backup")?.unwrap_or(defaults.backup),
            version,
            threads: optional_threads(a)?,
        };
        let stats = groundwork_export::merge_minecraft(world, &path, &options)
            .map_err(|e| format!("merge failed: {e}"))?;
        Ok(text(json!({
            "chunks_merged": stats.chunks_merged,
            "chunks_replaced": stats.chunks_replaced,
            "chunks_skipped_readonly": stats.chunks_skipped_readonly,
            "chunks_added": stats.chunks_added,
            "backup_dir": stats.backup_dir.as_ref().map(|p| p.display().to_string()),
            "warnings": stats.warnings,
        })))
    }
}

fn optional_threads(a: &Args) -> Result<Option<usize>, String> {
    match a.i32("threads")? {
        None => Ok(None),
        Some(n) if n >= 1 => Ok(Some(n as usize)),
        Some(_) => Err("threads must be at least 1".into()),
    }
}

fn positive(v: Option<i32>, default: u32, name: &str) -> Result<u32, String> {
    match v {
        None => Ok(default),
        Some(n) if n > 0 => Ok(n as u32),
        Some(_) => Err(format!("{name} must be at least 1")),
    }
}

fn find_terrain(name: &str) -> Result<Terrain, String> {
    Terrain::find(name).ok_or_else(|| format!("unknown terrain {name:?}; see list_terrains"))
}

fn list_terrains() -> Output {
    let rows: Vec<Value> = Terrain::all()
        .iter()
        .filter(|t| t.fidelity != Fidelity::Custom)
        .map(|t| {
            json!({
                "id": t.id,
                "name": t.name,
                "surface": t.top,
                "mixed": t.fidelity == Fidelity::Mixed,
            })
        })
        .collect();
    text(
        json!({ "terrains": rows, "note": "Custom 1–96 terrains exist but are not supported yet" }),
    )
}

fn list_biomes() -> Output {
    // Each Minecraft biome once, grouped; paint with the name or minecraft_id.
    let mut groups = serde_json::Map::new();
    for category in biomes::Category::ALL {
        let rows: Vec<Value> = biomes::catalogue()
            .iter()
            .filter(|e| e.category == category)
            .map(|e| json!({ "name": e.name, "minecraft_id": e.minecraft_id }))
            .collect();
        groups.insert(category.name().to_owned(), Value::Array(rows));
    }
    text(json!({
        "biomes": groups,
        "auto": "biome 'auto' lets the exporter choose from terrain, water depth, frost and forests",
    }))
}

fn list_layers() -> Output {
    let rows: Vec<Value> = layers::ALL
        .iter()
        .map(|l| json!({ "id": l.id, "description": l.description, "max_value": l.size.max_value(), "default": l.default }))
        .collect();
    text(json!({ "layers": rows }))
}

fn list_brushes_in_dir(dir: Option<&std::path::Path>) -> Value {
    let brushes = dir.map(brush::load_brushes_from_dir).unwrap_or_default();
    let rows: Vec<Value> = brushes
        .iter()
        .map(|b| {
            json!({
                "name": b.name,
                "width": b.width,
                "height": b.height,
                "path": b.path.as_ref().map(|p| p.display().to_string()),
            })
        })
        .collect();
    json!({
        "directory": dir.map(|d| d.display().to_string()),
        "brushes": rows,
    })
}

fn list_brushes() -> Output {
    let dir = brush::default_brushes_dir();
    text(list_brushes_in_dir(dir.as_deref()))
}

// ------------------------------------------------------------- schemas --

fn brush_properties() -> Map<String, Value> {
    let v = json!({
        "x": { "type": "integer", "description": "Brush centre, east-west block coordinate" },
        "y": { "type": "integer", "description": "Brush centre, north-south block coordinate (Minecraft z)" },
        "radius": { "type": "number", "minimum": 0, "description": "Brush radius in blocks (default 0 = one column)" },
        "brush": { "type": "string", "enum": ["circle", "square", "organic", "custom"], "description": "Brush shape (default circle); organic gives a ragged outline; custom uses a greyscale PNG via brush_name or brush_path" },
        "brush_name": { "type": "string", "description": "For brush 'custom': installed brush name from list_brushes" },
        "brush_path": { "type": "string", "description": "For brush 'custom': direct path to a greyscale PNG brush image" },
        "rotation": { "type": "number", "description": "For brush 'custom': clockwise rotation in degrees (default 0)" },
        "dry_land_only": { "type": "boolean", "description": "Only change columns above water (shorthand for only_on: 'dry_land')" },
        "above_y": { "type": "integer", "description": "Filter: only affect columns at or above this block height" },
        "below_y": { "type": "integer", "description": "Filter: only affect columns at or below this block height" },
        "above_slope": { "type": "number", "minimum": 0, "maximum": 89, "description": "Filter: only affect columns with slope at least this many degrees (0–89)" },
        "below_slope": { "type": "number", "minimum": 0, "maximum": 89, "description": "Filter: only affect columns with slope at most this many degrees (0–89)" },
        "only_on": { "type": "string", "description": "Filter: only affect matching columns ('dry_land', 'water', 'lava', 'layer:<name>', or a terrain from list_terrains)" },
        "except_on": { "type": "string", "description": "Filter: skip matching columns ('dry_land', 'water', 'lava', 'layer:<name>', or a terrain from list_terrains)" },
        "x0": { "type": "integer", "description": "Rectangle mode: first corner x (use instead of x/y/radius)" },
        "y0": { "type": "integer", "description": "Rectangle mode: first corner y" },
        "x1": { "type": "integer", "description": "Rectangle mode: opposite corner x (inclusive)" },
        "y1": { "type": "integer", "description": "Rectangle mode: opposite corner y (inclusive)" },
        "falloff": { "type": "string", "enum": ["constant", "linear", "smooth", "spike"], "description": "How the effect fades towards the edge" },
    });
    v.as_object().unwrap().clone()
}

fn tool(
    name: &str,
    title: &str,
    description: &str,
    mut properties: Map<String, Value>,
    extra: Value,
    required: &[&str],
    read_only: bool,
) -> Value {
    if let Value::Object(extra) = extra {
        properties.extend(extra);
    }
    json!({
        "name": name,
        "title": title,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required },
        "annotations": { "readOnlyHint": read_only, "destructiveHint": false, "openWorldHint": false },
    })
}

pub fn definitions() -> Vec<Value> {
    let none = Map::new;
    let discard = json!({ "discard_unsaved": { "type": "boolean", "description": "Discard unsaved changes to the currently open world" } });
    let mut create_props = none();
    create_props.extend(discard.as_object().unwrap().clone());
    vec![
        tool("create_world", "Create world",
            "Create a new world from a noise height map, replacing the open world. The area is centred on 0,0 and measured in 128-block tiles.",
            create_props,
            json!({
                "name": { "type": "string" },
                "width_tiles": { "type": "integer", "minimum": 1, "description": "East-west size in tiles (default 4 = 512 blocks)" },
                "length_tiles": { "type": "integer", "minimum": 1, "description": "North-south size in tiles (default 4)" },
                "seed": { "type": ["integer", "string"], "description": "World seed (default random)" },
                "base_height": { "type": "number", "description": "Average land height (default 64)" },
                "water_level": { "type": "integer", "description": "Sea level (default 62)" },
                "hilliness": { "type": "number", "minimum": 0, "description": "Max height deviation in blocks (default 20; 0 = flat)" },
                "feature_size": { "type": "number", "description": "Horizontal size of hills in blocks (default 200)" },
                "terrain": { "type": "string", "description": "Terrain for land (default GRASS; see list_terrains)" },
                "beaches": { "type": "boolean", "description": "Beach terrain around the water line (default true)" },
                "min_height": { "type": "integer", "description": "Bottom of the world (default -64)" },
                "max_height": { "type": "integer", "description": "Top of the world, exclusive (default 320)" },
            }),
            &["name"], false),
        tool("open_world", "Open world", "Open a world saved with save_world (.gwork). WorldPainter .world files are not supported yet.",
            none(), json!({ "path": { "type": "string" }, "discard_unsaved": discard["discard_unsaved"] }), &["path"], false),
        tool("save_world", "Save world", "Save the open world. Without a path, saves to where it was last saved or opened.",
            none(), json!({ "path": { "type": "string", "description": "File path, conventionally ending in .gwork" } }), &[], false),
        tool("world_info", "World info", "Name, seed, spawn, extent, height ranges and save state of the open world.", none(), json!({}), &[], true),
        tool("list_terrains", "List terrains", "Terrain types that can be painted.", none(), json!({}), &[], true),
        tool("list_biomes", "List biomes", "Biomes that can be painted with the Biome layer.", none(), json!({}), &[], true),
        tool("list_layers", "List layers", "Layers that can be painted with paint_layer.", none(), json!({}), &[], true),
        tool("list_brushes", "List brushes", "Installed custom greyscale bitmap brushes available for brush: 'custom'.", none(), json!({}), &[], true),
        tool("get_column", "Inspect column", "Height, water level, terrain, slope and layers of one column.",
            none(), json!({ "x": { "type": "integer" }, "y": { "type": "integer" } }), &["x", "y"], true),
        tool("raise_lower", "Raise or lower", "Raise (positive amount) or lower (negative) terrain under a brush. Default falloff: smooth.",
            brush_properties(), json!({ "amount": { "type": "number", "description": "Blocks at full brush strength" } }), &["amount"], false),
        tool("flatten", "Flatten", "Level terrain to a height (default: the height at the brush centre). Default falloff: constant.",
            brush_properties(), json!({ "height": { "type": "number" } }), &[], false),
        tool("smooth", "Smooth", "Smooth out bumps and sharp edges. Default falloff: smooth.",
            brush_properties(), json!({ "iterations": { "type": "integer", "minimum": 1, "maximum": 20, "description": "Strength (default 2)" } }), &[], false),
        tool("erode", "Erode",
            "Hydraulic erosion: rain runs downhill, cutting gullies and valleys into slopes and building fans and deltas at their feet. Makes noise or imported terrain look natural. With no area it erodes the whole map; give x0..y1 for a rectangle, or x/y/radius for a brush that fades out towards its edge. Land under water is left alone.",
            brush_properties(),
            json!({
                "strength": { "type": "number", "minimum": 0.01, "maximum": 8, "description": "Raindrops per column (default 1 = clearly weathered; 0.25 = light; 4 = heavy)" },
                "seed": { "type": ["integer", "string"], "description": "Fix the rain pattern (default: different on every call)" },
            }),
            &[], false),
        tool("paint_terrain", "Paint terrain", "Paint a terrain type (surface material). Partial falloff strength scatters the terrain.",
            brush_properties(), json!({ "terrain": { "type": "string", "description": "Terrain id or name, e.g. SAND, Bare Grass" } }), &["terrain"], false),
        tool("paint_layer", "Paint layer", "Paint a layer: Frost, Void, FloodWithLava, ReadOnly (value 1 to add, 0 to remove; ReadOnly protects chunks during merge_minecraft), Deciduous or Pine forest (value 0–15 sets tree density), Resources (ores; 8 is normal), Caverns (0–15 caves), or Biome (give biome).",
            brush_properties(),
            json!({
                "layer": { "type": "string", "enum": ["Frost", "Void", "FloodWithLava", "Biome", "Deciduous", "Pine", "Resources", "Caverns", "ReadOnly"] },
                "value": { "type": "integer", "minimum": 0, "description": "Layer value (default: on)" },
                "biome": { "type": "string", "description": "For the Biome layer: a name from list_biomes (e.g. Cherry Grove), a minecraft id, or 'auto'" },
            }),
            &["layer"], false),
        tool("flood", "Flood", "Fill the basin containing x,y with water (or lava) up to level, like a bucket fill. A level at or below the ground drains the connected water instead.",
            none(),
            json!({
                "x": { "type": "integer" }, "y": { "type": "integer" },
                "level": { "type": "integer", "description": "Y of the highest water block" },
                "lava": { "type": "boolean" },
            }),
            &["x", "y", "level"], false),
        tool("set_water_level", "Set water level", "Set the water level of every column under a brush, regardless of terrain (water only shows where terrain is lower).",
            brush_properties(), json!({ "level": { "type": "integer" }, "lava": { "type": "boolean" } }), &["level"], false),
        tool("add_tiles", "Add tiles", "Extend the world with flat 128×128 tiles in an inclusive range of tile coordinates (tile = floor(block / 128)). Existing tiles are kept.",
            none(),
            json!({
                "tx0": { "type": "integer" }, "ty0": { "type": "integer" }, "tx1": { "type": "integer" }, "ty1": { "type": "integer" },
                "height": { "type": "number", "description": "Land height (default 64)" },
                "water_level": { "type": "integer", "description": "Default: no water" },
                "terrain": { "type": "string" },
            }),
            &["tx0", "ty0", "tx1", "ty1"], false),
        tool("set_spawn", "Set spawn", "Set the player spawn point.", none(), json!({ "x": { "type": "integer" }, "y": { "type": "integer" } }), &["x", "y"], false),
        tool("set_world_settings", "World settings", "Change world name, game mode, cheats, structures, or the underground fill.",
            none(),
            json!({
                "name": { "type": "string" },
                "game_mode": { "type": "string", "enum": ["survival", "creative", "adventure", "spectator", "hardcore"] },
                "allow_cheats": { "type": "boolean" },
                "map_features": { "type": "boolean", "description": "Generate vanilla structures outside the painted area" },
                "smooth_snow": { "type": "boolean", "description": "Export multi-layer snow blocks (1–8 layers) from fractional terrain heights on snowy and frosted columns" },
                "subsurface_block": { "type": "string", "description": "Block below the top layer (default stone, with deepslate below y=0)" },
                "top_layer_depth": { "type": "integer", "description": "Minimum depth of the terrain material (default 3)" },
                "bedrock": { "type": "boolean", "description": "Bedrock floor at the bottom of the world" },
                "resources_level": { "type": "integer", "minimum": 0, "maximum": 15, "description": "Ores everywhere underground (8 = WorldPainter's normal; 0 = none)" },
                "caverns_level": { "type": "integer", "minimum": 0, "maximum": 15, "description": "Caverns everywhere underground (0 = none)" },
            }),
            &[], false),
        tool("render_preview", "Render preview", "Render a shaded top-down map of the world as a PNG image.",
            none(),
            json!({
                "scale": { "type": "integer", "minimum": 1, "description": "Blocks per pixel (raised automatically to fit max_size)" },
                "max_size": { "type": "integer", "minimum": 64, "maximum": 2048, "description": "Longest image side in pixels (default 512)" },
                "view": { "type": "string", "enum": ["terrain", "biomes"], "description": "Terrain colours (default) or biome colours" },
                "hide_water": { "type": "boolean", "description": "Hide water and lava to reveal submerged terrain (default false)" },
            }),
            &[], true),
        tool("export_minecraft", "Export to Minecraft",
            "Write a playable Minecraft Java Edition save (1.21.11 by default, or 1.21.1 for older 1.21 releases). Point path at a new folder, e.g. inside .minecraft/saves.",
            none(),
            json!({
                "path": { "type": "string", "description": "Save directory to create" },
                "outside": { "type": "string", "enum": ["vanilla", "void", "ocean"], "description": "What generates beyond the painted area: vanilla terrain (default), empty void, or endless ocean" },
                "overwrite": { "type": "boolean", "description": "Write into a folder that already holds a world" },
                "minecraft_version": { "type": "string", "enum": ["1.21.11", "1.21.1"], "description": "Save format (default 1.21.11)" },
                "threads": { "type": "integer", "minimum": 1, "description": "Worker threads (default: a quarter of the machine's threads, at most 6; more is faster but works the CPU harder)" },
            }),
            &["path"], false),
        tool("import_minecraft", "Import from Minecraft",
            "Import an existing Minecraft Java Edition 1.21 save directory (containing level.dat) into a Groundwork world, replacing the open world.",
            none(),
            json!({
                "path": { "type": "string", "description": "Existing Minecraft save directory containing level.dat" },
                "read_only": { "type": "string", "enum": ["man_made", "man_made_above_ground", "all", "none"], "description": "Which imported chunks to mark ReadOnly so merge_minecraft leaves them untouched (default: man_made)" },
                "threads": { "type": "integer", "minimum": 1, "description": "Worker threads (default: balanced)" },
                "discard_unsaved": discard["discard_unsaved"],
            }),
            &["path"], false),
        tool("merge_minecraft", "Merge into Minecraft",
            "Non-destructively merge edits from the open Groundwork world back into an existing Minecraft Java Edition 1.21 save, skipping chunks marked ReadOnly.",
            none(),
            json!({
                "path": { "type": "string", "description": "Target Minecraft save directory (defaults to the world's imported_from path)" },
                "replace_chunks": { "type": "boolean", "description": "Overwrite non-ReadOnly chunks completely instead of merging them (default false)" },
                "merge_surface": { "type": "boolean", "description": "Apply surface terrain, water, frost, and trees (default true)" },
                "merge_underground": { "type": "boolean", "description": "Overwrite underground blocks below the surface band (default false)" },
                "merge_biomes": { "type": "boolean", "description": "Update chunk biomes from Groundwork (default true)" },
                "clear_trees": { "type": "boolean", "description": "Remove existing above-ground trees and vegetation instead of shifting them (default false)" },
                "clear_man_made_above_ground": { "type": "boolean", "description": "Remove existing above-ground man-made blocks and block entities instead of shifting them (default false)" },
                "surface_depth": { "type": "integer", "minimum": 1, "maximum": 16, "description": "Depth in blocks below the surface treated as the surface transition band (1–16, default 3)" },
                "backup": { "type": "boolean", "description": "Back up level.dat and affected region files to a sibling directory before merging (default true)" },
                "minecraft_version": { "type": "string", "enum": ["1.21.11", "1.21.1"], "description": "Target Minecraft save format (default 1.21.11)" },
                "threads": { "type": "integer", "minimum": 1, "description": "Worker threads (default: balanced)" },
            }),
            &[], false),
        tool("import_height_map", "Import height map",
            "Set terrain heights from a greyscale PNG (8 or 16 bit; colour images use brightness). Black maps to low, white to high. Creates a new world from it when none is open (or new_world is true); otherwise it is applied to the open world, adding tiles where needed.",
            none(),
            json!({
                "path": { "type": "string" },
                "low": { "type": "number", "description": "Height for black (default: bottom of the world, -64)" },
                "high": { "type": "number", "description": "Height for white (default: top of the world, 319). For an 8-bit map of 0-255 levels, use low 0 and high 255" },
                "scale": { "type": "number", "description": "Blocks per pixel (default 1); above 1 upscales smoothly" },
                "x": { "type": "integer", "description": "World x of the top-left pixel (default: image centred on 0,0)" },
                "y": { "type": "integer", "description": "World y of the top-left pixel" },
                "water_level": { "type": "integer", "description": "Sea level for new tiles (default 62)" },
                "terrain": { "type": "string", "description": "Terrain for new tiles (default GRASS)" },
                "new_world": { "type": "boolean", "description": "Start a new world from the image" },
                "name": { "type": "string", "description": "Name for a new world (default: file name)" },
                "seed": { "type": ["integer", "string"] },
                "discard_unsaved": { "type": "boolean" },
            }),
            &["path"], false),
        tool("export_height_map", "Export height map",
            "Save the world's heights as a 16-bit greyscale PNG (black = bottom of the world, white = top). Import it back with the default low/high.",
            none(), json!({ "path": { "type": "string" } }), &["path"], true),
        tool("undo", "Undo", "Revert the last edit (up to 50 steps).", none(), json!({}), &[], false),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(server: &mut Server, name: &str, args: Value) -> Value {
        let r = server.call(name, &args);
        assert_eq!(
            r["isError"], false,
            "{name} failed: {}",
            r["content"][0]["text"]
        );
        r
    }

    fn err(server: &mut Server, name: &str, args: Value) -> String {
        let r = server.call(name, &args);
        assert_eq!(r["isError"], true, "{name} unexpectedly succeeded");
        r["content"][0]["text"].as_str().unwrap().to_owned()
    }

    #[test]
    fn full_workflow() {
        let mut s = Server::default();
        assert!(err(&mut s, "world_info", json!({})).contains("no world"));
        ok(
            &mut s,
            "create_world",
            json!({ "name": "Isle", "width_tiles": 2, "length_tiles": 2, "seed": 5, "hilliness": 0, "base_height": 70, "water_level": 0 }),
        );
        ok(
            &mut s,
            "flatten",
            json!({ "x": 0, "y": 0, "radius": 12, "height": 50 }),
        );
        let flood = ok(&mut s, "flood", json!({ "x": 0, "y": 0, "level": 60 }));
        assert!(flood["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("flooded"));
        ok(
            &mut s,
            "paint_terrain",
            json!({ "x0": 30, "y0": 30, "x1": 40, "y1": 40, "terrain": "sand" }),
        );
        ok(
            &mut s,
            "paint_layer",
            json!({ "x": 50, "y": 50, "radius": 5, "layer": "biome", "biome": "desert" }),
        );
        ok(
            &mut s,
            "paint_layer",
            json!({ "x": 0, "y": 0, "radius": 20, "layer": "Frost" }),
        );
        ok(
            &mut s,
            "raise_lower",
            json!({ "x": -60, "y": -60, "radius": 20, "amount": 30 }),
        );
        let column = ok(&mut s, "get_column", json!({ "x": 50, "y": 50 }));
        let column: Value =
            serde_json::from_str(column["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(column["biome"], "minecraft:desert");

        let preview = ok(&mut s, "render_preview", json!({ "max_size": 128 }));
        assert_eq!(preview["content"][0]["type"], "image");

        assert!(err(&mut s, "create_world", json!({ "name": "Other" })).contains("unsaved"));
        ok(&mut s, "undo", json!({}));
        let info = ok(&mut s, "world_info", json!({}));
        assert!(info["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("\"undo_steps\": 5"));

        let dir = std::env::temp_dir().join(format!("groundwork-mcp-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("isle.gwork");
        ok(&mut s, "save_world", json!({ "path": file }));
        ok(&mut s, "open_world", json!({ "path": file }));
        let export = ok(
            &mut s,
            "export_minecraft",
            json!({ "path": dir.join("save") }),
        );
        assert!(export["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("\"chunks\": 256"));
        assert!(dir.join("save").join("level.dat").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn erode_whole_map_and_brush() {
        let mut s = Server::default();
        ok(
            &mut s,
            "create_world",
            json!({ "name": "Hills", "width_tiles": 2, "length_tiles": 2, "seed": 3, "hilliness": 40 }),
        );
        let whole = ok(&mut s, "erode", json!({}));
        assert!(whole["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("eroded"));
        ok(
            &mut s,
            "erode",
            json!({ "x": 0, "y": 0, "radius": 30, "strength": 2 }),
        );
        ok(
            &mut s,
            "erode",
            json!({ "x0": -100, "y0": -100, "x1": 100, "y1": 100, "seed": 5 }),
        );
        assert_eq!(s.undo.len(), 3);
        assert!(err(&mut s, "erode", json!({ "strength": 100 })).contains("strength"));
    }

    #[test]
    fn rejects_bad_arguments() {
        let mut s = Server::default();
        ok(
            &mut s,
            "create_world",
            json!({ "name": "W", "width_tiles": 1, "length_tiles": 1 }),
        );
        assert!(err(
            &mut s,
            "paint_terrain",
            json!({ "x": 0, "y": 0, "terrain": "unobtainium" })
        )
        .contains("unknown terrain"));
        assert!(err(&mut s, "raise_lower", json!({ "x": 0, "y": 0 })).contains("amount"));
        assert!(err(&mut s, "flatten", json!({ "x": "zero", "y": 0 })).contains("number"));
        assert!(err(&mut s, "create_world", json!({ "name": "Big", "width_tiles": 100, "length_tiles": 100, "discard_unsaved": true })).contains("limit"));
        assert!(err(&mut s, "nonexistent", json!({})).contains("unknown tool"));
        // A failed flood must not leave an undo step behind.
        let before = s.undo.len();
        err(&mut s, "flood", json!({ "x": 9999, "y": 0, "level": 80 }));
        assert_eq!(s.undo.len(), before);
    }

    #[test]
    fn height_map_round_trip() {
        let mut s = Server::default();
        ok(
            &mut s,
            "create_world",
            json!({ "name": "Hills", "width_tiles": 2, "length_tiles": 2, "seed": 3 }),
        );
        let before: Value = serde_json::from_str(
            ok(&mut s, "get_column", json!({ "x": 40, "y": -30 }))["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        let file = std::env::temp_dir().join(format!("wp-mcp-heights-{}.png", std::process::id()));
        ok(&mut s, "export_height_map", json!({ "path": file }));
        // Into a new world, placed where the original was.
        ok(
            &mut s,
            "import_height_map",
            json!({ "path": file, "new_world": true, "discard_unsaved": true, "x": -128, "y": -128 }),
        );
        let after: Value = serde_json::from_str(
            ok(&mut s, "get_column", json!({ "x": 40, "y": -30 }))["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        std::fs::remove_file(&file).ok();
        let (a, b) = (
            before["height"].as_f64().unwrap(),
            after["height"].as_f64().unwrap(),
        );
        assert!((a - b).abs() < 0.01, "{a} vs {b}");
        let info = ok(&mut s, "world_info", json!({}));
        assert!(info["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("\"tiles\": 4"));
        assert!(err(
            &mut s,
            "import_height_map",
            json!({ "path": "no-such-file.png" })
        )
        .contains("cannot read"));
    }

    fn column(server: &mut Server, x: i32, y: i32) -> Value {
        let r = ok(server, "get_column", json!({ "x": x, "y": y }));
        serde_json::from_str(r["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    fn write_gray_png(path: &std::path::Path, width: u32, height: u32, grays: &[u8]) {
        let mut pixels = Vec::with_capacity(grays.len() * 4);
        for &g in grays {
            pixels.extend_from_slice(&[g, g, g, 255]);
        }
        let png = render::Image {
            width,
            height,
            pixels,
        }
        .to_png()
        .unwrap();
        std::fs::write(path, png).unwrap();
    }

    #[test]
    fn brush_filters_apply_across_all_brush_tools() {
        let mut s = Server::default();
        ok(
            &mut s,
            "create_world",
            json!({
                "name": "FilterTest",
                "width_tiles": 2,
                "length_tiles": 2,
                "seed": 11,
                "hilliness": 0,
                "base_height": 70,
                "water_level": 60,
                "beaches": false,
            }),
        );

        // Carve a submerged basin at (-40, 0) (height 50 < water_level 60).
        ok(
            &mut s,
            "flatten",
            json!({ "x0": -50, "y0": -10, "x1": -30, "y1": 10, "height": 50 }),
        );
        // raise_lower with dry_land_only must skip submerged columns and raise dry ones.
        ok(
            &mut s,
            "raise_lower",
            json!({
                "x0": -45, "y0": -5, "x1": -20, "y1": 5,
                "amount": 10,
                "falloff": "constant",
                "dry_land_only": true,
            }),
        );
        assert_eq!(column(&mut s, -40, 0)["block_height"], 50);
        assert_eq!(column(&mut s, -25, 0)["block_height"], 80);

        // flatten with above_y skips height-70 columns and flattens the raised height-80 plateau.
        ok(
            &mut s,
            "flatten",
            json!({
                "x0": -29, "y0": -5, "x1": -10, "y1": 5,
                "height": 75,
                "above_y": 78,
            }),
        );
        assert_eq!(column(&mut s, -25, 0)["block_height"], 75);
        assert_eq!(column(&mut s, -15, 0)["block_height"], 70);

        // Paint a strip of Sand and verify smooth + set_water_level honour only_on: "sand".
        ok(
            &mut s,
            "paint_terrain",
            json!({ "x0": 10, "y0": -5, "x1": 20, "y1": 5, "terrain": "sand" }),
        );
        ok(
            &mut s,
            "raise_lower",
            json!({ "x": 15, "y": 0, "radius": 0, "amount": 20, "falloff": "constant" }),
        );
        ok(
            &mut s,
            "raise_lower",
            json!({ "x": 35, "y": 0, "radius": 0, "amount": 20, "falloff": "constant" }),
        );
        ok(
            &mut s,
            "smooth",
            json!({
                "x0": 5, "y0": -5, "x1": 40, "y1": 5,
                "falloff": "constant",
                "iterations": 3,
                "only_on": "sand",
            }),
        );
        assert!(column(&mut s, 15, 0)["height"].as_f64().unwrap() < 90.0);
        assert!((column(&mut s, 35, 0)["height"].as_f64().unwrap() - 90.0).abs() < 1e-4);

        ok(
            &mut s,
            "set_water_level",
            json!({
                "x0": 5, "y0": -5, "x1": 40, "y1": 5,
                "level": 65,
                "only_on": "sand",
            }),
        );
        assert_eq!(column(&mut s, 15, 0)["water_level"], 65);
        assert_eq!(column(&mut s, 35, 0)["water_level"], 60);

        // paint_layer with below_y and paint_terrain with except_on: "layer:Frost" + above_slope.
        ok(
            &mut s,
            "paint_layer",
            json!({
                "x0": -45, "y0": -5, "x1": -20, "y1": 5,
                "layer": "Frost",
                "below_y": 60,
            }),
        );
        assert_eq!(column(&mut s, -40, 0)["layers"]["Frost"], 1);
        assert_eq!(column(&mut s, -25, 0)["layers"]["Frost"], 0);

        ok(
            &mut s,
            "paint_terrain",
            json!({
                "x0": -45, "y0": -5, "x1": -20, "y1": 5,
                "terrain": "gravel",
                "except_on": "layer:Frost",
            }),
        );
        assert_eq!(column(&mut s, -40, 0)["terrain"], "GRASS");
        assert_eq!(column(&mut s, -25, 0)["terrain"], "GRAVEL");

        // Steep slope next to the spike at (35, 0) has slope ~84° (> 30°); flat (45, 0) has slope 0°.
        ok(
            &mut s,
            "paint_terrain",
            json!({
                "x0": 30, "y0": -5, "x1": 50, "y1": 5,
                "terrain": "rock",
                "above_slope": 30,
            }),
        );
        assert_eq!(column(&mut s, 34, 0)["terrain"], "ROCK");
        assert_eq!(column(&mut s, 45, 0)["terrain"], "GRASS");

        // below_slope paints flat (45, 0) while leaving the steep slope at (34, 0) as ROCK.
        ok(
            &mut s,
            "paint_terrain",
            json!({
                "x0": 30, "y0": -5, "x1": 50, "y1": 5,
                "terrain": "dirt",
                "below_slope": 10,
            }),
        );
        assert_eq!(column(&mut s, 34, 0)["terrain"], "ROCK");
        assert_eq!(column(&mut s, 45, 0)["terrain"], "DIRT");

        // erode with an impossible height filter changes 0 columns (both rect and whole-map).
        let eroded_rect = ok(
            &mut s,
            "erode",
            json!({ "x0": -50, "y0": -50, "x1": 50, "y1": 50, "above_y": 200 }),
        );
        assert!(eroded_rect["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("eroded 0 columns"));
        let eroded_whole = ok(&mut s, "erode", json!({ "above_y": 200 }));
        assert!(eroded_whole["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("eroded 0 columns"));

        // dry_land_only + only_on conflict returns an error.
        assert!(err(
            &mut s,
            "raise_lower",
            json!({ "x": 0, "y": 0, "radius": 5, "amount": 5, "dry_land_only": true, "only_on": "grass" })
        )
        .contains("dry_land_only"));
    }

    #[test]
    fn custom_brush_tools_and_list_brushes() {
        let dir = std::env::temp_dir().join(format!(
            "groundwork-mcp-custom-brush-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // 2x2 horizontal gradient: left = 0 (black), right = 255 (white).
        let brush_file = dir.join("east_ramp.png");
        write_gray_png(&brush_file, 2, 2, &[0, 255, 0, 255]);

        // Verify list_brushes_in_dir payload shape.
        let listed = list_brushes_in_dir(Some(&dir));
        let rows = listed["brushes"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["name"], "east_ramp");
        assert_eq!(rows[0]["width"], 2);
        assert_eq!(rows[0]["height"], 2);
        assert!(rows[0]["path"].as_str().unwrap().ends_with("east_ramp.png"));

        // Verify MCP tool `list_brushes` succeeds and returns a JSON array under "brushes".
        let mut s = Server::default();
        let res = ok(&mut s, "list_brushes", json!({}));
        let parsed: Value =
            serde_json::from_str(res["content"][0]["text"].as_str().unwrap()).unwrap();
        assert!(parsed["brushes"].is_array());

        ok(
            &mut s,
            "create_world",
            json!({
                "name": "CustomBrushWorld",
                "width_tiles": 2,
                "length_tiles": 2,
                "seed": 1,
                "hilliness": 0,
                "base_height": 64,
                "water_level": 0,
            }),
        );

        // Unrotated (0°): East (+x) is white (1.0), West (-x) is black (0.0).
        ok(
            &mut s,
            "raise_lower",
            json!({
                "x": 0,
                "y": 0,
                "radius": 10,
                "brush": "custom",
                "brush_path": brush_file,
                "amount": 20,
            }),
        );
        let west_h = column(&mut s, -10, 0)["height"].as_f64().unwrap();
        let center_h = column(&mut s, 0, 0)["height"].as_f64().unwrap();
        let east_h = column(&mut s, 10, 0)["height"].as_f64().unwrap();
        assert!((west_h - 64.0).abs() < 0.01, "west={west_h}");
        assert!((center_h - 74.0).abs() < 0.01, "center={center_h}");
        assert!((east_h - 84.0).abs() < 0.01, "east={east_h}");

        // Rotated +90° clockwise around (50, 0): bright edge moves to South (+y).
        ok(
            &mut s,
            "raise_lower",
            json!({
                "x": 50,
                "y": 0,
                "radius": 10,
                "brush": "custom",
                "brush_path": brush_file,
                "rotation": 90,
                "amount": 20,
            }),
        );
        let north_h = column(&mut s, 50, -10)["height"].as_f64().unwrap();
        let south_h = column(&mut s, 50, 10)["height"].as_f64().unwrap();
        assert!((north_h - 64.0).abs() < 0.01, "north={north_h}");
        assert!((south_h - 84.0).abs() < 0.01, "south={south_h}");

        // Custom brush combined with a BrushFilter in paint_terrain.
        ok(
            &mut s,
            "paint_terrain",
            json!({
                "x": 0,
                "y": 0,
                "radius": 10,
                "brush": "custom",
                "brush_path": brush_file,
                "terrain": "sand",
                "above_y": 80,
            }),
        );
        assert_eq!(column(&mut s, 10, 0)["terrain"], "SAND");
        assert_eq!(column(&mut s, 0, 0)["terrain"], "GRASS");

        // Reject missing/conflicting custom brush arguments.
        assert!(err(
            &mut s,
            "raise_lower",
            json!({ "x": 0, "y": 0, "radius": 5, "brush": "custom", "amount": 5 })
        )
        .contains("brush_name"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_only_layer_awareness_and_painting() {
        // Verify schema lists ReadOnly in paint_layer's layer enum.
        let defs = definitions();
        let paint_layer_def = defs
            .iter()
            .find(|t| t["name"] == "paint_layer")
            .expect("paint_layer tool schema missing");
        let layer_enum = paint_layer_def["inputSchema"]["properties"]["layer"]["enum"]
            .as_array()
            .unwrap();
        assert!(layer_enum.iter().any(|v| v == "ReadOnly"));

        let mut s = Server::default();

        // list_layers includes ReadOnly with Bit bounds (0..=1).
        let listed = ok(&mut s, "list_layers", json!({}));
        let listed: Value =
            serde_json::from_str(listed["content"][0]["text"].as_str().unwrap()).unwrap();
        let ro_entry = listed["layers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["id"] == "ReadOnly")
            .expect("ReadOnly missing from list_layers");
        assert_eq!(ro_entry["max_value"], 1);
        assert_eq!(ro_entry["default"], 0);

        ok(
            &mut s,
            "create_world",
            json!({
                "name": "ReadOnlyTest",
                "width_tiles": 1,
                "length_tiles": 1,
                "seed": 7,
                "hilliness": 0,
                "base_height": 64,
                "water_level": 0,
            }),
        );

        // Newly created world reports imported_from: null.
        let info: Value = serde_json::from_str(
            ok(&mut s, "world_info", json!({}))["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert!(info["imported_from"].is_null());

        // Paint ReadOnly on a rectangle and inspect via get_column.
        ok(
            &mut s,
            "paint_layer",
            json!({ "x0": 0, "y0": 0, "x1": 15, "y1": 15, "layer": "ReadOnly" }),
        );
        assert_eq!(column(&mut s, 5, 5)["layers"]["ReadOnly"], 1);
        assert_eq!(column(&mut s, 20, 20)["layers"]["ReadOnly"], 0);

        // except_on: "layer:ReadOnly" skips protected columns.
        ok(
            &mut s,
            "paint_terrain",
            json!({
                "x0": 0, "y0": 0, "x1": 25, "y1": 25,
                "terrain": "sand",
                "except_on": "layer:ReadOnly",
            }),
        );
        assert_eq!(column(&mut s, 5, 5)["terrain"], "GRASS");
        assert_eq!(column(&mut s, 20, 20)["terrain"], "SAND");

        // only_on: "layer:ReadOnly" affects only protected columns.
        ok(
            &mut s,
            "paint_terrain",
            json!({
                "x0": 0, "y0": 0, "x1": 25, "y1": 25,
                "terrain": "rock",
                "only_on": "layer:ReadOnly",
            }),
        );
        assert_eq!(column(&mut s, 5, 5)["terrain"], "ROCK");
        assert_eq!(column(&mut s, 20, 20)["terrain"], "SAND");

        // Clear ReadOnly with value: 0.
        ok(
            &mut s,
            "paint_layer",
            json!({ "x0": 0, "y0": 0, "x1": 15, "y1": 15, "layer": "ReadOnly", "value": 0 }),
        );
        assert_eq!(column(&mut s, 5, 5)["layers"]["ReadOnly"], 0);
    }

    #[test]
    fn import_and_merge_minecraft_workflow() {
        let root = std::env::temp_dir().join(format!(
            "groundwork-mcp-import-merge-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let save_dir = root.join("test_save");

        let mut s = Server::default();
        ok(
            &mut s,
            "create_world",
            json!({
                "name": "MergeableWorld",
                "width_tiles": 1,
                "length_tiles": 1,
                "seed": 42,
                "hilliness": 0,
                "base_height": 64,
                "water_level": 0,
            }),
        );

        // merge_minecraft on a non-imported world without path fails clearly.
        assert!(err(&mut s, "merge_minecraft", json!({})).contains("path"));

        // Export a minimal 1-tile (64-chunk) Minecraft save.
        ok(
            &mut s,
            "export_minecraft",
            json!({ "path": save_dir, "threads": 1 }),
        );

        // Dirty open world blocks import_minecraft unless discard_unsaved is true.
        assert!(err(&mut s, "import_minecraft", json!({ "path": save_dir })).contains("unsaved"));

        // Invalid read_only and threads arguments are rejected.
        assert!(err(
            &mut s,
            "import_minecraft",
            json!({ "path": save_dir, "read_only": "bogus", "discard_unsaved": true })
        )
        .contains("read_only"));
        assert!(err(
            &mut s,
            "import_minecraft",
            json!({ "path": save_dir, "threads": 0, "discard_unsaved": true })
        )
        .contains("threads"));

        // Perform an edit first so we can verify import resets path/undo/dirty.
        ok(
            &mut s,
            "raise_lower",
            json!({ "x": 0, "y": 0, "radius": 4, "amount": 5 }),
        );
        assert!(!s.undo.is_empty());

        let imported = ok(
            &mut s,
            "import_minecraft",
            json!({
                "path": save_dir,
                "read_only": "none",
                "threads": 1,
                "discard_unsaved": true,
            }),
        );
        let imported: Value =
            serde_json::from_str(imported["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(imported["chunks_imported"], 64);
        assert_eq!(imported["tiles_created"], 1);
        assert_eq!(imported["read_only_chunks"], 0);
        assert_eq!(imported["world_name"], "MergeableWorld");
        assert_eq!(imported["imported_from"], save_dir.display().to_string());
        assert!(imported["warnings"].is_array());
        assert!(s.path.is_none());
        assert!(s.undo.is_empty());
        assert!(!s.dirty);

        // world_info reports imported_from and clean save/undo state.
        let info: Value = serde_json::from_str(
            ok(&mut s, "world_info", json!({}))["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(info["imported_from"], save_dir.display().to_string());
        assert!(info["file"].is_null());
        assert_eq!(info["unsaved_changes"], false);
        assert_eq!(info["undo_steps"], 0);

        // Protect chunk (0, 0) with ReadOnly and modify terrain elsewhere.
        ok(
            &mut s,
            "paint_layer",
            json!({ "x0": 0, "y0": 0, "x1": 15, "y1": 15, "layer": "ReadOnly" }),
        );
        ok(
            &mut s,
            "raise_lower",
            json!({ "x": 32, "y": 32, "radius": 6, "amount": 8 }),
        );

        // Invalid merge_minecraft options are rejected cleanly.
        assert!(
            err(&mut s, "merge_minecraft", json!({ "surface_depth": 0 })).contains("surface_depth")
        );
        assert!(
            err(&mut s, "merge_minecraft", json!({ "surface_depth": 17 }))
                .contains("surface_depth")
        );
        assert!(err(
            &mut s,
            "merge_minecraft",
            json!({ "minecraft_version": "1.12.2" })
        )
        .contains("unsupported Minecraft version"));
        assert!(err(&mut s, "merge_minecraft", json!({ "threads": 0 })).contains("threads"));

        // Merge back using default path (world.imported_from) with backup enabled.
        let merged = ok(
            &mut s,
            "merge_minecraft",
            json!({ "backup": true, "threads": 1 }),
        );
        let merged: Value =
            serde_json::from_str(merged["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(merged["chunks_skipped_readonly"], 1);
        assert_eq!(merged["chunks_merged"], 63);
        assert_eq!(merged["chunks_replaced"], 0);
        assert_eq!(merged["chunks_added"], 0);
        assert!(merged["warnings"].is_array());
        let backup_dir = PathBuf::from(merged["backup_dir"].as_str().expect("expected backup_dir"));
        assert!(backup_dir.is_dir());
        assert!(backup_dir.join("level.dat").exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn world_settings_smooth_snow() {
        // Schema advertises smooth_snow on set_world_settings.
        let defs = definitions();
        let settings_def = defs
            .iter()
            .find(|t| t["name"] == "set_world_settings")
            .expect("set_world_settings tool schema missing");
        assert_eq!(
            settings_def["inputSchema"]["properties"]["smooth_snow"]["type"],
            "boolean"
        );

        let mut s = Server::default();
        ok(
            &mut s,
            "create_world",
            json!({ "name": "Snowy", "width_tiles": 1, "length_tiles": 1 }),
        );
        let info: Value = serde_json::from_str(
            ok(&mut s, "world_info", json!({}))["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(info["smooth_snow"], false);

        // Toggle smooth_snow on and off and confirm world_info stays in sync.
        let updated: Value = serde_json::from_str(
            ok(&mut s, "set_world_settings", json!({ "smooth_snow": true }))["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(updated["smooth_snow"], true);

        let reverted: Value = serde_json::from_str(
            ok(
                &mut s,
                "set_world_settings",
                json!({ "smooth_snow": false }),
            )["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(reverted["smooth_snow"], false);
    }

    #[test]
    fn render_preview_supports_hide_water() {
        let defs = definitions();
        let preview_def = defs
            .iter()
            .find(|t| t["name"] == "render_preview")
            .expect("render_preview tool schema missing");
        assert_eq!(
            preview_def["inputSchema"]["properties"]["hide_water"]["type"],
            "boolean"
        );

        let mut s = Server::default();
        ok(
            &mut s,
            "create_world",
            json!({
                "name": "Flooded",
                "width_tiles": 1,
                "length_tiles": 1,
                "seed": 1,
                "hilliness": 0,
                "base_height": 48,
                "water_level": 62,
                "terrain": "sand",
                "beaches": false,
            }),
        );

        let wet = ok(&mut s, "render_preview", json!({ "max_size": 128 }));
        let dry = ok(
            &mut s,
            "render_preview",
            json!({ "max_size": 128, "hide_water": true }),
        );
        assert_eq!(wet["content"][0]["type"], "image");
        assert_eq!(dry["content"][0]["type"], "image");
        assert_ne!(
            wet["content"][0]["data"], dry["content"][0]["data"],
            "hide_water: true must render a different image than water-visible mode"
        );
        assert!(dry["content"][1]["text"]
            .as_str()
            .unwrap()
            .contains("Water is hidden"));
    }
}
