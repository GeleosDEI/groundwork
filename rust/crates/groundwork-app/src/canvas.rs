//! The map view: camera, tile textures and overlays.

use crate::icons::{self, Icon};
use crate::theme;
use eframe::egui::{
    self, pos2, vec2, Color32, Painter, Pos2, Rect, Stroke, TextureHandle, TextureOptions, Vec2,
};
use groundwork_core::{render, Dimension, Extent, TILE_SIZE};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Tiles re-rendered per frame at most; the rest follow on later frames.
const RENDER_BUDGET: usize = 48;
/// Textures not drawn for this many frames are freed.
const EVICT_AFTER_FRAMES: u64 = 300;

/// Render inputs stamped onto a cached tile texture so stale tiles are detected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TileStamp {
    /// Blocks per texel: 1 at full detail, up to 16 when zoomed far out.
    step: i32,
    view: render::View,
    /// Whether water/lava tinting is hidden ("Dry" display toggle).
    hide_water: bool,
    /// Address of the tile data it shows. Tiles are copy-on-write, so a
    /// different address means the tile changed (undo, redo, flood, …).
    source: usize,
    /// Custom terrain / custom layer revision at render time.
    custom_rev: u64,
}

/// A tile's texture and what it was rendered from.
struct TileTexture {
    handle: TextureHandle,
    stamp: TileStamp,
    last_drawn: u64,
}
pub const MIN_ZOOM: f32 = 0.05;
pub const MAX_ZOOM: f32 = 32.0;

pub struct MapView {
    /// World coordinates at the centre of the view.
    pub cam: Vec2,
    /// Screen pixels per block.
    pub zoom: f32,
    pub fit_pending: bool,
    /// Terrain or biome colours.
    pub view: render::View,
    /// Hide water and lava overlays to reveal submerged terrain ("Dry" toggle).
    pub hide_water: bool,
    /// Monotonic revision bumped whenever custom terrains or custom layers change.
    custom_rev: u64,
    textures: HashMap<(i32, i32), TileTexture>,
    stale: HashSet<(i32, i32)>,
    buf: Vec<u8>,
    frame: u64,
}

impl Default for MapView {
    fn default() -> Self {
        MapView {
            cam: Vec2::ZERO,
            zoom: 1.0,
            fit_pending: true,
            view: render::View::Terrain,
            hide_water: false,
            custom_rev: 0,
            textures: HashMap::new(),
            stale: HashSet::new(),
            buf: Vec::new(),
            frame: 0,
        }
    }
}

/// Visual outline style for the active brush cursor on the map canvas.
#[derive(Debug, Clone, Copy)]
pub enum BrushOutline {
    Circle,
    Square,
    /// Rotated bounding square + orientation tick for custom bitmap brushes.
    Custom {
        rotation_deg: f32,
    },
}

/// Brush cursor overlay descriptor in world block coordinates.
#[derive(Debug, Clone, Copy)]
pub struct BrushOverlay {
    pub x: i32,
    pub y: i32,
    pub radius: f32,
    pub outline: BrushOutline,
}

pub struct Overlay {
    pub spawn: (i32, i32),
    pub brush: Option<BrushOverlay>,
}

impl MapView {
    /// Forgets all textures and refits the view, for a newly opened world.
    /// (Undo, redo and other whole-tile changes need no call: changed tiles
    /// are detected automatically.)
    pub fn reset(&mut self) {
        self.textures.clear();
        self.stale.clear();
        self.bump_custom_rev();
        self.fit_pending = true;
    }

    /// Marks all cached tiles as needing re-render after custom terrain colours
    /// or custom layer definitions change.
    pub fn bump_custom_rev(&mut self) {
        self.custom_rev = self.custom_rev.wrapping_add(1);
    }

