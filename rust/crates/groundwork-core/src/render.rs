//! Top-down preview rendering, the equivalent of `TileRenderer` with the
//! default colour scheme and hill shading.

use crate::custom::{CustomLayer, CustomTerrain};
use crate::dimension::Dimension;
use crate::layers::{self, DataSize, OverlayStyle};
use crate::terrain::Terrain;

pub struct Image {
    pub width: u32,
    pub height: u32,
    /// RGBA, row-major.
    pub pixels: Vec<u8>,
}

impl Image {
    pub fn to_png(&self) -> Result<Vec<u8>, png::EncodingError> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header()?.write_image_data(&self.pixels)?;
        Ok(out)
    }
}

/// Approximate map colour of a terrain's surface block.
pub fn terrain_colour(terrain: Terrain) -> [u8; 3] {
    let block = terrain.info().top.unwrap_or("minecraft:stone");
    match block.trim_start_matches("minecraft:") {
        "grass_block" => [0x5f, 0x9f, 0x35],
        "dirt" | "coarse_dirt" | "dirt_path" => [0x86, 0x60, 0x43],
        "podzol" => [0x5a, 0x3d, 0x1f],
        "mycelium" => [0x6f, 0x63, 0x69],
        "sand" => [0xdb, 0xd3, 0xa0],
        "red_sand" => [0xbe, 0x66, 0x21],
        "sandstone" => [0xd8, 0xcb, 0x9b],
        "red_sandstone" => [0xb5, 0x62, 0x1f],
        "gravel" => [0x83, 0x7f, 0x7e],
        "clay" => [0xa0, 0xa6, 0xb3],
        "stone" | "cobblestone" | "andesite" => [0x7d, 0x7d, 0x7d],
        "mossy_cobblestone" | "moss_block" => [0x59, 0x6d, 0x2d],
        "pale_moss_block" => [0x6b, 0x71, 0x5f],
        "granite" => [0x95, 0x67, 0x55],
        "diorite" | "calcite" => [0xbc, 0xbc, 0xbc],
        "deepslate" | "basalt" | "blackstone" => [0x4d, 0x4d, 0x50],
        "tuff" => [0x6c, 0x6d, 0x66],
        "water" => [0x3f, 0x76, 0xe4],
        "lava" | "magma_block" => [0xd9, 0x6a, 0x14],
        "snow_block" => [0xf0, 0xfb, 0xfb],
        "netherrack" | "crimson_nylium" => [0x72, 0x36, 0x32],
        "warped_nylium" => [0x2b, 0x72, 0x65],
        "soul_sand" | "soul_soil" => [0x51, 0x3e, 0x32],
        "obsidian" => [0x14, 0x12, 0x1e],
        "bedrock" => [0x55, 0x55, 0x55],
        "end_stone" => [0xdb, 0xde, 0x9e],
        "mud" => [0x3c, 0x39, 0x3d],
        "terracotta" => [0x98, 0x5e, 0x43],
        b if b.ends_with("_terracotta") => terracotta(b),
        _ => [0x7d, 0x7d, 0x7d],
    }
}

fn terracotta(block: &str) -> [u8; 3] {
    match block.trim_end_matches("_terracotta") {
        "white" => [0xd1, 0xb2, 0xa1],
        "orange" => [0xa1, 0x53, 0x25],
        "magenta" => [0x95, 0x57, 0x6c],
        "light_blue" => [0x71, 0x6c, 0x89],
        "yellow" => [0xba, 0x85, 0x23],
        "lime" => [0x67, 0x75, 0x34],
        "pink" => [0xa1, 0x4e, 0x4e],
        "gray" => [0x39, 0x29, 0x23],
        "light_gray" => [0x87, 0x6a, 0x61],
        "cyan" => [0x56, 0x5a, 0x5a],
        "purple" => [0x76, 0x46, 0x56],
        "blue" => [0x4a, 0x3b, 0x5b],
        "brown" => [0x4d, 0x33, 0x23],
        "green" => [0x4b, 0x52, 0x2a],
        "red" => [0x8e, 0x3c, 0x2e],
        _ => [0x25, 0x16, 0x10],
    }
}

/// Approximate map colour of a terrain, checking user-configured [`CustomTerrain`]
/// entries for `Terrain::Custom1..=Custom96` before falling back to [`terrain_colour`].
pub fn terrain_colour_custom(terrain: Terrain, custom_terrains: &[CustomTerrain]) -> [u8; 3] {
    if let Some(slot) = terrain.custom_slot() {
        if let Some(ct) = custom_terrains.iter().find(|t| t.slot == slot) {
            return ct.colour;
        }
    }
    terrain_colour(terrain)
}

/// Optional world-level custom terrain, custom layer, and display overrides
/// supplied to renderers.
#[derive(Debug, Clone, Copy, Default)]
pub struct RenderCustom<'a> {
    pub terrains: &'a [CustomTerrain],
    pub layers: &'a [CustomLayer],
    /// When true, renders submerged columns as dry ground (suppressing water/lava
    /// tinting, depth darkening, and ice-over-water) so the seabed stays visible.
    pub hide_water: bool,
}

/// Precomputed per-layer lookup entry avoiding per-pixel string allocations.
struct ActiveCustomLayer {
    key: String,
    size: DataSize,
    style: OverlayStyle,
}

/// What a rendered map shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    /// Terrain colours with water, snow and forests (WorldPainter's default).
    #[default]
    Terrain,
    /// Each column's biome, painted or automatic, with hill shading.
    Biomes,
}

