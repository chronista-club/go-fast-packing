use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// 案件正本の排他ロックを保存完了まで保持し、排他取得後に読み直したスナップショットを所有するガード型だけが実装する証跡トレイト。
///
/// # Safety
/// 実装型は対象案件正本の OS 排他ロック（`flock` 等）を自身の生存期間 `'self` にわたって保持し、
/// `locked_snapshot` はその排他ロック取得後に読み直した現在正本値のみを返さなければならない。
/// 本番クレートでは `#![forbid(unsafe_code)]` / `#![deny(unsafe_code)]` により、`gfp-case-store` の
/// 非公開 `ExclusiveCaseLock` 以外での実装（`#[doc(hidden)]` や別名 import を含む）を `rustc` がコンパイル時に拒否する。
///
/// `#![forbid(unsafe_code)]` 下で偽ガードを実装しようとするとコンパイルエラーになる:
/// ```compile_fail
/// #![forbid(unsafe_code)]
/// use gfp_estimate_core::update::ExclusiveLockGuard;
/// use serde_json::Value;
/// use std::path::Path;
///
/// struct RogueGuard;
/// unsafe impl ExclusiveLockGuard for RogueGuard {
///     fn locked_case_root(&self) -> &Path { Path::new("/tmp/case") }
///     fn locked_snapshot(&self) -> Option<&Value> { None }
/// }
/// ```
#[allow(unsafe_code)]
pub unsafe trait ExclusiveLockGuard {
    /// 排他ロックが保護する案件境界ルート（正規化済みパス）。
    fn locked_case_root(&self) -> &std::path::Path;
    /// 排他ロック取得後にこのガードの下で読み直した現在正本スナップショット（未作成時は `None`）。
    fn locked_snapshot(&self) -> Option<&Value>;
}

/// 排他ロックガードの保持寿命 `'lock`・案件ルート・再読取スナップショットに束縛された証跡トークン。
///
/// ロックを早期解放した後に証跡や派生スナップショットを使おうとすると借用検査でコンパイルエラーになる:
/// ```compile_fail
/// use gfp_estimate_core::update::{
///     ExclusiveLockGuard, ExclusiveLockWitness, LockedCurrentVersion, Target,
///     UpdateRequest, Version, Intent, plan_update,
/// };
/// use serde_json::{Value, json};
/// use std::collections::HashMap;
/// use std::path::Path;
/// use uuid::Uuid;
///
/// struct DummyGuard(Value);
/// unsafe impl ExclusiveLockGuard for DummyGuard {
///     fn locked_case_root(&self) -> &Path { Path::new("/tmp/case") }
///     fn locked_snapshot(&self) -> Option<&Value> { Some(&self.0) }
/// }
///
/// let guard = DummyGuard(json!({"version": 13, "sessions": {"s": {"revision": 1}}}));
/// let witness = ExclusiveLockWitness::from_guard(&guard);
/// let target = Target { project_id: "p".into(), session_id: "s".into() };
/// let locked = LockedCurrentVersion::from_locked_snapshot(witness, target.clone()).unwrap().unwrap();
/// drop(guard); // 排他ロックを先に手放すと以降の plan_update はコンパイル不能
/// let req = UpdateRequest {
///     target,
///     expected: Version { revision: 1, head: None },
///     operation_id: Uuid::now_v7(),
///     intent: Intent { kind: "k".into(), reason: "r".into(), data: json!({}) },
/// };
/// let _ = plan_update(&locked, &HashMap::new(), &req, Uuid::now_v7());
/// ```
#[derive(Clone, Copy, Debug)]
pub struct ExclusiveLockWitness<'lock> {
    case_root: &'lock std::path::Path,
    snapshot: Option<&'lock Value>,
}

impl<'lock> ExclusiveLockWitness<'lock> {
    pub fn from_guard<G: ExclusiveLockGuard>(guard: &'lock G) -> Self {
        Self {
            case_root: guard.locked_case_root(),
            snapshot: guard.locked_snapshot(),
        }
    }

    pub fn case_root(&self) -> &'lock std::path::Path {
        self.case_root
    }

    pub fn snapshot(&self) -> Option<&'lock Value> {
        self.snapshot
    }

    pub fn locked_before(self) -> LockedBefore<'lock> {
        LockedBefore { witness: self }
    }
}

/// 排他ロック取得後に読み直したスナップショットから直接導出された現在版の証跡ラッパー。
/// 任意の [`CurrentVersion`] から構築するコンストラクタを持たないため、ロック外で読んだ古い版を包むことはできない。
///
/// 生の [`CurrentVersion`] を直接 [`plan_update`] へ渡すコードはコンパイルできない:
/// ```compile_fail
/// use gfp_estimate_core::update::{
///     CurrentVersion, Target, UpdateRequest, Version, Intent, plan_update,
/// };
/// use serde_json::json;
/// use std::collections::HashMap;
/// use uuid::Uuid;
///
/// let unlocked = CurrentVersion {
///     target: Target { project_id: "p".into(), session_id: "s".into() },
///     version: Version { revision: 1, head: None },
/// };
/// let req = UpdateRequest {
///     target: unlocked.target.clone(),
///     expected: unlocked.version.clone(),
///     operation_id: Uuid::now_v7(),
///     intent: Intent { kind: "k".into(), reason: "r".into(), data: json!({}) },
/// };
/// let _ = plan_update(&unlocked, &HashMap::new(), &req, Uuid::now_v7());
/// ```
#[derive(Clone, Debug)]
pub struct LockedCurrentVersion<'lock> {
    witness: ExclusiveLockWitness<'lock>,
    current: CurrentVersion,
}

