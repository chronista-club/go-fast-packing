//! 積算正本。通常の読取・保存はKDLのみ。旧JSONの読取・変換は行わない。
//! 変更は同じ旧JSON側のidentityでflock → 読取 → 更新 → 原子的保存。
//! 起動・読取は破損の退避や形式移行を行わず、失敗をlast_read_errorで返す。
//! gfp-case-storeがKDL正本の検証・原子的保存を担う。バックアップは変更しない。

use anyhow::{anyhow, bail};
use chrono::Utc;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::model::{
    BuildingAttrs, EstimateSession, SessionDocument, SessionItem, SessionMeta,
    recompute_derived_flags, recompute_primary,
};
use crate::estimate::CrossCheckFlag;

type Sessions = HashMap<String, EstimateSession>;

mod reconciliation;
#[cfg(test)]
mod reconciliation_tests;

/// [`EstimateSessionStore::remove_document`] の結果 — 何が失われたかを呼び出し側が言えるように。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemovedDocument {
    pub revision: u64,
    /// 刈られた出典の数 (資料 id は束ね直すたびに新規発番されるので**復元できない**)
    pub pruned_sources: usize,
    /// 出典が刈られた明細の行数
    pub affected_items: usize,
    /// 参照切れを再確認する照合記録の件数。記録自体は残す。
    pub affected_reconciliation: usize,
}

/// 積算schema版とセッションmapの書き込み用。
#[derive(serde::Serialize)]
struct SessionsFileRef<'a> {
    version: u32,
    sessions: &'a Sessions,
}

/// `sessions.json` の schema 版 (L-6、LOCAL-FIRST §4 の決着)。**永続化される型 (`EstimateSession` /
/// `SessionDocument` / `SessionItem` / `CrossCheckFlag`) にキーを足したら上げる** — 旧版の gfp-estimate は
/// 未知キーを黙って落として書き戻す (`deny_unknown_fields` は無い) ので、版で止める。テスト
/// `sessions_key_set_is_pinned` が鍵集合を固定していて、足すと落ちる (上げ忘れを機械で捕まえる)。
/// enum の variant 追加は旧版が読めず「形が読めない」で拒否するので版上げは不要。8/31 以前の版は
/// `version` 付きの形を読めず**起動しない** (`from_str(..)?`)、L-3 以降は「読みは空・書きは拒否」で、
/// どちらもファイルを壊さない。
/// - v2 (2026-09-04、L-6): `{"version", "sessions"}` の包み + `snapshot_id` / `source_path`
/// - v3 (2026-09-04、S3 後続): `SessionItem.sources` (出典の構造化)。v2 のファイルは読め、lock が取れた
///   起動時に v3 へ書き直す
/// - v4 (2026-09-04、B-4): `EstimateSession.use_type` / `structure` (用途・構造の明示。None は省略)。
///   v3 以前のファイルは読め、lock が取れた起動時に v4 へ書き直す
pub use gfp_estimate_core::storage::SESSIONS_VERSION;

pub struct EstimateSessionStore {
    path: PathBuf,
    case_root: Option<PathBuf>,
    lock_path: PathBuf,
    docs_dir: Option<PathBuf>,
    /// プロセス内の書き込み直列化。flock はプロセス間用 (同一プロセスの別 open 同士でも排他に
    /// なるが、blocking thread を積み上げないよう先に Mutex で並べる)。
    write_gate: Arc<tokio::sync::Mutex<()>>,
    /// 直近の読み取り (`read_all`) の失敗理由 (L-6)。読めない store は「0 件」と区別がつかないので、
    /// tool 応答に載せて「新規に作ってよい」と誤解させない (レビュー指摘)。
    last_read_error: Arc<std::sync::Mutex<Option<String>>>,
}

impl EstimateSessionStore {
    /// 親ディレクトリを作り、ファイルを 1 度読んで件数をログに出す。壊れていれば退避して空で始める
    /// (Err にしない — 積算 MCP ごと起動不能になる方が害が大きい)。
    pub async fn open(path: PathBuf) -> anyhow::Result<Self> {
        Self::open_with_locks(path, None).await
    }

    /// [`Self::open`] + lock ファイルの置き場 (`lock_dir`)。stdio (gfp-app 注入 / Desktop) は app support の
    /// `locks/` を渡す — `$TMPDIR` は起動元 (sandbox / launchd) で変わり得て、揃わない 2 プロセスが
    /// 別 lock を掴んで両方成功するため (レビュー指摘)。None なら OS temp dir (REST / テスト)。
    pub async fn open_with_locks(path: PathBuf, lock_dir: Option<PathBuf>) -> anyhow::Result<Self> {
        Self::open_scoped(path, lock_dir, None).await
    }

