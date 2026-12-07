//! 前提の下書きと採用時点。採用は数量・金額の変更や確認済みを意味しない。
use super::{EstimateSession, SourceRef, confirmation::Answer};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Premise {
    pub id: String,
    pub draft: Content,
    pub adopted: Option<Adoption>,
    pub review_item_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub review_scope_unknown: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Content {
    pub title: String,
    pub statement: String,
    pub application: String,
    pub scope: Scope,
    pub status: Status,
    pub evidence: String,
    pub confirmation_ids: Vec<String>,
    pub sources: Vec<SourceRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Scope {
    Unspecified,
    Session,
    Items { ids: Vec<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Condition,
    Provisional,
    OnHold,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Adoption {
    pub content: Content,
    pub revision: u64,
    pub answers: Vec<AnswerSnapshot>,
    pub documents: Vec<DocumentSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnswerSnapshot {
    pub id: String,
    pub question: String,
    pub answer: Answer,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentSnapshot {
    pub source: SourceRef,
    pub filename: String,
    pub sha256: String,
    pub size: u64,
}

/// 保存状態からの導出。資料のbytesは未検証なので、差分なしを実体の一致と表示しない。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    pub premise_id: String,
    pub draft_changed: bool,
    pub review_item_ids: Vec<String>,
    pub missing_item_ids: Vec<String>,
    pub scope_unknown: bool,
    pub changed_confirmation_ids: Vec<String>,
    pub changed_document_ids: Vec<String>,
}

pub fn inspect(session: &EstimateSession) -> Vec<Review> {
    session
        .premises
        .iter()
        .map(|p| {
            let mut ids: BTreeSet<_> = p.review_item_ids.iter().cloned().collect();
            if p.adopted
                .as_ref()
                .is_some_and(|a| matches!(a.content.scope, Scope::Session))
            {
                // 案全体の適用先は採用時の一覧で閉じない。後から追加された行も確認対象。
                ids.extend(session.items.iter().map(|i| i.id.clone()));
            }
            let mut answers = BTreeSet::new();
            let mut documents = BTreeSet::new();
            if let Some(adopted) = &p.adopted {
                for saved in &adopted.answers {
                    if !session.confirmations.iter().any(|c| {
                        c.id == saved.id
                            && c.question == saved.question
                            && c.answer.as_ref() == Some(&saved.answer)
                    }) {
                        answers.insert(saved.id.clone());
                    }
                }
                for saved in &adopted.documents {
                    if !session.documents.iter().any(|d| {
                        d.id == saved.source.document_id
                            && d.sha256.as_ref() == Some(&saved.sha256)
                            && d.size == Some(saved.size)
                    }) {
                        documents.insert(saved.source.document_id.clone());
                    }
                }
            }
            Review {
                premise_id: p.id.clone(),
                draft_changed: p.adopted.as_ref().is_some_and(|a| a.content != p.draft),
                missing_item_ids: ids
                    .iter()
                    .filter(|id| !session.items.iter().any(|i| &i.id == *id))
                    .cloned()
                    .collect(),
                review_item_ids: ids.into_iter().collect(),
                scope_unknown: p.review_scope_unknown
                    || p.adopted
                        .as_ref()
                        .is_some_and(|a| matches!(a.content.scope, Scope::Unspecified)),
                changed_confirmation_ids: answers.into_iter().collect(),
                changed_document_ids: documents.into_iter().collect(),
            }
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    id: String,
    draft: Content,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Adopt {
    id: String,
}

fn text(value: &str, label: &str, required: bool) -> Result<()> {
    ensure!(
        value.len() <= 32_000 && (!required || !value.trim().is_empty()),
        "{label}は{}32KB以内で入力してください",
        if required { "空にせず" } else { "" }
    );
    Ok(())
}

fn target_ids(scope: &Scope, s: &EstimateSession) -> Vec<String> {
    match scope {
        Scope::Unspecified => Vec::new(),
        Scope::Session => s.items.iter().map(|i| i.id.clone()).collect(),
        Scope::Items { ids } => ids.clone(),
    }
}

fn validate(content: &Content, s: &EstimateSession) -> Result<()> {
    text(&content.title, "見出し", true)?;
    text(&content.statement, "前提の内容", true)?;
    text(&content.application, "適用箇所", false)?;
    text(&content.evidence, "根拠・判断理由", false)?;
    if let Scope::Items { ids } = &content.scope {
        ensure!(
            !ids.is_empty() && ids.len() <= 1000,
            "対象明細を1〜1000件指定してください"
        );
        let mut seen = BTreeSet::new();
        for id in ids {
            ensure!(
                seen.insert(id) && s.items.iter().any(|i| &i.id == id),
                "対象明細が重複または存在しません: {id}"
            );
        }
    }
    ensure!(
        content.confirmation_ids.len() <= 1000 && content.sources.len() <= 1000,
        "根拠の参照が多すぎます"
    );
    let mut seen = BTreeSet::new();
    for id in &content.confirmation_ids {
        ensure!(
            seen.insert(id) && s.confirmations.iter().any(|c| &c.id == id),
            "確認事項が重複または存在しません: {id}"
        );
    }
    for source in &content.sources {
        ensure!(
            s.documents.iter().any(|d| d.id == source.document_id),
            "資料がこの案にありません: {}",
            source.document_id
        );
        ensure!(
            source.page > 0 && source.region.is_none_or(|r| r.is_valid()),
            "出典のページ・領域が不正です"
        );
        if let Some(note) = &source.note {
            text(note, "出典メモ", false)?;
        }
        if let Some(no) = &source.drawing_no {
            text(no, "図番", false)?;
        }
    }
    Ok(())
}

/// エラー時はsessionを変えない。版の増分と履歴公開は共通保存処理が所有する。
pub fn apply(session: &mut EstimateSession, kind: &str, data: &Value) -> Result<()> {
    match kind {
        "premise.save" => {
            let input: Save = serde_json::from_value(data.clone())?;
            ensure!(
                !uuid::Uuid::parse_str(&input.id)?.is_nil(),
                "前提IDが不正です"
            );
            validate(&input.draft, session)?;
            if let Some(record) = session.premises.iter_mut().find(|p| p.id == input.id) {
                record.draft = input.draft;
            } else {
                ensure!(session.premises.len() < 1000, "前提は1000件までです");
                session.premises.push(Premise {
                    id: input.id,
                    draft: input.draft,
                    adopted: None,
                    review_item_ids: Vec::new(),
                    review_scope_unknown: false,
                });
            }
        }
        "premise.adopt" => {
            let input: Adopt = serde_json::from_value(data.clone())?;
            let index = session
                .premises
                .iter()
                .position(|p| p.id == input.id)
                .ok_or_else(|| anyhow::anyhow!("保存された前提がありません"))?;
            let record = &session.premises[index];
            let draft = &record.draft;
            validate(draft, session)?;
            ensure!(
                draft.status != Status::OnHold,
                "保留中の前提は採用できません"
            );
            text(&draft.evidence, "採用の根拠・判断理由", true)?;
            let answers = draft
                .confirmation_ids
                .iter()
                .map(|id| {
                    let c = session.confirmations.iter().find(|c| &c.id == id).unwrap();
                    let answer = c.answer.clone().ok_or_else(|| {
                        anyhow::anyhow!("未回答の確認事項は採用根拠にできません: {id}")
                    })?;
                    Ok(AnswerSnapshot {
                        id: id.clone(),
                        question: c.question.clone(),
                        answer,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            let documents = draft
                .sources
                .iter()
                .map(|source| {
                    let doc = session
                        .documents
                        .iter()
                        .find(|d| d.id == source.document_id)
                        .unwrap();
                    let sha = doc
                        .sha256
                        .as_deref()
                        .ok_or_else(|| anyhow::anyhow!("資料hashがありません"))?;
                    ensure!(
                        sha.len() == 64
                            && sha
                                .bytes()
                                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
                        "資料hashが不正です"
                    );
                    let size = doc
                        .size
                        .ok_or_else(|| anyhow::anyhow!("資料sizeがありません"))?;
                    ensure!(size > 0 && size <= 256 * 1024 * 1024, "資料sizeが不正です");
                    Ok(DocumentSnapshot {
                        source: source.clone(),
                        filename: doc.filename.clone(),
                        sha256: sha.into(),
                        size,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            let adoption = Adoption {
                content: draft.clone(),
                revision: session
                    .revision
                    .checked_add(1)
                    .ok_or_else(|| anyhow::anyhow!("版番号の上限です"))?,
                answers,
                documents,
            };
            let mut targets: BTreeSet<String> = record.review_item_ids.iter().cloned().collect();
            targets.extend(target_ids(&draft.scope, session));
            if let Some(previous) = &record.adopted {
                targets.extend(target_ids(&previous.content.scope, session));
            }
            let unknown = record.review_scope_unknown
                || matches!(draft.scope, Scope::Unspecified)
                || record
                    .adopted
                    .as_ref()
                    .is_some_and(|a| matches!(a.content.scope, Scope::Unspecified));
            let record = &mut session.premises[index];
            record.adopted = Some(adoption);
            record.review_item_ids = targets.into_iter().collect();
            record.review_scope_unknown = unknown;
        }
        _ => bail!("未対応の前提操作です: {kind}"),
    }
    Ok(())
}
