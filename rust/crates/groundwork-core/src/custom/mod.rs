//! User-defined custom terrains, objects, plants, and paintable layers.

pub mod layer;
pub mod material;
pub mod object;
pub mod plants;

pub use layer::{
    CustomLayer, CustomObjectLayer, EdgeShape, GroundCoverLayer, PlantsLayer,
    DEFAULT_OBJECT_SPARSITY,
};
pub use material::{BlockSpec, CustomTerrain, MaterialMode, MaterialRow, MixedMaterial};
pub use object::{CustomObject, ObjectBlock, ObjectError};
pub use plants::{PlantEntry, PlantKind, PlantSpecies};