    pub async fn open_scoped(
        path: PathBuf,
        lock_dir: Option<PathBuf>,
        case_root: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            if let Some(root) = case_root.as_deref() {
                crate::file_boundary::create_dirs(
                    root,
                    crate::file_boundary::relative(root, parent)?,
                )?;
            } else {
                tokio::fs::create_dir_all(parent).await?;
            }
        }
        let lock_path = lock_path_for(&path, lock_dir.as_deref());
        let store = Self {
            path,
            case_root,
            lock_path,
            docs_dir: None,
            write_gate: Arc::new(tokio::sync::Mutex::new(())),
            last_read_error: Arc::new(std::sync::Mutex::new(None)),
        };
        // 起動時はlockを待たずに検証する。破損・未知版は保存や自動退避をせず、
        // 以後の読取でもlast_read_errorに載せる。変更操作はエラーで止まる。
        let count = match store
            .locked(false, |path, has_lock, root| {
                open_load(path, has_lock, root)
            })
            .await
        {
            Ok(s) => s.len(),
            Err(e) => {
                tracing::warn!(path = %store.path.display(), "sessions.kdl を読めない (空で始める): {e}");
                0
            }
        };
        tracing::info!(path = %store.path.display(), lock = %store.lock_path.display(), count, "EstimateSessionStore loaded");
        Ok(store)
    }

    pub fn with_docs_dir(mut self, path: PathBuf) -> Self {
        self.docs_dir = Some(path);
        self
    }

    /// 全セッションを共通読取lockの下で読む（退避・書戻しなし）。破損・形違い・I/Oエラーは
    /// warn + 空 (読めない store で tool 呼び出しを落とさない。書き込み側は `with_write` で別途 Err にする)。
    async fn read_all(&self) -> Sessions {
        let path = self.path.clone();
        let root = self.case_root.clone();
        let result = tokio::task::spawn_blocking(move || load(&path, false, root.as_deref())).await;
        let (sessions, err) = match result {
            Ok(Ok(s)) => (s, None),
            Ok(Err(e)) => {
                tracing::warn!(path = %self.path.display(), "sessions.kdl を読めない: {e}");
                (Sessions::new(), Some(e.to_string()))
            }
            Err(e) => (Sessions::new(), Some(format!("読み取りタスク失敗: {e}"))),
        };
        *self
            .last_read_error
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = err;
        sessions
    }

    /// 直近の読み取り (`list` / `get`) が失敗していればその理由 (L-6)。版が新しい / 形が違う store は
    /// 「0 件」に見えるので、tool は応答にこれを載せてユーザーに版を揃えてもらう。
    pub fn last_read_error(&self) -> Option<String> {
        self.last_read_error
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// プロセス内 Mutex + flock を取って f を実行する (blocking pool)。lock は File の drop で外れる。
    ///
    /// `wait = false` は起動時用: 他プロセスが lock を握っていても**待たない** (`try_lock`)。
    /// `File::lock` にはタイムアウトが無く、相手がハングしていると MCP サーバが handshake を返せなく
    /// なる (レビュー指摘)。取れなければ f に `has_lock = false` を渡し、f は退避しない読みに倒す。
    async fn locked<R, F>(&self, wait: bool, f: F) -> anyhow::Result<R>
    where
        F: FnOnce(&Path, bool, Option<&Path>) -> anyhow::Result<R> + Send + 'static,
        R: Send + 'static,
    {
        let _gate = self.write_gate.lock().await;
        let path = self.path.clone();
        let lock_path = self.lock_path.clone();
        let root = self.case_root.clone();
        tokio::task::spawn_blocking(move || {
            if let Some(dir) = lock_path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let lock = std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&lock_path)?;
            // 取れない FS (一部のネットワーク共有) では warn して進む — 排他が無くても
            // temp + rename で「途中のファイル」は残らない。
            let has_lock = if wait {
                match lock.lock() {
                    Ok(()) => true,
                    Err(e) => {
                        tracing::warn!(lock = %lock_path.display(), "flock を取れない (排他なしで続行): {e}");
                        false
                    }
                }
            } else {
                match lock.try_lock() {
                    Ok(()) => true,
                    Err(std::fs::TryLockError::WouldBlock) => {
                        tracing::info!(lock = %lock_path.display(), "他プロセスが書き込み中 — 待たずに読む");
                        false
                    }
                    Err(std::fs::TryLockError::Error(e)) => {
                        tracing::warn!(lock = %lock_path.display(), "flock を取れない (排他なしで続行): {e}");
                        false
                    }
                }
            };
            f(&path, has_lock, root.as_deref())
        })
        .await?
    }

    /// **flock → 読む (壊れていれば退避) → f → temp + rename** の 1 単位。f が Err なら書かない。
    async fn with_write<R, F>(&self, f: F) -> anyhow::Result<R>
    where
        F: FnOnce(&mut Sessions) -> anyhow::Result<R> + Send + 'static,
        R: Send + 'static,
    {
        let docs_dir = self.docs_dir.clone();
        self.locked(true, move |path, has_lock, root| {
            anyhow::ensure!(has_lock, "積算正本の排他がないため書き込みません");
            case_file(path, root).transaction(|current| {
                let current = current.unwrap_or_else(
                    || serde_json::json!({"version": SESSIONS_VERSION, "sessions": {}}),
                );
                let raw =
                    gfp_case_store::codec::encode(gfp_case_store::codec::Kind::Sessions, &current)?;
                let before: Sessions = gfp_estimate_core::storage::decode_sessions(&raw)
                    .map_err(anyhow::Error::msg)?;
                let mut sessions = before.clone();
                for session in sessions.values_mut() {
                    recompute_derived_flags(session);
                }
                let out = f(&mut sessions)?;
                let mut value = serde_json::to_value(SessionsFileRef {
                    version: SESSIONS_VERSION,
                    sessions: &sessions,
                })?;
                if let Some(history) = current.get("history") {
                    value["history"] = history.clone();
                }
                // 旧操作の拒否は履歴・採用PDFの書込より前、同じCaseFile排他下で行う。
                gfp_estimate_core::session::review_version::guard::transition(
                    Some(&current),
                    &value,
                    None,
                    false,
                )?;
                gfp_estimate_core::session::costing::guard::transition(
                    Some(&current),
                    &value,
                    None,
                )?;
                if let Some(root) = root {
                    let archive = gfp_case_store::history::Archive::new(
                        root,
                        path.parent()
                            .ok_or_else(|| anyhow!("積算保存先の親がありません"))?,
                    )?;
                    let mut history: std::collections::BTreeMap<
                        String,
                        gfp_case_store::history::State,
                    > = serde_json::from_value(
                        current
                            .get("history")
                            .cloned()
                            .unwrap_or_else(|| serde_json::json!({})),
                    )?;
                    let before_values = serde_json::to_value(&before)?;
                    let ids: std::collections::BTreeSet<_> =
                        before.keys().chain(sessions.keys()).cloned().collect();
                    for id in ids {
                        let old = before_values.get(&id);
                        let new = value["sessions"].get(&id);
                        // 導出flagsだけの再計算で他案の履歴を作らない。
                        if old.is_some()
                            && new.is_some()
                            && old.unwrap()["revision"] == new.unwrap()["revision"]
                        {
                            value["sessions"][&id] = old.unwrap().clone();
                            continue;
                        }
                        let target = gfp_estimate_core::update::Target {
                            project_id: archive.project_id()?,
                            session_id: id.clone(),
                        };
                        let case = super::case_sources::CaseSources::new(root.to_path_buf());
                        let docs = docs_dir
                            .clone()
                            .unwrap_or_else(|| path.parent().unwrap().join("docs"));
                        let state =
                            archive.prepare(&target, old, new, history.get(&id), |doc| {
                                let doc: SessionDocument = serde_json::from_value(doc.clone())?;
                                let temporary =
                                    super::originals::snapshot_original(Some(&case), &docs, &doc)?;
                                // 開いたfdを保持するので、tempfileがunlinkされても同じbytesを読む。
                                Ok(std::fs::File::open(temporary.as_ref())?)
                            })?;
                        history.insert(id, state);
                    }
                    value["history"] = serde_json::to_value(history)?;
                } else {
                    anyhow::ensure!(
                        current.get("history").is_none(),
                        "履歴導入済み積算の更新には案件フォルダ指定が必要です"
                    );
                }
                Ok((value, out))
            })
        })
        .await
    }

    /// 案件を作成する。documents は空 (空案件) も可。主図面 (床面積最大) は
    /// ここで再計算するので、呼び出し側は is_primary を設定しなくてよい。
    /// flags は初期積算時の決定論クロスチェック検出 (spec §5)。
    pub async fn create(
        &self,
        project_name: &str,
        documents: Vec<SessionDocument>,
        items: Vec<SessionItem>,
        flags: Vec<CrossCheckFlag>,
    ) -> anyhow::Result<EstimateSession> {
        self.create_full(
            project_name,
            documents,
            items,
            flags,
            None,
            BuildingAttrs::default(),
        )
        .await
    }

    /// [`Self::create`] + 受領スナップショットの pin (L-3 = R3) + 用途・構造の明示 (B-4、v4)。
    /// `snapshot_id` は案件フォルダの台帳 `sources.json` の最新スナップショット id (ローカル stdio +
    /// 案件フォルダのときだけ取れる。REST / Desktop 未紐付けは None)。`attrs` の None は案件名から
    /// 推定される (`recompute_derived_flags` が `resolved_use` / `resolved_structure` で解決する)。
    pub async fn create_full(
        &self,
        project_name: &str,
        mut documents: Vec<SessionDocument>,
        items: Vec<SessionItem>,
        flags: Vec<CrossCheckFlag>,
        snapshot_id: Option<String>,
        attrs: BuildingAttrs,
    ) -> anyhow::Result<EstimateSession> {
        recompute_primary(&mut documents);
        let now = Utc::now();
        let mut session = EstimateSession {
            id: uuid::Uuid::now_v7().to_string(),
            project_name: project_name.to_string(),
            revision: 1,
            created_at: now,
            updated_at: now,
            documents,
            items,
            flags,
            snapshot_id,
            use_type: attrs.use_type,
            structure: attrs.structure,
            reconciliation: Vec::new(),
            confirmations: Vec::new(),
            premises: Vec::new(),
            strategy: None,
            quantity_calculations: vec![],
            costing: None,
            review_versions: vec![],
            restorations: vec![],
        };
        // 導出 flag (坪単価 / 工事種別チェックリスト / 用途プリセット / 資料カバレッジ) は確定した
        // documents + items から引き直す。呼び出し側 (REST / stdio MCP) に依存しない。
        recompute_derived_flags(&mut session);
        let out = session.clone();
        self.with_write(move |all| {
            all.insert(session.id.clone(), session);
            Ok(())
        })
        .await?;
        Ok(out)
    }

    /// updated_at 降順の一覧
    pub async fn list(&self) -> Vec<SessionMeta> {
        let mut metas: Vec<SessionMeta> = self
            .read_all()
            .await
            .values()
            .map(SessionMeta::of)
            .collect();
        metas.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        metas
    }

    pub async fn get(&self, id: &str) -> Option<EstimateSession> {
        self.read_all().await.remove(id)
    }

    pub async fn read_confirmations(
        &self,
        id: &str,
    ) -> anyhow::Result<gfp_case_store::confirmations::ReadState> {
        let root = self
            .case_root
            .clone()
            .ok_or_else(|| anyhow!("確認事項には案件フォルダが必要です"))?;
        let path = self.path.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || gfp_case_store::confirmations::read(&root, &path, &id))
            .await?
    }

    pub async fn record_confirmation(
        &self,
        request: gfp_estimate_core::update::UpdateRequest,
    ) -> anyhow::Result<gfp_case_store::confirmations::Receipt> {
        let root = self
            .case_root
            .clone()
            .ok_or_else(|| anyhow!("確認事項には案件フォルダが必要です"))?;
        let path = self.path.clone();
        let docs = self
            .docs_dir
            .clone()
            .unwrap_or_else(|| path.parent().unwrap().join("docs"));
        tokio::task::spawn_blocking(move || {
            let case = super::case_sources::CaseSources::new(root.clone());
            gfp_case_store::confirmations::execute(&root, &path, &request, |value| {
                let doc: SessionDocument = serde_json::from_value(value.clone())?;
                let temp = super::originals::snapshot_original(Some(&case), &docs, &doc)?;
                Ok(std::fs::File::open(temp.as_ref())?)
            })
        })
        .await?
    }

    pub async fn read_premises(
        &self,
        id: &str,
    ) -> anyhow::Result<gfp_case_store::premises::ReadState> {
        let root = self
            .case_root
            .clone()
            .ok_or_else(|| anyhow!("前提には案件フォルダが必要です"))?;
        let path = self.path.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || gfp_case_store::premises::read(&root, &path, &id))
            .await?
    }

    pub async fn record_premise(
        &self,
        request: gfp_estimate_core::update::UpdateRequest,
    ) -> anyhow::Result<gfp_case_store::confirmations::Receipt> {
        let root = self
            .case_root
            .clone()
            .ok_or_else(|| anyhow!("前提には案件フォルダが必要です"))?;
        let path = self.path.clone();
        let docs = self
            .docs_dir
            .clone()
            .unwrap_or_else(|| path.parent().unwrap().join("docs"));
        tokio::task::spawn_blocking(move || {
            let case = super::case_sources::CaseSources::new(root.clone());
            gfp_case_store::premises::execute(&root, &path, &request, |value| {
                let doc: SessionDocument = serde_json::from_value(value.clone())?;
                let temp = super::originals::snapshot_original(Some(&case), &docs, &doc)?;
                Ok(std::fs::File::open(temp.as_ref())?)
            })
        })
        .await?
    }

    pub async fn read_strategy(
        &self,
        id: &str,
    ) -> anyhow::Result<gfp_case_store::strategies::ReadState> {
        let root = self
            .case_root
            .clone()
            .ok_or_else(|| anyhow!("方針には案件フォルダが必要です"))?;
        let path = self.path.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || gfp_case_store::strategies::read(&root, &path, &id))
            .await?
    }

    pub async fn record_strategy(
        &self,
        request: gfp_estimate_core::update::UpdateRequest,
    ) -> anyhow::Result<gfp_case_store::confirmations::Receipt> {
        let root = self
            .case_root
            .clone()
            .ok_or_else(|| anyhow!("方針には案件フォルダが必要です"))?;
        let path = self.path.clone();
        let docs = self
            .docs_dir
            .clone()
            .unwrap_or_else(|| path.parent().unwrap().join("docs"));
        tokio::task::spawn_blocking(move || {
            let case = super::case_sources::CaseSources::new(root.clone());
            gfp_case_store::strategies::execute(&root, &path, &request, |value| {
                let doc: SessionDocument = serde_json::from_value(value.clone())?;
                let temp = super::originals::snapshot_original(Some(&case), &docs, &doc)?;
                Ok(std::fs::File::open(temp.as_ref())?)
            })
        })
        .await?
    }

    pub async fn read_quantity_calculations(
        &self,
        id: &str,
    ) -> anyhow::Result<gfp_case_store::quantity_calculations::ReadState> {
        let root = self
            .case_root
            .clone()
            .ok_or_else(|| anyhow!("数量計算には案件フォルダが必要です"))?;
        let path = self.path.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            gfp_case_store::quantity_calculations::read(&root, &path, &id)
        })
        .await?
    }

    pub async fn record_quantity_calculation(
        &self,
        request: gfp_estimate_core::update::UpdateRequest,
    ) -> anyhow::Result<gfp_case_store::confirmations::Receipt> {
        let root = self
            .case_root
            .clone()
            .ok_or_else(|| anyhow!("数量計算には案件フォルダが必要です"))?;
        let path = self.path.clone();
        let docs = self
            .docs_dir
            .clone()
            .unwrap_or_else(|| path.parent().unwrap().join("docs"));
        tokio::task::spawn_blocking(move || {
            let case = super::case_sources::CaseSources::new(root.clone());
            gfp_case_store::quantity_calculations::execute(&root, &path, &request, |value| {
                let doc: SessionDocument = serde_json::from_value(value.clone())?;
                let temp = super::originals::snapshot_original(Some(&case), &docs, &doc)?;
                Ok(std::fs::File::open(temp.as_ref())?)
            })
        })
        .await?
    }

    /// 変更系の共通形: セッションを引いて f を適用し、revision を進めて書く
    pub async fn query_review(
        &self,
        session_id: &str,
        query: gfp_case_store::review_versions::Query,
    ) -> anyhow::Result<serde_json::Value> {
        let root = self
            .case_root
            .clone()
            .ok_or_else(|| anyhow!("案件フォルダに紐付けてください"))?;
        let path = self.path.clone();
        let id = session_id.to_string();
        tokio::task::spawn_blocking(move || {
            gfp_case_store::review_versions::query(&root, &path, &id, query)
        })
        .await?
    }
    pub async fn export_review(
        &self,
        session_id: &str,
        version: uuid::Uuid,
    ) -> anyhow::Result<gfp_case_store::review_versions::ExportReceipt> {
        let root = self
            .case_root
            .clone()
            .ok_or_else(|| anyhow!("案件フォルダに紐付けてください"))?;
        let path = self.path.clone();
        let id = session_id.to_string();
        tokio::task::spawn_blocking(move || {
            gfp_case_store::review_versions::export_csv(&root, &path, &id, version)
        })
        .await?
    }
    pub async fn record_review(
        &self,
        request: gfp_estimate_core::update::UpdateRequest,
    ) -> anyhow::Result<gfp_case_store::confirmations::Receipt> {
        let root = self
            .case_root
            .clone()
            .ok_or_else(|| anyhow!("案件フォルダに紐付けてください"))?;
        let path = self.path.clone();
        let docs = self
            .docs_dir
            .clone()
            .unwrap_or_else(|| path.parent().unwrap().join("docs"));
        tokio::task::spawn_blocking(move || {
            let case = super::case_sources::CaseSources::new(root.clone());
            gfp_case_store::review_versions::execute(&root, &path, &request, |value| {
                let doc: SessionDocument = serde_json::from_value(value.clone())?;
                let temp = super::originals::snapshot_original(Some(&case), &docs, &doc)?;
                Ok(std::fs::File::open(temp.as_ref())?)
            })
        })
        .await?
    }

    pub async fn read_costing(
        &self,
        id: &str,
    ) -> anyhow::Result<gfp_case_store::costing::ReadState> {
        let root = self
            .case_root
            .clone()
            .ok_or_else(|| anyhow!("金額依存には案件フォルダが必要です"))?;
        let path = self.path.clone();
        let id = id.to_owned();
        tokio::task::spawn_blocking(move || gfp_case_store::costing::read(&root, &path, &id))
            .await?
    }
    pub async fn preview_costing(
        &self,
        id: &str,
        correction: Option<gfp_estimate_core::session::costing::PriceCorrection>,
    ) -> anyhow::Result<gfp_case_store::costing::PreviewState> {
        let root = self
            .case_root
            .clone()
            .ok_or_else(|| anyhow!("金額依存には案件フォルダが必要です"))?;
        let path = self.path.clone();
        let id = id.to_owned();
        tokio::task::spawn_blocking(move || {
            gfp_case_store::costing::preview(&root, &path, &id, correction)
        })
        .await?
    }
    pub async fn record_costing(
        &self,
        request: gfp_estimate_core::update::UpdateRequest,
    ) -> anyhow::Result<gfp_case_store::confirmations::Receipt> {
        let root = self
            .case_root
            .clone()
            .ok_or_else(|| anyhow!("金額依存には案件フォルダが必要です"))?;
        let path = self.path.clone();
        let docs = self
            .docs_dir
            .clone()
            .unwrap_or_else(|| path.parent().unwrap().join("docs"));
        tokio::task::spawn_blocking(move || {
            let case = super::case_sources::CaseSources::new(root.clone());
            gfp_case_store::costing::execute(&root, &path, &request, |value| {
                let doc: SessionDocument = serde_json::from_value(value.clone())?;
                let temp = super::originals::snapshot_original(Some(&case), &docs, &doc)?;
                Ok(std::fs::File::open(temp.as_ref())?)
            })
        })
        .await?
    }

    /// 既存操作も同じCaseFile排他・遷移検査・履歴を通す。
    async fn mutate<F>(&self, session_id: &str, f: F) -> anyhow::Result<u64>
    where
        F: FnOnce(&mut EstimateSession) -> anyhow::Result<()> + Send + 'static,
    {
        let id = session_id.to_string();
        self.with_write(move |all| {
            let session = all.get_mut(&id).ok_or_else(|| {
                anyhow!("session not found: {id} — ListSessions で有効な id を確認してください")
            })?;
            f(session)?;
            session.revision = session
                .revision
                .checked_add(1)
                .ok_or_else(|| anyhow!("積算案の版番号を増分できません"))?;
            session.updated_at = Utc::now();
            Ok(session.revision)
        })
        .await
    }

    pub async fn add_item(&self, session_id: &str, mut item: SessionItem) -> anyhow::Result<u64> {
        self.mutate(session_id, |s| {
            if let Some(basis) = &item.price_basis {
                basis.validate()?;
            }
            item.normalize_confidence();
            // 桁の検証 (overflow → panic → MCP 無応答の再発防止)
            super::model::validate_item_numbers(item.quantity, item.unit_price, item.base_price)?;
            // 出典 (S3 後続) はセッションの資料を指していなければならない (嘘の出典を書き込まない)
            for r in &item.sources {
                r.validate(s)?;
            }
            s.items.push(item);
            recompute_derived_flags(s); // 明細変化 → 坪単価・工事種別チェックリストを再計算
            Ok(())
        })
        .await
    }

    pub async fn update_item(
        &self,
        session_id: &str,
        item_id: &str,
        patch: &serde_json::Value,
    ) -> anyhow::Result<u64> {
        let item_id = item_id.to_string();
        let patch = patch.clone();
        self.mutate(session_id, move |s| {
            let idx = s
                .items
                .iter()
                .position(|i| i.id == item_id)
                .ok_or_else(|| {
                    anyhow!(
                        "item not found: {item_id} — GetSession で有効な item id を確認してください"
                    )
                })?;
            // 写しに当ててから検証し、通ったら差し替える (sources の資料 id が無い等で途中まで
            // 変わった行を残さない)
            let mut item = s.items[idx].clone();
            apply_patch(&mut item, &patch)?;
            // 検証は patch が sources を持つときだけ — 元から持っていた出典 (手で編集されたファイル等で
            // 資料 id が無い) を理由に、無関係な単価の patch まで落とさない (レビュー指摘)
            if patch.get("sources").is_some() {
                for r in &item.sources {
                    r.validate(s)?;
                }
            }
            s.items[idx] = item;
            recompute_derived_flags(s); // 明細変化 → 坪単価・工事種別チェックリストを再計算
            Ok(())
        })
        .await
    }

    pub async fn delete_item(&self, session_id: &str, item_id: &str) -> anyhow::Result<u64> {
        let item_id = item_id.to_string();
        self.mutate(session_id, move |s| {
            let before = s.items.len();
            s.items.retain(|i| i.id != item_id);
            if s.items.len() == before {
                bail!("item not found: {item_id} — GetSession で有効な item id を確認してください");
            }
            recompute_derived_flags(s); // 明細変化 → 坪単価・工事種別チェックリストを再計算
            Ok(())
        })
        .await
    }

    /// 既存案件に資料を1枚追加する。主図面を再計算し revision を進める。
    /// `initial_estimate` (明細 + クロスチェック検出) を渡すと、まだ明細が無い
    /// 案件 (空案件への初回資料) に限り初期積算として取り込む。
    /// 既に明細がある案件では捨てる (編集を潰さない)。
    pub async fn add_document(
        &self,
        session_id: &str,
        doc: SessionDocument,
        initial_estimate: Option<(Vec<SessionItem>, Vec<CrossCheckFlag>)>,
    ) -> anyhow::Result<u64> {
        self.add_document_with_pin(session_id, doc, initial_estimate, None)
            .await
    }

    /// [`Self::add_document`] + pin の付け替え (L-3 = R3)。`snapshot_id` が Some なら、
    /// セッションの `snapshot_id` をそれに**更新**する — pin は「最後に案件フォルダの PDF を束ねた
    /// ときの受領セット」を指す。None なら既存の pin を保つ (REST / base64 / 案件外 / 台帳に無い PDF)。
    pub async fn add_document_with_pin(
        &self,
        session_id: &str,
        doc: SessionDocument,
        initial_estimate: Option<(Vec<SessionItem>, Vec<CrossCheckFlag>)>,
        snapshot_id: Option<String>,
    ) -> anyhow::Result<u64> {
        self.mutate(session_id, move |s| {
            s.documents.push(doc);
            recompute_primary(&mut s.documents);
            if let Some((items, flags)) = initial_estimate
                && s.items.is_empty()
            {
                s.items = items;
                s.flags = flags;
            }
            if let Some(pin) = snapshot_id {
                s.snapshot_id = Some(pin);
            }
            recompute_derived_flags(s); // 資料構成の変化 → 資料カバレッジ (I4) を再計算
            Ok(())
        })
        .await
    }

    /// セッションを丸ごと削除する (B-10)。戻りは**消したセッション**で、呼び出し側が
    /// 「何を消したか」(案件名・明細数・合計) を報告できる。
    ///
    /// 切り分け用に作った空セッションが溜まって掃除できない、という実運用の詰まりが動機
    /// (答え合わせ #1 の B-10)。**破壊的で元に戻せない**ので、MCP 側は `confirm` の二段構えにする。
    /// `expected_revision` を渡すと、**プレビュー時から変わっていたら削除しない**。
    /// confirm の 2 段は別トランザクション (別 tool 呼び出し) なので、その間に別プロセスが
    /// `AddItem` できる — 「明細 0 件」と見せて了承を得たセッションを 28 行入った状態で消す、
    /// という取り違えを止める (`revision` は model.rs が「LLM の confirm に使う」と定めている値。
    /// レビュー指摘)。
    pub async fn delete_session(
        &self,
        session_id: &str,
        expected_revision: Option<u64>,
    ) -> anyhow::Result<EstimateSession> {
        let id = session_id.to_string();
        self.with_write(move |all| {
            let found = all.get(&id).ok_or_else(|| {
                anyhow!("session not found: {id} — ListSessions で有効な id を確認してください")
            })?;
            if let Some(expected) = expected_revision
                && found.revision != expected
            {
                bail!(
                    "セッションが変更されています (revision {expected} → {})。削除を中止しました — \
                     DeleteSession を confirm 無しでやり直し、今の中身を確認してください",
                    found.revision
                );
            }
            Ok(all.remove(&id).expect("直前に get で存在を確かめている"))
        })
        .await
    }

    /// 案件から資料を1枚削除する。主図面を再計算し revision を進める。
    /// 明細 (items) は触らない (= 人が保証した積算を勝手に壊さない)。
    ///
    /// ⚠ **刈られた出典 (`sources`) は復元できない** — 資料 id は束ねるたびに新規発番されるので、
    /// 同じ PDF を束ね直しても元の doc_id には戻らない。呼び出し側が「何が失われたか」を言えるよう、
    /// 刈った出典数と影響した明細数を [`RemovedDocument`] で返す (レビュー指摘)。
    pub async fn remove_document(
        &self,
        session_id: &str,
        doc_id: &str,
    ) -> anyhow::Result<RemovedDocument> {
        let doc_id = doc_id.to_string();
        let pruned = Arc::new(std::sync::Mutex::new((0usize, 0usize, 0usize)));
        let sink = Arc::clone(&pruned);
        let revision = self
            .mutate(session_id, move |s| {
                let before = s.documents.len();
                s.documents.retain(|d| d.id != doc_id);
                if s.documents.len() == before {
                    bail!(
                        "document not found: {doc_id} — GetSession の documents で有効な id を確認してください"
                    );
                }
                // 消えた資料を指す出典 (S3.1) も刈る — 残すと以後の UpdateItem が検証で落ちる
                let (mut sources, mut items) = (0usize, 0usize);
                for it in &mut s.items {
                    let n = it.sources.len();
                    it.sources.retain(|r| r.document_id != doc_id);
                    if it.sources.len() < n {
                        sources += n - it.sources.len();
                        items += 1;
                    }
                }
                let affected = s.reconciliation.iter().filter(|e| e.references_document(&doc_id)).count();
                *sink.lock().expect("poisoned") = (sources, items, affected);
                recompute_primary(&mut s.documents);
                recompute_derived_flags(s); // 資料構成の変化 → 資料カバレッジ (I4) を再計算
                Ok(())
            })
            .await?;
        let (pruned_sources, affected_items, affected_reconciliation) =
            *pruned.lock().expect("poisoned");
        Ok(RemovedDocument {
            revision,
            pruned_sources,
            affected_items,
            affected_reconciliation,
        })
    }

    /// 資料の抽出 digest (extract JSON) の数値フィールドを人が補正する。
    ///
    /// ラスタ図面の幾何抽出バグで floor_area_m2 等が異常値 (例: 1.44e74) になった document を
    /// MCP から直す口。主図面 (床面積最大) と坪単価 flag を再計算するので、
    /// 「明細は健全なのに坪単価 critical が永久に灯る」誤検出が解消する。
    /// 明細 (items) は触らない。
    pub async fn update_document(
        &self,
        session_id: &str,
        doc_id: &str,
        patch: &serde_json::Value,
    ) -> anyhow::Result<u64> {
        let doc_id = doc_id.to_string();
        let patch = patch.clone();
        self.mutate(session_id, move |s| {
            {
                let doc = s
                    .documents
                    .iter_mut()
                    .find(|d| d.id == doc_id)
                    .ok_or_else(|| anyhow!("document not found: {doc_id} — GetSession の documents で有効な id を確認してください"))?;
                apply_document_patch(doc, &patch)?;
            }
            recompute_primary(&mut s.documents); // 床面積が変われば主図面も変わりうる
            recompute_derived_flags(s); // 床面積変化 → 坪単価 flag 再計算 (誤 critical 解消)
            // 人が floor_area_m2 を確定したら bbox 推定の warn (extraction_source) は役目を終える
            if patch.get("floor_area_m2").is_some() {
                s.flags.retain(|f| f.check != "extraction_source");
            }
            Ok(())
        })
        .await
    }

    /// セッション自体の属性を補正する (B-4、v4)。許可キーは [`SESSION_PATCH_KEYS`]。
    /// `use_type` / `structure` に null を渡すと明示を消して案件名からの推定に戻る。
    /// 用途・構造が変わると用途プリセット / チェックリスト / 坪単価レンジが引き直される。
    pub async fn update_session(
        &self,
        session_id: &str,
        patch: &serde_json::Value,
    ) -> anyhow::Result<u64> {
        let patch = patch.clone();
        self.mutate(session_id, move |s| {
            apply_session_patch(s, &patch)?;
            recompute_derived_flags(s);
            Ok(())
        })
        .await
    }
}

