//! 方針の保存・確定。案件の更新と履歴は共通mutationを通す。
use crate::{
    codec::Kind,
    confirmations::{self, Receipt},
    store::CaseFile,
};
use gfp_estimate_core::{
    session::strategy,
    update::{Target, UpdateRequest, Version},
};
use serde::Serialize;
use serde_json::Value;
use std::{fs::File, path::Path};

pub fn execute(
    root: &Path,
    path: &Path,
    request: &UpdateRequest,
    open: impl FnMut(&Value) -> anyhow::Result<File>,
) -> anyhow::Result<Receipt> {
    anyhow::ensure!(
        matches!(
            request.intent.kind.as_str(),
            "strategy.save" | "strategy.confirm"
        ),
        "未対応の方針操作です"
    );
    crate::mutation::execute(root, path, request, open, strategy::apply)
}

#[derive(Debug, Serialize)]
pub struct ReadState {
    pub target: Target,
    pub current: Version,
    pub strategy: Option<strategy::Strategy>,
    pub strategy_review: Option<strategy::Review>,
}

pub fn read(root: &Path, path: &Path, id: &str) -> anyhow::Result<ReadState> {
    let value = CaseFile::new(path, Kind::Sessions)
        .scoped(root)
        .read_value()?
        .ok_or_else(|| anyhow::anyhow!("積算がありません"))?;
    let context = confirmations::context_metadata(root, path, &value, id)?;
    let (_, session, _) = confirmations::selected(&value, id)?;
    Ok(ReadState {
        target: context.target,
        current: context.current,
        strategy_review: strategy::inspect(&session),
        strategy: session.strategy,
    })
}
