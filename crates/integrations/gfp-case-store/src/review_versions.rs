//! 確認版・版固定CSV・新しい保存版としての復元。GUI/MCP共通の入口。
use crate::{
    boundary,
    codec::Kind,
    confirmations::{self, Receipt},
    history::{Archive, ContentRef, SavedVersion, State},
    store::CaseFile,
};
use anyhow::{Result, ensure};
use gfp_estimate_core::{
    session::{
        EstimateSession,
        review_version::{
            self as core, Restoration, ReviewInput, ReviewVersion, SavedSource, Summary,
        },
    },
    update::{Target, UpdateRequest, Version},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::File,
    io::Write,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Debug, Serialize)]
pub struct HistoryChoice {
    pub source: SavedSource,
    pub total: i64,
}
#[derive(Debug, Serialize)]
pub struct ReadState {
    pub target: Target,
    pub current: Version,
    pub summary: Summary,
    pub versions: Vec<ReviewVersion>,
    pub history: Vec<HistoryChoice>,
}
#[derive(Debug, Serialize)]
pub struct ReviewPreview {
    pub target: Target,
    pub current: Version,
    pub source: SavedSource,
    pub input: ReviewInput,
    pub summary: Summary,
    pub digest: String,
}
#[derive(Debug, Serialize)]
pub struct RestorePreview {
    pub target: Target,
    pub current: Version,
    pub source: SavedSource,
    pub before: Summary,
    pub after: Summary,
    pub difference: i64,
    pub restored_fields: Vec<String>,
    pub retained_fields: Vec<String>,
    pub changed_fields: Vec<String>,
    pub digest: String,
}
#[derive(Debug, Serialize)]
pub struct VersionState {
    pub target: Target,
    pub current: Version,
    pub version: ReviewVersion,
    pub session: EstimateSession,
}
#[derive(Debug, Serialize)]
pub struct ExportReceipt {
    pub target: Target,
    pub version_id: Uuid,
    pub source: SavedSource,
    pub path: PathBuf,
}
fn reference(saved: &SavedVersion) -> Result<SavedSource> {
    Ok(SavedSource {
        revision: saved.snapshot.session["revision"]
            .as_u64()
            .ok_or_else(|| anyhow::anyhow!("保存版が不正です"))?,
        sha256: saved.content.sha256.clone(),
        size: saved.content.size,
    })
}
fn resolve<'a>(versions: &'a [SavedVersion], source: &SavedSource) -> Result<&'a SavedVersion> {
    versions
        .iter()
        .find(|v| {
            v.snapshot.session["revision"].as_u64() == Some(source.revision)
                && v.content
                    == ContentRef {
                        sha256: source.sha256.clone(),
                        size: source.size,
                    }
        })
        .ok_or_else(|| anyhow::anyhow!("選んだ保存版は同じ案の採用済み履歴にありません"))
}
fn current_versions(
    archive: &Archive,
    state: Option<&State>,
    target: &Target,
    old: &Value,
) -> Result<Vec<SavedVersion>> {
    let state = state
        .ok_or_else(|| anyhow::anyhow!("確認版を作る前に案を保存し、変更履歴を記録してください"))?;
    ensure!(!state.deleted, "削除済み案です");
    let versions = archive.versions(state, target)?;
    ensure!(
        versions[0].snapshot.session == *old,
        "現在の案と保存版が一致しません"
    );
    Ok(versions)
}
/// 現在ledgerだけでなく、記録した版と参照元snapshotの双方に照合する。
pub(crate) fn validate_registry(
    archive: &Archive,
    state: &State,
    target: &Target,
    raw: &Value,
) -> Result<()> {
    if !core::guard::protected(raw) {
        return Ok(());
    }
    let s: EstimateSession = serde_json::from_value(raw.clone())?;
    core::guard::validate_saved(&s)?;
    let versions = archive.versions(state, target)?;
    for v in &s.review_versions {
        let source = resolve(&versions, &v.source)?;
        let source_session: EstimateSession =
            serde_json::from_value(source.snapshot.session.clone())?;
        ensure!(
            serde_json::to_value(core::summarize(&source_session)?)?
                == serde_json::to_value(&v.summary)?,
            "確認版サマリと元の保存版が一致しません"
        );
        ensure!(
            v.source.revision.checked_add(1) == Some(v.recorded_revision),
            "確認版は直前の保存版を固定します"
        );
        let recorded = versions
            .iter()
            .find(|s| s.snapshot.session["revision"].as_u64() == Some(v.recorded_revision))
            .ok_or_else(|| anyhow::anyhow!("確認版を記録した履歴がありません"))?;
        let same = serde_json::to_value(v)?;
        ensure!(
            recorded.snapshot.session["review_versions"]
                .as_array()
                .is_some_and(|a| a.iter().any(|r| r == &same)),
            "確認版が記録時の内容と一致しません"
        );
    }
    for v in &s.restorations {
        resolve(&versions, &v.source)?;
        let recorded = versions
            .iter()
            .find(|s| s.snapshot.session["revision"].as_u64() == Some(v.recorded_revision))
            .ok_or_else(|| anyhow::anyhow!("復元操作の履歴がありません"))?;
        let same = serde_json::to_value(v)?;
        ensure!(
            recorded.snapshot.session["restorations"]
                .as_array()
                .is_some_and(|a| a.iter().any(|r| r == &same)),
            "復元記録が記録時の内容と一致しません"
        );
    }
    Ok(())
}
struct Loaded {
    target: Target,
    current: Version,
    session: EstimateSession,
    versions: Vec<SavedVersion>,
}
fn load(root: &Path, path: &Path, id: &str) -> Result<Loaded> {
    let value = CaseFile::new(path, Kind::Sessions)
        .scoped(root)
        .read_value()?
        .ok_or_else(|| anyhow::anyhow!("積算案がありません"))?;
    let (raw, session, state) = confirmations::selected(&value, id)?;
    let archive = Archive::new(
        root,
        path.parent()
            .ok_or_else(|| anyhow::anyhow!("保存先が不正です"))?,
    )?;
    let target = Target {
        project_id: archive.project_id()?,
        session_id: id.into(),
    };
    let versions = if let Some(state) = &state {
        let versions = current_versions(&archive, Some(state), &target, &raw)?;
        validate_registry(&archive, state, &target, &raw)?;
        versions
    } else {
        ensure!(
            !core::guard::protected(&raw),
            "確認版・復元記録の履歴がありません"
        );
        Vec::new()
    };
    let current = Version {
        revision: session.revision,
        head: state.and_then(|s| s.head.map(|r| r.id)),
    };
    Ok(Loaded {
        target,
        current,
        session,
        versions,
    })
}
pub fn read(root: &Path, path: &Path, id: &str) -> Result<ReadState> {
    let c = load(root, path, id)?;
    let history = c
        .versions
        .iter()
        .map(|v| {
            Ok(HistoryChoice {
                source: reference(v)?,
                total: core::summarize(&serde_json::from_value(v.snapshot.session.clone())?)?.total,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(ReadState {
        target: c.target,
        current: c.current,
        summary: core::summarize(&c.session)?,
        versions: c.session.review_versions,
        history,
    })
}
fn review_preview(
    target: Target,
    current: Version,
    source: SavedSource,
    session: &EstimateSession,
    input: ReviewInput,
) -> Result<ReviewPreview> {
    core::validate_input(&input)?;
    let mut p = ReviewPreview {
        target,
        current,
        source,
        input,
        summary: core::summarize(session)?,
        digest: String::new(),
    };
    p.digest = core::hash(&p)?;
    Ok(p)
}
pub fn preview(root: &Path, path: &Path, id: &str, input: ReviewInput) -> Result<ReviewPreview> {
    let c = load(root, path, id)?;
    review_preview(
        c.target,
        c.current,
        reference(
            c.versions
                .first()
                .ok_or_else(|| anyhow::anyhow!("確認版の保存前に変更履歴を記録してください"))?,
        )?,
        &c.session,
        input,
    )
}
const RESTORED: &[(&str, &str)] = &[
    ("documents", "資料と採用PDFの版"),
    ("items", "明細・数量・確度・単価・金額根拠"),
    ("strategy", "積算方針とその根拠"),
    ("quantity_calculations", "数量入力と計算結果"),
    ("costing", "金額モデルと採用結果"),
    ("snapshot_id", "受領資料の参照"),
    ("use_type", "用途"),
    ("structure", "構造"),
];
const RETAINED: &[&str] = &[
    "現在の確認事項・回答",
    "現在の前提・仮条件・保留",
    "現在の照合記録・手動指摘",
    "確認版一覧・復元記録・変更履歴",
    "案ID・名称・作成情報・他案",
];
fn restore_preview(
    target: Target,
    current: Version,
    source: SavedSource,
    session: &EstimateSession,
    old: &EstimateSession,
) -> Result<RestorePreview> {
    ensure!(
        source.revision < session.revision,
        "現在版と同じ、または未来の版には復元できません"
    );
    let mut next = core::restore_candidate(session, old)?;
    let before_raw = serde_json::to_value(session)?;
    let after_raw = serde_json::to_value(&next)?;
    let changed_fields = RESTORED
        .iter()
        .filter(|(key, _)| before_raw[*key] != after_raw[*key])
        .map(|(_, label)| (*label).into())
        .collect();
    next.revision = next
        .revision
        .checked_add(1)
        .ok_or_else(|| anyhow::anyhow!("版番号の上限です"))?;
    next.restorations.push(Restoration {
        id: Uuid::nil(),
        created_at: chrono::DateTime::UNIX_EPOCH,
        recorded_revision: next.revision,
        source: source.clone(),
        reason: "プレビュー".into(),
        preview_digest: String::new(),
        retained_documents: core::retained_documents(session),
    });
    let before = core::summarize(session)?;
    let after = core::summarize(&next)?;
    let difference =
        gfp_estimate_core::money::safe(i128::from(after.total) - i128::from(before.total))?;
    let mut p = RestorePreview {
        target,
        current,
        source,
        before,
        after,
        difference,
        restored_fields: RESTORED.iter().map(|(_, label)| (*label).into()).collect(),
        retained_fields: RETAINED.iter().map(|s| (*s).into()).collect(),
        changed_fields,
        digest: String::new(),
    };
    // summariesだけでなく、保持対象を含む全入力を固定する。
    p.digest = core::hash(&(&p, &before_raw, &after_raw))?;
    Ok(p)
}
pub fn preview_restore(
    root: &Path,
    path: &Path,
    id: &str,
    source: SavedSource,
) -> Result<RestorePreview> {
    let c = load(root, path, id)?;
    let old: EstimateSession =
        serde_json::from_value(resolve(&c.versions, &source)?.snapshot.session.clone())?;
    restore_preview(c.target, c.current, source, &c.session, &old)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    input: ReviewInput,
    preview_digest: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Restore {
    source: SavedSource,
    preview_digest: String,
}
pub(crate) fn apply(
    archive: &Archive,
    old: &Value,
    state: Option<&State>,
    session: &mut EstimateSession,
    request: &UpdateRequest,
) -> Result<()> {
    let versions = current_versions(archive, state, &request.target, old)?;
    validate_registry(archive, state.unwrap(), &request.target, old)?;
    let recorded_revision = session
        .revision
        .checked_add(1)
        .ok_or_else(|| anyhow::anyhow!("版番号の上限です"))?;
    match request.intent.kind.as_str() {
        "review.create" => {
            let input: Create = serde_json::from_value(request.intent.data.clone())?;
            let p = review_preview(
                request.target.clone(),
                request.expected.clone(),
                reference(&versions[0])?,
                session,
                input.input,
            )?;
            ensure!(
                p.digest == input.preview_digest,
                "確認プレビューが変わっています。もう一度確認してください"
            );
            session.review_versions.push(ReviewVersion {
                id: request.operation_id,
                input: p.input,
                created_at: chrono::Utc::now(),
                recorded_revision,
                source: p.source,
                summary: p.summary,
            });
        }
        "review.restore" => {
            let input: Restore = serde_json::from_value(request.intent.data.clone())?;
            let source_session: EstimateSession = serde_json::from_value(
                resolve(&versions, &input.source)?.snapshot.session.clone(),
            )?;
            let p = restore_preview(
                request.target.clone(),
                request.expected.clone(),
                input.source.clone(),
                session,
                &source_session,
            )?;
            ensure!(
                p.digest == input.preview_digest,
                "復元差分が変わっています。もう一度確認してください"
            );
            ensure!(
                request.intent.reason.len() <= 32_000,
                "復元理由が長すぎます"
            );
            let mut next = core::restore_candidate(session, &source_session)?;
            next.restorations.push(Restoration {
                id: request.operation_id,
                created_at: chrono::Utc::now(),
                recorded_revision,
                source: input.source,
                reason: request.intent.reason.clone(),
                preview_digest: p.digest,
                retained_documents: core::retained_documents(session),
            });
            *session = next;
        }
        _ => anyhow::bail!("未対応の確認版操作です"),
    }
    Ok(())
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
            "review.create" | "review.restore"
        ),
        "未対応の確認版操作です"
    );
    crate::mutation::execute_review(root, path, request, open)
}
pub fn read_version(root: &Path, path: &Path, id: &str, version: Uuid) -> Result<VersionState> {
    let c = load(root, path, id)?;
    let version = c
        .session
        .review_versions
        .iter()
        .find(|v| v.id == version)
        .ok_or_else(|| anyhow::anyhow!("確認版がこの案にありません"))?
        .clone();
    let saved = resolve(&c.versions, &version.source)?;
    let session: EstimateSession = serde_json::from_value(saved.snapshot.session.clone())?;
    // loadはsnapshot/PDF hashとregistryを厳密に検証済み。
    Ok(VersionState {
        target: c.target,
        current: c.current,
        version,
        session,
    })
}
pub fn csv(root: &Path, path: &Path, id: &str, version: Uuid) -> Result<String> {
    let v = read_version(root, path, id, version)?;
    Ok(core::to_csv(&v.target, &v.version))
}
pub fn export_csv(root: &Path, path: &Path, id: &str, version: Uuid) -> Result<ExportReceipt> {
    // IDを先に解決し、任意のパス・表示中の現在版を出力対象にしない。
    let v = read_version(root, path, id, version)?;
    let bytes = csv(root, path, id, version)?;
    let path = PathBuf::from(format!(
        "GFP/exports/review-{}-{}.csv",
        version,
        Uuid::now_v7()
    ));
    let temp = path.with_extension("tmp");
    let mut f = boundary::create_new(root, &temp)?;
    let result: Result<()> = (|| {
        f.write_all(bytes.as_bytes())?;
        f.sync_all()?;
        boundary::rename_new(root, &temp, &path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = boundary::remove_file(root, &temp);
    }
    result?;
    Ok(ExportReceipt {
        target: v.target,
        version_id: version,
        source: v.version.source,
        path,
    })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Query {
    Current,
    Preview { input: ReviewInput },
    Version { version_id: Uuid },
    RestorePreview { source: SavedSource },
}
/// 読取queryは出力・更新を含まない。
pub fn query(root: &Path, path: &Path, id: &str, query: Query) -> Result<Value> {
    match query {
        Query::Current => Ok(serde_json::to_value(read(root, path, id)?)?),
        Query::Preview { input } => Ok(serde_json::to_value(preview(root, path, id, input)?)?),
        Query::Version { version_id } => Ok(serde_json::to_value(read_version(
            root, path, id, version_id,
        )?)?),
        Query::RestorePreview { source } => Ok(serde_json::to_value(preview_restore(
            root, path, id, source,
        )?)?),
    }
}
