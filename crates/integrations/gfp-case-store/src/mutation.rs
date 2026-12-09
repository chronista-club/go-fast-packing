//! 案件更新の排他・版照合・履歴公開。業務操作だけ呼出元が指定する。
use crate::confirmations::{Receipt, selected};
use crate::{
    codec::{self, Kind},
    history::{Archive, PrepareInput, State},
    store::CaseFile,
};
use anyhow::{Result, ensure};
use gfp_estimate_core::{
    session::{
        EstimateSession, costing::guard::CostingTarget, review_version::guard::ReviewTarget,
    },
    update::{Decision, LockedBefore, UpdateRequest, Version},
};
use serde_json::Value;

/// 権限はcrate内の操作経路が所有する。公開APIのフラグでは解除できない。
#[derive(Clone, Copy)]
pub(crate) enum Mode<'a> {
    Ordinary,
    Costing(&'a str),
    Review(&'a str),
    Restore(&'a str),
}
impl<'a> Mode<'a> {
    pub(crate) fn costing_target(self) -> CostingTarget<'a> {
        match self {
            Self::Costing(id) | Self::Restore(id) => CostingTarget::Dedicated(id),
            Self::Ordinary | Self::Review(_) => CostingTarget::Ordinary,
        }
    }
    pub(crate) fn review_target(self) -> ReviewTarget<'a> {
        match self {
            Self::Ordinary | Self::Costing(_) => ReviewTarget::Ordinary,
            Self::Review(id) => ReviewTarget::AppendReview(id),
            Self::Restore(id) => ReviewTarget::AppendRestore(id),
        }
    }
}

use std::{fs::File, path::Path};

pub(crate) fn execute(
    root: &Path,
    path: &Path,
    request: &UpdateRequest,
    open: impl FnMut(&Value) -> Result<File>,
    apply: impl FnOnce(&mut EstimateSession, &str, &Value) -> Result<()>,
) -> Result<Receipt> {
    execute_inner(
        root,
        path,
        request,
        open,
        |_, _, _, s, r| apply(s, &r.intent.kind, &r.intent.data),
        Mode::Ordinary,
    )
}

pub(crate) fn execute_costing(
    root: &Path,
    path: &Path,
    request: &UpdateRequest,
    open: impl FnMut(&Value) -> Result<File>,
) -> Result<Receipt> {
    execute_inner(
        root,
        path,
        request,
        open,
        |_, _, _, s, r| {
            gfp_estimate_core::session::costing::apply(s, &r.intent.kind, &r.intent.data)
        },
        Mode::Costing(&request.target.session_id),
    )
}

pub(crate) fn execute_review(
    root: &Path,
    path: &Path,
    request: &UpdateRequest,
    open: impl FnMut(&Value) -> Result<File>,
) -> Result<Receipt> {
    let mode = if request.intent.kind == "review.restore" {
        Mode::Restore(&request.target.session_id)
    } else {
        Mode::Review(&request.target.session_id)
    };
    execute_inner(
        root,
        path,
        request,
        open,
        crate::review_versions::apply,
        mode,
    )
}

fn execute_inner(
    root: &Path,
    path: &Path,
    request: &UpdateRequest,
    open: impl FnMut(&Value) -> Result<File>,
    apply: impl FnOnce(
        &Archive,
        &Value,
        Option<&State>,
        &mut EstimateSession,
        &UpdateRequest,
    ) -> Result<()>,
    mode: Mode<'_>,
) -> Result<Receipt> {
    let archive = Archive::new(
        root,
        path.parent()
            .ok_or_else(|| anyhow::anyhow!("保存先が不正です"))?,
    )?;
    CaseFile::new(path, Kind::Sessions)
        .scoped(root)
        .transaction_mode(mode, |locked| {
            let mut value = locked
                .cloned_current()
                .ok_or_else(|| anyhow::anyhow!("積算がありません"))?;
            // 旧裸mapの全案を索引に包む。選択案だけをsessionsへ追加すると他案が不可視になる。
            if value.get("version").is_none() {
                value = serde_json::json!({"version":codec::SESSIONS_VERSION,"sessions":value});
            }
            ensure!(
                archive.project_id()? == request.target.project_id,
                "更新対象の案件が一致しません"
            );
            let (old, mut session, prior) = selected(&value, &request.target.session_id)?;
            let decision = archive.decide(locked.witness(), &old, prior.as_ref(), request)?;
            if let Decision::AlreadyApplied { applied, current } = decision {
                return Ok((
                    None,
                    Receipt {
                        target: request.target.clone(),
                        applied,
                        current,
                        already_applied: true,
                    },
                ));
            }
            apply(&archive, &old, prior.as_ref(), &mut session, request)?;
            session.revision = session
                .revision
                .checked_add(1)
                .ok_or_else(|| anyhow::anyhow!("版番号の上限です"))?;
            session.updated_at = chrono::Utc::now();
            let new = serde_json::to_value(&session)?;
            // 拒否を履歴/PDF/parts公開より先に行う。CaseFileの最終検査も同じbeforeを使う。
            let mut proposed = value.clone();
            proposed["sessions"][&request.target.session_id] = new.clone();
            proposed["version"] = serde_json::json!(codec::SESSIONS_VERSION);
            let preflight_before = LockedBefore::new(locked.witness(), Some(&value));
            gfp_estimate_core::session::costing::guard::transition(
                preflight_before,
                &proposed,
                mode.costing_target(),
            )?;
            gfp_estimate_core::session::review_version::guard::transition(
                preflight_before,
                &proposed,
                mode.review_target(),
            )?;
            if matches!(mode, Mode::Costing(_)) {
                let mut before =
                    serde_json::to_value(serde_json::from_value::<EstimateSession>(old.clone())?)?;
                let mut after = new.clone();
                for key in ["costing", "items", "flags", "revision", "updated_at"] {
                    before.as_object_mut().unwrap().remove(key);
                    after.as_object_mut().unwrap().remove(key);
                }
                ensure!(
                    before == after,
                    "金額更新が許可されていないデータを変更しました"
                );
                if request.intent.kind == "costing.save" {
                    let prior: EstimateSession = serde_json::from_value(old.clone())?;
                    ensure!(
                        serde_json::to_value(&prior.items)? == new["items"],
                        "依存モデルの下書き保存で明細を変更できません"
                    );
                }
            }
            let state = archive.prepare_with_request(
                locked.witness(),
                &request.target,
                PrepareInput {
                    old: Some(&old),
                    new: Some(&new),
                    prior: prior.as_ref(),
                    request: Some(request),
                },
                open,
            )?;
            let current = Version {
                revision: new["revision"].as_u64().unwrap(),
                head: state.head.as_ref().map(|r| r.id),
            };
            value["sessions"][&request.target.session_id] = new;
            if value.get("history").is_none() {
                value["history"] = serde_json::json!({});
            }
            value["history"][&request.target.session_id] = serde_json::to_value(state)?;
            value["version"] = serde_json::json!(codec::SESSIONS_VERSION);
            Ok((
                Some(value),
                Receipt {
                    target: request.target.clone(),
                    applied: current.clone(),
                    current,
                    already_applied: false,
                },
            ))
        })
}
