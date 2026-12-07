//! 積算 Screen の材料（`docs/PANE-MECHANISM.md` §7 S3）— **現在の積算セッションの全量**を GUI へ。
//!
//! S2 の [`crate::phases`] は工程の判定に要る数（明細数・要確定数）だけを配るが、積算 Screen は
//! 明細そのもの（工事種別・名称・数量・単価・金額・確度・根拠）と決定論クロスチェックの flags、
//! 束ねた資料（図面側の表示に使う `source_path` / `sha256`）が要る。同じ `sessions.json` を
//! 部分集合の serde で読む。工程と明細は [`crate::session_snapshot`] の同一スナップショットを使い、
//! 保存形式の版と金額（基本料 + 数量 × 単価の四捨五入）は `gfp-estimate-core` が所有する。
//! `gfp:estimate` は attach / スキャン後 / turn 完了 / 積算 MCP の変更系 tool の結果で配る。

use std::path::Path;

use serde::{Deserialize, Serialize};

#[cfg(test)]
use crate::echoes::workspace;
use crate::session_snapshot::{SessionsSnapshot, cmp_newest_first};

/// `gfp:estimate` の detail の中身。`session` = 現在のセッション（更新が最新のもの）。None = 無い。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct EstimateView {
    pub session: Option<SessionView>,
    /// `sessions.json` を読めなかった理由（版が新しい / 壊れている）。None = 読めた
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_error: Option<String>,
}

/// 積算セッション（gfp-estimate `EstimateSession` の表示用部分集合）。未知キーは無視。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionView {
    #[serde(default)]
    pub costing: Option<gfp_estimate_core::session::costing::Costing>,
    #[serde(default, skip_deserializing)]
    pub costing_review: Option<gfp_estimate_core::session::costing::Review>,
    #[serde(default)]
    pub quantity_calculations: Vec<gfp_estimate_core::session::quantity_calculation::Calculation>,
    #[serde(default, skip_deserializing)]
    pub quantity_calculation_reviews: Vec<gfp_estimate_core::session::quantity_calculation::Review>,
    #[serde(default)]
    pub strategy: Option<gfp_estimate_core::session::strategy::Strategy>,
    #[serde(default)]
    pub strategy_review: Option<gfp_estimate_core::session::strategy::Review>,
    #[serde(default)]
    pub premises: Vec<gfp_estimate_core::session::premise::Premise>,
    #[serde(default)]
    pub premise_reviews: Vec<gfp_estimate_core::session::premise::Review>,
    pub id: String,
    #[serde(default)]
    pub project_name: String,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub updated_at: String,
    /// 受領スナップショットの pin（L-3）。None = 未 pin
    #[serde(default)]
    pub snapshot_id: Option<String>,
    #[serde(default)]
    pub documents: Vec<DocumentView>,
    #[serde(default)]
    pub items: Vec<ItemView>,
    #[serde(default)]
    pub flags: Vec<FlagView>,
    #[serde(default)]
    pub confirmations: Vec<gfp_estimate_core::session::confirmation::Confirmation>,
}

/// 数量拾い用の記録有無。保存モデルへ書き戻さない。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuantityEvidence {
    pub value: Option<f64>,
    pub unit: Option<String>,
    pub confidence: Option<String>,
    pub legacy_confidence: Option<String>,
}

/// 束ねた資料（gfp-estimate `SessionDocument` の部分集合）。図面側はこの `source_path` を描く。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentView {
    #[serde(default)]
    pub size: Option<u64>,
    pub id: String,
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub is_primary: bool,
    /// 積算時の原本の sha256。台帳の現在値と違えば「差替後の図面」（L-4 の pdf_changed と同じ意味）
    #[serde(default)]
    pub sha256: Option<String>,
    /// 案件フォルダからの相対パス（L-3）。None = 案件外 / 旧データ（原本コピー）で、GUI は描けない
    #[serde(default)]
    pub source_path: Option<String>,
}

