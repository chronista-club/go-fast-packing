//! 積算セッションのモデル — 明細行・資料・セッション・表示用ビュー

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

/// 明細行の出典
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemSource {
    /// 既存単価 DB (図面自動算出)
    UnitPriceDb,
    /// Claude が相場感で補完
    Claude,
    /// 手動編集 (Phase 2 以降)
    Manual,
}

// 明細行の確度 — **数量・単価の根拠がどこまで固まっているか** (I3)。
//
// これまでは note の文章に「確定値」「仮定:」と書くだけで機械に読めず、
// 納品前の「要確定リスト」を人が手で起こしていた
// (dogfood: `docs/ESTIMATE-M003-2026-08-30.md` §5)。構造化して自動生成の材料にする。
//
// **LLM は根拠の判定が得意**で、その判定結果を構造として残せるかどうかが
// 決定論側 (クロスチェック・CSV 納品) との接点になる。
// `JsonSchema` は MCP の AddItem 入力スキーマで 3 値の enum として公開するため
// (LLM に許容値がそのまま見える)。schemars の schema を公開し、transport に依存せず入力契約を共有する。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemConfidence {
    Confirmed,
    Assumed,
    Placeholder,
}

impl Default for ItemConfidence {
    /// 既定は Assumed。「確定と宣言されるまでは推定」に倒す
    /// (store JSON の旧データも、単価DB の生成行も、実態は推定なので嘘にならない)。
    fn default() -> Self {
        Self::Assumed
    }
}

impl ItemConfidence {
    /// 納品前に確定が要るか (= 要確定リストに載るか)
    pub fn needs_confirmation(self) -> bool {
        !matches!(self, Self::Confirmed)
    }

    /// CSV・UI 表示用の日本語ラベル
    pub fn label(self) -> &'static str {
        match self {
            Self::Confirmed => "確定",
            Self::Assumed => "推定",
            Self::Placeholder => "仮置き",
        }
    }
}

/// f64 を number / string の両対応で受ける (B1 対策、MCP-FEEDBACK-2026-08-30。`mcp.rs::de_opt_f64_lenient`
/// の非 Option 版)。クライアントによっては `1.0` のような「小数部ゼロの浮動小数点リテラル」が文字列
/// `"1.0"` として届く — RenderRegion の応答 `source_ref` は `x1: 1.0` を普通に含むので、素の `f64` だと
/// 「そのまま sources に渡す」動線がそのクライアントで丸ごと落ちる (レビュー指摘)。スキーマは number のまま。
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
    /// 比率として成立しているか (0 ≤ x0 < x1 ≤ 1、y も同様)。NaN は不成立。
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

// 明細行の**出典** (S3 後続、`docs/PANE-MECHANISM.md` §8 Q5): 数量 / 単価の根拠になった図面の場所。
//
// これまで出典は note の文章 (「A-07 求積表より」) だけで、GUI は図番を正規表現で拾って台帳と
// 突き合わせていた (heuristics)。構造化すると「行を選ぶと図面の**その領域**へ飛ぶ」が決定論になり、
// CSV 納品の「出典」列にも出せる。**セッションが束ねた資料** (`documents[].id`) を指す — 積算士が
// 読める図面は束ねた資料だけなので、これで足りる。複数可 (先頭が主出典)。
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
    /// CSV / 表示用の短い名前: 図番があれば「A-07 p10」、無ければ資料のファイル名 (拡張子なし) + ページ。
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

    /// 形の検証 (store が AddItem / UpdateItem で呼ぶ): ページ ≥ 1、領域は比率、資料はセッションに存在。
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

/// 明細の出典を CSV の 1 セルに (「A-07 p10; A-08 p11」)。無ければ空。
pub fn sources_label(item: &SessionItem, s: &EstimateSession) -> String {
    item.sources
        .iter()
        .map(|r| r.label(s))
        .collect::<Vec<_>>()
        .join("; ")
}

// 採用単価の根拠。金額は明細の unit_price / base_price に固定して保存する。
// 共通デフォルトや過去案件の更新を、既存の見積へ自動反映しない。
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
    /// CSV は機械用キーではなく、納品先が読める日本語で根拠を残す。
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

