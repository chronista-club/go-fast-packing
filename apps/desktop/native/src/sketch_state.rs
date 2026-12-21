//! 手書き図面の取り込み・CAD反映状態（`<案件>/GFP/sketch-state.kdl`）。
//!
//! 階ごと（`1F` / `2F` 等）に「直近で取り込んだ手書き (`latest`)」と
//! 「最後に CAD へ反映した手書き (`applied`)」を KDL として永続化する。
//! Pure Core（状態遷移・パス検証）と Imperative Shell（`CaseFile` 排他トランザクション I/O）を分離する。

use std::path::{Component, Path};

use anyhow::{Result, bail, ensure};
use gfp_case_store::{codec::Kind, store::CaseFile};
use serde::{Deserialize, Serialize};

pub const SKETCH_STATE_VERSION: u32 = 1;
const SKETCH_STATE_REL: &str = "GFP/sketch-state.kdl";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SketchStateFile {
    pub version: u32,
    #[serde(default)]
    pub floors: Vec<FloorSketchState>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FloorSketchState {
    pub floor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_mtime_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_mtime_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_plan_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid_module_mm: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SketchStateView {
    pub floors: Vec<FloorSketchState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SketchStateAction {
    SetLatest,
    MarkApplied,
    ClearApplied,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SketchStateUpdateInput {
    pub floor: String,
    pub action: SketchStateAction,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub mtime_ms: Option<i64>,
    #[serde(default)]
    pub plan_version: Option<String>,
    #[serde(default)]
    pub grid_module_mm: Option<u32>,
}

// ── Pure Core ───────────────────────────────────────────────────────────────

pub fn empty_file() -> SketchStateFile {
    SketchStateFile {
        version: SKETCH_STATE_VERSION,
        floors: Vec::new(),
    }
}

pub fn validate_floor(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    ensure!(!trimmed.is_empty(), "階名を指定してください");
    ensure!(trimmed.len() <= 64, "階名が長すぎます");
    ensure!(
        !trimmed.contains(['/', '\\', '\0', '\n', '\r']),
        "階名に不正な文字が含まれています"
    );
    Ok(trimmed.to_owned())
}

pub fn validate_sketch_rel_path(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    ensure!(!trimmed.is_empty(), "手書きファイルのパスが空です");
    ensure!(
        !trimmed.contains('\\'),
        "パスにバックスラッシュは使えません"
    );
    let path = Path::new(trimmed);
    ensure!(!path.is_absolute(), "相対パスを指定してください");
    let mut parts = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                ensure!(!s.starts_with('.'), "隠しファイルは指定できません");
                parts.push(s.into_owned());
            }
            _ => bail!("案件フォルダの外を指すパスは指定できません"),
        }
    }
    ensure!(!parts.is_empty(), "手書きファイルのパスが空です");
    ensure!(
        !parts[0].eq_ignore_ascii_case("GFP"),
        "GFP フォルダ内は手書き資料として指定できません"
    );
    Ok(parts.join("/"))
}

/// ファイル名（例: `手書き/sketch-1F-002.jpg`）から階名を推測する。推測できなければ `None`。
pub fn infer_floor_from_path(rel_path: &str) -> Option<String> {
    let file_name = Path::new(rel_path).file_name()?.to_str()?;
    let stem = file_name
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(file_name);
    let lower = stem.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("sketch-") {
        let orig_rest = &stem["sketch-".len()..];
        let floor_part = orig_rest.split('-').next()?;
        if !floor_part.is_empty() && !floor_part.chars().all(|c| c.is_ascii_digit()) {
            let _ = rest;
            return validate_floor(floor_part).ok();
        }
    }
    None
}

pub fn apply_update(
    mut state: SketchStateFile,
    input: &SketchStateUpdateInput,
    now_ms: i64,
) -> Result<SketchStateFile> {
    ensure!(
        state.version == SKETCH_STATE_VERSION,
        "未対応の手書き状態バージョンです: {}",
        state.version
    );
    let floor = validate_floor(&input.floor)?;
    let entry = if let Some(existing) = state.floors.iter_mut().find(|f| f.floor == floor) {
        existing
    } else {
        state.floors.push(FloorSketchState {
            floor: floor.clone(),
            latest_path: None,
            latest_mtime_ms: None,
            applied_path: None,
            applied_mtime_ms: None,
            applied_at_ms: None,
            applied_plan_version: None,
            grid_module_mm: None,
        });
        state.floors.last_mut().unwrap()
    };

    match input.action {
        SketchStateAction::SetLatest => {
            let path = validate_sketch_rel_path(
                input
                    .path
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("手書きファイルのパスが必要です"))?,
            )?;
            entry.latest_path = Some(path);
            entry.latest_mtime_ms = input.mtime_ms.or(Some(now_ms));
            if input.grid_module_mm.is_some() {
                entry.grid_module_mm = input.grid_module_mm;
            }
        }
        SketchStateAction::MarkApplied => {
            let path = match input.path.as_deref() {
                Some(p) => validate_sketch_rel_path(p)?,
                None => entry
                    .latest_path
                    .clone()
                    .ok_or_else(|| anyhow::anyhow!("反映対象の手書きファイルがありません"))?,
            };
            let mtime = input.mtime_ms.or_else(|| {
                if entry.latest_path.as_deref() == Some(path.as_str()) {
                    entry.latest_mtime_ms
                } else {
                    None
                }
            });
            entry.latest_path.get_or_insert_with(|| path.clone());
            if entry.latest_path.as_deref() == Some(path.as_str())
                && entry.latest_mtime_ms.is_none()
            {
                entry.latest_mtime_ms = mtime;
            }
            entry.applied_path = Some(path);
            entry.applied_mtime_ms = mtime;
            entry.applied_at_ms = Some(now_ms);
            entry.applied_plan_version = input
                .plan_version
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);
            if input.grid_module_mm.is_some() {
                entry.grid_module_mm = input.grid_module_mm;
            }
        }
        SketchStateAction::ClearApplied => {
            entry.applied_path = None;
            entry.applied_mtime_ms = None;
            entry.applied_at_ms = None;
            entry.applied_plan_version = None;
        }
    }

    state.floors.sort_by(|a, b| a.floor.cmp(&b.floor));
    Ok(state)
}

