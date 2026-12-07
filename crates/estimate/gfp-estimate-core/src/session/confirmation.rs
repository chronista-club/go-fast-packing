//! 確認事項と回答。回答の記録は条件採用・数量確定を意味しない。
use super::EstimateSession;
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Confirmation {
    pub id: String,
    pub question: String,
    pub evidence: String,
    pub item_ids: Vec<String>,
    pub answer: Option<Answer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    pub text: String,
    pub status: AnswerStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerStatus {
    Recorded,
    Provisional,
    AwaitingDesign,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Add {
    id: String,
    question: String,
    evidence: String,
    item_ids: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordAnswer {
    id: String,
    answer: Answer,
}

fn text(value: &str, name: &str) -> Result<()> {
    ensure!(
        !value.trim().is_empty() && value.len() <= 32_000,
        "{name}は空にせず32KB以内で入力してください"
    );
    Ok(())
}

/// 数量・価格・採用状態には触れず、一件の確認事項を更新する。
pub fn apply(session: &mut EstimateSession, kind: &str, data: &Value) -> Result<()> {
    match kind {
        "confirmation.add" => {
            let input: Add = serde_json::from_value(data.clone())?;
            ensure!(
                !uuid::Uuid::parse_str(&input.id)?.is_nil(),
                "確認事項IDが不正です"
            );
            text(&input.question, "確認したい内容")?;
            ensure!(
                input.evidence.len() <= 32_000,
                "根拠メモは32KB以内で入力してください"
            );
            ensure!(
                !session.confirmations.iter().any(|c| c.id == input.id),
                "確認事項IDは使用済みです"
            );
            ensure!(
                !session
                    .confirmations
                    .iter()
                    .any(|c| c.question.trim() == input.question.trim()),
                "同じ確認事項があります。既存の記録へ回答してください"
            );
            ensure!(input.item_ids.len() <= 1000, "関連明細が多すぎます");
            let mut ids = std::collections::HashSet::new();
            for id in &input.item_ids {
                ensure!(
                    ids.insert(id) && session.items.iter().any(|i| &i.id == id),
                    "関連明細が重複または存在しません: {id}"
                );
            }
            session.confirmations.push(Confirmation {
                id: input.id,
                question: input.question,
                evidence: input.evidence,
                item_ids: input.item_ids,
                answer: None,
            });
        }
        "confirmation.answer" => {
            let input: RecordAnswer = serde_json::from_value(data.clone())?;
            text(&input.answer.text, "回答")?;
            let record = session
                .confirmations
                .iter_mut()
                .find(|c| c.id == input.id)
                .ok_or_else(|| anyhow::anyhow!("確認事項が見つかりません"))?;
            record.answer = Some(input.answer);
        }
        _ => bail!("未対応の確認事項操作です: {kind}"),
    }
    Ok(())
}
