//! このPCのBox Drive起点。案件データとは別に保存する。
use gfp_case_store::{codec::Kind, store::CaseFile};
use std::path::{Path, PathBuf};
#[derive(serde::Serialize, serde::Deserialize)]
struct Settings {
    version: u32,
    root: PathBuf,
}
pub fn saved(support: &Path) -> anyhow::Result<Option<PathBuf>> {
    let value = CaseFile::new(support.join("drive.kdl"), Kind::Preferences).read_value()?;
    value
        .map(|value| {
            let settings: Settings = serde_json::from_value(value)?;
            anyhow::ensure!(settings.version == 1, "未対応のBox Drive設定です");
            anyhow::ensure!(
                settings.root.is_absolute(),
                "案件ルートは絶対パスが必要です"
            );
            Ok(settings.root)
        })
        .transpose()
}
pub fn save(support: &Path, root: &Path) -> anyhow::Result<()> {
    let root = root.canonicalize()?;
    anyhow::ensure!(root.is_dir(), "案件ルートはフォルダを選んでください");
    saved(support)?;
    CaseFile::new(support.join("drive.kdl"), Kind::Preferences)
        .save(&serde_json::to_value(Settings { version: 1, root })?)
}
pub fn status(request_id: &str) -> serde_json::Value {
    match crate::box_drive::configured_root() {
        Ok(path) => {
            let error = crate::box_drive::Drive::at(&path).err();
            serde_json::json!({"request_id":request_id,"path":path,"available":error.is_none(),"error":error,"override":std::env::var_os("GFP_BOX_DRIVE_ROOT").is_some()})
        }
        Err(error) => serde_json::json!({"request_id":request_id,"error":error}),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn root_persists_and_invalid_change_keeps_previous() {
        let support = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        assert_eq!(saved(support.path()).unwrap(), None);
        save(support.path(), root.path()).unwrap();
        assert_eq!(
            saved(support.path()).unwrap(),
            Some(root.path().canonicalize().unwrap())
        );
        assert!(save(support.path(), &root.path().join("missing")).is_err());
        assert_eq!(
            saved(support.path()).unwrap(),
            Some(root.path().canonicalize().unwrap())
        );
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Get,
    Pick,
    Reveal,
}
