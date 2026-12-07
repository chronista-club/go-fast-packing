//! プロジェクト（最上位）
//!
//! 1つのプロジェクトは複数の敷地を持ち得る。
//! 通常の確認申請は1敷地1プロジェクト。
//!
//! ## Legacy Project vs GfpProject (GFP Blueprint v0.1)
//!
//! - **`Project`** (既存): 複数 Site + Site 内 Building の階層。業務フロー全体を扱う。
//! - **`GfpProject`** (GFP Blueprint v0.1): 1 Project = 1 Building + 付帯メタ。
//!   GFP Format (KDL) で成文化、外部連携の共通契約とする。
//!
//! 2 つは**異なる粒度**。GfpProject は「1 つの建物提案」を表現する最小 SSOT 単位で、
//! Legacy Project は「1 つの案件 (multi-site 対応)」を表現する業務単位。

use chrono::{DateTime, Utc};
use club_kdl::{KdlDeserialize, KdlSerialize};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::building::Building;
use crate::site::Site;
use crate::units::Point2D;

/// プロジェクト
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: Uuid,
    /// プロジェクト名（例: "〇〇店舗新築工事"）
    pub name: String,
    /// 施主
    pub client: Option<String>,
    /// 設計者
    pub designer: Option<String>,
    /// 敷地（通常は1つ）
    pub sites: Vec<Site>,
    /// 設計意図 (A9、design-spec の principles/references 由来) (P5.1)。
    /// solver 出力の評価 rubric や提案書生成の文脈として使う。None = 意図情報なし
    #[serde(default)]
    pub design_intent: Option<DesignIntent>,
    /// 作成日時
    pub created_at: DateTime<Utc>,
    /// 更新日時
    pub updated_at: DateTime<Utc>,
}

/// 設計意図 (A9)。design-spec の principles / references を Project metadata
/// として persist する。幾何には影響しない純粋な intent layer。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DesignIntent {
    /// 設計原則 (例: "program-heterogeneity" dna="OMA")
    pub principles: Vec<DesignPrinciple>,
    /// 参照建築家・影響
    pub references: Option<DesignReferences>,
}

/// 設計原則 1 項目。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DesignPrinciple {
    pub name: String,
    /// 系譜タグ (例: "OMA", "HdM", "Tane+Kuma", "hybrid")
    pub dna: Option<String>,
}

/// 参照建築家・影響 (A9)。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DesignReferences {
    pub architect_primary: Option<String>,
    pub architect_alternates: Vec<String>,
    pub acoustic_design: Option<String>,
    pub influences: Vec<String>,
}

impl Project {
    pub fn new(name: impl Into<String>) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::now_v7(),
            name: name.into(),
            client: None,
            designer: None,
            sites: Vec::new(),
            design_intent: None,
            created_at: now,
            updated_at: now,
        }
    }

    /// 敷地を追加
    pub fn add_site(&mut self, site: Site) {
        self.sites.push(site);
        self.updated_at = Utc::now();
    }

    /// 最初の敷地（参照）
    pub fn primary_site(&self) -> Option<&Site> {
        self.sites.first()
    }

    /// 最初の敷地（可変参照）
    pub fn primary_site_mut(&mut self) -> Option<&mut Site> {
        self.sites.first_mut()
    }
}

// ============================================================
// GFP Blueprint v0.1 top-level (GfpProject)
// ============================================================
//
// docs/GFP-BLUEPRINT.md の仕様に対応する KDL シリアライズ可能な SSOT 単位。
// 1 GfpProject = 1 Building (Legacy Project とは粒度が異なる)。

/// GFP Project (GFP Blueprint v0.1) — KDL-first SSOT
#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "project")]
pub struct GfpProject {
    #[kdl(property)]
    pub id: String,
    #[kdl(property)]
    pub name: String,
    #[kdl(child)]
    pub source: Option<GdmSource>,
    #[kdl(child(name = "llm-interpretation"))]
    pub llm_interpretation: Option<GdmLlmInterpretation>,
    #[kdl(children)]
    pub revisions: Vec<GdmRevision>,
    #[kdl(child)]
    pub site: Option<GdmSite>,
    #[kdl(child)]
    pub building: Building,
}

impl GfpProject {
    pub fn new(name: impl Into<String>, building: Building) -> Self {
        Self {
            id: Uuid::now_v7().to_string(),
            name: name.into(),
            source: None,
            llm_interpretation: None,
            revisions: Vec::new(),
            site: None,
            building,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "source")]
pub struct GdmSource {
    #[kdl(child)]
    pub pdf: Option<GdmSourcePdf>,
    #[kdl(child)]
    pub dxf: Option<GdmSourceDxf>,
}

#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "pdf")]
pub struct GdmSourcePdf {
    #[kdl(property)]
    pub path: String,
    #[kdl(property(rename = "page-index"))]
    pub page_index: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "dxf")]
pub struct GdmSourceDxf {
    #[kdl(property)]
    pub path: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "llm-interpretation")]
pub struct GdmLlmInterpretation {
    #[kdl(property(rename = "scale-mm-per-pt"))]
    pub scale_mm_per_pt: Option<f64>,
    #[kdl(property(rename = "detected-module-mm"))]
    pub detected_module_mm: Option<f64>,
    #[kdl(property)]
    pub confidence: Option<f64>,
    #[kdl(child, unwrap_arg)]
    pub model: Option<String>,
    #[kdl(child, unwrap_arg)]
    pub iteration: Option<u32>,
    #[kdl(child, unwrap_arg)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "revision")]
pub struct GdmRevision {
    #[kdl(property)]
    pub at: String,
    #[kdl(property)]
    pub author: String,
    #[kdl(property)]
    pub note: Option<String>,
}

/// 敷地 (GFP Blueprint 版 — Legacy Site とは別の「必要十分」セット)
#[derive(Debug, Clone, Default, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "site")]
pub struct GdmSite {
    #[kdl(property(rename = "area-m2"))]
    pub area_m2: Option<f64>,
    #[kdl(property)]
    pub address: Option<String>,
    #[kdl(child)]
    pub boundary: Option<GdmSiteBoundary>,
    /// 用途地域 (建築基準法第48条、日本語表記)
    #[kdl(child(name = "usage-zone"), unwrap_arg)]
    pub usage_zone: Option<String>,
    /// 建蔽率上限 (%)
    #[kdl(child(name = "coverage-limit-pct"), unwrap_arg)]
    pub coverage_limit_pct: Option<f64>,
    /// 容積率上限 (%)
    #[kdl(child(name = "far-limit-pct"), unwrap_arg)]
    pub far_limit_pct: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "boundary")]
pub struct GdmSiteBoundary {
    #[kdl(children)]
    pub points: Vec<Point2D>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_project_creation() {
        let proj = Project::new("テストプロジェクト");
        assert_eq!(proj.name, "テストプロジェクト");
        assert!(proj.sites.is_empty());
    }

    #[test]
    fn gfp_project_round_trips_minimal() {
        use club_kdl::{from_str, to_string_pretty};
        let building = Building::new("Test Building");
        let project = GfpProject::new("Test Project", building);
        let kdl = to_string_pretty(&project).unwrap();
        assert!(kdl.contains("project"));
        assert!(kdl.contains("Test Project"));

        let restored: GfpProject = from_str(&kdl).unwrap();
        assert_eq!(restored.name, "Test Project");
        assert_eq!(restored.building.name, "Test Building");
    }
}
