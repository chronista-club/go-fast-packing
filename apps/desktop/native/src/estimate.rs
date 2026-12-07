//! 積算ワークスペースの表示用セッション投影モデル（`SessionView` / `DocumentView` / `ItemView` 等）。
//!
//! `sessions.kdl` を部分集合の serde で読み、金額（基本料 + 数量 × 単価の四捨五入）は
//! `gfp-estimate-core` の規則で導出する。

use serde::{Deserialize, Serialize};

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

    #[test]
    fn with_amounts_computes_rounded_jpy_and_defaults() {
        let value = serde_json::json!({
            "id": "new",
            "documents": [{"id": "d", "filename": "x.pdf"}],
            "items": [
                {"id": "i1", "category": "直接仮設工事", "name": "水盛遣り方", "quantity": 1391.69, "unit": "㎡", "unit_price": 170, "confidence": "confirmed", "source": "unit_price_db"},
                {"id": "i2", "category": "電気設備工事", "name": "受変電設備", "quantity": 300, "unit": "kVA", "unit_price": 70000, "base_price": 6000000, "source": "claude"}
            ]
        });
        let s = with_amounts(serde_json::from_value::<SessionView>(value).unwrap());
        assert_eq!(s.items[0].amount, 236_587);
        assert_eq!(s.items[1].amount, 6_000_000 + 300 * 70_000);
        assert_eq!(s.items[1].confidence, "assumed");
    }

    #[test]
    fn item_view_json_shape_matches_ts_contract() {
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
