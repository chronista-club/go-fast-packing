//! 方針の保存済み下書きと確定基準。確定は未解決事項の解消ではない。
use super::{EstimateSession, confirmation::Confirmation, premise};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Strategy {
    pub draft: Draft,
    pub confirmed: Option<Confirmed>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub content: Content,
    /// 保存操作が読み取った上流の版。
    pub source_revision: u64,
    /// このsnapshotが履歴へ保存された版。PDF閲覧はこちらへ固定する。
    pub saved_revision: u64,
    pub basis: Basis,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Content {
    pub summary: String,
    pub work_order: Vec<String>,
    pub hold_policy: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Confirmed {
    pub draft: Draft,
    /// 明示確定の操作が保存された版。根拠はdraft.saved_revisionにある。
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Basis {
    pub documents: Vec<Document>,
    pub reading_status: ReadingStatus,
    pub premises: Vec<premise::Premise>,
    pub confirmations: Vec<Confirmation>,
    pub premise_reviews: Vec<premise::Review>,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadingStatus {
    Unrecorded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub id: String,
    pub filename: String,
    pub source_path: Option<String>,
    pub sha256: Option<String>,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub id: String,
    pub name: String,
}

impl Basis {
    fn capture(session: &EstimateSession) -> Self {
        let mut basis = Self {
            documents: session
                .documents
                .iter()
                .map(|d| Document {
                    id: d.id.clone(),
                    filename: d.filename.clone(),
                    source_path: d.source_path.clone(),
                    sha256: d.sha256.clone(),
                    size: d.size,
                })
                .collect(),
            reading_status: ReadingStatus::Unrecorded,
            premises: session.premises.clone(),
            confirmations: session.confirmations.clone(),
            premise_reviews: premise::inspect(session),
            items: session
                .items
                .iter()
                .map(|i| Item {
                    id: i.id.clone(),
                    name: i.name.clone(),
                })
                .collect(),
        };
        basis.documents.sort_by(|a, b| a.id.cmp(&b.id));
        basis.premises.sort_by(|a, b| a.id.cmp(&b.id));
        basis.confirmations.sort_by(|a, b| a.id.cmp(&b.id));
        basis
            .premise_reviews
            .sort_by(|a, b| a.premise_id.cmp(&b.premise_id));
        basis.items.sort_by(|a, b| a.id.cmp(&b.id));
        basis
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Difference {
    pub documents_changed: bool,
    pub premises_changed: bool,
    pub confirmations_changed: bool,
    pub items_changed: bool,
    /// metadataも未記録なら、同じNone同士でも一致とは表示しない。
    pub unknown_document_ids: Vec<String>,
}

impl Difference {
    fn between(saved: &Basis, current: &Basis) -> Self {
        let unknown_document_ids = saved
            .documents
            .iter()
            .chain(&current.documents)
            .filter(|d| {
                d.size.is_none()
                    || d.sha256
                        .as_ref()
                        .is_none_or(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
            })
            .map(|d| d.id.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        Self {
            documents_changed: saved.documents != current.documents
                || saved.reading_status != current.reading_status,
            premises_changed: saved.premises != current.premises
                || saved.premise_reviews != current.premise_reviews,
            confirmations_changed: saved.confirmations != current.confirmations,
            items_changed: saved.items != current.items,
            unknown_document_ids,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    pub draft: Difference,
    pub confirmed: Option<Difference>,
    pub draft_changed: bool,
}

pub fn inspect(session: &EstimateSession) -> Option<Review> {
    session.strategy.as_ref().map(|strategy| {
        let basis = Basis::capture(session);
        Review {
            draft: Difference::between(&strategy.draft.basis, &basis),
            confirmed: strategy
                .confirmed
                .as_ref()
                .map(|c| Difference::between(&c.draft.basis, &basis)),
            draft_changed: strategy.confirmed.as_ref().is_some_and(|c| {
                c.draft.content != strategy.draft.content || c.draft.basis != strategy.draft.basis
            }),
        }
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    content: Content,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Confirm {}

fn validate_text(text: &str) -> Result<()> {
    ensure!(
        !text.trim().is_empty() && text.len() <= 32_000,
        "方針・作業順・保留の扱いは空にせず32KB以内で入力してください"
    );
    Ok(())
}

/// 現在版から基準を生成する。clientからsnapshotを受け入れず、失敗時は何も変えない。
pub fn apply(session: &mut EstimateSession, kind: &str, data: &serde_json::Value) -> Result<()> {
    let next_revision = session
        .revision
        .checked_add(1)
        .ok_or_else(|| anyhow::anyhow!("版番号の上限です"))?;
    match kind {
        "strategy.save" => {
            let input: Save = serde_json::from_value(data.clone())?;
            validate_text(&input.content.summary)?;
            validate_text(&input.content.hold_policy)?;
            ensure!(
                !input.content.work_order.is_empty() && input.content.work_order.len() <= 100,
                "作業順は1〜100件で入力してください"
            );
            for step in &input.content.work_order {
                validate_text(step)?;
            }
            let draft = Draft {
                content: input.content,
                source_revision: session.revision,
                saved_revision: next_revision,
                basis: Basis::capture(session),
            };
            match session.strategy.as_mut() {
                Some(strategy) => strategy.draft = draft,
                None => {
                    session.strategy = Some(Strategy {
                        draft,
                        confirmed: None,
                    })
                }
            }
        }
        "strategy.confirm" => {
            let _: Confirm = serde_json::from_value(data.clone())?;
            let basis = Basis::capture(session);
            let strategy = session
                .strategy
                .as_mut()
                .ok_or_else(|| anyhow::anyhow!("方針の下書きを先に保存してください"))?;
            ensure!(
                strategy.draft.basis == basis,
                "下書き保存後に資料・前提・確認事項・対象が変わっています。内容を確認して下書きを再保存してください"
            );
            strategy.confirmed = Some(Confirmed {
                draft: strategy.draft.clone(),
                revision: next_revision,
            });
        }
        _ => bail!("未対応の方針操作です"),
    }
    Ok(())
}
