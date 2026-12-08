pub mod material;
pub mod units;

pub mod blueprint;
pub mod building;
pub mod floor;
pub mod grid;
pub mod project;
pub mod site;

pub mod ceiling;
pub mod column;
pub mod connector;
pub mod opening;
pub mod railing;
pub mod slab;
pub mod wall;

pub mod area_zone;
pub mod fire_compartment;
pub mod space;

#[cfg(feature = "test-support")]
pub mod fixtures;
#[cfg(feature = "test-support")]
pub mod golden;

pub use material::{
    ClosureMode, Finish, FireCompartmentKind, FireRatingKind, InteriorFireResistance,
    SmokeExhaustKind, StructuralMaterial, WallMaterial,
};
pub use units::{Point2D, Point3D, polygon_area_sqm, polygon_perimeter};

pub use blueprint::{
    BpAssets, BpChange, BpDrawingRef, BpHistory, BpLegal, BpLegalArticle, BpMaterialLibrary,
    BpMetadata, BpMetric, BpModelRef, BpRevision, BpSimplifiedRef,
};
pub use building::{Building, BuildingMetadata};
pub use floor::Floor;
pub use grid::{GridAxis, GridSystem};
pub use project::Project;
pub use project::{DesignIntent, DesignPrinciple, DesignReferences};
pub use project::{
    GdmLlmInterpretation, GdmRevision, GdmSite, GdmSiteBoundary, GdmSource, GdmSourceDxf,
    GdmSourcePdf, GfpProject,
};
pub use site::{Boundary, BoundaryKind, GroundLevel, Site};

pub use ceiling::Ceiling;
pub use column::{Column, ColumnSection};
pub use connector::{Connector, ConnectorEndpoint, Ramp};
pub use opening::{EffectiveRatio, EmergencyEntranceKind, FireRating, Opening, OpeningKind};
pub use railing::{Railing, RailingKind};
pub use slab::{Slab, SlabKind, SlabOpening};
pub use wall::{Wall, WallKind};

pub use area_zone::{AreaZone, AreaZoneKind, VolumeRatioTarget};
pub use fire_compartment::{FireCompartment, SmokeZone};
pub use space::{Space, SpaceFinishes, SpaceUseType};

pub mod drawing;
