//! アプリ外観。案件・Agent の設定から独立し、名前付き外観を保存する。
use anyhow::ensure;
use gfp_case_store::{codec::Kind, store::CaseFile};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, path::Path, sync::LazyLock};
type Values = BTreeMap<String, Value>;

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    List {
        theme: String,
        request_id: String,
    },
    Get {
        theme: String,
        preset: String,
        request_id: String,
    },
    Save {
        theme: String,
        preset: String,
        request_id: String,
        values: Values,
    },
    Create {
        theme: String,
        preset: String,
        request_id: String,
        values: Values,
    },
    Select {
        theme: String,
        preset: String,
        request_id: String,
    },
}
#[derive(Deserialize)]
struct Field {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    min: Option<f64>,
    max: Option<f64>,
}
static FIELDS: LazyLock<Vec<Field>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../appearance-fields.json")).expect("外観の登録項目")
});
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    version: u32,
    values: Values,
}

fn valid_color(value: &str) -> bool {
    if let Some(hex) = value.strip_prefix('#') {
        return matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    // Editor が生成する OKLCH literal。CSS式・URL・変数参照は保存しない。
    let Some(body) = value
        .strip_prefix("oklch(")
        .and_then(|v| v.strip_suffix(')'))
    else {
        return false;
    };
    let parts: Vec<_> = body.split_whitespace().collect();
    if !(parts.len() == 3 || (parts.len() == 5 && parts[3] == "/")) {
        return false;
    }
    parts.iter().enumerate().all(|(i, raw)| {
        if i == 3 {
            return true;
        }
        let percent = raw.ends_with('%');
        if percent && i != 0 && i != 4 {
            return false;
        }
        let Ok(mut n) = raw.trim_end_matches('%').parse::<f64>() else {
            return false;
        };
        if percent {
            n /= 100.0;
        }
        n.is_finite()
            && match i {
                0 | 4 => (0.0..=1.0).contains(&n),
                1 => (0.0..=1.0).contains(&n),
                _ => (-360.0..=360.0).contains(&n),
            }
    })
}
fn validate_values(values: &Values) -> anyhow::Result<()> {
    for (id, value) in values {
        let field = FIELDS
            .iter()
            .find(|f| f.id == *id)
            .ok_or_else(|| anyhow::anyhow!("未対応の外観項目: {id}"))?;
        let valid = if field.kind == "number" {
            value.as_f64().is_some_and(|n| {
                n.is_finite() && n >= field.min.unwrap() && n <= field.max.unwrap()
            })
        } else {
            value
                .as_str()
                .is_some_and(|v| v.len() <= 128 && valid_color(v))
        };
        ensure!(valid, "外観の値が不正です: {id}");
    }
    Ok(())
}
pub(crate) fn validate_saved(value: &Value) -> anyhow::Result<()> {
    let saved: Saved = serde_json::from_value(value.clone())?;
    ensure!(
        saved.version == 1,
        "未対応の外観設定の版: {}",
        saved.version
    );
    validate_values(&saved.values)
}
fn file(root: &Path, theme: &str) -> anyhow::Result<CaseFile> {
    ensure!(
        matches!(theme, "oldschool" | "mint" | "sora" | "contrast"),
        "未対応のテーマです"
    );
    Ok(CaseFile::new(
        root.join("appearance").join(format!("{theme}.kdl")),
        Kind::Appearance,
    )
    .with_max_bytes(64 * 1024))
}
fn load(root: &Path, theme: &str) -> anyhow::Result<Values> {
    let Some(value) = file(root, theme)?.read_value()? else {
        return Ok(Values::new());
    };
    validate_saved(&value)?;
    Ok(serde_json::from_value::<Saved>(value)?.values)
}
#[cfg(test)]
fn save(root: &Path, theme: &str, values: Values) -> anyhow::Result<()> {
    let file = file(root, theme)?;
    validate_values(&values)?;
    // 壊れた値・未知の版・未知の項目は上書きしない。
    load(root, theme)?;
    file.save(&serde_json::to_value(Saved { version: 1, values })?)
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Preset {
    theme: String,
    themes: BTreeMap<String, Values>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Presets {
    version: u32,
    selected: String,
    presets: BTreeMap<String, Preset>,
}
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}
fn valid_theme(theme: &str) -> bool {
    matches!(theme, "oldschool" | "mint" | "sora" | "contrast")
}
fn collection_file(root: &Path) -> CaseFile {
    CaseFile::new(root.join("appearance/presets.kdl"), Kind::Appearance).with_max_bytes(1024 * 1024)
}
fn collection(root: &Path, value: Option<Value>, theme: &str) -> anyhow::Result<Presets> {
    ensure!(valid_theme(theme), "未対応のテーマです");
    if let Some(value) = value {
        let saved: Presets = serde_json::from_value(value)?;
        ensure!(saved.version == 1, "未対応の外観一覧の版です");
        ensure!(
            !saved.presets.is_empty() && saved.presets.len() <= 100,
            "外観の件数が不正です"
        );
        ensure!(
            saved.presets.contains_key(&saved.selected),
            "選択した外観がありません"
        );
        for (name, preset) in &saved.presets {
            ensure!(
                valid_name(name) && valid_theme(&preset.theme),
                "外観の名前・テーマが不正です"
            );
            for (theme, values) in &preset.themes {
                ensure!(valid_theme(theme), "未対応のテーマです");
                validate_values(values)?;
            }
        }
        return Ok(saved);
    }
    // 旧ファイルは読み取るだけ。初回の明示操作で一覧に複製する。
    let mut themes = BTreeMap::new();
    for theme in ["oldschool", "mint", "sora", "contrast"] {
        themes.insert(theme.to_string(), load(root, theme)?);
    }
    let preset = Preset {
        theme: theme.into(),
        themes,
    };
    Ok(Presets {
        version: 1,
        selected: "fuji".into(),
        presets: BTreeMap::from([("fuji".into(), preset.clone()), ("default".into(), preset)]),
    })
}
fn summary(saved: &Presets) -> Value {
    serde_json::json!({"selected":saved.selected,"presets":saved.presets.iter()
        .map(|(name,preset)| (name.clone(),preset.theme.clone())).collect::<BTreeMap<_,_>>()})
}
/// app の単一workerが受信順に実行し、保存は読取と更新を同じ排他で行う。
pub(crate) fn execute(root: &Path, command: Command) -> Value {
    let (theme, preset, request_id) = match &command {
        Command::List { theme, request_id } => (theme.clone(), String::new(), request_id.clone()),
        Command::Get {
            theme,
            preset,
            request_id,
        }
        | Command::Save {
            theme,
            preset,
            request_id,
            ..
        }
        | Command::Create {
            theme,
            preset,
            request_id,
            ..
        }
        | Command::Select {
            theme,
            preset,
            request_id,
        } => (theme.clone(), preset.clone(), request_id.clone()),
    };
    let result = (|| -> anyhow::Result<Value> {
        ensure!(valid_theme(&theme), "未対応のテーマです");
        if !matches!(&command, Command::List { .. }) {
            ensure!(
                valid_name(&preset),
                "名前は半角英小文字・数字・ハイフン・アンダースコアで1〜48文字にしてください"
            );
        }
        let file = collection_file(root);
        match command {
            Command::List { .. } | Command::Get { .. } => {
                let saved = collection(root, file.read_value()?, &theme)?;
                if preset.is_empty() {
                    return Ok(summary(&saved));
                }
                let entry = saved
                    .presets
                    .get(&preset)
                    .ok_or_else(|| anyhow::anyhow!("外観がありません"))?;
                Ok(
                    serde_json::json!({"values":entry.themes.get(&theme).cloned().unwrap_or_default()}),
                )
            }
            command => file.transaction(|value| {
                let mut saved = collection(root, value, &theme)?;
                match command {
                    Command::Create { values, .. } => {
                        validate_values(&values)?;
                        ensure!(
                            !saved.presets.contains_key(&preset),
                            "同じ名前の外観があります"
                        );
                        ensure!(saved.presets.len() < 100, "外観は100件まで保存できます");
                        saved.presets.insert(
                            preset.clone(),
                            Preset {
                                theme: theme.clone(),
                                themes: BTreeMap::from([(theme.clone(), values)]),
                            },
                        );
                        saved.selected = preset.clone();
                    }
                    Command::Save { values, .. } => {
                        validate_values(&values)?;
                        let entry = saved
                            .presets
                            .get_mut(&preset)
                            .ok_or_else(|| anyhow::anyhow!("外観がありません"))?;
                        entry.theme = theme.clone();
                        entry.themes.insert(theme.clone(), values);
                    }
                    Command::Select { .. } => {
                        ensure!(saved.presets.contains_key(&preset), "外観がありません");
                        saved.selected = preset.clone();
                    }
                    _ => unreachable!(),
                }
                let mut reply = summary(&saved);
                reply["values"] = serde_json::to_value(
                    saved.presets[&preset]
                        .themes
                        .get(&theme)
                        .cloned()
                        .unwrap_or_default(),
                )?;
                Ok((serde_json::to_value(&saved)?, reply))
            }),
        }
    })();
    let mut reply =
        serde_json::json!({"theme":theme,"preset":preset,"request_id":request_id,"error":null});
    match result {
        Ok(result) => reply
            .as_object_mut()
            .unwrap()
            .extend(result.as_object().unwrap().clone()),
        Err(error) => reply["error"] = Value::String(error.to_string()),
    }
    reply
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(root: &Path, command: Value) -> Value {
        match serde_json::from_value::<Command>(command) {
            Ok(cmd) => execute(root, cmd),
            Err(error) => serde_json::json!({"error":error.to_string()}),
        }
    }
    #[test]
    fn named_presets_import_legacy_and_roundtrip_independently() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), "oldschool", colors()).unwrap();
        let old = std::fs::read(dir.path().join("appearance/oldschool.kdl")).unwrap();
        let list = run(
            dir.path(),
            serde_json::json!({"type":"list","theme":"oldschool","request_id":"1"}),
        );
        assert_eq!(list["selected"], "fuji", "{list}");
        assert_eq!(list["presets"]["fuji"], "oldschool");
        assert_eq!(list["presets"]["default"], "oldschool");
        let get = |name: &str| {
            run(
                dir.path(),
                serde_json::json!({"type":"get","preset":name,"theme":"oldschool","request_id":"2"}),
            )
        };
        assert_eq!(
            get("fuji")["values"],
            serde_json::to_value(colors()).unwrap()
        );
        let made = run(
            dir.path(),
            serde_json::json!({"type":"create","preset":"evening","theme":"oldschool","request_id":"3","values":{"color.surface.bg.base":"#112233"}}),
        );
        assert!(made["error"].is_null(), "{made}");
        let duplicate = run(
            dir.path(),
            serde_json::json!({"type":"create","preset":"evening","theme":"oldschool","request_id":"4","values":{}}),
        );
        assert!(duplicate["error"].is_string());
        let saved = run(
            dir.path(),
            serde_json::json!({"type":"save","preset":"default","theme":"oldschool","request_id":"5","values":{"color.surface.bg.base":"#abcdef"}}),
        );
        assert!(saved["error"].is_null(), "{saved}");
        assert_eq!(get("default")["values"]["color.surface.bg.base"], "#abcdef");
        assert_eq!(get("evening")["values"]["color.surface.bg.base"], "#112233");
        assert_eq!(
            get("fuji")["values"],
            serde_json::to_value(colors()).unwrap()
        );
        let selected = run(
            dir.path(),
            serde_json::json!({"type":"select","preset":"default","theme":"oldschool","request_id":"6"}),
        );
        assert!(selected["error"].is_null(), "{selected}");
        let list = run(
            dir.path(),
            serde_json::json!({"type":"list","theme":"mint","request_id":"7"}),
        );
        assert_eq!(list["selected"], "default");
        assert_eq!(
            std::fs::read(dir.path().join("appearance/oldschool.kdl")).unwrap(),
            old
        );
    }
    #[test]
    fn invalid_preset_names_and_corrupt_collection_are_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["", "../settings", "a/b", "FUJI", " name"] {
            let reply = run(
                dir.path(),
                serde_json::json!({"type":"create","preset":name,"theme":"oldschool","request_id":"x","values":{}}),
            );
            assert!(reply["error"].is_string(), "{reply}");
        }
        let reply = run(
            dir.path(),
            serde_json::json!({"type":"create","preset":"test","theme":"oldschool","request_id":"x","values":{}}),
        );
        assert!(reply["error"].is_null(), "{reply}");
        let path = dir.path().join("appearance/presets.kdl");
        for raw in [
            "broken".to_string(),
            gfp_case_store::codec::encode(Kind::Appearance, &serde_json::json!({"version":99}))
                .unwrap(),
        ] {
            std::fs::write(&path, &raw).unwrap();
            let reply = run(
                dir.path(),
                serde_json::json!({"type":"save","preset":"default","theme":"oldschool","request_id":"x","values":{}}),
            );
            assert!(reply["error"].is_string());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
        }
    }
    fn colors() -> Values {
        serde_json::from_value(serde_json::json!({"color.text.primary":"#f4f1e8", "color.surface.bg.base":"oklch(0.2 0.01 110)", "color.header.background":"#283848", "color.sidebar.background":"#203028", "typography.scale":1.05})).unwrap()
    }
    #[test]
    fn restart_restores_each_theme_without_touching_ai_settings() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("settings.json"), "original Agent settings").unwrap();
        assert!(load(dir.path(), "oldschool").unwrap().is_empty());
        save(dir.path(), "oldschool", colors()).unwrap();
        save(dir.path(), "mint", Values::new()).unwrap();
        assert_eq!(load(dir.path(), "oldschool").unwrap(), colors());
        assert!(load(dir.path(), "mint").unwrap().is_empty());
        assert!(dir.path().join("appearance/oldschool.kdl").is_file());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("settings.json")).unwrap(),
            "original Agent settings"
        );
    }
    #[test]
    fn unreadable_or_newer_appearance_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), "oldschool", colors()).unwrap();
        let path = dir.path().join("appearance/oldschool.kdl");
        for raw in [
            "broken".to_string(),
            gfp_case_store::codec::encode(
                Kind::Appearance,
                &serde_json::json!({"version":99,"values":{}}),
            )
            .unwrap(),
            gfp_case_store::codec::encode(
                Kind::Appearance,
                &serde_json::json!({"version":1,"values":{"future.field":"#ffffff"}}),
            )
            .unwrap(),
        ] {
            std::fs::write(&path, &raw).unwrap();
            assert!(load(dir.path(), "oldschool").is_err());
            assert!(save(dir.path(), "oldschool", Values::new()).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
        }
    }
    #[test]
    fn invalid_theme_field_or_value_does_not_create_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(save(dir.path(), "../settings", colors()).is_err());
        for bad in [
            serde_json::json!({"unknown":"#ffffff"}),
            serde_json::json!({"typography.scale":99}),
            serde_json::json!({"color.text.primary":"url(file:///tmp/image)"}),
        ] {
            assert!(
                save(
                    dir.path(),
                    "oldschool",
                    serde_json::from_value(bad).unwrap()
                )
                .is_err()
            );
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
    #[test]
    fn filesystem_failure_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("appearance"), "occupied").unwrap();
        assert!(save(dir.path(), "oldschool", colors()).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("appearance")).unwrap(),
            "occupied"
        );
    }
}
