//! KDL正本の読取・保存。バックアップは読み取りや保存の対象にしない。
use crate::boundary::{self, EntryKind};
use crate::codec::{self, Kind};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

mod references;

#[derive(Debug, Clone)]
pub struct CaseFile {
    path: PathBuf,
    kind: Kind,
    root: PathBuf,
    scoped_root: bool,
    lock_dir: Option<PathBuf>,
    max_bytes: Option<u64>,
}

/// closeだけではforkで継承されたfdにflockが残る。操作の終了時に明示解除する。
///
/// 共有/汎用 [`FileLock`] から排他証跡 [`gfp_estimate_core::update::ExclusiveLockWitness`] を偽造することはできない:
/// ```compile_fail
/// use gfp_case_store::store::FileLock;
/// use gfp_estimate_core::update::ExclusiveLockWitness;
///
/// fn forge(shared: &FileLock) {
///     let _ = ExclusiveLockWitness::from_guard(shared);
/// }
/// ```
pub struct FileLock(File);
impl FileLock {
    /// 既存のlockファイルを使う呼出元も、操作終了時の明示解除を共用する。
    pub fn try_lock(file: File) -> Result<Self, std::fs::TryLockError> {
        file.try_lock()?;
        Ok(Self(file))
    }
}
impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// モジュール非公開の排他書込ガード。排他ロックと同一ロック下で読み直した現在値・正本パス識別情報を一体で所有する。
struct ExclusiveCaseLock {
    _lock: FileLock,
    canonical_root: PathBuf,
    canonical_kdl_path: PathBuf,
    uses_default_lock_dir: bool,
    current: Option<Value>,
}

// SAFETY: ExclusiveCaseLock は CaseFile::lock_and_read で排他 flock を取得した直後に同一ロック下で正本を再読取し、
// 保存完了まで `_lock` を保持する本番コード唯一の正規排他ガードである。
#[allow(unsafe_code)]
unsafe impl gfp_estimate_core::update::ExclusiveLockGuard for ExclusiveCaseLock {
    fn locked_case_root(&self) -> &Path {
        &self.canonical_root
    }

    fn locked_snapshot(&self) -> Option<&Value> {
        self.current.as_ref()
    }
}

/// 排他ロック取得後に読み直した正本値と排他証跡を束ねるトランザクション文脈。
pub struct LockedCase<'lock> {
    witness: gfp_estimate_core::update::ExclusiveLockWitness<'lock>,
    kind: Kind,
    canonical_kdl_path: &'lock Path,
    uses_default_lock_dir: bool,
}

impl<'lock> LockedCase<'lock> {
    pub fn witness(&self) -> gfp_estimate_core::update::ExclusiveLockWitness<'lock> {
        self.witness
    }

    pub(crate) fn kind(&self) -> Kind {
        self.kind
    }

    pub(crate) fn canonical_kdl_path(&self) -> &'lock Path {
        self.canonical_kdl_path
    }

    pub(crate) fn uses_default_lock_dir(&self) -> bool {
        self.uses_default_lock_dir
    }

    pub fn locked_before(&self) -> gfp_estimate_core::update::LockedBefore<'lock> {
        self.witness.locked_before()
    }

    pub fn current(&self) -> Option<&'lock Value> {
        self.witness.snapshot()
    }

    pub fn cloned_current(&self) -> Option<Value> {
        self.witness.snapshot().cloned()
    }
}

pub(super) struct ValidatedCaseWrite<'lock> {
    _witness: gfp_estimate_core::update::ExclusiveLockWitness<'lock>,
    pub(super) data: String,
}

fn absolute(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    }
}
fn hash(raw: &str) -> String {
    hex::encode(Sha256::digest(raw.as_bytes()))
}

fn default_locks() -> PathBuf {
    std::env::var_os("GFP_APP_SUPPORT_DIR")
        .map(PathBuf::from)
        .or_else(|| dirs::data_local_dir().map(|dir| dir.join("works.gfp.app")))
        .unwrap_or_else(std::env::temp_dir)
        .join("locks")
}

