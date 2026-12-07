//! gfp-cad コアライブラリ
//!
//! openBIM (IFC 2.3.0.1) サブセットとして設計された軽量BIMモデル。
//! 国交省「BIM図面審査における入出力基準 (令和8年3月24日版)」の意匠分野を網羅。
//!
//! # 階層構造
//!
//! ```text
//! Project
//!   └─ Site                敷地 (意-001〜003)
//!       ├─ Boundary[]      敷地境界線
//!       ├─ GroundLevel     地盤面
//!       └─ Building[]
//!           ├─ GridSystem  通り芯 (意-004)
//!           └─ Floor[]
//!               ├─ Wall[]         壁 (意-006/007)
//!               ├─ Column[]       柱 (意-008)
//!               ├─ Slab[]         床/屋根/庇 (意-009)
//!               ├─ Ceiling[]      天井 (意-010)
//!               ├─ Opening[]      開口部 (意-011/017/018)
//!               ├─ Railing[]      手すり (意-019)
//!               ├─ Space[]        空間 (意-012)
//!               ├─ AreaZone[]     求積領域 (意-013/014)
//!               └─ FireCompartment[]  防火区画 (意-015/016)
//! ```

pub mod material;
pub mod units;

// Core hierarchy
pub mod blueprint;
pub mod building;
pub mod floor;
pub mod grid;
pub mod project;
pub mod site;

// Building elements (意-006〜011, 019)
pub mod ceiling;
pub mod column;
pub mod connector;
pub mod opening;
pub mod railing;
pub mod slab;
pub mod wall;

// Spaces and zones (意-012〜016)
pub mod area_zone;
pub mod fire_compartment;
pub mod space;

// テスト支援 (test-support feature 時のみ)。派生層 golden テストの
// 「正典 fixture」+ golden-file 比較ヘルパ。通常ビルドには含まれない。
#[cfg(feature = "test-support")]
pub mod fixtures;
#[cfg(feature = "test-support")]
pub mod golden;

// Re-exports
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
