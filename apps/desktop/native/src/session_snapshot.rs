//! 工程と明細へ、同じ読取時点の積算正本を投影する。ファイル I/O はここだけ。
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
            })
            .map(|mut sessions| {
                for value in sessions.values_mut() {
                    // 旧版の部分集合読取を維持し、完全なモデルが読めるときは
                    // 共有coreで導出flagを更新する。正本やrevisionは変更しない。
                    if let Ok(mut session) = serde_json::from_value::<
                        gfp_estimate_core::session::EstimateSession,
                    >(value.clone())
                    {
                        gfp_estimate_core::session::recompute_derived_flags(&mut session);
                        value["flags"] =
                            serde_json::to_value(session.flags).expect("flagsの値への変換");
                    }
                }
                sessions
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

/// 工程と明細を同じ読取時点から作る。保存の途中で二画面の revision が分かれない。
pub fn gather(case_dir: &Path) -> (crate::phases::PhaseFacts, crate::estimate::EstimateView) {
    let snapshot = SessionsSnapshot::load(case_dir);
    (
        crate::phases::gather_with_sessions(case_dir, &snapshot),
        crate::estimate::gather_with_sessions(&snapshot),
    )
}

/// 「現在のセッション」の並び: 更新の新しい順（RFC3339 の Z 表記は文字列順 = 時刻順）。同時刻は id で
/// 決定論。S2 の工程と S3 の積算 Screen が同じ「現在」を指すよう、比較をここに 1 つだけ置く。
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
    fn derived_flags_are_current_without_rewriting_single_or_split_kdl() {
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
            let (phases, estimate) = gather(dir.path());
            let session = estimate.session.unwrap();
            assert_eq!(session.revision, 3);
            assert_eq!(phases.sessions[0].revision, 3);
            assert!(
                session
                    .flags
                    .iter()
                    .any(|flag| flag.check == "category_checklist")
            );
            assert_eq!(file.read().unwrap(), before);
        }
    }

    #[test]
    fn both_views_keep_the_revision_read_before_an_atomic_replacement() {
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
        let estimate = crate::estimate::gather_with_sessions(&snapshot);
        assert_eq!(phases.sessions[0].revision, 1);
        assert_eq!(estimate.session.unwrap().revision, 1);
        let (phases, estimate) = gather(dir.path());
        assert_eq!(phases.sessions[0].revision, 2);
        assert_eq!(estimate.session.unwrap().revision, 2);
    }
}
