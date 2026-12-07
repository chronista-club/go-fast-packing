//! 工程へ、同じ読取時点の積算正本を投影する。ファイル I/O はここだけ。
use crate::echoes::workspace;
use std::{collections::HashMap, path::Path};

pub(crate) struct SessionsSnapshot(Result<HashMap<String, serde_json::Value>, String>);

impl SessionsSnapshot {
    pub(crate) fn load(case_dir: &Path) -> Self {
        let path = workspace::case_estimate_dir(case_dir).join("sessions.kdl");
        let file =
            gfp_case_store::store::CaseFile::new(path, gfp_case_store::codec::Kind::Sessions)
                .scoped(case_dir);
        let result = file
            .read()
            .map_err(|e| format!("積算正本を読めない: {e}"))
            .and_then(|raw| match raw {
                Some(raw) => gfp_estimate_core::storage::decode_sessions::<serde_json::Value>(&raw),
                None => Ok(HashMap::new()),
            });
        Self(result)
    }

    pub(crate) fn project<T: serde::de::DeserializeOwned>(
        &self,
    ) -> Result<HashMap<String, T>, String> {
        match &self.0 {
            Ok(values) => values
                .iter()
                .map(|(id, value)| {
                    serde_json::from_value(value.clone())
                        .map(|v| (id.clone(), v))
                        .map_err(|e| format!("積算正本の形が読めない: {e}"))
                })
                .collect(),
            Err(error) => Err(error.clone()),
        }
    }
}

/// 「現在のセッション」の並び: 更新の新しい順（RFC3339 の Z 表記は文字列順 = 時刻順）。同時刻は id で
/// 決定論。
pub(crate) fn cmp_newest_first(
    (a_updated, a_id): (&str, &str),
    (b_updated, b_id): (&str, &str),
) -> std::cmp::Ordering {
    b_updated.cmp(a_updated).then_with(|| a_id.cmp(b_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_and_split_kdl_are_read_without_rewriting() {
        for single_file in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = workspace::case_estimate_dir(dir.path()).join("sessions.kdl");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let original = include_str!("../../../../sample/fixtures/gfp-sessions/sessions.json");
            let file =
                gfp_case_store::store::CaseFile::new(&path, gfp_case_store::codec::Kind::Sessions)
                    .scoped(dir.path());
            if single_file {
                std::fs::write(
                    file.kdl_path(),
                    gfp_case_store::codec::encode(
                        gfp_case_store::codec::Kind::Sessions,
                        &serde_json::from_str(original).unwrap(),
                    )
                    .unwrap(),
                )
                .unwrap();
            } else {
                file.save(&serde_json::from_str(original).unwrap()).unwrap();
            }
            let before = file.read().unwrap();
            let phases = crate::phases::gather(dir.path());
            assert_eq!(phases.sessions[0].revision, 3);
            assert_eq!(file.read().unwrap(), before);
        }
    }

    #[test]
    fn snapshot_keeps_the_revision_read_before_an_atomic_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = workspace::case_estimate_dir(dir.path()).join("sessions.kdl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let body = |revision| {
            serde_json::json!({
                "version": gfp_estimate_core::storage::SESSIONS_VERSION,
                "sessions": {"s1": {"id": "s1", "revision": revision}}
            })
        };
        let file =
            gfp_case_store::store::CaseFile::new(&path, gfp_case_store::codec::Kind::Sessions)
                .scoped(dir.path());
        file.save(&body(1)).unwrap();
        let snapshot = SessionsSnapshot::load(dir.path());
        file.save(&body(2)).unwrap();

        let phases = crate::phases::gather_with_sessions(dir.path(), &snapshot);
        assert_eq!(phases.sessions[0].revision, 1);
        let phases = crate::phases::gather(dir.path());
        assert_eq!(phases.sessions[0].revision, 2);
    }
}
