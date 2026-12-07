//! design-spec.kdl の Rust struct 表現 (中間 layer)。
//!
//! KDL 構造体に 1:1 で map する。すべて serde 化 (JSON dump 用)。

use serde::{Deserialize, Serialize};

use crate::zoning::ZoningKind;

/// design-spec.kdl のトップレベル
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

/// 敷地スペック (A1: bcr/far/height-limit/zoning は P3.1/P3.10 で対応済)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SiteSpec {
    pub area_tsubo: Option<f64>,
    pub area_sqm: Option<f64>,
    pub dimensions: Option<(f64, f64)>, // (w, d) in meters
    /// 用途地域 (都市計画法第 8 条 13 種、 P3.10 で type-safe 化)
    pub zoning: Option<ZoningKind>,
    pub bcr: Option<f64>,
    pub far: Option<f64>,
    pub height_limit_m: Option<f64>,
    pub access_side: Option<String>,
    pub estimated_land_price_jpy_per_tsubo: Option<f64>,
}

/// A9: 設計原則。Project.design_intentへ保持し、原則別の幾何評価は未実装。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Principle {
    pub name: String,
    pub dna: Option<String>,
}

/// プログラム。Space、Ramp接続、配置のsoft意図評価へ渡す。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProgramSpec {
    pub name: String,
    pub level_m: f64,
    /// A4: Space.level_rangeへ転写する段差レンジ（入力はm）。
    pub level_end_m: Option<f64>,
    pub area_tsubo: Option<f64>,
    /// A7: wing grouping (北/西/東棟)
    pub wing: Option<String>,
    /// A2: intent layer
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
    /// A3: ramp connector
    pub connects_to: Option<Connection>,
    /// A10: 遮音性能
    pub soundproofing: Option<String>,
    /// A10: free-form タグ (vision-pro-space 等)
    pub features: Vec<String>,
    pub opening: Option<OpeningSpec>,
    pub kind: Option<String>, // KDL の type="..." (Rust の予約語回避)
    pub access: Option<String>,
}

/// A3: 接続 + via 種別 (ramp 強制等)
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

/// A5: 中庭 = 純粋 void。空隙の型は対応済み、地形・植栽の詳細は未生成。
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

/// A10: section 戦略 (rolling 屋根 / no-stairs 等は未対応)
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

/// A8: 素材戦略。primary/室別仕上げの転写と、配布済み素材のforbidden照合に対応。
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

/// A6: 視覚軸 (cad-core 未対応 → solver の hard constraint 候補)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VisualAxisSpec {
    pub name: String,
    pub from: String,
    pub to: String,
    pub passes: Vec<String>,
    /// P3.6 (Floor-cross axis): 視覚軸の "principal view plane" Floor level (m)。
    /// 指定された場合、obstacle 判定を exact level 一致に絞る (mezzanine view plane を
    /// 表現)。None = 現状動作 (level >= 0.0 の地上 Floor 全部を obstacle 候補)。
    pub floor: Option<f64>,
}

/// A9: 参照建築家 (intent layer)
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