impl CaseFile {
    /// 保存先はKDLへ正規化する。業務モデルの値は通信と共通のserde Valueを使う。
    pub fn new(path: impl Into<PathBuf>, kind: Kind) -> Self {
        let path = absolute(path.into()).with_extension("kdl");
        let root = path.parent().unwrap_or(Path::new(".")).to_path_buf();
        Self {
            path,
            kind,
            root,
            scoped_root: false,
            lock_dir: None,
            max_bytes: None,
        }
    }
    pub fn scoped(mut self, root: impl Into<PathBuf>) -> Self {
        self.root = absolute(root.into());
        self.scoped_root = true;
        self
    }
    pub fn with_locks(mut self, lock_dir: impl Into<PathBuf>) -> Self {
        self.lock_dir = Some(lock_dir.into());
        self
    }
    pub fn with_max_bytes(mut self, maximum: u64) -> Self {
        self.max_bytes = Some(maximum);
        self
    }
    fn check_size(&self, bytes: usize) -> Result<()> {
        ensure!(
            self.max_bytes.is_none_or(|max| bytes as u64 <= max),
            "ファイルが読込・保存上限を超えています"
        );
        Ok(())
    }
    pub fn kdl_path(&self) -> PathBuf {
        self.path.clone()
    }
    fn relative<'a>(&self, path: &'a Path) -> Result<&'a Path> {
        Ok(boundary::relative(&self.root, path)?)
    }
    fn kind_at(&self, path: &Path) -> Result<EntryKind> {
        Ok(boundary::entry_kind(&self.root, self.relative(path)?)?)
    }
    fn raw(&self, path: &Path) -> Result<String> {
        if let Some(max) = self.max_bytes {
            let mut raw = String::new();
            boundary::open_read(&self.root, self.relative(path)?)?
                .take(max.saturating_add(1))
                .read_to_string(&mut raw)?;
            self.check_size(raw.len())?;
            Ok(raw)
        } else {
            Ok(boundary::read_string(Some(&self.root), path)?)
        }
    }
    fn atomic(&self, path: &Path, data: &str) -> Result<()> {
        self.check_size(data.len())?;
        Ok(boundary::atomic_write(
            &self.root,
            self.relative(path)?,
            data.as_bytes(),
        )?)
    }
    fn mkdir(&self, path: &Path) -> Result<()> {
        Ok(boundary::create_dirs(&self.root, self.relative(path)?)?)
    }
    fn rename_new(&self, from: &Path, to: &Path) -> Result<()> {
        Ok(boundary::rename_new(
            &self.root,
            self.relative(from)?,
            self.relative(to)?,
        )?)
    }
    /// 完成したバイト列だけを公開し、既存ファイルは置換しない。
    fn publish_new(&self, path: &Path, data: &str) -> Result<()> {
        let tmp = path.with_extension(format!("tmp-{}", uuid::Uuid::now_v7()));
        let mut file = boundary::create_new(&self.root, self.relative(&tmp)?)?;
        let result = (|| {
            file.write_all(data.as_bytes())?;
            file.sync_all()?;
            self.rename_new(&tmp, path)
        })();
        if result.is_err() {
            let _ = boundary::remove_file(&self.root, self.relative(&tmp)?);
        }
        result
    }
    fn lock_file(&self, create_parent: bool) -> Result<Option<File>> {
        if !self.root.exists() {
            if !create_parent {
                return Ok(None);
            }
            ensure!(!self.scoped_root, "案件フォルダが見つかりません");
            std::fs::create_dir_all(&self.root)?;
        }
        if let Some(parent) = self.path.parent() {
            if !create_parent && !parent.exists() {
                return Ok(None);
            }
            if create_parent && parent != self.root {
                self.mkdir(parent)?;
            }
        }
        let parent = self.path.parent().unwrap().canonicalize()?;
        // 既存のKDL writerと同じ排他identityを保持する。
        let identity = parent
            .join(self.path.file_name().unwrap())
            .with_extension("json");
        let dir = self.lock_dir.clone().unwrap_or_else(default_locks);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!(
            "gfp-case-{}.lock",
            &hash(&identity.to_string_lossy())[..16]
        ));
        Ok(Some(
            std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(path)?,
        ))
    }
    fn lock(&self) -> Result<FileLock> {
        let lock = self.lock_file(true)?.expect("書込のlock file");
        lock.lock().context("案件正本の排他を取得できません")?;
        Ok(FileLock(lock))
    }
    fn lock_and_read(&self, wrap_read_err: bool) -> Result<ExclusiveCaseLock> {
        let lock = self.lock()?;
        let raw = if wrap_read_err {
            self.read_unlocked()
                .map_err(|e| anyhow::anyhow!("案件正本の形が読めない: {e}"))?
        } else {
            self.read_unlocked()?
        };
        let current = raw.map(|raw| codec::decode(self.kind, &raw)).transpose()?;
        let canonical_root = self
            .root
            .canonicalize()
            .context("案件境界ルートを正規化できません")?;
        let canonical_parent = self
            .path
            .parent()
            .ok_or_else(|| anyhow::anyhow!("正本の親ディレクトリがありません"))?
            .canonicalize()
            .context("正本の親ディレクトリを正規化できません")?;
        let file_name = self
            .path
            .file_name()
            .ok_or_else(|| anyhow::anyhow!("正本のファイル名がありません"))?;
        let canonical_kdl_path = canonical_parent.join(file_name);
        Ok(ExclusiveCaseLock {
            _lock: lock,
            canonical_root,
            canonical_kdl_path,
            uses_default_lock_dir: self.lock_dir.is_none(),
            current,
        })
    }
    fn try_read_lock(&self) -> Result<Option<FileLock>> {
        self.lock_file(false)?
            .map(|lock| {
                // 複数画面の読取は共有し、保存の排他lockとは競合させる。
                lock.try_lock_shared()
                    .map_err(|e| anyhow::anyhow!("案件正本の更新中です: {e}"))?;
                Ok(FileLock(lock))
            })
            .transpose()
    }

    fn kdl(&self) -> Result<String> {
        let raw = self.resolve_references(self.raw(&self.kdl_path())?)?;
        let value = codec::decode(self.kind, &raw)?;
        self.validate(&value)?;
        Ok(raw)
    }
    fn validate(&self, value: &Value) -> Result<()> {
        ensure!(value.is_object(), "案件正本はobjectが必要です");
        if self.kind == Kind::Project {
            return Ok(());
        }
        let maximum = u64::from(if self.kind == Kind::Sessions {
            codec::SESSIONS_VERSION
        } else {
            codec::SOURCES_VERSION
        });
        if let Some(version) = value.get("version") {
            let version = version
                .as_u64()
                .ok_or_else(|| anyhow::anyhow!("正本の版番号が不正です"))?;
            ensure!(
                version <= maximum,
                "正本の版が新しい ({version} > {maximum})"
            );
        }
        if self.kind == Kind::Sessions && value.get("version").is_some() {
            ensure!(
                value.get("sessions").is_some_and(Value::is_object),
                "sessionsの形が不正です"
            );
        }
        if self.kind == Kind::Sessions {
            gfp_estimate_core::session::costing::guard::validate_read(value)?;
            gfp_estimate_core::session::review_version::guard::validate_read(value)?;
        }
        if self.kind == Kind::Sources && value.get("snapshots").is_some() {
            ensure!(value["snapshots"].is_array(), "snapshotsの形が不正です");
        }
        Ok(())
    }

    /// 正本公開直前のI/O検査。preflight後に作成された履歴が現在値と旧鎖に繋がる必要がある。
    fn validate_costing_history(&self, before: Option<&Value>, after: &Value) -> Result<()> {
        if self.kind != Kind::Sessions {
            return Ok(());
        }
        let Some(sessions) = after.get("sessions").and_then(Value::as_object) else {
            return Ok(());
        };
        for (id, session) in sessions {
            if session.get("costing").is_none_or(|v| v.is_null())
                && !gfp_estimate_core::session::review_version::guard::protected(session)
            {
                continue;
            }
            ensure!(self.scoped_root, "金額モデルの保存には案件境界が必要です");
            let state: crate::history::State =
                serde_json::from_value(after["history"][id].clone())?;
            ensure!(!state.deleted, "管理案の履歴を削除扱いにはできません");
            let archive = crate::history::Archive::new(&self.root, self.path.parent().unwrap())?;
            let target = gfp_estimate_core::update::Target {
                project_id: archive.project_id()?,
                session_id: id.clone(),
            };
            let versions = archive.versions_metadata(&state, &target)?;
            ensure!(
                versions[0].snapshot.session == *session,
                "現在の積算と履歴の保存版が一致しません"
            );
            crate::review_versions::validate_registry(&archive, &state, &target, session)?;
            if let Some(prior) = before
                .and_then(|v| v.get("history"))
                .and_then(|v| v.get(id))
            {
                archive.preserves_history(&serde_json::from_value(prior.clone())?, &state)?;
            }
        }
        Ok(())
    }

    /// 読取はディスクを変えない。途中・競合・破損を空や古いJSONへ倒さない。
    pub fn read(&self) -> Result<Option<String>> {
        let _lock = self.try_read_lock()?;
        self.read_unlocked()
    }
    /// KDLの厳密な構文検証を共通化する。
    pub fn read_value(&self) -> Result<Option<Value>> {
        self.read()?
            .map(|raw| codec::decode(self.kind, &raw))
            .transpose()
    }

    fn read_unlocked(&self) -> Result<Option<String>> {
        // 明示的な案件準備は複数の正本を公開する。案件境界内の印が消えるまで読込・保存を止める。
        for parent in self.path.parent().into_iter().flat_map(Path::ancestors) {
            if !parent.starts_with(&self.root) {
                break;
            }
            ensure!(
                self.kind_at(&parent.join(".setup-pending"))? == EntryKind::Missing,
                "案件の準備が未完了です。元データとGFP/.setup-backupを確認してください"
            );
        }
        // 未完了の個別切替は通常I/Oでは採用しない。明示的な案件準備とは別の境界。
        ensure!(
            self.kind_at(&self.path.with_extension("kdl-migration"))? == EntryKind::Missing,
            "保存状態が不完全です。KDL正本とバックアップを確認してください"
        );
        match self.kind_at(&self.path)? {
            EntryKind::File => Ok(Some(self.kdl()?)),
            EntryKind::Directory => bail!("KDL正本が通常ファイルではありません"),
            EntryKind::Missing => {
                ensure!(
                    self.kind_at(&self.path.with_extension("json"))? == EntryKind::Missing,
                    "KDL正本がありません。既存データを保持して停止しました: {}",
                    self.path.display()
                );
                Ok(None)
            }
        }
    }

    /// 同じ排他の下で現在値を読み、候補を準備し、最後に索引を公開する。
    /// callback失敗時は索引を変更しない。候補ファイルを現在値として推測しない。
    pub fn transaction<R>(
        &self,
        update: impl FnOnce(Option<Value>) -> Result<(Value, R)>,
    ) -> Result<R> {
        self.transaction_locked(|locked| update(locked.cloned_current()))
    }

    /// 排他証跡（[`LockedCase`]）を伴う更新トランザクション。`Archive::prepare` や遷移ガードの先行呼び出しに使う。
    pub fn transaction_locked<R>(
        &self,
        update: impl FnOnce(&LockedCase<'_>) -> Result<(Value, R)>,
    ) -> Result<R> {
        self.transaction_mode(crate::mutation::Mode::Ordinary, |locked| {
            let (value, result) = update(locked)?;
            Ok((Some(value), result))
        })
    }

    /// 排他証跡（[`LockedCase`]）を伴い、必要に応じて書込を省略できる更新トランザクション。
    pub fn transaction_locked_optional<R>(
        &self,
        update: impl FnOnce(&LockedCase<'_>) -> Result<(Option<Value>, R)>,
    ) -> Result<R> {
        self.transaction_mode(crate::mutation::Mode::Ordinary, update)
    }

    /// 採用済み操作の照合など、排他下で読んだ結果によって書込を省く。
    pub fn transaction_optional<R>(
        &self,
        update: impl FnOnce(Option<Value>) -> Result<(Option<Value>, R)>,
    ) -> Result<R> {
        self.transaction_locked_optional(|locked| update(locked.cloned_current()))
    }

    fn prepare_validated_write<'lock>(
        &self,
        before: gfp_estimate_core::update::LockedBefore<'lock>,
        mode: crate::mutation::Mode<'_>,
        value: &Value,
    ) -> Result<ValidatedCaseWrite<'lock>> {
        self.validate(value)?;
        if self.kind == Kind::Sessions {
            gfp_estimate_core::session::review_version::guard::transition(
                before,
                value,
                mode.review_target(),
            )?;
            gfp_estimate_core::session::costing::guard::transition(
                before,
                value,
                mode.costing_target(),
            )?;
        }
        self.validate_costing_history(before.value(), value)?;
        let data = codec::encode(self.kind, value)?;
        ensure!(
            codec::decode(self.kind, &data)? == *value,
            "KDL再読取が元の値と一致しません"
        );
        Ok(ValidatedCaseWrite {
            _witness: before.witness(),
            data,
        })
    }

    /// crate外の通常writerへ公開しない。金額adapterは履歴作成前にも同じ遷移を検査する。
    pub(crate) fn transaction_mode<R>(
        &self,
        mode: crate::mutation::Mode<'_>,
        update: impl FnOnce(&LockedCase<'_>) -> Result<(Option<Value>, R)>,
    ) -> Result<R> {
        let guard = self.lock_and_read(true)?;
        let witness = gfp_estimate_core::update::ExclusiveLockWitness::from_guard(&guard);
        let locked = LockedCase {
            witness,
            kind: self.kind,
            canonical_kdl_path: &guard.canonical_kdl_path,
            uses_default_lock_dir: guard.uses_default_lock_dir,
        };
        let (value, result) = update(&locked)?;
        let Some(value) = value else {
            return Ok(result);
        };
        let validated = self.prepare_validated_write(locked.locked_before(), mode, &value)?;
        self.save_references(validated, |_| Ok(()))?;
        Ok(result)
    }

    /// 保存はKDLのみ。既存バックアップは変更しない。
    pub fn save(&self, value: &Value) -> Result<()> {
        self.save_with_hook(value, |_| Ok(()))
    }
    fn save_with_hook(&self, value: &Value, hook: impl FnMut(u8) -> Result<()>) -> Result<()> {
        self.validate(value)?;
        let guard = self.lock_and_read(false)?;
        let before = gfp_estimate_core::update::LockedBefore::from_guard(&guard);
        let validated =
            self.prepare_validated_write(before, crate::mutation::Mode::Ordinary, value)?;
        self.save_references(validated, hook)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn fixture(root: &Path) -> (CaseFile, String) {
        let file = CaseFile::new(root.join("sessions.kdl"), Kind::Sessions);
        let value = json!({"version":6,"sessions":{"s1":{"id":"s1","revision":9}}});
        std::fs::write(
            file.kdl_path(),
            codec::encode(Kind::Sessions, &value).unwrap(),
        )
        .unwrap();
        (file, value.to_string())
    }
    #[test]
    fn case_setup_barrier_blocks_readers_and_writers_until_all_files_are_ready() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("GFP/estimate")).unwrap();
        let file =
            CaseFile::new(root.join("GFP/estimate/sessions.kdl"), Kind::Sessions).scoped(root);
        let value = json!({"version":6,"sessions":{}});
        file.save(&value).unwrap();
        let before = std::fs::read(file.kdl_path()).unwrap();
        std::fs::write(root.join("GFP/.setup-pending"), "pending").unwrap();
        assert!(file.read().is_err());
        assert!(
            file.save(&json!({"version":6,"sessions":{"x":{}}}))
                .is_err()
        );
        assert_eq!(std::fs::read(file.kdl_path()).unwrap(), before);
        std::fs::remove_file(root.join("GFP/.setup-pending")).unwrap();
        assert_eq!(file.read_value().unwrap().unwrap(), value);
    }
    #[test]
    fn concurrent_readers_share_the_snapshot_but_exclude_writers() {
        {
            let temp = tempfile::tempdir().unwrap();
            let (file, original) = fixture(temp.path());
            let file = file.with_locks(temp.path().join("locks"));
            let expected = file.read().unwrap();
            // 別の画面が同じ正本を読んでいる期間を、sleepなしで固定する。
            let reader = file.lock_file(false).unwrap().unwrap();
            reader.lock_shared().unwrap();
            let inherited = reader.try_clone().unwrap();
            let reader = FileLock(reader);
            assert_eq!(file.read().expect("読取同士は競合しない"), expected);
            assert_eq!(
                file.read_value().unwrap().unwrap(),
                serde_json::from_str::<Value>(&original).unwrap()
            );
            let writer = file.lock_file(true).unwrap().unwrap();
            assert!(matches!(
                writer.try_lock(),
                Err(std::fs::TryLockError::WouldBlock)
            ));
            drop(reader);
            // 子プロセスへfdが継承されても、読取終了でwriterを解放する。
            writer.try_lock().unwrap();
            writer.unlock().unwrap();
            drop(inherited);
        }
    }

    #[test]
    fn completed_operation_releases_lock_even_if_a_handle_was_inherited() {
        let temp = tempfile::tempdir().unwrap();
        let (file, original) = fixture(temp.path());
        let file = file.with_locks(temp.path().join("locks"));
        let operation = file.lock().unwrap();
        // fork時と同じopen-file-descriptionを、操作終了後も残す。
        let inherited = operation.0.try_clone().unwrap();
        drop(operation);
        assert_eq!(
            file.read_value().unwrap().unwrap(),
            serde_json::from_str::<Value>(&original).unwrap()
        );
        drop(inherited);
    }

    #[test]
    fn reader_does_not_choose_a_format_while_cutover_lock_is_held() {
        let temp = tempfile::tempdir().unwrap();
        let (file, _) = fixture(temp.path());
        let _cutover = file.lock().unwrap();
        assert!(
            file.read().is_err(),
            "切替中の読取は空や旧版を選ばずbusyを返す"
        );
    }

    #[test]
    fn missing_scoped_root_is_not_recreated() {
        let temp = tempfile::tempdir().unwrap();
        let missing = temp.path().join("offline");
        let file = CaseFile::new(missing.join("sources.json"), Kind::Sources).scoped(&missing);
        assert!(file.save(&json!({"version":1,"snapshots":[]})).is_err());
        assert!(!missing.exists());
    }
}