/// 明細行
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct SessionItem {
    pub id: String,
    /// 工事種別 (= 表示時の section 名)
    pub category: String,
    pub name: String,
    #[serde(default)]
    pub spec: String,
    pub quantity: f64,
    /// 明示採用した管理行だけが持つ正確な小数3桁。旧行には追加しない。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity_decimal: Option<String>,
    pub unit: String,
    /// 単価 (円)
    pub unit_price: i64,
    /// 基本料 (円)。「基本料 ＋ 従量」型の単価で数量に依らず掛かる固定費
    /// (受変電・仮設電気・揚重・重機回送など)。None = 基本料なし。
    ///
    /// B6 (MCP-FEEDBACK-2026-08-30): これが無いと `amount = 数量 × 単価` しか
    /// 表現できず、単価DB が spec に「基本¥6,000,000＋¥70,000/kVA」と謳っていても
    /// 基本料が金額から丸ごと落ちる。store JSON の旧データは None で挙動不変。
    #[serde(default)]
    pub base_price: Option<i64>,
    /// 根拠メモ
    #[serde(default)]
    pub note: String,
    /// 数量・単価の確度 (I3)。既定は Assumed (旧データも推定として扱う)
    #[serde(default)]
    pub confidence: ItemConfidence,
    /// 数量の確度。旧データは従来の confidence を継承する。
    #[serde(default)]
    pub quantity_confidence: Option<ItemConfidence>,
    /// 採用単価のスナップショット。数量確度だけ指定され根拠が無い場合、単価は未確定。
    #[serde(default)]
    pub price_basis: Option<PriceBasis>,
    pub source: ItemSource,
    /// 出典 (S3 後続、sessions.json v3)。空 = 未記録 (旧データ / 相場感だけの行)。JSON では空なら省略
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

    /// 旧クライアントの単一バッジにも、両方を合わせた確度を返す。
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

    /// 金額 (円) = 基本料 + 数量 × 単価 (従量分を四捨五入)。
    /// 基本料なし (None) の行は従来どおり単純積。和は saturating (桁違いの入力で overflow panic させない —
    /// 2026-09-04 の MCP 無応答の再発防止。入力の桁は [`validate_item_numbers`] が先に弾く)。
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

/// 1案件に束ねる資料 (図面 PDF 1枚)。複数資料 → 1積算 の構成単位。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionDocument {
    pub id: String,
    /// アップロード時のファイル名
    pub filename: String,
    /// この資料単体の PDF 抽出 digest (数量根拠。Claude が GetExtract で読む)
    pub extract: Value,
    /// 主図面か (= 案件内で床面積最大。初期積算の基準)
    pub is_primary: bool,
    pub uploaded_at: DateTime<Utc>,
    /// 原本 (一次資料) の sha256 (hex 64)。content-addressed 保存キー
    /// (`GFP_ESTIMATE_DOCS_PATH/{sha256}.pdf`、originals.rs)。ObjectRef 形メタデータ
    /// (将来 ObjectRecords 統合で obr_ pointer に差し替え)。原本未保存の旧データは None
    #[serde(default)]
    pub sha256: Option<String>,
    /// 原本サイズ (bytes)。旧データは None
    #[serde(default)]
    pub size: Option<u64>,
    /// 原本 MIME (現状 application/pdf 固定)。旧データは None
    #[serde(default)]
    pub content_type: Option<String>,
    /// 案件フォルダからの相対パス (`/` 区切り・NFC)。**L-3 = R3: 案件フォルダ内の PDF は複製せず、
    /// 台帳 `sources.json` と同じ相対パス + sha256 で参照する** (`docs/LOCAL-FIRST.md` L-3)。
    /// 読むときは `<案件>/<source_path>` を sha256 で照合し、動いていれば台帳から sha256 で探す
    /// (`originals::resolve_original`)。案件フォルダ外 / REST / base64 経路は None (原本コピー)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
}

impl SessionDocument {
    /// digest から床面積 (m²) を取り出す。無ければ 0.0 (主図面判定の最小値)
    pub fn floor_area_m2(&self) -> f64 {
        self.extract
            .get("floor_area_m2")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
    }

    /// ファイル名から分野 (意匠 / 構造 / 電気 / 機械設備 / 外構) を best-effort 推定する
    /// (I4 の「主図面が意匠図でない」warn の判定材料)。判別不能なら None。
    ///
    /// `IndexSheets` のタイトル欄解析ではなくファイル名を使うのは、抽出 digest に
    /// 図面名称を持っていない既存セッションでも判定できるようにするため
    /// (store の JSON migration が要らない)。実案件のファイル名は
    /// `M-003 衛生平面図.pdf` のように図番と図面名を含むのが通例で、判定材料として十分。
    pub fn discipline(&self) -> Option<String> {
        let stem = self
            .filename
            .rsplit_once('.')
            .map_or(self.filename.as_str(), |(base, _)| base);
        cad_core::drawing::classify_discipline(Some(stem), drawing_no_token(stem))
    }
}