/// Which non-surface layer overlays to composite on top of a rendered map view.
///
/// Painted underground and annotation layers (`Resources`, `Caverns`,
/// `ReadOnly`, and custom layers) have no direct surface block appearance.
/// Only per-column painted values (`value != layer.default`) are drawn, so
/// global export settings like `dim.resources_level` never tint unpainted
/// terrain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LayerOverlay {
    /// No extra layer overlays (plain terrain/surface features or biomes).
    None,
    /// All built-in overlay layers in [`layers::OVERLAY_LAYERS`] (`Resources`,
    /// `Caverns`, and `ReadOnly`).
    #[default]
    All,
    /// Only the painted `Resources` (Ores) layer (`1..=15`).
    Resources,
    /// Only the painted `Caverns` layer (`1..=15`).
    Caverns,
    /// Only the painted `ReadOnly` chunk-protection layer (`0` or `1`).
    ReadOnly,
    /// A specific built-in layer identified by [`layers::LayerDef::id`],
    /// rendered with its configured [`layers::OverlayStyle`].
    Layer(&'static str),
    /// Any arbitrary [`layers::LayerDef`] with an explicit
    /// [`layers::OverlayStyle`], allowing custom or user-defined layers to be
    /// rendered without modifying `groundwork-core`.
    Custom {
        layer: &'static layers::LayerDef,
        style: layers::OverlayStyle,
    },
}

impl LayerOverlay {
    /// Default overlay mode for a given [`View`]: [`LayerOverlay::All`] on
    /// [`View::Terrain`] so painted underground layers show up immediately in
    /// editors and previews, and [`LayerOverlay::None`] on [`View::Biomes`].
    pub const fn default_for_view(view: View) -> Self {
        match view {
            View::Terrain => LayerOverlay::All,
            View::Biomes => LayerOverlay::None,
        }
    }

    /// Returns the single-layer overlay for `layer`, if it defines an
    /// [`layers::OverlayStyle`].
    pub fn for_layer(layer: &'static layers::LayerDef) -> Option<Self> {
        if layer.id == layers::RESOURCES.id {
            Some(LayerOverlay::Resources)
        } else if layer.id == layers::CAVERNS.id {
            Some(LayerOverlay::Caverns)
        } else if layer.id == layers::READ_ONLY.id {
            Some(LayerOverlay::ReadOnly)
        } else {
            layer
                .overlay
                .map(|style| LayerOverlay::Custom { layer, style })
        }
    }
}

/// Renders the dimension's tiled area. `scale` is blocks per pixel (≥1);
/// it is increased automatically so that neither side exceeds `max_side`.
/// Missing tiles are transparent.
pub fn render(dim: &Dimension, scale: u32, max_side: u32) -> Option<(Image, u32)> {
    render_view(dim, scale, max_side, View::Terrain)
}

/// Like [`render`], showing `view` with its default layer overlays
/// ([`LayerOverlay::default_for_view`]).
pub fn render_view(dim: &Dimension, scale: u32, max_side: u32, view: View) -> Option<(Image, u32)> {
    render_view_overlay(
        dim,
        scale,
        max_side,
        view,
        LayerOverlay::default_for_view(view),
    )
}

/// Like [`render_view`], explicitly choosing which [`LayerOverlay`] to draw on
/// top of `view`.
pub fn render_view_overlay(
    dim: &Dimension,
    scale: u32,
    max_side: u32,
    view: View,
    overlay: LayerOverlay,
) -> Option<(Image, u32)> {
    render_view_custom(dim, scale, max_side, view, overlay, RenderCustom::default())
}

/// Like [`render_view_overlay`], resolving custom terrain swatch colours and
/// compositing painted custom layers from `custom`.
pub fn render_view_custom(
    dim: &Dimension,
    scale: u32,
    max_side: u32,
    view: View,
    overlay: LayerOverlay,
    custom: RenderCustom<'_>,
) -> Option<(Image, u32)> {
    let extent = dim.extent()?;
    let (w, h) = (extent.width() as u32, extent.height() as u32);
    let scale = scale
        .max(1)
        .max(w.div_ceil(max_side.max(1)))
        .max(h.div_ceil(max_side.max(1)));
    let (iw, ih) = (w.div_ceil(scale), h.div_ceil(scale));
    let active_custom = collect_active_custom_layers(overlay, custom.layers, None);
    let mut pixels = vec![0u8; (iw * ih * 4) as usize];
    for py in 0..ih {
        for px in 0..iw {
            let x = extent.x0 + (px * scale) as i32;
            let y = extent.y0 + (py * scale) as i32;
            if let Some(rgb) = column_colour(
                dim,
                x,
                y,
                scale as i32,
                view,
                overlay,
                custom.terrains,
                &active_custom,
                custom.hide_water,
            ) {
                let i = ((py * iw + px) * 4) as usize;
                pixels[i..i + 3].copy_from_slice(&rgb);
                pixels[i + 3] = 255;
            }
        }
    }
    Some((
        Image {
            width: iw,
            height: ih,
            pixels,
        },
        scale,
    ))
}

/// Renders one tile at one pixel per block into `out` (RGBA, 128×128).
/// Returns false, leaving `out` untouched, if there is no such tile.
pub fn render_tile(dim: &Dimension, tx: i32, ty: i32, out: &mut [u8]) -> bool {
    render_tile_lod(dim, tx, ty, 1, out)
}

/// Renders one tile sampling every `step` blocks (1, 2, 4, …, 128) into
/// `out`, which must hold `(128 / step)²` RGBA pixels. Zoomed-out views use
/// this to avoid rendering and storing detail the screen cannot show.
pub fn render_tile_lod(dim: &Dimension, tx: i32, ty: i32, step: i32, out: &mut [u8]) -> bool {
    render_tile_view(dim, tx, ty, step, View::Terrain, out)
}

/// Like [`render_tile_lod`], showing `view` with its default layer overlays
/// ([`LayerOverlay::default_for_view`]).
pub fn render_tile_view(
    dim: &Dimension,
    tx: i32,
    ty: i32,
    step: i32,
    view: View,
    out: &mut [u8],
) -> bool {
    render_tile_view_overlay(
        dim,
        tx,
        ty,
        step,
        view,
        LayerOverlay::default_for_view(view),
        out,
    )
}

