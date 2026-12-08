use chrono::{DateTime, Utc};
use club_kdl::{KdlDeserialize, KdlSerialize};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::building::Building;
use crate::site::Site;
use crate::units::Point2D;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: Uuid,
    pub name: String,
    pub client: Option<String>,
    pub designer: Option<String>,
    pub sites: Vec<Site>,
    #[serde(default)]
    pub design_intent: Option<DesignIntent>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DesignIntent {
    pub principles: Vec<DesignPrinciple>,
    pub references: Option<DesignReferences>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DesignPrinciple {
    pub name: String,
    pub dna: Option<String>,
}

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

    pub fn add_site(&mut self, site: Site) {
        self.sites.push(site);
        self.updated_at = Utc::now();
    }

    pub fn primary_site(&self) -> Option<&Site> {
        self.sites.first()
    }
}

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

#[derive(Debug, Clone, Default, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "site")]
pub struct GdmSite {
    #[kdl(property(rename = "area-m2"))]
    pub area_m2: Option<f64>,
    #[kdl(property)]
    pub address: Option<String>,
    #[kdl(child)]
    pub boundary: Option<GdmSiteBoundary>,
    #[kdl(child(name = "usage-zone"), unwrap_arg)]
    pub usage_zone: Option<String>,
    #[kdl(child(name = "coverage-limit-pct"), unwrap_arg)]
    pub coverage_limit_pct: Option<f64>,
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
