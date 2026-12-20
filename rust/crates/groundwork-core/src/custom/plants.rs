//! Built-in Minecraft 1.21 plant catalogue for custom Plants layers.

use serde::{Deserialize, Serialize};

/// Placement geometry of a plant species.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PlantKind {
    /// Single block on top of the surface (e.g. short grass, poppy, wheat).
    Single,
    /// Two-block tall plant with `half=lower` and `half=upper` (e.g. tall grass, sunflower).
    Double,
    /// Vertically stacked column up to `max_growth` blocks (e.g. sugar cane, cactus, bamboo).
    Stack,
    /// Floats on top of water surface (e.g. lily pad).
    Floating,
    /// Placed underwater on the seafloor (e.g. seagrass, kelp).
    Underwater,
}

/// Built-in Minecraft 1.21 plant species selectable in a [`super::PlantsLayer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PlantSpecies {
    // Grasses & ferns
    ShortGrass,
    TallGrass,
    Fern,
    LargeFern,
    // Wildflowers
    Dandelion,
    Poppy,
    BlueOrchid,
    Allium,
    AzureBluet,
    RedTulip,
    OrangeTulip,
    WhiteTulip,
    PinkTulip,
    OxeyeDaisy,
    Cornflower,
    LilyOfTheValley,
    WitherRose,
    Torchflower,
    PinkPetals,
    // Double flowers
    Sunflower,
    Lilac,
    RoseBush,
    Peony,
    PitcherPlant,
    // Mushrooms
    BrownMushroom,
    RedMushroom,
    // Crops
    Wheat,
    Carrots,
    Potatoes,
    Beetroots,
    // Stackable & arid
    Bamboo,
    SugarCane,
    Cactus,
    DeadBush,
    SweetBerryBush,
    // Aquatic
    Seagrass,
    TallSeagrass,
    Kelp,
    LilyPad,
    // Nether
    CrimsonFungus,
    WarpedFungus,
    CrimsonRoots,
    WarpedRoots,
    NetherSprouts,
    // Pale garden
    OpenEyeblossom,
    ClosedEyeblossom,
}

struct PlantMeta {
    id: &'static str,
    name: &'static str,
    category: &'static str,
    block_id: &'static str,
    kind: PlantKind,
    max_growth: u8,
}