    /// Current custom terrain / layer revision.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn custom_rev(&self) -> u64 {
        self.custom_rev
    }

    fn tile_needs_render(&self, key: (i32, i32), stamp: TileStamp) -> bool {
        match self.textures.get(&key) {
            None => true,
            Some(texture) => texture.stamp != stamp || self.stale.contains(&key),
        }
    }

    /// Blocks per texel for the current zoom: the coarsest power of two that
    /// still gives at least one texel per screen pixel.
    fn lod_step(&self) -> i32 {
        let mut step = 1;
        while step < 16 && self.zoom * (step * 2) as f32 <= 1.0 {
            step *= 2;
        }
        step
    }

    pub fn invalidate_area(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        for ty in (y0 >> 7)..=(y1 >> 7) {
            for tx in (x0 >> 7)..=(x1 >> 7) {
                if self.textures.contains_key(&(tx, ty)) {
                    self.stale.insert((tx, ty));
                }
            }
        }
    }

    pub fn fit(&mut self, extent: Extent, rect: Rect) {
        let (w, h) = (extent.width() as f32, extent.height() as f32);
        self.zoom = ((rect.width() / w).min(rect.height() / h) * 0.9).clamp(MIN_ZOOM, MAX_ZOOM);
        self.cam = vec2(extent.x0 as f32 + w / 2.0, extent.y0 as f32 + h / 2.0);
    }

    pub fn world_to_screen(&self, rect: Rect, x: f32, y: f32) -> Pos2 {
        rect.center() + (vec2(x, y) - self.cam) * self.zoom
    }

    pub fn screen_to_world(&self, rect: Rect, p: Pos2) -> Vec2 {
        self.cam + (p - rect.center()) / self.zoom
    }

    /// Zooms by `factor`, keeping the world point under `anchor` in place.
    pub fn zoom_at(&mut self, rect: Rect, anchor: Pos2, factor: f32) {
        let before = self.screen_to_world(rect, anchor);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let after = self.screen_to_world(rect, anchor);
        self.cam += before - after;
    }

    pub fn draw(
        &mut self,
        ctx: &egui::Context,
        painter: &Painter,
        rect: Rect,
        dim: &Dimension,
        custom: render::RenderCustom<'_>,
        overlay: &Overlay,
    ) {
        painter.rect_filled(rect, 0.0, theme::BG);
        self.draw_dots(painter, rect);

        let tl = self.screen_to_world(rect, rect.min);
        let br = self.screen_to_world(rect, rect.max);
        let ts = TILE_SIZE as f32;
        let (tx0, ty0) = ((tl.x / ts).floor() as i32, (tl.y / ts).floor() as i32);
        let (tx1, ty1) = ((br.x / ts).floor() as i32, (br.y / ts).floor() as i32);

        let options = TextureOptions {
            minification: egui::TextureFilter::Linear,
            ..TextureOptions::NEAREST
        };
        self.frame += 1;
        let step = self.lod_step();
        let layer_overlay = render::LayerOverlay::default_for_view(self.view);
        let mut budget = RENDER_BUDGET;
        let mut pending = false;
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let Some(tile) = dim.tile_handle(tx, ty) else {
                    continue;
                };
                let key = (tx, ty);
                let source = Arc::as_ptr(tile) as usize;
                let stamp = TileStamp {
                    step,
                    view: self.view,
                    hide_water: custom.hide_water,
                    source,
                    custom_rev: self.custom_rev,
                };
                if let Some(texture) = self.textures.get(&key) {
                    if texture.stamp.source != source {
                        // The tile was replaced; its east and south
                        // neighbours shade their edges from it too.
                        self.stale.extend([key, (tx + 1, ty), (tx, ty + 1)]);
                    }
                }
                let needs_render = self.tile_needs_render(key, stamp);
                if needs_render {
                    if budget == 0 {
                        pending = true;
                    } else {
                        budget -= 1;
                        let side = (TILE_SIZE / step) as usize;
                        self.buf.resize(side * side * 4, 0);
                        render::render_tile_view_custom(
                            dim,
                            tx,
                            ty,
                            step,
                            self.view,
                            layer_overlay,
                            custom,
                            &mut self.buf,
                        );
                        let image = egui::ColorImage::from_rgba_unmultiplied([side; 2], &self.buf);
                        match self.textures.get_mut(&key) {
                            Some(texture) => {
                                texture.handle.set(image, options);
                                texture.stamp = stamp;
                            }
                            None => {
                                let handle =
                                    ctx.load_texture(format!("tile {tx},{ty}"), image, options);
                                self.textures.insert(
                                    key,
                                    TileTexture {
                                        handle,
                                        stamp,
                                        last_drawn: 0,
                                    },
                                );
                            }
                        }
                        self.stale.remove(&key);
                    }
                }
                let min = self
                    .world_to_screen(rect, tx as f32 * ts, ty as f32 * ts)
                    .round();
                let max = self
                    .world_to_screen(rect, (tx + 1) as f32 * ts, (ty + 1) as f32 * ts)
                    .round();
                if let Some(texture) = self.textures.get_mut(&key) {
                    texture.last_drawn = self.frame;
                    painter.image(
                        texture.handle.id(),
                        Rect::from_min_max(min, max),
                        uv,
                        Color32::WHITE,
                    );
                }
            }
        }
        // Free textures that have been off screen for a while.
        if self.frame.is_multiple_of(60) {
            let frame = self.frame;
            self.textures
                .retain(|_, t| frame - t.last_drawn < EVICT_AFTER_FRAMES);
            let textures = &self.textures;
            self.stale.retain(|k| textures.contains_key(k));
        }
        if pending {
            ctx.request_repaint();
        }

        // Tile grid when zoomed in far enough to be useful.
        if self.zoom >= 1.5 {
            let stroke = Stroke::new(1.0f32, Color32::from_white_alpha(5));
            for ty in ty0..=ty1 {
                for tx in tx0..=tx1 {
                    if dim.tile(tx, ty).is_some() {
                        let min = self
                            .world_to_screen(rect, tx as f32 * ts, ty as f32 * ts)
                            .round();
                        let max = self
                            .world_to_screen(rect, (tx + 1) as f32 * ts, (ty + 1) as f32 * ts)
                            .round();
                        painter.rect_stroke(Rect::from_min_max(min, max), 0.0, stroke);
                    }
                }
            }
        }

        self.draw_spawn(painter, rect, overlay.spawn);
        if let Some(brush) = overlay.brush {
            self.draw_brush(painter, rect, brush);
        }
    }

    fn draw_dots(&self, painter: &Painter, rect: Rect) {
        let spacing = 28.0;
        let colour = Color32::from_white_alpha(10);
        let mut y = rect.top() + spacing / 2.0;
        while y < rect.bottom() {
            let mut x = rect.left() + spacing / 2.0;
            while x < rect.right() {
                painter.circle_filled(pos2(x, y), 1.0, colour);
                x += spacing;
            }
            y += spacing;
        }
    }

    fn draw_spawn(&self, painter: &Painter, rect: Rect, (x, y): (i32, i32)) {
        let p = self.world_to_screen(rect, x as f32 + 0.5, y as f32 + 0.5);
        if !rect.contains(p) {
            return;
        }
        painter.circle_filled(p, 11.0, Color32::from_black_alpha(150));
        painter.circle_stroke(p, 11.0, Stroke::new(2.0f32, theme::ACCENT));
        icons::paint(
            painter,
            Rect::from_center_size(p, vec2(12.0, 12.0)),
            Icon::Spawn,
            theme::ACCENT,
        );
    }

    fn draw_brush(&self, painter: &Painter, rect: Rect, brush: BrushOverlay) {
        let centre = self.world_to_screen(rect, brush.x as f32 + 0.5, brush.y as f32 + 0.5);
        let r = ((brush.radius + 0.5) * self.zoom).max(3.0);
        for (width, colour) in [
            (3.5f32, Color32::from_black_alpha(160)),
            (1.5f32, Color32::WHITE),
        ] {
            let stroke = Stroke::new(width, colour);
            match brush.outline {
                BrushOutline::Square => {
                    painter.rect_stroke(
                        Rect::from_center_size(centre, Vec2::splat(r * 2.0)),
                        2.0,
                        stroke,
                    );
                }
                BrushOutline::Circle => {
                    painter.circle_stroke(centre, r, stroke);
                }
                BrushOutline::Custom { rotation_deg } => {
                    // Matches CustomBrush::sample: positive degrees rotate clockwise on screen.
                    let (sin, cos) = rotation_deg.to_radians().sin_cos();
                    let rot = |lx: f32, ly: f32| {
                        pos2(
                            centre.x + lx * cos - ly * sin,
                            centre.y + lx * sin + ly * cos,
                        )
                    };
                    let corners = vec![rot(-r, -r), rot(r, -r), rot(r, r), rot(-r, r)];
                    painter.add(egui::Shape::closed_line(corners, stroke));
                    // Direction tick at the brush's top (north) edge.
                    let tick_len = (r * 0.25).clamp(5.0, 12.0);
                    painter.line_segment([rot(0.0, -r), rot(0.0, -r - tick_len)], stroke);
                }
            }
        }
        painter.circle_filled(centre, 1.5, Color32::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use groundwork_core::{CustomTerrain, DimensionKind, MixedMaterial, Terrain};

    #[test]
    fn custom_rev_bump_invalidates_cached_tiles_and_rerenders_custom_colour() {
        let ctx = egui::Context::default();
        let mut dim = Dimension::new(DimensionKind::Overworld, -64, 320, 1);
        let tile = dim.ensure_tile(0, 0);
        let custom_t = Terrain::from_custom_slot(1).unwrap();
        for y in 0..TILE_SIZE {
            for x in 0..TILE_SIZE {
                tile.set_height(x, y, 64.0);
                tile.set_water_level(x, y, 62);
                tile.set_terrain(x, y, custom_t);
            }
        }

        let mut view = MapView {
            cam: vec2(64.0, 64.0),
            zoom: 1.0,
            ..Default::default()
        };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(256.0, 256.0));
        let overlay = Overlay {
            spawn: (0, 0),
            brush: None,
        };

        let mut terrains = vec![CustomTerrain {
            slot: 1,
            name: "Crimson Rock".into(),
            colour: [200, 30, 30],
            material: MixedMaterial::simple("minecraft:netherrack"),
            default_biome: 1,
        }];

        // Initial draw populates tile (0, 0) with custom_rev = 0.
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let custom = render::RenderCustom {
                    terrains: &terrains,
                    layers: &[],
                    hide_water: view.hide_water,
                };
                view.draw(ctx, ui.painter(), rect, &dim, custom, &overlay);
            });
        });

        let source = Arc::as_ptr(dim.tile_handle(0, 0).unwrap()) as usize;
        let stamp0 = TileStamp {
            step: 1,
            view: render::View::Terrain,
            hide_water: false,
            source,
            custom_rev: view.custom_rev(),
        };
        assert!(!view.tile_needs_render((0, 0), stamp0));
        let first_pixel = [view.buf[0], view.buf[1], view.buf[2]];
        assert!(
            first_pixel[0] > first_pixel[2] + 60,
            "expected reddish tile: {first_pixel:?}"
        );

        // Change custom terrain colour and bump custom_rev; tile must now need re-render.
        terrains[0].colour = [30, 60, 210];
        view.bump_custom_rev();
        let stamp1 = TileStamp {
            custom_rev: view.custom_rev(),
            ..stamp0
        };
        assert!(view.tile_needs_render((0, 0), stamp1));

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let custom = render::RenderCustom {
                    terrains: &terrains,
                    layers: &[],
                    hide_water: view.hide_water,
                };
                view.draw(ctx, ui.painter(), rect, &dim, custom, &overlay);
            });
        });

        assert!(!view.tile_needs_render((0, 0), stamp1));
        let second_pixel = [view.buf[0], view.buf[1], view.buf[2]];
        assert!(
            second_pixel[2] > second_pixel[0] + 60,
            "expected blueish tile: {second_pixel:?}"
        );
    }

    #[test]
    fn hide_water_invalidates_tile_stamp_and_reveals_submerged_terrain() {
        let ctx = egui::Context::default();
        let mut dim = Dimension::new(DimensionKind::Overworld, -64, 320, 1);
        let tile = dim.ensure_tile(0, 0);
        for y in 0..TILE_SIZE {
            for x in 0..TILE_SIZE {
                tile.set_height(x, y, 48.0);
                tile.set_water_level(x, y, 62);
                tile.set_terrain(x, y, Terrain::Sand);
            }
        }

        let mut view = MapView {
            cam: vec2(64.0, 64.0),
            zoom: 1.0,
            ..Default::default()
        };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(256.0, 256.0));
        let overlay = Overlay {
            spawn: (0, 0),
            brush: None,
        };

        // Initial draw with water visible should render blue-tinted water.
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let custom = render::RenderCustom {
                    terrains: &[],
                    layers: &[],
                    hide_water: view.hide_water,
                };
                view.draw(ctx, ui.painter(), rect, &dim, custom, &overlay);
            });
        });
        let source = Arc::as_ptr(dim.tile_handle(0, 0).unwrap()) as usize;
        let wet_stamp = TileStamp {
            step: 1,
            view: render::View::Terrain,
            hide_water: false,
            source,
            custom_rev: view.custom_rev(),
        };
        assert!(!view.tile_needs_render((0, 0), wet_stamp));
        let wet_pixel = [view.buf[0], view.buf[1], view.buf[2]];
        assert!(
            wet_pixel[2] > wet_pixel[0],
            "expected blue-tinted submerged pixel: {wet_pixel:?}"
        );

        // Toggling hide_water must invalidate the cached stamp and reveal warm Sand colour.
        view.hide_water = true;
        let dry_stamp = TileStamp {
            hide_water: true,
            ..wet_stamp
        };
        assert!(view.tile_needs_render((0, 0), dry_stamp));

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let custom = render::RenderCustom {
                    terrains: &[],
                    layers: &[],
                    hide_water: view.hide_water,
                };
                view.draw(ctx, ui.painter(), rect, &dim, custom, &overlay);
            });
        });
        assert!(!view.tile_needs_render((0, 0), dry_stamp));
        let dry_pixel = [view.buf[0], view.buf[1], view.buf[2]];
        assert!(
            dry_pixel[0] > dry_pixel[2] + 30,
            "expected warm sand pixel when hide_water is enabled: {dry_pixel:?}"
        );
    }
}
