use super::*;
use serde_json::Map;

fn sessions(value: &Value) -> Result<&Map<String, Value>> {
    let value = if value.get("version").is_some() {
        value
            .get("sessions")
            .ok_or_else(|| anyhow::anyhow!("sessionsがありません"))?
    } else {
        value
    };
    value
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("sessionsはobjectです"))
}
fn has_costing(value: &Value) -> bool {
    value.get("costing").is_some_and(|v| !v.is_null())
}
fn has_exact(value: &Value) -> bool {
    value["items"].as_array().is_some_and(|items| {
        items
            .iter()
            .any(|i| i.get("quantity_decimal").is_some_and(|v| !v.is_null()))
    })
}
fn financial(value: &Value) -> Result<Value> {
    let rows: Vec<SessionItem> = serde_json::from_value(value["items"].clone())?;
    let mut items = serde_json::to_value(rows)?.as_array().unwrap().clone();
    for item in &mut items {
        if let Some(map) = item.as_object_mut() {
            map.retain(|key, _| {
                matches!(
                    key.as_str(),
                    "id" | "quantity"
                        | "quantity_decimal"
                        | "unit"
                        | "spec"
                        | "unit_price"
                        | "base_price"
                        | "price_basis"
                )
            });
        }
    }
    Ok(Value::Array(items))
}
pub fn validate_saved(session: &EstimateSession) -> Result<()> {
    let Some(c) = &session.costing else {
        ensure!(
            !session.items.iter().any(|i| i.quantity_decimal.is_some()),
            "正確数量には採用した金額モデルが必要です"
        );
        return Ok(());
    };
    ensure!(
        !c.id.is_nil() && c.draft.revision > 0 && c.draft.saved_revision <= session.revision,
        "金額モデルの版が不正です"
    );
    validate_rule(&c.draft)?;
    validate_model(session, &c.draft.content, false)?;
    if let Some(a) = &c.adopted {
        ensure!(
            !a.id.is_nil()
                && a.revision > 0
                && a.saved_revision <= session.revision
                && a.draft.saved_revision <= a.saved_revision,
            "採用結果の版が不正です"
        );
        validate_rule(&a.draft)?;
        let computed = evaluate(session, &a.draft.content, &a.result)?;
        ensure!(
            computed.len() == a.preview.rows.len(),
            "採用結果の行数が不正です"
        );
        for (expected, saved) in computed.iter().zip(&a.preview.rows) {
            ensure!(
                expected.item_id == saved.item_id && expected.after == saved.after,
                "採用金額と計算基礎が一致しません"
            );
            ensure!(
                values(item(session, &saved.item_id)?)? == saved.after,
                "明細と採用金額が一致しません"
            );
        }
        let mut before_total = 0i128;
        let mut after_total = 0i128;
        for current in &session.items {
            let after = values(current)?;
            after_total += i128::from(after.amount);
            if let Some(row) = a.preview.rows.iter().find(|r| r.item_id == current.id) {
                let mut old = current.clone();
                old.quantity = row.before.quantity;
                old.quantity_decimal = row.before.quantity_decimal.clone();
                old.unit_price = row.before.unit_price;
                old.base_price = row.before.base_price;
                old.price_basis = row.before.price_basis.clone();
                ensure!(
                    values(&old)? == row.before,
                    "採用前の明細金額が計算と一致しません"
                );
                before_total += i128::from(row.before.amount);
            } else {
                before_total += i128::from(after.amount);
            }
        }
        ensure!(
            money::safe(before_total)? == a.preview.before_total
                && money::safe(after_total)? == a.preview.after_total
                && money::safe(after_total - before_total)? == a.preview.difference,
            "採用差分の合計が明細と一致しません"
        );
        let managed: HashSet<_> = a
            .draft
            .content
            .nodes
            .iter()
            .map(|n| n.item_id.as_str())
            .collect();
        let retained: Vec<_> = session
            .items
            .iter()
            .filter(|i| i.quantity_decimal.is_some() && !managed.contains(i.id.as_str()))
            .collect();
        ensure!(
            retained.len() == a.retained_exact.len(),
            "保持した正確数量の集合が一致しません"
        );
        for row in retained {
            let record = a
                .retained_exact
                .get(&row.id)
                .ok_or_else(|| anyhow::anyhow!("非連動行の正確数量に採用元がありません"))?;
            ensure!(
                !record.adoption_id.is_nil() && record.values == values(row)?,
                "保持した正確数量と明細が一致しません"
            );
        }
        ensure!(
            a.result.id == a.preview.result_id && a.result.revision == a.preview.result_revision,
            "採用結果の数量参照版が違います"
        );
        let mut checked = a.preview.clone();
        checked.digest.clear();
        ensure!(
            format!("{:x}", Sha256::digest(serde_json::to_vec(&checked)?)) == a.preview.digest,
            "採用差分が保存時の内容と一致しません"
        );
    } else {
        ensure!(
            !session.items.iter().any(|i| i.quantity_decimal.is_some()),
            "未採用モデルには正確数量を反映できません"
        );
    }
    Ok(())
}

