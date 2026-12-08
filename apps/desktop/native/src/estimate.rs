use serde::{Deserialize, Serialize};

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuantityEvidence {
    pub value: Option<f64>,
    pub unit: Option<String>,
    pub confidence: Option<String>,
    pub legacy_confidence: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentView {
    #[serde(default)]
    pub size: Option<u64>,
    pub id: String,
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub is_primary: bool,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub source_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct ItemView {
    /// 選択したraw保存版に実在する数量欄。default値との混同を防ぐ表示専用情報。
    #[serde(default, skip_deserializing)]
    pub quantity_evidence: Option<QuantityEvidence>,
    pub id: String,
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
    #[serde(default)]
    pub unit_price: i64,
    #[serde(default)]
    pub base_price: Option<i64>,
    #[serde(default)]
    pub note: String,
    #[serde(default = "default_confidence")]
    pub confidence: String,
    #[serde(default)]
    pub quantity_confidence: Option<gfp_estimate_core::session::ItemConfidence>,
    #[serde(default)]
    pub price_basis: Option<gfp_estimate_core::session::PriceBasis>,
    #[serde(default)]
    pub source: String,
    #[serde(default, skip_deserializing)]
    pub amount: i64,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceRefView {
    pub document_id: String,
    #[serde(default)]
    pub page: u32,
    #[serde(default)]
    pub drawing_no: Option<String>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlagView {
    #[serde(default)]
    pub check: String,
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
