//! GUIとMCPが共用する確認事項の更新。
use crate::{
    codec::{self, Kind},
    history::{Archive, State},
    store::CaseFile,
};
use anyhow::{Result, ensure};
use gfp_estimate_core::{
    session::{EstimateSession, confirmation},
    update::{Target, UpdateRequest, Version},
};
use serde::Serialize;
use serde_json::Value;
use std::{fs::File, path::Path};

#[derive(Debug, Serialize)]
pub struct Receipt {
    pub target: Target,
    pub applied: Version,
    pub current: Version,
    pub already_applied: bool,
}

pub fn execute(
    root: &Path,
    path: &Path,
    request: &UpdateRequest,
    open: impl FnMut(&Value) -> Result<File>,
) -> Result<Receipt> {
    ensure!(
        matches!(
            request.intent.kind.as_str(),
            "confirmation.add" | "confirmation.answer"
        ),
        "未対応の確認事項操作です"
    );
    crate::mutation::execute(root, path, request, open, confirmation::apply)
}

pub(crate) fn selected(value: &Value, id: &str) -> Result<(Value, EstimateSession, Option<State>)> {
    let raw = codec::encode(Kind::Sessions, value)?;
    let sessions =
        gfp_estimate_core::storage::decode_sessions::<Value>(&raw).map_err(anyhow::Error::msg)?;
    let old = sessions
        .get(id)
        .ok_or_else(|| anyhow::anyhow!("積算案が見つかりません"))?
        .clone();
    let session: EstimateSession = serde_json::from_value(old.clone())?;
    ensure!(session.id == id, "積算案と保存索引のIDが一致しません");
    let history: std::collections::HashMap<String, State> = serde_json::from_value(
        value
            .get("history")
            .cloned()
            .unwrap_or_else(|| serde_json::json!({})),
    )?;
    Ok((old, session, history.get(id).cloned()))
}

#[derive(Debug, Serialize)]
pub struct ReadState {
    pub target: Target,
    pub current: Version,
    pub confirmations: Vec<confirmation::Confirmation>,
}

pub fn read(root: &Path, path: &Path, id: &str) -> Result<ReadState> {
    let value = CaseFile::new(path, Kind::Sessions)
        .scoped(root)
        .read_value()?
        .ok_or_else(|| anyhow::anyhow!("積算がありません"))?;
    context(root, path, &value, id)
}

/// 一度読んだ索引から表示値と保存の前提版を揃える。
pub fn context(root: &Path, path: &Path, value: &Value, id: &str) -> Result<ReadState> {
    read_context(root, path, value, id, true)
}

/// 閲覧専用。鎖と現在値・期待版は検証するが、PDF実体の保全や保存可能性は保証しない。
/// 実際の保存はexecuteが従来の強検証を再実行する。
pub fn context_metadata(root: &Path, path: &Path, value: &Value, id: &str) -> Result<ReadState> {
    read_context(root, path, value, id, false)
}

fn read_context(
    root: &Path,
    path: &Path,
    value: &Value,
    id: &str,
    verify_pdf: bool,
) -> Result<ReadState> {
    let (old, session, prior) = selected(value, id)?;
    let archive = Archive::new(
        root,
        path.parent()
            .ok_or_else(|| anyhow::anyhow!("保存先が不正です"))?,
    )?;
    let target = Target {
        project_id: archive.project_id()?,
        session_id: id.into(),
    };
    if let Some(prior) = &prior {
        ensure!(!prior.deleted, "削除済み案です");
        let versions = if verify_pdf {
            archive.versions(prior, &target)?
        } else {
            archive.versions_metadata(prior, &target)?
        };
        ensure!(
            versions[0].snapshot.session == old,
            "現在の積算と履歴の保存版が一致しません"
        );
    }
    Ok(ReadState {
        target,
        current: Version {
            revision: session.revision,
            head: prior.and_then(|s| s.head.map(|r| r.id)),
        },
        confirmations: session.confirmations,
    })
}
