//! GFP Format (.gfp) top-level group types
//!
//! `.gfp` ファイルは KDL superset として、単一テキストに複数 top-level group を
//! 並べる構造 (docs/GFP-BLUEPRINT.md §9 参照):
//!
//! ```text
//! project  { ... }   // 既存 GfpProject (project.rs)
//! assets   { ... }   // BpAssets — 派生物 pointer
//! legal    { ... }   // BpLegal — 法規参照
//! history  { ... }   // BpHistory — revision chain
//! metadata { ... }   // BpMetadata — file-level info
//! ```
//!
//! 各型は `#[derive(KdlDeserialize, KdlSerialize)]` で個別に KDL 往復可能。
//! ドキュメント全体 (複数 top-level) の parse は将来 `GfpBlueprint::parse()` で提供予定。

use club_kdl::{KdlDeserialize, KdlSerialize};
use serde::{Deserialize, Serialize};

// ────────────────────────────────────────────────────────────
// assets — 派生物 pointer 集合
// ────────────────────────────────────────────────────────────

/// GFP Format top-level group: `assets { ... }`
///
/// Building の派生ファイル (.glb / .usdz / .ifc / .dxf / .pdf 等) への pointer。
/// GFP Blueprint 本体は text で完結するが、3D メッシュや PDF は外部ファイル参照。
#[derive(Debug, Clone, Default, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "assets")]
pub struct BpAssets {
    #[kdl(children(name = "model-ref"))]
    pub models: Vec<BpModelRef>,
    #[kdl(children(name = "drawing-ref"))]
    pub drawings: Vec<BpDrawingRef>,
    #[kdl(children(name = "simplified-ref"))]
    pub simplified: Vec<BpSimplifiedRef>,
    #[kdl(children(name = "material-library"))]
    pub material_libraries: Vec<BpMaterialLibrary>,
}

/// `model-ref format="glb" path="..." sha256="..."` — 3D メッシュ派生
#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "model-ref")]
pub struct BpModelRef {
    /// "glb" | "gltf" | "usdz" | "usd" | "ifc"
    #[kdl(property)]
    pub format: String,
    #[kdl(property)]
    pub path: String,
    #[kdl(property)]
    pub sha256: Option<String>,
}

/// `drawing-ref format="pdf" path="..." page-index=22` — 意匠図 PDF / DXF 参照
#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "drawing-ref")]
pub struct BpDrawingRef {
    /// "pdf" | "dxf" | "dwg"
    #[kdl(property)]
    pub format: String,
    #[kdl(property)]
    pub path: String,
    #[kdl(property(rename = "page-index"))]
    pub page_index: Option<usize>,
    #[kdl(property)]
    pub sha256: Option<String>,
}

/// `simplified-ref format="json" path="..."` — LLM が扱いやすい簡易形式
#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "simplified-ref")]
pub struct BpSimplifiedRef {
    /// "json" | "yaml"
    #[kdl(property)]
    pub format: String,
    #[kdl(property)]
    pub path: String,
}

/// `material-library format="usd" ref="..."` — 共通 material library 参照 (USD layer)
#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "material-library")]
pub struct BpMaterialLibrary {
    /// "usd" | "json"
    #[kdl(property)]
    pub format: String,
    #[kdl(property(rename = "ref"))]
    pub reference: String,
}

// ────────────────────────────────────────────────────────────
// legal — 法規参照
// ────────────────────────────────────────────────────────────

/// GFP Format top-level group: `legal { ... }`
///
/// Axis C (制縁) の in-file 表現。建基法・都市計画法・消防法 等の article を列挙。
#[derive(Debug, Clone, Default, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "legal")]
pub struct BpLegal {
    #[kdl(children)]
    pub articles: Vec<BpLegalArticle>,
}

/// `article law="建築基準法" number="第53条" title="建蔽率制限" compliance="pass"`
#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "article")]
pub struct BpLegalArticle {
    #[kdl(property)]
    pub law: String,
    #[kdl(property)]
    pub number: String,
    #[kdl(property)]
    pub title: Option<String>,
    /// "pass" | "fail" | "review-required" | "not-applicable"
    #[kdl(property)]
    pub compliance: Option<String>,
}

// ────────────────────────────────────────────────────────────
// history — revision chain (Axis B 承認の物理形)
// ────────────────────────────────────────────────────────────

/// GFP Format top-level group: `history { ... }`
///
/// AI 生成・人間承認の履歴を時系列で格納。Axis B (責任 chain) の具現化。
#[derive(Debug, Clone, Default, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "history")]
pub struct BpHistory {
    #[kdl(children)]
    pub revisions: Vec<BpRevision>,
}

