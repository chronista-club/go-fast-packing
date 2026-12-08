use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::accuracy::Expected;
use crate::error::{PdfError, Result};

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub schema_version: String,
    #[serde(default)]
    pub samples: Vec<Sample>,
    #[serde(default)]
    pub references: HashMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Sample {
    pub id: String,
    pub category: String,
    pub title: String,
    pub primary_pdf: String,
    #[serde(default)]
    pub page_index: usize,
    #[serde(default)]
    pub pages: Vec<usize>,
    #[serde(default)]
    pub cad_file: Option<String>,
    #[serde(default)]
    pub scale: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub expected: ManifestExpected,
    #[serde(default)]
    pub compliance_layers: ComplianceLayers,
    #[serde(default)]
    pub secondary_pdfs: Vec<SecondaryPdf>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SecondaryPdf {
    pub kind: String,
    pub path: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ManifestExpected {
    pub building_area_sqm: Option<f64>,
    pub total_floor_area_sqm: Option<f64>,
    pub floor_area_sqm: Option<f64>,
    pub sales_floor_area_sqm: Option<f64>,
    pub wall_count_min: Option<usize>,
    pub space_count_min: Option<usize>,
    pub site_area_sqm: Option<f64>,
    pub unit_cost_jpy_per_tsubo: Option<f64>,
}

impl From<&ManifestExpected> for Expected {
    fn from(m: &ManifestExpected) -> Self {
        Self {
            building_area_sqm: m.building_area_sqm,
            total_floor_area_sqm: m.total_floor_area_sqm,
            floor_area_sqm: m.floor_area_sqm,
            wall_count_min: m.wall_count_min,
            space_count_min: m.space_count_min,
            site_area_sqm: m.site_area_sqm,
            unit_cost_jpy_per_tsubo: m.unit_cost_jpy_per_tsubo,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ComplianceLayers {
    #[serde(default)]
    pub national: Vec<String>,
    #[serde(default)]
    pub regional: Vec<String>,
    #[serde(default)]
    pub authority: Vec<String>,
    #[serde(default)]
    pub inspector: Vec<String>,
    #[serde(default)]
    pub company: Vec<String>,
}

impl ComplianceLayers {
    pub fn is_empty(&self) -> bool {
        self.national.is_empty()
            && self.regional.is_empty()
            && self.authority.is_empty()
            && self.inspector.is_empty()
            && self.company.is_empty()
    }
}

impl Manifest {
    pub fn load(path: &Path) -> Result<Self> {
        let content = std::fs::read_to_string(path)
            .map_err(|e| PdfError::Open(format!("manifest 読込失敗 {:?}: {}", path, e)))?;
        toml::from_str(&content)
            .map_err(|e| PdfError::Extract(format!("manifest パース失敗: {}", e)))
    }
}

impl Sample {
    pub fn pdf_path(&self, fixtures_root: &Path) -> PathBuf {
        fixtures_root.join(&self.primary_pdf)
    }

    pub fn secondary_pdf_path(&self, fixtures_root: &Path, kind: &str) -> Option<PathBuf> {
        self.secondary_pdfs
            .iter()
            .find(|s| s.kind == kind)
            .map(|s| fixtures_root.join(&s.path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_minimal_manifest() {
        let toml = r#"
schema_version = "1.0"

[[samples]]
id = "test-001"
category = "residential"
title = "テスト住宅"
primary_pdf = "residential/test.pdf"

[samples.expected]
floor_area_sqm = 100.0
wall_count_min = 4

[samples.compliance_layers]
national = ["building-code"]
regional = ["tokyo"]
"#;
        let m: Manifest = toml::from_str(toml).unwrap();
        assert_eq!(m.samples.len(), 1);
        let s = &m.samples[0];
        assert_eq!(s.id, "test-001");
        assert_eq!(s.expected.floor_area_sqm, Some(100.0));
        assert_eq!(s.compliance_layers.national, vec!["building-code"]);
        assert_eq!(s.compliance_layers.regional, vec!["tokyo"]);
        assert!(s.compliance_layers.authority.is_empty());
    }

    #[test]
    fn test_expected_conversion() {
        let m = ManifestExpected {
            building_area_sqm: Some(100.0),
            floor_area_sqm: Some(80.0),
            ..Default::default()
        };
        let e: Expected = (&m).into();
        assert_eq!(e.building_area_sqm, Some(100.0));
        assert_eq!(e.floor_area_sqm, Some(80.0));
    }

    #[test]
    fn test_compliance_layers_empty() {
        let cl = ComplianceLayers::default();
        assert!(cl.is_empty());
    }

    #[test]
    fn test_load_actual_manifest() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("sample")
            .join("fixtures")
            .join("manifest.toml");
        let m = Manifest::load(&path).expect("parse manifest");
        assert!(!m.samples.is_empty());
        println!("loaded {} samples", m.samples.len());
    }
}
