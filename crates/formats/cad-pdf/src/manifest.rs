//! フィクスチャマニフェスト (fixtures/manifest.toml) の読み込み
//!
//! サンプルPDFのメタデータ、期待値、所属するコンプライアンス層を
//! 単一の TOML ファイルから読み込む。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::accuracy::Expected;
use crate::error::{PdfError, Result};

/// `fixtures/manifest.toml` 全体
#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub schema_version: String,
    #[serde(default)]
    pub samples: Vec<Sample>,
    #[serde(default)]
    pub references: HashMap<String, String>,
}

/// 1 サンプル = 1 PDF (+ 補助PDF)
#[derive(Debug, Clone, Deserialize)]
pub struct Sample {
    pub id: String,
    pub category: String,
    pub title: String,
    /// メイン PDF (通常は平面図)
    pub primary_pdf: String,
    /// 解析対象ページ (0-indexed、default 0)
    #[serde(default)]
    pub page_index: usize,
    /// 複数階 PDF の各階ページ (0-indexed)
    /// 指定されている場合、各ページを別の Floor として集計し延床面積を正確化。
    /// 例: `pages = [22, 23]` → 1F と 2F を別 Floor として解析。
    /// 空なら `page_index` のみ使用。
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
    /// 補助 PDF (敷地図・立面図・断面図など)
    #[serde(default)]
    pub secondary_pdfs: Vec<SecondaryPdf>,
}

/// 補助 PDF 定義 (kind = "site_plan" | "elevation" | "section" | "survey")
#[derive(Debug, Clone, Deserialize)]
pub struct SecondaryPdf {
    pub kind: String,
    pub path: String,
}

/// 期待値 (数値・最小値等)
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ManifestExpected {
    pub building_area_sqm: Option<f64>,
    pub total_floor_area_sqm: Option<f64>,
    pub floor_area_sqm: Option<f64>,
    pub sales_floor_area_sqm: Option<f64>,
    pub wall_count_min: Option<usize>,
    pub space_count_min: Option<usize>,
    /// 敷地面積 (m²)、敷地図から抽出される期待値
    pub site_area_sqm: Option<f64>,
    /// 坪単価 (円/坪)、未指定なら category ベースのデフォルト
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

/// サンプルが所属するコンプライアンス層 (複数可)
///
/// 各層は規則IDの文字列リスト。IDは `fixtures/rules/<layer>/<id>.toml` に対応。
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

    pub fn all_layers(&self) -> Vec<(&'static str, &[String])> {
        vec![
            ("national", &self.national[..]),
            ("regional", &self.regional[..]),
            ("authority", &self.authority[..]),
            ("inspector", &self.inspector[..]),
            ("company", &self.company[..]),
        ]
    }
}

impl Manifest {
    /// マニフェストファイルをロード
    pub fn load(path: &Path) -> Result<Self> {
        let content = std::fs::read_to_string(path)
            .map_err(|e| PdfError::Open(format!("manifest 読込失敗 {:?}: {}", path, e)))?;
        toml::from_str(&content)
            .map_err(|e| PdfError::Extract(format!("manifest パース失敗: {}", e)))
    }

    /// サンプル id で検索
    pub fn find_sample(&self, id: &str) -> Option<&Sample> {
        self.samples.iter().find(|s| s.id == id)
    }
}

impl Sample {
    /// PDF の絶対パスを解決
    pub fn pdf_path(&self, fixtures_root: &Path) -> PathBuf {
        fixtures_root.join(&self.primary_pdf)
    }

    /// 指定 kind の補助 PDF を探す (kind: "site_plan", "elevation" 等)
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
