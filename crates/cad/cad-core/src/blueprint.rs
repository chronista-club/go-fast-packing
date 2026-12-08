use club_kdl::{KdlDeserialize, KdlSerialize};
use serde::{Deserialize, Serialize};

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

#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "model-ref")]
pub struct BpModelRef {
    #[kdl(property)]
    pub format: String,
    #[kdl(property)]
    pub path: String,
    #[kdl(property)]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "drawing-ref")]
pub struct BpDrawingRef {
    #[kdl(property)]
    pub format: String,
    #[kdl(property)]
    pub path: String,
    #[kdl(property(rename = "page-index"))]
    pub page_index: Option<usize>,
    #[kdl(property)]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "simplified-ref")]
pub struct BpSimplifiedRef {
    #[kdl(property)]
    pub format: String,
    #[kdl(property)]
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "material-library")]
pub struct BpMaterialLibrary {
    #[kdl(property)]
    pub format: String,
    #[kdl(property(rename = "ref"))]
    pub reference: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "legal")]
pub struct BpLegal {
    #[kdl(children)]
    pub articles: Vec<BpLegalArticle>,
}

#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "article")]
pub struct BpLegalArticle {
    #[kdl(property)]
    pub law: String,
    #[kdl(property)]
    pub number: String,
    #[kdl(property)]
    pub title: Option<String>,
    #[kdl(property)]
    pub compliance: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "history")]
pub struct BpHistory {
    #[kdl(children)]
    pub revisions: Vec<BpRevision>,
}

#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "revision")]
pub struct BpRevision {
    #[kdl(property)]
    pub id: u32,
    #[kdl(property)]
    pub at: String,
    #[kdl(property)]
    pub by: String,
    #[kdl(children(name = "change"))]
    pub changes: Vec<BpChange>,
    #[kdl(children(name = "metric"))]
    pub metrics: Vec<BpMetric>,
}

#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "change")]
pub struct BpChange {
    #[kdl(property(rename = "type"))]
    pub change_type: String,
    #[kdl(property)]
    pub summary: Option<String>,
}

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

#[derive(Debug, Clone, Default, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "metadata")]
pub struct BpMetadata {
    #[kdl(child, unwrap_arg)]
    pub name: Option<String>,
    #[kdl(child, unwrap_arg)]
    pub slug: Option<String>,
    #[kdl(child(name = "blueprint-version"), unwrap_arg)]
    pub blueprint_version: Option<String>,
    #[kdl(child(name = "gfp-format"), unwrap_arg)]
    pub gfp_format: Option<String>,
    #[kdl(child(name = "gfp-format-version"), unwrap_arg)]
    pub gfp_format_version: Option<u32>,
    #[kdl(child(name = "created-at"), unwrap_arg)]
    pub created_at: Option<String>,
    #[kdl(child(name = "updated-at"), unwrap_arg)]
    pub updated_at: Option<String>,
}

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
