use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use cad_core::Project;
use serde::{Deserialize, Serialize};

use super::host::SessionRecorder;
use super::workspace;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_selection: Option<agent_chat_protocol::codex_settings::CodexSelection>,
    #[serde(default)]
    pub codex_permission: super::codex_permissions::CodexPermission,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default)]
    pub last_active_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneState {
    #[serde(default, alias = "screen", skip_serializing_if = "Option::is_none")]
    pub last_screen: Option<String>,
    #[serde(default)]
    pub companion_open: bool,
    #[serde(default = "default_companion_side")]
    pub companion_side: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate_step: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cad_step: Option<String>,
}

fn default_companion_side() -> String {
    "right".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EchoesState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub case_dir: Option<PathBuf>,
    #[serde(default)]
    pub sessions: Vec<SessionMeta>,
    #[serde(default)]
    pub last_active_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane: Option<PaneState>,
}

impl EchoesState {
    fn current_session_id(&self) -> String {
        self.sessions
            .first()
            .map(|s| s.id.clone())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone)]
struct ProjectRecord {
    project: Option<Project>,
    case_readable: bool,
    echoes: EchoesState,
}

impl ProjectRecord {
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

#[derive(Debug, Clone)]
pub struct ProjectView {
    pub codex_selection: Option<agent_chat_protocol::codex_settings::CodexSelection>,
    pub codex_permission: super::codex_permissions::CodexPermission,
    pub conversation_key: Option<String>,
    pub id: String,
    pub name: String,
    pub engine: Option<String>,
    pub model: Option<String>,
    /// 承認モード（C3、None = 未記録 → 既定 `auto`）。
    pub permission_mode: Option<String>,
    pub session_id: String,
    pub case_dir: Option<PathBuf>,
    pub available: bool,
    pub pane: Option<PaneState>,
}

#[derive(Debug, Clone)]
pub struct ProjectRow {
    pub id: String,
    pub name: String,
    pub engine: String,
    pub last_active_ms: u64,
    pub available: bool,
}

#[derive(Debug, Default)]
pub struct ProjectStore {
    projects: HashMap<String, ProjectRecord>,
}

impl ProjectStore {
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

    pub fn create(
        &mut self,
        name: &str,
        engine: Option<&str>,
        case_dir: Option<PathBuf>,
    ) -> String {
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
        let saved = !adopted && readable && self.save_project(&id);
        if case_dir.is_some()
            && saved
            && let Some(rec) = self.projects.get_mut(&id)
        {
            rec.case_readable = true;
        }
        self.save_echoes(&id);
        id
    }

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

    pub fn switch_engine(
        &mut self,
        project_id: &str,
        engine: super::EngineKind,
    ) -> anyhow::Result<bool> {
        self.start_conversation(project_id, engine, false)
    }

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

    /// 指定キーの会話スレッドを先頭（アクティブ会話）へ切り替える。
    pub fn select_conversation(&mut self, project_id: &str, key: &str) -> anyhow::Result<bool> {
        let rec = self
            .projects
            .get_mut(project_id)
            .ok_or_else(|| anyhow::anyhow!("案件が見つかりません: {project_id}"))?;
        let Some(pos) = rec
            .echoes
            .sessions
            .iter()
            .position(|s| s.key.as_deref().unwrap_or("legacy") == key)
        else {
            return Ok(false);
        };
        if pos == 0 {
            return Ok(false);
        }
        let mut candidate = rec.echoes.clone();
        let chosen = candidate.sessions.remove(pos);
        if let Some(eng) = chosen.engine.clone() {
            candidate.engine = Some(eng);
        }
        candidate.sessions.insert(0, chosen);
        write_echoes(&workspace::echoes_kdl(project_id), &candidate)?;
        rec.echoes = candidate;
        Ok(true)
    }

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

    pub fn clear_session_id(&mut self, project_id: &str) {
        if let Some(rec) = self.projects.get_mut(project_id)
            && let Some(s) = rec.echoes.sessions.first_mut()
        {
            s.id.clear();
            self.save_echoes(project_id);
        }
    }

    pub fn set_model(&mut self, project_id: &str, model: Option<String>) {
        if let Some(rec) = self.projects.get_mut(project_id) {
            rec.echoes.model = model;
            self.save_echoes(project_id);
        }
    }