/// ファイル名の先頭トークンが図番の形 (英字始まり + 数字を含む ASCII) なら返す。
///
/// `classify_discipline` の図番フォールバックは **先頭の英字 1 文字**で分野を決めるため、
/// 任意の語を渡すと `estimate.pdf` の `e` が「電気」に化ける。図番らしさで絞る。
fn drawing_no_token(stem: &str) -> Option<&str> {
    stem.split_whitespace().next().filter(|t| {
        t.starts_with(|c: char| c.is_ascii_alphabetic())
            && t.chars().any(|c| c.is_ascii_digit())
            && t.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

/// 資料群の中で床面積最大のものを主図面に設定する。資料ゼロなら何もしない。
///
/// 同点は先勝ち (= 先に追加された資料を優先)。`max_by` は同点で最後の要素を
/// 返すため使わず、strict `>` で更新する fold で「最初の最大」を選ぶ。
/// (routes 側の初期積算の基準選択と挙動を揃えるため、ここが唯一の規則)
pub fn recompute_primary(docs: &mut [SessionDocument]) {
    let primary_idx = largest_floor_area_idx(docs.iter().map(SessionDocument::floor_area_m2));
    for (i, doc) in docs.iter_mut().enumerate() {
        doc.is_primary = Some(i) == primary_idx;
    }
}

/// 床面積列の中で最大値の index を返す (同点は先勝ち)。空なら None。
/// 主図面選択の規則を一箇所に集約 (store の resave と routes の初期積算で共用)。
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

/// 積算セッション (永続化の単位)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EstimateSession {
    pub id: String,
    pub project_name: String,
    /// 変更ごとに増分。WebUI の変更検知と LLM の confirm に使う
    pub revision: u64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// 束ねた資料群 (各資料の digest を保持)。空案件は空 Vec。
    #[serde(default)]
    pub documents: Vec<SessionDocument>,
    /// 図面・工事範囲・明細の照合記録 (v6)。旧データは未記録。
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
    /// 受領スナップショットの pin (L-3 = R3、`docs/PROJECT-SOURCES.md` §2.3)。案件フォルダの台帳
    /// `sources.json` の `snapshots[].id`。「◯月◯日受領図による」の機械可読版で、**最後に案件フォルダの
    /// PDF を束ねたとき**の最新スナップショットを指す (削除では動かない。空案件 / 案件外の PDF だけでは
    /// 付かない)。台帳を知らない経路 (REST / base64 / 未紐付け) は None
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_id: Option<String>,
    /// 建物用途 (B-4、sessions.json v4)。None = 案件名から推定 ([`crate::estimate::BuildingUse::infer`])。
    /// 用途別プリセット (`check=use_preset`)、工種の確認案内と坪単価レンジの軸。`CreateSession(use_type)` /
    /// `UpdateSession(patch={use_type})` で明示する (推定が外れる案件名は多い)。JSON では None なら省略
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_type: Option<crate::estimate::BuildingUse>,
    /// 構造種別 (B-4、v4)。None = 案件名から推定 ([`crate::estimate::StructureType::infer`])。
    /// 必須工事種別チェックリスト (`check=category_checklist`) の分岐軸
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structure: Option<crate::estimate::StructureType>,
}

/// セッション作成時に渡す建物属性 (B-4)。どちらも None なら案件名から推定される。
/// `create_full` / `UpdateSession` の入口で束ねる (引数を増やし続けないため)。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BuildingAttrs {
    pub use_type: Option<crate::estimate::BuildingUse>,
    pub structure: Option<crate::estimate::StructureType>,
}

impl EstimateSession {
    /// 主図面 (床面積最大) を返す。資料ゼロなら None。
    pub fn primary_document(&self) -> Option<&SessionDocument> {
        self.documents
            .iter()
            .find(|d| d.is_primary)
            .or_else(|| self.documents.first())
    }

    /// 用途 — 明示があればそれ、無ければ案件名から推定。戻りの bool は「推定か」
    /// (flag メッセージで UpdateSession での訂正を促すかどうか)。
    pub fn resolved_use(&self) -> (crate::estimate::BuildingUse, bool) {
        match self.use_type {
            Some(u) => (u, false),
            None => (
                crate::estimate::BuildingUse::infer(&self.project_name),
                true,
            ),
        }
    }

    /// 構造 — 明示があればそれ、無ければ案件名から推定。戻りの bool は「推定か」。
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

/// GetExtract 用: 全資料の digest を束ねた数量根拠。
/// Claude は平面図・立面図・構造図を横断して数量を突き合わせる。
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

/// 積算セッションを CSV (Excel 互換・UTF-8 BOM・CRLF) へ整形する。**納品 deliverable の実体**
/// (Gate A の対象)。列: 工事種別 / 名称 / 仕様 / 数量 / 単位 / 単価 / 基本料 / 金額 / 確度 / 備考 /
/// **出典** (11 列目、「A-07 p10; A-08 p11」。S3 後続で末尾に追加 — 既存 10 列は不変、設計裁定
/// 2026-09-04)、末尾に合計行 + **要確定リスト** (I3、confirmed でない行を影響額順に)。
/// 基本料列は B6 で追加 (無いと「基本料＋従量」型の行が 数量×単価 ≠ 金額 になり検算できない)。
/// STL と同じく「gate は route 層、生成は純関数で疎結合」を保つ。
pub fn session_to_csv(s: &EstimateSession) -> String {
    // カンマ・引用符・改行を含む場合だけ RFC 4180 で quote する。
    fn esc(field: &str) -> String {
        if field.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", field.replace('"', "\"\""))
        } else {
            field.to_string()
        }
    }
    // Excel が UTF-8 の日本語を文字化けせず開くための BOM
    let mut out = String::from("\u{feff}");
    // 基本料は独立列。これが無いと「基本料＋従量」型の行で 数量×単価 ≠ 金額 になり、
    // 納品先が Excel で検算できない (B6)。基本料なしの行は空欄。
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
    // 列数はヘッダと揃える (工事種別..備考,出典 = 11 列)
    out.push_str(&format!(",合計,,,,,,{total},,,\r\n"));
    out.push_str(&confirmation_list_csv(s));
    out
}

/// **要確定リスト** (I3) — confidence が confirmed でない行を、影響額の大きい順に並べる。
///
/// dogfood では納品前のこの一覧を人が手で起こしていた
/// (`docs/ESTIMATE-M003-2026-08-30.md` §5)。confidence を構造で持つことで自動生成できる。
/// 「どの資料があれば確定するか」は note に書かれた根拠を転記する
/// (資料名の構造化は I2 の `basis.source_drawing` の領分)。
///
/// 確定済みだけなら見出しごと出さない (納品物に空セクションを残さない)。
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
    // 影響額の降順 (納品前に潰す優先順位そのもの)。同額は名称で安定化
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

    // Creo: 設計記録 — 数量確定と単価確定を混同しない。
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

    /// B6: 基本料付きの行は「基本料」列に出し、金額 = 基本料 + 数量×単価 になる。
    /// 納品先が Excel で検算できる形を保つ (列が無いと 数量×単価 ≠ 金額 になる)。
    #[test]
    fn csv_has_base_price_column() {
        let mut it = item("電気", "高圧受変電設備", 28.0, 70_000);
        it.base_price = Some(6_000_000);
        let csv = session_to_csv(&session(vec![it]));
        assert!(
            csv.contains("28,㎡,70000,6000000,7960000,"),
            "数量,単位,単価,基本料,金額 が並ぶ (6,000,000 + 28×70,000 = 7,960,000)\n{csv}"
        );
        // 基本料なしの行は空欄 (JSON の欠落・None と表現を揃える)
        let plain = session_to_csv(&session(vec![item("躯体", "コンクリート", 10.0, 20_000)]));
        assert!(
            plain.contains("10,㎡,20000,,200000,"),
            "基本料なしは空欄\n{plain}"
        );
    }

    /// S3.1: 領域の f64 は `"1.0"` のような文字列でも受ける (B1 対策)。正規化は clamp → 比率検証。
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

    /// S3 後続: 11 列目「出典」。図番があれば「A-07 p10」、無ければ資料名 + ページ、複数は「; 」区切り、
    /// 無ければ空欄。合計行の列数もヘッダと揃う。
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

    /// I3: 要確定リスト — confirmed でない行を影響額の降順で CSV 末尾に出す。
    /// dogfood で人が手書きしていた ESTIMATE-M003 §5 の自動生成にあたる。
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
        // 以降は要確定リストの中だけを見る (本体表の並び順に引きずられないように)
        let list = &csv[csv.find("要確定リスト").unwrap()..];
        // 影響額の降順 (空調 800万 → 衛生器具 100万)。潰す優先順位そのもの
        let air = list.find("空調機器").expect("空調が載る");
        let fixture = list.find("衛生器具").expect("衛生器具が載る");
        assert!(air < fixture, "影響額の大きい順\n{list}");
        // 根拠 (note) を転記する
        assert!(list.contains("M-005 機器表 待ち"));
        // confirmed の行は載らない
        assert!(
            !list.contains("鉄骨 本体"),
            "確定済みは要確定リストに出さない"
        );
    }

    /// 全行 confirmed なら見出しごと出さない (納品物に空セクションを残さない)。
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