impl<'lock> LockedCurrentVersion<'lock> {
    pub fn from_locked_snapshot(
        witness: ExclusiveLockWitness<'lock>,
        target: Target,
    ) -> Result<Option<Self>, UpdateError> {
        let Some(snapshot) = witness.snapshot() else {
            return Ok(None);
        };
        let sessions = if snapshot.get("version").is_some() {
            snapshot
                .get("sessions")
                .and_then(Value::as_object)
                .ok_or(UpdateError::InvalidCurrent("sessionsの形が不正です"))?
        } else {
            snapshot
                .as_object()
                .ok_or(UpdateError::InvalidCurrent("sessionsの形が不正です"))?
        };
        let Some(session) = sessions.get(&target.session_id) else {
            return Ok(None);
        };
        let revision = session.get("revision").and_then(Value::as_u64).unwrap_or(0);
        let head = match snapshot
            .get("history")
            .and_then(|h| h.get(&target.session_id))
        {
            None | Some(Value::Null) => None,
            Some(state) => {
                let obj = state
                    .as_object()
                    .ok_or(UpdateError::InvalidCurrent("履歴状態の形が不正です"))?;
                match obj.get("head") {
                    Some(Value::Null) => None,
                    Some(head_val) => {
                        let id_str = head_val
                            .get("id")
                            .and_then(Value::as_str)
                            .ok_or(UpdateError::InvalidCurrent("履歴先頭IDが不正です"))?;
                        let id = Uuid::parse_str(id_str)
                            .map_err(|_| UpdateError::InvalidCurrent("履歴先頭IDが不正です"))?;
                        Some(id)
                    }
                    None => {
                        return Err(UpdateError::InvalidCurrent("履歴先頭が欠落しています"));
                    }
                }
            }
        };
        Ok(Some(Self {
            witness,
            current: CurrentVersion {
                target,
                version: Version { revision, head },
            },
        }))
    }

    pub fn witness(&self) -> ExclusiveLockWitness<'lock> {
        self.witness
    }

    pub fn get(&self) -> &CurrentVersion {
        &self.current
    }
}

/// 排他ロック取得後に読み直した正本スナップショット（`before`）の証跡ラッパー。
/// 任意の `Option<&Value>` を受け取るコンストラクタを持たず、常に [`ExclusiveLockGuard::locked_snapshot`] のみを参照する。
///
/// ロック解放後に遷移ガードへ渡そうとすると借用検査でコンパイルエラーになる:
/// ```compile_fail
/// use gfp_estimate_core::update::{ExclusiveLockGuard, LockedBefore};
/// use gfp_estimate_core::session::costing::guard::{CostingTarget, transition};
/// use serde_json::{Value, json};
/// use std::path::Path;
///
/// struct DummyGuard(Value);
/// unsafe impl ExclusiveLockGuard for DummyGuard {
///     fn locked_case_root(&self) -> &Path { Path::new("/tmp/case") }
///     fn locked_snapshot(&self) -> Option<&Value> { Some(&self.0) }
/// }
///
/// let after_val = json!({"version": 13, "sessions": {}});
/// let guard = DummyGuard(json!({"version": 13, "sessions": {}}));
/// let locked_before = LockedBefore::from_guard(&guard);
/// drop(guard);
/// let _ = transition(locked_before, &after_val, CostingTarget::Ordinary);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct LockedBefore<'lock> {
    witness: ExclusiveLockWitness<'lock>,
}

impl<'lock> LockedBefore<'lock> {
    pub fn from_guard<G: ExclusiveLockGuard>(guard: &'lock G) -> Self {
        ExclusiveLockWitness::from_guard(guard).locked_before()
    }

    pub fn witness(&self) -> ExclusiveLockWitness<'lock> {
        self.witness
    }

    pub fn value(&self) -> Option<&'lock Value> {
        self.witness.snapshot()
    }
}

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
    #[serde(deserialize_with = "Option::<Uuid>::deserialize")]
    pub head: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Intent {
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
    AlreadyApplied {
        applied: Version,
        current: Version,
    },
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

fn walk_adopted_chain<'a>(
    current: &CurrentVersion,
    history: &'a HashMap<Uuid, HistoryEntry>,
    match_operation_id: Option<Uuid>,
) -> Result<Option<&'a HistoryEntry>, UpdateError> {
    if !valid_target(&current.target) || !valid_version(&current.version) {
        return Err(UpdateError::InvalidCurrent(
            "対象・版・履歴先頭を確認してください",
        ));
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
        if Some(entry.request.operation_id) == match_operation_id {
            prior_operation = Some(entry);
        }
        cursor = &entry.request.expected;
    }
    Ok(prior_operation)
}

/// 読取時の採用済み履歴鎖整合性検査（次版採番を行わないため `u64::MAX` 最終版も許容）。
pub fn verify_history_chain(
    current: &CurrentVersion,
    history: &HashMap<Uuid, HistoryEntry>,
) -> Result<(), UpdateError> {
    walk_adopted_chain(current, history, None).map(|_| ())
}

pub fn plan_update(
    current: &LockedCurrentVersion<'_>,
    history: &HashMap<Uuid, HistoryEntry>,
    request: &UpdateRequest,
    change_id: Uuid,
) -> Result<Decision, UpdateError> {
    let current = current.get();
    validate_request(request).map_err(UpdateError::InvalidRequest)?;
    if !valid_target(&current.target) || !valid_version(&current.version) {
        return Err(UpdateError::InvalidCurrent(
            "対象・版・履歴先頭を確認してください",
        ));
    }
    if current.target != request.target {
        return Err(UpdateError::WrongTarget);
    }

    let prior_operation = walk_adopted_chain(current, history, Some(request.operation_id))?;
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
    Ok(Decision::Prepare(entry))
}