/// 明細 1 行（gfp-estimate `SessionItem` の部分集合 + `amount`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct ItemView {
    /// 選択したraw保存版に実在する数量欄。default値との混同を防ぐ表示専用情報。
    #[serde(default, skip_deserializing)]
    pub quantity_evidence: Option<QuantityEvidence>,
    pub id: String,
    /// 工事種別（= 表示時の section）
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub spec: String,
    #[serde(default)]
    pub quantity: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity_decimal: Option<String>,
    #[serde(default)]
    pub unit: String,
    /// 単価（円）
    #[serde(default)]
    pub unit_price: i64,
    /// 基本料（円）。None = 無し
    #[serde(default)]
    pub base_price: Option<i64>,
    /// 根拠メモ（出典の図番はここから拾う: GUI の `sheetRefsOf`）
    #[serde(default)]
    pub note: String,
    /// `confirmed` | `assumed` | `placeholder`。無ければ assumed（gfp-estimate の既定と同じ = 要確定側）
    #[serde(default = "default_confidence")]
    pub confidence: String,
    #[serde(default)]
    pub quantity_confidence: Option<gfp_estimate_core::session::ItemConfidence>,
    #[serde(default)]
    pub price_basis: Option<gfp_estimate_core::session::PriceBasis>,
    /// `unit_price_db` | `claude` | `manual`
    #[serde(default)]
    pub source: String,
    /// 金額（円）= 基本料 + round(数量 × 単価)。読み込み後に [`ItemView::amount_of`] で埋める
    #[serde(default, skip_deserializing)]
    pub amount: i64,
    /// 出典（sessions.json v3、gfp-estimate `SourceRef`）。空 = 未記録（GUI は note の図番 heuristics に倒す）
    #[serde(default)]
    pub sources: Vec<SourceRefView>,
}

impl<'de> Deserialize<'de> for ItemView {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let item = Self::deserialize(deserializer)?;
        if let Some(exact) = &item.quantity_decimal {
            gfp_estimate_core::money::exact_amount(
                item.quantity,
                exact,
                item.unit_price,
                item.base_price,
            )
            .map_err(serde::de::Error::custom)?;
        }
        Ok(item)
    }
}
impl Serialize for ItemView {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(exact) = &self.quantity_decimal {
            gfp_estimate_core::money::exact_amount(
                self.quantity,
                exact,
                self.unit_price,
                self.base_price,
            )
            .map_err(serde::ser::Error::custom)?;
        }
        Self::serialize(self, serializer)
    }
}

/// 明細の出典（gfp-estimate `SourceRef` の部分集合）。`document_id` → `documents[].source_path` で図面が決まる。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceRefView {
    pub document_id: String,
    /// 1 始まり
    #[serde(default)]
    pub page: u32,
    #[serde(default)]
    pub drawing_no: Option<String>,
    /// ページ比率 0–1、左上原点（RenderRegion と同じ）。None = ページ全体
    #[serde(default)]
    pub region: Option<SourceRegionView>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SourceRegionView {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

fn default_confidence() -> String {
    "assumed".to_string()
}

impl ItemView {
    /// gfp-estimate `SessionItem::amount()` と同じ規則（契約テストで固定）。
    fn amount_of(&self) -> i64 {
        if let Some(exact) = &self.quantity_decimal {
            gfp_estimate_core::money::exact_amount(
                self.quantity,
                exact,
                self.unit_price,
                self.base_price,
            )
            .expect("読取で検査した正確数量が必要です")
        } else {
            gfp_estimate_core::item_amount(self.quantity, self.unit_price, self.base_price)
        }
    }
}

#[cfg(test)]
mod exact_quantity_contract {
    use super::*;
    use serde_json::json;
    #[test]
    fn exact_quantity_uses_core_money_and_rejects_corruption() {
        let row =
            json!({"id":"material","quantity":0.145,"quantity_decimal":"0.145","unit_price":100});
        let item: ItemView = serde_json::from_value(row.clone()).unwrap();
        assert_eq!(item.amount_of(), 15);
        for exact in ["", "0.14", "0.146", "NaN", "1000000001.000"] {
            let mut broken = row.clone();
            broken["quantity_decimal"] = json!(exact);
            assert!(
                serde_json::from_value::<ItemView>(broken).is_err(),
                "{exact}"
            );
        }
    }
}

/// 決定論クロスチェックの検出（gfp-estimate `CrossCheckFlag` の部分集合）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlagView {
    #[serde(default)]
    pub check: String,
    /// `info` | `warn` | `critical`
    #[serde(default)]
    pub severity: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub field: Option<String>,
    #[serde(default)]
    pub suggest_confidence: Option<String>,
}