fn case_file(path: &Path, root: Option<&Path>) -> gfp_case_store::store::CaseFile {
    let file = gfp_case_store::store::CaseFile::new(path, gfp_case_store::codec::Kind::Sessions);
    match root {
        Some(root) => file.scoped(root),
        None => file,
    }
}

fn load(path: &Path, _may_quarantine: bool, root: Option<&Path>) -> anyhow::Result<Sessions> {
    let Some(raw) = case_file(path, root)
        .read()
        .map_err(|e| anyhow!("積算正本の形が読めない: {e}"))?
    else {
        return Ok(Sessions::new());
    };
    let mut sessions: Sessions =
        gfp_estimate_core::storage::decode_sessions(&raw).map_err(anyhow::Error::msg)?;
    // 導出値は読取結果へ投影し、正本を読んだだけでは書き換えない。
    for session in sessions.values_mut() {
        recompute_derived_flags(session);
    }
    Ok(sessions)
}

fn open_load(path: &Path, _has_lock: bool, root: Option<&Path>) -> anyhow::Result<Sessions> {
    load(path, false, root)
}

/// lock ファイルの置き場 = `lock_dir` (app support の `locks/`) か OS temp dir。名前は store の
/// 絶対パスの sha256 (先頭 16 桁)。
///
/// 同じ store を開く 2 プロセスが同じ lock に揃うよう、親ディレクトリを canonicalize してから
/// ハッシュする (symlink / `..` 違いで別 lock にならない)。案件フォルダには置かない
/// (Box に同期される GFP の都合のファイルを増やさない)。
fn lock_path_for(store: &Path, lock_dir: Option<&Path>) -> PathBuf {
    let legacy = if store.extension().is_some_and(|e| e == "kdl") {
        store.with_extension("json")
    } else {
        store.to_path_buf()
    };
    let store = legacy.as_path();
    let canon = store
        .parent()
        .and_then(|p| p.canonicalize().ok())
        .map(|p| p.join(store.file_name().unwrap_or_default()))
        .unwrap_or_else(|| store.to_path_buf());
    let digest = hex::encode(Sha256::digest(canon.to_string_lossy().as_bytes()));
    let dir = lock_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir);
    dir.join(format!("gfp-estimate-{}.lock", &digest[..16]))
}

const PATCH_KEYS: &str = "name, spec, category, quantity, unit, unit_price, base_price, note, confidence, quantity_confidence, price_basis, sources";

fn apply_patch(item: &mut SessionItem, patch: &serde_json::Value) -> anyhow::Result<()> {
    let obj = patch
        .as_object()
        .ok_or_else(|| anyhow!("patch must be a JSON object — 許可キー: {PATCH_KEYS}"))?;
    if obj.is_empty() {
        bail!("patch is empty — 許可キー: {PATCH_KEYS}");
    }
    let old_quantity_confidence = item.quantity_confidence();
    let split = item.quantity_confidence.is_some()
        || item.price_basis.is_some()
        || obj.contains_key("quantity_confidence")
        || obj.contains_key("price_basis");
    if split {
        item.quantity_confidence = Some(old_quantity_confidence);
        if ["unit_price", "base_price", "unit", "spec"]
            .iter()
            .any(|k| obj.contains_key(*k))
            && !obj.contains_key("price_basis")
        {
            item.price_basis = None;
        }
        if ["quantity", "unit", "spec"]
            .iter()
            .any(|k| obj.contains_key(*k))
            && !obj.contains_key("quantity_confidence")
        {
            item.quantity_confidence = Some(super::model::ItemConfidence::Assumed);
        }
    }
    for (key, value) in obj {
        match key.as_str() {
            "quantity_confidence" => {
                item.quantity_confidence = Some(serde_json::from_value(value.clone())?);
            }
            "price_basis" => {
                item.price_basis = serde_json::from_value(value.clone())?;
            }
            "name" => item.name = require_string(value, key)?,
            "spec" => item.spec = require_string(value, key)?,
            "category" => item.category = require_string(value, key)?,
            "unit" => item.unit = require_string(value, key)?,
            "note" => item.note = require_string(value, key)?,
            "quantity" => {
                item.quantity = value
                    .as_f64()
                    .ok_or_else(|| anyhow!("quantity must be a number"))?
            }
            "unit_price" => {
                item.unit_price = value
                    .as_i64()
                    .ok_or_else(|| anyhow!("unit_price must be an integer (円)"))?
            }
            // null で基本料を外せる (誤って付けた基本料を消す導線)。0 も None に畳んで
            // 「基本料なし」の表現を 1 つに保つ (CSV の空欄・JSON の欠落と一致させる)
            "base_price" => {
                item.base_price = match value {
                    serde_json::Value::Null => None,
                    v => match v.as_i64() {
                        Some(0) => None,
                        Some(n) => Some(n),
                        None => bail!("base_price must be an integer (円) or null"),
                    },
                }
            }
            // 確度 (I3)。図面で裏が取れた行を confirmed に上げる / 仮置きを placeholder に落とす
            "confidence" => {
                item.confidence = serde_json::from_value(value.clone()).map_err(|_| {
                    anyhow!("confidence must be one of: confirmed, assumed, placeholder")
                })?
            }
            // 出典 (S3 後続)。配列で**丸ごと置換**、null / [] で消す (部分更新はしない — 先頭が主出典の
            // 順序を持つ配列なので、足す / 消すは呼ぶ側が全体を渡す方が誤りが少ない)。資料 id の存在は
            // セッションを知る呼び出し側 (`update_item`) が検証する
            "sources" => {
                item.sources = match value {
                    serde_json::Value::Null => Vec::new(),
                    v => serde_json::from_value(v.clone()).map_err(|e| {
                        anyhow!(
                            "sources must be an array of {{document_id, page, drawing_no?, region?{{x0,y0,x1,y1}}, note?}} (RenderRegion / ExtractTable の source_ref をそのまま): {e}"
                        )
                    })?,
                }
            }
            other => bail!("unknown patch key '{other}' — 許可キー: {PATCH_KEYS}"),
        }
    }
    if let Some(basis) = &item.price_basis {
        basis.validate()?;
    }
    item.normalize_confidence();
    // 桁の検証 (patch 適用後の値で。overflow → panic → MCP 無応答の再発防止)
    super::model::validate_item_numbers(item.quantity, item.unit_price, item.base_price)?;
    Ok(())
}