/// 一覧用メタ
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
    /// 受領スナップショットの pin (L-3)。無ければ null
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

/// 表示用: 資料 1枚 (digest 全体ではなく一覧に要る分だけ)
#[derive(Debug, Serialize)]
pub struct DocumentView {
    pub id: String,
    pub filename: String,
    pub is_primary: bool,
    pub floor_area_m2: f64,
    pub uploaded_at: DateTime<Utc>,
    /// 案件フォルダからの相対パス (L-3 の台帳参照)。原本コピーの資料は null
    pub source_path: Option<String>,
    /// 原本の sha256 (台帳 `files[].sha256` と突き合わせる識別子)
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

/// 表示用: 明細行 + 算出金額
#[derive(Debug, Serialize)]
pub struct ItemView {
    #[serde(flatten)]
    pub item: SessionItem,
    pub amount: i64,
}

/// 表示用: 工事種別ごとのまとまり
#[derive(Debug, Serialize)]
pub struct SectionView {
    pub name: String,
    pub items: Vec<ItemView>,
    pub subtotal: i64,
}

/// 表示用: セッション全体 (小計・合計は読み出し時に算出)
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
    /// 決定論クロスチェックの検出フラグ (WebUI が severity 別に表示)
    pub flags: Vec<crate::estimate::CrossCheckFlag>,
    /// 受領スナップショットの pin (L-3 = R3)。「どの受領図によるか」。無ければ null
    pub snapshot_id: Option<String>,
    /// 建物用途・構造 (B-4)。推定なら `*_inferred=true` (UpdateSession で直せる)
    pub building: BuildingView,
}

