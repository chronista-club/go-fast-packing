//! アプリ全体の Agent の選択とテーマ。案件・会話とは別に version 1 で保存する。
//! 未知のテーマ名は保持し、表示の fallback は WebView が決める。
use super::EngineKind;
use gfp_case_store::{codec::Kind, store::CaseFile};
use std::path::PathBuf;

#[derive(Debug)]
pub struct Preferences {
    pub engine: EngineKind,
    pub theme: Option<String>,
    pub error: Option<String>,
    path: PathBuf,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct SavedPreferences {
    version: u32,
    engine: EngineKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    theme: Option<String>,
}
pub(crate) fn validate_saved(value: &serde_json::Value) -> anyhow::Result<()> {
    let saved: SavedPreferences = serde_json::from_value(value.clone())?;
    anyhow::ensure!(
        saved.version == 1,
        "保存された設定の版 {} には対応していません",
        saved.version
    );
    Ok(())
}
impl Preferences {
    pub fn load(path: PathBuf, fallback: EngineKind) -> Self {
        let read = || -> anyhow::Result<Option<SavedPreferences>> {
            let Some(value) = CaseFile::new(&path, Kind::Preferences).read_value()? else {
                return Ok(None);
            };
            validate_saved(&value)?;
            let saved: SavedPreferences = serde_json::from_value(value)?;
            Ok(Some(saved))
        };
        let (engine, theme, error) = match read() {
            Ok(Some(saved)) => (saved.engine, saved.theme, None),
            Ok(None) => (fallback, None, None),
            Err(e) => (
                fallback,
                None,
                Some(format!("Agent の設定を読めませんでした: {e}")),
            ),
        };
        Self {
            engine,
            theme,
            error,
            path,
        }
    }
    pub fn save(&mut self, engine: EngineKind) -> anyhow::Result<()> {
        self.update(Some(engine), None)
    }
    pub fn save_theme(&mut self, theme: String) -> anyhow::Result<()> {
        self.update(None, Some(theme))
    }
    fn update(&mut self, engine: Option<EngineKind>, theme: Option<String>) -> anyhow::Result<()> {
        if let Some(e) = &self.error {
            anyhow::bail!("{e}");
        }
        // 外部で設定が壊れた/新しい版になった場合も上書きしない。
        let current = Self::load(self.path.clone(), self.engine);
        if let Some(e) = current.error {
            anyhow::bail!("{e}");
        }
        let engine = engine.unwrap_or(current.engine);
        let theme = theme.or(current.theme);
        CaseFile::new(&self.path, Kind::Preferences).save(&serde_json::to_value(
            &SavedPreferences {
                version: 1,
                engine,
                theme: theme.clone(),
            },
        )?)?;
        self.engine = engine;
        self.theme = theme;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_preferences_are_kdl_and_reload_without_losing_selection() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut prefs = Preferences::load(path.clone(), EngineKind::Claude);
        prefs.save(EngineKind::Codex).unwrap();
        prefs.save_theme("mint".into()).unwrap();
        assert!(path.with_extension("kdl").is_file());
        assert!(!path.exists(), "旧JSONパスは作らない");
        let restored = Preferences::load(path, EngineKind::Claude);
        assert!(restored.error.is_none());
        assert_eq!(restored.engine, EngineKind::Codex);
        assert_eq!(restored.theme.as_deref(), Some("mint"));
    }
    #[test]
    fn theme_save_preserves_latest_engine_and_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut p = Preferences::load(path.clone(), EngineKind::Claude);
        CaseFile::new(&path, Kind::Preferences)
            .save(&serde_json::json!({"version":1,"engine":"codex"}))
            .unwrap();
        p.save_theme("sora".into()).unwrap();
        let restored = Preferences::load(path.clone(), EngineKind::Claude);
        assert_eq!(restored.engine, EngineKind::Codex);
        assert_eq!(restored.theme.as_deref(), Some("sora"));
        assert_eq!(p.engine, EngineKind::Codex);
        // A second writer's theme is preserved when this instance changes engine.
        CaseFile::new(&path, Kind::Preferences)
            .save(&serde_json::json!({"version":1,"engine":"codex","theme":"contrast"}))
            .unwrap();
        p.save(EngineKind::Claude).unwrap();
        assert_eq!(p.theme.as_deref(), Some("contrast"));
        let raw: serde_json::Value = CaseFile::new(&path, Kind::Preferences)
            .read_value()
            .unwrap()
            .unwrap();
        assert_eq!(raw["version"], 1);
        assert_eq!(raw["theme"], "contrast");
    }

    #[test]
    fn missing_and_unknown_theme_do_not_reset_engine() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for (raw, expected) in [
            (r#"{"version":1,"engine":"codex"}"#, None),
            (
                r#"{"version":1,"engine":"codex","theme":"future-theme"}"#,
                Some("future-theme"),
            ),
        ] {
            CaseFile::new(&path, Kind::Preferences)
                .save(&serde_json::from_str(raw).unwrap())
                .unwrap();
            let p = Preferences::load(path.clone(), EngineKind::Claude);
            assert!(p.error.is_none());
            assert_eq!(p.engine, EngineKind::Codex);
            assert_eq!(p.theme.as_deref(), expected);
        }
    }

    #[test]
    fn failed_theme_save_keeps_memory_and_unreadable_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut p = Preferences::load(path.clone(), EngineKind::Codex);
        p.save_theme("mint".into()).unwrap();
        let canonical = path.with_extension("kdl");
        for raw in ["broken", "gfp-preferences version=99 {}"] {
            std::fs::write(&canonical, raw).unwrap();
            assert!(p.save_theme("sora".into()).is_err());
            assert_eq!(p.theme.as_deref(), Some("mint"));
            assert_eq!(p.engine, EngineKind::Codex);
            assert_eq!(std::fs::read_to_string(&canonical).unwrap(), raw);
        }
        std::fs::remove_file(&canonical).unwrap();
        std::fs::create_dir(&canonical).unwrap();
        assert!(p.save_theme("sora".into()).is_err());
        assert_eq!(p.theme.as_deref(), Some("mint"));
    }

    #[test]
    fn engine_save_preserves_saved_theme() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        CaseFile::new(&path, Kind::Preferences)
            .save(&serde_json::json!({"version":1,"engine":"claude","theme":"mint"}))
            .unwrap();
        let mut p = Preferences::load(path.clone(), EngineKind::Claude);
        p.save(EngineKind::Codex).unwrap();
        let saved: serde_json::Value = CaseFile::new(&path, Kind::Preferences)
            .read_value()
            .unwrap()
            .unwrap();
        assert_eq!(saved["theme"], "mint");
        assert_eq!(saved["engine"], "codex");
    }

    #[test]
    fn preference_survives_restart_and_failed_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut p = Preferences::load(path.clone(), EngineKind::Claude);
        p.save(EngineKind::Codex).unwrap();
        assert_eq!(
            Preferences::load(path.clone(), EngineKind::Claude).engine,
            EngineKind::Codex
        );
        std::fs::rename(path.with_extension("kdl"), path.with_extension("backup")).unwrap();
        std::fs::create_dir(path.with_extension("kdl")).unwrap();
        assert!(p.save(EngineKind::Claude).is_err());
        assert_eq!(p.engine, EngineKind::Codex);
    }
    #[test]
    fn unreadable_preferences_are_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for raw in ["broken", r#"{"version":99,"engine":"codex"}"#] {
            std::fs::write(&path, raw).unwrap();
            let mut p = Preferences::load(path.clone(), EngineKind::Claude);
            assert!(p.error.is_some());
            assert!(p.save(EngineKind::Codex).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
        }
    }
}
