//! ProjectStore — Project 単位の永続化（`docs/ECHOES-PROJECTS.md`、catalog.rs の後継）。
//!
//! Echoes の主キーは **cwd（path）ではなく `ProjectId`（uuid v7）**。identity を location から
//! 降ろしたことで、プロジェクトは rename しても・同名が複数あっても壊れない（#51 の sanitize
//! 縮退が構造的に不可能）。ProjectId は cad-core `Project.id` と同一。
//!
//! ## 案件モデルとUI状態を分ける（SPEC §2.2、design 23）
//!
//! 案件モデル（L2）と UI 状態（L4）を混ぜない:
//! - 案件の `GFP/project.kdl` = cad-core [`Project`]（id / name / client / designer / sites）。
//!   旧JSONの読取・変換は行わない。案件未紐付け時はLibraryに置く。
//! - `echoes.json` = [`EchoesState`]（engine / model / data_dirs / sessions）。gfp-app 固有。
//!
//! **新しいドメイン型を作らない** — name/client/designer は cad-core が既に持つ。ここで別の
//! Project 型を定義すると背骨が二重化する。
//!
//! ## 中央 index を持たない（SPEC §2.3）
//!
//! 一覧は `projects/` の走査で起こす。中央 registry を作らない（VP doc 40 の registry 乖離を
//! 繰り返さない — ディレクトリを消せばプロジェクトが消える、という素直な意味論）。
//!
//! data / calculations / actions:
//! - actions: [`ProjectStore::load`]（scan）/ create / rename / remove / record_session / …（disk I/O）

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use cad_core::Project;
use serde::{Deserialize, Serialize};

use super::host::SessionRecorder;
use super::workspace;

/// 1 セッションのメタ（会話本文は engine 側が持つ。claude=transcript / codex=replay_log）。
///
/// SPEC §2.2: `sessions` は最初から Vec だが、P1 の UI は先頭 1 件（current）のみ使う
/// （E2 = 1 project = N session でここが伸びる）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_selection: Option<agent_chat_protocol::codex_settings::CodexSelection>,
    #[serde(default)]
    pub codex_permission: super::codex_permissions::CodexPermission,
    /// 会話の Agent。旧レコードはechoes.engineから移行する。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    /// GFP内の会話識別子。Noneは移行前の固定replay.jsonl。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// engine の会話 id（claude=session_id / codex=thread_id）。空 = まだ会話 id 無し。
    pub id: String,
    /// セッション表示名（N session で使う。P1 は None = プロジェクト名を出す）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// 最終アクティブ時刻（UNIX epoch millis）。
    #[serde(default)]
    pub last_active_ms: u64,
}

/// 画面 state（`docs/PANE-MECHANISM.md` §3、S2）。project 単位で永続し、attach 時に復元する。
/// **SSOT = native**（GUI は楽観更新 → `{kind:"pane"}` で通知 → ここに書く）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneState {
    /// 最後に見ていた Screen（`ScreenKind`。GUI の語彙で、native は中身を解釈しない — 未知の値は
    /// GUI 側が現在地に倒す）。**None = 未 pin**（現在地に追従中にチャットパネルだけ動かした記録）。
    /// IPC の `screen_changed` は `screen` で運ぶ（SPEC §4）— alias で受ける。
    #[serde(default, alias = "screen", skip_serializing_if = "Option::is_none")]
    pub last_screen: Option<String>,
    /// チャットパネル（Companion）が開いているか。
    #[serde(default)]
    pub companion_open: bool,
    /// チャットパネルの位置（`right` | `left`。§2「使ってみて決める」設定）。
    #[serde(default = "default_companion_side")]
    pub companion_side: String,
    /// 積算v2で閲覧中のSTEP。成果の完了状態ではない。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate_step: Option<String>,
    /// 閲覧する積算案。更新日時から自動選択しない。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate_session_id: Option<String>,
    /// CAD で閲覧中の STEP（design 39）。図面文書の確定・完了状態ではない。中身は GUI の語彙。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cad_step: Option<String>,
}

fn default_companion_side() -> String {
    "right".to_string()
}

/// Echoes 固有の L4 状態（`echoes.json`）。cad-core Project とは id で結ぶ。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EchoesState {
    /// 現在の会話の Agent。None = claude。Agent の切替で新しい会話を作る（design05）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    /// 使用モデル（D5c、claude のみ）。実測 / 明示選択で載る。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// 承認モード（C3、claude のみ）。**None = 未記録**（既定 `auto` に委ねる）。
    ///
    /// プロジェクト単位で永続する理由: 「この案件は他人から預かった図面フォルダを参照する
    /// ので毎回確認したい / この案件は自分の実験用なので素通しでいい」はプロジェクトの
    /// 性質であって、アプリ全体の設定ではない（`docs/ECHOES-PERMISSION.md` §4）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    /// 案件フォルダの path（`docs/PROJECT-LAYOUT.md` §4.2）。**マシンに属する** —
    /// Box / Drive の path はマシンごとに違い、同じマシンでも Drive のアカウントが変われば
    /// 変わるため、案件フォルダ側ではなくここに持つ。
    ///
    /// `None` = 案件フォルダ未紐付け（L2 移行前のレコード）。読めない場合はレコードを
    /// **消さず**「見つからない」として一覧に出す（オフライン / 外付け未接続の可能性）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub case_dir: Option<PathBuf>,
    /// 旧 `data_dirs`（`--add-dir` への投影）。**L2 で廃止**（§4.4）— `--add-dir` を渡すと
    /// 承認レイヤが素通りになるため（§1.5 ②）。旧 JSON を読んでも落ちないよう受けるだけで、
    /// 書き戻さない。
    #[serde(default, skip_serializing)]
    pub data_dirs: Vec<PathBuf>,
    /// セッション列（current = `sessions[0]`）。
    #[serde(default)]
    pub sessions: Vec<SessionMeta>,
    /// プロジェクトの最終アクティブ時刻（一覧のソート用）。
    #[serde(default)]
    pub last_active_ms: u64,
    /// 画面 state（S2）。None = 未記録（GUI は「工程の現在地」を出す）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane: Option<PaneState>,
}

impl EchoesState {
    /// current session（先頭）の会話 id。無ければ空。
    fn current_session_id(&self) -> String {
        self.sessions
            .first()
            .map(|s| s.id.clone())
            .unwrap_or_default()
    }
}

/// メモリ上の 1 プロジェクト（2 ファイルの結合）。
#[derive(Debug, Clone)]
struct ProjectRecord {
    /// cad-core Project。案件正本が不在のときだけLibraryの旧配置を読む。
    /// 破損・切替途中などの読取エラーでは旧配置へ戻さない。
    project: Option<Project>,
    /// 案件フォルダ側の `project.json` が読めたか。`false` は一覧に「見つからない」と出す
    /// （オフライン / 外付け未接続 / 移動した / 未紐付け）。`project` の有無とは独立 —
    /// 旧配置から名前だけ復元できていても、案件フォルダが無ければ false。
    case_readable: bool,
    echoes: EchoesState,
}

impl ProjectRecord {
    /// 表示名。案件フォルダが読めなければフォルダ名で代替する（uuid は人に見せない）。
    fn display_name(&self) -> String {
        if let Some(p) = &self.project {
            return p.name.clone();
        }
        self.echoes
            .case_dir
            .as_deref()
            .and_then(|c| c.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "(名称不明)".to_string())
    }
}

/// app 層が読む軽量スナップショット（resolve_engine / resolve_model / resume の材料）。
#[derive(Debug, Clone)]
pub struct ProjectView {
    pub codex_selection: Option<agent_chat_protocol::codex_settings::CodexSelection>,
    pub codex_permission: super::codex_permissions::CodexPermission,
    pub conversation_key: Option<String>,
    pub id: String,
    pub name: String,
    /// engine（None = claude）。
    pub engine: Option<String>,
    /// 使用モデル（None = 未記録）。
    pub model: Option<String>,
    /// 承認モード（C3、None = 未記録 → 既定 `auto`）。
    pub permission_mode: Option<String>,
    /// current session の会話 id（"" = resume なし）。
    pub session_id: String,
    /// 案件フォルダ（`None` = 未紐付け / 読めない）。cwd はこの配下の `GFP/`（§4.1）。
    pub case_dir: Option<PathBuf>,
    /// 案件フォルダが読めているか（`false` = 一覧に「見つからない」と出す）。
    pub available: bool,
    /// 画面 state（S2、None = 未記録）。attach 時に `gfp:pane-state` で GUI へ返す。
    pub pane: Option<PaneState>,
}