/// Like [`render_tile_lod`], compositing the requested [`LayerOverlay`] onto
/// the [`View::Terrain`] view.
pub fn render_tile_lod_overlay(
    dim: &Dimension,
    tx: i32,
    ty: i32,
    step: i32,
    overlay: LayerOverlay,
    out: &mut [u8],
) -> bool {
    render_tile_view_overlay(dim, tx, ty, step, View::Terrain, overlay, out)
}

/// Like [`render_tile_view`], explicitly choosing which [`LayerOverlay`] to
/// draw on top of `view`.
pub fn render_tile_view_overlay(
    dim: &Dimension,
    tx: i32,
    ty: i32,
    step: i32,
    view: View,
    overlay: LayerOverlay,
    out: &mut [u8],
) -> bool {
    render_tile_view_custom(
        dim,
        tx,
        ty,
        step,
        view,
        overlay,
        RenderCustom::default(),
        out,
    )
}

/// Like [`render_tile_view_overlay`], resolving custom terrain swatch colours and
/// compositing painted custom layers from `custom`.
#[allow(clippy::too_many_arguments)]
pub fn render_tile_view_custom(
    dim: &Dimension,
    tx: i32,
    ty: i32,
    step: i32,
    view: View,
    overlay: LayerOverlay,
    custom: RenderCustom<'_>,
    out: &mut [u8],
) -> bool {
    use crate::tile::TILE_SIZE;
    assert!(
        step > 0 && TILE_SIZE % step == 0,
        "step must divide the tile size"
    );
    let side = TILE_SIZE / step;
    assert_eq!(out.len(), (side * side * 4) as usize);
    let Some(tile) = dim.tile(tx, ty) else {
        return false;
    };
    let tile_overlay = narrow_overlay_for_tile(tile, overlay);
    let active_custom = collect_active_custom_layers(overlay, custom.layers, Some(tile));
    for py in 0..side {
        for px in 0..side {
            let i = ((py * side + px) * 4) as usize;
            let (x, y) = (tx * TILE_SIZE + px * step, ty * TILE_SIZE + py * step);
            let rgb = column_colour(
                dim,
                x,
                y,
                step,
                view,
                tile_overlay,
                custom.terrains,
                &active_custom,
                custom.hide_water,
            )
            .unwrap_or([0, 0, 0]);
            out[i..i + 3].copy_from_slice(&rgb);
            out[i + 3] = 255;
        }
    }
    true
}

fn collect_active_custom_layers(
    overlay: LayerOverlay,
    custom_layers: &[CustomLayer],
    tile: Option<&crate::tile::Tile>,
) -> Vec<ActiveCustomLayer> {
    if overlay != LayerOverlay::All || custom_layers.is_empty() {
        return Vec::new();
    }
    custom_layers
        .iter()
        .filter_map(|layer| {
            let key = layer.layer_key();
            if let Some(t) = tile {
                if !t.has_custom_layer_data(&key) {
                    return None;
                }
            }
            Some(ActiveCustomLayer {
                key,
                size: layer.data_size(),
                style: layer.overlay_style(),
            })
        })
        .collect()
}

/// Skips per-pixel overlay lookups when a tile has no allocated data for the
/// requested overlay layer(s).
fn narrow_overlay_for_tile(tile: &crate::tile::Tile, overlay: LayerOverlay) -> LayerOverlay {
    match overlay {
        LayerOverlay::None => LayerOverlay::None,
        LayerOverlay::All => {
            if layers::OVERLAY_LAYERS
                .iter()
                .any(|layer| tile.has_layer_data(layer))
            {
                LayerOverlay::All
            } else {
                LayerOverlay::None
            }
        }
        LayerOverlay::Resources => {
            if tile.has_layer_data(layers::RESOURCES) {
                LayerOverlay::Resources
            } else {
                LayerOverlay::None
            }
        }
        LayerOverlay::Caverns => {
            if tile.has_layer_data(layers::CAVERNS) {
                LayerOverlay::Caverns
            } else {
                LayerOverlay::None
            }
        }
        LayerOverlay::ReadOnly => {
            if tile.has_layer_data(layers::READ_ONLY) {
                LayerOverlay::ReadOnly
            } else {
                LayerOverlay::None
            }
        }
        LayerOverlay::Layer(id) => {
            if layers::find(id).is_some_and(|l| l.overlay.is_some() && tile.has_layer_data(l)) {
                LayerOverlay::Layer(id)
            } else {
                LayerOverlay::None
            }
        }
        LayerOverlay::Custom { layer, style } => {
            if tile.has_layer_data(layer) {
                LayerOverlay::Custom { layer, style }
            } else {
                LayerOverlay::None
            }
        }
    }
}

/// The biome a column exports with: its painted biome, or WorldPainter's
/// automatic choice.
pub fn column_biome(dim: &Dimension, x: i32, y: i32) -> Option<u8> {
    let value = dim.layer_value_at(layers::BIOME, x, y)?;
    if value != crate::biomes::BIOME_AUTO {
        return Some(value);
    }
    Some(crate::biomes::auto_biome(crate::biomes::Column {
        kind: dim.kind,
        terrain: dim.terrain_at(x, y)?,
        water_depth: dim.water_level_at(x, y)? - dim.int_height_at(x, y)?,
        lava: dim.layer_value_at(layers::FLOOD_WITH_LAVA, x, y) == Some(1),
        frost: dim.layer_value_at(layers::FROST, x, y) == Some(1),
        forest: layers::TREE_LAYERS
            .iter()
            .any(|l| dim.layer_value_at(l, x, y).unwrap_or(0) > 0),
    }))
}