/// 案件フォルダの `GFP/estimate/sessions.json` から現在のセッションの全量を集める（読み取りのみ）。
pub fn gather(case_dir: &Path) -> EstimateView {
    gather_with_sessions(&SessionsSnapshot::load(case_dir))
}

pub(crate) fn gather_with_sessions(snapshot: &SessionsSnapshot) -> EstimateView {
    match snapshot.project::<SessionView>() {
        Ok(map) => EstimateView {
            session: map
                .into_values()
                .min_by(|a, b| cmp_newest_first((&a.updated_at, &a.id), (&b.updated_at, &b.id)))
                .map(with_amounts),
            store_error: None,
        },
        Err(e) => EstimateView {
            session: None,
            store_error: Some(e),
        },
    }
}

pub(crate) fn with_amounts(mut s: SessionView) -> SessionView {
    for it in &mut s.items {
        it.amount = it.amount_of();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn price_basis_survives_native_view_projection() {
        let value = serde_json::json!({"id":"i", "quantity_confidence":"confirmed",
            "price_basis":{"kind":"historical", "confidence":"assumed", "source":"旧案件", "version":"v1"}});
        let view: ItemView = serde_json::from_value(value).unwrap();
        let out = serde_json::to_value(view).unwrap();
        assert_eq!(out["quantity_confidence"], "confirmed");
        assert_eq!(out["price_basis"]["source"], "旧案件");
    }

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../sample/fixtures")
            .join(name)
    }

    fn case_with_sessions(dir: &Path, json: &str) -> std::path::PathBuf {
        let case = dir.join("案件");
        let est = workspace::case_estimate_dir(&case);
        std::fs::create_dir_all(&est).unwrap();
        let value = serde_json::from_str(json).unwrap();
        let kdl =
            gfp_case_store::codec::encode(gfp_case_store::codec::Kind::Sessions, &value).unwrap();
        std::fs::write(est.join("sessions.kdl"), kdl).unwrap();
        case
    }

    /// **契約テスト（S3）**: gfp-estimate が書く fixture から、明細・資料・pin が全量で取れ、金額が
    /// gfp-estimate `SessionItem::amount()` と同じ数になる（向こうの契約テストも同じ 2 つの数を固定する）。
    #[test]
    fn gathers_full_session_from_contract_fixture() {
        let tmp = tempfile::tempdir().unwrap();
        let json = std::fs::read_to_string(fixture("gfp-sessions/sessions.json")).unwrap();
        let case = case_with_sessions(tmp.path(), &json);
        let v = gather(&case);
        assert!(v.store_error.is_none());
        let s = v.session.expect("セッションあり");
        assert_eq!(s.project_name, "架空製作所第1工場");
        assert_eq!(s.revision, 3);
        assert_eq!(
            s.snapshot_id.as_deref(),
            Some("01992a3c-0000-7000-8000-000000000002")
        );
        assert_eq!(s.documents.len(), 1);
        let d = &s.documents[0];
        assert!(d.is_primary);
        assert_eq!(d.source_path.as_deref(), Some("01_意匠図/A-01 配置図.pdf"));
        assert_eq!(d.sha256.as_deref().map(str::len), Some(64));
        assert_eq!(s.items.len(), 2);
        let (a, b) = (&s.items[0], &s.items[1]);
        assert_eq!(
            (a.category.as_str(), a.name.as_str()),
            ("直接仮設工事", "水盛遣り方")
        );
        assert_eq!(
            (a.quantity, a.unit.as_str(), a.unit_price),
            (1391.69, "㎡", 170)
        );
        assert_eq!(a.confidence, "confirmed");
        assert_eq!(a.source, "unit_price_db");
        // 1391.69 × 170 = 236,587.3 → 236,587 / 1391.69 × 230 = 320,088.7 → 320,089（四捨五入）
        assert_eq!(a.amount, 236_587);
        assert_eq!(b.amount, 320_089);
        assert_eq!(b.confidence, "assumed");
        assert!(
            s.flags
                .iter()
                .any(|flag| flag.check == "category_checklist")
        );
        // v3: 出典（gfp-estimate の契約テストと同じ値）
        assert_eq!(a.sources.len(), 1);
        let r = &a.sources[0];
        assert_eq!(r.document_id, d.id);
        assert_eq!((r.page, r.drawing_no.as_deref()), (1, Some("A-01")));
        assert_eq!(
            r.region.map(|g| (g.x0, g.y0, g.x1, g.y1)),
            Some((0.6, 0.65, 1.0, 1.0))
        );
        assert_eq!(r.note.as_deref(), Some("配置図 面積表"));
        assert!(b.sources.is_empty(), "出典なしの行は空");
    }

    /// 何も無い案件フォルダ → session None、エラーでもない。
    #[test]
    fn missing_store_is_empty_not_error() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(gather(tmp.path()), EstimateView::default());
    }

    /// L-6 の規律: 版が新しい / 壊れている → session None + 理由。
    #[test]
    fn newer_or_broken_store_is_reported() {
        let tmp = tempfile::tempdir().unwrap();
        let case = case_with_sessions(
            tmp.path(),
            r#"{"version": 99, "sessions": {"s": {"id": "s"}}}"#,
        );
        let v = gather(&case);
        assert!(v.session.is_none());
        assert!(v.store_error.as_deref().unwrap().contains("版が新しい"));
        std::fs::write(
            workspace::case_estimate_dir(&case).join("sessions.kdl"),
            "gfp-sessions {",
        )
        .unwrap();
        assert!(gather(&case).store_error.is_some());
    }

    /// 複数セッションは更新が最新のものを「現在」とする（phases と同じ順序）。基本料と確度無しの既定、
    /// 旧データ（sha256 / source_path 無し）も読める。
    #[test]
    fn picks_newest_session_and_defaults_fill_in() {
        let tmp = tempfile::tempdir().unwrap();
        let case = case_with_sessions(
            tmp.path(),
            r#"{"version": 2, "sessions": {
                "old": {"id": "old", "updated_at": "2026-09-01T00:00:00Z", "items": []},
                "new": {"id": "new", "updated_at": "2026-09-03T00:00:00Z",
                        "documents": [{"id": "d", "filename": "x.pdf"}],
                        "items": [{"id": "i1", "category": "電気設備工事", "name": "受変電設備",
                                   "quantity": 300, "unit": "kVA", "unit_price": 70000,
                                   "base_price": 6000000, "source": "claude"}],
                        "flags": [{"check": "tsubo_rate", "severity": "warn", "message": "坪単価がレンジ外"}]}
            }}"#,
        );
        let s = gather(&case).session.unwrap();
        assert_eq!(s.id, "new");
        let d = &s.documents[0];
        assert!((d.sha256.is_none(), d.source_path.is_none(), !d.is_primary) == (true, true, true));
        let it = &s.items[0];
        assert_eq!(it.amount, 6_000_000 + 300 * 70_000);
        assert_eq!(it.confidence, "assumed", "confidence 無しは要確定側");
        assert_eq!(it.spec, "");
        let f = &s.flags[0];
        assert_eq!(
            (f.check.as_str(), f.severity.as_str()),
            ("tsubo_rate", "warn")
        );
        assert!(f.field.is_none() && f.suggest_confidence.is_none());
    }

    /// serde の表現（TS `EstimateView` と同じ形）: snake_case、amount は出る、store_error は無ければ省略。
    #[test]
    fn json_shape_matches_ts_contract() {
        let v = serde_json::to_value(EstimateView::default()).unwrap();
        assert_eq!(v, serde_json::json!({ "session": null }));
        let it = ItemView {
            quantity_decimal: None,
            id: "i".into(),
            category: "c".into(),
            name: "n".into(),
            spec: String::new(),
            quantity: 2.5,
            unit: "㎡".into(),
            unit_price: 100,
            base_price: None,
            note: String::new(),
            confidence: "assumed".into(),
            quantity_confidence: None,
            quantity_evidence: None,
            price_basis: None,
            source: "manual".into(),
            amount: 250,
            sources: Vec::new(),
        };
        let v = serde_json::to_value(&it).unwrap();
        assert_eq!(v["amount"], 250);
        assert_eq!(v["base_price"], serde_json::Value::Null);
        assert_eq!(v["quantity"], 2.5);
        assert_eq!(
            v["sources"],
            serde_json::json!([]),
            "TS 側は常に配列で受ける"
        );
    }
}