/// 一覧 UI の 1 行。
#[derive(Debug, Clone)]
pub struct ProjectRow {
    pub id: String,
    pub name: String,
    /// engine（未記録 = "claude"）。
    pub engine: String,
    pub last_active_ms: u64,
    /// 案件フォルダが読めているか。`false` は削除ではなく**一時的に見つからない**
    /// （Box オフライン / 外付け未接続 / Drive のアカウントを外した）。
    pub available: bool,
}

/// Project 単位の永続化ストア（`projects/` を走査して in-memory に保持）。
#[derive(Debug, Default)]
pub struct ProjectStore {
    /// project_id（= ディレクトリ名 = uuid）→ レコード。
    projects: HashMap<String, ProjectRecord>,
}

impl ProjectStore {
    /// 全プロジェクトを読み込む（**2 段読み**、`docs/PROJECT-LAYOUT.md` §4.2）。
    ///
    /// ```text
    /// Library projects/<uuid>/echoes.json  → case_dir を読む（マシンに属する = 錨）
    ///                                      → <case_dir>/GFP/project.json（案件に属する = 中身）
    /// ```
    ///
    /// **案件フォルダが読めなくてもレコードを消さない。** Box がオフライン / 外付けが未接続 /
    /// Drive のアカウントを外した、のいずれでも起こるので、消すのは明示操作だけにする
    /// （一覧には「見つからない」として出す = [`ProjectRecord::project`] が `None`）。
    ///
    /// 中央 index は作らない（`ECHOES-PROJECTS.md` §2.3 を維持）— 1 プロジェクト 1 ディレクトリの
    /// 走査であり、registry と実体が乖離する構造にはならない。
    pub fn load() -> Self {
        let mut projects = HashMap::new();
        let dir = workspace::projects_dir();
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    continue;
                }
                let Some(id) = entry.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                // 錨（echoes.json）が無いレコードは辿れないので採らない。
                let Some(echoes) = gfp_case_store::store::CaseFile::new(
                    workspace::echoes_kdl(&id),
                    gfp_case_store::codec::Kind::Echoes,
                )
                .read_value()
                .ok()
                .flatten()
                .and_then(|value| serde_json::from_value::<EchoesState>(value).ok()) else {
                    continue;
                };
                // 中身（案件フォルダ側）。読めなくてもレコードは残す。
                let from_case = match echoes.case_dir.as_deref() {
                    Some(case) => read_project_result(&workspace::case_project_kdl(case)),
                    None => Ok(None),
                };
                let case_readable = matches!(&from_case, Ok(Some(_)));
                let project = match from_case {
                    Ok(Some(project)) => Some(project),
                    Ok(None) => read_project(&workspace::local_project_kdl(&id)),
                    Err(error) => {
                        tracing::warn!("案件正本を読めないため旧配置へ戻さない: {error}");
                        None
                    }
                };
                projects.insert(
                    id,
                    ProjectRecord {
                        project,
                        case_readable,
                        echoes,
                    },
                );
            }
        }
        Self { projects }
    }

    /// 新規プロジェクトを作る（cad-core Project を最小生成 → 2 ファイル書き出し → project_id を返す）。
    ///
    /// engine はここで確定する不変属性（`None`/未知は claude 扱いだが、明示 `codex` はそのまま記録）。
    /// 作成直後は sessions 空（初回 submit の SessionInit で record_session が埋める）。
    pub fn create(
        &mut self,
        name: &str,
        engine: Option<&str>,
        case_dir: Option<PathBuf>,
    ) -> String {
        // 既に `<案件>/GFP/project.json` があるフォルダは**開く**（レビュー指摘 G）— 移動した案件 /
        // 同僚からのコピー / 2 台目のマシン。新 uuid で上書きすると id / name / client / sites が消える。
        // 同じ id の Library レコードが既にあれば、それは開いている同一案件なので返すだけ。
        let from_case = case_dir
            .as_deref()
            .map(|c| read_project_result(&workspace::case_project_kdl(c)))
            .unwrap_or(Ok(None));
        let readable = from_case.is_ok();
        let existing = from_case.unwrap_or_else(|error| {
            tracing::warn!("案件正本を開けないため新規保存しません: {error}");
            None
        });
        if let Some(p) = &existing
            && self.projects.contains_key(&p.id.to_string())
        {
            return p.id.to_string();
        }
        let adopted = existing.is_some();
        let project = existing.unwrap_or_else(|| Project::new(name));
        let id = project.id.to_string();
        let echoes = EchoesState {
            engine: engine.map(str::to_string),
            case_dir: case_dir.clone(),
            last_active_ms: now_ms(),
            ..Default::default()
        };
        self.projects.insert(
            id.clone(),
            ProjectRecord {
                project: Some(project),
                case_readable: adopted,
                echoes,
            },
        );
        // 採用した既存ファイルは書き戻さない（内容は同じ、mtime を汚さない）。
        let saved = !adopted && readable && self.save_project(&id);
        // 保存に成功した場合だけ、読める案件として表示する。
        if case_dir.is_some()
            && saved
            && let Some(rec) = self.projects.get_mut(&id)
        {
            rec.case_readable = true;
        }
        self.save_echoes(&id);
        id
    }

    /// app 層のスナップショットを引く。
    pub fn view(&self, project_id: &str) -> Option<ProjectView> {
        self.projects.get(project_id).map(|r| ProjectView {
            codex_selection: r
                .echoes
                .sessions
                .first()
                .and_then(|s| s.codex_selection.clone()),
            codex_permission: r
                .echoes
                .sessions
                .first()
                .map(|s| s.codex_permission)
                .unwrap_or_default(),
            id: project_id.to_string(),
            conversation_key: r.echoes.sessions.first().and_then(|s| s.key.clone()),
            name: r.display_name(),
            engine: r.echoes.engine.clone(),
            model: r.echoes.model.clone(),
            permission_mode: r.echoes.permission_mode.clone(),
            session_id: r.echoes.current_session_id(),
            case_dir: r.echoes.case_dir.clone(),
            available: r.case_readable,
            pane: r.echoes.pane.clone(),
        })
    }

    pub fn set_codex_permission(
        &mut self,
        project_id: &str,
        key: &str,
        mode: super::codex_permissions::CodexPermission,
    ) -> anyhow::Result<()> {
        let rec = self
            .projects
            .get_mut(project_id)
            .ok_or_else(|| anyhow::anyhow!("案件が見つかりません"))?;
        anyhow::ensure!(
            rec.echoes.engine.as_deref() == Some("codex"),
            "Codex の会話ではありません"
        );
        let mut candidate = rec.echoes.clone();
        if candidate.sessions.is_empty() {
            anyhow::ensure!(key == "legacy", "会話が切り替わっています");
            candidate.sessions.push(SessionMeta {
                engine: Some("codex".into()),
                ..Default::default()
            });
        }
        let session = candidate.sessions.first_mut().expect("current session");
        anyhow::ensure!(
            session.key.as_deref().unwrap_or("legacy") == key,
            "会話が切り替わっています"
        );
        session.codex_permission = mode;
        write_echoes(&workspace::echoes_kdl(project_id), &candidate)?;
        rec.echoes = candidate;
        Ok(())
    }

    pub fn set_codex_selection(
        &mut self,
        project_id: &str,
        key: &str,
        selection: agent_chat_protocol::codex_settings::CodexSelection,
    ) -> anyhow::Result<()> {
        selection.validate_shape().map_err(anyhow::Error::msg)?;
        let rec = self
            .projects
            .get_mut(project_id)
            .ok_or_else(|| anyhow::anyhow!("案件が見つかりません"))?;
        anyhow::ensure!(
            rec.echoes.engine.as_deref() == Some("codex"),
            "Codex の会話ではありません"
        );
        let mut candidate = rec.echoes.clone();
        if candidate.sessions.is_empty() {
            anyhow::ensure!(key == "legacy", "会話が切り替わっています");
            candidate.sessions.push(SessionMeta {
                engine: Some("codex".into()),
                ..Default::default()
            });
        }
        let session = candidate.sessions.first_mut().expect("current session");
        anyhow::ensure!(
            session.key.as_deref().unwrap_or("legacy") == key,
            "会話が切り替わっています"
        );
        session.codex_selection = Some(selection);
        write_echoes(&workspace::echoes_kdl(project_id), &candidate)?;
        rec.echoes = candidate;
        Ok(())
    }

    /// Agent の切替で新しい会話を先頭へ追加する。案件・資料・過去の会話は保持する。
    pub fn switch_engine(
        &mut self,
        project_id: &str,
        engine: super::EngineKind,
    ) -> anyhow::Result<bool> {
        self.start_conversation(project_id, engine, false)
    }

    /// 同じ Agent でも履歴を残して新規会話へ。古い画面の要求や二重実行は拒否する。
    pub fn new_conversation(&mut self, project_id: &str, key: &str) -> anyhow::Result<()> {
        let view = self
            .view(project_id)
            .ok_or_else(|| anyhow::anyhow!("案件が見つかりません"))?;
        anyhow::ensure!(
            view.conversation_key.as_deref().unwrap_or("legacy") == key,
            "会話が切り替わっています"
        );
        let engine = view
            .engine
            .as_deref()
            .and_then(super::EngineKind::parse)
            .unwrap_or_default();
        self.start_conversation(project_id, engine, true)?;
        Ok(())
    }

    fn start_conversation(
        &mut self,
        project_id: &str,
        engine: super::EngineKind,
        force: bool,
    ) -> anyhow::Result<bool> {
        let rec = self
            .projects
            .get_mut(project_id)
            .ok_or_else(|| anyhow::anyhow!("案件が見つかりません"))?;
        let old_engine = rec
            .echoes
            .engine
            .as_deref()
            .and_then(super::EngineKind::parse)
            .unwrap_or_default();
        if old_engine == engine && !force {
            return Ok(false);
        }
        let mut candidate = rec.echoes.clone();
        if let Some(current) = candidate.sessions.first_mut() {
            current.engine = Some(old_engine.as_str().into());
        }
        let selection = if old_engine == engine {
            candidate
                .sessions
                .first()
                .and_then(|s| s.codex_selection.clone())
        } else {
            None
        };
        candidate.sessions.insert(
            0,
            SessionMeta {
                codex_selection: selection,
                engine: Some(engine.as_str().into()),
                key: Some(uuid::Uuid::now_v7().to_string()),
                last_active_ms: now_ms(),
                ..Default::default()
            },
        );
        candidate.engine = Some(engine.as_str().into());
        if old_engine != engine {
            candidate.model = None;
        }
        write_echoes(&workspace::echoes_kdl(project_id), &candidate)?;
        rec.echoes = candidate;
        Ok(true)
    }

    pub fn conversations(&self, project_id: &str) -> Vec<SessionMeta> {
        self.projects
            .get(project_id)
            .map(|r| r.echoes.sessions.clone())
            .unwrap_or_default()
    }

    /// 画面 state を記録する（S2、`docs/PANE-MECHANISM.md` §3）。成功時の戻り値は「変わったか」。
    /// 保存後にだけメモリへ反映し、保存失敗/未知のprojectはエラーを返す。
    pub fn set_pane_state(&mut self, project_id: &str, pane: PaneState) -> anyhow::Result<bool> {
        let rec = self
            .projects
            .get_mut(project_id)
            .ok_or_else(|| anyhow::anyhow!("案件が見つかりません: {project_id}"))?;
        if rec.echoes.pane.as_ref() == Some(&pane) {
            return Ok(false);
        }
        let mut candidate = rec.echoes.clone();
        candidate.pane = Some(pane);
        write_echoes(&workspace::echoes_kdl(project_id), &candidate)?;
        rec.echoes = candidate;
        Ok(true)
    }

    /// current session の会話 id を記録する（recorder 経由。SessionInit 観測時）。
    ///
    /// sessions 空なら push、あれば先頭を上書き（会話刷新も同じ current スロットに載る —
    /// 旧 catalog の「session が変わっても title を引き継ぐ」意味論を Vec で保つ）。
    /// last_active を session / project 双方で更新する。エントリ不在は no-op（create 前の記録は無い）。
    pub fn record_session(&mut self, project_id: &str, session_id: &str) {
        let Some(rec) = self.projects.get_mut(project_id) else {
            return;
        };
        let now = now_ms();
        match rec.echoes.sessions.first_mut() {
            Some(s) => {
                s.id = session_id.to_string();
                s.last_active_ms = now;
            }
            None => rec.echoes.sessions.push(SessionMeta {
                codex_permission: Default::default(),
                codex_selection: None,
                engine: rec.echoes.engine.clone(),
                key: None,
                id: session_id.to_string(),
                title: None,
                last_active_ms: now,
            }),
        }
        rec.echoes.last_active_ms = now;
        self.save_echoes(project_id);
    }

    /// current session の会話 id を破棄する（E1: turn-scoped engine の resume 空振り self-heal）。
    ///
    /// エントリ / セッションは残し id だけ空にする（会話 id が無効になっただけ）。不在は no-op。
    pub fn clear_session_id(&mut self, project_id: &str) {
        if let Some(rec) = self.projects.get_mut(project_id)
            && let Some(s) = rec.echoes.sessions.first_mut()
        {
            s.id.clear();
            self.save_echoes(project_id);
        }
    }

    /// 使用モデルを更新する（D5c、project レベル）。エントリ不在は no-op。
    pub fn set_model(&mut self, project_id: &str, model: Option<String>) {
        if let Some(rec) = self.projects.get_mut(project_id) {
            rec.echoes.model = model;
            self.save_echoes(project_id);
        }
    }

    /// 承認モードを記録する（C3）。プロジェクト単位で永続し、次回起動時の spawn に効く。
    pub fn set_permission_mode(&mut self, project_id: &str, mode: Option<String>) {
        if let Some(rec) = self.projects.get_mut(project_id) {
            rec.echoes.permission_mode = mode;
            self.save_echoes(project_id);
        }
    }

    /// 表示名を変更する（cad-core Project.name を書き換え）。identity（id）は不変。
    pub fn rename(&mut self, project_id: &str, name: &str) {
        if let Some(rec) = self.projects.get_mut(project_id)
            && let Some(p) = rec.project.as_mut()
        {
            p.name = name.to_string();
            self.save_project(project_id);
        }
        // project が None（案件フォルダが読めない）なら no-op — 書き先が無い。
    }

    /// 案件フォルダを紐付ける（`docs/PROJECT-LAYOUT.md` §4.2）。
    ///
    /// 旧 `add_data_dir`（`--add-dir` への投影）の後継。**投影ではなく錨**であり、1 プロジェクトに
    /// 1 つ。既に読めているレコードを別フォルダへ付け替えると中身ごと変わるため、
    /// 呼び元（IPC）が意図を確認する。
    pub fn set_case_dir(&mut self, project_id: &str, case_dir: PathBuf) {
        let Some(rec) = self.projects.get_mut(project_id) else {
            return;
        };
        rec.echoes.case_dir = Some(case_dir.clone());
        match read_project_result(&workspace::case_project_kdl(&case_dir)) {
            // 付け替え先に project.json がある → それを採用（移動した案件を開き直す）。
            Ok(Some(p)) => {
                rec.project = Some(p);
                rec.case_readable = true;
            }
            // 無い → **今持っている Project をそこへ書く = 移行**（レビュー指摘 D）。L2 移行前の
            // レコード（旧配置から名前を復元済み）や、フォルダを作り直した案件がここに来る。
            // 上書きで None にすると再リンク導線が本来の対象に効かない。
            Ok(None) if rec.project.is_some() => {
                rec.case_readable = false;
                let saved = self.save_project(project_id);
                self.projects.get_mut(project_id).unwrap().case_readable = saved;
                return self.save_echoes(project_id);
            }
            // どこにも無い → 「見つからない」のまま（Library 側にも無い = 名前を知る術が無い）。
            Ok(None) => rec.case_readable = false,
            Err(error) => {
                tracing::warn!("案件正本を読めないため付替先に保存しません: {error}");
                rec.case_readable = false;
            }
        }
        self.save_echoes(project_id);
    }

    /// プロジェクトを削除する（Library 側のレコードのみ）。
    ///
    /// **案件フォルダには触れない。** `<案件>/GFP/` はユーザーの資産（成果物が入っている）で
    /// あり、GFP の一覧から外すことと、案件そのものを消すことは別である（§3.1 の可逆性）。
    pub fn remove(&mut self, project_id: &str) {
        if self.projects.remove(project_id).is_some() {
            let dir = workspace::project_dir(project_id);
            if let Err(e) = std::fs::remove_dir_all(&dir)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!("project dir 削除失敗: {e}");
            }
        }
    }

    /// 全プロジェクトを last_active 降順で返す（一覧 UI 用）。
    pub fn list(&self) -> Vec<ProjectRow> {
        let mut v: Vec<_> = self
            .projects
            .iter()
            .map(|(id, r)| ProjectRow {
                id: id.clone(),
                name: r.display_name(),
                engine: r.echoes.engine.clone().unwrap_or_else(|| "claude".into()),
                last_active_ms: r.echoes.last_active_ms,
                available: r.case_readable,
            })
            .collect();
        v.sort_by_key(|row| std::cmp::Reverse(row.last_active_ms));
        v
    }

    /// project.json を書き出す — 案件フォルダがあれば `<案件>/GFP/`（§2.1）、無ければ Library 側の
    /// 旧配置（[`workspace::local_project_kdl`]）。後者は「案件フォルダ無しで作られたレコードが
    /// 再起動で名前を失う」を防ぐため（レビュー指摘 F）。`available` は別（`case_readable`）。
    fn save_project(&self, project_id: &str) -> bool {
        let Some(rec) = self.projects.get(project_id) else {
            return false;
        };
        let Some(project) = rec.project.as_ref() else {
            return false;
        };
        let path = match rec.echoes.case_dir.as_deref() {
            Some(case_dir) => workspace::case_project_kdl(case_dir),
            None => workspace::local_project_kdl(project_id),
        };
        if let Err(error) = read_project_result(&path) {
            tracing::warn!("案件モデルの形が読めないため保存しません: {error}");
            return false;
        }
        if let Err(e) =
            project_file(&path).save(&serde_json::to_value(project).expect("Projectの値への変換"))
        {
            tracing::warn!("案件正本の保存失敗: {e}");
            return false;
        }
        true
    }

    /// echoes.json（L4 状態）を書き出す。
    fn save_echoes(&self, project_id: &str) {
        let Some(rec) = self.projects.get(project_id) else {
            return;
        };
        if let Err(e) = write_echoes(&workspace::echoes_kdl(project_id), &rec.echoes) {
            tracing::warn!("echoes.json 保存失敗: {e}");
        }
    }
}

