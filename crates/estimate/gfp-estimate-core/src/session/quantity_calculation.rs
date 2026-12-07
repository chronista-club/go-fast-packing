//! 土間の試算候補。明細数量・確度・金額への採用は提供しない。
use super::{EstimateSession, ItemConfidence, SourceRef, strategy};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Calculation {
    pub id: Uuid,
    pub item_id: String,
    pub draft: Draft,
    pub result: Option<CalculationResult>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub revision: u64,
    pub saved_revision: u64,
    pub target: Target,
    pub input: Input,
    pub strategy: Option<strategy::Confirmed>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub id: String,
    pub name: String,
    pub unit: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Input {
    Included { model: Slab },
    Excluded { reason: String },
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub note: String,
    pub sources: Vec<SourceRef>,
    pub confidence: ItemConfidence,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dimension {
    pub mm: u64,
    pub evidence: Evidence,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slab {
    pub width: Dimension,
    pub length: Dimension,
    pub thickness: Dimension,
    pub deductions: Vec<Deduction>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deduction {
    pub id: String,
    pub counterpart_item_id: String,
    pub x_mm: u64,
    pub y_mm: u64,
    pub width_mm: u64,
    pub length_mm: u64,
    pub evidence: Evidence,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CalculationResult {
    pub id: Uuid,
    pub revision: u64,
    pub saved_revision: u64,
    pub draft: Draft,
    pub output: Output,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    pub model: String,
    pub rule_version: u32,
    pub formula: String,
    pub exact_mm3: String,
    pub raw_m3: String,
    pub candidate_m3: String,
    pub rounding: String,
    pub deductions: Vec<DeductionResult>,
    pub check: ArithmeticCheck,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeductionResult {
    pub id: String,
    pub exact_mm3: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArithmeticCheck {
    pub method: String,
    pub exact_mm3: String,
    pub difference_mm3: String,
    pub tolerance_mm3: String,
}
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Review {
    pub id: Uuid,
    pub draft_changed: bool,
    pub strategy_changed: bool,
    pub upstream_changed: bool,
    pub target_changed: bool,
    pub missing_item_ids: Vec<String>,
    pub invalid_sources: bool,
    pub basis_unconfirmed: bool,
}

fn next(value: u64) -> Result<u64> {
    value
        .checked_add(1)
        .filter(|n| *n <= 9_007_199_254_740_991)
        .ok_or_else(|| anyhow::anyhow!("版番号の上限です"))
}
fn target(session: &EstimateSession, id: &str) -> Option<Target> {
    session.items.iter().find(|i| i.id == id).map(|i| Target {
        id: i.id.clone(),
        name: i.name.clone(),
        unit: i.unit.clone(),
    })
}
fn text(value: &str, max: usize) -> Result<()> {
    ensure!(
        !value.trim().is_empty() && value.len() <= max,
        "根拠・理由・IDは空にせず長さの上限内で入力してください"
    );
    Ok(())
}
fn evidence(value: &Evidence, session: &EstimateSession) -> Result<()> {
    text(&value.note, 16_000)?;
    ensure!(value.sources.len() <= 64, "出典が多すぎます");
    for source in &value.sources {
        source.validate(session)?;
    }
    Ok(())
}
fn evidences(input: &Input) -> Vec<&Evidence> {
    match input {
        Input::Excluded { .. } => vec![],
        Input::Included { model } => {
            let mut out = vec![
                &model.width.evidence,
                &model.length.evidence,
                &model.thickness.evidence,
            ];
            out.extend(model.deductions.iter().map(|d| &d.evidence));
            out
        }
    }
}
fn counterparts(input: &Input) -> Vec<&str> {
    match input {
        Input::Excluded { .. } => vec![],
        Input::Included { model } => model
            .deductions
            .iter()
            .map(|d| d.counterpart_item_id.as_str())
            .collect(),
    }
}
fn validate_geometry(model: &Slab) -> Result<()> {
    for dimension in [model.width.mm, model.length.mm, model.thickness.mm] {
        ensure!(
            (1..=1_000_000).contains(&dimension),
            "寸法は1〜1,000,000の整数mmです"
        );
    }
    ensure!(model.deductions.len() <= 32, "控除は32件以内です");
    let mut ids = std::collections::HashSet::new();
    let mut counterparts = std::collections::HashSet::new();
    for (index, d) in model.deductions.iter().enumerate() {
        text(&d.id, 256)?;
        text(&d.counterpart_item_id, 256)?;
        ensure!(ids.insert(&d.id), "控除IDが重複しています");
        ensure!(
            counterparts.insert(&d.counterpart_item_id),
            "同じ相手の複数控除は未対応です"
        );
        ensure!(
            d.x_mm <= 1_000_000
                && d.y_mm <= 1_000_000
                && (1..=1_000_000).contains(&d.width_mm)
                && (1..=1_000_000).contains(&d.length_mm),
            "控除座標・寸法の範囲が不正です"
        );
        ensure!(
            d.x_mm + d.width_mm <= model.width.mm && d.y_mm + d.length_mm <= model.length.mm,
            "控除が外形の範囲外です"
        );
        for p in &model.deductions[..index] {
            ensure!(
                !(d.x_mm < p.x_mm + p.width_mm
                    && p.x_mm < d.x_mm + d.width_mm
                    && d.y_mm < p.y_mm + p.length_mm
                    && p.y_mm < d.y_mm + d.length_mm),
                "控除の範囲が重なっています"
            );
        }
    }
    Ok(())
}
fn validate_input(input: &Input, session: &EstimateSession, item_id: &str) -> Result<()> {
    match input {
        Input::Excluded { reason } => text(reason, 16_000)?,
        Input::Included { model } => {
            validate_geometry(model)?;
            for d in &model.deductions {
                ensure!(
                    d.counterpart_item_id != item_id,
                    "自分自身は控除相手に指定できません"
                );
                ensure!(
                    target(session, &d.counterpart_item_id).is_some(),
                    "控除相手の明細がありません: {}",
                    d.counterpart_item_id
                );
            }
            for e in evidences(input) {
                evidence(e, session)?;
            }
        }
    }
    Ok(())
}
fn upstream_changed(session: &EstimateSession) -> bool {
    strategy::inspect(session)
        .and_then(|r| r.confirmed)
        .is_some_and(|r| {
            r.documents_changed || r.premises_changed || r.confirmations_changed || r.items_changed
        })
}
fn inspect_draft(session: &EstimateSession, id: Uuid, draft: &Draft) -> Review {
    let current = session.strategy.as_ref().and_then(|s| s.confirmed.as_ref());
    let mut missing = counterparts(&draft.input)
        .into_iter()
        .chain(std::iter::once(draft.target.id.as_str()))
        .filter(|id| target(session, id).is_none())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    missing.sort();
    missing.dedup();
    Review {
        id,
        draft_changed: false,
        strategy_changed: draft.strategy.as_ref() != current,
        upstream_changed: upstream_changed(session),
        target_changed: target(session, &draft.target.id).as_ref() != Some(&draft.target),
        missing_item_ids: missing,
        invalid_sources: evidences(&draft.input)
            .iter()
            .any(|e| e.sources.iter().any(|r| r.validate(session).is_err())),
        basis_unconfirmed: draft.strategy.is_none(),
    }
}
fn ready(session: &EstimateSession, id: Uuid, draft: &Draft) -> Result<()> {
    ensure!(
        matches!(draft.input, Input::Included { .. }),
        "対象外の入力は計算できません"
    );
    let review = inspect_draft(session, id, draft);
    ensure!(
        !review.basis_unconfirmed,
        "作業基準を確定してから入力を再保存してください"
    );
    ensure!(
        !review.strategy_changed && !review.upstream_changed && !review.target_changed,
        "作業基準・上流・対象が変わっています。確認後に入力を再保存してください"
    );
    ensure!(
        draft
            .strategy
            .as_ref()
            .unwrap()
            .draft
            .basis
            .items
            .iter()
            .any(|i| i.id == draft.target.id),
        "作業基準に計算対象が含まれていません"
    );
    ensure!(
        review.missing_item_ids.is_empty() && !review.invalid_sources,
        "入力の明細・出典参照に欠落または不正があります"
    );
    validate_input(&draft.input, session, &draft.target.id)
}
/// 結果がある場合は、その当時の入力を現在と比較する。下書きの訂正で結果を書き換えない。
pub fn inspect(session: &EstimateSession) -> Vec<Review> {
    session
        .quantity_calculations
        .iter()
        .map(|c| {
            let used = c.result.as_ref().map(|r| &r.draft).unwrap_or(&c.draft);
            let mut review = inspect_draft(session, c.id, used);
            review.draft_changed = c.result.as_ref().is_some_and(|r| r.draft != c.draft);
            let current = inspect_draft(session, c.id, &c.draft);
            review.missing_item_ids.extend(current.missing_item_ids);
            review.missing_item_ids.sort();
            review.missing_item_ids.dedup();
            review
        })
        .collect()
}
/// 別経路の算術検算。控除体積の和を再利用せず、残るセルを積み上げる。
fn cell_volume(model: &Slab) -> u128 {
    let mut xs = vec![0, model.width.mm];
    let mut ys = vec![0, model.length.mm];
    for d in &model.deductions {
        xs.extend([d.x_mm, d.x_mm + d.width_mm]);
        ys.extend([d.y_mm, d.y_mm + d.length_mm]);
    }
    xs.sort_unstable();
    xs.dedup();
    ys.sort_unstable();
    ys.dedup();
    let mut area = 0u128;
    for x in xs.windows(2) {
        for y in ys.windows(2) {
            let removed = model.deductions.iter().any(|d| {
                x[0] >= d.x_mm
                    && x[1] <= d.x_mm + d.width_mm
                    && y[0] >= d.y_mm
                    && y[1] <= d.y_mm + d.length_mm
            });
            if !removed {
                area += u128::from(x[1] - x[0]) * u128::from(y[1] - y[0]);
            }
        }
    }
    area * u128::from(model.thickness.mm)
}
fn exact_m3(mm3: u128) -> String {
    let whole = mm3 / 1_000_000_000;
    let remainder = mm3 % 1_000_000_000;
    if remainder == 0 {
        whole.to_string()
    } else {
        format!(
            "{whole}.{}",
            format!("{remainder:09}").trim_end_matches('0')
        )
    }
}
fn evaluate(model: &Slab) -> Result<Output> {
    validate_geometry(model)?;
    let total =
        u128::from(model.width.mm) * u128::from(model.length.mm) * u128::from(model.thickness.mm);
    let mut removed = 0u128;
    let mut deductions = vec![];
    for d in &model.deductions {
        let volume =
            u128::from(d.width_mm) * u128::from(d.length_mm) * u128::from(model.thickness.mm);
        removed += volume;
        deductions.push(DeductionResult {
            id: d.id.clone(),
            exact_mm3: volume.to_string(),
        });
    }
    let value = total
        .checked_sub(removed)
        .ok_or_else(|| anyhow::anyhow!("控除が外形を超えています"))?;
    let checked = cell_volume(model);
    let difference = value.abs_diff(checked);
    ensure!(difference == 0, "別経路の算術検算が一致しません");
    let thousandths = (value + 500_000) / 1_000_000;
    Ok(Output {
        model: "rectangular_slab".into(),
        rule_version: 1,
        formula: "(W*L-sum(w*l))*T".into(),
        exact_mm3: value.to_string(),
        raw_m3: exact_m3(value),
        candidate_m3: format!("{}.{:03}", thousandths / 1000, thousandths % 1000),
        rounding: "m3_half_up_3_decimals".into(),
        deductions,
        check: ArithmeticCheck {
            method: "remaining_cells_v1".into(),
            exact_mm3: checked.to_string(),
            difference_mm3: difference.to_string(),
            tolerance_mm3: "0".into(),
        },
    })
}

/// 採用時に保存結果を入力から再検査する。保存された合格印だけを信頼しない。
pub fn current_result(session: &EstimateSession, id: Uuid) -> Result<&CalculationResult> {
    let calculation = session
        .quantity_calculations
        .iter()
        .find(|c| c.id == id)
        .ok_or_else(|| anyhow::anyhow!("数量計算がありません"))?;
    let result = calculation
        .result
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("数量結果が未算定です"))?;
    ensure!(
        result.draft == calculation.draft && result.id == id,
        "数量入力と結果の版が一致しません"
    );
    ready(session, id, &calculation.draft)?;
    validate_result(result)?;
    Ok(result)
}

pub fn validate_result(result: &CalculationResult) -> Result<()> {
    let Input::Included { model } = &result.draft.input else {
        bail!("対象外に数量結果はありません")
    };
    ensure!(
        evaluate(model)? == result.output,
        "保存数量結果と入力の計算が一致しません"
    );
    Ok(())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    id: Uuid,
    item_id: String,
    input: Input,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Calculate {
    id: Uuid,
    draft_revision: u64,
}
/// 保存値・検算印はclientから受けない。失敗時はsessionを変更しない。
pub fn apply(session: &mut EstimateSession, kind: &str, data: &serde_json::Value) -> Result<()> {
    let saved_revision = next(session.revision)?;
    match kind {
        "quantity_calculation.save" => {
            let save: Save = serde_json::from_value(data.clone())?;
            ensure!(!save.id.is_nil(), "計算IDが必要です");
            let target = target(session, &save.item_id)
                .ok_or_else(|| anyhow::anyhow!("計算対象の明細がありません"))?;
            validate_input(&save.input, session, &save.item_id)?;
            let prior = session
                .quantity_calculations
                .iter()
                .find(|c| c.id == save.id);
            if let Some(prior) = prior {
                ensure!(
                    prior.item_id == save.item_id,
                    "計算IDの対象は変更できません"
                );
            }
            ensure!(
                !session
                    .quantity_calculations
                    .iter()
                    .any(|c| c.item_id == save.item_id && c.id != save.id),
                "対象には既存の計算IDを使ってください"
            );
            ensure!(
                prior.is_some() || session.quantity_calculations.len() < 256,
                "計算記録が多すぎます"
            );
            let draft = Draft {
                revision: next(prior.map(|c| c.draft.revision).unwrap_or(0))?,
                saved_revision,
                target,
                input: save.input,
                strategy: session.strategy.as_ref().and_then(|s| s.confirmed.clone()),
            };
            if let Some(c) = session
                .quantity_calculations
                .iter_mut()
                .find(|c| c.id == save.id)
            {
                c.draft = draft;
            } else {
                session.quantity_calculations.push(Calculation {
                    id: save.id,
                    item_id: save.item_id,
                    draft,
                    result: None,
                });
            }
        }
        "quantity_calculation.calculate" => {
            let calculate: Calculate = serde_json::from_value(data.clone())?;
            let index = session
                .quantity_calculations
                .iter()
                .position(|c| c.id == calculate.id)
                .ok_or_else(|| anyhow::anyhow!("保存済み入力がありません"))?;
            let record = &session.quantity_calculations[index];
            ensure!(
                record.draft.revision == calculate.draft_revision,
                "入力版が変わっています"
            );
            ready(session, record.id, &record.draft)?;
            let Input::Included { model } = &record.draft.input else {
                unreachable!()
            };
            let result = CalculationResult {
                id: record.id,
                revision: next(record.result.as_ref().map(|r| r.revision).unwrap_or(0))?,
                saved_revision,
                draft: record.draft.clone(),
                output: evaluate(model)?,
            };
            session.quantity_calculations[index].result = Some(result);
        }
        _ => bail!("未対応の数量計算操作です。明細への採用は提供していません"),
    }
    Ok(())
}