fn parse_file(value: Option<serde_json::Value>) -> Result<SketchStateFile> {
    match value {
        None => Ok(empty_file()),
        Some(v) => {
            let parsed: SketchStateFile = serde_json::from_value(v)?;
            ensure!(
                parsed.version == SKETCH_STATE_VERSION,
                "未対応の手書き状態バージョンです: {}",
                parsed.version
            );
            Ok(parsed)
        }
    }
}

// ── Imperative Shell ────────────────────────────────────────────────────────

fn case_file(case_root: &Path) -> CaseFile {
    CaseFile::new(case_root.join(SKETCH_STATE_REL), Kind::SketchState).scoped(case_root)
}

pub fn load_view(case_root: &Path) -> SketchStateView {
    match case_file(case_root).read_value().and_then(parse_file) {
        Ok(file) => SketchStateView {
            floors: file.floors,
            error: None,
        },
        Err(err) => SketchStateView {
            floors: Vec::new(),
            error: Some(format!("手書き状態を読めません: {err}")),
        },
    }
}

pub fn update_file(case_root: &Path, input: &SketchStateUpdateInput) -> Result<SketchStateFile> {
    let now_ms = chrono::Utc::now().timestamp_millis();
    let file = case_file(case_root);
    file.transaction_optional(|current| {
        let state = parse_file(current)?;
        let next = apply_update(state, input, now_ms)?;
        let serialized = serde_json::to_value(&next)?;
        Ok((Some(serialized), next))
    })
}

