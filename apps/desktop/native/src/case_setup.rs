//! 明示的な案件準備。通常読込に旧形式のfallbackを入れない。
use anyhow::{Context, Result, ensure};
use gfp_case_store::{
    boundary::{self, EntryKind},
    codec::{self, Kind},
    store::CaseFile,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};
const PENDING: &str = "GFP/.setup-pending";
const FILES: &[(&str, Kind)] = &[
    ("sources", Kind::Sources),
    ("estimate/sessions", Kind::Sessions),
    ("tasks", Kind::Tasks),
    ("box-source", Kind::BoxSource),
    ("project", Kind::Project),
];
#[derive(Debug, Clone, serde::Serialize)]
pub struct Inspection {
    pub legacy: bool,
    pub fingerprint: String,
}
struct Input {
    path: PathBuf,
    kind: Kind,
    value: Option<Value>,
    legacy: Option<String>,
    present: bool,
}
fn read(root: &Path, path: &Path) -> Result<String> {
    let mut raw = String::new();
    boundary::open_read(root, path)?
        .take(64 * 1024 * 1024 + 1)
        .read_to_string(&mut raw)?;
    ensure!(
        raw.len() <= 64 * 1024 * 1024,
        "案件ファイルが64 MiBを超えています"
    );
    Ok(raw)
}
fn validate(kind: Kind, value: &Value) -> Result<()> {
    ensure!(value.is_object(), "案件データはobjectが必要です");
    match kind {
        Kind::Project => {
            serde_json::from_value::<cad_core::Project>(value.clone())?;
        }
        Kind::Sources => {
            let ledger: crate::sources::SourcesLedger = serde_json::from_value(value.clone())?;
            ensure!(
                ledger.version == codec::SOURCES_VERSION,
                "未対応の資料台帳の版です"
            );
        }
        Kind::Sessions => {
            let raw = codec::encode(kind, value)?;
            let sessions = gfp_estimate_core::storage::decode_sessions::<
                gfp_estimate_core::session::EstimateSession,
            >(&raw)
            .map_err(anyhow::Error::msg)?;
            for (key, session) in sessions {
                ensure!(key == session.id, "積算案のIDが一致しません");
            }
        }
        Kind::Tasks => {
            let ledger: crate::workflow::TaskLedger = serde_json::from_value(value.clone())?;
            ensure!(ledger.version == 1, "未対応のタスク台帳の版です");
        }
        Kind::BoxSource => {
            serde_json::from_value::<crate::box_case::Source>(value.clone())?;
        }
        _ => unreachable!(),
    }
    Ok(())
}
fn inputs(root: &Path) -> Result<(Inspection, Vec<Input>)> {
    ensure!(root.is_dir(), "案件フォルダが見つかりません");
    ensure!(
        boundary::entry_kind(root, Path::new(PENDING))? == EntryKind::Missing,
        "案件の準備が途中で停止しています。GFP/.setup-backup と元データを確認してください。自動で上書きしません"
    );
    let mut hash = Sha256::new();
    hash.update(root.canonicalize()?.to_string_lossy().as_bytes());
    let mut inputs = Vec::new();
    let mut current = 0;
    let mut legacy = 0;
    for &(name, kind) in FILES {
        let path = PathBuf::from(format!("GFP/{name}.kdl"));
        ensure!(
            boundary::entry_kind(root, &path.with_extension("kdl-migration"))?
                == EntryKind::Missing,
            "以前の変換が未完了です"
        );
        let present = boundary::entry_kind(root, &path)? != EntryKind::Missing;
        let (value, old) = if present {
            current += 1;
            (
                CaseFile::new(root.join(&path), kind)
                    .scoped(root)
                    .read_value()?,
                None,
            )
        } else {
            match boundary::entry_kind(root, &path.with_extension("json"))? {
                EntryKind::Missing => (None, None),
                EntryKind::File => {
                    legacy += 1;
                    let raw = read(root, &path.with_extension("json"))?;
                    (
                        Some(serde_json::from_str(&raw).context("旧JSONを読めません")?),
                        Some(raw),
                    )
                }
                EntryKind::Directory => {
                    anyhow::bail!("旧変換の保存先が残っています。KDL正本を確認してください")
                }
            }
        };
        hash.update(path.to_string_lossy().as_bytes());
        hash.update([u8::from(present)]);
        if let Some(value) = &value {
            validate(kind, value)
                .with_context(|| format!("{} を検査できません", path.display()))?;
            hash.update(serde_json::to_vec(value)?);
        }
        if let Some(raw) = &old {
            hash.update(raw.as_bytes());
        }
        inputs.push(Input {
            path,
            kind,
            value,
            legacy: old,
            present,
        });
    }
    ensure!(
        current == 0 || legacy == 0,
        "現行KDLと未変換JSONが混在しています。上書きせず停止しました"
    );
    Ok((
        Inspection {
            legacy: legacy > 0,
            fingerprint: format!("{:x}", hash.finalize()),
        },
        inputs,
    ))
}
pub fn inspect(root: &Path) -> Result<Inspection> {
    inputs(root).map(|x| x.0)
}
fn write_new(root: &Path, path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = boundary::create_new(root, path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}
pub fn prepare(root: &Path, name: &str, expected: &str, convert: bool) -> Result<()> {
    let (inspection, mut inputs) = inputs(root)?;
    ensure!(
        inspection.fingerprint == expected,
        "確認後に案件が変更されました。もう一度開いて内容を確認してください"
    );
    ensure!(
        !inspection.legacy || convert,
        "旧形式の案件です。変換して開く操作が必要です"
    );
    for input in &mut inputs {
        if input.value.is_none() {
            input.value = match input.kind {
                Kind::Project => Some(serde_json::to_value(cad_core::Project::new(name))?),
                Kind::Sources => Some(serde_json::to_value(
                    crate::sources::SourcesLedger::default(),
                )?),
                Kind::Sessions => {
                    Some(serde_json::json!({"version":codec::SESSIONS_VERSION,"sessions":{}}))
                }
                _ => None,
            };
        }
    }
    let candidates: Vec<_> = inputs
        .iter()
        .filter(|i| !i.present && i.value.is_some())
        .collect();
    if candidates.is_empty() {
        return Ok(());
    }
    // 事前にすべてを変換・照合し、準備中の印を排他的に作ってから書く。
    let encoded = candidates
        .iter()
        .map(|i| -> Result<String> {
            let value = i.value.as_ref().unwrap();
            validate(i.kind, value)?;
            let raw = codec::encode(i.kind, value)?;
            ensure!(
                codec::decode(i.kind, &raw)? == *value,
                "KDL変換で値が変わりました"
            );
            Ok(raw)
        })
        .collect::<Result<Vec<_>>>()?;
    write_new(root, Path::new(PENDING), expected.as_bytes())?;
    // この後の失敗・プロセス停止では印とバックアップを残す。推測によるrollbackをしない。
    for input in &candidates {
        if let Some(raw) = &input.legacy {
            let relative = input.path.strip_prefix("GFP")?.with_extension("json");
            write_new(
                root,
                &Path::new("GFP/.setup-backup").join(relative),
                raw.as_bytes(),
            )?;
            ensure!(
                read(root, &input.path.with_extension("json"))? == *raw,
                "変換中に元データが変更されました"
            );
        }
    }
    // 個別の正本も読取停止の印で守る。project は最後に公開する。
    for input in &candidates {
        write_new(
            root,
            &input.path.with_extension("kdl-migration"),
            b"case-setup",
        )?;
    }
    for (input, raw) in candidates.iter().zip(&encoded) {
        let staging = input.path.with_extension("setup-new");
        write_new(root, &staging, raw.as_bytes())?;
        ensure!(
            codec::decode(input.kind, &read(root, &staging)?)? == *input.value.as_ref().unwrap(),
            "保存後の照合に失敗しました"
        );
        boundary::rename_new(root, &staging, &input.path)?;
    }
    for input in &candidates {
        if let Some(raw) = &input.legacy {
            ensure!(
                read(root, &input.path.with_extension("json"))? == *raw,
                "変換中に元データが変更されました"
            );
        }
    }
    for input in &candidates {
        boundary::remove_file(root, &input.path.with_extension("kdl-migration"))?;
    }
    boundary::remove_file(root, Path::new(PENDING))?;
    inspect(root)?;
    Ok(())
}
#[derive(Debug, serde::Deserialize)]
pub struct OpenRequest {
    pub request_id: String,
    pub path: Option<String>,
    pub folder_id: Option<String>,
    pub name: Option<String>,
    pub fingerprint: Option<String>,
    #[serde(default)]
    pub convert: bool,
}
impl OpenRequest {
    pub fn resolve(&self) -> Result<PathBuf> {
        let path = match (&self.path, &self.folder_id) {
            (Some(path), None) => PathBuf::from(path),
            (None, Some(id)) => crate::box_drive::Drive::configured()
                .and_then(|d| d.case_path(id))
                .map_err(anyhow::Error::msg)?,
            _ => anyhow::bail!("案件フォルダを一つ選んでください"),
        };
        ensure!(path.is_absolute(), "案件フォルダは絶対パスが必要です");
        ensure!(
            !path.symlink_metadata()?.file_type().is_symlink(),
            "リンクを案件フォルダにはできません"
        );
        Ok(path.canonicalize()?)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use gfp_case_store::{
        codec::{self, Kind},
        store::CaseFile,
    };
    use std::fs;
    fn legacy(root: &Path) -> serde_json::Value {
        fs::create_dir_all(root.join("GFP/estimate")).unwrap();
        fs::write(
            root.join("GFP/project.json"),
            serde_json::to_vec(&cad_core::Project::new("旧案件")).unwrap(),
        )
        .unwrap();
        fs::write(
            root.join("GFP/sources.json"),
            serde_json::to_vec(&crate::sources::SourcesLedger::default()).unwrap(),
        )
        .unwrap();
        let sessions: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../sample/fixtures/gfp-sessions/sessions.json"
        ))
        .unwrap();
        fs::write(
            root.join("GFP/estimate/sessions.json"),
            serde_json::to_vec(&sessions).unwrap(),
        )
        .unwrap();
        sessions
    }
    #[test]
    #[ignore = "GFP_LEGACY_CASE_FIXTUREを指定。元案件は読み取りだけで、一時コピーを変換する"]
    fn converts_a_copy_of_real_legacy_data_without_touching_the_original() {
        let source = std::path::PathBuf::from(
            std::env::var_os("GFP_LEGACY_CASE_FIXTURE").expect("fixture path"),
        );
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut originals = Vec::new();
        for &(name, kind) in FILES {
            let relative = std::path::PathBuf::from(format!("GFP/{name}.json"));
            if boundary::entry_kind(&source, &relative).unwrap() == EntryKind::File {
                let raw = read(&source, &relative).unwrap();
                fs::create_dir_all(root.join(&relative).parent().unwrap()).unwrap();
                fs::write(root.join(&relative), &raw).unwrap();
                originals.push((relative, kind, raw));
            }
        }
        assert!(!originals.is_empty());
        let checked = inspect(root).unwrap();
        assert!(checked.legacy);
        prepare(root, "検証コピー", &checked.fingerprint, true).unwrap();
        for (relative, kind, raw) in originals {
            assert_eq!(read(&source, &relative).unwrap(), raw, "元案件は不変");
            assert_eq!(read(root, &relative).unwrap(), raw, "旧JSONは不変");
            let expected: serde_json::Value = serde_json::from_str(&raw).unwrap();
            let actual = CaseFile::new(root.join(relative.with_extension("kdl")), kind)
                .scoped(root)
                .read_value()
                .unwrap()
                .unwrap();
            assert_eq!(actual, expected, "ID・明細・金額・資料参照を含む全値を保持");
        }
        assert!(!inspect(root).unwrap().legacy);
    }

    #[test]
    fn new_case_initializes_all_ledgers_and_reopens_without_rewriting() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let inspected = inspect(root).unwrap();
        assert!(!inspected.legacy);
        assert!(!root.join("GFP").exists());
        prepare(root, "新規", &inspected.fingerprint, false).unwrap();
        for (path, kind) in [
            ("project", Kind::Project),
            ("sources", Kind::Sources),
            ("estimate/sessions", Kind::Sessions),
        ] {
            assert!(
                CaseFile::new(root.join(format!("GFP/{path}.kdl")), kind)
                    .scoped(root)
                    .read_value()
                    .unwrap()
                    .is_some()
            );
        }
        let before = fs::read(root.join("GFP/project.kdl")).unwrap();
        prepare(root, "別名", &inspect(root).unwrap().fingerprint, false).unwrap();
        assert_eq!(before, fs::read(root.join("GFP/project.kdl")).unwrap());
    }
    #[test]
    fn explicit_conversion_preserves_all_values_originals_and_backup() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let sessions = legacy(root);
        let original = fs::read(root.join("GFP/estimate/sessions.json")).unwrap();
        let inspected = inspect(root).unwrap();
        assert!(inspected.legacy);
        assert!(prepare(root, "ignored", &inspected.fingerprint, false).is_err());
        assert!(!root.join("GFP/project.kdl").exists());
        prepare(root, "ignored", &inspected.fingerprint, true).unwrap();
        assert_eq!(
            CaseFile::new(root.join("GFP/estimate/sessions.kdl"), Kind::Sessions)
                .scoped(root)
                .read_value()
                .unwrap()
                .unwrap(),
            sessions
        );
        assert_eq!(
            fs::read(root.join("GFP/estimate/sessions.json")).unwrap(),
            original
        );
        assert_eq!(
            fs::read(root.join("GFP/.setup-backup/estimate/sessions.json")).unwrap(),
            original
        );
        assert!(!inspect(root).unwrap().legacy);
    }
    #[test]
    fn changed_input_corruption_and_partial_conversion_never_initialize_over_work() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        legacy(root);
        let inspected = inspect(root).unwrap();
        fs::write(root.join("GFP/sources.json"), "broken").unwrap();
        assert!(prepare(root, "x", &inspected.fingerprint, true).is_err());
        assert!(!root.join("GFP/project.kdl").exists());
        assert!(inspect(root).is_err());
        fs::write(
            root.join("GFP/sources.json"),
            "{\"version\":1,\"snapshots\":[]}",
        )
        .unwrap();
        fs::write(
            root.join("GFP/project.kdl"),
            codec::encode(
                Kind::Project,
                &serde_json::to_value(cad_core::Project::new("混在")).unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(inspect(root).is_err());
    }
    #[test]
    fn missing_legacy_project_keeps_sources_and_does_not_discard_them() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        legacy(root);
        fs::remove_file(root.join("GFP/project.json")).unwrap();
        let inspected = inspect(root).unwrap();
        assert!(inspected.legacy);
        prepare(root, "資料から開始", &inspected.fingerprint, true).unwrap();
        assert!(root.join("GFP/project.kdl").is_file());
    }
    #[test]
    fn interrupted_setup_is_not_treated_as_ready() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("GFP")).unwrap();
        fs::write(root.join("GFP/.setup-pending"), "pending").unwrap();
        assert!(inspect(root).is_err());
    }
}
