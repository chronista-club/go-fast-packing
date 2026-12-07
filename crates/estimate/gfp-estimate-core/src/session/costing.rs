//! 土間の明示採用。金額依存の正本と純粋な差分計算。保存/排他/履歴はadapterの責務。
use super::{EstimateSession, PriceBasis, SessionItem, quantity_calculation};
use crate::money;
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;
pub mod guard;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Costing {
    pub id: Uuid,
    pub draft: Draft,
    pub adopted: Option<Adopted>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub currency: String,
    pub rule_version: u32,
    pub rounding: String,
    pub revision: u64,
    pub saved_revision: u64,
    pub content: Model,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub calculation_id: Uuid,
    pub nodes: Vec<Node>,
    pub unrelated: Vec<Unrelated>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub item_id: String,
    pub method: Method,
    pub price: Option<Price>,
    pub scope: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Method {
    Material,
    Placement {
        material_item_id: String,
    },
    Fixed,
    Rate {
        target_ids: Vec<String>,
        basis_points: Option<u32>,
        basis: Option<PriceBasis>,
    },
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Price {
    pub unit_price: i64,
    pub base_price: Option<i64>,
    pub basis: PriceBasis,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unrelated {
    pub item_id: String,
    pub reason: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriceCorrection {
    pub item_id: String,
    pub price: Price,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowValues {
    pub quantity: f64,
    pub quantity_decimal: Option<String>,
    pub unit_price: i64,
    pub base_price: Option<i64>,
    pub price_basis: Option<PriceBasis>,
    pub amount: i64,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub item_id: String,
    pub before: RowValues,
    pub after: RowValues,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    pub session_revision: u64,
    pub draft_revision: u64,
    pub result_id: Uuid,
    pub result_revision: u64,
    pub correction: Option<PriceCorrection>,
    pub rows: Vec<Change>,
    pub before_total: i64,
    pub after_total: i64,
    pub difference: i64,
    pub digest: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetainedExact {
    pub adoption_id: Uuid,
    pub values: RowValues,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Adopted {
    pub id: Uuid,
    pub revision: u64,
    pub saved_revision: u64,
    pub draft: Draft,
    pub result: quantity_calculation::CalculationResult,
    pub preview: Preview,
    pub contexts: BTreeMap<String, Value>,
    /// 非連動へ移した旧管理行。旧floatへ戻さず、由来の採用IDと正確値を保持する。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub retained_exact: BTreeMap<String, RetainedExact>,
}
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Review {
    pub adopted: bool,
    pub needs_review: bool,
    pub can_adopt: bool,
    pub problems: Vec<String>,
}

fn validate_rule(draft: &Draft) -> Result<()> {
    ensure!(
        draft.currency == "JPY" && draft.rule_version == 1 && draft.rounding == "half_up_yen",
        "未対応の通貨・金額計算ルールです"
    );
    Ok(())
}
fn text(value: &str) -> Result<()> {
    ensure!(
        !value.trim().is_empty() && value.len() <= 16000,
        "理由・包含範囲・IDは空でなく上限内で指定してください"
    );
    Ok(())
}
fn next(value: u64) -> Result<u64> {
    value
        .checked_add(1)
        .filter(|v| *v <= money::MAX_SAFE as u64)
        .ok_or_else(|| anyhow::anyhow!("版番号の上限です"))
}
fn item<'a>(s: &'a EstimateSession, id: &str) -> Result<&'a SessionItem> {
    s.items
        .iter()
        .find(|i| i.id == id)
        .ok_or_else(|| anyhow::anyhow!("明細がありません: {id}"))
}
fn values(i: &SessionItem) -> Result<RowValues> {
    ensure!(
        i.quantity.is_finite() && i.quantity.abs() <= 1e9,
        "明細数量の範囲が不正です"
    );
    ensure!(
        i128::from(i.unit_price).abs() <= 1_000_000_000_000
            && i128::from(i.base_price.unwrap_or(0)).abs() <= 1_000_000_000_000,
        "明細単価・基本料の範囲が不正です"
    );
    Ok(RowValues {
        quantity: i.quantity,
        quantity_decimal: i.quantity_decimal.clone(),
        unit_price: i.unit_price,
        base_price: i.base_price,
        price_basis: i.price_basis.clone(),
        amount: money::safe(i128::from(i.try_amount()?))?,
    })
}
fn contexts(s: &EstimateSession, model: &Model) -> Result<BTreeMap<String, Value>> {
    model.nodes.iter().map(|n| {
        let i=item(s,&n.item_id)?;
        Ok((n.item_id.clone(),json!({"name":i.name,"category":i.category,"spec":i.spec,"unit":i.unit,"note":i.note,"sources":i.sources})))
    }).collect()
}
fn basis(value: &PriceBasis, scope: &str) -> Result<()> {
    value.validate()?;
    text(&value.scope)?;
    ensure!(
        value.scope == scope,
        "単価・率根拠の包含範囲と明細の包含範囲が一致しません"
    );
    Ok(())
}
fn price(value: &Price, scope: &str) -> Result<()> {
    basis(&value.basis, scope)?;
    ensure!(
        (0..=1_000_000_000_000).contains(&value.unit_price)
            && (0..=1_000_000_000_000).contains(&value.base_price.unwrap_or(0)),
        "管理行の単価・基本料は非負で上限以内です"
    );
    Ok(())
}
fn dependencies(method: &Method) -> Vec<&str> {
    match method {
        Method::Placement { material_item_id } => vec![material_item_id],
        Method::Rate { target_ids, .. } => target_ids.iter().map(String::as_str).collect(),
        _ => vec![],
    }
}
fn order(model: &Model) -> Result<Vec<usize>> {
    fn visit(
        index: usize,
        model: &Model,
        lookup: &HashMap<&str, usize>,
        marks: &mut [u8],
        out: &mut Vec<usize>,
    ) -> Result<()> {
        ensure!(marks[index] != 1, "金額依存が循環しています");
        if marks[index] == 2 {
            return Ok(());
        }
        marks[index] = 1;
        let mut unique = HashSet::new();
        for id in dependencies(&model.nodes[index].method) {
            ensure!(unique.insert(id), "同じ対象が経費基礎に重複しています");
            let next = *lookup
                .get(id)
                .ok_or_else(|| anyhow::anyhow!("依存先がモデル内にありません: {id}"))?;
            visit(next, model, lookup, marks, out)?;
        }
        marks[index] = 2;
        out.push(index);
        Ok(())
    }
    let lookup: HashMap<_, _> = model
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.item_id.as_str(), i))
        .collect();
    let mut marks = vec![0; model.nodes.len()];
    let mut out = vec![];
    for i in 0..model.nodes.len() {
        visit(i, model, &lookup, &mut marks, &mut out)?;
    }
    Ok(out)
}
fn validate_model(s: &EstimateSession, model: &Model, complete: bool) -> Result<()> {
    ensure!(
        !model.calculation_id.is_nil()
            && model.nodes.len() <= 128
            && model.unrelated.len() + model.nodes.len() <= 2048
            && s.items.len() <= 2048,
        "金額モデルのID・件数が不正です"
    );
    let ids: HashSet<_> = s.items.iter().map(|i| i.id.as_str()).collect();
    ensure!(ids.len() == s.items.len(), "明細IDが重複しています");
    let mut classified = HashSet::new();
    let mut materials = vec![];
    let mut placements = vec![];
    for n in &model.nodes {
        text(&n.item_id)?;
        text(&n.scope)?;
        ensure!(
            classified.insert(n.item_id.as_str()),
            "金額モデルの対象IDが重複しています"
        );
        let i = item(s, &n.item_id)?;
        match &n.method {
            Method::Material => {
                materials.push(n.item_id.as_str());
                ensure!(matches!(i.unit.as_str(), "m3" | "m³"), "材料の単位はm³です");
            }
            Method::Placement { material_item_id } => {
                placements.push(material_item_id.as_str());
                ensure!(matches!(i.unit.as_str(), "m3" | "m³"), "打設の単位はm³です");
            }
            Method::Fixed | Method::Rate { .. } => {
                ensure!(i.unit == "式", "固定費・経費の単位は式です")
            }
        }
        if let Method::Rate {
            target_ids,
            basis_points,
            basis: rate_basis,
        } = &n.method
        {
            ensure!(
                n.price.is_none() && !target_ids.is_empty() && target_ids.len() <= 128,
                "率経費は対象集合と率で定義します"
            );
            ensure!(
                basis_points.is_none_or(|r| r <= 10000),
                "率は0〜10000bpです"
            );
            if let Some(b) = rate_basis {
                basis(b, &n.scope)?;
            }
            if complete {
                ensure!(
                    basis_points.is_some() && rate_basis.is_some(),
                    "率・率根拠が未記録です"
                );
            }
        } else {
            if let Some(p) = &n.price {
                price(p, &n.scope)?;
            }
            if complete {
                ensure!(n.price.is_some(), "単価が未設定です");
            }
        }
    }
    for row in &model.unrelated {
        text(&row.reason)?;
        ensure!(
            ids.contains(row.item_id.as_str()) && classified.insert(row.item_id.as_str()),
            "非連動行が欠落または重複しています"
        );
    }
    order(model)?;
    if complete {
        ensure!(
            materials.len() == 1 && placements.len() == 1 && placements[0] == materials[0],
            "1材料・同数量の1打設を定義してください"
        );
        ensure!(
            classified == ids,
            "未分類の明細があります。依存不明のまま採用できません"
        );
        let c = s
            .quantity_calculations
            .iter()
            .find(|c| c.id == model.calculation_id)
            .ok_or_else(|| anyhow::anyhow!("数量計算がありません"))?;
        ensure!(
            c.item_id == materials[0],
            "数量計算と材料行の対象が違います"
        );
    }
    Ok(())
}
fn evaluate(
    s: &EstimateSession,
    model: &Model,
    result: &quantity_calculation::CalculationResult,
) -> Result<Vec<Change>> {
    validate_model(s, model, true)?;
    quantity_calculation::validate_result(result)?;
    ensure!(result.id == model.calculation_id, "使用数量計算が違います");
    let q = money::milli(&result.output.candidate_m3)?;
    let mut computed: HashMap<&str, RowValues> = HashMap::new();
    for index in order(model)? {
        let n = &model.nodes[index];
        let (quantity, unit_price, base_price, price_basis) = match &n.method {
            Method::Material | Method::Placement { .. } | Method::Fixed => {
                let p = n.price.as_ref().unwrap();
                (
                    if matches!(n.method, Method::Fixed) {
                        1000
                    } else {
                        q
                    },
                    p.unit_price,
                    p.base_price,
                    Some(p.basis.clone()),
                )
            }
            Method::Rate {
                target_ids,
                basis_points,
                basis,
            } => {
                let sum = target_ids
                    .iter()
                    .try_fold(0i128, |sum, id| -> Result<i128> {
                        Ok(sum
                            + i128::from(
                                computed
                                    .get(id.as_str())
                                    .ok_or_else(|| anyhow::anyhow!("経費基礎が未算定です"))?
                                    .amount,
                            ))
                    })?;
                let sum = money::safe(sum)?;
                let amount = money::safe(
                    (i128::from(sum) * i128::from(basis_points.unwrap()) + 5000) / 10000,
                )?;
                (1000, amount, None, basis.clone())
            }
        };
        let exact = money::decimal(quantity);
        let quantity = exact.parse::<f64>()?;
        let amount = money::exact_amount(quantity, &exact, unit_price, base_price)?;
        computed.insert(
            &n.item_id,
            RowValues {
                quantity,
                quantity_decimal: Some(exact),
                unit_price,
                base_price,
                price_basis,
                amount,
            },
        );
    }
    model
        .nodes
        .iter()
        .map(|n| {
            Ok(Change {
                item_id: n.item_id.clone(),
                before: values(item(s, &n.item_id)?)?,
                after: computed.remove(n.item_id.as_str()).unwrap(),
            })
        })
        .collect()
}
fn adopted_current(s: &EstimateSession, c: &Costing) -> Result<()> {
    let adopted = c
        .adopted
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("先に数量を採用してください"))?;
    ensure!(c.draft == adopted.draft, "未採用の金額モデル変更があります");
    ensure!(
        quantity_calculation::current_result(s, c.draft.content.calculation_id)? == &adopted.result,
        "採用した数量が現在の結果と一致しません"
    );
    ensure!(
        contexts(s, &adopted.draft.content)? == adopted.contexts,
        "採用時の対象・出典が変わっています"
    );
    for row in &adopted.preview.rows {
        ensure!(
            values(item(s, &row.item_id)?)? == row.after,
            "採用済み金額と明細が一致しません"
        );
    }
    Ok(())
}
fn retained_exact(s: &EstimateSession, model: &Model) -> Result<BTreeMap<String, RetainedExact>> {
    let mut retained = BTreeMap::new();
    for row in &s.items {
        if row.quantity_decimal.is_none() || model.nodes.iter().any(|n| n.item_id == row.id) {
            continue;
        }
        let old = s
            .costing
            .as_ref()
            .and_then(|c| c.adopted.as_ref())
            .ok_or_else(|| anyhow::anyhow!("正確数量の採用元がありません"))?;
        let current = values(row)?;
        let record = if let Some(previous) = old.retained_exact.get(&row.id) {
            ensure!(
                previous.values == current,
                "保持した正確数量が変わっています"
            );
            previous.clone()
        } else {
            ensure!(
                old.preview
                    .rows
                    .iter()
                    .any(|r| r.item_id == row.id && r.after == current),
                "正確数量の採用元と一致しません"
            );
            RetainedExact {
                adoption_id: old.id,
                values: current,
            }
        };
        retained.insert(row.id.clone(), record);
    }
    Ok(retained)
}

pub fn preview(s: &EstimateSession, correction: Option<PriceCorrection>) -> Result<Preview> {
    guard::validate_saved(s)?;
    let c = s
        .costing
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("金額依存が未記録です"))?;
    validate_rule(&c.draft)?;
    let mut model = c.draft.content.clone();
    if let Some(correction) = &correction {
        adopted_current(s, c)?;
        let node = model
            .nodes
            .iter_mut()
            .find(|n| n.item_id == correction.item_id)
            .ok_or_else(|| anyhow::anyhow!("訂正対象がありません"))?;
        ensure!(
            !matches!(node.method, Method::Rate { .. }),
            "率の訂正は依存モデルを保存して再採用してください"
        );
        node.scope = correction.price.basis.scope.clone();
        node.price = Some(correction.price.clone());
    }
    let result = quantity_calculation::current_result(s, model.calculation_id)?;
    let rows = evaluate(s, &model, result)?;
    let mut before = 0i128;
    let mut after = 0i128;
    for item in &s.items {
        let current = values(item)?.amount;
        before += i128::from(current);
        after += i128::from(
            rows.iter()
                .find(|r| r.item_id == item.id)
                .map(|r| r.after.amount)
                .unwrap_or(current),
        );
    }
    let mut result = Preview {
        session_revision: s.revision,
        draft_revision: c.draft.revision,
        result_id: result.id,
        result_revision: result.revision,
        correction,
        rows,
        before_total: money::safe(before)?,
        after_total: money::safe(after)?,
        difference: money::safe(after - before)?,
        digest: String::new(),
    };
    result.digest = format!("{:x}", Sha256::digest(serde_json::to_vec(&result)?));
    Ok(result)
}
pub fn inspect(s: &EstimateSession) -> Option<Review> {
    let c = s.costing.as_ref()?;
    let mut problems = vec![];
    let can_adopt = match preview(s, None) {
        Ok(_) => true,
        Err(e) => {
            problems.push(e.to_string());
            false
        }
    };
    let needs_review = c.adopted.is_some()
        && match adopted_current(s, c) {
            Ok(()) => false,
            Err(e) => {
                let e = e.to_string();
                if !problems.contains(&e) {
                    problems.push(e);
                }
                true
            }
        };
    Some(Review {
        adopted: c.adopted.is_some(),
        needs_review,
        can_adopt,
        problems,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    id: Uuid,
    content: Model,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Adopt {
    draft_revision: u64,
    result_id: Uuid,
    result_revision: u64,
    preview_digest: String,
    correction: Option<PriceCorrection>,
}
pub fn apply(s: &mut EstimateSession, kind: &str, data: &Value) -> Result<()> {
    let saved_revision = next(s.revision)?;
    // 失敗時にtyped入力自体も汚さない。I/O層も同じ原子的単位で公開する。
    let mut candidate = s.clone();
    match kind {
        "costing.save" => {
            let input: Save = serde_json::from_value(data.clone())?;
            ensure!(
                !input.id.is_nil() && s.costing.as_ref().is_none_or(|c| c.id == input.id),
                "既存の金額モデルIDを使ってください"
            );
            validate_model(s, &input.content, false)?;
            if let Some(c) = &s.costing {
                ensure!(
                    c.draft.content.calculation_id == input.content.calculation_id,
                    "この案の土間計算対象は変更できません"
                );
            }
            candidate.costing = Some(Costing {
                id: input.id,
                draft: Draft {
                    currency: "JPY".into(),
                    rule_version: 1,
                    rounding: "half_up_yen".into(),
                    revision: next(s.costing.as_ref().map(|c| c.draft.revision).unwrap_or(0))?,
                    saved_revision,
                    content: input.content,
                },
                adopted: s.costing.as_ref().and_then(|c| c.adopted.clone()),
            });
        }
        "costing.adopt" | "costing.reprice" => {
            let input: Adopt = serde_json::from_value(data.clone())?;
            ensure!(
                (kind == "costing.reprice") == input.correction.is_some(),
                "数量採用と価格訂正を区別してください"
            );
            let p = preview(s, input.correction.clone())?;
            ensure!(
                p.draft_revision == input.draft_revision
                    && p.result_id == input.result_id
                    && p.result_revision == input.result_revision
                    && p.digest == input.preview_digest,
                "確認後に採用差分が変わりました。再読・再確認してください"
            );
            let c = candidate.costing.as_mut().unwrap();
            if let Some(correction) = input.correction {
                let n = c
                    .draft
                    .content
                    .nodes
                    .iter_mut()
                    .find(|n| n.item_id == correction.item_id)
                    .unwrap();
                n.scope = correction.price.basis.scope.clone();
                n.price = Some(correction.price);
                c.draft.revision = next(c.draft.revision)?;
                c.draft.saved_revision = saved_revision;
            }
            let adopted = Adopted {
                id: Uuid::now_v7(),
                revision: next(c.adopted.as_ref().map(|a| a.revision).unwrap_or(0))?,
                saved_revision,
                draft: c.draft.clone(),
                result: quantity_calculation::current_result(s, c.draft.content.calculation_id)?
                    .clone(),
                contexts: contexts(s, &c.draft.content)?,
                retained_exact: retained_exact(s, &c.draft.content)?,
                preview: p.clone(),
            };
            c.adopted = Some(adopted);
            for row in &p.rows {
                let i = candidate
                    .items
                    .iter_mut()
                    .find(|i| i.id == row.item_id)
                    .unwrap();
                i.quantity = row.after.quantity;
                i.quantity_decimal = row.after.quantity_decimal.clone();
                i.unit_price = row.after.unit_price;
                i.base_price = row.after.base_price;
                i.price_basis = row.after.price_basis.clone();
                // 確度と未回答は採用の副作用にしない。
            }
            super::recompute_derived_flags(&mut candidate);
        }
        _ => bail!("未対応の金額依存操作です"),
    }
    *s = candidate;
    Ok(())
}