fn require_string(value: &serde_json::Value, key: &str) -> anyhow::Result<String> {
    value
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| anyhow!("'{key}' must be a string"))
}

/// UpdateDocument で補正できる幾何フィールド (すべて数値)。抽出 digest の一部。
const DOC_PATCH_KEYS: &str = "floor_area_m2, width_mm, depth_mm, height_mm";

/// 資料の extract JSON に幾何フィールドの補正をマージする。
/// 許可キーは数値の幾何フィールドのみ (誤って digest を壊さないよう限定)。
fn apply_document_patch(
    doc: &mut SessionDocument,
    patch: &serde_json::Value,
) -> anyhow::Result<()> {
    let obj = patch
        .as_object()
        .ok_or_else(|| anyhow!("patch must be a JSON object — 許可キー: {DOC_PATCH_KEYS}"))?;
    if obj.is_empty() {
        bail!("patch is empty — 許可キー: {DOC_PATCH_KEYS}");
    }
    // extract が object でない旧データは object に作り直してからマージする
    let extract = doc
        .extract
        .as_object_mut()
        .ok_or_else(|| anyhow!("document の extract が JSON object ではありません"))?;
    for (key, value) in obj {
        match key.as_str() {
            "floor_area_m2" | "width_mm" | "depth_mm" | "height_mm" => {
                let n = value
                    .as_f64()
                    .ok_or_else(|| anyhow!("'{key}' must be a number"))?;
                if !n.is_finite() {
                    bail!("'{key}' must be a finite number");
                }
                extract.insert(
                    key.clone(),
                    serde_json::Number::from_f64(n)
                        .map(serde_json::Value::Number)
                        .ok_or_else(|| anyhow!("'{key}' is not representable"))?,
                );
            }
            other => bail!("unknown patch key '{other}' — 許可キー: {DOC_PATCH_KEYS}"),
        }
    }
    Ok(())
}

/// `UpdateSession` の許可キー (B-4)。
const SESSION_PATCH_KEYS: &str = "project_name, use_type, structure, reconciliation";

/// セッション属性の patch を検証して適用する (store の書き込み経路の唯一の入口)。
/// - `project_name`: 空でない文字列
/// - `use_type`: `BuildingUse` の英語名 (factory / warehouse / commercial / retail / office / residence /
///   medical) か null (明示を消す)
/// - `structure`: `StructureType` の英語名 (steel / rc / wood) か null
/// - `reconciliation`: expected_revision付きの一件の編集 (design 18)
fn apply_session_patch(s: &mut EstimateSession, patch: &serde_json::Value) -> anyhow::Result<()> {
    let obj = patch
        .as_object()
        .ok_or_else(|| anyhow!("patch must be a JSON object — 許可キー: {SESSION_PATCH_KEYS}"))?;
    if obj.is_empty() {
        bail!("patch is empty — 許可キー: {SESSION_PATCH_KEYS}");
    }
    // 許容値の一覧はエラー文に出す (LLM がその場で直せるように)
    let use_names = || {
        crate::estimate::BuildingUse::ALL
            .map(crate::estimate::BuildingUse::json_name)
            .join(" / ")
    };
    let structure_names = || {
        crate::estimate::StructureType::ALL
            .map(crate::estimate::StructureType::json_name)
            .join(" / ")
    };
    for (key, value) in obj {
        match key.as_str() {
            "reconciliation" => reconciliation::apply(s, value)?,
            "project_name" => {
                let name = value
                    .as_str()
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .ok_or_else(|| anyhow!("'project_name' must be a non-empty string"))?;
                s.project_name = name.to_string();
            }
            "use_type" => {
                s.use_type = if value.is_null() {
                    None
                } else {
                    Some(serde_json::from_value(value.clone()).map_err(|_| {
                        anyhow!(
                            "'use_type' must be one of {} (or null) — got {value}",
                            use_names()
                        )
                    })?)
                };
            }
            "structure" => {
                s.structure = if value.is_null() {
                    None
                } else {
                    Some(serde_json::from_value(value.clone()).map_err(|_| {
                        anyhow!(
                            "'structure' must be one of {} (or null) — got {value}",
                            structure_names()
                        )
                    })?)
                };
            }
            other => bail!("unknown patch key '{other}' — 許可キー: {SESSION_PATCH_KEYS}"),
        }
    }
    Ok(())
}

