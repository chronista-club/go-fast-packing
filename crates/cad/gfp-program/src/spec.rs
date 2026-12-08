use serde::{Deserialize, Serialize};

use crate::zoning::ZoningKind;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DesignSpec {
    pub project_name: String,
    pub metadata: Metadata,
    pub site: SiteSpec,
    pub principles: Vec<Principle>,
    pub programs: Vec<ProgramSpec>,
    pub courtyard: Option<CourtyardSpec>,
    pub section: Option<SectionSpec>,
    pub materials: Option<MaterialsSpec>,
    pub visual_axes: Vec<VisualAxisSpec>,
    pub references: Option<ReferencesSpec>,
    pub budget: Option<BudgetSpec>,
    pub test_objectives: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Metadata {
    pub location: Option<String>,
    pub owner_archetype: Option<String>,
    pub design_date: Option<String>,
    pub target_completion: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SiteSpec {
    pub area_tsubo: Option<f64>,
    pub area_sqm: Option<f64>,
    pub dimensions: Option<(f64, f64)>,
    pub zoning: Option<ZoningKind>,
    pub bcr: Option<f64>,
    pub far: Option<f64>,
    pub height_limit_m: Option<f64>,
    pub access_side: Option<String>,
    pub estimated_land_price_jpy_per_tsubo: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Principle {
    pub name: String,
    pub dna: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProgramSpec {
    pub name: String,
    pub level_m: f64,
    pub level_end_m: Option<f64>,
    pub area_tsubo: Option<f64>,
    pub wing: Option<String>,
    pub character: Option<String>,
    pub isolation: Option<String>,
    pub style: Option<String>,
    pub entrance: Option<String>,
    pub material_floor: Option<String>,
    pub material_walls: Option<String>,
    pub ceiling_height_m: Option<f64>,
    pub adjacent_to: Vec<String>,
    pub facing: Option<String>,
    pub access_from: Option<String>,
    pub access_via: Option<String>,
    pub connects_to: Option<Connection>,
    pub soundproofing: Option<String>,
    pub features: Vec<String>,
    pub opening: Option<OpeningSpec>,
    pub kind: Option<String>,
    pub access: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Connection {
    pub target: String,
    pub via: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OpeningSpec {
    pub target: String,
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CourtyardSpec {
    pub topology: String,
    pub center_depth_m: f64,
    pub function: String,
    pub viewable_from: Option<String>,
    pub opening_sky_percent: Option<f64>,
    pub elements: Vec<CourtyardElement>,
    pub sky_light_to_basement: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CourtyardElement {
    pub name: String,
    pub position: Option<String>,
    pub age_years: Option<u32>,
    pub strategy: Option<String>,
    pub size_m: Option<(f64, f64)>,
    pub feature: Option<String>,
    pub pattern: Option<String>,
    pub count: Option<u32>,
    pub coverage: Option<String>,
    pub moss_species: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SectionSpec {
    pub topography: Option<String>,
    pub roof: Option<RoofSpec>,
    pub floor: Option<SectionFloorSpec>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RoofSpec {
    pub style: Option<String>,
    pub material: Option<String>,
    pub peak_height_m: Option<f64>,
    pub base_height_m: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SectionFloorSpec {
    pub strategy: Option<String>,
    pub no_stairs: bool,
    pub gradient_only: bool,
    pub levels_m: Vec<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MaterialsSpec {
    pub primary: Option<String>,
    pub external_skin: Vec<FaceMaterial>,
    pub internal: InternalMaterials,
    pub details: DetailMaterials,
    pub floor_by_room: Vec<FloorByRoom>,
    pub forbidden: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FaceMaterial {
    pub face: String,
    pub finish: Option<String>,
    pub opening: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InternalMaterials {
    pub wall_base: Option<String>,
    pub wall_accent: Option<String>,
    pub ceiling: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DetailMaterials {
    pub metal: Vec<String>,
    pub wood: Vec<String>,
    pub paper: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FloorByRoom {
    pub material: String,
    pub rooms: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VisualAxisSpec {
    pub name: String,
    pub from: String,
    pub to: String,
    pub passes: Vec<String>,
    pub floor: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReferencesSpec {
    pub architect_primary: Option<String>,
    pub architect_alternates: Vec<String>,
    pub acoustic_design: Option<String>,
    pub influences: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BudgetSpec {
    pub currency: Option<String>,
    pub land: Option<u64>,
    pub building: Option<u64>,
    pub design_fee: Option<u64>,
    pub landscape: Option<u64>,
    pub misc: Option<u64>,
    pub total: Option<u64>,
}