/// GetSession の `building` — 用途・構造の解決結果 (明示 or 案件名からの推定)。
#[derive(Debug, Clone, Serialize)]
pub struct BuildingView {
    pub use_type: crate::estimate::BuildingUse,
    pub use_label: &'static str,
    /// true = 案件名からの推定 (明示されていない)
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

/// category の初出順で section にグループ化してビューを組む。
///
/// **導出 flag は保存値ではなく「今の明細」から引き直す (B-8、2026-09-05 実機検証)。**
/// `recompute_derived_flags` はセッションを**変更する**経路でしか走らないので、新しい check を
/// 足しても、その後 1 度も編集されていないセッションでは保存済みの古い flags しか出ない
/// (実機で「用途・構造を設定したら 2 件 → 13 件」= 設定が効いたのではなく、引き直しが走った)。
/// ここで引き直せば **GetSession / REST の GET / Unison の GetSession が読むだけで最新の検出**に
/// なる (`ListSessions` は `SessionMeta` を返し flags を持たないので対象外)。
///
/// 永続化はしない (読み取りが FS を変えない規律)。次に明細を編集した時点で store 側の
/// [`recompute_derived_flags`] が同じ結果を書き込む。gfp-app は `sessions.json` を直読みするので
/// この経路を通らない — そちらも同じcoreで **読取snapshot内だけ引き直す**。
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
        // B-8: 導出 flag は保存値ではなく今の明細から引き直す (source 由来だけ温存)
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

/// 既存の決定論積算 (estimate.rs) の出力をフラットな明細行に変換する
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
                // 0 は「基本料なし」なので None に畳む (既存行と同じ形に保つ)
                base_price: (item.base_price != 0).then_some(item.base_price),
                note: String::new(),
                // 単価DB × 幾何導出は原単位推定。図面から確定した値ではない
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

/// 導出 flag の一覧 (毎回まるごと引き直す対象)。
///
/// 対象は 3 種:
/// - `tsubo_rate` — 明細合計 ÷ 坪 (明細 or 床面積が変わると陳腐化する)
/// - `category_checklist` — 必須工事種別の欠落 (B8。明細のカテゴリ集合から導出)
/// - `use_preset` — 用途別プリセット「必ず問う」明細の欠落 (B-4。明細行 × 用途から導出)
/// - `ancillary` — 本体を計上した工種の付帯・役物の欠落 (B-2。明細行から導出)
/// - `unit_price` — 実勢単価レンジからの乖離 (B-1。明細行の単価から導出)
/// - `document_coverage` — 資料点数・主図面の分野 (I4。資料の増減で変わる)
/// - `confidence` — 未確定明細の件数・金額比率 (I3。明細の確度で変わる)
/// - `quantity_confirmation` — 住宅の一式行で確認する数量 (B1。数量の確度から導出)
///
/// 抽出モデル由来の flag (geometry_deviation / area_consistency / work_division /
/// extraction_source) は明細にもドキュメント構成にも依存しない (= 作成時の抽出で確定)
/// ので温存する。ここが「導出 flag」と「source 由来 flag」の境界。
///
/// セッションを変更する全経路 (create / item 3種 / document 3種) から呼ぶことで、
/// REST と stdio MCP で検出内容が食い違わないようにしている。
/// 導出 flag の種別 — 「現在のセッション状態から毎回引き直す」もの。
/// ここに載せ忘れると、編集のたびに同じ flag が積み上がる (`retain` で消えない)。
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

/// **現在のセッション状態から導出できる** cross-check を組み立てる (純関数)。
///
/// `&EstimateSession` しか取らないので、読み取り経路 ([`session_view`]) が **clone せずに**
/// 呼べる。実測では 1 セッション 54KB (架空鉄工所、明細 60 行。支配項は items と `sources`) で、
/// 絶対値なら clone しても許容範囲だった — それでも切り出すのは**構造**の理由: 読み取りが
/// ポーリング経路 (REST の GET) を兼ねること、`let s = &fresh;` のシャドウイングが読みにくいこと、
/// そして「導出 flag はセッション状態の純関数である」という性質を型で示せること (レビュー指摘)。
pub fn derived_flags(session: &EstimateSession) -> Vec<crate::estimate::CrossCheckFlag> {
    let mut out: Vec<crate::estimate::CrossCheckFlag> = Vec::new();

    // 用途・構造は明示 (v4) があればそれ、無ければ案件名から推定 (B-4)
    let (use_type, use_inferred) = session.resolved_use();
    let (structure, _) = session.resolved_structure();

    // 坪単価 — 主図面 (床面積) が無い案件は判定不能なので付けない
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

    // B8: 標準工事種別チェックリストとの突合 (明細が空なら判定しない)
    out.extend(crate::estimate::missing_category_flags(
        session.items.iter().map(|i| i.category.as_str()),
        structure,
        use_type,
    ));

    // B-4: 用途別プリセット「必ず問う」明細との突合 (明細行の category / name で判定)
    out.extend(crate::estimate::use_preset_flags(
        session
            .items
            .iter()
            .map(|i| (i.category.as_str(), i.name.as_str())),
        use_type,
        use_inferred,
    ));

    // B-2: 本体を計上した工種の付帯・役物との突合 (本体が無い工種は問わない)
    out.extend(crate::estimate::ancillary_flags(
        session
            .items
            .iter()
            .map(|i| (i.category.as_str(), i.name.as_str())),
        structure,
    ));

    // B-1: 実勢単価レンジからの乖離 (name / spec / unit / 数量 / 単価 で判定)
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

    // I3: 確度 (未確定の件数・金額比率。詳細は CSV 末尾の要確定リスト)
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

    // I4: 資料カバレッジ (点数・主図面の分野)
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

/// [`derived_flags`] を書き込む側 (store の全変更経路から呼ぶ)。
/// 保存済みの導出 flag を落としてから引き直すので冪等。source 由来 flag
/// (geometry_deviation / area_consistency / work_division / extraction_source /
/// extraction_invalid) は作成時の抽出で確定するので温存する — ここが「導出」と「source 由来」の境界。
pub fn recompute_derived_flags(session: &mut EstimateSession) {
    session
        .flags
        .retain(|f| !DERIVED_CHECKS.contains(&f.check.as_str()));
    let derived = derived_flags(session);
    session.flags.extend(derived);
}

#[cfg(test)]
mod tests {
    // A2: 設計記録 — 住宅の硝子工事は建具への包含確認として案内する。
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
        assert_eq!(item("仮設", "x", 10.5, 333).amount(), 3497); // 3496.5 → 四捨五入
    }

    /// B6: 金額 = 基本料 + 数量 × 単価。基本料なし (None) は従来どおり単純積。
    #[test]
    fn amount_adds_base_price() {
        let mut juden = item("電気設備工事", "高圧受変電設備", 28.0, 70_000);
        assert_eq!(juden.amount(), 1_960_000, "基本料なしは単純積");
        juden.base_price = Some(6_000_000);
        assert_eq!(juden.amount(), 7_960_000, "基本料が乗る");
        // 数量を動かしても基本料は比例しない (単価に丸め込むと壊れる性質)
        juden.quantity = 56.0;
        assert_eq!(juden.amount(), 6_000_000 + 3_920_000);
    }

    /// 旧 JSON (base_price 導入前) が読めること — JSON store の後方互換ガード。
    #[test]
    fn session_item_backward_compat_without_base_price() {
        let old = r#"{"id":"i1","category":"仮設","name":"x","quantity":2.0,"unit":"式",
                      "unit_price":1000,"source":"unit_price_db"}"#;
        let it: SessionItem = serde_json::from_str(old).expect("旧 JSON が読める");
        assert!(it.base_price.is_none());
        assert_eq!(it.amount(), 2000, "既存行の金額は変わらない");
        // I3: confidence 導入前の行は Assumed 扱い
        // (「確定と宣言されるまでは推定」。confirmed に倒すと嘘の確定が生まれる)
        assert_eq!(it.confidence, ItemConfidence::Assumed);
        assert!(it.confidence.needs_confirmation());
    }