/// 案件正本の共通reader/writer。JSONのパスを互換identityとして使う。
fn project_file(path: &std::path::Path) -> gfp_case_store::store::CaseFile {
    let mut file = gfp_case_store::store::CaseFile::new(path, gfp_case_store::codec::Kind::Project)
        .with_locks(workspace::root().join("locks"));
    if let Some(parent) = path.parent()
        && parent.file_name().is_some_and(|n| n == "GFP")
        && let Some(case) = parent.parent()
    {
        file = file.scoped(case);
    }
    file
}

fn read_project_result(path: &std::path::Path) -> anyhow::Result<Option<Project>> {
    let Some(value) = project_file(path).read_value()? else {
        return Ok(None);
    };
    Ok(Some(serde_json::from_value(value)?))
}

fn read_project(path: &std::path::Path) -> Option<Project> {
    match read_project_result(path) {
        Ok(project) => project,
        Err(error) => {
            tracing::warn!(path=%path.display(), "案件正本を読めない: {error}");
            None
        }
    }
}

fn write_echoes(path: &std::path::Path, value: &EchoesState) -> anyhow::Result<()> {
    let file = gfp_case_store::store::CaseFile::new(path, gfp_case_store::codec::Kind::Echoes);
    if let Some(prior) = file.read_value()? {
        serde_json::from_value::<EchoesState>(prior)?;
    }
    file.save(&serde_json::to_value(value)?)
}