    pub fn set_permission_mode(&mut self, project_id: &str, mode: Option<String>) {
        if let Some(rec) = self.projects.get_mut(project_id) {
            rec.echoes.permission_mode = mode;
            self.save_echoes(project_id);
        }
    }

    pub fn rename(&mut self, project_id: &str, name: &str) {
        if let Some(rec) = self.projects.get_mut(project_id)
            && let Some(p) = rec.project.as_mut()
        {
            p.name = name.to_string();
            self.save_project(project_id);
        }
    }

    pub fn set_case_dir(&mut self, project_id: &str, case_dir: PathBuf) {
        let Some(rec) = self.projects.get_mut(project_id) else {
            return;
        };
        rec.echoes.case_dir = Some(case_dir.clone());
        match read_project_result(&workspace::case_project_kdl(&case_dir)) {
            Ok(Some(p)) => {
                rec.project = Some(p);
                rec.case_readable = true;
            }
            Ok(None) if rec.project.is_some() => {
                rec.case_readable = false;
                let saved = self.save_project(project_id);
                self.projects.get_mut(project_id).unwrap().case_readable = saved;
                return self.save_echoes(project_id);
            }
            Ok(None) => rec.case_readable = false,
            Err(error) => {
                tracing::warn!("案件正本を読めないため付替先に保存しません: {error}");
                rec.case_readable = false;
            }
        }
        self.save_echoes(project_id);
    }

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
    let tmp = path.with_extension(format!("json.tmp-{}", uuid::Uuid::now_v7()));
    std::fs::write(&tmp, serde_json::to_string_pretty(value)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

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
    fn select_conversation_moves_target_to_front_and_syncs_engine() {
        with_tmp_root(|_| {
            let mut store = ProjectStore::load();
            let id = store.create("案件", Some("claude"), None);
            store.record_session(&id, "claude-1");
            store.new_conversation(&id, "legacy").unwrap();
            let second_key = store.view(&id).unwrap().conversation_key.unwrap();
            assert_eq!(store.conversations(&id).len(), 2);

            // 旧会話 ("legacy") へ切り替え
            assert!(store.select_conversation(&id, "legacy").unwrap());
            assert_eq!(store.view(&id).unwrap().session_id, "claude-1");
            assert_eq!(store.view(&id).unwrap().conversation_key, None);
            // 既に先頭なら false
            assert!(!store.select_conversation(&id, "legacy").unwrap());
            // 再び 2 つ目の会話へ切り替え
            assert!(store.select_conversation(&id, &second_key).unwrap());
            assert_eq!(
                store.view(&id).unwrap().conversation_key.as_deref(),
                Some(second_key.as_str())
            );
            // 存在しないキーは false
            assert!(!store.select_conversation(&id, "nonexistent").unwrap());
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

            let store2 = ProjectStore::load();
            assert_eq!(store2.view(&id).unwrap().engine.as_deref(), Some("codex"));
        });
    }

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

    #[test]
    fn record_session_fills_current_and_overwrites() {
        with_tmp_root(|_| {
            let mut store = ProjectStore::load();
            let id = store.create("p", None, None);
            store.record_session(&id, "sid-1");
            assert_eq!(store.view(&id).unwrap().session_id, "sid-1");
            store.record_session(&id, "sid-2");
            assert_eq!(store.view(&id).unwrap().session_id, "sid-2");
        });
    }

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
            let store2 = ProjectStore::load();
            let v = store2.view(&id).expect("rename 後も存在");
            assert_eq!(v.name, "新名");
            assert_eq!(v.session_id, "sid-keep");
        });
    }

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

    #[test]
    fn set_case_dir_rereads_project_from_new_folder() {
        with_tmp_root(|root| {
            let a = case_folder(root, "旧フォルダ");
            let mut store = ProjectStore::load();
            let id = store.create("案件A", None, Some(a));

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

    #[test]
    fn relink_migrates_held_project_into_new_folder() {
        with_tmp_root(|root| {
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
            assert!(ProjectStore::load().view(&id).unwrap().available);
        });
    }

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

    #[test]
    fn create_without_case_dir_survives_reload() {
        with_tmp_root(|_| {
            let id = ProjectStore::load().create("フォルダ無し", None, None);
            let v = ProjectStore::load().view(&id).expect("再 load で残る");
            assert_eq!(v.name, "フォルダ無し", "旧配置から名前が戻る");
            assert!(!v.available, "案件フォルダは無いので見つからない");
        });
    }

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
