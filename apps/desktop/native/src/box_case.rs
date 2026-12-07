//! Box Drive 等で選択された案件フォルダのローカル登録と `GFP/box-source.kdl` 型契約。
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Serialize, Deserialize)]
pub struct Source {
    pub folder_id: String,
    pub name: String,
    pub received_at: String,
    pub files: Vec<ReceivedFile>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ReceivedFile {
    pub id: String,
    pub version_id: String,
    pub source_path: String,
    pub local_path: String,
    pub size: u64,
    pub sha256: String,
    pub reference_only: bool,
}

pub struct Prepared {
    pub name: String,
    pub path: PathBuf,
    pub reused: bool,
}

impl Prepared {
    /// 選択された案件フォルダを検証・初期化し、ProjectStore に登録する。
    pub fn register(
        &self,
        store: &mut crate::echoes::ProjectStore,
        engine: &str,
    ) -> Result<String, String> {
        let checked = crate::case_setup::inspect(&self.path)
            .map_err(|e| format!("案件を開けません: {e:#}"))?;
        crate::case_setup::prepare(&self.path, &self.name, &checked.fingerprint, false)
            .map_err(|e| format!("案件を準備できません: {e:#}"))?;
        // 旧経路で「見つからない」となった行も、同じフォルダなら会話を保って再利用する。
        let target = self.path.canonicalize().map_err(|e| e.to_string())?;
        let matching: Vec<_> = store
            .list()
            .into_iter()
            .filter_map(|row| {
                store
                    .view(&row.id)
                    .and_then(|view| view.case_dir)
                    .and_then(|path| path.canonicalize().ok())
                    .filter(|path| *path == target)
                    .map(|_| row.id)
            })
            .collect();
        let id = match matching.as_slice() {
            [] => store.create(&self.name, Some(engine), Some(self.path.clone())),
            [id] => {
                store.set_case_dir(id, self.path.clone());
                id.clone()
            }
            _ => {
                return Err(
                    "このフォルダが複数の案件として登録されています。既存の案件一覧を確認してください。"
                        .into(),
                );
            }
        };
        if store.view(&id).is_some_and(|project| {
            project.available
                && project
                    .case_dir
                    .as_deref()
                    .and_then(|path| path.canonicalize().ok())
                    == self.path.canonicalize().ok()
        }) {
            Ok(id)
        } else {
            Err("案件を登録できませんでした。同じ案件が別の保存先で登録されている場合は、保存先を確認してから開き直してください。".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::echoes::workspace;

    #[test]
    fn conversion_reuses_a_previously_unavailable_row_and_keeps_its_conversation() {
        let support = tempfile::tempdir().unwrap();
        workspace::with_env_root(support.path(), || {
            let case = tempfile::tempdir().unwrap();
            std::fs::create_dir(case.path().join("GFP")).unwrap();
            let model = cad_core::Project::new("既存案件");
            std::fs::write(
                case.path().join("GFP/project.json"),
                serde_json::to_vec(&model).unwrap(),
            )
            .unwrap();
            let mut store = crate::echoes::ProjectStore::load();
            let old_id = store.create("既存案件", Some("codex"), Some(case.path().into()));
            store.record_session(&old_id, "conversation-before-conversion");
            assert!(!store.view(&old_id).unwrap().available);
            let checked = crate::case_setup::inspect(case.path()).unwrap();
            crate::case_setup::prepare(case.path(), "既存案件", &checked.fingerprint, true)
                .unwrap();
            let prepared = Prepared {
                name: "既存案件".into(),
                path: case.path().into(),
                reused: true,
            };
            assert_eq!(prepared.register(&mut store, "claude").unwrap(), old_id);
            assert_eq!(store.list().len(), 1);
            let restored = crate::echoes::ProjectStore::load();
            let view = restored.view(&old_id).unwrap();
            assert!(view.available);
            assert_eq!(view.session_id, "conversation-before-conversion");
            assert_eq!(view.engine.as_deref(), Some("codex"));
        });
    }

    #[test]
    fn rejected_case_is_never_registered() {
        let support = tempfile::tempdir().unwrap();
        workspace::with_env_root(support.path(), || {
            let case = tempfile::tempdir().unwrap();
            std::fs::create_dir(case.path().join("GFP")).unwrap();
            std::fs::write(case.path().join("GFP/project.json"), "broken").unwrap();
            let prepared = Prepared {
                name: "壊れた案件".into(),
                path: case.path().into(),
                reused: true,
            };
            let mut store = crate::echoes::ProjectStore::load();
            assert!(prepared.register(&mut store, "codex").is_err());
            assert!(store.list().is_empty());
            assert!(crate::echoes::ProjectStore::load().list().is_empty());
        });
    }

    #[test]
    fn kdl_box_source_is_visible_to_workflow() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("GFP")).unwrap();
        std::fs::write(
            dir.path().join("GFP/box-source.kdl"),
            r#"gfp-box-source version=1 {
            folder_id "123"
            name "受領fixture"
            received_at "2026-10-30"
            files type="array"
        }"#,
        )
        .unwrap();
        assert_eq!(
            crate::workflow::execute(dir.path(), crate::workflow::WorkflowAction::Load)
                .unwrap()
                .box_source
                .unwrap()
                .folder_id,
            "123"
        );
    }

    #[test]
    fn received_case_registers_and_reopens_with_kdl_project() {
        let support = tempfile::tempdir().unwrap();
        workspace::with_env_root(support.path(), || {
            let case = tempfile::tempdir().unwrap();
            let prepared = Prepared {
                name: "受領fixture".into(),
                path: case.path().into(),
                reused: false,
            };
            let mut store = crate::echoes::ProjectStore::load();
            let id = prepared
                .register(&mut store, "codex")
                .expect("新規KDL案件を開ける");
            assert!(case.path().join("GFP/project.kdl").is_file());
            assert_eq!(
                prepared
                    .register(&mut crate::echoes::ProjectStore::load(), "codex")
                    .unwrap(),
                id
            );
            std::fs::write(case.path().join("GFP/project.kdl"), "broken").unwrap();
            assert!(
                prepared
                    .register(&mut crate::echoes::ProjectStore::load(), "codex")
                    .is_err()
            );
        });
    }

    #[test]
    fn registration_never_opens_a_different_copy_of_the_same_project() {
        let support = tempfile::tempdir().unwrap();
        workspace::with_env_root(support.path(), || {
            let first = tempfile::tempdir().unwrap();
            let second = tempfile::tempdir().unwrap();
            let mut store = crate::echoes::ProjectStore::load();
            let id = store.create("案件", Some("codex"), Some(first.path().into()));
            std::fs::create_dir(second.path().join("GFP")).unwrap();
            std::fs::copy(
                first.path().join("GFP/project.kdl"),
                second.path().join("GFP/project.kdl"),
            )
            .unwrap();
            let prepared = Prepared {
                name: "案件".into(),
                path: second.path().into(),
                reused: true,
            };
            assert!(prepared.register(&mut store, "codex").is_err());
            assert_eq!(store.view(&id).unwrap().case_dir.unwrap(), first.path());
        });
    }
}
