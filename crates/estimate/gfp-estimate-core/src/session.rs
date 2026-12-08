use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

pub mod confirmation;
pub mod costing;
pub mod premise;
pub mod quantity_calculation;
mod quantity_confirmation;
pub mod reconciliation;
pub mod review_version;
pub mod strategy;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemSource {
    UnitPriceDb,
    Claude,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemConfidence {
    Confirmed,
    Assumed,
    Placeholder,
}

impl Default for ItemConfidence {
    /// 確定と宣言されるまでは推定に倒す（旧データや自動生成行を誤って確定扱いしないため）。
    fn default() -> Self {
        Self::Assumed
    }
}

impl ItemConfidence {
    pub fn needs_confirmation(self) -> bool {
        !matches!(self, Self::Confirmed)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Confirmed => "確定",
            Self::Assumed => "推定",
            Self::Placeholder => "仮置き",
        }
    }
}

// クライアントによっては "1.0" のように数値を文字列で送るため両方を受ける。
fn de_f64_lenient<'de, D>(d: D) -> Result<f64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Raw {
        Num(f64),
        Str(String),
    }
    match Raw::deserialize(d)? {
        Raw::Num(n) => Ok(n),
        Raw::Str(s) => s.trim().parse::<f64>().map_err(serde::de::Error::custom),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SourceRegion {
    #[serde(deserialize_with = "de_f64_lenient")]
    #[schemars(with = "f64")]
    pub x0: f64,
    #[serde(deserialize_with = "de_f64_lenient")]
    #[schemars(with = "f64")]
    pub y0: f64,
    #[serde(deserialize_with = "de_f64_lenient")]
    #[schemars(with = "f64")]
    pub x1: f64,
    #[serde(deserialize_with = "de_f64_lenient")]
    #[schemars(with = "f64")]
    pub y1: f64,
}

impl SourceRegion {
    pub fn is_valid(&self) -> bool {
        let ok = |a: f64, b: f64| (0.0..=1.0).contains(&a) && (0.0..=1.0).contains(&b) && a < b;
        ok(self.x0, self.x1) && ok(self.y0, self.y1)
    }

    /// 生の 4 値を RenderRegion と同じ規則で 0–1 に clamp し、比率として成立していれば返す (退化 / NaN /
    /// pt 座標のまま渡された等は None)。`source_ref` を「そのまま sources に渡せる」形に保つための正規化。
    pub fn normalized(x0: f64, y0: f64, x1: f64, y1: f64) -> Option<Self> {
        let c = |v: f64| v.clamp(0.0, 1.0);
        let r = Self {
            x0: c(x0),
            y0: c(y0),
            x1: c(x1),
            y1: c(y1),
        };
        r.is_valid().then_some(r)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SourceRef {
    pub document_id: String,
    pub page: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing_no: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<SourceRegion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl SourceRef {
    pub fn label(&self, s: &EstimateSession) -> String {
        let head = match &self.drawing_no {
            Some(no) if !no.trim().is_empty() => no.trim().to_string(),
            _ => s
                .documents
                .iter()
                .find(|d| d.id == self.document_id)
                .map(|d| {
                    d.filename
                        .trim_end_matches(".pdf")
                        .trim_end_matches(".PDF")
                        .to_string()
                })
                .unwrap_or_else(|| "?".to_string()),
        };
        format!("{head} p{}", self.page)
    }

    pub fn validate(&self, s: &EstimateSession) -> anyhow::Result<()> {
        if self.page == 0 {
            anyhow::bail!("sources[].page は 1 始まりです");
        }
        if let Some(r) = &self.region
            && !r.is_valid()
        {
            anyhow::bail!(
                "sources[].region はページ比率 (0 ≤ x0 < x1 ≤ 1、0 ≤ y0 < y1 ≤ 1) で指定します: {r:?}"
            );
        }
        if !s.documents.iter().any(|d| d.id == self.document_id) {
            anyhow::bail!(
                "sources[].document_id が見つかりません: {} — GetSession の documents[].id を確認してください (束ねていない図面は AddDocument で束ねてから)",
                self.document_id
            );
        }
        Ok(())
    }
}

pub fn sources_label(item: &SessionItem, s: &EstimateSession) -> String {
    item.sources
        .iter()
        .map(|r| r.label(s))
        .collect::<Vec<_>>()
        .join("; ")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PriceBasis {
    pub kind: PriceKind,
    pub confidence: ItemConfidence,
    pub source: String,
    pub version: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub quoted_on: Option<String>,
    #[serde(default)]
    pub spec: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub original_quantity: Option<f64>,
    #[serde(default)]
    pub valid_until: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PriceKind {
    Default,
    Historical,
    Supplier,
    Manual,
}

impl PriceBasis {
    fn label(&self) -> String {
        let kind = match self.kind {
            PriceKind::Default => "デフォルト",
            PriceKind::Historical => "過去単価",
            PriceKind::Supplier => "業者回答",
            PriceKind::Manual => "手動",
        };
        let mut parts = vec![format!("{kind}: {}（版:{}）", self.source, self.version)];
        for (name, value) in [
            ("地域", self.region.as_str()),
            ("仕様", self.spec.as_str()),
            ("範囲", self.scope.as_str()),
            ("回答日", self.quoted_on.as_deref().unwrap_or_default()),
            ("有効期限", self.valid_until.as_deref().unwrap_or_default()),
        ] {
            if !value.is_empty() {
                parts.push(format!("{name}:{value}"));
            }
        }
        if let Some(q) = self.original_quantity {
            parts.push(format!("元数量:{q}"));
        }
        parts.join("; ")
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.source.trim().is_empty() && !self.version.trim().is_empty(),
            "price_basis.source / version は必須です"
        );
        anyhow::ensure!(
            !matches!(self.kind, PriceKind::Default | PriceKind::Historical)
                || self.confidence != ItemConfidence::Confirmed,
            "デフォルト・過去単価は assumed / placeholder として採用してください"
        );
        for date in [&self.quoted_on, &self.valid_until].into_iter().flatten() {
            let parsed = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")?;
            anyhow::ensure!(
                parsed.to_string() == *date,
                "日付は YYYY-MM-DD で指定してください"
            );
        }
        if let Some(q) = self.original_quantity {
            anyhow::ensure!(
                q.is_finite() && q > 0.0 && q <= 1e9,
                "元数量は正の有限数です"
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct SessionItem {
    pub id: String,
    pub category: String,
    pub name: String,
    #[serde(default)]
    pub spec: String,
    pub quantity: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity_decimal: Option<String>,
    pub unit: String,
    pub unit_price: i64,
    #[serde(default)]
    pub base_price: Option<i64>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub confidence: ItemConfidence,
    #[serde(default)]
    pub quantity_confidence: Option<ItemConfidence>,
    #[serde(default)]
    pub price_basis: Option<PriceBasis>,
    pub source: ItemSource,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<SourceRef>,
}

impl<'de> Deserialize<'de> for SessionItem {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let item = Self::deserialize(deserializer)?;
        item.try_amount().map_err(serde::de::Error::custom)?;
        Ok(item)
    }
}
impl Serialize for SessionItem {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.try_amount().map_err(serde::ser::Error::custom)?;
        Self::serialize(self, serializer)
    }
}

impl SessionItem {
    pub fn quantity_confidence(&self) -> ItemConfidence {
        self.quantity_confidence.unwrap_or(self.confidence)
    }

    pub fn price_confidence(&self) -> ItemConfidence {
        self.price_basis
            .as_ref()
            .map(|b| b.confidence)
            .unwrap_or_else(|| {
                if self.quantity_confidence.is_some() {
                    ItemConfidence::Placeholder
                } else {
                    self.confidence
                }
            })
    }

    pub fn effective_confidence(&self) -> ItemConfidence {
        use ItemConfidence::*;
        match (self.quantity_confidence(), self.price_confidence()) {
            (Placeholder, _) | (_, Placeholder) => Placeholder,
            (Confirmed, Confirmed) => Confirmed,
            _ => Assumed,
        }
    }

    pub fn normalize_confidence(&mut self) {
        if self.quantity_confidence.is_some() || self.price_basis.is_some() {
            self.quantity_confidence = Some(self.quantity_confidence());
            self.confidence = self.effective_confidence();
        }
    }

    fn delivery_note(&self) -> String {
        match &self.price_basis {
            Some(b) => format!(
                "{}; 数量:{} / 単価:{}; 単価根拠:{}",
                self.note,
                self.quantity_confidence().label(),
                self.price_confidence().label(),
                b.label()
            ),
            None if self.quantity_confidence.is_some() => format!(
                "{}; 数量:{} / 単価:根拠未設定",
                self.note,
                self.quantity_confidence().label()
            ),
            None => self.note.clone(),
        }
    }

    pub fn amount(&self) -> i64 {
        self.try_amount()
            .expect("読取/更新で検査した正確数量が必要です")
    }

    pub fn try_amount(&self) -> anyhow::Result<i64> {
        if let Some(exact) = &self.quantity_decimal {
            crate::money::exact_amount(self.quantity, exact, self.unit_price, self.base_price)
        } else {
            Ok(self
                .base_price
                .unwrap_or(0)
                .saturating_add((self.quantity * self.unit_price as f64).round() as i64))
        }
    }
}

/// 数量・単価・基本料の桁の検証 (AddItem / UpdateItem / channel の共通入口)。有限で、数量は |q| ≤ 1e9、
/// 単価と基本料は |p| ≤ 1e12 円。これを超える値は入力ミス (pt 座標や面積を数量に入れた等) で、
/// 金額の整数和が overflow する (debug では panic → MCP が無応答)。
pub fn validate_item_numbers(
    quantity: f64,
    unit_price: i64,
    base_price: Option<i64>,
) -> anyhow::Result<()> {
    if !quantity.is_finite() || quantity.abs() > 1.0e9 {
        anyhow::bail!("quantity は有限で |q| ≤ 1,000,000,000 にしてください: {quantity}");
    }
    if unit_price.abs() > 1_000_000_000_000 {
        anyhow::bail!("unit_price は |p| ≤ 1,000,000,000,000 円にしてください: {unit_price}");
    }
    if let Some(b) = base_price
        && b.abs() > 1_000_000_000_000
    {
        anyhow::bail!("base_price は |b| ≤ 1,000,000,000,000 円にしてください: {b}");
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionDocument {
    pub id: String,
    pub filename: String,
    pub extract: Value,
    pub is_primary: bool,
    pub uploaded_at: DateTime<Utc>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
}

impl SessionDocument {
    pub fn floor_area_m2(&self) -> f64 {
        self.extract
            .get("floor_area_m2")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
    }

    pub fn discipline(&self) -> Option<String> {
        let stem = self
            .filename
            .rsplit_once('.')
            .map_or(self.filename.as_str(), |(base, _)| base);
        cad_core::drawing::classify_discipline(Some(stem), drawing_no_token(stem))
    }
}

fn drawing_no_token(stem: &str) -> Option<&str> {
    stem.split_whitespace().next().filter(|t| {
        t.starts_with(|c: char| c.is_ascii_alphabetic())
            && t.chars().any(|c| c.is_ascii_digit())
            && t.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

pub fn recompute_primary(docs: &mut [SessionDocument]) {
    let primary_idx = largest_floor_area_idx(docs.iter().map(SessionDocument::floor_area_m2));
    for (i, doc) in docs.iter_mut().enumerate() {
        doc.is_primary = Some(i) == primary_idx;
    }
}

pub fn largest_floor_area_idx(areas: impl Iterator<Item = f64>) -> Option<usize> {
    let mut best_idx: Option<usize> = None;
    let mut best = f64::NEG_INFINITY;
    for (i, area) in areas.enumerate() {
        if area > best {
            best = area;
            best_idx = Some(i);
        }
    }
    best_idx
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EstimateSession {
    pub id: String,
    pub project_name: String,
    pub revision: u64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub documents: Vec<SessionDocument>,
    #[serde(default)]
    pub reconciliation: Vec<reconciliation::ReconciliationEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub confirmations: Vec<confirmation::Confirmation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub premises: Vec<premise::Premise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategy: Option<strategy::Strategy>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quantity_calculations: Vec<quantity_calculation::Calculation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub costing: Option<costing::Costing>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub review_versions: Vec<review_version::ReviewVersion>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub restorations: Vec<review_version::Restoration>,
    pub items: Vec<SessionItem>,
    /// 初期積算時の決定論クロスチェック検出 (spec §5)。既存 store の JSON には
    /// 無いフィールドなので default で後方互換。
    #[serde(default)]
    pub flags: Vec<crate::estimate::CrossCheckFlag>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_type: Option<crate::estimate::BuildingUse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structure: Option<crate::estimate::StructureType>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BuildingAttrs {
    pub use_type: Option<crate::estimate::BuildingUse>,
    pub structure: Option<crate::estimate::StructureType>,
}

impl EstimateSession {
    pub fn primary_document(&self) -> Option<&SessionDocument> {
        self.documents
            .iter()
            .find(|d| d.is_primary)
            .or_else(|| self.documents.first())
    }

    pub fn resolved_use(&self) -> (crate::estimate::BuildingUse, bool) {
        match self.use_type {
            Some(u) => (u, false),
            None => (
                crate::estimate::BuildingUse::infer(&self.project_name),
                true,
            ),
        }
    }

    pub fn resolved_structure(&self) -> (crate::estimate::StructureType, bool) {
        match self.structure {
            Some(st) => (st, false),
            None => (
                crate::estimate::StructureType::infer(&self.project_name),
                true,
            ),
        }
    }
}

pub fn bundled_extract(s: &EstimateSession) -> Value {
    let documents: Vec<Value> = s
        .documents
        .iter()
        .map(|d| {
            let mut obj = match &d.extract {
                Value::Object(m) => m.clone(),
                _ => serde_json::Map::new(),
            };
            obj.insert("id".into(), Value::String(d.id.clone()));
            obj.insert("filename".into(), Value::String(d.filename.clone()));
            obj.insert("is_primary".into(), Value::Bool(d.is_primary));
            Value::Object(obj)
        })
        .collect();
    serde_json::json!({
        "project_name": s.project_name,
        "primary_document_id": s.primary_document().map(|d| d.id.clone()),
        "document_count": s.documents.len(),
        "documents": documents,
    })
}

pub fn session_to_csv(s: &EstimateSession) -> String {
    fn esc(field: &str) -> String {
        if field.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", field.replace('"', "\"\""))
        } else {
            field.to_string()
        }
    }
    // Excel が UTF-8 の日本語を文字化けせず開くための BOM
    let mut out = String::from("\u{feff}");
    out.push_str("工事種別,名称,仕様,数量,単位,単価,基本料,金額,確度,備考,出典\r\n");
    for it in &s.items {
        let fields = [
            esc(&it.category),
            esc(&it.name),
            esc(&it.spec),
            it.quantity.to_string(),
            esc(&it.unit),
            it.unit_price.to_string(),
            it.base_price.map(|b| b.to_string()).unwrap_or_default(),
            it.amount().to_string(),
            it.effective_confidence().label().to_string(),
            esc(&it.delivery_note()),
            esc(&sources_label(it, s)),
        ];
        out.push_str(&fields.join(","));
        out.push_str("\r\n");
    }
    let total: i64 = s
        .items
        .iter()
        .map(SessionItem::amount)
        .fold(0i64, i64::saturating_add);
    out.push_str(&format!(",合計,,,,,,{total},,,\r\n"));
    out.push_str(&confirmation_list_csv(s));
    out
}

fn confirmation_list_csv(s: &EstimateSession) -> String {
    fn esc(field: &str) -> String {
        if field.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", field.replace('"', "\"\""))
        } else {
            field.to_string()
        }
    }
    let mut pending: Vec<&SessionItem> = s
        .items
        .iter()
        .filter(|i| i.effective_confidence().needs_confirmation())
        .collect();
    if pending.is_empty() {
        return String::new();
    }
    pending.sort_by(|a, b| {
        b.amount()
            .cmp(&a.amount())
            .then_with(|| a.name.cmp(&b.name))
    });

    let pending_total: i64 = pending
        .iter()
        .map(|i| i.amount())
        .fold(0i64, i64::saturating_add);
    let total: i64 = s
        .items
        .iter()
        .map(SessionItem::amount)
        .fold(0i64, i64::saturating_add);
    let ratio = if total > 0 {
        (pending_total as f64 / total as f64 * 100.0).round() as i64
    } else {
        0
    };

    let mut out = String::from("\r\n");
    out.push_str(&format!(
        "要確定リスト (納品前に確定すること),{}行,総額の{ratio}%,¥{pending_total}\r\n",
        pending.len()
    ));
    out.push_str("#,工事種別,名称,金額,確度,根拠 (note)\r\n");
    for (i, it) in pending.iter().enumerate() {
        let fields = [
            (i + 1).to_string(),
            esc(&it.category),
            esc(&it.name),
            it.amount().to_string(),
            it.effective_confidence().label().to_string(),
            esc(&it.delivery_note()),
        ];
        out.push_str(&fields.join(","));
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod csv_export_tests {
    use super::*;
    use chrono::Utc;

    fn item(cat: &str, name: &str, qty: f64, price: i64) -> SessionItem {
        SessionItem {
            quantity_decimal: None,
            id: "1".into(),
            category: cat.into(),
            name: name.into(),
            spec: String::new(),
            quantity: qty,
            unit: "㎡".into(),
            unit_price: price,
            base_price: None,
            note: String::new(),
            confidence: ItemConfidence::Assumed,
            quantity_confidence: None,
            price_basis: None,
            source: ItemSource::Claude,
            sources: Vec::new(),
        }
    }

    fn session(items: Vec<SessionItem>) -> EstimateSession {
        EstimateSession {
            id: "s1".into(),
            project_name: "案件".into(),
            revision: 1,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            reconciliation: Vec::new(),
            confirmations: Vec::new(),
            premises: Vec::new(),
            strategy: None,
            quantity_calculations: vec![],
            costing: None,
            review_versions: vec![],
            restorations: vec![],
            documents: vec![],
            items,
            flags: vec![],
            snapshot_id: None,
            use_type: None,
            structure: None,
        }
    }

    #[test]
    fn historical_price_remains_pending_with_confirmed_quantity() {
        let mut value = serde_json::to_value(item("躯体", "コンクリート", 10.0, 20000)).unwrap();
        value["confidence"] = serde_json::json!("confirmed");
        value["quantity_confidence"] = serde_json::json!("confirmed");
        value["price_basis"] = serde_json::json!({
            "kind": "historical", "confidence": "assumed",
            "source": "過去案件の業者見積", "version": "2026-04-15",
            "region": "群馬県", "quoted_on": "2026-04-15",
            "spec": "普通コンクリート", "scope": "材料のみ"
        });
        let it: SessionItem = serde_json::from_value(value).unwrap();
        let csv = session_to_csv(&session(vec![it]));
        assert!(csv.contains("要確定リスト"), "数量確定でも過去単価は未確定");
        assert!(csv.contains("過去案件の業者見積"), "単価根拠を納品に残す");
    }

    #[test]
    fn csv_has_bom_header_and_amount() {
        let csv = session_to_csv(&session(vec![item("躯体", "コンクリート", 10.0, 20000)]));
        assert!(csv.starts_with('\u{feff}'), "Excel 用 BOM");
        assert!(csv.contains("工事種別,名称,仕様,数量,単位,単価,基本料,金額,確度,備考"));
        assert!(csv.contains("200000"), "金額 = 10 × 20000");
    }

    #[test]
    fn csv_has_base_price_column() {
        let mut it = item("電気", "高圧受変電設備", 28.0, 70_000);
        it.base_price = Some(6_000_000);
        let csv = session_to_csv(&session(vec![it]));
        assert!(
            csv.contains("28,㎡,70000,6000000,7960000,"),
            "数量,単位,単価,基本料,金額 が並ぶ (6,000,000 + 28×70,000 = 7,960,000)\n{csv}"
        );
        let plain = session_to_csv(&session(vec![item("躯体", "コンクリート", 10.0, 20_000)]));
        assert!(
            plain.contains("10,㎡,20000,,200000,"),
            "基本料なしは空欄\n{plain}"
        );
    }

    #[test]
    fn source_region_is_lenient_and_normalizes() {
        let r: SourceRegion = serde_json::from_value(
            serde_json::json!({ "x0": "0.6", "y0": 0.65, "x1": "1.0", "y1": 1 }),
        )
        .expect("文字列の小数も受ける");
        assert_eq!((r.x0, r.y0, r.x1, r.y1), (0.6, 0.65, 1.0, 1.0));
        assert!(r.is_valid());
        assert!(
            serde_json::from_value::<SourceRegion>(
                serde_json::json!({ "x0": "abc", "y0": 0, "x1": 1, "y1": 1 })
            )
            .is_err()
        );
        assert_eq!(
            SourceRegion::normalized(-0.2, 0.65, 1.4, 1.0).map(|r| (r.x0, r.y0, r.x1, r.y1)),
            Some((0.0, 0.65, 1.0, 1.0)),
            "はみ出しは clamp"
        );
        assert!(
            SourceRegion::normalized(100.0, 50.0, 300.0, 200.0).is_none(),
            "pt 座標のままは退化"
        );
        assert!(
            SourceRegion::normalized(0.5, 0.0, 0.2, 1.0).is_none(),
            "x0 >= x1"
        );
        assert!(
            SourceRegion::normalized(f64::NAN, 0.0, 1.0, 1.0).is_none(),
            "NaN"
        );
    }

    #[test]
    fn csv_has_sources_column() {
        let mut with = item("直接仮設工事", "水盛遣り方", 532.44, 170);
        with.sources = vec![
            SourceRef {
                document_id: "d1".into(),
                page: 10,
                drawing_no: Some("A-07".into()),
                region: Some(SourceRegion {
                    x0: 0.1,
                    y0: 0.2,
                    x1: 0.5,
                    y1: 0.6,
                }),
                note: Some("求積表".into()),
            },
            SourceRef {
                document_id: "d1".into(),
                page: 11,
                drawing_no: None,
                region: None,
                note: None,
            },
        ];
        let without = item("躯体", "コンクリート", 10.0, 20_000);
        let mut s = session(vec![with, without]);
        s.documents.push(SessionDocument {
            id: "d1".into(),
            filename: "意匠図.pdf".into(),
            extract: serde_json::json!({}),
            is_primary: true,
            uploaded_at: Utc::now(),
            sha256: None,
            size: None,
            content_type: None,
            source_path: None,
        });
        let csv = session_to_csv(&s);
        assert!(
            csv.contains("金額,確度,備考,出典\r\n"),
            "ヘッダ末尾に出典\n{csv}"
        );
        assert!(
            csv.contains(",確定,,A-07 p10; 意匠図 p11\r\n")
                || csv.contains(",推定,,A-07 p10; 意匠図 p11\r\n"),
            "図番 p / 資料名 p を「; 」で結ぶ\n{csv}"
        );
        assert!(csv.contains("200000,推定,,\r\n"), "出典なしは空欄\n{csv}");
        assert!(
            csv.contains(",合計,,,,,,290515,,,\r\n"),
            "合計行も 11 列\n{csv}"
        );
    }

    #[test]
    fn csv_appends_confirmation_list_ordered_by_amount() {
        let mut confirmed = item("躯体", "鉄骨 本体", 1.0, 50_000_000);
        confirmed.confidence = ItemConfidence::Confirmed;
        let mut small = item("設備", "衛生器具", 1.0, 1_000_000);
        small.note = "M-004 が無いため仮定".into();
        let mut big = item("設備", "空調機器", 1.0, 8_000_000);
        big.confidence = ItemConfidence::Placeholder;
        big.note = "M-005 機器表 待ち".into();

        let csv = session_to_csv(&session(vec![confirmed, small, big]));
        assert!(csv.contains("工事種別,名称,仕様,数量,単位,単価,基本料,金額,確度,備考"));
        assert!(
            csv.contains("要確定リスト (納品前に確定すること),2行"),
            "{csv}"
        );
        assert!(
            csv.contains("総額の15%"),
            "9,000,000 / 59,000,000 ≒ 15%\n{csv}"
        );
        let list = &csv[csv.find("要確定リスト").unwrap()..];
        let air = list.find("空調機器").expect("空調が載る");
        let fixture = list.find("衛生器具").expect("衛生器具が載る");
        assert!(air < fixture, "影響額の大きい順\n{list}");
        assert!(list.contains("M-005 機器表 待ち"));
        assert!(
            !list.contains("鉄骨 本体"),
            "確定済みは要確定リストに出さない"
        );
    }

    #[test]
    fn csv_omits_confirmation_list_when_all_confirmed() {
        let mut it = item("躯体", "鉄骨", 1.0, 100);
        it.confidence = ItemConfidence::Confirmed;
        let csv = session_to_csv(&session(vec![it]));
        assert!(!csv.contains("要確定リスト"));
    }

    #[test]
    fn csv_quotes_fields_with_comma() {
        let csv = session_to_csv(&session(vec![item("仕上", "塗装, 2回塗り", 1.0, 5000)]));
        assert!(
            csv.contains("\"塗装, 2回塗り\""),
            "カンマ含む値は quote される"
        );
    }

    #[test]
    fn csv_total_row_sums_amounts() {
        let csv = session_to_csv(&session(vec![
            item("a", "x", 2.0, 100),
            item("b", "y", 3.0, 100),
        ]));
        assert!(
            csv.contains(",合計,,,,,,500,,,\r\n"),
            "合計 = 200 + 300 (11 列、出典まで空)"
        );
    }
}

#[derive(Debug, Serialize)]
pub struct SessionMeta {
    pub id: String,
    pub project_name: String,
    pub revision: u64,
    pub item_count: usize,
    pub document_count: usize,
    pub total: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub snapshot_id: Option<String>,
}

impl SessionMeta {
    pub fn of(s: &EstimateSession) -> Self {
        Self {
            id: s.id.clone(),
            project_name: s.project_name.clone(),
            revision: s.revision,
            item_count: s.items.len(),
            document_count: s.documents.len(),
            total: s
                .items
                .iter()
                .map(SessionItem::amount)
                .fold(0i64, i64::saturating_add),
            created_at: s.created_at,
            updated_at: s.updated_at,
            snapshot_id: s.snapshot_id.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct DocumentView {
    pub id: String,
    pub filename: String,
    pub is_primary: bool,
    pub floor_area_m2: f64,
    pub uploaded_at: DateTime<Utc>,
    pub source_path: Option<String>,
    pub sha256: Option<String>,
}

impl DocumentView {
    pub fn of(d: &SessionDocument) -> Self {
        Self {
            id: d.id.clone(),
            filename: d.filename.clone(),
            is_primary: d.is_primary,
            floor_area_m2: d.floor_area_m2(),
            uploaded_at: d.uploaded_at,
            source_path: d.source_path.clone(),
            sha256: d.sha256.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ItemView {
    #[serde(flatten)]
    pub item: SessionItem,
    pub amount: i64,
}

#[derive(Debug, Serialize)]
pub struct SectionView {
    pub name: String,
    pub items: Vec<ItemView>,
    pub subtotal: i64,
}

#[derive(Debug, Serialize)]
pub struct SessionView {
    pub id: String,
    pub project_name: String,
    pub revision: u64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub documents: Vec<DocumentView>,
    pub reconciliation: Vec<reconciliation::ReconciliationEntry>,
    pub confirmations: Vec<confirmation::Confirmation>,
    pub sections: Vec<SectionView>,
    pub premises: Vec<premise::Premise>,
    pub premise_reviews: Vec<premise::Review>,
    pub strategy: Option<strategy::Strategy>,
    pub strategy_review: Option<strategy::Review>,
    pub quantity_calculations: Vec<quantity_calculation::Calculation>,
    pub quantity_calculation_reviews: Vec<quantity_calculation::Review>,
    pub costing: Option<costing::Costing>,
    pub costing_review: Option<costing::Review>,
    pub total: i64,
    pub flags: Vec<crate::estimate::CrossCheckFlag>,
    pub snapshot_id: Option<String>,
    pub building: BuildingView,
}

#[derive(Debug, Clone, Serialize)]
pub struct BuildingView {
    pub use_type: crate::estimate::BuildingUse,
    pub use_label: &'static str,
    pub use_inferred: bool,
    pub structure: crate::estimate::StructureType,
    pub structure_label: &'static str,
    pub structure_inferred: bool,
}

impl BuildingView {
    pub fn of(s: &EstimateSession) -> Self {
        let (use_type, use_inferred) = s.resolved_use();
        let (structure, structure_inferred) = s.resolved_structure();
        Self {
            use_type,
            use_label: use_type.label(),
            use_inferred,
            structure,
            structure_label: structure.label(),
            structure_inferred,
        }
    }
}

pub fn session_view(s: &EstimateSession) -> SessionView {
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<ItemView>> = HashMap::new();
    for item in &s.items {
        if !groups.contains_key(&item.category) {
            order.push(item.category.clone());
        }
        groups
            .entry(item.category.clone())
            .or_default()
            .push(ItemView {
                amount: item.amount(),
                item: {
                    let mut copy = item.clone();
                    copy.normalize_confidence();
                    copy
                },
            });
    }
    let sections: Vec<SectionView> = order
        .into_iter()
        .map(|name| {
            let items = groups.remove(&name).unwrap_or_default();
            let subtotal = items
                .iter()
                .map(|i| i.amount)
                .fold(0i64, i64::saturating_add);
            SectionView {
                name,
                items,
                subtotal,
            }
        })
        .collect();
    let total = sections
        .iter()
        .map(|sec| sec.subtotal)
        .fold(0i64, i64::saturating_add);
    SessionView {
        id: s.id.clone(),
        project_name: s.project_name.clone(),
        revision: s.revision,
        created_at: s.created_at,
        updated_at: s.updated_at,
        reconciliation: s.reconciliation.clone(),
        confirmations: s.confirmations.clone(),
        premises: s.premises.clone(),
        premise_reviews: premise::inspect(s),
        strategy: s.strategy.clone(),
        strategy_review: strategy::inspect(s),
        quantity_calculations: s.quantity_calculations.clone(),
        quantity_calculation_reviews: quantity_calculation::inspect(s),
        costing: s.costing.clone(),
        costing_review: costing::inspect(s),
        documents: s.documents.iter().map(DocumentView::of).collect(),
        sections,
        total,
        flags: s
            .flags
            .iter()
            .filter(|f| !DERIVED_CHECKS.contains(&f.check.as_str()))
            .cloned()
            .chain(derived_flags(s))
            .collect(),
        snapshot_id: s.snapshot_id.clone(),
        building: BuildingView::of(s),
    }
}

pub fn items_from_estimate(result: &crate::estimate::EstimateResult) -> Vec<SessionItem> {
    let mut items = Vec::new();
    for section in &result.sections {
        for item in &section.items {
            items.push(SessionItem {
                quantity_decimal: None,
                id: uuid::Uuid::now_v7().to_string(),
                category: section.name.clone(),
                name: item.name.clone(),
                spec: item.spec.clone(),
                quantity: item.quantity,
                unit: item.unit.clone(),
                unit_price: item.unit_price,
                base_price: (item.base_price != 0).then_some(item.base_price),
                note: String::new(),
                confidence: ItemConfidence::Assumed,
                quantity_confidence: Some(ItemConfidence::Assumed),
                price_basis: Some(PriceBasis {
                    kind: PriceKind::Default,
                    confidence: ItemConfidence::Assumed,
                    source: "GFP 標準参考単価・原単位".into(),
                    version: "builtin-2026-09-30".into(),
                    region: String::new(),
                    quoted_on: None,
                    spec: item.spec.clone(),
                    scope: "内蔵単価表の範囲。案件への適合は要確認".into(),
                    original_quantity: None,
                    valid_until: None,
                }),
                source: ItemSource::UnitPriceDb,
                sources: Vec::new(),
            });
        }
    }
    items
}

pub const DERIVED_CHECKS: &[&str] = &[
    "tsubo_rate",
    "category_checklist",
    "use_preset",
    "ancillary",
    "unit_price",
    "document_coverage",
    "confidence",
    "quantity_confirmation",
    "drawing_item_missing",
    "scope_undefined",
    "scope_conflict",
    "scope_item_missing",
    "reconciliation_reference",
    "reconciliation_reading",
];

pub fn derived_flags(session: &EstimateSession) -> Vec<crate::estimate::CrossCheckFlag> {
    let mut out: Vec<crate::estimate::CrossCheckFlag> = Vec::new();

    let (use_type, use_inferred) = session.resolved_use();
    let (structure, _) = session.resolved_structure();

    if let Some(floor_area) = session
        .documents
        .iter()
        .find(|d| d.is_primary)
        .map(SessionDocument::floor_area_m2)
    {
        let total: i64 = session
            .items
            .iter()
            .map(SessionItem::amount)
            .fold(0i64, i64::saturating_add);
        if let Some(flag) = crate::estimate::tsubo_rate_flag(floor_area, total, use_type) {
            out.push(flag);
        }
    }

    out.extend(crate::estimate::missing_category_flags(
        session.items.iter().map(|i| i.category.as_str()),
        structure,
        use_type,
    ));

    out.extend(crate::estimate::use_preset_flags(
        session
            .items
            .iter()
            .map(|i| (i.category.as_str(), i.name.as_str())),
        use_type,
        use_inferred,
    ));

    out.extend(crate::estimate::ancillary_flags(
        session
            .items
            .iter()
            .map(|i| (i.category.as_str(), i.name.as_str())),
        structure,
    ));

    out.extend(crate::estimate::unit_price_flags(
        session.items.iter().map(|i| {
            (
                i.name.as_str(),
                i.spec.as_str(),
                i.unit.as_str(),
                i.quantity,
                i.unit_price,
            )
        }),
        use_type,
    ));

    out.extend(quantity_confirmation::flags(session));
    out.extend(reconciliation::flags(session));

    let pending: Vec<&SessionItem> = session
        .items
        .iter()
        .filter(|i| i.effective_confidence().needs_confirmation())
        .collect();
    out.extend(crate::estimate::confidence_flags(
        session.items.len(),
        pending.len(),
        pending
            .iter()
            .filter(|i| i.effective_confidence() == ItemConfidence::Placeholder)
            .count(),
        pending
            .iter()
            .map(|i| i.amount())
            .fold(0i64, i64::saturating_add),
        session
            .items
            .iter()
            .map(SessionItem::amount)
            .fold(0i64, i64::saturating_add),
    ));

    let primary_discipline = session
        .primary_document()
        .and_then(SessionDocument::discipline);
    out.extend(crate::estimate::document_coverage_flags(
        session.documents.len(),
        session.items.len(),
        primary_discipline.as_deref(),
    ));
    out
}

pub fn recompute_derived_flags(session: &mut EstimateSession) {
    session
        .flags
        .retain(|f| !DERIVED_CHECKS.contains(&f.check.as_str()));
    let derived = derived_flags(session);
    session.flags.extend(derived);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(category: &str, name: &str, qty: f64, price: i64) -> SessionItem {
        SessionItem {
            quantity_decimal: None,
            id: uuid::Uuid::now_v7().to_string(),
            category: category.into(),
            name: name.into(),
            spec: String::new(),
            quantity: qty,
            unit: "㎡".into(),
            unit_price: price,
            base_price: None,
            note: String::new(),
            confidence: ItemConfidence::Assumed,
            quantity_confidence: None,
            price_basis: None,
            source: ItemSource::UnitPriceDb,
            sources: Vec::new(),
        }
    }

    #[test]
    fn amount_rounds_to_yen() {
        assert_eq!(item("仮設", "x", 10.5, 333).amount(), 3497);
    }

    #[test]
    fn amount_adds_base_price() {
        let mut juden = item("電気設備工事", "高圧受変電設備", 28.0, 70_000);
        assert_eq!(juden.amount(), 1_960_000, "基本料なしは単純積");
        juden.base_price = Some(6_000_000);
        assert_eq!(juden.amount(), 7_960_000, "基本料が乗る");
        juden.quantity = 56.0;
        assert_eq!(juden.amount(), 6_000_000 + 3_920_000);
    }

    #[test]
    fn session_item_backward_compat_without_base_price() {
        let old = r#"{"id":"i1","category":"仮設","name":"x","quantity":2.0,"unit":"式",
                      "unit_price":1000,"source":"unit_price_db"}"#;
        let it: SessionItem = serde_json::from_str(old).expect("旧 JSON が読める");
        assert!(it.base_price.is_none());
        assert_eq!(it.amount(), 2000, "既存行の金額は変わらない");
        assert_eq!(it.confidence, ItemConfidence::Assumed);
        assert!(it.confidence.needs_confirmation());
    }

    #[test]
    fn confidence_serializes_as_snake_case() {
        let json = serde_json::to_string(&ItemConfidence::Placeholder).unwrap();
        assert_eq!(json, "\"placeholder\"");
        let parsed: ItemConfidence = serde_json::from_str("\"confirmed\"").unwrap();
        assert_eq!(parsed, ItemConfidence::Confirmed);
        assert!(
            !parsed.needs_confirmation(),
            "確定済みは要確定リストに載らない"
        );
    }

    fn doc(filename: &str, floor_area_m2: f64) -> SessionDocument {
        SessionDocument {
            id: uuid::Uuid::now_v7().to_string(),
            filename: filename.into(),
            extract: serde_json::json!({ "floor_area_m2": floor_area_m2 }),
            is_primary: false,
            uploaded_at: chrono::Utc::now(),
            sha256: None,
            size: None,
            content_type: None,
            source_path: None,
        }
    }

    #[test]
    fn session_document_backward_compat() {
        let old = r#"{"id":"d1","filename":"a.pdf","extract":{},"is_primary":false,"uploaded_at":"2026-07-01T00:00:00Z"}"#;
        let d: SessionDocument = serde_json::from_str(old).expect("旧 JSON が読める");
        assert!(d.sha256.is_none() && d.size.is_none() && d.content_type.is_none());
    }

    #[test]
    fn view_groups_by_category_in_first_seen_order() {
        let session = EstimateSession {
            id: "s1".into(),
            project_name: "テスト案件".into(),
            revision: 1,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            reconciliation: Vec::new(),
            confirmations: Vec::new(),
            premises: Vec::new(),
            strategy: None,
            quantity_calculations: vec![],
            costing: None,
            review_versions: vec![],
            restorations: vec![],
            documents: vec![],
            items: vec![
                item("直接仮設工事", "水盛遣り方", 100.0, 170),
                item("内外装工事", "外壁ガルバ", 50.0, 8500),
                item("直接仮設工事", "型板墨出し", 100.0, 230),
            ],
            flags: vec![],
            snapshot_id: None,
            use_type: None,
            structure: None,
        };
        let view = session_view(&session);
        assert_eq!(view.sections.len(), 2);
        assert_eq!(view.sections[0].name, "直接仮設工事");
        assert_eq!(view.sections[0].items.len(), 2);
        assert_eq!(view.sections[0].subtotal, 17_000 + 23_000);
        assert_eq!(view.total, 17_000 + 23_000 + 425_000);
    }

    #[test]
    fn recompute_derived_flags_refreshes_tsubo_and_keeps_source() {
        let mut primary = doc("建築図.pdf", 100.0);
        primary.is_primary = true;
        let source_flag = crate::estimate::CrossCheckFlag {
            check: "area_consistency".into(),
            severity: crate::estimate::FlagSeverity::Warn,
            message: "面積矛盾".into(),
            field: None,
            suggest_confidence: None,
        };
        let mut session = EstimateSession {
            id: "s1".into(),
            project_name: "商業テスト".into(),
            revision: 1,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            reconciliation: Vec::new(),
            confirmations: Vec::new(),
            premises: Vec::new(),
            strategy: None,
            quantity_calculations: vec![],
            costing: None,
            review_versions: vec![],
            restorations: vec![],
            documents: vec![primary],
            items: vec![item("本体", "仮", 100.0, 170)],
            flags: vec![source_flag],
            snapshot_id: None,
            use_type: None,
            structure: None,
        };

        recompute_derived_flags(&mut session);
        assert!(
            session.flags.iter().any(|f| f.check == "tsubo_rate"),
            "低すぎる坪単価は flag が付く"
        );
        assert!(
            session.flags.iter().any(|f| f.check == "area_consistency"),
            "source 由来 flag は温存される"
        );

        session.items = vec![item("本体", "鉄骨", 100.0, 300_000)];
        recompute_derived_flags(&mut session);
        assert!(
            !session.flags.iter().any(|f| f.check == "tsubo_rate"),
            "レンジ内なら坪単価 flag は差し替えで消える"
        );
        assert!(
            session.flags.iter().any(|f| f.check == "area_consistency"),
            "source 由来 flag はやはり温存"
        );
    }

    #[test]
    fn recompute_derived_flags_no_primary_doc_skips() {
        let mut session = EstimateSession {
            id: "s2".into(),
            project_name: "空案件".into(),
            revision: 1,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            reconciliation: Vec::new(),
            confirmations: Vec::new(),
            premises: Vec::new(),
            strategy: None,
            quantity_calculations: vec![],
            costing: None,
            review_versions: vec![],
            restorations: vec![],
            documents: vec![],
            items: vec![item("本体", "仮", 100.0, 170)],
            flags: vec![],
            snapshot_id: None,
            use_type: None,
            structure: None,
        };
        recompute_derived_flags(&mut session);
        assert!(
            !session.flags.iter().any(|f| f.check == "tsubo_rate"),
            "主図面が無ければ坪単価 flag は付かない"
        );
    }

    #[test]
    fn recompute_derived_flags_detects_missing_categories() {
        let mut primary = doc("A-101 1階平面図.pdf", 1000.0);
        primary.is_primary = true;
        let mut session = EstimateSession {
            id: "s3".into(),
            project_name: "鉄骨造テスト工場".into(),
            revision: 1,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            reconciliation: Vec::new(),
            confirmations: Vec::new(),
            premises: Vec::new(),
            strategy: None,
            quantity_calculations: vec![],
            costing: None,
            review_versions: vec![],
            restorations: vec![],
            documents: vec![primary],
            items: vec![
                item("直接仮設工事", "鉄筋型枠足場", 100.0, 1_000),
                item("土・地業工事", "土間防湿シート", 100.0, 1_000),
                item("コンクリート工事", "基礎コンクリート", 100.0, 1_000),
                item("鉄骨工事", "鉄骨 本体", 100.0, 1_000),
                item("ALC工事", "外壁ALC t100", 100.0, 1_000),
                item("内外装工事", "軽鉄天井下地", 100.0, 1_000),
                item("電気設備工事", "照明器具", 100.0, 1_000),
            ],
            flags: vec![],
            snapshot_id: None,
            use_type: None,
            structure: None,
        };
        recompute_derived_flags(&mut session);
        let missing: Vec<&str> = session
            .flags
            .iter()
            .filter(|f| f.check == "category_checklist")
            .map(|f| f.message.as_str())
            .collect();
        let has = |name: &str| missing.iter().any(|m| m.starts_with(name));

        assert!(
            has("鉄筋工事が未計上"),
            "明細 name の部分一致で欠落を潰さない"
        );
        assert!(has("型枠工事が未計上"), "同上 (型枠)");
        assert!(
            has("土工事が未計上"),
            "「土・地業工事」は地業であって土工事ではない"
        );
        assert!(has("屋根・板金工事が未計上"));
        assert!(has("建具工事が未計上"));
        assert!(has("硝子工事が未計上"), "B-4: 建具と硝子は別に問う");
        assert!(has("給排水衛生設備工事が未計上"));
        assert!(has("諸経費が未計上"));
        assert!(!has("仮設工事が未計上"), "直接仮設工事 で充足");
        assert!(!has("鉄骨工事が未計上"), "鉄骨工事 で充足");
        assert!(!has("外壁工事が未計上"), "ALC工事 で充足");
        assert!(!has("内装仕上工事が未計上"), "内外装工事 で充足");
        assert!(!has("電気設備工事が未計上"), "電気設備工事 で充足");
        assert!(
            session
                .flags
                .iter()
                .filter(|f| f.check == "category_checklist")
                .all(|f| matches!(f.severity, crate::estimate::FlagSeverity::Info)),
            "チェックリストは info 固定 (計算が壊れている warn とは性質が違う)"
        );
    }

    #[rstest::rstest]
    #[case(Some(crate::estimate::BuildingUse::Residence), "木造テスト住宅", true)]
    #[case(Some(crate::estimate::BuildingUse::Residence), "鉄骨テスト工場", true)]
    #[case(None, "木造テスト住宅", true)]
    #[case(Some(crate::estimate::BuildingUse::Factory), "木造テスト住宅", false)]
    #[case(None, "鉄骨テスト工場", false)]
    fn glass_check_uses_resolved_building_use(
        #[case] use_type: Option<crate::estimate::BuildingUse>,
        #[case] project_name: &str,
        #[case] asks_inclusion: bool,
    ) {
        let mut session = EstimateSession {
            id: "glass-check".into(),
            project_name: project_name.into(),
            revision: 1,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            reconciliation: Vec::new(),
            confirmations: Vec::new(),
            premises: Vec::new(),
            strategy: None,
            quantity_calculations: vec![],
            costing: None,
            review_versions: vec![],
            restorations: vec![],
            documents: vec![],
            items: vec![item("金属製建具工事", "アルミサッシ", 1.0, 100_000)],
            flags: vec![],
            snapshot_id: None,
            use_type,
            structure: None,
        };
        recompute_derived_flags(&mut session);
        let glass = session
            .flags
            .iter()
            .find(|f| f.check == "category_checklist" && f.message.starts_with("硝子工事"))
            .expect("建具があるだけでは硝子の確認を消さない");
        assert_eq!(glass.severity, crate::estimate::FlagSeverity::Info);
        if asks_inclusion {
            assert!(
                glass.message.contains("建具工事に含まれるか"),
                "住宅では建具への包含確認を案内する: {}",
                glass.message
            );
            assert!(glass.message.contains("含まれない場合は別途計上"));
            assert!(!glass.message.contains("未計上"));
        } else {
            assert!(glass.message.starts_with("硝子工事が未計上"));
        }
        let other_categories = |flags: &[crate::estimate::CrossCheckFlag]| {
            flags
                .iter()
                .filter(|f| f.check == "category_checklist" && !f.message.starts_with("硝子工事"))
                .map(|f| f.message.clone())
                .collect::<Vec<_>>()
        };
        let other_before = other_categories(&session.flags);
        assert!(
            other_before
                .iter()
                .any(|m| m.starts_with("屋根・板金工事が未計上"))
        );
        assert!(
            !other_before
                .iter()
                .any(|m| m.starts_with("建具工事が未計上"))
        );

        for category in ["ガラス工事", "建具・硝子工事"] {
            session
                .items
                .push(item(category, "複層ガラス", 1.0, 10_000));
            recompute_derived_flags(&mut session);
            assert!(!session.flags.iter().any(|f| {
                f.check == "category_checklist" && f.message.starts_with("硝子工事")
            }));
            assert_eq!(other_categories(&session.flags), other_before);
            session.items.pop();
        }
    }

    #[test]
    fn recompute_derived_flags_expands_ancillary() {
        let mut session = EstimateSession {
            id: "s6".into(),
            project_name: "鉄骨テスト工場".into(),
            revision: 1,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            reconciliation: Vec::new(),
            confirmations: Vec::new(),
            premises: Vec::new(),
            strategy: None,
            quantity_calculations: vec![],
            costing: None,
            review_versions: vec![],
            restorations: vec![],
            documents: vec![],
            items: vec![item("鉄骨工事", "鉄骨 本体", 28.5, 420_000)],
            flags: vec![],
            snapshot_id: None,
            use_type: None,
            structure: None,
        };
        recompute_derived_flags(&mut session);
        let anc = |s: &EstimateSession| -> Vec<String> {
            s.flags
                .iter()
                .filter(|f| f.check == "ancillary")
                .map(|f| f.message.clone())
                .collect()
        };
        let a = anc(&session);
        assert_eq!(a.len(), 1, "1 テンプレート = 1 flag: {a:?}");
        assert!(a[0].contains("胴縁") && a[0].contains("柱脚"), "{}", a[0]);

        session
            .items
            .push(item("鉄骨工事", "胴縁 C-100×50×20×2.3", 12_000.0, 528));
        recompute_derived_flags(&mut session);
        let a2 = anc(&session);
        assert!(!a2[0].contains("胴縁"), "{}", a2[0]);
        assert!(a2[0].contains("7 件未計上"), "{}", a2[0]);
    }

    #[test]
    fn recompute_derived_flags_checks_unit_price() {
        let mut session = EstimateSession {
            id: "s7".into(),
            project_name: "鉄骨テスト工場".into(),
            revision: 1,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            reconciliation: Vec::new(),
            confirmations: Vec::new(),
            premises: Vec::new(),
            strategy: None,
            quantity_calculations: vec![],
            costing: None,
            review_versions: vec![],
            restorations: vec![],
            documents: vec![],
            items: vec![{
                let mut it = item("電気設備工事", "高天井用 LED 照明器具", 15.0, 42_000);
                it.unit = "台".into();
                it
            }],
            flags: vec![],
            snapshot_id: None,
            use_type: None,
            structure: None,
        };
        let prices = |s: &EstimateSession| -> Vec<String> {
            s.flags
                .iter()
                .filter(|f| f.check == "unit_price")
                .map(|f| f.message.clone())
                .collect()
        };
        recompute_derived_flags(&mut session);
        let p = prices(&session);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].contains("高天井"), "{}", p[0]);

        let before = session.flags.clone();
        recompute_derived_flags(&mut session);
        assert_eq!(before.len(), session.flags.len(), "引き直しで増えない");
        for (a, b) in before.iter().zip(&session.flags) {
            assert_eq!((&a.check, &a.message), (&b.check, &b.message));
        }

        session.items[0].unit_price = 171_987;
        recompute_derived_flags(&mut session);
        assert!(prices(&session).is_empty(), "{:?}", prices(&session));

        session.items[0].unit_price = 42_000;
        session.use_type = Some(crate::estimate::BuildingUse::Office);
        recompute_derived_flags(&mut session);
        assert!(
            prices(&session).is_empty(),
            "事務所なら高天井照明の表は当たらない"
        );
    }

    #[test]
    fn recompute_derived_flags_uses_explicit_use_type_over_inference() {
        let mut session = EstimateSession {
            id: "s5".into(),
            project_name: "○○工場".into(),
            revision: 1,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            reconciliation: Vec::new(),
            confirmations: Vec::new(),
            premises: Vec::new(),
            strategy: None,
            quantity_calculations: vec![],
            costing: None,
            review_versions: vec![],
            restorations: vec![],
            documents: vec![],
            items: vec![item("仮設工事", "外部足場", 1.0, 1_000)],
            flags: vec![],
            snapshot_id: None,
            use_type: None,
            structure: None,
        };
        recompute_derived_flags(&mut session);
        let presets = |s: &EstimateSession| -> Vec<String> {
            s.flags
                .iter()
                .filter(|f| f.check == "use_preset")
                .map(|f| f.message.clone())
                .collect()
        };
        let p = presets(&session);
        assert!(p.iter().any(|m| m.contains("ホイストクレーン")), "{p:?}");
        assert!(
            p.iter().all(|m| m.contains("UpdateSession")),
            "推定 → 訂正誘導"
        );
        assert_eq!(
            session.resolved_use(),
            (crate::estimate::BuildingUse::Factory, true)
        );

        session.use_type = Some(crate::estimate::BuildingUse::Retail);
        recompute_derived_flags(&mut session);
        let p = presets(&session);
        assert!(p.iter().any(|m| m.contains("看板")), "{p:?}");
        assert!(!p.iter().any(|m| m.contains("ホイストクレーン")), "{p:?}");
        assert!(
            p.iter().all(|m| !m.contains("UpdateSession")),
            "明示 → 誘導なし"
        );
        assert_eq!(
            session.resolved_use(),
            (crate::estimate::BuildingUse::Retail, false)
        );
        let view = session_view(&session);
        assert_eq!(view.building.use_label, "店舗");
        assert!(!view.building.use_inferred);
        assert!(view.building.structure_inferred, "構造は明示していない");

        session.structure = Some(crate::estimate::StructureType::Wood);
        recompute_derived_flags(&mut session);
        let cats: Vec<&str> = session
            .flags
            .iter()
            .filter(|f| f.check == "category_checklist")
            .map(|f| f.message.as_str())
            .collect();
        assert!(cats.iter().any(|m| m.starts_with("木工事")), "{cats:?}");
        assert!(!cats.iter().any(|m| m.starts_with("鉄骨工事")), "{cats:?}");
    }

    #[test]
    fn session_use_type_and_structure_json_round_trip() {
        let old = r#"{"id":"s","project_name":"p","revision":1,"created_at":"2026-09-01T00:00:00Z",
                      "updated_at":"2026-09-01T00:00:00Z","documents":[],"items":[]}"#;
        let mut s: EstimateSession = serde_json::from_str(old).expect("v3 以前の JSON が読める");
        assert!(s.use_type.is_none() && s.structure.is_none());
        let v = serde_json::to_value(&s).unwrap();
        assert!(
            v.get("use_type").is_none() && v.get("structure").is_none(),
            "None は省略"
        );
        s.use_type = Some(crate::estimate::BuildingUse::Medical);
        s.structure = Some(crate::estimate::StructureType::Rc);
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["use_type"], "medical");
        assert_eq!(v["structure"], "rc");
        let back: EstimateSession = serde_json::from_value(v).unwrap();
        assert_eq!(back.use_type, Some(crate::estimate::BuildingUse::Medical));
        assert_eq!(back.structure, Some(crate::estimate::StructureType::Rc));
    }

    #[test]
    fn recompute_derived_flags_document_coverage() {
        let mut primary = doc("M-003 衛生平面図.pdf", 1391.69);
        primary.is_primary = true;
        let mut session = EstimateSession {
            id: "s4".into(),
            project_name: "テスト工場".into(),
            revision: 1,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            reconciliation: Vec::new(),
            confirmations: Vec::new(),
            premises: Vec::new(),
            strategy: None,
            quantity_calculations: vec![],
            costing: None,
            review_versions: vec![],
            restorations: vec![],
            documents: vec![primary],
            items: vec![item("鉄骨工事", "鉄骨 本体", 1.0, 1_000)],
            flags: vec![],
            snapshot_id: None,
            use_type: None,
            structure: None,
        };
        recompute_derived_flags(&mut session);
        let coverage: Vec<_> = session
            .flags
            .iter()
            .filter(|f| f.check == "document_coverage")
            .collect();
        assert_eq!(coverage.len(), 2, "資料1点 (info) + 非意匠主図面 (warn)");
        assert!(
            coverage
                .iter()
                .any(|f| f.message.contains("資料が 1 点のみ"))
        );
        assert!(
            coverage.iter().any(|f| f.message.contains("機械設備")
                && matches!(f.severity, crate::estimate::FlagSeverity::Warn)),
            "衛生平面図 → 機械設備 と判定し warn"
        );

        let mut arch = doc("A-101 1階平面図.pdf", 2000.0);
        arch.is_primary = false;
        session.documents.push(arch);
        recompute_primary(&mut session.documents);
        recompute_derived_flags(&mut session);
        assert!(
            !session.flags.iter().any(|f| f.check == "document_coverage"),
            "意匠図が主図面になり資料も 2 点 → カバレッジ flag は消える"
        );
    }

    #[test]
    fn discipline_from_filename() {
        assert_eq!(
            doc("M-003 衛生平面図.pdf", 0.0).discipline().as_deref(),
            Some("機械設備")
        );
        assert_eq!(
            doc("A-101 1階平面図.pdf", 0.0).discipline().as_deref(),
            Some("意匠")
        );
        assert_eq!(
            doc("S-201 基礎伏図.pdf", 0.0).discipline().as_deref(),
            Some("構造")
        );
        assert_eq!(doc("E-01.pdf", 0.0).discipline().as_deref(), Some("電気"));
        assert_eq!(doc("estimate.pdf", 0.0).discipline(), None);
        assert_eq!(doc("見積書.pdf", 0.0).discipline(), None);
        assert_eq!(
            doc("E-01 立面図.pdf", 0.0).discipline().as_deref(),
            Some("電気")
        );
        assert_eq!(
            doc("A-06 配置図.pdf", 0.0).discipline().as_deref(),
            Some("意匠")
        );
        assert_eq!(doc("配置図.pdf", 0.0).discipline().as_deref(), Some("意匠"));
    }

    #[test]
    fn recompute_primary_picks_largest_floor_area() {
        let mut docs = vec![
            doc("立面図.pdf", 0.0),
            doc("建築図.pdf", 112.6),
            doc("配置図.pdf", 40.0),
        ];
        recompute_primary(&mut docs);
        assert!(!docs[0].is_primary);
        assert!(docs[1].is_primary);
        assert!(!docs[2].is_primary);
        assert_eq!(docs.iter().filter(|d| d.is_primary).count(), 1);
    }

    #[test]
    fn recompute_primary_tie_breaks_first_wins() {
        let mut docs = vec![
            doc("意匠図.pdf", 283.4),
            doc("構造図.pdf", 283.4),
            doc("電気図.pdf", 50.0),
        ];
        recompute_primary(&mut docs);
        assert!(docs[0].is_primary, "同点は先勝ち = 先頭の意匠図");
        assert!(!docs[1].is_primary);
        assert!(!docs[2].is_primary);
    }

    #[test]
    fn bundled_extract_lists_all_documents_with_primary() {
        let mut docs = vec![doc("立面図.pdf", 0.0), doc("建築図.pdf", 112.6)];
        recompute_primary(&mut docs);
        let primary_id = docs[1].id.clone();
        let session = EstimateSession {
            id: "s1".into(),
            project_name: "青葉様邸".into(),
            revision: 1,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            reconciliation: Vec::new(),
            confirmations: Vec::new(),
            premises: Vec::new(),
            strategy: None,
            quantity_calculations: vec![],
            costing: None,
            review_versions: vec![],
            restorations: vec![],
            documents: docs,
            items: vec![],
            flags: vec![],
            snapshot_id: None,
            use_type: None,
            structure: None,
        };
        let bundle = bundled_extract(&session);
        assert_eq!(bundle["document_count"], 2);
        assert_eq!(bundle["primary_document_id"], primary_id);
        let arr = bundle["documents"].as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[1]["filename"], "建築図.pdf");
        assert_eq!(arr[1]["is_primary"], true);
        assert_eq!(arr[1]["floor_area_m2"], 112.6);
    }

    #[test]
    fn view_passes_source_flags_and_refreshes_derived() {
        let source_flag = crate::estimate::CrossCheckFlag {
            check: "area_consistency".into(),
            severity: crate::estimate::FlagSeverity::Warn,
            message: "面積矛盾".into(),
            field: None,
            suggest_confidence: None,
        };
        let stale_derived = crate::estimate::CrossCheckFlag {
            check: "tsubo_rate".into(),
            severity: crate::estimate::FlagSeverity::Warn,
            message: "古い坪単価の判定".into(),
            field: None,
            suggest_confidence: None,
        };
        let session = EstimateSession {
            id: "s1".into(),
            project_name: "テスト案件".into(),
            revision: 1,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            reconciliation: Vec::new(),
            confirmations: Vec::new(),
            premises: Vec::new(),
            strategy: None,
            quantity_calculations: vec![],
            costing: None,
            review_versions: vec![],
            restorations: vec![],
            documents: vec![],
            items: vec![],
            flags: vec![source_flag, stale_derived],
            snapshot_id: None,
            use_type: None,
            structure: None,
        };
        let view = session_view(&session);
        assert_eq!(view.flags.len(), 1, "{:?}", view.flags);
        assert_eq!(view.flags[0].check, "area_consistency");
        assert_eq!(session.flags.len(), 2);
    }

    #[test]
    fn view_surfaces_new_checks_on_untouched_sessions() {
        let old_flag = crate::estimate::CrossCheckFlag {
            check: "confidence".into(),
            severity: crate::estimate::FlagSeverity::Info,
            message: "古い確度の判定".into(),
            field: None,
            suggest_confidence: None,
        };
        let session = EstimateSession {
            id: "s2".into(),
            project_name: "架空鉄工所工場新築工事".into(),
            revision: 63,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            reconciliation: Vec::new(),
            confirmations: Vec::new(),
            premises: Vec::new(),
            strategy: None,
            quantity_calculations: vec![],
            costing: None,
            review_versions: vec![],
            restorations: vec![],
            documents: vec![],
            items: vec![
                item("鉄骨工事", "鉄骨 本体", 28.5, 420_000),
                item("電気設備工事", "高天井用 LED 照明器具", 15.0, 42_000),
            ],
            flags: vec![old_flag],
            snapshot_id: None,
            use_type: None,
            structure: None,
        };
        let view = session_view(&session);
        let checks: Vec<&str> = view.flags.iter().map(|f| f.check.as_str()).collect();
        for expected in ["use_preset", "ancillary", "category_checklist"] {
            assert!(
                checks.contains(&expected),
                "{expected} が出ない: {checks:?}"
            );
        }
        assert!(
            !view.flags.iter().any(|f| f.message == "古い確度の判定"),
            "{:?}",
            view.flags.iter().map(|f| &f.message).collect::<Vec<_>>()
        );
        assert_eq!(session.flags.len(), 1);
        assert!(view.flags.len() > 1, "{checks:?}");
    }

    #[test]
    fn items_from_estimate_flattens_with_db_source() {
        let profile = crate::estimate::BuildingProfile {
            floor_area_m2: 100.0,
            width_mm: 10_000.0,
            depth_mm: 10_000.0,
            stories: 1,
            use_type: crate::estimate::BuildingUse::Commercial,
            structure: crate::estimate::StructureType::Steel,
        };
        let result = crate::estimate::generate_estimate("テスト", &profile);
        let items = items_from_estimate(&result);
        assert!(!items.is_empty());
        assert!(items.iter().all(|i| i.source == ItemSource::UnitPriceDb));
        assert!(
            items.iter().all(|i| i.price_basis.is_some()),
            "初期デフォルト単価も採用版を保存する"
        );
        assert!(items.iter().all(|i| !i.id.is_empty()));
        assert!(items.iter().any(|i| i.category == "直接仮設工事"));
    }

    #[test]
    fn items_from_estimate_preserves_amount_across_the_boundary() {
        let profile = crate::estimate::BuildingProfile {
            floor_area_m2: 1_000.0,
            width_mm: 40_000.0,
            depth_mm: 25_000.0,
            stories: 1,
            use_type: crate::estimate::BuildingUse::Factory,
            structure: crate::estimate::StructureType::Steel,
        };
        let result = crate::estimate::generate_estimate("テスト工場", &profile);
        let items = items_from_estimate(&result);

        let before: Vec<(&str, i64)> = result
            .sections
            .iter()
            .flat_map(|sec| &sec.items)
            .map(|i| (i.name.as_str(), i.amount))
            .collect();
        let after: Vec<(&str, i64)> = items
            .iter()
            .map(|i| (i.name.as_str(), i.amount()))
            .collect();
        assert_eq!(before, after, "変換の境界で金額が変わってはいけない");

        let juden = items
            .iter()
            .find(|i| i.name == "高圧受変電設備")
            .expect("受変電の明細が落ちている");
        assert_eq!(juden.base_price, Some(6_000_000), "基本料が伝播する");
        assert_eq!(
            juden.amount(),
            6_000_000 + (juden.quantity * juden.unit_price as f64).round() as i64
        );
        assert_ne!(
            juden.amount(),
            (juden.quantity * juden.unit_price as f64).round() as i64,
            "単純積とは一致しない (これが一致するなら基本料が消えている = B6 の再発)"
        );

        let wiring = items
            .iter()
            .find(|i| i.name == "幹線・動力・配線")
            .expect("幹線の明細が落ちている");
        assert_eq!(wiring.base_price, None);

        let total: i64 = items
            .iter()
            .map(SessionItem::amount)
            .fold(0i64, i64::saturating_add);
        assert_eq!(total, result.total, "総額が変換で目減りしない");
    }
}