pub fn record_imported_sketch(
    case_root: &Path,
    floor: Option<&str>,
    saved_rel_path: &str,
) -> Result<SketchStateFile> {
    let resolved_floor = floor
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| infer_floor_from_path(saved_rel_path))
        .unwrap_or_else(|| "1F".to_owned());
    let mtime_ms = std::fs::metadata(case_root.join(saved_rel_path))
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64);
    update_file(
        case_root,
        &SketchStateUpdateInput {
            floor: resolved_floor,
            action: SketchStateAction::SetLatest,
            path: Some(saved_rel_path.to_owned()),
            mtime_ms,
            plan_version: None,
            grid_module_mm: None,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn pure_transitions_set_latest_mark_applied_and_clear() {
        let s0 = empty_file();
        let s1 = apply_update(
            s0,
            &SketchStateUpdateInput {
                floor: "1F".into(),
                action: SketchStateAction::SetLatest,
                path: Some("手書き/sketch-1F-001.jpg".into()),
                mtime_ms: Some(1_000),
                plan_version: None,
                grid_module_mm: Some(910),
            },
            1_000,
        )
        .unwrap();
        assert_eq!(s1.floors.len(), 1);
        assert_eq!(
            s1.floors[0].latest_path.as_deref(),
            Some("手書き/sketch-1F-001.jpg")
        );
        assert_eq!(s1.floors[0].applied_path, None);
        assert_eq!(s1.floors[0].grid_module_mm, Some(910));

        let s2 = apply_update(
            s1,
            &SketchStateUpdateInput {
                floor: "1F".into(),
                action: SketchStateAction::MarkApplied,
                path: None,
                mtime_ms: None,
                plan_version: Some("sha256:abc".into()),
                grid_module_mm: None,
            },
            2_000,
        )
        .unwrap();
        assert_eq!(
            s2.floors[0].applied_path.as_deref(),
            Some("手書き/sketch-1F-001.jpg")
        );
        assert_eq!(s2.floors[0].applied_at_ms, Some(2_000));
        assert_eq!(
            s2.floors[0].applied_plan_version.as_deref(),
            Some("sha256:abc")
        );

        let s3 = apply_update(
            s2,
            &SketchStateUpdateInput {
                floor: "1F".into(),
                action: SketchStateAction::SetLatest,
                path: Some("手書き/sketch-1F-002.jpg".into()),
                mtime_ms: Some(3_000),
                plan_version: None,
                grid_module_mm: None,
            },
            3_000,
        )
        .unwrap();
        assert_eq!(
            s3.floors[0].latest_path.as_deref(),
            Some("手書き/sketch-1F-002.jpg")
        );
        assert_eq!(
            s3.floors[0].applied_path.as_deref(),
            Some("手書き/sketch-1F-001.jpg")
        );

        let s4 = apply_update(
            s3,
            &SketchStateUpdateInput {
                floor: "1F".into(),
                action: SketchStateAction::ClearApplied,
                path: None,
                mtime_ms: None,
                plan_version: None,
                grid_module_mm: None,
            },
            4_000,
        )
        .unwrap();
        assert_eq!(s4.floors[0].applied_path, None);
        assert_eq!(
            s4.floors[0].latest_path.as_deref(),
            Some("手書き/sketch-1F-002.jpg")
        );
    }

    #[test]
    fn rejects_invalid_paths_and_floors() {
        assert!(validate_sketch_rel_path("../escape.jpg").is_err());
        assert!(validate_sketch_rel_path("/abs/path.jpg").is_err());
        assert!(validate_sketch_rel_path("GFP/plan.gfp").is_err());
        assert!(validate_sketch_rel_path(".hidden.jpg").is_err());
        assert!(validate_floor("").is_err());
        assert!(validate_floor("1F/2F").is_err());
        assert_eq!(
            infer_floor_from_path("手書き/sketch-2F-003.jpg").as_deref(),
            Some("2F")
        );
        assert_eq!(infer_floor_from_path("手書き/memo.jpg"), None);
    }

    #[test]
    fn kdl_roundtrip_and_corrupt_file_is_never_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("GFP")).unwrap();

        let initial = load_view(tmp.path());
        assert!(initial.error.is_none());
        assert!(initial.floors.is_empty());

        update_file(
            tmp.path(),
            &SketchStateUpdateInput {
                floor: "1F".into(),
                action: SketchStateAction::SetLatest,
                path: Some("sketch-1F-001.jpg".into()),
                mtime_ms: Some(12_345),
                plan_version: None,
                grid_module_mm: Some(910),
            },
        )
        .unwrap();

        let loaded = load_view(tmp.path());
        assert!(loaded.error.is_none());
        assert_eq!(loaded.floors.len(), 1);
        assert_eq!(
            loaded.floors[0].latest_path.as_deref(),
            Some("sketch-1F-001.jpg")
        );

        // 破損 KDL は読取エラーになり、更新で空上書きしない
        let kdl_path = tmp.path().join(SKETCH_STATE_REL);
        fs::write(&kdl_path, "corrupt {{{ not kdl").unwrap();
        let broken = load_view(tmp.path());
        assert!(broken.error.is_some());
        assert!(
            update_file(
                tmp.path(),
                &SketchStateUpdateInput {
                    floor: "1F".into(),
                    action: SketchStateAction::ClearApplied,
                    path: None,
                    mtime_ms: None,
                    plan_version: None,
                    grid_module_mm: None,
                }
            )
            .is_err()
        );
        assert_eq!(
            fs::read_to_string(&kdl_path).unwrap(),
            "corrupt {{{ not kdl"
        );
    }
}