pub fn validate_read(value: &Value) -> Result<()> {
    for (id, raw) in sessions(value)? {
        if has_costing(raw) || has_exact(raw) {
            ensure!(
                value
                    .get("version")
                    .and_then(Value::as_u64)
                    .is_some_and(|v| v >= 12),
                "金額モデル・正確数量にはschema12以降が必要です"
            );
            let s: EstimateSession = serde_json::from_value(raw.clone())?;
            ensure!(id == &s.id, "案IDが一致しません");
            validate_saved(&s)?;
        }
    }
    Ok(())
}

/// 金額更新権限の証跡。通常更新は [`Self::Ordinary`] とし、専用操作経路のみが対象案を指定する。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CostingTarget<'a> {
    Ordinary,
    Dedicated(&'a str),
}

impl<'a> CostingTarget<'a> {
    fn session_id(self) -> Option<&'a str> {
        match self {
            Self::Ordinary => None,
            Self::Dedicated(id) => Some(id),
        }
    }
}

pub fn transition(
    before: crate::update::LockedBefore<'_>,
    after: &Value,
    target: CostingTarget<'_>,
) -> Result<()> {
    let before = before.value();
    let costing_target = target.session_id();
    validate_read(after)?;
    let empty = Map::new();
    let old = before.map(sessions).transpose()?.unwrap_or(&empty);
    let new = sessions(after)?;
    let ids: HashSet<_> = old.keys().chain(new.keys()).collect();
    for id in ids {
        let prior = old.get(id);
        let candidate = new.get(id);
        if prior.is_some_and(has_costing)
            && let Some(history) = before
                .and_then(|v| v.get("history"))
                .and_then(|v| v.get(id))
        {
            let next_history = after.get("history").and_then(|v| v.get(id));
            ensure!(
                next_history.is_some_and(|v| v.is_object() && v["deleted"] == false),
                "金額モデルの履歴ポインタは除去できません"
            );
            if prior == candidate {
                ensure!(
                    next_history == Some(history),
                    "同じ保存内容の履歴ポインタは差し替えできません"
                );
            }
        }
        if costing_target == Some(id.as_str()) {
            ensure!(
                prior.is_some() && candidate.is_some(),
                "金額更新で案の作成・削除はできません"
            );
            continue;
        }
        if costing_target.is_some() {
            ensure!(prior == candidate, "金額更新は別案を変更できません");
        }
        let managed = prior.is_some_and(has_costing) || candidate.is_some_and(has_costing);
        if managed {
            let (Some(prior), Some(candidate)) = (prior, candidate) else {
                bail!("金額モデル導入済み案の旧作成・削除・復元は未対応です")
            };
            ensure!(
                prior.get("costing") == candidate.get("costing"),
                "金額モデルの導入・訂正・除去は専用操作で行ってください"
            );
            ensure!(
                financial(prior)? == financial(candidate)?,
                "金額モデル保存後の旧明細編集・追加・削除はできません。採用・価格訂正を使ってください"
            );
            if prior != candidate {
                let revision = prior["revision"]
                    .as_u64()
                    .ok_or_else(|| anyhow::anyhow!("保存版が不正です"))?;
                ensure!(
                    candidate["revision"].as_u64() == revision.checked_add(1),
                    "管理案を旧snapshot・旧版へ差し替えることはできません"
                );
            }
        } else {
            ensure!(
                !candidate.is_some_and(has_exact),
                "正確数量の追加・除去には専用操作が必要です"
            );
        }
    }
    Ok(())
}
