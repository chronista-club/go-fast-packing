//! Box Drive の案件ルートを直接参照する。資料の複製やクラウド API は使わない。
use crate::{box_case::Prepared, box_folders::Folder};
use gfp_case_store::{codec::Kind, store::CaseFile};
use std::path::{Component, Path, PathBuf};

pub const ROOT_ID: &str = "drive:";
pub struct Drive {
    root: PathBuf,
}
fn default_root(home: &Path, os: &str) -> PathBuf {
    if os == "windows" {
        home.join("Box/案件")
    } else {
        home.join("Library/CloudStorage/Box-Box/案件")
    }
}

pub fn configured_root() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("GFP_BOX_DRIVE_ROOT") {
        return Ok(path.into());
    }
    if let Some(path) = crate::drive_settings::saved(&crate::echoes::workspace::root())
        .map_err(|e| format!("Box Drive設定を読めません: {e}"))?
    {
        return Ok(path);
    }
    Ok(default_root(
        &dirs::home_dir().ok_or("ホームフォルダが見つかりません。")?,
        std::env::consts::OS,
    ))
}

impl Drive {
    pub fn configured() -> Result<Self, String> {
        let root = configured_root()?;
        Self::at(&root)
    }
    pub fn at(root: &Path) -> Result<Self, String> {
        let root = root.canonicalize().map_err(
            |_| "Box Driveの案件フォルダが見つかりません。Box Driveの接続を確認してください。",
        )?;
        if !root.is_dir() {
            return Err("Box Driveの案件ルートがフォルダではありません。".into());
        }
        Ok(Self { root })
    }
    pub fn resolve(&self, id: &str) -> Result<PathBuf, String> {
        let relative = id
            .strip_prefix(ROOT_ID)
            .ok_or("Box Driveの項目IDではありません。")?;
        let path = Path::new(relative);
        if relative.contains('\\')
            || path
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err("案件ルートの外は参照できません。".into());
        }
        let mut target = self.root.clone();
        // リンクは内部向けも辿らない。案件の同一性と書き込み先を固定する。
        for part in path.components() {
            target.push(part);
            if target
                .symlink_metadata()
                .map_err(|e| e.to_string())?
                .file_type()
                .is_symlink()
            {
                return Err("Box Driveのシンボリックリンクは参照できません。".into());
            }
        }
        let target = target.canonicalize().map_err(|e| e.to_string())?;
        if !target.starts_with(&self.root) {
            return Err("案件ルートの外は参照できません。".into());
        }
        Ok(target)
    }
    pub fn list_items(&self, id: &str) -> Result<Vec<Folder>, String> {
        let path = self.resolve(id)?;
        let mut items = Vec::new();
        for entry in std::fs::read_dir(path).map_err(|e| format!("Box Driveを読めません: {e}"))?
        {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if name.contains('\\')
                || name.starts_with('.')
                || name.starts_with("~$")
                || kind.is_symlink()
                || !(kind.is_file() || kind.is_dir())
            {
                continue;
            }
            let metadata = entry.metadata().map_err(|e| e.to_string())?;
            // 項目IDはOSのpath区切りと独立。WindowsでもUI/resolveと同じ「/」を使う。
            let relative = id.strip_prefix(ROOT_ID).unwrap().trim_end_matches('/');
            let relative = if relative.is_empty() {
                name.clone()
            } else {
                format!("{relative}/{name}")
            };
            items.push(Folder {
                id: format!("{ROOT_ID}{relative}"),
                name,
                kind: if kind.is_dir() { "folder" } else { "file" }.into(),
                size: kind.is_file().then_some(metadata.len()),
                modified_at: metadata
                    .modified()
                    .ok()
                    .map(|time| chrono::DateTime::<chrono::Utc>::from(time).to_rfc3339()),
                file_version: None,
            });
        }
        items.sort_by(|a, b| (a.kind != "folder", &a.name).cmp(&(b.kind != "folder", &b.name)));
        Ok(items)
    }
    pub fn case_path(&self, id: &str) -> Result<PathBuf, String> {
        let path = self.resolve(id)?;
        if path.parent() != Some(self.root.as_path()) || !path.is_dir() {
            return Err("案件ルート直下の案件フォルダを選んでください。".into());
        }
        Ok(path)
    }
    pub fn prepare(&self, id: &str) -> Result<Prepared, String> {
        let path = self.case_path(id)?;
        let stored = CaseFile::new(path.join("GFP/project.kdl"), Kind::Project)
            .scoped(&path)
            .read_value()
            .map_err(|e| format!("案件を開けません: {e}"))?;
        let reused = stored.is_some();
        let name = match stored {
            Some(value) => {
                serde_json::from_value::<cad_core::Project>(value)
                    .map_err(|e| format!("案件情報が不正です: {e}"))?
                    .name
            }
            None => path.file_name().unwrap().to_string_lossy().into_owned(),
        };
        Ok(Prepared { name, path, reused })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfp_case_store::codec::Kind;
    use std::fs;

    #[test]
    fn platform_default_root_uses_the_installed_drive_location() {
        let home = Path::new("/home/test");
        assert_eq!(default_root(home, "windows"), home.join("Box/案件"));
        assert_eq!(
            default_root(home, "macos"),
            home.join("Library/CloudStorage/Box-Box/案件")
        );
    }

    #[test]
    fn lists_drive_and_nested_files_without_cloud_api_or_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("案件");
        fs::create_dir_all(root.join("松沼店/見積図")).unwrap();
        fs::write(root.join("松沼店/見積図/意匠.pdf"), "fixture").unwrap();
        fs::write(root.join(".DS_Store"), "hidden").unwrap();
        let drive = Drive::at(&root).unwrap();
        let items = drive.list_items(ROOT_ID).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "drive:松沼店");
        let files = drive.list_items("drive:松沼店/見積図").unwrap();
        assert_eq!(files[0].name, "意匠.pdf");
        assert_eq!(files[0].id, "drive:松沼店/見積図/意匠.pdf");
        assert!(drive.resolve(&files[0].id).unwrap().is_file());
        assert_eq!(files[0].size, Some(7));
        let prepared = drive.prepare("drive:松沼店").unwrap();
        assert_eq!(prepared.path, root.join("松沼店").canonicalize().unwrap());
        assert!(
            !prepared.path.join("GFP").exists(),
            "一覧と準備は保存しない"
        );
        assert!(drive.prepare(ROOT_ID).is_err());
        assert!(drive.prepare("drive:松沼店/見積図").is_err());
    }

    #[test]
    fn missing_drive_does_not_create_an_empty_workspace() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("unmounted");
        assert!(Drive::at(&missing).is_err());
        assert!(!missing.exists());
    }

    #[test]
    fn rejects_escape_symlinks_and_old_cloud_ids() {
        let tmp = tempfile::tempdir().unwrap();
        let drive = Drive::at(tmp.path()).unwrap();
        for id in [
            "123",
            "drive:../outside",
            "drive:/tmp",
            "drive:foo/../../bar",
            "drive:foo\\bar",
        ] {
            assert!(drive.list_items(id).is_err(), "{id}");
        }
        #[cfg(unix)]
        {
            let outside = tempfile::tempdir().unwrap();
            std::os::unix::fs::symlink(outside.path(), tmp.path().join("outside")).unwrap();
            assert!(drive.list_items("drive:outside").is_err());
            assert!(drive.prepare("drive:outside").is_err());
            assert!(drive.list_items(ROOT_ID).unwrap().is_empty());
        }
    }

    #[test]
    fn keeps_existing_project_and_rejects_legacy_without_overwrite() {
        let tmp = tempfile::tempdir().unwrap();
        let case = tmp.path().join("既存案件");
        fs::create_dir_all(case.join("GFP")).unwrap();
        let project = cad_core::Project::new("保存済みの案件名");
        let identity = case.join("GFP/project.json");
        fs::write(&identity, serde_json::to_vec(&project).unwrap()).unwrap();
        let drive = Drive::at(tmp.path()).unwrap();
        assert!(drive.prepare("drive:既存案件").is_err());
        fs::write(
            identity.with_extension("kdl"),
            gfp_case_store::codec::encode(Kind::Project, &serde_json::to_value(&project).unwrap())
                .unwrap(),
        )
        .unwrap();
        let before = fs::read(identity.with_extension("kdl")).unwrap();
        let prepared = drive.prepare("drive:既存案件").unwrap();
        assert_eq!(prepared.name, "保存済みの案件名");
        assert!(prepared.reused);
        assert_eq!(fs::read(identity.with_extension("kdl")).unwrap(), before);
    }
}
