//! 数量採用の共通adapter。旧操作と同じ排他・履歴契約に専用の更新権限を束ねる。
use crate::{
    codec::Kind,
    confirmations::{self, Receipt},
    store::CaseFile,
};
use gfp_estimate_core::{
    session::costing,
    update::{Target, UpdateRequest, Version},
};
use serde::Serialize;
use serde_json::Value;
use std::{fs::File, path::Path};

#[derive(Debug, Serialize)]
pub struct ReadState {
    pub target: Target,
    pub current: Version,
    pub costing: Option<costing::Costing>,
    pub review: Option<costing::Review>,
}
#[derive(Debug, Serialize)]
pub struct PreviewState {
    pub target: Target,
    pub current: Version,
    pub preview: costing::Preview,
}
fn load(
    root: &Path,
    path: &Path,
    id: &str,
) -> anyhow::Result<(
    confirmations::ReadState,
    gfp_estimate_core::session::EstimateSession,
)> {
    let value = CaseFile::new(path, Kind::Sessions)
        .scoped(root)
        .read_value()?
        .ok_or_else(|| anyhow::anyhow!("積算がありません"))?;
    let context = confirmations::context_metadata(root, path, &value, id)?;
    let (_, session, _) = confirmations::selected(&value, id)?;
    Ok((context, session))
}
pub fn read(root: &Path, path: &Path, id: &str) -> anyhow::Result<ReadState> {
    let (context, session) = load(root, path, id)?;
    Ok(ReadState {
        target: context.target,
        current: context.current,
        review: costing::inspect(&session),
        costing: session.costing,
    })
}
pub fn preview(
    root: &Path,
    path: &Path,
    id: &str,
    correction: Option<costing::PriceCorrection>,
) -> anyhow::Result<PreviewState> {
    let (context, session) = load(root, path, id)?;
    Ok(PreviewState {
        target: context.target,
        current: context.current,
        preview: costing::preview(&session, correction)?,
    })
}
pub fn execute(
    root: &Path,
    path: &Path,
    request: &UpdateRequest,
    open: impl FnMut(&Value) -> anyhow::Result<File>,
) -> anyhow::Result<Receipt> {
    anyhow::ensure!(
        matches!(
            request.intent.kind.as_str(),
            "costing.save" | "costing.adopt" | "costing.reprice"
        ),
        "未対応の金額操作です"
    );
    crate::mutation::execute_costing(root, path, request, open)
}
