//! 前提の保存・採用。確認事項と同じ更新契約を使う。
use crate::{
    codec::Kind,
    confirmations::{self, Receipt},
    store::CaseFile,
};
use anyhow::{Result, ensure};
use gfp_estimate_core::{
    session::premise,
    update::{Target, UpdateRequest, Version},
};
use serde::Serialize;
use serde_json::Value;
use std::{fs::File, path::Path};

pub fn execute(
    root: &Path,
    path: &Path,
    request: &UpdateRequest,
    open: impl FnMut(&Value) -> Result<File>,
) -> Result<Receipt> {
    ensure!(
        matches!(
            request.intent.kind.as_str(),
            "premise.save" | "premise.adopt"
        ),
        "未対応の前提操作です"
    );
    crate::mutation::execute(root, path, request, open, premise::apply)
}

#[derive(Debug, Serialize)]
pub struct ReadState {
    pub target: Target,
    pub current: Version,
    pub premises: Vec<premise::Premise>,
    pub premise_reviews: Vec<premise::Review>,
}

pub fn read(root: &Path, path: &Path, id: &str) -> Result<ReadState> {
    let value = CaseFile::new(path, Kind::Sessions)
        .scoped(root)
        .read_value()?
        .ok_or_else(|| anyhow::anyhow!("積算がありません"))?;
    let context = confirmations::context_metadata(root, path, &value, id)?;
    let (_, session, _) = confirmations::selected(&value, id)?;
    Ok(ReadState {
        target: context.target,
        current: context.current,
        premise_reviews: premise::inspect(&session),
        premises: session.premises,
    })
}