#[allow(clippy::too_many_arguments)]
fn column_colour(
    dim: &Dimension,
    x: i32,
    y: i32,
    step: i32,
    view: View,
    overlay: LayerOverlay,
    custom_terrains: &[CustomTerrain],
    active_custom_layers: &[ActiveCustomLayer],
    hide_water: bool,
) -> Option<[u8; 3]> {
    let height = dim.height_at(x, y)?;
    if dim.layer_value_at(layers::VOID, x, y) == Some(1) {
        return Some([0, 0, 0]);
    }
    // Hill shading from the north-west, like WorldPainter's default view.
    let west = dim.height_at(x - step, y).unwrap_or(height);
    let north = dim.height_at(x, y - step).unwrap_or(height);
    let shade = (1.0 + ((height - west) + (height - north)) / step as f32 * 0.15).clamp(0.6, 1.4);

    let mut rgb = match view {
        View::Biomes => {
            // Biome view never applies water tinting/darkening, keeping biome
            // colours crisp in both normal and dry (`hide_water`) modes.
            crate::biomes::colour(column_biome(dim, x, y)?).map(|c| f32::from(c) * shade)
        }
        View::Terrain => {
            let water = dim.water_level_at(x, y)?;
            let frost = dim.layer_value_at(layers::FROST, x, y) == Some(1);
            let int_height = crate::java_round(height);

            let mut rgb = terrain_colour_custom(dim.terrain_at(x, y)?, custom_terrains)
                .map(|c| f32::from(c) * shade);

            if water > int_height {
                // Dry mode skips fluid tinting, depth darkening, and frost-ice-over-water
                // so underwater terrain and hill-shaded seabed contours stay visible.
                if !hide_water {
                    let lava = dim.layer_value_at(layers::FLOOD_WITH_LAVA, x, y) == Some(1);
                    let fluid: [f32; 3] = if lava {
                        [217.0, 106.0, 20.0]
                    } else {
                        [48.0, 92.0, 200.0]
                    };
                    let depth = (water - int_height) as f32;
                    let alpha = if lava {
                        1.0
                    } else {
                        (0.55 + depth * 0.03).min(0.92)
                    };
                    rgb = [0, 1, 2].map(|i| rgb[i] * (1.0 - alpha) + fluid[i] * alpha);
                    if frost && !lava {
                        rgb = rgb.map(|c| c * 0.3 + 200.0 * 0.7);
                    }
                }
            } else {
                // Forests darken towards their foliage colour with density.
                let deciduous =
                    dim.layer_value_at(layers::DECIDUOUS, x, y).unwrap_or(0) as f32 / 15.0;
                let pine = dim.layer_value_at(layers::PINE, x, y).unwrap_or(0) as f32 / 15.0;
                for (amount, foliage) in
                    [(deciduous, [38.0, 110.0, 40.0]), (pine, [30.0, 72.0, 46.0])]
                {
                    let a = amount * 0.75;
                    if a > 0.0 {
                        rgb = [0, 1, 2].map(|i| rgb[i] * (1.0 - a) + foliage[i] * shade * a);
                    }
                }
                if frost {
                    rgb = rgb.map(|c| c * 0.2 + 245.0 * 0.8);
                }
            }
            rgb
        }
    };

    if overlay != LayerOverlay::None || !active_custom_layers.is_empty() {
        // Clamp base colour before compositing overlays so bright hill-shaded
        // slopes (e.g. snow) still show crisp overlay tints.
        rgb = rgb.map(|c| c.clamp(0.0, 255.0));
        apply_overlays(&mut rgb, dim, x, y, step, overlay);
        for custom in active_custom_layers {
            if let Some(value) = dim.custom_layer_value_at(&custom.key, 0, x, y) {
                if value != 0 {
                    apply_overlay_value(&mut rgb, value, custom.size, x, y, step, custom.style);
                }
            }
        }
    }

    Some(rgb.map(|c| c.clamp(0.0, 255.0) as u8))
}

fn apply_overlays(
    rgb: &mut [f32; 3],
    dim: &Dimension,
    x: i32,
    y: i32,
    step: i32,
    overlay: LayerOverlay,
) {
    match overlay {
        LayerOverlay::None => {}
        LayerOverlay::All => {
            for layer in layers::OVERLAY_LAYERS {
                if let Some(style) = layer.overlay {
                    apply_layer_overlay(rgb, dim, x, y, step, layer, style);
                }
            }
        }
        LayerOverlay::Resources => {
            if let Some(style) = layers::RESOURCES.overlay {
                apply_layer_overlay(rgb, dim, x, y, step, layers::RESOURCES, style);
            }
        }
        LayerOverlay::Caverns => {
            if let Some(style) = layers::CAVERNS.overlay {
                apply_layer_overlay(rgb, dim, x, y, step, layers::CAVERNS, style);
            }
        }
        LayerOverlay::ReadOnly => {
            if let Some(style) = layers::READ_ONLY.overlay {
                apply_layer_overlay(rgb, dim, x, y, step, layers::READ_ONLY, style);
            }
        }
        LayerOverlay::Layer(id) => {
            if let Some(layer) = layers::find(id) {
                if let Some(style) = layer.overlay {
                    apply_layer_overlay(rgb, dim, x, y, step, layer, style);
                }
            }
        }
        LayerOverlay::Custom { layer, style } => {
            apply_layer_overlay(rgb, dim, x, y, step, layer, style);
        }
    }
}

/// Composites one painted layer overlay onto `rgb`.
///
/// Only non-default per-column values are drawn, so unpainted columns remain
/// untouched even when global export levels (such as `dim.resources_level`)
/// are non-zero.
fn apply_layer_overlay(
    rgb: &mut [f32; 3],
    dim: &Dimension,
    x: i32,
    y: i32,
    step: i32,
    layer: &layers::LayerDef,
    style: layers::OverlayStyle,
) {
    let Some(value) = dim.layer_value_at(layer, x, y) else {
        return;
    };
    if value == layer.default {
        return;
    }
    apply_overlay_value(rgb, value, layer.size, x, y, step, style);
}

