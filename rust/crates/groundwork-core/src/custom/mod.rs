//! User-defined custom terrains, objects, plants, and paintable layers.

pub mod layer;
pub mod material;
pub mod object;
pub mod plants;

pub use layer::{
    vanilla_minecraft_ores, CaveFillMode, CaveLayer, CeilingMode, CustomLayer, CustomObjectLayer,
    EdgeShape, FloorMode, GroundCoverLayer, NoiseVariation, OreDistribution, OreEntry, OresLayer,
    PlantsLayer, DEFAULT_OBJECT_SPARSITY,
};
pub use material::{BlockSpec, CustomTerrain, MaterialMode, MaterialRow, MixedMaterial};
pub use object::{
    CollideMode, CustomObject, LeafDecayMode, ObjectBlock, ObjectError, ObjectPlacement,
    ReplaceUnderground, WaterlogMode,
};
pub use plants::{PlantEntry, PlantKind, PlantSpecies};
