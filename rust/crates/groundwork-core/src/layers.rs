//! Layers: per-column values painted on top of the terrain.
//!
//! Port of the subset of `org.pepsoft.worldpainter.layers` that the Rust
//! exporter supports so far. Ids match the Java layer names.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DataSize {
    /// On/off.
    Bit,
    /// 0..=15.
    Nibble,
    /// 0..=255.
    Byte,
}

impl DataSize {
    pub fn max_value(self) -> u8 {
        match self {
            DataSize::Bit => 1,
            DataSize::Nibble => 15,
            DataSize::Byte => 255,
        }
    }
}

/// Geometric pattern used when drawing a non-surface layer as a map overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OverlayPattern {
    /// Intensity-scaled ordered stipple flecks (e.g. underground ore pockets).
    Stipple,
    /// Diagonal hatch stripes (e.g. underground caverns).
    DiagonalHatch,
    /// Cross-hatch grid (e.g. annotation layers such as ReadOnly).
    CrossHatch,
    /// Smooth translucent colour wash without a geometric pattern.
    SolidTint,
}

/// Display metadata for rendering a non-surface layer as a map overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OverlayStyle {
    /// Base RGB accent colour for the overlay.
    pub colour: [u8; 3],
    /// Geometric pattern layered over the subtle wash tint so overlapping
    /// overlays remain visually distinct.
    pub pattern: OverlayPattern,
}

#[derive(Debug, PartialEq, Eq, Hash)]
pub struct LayerDef {
    pub id: &'static str,
    pub description: &'static str,
    pub size: DataSize,
    pub default: u8,
    /// Overlay appearance for layers with no direct surface block representation.
    pub overlay: Option<OverlayStyle>,
}

pub const FROST: &LayerDef = &LayerDef {
    id: "Frost",
    description: "snow on land and ice on top of water",
    size: DataSize::Bit,
    default: 0,
    overlay: None,
};
pub const VOID: &LayerDef = &LayerDef {
    id: "Void",
    description: "no blocks at all in the column",
    size: DataSize::Bit,
    default: 0,
    overlay: None,
};
pub const FLOOD_WITH_LAVA: &LayerDef = &LayerDef {
    id: "FloodWithLava",
    description: "the column is flooded with lava instead of water",
    size: DataSize::Bit,
    default: 0,
    overlay: None,
};
pub const BIOME: &LayerDef = &LayerDef {
    id: "Biome",
    description: "biome id (see list_biomes); 255 means automatic",
    size: DataSize::Byte,
    default: crate::biomes::BIOME_AUTO,
    overlay: None,
};

/// Port of `DeciduousForest`: oak and birch trees. Density 0–15; a column
/// gets a tree with probability (density² + 1) / 1280, as in Java.
pub const DECIDUOUS: &LayerDef = &LayerDef {
    id: "Deciduous",
    description: "a deciduous forest of oak and birch trees; 0–15 sets the density",
    size: DataSize::Nibble,
    default: 0,
    overlay: None,
};
/// Port of `PineForest`: spruce trees, same density rule.
pub const PINE: &LayerDef = &LayerDef {
    id: "Pine",
    description: "a pine forest of spruce trees; 0–15 sets the density",
    size: DataSize::Nibble,
    default: 0,
    overlay: None,
};

/// Port of `Resources`: pockets of ores, dirt, gravel, water and lava in the
/// subsurface. 0–15; 8 gives WorldPainter's default ore amounts.
pub const RESOURCES: &LayerDef = &LayerDef {
    id: "Resources",
    description:
        "underground ores, dirt, gravel, water and lava pockets; 8 is normal, 15 is twice as rich",
    size: DataSize::Nibble,
    default: 0,
    overlay: Some(OverlayStyle {
        colour: [0xff, 0xb4, 0x14],
        pattern: OverlayPattern::Stipple,
    }),
};
/// Port of `Caverns`: large 3D-noise caves below the top layer.
pub const CAVERNS: &LayerDef = &LayerDef {
    id: "Caverns",
    description: "underground caverns; 0–15 sets how much of the rock is hollowed out",
    size: DataSize::Nibble,
    default: 0,
    overlay: Some(OverlayStyle {
        colour: [0xe8, 0x20, 0x76],
        pattern: OverlayPattern::DiagonalHatch,
    }),
};
/// Port of `ReadOnly`: marks chunks to leave untouched when merging with a Minecraft map.
pub const READ_ONLY: &LayerDef = &LayerDef {
    id: "ReadOnly",
    description: "Protect chunks from edits when merging with a Minecraft map",
    size: DataSize::Bit,
    default: 0,
    overlay: Some(OverlayStyle {
        colour: [0xc8, 0x1e, 0x1e],
        pattern: OverlayPattern::CrossHatch,
    }),
};

pub const ALL: [&LayerDef; 9] = [
    FROST,
    VOID,
    FLOOD_WITH_LAVA,
    BIOME,
    DECIDUOUS,
    PINE,
    RESOURCES,
    CAVERNS,
    READ_ONLY,
];

pub const TREE_LAYERS: [&LayerDef; 2] = [DECIDUOUS, PINE];

/// Non-surface layers rendered as visual overlays when `LayerOverlay::All` is active.
pub const OVERLAY_LAYERS: [&LayerDef; 3] = [RESOURCES, CAVERNS, READ_ONLY];

pub fn find(id: &str) -> Option<&'static LayerDef> {
    ALL.iter().copied().find(|l| l.id.eq_ignore_ascii_case(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_layer_registered_and_findable() {
        assert_eq!(ALL.len(), 9);
        assert_eq!(OVERLAY_LAYERS.len(), 3);
        assert_eq!(find("ReadOnly"), Some(READ_ONLY));
        assert_eq!(find("readonly"), Some(READ_ONLY));
        assert_eq!(READ_ONLY.size, DataSize::Bit);
        assert_eq!(READ_ONLY.default, 0);
        assert_eq!(
            READ_ONLY.overlay,
            Some(OverlayStyle {
                colour: [0xc8, 0x1e, 0x1e],
                pattern: OverlayPattern::CrossHatch,
            })
        );
    }
}