fn apply_overlay_value(
    rgb: &mut [f32; 3],
    value: u8,
    size: layers::DataSize,
    x: i32,
    y: i32,
    step: i32,
    style: layers::OverlayStyle,
) {
    let frac = match size {
        layers::DataSize::Bit => 1.0,
        layers::DataSize::Nibble => value.min(15) as f32 / 15.0,
        layers::DataSize::Byte => value as f32 / 255.0,
    };

    // Sample-grid coordinates keep stipple and hatch patterns crisp and
    // tile-seamless across every LOD step (1, 2, 4, 8, 16, ...).
    let sx = x.div_euclid(step);
    let sy = y.div_euclid(step);

    let alpha = match style.pattern {
        layers::OverlayPattern::Stipple => {
            // 4×4 Bayer-ordered stipple: higher values increase both fleck
            // density (2..=10 of 16 pixels) and opacity while keeping a subtle
            // base wash so even 1-block dabs remain visible.
            const BAYER_4X4: [[u8; 4]; 4] =
                [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
            let mx = sx.rem_euclid(4) as usize;
            let my = sy.rem_euclid(4) as usize;
            let threshold = 2 + (frac * 8.0).round() as u8;
            if BAYER_4X4[my][mx] < threshold {
                0.50 + 0.40 * frac
            } else {
                0.14 + 0.28 * frac
            }
        }
        layers::OverlayPattern::DiagonalHatch => {
            // NE-SW diagonal hatch stripes; values >= 8 thicken from 1px to
            // 2px per 5px period so dense cavern areas stand out immediately.
            let band = (sx + sy).rem_euclid(5);
            let stripe_width = if frac >= 0.5 { 2 } else { 1 };
            if band < stripe_width {
                0.50 + 0.40 * frac
            } else {
                0.14 + 0.28 * frac
            }
        }
        layers::OverlayPattern::CrossHatch => {
            let hit = (sx + sy).rem_euclid(6) == 0 || (sx - sy).rem_euclid(6) == 0;
            if hit {
                0.55 + 0.35 * frac
            } else {
                0.12 + 0.20 * frac
            }
        }
        layers::OverlayPattern::SolidTint => 0.25 + 0.50 * frac,
    };

    let colour = style.colour.map(f32::from);
    for i in 0..3 {
        rgb[i] = rgb[i] * (1.0 - alpha) + colour[i] * alpha;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dimension::DimensionKind;
    use crate::generate::{generate, GenerateOptions};
    use crate::tile::TILE_SIZE;

    /// Builds a flat single-tile grass dimension at y = 64 with Overworld
    /// defaults (`resources_level = 8`, `caverns_level = 0`).
    fn flat_overworld_tile() -> Dimension {
        let mut dim = Dimension::new(DimensionKind::Overworld, -64, 320, 42);
        let tile = dim.ensure_tile(0, 0);
        for y in 0..TILE_SIZE {
            for x in 0..TILE_SIZE {
                tile.set_height(x, y, 64.0);
                tile.set_terrain(x, y, Terrain::Grass);
                tile.set_water_level(x, y, 0);
            }
        }
        dim
    }

    fn pixel_rgb(buf: &[u8], side: i32, px: i32, py: i32) -> [u8; 3] {
        let i = ((py * side + px) * 4) as usize;
        [buf[i], buf[i + 1], buf[i + 2]]
    }

    fn rgb_l1_distance(a: [u8; 3], b: [u8; 3]) -> u32 {
        (0..3)
            .map(|i| (a[i] as i32 - b[i] as i32).unsigned_abs())
            .sum()
    }

    #[test]
    fn renders_png() {
        let dim = generate(&GenerateOptions {
            width_tiles: 2,
            length_tiles: 1,
            ..Default::default()
        })
        .unwrap();
        let (img, scale) = render(&dim, 1, 128).unwrap();
        assert_eq!(scale, 2);
        assert_eq!((img.width, img.height), (128, 64));
        let png = img.to_png().unwrap();
        assert_eq!(&png[1..4], b"PNG");
    }

    #[test]
    fn unpainted_global_levels_do_not_tint_terrain() {
        let mut dim = flat_overworld_tile();
        assert_eq!(dim.resources_level, 8);
        dim.caverns_level = 10;

        let mut none = vec![0u8; (TILE_SIZE * TILE_SIZE * 4) as usize];
        let mut all = vec![0u8; (TILE_SIZE * TILE_SIZE * 4) as usize];
        let mut ores = vec![0u8; (TILE_SIZE * TILE_SIZE * 4) as usize];
        let mut caverns = vec![0u8; (TILE_SIZE * TILE_SIZE * 4) as usize];
        let mut read_only = vec![0u8; (TILE_SIZE * TILE_SIZE * 4) as usize];

        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::None,
            &mut none
        ));
        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::All,
            &mut all
        ));
        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::Resources,
            &mut ores
        ));
        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::Caverns,
            &mut caverns
        ));
        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::ReadOnly,
            &mut read_only
        ));

        assert_eq!(none, all);
        assert_eq!(none, ores);
        assert_eq!(none, caverns);
        assert_eq!(none, read_only);
    }

    #[test]
    fn resources_overlay_alters_painted_pixels_and_scales_with_intensity() {
        let mut dim = flat_overworld_tile();
        // Paint low (1), default (8), and max (15) Resources patches.
        for y in 0..16 {
            for x in 0..16 {
                dim.set_layer_value_at(layers::RESOURCES, x, y, 1);
                dim.set_layer_value_at(layers::RESOURCES, x + 32, y, 8);
                dim.set_layer_value_at(layers::RESOURCES, x + 64, y, 15);
            }
        }

        let mut base = vec![0u8; (TILE_SIZE * TILE_SIZE * 4) as usize];
        let mut ores = vec![0u8; (TILE_SIZE * TILE_SIZE * 4) as usize];
        let mut default_tile = vec![0u8; (TILE_SIZE * TILE_SIZE * 4) as usize];

        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::None,
            &mut base
        ));
        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::Resources,
            &mut ores
        ));
        assert!(render_tile(&dim, 0, 0, &mut default_tile));

        // Default terrain render includes painted Resources immediately.
        assert_eq!(ores, default_tile);

        // Unpainted area remains untouched.
        assert_eq!(
            pixel_rgb(&base, TILE_SIZE, 100, 100),
            pixel_rgb(&ores, TILE_SIZE, 100, 100)
        );

        let avg_delta = |x0: i32| -> f32 {
            let mut sum = 0u32;
            for y in 0..16 {
                for x in x0..x0 + 16 {
                    let b = pixel_rgb(&base, TILE_SIZE, x, y);
                    let o = pixel_rgb(&ores, TILE_SIZE, x, y);
                    // Warm gold/amber shifts grass towards higher red and lower blue.
                    assert!(
                        o[0] > b[0],
                        "expected warmer red at ({x},{y}): {b:?} -> {o:?}"
                    );
                    assert!(
                        o[2] < b[2],
                        "expected lower blue at ({x},{y}): {b:?} -> {o:?}"
                    );
                    sum += rgb_l1_distance(b, o);
                }
            }
            sum as f32 / 256.0
        };

        let d1 = avg_delta(0);
        let d8 = avg_delta(32);
        let d15 = avg_delta(64);
        assert!(d1 > 20.0, "even strength 1 should be clearly visible: {d1}");
        assert!(d8 > d1, "strength 8 ({d8}) should exceed strength 1 ({d1})");
        assert!(
            d15 > d8,
            "strength 15 ({d15}) should exceed strength 8 ({d8})"
        );

        // Stipple pattern produces distinct fleck vs wash pixels inside a patch.
        assert_ne!(
            pixel_rgb(&ores, TILE_SIZE, 32, 0),
            pixel_rgb(&ores, TILE_SIZE, 33, 0)
        );
    }

    #[test]
    fn caverns_overlay_alters_pixels_and_separates_from_resources() {
        let mut dim = flat_overworld_tile();
        // Resources-only patch, Caverns-only patch, and an overlap patch.
        for y in 0..16 {
            for x in 0..16 {
                dim.set_layer_value_at(layers::RESOURCES, x, y, 8);
                dim.set_layer_value_at(layers::CAVERNS, x + 32, y, 8);
                dim.set_layer_value_at(layers::RESOURCES, x + 64, y, 8);
                dim.set_layer_value_at(layers::CAVERNS, x + 64, y, 8);
            }
        }

        let len = (TILE_SIZE * TILE_SIZE * 4) as usize;
        let (mut base, mut only_res, mut only_cav, mut all) = (
            vec![0u8; len],
            vec![0u8; len],
            vec![0u8; len],
            vec![0u8; len],
        );

        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::None,
            &mut base
        ));
        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::Resources,
            &mut only_res
        ));
        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::Caverns,
            &mut only_cav
        ));
        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::All,
            &mut all
        ));

        // Caverns-only overlay leaves Resources-only patch untouched and alters Caverns patch.
        assert_eq!(
            pixel_rgb(&base, TILE_SIZE, 4, 4),
            pixel_rgb(&only_cav, TILE_SIZE, 4, 4)
        );
        // Resources-only overlay leaves Caverns-only patch untouched.
        assert_eq!(
            pixel_rgb(&base, TILE_SIZE, 36, 4),
            pixel_rgb(&only_res, TILE_SIZE, 36, 4)
        );

        // Caverns shifts grass toward vivid magenta/crimson: red & blue up, green down.
        for y in 0..16 {
            for x in 32..48 {
                let b = pixel_rgb(&base, TILE_SIZE, x, y);
                let c = pixel_rgb(&only_cav, TILE_SIZE, x, y);
                assert!(c[0] > b[0], "expected higher red at ({x},{y})");
                assert!(c[1] < b[1], "expected lower green at ({x},{y})");
                assert!(c[2] > b[2], "expected higher blue at ({x},{y})");
            }
        }

        // Diagonal hatch produces stripe vs wash contrast along x.
        assert_ne!(
            pixel_rgb(&only_cav, TILE_SIZE, 35, 0),
            pixel_rgb(&only_cav, TILE_SIZE, 37, 0)
        );

        // Overlap with All differs from either single-layer overlay alone.
        let overlap_res = pixel_rgb(&only_res, TILE_SIZE, 64, 0);
        let overlap_cav = pixel_rgb(&only_cav, TILE_SIZE, 64, 0);
        let overlap_all = pixel_rgb(&all, TILE_SIZE, 64, 0);
        assert_ne!(overlap_all, overlap_res);
        assert_ne!(overlap_all, overlap_cav);
    }

    #[test]
    fn overlays_stay_crisp_at_coarse_lod_and_in_render_view_overlay() {
        let mut dim = flat_overworld_tile();
        for y in 0..TILE_SIZE {
            for x in 0..TILE_SIZE {
                dim.set_layer_value_at(layers::CAVERNS, x, y, 10);
            }
        }

        // At step = 4 (32×32 texels), the diagonal hatch must still alternate
        // stripe and wash pixels instead of collapsing to a solid colour.
        let step = 4;
        let side = TILE_SIZE / step;
        let mut lod = vec![0u8; (side * side * 4) as usize];
        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            step,
            LayerOverlay::Caverns,
            &mut lod
        ));
        assert_ne!(pixel_rgb(&lod, side, 0, 0), pixel_rgb(&lod, side, 2, 0));

        // render_view_overlay respects explicit overlay on both Terrain and Biomes views.
        let (biome_default, _) = render_view(&dim, 4, 128, View::Biomes).unwrap();
        let (biome_none, _) =
            render_view_overlay(&dim, 4, 128, View::Biomes, LayerOverlay::None).unwrap();
        let (biome_cav, _) =
            render_view_overlay(&dim, 4, 128, View::Biomes, LayerOverlay::Caverns).unwrap();
        assert_eq!(biome_default.pixels, biome_none.pixels);
        assert_ne!(biome_none.pixels, biome_cav.pixels);
    }

    #[test]
    fn read_only_cross_hatch_overlay_renders_on_terrain_and_all() {
        let mut dim = flat_overworld_tile();
        dim.mark_chunk_read_only(1, 0, true); // x in 16..32, y in 0..16

        let len = (TILE_SIZE * TILE_SIZE * 4) as usize;
        let (mut base, mut ro, mut all, mut by_id) = (
            vec![0u8; len],
            vec![0u8; len],
            vec![0u8; len],
            vec![0u8; len],
        );
        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::None,
            &mut base
        ));
        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::ReadOnly,
            &mut ro
        ));
        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::All,
            &mut all
        ));
        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::Layer("ReadOnly"),
            &mut by_id
        ));

        assert_eq!(
            LayerOverlay::for_layer(layers::READ_ONLY),
            Some(LayerOverlay::ReadOnly)
        );
        assert_eq!(ro, all);
        assert_eq!(ro, by_id);

        // Unpainted chunks remain identical to the base render.
        assert_eq!(
            pixel_rgb(&base, TILE_SIZE, 4, 4),
            pixel_rgb(&ro, TILE_SIZE, 4, 4)
        );

        // Crimson tint raises red and lowers green inside the protected chunk.
        for y in 0..16 {
            for x in 16..32 {
                let b = pixel_rgb(&base, TILE_SIZE, x, y);
                let r = pixel_rgb(&ro, TILE_SIZE, x, y);
                assert!(r[0] > b[0], "expected crimson red shift at ({x},{y})");
                assert!(r[1] < b[1], "expected lower green at ({x},{y})");
            }
        }

        // CrossHatch produces stronger crimson on grid lines (x+y ≡ 0 or x-y ≡ 0 mod 6)
        // than on interior wash pixels.
        let line_px = pixel_rgb(&ro, TILE_SIZE, 18, 0); // (18 + 0) % 6 == 0
        let wash_px = pixel_rgb(&ro, TILE_SIZE, 19, 0); // neither 19 % 6 == 0
        assert!(
            line_px[0] > wash_px[0] + 40,
            "expected crisp CrossHatch contrast: line={line_px:?}, wash={wash_px:?}"
        );
    }

    #[test]
    fn extensible_layer_by_id_and_custom_overlay() {
        static CUSTOM_NOTE: layers::LayerDef = layers::LayerDef {
            id: "CustomNote",
            description: "custom annotation overlay",
            size: layers::DataSize::Bit,
            default: 0,
            overlay: Some(layers::OverlayStyle {
                colour: [0x20, 0x20, 0x20],
                pattern: layers::OverlayPattern::CrossHatch,
            }),
        };

        let mut dim = flat_overworld_tile();
        for y in 0..16 {
            for x in 0..16 {
                dim.set_layer_value_at(layers::RESOURCES, x, y, 12);
                dim.set_layer_value_at(&CUSTOM_NOTE, x + 16, y, 1);
            }
        }

        let len = (TILE_SIZE * TILE_SIZE * 4) as usize;
        let (mut by_enum, mut by_id, mut base, mut custom) = (
            vec![0u8; len],
            vec![0u8; len],
            vec![0u8; len],
            vec![0u8; len],
        );

        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::Resources,
            &mut by_enum
        ));
        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::Layer("Resources"),
            &mut by_id
        ));
        assert_eq!(by_enum, by_id);

        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            LayerOverlay::None,
            &mut base
        ));
        let custom_overlay = LayerOverlay::for_layer(&CUSTOM_NOTE).unwrap();
        assert!(matches!(custom_overlay, LayerOverlay::Custom { .. }));
        assert!(render_tile_lod_overlay(
            &dim,
            0,
            0,
            1,
            custom_overlay,
            &mut custom
        ));
        // Custom layer darkens its painted patch and leaves unpainted columns untouched.
        assert_ne!(
            pixel_rgb(&base, TILE_SIZE, 18, 0),
            pixel_rgb(&custom, TILE_SIZE, 18, 0)
        );
        assert_eq!(
            pixel_rgb(&base, TILE_SIZE, 4, 4),
            pixel_rgb(&custom, TILE_SIZE, 4, 4)
        );
    }

    #[test]
    fn custom_terrain_swatch_and_custom_layer_render() {
        use crate::custom::{
            CustomLayer, CustomTerrain, EdgeShape, GroundCoverLayer, MixedMaterial,
        };
        use crate::layers::OverlayPattern;

        let mut dim = flat_overworld_tile();
        // Paint Custom2 terrain on x in 0..16, y in 0..16.
        for y in 0..16 {
            for x in 0..16 {
                dim.set_terrain_at(x, y, Terrain::Custom2);
            }
        }
        // Paint a custom GroundCover layer on x in 32..48, y in 0..16.
        let cover = CustomLayer::GroundCover(GroundCoverLayer {
            id: "red_moss".into(),
            name: "Red Moss".into(),
            colour: [0xe0, 0x20, 0x20],
            pattern: OverlayPattern::SolidTint,
            material: MixedMaterial::simple("minecraft:red_wool"),
            thickness: 1,
            edge_shape: EdgeShape::Sheer,
            edge_width: 0,
        });
        let key = cover.layer_key();
        for y in 0..16 {
            for x in 32..48 {
                dim.set_custom_layer_value_at(&key, cover.data_size(), 0, x, y, 1);
            }
        }

        let terrains = [CustomTerrain {
            slot: 2,
            name: "Bright Cyan".into(),
            colour: [0x10, 0xd0, 0xe0],
            material: MixedMaterial::simple("minecraft:prismarine"),
            default_biome: 1,
        }];
        let custom_layers = [cover];
        let rc = RenderCustom {
            terrains: &terrains,
            layers: &custom_layers,
            ..Default::default()
        };

        let len = (TILE_SIZE * TILE_SIZE * 4) as usize;
        let (mut plain, mut with_custom) = (vec![0u8; len], vec![0u8; len]);
        assert!(render_tile_view_overlay(
            &dim,
            0,
            0,
            1,
            View::Terrain,
            LayerOverlay::All,
            &mut plain,
        ));
        assert!(render_tile_view_custom(
            &dim,
            0,
            0,
            1,
            View::Terrain,
            LayerOverlay::All,
            rc,
            &mut with_custom,
        ));

        // Flat custom terrain pixel matches CustomTerrain::colour exactly (shade = 1.0).
        assert_eq!(pixel_rgb(&with_custom, TILE_SIZE, 8, 8), [0x10, 0xd0, 0xe0]);
        assert_ne!(
            pixel_rgb(&plain, TILE_SIZE, 8, 8),
            pixel_rgb(&with_custom, TILE_SIZE, 8, 8)
        );

        // Custom layer shifts grass strongly towards red on (36, 8) and leaves (100, 100) untouched.
        let b = pixel_rgb(&plain, TILE_SIZE, 36, 8);
        let c = pixel_rgb(&with_custom, TILE_SIZE, 36, 8);
        assert!(c[0] > b[0] + 60, "expected red shift: {b:?} -> {c:?}");
        assert_eq!(
            pixel_rgb(&plain, TILE_SIZE, 100, 100),
            pixel_rgb(&with_custom, TILE_SIZE, 100, 100)
        );

        // render_view_custom produces identical pixels at scale 1.
        let (img, scale) =
            render_view_custom(&dim, 1, 128, View::Terrain, LayerOverlay::All, rc).unwrap();
        assert_eq!(scale, 1);
        assert_eq!(img.pixels, with_custom);
    }

    #[test]
    fn hide_water_renders_submerged_terrain_identically_to_dry_ground() {
        // Build a gently sloped seabed so hill-shading is exercised as well.
        let make_dim = |water_level: i32| {
            let mut dim = Dimension::new(DimensionKind::Overworld, -64, 320, 42);
            let tile = dim.ensure_tile(0, 0);
            for y in 0..TILE_SIZE {
                for x in 0..TILE_SIZE {
                    let h = 48.0 + (x as f32 * 0.1) + (y as f32 * 0.05);
                    tile.set_height(x, y, h);
                    tile.set_terrain(x, y, Terrain::Sand);
                    tile.set_water_level(x, y, water_level);
                }
            }
            dim
        };

        let mut dry_dim = make_dim(0);
        let mut wet_dim = make_dim(62);
        // Mark a lava-flooded patch (x in 32..48) and a frozen-water patch (x in 64..80),
        // both submerged below water_level = 62.
        for y in 0..16 {
            for x in 32..48 {
                wet_dim.set_layer_value_at(layers::FLOOD_WITH_LAVA, x, y, 1);
            }
            for x in 64..80 {
                wet_dim.set_layer_value_at(layers::FROST, x, y, 1);
            }
        }
        // Mark Void and Resources overlay patches on both dimensions to confirm
        // hide_water preserves Void and painted overlays.
        for y in 32..48 {
            for x in 0..16 {
                dry_dim.set_layer_value_at(layers::VOID, x, y, 1);
                wet_dim.set_layer_value_at(layers::VOID, x, y, 1);
                dry_dim.set_layer_value_at(layers::RESOURCES, x + 32, y, 12);
                wet_dim.set_layer_value_at(layers::RESOURCES, x + 32, y, 12);
            }
        }

        let len = (TILE_SIZE * TILE_SIZE * 4) as usize;
        let (mut dry_buf, mut wet_normal, mut wet_dry) =
            (vec![0u8; len], vec![0u8; len], vec![0u8; len]);

        let rc_normal = RenderCustom::default();
        assert!(!rc_normal.hide_water);
        let rc_dry = RenderCustom {
            hide_water: true,
            ..Default::default()
        };

        assert!(render_tile_view_custom(
            &dry_dim,
            0,
            0,
            1,
            View::Terrain,
            LayerOverlay::All,
            rc_normal,
            &mut dry_buf,
        ));
        assert!(render_tile_view_custom(
            &wet_dim,
            0,
            0,
            1,
            View::Terrain,
            LayerOverlay::All,
            rc_normal,
            &mut wet_normal,
        ));
        assert!(render_tile_view_custom(
            &wet_dim,
            0,
            0,
            1,
            View::Terrain,
            LayerOverlay::All,
            rc_dry,
            &mut wet_dry,
        ));

        // Normal mode tints water blue, lava orange, and frozen water icy.
        let dry_px = pixel_rgb(&dry_buf, TILE_SIZE, 8, 8);
        let water_px = pixel_rgb(&wet_normal, TILE_SIZE, 8, 8);
        assert!(
            water_px[2] > dry_px[2] + 30 && water_px[0] < dry_px[0] - 40,
            "expected blue water tint: dry={dry_px:?}, water={water_px:?}"
        );
        let lava_px = pixel_rgb(&wet_normal, TILE_SIZE, 40, 8);
        assert_eq!(lava_px, [217, 106, 20]);
        let ice_px = pixel_rgb(&wet_normal, TILE_SIZE, 72, 8);
        assert_ne!(ice_px, pixel_rgb(&dry_buf, TILE_SIZE, 72, 8));

        // Dry mode renders every submerged column (water, lava, frozen water,
        // sloped seabed, Void, and Resources overlay) identically to the dry dimension.
        assert_eq!(wet_dry, dry_buf);
        assert_eq!(pixel_rgb(&wet_dry, TILE_SIZE, 8, 40), [0, 0, 0]);

        // render_view_custom respects hide_water identically to render_tile_view_custom.
        let (img_dry, scale) =
            render_view_custom(&wet_dim, 1, 128, View::Terrain, LayerOverlay::All, rc_dry).unwrap();
        assert_eq!(scale, 1);
        assert_eq!(img_dry.pixels, dry_buf);

        // View::Biomes remains crisp without water darkening/tinting when hide_water is true.
        let (biomes_normal, _) = render_view_custom(
            &wet_dim,
            4,
            128,
            View::Biomes,
            LayerOverlay::None,
            rc_normal,
        )
        .unwrap();
        let (biomes_dry, _) =
            render_view_custom(&wet_dim, 4, 128, View::Biomes, LayerOverlay::None, rc_dry).unwrap();
        assert_eq!(biomes_normal.pixels, biomes_dry.pixels);
    }
}