    /// I3: 確度は snake_case で JSON に載る (MCP スキーマ・WebUI と語彙を揃える)。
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

    /// 旧 JSON (原本メタ無し時代) が読めること — JSON store の後方互換ガード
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
        let mut primary = doc("建築図.pdf", 100.0); // 主図面 床面積 100㎡ = 30.25 坪
        primary.is_primary = true;
        // 明細に依存しない source 由来 flag。編集後も温存されるべき。
        let source_flag = crate::estimate::CrossCheckFlag {
            check: "area_consistency".into(),
            severity: crate::estimate::FlagSeverity::Warn,
            message: "面積矛盾".into(),
            field: None,
            suggest_confidence: None,
        };
        let mut session = EstimateSession {
            id: "s1".into(),
            project_name: "商業テスト".into(), // Commercial 推論 (レンジ 50万〜150万/坪)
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
            items: vec![item("本体", "仮", 100.0, 170)], // 合計 17,000 = 坪単価 極端に低
            flags: vec![source_flag],
            snapshot_id: None,
            use_type: None,
            structure: None,
        };

        // 明細が安すぎる → 坪単価 flag が付き、source flag は温存される
        recompute_derived_flags(&mut session);
        assert!(
            session.flags.iter().any(|f| f.check == "tsubo_rate"),
            "低すぎる坪単価は flag が付く"
        );
        assert!(
            session.flags.iter().any(|f| f.check == "area_consistency"),
            "source 由来 flag は温存される"
        );

        // 明細を現実的な額に (合計 30,000,000 = 坪単価 ~99万 レンジ内) → 坪単価 flag は消える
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
        // 主図面 (床面積) が無ければ坪単価は判定不能 → flag は付かない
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