#[cfg(test)]
fn write_json<T: Serialize>(path: &std::path::Path, value: &T) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // temp + rename でアトミックに（S2 でチャットの開閉のたびに echoes.json を書き直すようになった。
    // 書きかけで落ちると `load` が parse できず project が一覧から消える = 案件フォルダと会話 id への
    // 錨を失う。`SourcesLedger::save` と同じ流儀、レビュー指摘）。
    let tmp = path.with_extension(format!("json.tmp-{}", uuid::Uuid::now_v7()));
    std::fs::write(&tmp, serde_json::to_string_pretty(value)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// UNIX epoch millis（時計後退時は 0 に倒す）。
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// [`super::event::EchoesEvent::SessionInit`] の session_id を [`ProjectStore`] に記録する
/// [`SessionRecorder`]。host は `record(project, lane, session_id)` を呼び、app.rs は
/// `project` に **project_id** を入れて spawn する（cwd = physical dir とは別値）。
#[derive(Debug)]
pub struct StoreRecorder {
    store: Arc<Mutex<ProjectStore>>,
    scope: Option<(String, Option<String>, Option<String>)>,
}

impl StoreRecorder {
    pub fn new(store: Arc<Mutex<ProjectStore>>) -> Self {
        Self { store, scope: None }
    }
}

impl StoreRecorder {
    /// hostを起動した会話に記録先を固定する。旧hostの遅延通知は現会話へ書かない。
    pub fn bound(store: Arc<Mutex<ProjectStore>>, project_id: &str) -> Self {
        let view = store.lock().ok().and_then(|s| s.view(project_id));
        let scope = Some((
            project_id.to_string(),
            view.as_ref().and_then(|v| v.engine.clone()),
            view.and_then(|v| v.conversation_key),
        ));
        Self { store, scope }
    }
    fn accepts(&self, store: &ProjectStore, project: &str) -> bool {
        let Some((id, engine, key)) = &self.scope else {
            return true;
        };
        id == project
            && store
                .view(project)
                .is_some_and(|v| &v.engine == engine && &v.conversation_key == key)
    }
}

impl SessionRecorder for StoreRecorder {
    fn record(&self, project: &str, _lane: &str, session_id: &str) {
        if let Ok(mut s) = self.store.lock()
            && self.accepts(&s, project)
        {
            s.record_session(project, session_id);
        }
    }

    fn clear(&self, project: &str, _lane: &str) {
        if let Ok(mut s) = self.store.lock()
            && self.accepts(&s, project)
        {
            s.clear_session_id(project);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_echoes_are_kdl_and_keep_conversation_on_reload() {
        with_tmp_root(|_| {
            let mut store = ProjectStore::load();
            let id = store.create("KDL管理情報", Some("codex"), None);
            store.record_session(&id, "thread-kdl");
            assert!(workspace::echoes_kdl(&id).with_extension("kdl").is_file());
            assert!(workspace::echoes_kdl(&id).is_file());
            assert_eq!(
                ProjectStore::load().view(&id).unwrap().session_id,
                "thread-kdl"
            );
        });
    }

    /// root を呼出スレッド内だけ tmp に向けて実行する。
    fn with_tmp_root(f: impl FnOnce(&std::path::Path)) {
        let tmp = tempfile::tempdir().expect("tempdir");
        workspace::with_env_root(tmp.path(), || f(tmp.path()));
    }

    #[test]
    fn selection_is_per_conversation_and_disk_failure_preserves_memory() {
        use super::super::EngineKind;
        use agent_chat_protocol::codex_settings::CodexSelection;
        with_tmp_root(|_| {
            let mut store = ProjectStore::load();
            let id = store.create("settings", Some("codex"), None);
            let selection = CodexSelection {
                model: "fixture".into(),
                effort: "high".into(),
            };
            store
                .set_codex_selection(&id, "legacy", selection.clone())
                .unwrap();
            assert_eq!(
                ProjectStore::load().view(&id).unwrap().codex_selection,
                Some(selection.clone())
            );
            store.switch_engine(&id, EngineKind::Claude).unwrap();
            assert!(
                store
                    .set_codex_selection(&id, "legacy", selection.clone())
                    .is_err()
            );
            store.switch_engine(&id, EngineKind::Codex).unwrap();
            let view = store.view(&id).unwrap();
            assert!(view.codex_selection.is_none());
            assert!(
                store
                    .set_codex_selection(&id, "legacy", selection.clone())
                    .is_err()
            );
            let key = view.conversation_key.unwrap();
            store
                .set_codex_selection(&id, &key, selection.clone())
                .unwrap();
            let path = workspace::echoes_kdl(&id);
            std::fs::rename(&path, path.with_extension("backup")).unwrap();
            std::fs::create_dir(&path).unwrap();
            assert!(
                store
                    .set_codex_selection(
                        &id,
                        &key,
                        CodexSelection {
                            model: "other".into(),
                            effort: "low".into()
                        }
                    )
                    .is_err()
            );
            assert_eq!(store.view(&id).unwrap().codex_selection, Some(selection));
        });
    }

    #[test]
    fn session_model_selection_survives_roundtrip() {
        let value = serde_json::json!({"id":"thread", "last_active":0,
            "codex_selection":{"model":"fixture", "effort":"high"}});
        let session: SessionMeta = serde_json::from_value(value).unwrap();
        assert_eq!(
            serde_json::to_value(session).unwrap()["codex_selection"]["model"],
            "fixture"
        );
    }

    #[test]
    fn codex_permission_is_per_conversation_and_rejects_stale_changes() {
        use super::super::{EngineKind, codex_permissions::CodexPermission};
        with_tmp_root(|_| {
            let mut store = ProjectStore::load();
            let fresh = store.create("fresh", Some("codex"), None);
            store
                .set_codex_permission(&fresh, "legacy", CodexPermission::Ask)
                .unwrap();
            assert_eq!(
                store.view(&fresh).unwrap().codex_permission,
                CodexPermission::Ask
            );
            store.record_session(&fresh, "fresh-thread");
            assert_eq!(
                store.view(&fresh).unwrap().codex_permission,
                CodexPermission::Ask
            );
            let id = store.create("permissions", Some("claude"), None);
            store.switch_engine(&id, EngineKind::Codex).unwrap();
            let key = store.view(&id).unwrap().conversation_key.unwrap();
            store
                .set_codex_permission(&id, &key, CodexPermission::FullAccess)
                .unwrap();
            assert_eq!(
                ProjectStore::load().view(&id).unwrap().codex_permission,
                CodexPermission::FullAccess
            );
            store.switch_engine(&id, EngineKind::Claude).unwrap();
            store.switch_engine(&id, EngineKind::Codex).unwrap();
            assert_eq!(
                store.view(&id).unwrap().codex_permission,
                CodexPermission::Standard
            );
            assert!(
                store
                    .set_codex_permission(&id, &key, CodexPermission::FullAccess)
                    .is_err()
            );
        });
    }

    #[test]
    fn retired_recorder_cannot_overwrite_new_conversation() {
        with_tmp_root(|_| {
            let mut original = ProjectStore::load();
            let id = original.create("案件", Some("claude"), None);
            let shared = Arc::new(Mutex::new(original));
            let old = StoreRecorder::bound(shared.clone(), &id);
            old.record(&id, "chat", "original");
            shared
                .lock()
                .unwrap()
                .switch_engine(&id, super::super::EngineKind::Codex)
                .unwrap();
            shared.lock().unwrap().record_session(&id, "new-thread");
            old.record(&id, "chat", "late-old");
            old.clear(&id, "chat");
            assert_eq!(
                shared.lock().unwrap().view(&id).unwrap().session_id,
                "new-thread"
            );
        });
    }

    // 設計記録: Agent の乗り換えは案件を保ち、会話だけを区切る。
    #[test]
    fn switch_engine_preserves_history_and_project_data() {
        with_tmp_root(|_| {
            let mut store = ProjectStore::load();
            let id = store.create("案件", Some("claude"), None);
            store.record_session(&id, "claude-old");
            assert!(
                store
                    .switch_engine(&id, super::super::EngineKind::Codex)
                    .unwrap()
            );
            let view = store.view(&id).unwrap();
            assert_eq!(view.engine.as_deref(), Some("codex"));
            assert_eq!(view.session_id, "");
            assert_eq!(view.name, "案件");
            store.record_session(&id, "codex-new");
            assert!(
                store
                    .switch_engine(&id, super::super::EngineKind::Claude)
                    .unwrap()
            );
            let raw = gfp_case_store::store::CaseFile::new(
                workspace::echoes_kdl(&id),
                gfp_case_store::codec::Kind::Echoes,
            )
            .read_value()
            .unwrap()
            .unwrap();
            assert_eq!(raw["sessions"][1]["id"], "codex-new");
            assert_eq!(raw["sessions"][1]["engine"], "codex");
            assert_eq!(raw["sessions"][2]["id"], "claude-old");
            assert_eq!(raw["sessions"][2]["engine"], "claude");
            assert_eq!(ProjectStore::load().view(&id).unwrap().session_id, "");
            assert!(
                !store
                    .switch_engine(&id, super::super::EngineKind::Claude)
                    .unwrap()
            );
        });
    }

    #[test]
    fn new_conversation_keeps_model_selection_but_resets_permission() {
        with_tmp_root(|_| {
            use crate::echoes::codex_permissions::CodexPermission;
            use agent_chat_protocol::codex_settings::CodexSelection;
            let mut store = ProjectStore::load();
            let id = store.create("案件", Some("codex"), None);
            let selection = CodexSelection {
                model: "fixture".into(),
                effort: "high".into(),
            };
            store
                .set_codex_selection(&id, "legacy", selection.clone())
                .unwrap();
            store
                .set_codex_permission(&id, "legacy", CodexPermission::FullAccess)
                .unwrap();
            store.new_conversation(&id, "legacy").unwrap();
            let view = store.view(&id).unwrap();
            assert_eq!(view.codex_selection, Some(selection.clone()));
            assert_eq!(view.codex_permission, CodexPermission::default());
            assert_eq!(store.conversations(&id)[1].codex_selection, Some(selection));
            assert_eq!(
                store.conversations(&id)[1].codex_permission,
                CodexPermission::FullAccess
            );
        });
    }

    #[test]
    fn new_conversation_keeps_case_history_and_rejects_duplicate() {
        with_tmp_root(|root| {
            let case = case_folder(root, "案件");
            let mut store = ProjectStore::load();
            let id = store.create("案件", Some("codex"), Some(case.clone()));
            store.record_session(&id, "old-thread");
            let old = store.view(&id).unwrap();
            let project = std::fs::read(case.join("GFP/project.kdl")).unwrap();
            let replay = workspace::replay_log_path(&id);
            std::fs::create_dir_all(replay.parent().unwrap()).unwrap();
            std::fs::write(&replay, "旧会話の履歴").unwrap();
            store.new_conversation(&id, "legacy").unwrap();
            let view = store.view(&id).unwrap();
            assert_eq!(view.engine, old.engine);
            assert_eq!(view.case_dir, old.case_dir);
            assert!(view.session_id.is_empty());
            assert!(view.conversation_key.is_some());
            assert_eq!(store.conversations(&id)[1].id, "old-thread");
            assert_eq!(
                std::fs::read(case.join("GFP/project.kdl")).unwrap(),
                project
            );
            assert_eq!(std::fs::read_to_string(replay).unwrap(), "旧会話の履歴");
            assert!(store.new_conversation(&id, "legacy").is_err());
            let loaded = ProjectStore::load();
            assert_eq!(
                loaded.view(&id).unwrap().conversation_key,
                view.conversation_key
            );
            assert_eq!(loaded.conversations(&id).len(), 2);
        });
    }

    #[test]
    fn new_conversation_save_failure_keeps_old_thread() {
        with_tmp_root(|_| {
            let mut store = ProjectStore::load();
            let id = store.create("案件", Some("codex"), None);
            store.record_session(&id, "old-thread");
            let path = workspace::echoes_kdl(&id);
            std::fs::rename(&path, path.with_extension("backup")).unwrap();
            std::fs::create_dir(&path).unwrap();
            assert!(store.new_conversation(&id, "legacy").is_err());
            assert_eq!(store.view(&id).unwrap().session_id, "old-thread");
            assert_eq!(store.conversations(&id).len(), 1);
        });
    }

    #[test]
    fn switch_engine_save_failure_keeps_current_conversation() {
        let mut failed = false;
        let mut engine = None;
        with_tmp_root(|_| {
            let mut store = ProjectStore::load();
            let id = store.create("案件", Some("claude"), None);
            store.record_session(&id, "old");
            let path = workspace::echoes_kdl(&id);
            std::fs::rename(&path, path.with_extension("backup")).unwrap();
            std::fs::create_dir(&path).unwrap();
            failed = store
                .switch_engine(&id, super::super::EngineKind::Codex)
                .is_err();
            engine = store.view(&id).unwrap().engine;
        });
        assert!(failed);
        assert_eq!(engine.as_deref(), Some("claude"));
    }

    /// create → view → disk 永続（別 load で復元）の roundtrip。project.json は cad-core として読める。
    #[test]
    fn create_persists_and_reloads_as_cad_core_project() {
        with_tmp_root(|root| {
            let case = case_folder(root, "サンプル施設");
            let id = {
                let mut store = ProjectStore::load();
                let id = store.create("サンプル施設", Some("codex"), Some(case.clone()));
                let v = store.view(&id).expect("view");
                assert_eq!(v.name, "サンプル施設");
                assert_eq!(v.engine.as_deref(), Some("codex"));
                assert_eq!(v.session_id, "", "作成直後は session 無し");
                id
            };
            // 検収条件 5: project.json が cad_core::Project として読める（背骨との接続）。
            // 置き場は **案件フォルダ側**（`docs/PROJECT-LAYOUT.md` §2.1）。
            let raw = std::fs::read_to_string(case.join("GFP").join("project.kdl"))
                .expect("project.json");
            let p: Project = serde_json::from_value(
                gfp_case_store::codec::decode(gfp_case_store::codec::Kind::Project, &raw).unwrap(),
            )
            .expect("cad_core::Project デシリアライズ");
            assert_eq!(p.name, "サンプル施設");
            assert_eq!(
                p.id.to_string(),
                id,
                "Library の錨ディレクトリ名 = Project.id"
            );

            // 別インスタンスの load で復元される。
            let store2 = ProjectStore::load();
            assert_eq!(store2.view(&id).unwrap().engine.as_deref(), Some("codex"));
        });
    }

    /// 検収条件 4: 同名プロジェクトを 2 つ作れる（日本語名。#51 の再来が構造的に不可能）。
    #[test]
    fn same_name_projects_coexist() {
        with_tmp_root(|_| {
            let mut store = ProjectStore::load();
            let a = store.create("サンプル店舗", None, None);
            let b = store.create("サンプル店舗", None, None);
            assert_ne!(a, b, "同名でも別 id");
            assert_eq!(store.list().len(), 2, "両方が独立して存在");
        });
    }

    // 設計記録: 保存失敗した画面状態を次回の復元値にしない。
    #[test]
    fn pane_save_failure_keeps_the_last_committed_state() {
        let mut actual = None;
        let mut failed = false;
        with_tmp_root(|_| {
            let mut store = ProjectStore::load();
            let id = store.create("p", None, None);
            let path = workspace::echoes_kdl(&id);
            std::fs::rename(&path, path.with_extension("backup")).unwrap();
            std::fs::create_dir(&path).unwrap();
            let result = store.set_pane_state(
                &id,
                PaneState {
                    last_screen: Some("deliver".into()),
                    companion_open: true,
                    companion_side: "left".into(),
                    estimate_step: None,
                    estimate_session_id: None,
                    cad_step: None,
                },
            );
            failed = result.is_err();
            actual = Some(store.view(&id).unwrap().pane);
        });
        assert!(failed, "保存失敗を呼び出し側へ返す");
        assert_eq!(actual, Some(None));
    }

    /// S2: 画面 state は project 単位で永続し、別 load で復元される。同じ値の再送は変化なし。
    #[test]
    fn pane_state_persists_per_project() {
        with_tmp_root(|_| {
            let mut store = ProjectStore::load();
            let id = store.create("p", None, None);
            assert!(store.view(&id).unwrap().pane.is_none(), "未記録");
            let pane = PaneState {
                last_screen: Some("estimate".into()),
                companion_open: true,
                companion_side: "left".into(),
                estimate_step: None,
                estimate_session_id: None,
                cad_step: None,
            };
            assert!(store.set_pane_state(&id, pane.clone()).unwrap());
            assert!(
                !store.set_pane_state(&id, pane.clone()).unwrap(),
                "同じ値は書かない"
            );
            assert!(
                store.set_pane_state("nope", pane.clone()).is_err(),
                "未知の project は失敗を返す"
            );
            assert_eq!(store.view(&id).unwrap().pane, Some(pane.clone()));
            let store2 = ProjectStore::load();
            assert_eq!(store2.view(&id).unwrap().pane, Some(pane), "別 load で復元");
            // 他のフィールドを壊さない（case_dir / session）
            let mut store3 = ProjectStore::load();
            store3.record_session(&id, "sid-1");
            assert!(
                store3
                    .set_pane_state(
                        &id,
                        PaneState {
                            last_screen: None,
                            companion_open: false,
                            companion_side: "right".into(),
                            estimate_step: None,
                            estimate_session_id: None,
                            cad_step: None,
                        }
                    )
                    .unwrap()
            );
            let v = ProjectStore::load().view(&id).unwrap();
            assert_eq!(
                v.session_id, "sid-1",
                "pane の書き込みで session が消えない"
            );
            assert_eq!(v.pane.unwrap().last_screen, None, "未 pin は None");
        });
    }

    /// S2: `companion_side` / `last_screen` を欠いた記録も読める（既定 right / None）。`pane` キーの無い
    /// 旧 echoes.json は None。
    #[test]
    fn pane_state_defaults_missing_fields() {
        let p: PaneState = serde_json::from_str(r#"{"last_screen": "sources"}"#).unwrap();
        assert_eq!(p.companion_side, "right");
        assert!(!p.companion_open);
        let p: PaneState = serde_json::from_str(r#"{"companion_open": true}"#).unwrap();
        assert_eq!(p.last_screen, None);
        let e: EchoesState =
            serde_json::from_str(r#"{"engine":"claude","sessions":[],"last_active_ms":1}"#)
                .unwrap();
        assert!(e.pane.is_none(), "旧 echoes.json は pane 無し");
    }

    /// S2: echoes.json の書き込みは temp + rename（残骸なし、壊れた瞬間が無い）。
    #[test]
    fn echoes_kdl_is_written_atomically() {
        with_tmp_root(|_| {
            let mut store = ProjectStore::load();
            let id = store.create("p", None, None);
            store
                .set_pane_state(
                    &id,
                    PaneState {
                        last_screen: Some("deliver".into()),
                        companion_open: true,
                        companion_side: "right".into(),
                        estimate_step: None,
                        estimate_session_id: None,
                        cad_step: None,
                    },
                )
                .unwrap();
            let dir = workspace::project_dir(&id);
            let leftovers: Vec<_> = std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.contains(".tmp-"))
                .collect();
            assert!(leftovers.is_empty(), "temp の残骸なし: {leftovers:?}");
        });
    }

    /// record_session は current（先頭）を埋め、会話刷新は同スロットを上書きする。
    #[test]
    fn record_session_fills_current_and_overwrites() {
        with_tmp_root(|_| {
            let mut store = ProjectStore::load();
            let id = store.create("p", None, None);
            store.record_session(&id, "sid-1");
            assert_eq!(store.view(&id).unwrap().session_id, "sid-1");
            // 会話刷新（新 id）は current を上書き（sessions は増やさない = P1 単一）。
            store.record_session(&id, "sid-2");
            assert_eq!(store.view(&id).unwrap().session_id, "sid-2");
        });
    }

    /// clear_session_id は id だけ空にし、name / engine / model は残す（self-heal 経路）。
    #[test]
    fn clear_session_id_keeps_project() {
        with_tmp_root(|_| {
            let mut store = ProjectStore::load();
            let id = store.create("p", Some("codex"), None);
            store.record_session(&id, "thread-1");
            store.set_model(&id, Some("gpt".into()));

            store.clear_session_id(&id);
            let v = store.view(&id).unwrap();
            assert_eq!(v.session_id, "", "id は破棄");
            assert_eq!(v.name, "p", "name は残る");
            assert_eq!(v.engine.as_deref(), Some("codex"), "engine は残る");
            assert_eq!(v.model.as_deref(), Some("gpt"), "model は残る");
        });
    }

    /// 検収条件 3: rename してもセッションが生き残る（identity が path から独立）。
    #[test]
    fn rename_preserves_session() {
        with_tmp_root(|root| {
            let case = case_folder(root, "旧名の案件フォルダ");
            let id = {
                let mut store = ProjectStore::load();
                let id = store.create("旧名", None, Some(case));
                store.record_session(&id, "sid-keep");
                store.rename(&id, "新名");
                assert_eq!(store.view(&id).unwrap().name, "新名");
                assert_eq!(store.view(&id).unwrap().session_id, "sid-keep");
                id
            };
            // disk からの再 load でも会話 id が残る（path は id のまま = 引っ越さない）。
            let store2 = ProjectStore::load();
            let v = store2.view(&id).expect("rename 後も存在");
            assert_eq!(v.name, "新名");
            assert_eq!(v.session_id, "sid-keep");
        });
    }

    /// set_model は project レベルで更新・永続する。None で明示クリアもできる。
    #[test]
    fn set_model_updates_and_clears() {
        with_tmp_root(|_| {
            let mut store = ProjectStore::load();
            let id = store.create("p", None, None);
            store.set_model(&id, Some("fable".into()));
            assert_eq!(store.view(&id).unwrap().model.as_deref(), Some("fable"));
            store.set_model(&id, None);
            assert_eq!(store.view(&id).unwrap().model, None);
        });
    }

    /// 案件フォルダを 1 つ作り、その path を返すテスト補助。
    fn case_folder(parent: &std::path::Path, name: &str) -> PathBuf {
        let dir = parent.join(name);
        std::fs::create_dir_all(&dir).expect("案件フォルダ");
        dir
    }

    #[test]
    fn unreadable_project_is_not_overwritten_or_reported_available() {
        with_tmp_root(|root| {
            let case = case_folder(root, "broken");
            std::fs::create_dir_all(case.join("GFP")).unwrap();
            let path = case.join("GFP/project.json");
            std::fs::write(&path, "{}").unwrap();
            let mut store = ProjectStore::load();
            let id = store.create("新規で覆わない", None, Some(case.clone()));
            assert!(!store.view(&id).unwrap().available);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}");
            store.rename(&id, "名前変更でも覆わない");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}");

            let original = Project::new("旧配置に残す");
            let old_id = original.id.to_string();
            write_json(&workspace::local_project_kdl(&old_id), &original).unwrap();
            write_echoes(&workspace::echoes_kdl(&old_id), &EchoesState::default()).unwrap();
            let mut store = ProjectStore::load();
            store.set_case_dir(&old_id, case);
            assert!(!store.view(&old_id).unwrap().available);
            assert!(workspace::local_project_kdl(&old_id).is_file());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}");
        });
    }

    /// **create は `<案件>/GFP/project.json` に書く**（Library 側ではない、§2.1）。
    ///
    /// 案件フォルダごとコピーすれば案件が復元できる、という性質はここから来る。
    #[test]
    fn create_writes_project_kdl_into_case_gfp_dir() {
        with_tmp_root(|root| {
            let case = case_folder(root, "架空製作所第1工場");
            let mut store = ProjectStore::load();
            let id = store.create("架空製作所第1工場", None, Some(case.clone()));
            assert!(
                case.join("GFP/project.kdl").is_file(),
                "案件モデルの新規正本はKDL"
            );

            assert!(
                !case.join("GFP").join("project.json").exists(),
                "新規保存では旧JSONパスを作らない"
            );
            assert!(
                !workspace::project_dir(&id).join("project.json").exists(),
                "Library 側には project.json を置かない"
            );
            assert!(
                workspace::echoes_kdl(&id).exists(),
                "Library 側には echoes.json（錨）だけ置く"
            );
        });
    }

    /// **2 段読み**: Library の echoes.json → case_dir → 案件側 project.json（§4.2）。
    #[test]
    fn load_reads_name_from_case_folder_via_case_dir() {
        with_tmp_root(|root| {
            let case = case_folder(root, "サンプル施設改修");
            let id = ProjectStore::load().create("サンプル施設改修", None, Some(case.clone()));

            let reloaded = ProjectStore::load();
            let v = reloaded.view(&id).expect("再 load で復元");
            assert_eq!(v.name, "サンプル施設改修");
            assert_eq!(v.case_dir.as_deref(), Some(case.as_path()));
            assert!(v.available, "案件フォルダが読めている");
        });
    }

    /// **案件フォルダが消えてもレコードを消さない**（§4.2）。
    ///
    /// Box オフライン / 外付け未接続 / Drive のアカウントを外した、で普通に起こる。
    /// 消すのは明示操作だけにする。表示名はフォルダ名で代替する（uuid は人に見せない）。
    #[test]
    fn missing_case_folder_keeps_record_as_unavailable() {
        with_tmp_root(|root| {
            let case = case_folder(root, "架空精機工場棟増築");
            let id = ProjectStore::load().create("架空精機工場棟増築", None, Some(case.clone()));
            std::fs::remove_dir_all(&case).expect("案件フォルダを消す");

            let reloaded = ProjectStore::load();
            let rows = reloaded.list();
            assert_eq!(rows.len(), 1, "レコードは残る（消さない）");
            assert!(!rows[0].available, "「見つからない」として出す");
            assert_eq!(
                rows[0].name, "架空精機工場棟増築",
                "表示名はフォルダ名で代替"
            );
            assert_eq!(rows[0].id, id);
        });
    }

    /// 案件フォルダが戻れば、開き直さずとも次の load で復活する（§7-3）。
    #[test]
    fn returning_case_folder_becomes_available_again() {
        with_tmp_root(|root| {
            let case = case_folder(root, "戻ってくる案件");
            let id = ProjectStore::load().create("戻ってくる案件", None, Some(case.clone()));
            let saved = std::fs::read(case.join("GFP").join("project.kdl")).expect("読める");
            std::fs::remove_dir_all(&case).expect("消す");
            assert!(!ProjectStore::load().view(&id).unwrap().available);

            std::fs::create_dir_all(case.join("GFP")).expect("戻す");
            std::fs::write(case.join("GFP").join("project.kdl"), saved).expect("戻す");
            assert!(
                ProjectStore::load().view(&id).unwrap().available,
                "案件フォルダが戻れば復活する"
            );
        });
    }

    /// set_case_dir で付け替えると、その先の project.json を読み直す（§4.2）。
    #[test]
    fn set_case_dir_rereads_project_from_new_folder() {
        with_tmp_root(|root| {
            let a = case_folder(root, "旧フォルダ");
            let mut store = ProjectStore::load();
            let id = store.create("案件A", None, Some(a));

            // 別フォルダに別名の project.json を用意して付け替える（Drive のアカウント移動等）。
            let b = case_folder(root, "新フォルダ");
            std::fs::create_dir_all(b.join("GFP")).expect("GFP/");
            let moved = Project::new("案件A（移動後）");
            std::fs::write(
                b.join("GFP").join("project.kdl"),
                gfp_case_store::codec::encode(
                    gfp_case_store::codec::Kind::Project,
                    &serde_json::to_value(&moved).unwrap(),
                )
                .unwrap(),
            )
            .expect("write");

            store.set_case_dir(&id, b.clone());
            let v = store.view(&id).expect("view");
            assert_eq!(v.name, "案件A（移動後）", "付け替え先の中身を読む");
            assert_eq!(v.case_dir.as_deref(), Some(b.as_path()));
        });
    }

    /// **旧配置（Library 側）の project.json から名前が戻る**（レビュー指摘 E-1）。
    /// L2 移行前のレコードは Library 側に実データを持つ。名前が「(名称不明)」に見えると
    /// 誤削除を誘発する（2026-09-02 に実際に消された）。available は false のまま。
    #[test]
    fn library_project_restores_name_but_stays_unavailable() {
        with_tmp_root(|_| {
            let p = Project::new("架空精機（旧配置）");
            let id = p.id.to_string();
            std::fs::create_dir_all(workspace::project_dir(&id)).unwrap();
            std::fs::write(
                workspace::local_project_kdl(&id).with_extension("kdl"),
                gfp_case_store::codec::encode(
                    gfp_case_store::codec::Kind::Project,
                    &serde_json::to_value(&p).unwrap(),
                )
                .unwrap(),
            )
            .unwrap();
            std::fs::write(
                workspace::echoes_kdl(&id).with_extension("kdl"),
                gfp_case_store::codec::encode(
                    gfp_case_store::codec::Kind::Echoes,
                    &serde_json::from_str(
                        r#"{"engine":"claude","sessions":[],"last_active_ms":1}"#,
                    )
                    .unwrap(),
                )
                .unwrap(),
            )
            .unwrap();
            let rows = ProjectStore::load().list();
            assert_eq!(rows[0].name, "架空精機（旧配置）", "旧配置から名前が戻る");
            assert!(!rows[0].available, "案件フォルダは無いので見つからない");
        });
    }

    /// **再リンク先に project.json が無ければ、持っている Project をそこへ書く = 移行**
    /// （レビュー指摘 D）。移行前レコードの「見つからない」ボタンが本来の対象に効く。
    #[test]
    fn relink_migrates_held_project_into_new_folder() {
        with_tmp_root(|root| {
            // 旧配置だけにあるレコード（= 移行前）。
            let p = Project::new("移行される案件");
            let id = p.id.to_string();
            std::fs::create_dir_all(workspace::project_dir(&id)).unwrap();
            std::fs::write(
                workspace::local_project_kdl(&id).with_extension("kdl"),
                gfp_case_store::codec::encode(
                    gfp_case_store::codec::Kind::Project,
                    &serde_json::to_value(&p).unwrap(),
                )
                .unwrap(),
            )
            .unwrap();
            std::fs::write(
                workspace::echoes_kdl(&id).with_extension("kdl"),
                gfp_case_store::codec::encode(
                    gfp_case_store::codec::Kind::Echoes,
                    &serde_json::from_str(r#"{"sessions":[],"last_active_ms":1}"#).unwrap(),
                )
                .unwrap(),
            )
            .unwrap();
            let mut store = ProjectStore::load();
            assert!(!store.view(&id).unwrap().available);
            let case = case_folder(root, "新しい案件フォルダ");
            store.set_case_dir(&id, case.clone());

            let v = store.view(&id).unwrap();
            assert!(v.available, "再リンクで復活する");
            assert_eq!(v.name, "移行される案件", "名前を保ったまま");
            assert!(
                case.join("GFP").join("project.kdl").exists(),
                "案件側へ書かれた"
            );
            assert!(
                workspace::local_project_kdl(&id)
                    .with_extension("kdl")
                    .is_file(),
                "元の配置のKDLを保全する"
            );
            // 再 load でも案件側から読める。
            assert!(ProjectStore::load().view(&id).unwrap().available);
        });
    }

    /// **既に project.json があるフォルダを選ぶと、それを開く**（レビュー指摘 G）。
    /// 新 uuid で上書きしない。同じ id が既に開いていれば重複を作らない。
    #[test]
    fn create_adopts_kdl_project_and_dedupes() {
        with_tmp_root(|root| {
            let case = case_folder(root, "同僚からコピーした案件");
            let theirs = Project::new("同僚の案件");
            std::fs::create_dir_all(case.join("GFP")).unwrap();
            std::fs::write(
                case.join("GFP").join("project.kdl"),
                gfp_case_store::codec::encode(
                    gfp_case_store::codec::Kind::Project,
                    &serde_json::to_value(&theirs).unwrap(),
                )
                .unwrap(),
            )
            .unwrap();
            let mut store = ProjectStore::load();
            let id = store.create("無視される名前", None, Some(case.clone()));
            assert_eq!(id, theirs.id.to_string(), "既存の id を採用する");
            assert_eq!(store.view(&id).unwrap().name, "同僚の案件");
            assert!(store.view(&id).unwrap().available);

            let again = store.create("二重に開く", None, Some(case));
            assert_eq!(again, id, "同じ案件を 2 度開いても重複しない");
            assert_eq!(store.list().len(), 1);
        });
    }

    /// **案件フォルダ無しで作っても再起動で名前を失わない**（レビュー指摘 F）。
    /// GUI は塞いでいるが IPC は `case_dir` 省略可なので、旧 bundle / 他の呼び元から来る。
    #[test]
    fn create_without_case_dir_survives_reload() {
        with_tmp_root(|_| {
            let id = ProjectStore::load().create("フォルダ無し", None, None);
            let v = ProjectStore::load().view(&id).expect("再 load で残る");
            assert_eq!(v.name, "フォルダ無し", "旧配置から名前が戻る");
            assert!(!v.available, "案件フォルダは無いので見つからない");
        });
    }

    /// **旧 `data_dirs` を持つ echoes.json を読んでも落ちない**（L2 の後方互換）。
    ///
    /// 廃止したフィールドだが、L1 以前に作られた JSON がディスクに残っている。
    /// 読めずにレコードごと消えると、ユーザーからはプロジェクトが消失したように見える。
    #[test]
    fn kdl_echoes_with_data_dirs_still_loads() {
        with_tmp_root(|_| {
            let id = "0198f3a2-7c41-7000-8000-0000000000ff";
            let legacy = r#"{"engine":"claude","data_dirs":["/dropbox/a","/nas/b"],
                             "sessions":[],"last_active_ms":1}"#;
            std::fs::create_dir_all(workspace::project_dir(id)).expect("dir");
            std::fs::write(
                workspace::echoes_kdl(id).with_extension("kdl"),
                gfp_case_store::codec::encode(
                    gfp_case_store::codec::Kind::Echoes,
                    &serde_json::from_str(legacy).unwrap(),
                )
                .unwrap(),
            )
            .expect("write");

            let store = ProjectStore::load();
            let rows = store.list();
            assert_eq!(rows.len(), 1, "明示変換した旧データもレコードとして読める");
            assert!(!rows[0].available, "case_dir が無いので「見つからない」");
        });
    }

    /// **名前を直してから削除 → 同じ案件フォルダを追加し直すと、直した名前で開く**（2026-09-29）。
    ///
    /// 追加し直しは既存の `<案件>/GFP/project.json` を採用する（移動した案件を開き直すための仕様）ので、
    /// 追加時に入力した名前は使われない。付け間違えた名前は rename で案件フォルダ側に書き戻す。
    #[test]
    fn rename_is_written_to_case_and_survives_remove_and_readd() {
        with_tmp_root(|root| {
            let case = case_folder(root, "中央町");
            let mut store = ProjectStore::load();
            let id = store.create("あ", None, Some(case.clone()));
            store.rename(&id, "（仮称）中央町複合施設新築工事");

            let raw = std::fs::read_to_string(case.join("GFP").join("project.kdl"))
                .expect("project.json");
            assert!(
                raw.contains("（仮称）中央町複合施設新築工事"),
                "案件フォルダ側に書く: {raw}"
            );

            store.remove(&id);
            let again = store.create("別の名前", None, Some(case.clone()));
            assert_eq!(again, id, "同じ案件として開く");
            assert_eq!(
                store.view(&again).expect("view").name,
                "（仮称）中央町複合施設新築工事"
            );
        });
    }

    /// remove はディレクトリごと消す（list から消え、再 load でも復活しない）。
    #[test]
    fn remove_deletes_dir() {
        with_tmp_root(|root| {
            let mut store = ProjectStore::load();
            let id = store.create("p", None, None);
            assert!(root.join("projects").join(&id).exists());
            store.remove(&id);
            assert!(store.view(&id).is_none());
            assert!(!root.join("projects").join(&id).exists(), "dir も消える");
            assert!(ProjectStore::load().view(&id).is_none());
        });
    }

    /// StoreRecorder は project_id キーで record_session を呼ぶ（host → store の seam）。
    #[test]
    fn recorder_records_under_project_id() {
        with_tmp_root(|_| {
            let id = {
                let mut s = ProjectStore::load();
                s.create("p", None, None)
            };
            let store = Arc::new(Mutex::new(ProjectStore::load()));
            let rec = StoreRecorder::new(store.clone());
            rec.record(&id, "chat", "sid-xyz");
            assert_eq!(
                store.lock().unwrap().view(&id).unwrap().session_id,
                "sid-xyz"
            );
        });
    }
}
