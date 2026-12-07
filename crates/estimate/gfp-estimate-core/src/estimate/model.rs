//! 図面抽出から積算へ渡す建築モデルの契約。
use super::{BuildingProfile, BuildingUse, StructureType, default_scope};
use serde::{Deserialize, Serialize};

// ──────────────────────────────────────────────────────────────────────────
// LLM建築家 出力契約 (docs/ESTIMATE-EXTRACTION-LOOP.md §3)
//
// 図面から「数理モデル＋数量」を起こす ②抽出 ステージの、LLM → 決定論エンジン の契約。
// - 単価は契約に入れない (決定論が所有＝単価=共有層)
// - 実測 (measured) は読めたものだけ。value=None なら エンジンが幾何から導出 (override-or-derive)
// - 各値の confidence が 対話ループのゲート信号 (high=自動 / low=要批准)
// ──────────────────────────────────────────────────────────────────────────

/// confidence レベル — 対話ループのゲート信号
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    High,
    Medium,
    Low,
}

/// 実測値 (読めなければ value=None → エンジンが幾何から導出する)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Measurement {
    pub value: Option<f64>,
    #[serde(default)]
    pub source: String,
    pub confidence: Confidence,
}

/// 建具 (員数を持つ)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fitting {
    pub mark: String,
    pub kind: String,
    pub count: u32,
    #[serde(default)]
    pub source: String,
}

fn default_stories() -> u32 {
    1
}
fn unit_factor() -> f64 {
    1.0
}

/// 物件メタ
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectMeta {
    pub name: String,
    #[serde(rename = "use")]
    pub use_type: BuildingUse,
    #[serde(default = "default_stories")]
    pub stories: u32,
    #[serde(default)]
    pub structure: String,
}

/// 第1層: 幾何パラメトリック
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Geometry {
    pub floor_area_m2: f64,
    #[serde(default)]
    pub building_area_m2: f64,
    pub perimeter_m: f64,
    #[serde(default)]
    pub eave_height_m: f64,
    #[serde(default)]
    pub ceiling_height_m: f64,
}

/// 第2層: 主要実測オーバーライド (読めた工種だけ)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Measured {
    #[serde(default)]
    pub steel_tonnage_t: Option<Measurement>,
    #[serde(default)]
    pub roof_m2: Option<Measurement>,
    #[serde(default)]
    pub ext_wall_alc_m2: Option<Measurement>,
    #[serde(default)]
    pub electrical_kva: Option<Measurement>,
    #[serde(default)]
    pub fittings: Vec<Fitting>,
}

/// 用途特有スコープ (用途テンプレートに直結)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScopeFlags {
    #[serde(default)]
    pub compressed_air_piping: bool,
    #[serde(default)]
    pub large_floor_pac: u32,
    #[serde(default)]
    pub heavy_shutters: u32,
}

/// 価格の前提 (時点)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriceBasis {
    pub as_of: String,
    #[serde(default)]
    pub source: String,
    pub confidence: Confidence,
}

/// 地域係数
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegionFactor {
    #[serde(default)]
    pub pref: String,
    #[serde(default = "unit_factor")]
    pub labor: f64,
    #[serde(default = "unit_factor")]
    pub transport: f64,
    pub confidence: Confidence,
}

/// 法令プロファイル
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Regulation {
    pub name: String,
    #[serde(default)]
    pub applies: bool,
    #[serde(default)]
    pub source: String,
    pub confidence: Confidence,
}

/// 外部環境 (AIが confidence付きで提案、人が批准)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalContext {
    pub price_basis: PriceBasis,
    pub region_factor: RegionFactor,
    #[serde(default)]
    pub regulations: Vec<Regulation>,
    /// 担当者の批准。None/空 のうちは「計算開始」不可 (対話ループの納得ゲート)
    #[serde(default)]
    pub ratified_by: Option<String>,
}

/// LLM建築家の出力契約 (②抽出 の成果物)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchitectModel {
    pub project: ProjectMeta,
    pub geometry: Geometry,
    #[serde(default)]
    pub measured: Measured,
    #[serde(default)]
    pub scope: ScopeFlags,
    pub context: ExternalContext,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub open_questions: Vec<String>,
}

impl ArchitectModel {
    /// `BuildingProfile` から既定の契約を組む (後方互換シム用)。
    /// 実測なし・既定コンテキスト、用途スコープは用途から導出する。
    pub(super) fn from_profile(name: &str, p: &BuildingProfile) -> Self {
        let perimeter_m = 2.0 * (p.width_mm + p.depth_mm) / 1000.0;
        let eave = match p.use_type {
            BuildingUse::Factory | BuildingUse::Warehouse => 6.5,
            _ => 5.5,
        };
        ArchitectModel {
            project: ProjectMeta {
                name: name.to_string(),
                use_type: p.use_type,
                stories: p.stories,
                structure: p.structure.json_name().to_string(),
            },
            geometry: Geometry {
                floor_area_m2: p.floor_area_m2,
                building_area_m2: p.floor_area_m2,
                perimeter_m,
                eave_height_m: eave,
                ceiling_height_m: 0.0,
            },
            measured: Measured::default(),
            scope: default_scope(p),
            context: ExternalContext {
                price_basis: PriceBasis {
                    as_of: String::new(),
                    source: "全国標準単価DB".to_string(),
                    confidence: Confidence::Medium,
                },
                region_factor: RegionFactor {
                    pref: String::new(),
                    labor: 1.0,
                    transport: 1.0,
                    confidence: Confidence::Low,
                },
                regulations: Vec::new(),
                ratified_by: None,
            },
            notes: Vec::new(),
            open_questions: Vec::new(),
        }
    }

    /// 決定論エンジンの入力 `BuildingProfile` を取り出す (内包)。
    /// 現エンジンは外周を `2*(width+depth)/1000` で計算するため、`perimeter_m` を
    /// 再現する等価な width/depth に変換する (width=depth=perimeter*250 で外周一致)。
    pub fn to_building_profile(&self) -> BuildingProfile {
        let half = self.geometry.perimeter_m * 250.0;
        BuildingProfile {
            floor_area_m2: self.geometry.floor_area_m2,
            width_mm: half,
            depth_mm: half,
            stories: self.project.stories,
            use_type: self.project.use_type,
            structure: StructureType::parse_lenient(&self.project.structure),
        }
    }

    /// 担当者が外部環境を批准済みか (= 計算開始可能か)。
    /// 計算開始ゲート。対話UX (spec §5、step5) で消費する。
    #[allow(dead_code)]
    pub fn is_ratified(&self) -> bool {
        self.context
            .ratified_by
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
    }
}
