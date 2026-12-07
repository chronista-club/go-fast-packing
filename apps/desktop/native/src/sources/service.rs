//! 資料台帳の更新境界。スキャンは外で行い、読取→変更→保存の短い区間だけ直列化する。
use super::{Snapshot, SnapshotPatch, SourcesLedger};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};

static WRITES: Mutex<()> = Mutex::new(());
static SCANS: LazyLock<Mutex<HashSet<(String, PathBuf)>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

pub(crate) struct ScanGuard((String, PathBuf));
impl ScanGuard {
    pub(crate) fn begin(project_id: &str, root: &Path) -> Option<Self> {
        let key = (project_id.to_owned(), root.to_path_buf());
        SCANS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.clone())
            .then(|| Self(key))
    }
    pub(crate) fn is_scanning(project_id: &str, root: &Path) -> bool {
        SCANS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&(project_id.to_owned(), root.to_path_buf()))
    }
}
impl Drop for ScanGuard {
    fn drop(&mut self) {
        SCANS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}

fn update(
    root: &Path,
    change: impl FnOnce(&mut SourcesLedger) -> anyhow::Result<bool>,
) -> anyhow::Result<SourcesLedger> {
    let _guard = WRITES
        .lock()
        .map_err(|_| anyhow::anyhow!("資料台帳の更新ロックが壊れています"))?;
    let mut ledger = SourcesLedger::load(root)?;
    if change(&mut ledger)? {
        ledger.save(root)?;
    }
    Ok(ledger)
}

pub(crate) fn record(root: &Path, snapshot: Snapshot) -> anyhow::Result<SourcesLedger> {
    update(root, |ledger| Ok(ledger.record(snapshot)))
}

pub(crate) fn patch(root: &Path, id: &str, patch: &SnapshotPatch) -> anyhow::Result<SourcesLedger> {
    update(root, |ledger| ledger.update_snapshot(id, patch))
}

#[cfg(test)]
mod tests {
    // 設計記録: 資料の実作業の寿命と保存失敗を隠さない。
    use super::*;
    #[test]
    fn duplicate_scan_keeps_the_original_guard_registered() {
        let tmp = tempfile::tempdir().unwrap();
        let first = ScanGuard::begin("a", tmp.path()).unwrap();
        assert!(ScanGuard::begin("a", tmp.path()).is_none());
        assert!(ScanGuard::is_scanning("a", tmp.path()));
        drop(first);
        assert!(!ScanGuard::is_scanning("a", tmp.path()));
    }

    #[test]
    fn failed_publish_returns_an_error_and_leaves_no_temp_file() {
        let tmp = tempfile::tempdir().unwrap();
        SourcesLedger::default().save(tmp.path()).unwrap();
        let path = crate::echoes::workspace::case_sources_kdl(tmp.path());
        let outcome = update(tmp.path(), |_| {
            // 読取後に保存先が使えなくなるI/O障害。元データは検証用に別名で保持する。
            std::fs::rename(&path, path.with_extension("backup"))?;
            std::fs::create_dir(&path)?;
            Ok(true)
        });
        assert!(outcome.is_err());
        let files = std::fs::read_dir(path.parent().unwrap()).unwrap();
        assert!(!files.flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("sources.kdl.tmp-")
        }));
    }
}