impl PlantSpecies {
    /// All built-in plant species in catalogue order.
    pub const ALL: &'static [PlantSpecies] = &[
        PlantSpecies::ShortGrass,
        PlantSpecies::TallGrass,
        PlantSpecies::Fern,
        PlantSpecies::LargeFern,
        PlantSpecies::Dandelion,
        PlantSpecies::Poppy,
        PlantSpecies::BlueOrchid,
        PlantSpecies::Allium,
        PlantSpecies::AzureBluet,
        PlantSpecies::RedTulip,
        PlantSpecies::OrangeTulip,
        PlantSpecies::WhiteTulip,
        PlantSpecies::PinkTulip,
        PlantSpecies::OxeyeDaisy,
        PlantSpecies::Cornflower,
        PlantSpecies::LilyOfTheValley,
        PlantSpecies::WitherRose,
        PlantSpecies::Torchflower,
        PlantSpecies::PinkPetals,
        PlantSpecies::Sunflower,
        PlantSpecies::Lilac,
        PlantSpecies::RoseBush,
        PlantSpecies::Peony,
        PlantSpecies::PitcherPlant,
        PlantSpecies::BrownMushroom,
        PlantSpecies::RedMushroom,
        PlantSpecies::Wheat,
        PlantSpecies::Carrots,
        PlantSpecies::Potatoes,
        PlantSpecies::Beetroots,
        PlantSpecies::Bamboo,
        PlantSpecies::SugarCane,
        PlantSpecies::Cactus,
        PlantSpecies::DeadBush,
        PlantSpecies::SweetBerryBush,
        PlantSpecies::Seagrass,
        PlantSpecies::TallSeagrass,
        PlantSpecies::Kelp,
        PlantSpecies::LilyPad,
        PlantSpecies::CrimsonFungus,
        PlantSpecies::WarpedFungus,
        PlantSpecies::CrimsonRoots,
        PlantSpecies::WarpedRoots,
        PlantSpecies::NetherSprouts,
        PlantSpecies::OpenEyeblossom,
        PlantSpecies::ClosedEyeblossom,
    ];

    const fn meta(self) -> PlantMeta {
        use PlantKind::*;
        match self {
            PlantSpecies::ShortGrass => PlantMeta {
                id: "short_grass",
                name: "Short Grass",
                category: "Grasses",
                block_id: "minecraft:short_grass",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::TallGrass => PlantMeta {
                id: "tall_grass",
                name: "Tall Grass",
                category: "Grasses",
                block_id: "minecraft:tall_grass",
                kind: Double,
                max_growth: 0,
            },
            PlantSpecies::Fern => PlantMeta {
                id: "fern",
                name: "Fern",
                category: "Grasses",
                block_id: "minecraft:fern",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::LargeFern => PlantMeta {
                id: "large_fern",
                name: "Large Fern",
                category: "Grasses",
                block_id: "minecraft:large_fern",
                kind: Double,
                max_growth: 0,
            },
            PlantSpecies::Dandelion => PlantMeta {
                id: "dandelion",
                name: "Dandelion",
                category: "Flowers",
                block_id: "minecraft:dandelion",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::Poppy => PlantMeta {
                id: "poppy",
                name: "Poppy",
                category: "Flowers",
                block_id: "minecraft:poppy",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::BlueOrchid => PlantMeta {
                id: "blue_orchid",
                name: "Blue Orchid",
                category: "Flowers",
                block_id: "minecraft:blue_orchid",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::Allium => PlantMeta {
                id: "allium",
                name: "Allium",
                category: "Flowers",
                block_id: "minecraft:allium",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::AzureBluet => PlantMeta {
                id: "azure_bluet",
                name: "Azure Bluet",
                category: "Flowers",
                block_id: "minecraft:azure_bluet",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::RedTulip => PlantMeta {
                id: "red_tulip",
                name: "Red Tulip",
                category: "Flowers",
                block_id: "minecraft:red_tulip",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::OrangeTulip => PlantMeta {
                id: "orange_tulip",
                name: "Orange Tulip",
                category: "Flowers",
                block_id: "minecraft:orange_tulip",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::WhiteTulip => PlantMeta {
                id: "white_tulip",
                name: "White Tulip",
                category: "Flowers",
                block_id: "minecraft:white_tulip",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::PinkTulip => PlantMeta {
                id: "pink_tulip",
                name: "Pink Tulip",
                category: "Flowers",
                block_id: "minecraft:pink_tulip",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::OxeyeDaisy => PlantMeta {
                id: "oxeye_daisy",
                name: "Oxeye Daisy",
                category: "Flowers",
                block_id: "minecraft:oxeye_daisy",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::Cornflower => PlantMeta {
                id: "cornflower",
                name: "Cornflower",
                category: "Flowers",
                block_id: "minecraft:cornflower",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::LilyOfTheValley => PlantMeta {
                id: "lily_of_the_valley",
                name: "Lily of the Valley",
                category: "Flowers",
                block_id: "minecraft:lily_of_the_valley",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::WitherRose => PlantMeta {
                id: "wither_rose",
                name: "Wither Rose",
                category: "Flowers",
                block_id: "minecraft:wither_rose",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::Torchflower => PlantMeta {
                id: "torchflower",
                name: "Torchflower",
                category: "Flowers",
                block_id: "minecraft:torchflower",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::PinkPetals => PlantMeta {
                id: "pink_petals",
                name: "Pink Petals",
                category: "Flowers",
                block_id: "minecraft:pink_petals",
                kind: Single,
                max_growth: 3,
            },
            PlantSpecies::Sunflower => PlantMeta {
                id: "sunflower",
                name: "Sunflower",
                category: "Double Flowers",
                block_id: "minecraft:sunflower",
                kind: Double,
                max_growth: 0,
            },
            PlantSpecies::Lilac => PlantMeta {
                id: "lilac",
                name: "Lilac",
                category: "Double Flowers",
                block_id: "minecraft:lilac",
                kind: Double,
                max_growth: 0,
            },
            PlantSpecies::RoseBush => PlantMeta {
                id: "rose_bush",
                name: "Rose Bush",
                category: "Double Flowers",
                block_id: "minecraft:rose_bush",
                kind: Double,
                max_growth: 0,
            },
            PlantSpecies::Peony => PlantMeta {
                id: "peony",
                name: "Peony",
                category: "Double Flowers",
                block_id: "minecraft:peony",
                kind: Double,
                max_growth: 0,
            },
            PlantSpecies::PitcherPlant => PlantMeta {
                id: "pitcher_plant",
                name: "Pitcher Plant",
                category: "Double Flowers",
                block_id: "minecraft:pitcher_plant",
                kind: Double,
                max_growth: 0,
            },
            PlantSpecies::BrownMushroom => PlantMeta {
                id: "brown_mushroom",
                name: "Brown Mushroom",
                category: "Mushrooms",
                block_id: "minecraft:brown_mushroom",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::RedMushroom => PlantMeta {
                id: "red_mushroom",
                name: "Red Mushroom",
                category: "Mushrooms",
                block_id: "minecraft:red_mushroom",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::Wheat => PlantMeta {
                id: "wheat",
                name: "Wheat",
                category: "Crops",
                block_id: "minecraft:wheat",
                kind: Single,
                max_growth: 7,
            },
            PlantSpecies::Carrots => PlantMeta {
                id: "carrots",
                name: "Carrots",
                category: "Crops",
                block_id: "minecraft:carrots",
                kind: Single,
                max_growth: 7,
            },
            PlantSpecies::Potatoes => PlantMeta {
                id: "potatoes",
                name: "Potatoes",
                category: "Crops",
                block_id: "minecraft:potatoes",
                kind: Single,
                max_growth: 7,
            },
            PlantSpecies::Beetroots => PlantMeta {
                id: "beetroots",
                name: "Beetroots",
                category: "Crops",
                block_id: "minecraft:beetroots",
                kind: Single,
                max_growth: 3,
            },
            PlantSpecies::Bamboo => PlantMeta {
                id: "bamboo",
                name: "Bamboo",
                category: "Tall & Arid",
                block_id: "minecraft:bamboo",
                kind: Stack,
                max_growth: 12,
            },
            PlantSpecies::SugarCane => PlantMeta {
                id: "sugar_cane",
                name: "Sugar Cane",
                category: "Tall & Arid",
                block_id: "minecraft:sugar_cane",
                kind: Stack,
                max_growth: 3,
            },
            PlantSpecies::Cactus => PlantMeta {
                id: "cactus",
                name: "Cactus",
                category: "Tall & Arid",
                block_id: "minecraft:cactus",
                kind: Stack,
                max_growth: 3,
            },
            PlantSpecies::DeadBush => PlantMeta {
                id: "dead_bush",
                name: "Dead Bush",
                category: "Tall & Arid",
                block_id: "minecraft:dead_bush",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::SweetBerryBush => PlantMeta {
                id: "sweet_berry_bush",
                name: "Sweet Berry Bush",
                category: "Tall & Arid",
                block_id: "minecraft:sweet_berry_bush",
                kind: Single,
                max_growth: 3,
            },
            PlantSpecies::Seagrass => PlantMeta {
                id: "seagrass",
                name: "Seagrass",
                category: "Aquatic",
                block_id: "minecraft:seagrass",
                kind: Underwater,
                max_growth: 0,
            },
            PlantSpecies::TallSeagrass => PlantMeta {
                id: "tall_seagrass",
                name: "Tall Seagrass",
                category: "Aquatic",
                block_id: "minecraft:tall_seagrass",
                kind: Underwater,
                max_growth: 0,
            },
            PlantSpecies::Kelp => PlantMeta {
                id: "kelp",
                name: "Kelp",
                category: "Aquatic",
                block_id: "minecraft:kelp",
                kind: Underwater,
                max_growth: 8,
            },
            PlantSpecies::LilyPad => PlantMeta {
                id: "lily_pad",
                name: "Lily Pad",
                category: "Aquatic",
                block_id: "minecraft:lily_pad",
                kind: Floating,
                max_growth: 0,
            },
            PlantSpecies::CrimsonFungus => PlantMeta {
                id: "crimson_fungus",
                name: "Crimson Fungus",
                category: "Nether",
                block_id: "minecraft:crimson_fungus",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::WarpedFungus => PlantMeta {
                id: "warped_fungus",
                name: "Warped Fungus",
                category: "Nether",
                block_id: "minecraft:warped_fungus",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::CrimsonRoots => PlantMeta {
                id: "crimson_roots",
                name: "Crimson Roots",
                category: "Nether",
                block_id: "minecraft:crimson_roots",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::WarpedRoots => PlantMeta {
                id: "warped_roots",
                name: "Warped Roots",
                category: "Nether",
                block_id: "minecraft:warped_roots",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::NetherSprouts => PlantMeta {
                id: "nether_sprouts",
                name: "Nether Sprouts",
                category: "Nether",
                block_id: "minecraft:nether_sprouts",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::OpenEyeblossom => PlantMeta {
                id: "open_eyeblossom",
                name: "Open Eyeblossom",
                category: "Pale Garden",
                block_id: "minecraft:open_eyeblossom",
                kind: Single,
                max_growth: 0,
            },
            PlantSpecies::ClosedEyeblossom => PlantMeta {
                id: "closed_eyeblossom",
                name: "Closed Eyeblossom",
                category: "Pale Garden",
                block_id: "minecraft:closed_eyeblossom",
                kind: Single,
                max_growth: 0,
            },
        }
    }

    pub const fn id(self) -> &'static str {
        self.meta().id
    }

    pub const fn name(self) -> &'static str {
        self.meta().name
    }

    pub const fn category(self) -> &'static str {
        self.meta().category
    }

    pub const fn block_id(self) -> &'static str {
        self.meta().block_id
    }

    pub const fn kind(self) -> PlantKind {
        self.meta().kind
    }

    pub const fn max_growth(self) -> u8 {
        self.meta().max_growth
    }

    /// Finds a plant species by short id, Minecraft block id, or display name (case-insensitive).
    pub fn find(query: &str) -> Option<Self> {
        let q = query.trim();
        let stripped = q.strip_prefix("minecraft:").unwrap_or(q);
        Self::ALL.iter().copied().find(|s| {
            s.id().eq_ignore_ascii_case(stripped)
                || s.block_id().eq_ignore_ascii_case(q)
                || s.name().eq_ignore_ascii_case(q)
        })
    }
}

/// Weighted plant entry in a [`super::PlantsLayer`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlantEntry {
    pub species: PlantSpecies,
    pub weight: u32,
    pub min_growth: u8,
    pub max_growth: u8,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn plant_catalogue_is_complete_and_unique() {
        assert!(PlantSpecies::ALL.len() >= 32);
        let mut ids = HashSet::new();
        for &s in PlantSpecies::ALL {
            assert!(ids.insert(s.id()), "duplicate id {}", s.id());
            assert!(s.block_id().starts_with("minecraft:"));
            assert!(!s.name().is_empty());
            assert!(!s.category().is_empty());
            assert_eq!(PlantSpecies::find(s.id()), Some(s));
            assert_eq!(PlantSpecies::find(s.block_id()), Some(s));
            assert_eq!(PlantSpecies::find(s.name()), Some(s));
        }
        assert_eq!(PlantSpecies::Wheat.max_growth(), 7);
        assert_eq!(PlantSpecies::LilyPad.kind(), PlantKind::Floating);
        assert_eq!(PlantSpecies::Kelp.kind(), PlantKind::Underwater);
        assert_eq!(PlantSpecies::Bamboo.kind(), PlantKind::Stack);
        assert_eq!(PlantSpecies::Sunflower.kind(), PlantKind::Double);
        assert_eq!(
            PlantSpecies::OpenEyeblossom.block_id(),
            "minecraft:open_eyeblossom"
        );
    }
}
