//! 条件付き確認版。内容の参照解決はcase-store、同版サマリと復元範囲はcoreが所有する。
use super::{
    EstimateSession, SessionItem, confirmation::AnswerStatus, costing, premise,
    quantity_calculation, strategy,
};
use crate::money;
use anyhow::{Result, ensure};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SavedSource {
    pub revision: u64,
    pub sha256: String,
    pub size: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Issue {
    pub kind: String,
    pub id: String,
    pub item_ids: Vec<String>,
    pub message: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub item: SessionItem,
    pub amount: i64,
    pub quantity_status: String,
    pub quantity_basis: String,
    pub inclusion: String,
    pub amount_basis: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Summary {
    pub revision: u64,
    pub total: i64,
    pub rows: Vec<Row>,
    pub documents: Vec<strategy::Document>,
    pub issues: Vec<Issue>,
    pub confirmations: Vec<super::confirmation::Confirmation>,
    pub premises: Vec<premise::Premise>,
    pub strategy: Option<strategy::Strategy>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewInput {
    pub name: String,
    pub reviewer: String,
    pub scope: String,
    pub comment: String,
    pub acknowledged_unresolved: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewVersion {
    pub id: Uuid,
    pub input: ReviewInput,
    pub created_at: DateTime<Utc>,
    pub recorded_revision: u64,
    pub source: SavedSource,
    pub summary: Summary,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Restoration {
    pub id: Uuid,
    pub created_at: DateTime<Utc>,
    pub recorded_revision: u64,
    pub source: SavedSource,
    pub reason: String,
    pub preview_digest: String,
    /// 保持した照合・前提が参照していた資料版。復元後に相違がある間は要見直し。
    pub retained_documents: Vec<strategy::Document>,
}

pub fn hash(value: &impl Serialize) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(value)?)))
}
pub fn validate_input(input: &ReviewInput) -> Result<()> {
    for (text, max) in [
        (&input.name, 512),
        (&input.reviewer, 512),
        (&input.scope, 16_000),
    ] {
        ensure!(
            !text.trim().is_empty() && text.len() <= max,
            "名称・確認者・確認範囲は空にせず上限内で入力してください"
        );
    }
    ensure!(input.comment.len() <= 32_000, "コメントが長すぎます");
    ensure!(
        input.acknowledged_unresolved,
        "未解決事項を含む条件付き確認であることを承知してください"
    );
    Ok(())
}
pub fn documents(s: &EstimateSession) -> Vec<strategy::Document> {
    s.documents
        .iter()
        .map(|d| strategy::Document {
            id: d.id.clone(),
            filename: d.filename.clone(),
            source_path: d.source_path.clone(),
            sha256: d.sha256.clone(),
            size: d.size,
        })
        .collect()
}
fn issue(
    out: &mut Vec<Issue>,
    kind: &str,
    id: &str,
    item_ids: Vec<String>,
    message: impl Into<String>,
) {
    out.push(Issue {
        kind: kind.into(),
        id: id.into(),
        item_ids,
        message: message.into(),
    });
}
fn changed(d: &strategy::Difference) -> bool {
    d.documents_changed
        || d.premises_changed
        || d.confirmations_changed
        || d.items_changed
        || !d.unknown_document_ids.is_empty()
}
pub fn summarize(s: &EstimateSession) -> Result<Summary> {
    costing::guard::validate_saved(s)?;
    ensure!(
        s.revision > 0 && s.revision <= money::MAX_SAFE as u64,
        "保存版が不正です"
    );
    let mut ids = HashSet::new();
    ensure!(
        s.items
            .iter()
            .all(|i| ids.insert(&i.id) && !i.id.is_empty()),
        "明細IDが重複または空です"
    );
    let mut total = 0i128;
    let mut issues = vec![];
    let mut rows = vec![];
    for item in &s.items {
        let amount = money::safe(i128::from(item.try_amount()?))?;
        total += i128::from(amount);
        let calc = s
            .quantity_calculations
            .iter()
            .find(|c| c.item_id == item.id);
        let adopted = s.costing.as_ref().and_then(|c| c.adopted.as_ref());
        let node =
            adopted.and_then(|a| a.draft.content.nodes.iter().find(|n| n.item_id == item.id));
        let retained = adopted.and_then(|a| a.retained_exact.get(&item.id));
        let unrelated = adopted.and_then(|a| {
            a.draft
                .content
                .unrelated
                .iter()
                .find(|u| u.item_id == item.id)
        });
        let amount_basis = if let (
            Some(a),
            Some(costing::Node {
                method:
                    costing::Method::Rate {
                        target_ids,
                        basis_points,
                        ..
                    },
                ..
            }),
        ) = (adopted, node)
        {
            let terms = target_ids
                .iter()
                .map(|id| {
                    let value = a
                        .preview
                        .rows
                        .iter()
                        .find(|r| &r.item_id == id)
                        .map(|r| r.after.amount)
                        .unwrap_or(0);
                    format!("{id}: {value}円")
                })
                .collect::<Vec<_>>()
                .join(" + ");
            format!(
                "({terms}) × {}/10000、円未満四捨五入 = {amount}円",
                basis_points.unwrap_or(0)
            )
        } else {
            format!(
                "{} × {}円 + 基本料{}円 = {amount}円",
                item.quantity_decimal
                    .clone()
                    .unwrap_or_else(|| item.quantity.to_string()),
                item.unit_price,
                item.base_price.unwrap_or(0)
            )
        };
        let (status, basis, inclusion) = if let (Some(a), Some(node)) = (adopted, node) {
            (
                "adopted".into(),
                format!(
                    "採用 {} / 数量結果 {} 第{}版 / 入力保存版 {} / {} = {} m³",
                    a.id,
                    a.result.id,
                    a.result.revision,
                    a.result.draft.saved_revision,
                    a.result.output.formula,
                    a.result.output.candidate_m3
                ),
                node.scope.clone(),
            )
        } else if let Some(r) = retained {
            (
                "retained_adoption".into(),
                format!("過去の採用 {} の正確数量を保持", r.adoption_id),
                format!(
                    "今回の変更と非連動: {}",
                    unrelated
                        .map(|u| u.reason.as_str())
                        .unwrap_or("非連動理由未記録")
                ),
            )
        } else if let Some(c) = calc {
            match &c.draft.input {
                quantity_calculation::Input::Excluded { reason } => (
                    "excluded".into(),
                    reason.clone(),
                    "数量計算の対象外（既存金額は保持）".into(),
                ),
                _ => {
                    if let Some(r) = &c.result {
                        (
                            "candidate".into(),
                            format!(
                                "未採用候補 {} m³ / 数量結果 {} 第{}版",
                                r.output.candidate_m3, r.id, r.revision
                            ),
                            "包含範囲は採用前".into(),
                        )
                    } else {
                        (
                            "uncalculated".into(),
                            "数量入力あり・結果未算定".into(),
                            "包含範囲は採用前".into(),
                        )
                    }
                }
            }
        } else {
            (
                "unrecorded".into(),
                "数量計算・採用の記録なし（保存数量から推測しない）".into(),
                unrelated
                    .map(|u| format!("今回の変更と非連動: {}", u.reason))
                    .unwrap_or_else(|| "包含範囲未記録".into()),
            )
        };
        if status != "adopted" && status != "retained_adoption" {
            issue(
                &mut issues,
                &format!("quantity_{status}"),
                &item.id,
                vec![item.id.clone()],
                format!("{}: {basis}", item.name),
            );
        }
        if item.quantity_confidence().needs_confirmation() {
            issue(
                &mut issues,
                "quantity_confidence",
                &item.id,
                vec![item.id.clone()],
                format!(
                    "{}: 数量確度は{}",
                    item.name,
                    item.quantity_confidence().label()
                ),
            );
        }
        match &item.price_basis {
            None => issue(
                &mut issues,
                "price_unrecorded",
                &item.id,
                vec![item.id.clone()],
                format!("{}: 採用単価の根拠未記録", item.name),
            ),
            Some(b) if b.confidence.needs_confirmation() => issue(
                &mut issues,
                "price_confidence",
                &item.id,
                vec![item.id.clone()],
                format!(
                    "{}: 単価根拠は{} / {} {} / {}",
                    item.name,
                    b.confidence.label(),
                    b.source,
                    b.version,
                    b.scope
                ),
            ),
            _ => (),
        }
        rows.push(Row {
            item: item.clone(),
            amount,
            quantity_status: status,
            quantity_basis: if node.is_some_and(|n| {
                matches!(
                    n.method,
                    costing::Method::Fixed | costing::Method::Rate { .. }
                )
            }) {
                "固定費・率経費の採用値（式）".into()
            } else {
                basis
            },
            inclusion,
            amount_basis,
        });
    }
    for c in &s.confirmations {
        match &c.answer {
            None => issue(
                &mut issues,
                "unanswered",
                &c.id,
                c.item_ids.clone(),
                format!("未回答: {} / {}", c.question, c.evidence),
            ),
            Some(a) if !matches!(a.status, AnswerStatus::Recorded) => issue(
                &mut issues,
                "answer_pending",
                &c.id,
                c.item_ids.clone(),
                format!("仮回答・設計待ち: {} / {}", c.question, a.text),
            ),
            _ => (),
        }
        let missing: Vec<_> = c
            .item_ids
            .iter()
            .filter(|id| !ids.contains(id))
            .cloned()
            .collect();
        if !missing.is_empty() {
            issue(
                &mut issues,
                "missing_reference",
                &c.id,
                missing,
                "確認事項の関連明細が見つかりません",
            );
        }
    }
    for p in &s.premises {
        if p.adopted.is_none() || !matches!(p.draft.status, premise::Status::Condition) {
            issue(
                &mut issues,
                "premise_pending",
                &p.id,
                p.review_item_ids.clone(),
                format!(
                    "仮条件・保留・未採用: {} / {} / {}",
                    p.draft.title, p.draft.statement, p.draft.evidence
                ),
            );
        }
    }
    for p in premise::inspect(s) {
        if p.draft_changed
            || p.scope_unknown
            || !p.missing_item_ids.is_empty()
            || !p.changed_confirmation_ids.is_empty()
            || !p.changed_document_ids.is_empty()
        {
            issue(
                &mut issues,
                "premise_review",
                &p.premise_id,
                p.review_item_ids,
                format!(
                    "前提を要見直し: 明細欠落 {:?} / 回答変更 {:?} / 資料変更 {:?}",
                    p.missing_item_ids, p.changed_confirmation_ids, p.changed_document_ids
                ),
            );
        }
    }
    match strategy::inspect(s) {
        None => issue(
            &mut issues,
            "strategy_unrecorded",
            "strategy",
            vec![],
            "積算方針は未記録",
        ),
        Some(r) if r.confirmed.is_none() => issue(
            &mut issues,
            "strategy_unconfirmed",
            "strategy",
            vec![],
            "積算方針は未確定",
        ),
        Some(r) if r.draft_changed || r.confirmed.as_ref().is_some_and(changed) => issue(
            &mut issues,
            "strategy_review",
            "strategy",
            vec![],
            "積算方針の根拠・現在の記録に相違があります。要見直し",
        ),
        _ => (),
    }
    for r in quantity_calculation::inspect(s) {
        if r.draft_changed
            || r.strategy_changed
            || r.upstream_changed
            || r.target_changed
            || !r.missing_item_ids.is_empty()
            || r.invalid_sources
            || r.basis_unconfirmed
        {
            issue(
                &mut issues,
                "calculation_review",
                &r.id.to_string(),
                vec![],
                "数量計算の入力・方針・資料・対象を要見直し",
            );
        }
    }
    if let Some(r) = costing::inspect(s)
        && (r.needs_review || !r.adopted)
    {
        issue(
            &mut issues,
            "costing_review",
            "costing",
            vec![],
            format!("数量・金額の採用状態を要見直し: {}", r.problems.join(" / ")),
        );
    }
    if s.reconciliation.is_empty() {
        issue(
            &mut issues,
            "reading_unrecorded",
            "reading",
            vec![],
            "図面の読取履歴未記録",
        );
    }
    for f in &s.flags {
        issue(&mut issues, "finding", &f.check, vec![], f.message.clone());
    }
    if let Some(restoration) = s.restorations.last() {
        for before in &restoration.retained_documents {
            if !s
                .documents
                .iter()
                .any(|d| d.id == before.id && d.sha256 == before.sha256 && d.size == before.size)
            {
                issue(
                    &mut issues,
                    "restored_document_review",
                    &before.id,
                    vec![],
                    format!(
                        "復元で資料版が変わりました。現在から保持した前提・照合記録を要見直し: {} / 元hash {}",
                        before.filename,
                        before.sha256.as_deref().unwrap_or("未記録")
                    ),
                );
            }
        }
    }
    Ok(Summary {
        revision: s.revision,
        total: money::safe(total)?,
        rows,
        documents: documents(s),
        issues,
        confirmations: s.confirmations.clone(),
        premises: s.premises.clone(),
        strategy: s.strategy.clone(),
    })
}

/// 全sessionの巻き戻しではない。保持対象はcurrentから、復元する業務fieldだけsourceから取る。
pub fn restore_candidate(
    current: &EstimateSession,
    source: &EstimateSession,
) -> Result<EstimateSession> {
    ensure!(current.id == source.id, "別案からの復元はできません");
    let mut next = current.clone();
    next.documents = source.documents.clone();
    next.items = source.items.clone();
    next.strategy = source.strategy.clone();
    next.quantity_calculations = source.quantity_calculations.clone();
    next.costing = source.costing.clone();
    next.snapshot_id = source.snapshot_id.clone();
    next.use_type = source.use_type;
    next.structure = source.structure;
    // 後発記録を消す代わりに、参照切れは復元前に拒否する。
    let has_item = |id: &String| next.items.iter().any(|i| &i.id == id);
    for c in &next.confirmations {
        ensure!(
            c.item_ids.iter().all(has_item),
            "保持する確認事項 {} の明細が復元先にありません",
            c.id
        );
    }
    for p in &next.premises {
        ensure!(
            p.review_item_ids.iter().all(has_item),
            "保持する前提 {} の明細が復元先にありません",
            p.id
        );
        for content in std::iter::once(&p.draft).chain(p.adopted.iter().map(|a| &a.content)) {
            if let premise::Scope::Items { ids } = &content.scope {
                ensure!(
                    ids.iter().all(has_item),
                    "保持する前提の適用明細が復元先にありません"
                );
            }
            for source in &content.sources {
                source.validate(&next)?;
            }
        }
    }
    for r in &next.reconciliation {
        ensure!(
            r.links.iter().all(|l| has_item(&l.item_id)),
            "保持する照合記録 {} の明細が復元先にありません",
            r.id
        );
        for reading in r.readings() {
            reading.source.validate(&next)?;
        }
        for link in &r.links {
            for source in &link.identity.sources {
                source.validate(&next)?;
            }
        }
        if let Some(decision) = &r.decision {
            for source in &decision.sources {
                source.validate(&next)?;
            }
        }
    }
    super::recompute_derived_flags(&mut next);
    summarize(&next)?;
    Ok(next)
}

pub fn retained_documents(s: &EstimateSession) -> Vec<strategy::Document> {
    let mut ids = HashSet::new();
    for p in &s.premises {
        for content in std::iter::once(&p.draft).chain(p.adopted.iter().map(|a| &a.content)) {
            for source in &content.sources {
                ids.insert(&source.document_id);
            }
        }
    }
    for r in &s.reconciliation {
        for link in &r.links {
            for source in &link.identity.sources {
                ids.insert(&source.document_id);
            }
        }
        for reading in r.readings() {
            ids.insert(&reading.source.document_id);
        }
        if let Some(d) = &r.decision {
            for source in &d.sources {
                ids.insert(&source.document_id);
            }
        }
    }
    // 復元は保持した照合・前提の再確認ではない。直前の資料だけで基準を
    // 上書きすると、同じ旧版への再復元で未解決の資料版差分が消えてしまう。
    // 引き続き参照される資料の既知の版を持ち越す。参照自体がなくなった
    // 資料は除外するが、復元操作だけを根拠に確認済みとは扱わない。
    let mut retained: Vec<strategy::Document> = Vec::new();
    for document in s
        .restorations
        .last()
        .into_iter()
        .flat_map(|r| r.retained_documents.iter().cloned())
        .chain(documents(s))
    {
        if ids.contains(&document.id)
            && !retained.iter().any(|d| {
                d.id == document.id && d.sha256 == document.sha256 && d.size == document.size
            })
        {
            retained.push(document);
        }
    }
    retained
}

pub mod guard;

fn cell(value: &str) -> String {
    let value =
        if value.trim_start().starts_with(['=', '+', '-', '@']) && value.parse::<f64>().is_err() {
            format!("'{value}")
        } else {
            value.to_owned()
        };
    format!("\"{}\"", value.replace('"', "\"\""))
}
fn line(out: &mut String, values: &[String]) {
    out.push_str(&values.iter().map(|v| cell(v)).collect::<Vec<_>>().join(","));
    out.push('\n');
}
pub fn to_csv(target: &crate::update::Target, r: &ReviewVersion) -> String {
    let mut out = String::new();
    for (label, value) in [
        ("形式", "GFP 条件付き確認版 CSV v1".into()),
        ("案件ID", target.project_id.clone()),
        ("案ID", target.session_id.clone()),
        ("確認版ID", r.id.to_string()),
        ("名称", r.input.name.clone()),
        ("元保存版", r.source.revision.to_string()),
        ("snapshot SHA256", r.source.sha256.clone()),
        ("snapshot bytes", r.source.size.to_string()),
        ("記録保存版", r.recorded_revision.to_string()),
        ("記録日時", r.created_at.to_rfc3339()),
        ("確認者の入力記録", r.input.reviewer.clone()),
        ("確認範囲", r.input.scope.clone()),
        ("コメント", r.input.comment.clone()),
        (
            "条件",
            "未解決事項を含む条件付き確認。本人認証・設計保証・未回答の解消を意味しません".into(),
        ),
        ("合計円", r.summary.total.to_string()),
    ] {
        line(&mut out, &[label.into(), value]);
    }
    out.push('\n');
    line(
        &mut out,
        &[
            "明細ID",
            "工種",
            "名称",
            "仕様",
            "数量",
            "単位",
            "数量確度",
            "数量の記録",
            "数量根拠",
            "包含範囲",
            "金額の算定根拠",
            "単価円",
            "基本料円",
            "金額円",
            "単価確度",
            "単価出典",
            "単価版",
            "単価範囲",
            "根拠メモ",
        ]
        .map(String::from),
    );
    for row in &r.summary.rows {
        let i = &row.item;
        let b = i.price_basis.as_ref();
        line(
            &mut out,
            &[
                i.id.clone(),
                i.category.clone(),
                i.name.clone(),
                i.spec.clone(),
                i.quantity_decimal
                    .clone()
                    .unwrap_or_else(|| i.quantity.to_string()),
                i.unit.clone(),
                i.quantity_confidence().label().into(),
                row.quantity_status.clone(),
                row.quantity_basis.clone(),
                row.inclusion.clone(),
                row.amount_basis.clone(),
                i.unit_price.to_string(),
                i.base_price.unwrap_or(0).to_string(),
                row.amount.to_string(),
                i.price_confidence().label().into(),
                b.map(|b| b.source.clone()).unwrap_or_default(),
                b.map(|b| b.version.clone()).unwrap_or_default(),
                b.map(|b| b.scope.clone()).unwrap_or_default(),
                i.note.clone(),
            ],
        );
    }
    out.push('\n');
    line(
        &mut out,
        &["確認事項ID", "質問", "根拠", "回答状態", "回答", "関連明細"].map(String::from),
    );
    for c in &r.summary.confirmations {
        line(
            &mut out,
            &[
                c.id.clone(),
                c.question.clone(),
                c.evidence.clone(),
                c.answer
                    .as_ref()
                    .map(|a| {
                        match a.status {
                            super::confirmation::AnswerStatus::Recorded => "回答記録",
                            super::confirmation::AnswerStatus::Provisional => "仮回答",
                            super::confirmation::AnswerStatus::AwaitingDesign => "設計待ち",
                        }
                        .into()
                    })
                    .unwrap_or_else(|| "未回答".into()),
                c.answer
                    .as_ref()
                    .map(|a| a.text.clone())
                    .unwrap_or_default(),
                c.item_ids.join(" / "),
            ],
        );
    }
    out.push('\n');
    line(
        &mut out,
        &[
            "前提ID",
            "記録",
            "名称",
            "条件",
            "適用方法",
            "範囲",
            "状態",
            "根拠",
            "関連確認事項",
        ]
        .map(String::from),
    );
    for p in &r.summary.premises {
        for (label, c) in std::iter::once(("現在の下書き", &p.draft))
            .chain(p.adopted.iter().map(|a| ("採用時", &a.content)))
        {
            let scope = match &c.scope {
                premise::Scope::Session => "案全体".into(),
                premise::Scope::Unspecified => "範囲未特定".into(),
                premise::Scope::Items { ids } => ids.join(" / "),
            };
            let status = match c.status {
                premise::Status::Condition => "通常条件",
                premise::Status::Provisional => "仮条件",
                premise::Status::OnHold => "保留",
            };
            line(
                &mut out,
                &[
                    p.id.clone(),
                    label.into(),
                    c.title.clone(),
                    c.statement.clone(),
                    c.application.clone(),
                    scope,
                    status.into(),
                    c.evidence.clone(),
                    c.confirmation_ids.join(" / "),
                ],
            );
        }
    }
    if let Some(s) = &r.summary.strategy {
        out.push('\n');
        line(
            &mut out,
            &["積算方針", "作業順", "保留の扱い", "根拠保存版"].map(String::from),
        );
        for (label, d) in std::iter::once(("下書き", &s.draft))
            .chain(s.confirmed.iter().map(|c| ("確定時", &c.draft)))
        {
            line(
                &mut out,
                &[
                    format!("{}: {}", label, d.content.summary),
                    d.content.work_order.join(" / "),
                    d.content.hold_policy.clone(),
                    d.saved_revision.to_string(),
                ],
            );
        }
    }
    out.push('\n');
    line(
        &mut out,
        &[
            "未解決事項".into(),
            "記録ID".into(),
            "対象明細".into(),
            "内容".into(),
        ],
    );
    for i in &r.summary.issues {
        line(
            &mut out,
            &[
                i.kind.clone(),
                i.id.clone(),
                i.item_ids.join(" / "),
                i.message.clone(),
            ],
        );
    }
    out.push('\n');
    line(
        &mut out,
        &[
            "資料ID".into(),
            "資料名".into(),
            "SHA256".into(),
            "bytes".into(),
        ],
    );
    for d in &r.summary.documents {
        line(
            &mut out,
            &[
                d.id.clone(),
                d.filename.clone(),
                d.sha256.clone().unwrap_or_default(),
                d.size.map(|n| n.to_string()).unwrap_or_default(),
            ],
        );
    }
    out
}
