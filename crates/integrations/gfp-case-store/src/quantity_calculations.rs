//! 土間試算の入力・計算結果保存。案件の更新と履歴は共通mutationを通す。
use crate::{
    codec::Kind,
    confirmations::{self, Receipt},
    store::CaseFile,
};
use gfp_estimate_core::{
    session::quantity_calculation,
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
            "quantity_calculation.save" | "quantity_calculation.calculate"
        ),
        "未対応の数量計算操作です。採用は提供していません"
    );
    crate::mutation::execute(root, path, request, open, quantity_calculation::apply)
}

#[derive(Debug, Serialize)]
pub struct ReadState {
    pub target: Target,
    pub current: Version,
    pub calculations: Vec<quantity_calculation::Calculation>,
    pub reviews: Vec<quantity_calculation::Review>,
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
        reviews: quantity_calculation::inspect(&session),
        calculations: session.quantity_calculations,
    })
}