/// `revision id=1 at="2026-04-15T10:00:00Z" by="LLM 建築家" { change ... metric ... }`
#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "revision")]
pub struct BpRevision {
    #[kdl(property)]
    pub id: u32,
    /// ISO 8601 timestamp
    #[kdl(property)]
    pub at: String,
    /// 実施者 (LLM 建築家 / 森 (建築家) 等)
    #[kdl(property)]
    pub by: String,
    #[kdl(children(name = "change"))]
    pub changes: Vec<BpChange>,
    #[kdl(children(name = "metric"))]
    pub metrics: Vec<BpMetric>,
}

/// `change type="initial" summary="..."`
#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "change")]
pub struct BpChange {
    /// "initial" | "review" | "approved" | "rejected" | "revision-requested"
    #[kdl(property(rename = "type"))]
    pub change_type: String,
    #[kdl(property)]
    pub summary: Option<String>,
}

/// `metric name="建築面積" value-m2=2165.2 diff-pct=+0.06`
#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "metric")]
pub struct BpMetric {
    #[kdl(property)]
    pub name: String,
    #[kdl(property(rename = "value-m2"))]
    pub value_m2: Option<f64>,
    #[kdl(property(rename = "diff-pct"))]
    pub diff_pct: Option<f64>,
}

// ────────────────────────────────────────────────────────────
// metadata — file-level info
// ────────────────────────────────────────────────────────────

/// GFP Format top-level group: `metadata { ... }`
#[derive(Debug, Clone, Default, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "metadata")]
pub struct BpMetadata {
    #[kdl(child, unwrap_arg)]
    pub name: Option<String>,
    /// URL-safe 短縮子 (例: "residence14")
    #[kdl(child, unwrap_arg)]
    pub slug: Option<String>,
    #[kdl(child(name = "blueprint-version"), unwrap_arg)]
    pub blueprint_version: Option<String>,
    /// "KDL" (現在の唯一の実装)
    #[kdl(child(name = "gfp-format"), unwrap_arg)]
    pub gfp_format: Option<String>,
    /// schema 版番号 (偶数=公式 / 奇数=実験)
    #[kdl(child(name = "gfp-format-version"), unwrap_arg)]
    pub gfp_format_version: Option<u32>,
    #[kdl(child(name = "created-at"), unwrap_arg)]
    pub created_at: Option<String>,
    #[kdl(child(name = "updated-at"), unwrap_arg)]
    pub updated_at: Option<String>,
}

// ────────────────────────────────────────────────────────────
// tests — round-trip (KDL ↔ Rust)
// ────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assets_round_trip() {
        let src = r#"assets {
    model-ref format="glb" path="/viewer/models/residence14.glb" sha256="abc"
    model-ref format="usdz" path="/viewer/models/residence14.usdz"
    drawing-ref format="pdf" path="sample/意匠図.pdf" page-index=22
}"#;
        let parsed: BpAssets = club_kdl::from_str(src).expect("parse assets");
        assert_eq!(parsed.models.len(), 2);
        assert_eq!(parsed.models[0].format, "glb");
        assert_eq!(parsed.models[1].format, "usdz");
        assert_eq!(parsed.drawings.len(), 1);
        assert_eq!(parsed.drawings[0].page_index, Some(22));
    }

    #[test]
    fn legal_round_trip() {
        let src = r#"legal {
    article law="建築基準法" number="第53条" title="建蔽率制限" compliance="pass"
    article law="消防法" number="第8条" compliance="not-applicable"
}"#;
        let parsed: BpLegal = club_kdl::from_str(src).expect("parse legal");
        assert_eq!(parsed.articles.len(), 2);
        assert_eq!(parsed.articles[0].law, "建築基準法");
        assert_eq!(parsed.articles[0].title.as_deref(), Some("建蔽率制限"));
    }

    #[test]
    fn history_round_trip() {
        let src = r#"history {
    revision id=1 at="2026-04-15T10:00:00Z" by="LLM 建築家" {
        change type="initial" summary="PDF から生成"
        metric name="建築面積" value-m2=2165.2 diff-pct=0.06
    }
}"#;
        let parsed: BpHistory = club_kdl::from_str(src).expect("parse history");
        assert_eq!(parsed.revisions.len(), 1);
        let rev = &parsed.revisions[0];
        assert_eq!(rev.id, 1);
        assert_eq!(rev.by, "LLM 建築家");
        assert_eq!(rev.changes.len(), 1);
        assert_eq!(rev.changes[0].change_type, "initial");
        assert_eq!(rev.metrics[0].value_m2, Some(2165.2));
    }

    #[test]
    fn metadata_round_trip() {
        let src = r#"metadata {
    name "コンパクト住宅 (住宅14)"
    slug "residence14"
    blueprint-version "0.1"
    gfp-format "KDL"
    gfp-format-version 2
    created-at "2026-04-15T10:00:00Z"
}"#;
        let parsed: BpMetadata = club_kdl::from_str(src).expect("parse metadata");
        assert_eq!(parsed.slug.as_deref(), Some("residence14"));
        assert_eq!(parsed.gfp_format_version, Some(2));
    }
}
