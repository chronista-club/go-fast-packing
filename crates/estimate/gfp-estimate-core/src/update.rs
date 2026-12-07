//! 積算v2の更新可否と再送判定。I/O、業務データの変更、保存成功の通知は行わない。
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub project_id: String,
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Version {
    pub revision: u64,
    /// 未導入の旧案はNone。現在状態のポインタであり、ディレクトリの最新ファイルではない。
    #[serde(deserialize_with = "Option::<Uuid>::deserialize")]
    pub head: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Intent {
    /// adapterの業務操作名。同じ操作IDではkind・data・reasonを全て一致させる。
    pub kind: String,
    pub reason: String,
    pub data: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateRequest {
    pub target: Target,
    pub expected: Version,
    pub operation_id: Uuid,
    pub intent: Intent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentVersion {
    pub target: Target,
    pub version: Version,
}

/// 履歴本体のうち判定に必要なメタデータ。保存用snapshotやhashはI/O側の契約で加える。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryEntry {
    pub format_version: u32,
    pub id: Uuid,
    pub request: UpdateRequest,
    pub result: Version,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// まだ保存済みではない。履歴・現在状態の公開はadapterが排他下で行う。
    Prepare(HistoryEntry),
    /// その操作が採用された版と、今の版。以前の版へ戻す指示ではない。
    AlreadyApplied { applied: Version, current: Version },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    WrongTarget,
    Conflict { expected: Version, actual: Version },
    OperationReused(Uuid),
    HistoryIdReused(Uuid),
    MissingHistory(Uuid),
    InvalidHistory(&'static str),
    InvalidRequest(&'static str),
    InvalidCurrent(&'static str),
    RevisionOverflow,
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongTarget => write!(f, "更新対象の案件・積算案が一致しません"),
            Self::Conflict { expected, actual } => write!(
                f,
                "積算案の版が変わっています: expected={expected:?}, actual={actual:?}"
            ),
            Self::OperationReused(id) => write!(f, "同じ操作IDの要求内容が変わっています: {id}"),
            Self::HistoryIdReused(id) => write!(f, "履歴IDが別の更新に使われています: {id}"),
            Self::MissingHistory(id) => write!(f, "現在版から参照する履歴がありません: {id}"),
            Self::InvalidHistory(reason) => write!(f, "履歴が不正です: {reason}"),
            Self::InvalidRequest(reason) => write!(f, "更新要求が不正です: {reason}"),
            Self::InvalidCurrent(reason) => write!(f, "現在版が不正です: {reason}"),
            Self::RevisionOverflow => write!(f, "積算案の版番号を増分できません"),
        }
    }
}
impl std::error::Error for UpdateError {}

const HISTORY_CONTRACT_VERSION: u32 = 1;

fn valid_target(target: &Target) -> bool {
    !target.project_id.trim().is_empty() && !target.session_id.trim().is_empty()
}

fn valid_version(version: &Version) -> bool {
    version.revision > 0 && version.head.is_none_or(|id| !id.is_nil())
}

fn validate_request(request: &UpdateRequest) -> Result<(), &'static str> {
    if !valid_target(&request.target) || request.operation_id.is_nil() {
        return Err("対象と操作IDが必要です");
    }
    if !valid_version(&request.expected) {
        return Err("期待する版・履歴先頭が不正です");
    }
    if request.intent.kind.trim().is_empty()
        || request.intent.reason.trim().is_empty()
        || !request.intent.data.is_object()
    {
        return Err("操作名・理由・objectの操作内容が必要です");
    }
    Ok(())
}

/// 排他取得後に読み直した現在版を渡す。戻り値は保存計画または採用済み操作の照合結果。
///
/// 履歴mapに未採用候補が混在しても、現在のheadから辿れる鎖だけを検証する。
/// `AlreadyApplied`でもapplied版へ巻き戻さず、current版を表示する。読めない履歴を
/// 空mapへ置き換えてはいけない。履歴本体のhash・snapshot・参照ファイルの検証、
/// 既存の更新入口を含む排他、業務条件の検証、実際の公開はadapterの責務。
pub fn plan_update(
    current: &CurrentVersion,
    history: &HashMap<Uuid, HistoryEntry>,
    request: &UpdateRequest,
    change_id: Uuid,
) -> Result<Decision, UpdateError> {
    validate_request(request).map_err(UpdateError::InvalidRequest)?;
    if !valid_target(&current.target) || !valid_version(&current.version) {
        return Err(UpdateError::InvalidCurrent(
            "対象・版・履歴先頭を確認してください",
        ));
    }
    if current.target != request.target {
        return Err(UpdateError::WrongTarget);
    }

    let mut cursor = &current.version;
    let mut visited = HashSet::new();
    let mut operations = HashSet::new();
    let mut prior_operation = None;
    while let Some(id) = cursor.head {
        if !visited.insert(id) {
            return Err(UpdateError::InvalidHistory("履歴が循環しています"));
        }
        let entry = history.get(&id).ok_or(UpdateError::MissingHistory(id))?;
        validate_request(&entry.request).map_err(UpdateError::InvalidHistory)?;
        if entry.format_version != HISTORY_CONTRACT_VERSION
            || entry.id != id
            || entry.request.target != current.target
            || &entry.result != cursor
            || entry.result.head != Some(id)
            || entry.request.expected.revision.checked_add(1) != Some(entry.result.revision)
        {
            return Err(UpdateError::InvalidHistory(
                "版・対象・履歴の接続が一致しません",
            ));
        }
        if !operations.insert(entry.request.operation_id) {
            return Err(UpdateError::InvalidHistory(
                "採用済みの鎖に同じ操作IDが複数あります",
            ));
        }
        if entry.request.operation_id == request.operation_id {
            prior_operation = Some(entry);
        }
        cursor = &entry.request.expected;
    }
    // 一致する操作だけ見て早期returnしない。祖先欠落・循環・二重適用を先に検出する。
    if let Some(entry) = prior_operation {
        if entry.request != *request {
            return Err(UpdateError::OperationReused(request.operation_id));
        }
        return Ok(Decision::AlreadyApplied {
            applied: entry.result.clone(),
            current: current.version.clone(),
        });
    }
    if request.expected != current.version {
        return Err(UpdateError::Conflict {
            expected: request.expected.clone(),
            actual: current.version.clone(),
        });
    }
    if change_id.is_nil() {
        return Err(UpdateError::InvalidRequest("新しい履歴IDが必要です"));
    }
    let next_revision = current
        .version
        .revision
        .checked_add(1)
        .ok_or(UpdateError::RevisionOverflow)?;
    let entry = HistoryEntry {
        format_version: HISTORY_CONTRACT_VERSION,
        id: change_id,
        request: request.clone(),
        result: Version {
            revision: next_revision,
            head: Some(change_id),
        },
    };
    if history
        .get(&change_id)
        .is_some_and(|existing| existing != &entry)
    {
        return Err(UpdateError::HistoryIdReused(change_id));
    }
    // 同一内容の未採用候補は再利用可能。ただし現在版から参照されるまで適用済みではない。
    Ok(Decision::Prepare(entry))
}
