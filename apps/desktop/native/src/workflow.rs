//! 案件の図面・積算タスク。docs/design/09-project-tools.md。
use anyhow::{Context, ensure};
use gfp_case_store::{codec::Kind, store::CaseFile};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    Cad,
    Estimate,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Todo,
    Doing,
    Done,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskSource {
    pub file: String,
    pub page: u32,
    pub snapshot_id: String,
    pub sha256: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskDraft {
    pub tool: ToolKind,
    pub title: String,
    pub instructions: String,
    pub status: TaskStatus,
    pub source: Option<TaskSource>,
    pub origin_task_id: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkTask {
    pub id: String,
    #[serde(flatten)]
    pub draft: TaskDraft,
    pub created_at: String,
    pub updated_at: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskLedger {
    pub version: u32,
    pub revision: u64,
    pub tasks: Vec<WorkTask>,
}
impl Default for TaskLedger {
    fn default() -> Self {
        Self {
            version: 1,
            revision: 0,
            tasks: vec![],
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoxSource {
    pub folder_id: String,
    pub name: String,
    pub received_at: String,
}
#[derive(Debug, Serialize)]
pub struct WorkflowData {
    pub ledger: TaskLedger,
    pub gfp_dir: String,
    pub box_source: Option<BoxSource>,
}
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum WorkflowAction {
    Load,
    Save {
        expected_revision: u64,
        id: Option<String>,
        task: TaskDraft,
    },
}

const MAX_BYTES: u64 = 4 * 1024 * 1024;
fn regular_path(path: &Path) -> anyhow::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => ensure!(
            meta.is_file(),
            "通常のファイルではありません: {}",
            path.display()
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    Ok(())
}
fn read_model<T: serde::de::DeserializeOwned>(file: &CaseFile) -> anyhow::Result<Option<T>> {
    file.read_value()?
        .map(|value| {
            ensure!(
                serde_json::to_vec(&value)?.len() as u64 <= MAX_BYTES,
                "ファイルが読込上限を超えています"
            );
            serde_json::from_value(value)
                .context("案件ファイルを読めません。元のファイルを保持しています")
        })
        .transpose()
}
fn validate(task: &TaskDraft) -> anyhow::Result<()> {
    ensure!(
        !task.title.trim().is_empty() && task.title.len() <= 600,
        "タスク名は空にせず、200文字程度までにしてください"
    );
    ensure!(task.instructions.len() <= 30_000, "作業内容が長すぎます");
    if let Some(source) = &task.source {
        ensure!(
            !source.file.is_empty()
                && source.file.len() <= 4096
                && !source.file.contains(['\\', ':'])
                && !source.file.chars().any(char::is_control)
                && source
                    .file
                    .split('/')
                    .all(|s| !s.is_empty() && s != "." && s != ".."),
            "資料は案件内の相対パスで指定してください"
        );
        ensure!(
            source.page > 0 && source.page <= 100_000,
            "ページ番号が不正です"
        );
        ensure!(
            !source.snapshot_id.is_empty() && source.snapshot_id.len() <= 128,
            "受領 ID が不正です"
        );
        ensure!(
            source.sha256.as_ref().is_none_or(|s| s.len() <= 64),
            "資料のハッシュが不正です"
        );
    }
    Ok(())
}

pub fn execute(case_dir: &Path, action: WorkflowAction) -> anyhow::Result<WorkflowData> {
    ensure!(case_dir.is_dir(), "案件フォルダが見つかりません");
    let gfp = case_dir.join("GFP");
    ensure!(
        std::fs::symlink_metadata(&gfp)?.is_dir(),
        "案件の GFP フォルダを開けません"
    );
    let file = CaseFile::new(gfp.join("tasks.kdl"), Kind::Tasks)
        .scoped(case_dir)
        .with_max_bytes(MAX_BYTES);
    let lock_path = gfp.join("tasks.lock");
    regular_path(&lock_path)?;
    // 同じ案件を別ウィンドウで開いた場合も、読み取りから置換まで一つのトランザクション。
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path)?;
    let _lock = gfp_case_store::store::FileLock::try_lock(lock)
        .context("別の処理がタスクを更新中です。再試行してください")?;
    let mut ledger: TaskLedger = read_model(&file)?.unwrap_or_default();
    ensure!(
        ledger.version == 1,
        "タスク台帳の版に対応していません。アプリを更新してください"
    );
    ensure!(
        ledger.revision < 9_007_199_254_740_991,
        "タスク台帳の更新回数が上限です"
    );
    let box_source: Option<BoxSource> = read_model(
        &CaseFile::new(gfp.join("box-source.kdl"), Kind::BoxSource)
            .scoped(case_dir)
            .with_max_bytes(MAX_BYTES),
    )?;
    if let Some(source) = &box_source {
        ensure!(
            !source.folder_id.is_empty() && source.folder_id.bytes().all(|b| b.is_ascii_digit()),
            "Box フォルダ ID が不正です"
        );
    }
    if let WorkflowAction::Save {
        expected_revision,
        id,
        mut task,
    } = action
    {
        ensure!(
            expected_revision == ledger.revision,
            "他の処理で更新されています。再読込して内容を確認してください"
        );
        validate(&task)?;
        task.title = task.title.trim().to_string();
        if let Some(origin) = &task.origin_task_id {
            ensure!(
                task.tool == ToolKind::Estimate
                    && ledger
                        .tasks
                        .iter()
                        .any(|t| &t.id == origin && t.draft.tool == ToolKind::Cad),
                "引継ぎ元の図面タスクが見つかりません"
            );
        }
        let now = chrono::Utc::now().to_rfc3339();
        if let Some(id) = id {
            let current = ledger
                .tasks
                .iter_mut()
                .find(|t| t.id == id)
                .context("更新対象のタスクが見つかりません")?;
            ensure!(
                current.draft.tool == task.tool
                    && current.draft.origin_task_id == task.origin_task_id,
                "タスクの種類と引継ぎ元は変更できません"
            );
            current.draft = task;
            current.updated_at = now;
        } else {
            ensure!(ledger.tasks.len() < 1000, "タスク数が上限です");
            ledger.tasks.push(WorkTask {
                id: uuid::Uuid::now_v7().to_string(),
                draft: task,
                created_at: now.clone(),
                updated_at: now,
            });
        }
        ledger.revision += 1;
        let bytes = serde_json::to_vec_pretty(&ledger)?;
        ensure!(
            bytes.len() as u64 <= MAX_BYTES,
            "タスク台帳の保存容量が上限です"
        );
        file.save(&serde_json::to_value(&ledger)?)
            .context("タスクを保存できませんでした")?;
    }
    Ok(WorkflowData {
        ledger,
        gfp_dir: gfp.display().to_string(),
        box_source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oversized_legacy_tasks_are_rejected_before_decoding() {
        let dir = case();
        let raw = format!(
            "{}{}",
            " ".repeat(MAX_BYTES as usize),
            r#"{"version":1,"revision":0,"tasks":[]}"#
        );
        std::fs::write(dir.path().join("GFP/tasks.json"), &raw).unwrap();
        assert!(execute(dir.path(), WorkflowAction::Load).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("GFP/tasks.json")).unwrap(),
            raw
        );
    }
    #[test]
    fn new_tasks_are_kdl_and_reopen_with_revision_and_source() {
        let dir = case();
        save(dir.path(), 0, None, draft()).unwrap();
        assert!(dir.path().join("GFP/tasks.kdl").is_file());
        assert!(!dir.path().join("GFP/tasks.json").exists());
        let restored = execute(dir.path(), WorkflowAction::Load).unwrap();
        assert_eq!(restored.ledger.revision, 1);
        assert_eq!(
            restored.ledger.tasks[0].draft.source.as_ref().unwrap().file,
            "意匠/平面.pdf"
        );
    }
    fn case() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("GFP")).unwrap();
        dir
    }
    fn draft() -> TaskDraft {
        TaskDraft {
            tool: ToolKind::Cad,
            title: "平面図の寸法確認".into(),
            instructions: "壁芯寸法を確認".into(),
            status: TaskStatus::Todo,
            source: Some(TaskSource {
                file: "意匠/平面.pdf".into(),
                page: 2,
                snapshot_id: "snap-1".into(),
                sha256: Some("abc".into()),
            }),
            origin_task_id: None,
        }
    }
    fn save(
        root: &Path,
        revision: u64,
        id: Option<String>,
        task: TaskDraft,
    ) -> anyhow::Result<WorkflowData> {
        execute(
            root,
            WorkflowAction::Save {
                expected_revision: revision,
                id,
                task,
            },
        )
    }
    #[test]
    fn tasks_reopen_in_same_case_and_handoff_keeps_source() {
        let a = case();
        let b = case();
        assert_eq!(
            execute(a.path(), WorkflowAction::Load)
                .unwrap()
                .ledger
                .revision,
            0
        );
        let created = save(a.path(), 0, None, draft()).unwrap();
        let task = &created.ledger.tasks[0];
        let mut next = task.draft.clone();
        next.status = TaskStatus::Doing;
        save(a.path(), 1, Some(task.id.clone()), next).unwrap();
        let mut estimate = task.draft.clone();
        estimate.tool = ToolKind::Estimate;
        estimate.origin_task_id = Some(task.id.clone());
        save(a.path(), 2, None, estimate).unwrap();
        let reopened = execute(a.path(), WorkflowAction::Load).unwrap();
        assert_eq!(reopened.ledger.revision, 3);
        assert_eq!(reopened.ledger.tasks[0].draft.status, TaskStatus::Doing);
        assert_eq!(
            reopened.ledger.tasks[1].draft.source.as_ref().unwrap().file,
            "意匠/平面.pdf"
        );
        assert_eq!(
            reopened.ledger.tasks[1].draft.origin_task_id.as_deref(),
            Some(task.id.as_str())
        );
        assert!(a.path().join("GFP/tasks.kdl").is_file());
        assert!(
            execute(b.path(), WorkflowAction::Load)
                .unwrap()
                .ledger
                .tasks
                .is_empty()
        );
    }
    #[test]
    fn stale_revision_invalid_input_and_unknown_version_never_overwrite() {
        let dir = case();
        let root = dir.path();
        save(root, 0, None, draft()).unwrap();
        let path = root.join("GFP/tasks.kdl");
        let before = std::fs::read(&path).unwrap();
        assert!(
            save(root, 0, None, draft())
                .unwrap_err()
                .to_string()
                .contains("更新")
        );
        let mut invalid = draft();
        invalid.source.as_mut().unwrap().file = "../outside.pdf".into();
        assert!(save(root, 1, None, invalid).is_err());
        assert!(save(root, 1, Some(uuid::Uuid::now_v7().to_string()), draft()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        for raw in ["gfp-tasks version=99 {}", "broken"] {
            std::fs::write(&path, raw).unwrap();
            assert!(execute(root, WorkflowAction::Load).is_err());
            assert!(save(root, 1, None, draft()).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
        }
    }
    #[test]
    fn box_origin_is_available_after_reopen_and_missing_case_is_not_recreated() {
        let dir = case();
        gfp_case_store::store::CaseFile::new(dir.path().join("GFP/box-source.kdl"), gfp_case_store::codec::Kind::BoxSource)
            .scoped(dir.path()).save(&serde_json::json!({"folder_id":"123","name":"Box案件","received_at":"2026-10-04","files":[]})).unwrap();
        let data = execute(dir.path(), WorkflowAction::Load).unwrap();
        assert_eq!(data.box_source.unwrap().folder_id, "123");
        let missing = dir.path().join("missing");
        assert!(save(&missing, 0, None, draft()).is_err());
        assert!(!missing.exists());
    }
    #[cfg(unix)]
    #[test]
    fn symlinked_ledger_cannot_escape_case() {
        let dir = case();
        let outside = case();
        let victim = outside.path().join("private.json");
        std::fs::write(&victim, "private").unwrap();
        std::os::unix::fs::symlink(&victim, dir.path().join("GFP/tasks.json")).unwrap();
        assert!(execute(dir.path(), WorkflowAction::Load).is_err());
        assert!(save(dir.path(), 0, None, draft()).is_err());
        assert_eq!(std::fs::read_to_string(victim).unwrap(), "private");
    }
}