    /// B8: 明細のカテゴリ集合に対して必須工事種別の欠落が info flag になること。
    /// 「明細行の name まで見ると欠落が黙って消える」退行 (鉄筋型枠足場 → 鉄筋/型枠を
    /// 計上済みと誤認) のガードも兼ねる。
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
            // 単価DB の初期生成が出すカテゴリ相当 (鉄筋・型枠・屋根・建具・諸経費が無い)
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

        // 「鉄筋型枠足場」は仮設工事の 1 行。鉄筋工事・型枠工事は依然として未計上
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
        // 生成済みのカテゴリは flag が立たない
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

        // 別計上と明示した合算カテゴリはいずれも充足し、他工種のチェックは保つ。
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

    /// B-2: 本体を計上した工種の付帯を問う。付帯を足すと flag が消える (導出 flag として引き直される)。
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

        // 付帯を 1 件足すとその項目だけ消え、件数が減る
        session
            .items
            .push(item("鉄骨工事", "胴縁 C-100×50×20×2.3", 12_000.0, 528));
        recompute_derived_flags(&mut session);
        let a2 = anc(&session);
        assert!(!a2[0].contains("胴縁"), "{}", a2[0]);
        assert!(a2[0].contains("7 件未計上"), "{}", a2[0]); // 鉄骨本体の付帯は 8 項目 (B-12 で無収縮モルタルが加わった)
    }

    /// B-1: 単価が実勢レンジを外れたら warn。直すと消える (導出 flag として引き直される)。
    /// `DERIVED` への登録を落とすと編集のたびに flag が積み上がるので、そこも同時に見る。
    #[test]
    fn recompute_derived_flags_checks_unit_price() {
        let mut session = EstimateSession {
            id: "s7".into(),
            project_name: "鉄骨テスト工場".into(), // 用途 = 工場 (高天井照明の表が効く)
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
                // 実勢表は単位で照合する (item ヘルパーの既定は ㎡)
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

        // 何度引き直しても増えない。**全 7 種**を一度に守る — DERIVED_CHECKS への登録漏れは
        // 編集のたびに flag が積み上がる不具合で、B-1/B-2/B-4 で 3 種増えたばかり。
        // B-8 以降は読み取りも引き直しを通るので、この不変条件の重みが増した (レビュー指摘)
        let before = session.flags.clone();
        recompute_derived_flags(&mut session);
        assert_eq!(before.len(), session.flags.len(), "引き直しで増えない");
        for (a, b) in before.iter().zip(&session.flags) {
            assert_eq!((&a.check, &a.message), (&b.check, &b.message));
        }

        // 実勢に直すと消える
        session.items[0].unit_price = 171_987;
        recompute_derived_flags(&mut session);
        assert!(prices(&session).is_empty(), "{:?}", prices(&session));

        // 用途を変えると表の当たりも変わる (事務所の一般照明は比較しない)
        session.items[0].unit_price = 42_000;
        session.use_type = Some(crate::estimate::BuildingUse::Office);
        recompute_derived_flags(&mut session);
        assert!(
            prices(&session).is_empty(),
            "事務所なら高天井照明の表は当たらない"
        );
    }

    /// B-4: 用途は明示があれば推定に勝つ。工場と推定される案件名でも use_type=retail なら店舗の
    /// プリセット (看板) を問い、クレーンは問わない。推定のときだけ訂正の誘導が付く。
    #[test]
    fn recompute_derived_flags_uses_explicit_use_type_over_inference() {
        let mut session = EstimateSession {
            id: "s5".into(),
            project_name: "○○工場".into(), // 推定なら Factory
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

        // 構造の明示も同じ: 木造にすると鉄骨工事は問わず木工事を問う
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

    /// v4: use_type / structure は無ければ None (旧 JSON)、None は書かない、値は lowercase の英語名。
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

    /// I4: 資料 1 点 + 主図面が非意匠 → info + warn。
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

        // 意匠図を足すと主図面が移り (床面積が大きい)、両 flag とも消える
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

    /// ファイル名からの分野推定 — 図番フォールバックが任意の語で誤爆しないこと。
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
        // 図番トークンのみ (図面名なし) でもプレフィックスで推定できる
        assert_eq!(doc("E-01.pdf", 0.0).discipline().as_deref(), Some("電気"));
        // 図番の形をしていない語は先頭英字で分野を決めない (estimate → 電気 の誤爆防止)
        assert_eq!(doc("estimate.pdf", 0.0).discipline(), None);
        assert_eq!(doc("見積書.pdf", 0.0).discipline(), None);
        // 図番プレフィックスは図面種別語 (立面図 / 配置図) より強い (cad-pdf の優先順、2026-09-02:
        // 「E-02 構内配置 平面図」を意匠にしないため)。ファイル名経路でも同じ規則で、
        // 先頭トークンが図番の形なら E-01 立面図 は電気。図番が無ければ図面種別語で意匠。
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
        assert!(docs[1].is_primary); // 床面積最大
        assert!(!docs[2].is_primary);
        // 主図面は丁度1枚
        assert_eq!(docs.iter().filter(|d| d.is_primary).count(), 1);
    }

    #[test]
    fn recompute_primary_tie_breaks_first_wins() {
        // 同点 (283.4 が2枚) のときは先に追加された方を主図面にする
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
        // 各資料に filename / is_primary / floor_area_m2 が乗る
        assert_eq!(arr[1]["filename"], "建築図.pdf");
        assert_eq!(arr[1]["is_primary"], true);
        assert_eq!(arr[1]["floor_area_m2"], 112.6);
    }

    /// **source 由来の flag は view にそのまま載る**（作成時の抽出で確定するもの）。
    /// 一方、導出 flag（坪単価・チェックリスト・付帯・単価・確度・資料）は保存値ではなく
    /// 今の明細から引き直される（B-8）。この 2 種の境界がここで固定される。
    #[test]
    fn view_passes_source_flags_and_refreshes_derived() {
        let source_flag = crate::estimate::CrossCheckFlag {
            check: "area_consistency".into(), // 抽出由来 = 温存される
            severity: crate::estimate::FlagSeverity::Warn,
            message: "面積矛盾".into(),
            field: None,
            suggest_confidence: None,
        };
        let stale_derived = crate::estimate::CrossCheckFlag {
            check: "tsubo_rate".into(), // 導出 = 今の状態から引き直される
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
            documents: vec![], // 主図面が無いので坪単価は判定不能
            items: vec![],
            flags: vec![source_flag, stale_derived],
            snapshot_id: None,
            use_type: None,
            structure: None,
        };
        let view = session_view(&session);
        assert_eq!(view.flags.len(), 1, "{:?}", view.flags);
        assert_eq!(view.flags[0].check, "area_consistency");
        // 元のセッションは書き換えない (読み取りが状態を変えない)
        assert_eq!(session.flags.len(), 2);
    }

    /// **B-8 の本体**: 新しい check を足しても、その後 1 度も編集されていないセッションでは
    /// 保存済みの古い flags しか出なかった（実機で「用途・構造を設定したら 2 件 → 13 件」）。
    /// `session_view` が引き直すので、**読むだけで**最新の検出が見える。
    #[test]
    fn view_surfaces_new_checks_on_untouched_sessions() {
        // B-4 以前に保存されたセッションを模す: 明細はあるが flags は confidence だけ
        let old_flag = crate::estimate::CrossCheckFlag {
            check: "confidence".into(),
            severity: crate::estimate::FlagSeverity::Info,
            message: "古い確度の判定".into(),
            field: None,
            suggest_confidence: None,
        };
        let session = EstimateSession {
            id: "s2".into(),
            project_name: "架空鉄工所工場新築工事".into(), // 用途は推定で工場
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
        // confidence は仕込んだ古い flag と同じ check なので判別に効かない (レビュー指摘)。
        // 新しい 3 種で見る
        for expected in ["use_preset", "ancillary", "category_checklist"] {
            assert!(
                checks.contains(&expected),
                "{expected} が出ない: {checks:?}"
            );
        }
        // 古い導出 flag は温存ではなく**差し替え** (retain の欠落もここで捕まる)
        assert!(
            !view.flags.iter().any(|f| f.message == "古い確度の判定"),
            "{:?}",
            view.flags.iter().map(|f| &f.message).collect::<Vec<_>>()
        );
        // 保存値は 1 件のままで、view だけが最新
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
        // 元の section 名が category に落ちている
        assert!(items.iter().any(|i| i.category == "直接仮設工事"));
    }

    /// **B6 の再発ガード（境界テスト）**。
    ///
    /// 元のバグは `EstimateItem.amount`（基本料込みで確定済み）を `SessionItem` に
    /// 落とすときに amount を捨てて `数量 × 単価` で再計算する、**この変換の境界**で
    /// 起きた。生成側 (`estimate.rs`) とセッション側 (`amount_adds_base_price`) を
    /// 個別に検証しても、境界を跨ぐアサーションが無いと伝播漏れは素通りする
    /// (`items_from_estimate` の base_price 行を消しても他のテストは 1 本も落ちない)。
    ///
    /// ここでは **変換前後の金額が全行で一致する** ことを直接突き合わせる。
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

        // 変換前の (名称 → 金額) と変換後の (名称 → amount()) が全行一致する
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

        // 受変電は基本料付き — 単純積では ¥6,000,000 足りなくなる行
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

        // 基本料なしの行は None のまま (0 を持ち回らない)
        let wiring = items
            .iter()
            .find(|i| i.name == "幹線・動力・配線")
            .expect("幹線の明細が落ちている");
        assert_eq!(wiring.base_price, None);

        // 合計も一致する (セッションの総額 = 積算結果の総額)
        let total: i64 = items
            .iter()
            .map(SessionItem::amount)
            .fold(0i64, i64::saturating_add);
        assert_eq!(total, result.total, "総額が変換で目減りしない");
    }
}
