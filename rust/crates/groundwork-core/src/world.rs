//! A world. Port of the data side of WorldPainter's `World2`.

use crate::custom::{CustomLayer, CustomTerrain};
use crate::dimension::{Dimension, DimensionKind};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameMode {
    Survival,
    Creative,
    Adventure,
    Spectator,
    Hardcore,
}

impl GameMode {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "survival" => GameMode::Survival,
            "creative" => GameMode::Creative,
            "adventure" => GameMode::Adventure,
            "spectator" => GameMode::Spectator,
            "hardcore" => GameMode::Hardcore,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct World {
    pub name: String,
    pub seed: u64,
    /// Spawn point in world x/y (Minecraft x/z).
    pub spawn: (i32, i32),
    pub game_mode: GameMode,
    pub allow_cheats: bool,
    /// Whether vanilla structures generate outside the painted area.
    pub map_features: bool,
    dimensions: Vec<Dimension>,
    /// User-defined custom terrain materials bound to `Terrain::Custom1..=Custom96`.
    pub custom_terrains: Vec<CustomTerrain>,
    /// User-defined paintable custom layers (Objects, GroundCover, Plants, Cave, Ores).
    pub custom_layers: Vec<CustomLayer>,
    /// Source Minecraft save directory when this world was imported from an existing map.
    pub imported_from: Option<PathBuf>,
    /// Whether Frost exports graduated snow layers (`minecraft:snow[layers=1..=8]`) matching sub-block heights.
    pub smooth_snow: bool,
}

impl World {
    /// Reassembles a world from saved v1/v2 parts (before custom assets and `imported_from`).
    pub(crate) fn from_parts(
        name: String,
        seed: u64,
        spawn: (i32, i32),
        game_mode: GameMode,
        allow_cheats: bool,
        map_features: bool,
        dimensions: Vec<Dimension>,
    ) -> Self {
        Self::from_v3(
            name,
            seed,
            spawn,
            game_mode,
            allow_cheats,
            map_features,
            dimensions,
            Vec::new(),
            Vec::new(),
        )
    }

    /// Reassembles a world from saved v3 parts (before `imported_from` and `smooth_snow`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_v3(
        name: String,
        seed: u64,
        spawn: (i32, i32),
        game_mode: GameMode,
        allow_cheats: bool,
        map_features: bool,
        dimensions: Vec<Dimension>,
        custom_terrains: Vec<CustomTerrain>,
        custom_layers: Vec<CustomLayer>,
    ) -> Self {
        Self::from_v4(
            name,
            seed,
            spawn,
            game_mode,
            allow_cheats,
            map_features,
            dimensions,
            custom_terrains,
            custom_layers,
            None,
        )
    }

    /// Reassembles a world from saved v4 parts (before `smooth_snow` existed).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_v4(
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
    ) -> Self {
        World {
            name,
            seed,
            spawn,
            game_mode,
            allow_cheats,
            map_features,
            dimensions,
            custom_terrains,
            custom_layers,
            imported_from,
            smooth_snow: false,
        }
    }

    pub fn new(name: impl Into<String>, seed: u64, overworld: Dimension) -> Self {
        assert_eq!(overworld.kind, DimensionKind::Overworld);
        World {
            name: name.into(),
            seed,
            spawn: (0, 0),
            game_mode: GameMode::Survival,
            allow_cheats: false,
            map_features: true,
            dimensions: vec![overworld],
            custom_terrains: Vec::new(),
            custom_layers: Vec::new(),
            imported_from: None,
            smooth_snow: false,
        }
    }

    pub fn dimension(&self, kind: DimensionKind) -> Option<&Dimension> {
        self.dimensions.iter().find(|d| d.kind == kind)
    }

    pub fn dimension_mut(&mut self, kind: DimensionKind) -> Option<&mut Dimension> {
        self.dimensions.iter_mut().find(|d| d.kind == kind)
    }

    pub fn dimensions(&self) -> &[Dimension] {
        &self.dimensions
    }

    /// Adds or replaces a dimension.
    pub fn set_dimension(&mut self, dimension: Dimension) {
        self.dimensions.retain(|d| d.kind != dimension.kind);
        self.dimensions.push(dimension);
        self.dimensions.sort_by_key(|d| d.kind as u8);
    }

    pub fn remove_dimension(&mut self, kind: DimensionKind) -> Option<Dimension> {
        if kind == DimensionKind::Overworld {
            return None;
        }
        let i = self.dimensions.iter().position(|d| d.kind == kind)?;
        Some(self.dimensions.remove(i))
    }

    /// Looks up a configured custom terrain by its `1..=96` slot index.
    pub fn custom_terrain(&self, slot: u8) -> Option<&CustomTerrain> {
        self.custom_terrains.iter().find(|t| t.slot == slot)
    }

    /// Inserts or replaces the custom terrain configuration for `terrain.slot`.
    pub fn set_custom_terrain(&mut self, terrain: CustomTerrain) {
        self.custom_terrains.retain(|t| t.slot != terrain.slot);
        self.custom_terrains.push(terrain);
        self.custom_terrains.sort_by_key(|t| t.slot);
    }

    /// Removes the custom terrain configuration for `slot`, if present.
    pub fn remove_custom_terrain(&mut self, slot: u8) -> Option<CustomTerrain> {
        let pos = self.custom_terrains.iter().position(|t| t.slot == slot)?;
        Some(self.custom_terrains.remove(pos))
    }

    /// Looks up a configured custom layer by its id.
    pub fn custom_layer(&self, id: &str) -> Option<&CustomLayer> {
        self.custom_layers.iter().find(|l| l.id() == id)
    }

    /// Adds a custom layer if no layer with the same id already exists.
    pub fn add_custom_layer(&mut self, layer: CustomLayer) -> bool {
        if self.custom_layers.iter().any(|l| l.id() == layer.id()) {
            return false;
        }
        self.custom_layers.push(layer);
        true
    }

    /// Replaces an existing custom layer with the same id, returning `true` if found.
    pub fn update_custom_layer(&mut self, layer: CustomLayer) -> bool {
        if let Some(slot) = self.custom_layers.iter_mut().find(|l| l.id() == layer.id()) {
            *slot = layer;
            true
        } else {
            false
        }
    }

    /// Removes a custom layer by id and strips its `"custom:<id>"` data from every tile
    /// in every dimension.
    pub fn remove_custom_layer(&mut self, id: &str) -> Option<CustomLayer> {
        let pos = self.custom_layers.iter().position(|l| l.id() == id)?;
        let removed = self.custom_layers.remove(pos);
        let key = removed.layer_key();
        for dim in &mut self.dimensions {
            dim.remove_layer(&key);
        }
        Some(removed)
    }
}