#[cfg(test)]
fn stored_path(path: &Path) -> PathBuf {
    if path.with_extension("kdl").is_file() {
        path.with_extension("kdl")
    } else {
        path.to_path_buf()
    }
}
#[cfg(test)]
fn read_stored_text(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(stored_path(path))
}
#[cfg(test)]
fn read_stored_value(path: &Path) -> serde_json::Value {
    case_file(path, None).read_value().unwrap().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::estimate_session::model::{ItemConfidence, ItemSource, SessionItem};
    use serde_json::json;
    use tempfile::tempdir;

    // 設計記録: 初回更新前の版と採用原本を保管する。
    #[tokio::test]
    async fn scoped_update_archives_baseline_and_pdf_without_touching_on_read() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let path = root.join("GFP/estimate/sessions.kdl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        gfp_case_store::store::CaseFile::new(
            root.join("GFP/project.kdl"),
            gfp_case_store::codec::Kind::Project,
        )
        .scoped(root)
        .save(&json!({"id":"project-test"}))
        .unwrap();
        let bytes = b"%PDF-1.4 adopted drawing";
        std::fs::write(root.join("drawing.pdf"), bytes).unwrap();
        let sha = hex::encode(Sha256::digest(bytes));
        let mut doc = sample_doc("drawing.pdf", 100.0);
        doc.sha256 = Some(sha.clone());
        doc.size = Some(bytes.len() as u64);
        doc.source_path = Some("drawing.pdf".into());
        // 既存案を履歴なしの旧schemaとして用意する。
        let legacy = EstimateSessionStore::open(path.clone()).await.unwrap();
        let session = seed(&legacy, "履歴検証", vec![doc], vec![sample_item()]).await;
        let before = std::fs::read(&path).unwrap();
        let store = EstimateSessionStore::open_scoped(path.clone(), None, Some(root.to_path_buf()))
            .await
            .unwrap();
        store.get(&session.id).await.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), before);
        store
            .update_session(&session.id, &json!({"project_name":"変更後"}))
            .await
            .unwrap();
        let saved = case_file(&path, Some(root)).read_value().unwrap().unwrap();
        assert!(
            saved["history"][&session.id].is_object(),
            "採用履歴への参照が正本に必要"
        );
        assert_eq!(
            std::fs::read(root.join(format!("GFP/estimate/source-versions/{sha}.pdf"))).unwrap(),
            bytes
        );
        assert_eq!(saved["sessions"][&session.id]["revision"], 2);
        std::fs::write(root.join("drawing.pdf"), b"revised original").unwrap();
        let case = super::super::case_sources::CaseSources::new(root.to_path_buf());
        let current = store.get(&session.id).await.unwrap();
        let archived = super::super::originals::snapshot_original(
            Some(&case),
            &root.join("GFP/estimate/docs"),
            &current.documents[0],
        )
        .expect("元PDF改訂後も保管済みの採用PDFを読める");
        assert_eq!(std::fs::read(archived.as_ref()).unwrap(), bytes);
    }

    #[tokio::test]
    async fn initial_archive_hash_mismatch_keeps_current_unchanged() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let path = root.join("GFP/estimate/sessions.kdl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        gfp_case_store::store::CaseFile::new(
            root.join("GFP/project.kdl"),
            gfp_case_store::codec::Kind::Project,
        )
        .scoped(root)
        .save(&json!({"id":"project-test"}))
        .unwrap();
        std::fs::write(root.join("drawing.pdf"), b"changed").unwrap();
        let mut doc = sample_doc("drawing.pdf", 100.0);
        doc.sha256 = Some(hex::encode(Sha256::digest(b"original")));
        doc.size = Some(8);
        doc.source_path = Some("drawing.pdf".into());
        let legacy = EstimateSessionStore::open(path.clone()).await.unwrap();
        let session = seed(&legacy, "原本照合", vec![doc], vec![]).await;
        let before = std::fs::read(&path).unwrap();
        let store = EstimateSessionStore::open_scoped(path.clone(), None, Some(root.to_path_buf()))
            .await
            .unwrap();
        assert!(
            store
                .update_session(&session.id, &json!({"project_name":"採用不可"}))
                .await
                .is_err(),
            "異なるPDFで履歴を採用してはいけない"
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[tokio::test]
    async fn concurrent_scoped_writers_keep_every_revision_and_reject_unscoped_updates() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let path = root.join("GFP/estimate/sessions.kdl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        gfp_case_store::store::CaseFile::new(
            root.join("GFP/project.kdl"),
            gfp_case_store::codec::Kind::Project,
        )
        .scoped(root)
        .save(&json!({"id":"p"}))
        .unwrap();
        let a = EstimateSessionStore::open_scoped(path.clone(), None, Some(root.into()))
            .await
            .unwrap();
        let b = EstimateSessionStore::open_scoped(path.clone(), None, Some(root.into()))
            .await
            .unwrap();
        let session = seed(&a, "並行更新", vec![], vec![]).await;
        let (one, two) = tokio::join!(
            a.add_item(&session.id, sample_item()),
            b.add_item(&session.id, sample_item())
        );
        let mut revisions = vec![one.unwrap(), two.unwrap()];
        revisions.sort();
        assert_eq!(revisions, [2, 3]);
        assert_eq!(a.get(&session.id).await.unwrap().items.len(), 2);
        let value = case_file(&path, Some(root)).read_value().unwrap().unwrap();
        let state = serde_json::from_value(value["history"][&session.id].clone()).unwrap();
        let archive = gfp_case_store::history::Archive::new(root, path.parent().unwrap()).unwrap();
        let versions = archive
            .versions(
                &state,
                &gfp_estimate_core::update::Target {
                    project_id: "p".into(),
                    session_id: session.id.clone(),
                },
            )
            .unwrap();
        assert_eq!(
            versions
                .iter()
                .map(|v| v.snapshot.session["revision"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            [3, 2, 1]
        );
        let unscoped = EstimateSessionStore::open(path.clone()).await.unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(
            unscoped
                .update_session(&session.id, &json!({"project_name":"禁止"}))
                .await
                .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    fn sample_item() -> SessionItem {
        SessionItem {
            quantity_decimal: None,
            id: uuid::Uuid::now_v7().to_string(),
            category: "直接仮設工事".into(),
            name: "水盛遣り方".into(),
            spec: String::new(),
            quantity: 100.0,
            unit: "㎡".into(),
            unit_price: 170,
            base_price: None,
            note: String::new(),
            confidence: ItemConfidence::Assumed,
            quantity_confidence: None,
            price_basis: None,
            source: ItemSource::UnitPriceDb,
            sources: Vec::new(),
        }
    }

    #[test]
    fn price_replacement_preserves_quantity_and_requires_fresh_basis() {
        let mut item = sample_item();
        apply_patch(
            &mut item,
            &json!({
                "quantity_confidence": "confirmed",
                "unit_price": 240,
                "price_basis": {"kind": "historical", "confidence": "assumed",
                    "source": "前案件", "version": "v1", "region": "群馬"}
            }),
        )
        .unwrap();
        assert_eq!(item.quantity, 100.0);
        assert_eq!(item.amount(), 24000);
        assert_eq!(item.confidence, ItemConfidence::Assumed);
        apply_patch(
            &mut item,
            &json!({"unit_price": 300,
                "price_basis": {"kind": "supplier", "confidence": "confirmed",
                    "source": "業者A回答", "version": "回答1"}
            }),
        )
        .unwrap();
        assert_eq!(item.quantity, 100.0);
        assert_eq!(item.confidence, ItemConfidence::Confirmed);
        apply_patch(&mut item, &json!({"unit_price": 400})).unwrap();
        assert_ne!(
            item.confidence,
            ItemConfidence::Confirmed,
            "単価だけ変更したら旧回答の確定を引き継がない"
        );
        assert!(serde_json::to_value(&item).unwrap()["price_basis"].is_null());
    }

    #[tokio::test]
    async fn adopted_price_round_trips_and_invalid_basis_is_atomic() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let store = EstimateSessionStore::open(path.clone()).await.unwrap();
        let it = sample_item();
        let id = it.id.clone();
        let session = seed(&store, "単価差し替え", vec![], vec![it]).await;
        let patch = json!({"quantity_confidence":"confirmed", "unit_price":250,
            "price_basis":{"kind":"historical", "confidence":"assumed", "source":"旧案件", "version":"見積1",
                "region":"群馬", "quoted_on":"2026-04-15", "scope":"材工", "original_quantity":50}});
        store.update_item(&session.id, &id, &patch).await.unwrap();
        let before = read_stored_text(&path).unwrap();
        for basis in [
            json!({"kind":"historical", "confidence":"confirmed", "source":"旧案件", "version":"v1"}),
            json!({"kind":"supplier", "confidence":"confirmed", "source":"", "version":"v1"}),
            json!({"kind":"supplier", "confidence":"confirmed", "source":"A", "version":"v1", "quoted_on":"2026-02-30"}),
        ] {
            assert!(
                store
                    .update_item(
                        &session.id,
                        &id,
                        &json!({"unit_price":999,"price_basis":basis})
                    )
                    .await
                    .is_err()
            );
            assert_eq!(read_stored_text(&path).unwrap(), before);
        }
        drop(store);
        let reopened = EstimateSessionStore::open(path).await.unwrap();
        let saved = reopened.get(&session.id).await.unwrap();
        assert_eq!(saved.items[0].amount(), 25000);
        assert_eq!(
            saved.items[0].quantity_confidence(),
            ItemConfidence::Confirmed
        );
        assert_eq!(
            saved.items[0].price_basis.as_ref().unwrap().version,
            "見積1"
        );
        assert_eq!(saved.items[0].confidence, ItemConfidence::Assumed);
    }

    #[tokio::test]
    async fn new_store_is_kdl_and_json_is_unsupported() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let store = EstimateSessionStore::open(path.clone()).await.unwrap();
        let session = seed(&store, "KDL案件", vec![], vec![sample_item()]).await;
        assert!(path.with_extension("kdl").is_file(), "新規の正本はKDL");
        assert_eq!(
            store.get(&session.id).await.unwrap().project_name,
            "KDL案件"
        );
        let other = dir.path().join("legacy.json");
        let raw = serde_json::json!({"version": 2, "sessions": {session.id.clone(): session}})
            .to_string();
        std::fs::write(&other, &raw).unwrap();
        let opened = EstimateSessionStore::open(other.clone()).await.unwrap();
        assert!(opened.list().await.is_empty());
        assert!(
            opened
                .last_read_error()
                .unwrap()
                .contains("KDL正本がありません")
        );
        assert!(
            opened
                .create("拒否する変更", vec![], vec![], vec![])
                .await
                .is_err()
        );
        assert_eq!(
            std::fs::read_to_string(&other).unwrap(),
            raw,
            "起動・読取・保存失敗で原本を変更しない"
        );
    }

    fn sample_doc(filename: &str, floor_area_m2: f64) -> SessionDocument {
        SessionDocument {
            id: uuid::Uuid::now_v7().to_string(),
            filename: filename.into(),
            extract: json!({ "floor_area_m2": floor_area_m2 }),
            is_primary: false,
            uploaded_at: Utc::now(),
            sha256: None,
            size: None,
            content_type: None,
            source_path: None,
        }
    }

    /// 抽出 source 由来の flag (= 導出 flag の再計算で温存される側)。
    /// tsubo_rate / category_checklist / document_coverage は
    /// `recompute_derived_flags` が状態から引き直すので、渡した値は残らない。
    fn sample_flag() -> CrossCheckFlag {
        CrossCheckFlag {
            check: "area_consistency".into(),
            severity: crate::estimate::FlagSeverity::Warn,
            message: "建築面積が延床を上回る".into(),
            field: None,
            suggest_confidence: None,
        }
    }

    /// 指定 check の flag 件数
    fn count_check(session: &EstimateSession, check: &str) -> usize {
        session.flags.iter().filter(|f| f.check == check).count()
    }

    /// create のテスト用ショートハンド (flags なしの典型ケース)。
    /// create の API が伸びたときの既存テストへの波及をここ1箇所で吸収する。
    async fn seed(
        store: &EstimateSessionStore,
        name: &str,
        docs: Vec<SessionDocument>,
        items: Vec<SessionItem>,
    ) -> EstimateSession {
        store.create(name, docs, items, vec![]).await.unwrap()
    }

    #[tokio::test]
    async fn create_get_roundtrip_and_persistence() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let store = EstimateSessionStore::open(path.clone()).await.unwrap();

        let s = store
            .create(
                "テスト案件",
                vec![sample_doc("建築図.pdf", 100.0)],
                vec![sample_item()],
                vec![sample_flag()],
            )
            .await
            .unwrap();
        assert_eq!(s.revision, 1);
        // create 時に主図面が確定する
        assert!(s.documents[0].is_primary);

        // 再オープンして永続化確認 (flags も JSON roundtrip で残る)
        let reopened = EstimateSessionStore::open(path).await.unwrap();
        let got = reopened.get(&s.id).await.unwrap();
        assert_eq!(got.project_name, "テスト案件");
        assert_eq!(got.items.len(), 1);
        assert_eq!(got.documents.len(), 1);
        assert_eq!(
            count_check(&got, "area_consistency"),
            1,
            "source 由来 flag は温存 + 永続化"
        );
        // create が導出 flag を引き直す (B8: 必須工事種別の欠落)
        assert!(
            count_check(&got, "category_checklist") > 0,
            "工事種別チェックリストが走る"
        );
        assert_eq!(reopened.list().await.len(), 1);
    }

    /// §8-3: 同じ `sessions.json` を 2 プロセス (= 2 store) が開いても、相手が作ったセッションは
    /// 消えない。以前はメモリ上の全件を書き戻していたので、A が UpdateItem した瞬間に B の
    /// セッションがレコードごと消えた。ファイルが真値なので、B の作ったものは A からも見える。
    #[tokio::test]
    async fn two_stores_on_one_file_keep_each_others_sessions() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let a = EstimateSessionStore::open(path.clone()).await.unwrap();
        let b = EstimateSessionStore::open(path.clone()).await.unwrap();

        let sa = seed(&a, "A の案件", vec![], vec![sample_item()]).await;
        let sb = seed(&b, "B の案件", vec![], vec![]).await;
        // A が明細を触る → 以前ならここで B の案件が消えた
        a.add_item(&sa.id, sample_item()).await.unwrap();
        assert_eq!(b.list().await.len(), 2, "B から両方見える");
        assert!(a.get(&sb.id).await.is_some(), "A からも B の案件が見える");
        // B が自分の案件を触っても A の明細 2 行は残る
        b.add_item(&sb.id, sample_item()).await.unwrap();
        assert_eq!(a.get(&sa.id).await.unwrap().items.len(), 2);

        let reopened = EstimateSessionStore::open(path).await.unwrap();
        assert_eq!(reopened.list().await.len(), 2, "ファイルにも両方ある");
    }

    /// 起動・読取は壊れた正本を変えず、書込も拒否する。
    #[tokio::test]
    async fn corrupt_file_is_preserved_and_writes_are_refused() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let raw = "gfp-sessions version=1 {";
        let path = path.with_extension("kdl");
        std::fs::write(&path, raw).unwrap();
        let store = EstimateSessionStore::open(path.clone()).await.unwrap();
        assert!(store.list().await.is_empty());
        assert!(store.last_read_error().is_some());
        assert!(store.create("新規", vec![], vec![], vec![]).await.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    /// lock は store ごとに一意で、案件フォルダ (store の隣) には置かない。
    #[test]
    fn lock_path_is_per_store_and_outside_the_case_folder() {
        let dir = tempdir().unwrap();
        let a = lock_path_for(&dir.path().join("estimate/sessions.json"), None);
        let b = lock_path_for(&dir.path().join("other/sessions.json"), None);
        assert_ne!(a, b, "store が違えば lock も違う");
        assert_eq!(
            a,
            lock_path_for(&dir.path().join("estimate/sessions.json"), None),
            "同じ store は同じ lock"
        );
        assert!(
            a.starts_with(std::env::temp_dir()),
            "lock_dir 無しは temp dir: {}",
            a.display()
        );
        assert!(!a.starts_with(dir.path()), "案件フォルダには置かない");
        // stdio は app support の locks/ (起動元で変わる $TMPDIR に依存しない)。名前は store で決まる
        let locks = dir.path().join("support/locks");
        let c = lock_path_for(&dir.path().join("estimate/sessions.json"), Some(&locks));
        assert!(c.starts_with(&locks), "{}", c.display());
        assert_eq!(c.file_name(), a.file_name(), "置き場だけ違う");
    }

    /// KDLの構造がモデルと違う場合も退避・上書きをせず、読みは空、書きはErrで守る。
    #[tokio::test]
    async fn schema_mismatch_is_not_quarantined_and_writes_are_refused() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let foreign = r#"{"s1": {"id": "s1", "project_name": "未来版", "revision": 1, "items": [], "created_at": "2026-09-03T00:00:00Z", "updated_at": "2026-09-03T00:00:00Z", "flags": [{"check": "x", "severity": "fatal", "message": ""}]}}"#;
        let foreign = gfp_case_store::codec::encode(
            gfp_case_store::codec::Kind::Sessions,
            &serde_json::from_str(foreign).unwrap(),
        )
        .unwrap();
        std::fs::write(path.with_extension("kdl"), &foreign).unwrap();

        let store = EstimateSessionStore::open(path.clone()).await.unwrap();
        assert!(store.list().await.is_empty(), "読みは空 (落とさない)");
        let err = store
            .create("新規", vec![], vec![], vec![])
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("形が読めない"), "{err}");
        assert_eq!(read_stored_text(&path).unwrap(), foreign, "ファイルは無傷");
        assert!(
            !std::fs::read_dir(dir.path())
                .unwrap()
                .filter_map(|e| e.ok())
                .any(|e| e.file_name().to_string_lossy().contains("corrupt")),
            "退避しない"
        );
    }

    /// **契約テスト（S2）**: gfp-app `phases.rs` が読む fixture（`sample/fixtures/gfp-sessions/`）は、
    /// この store が書く v2 の形そのもの。片方の schema を変えたら fixture と両テストを直す。
    #[tokio::test]
    async fn contract_fixture_is_readable_by_this_store() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../sample/fixtures/gfp-sessions/sessions.json");
        let dir = tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        std::fs::copy(&fixture, &path).unwrap();
        let fixture_value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::write(
            path.with_extension("kdl"),
            gfp_case_store::codec::encode(gfp_case_store::codec::Kind::Sessions, &fixture_value)
                .unwrap(),
        )
        .unwrap();
        let store = EstimateSessionStore::open(path).await.unwrap();
        let list = store.list().await;
        assert_eq!(list.len(), 1);
        let s = store.get(&list[0].id).await.unwrap();
        assert_eq!((s.revision, s.items.len(), s.documents.len()), (3, 2, 1));
        // S3: gfp-app `estimate.rs` は金額を自前で出す（`amount()` の 2 実装目）。両 crate がこの 2 つの数で
        // 同じ規則（基本料 + 数量 × 単価の四捨五入）を固定する — どちらかが変わったら fixture と両テストを直す
        assert_eq!(
            (s.items[0].amount(), s.items[1].amount()),
            (236_587, 320_089),
            "1391.69 × 170 = 236,587.3 / 1391.69 × 230 = 320,088.7"
        );
        assert_eq!(
            s.snapshot_id.as_deref(),
            Some("01992a3c-0000-7000-8000-000000000002")
        );
        assert_eq!(
            s.items
                .iter()
                .filter(|i| i.confidence.needs_confirmation())
                .count(),
            1,
            "要確定 1 行 (gfp-app の pending_confirmations と同じ規則)"
        );
        assert_eq!(
            s.documents[0].source_path.as_deref(),
            Some("01_意匠図/A-01 配置図.pdf")
        );
        // S3 後続 (v3): 出典の構造化。gfp-app `estimate.rs` も同じ fixture から同じ値を読む
        let src = &s.items[0].sources;
        assert_eq!(src.len(), 1);
        assert_eq!(src[0].document_id, s.documents[0].id);
        assert_eq!(
            (src[0].page, src[0].drawing_no.as_deref()),
            (1, Some("A-01"))
        );
        assert_eq!(
            src[0].region.map(|r| (r.x0, r.y0, r.x1, r.y1)),
            Some((0.6, 0.65, 1.0, 1.0))
        );
        assert_eq!(src[0].label(&s), "A-01 p1");
        assert!(
            s.items[1].sources.is_empty(),
            "出典なしの行は空 (JSON では省略)"
        );
        // B-4 (v4): 用途・構造の明示。gfp-app は読まずに素通りする (部分集合の serde) — 両 crate が同じ
        // fixture を読めることがこの契約
        assert_eq!(
            (s.use_type, s.structure),
            (
                Some(crate::estimate::BuildingUse::Factory),
                Some(crate::estimate::StructureType::Steel)
            )
        );
        assert!(!s.resolved_use().1, "明示されているので推定ではない");
        let raw = std::fs::read_to_string(fixture.with_file_name("deliveries.jsonl")).unwrap();
        let rec: crate::delivery::DeliveryRecord =
            serde_json::from_str(raw.lines().next().unwrap()).unwrap();
        assert_eq!(rec.path.as_deref(), Some("GFP/見積_20260904.csv"));
        assert_eq!(rec.revision, Some(2));
        assert_eq!(rec.session_id, s.id);
    }

    /// L-6: 書いたファイルは `{"version": N, "sessions": {…}}`。開き直しても読める。
    #[tokio::test]
    async fn saved_file_has_version_wrapper() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let store = EstimateSessionStore::open(path.clone()).await.unwrap();
        let s = seed(&store, "案件", vec![], vec![]).await;
        let v: serde_json::Value = read_stored_value(&path);
        assert_eq!(v["version"], SESSIONS_VERSION);
        assert_eq!(v["sessions"][&s.id]["project_name"], "案件");
        assert_eq!(v.as_object().unwrap().len(), 2, "version と sessions だけ");
        let reopened = EstimateSessionStore::open(path).await.unwrap();
        assert_eq!(reopened.list().await.len(), 1);
    }

    /// v1は起動・読取ではそのまま。実際の更新時に現行schemaへ揃える。
    #[tokio::test]
    async fn kdl_schema_v1_reads_without_rewrite_then_updates_schema_on_write() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let seed_path = dir.path().join("seed.json");
        let seed_store = EstimateSessionStore::open(seed_path.clone()).await.unwrap();
        let session = seed(&seed_store, "旧版が書いた案件", vec![], vec![]).await;
        let bare =
            serde_json::to_string_pretty(&read_stored_value(&seed_path)["sessions"]).unwrap();
        std::fs::write(&path, &bare).unwrap();
        let fixture_value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::write(
            path.with_extension("kdl"),
            gfp_case_store::codec::encode(gfp_case_store::codec::Kind::Sessions, &fixture_value)
                .unwrap(),
        )
        .unwrap();
        let before = read_stored_text(&path).unwrap();
        let store = EstimateSessionStore::open(path.clone()).await.unwrap();
        assert_eq!(store.list().await.len(), 1);
        assert!(store.get(&session.id).await.is_some());
        assert_eq!(read_stored_text(&path).unwrap(), before);
        store.add_item(&session.id, sample_item()).await.unwrap();
        let value = read_stored_value(&path);
        assert_eq!(value["version"], SESSIONS_VERSION);
        assert_eq!(
            value["sessions"][&session.id]["items"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }

    /// L-6: 守りたい当のキー (pin と source_path) が v1 → v2 の移行を越えて残る。
    #[tokio::test]
    async fn kdl_schema_v1_with_pin_keeps_snapshot_id_and_source_path_after_update() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let seed_path = dir.path().join("seed.json");
        let store = EstimateSessionStore::open(seed_path.clone()).await.unwrap();
        let mut doc = sample_doc("A-01.pdf", 100.0);
        doc.source_path = Some("01_意匠図/A-01.pdf".into());
        doc.sha256 = Some("a".repeat(64));
        let s = store
            .create_full(
                "案件",
                vec![doc],
                vec![],
                vec![],
                Some("snap-1".into()),
                BuildingAttrs::default(),
            )
            .await
            .unwrap();
        let v: serde_json::Value = read_stored_value(&seed_path);
        std::fs::write(&path, serde_json::to_string_pretty(&v["sessions"]).unwrap()).unwrap();
        let fixture_value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::write(
            path.with_extension("kdl"),
            gfp_case_store::codec::encode(gfp_case_store::codec::Kind::Sessions, &fixture_value)
                .unwrap(),
        )
        .unwrap();
        let store = EstimateSessionStore::open(path.clone()).await.unwrap();
        let got = store.get(&s.id).await.unwrap();
        assert_eq!(got.snapshot_id.as_deref(), Some("snap-1"));
        assert_eq!(
            got.documents[0].source_path.as_deref(),
            Some("01_意匠図/A-01.pdf")
        );
        let raw = read_stored_text(&path).unwrap();
        assert!(
            raw.starts_with("gfp-sessions version=1")
                && raw.contains("snap-1")
                && raw.contains("source_path")
        );
    }

    /// L-6: v2 の形は裸の map としては読めない = L-3〜L-5 の旧版は「形が読めない」で止まる (docs の機械化)。
    #[test]
    fn v2_wrapper_is_not_readable_as_bare_map() {
        let v2 = r#"{"version": 2, "sessions": {}}"#;
        assert!(serde_json::from_str::<Sessions>(v2).is_err());
    }

    /// L-6: 変な形 (version が文字列 / sessions 欠落 / sessions が文字列 / 配列) は退避も上書きもしない。
    /// 明示変換したv1の空mapも読め、読取で書き換えない。
    #[tokio::test]
    async fn odd_shapes_are_refused_without_quarantine() {
        for odd in [
            r#"{"version": "2", "sessions": {}}"#,
            r#"{"version": 2}"#,
            r#"{"version": 2, "sessions": "x"}"#,
            r#"{"version": 2, "sessions": []}"#,
        ] {
            let dir = tempdir().unwrap();
            let path = dir.path().join("sessions.kdl");
            let odd = gfp_case_store::codec::encode(
                gfp_case_store::codec::Kind::Sessions,
                &serde_json::from_str(odd).unwrap(),
            )
            .unwrap();
            std::fs::write(&path, &odd).unwrap();
            let store = EstimateSessionStore::open(path.clone()).await.unwrap();
            assert!(store.list().await.is_empty(), "{odd}");
            let err = store
                .create("新規", vec![], vec![], vec![])
                .await
                .unwrap_err()
                .to_string();
            assert!(err.contains("形が読めない"), "{odd}: {err}");
            assert_eq!(read_stored_text(&path).unwrap(), odd, "{odd}: 無傷");
            assert!(
                !std::fs::read_dir(dir.path())
                    .unwrap()
                    .filter_map(|e| e.ok())
                    .any(|e| e.file_name().to_string_lossy().contains("corrupt")),
                "{odd}: 退避しない"
            );
        }
        let dir = tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        std::fs::write(&path, "{}").unwrap();
        let fixture_value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::write(
            path.with_extension("kdl"),
            gfp_case_store::codec::encode(gfp_case_store::codec::Kind::Sessions, &fixture_value)
                .unwrap(),
        )
        .unwrap();
        let store = EstimateSessionStore::open(path.clone()).await.unwrap();
        assert!(store.list().await.is_empty());
        let v: serde_json::Value = read_stored_value(&path);
        assert_eq!(v, serde_json::json!({}), "空のv1も読取では変えない");
    }

    /// L-6: 永続化される型の鍵集合を固定する。**キーを足したらこのテストが落ちる** — その commit で
    /// `SESSIONS_VERSION` を上げ、このリストを更新する (旧版が未知キーを落として書き戻すのを版で止める)。
    /// enum の variant 追加は旧版が「形が読めない」で拒否するので版上げ不要 (ここでは見ない)。
    #[test]
    fn sessions_key_set_is_pinned() {
        let mut doc = sample_doc("A-01.pdf", 100.0);
        doc.sha256 = Some("a".repeat(64));
        doc.size = Some(1);
        doc.content_type = Some("application/pdf".into());
        doc.source_path = Some("01_意匠図/A-01.pdf".into());
        let mut item = sample_item();
        item.base_price = Some(1);
        item.quantity_confidence = Some(ItemConfidence::Confirmed);
        item.price_basis = Some(
            serde_json::from_value(json!({
                "kind":"supplier", "confidence":"confirmed", "source":"業者A", "version":"v1"
            }))
            .unwrap(),
        );
        item.sources = vec![crate::estimate_session::model::SourceRef {
            document_id: doc.id.clone(),
            page: 1,
            drawing_no: Some("A-01".into()),
            region: Some(crate::estimate_session::model::SourceRegion {
                x0: 0.6,
                y0: 0.65,
                x1: 1.0,
                y1: 1.0,
            }),
            note: Some("面積表".into()),
        }];
        let flag: CrossCheckFlag = serde_json::from_value(json!({
            "check": "area_consistency", "severity": "warn", "message": "m",
            "field": "floor_area_m2", "suggest_confidence": "low"
        }))
        .expect("全キーを Some にした flag");
        let s = EstimateSession {
            id: "s".into(),
            project_name: "p".into(),
            revision: 1,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            documents: vec![doc],
            reconciliation: Vec::new(),
            confirmations: Vec::new(),
            premises: Vec::new(),
            strategy: None,
            quantity_calculations: vec![],
            costing: None,
            review_versions: vec![],
            restorations: vec![],
            items: vec![item],
            flags: vec![flag],
            snapshot_id: Some("snap".into()),
            use_type: Some(crate::estimate::BuildingUse::Factory),
            structure: Some(crate::estimate::StructureType::Steel),
        };
        let v = serde_json::to_value(&s).unwrap();
        let keys = |v: &serde_json::Value| -> Vec<String> {
            let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
            k.sort();
            k
        };
        let msg = "キーを足したら SESSIONS_VERSION を上げ、このリストを更新する (L-6)";
        assert_eq!(
            keys(&v),
            [
                "created_at",
                "documents",
                "flags",
                "id",
                "items",
                "project_name",
                "reconciliation",
                "revision",
                "snapshot_id",
                "structure",
                "updated_at",
                "use_type"
            ],
            "EstimateSession: {msg}"
        );
        assert_eq!(
            keys(&v["documents"][0]),
            [
                "content_type",
                "extract",
                "filename",
                "id",
                "is_primary",
                "sha256",
                "size",
                "source_path",
                "uploaded_at"
            ],
            "SessionDocument: {msg}"
        );
        assert_eq!(
            keys(&v["items"][0]),
            [
                "base_price",
                "category",
                "confidence",
                "id",
                "name",
                "note",
                "price_basis",
                "quantity",
                "quantity_confidence",
                "source",
                "sources",
                "spec",
                "unit",
                "unit_price"
            ],
            "SessionItem: {msg}"
        );
        assert_eq!(
            keys(&v["items"][0]["price_basis"]),
            [
                "confidence",
                "kind",
                "original_quantity",
                "quoted_on",
                "region",
                "scope",
                "source",
                "spec",
                "valid_until",
                "version"
            ],
            "PriceBasis: {msg}"
        );
        assert_eq!(
            keys(&v["items"][0]["sources"][0]),
            ["document_id", "drawing_no", "note", "page", "region"],
            "SourceRef: {msg}"
        );
        assert_eq!(
            keys(&v["items"][0]["sources"][0]["region"]),
            ["x0", "x1", "y0", "y1"],
            "SourceRegion: {msg}"
        );
        assert_eq!(
            keys(&v["flags"][0]),
            [
                "check",
                "field",
                "message",
                "severity",
                "suggest_confidence"
            ],
            "CrossCheckFlag: {msg}"
        );
    }

    /// S3 後続: `sources` は配列で丸ごと置換、null で消す。資料 id が無い / page 0 / 領域が比率でない
    /// 出典は拒否され、行は途中まで変わらない (写しに当ててから差し替える)。AddItem も同じ検証。
    #[tokio::test]
    async fn sources_patch_replaces_validates_and_clears() {
        use crate::estimate_session::model::{SourceRef, SourceRegion};
        let dir = tempdir().unwrap();
        let store = EstimateSessionStore::open(dir.path().join("sessions.json"))
            .await
            .unwrap();
        let doc = sample_doc("A-01.pdf", 100.0);
        let doc_id = doc.id.clone();
        let s = store
            .create("案件", vec![doc], vec![sample_item()], vec![])
            .await
            .unwrap();
        let item_id = s.items[0].id.clone();
        let good = json!({ "sources": [
            { "document_id": doc_id, "page": 3, "drawing_no": "A-03",
              "region": { "x0": 0.6, "y0": 0.65, "x1": 1.0, "y1": 1.0 }, "note": "面積表" },
            { "document_id": doc_id, "page": 4 }
        ]});
        store.update_item(&s.id, &item_id, &good).await.unwrap();
        let got = store.get(&s.id).await.unwrap();
        let src = &got.items[0].sources;
        assert_eq!(src.len(), 2);
        assert_eq!(
            (src[0].page, src[0].drawing_no.as_deref()),
            (3, Some("A-03"))
        );
        assert!(src[0].region.is_some() && src[1].region.is_none());

        // 資料 id が無い → Err、名前も変わらない (同じ patch の name が先に当たっていても残らない)
        let bad_doc = json!({ "name": "変わってはいけない", "sources": [ { "document_id": "nope", "page": 1 } ] });
        let err = store
            .update_item(&s.id, &item_id, &bad_doc)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("document_id"), "{err}");
        let got = store.get(&s.id).await.unwrap();
        assert_eq!(got.items[0].name, "水盛遣り方");
        assert_eq!(
            got.items[0].sources.len(),
            2,
            "失敗した patch は何も変えない"
        );
        // page 0 / 比率でない領域 / 形が違う
        for bad in [
            json!({ "sources": [ { "document_id": doc_id, "page": 0 } ] }),
            json!({ "sources": [ { "document_id": doc_id, "page": 1, "region": { "x0": 0.5, "y0": 0.0, "x1": 0.2, "y1": 1.0 } } ] }),
            json!({ "sources": [ { "document_id": doc_id, "page": 1, "region": { "x0": 0.0, "y0": 0.0, "x1": 1.5, "y1": 1.0 } } ] }),
            json!({ "sources": { "document_id": doc_id, "page": 1 } }),
            json!({ "sources": [ { "page": 1 } ] }),
        ] {
            assert!(
                store.update_item(&s.id, &item_id, &bad).await.is_err(),
                "{bad}"
            );
        }
        // null で消す
        store
            .update_item(&s.id, &item_id, &json!({ "sources": null }))
            .await
            .unwrap();
        assert!(store.get(&s.id).await.unwrap().items[0].sources.is_empty());
        // AddItem も検証する
        let mut it = sample_item();
        it.sources = vec![SourceRef {
            document_id: "nope".into(),
            page: 1,
            drawing_no: None,
            region: Some(SourceRegion {
                x0: 0.0,
                y0: 0.0,
                x1: 1.0,
                y1: 1.0,
            }),
            note: None,
        }];
        assert!(store.add_item(&s.id, it).await.is_err());
        assert_eq!(store.get(&s.id).await.unwrap().items.len(), 1);
    }

    /// S3.1: 資料を外すと、それを指していた出典も刈られる。sources を触らない patch は既存の出典を検証しない。
    #[tokio::test]
    async fn remove_document_prunes_sources_and_unrelated_patch_still_works() {
        let dir = tempdir().unwrap();
        let store = EstimateSessionStore::open(dir.path().join("sessions.json"))
            .await
            .unwrap();
        let (a, b) = (sample_doc("A-01.pdf", 100.0), sample_doc("S-201.pdf", 50.0));
        let (a_id, b_id) = (a.id.clone(), b.id.clone());
        let s = store
            .create("案件", vec![a, b], vec![sample_item()], vec![])
            .await
            .unwrap();
        let item_id = s.items[0].id.clone();
        store
            .update_item(
                &s.id,
                &item_id,
                &json!({ "sources": [
                    { "document_id": a_id, "page": 1 },
                    { "document_id": b_id, "page": 2 }
                ]}),
            )
            .await
            .unwrap();
        store.remove_document(&s.id, &b_id).await.unwrap();
        let got = store.get(&s.id).await.unwrap();
        assert_eq!(
            got.items[0]
                .sources
                .iter()
                .map(|r| r.page)
                .collect::<Vec<_>>(),
            vec![1],
            "消えた資料の出典だけ刈られる"
        );
        store
            .update_item(&s.id, &item_id, &json!({ "unit_price": 180 }))
            .await
            .unwrap();
        assert_eq!(store.get(&s.id).await.unwrap().items[0].unit_price, 180);
    }

    /// 桁違いの数量・単価は AddItem / UpdateItem で弾く (金額の整数和が overflow → panic → MCP 無応答の再発防止)。
    #[tokio::test]
    async fn absurd_numbers_are_rejected_and_amount_saturates() {
        let dir = tempdir().unwrap();
        let store = EstimateSessionStore::open(dir.path().join("sessions.json"))
            .await
            .unwrap();
        let s = store
            .create("案件", vec![], vec![sample_item()], vec![])
            .await
            .unwrap();
        let item_id = s.items[0].id.clone();
        for bad in [
            json!({ "quantity": 1.441057395580359e74 }),
            json!({ "quantity": 2.0e9 }),
            json!({ "unit_price": 5_000_000_000_000i64 }),
            json!({ "base_price": -5_000_000_000_000i64 }),
        ] {
            let err = store.update_item(&s.id, &item_id, &bad).await.unwrap_err();
            assert!(err.to_string().contains("≤"), "{bad}: {err}");
        }
        let mut huge = sample_item();
        huge.quantity = 1.0e12;
        assert!(store.add_item(&s.id, huge).await.is_err());
        assert_eq!(
            store.get(&s.id).await.unwrap().items.len(),
            1,
            "何も変わらない"
        );
        // amount 自体は saturating (検証をすり抜けた旧データでも落ちない)
        let mut old = sample_item();
        old.quantity = 1.0e300;
        old.unit_price = i64::MAX;
        old.base_price = Some(i64::MAX);
        assert_eq!(old.amount(), i64::MAX);
    }

    /// S3 後続: v2 のファイルは読め、lock が取れた起動時に v3 へ書き直す (v1 → v2 と同じ規律)。
    /// 中身 (pin / source_path) は無傷、sources は空のまま。
    #[tokio::test]
    async fn v2_file_is_read_without_rewriting() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let v2 = r#"{"version": 2, "sessions": {"s": {"id": "s", "project_name": "旧", "revision": 1,
            "created_at": "2026-09-01T00:00:00Z", "updated_at": "2026-09-01T00:00:00Z",
            "documents": [], "items": [{"id": "i", "category": "c", "name": "n", "quantity": 1.0, "unit": "式",
            "unit_price": 100, "source": "claude"}], "flags": [], "snapshot_id": "snap"}}}"#;
        std::fs::write(&path, v2).unwrap();
        let fixture_value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::write(
            path.with_extension("kdl"),
            gfp_case_store::codec::encode(gfp_case_store::codec::Kind::Sessions, &fixture_value)
                .unwrap(),
        )
        .unwrap();
        let before = read_stored_text(&path).unwrap();
        let store = EstimateSessionStore::open(path.clone()).await.unwrap();
        let v: serde_json::Value = read_stored_value(&path);
        assert_eq!(v["version"], 2, "起動でschema版を変えない");
        assert_eq!(read_stored_text(&path).unwrap(), before);
        let s = store.get("s").await.unwrap();
        assert_eq!(s.snapshot_id.as_deref(), Some("snap"));
        assert!(s.items[0].sources.is_empty());
        assert!(
            v["sessions"]["s"]["items"][0].get("sources").is_none(),
            "空の sources は書かない (旧版との差分を最小に)"
        );
    }

    /// B-4 (v4): v3 のファイルは読め、lock が取れた起動時に v4 へ書き直す。use_type / structure は None の
    /// まま (書かない)、用途は案件名から推定される。
    #[tokio::test]
    async fn v3_file_is_read_without_rewriting() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let v3 = r#"{"version": 3, "sessions": {"s": {"id": "s", "project_name": "○○工場", "revision": 1,
            "created_at": "2026-09-01T00:00:00Z", "updated_at": "2026-09-01T00:00:00Z",
            "documents": [], "items": [], "flags": [], "snapshot_id": "snap"}}}"#;
        std::fs::write(&path, v3).unwrap();
        let fixture_value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::write(
            path.with_extension("kdl"),
            gfp_case_store::codec::encode(gfp_case_store::codec::Kind::Sessions, &fixture_value)
                .unwrap(),
        )
        .unwrap();
        let before = read_stored_text(&path).unwrap();
        let store = EstimateSessionStore::open(path.clone()).await.unwrap();
        let v: serde_json::Value = read_stored_value(&path);
        assert_eq!(v["version"], 3, "起動でschema版を変えない");
        assert_eq!(read_stored_text(&path).unwrap(), before);
        assert!(
            v["sessions"]["s"].get("use_type").is_none(),
            "None は書かない"
        );
        let s = store.get("s").await.unwrap();
        assert_eq!(s.snapshot_id.as_deref(), Some("snap"));
        assert_eq!(
            s.resolved_use(),
            (crate::estimate::BuildingUse::Factory, true)
        );
    }

    /// B-4: UpdateSession — 用途 / 構造 / 案件名の補正。用途を変えるとプリセット flag が引き直され、
    /// null で明示を消すと推定に戻る。不正な値・未知キー・空 patch は Err で状態を変えない。
    #[tokio::test]
    async fn update_session_patches_building_attrs_and_recomputes_presets() {
        let dir = tempdir().unwrap();
        let store = EstimateSessionStore::open(dir.path().join("sessions.json"))
            .await
            .unwrap();
        let s = store
            .create("○○工場", vec![], vec![sample_item()], vec![])
            .await
            .unwrap();
        let presets = |s: &EstimateSession| -> Vec<String> {
            s.flags
                .iter()
                .filter(|f| f.check == "use_preset")
                .map(|f| f.message.clone())
                .collect()
        };
        assert!(
            presets(&s).iter().any(|m| m.contains("ホイストクレーン")),
            "推定 = 工場"
        );

        let rev = store
            .update_session(
                &s.id,
                &json!({"use_type": "retail", "structure": "wood", "project_name": " さくらドラッグ "}),
            )
            .await
            .unwrap();
        assert_eq!(rev, 2);
        let s2 = store.get(&s.id).await.unwrap();
        assert_eq!(s2.project_name, "さくらドラッグ", "trim される");
        assert_eq!(s2.use_type, Some(crate::estimate::BuildingUse::Retail));
        assert_eq!(s2.structure, Some(crate::estimate::StructureType::Wood));
        let p = presets(&s2);
        assert!(p.iter().any(|m| m.contains("看板")), "{p:?}");
        assert!(!p.iter().any(|m| m.contains("ホイストクレーン")), "{p:?}");
        assert!(
            s2.flags
                .iter()
                .any(|f| f.check == "category_checklist" && f.message.starts_with("木工事")),
            "構造も引き直される"
        );
        let stored = read_stored_value(&dir.path().join("sessions.json"));
        assert_eq!(stored["sessions"][&s.id]["use_type"], "retail");

        // null で明示を消す → 案件名 (さくらドラッグ) からの推定 = Retail のまま、でも「推定」に戻る
        store
            .update_session(&s.id, &json!({"use_type": null}))
            .await
            .unwrap();
        let s3 = store.get(&s.id).await.unwrap();
        assert_eq!(s3.use_type, None);
        assert!(
            presets(&s3).iter().all(|m| m.contains("UpdateSession")),
            "推定 → 訂正誘導"
        );

        // 不正: 状態を変えない。キーが混在して途中まで当たっても丸ごと捨てる (with_write は毎回ディスク
        // から読み直し、f が Err なら save に到達しない)
        for bad in [
            json!({"use_type": "castle"}),
            json!({"project_name": "途中まで当たる", "use_type": "castle"}),
            json!({"use_type": "office", "structure": "brick"}),
            json!({"structure": 3}),
            json!({"project_name": "  "}),
            json!({"floor_area_m2": 1.0}),
            json!({}),
            json!("retail"),
        ] {
            let err = store
                .update_session(&s.id, &bad)
                .await
                .unwrap_err()
                .to_string();
            assert!(!err.is_empty(), "{bad}");
        }
        let err = store
            .update_session(&s.id, &json!({"use_type": "castle"}))
            .await
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("factory") && err.contains("medical"),
            "許容値を列挙: {err}"
        );
        let s4 = store.get(&s.id).await.unwrap();
        assert_eq!(
            (s4.revision, s4.project_name.as_str()),
            (3, "さくらドラッグ")
        );
        assert_eq!(
            (s4.use_type, s4.structure),
            (None, Some(crate::estimate::StructureType::Wood))
        );
    }

    /// B-10: セッションの削除。消したセッションを返し、他のセッションは残る。
    /// 無い id は Err（何も消さない）。
    #[tokio::test]
    async fn delete_session_removes_only_the_target() {
        let dir = tempdir().unwrap();
        let store = EstimateSessionStore::open(dir.path().join("sessions.json"))
            .await
            .unwrap();
        let keep = store
            .create("残す案件", vec![], vec![sample_item()], vec![])
            .await
            .unwrap();
        let gone = store
            .create("切り分け用", vec![], vec![], vec![])
            .await
            .unwrap();

        let removed = store.delete_session(&gone.id, None).await.unwrap();
        assert_eq!(
            (removed.id.as_str(), removed.project_name.as_str()),
            (gone.id.as_str(), "切り分け用")
        );
        assert!(store.get(&gone.id).await.is_none(), "消えている");
        assert!(store.get(&keep.id).await.is_some(), "他は残る");
        assert_eq!(store.list().await.len(), 1);

        // 2 回目は Err（冪等ではない = 消えたことを呼び出し側に伝える）
        let err = store
            .delete_session(&gone.id, None)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("session not found"), "{err}");
        // ディスクにも反映されている
        let raw: serde_json::Value = read_stored_value(&dir.path().join("sessions.json"));
        assert!(raw["sessions"].get(&gone.id).is_none());
        assert!(raw["sessions"].get(&keep.id).is_some());
    }

    /// B-10: `expected_revision` は confirm 二段の TOCTOU を塞ぐ。
    /// プレビュー時から変わっていたら削除しない（別プロセスが AddItem した後に消さない）。
    #[tokio::test]
    async fn delete_session_refuses_when_revision_moved() {
        let dir = tempdir().unwrap();
        let store = EstimateSessionStore::open(dir.path().join("sessions.json"))
            .await
            .unwrap();
        let s = store
            .create("切り分け用", vec![], vec![], vec![])
            .await
            .unwrap();
        let seen = s.revision; // プレビュー時に見た revision

        // 確認している間に別経路が明細を足した
        store.add_item(&s.id, sample_item()).await.unwrap();

        let err = store
            .delete_session(&s.id, Some(seen))
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("変更されています"), "{err}");
        assert!(store.get(&s.id).await.is_some(), "消えていない");

        // 今の revision なら消える
        let now = store.get(&s.id).await.unwrap().revision;
        store.delete_session(&s.id, Some(now)).await.unwrap();
        assert!(store.get(&s.id).await.is_none());
    }

    /// B-10: 資料を外しても**明細は残る**（人が保証した積算を壊さない）。
    /// 外した資料を指す出典だけが刈られ、主図面が再計算される。
    #[tokio::test]
    async fn remove_document_keeps_items_and_prunes_sources() {
        let dir = tempdir().unwrap();
        let store = EstimateSessionStore::open(dir.path().join("sessions.json"))
            .await
            .unwrap();
        let d1 = sample_doc("A-01 配置図.pdf", 100.0);
        let d2 = sample_doc("A-02 平面図.pdf", 300.0); // 床面積が大きい = 主図面
        let (id1, id2) = (d1.id.clone(), d2.id.clone());
        let mut item = sample_item();
        item.sources = vec![
            crate::estimate_session::model::SourceRef {
                document_id: id1.clone(),
                page: 1,
                drawing_no: None,
                region: None,
                note: None,
            },
            crate::estimate_session::model::SourceRef {
                document_id: id2.clone(),
                page: 2,
                drawing_no: None,
                region: None,
                note: None,
            },
        ];
        let s = store
            .create("資料 2 点", vec![d1, d2], vec![item], vec![])
            .await
            .unwrap();
        assert_eq!(
            s.documents.iter().find(|d| d.is_primary).map(|d| &d.id),
            Some(&id2),
            "床面積が大きい方が主図面"
        );

        let removed = store.remove_document(&s.id, &id2).await.unwrap();
        assert_eq!(
            (removed.pruned_sources, removed.affected_items),
            (1, 1),
            "刈った出典の数と影響した行数を返す"
        );
        let after = store.get(&s.id).await.unwrap();
        assert_eq!(after.documents.len(), 1);
        assert_eq!(after.items.len(), 1, "明細は残る");
        assert_eq!(
            after.items[0]
                .sources
                .iter()
                .map(|r| &r.document_id)
                .collect::<Vec<_>>(),
            vec![&id1],
            "消えた資料の出典だけ刈られる"
        );
        assert!(after.documents[0].is_primary, "主図面が繰り上がる");

        let err = store
            .remove_document(&s.id, "nope")
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("document not found"), "{err}");
    }

    /// L-6: 自分より新しい版は触らない — 読みは空、書きは Err、ファイルは無傷 (退避もしない)。
    #[tokio::test]
    async fn newer_version_is_read_as_empty_and_writes_are_refused() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let future = r#"{"version": 99, "sessions": {"s1": {"future": true}}}"#;
        let future = gfp_case_store::codec::encode(
            gfp_case_store::codec::Kind::Sessions,
            &serde_json::from_str(future).unwrap(),
        )
        .unwrap();
        std::fs::write(path.with_extension("kdl"), &future).unwrap();

        let store = EstimateSessionStore::open(path.clone()).await.unwrap();
        assert!(store.list().await.is_empty(), "読みは空 (落とさない)");
        let err = store
            .create("新規", vec![], vec![], vec![])
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("版が新しい"), "{err}");
        assert_eq!(read_stored_text(&path).unwrap(), future, "無傷");
        assert!(
            !std::fs::read_dir(dir.path())
                .unwrap()
                .filter_map(|e| e.ok())
                .any(|e| e.file_name().to_string_lossy().contains("corrupt")),
            "退避しない"
        );
    }

    /// L-3 = R3: 作成時の pin と、資料追加時の付け替え (None なら保つ)。
    #[tokio::test]
    async fn pin_is_set_on_create_and_moved_on_add_document() {
        let dir = tempdir().unwrap();
        let store = EstimateSessionStore::open(dir.path().join("s.json"))
            .await
            .unwrap();
        let s = store
            .create_full(
                "案件",
                vec![],
                vec![],
                vec![],
                Some("snap-1".into()),
                BuildingAttrs::default(),
            )
            .await
            .unwrap();
        assert_eq!(s.snapshot_id.as_deref(), Some("snap-1"));

        // base64 / REST 経路 (None) は pin を保つ
        store
            .add_document(&s.id, sample_doc("内訳書.pdf", 0.0), None)
            .await
            .unwrap();
        assert_eq!(
            store.get(&s.id).await.unwrap().snapshot_id.as_deref(),
            Some("snap-1")
        );

        // 案件フォルダ経路は最新スナップショットへ付け替える
        store
            .add_document_with_pin(
                &s.id,
                sample_doc("S-201.pdf", 0.0),
                None,
                Some("snap-2".into()),
            )
            .await
            .unwrap();
        assert_eq!(
            store.get(&s.id).await.unwrap().snapshot_id.as_deref(),
            Some("snap-2")
        );

        // 未 pin (REST) は None のまま
        let plain = seed(&store, "REST", vec![], vec![]).await;
        assert_eq!(plain.snapshot_id, None);
    }

    /// B6: UpdateItem で既存行に基本料を後付けでき、null / 0 で外せる。
    /// 「基本料 ＋ 従量」型の単価は受変電・仮設電気・揚重など頻出で、
    /// 単価に丸め込むと数量を動かしたとき基本料まで比例してしまう。
    #[tokio::test]
    async fn update_item_sets_and_clears_base_price() {
        let dir = tempdir().unwrap();
        let store = EstimateSessionStore::open(dir.path().join("s.json"))
            .await
            .unwrap();
        let mut it = sample_item();
        it.quantity = 28.0;
        it.unit_price = 70_000;
        let item_id = it.id.clone();
        let s = seed(&store, "テスト案件", vec![], vec![it]).await;
        assert_eq!(s.items[0].amount(), 1_960_000);

        // 基本料を後付け
        store
            .update_item(&s.id, &item_id, &json!({"base_price": 6_000_000}))
            .await
            .unwrap();
        let got = store.get(&s.id).await.unwrap();
        assert_eq!(got.items[0].base_price, Some(6_000_000));
        assert_eq!(got.items[0].amount(), 7_960_000);

        // null で外す
        store
            .update_item(&s.id, &item_id, &json!({"base_price": null}))
            .await
            .unwrap();
        assert_eq!(store.get(&s.id).await.unwrap().items[0].base_price, None);

        // 0 も「基本料なし」に畳む (表現を 1 つに保つ)
        store
            .update_item(&s.id, &item_id, &json!({"base_price": 6_000_000}))
            .await
            .unwrap();
        store
            .update_item(&s.id, &item_id, &json!({"base_price": 0}))
            .await
            .unwrap();
        let got = store.get(&s.id).await.unwrap();
        assert_eq!(got.items[0].base_price, None);
        assert_eq!(got.items[0].amount(), 1_960_000);

        // 型が違えば弾く
        assert!(
            store
                .update_item(&s.id, &item_id, &json!({"base_price": "6000000"}))
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn add_remove_document_recomputes_primary() {
        let dir = tempdir().unwrap();
        let store = EstimateSessionStore::open(dir.path().join("s.json"))
            .await
            .unwrap();
        // 空案件
        let s = seed(&store, "青葉様邸", vec![], vec![]).await;
        assert_eq!(s.revision, 1);
        assert!(s.documents.is_empty());
        assert!(s.items.is_empty());

        // 初回資料 (小) + 初期積算 → 明細が空なので取り込まれる (flags も同時に)
        let rev = store
            .add_document(
                &s.id,
                sample_doc("立面図.pdf", 0.0),
                Some((vec![sample_item()], vec![sample_flag()])),
            )
            .await
            .unwrap();
        assert_eq!(rev, 2);
        let got = store.get(&s.id).await.unwrap();
        assert_eq!(got.items.len(), 1); // 初期積算が入った
        assert_eq!(count_check(&got, "area_consistency"), 1); // クロスチェック検出も入った
        assert!(got.documents[0].is_primary); // 唯一の資料が主図面

        // 2枚目 (大) 追加 → 主図面が移る。明細は既にあるので initial_estimate は捨てる
        let big = sample_doc("建築図.pdf", 112.6);
        let big_id = big.id.clone();
        let rev = store
            .add_document(
                &s.id,
                big,
                Some((vec![sample_item(), sample_item()], vec![])),
            )
            .await
            .unwrap();
        assert_eq!(rev, 3);
        let got = store.get(&s.id).await.unwrap();
        assert_eq!(got.items.len(), 1); // 既存明細は潰さない
        assert_eq!(count_check(&got, "area_consistency"), 1); // source 由来 flag も潰さない
        let primary = got.primary_document().unwrap();
        assert_eq!(primary.id, big_id); // 床面積最大に主図面が移った

        // 主図面を削除 → 残りで再計算
        let rev = store.remove_document(&s.id, &big_id).await.unwrap();
        assert_eq!(rev.revision, 4);
        let got = store.get(&s.id).await.unwrap();
        assert_eq!(got.documents.len(), 1);
        assert!(got.documents[0].is_primary); // 残った資料が主図面に

        // 存在しない資料の削除はエラー
        let err = store.remove_document(&s.id, "nope").await.unwrap_err();
        assert!(err.to_string().contains("document not found"));
    }

    /// I3: UpdateItem で確度を上げ下げできる。不正値は弾く。
    #[tokio::test]
    async fn update_item_sets_confidence() {
        let dir = tempdir().unwrap();
        let store = EstimateSessionStore::open(dir.path().join("s.json"))
            .await
            .unwrap();
        let it = sample_item();
        let item_id = it.id.clone();
        let s = seed(&store, "テスト案件", vec![], vec![it]).await;
        assert_eq!(s.items[0].confidence, ItemConfidence::Assumed, "既定は推定");

        // 図面で裏が取れた → confirmed に上げる
        store
            .update_item(&s.id, &item_id, &json!({"confidence": "confirmed"}))
            .await
            .unwrap();
        let got = store.get(&s.id).await.unwrap();
        assert_eq!(got.items[0].confidence, ItemConfidence::Confirmed);
        // 全行 confirmed なので確度 flag は消える
        assert_eq!(count_check(&got, "confidence"), 0);

        // 仮置きに落とすと warn が立つ (納品前に潰す対象)
        store
            .update_item(&s.id, &item_id, &json!({"confidence": "placeholder"}))
            .await
            .unwrap();
        let got = store.get(&s.id).await.unwrap();
        assert_eq!(got.items[0].confidence, ItemConfidence::Placeholder);
        let flag = got
            .flags
            .iter()
            .find(|f| f.check == "confidence")
            .expect("確度 flag");
        assert!(matches!(flag.severity, crate::estimate::FlagSeverity::Warn));

        // 語彙外は弾く (LLM の綴り間違いを黙って通さない)
        assert!(
            store
                .update_item(&s.id, &item_id, &json!({"confidence": "maybe"}))
                .await
                .is_err()
        );
    }

    /// I4 の退行ガード — **最後の 1 枚を消しても警告が消えない**こと。
    /// `remove_document` は明細を触らない (人が保証した積算を壊さない) ので、
    /// 「資料ゼロ ∧ 明細あり」に到達できる。ここで document_coverage が沈黙すると
    /// 「資料の裏づけが最も薄い瞬間に警告が消える」逆転になる。
    #[tokio::test]
    async fn removing_last_document_keeps_coverage_warning() {
        let dir = tempdir().unwrap();
        let store = EstimateSessionStore::open(dir.path().join("s.json"))
            .await
            .unwrap();
        let doc = sample_doc("建築図.pdf", 100.0);
        let doc_id = doc.id.clone();
        let s = seed(&store, "テスト案件", vec![doc], vec![sample_item()]).await;
        // 資料 1 点 → info (躯体・仕上げは原単位推定)
        assert_eq!(count_check(&s, "document_coverage"), 1);

        store.remove_document(&s.id, &doc_id).await.unwrap();
        let got = store.get(&s.id).await.unwrap();
        assert!(got.documents.is_empty());
        assert_eq!(
            got.items.len(),
            1,
            "明細は残る (remove_document は触らない)"
        );
        let coverage: Vec<_> = got
            .flags
            .iter()
            .filter(|f| f.check == "document_coverage")
            .collect();
        assert_eq!(coverage.len(), 1, "資料ゼロでも黙らない");
        assert!(
            matches!(coverage[0].severity, crate::estimate::FlagSeverity::Warn)
                && coverage[0].message.contains("資料が 1 点も無い"),
            "出典が辿れない状態として warn に昇格する"
        );
    }

    #[tokio::test]
    async fn update_document_patches_extract_and_recomputes_primary() {
        let dir = tempdir().unwrap();
        let store = EstimateSessionStore::open(dir.path().join("s.json"))
            .await
            .unwrap();
        // A=ラスタ抽出バグの巨大床面積 (主図面) / B=正常
        let s = seed(
            &store,
            "架空鉄工所 工場新築工事",
            vec![
                sample_doc("契約図面.pdf", 1.0e10),
                sample_doc("立面図.pdf", 100.0),
            ],
            vec![sample_item()],
        )
        .await;
        let a_id = s
            .documents
            .iter()
            .find(|d| d.filename == "契約図面.pdf")
            .unwrap()
            .id
            .clone();
        // ゴミ床面積の A が主図面
        assert!(
            s.documents
                .iter()
                .find(|d| d.filename == "契約図面.pdf")
                .unwrap()
                .is_primary
        );

        // A の床面積を実値 364 に補正 → extract 反映 + revision + 主図面が B(100) から… A(364) が最大なので A のまま
        let rev = store
            .update_document(&s.id, &a_id, &json!({ "floor_area_m2": 364.0 }))
            .await
            .unwrap();
        let got = store.get(&s.id).await.unwrap();
        assert_eq!(got.revision, rev);
        let a = got
            .documents
            .iter()
            .find(|d| d.filename == "契約図面.pdf")
            .unwrap();
        assert_eq!(a.floor_area_m2(), 364.0); // extract にマージされた
        assert!(a.is_primary); // 364 > 100 なので主図面のまま

        // さらに A を 50 に落とす → B(100) が主図面に移る (recompute_primary)
        store
            .update_document(&s.id, &a_id, &json!({ "floor_area_m2": 50.0 }))
            .await
            .unwrap();
        let got = store.get(&s.id).await.unwrap();
        assert!(
            got.documents
                .iter()
                .find(|d| d.filename == "立面図.pdf")
                .unwrap()
                .is_primary
        );
    }

    #[tokio::test]
    async fn update_document_rejects_bad_patch() {
        let dir = tempdir().unwrap();
        let store = EstimateSessionStore::open(dir.path().join("s.json"))
            .await
            .unwrap();
        let s = seed(&store, "案件", vec![sample_doc("図.pdf", 100.0)], vec![]).await;
        let did = s.documents[0].id.clone();

        // 未知キーは拒否 (digest を壊さない)
        assert!(
            store
                .update_document(&s.id, &did, &json!({ "note": "x" }))
                .await
                .is_err()
        );
        // 数値でない値は拒否
        assert!(
            store
                .update_document(&s.id, &did, &json!({ "floor_area_m2": "364" }))
                .await
                .is_err()
        );
        // 空 patch は拒否
        assert!(
            store
                .update_document(&s.id, &did, &json!({}))
                .await
                .is_err()
        );
        // 存在しない資料は拒否
        assert!(
            store
                .update_document(&s.id, "nope", &json!({ "floor_area_m2": 1.0 }))
                .await
                .is_err()
        );
        // 元の値は変わっていない
        let got = store.get(&s.id).await.unwrap();
        assert_eq!(got.documents[0].floor_area_m2(), 100.0);
    }

    #[tokio::test]
    async fn add_update_delete_bump_revision() {
        let dir = tempdir().unwrap();
        let store = EstimateSessionStore::open(dir.path().join("s.json"))
            .await
            .unwrap();
        let s = seed(
            &store,
            "案件",
            vec![sample_doc("図.pdf", 80.0)],
            vec![sample_item()],
        )
        .await;

        let mut new_item = sample_item();
        new_item.category = "内外装工事".into();
        new_item.name = "外壁ガルバリウム鋼板".into();
        let item_id = new_item.id.clone();

        let rev = store.add_item(&s.id, new_item).await.unwrap();
        assert_eq!(rev, 2);

        let rev = store
            .update_item(
                &s.id,
                &item_id,
                &json!({"unit_price": 9000, "note": "2026年関東圏相場"}),
            )
            .await
            .unwrap();
        assert_eq!(rev, 3);
        let got = store.get(&s.id).await.unwrap();
        let updated = got.items.iter().find(|i| i.id == item_id).unwrap();
        assert_eq!(updated.unit_price, 9000);
        assert_eq!(updated.note, "2026年関東圏相場");

        let rev = store.delete_item(&s.id, &item_id).await.unwrap();
        assert_eq!(rev, 4);
        assert_eq!(store.get(&s.id).await.unwrap().items.len(), 1);
    }

    #[tokio::test]
    async fn errors_are_llm_friendly() {
        let dir = tempdir().unwrap();
        let store = EstimateSessionStore::open(dir.path().join("s.json"))
            .await
            .unwrap();
        let s = seed(
            &store,
            "案件",
            vec![sample_doc("図.pdf", 80.0)],
            vec![sample_item()],
        )
        .await;
        let item_id = s.items[0].id.clone();

        // 存在しないセッション
        let err = store.add_item("nope", sample_item()).await.unwrap_err();
        assert!(err.to_string().contains("session not found"));

        // 不明な patch キー
        let err = store
            .update_item(&s.id, &item_id, &json!({"price": 1}))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("unknown patch key"));
        assert!(err.to_string().contains("unit_price")); // 許可キー一覧を含む

        // 空 patch
        let err = store
            .update_item(&s.id, &item_id, &json!({}))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("empty"));
    }
}

#[cfg(test)]
mod costing_tests;
