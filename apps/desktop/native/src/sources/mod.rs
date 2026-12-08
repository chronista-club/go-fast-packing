pub mod diff;
pub mod resolve;
pub mod scan;
pub(crate) mod service;

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::echoes::workspace;

pub use gfp_case_store::codec::SOURCES_VERSION as LEDGER_VERSION;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Pdf,
    Cad,
    Image,
    Office,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    Indexed,
    Listed,
    IndexFailed,
    CloudPlaceholder,
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceFile {
    pub path: String,
    pub kind: FileKind,
    pub size: u64,
    pub mtime_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub status: FileStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SheetEntry {
    pub file: String,
    pub page: usize,
    pub drawing_no: Option<String>,
    pub name: Option<String>,
    pub discipline: Option<String>,
    #[serde(default)]
    pub needs_vision: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Confirmed,
    Assumed,
    Placeholder,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub id: String,
    pub taken_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issuer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub confidence: Confidence,
    pub files: Vec<SourceFile>,
    pub sheets: Vec<SheetEntry>,
}

impl SourceFile {
    fn identity(&self) -> (&str, FileKind, u64, Option<&str>, FileStatus) {
        (
            self.path.as_str(),
            self.kind,
            self.size,
            self.sha256.as_deref(),
            self.status,
        )
    }
}

impl Snapshot {
    pub fn same_contents(&self, other: &Self) -> bool {
        self.files.len() == other.files.len()
            && self
                .files
                .iter()
                .zip(&other.files)
                .all(|(a, b)| a.identity() == b.identity())
            && self.sheets == other.sheets
    }

    pub fn apply_patch(&mut self, patch: &SnapshotPatch) -> anyhow::Result<bool> {
        fn norm(v: &str) -> Option<String> {
            let t = v.trim();
            (!t.is_empty()).then(|| t.to_string())
        }
        let mut next = self.clone();
        let mut touched = false;
        if let Some(v) = &patch.received_at {
            let v = norm(v);
            if let Some(d) = &v
                && chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_err()
            {
                anyhow::bail!("received_at は YYYY-MM-DD で指定してください: {d}");
            }
            next.received_at = v;
            touched = true;
        }
        if let Some(v) = &patch.issuer {
            next.issuer = norm(v);
            touched = true;
        }
        if let Some(v) = &patch.label {
            next.label = norm(v);
            touched = true;
        }
        match patch.confidence {
            Some(c) => next.confidence = c,
            None if touched => next.confidence = Confidence::Confirmed,
            None => {}
        }
        let changed = next != *self;
        *self = next;
        Ok(changed)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct SnapshotPatch {
    #[serde(default)]
    pub received_at: Option<String>,
    #[serde(default)]
    pub issuer: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub confidence: Option<Confidence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourcesLedger {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub extra_roots: Vec<String>,
    #[serde(default)]
    pub snapshots: Vec<Snapshot>,
}

fn default_version() -> u32 {
    LEDGER_VERSION
}

impl Default for SourcesLedger {
    fn default() -> Self {
        Self {
            version: LEDGER_VERSION,
            extra_roots: Vec::new(),
            snapshots: Vec::new(),
        }
    }
}

impl SourcesLedger {
    pub fn latest(&self) -> Option<&Snapshot> {
        self.snapshots.last()
    }

    pub fn record(&mut self, scanned: Snapshot) -> bool {
        if self.latest().is_some_and(|l| l.same_contents(&scanned)) {
            return false;
        }
        self.snapshots.push(scanned);
        true
    }

    pub fn sheet_cache(&self) -> scan::SheetCache {
        let mut cache = scan::SheetCache::default();
        for snap in self.snapshots.iter().rev() {
            // このスナップショットの目次を file ごとに畳んでおく（files × sheets を避ける）。
            let mut by_file: std::collections::HashMap<&str, Vec<SheetEntry>> =
                std::collections::HashMap::new();
            for sheet in &snap.sheets {
                by_file
                    .entry(sheet.file.as_str())
                    .or_default()
                    .push(sheet.clone());
            }
            for file in &snap.files {
                if file.status != FileStatus::Indexed {
                    continue;
                }
                let Some(sha) = file.sha256.as_deref() else {
                    continue;
                };
                let sheets = by_file.remove(file.path.as_str()).unwrap_or_default();
                cache.insert(sha.to_string(), sheets);
            }
        }
        cache
    }

    pub fn latest_diff(&self) -> Option<diff::SnapshotDiff> {
        let latest = self.latest()?;
        let prev = self
            .snapshots
            .len()
            .checked_sub(2)
            .map(|i| &self.snapshots[i]);
        Some(diff::SnapshotDiff::between(prev, latest))
    }

    pub fn update_snapshot(&mut self, id: &str, patch: &SnapshotPatch) -> anyhow::Result<bool> {
        let snap = self
            .snapshots
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or_else(|| anyhow::anyhow!("スナップショットが見つからない: {id}"))?;
        snap.apply_patch(patch)
    }

    pub fn load(case_dir: &Path) -> anyhow::Result<Self> {
        let Some(value) = source_store(case_dir).read_value()? else {
            return Ok(Self::default());
        };
        serde_json::from_value(value).map_err(Into::into)
    }

    pub fn save(&self, case_dir: &Path) -> anyhow::Result<()> {
        source_store(case_dir).save(&serde_json::to_value(self)?)
    }
}

fn source_store(case_dir: &Path) -> gfp_case_store::store::CaseFile {
    gfp_case_store::store::CaseFile::new(
        workspace::case_sources_kdl(case_dir),
        gfp_case_store::codec::Kind::Sources,
    )
    .scoped(case_dir)
    .with_locks(workspace::root().join("locks"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, sha: Option<&str>) -> SourceFile {
        SourceFile {
            path: path.into(),
            kind: FileKind::Pdf,
            size: 10,
            mtime_ms: 1_000,
            sha256: sha.map(str::to_string),
            status: FileStatus::Indexed,
        }
    }

    fn snap(id: &str, files: Vec<SourceFile>) -> Snapshot {
        Snapshot {
            id: id.into(),
            taken_at: "2026-09-02T00:00:00Z".into(),
            received_at: None,
            issuer: None,
            label: None,
            confidence: Confidence::Assumed,
            files,
            sheets: Vec::new(),
        }
    }

    #[test]
    fn record_skips_identical_contents_and_keeps_confirmed_fields() {
        let mut ledger = SourcesLedger::default();
        let mut first = snap("a", vec![file("01_意匠図/A-01.pdf", Some("x"))]);
        first.received_at = Some("2026-05-08".into());
        first.confidence = Confidence::Confirmed;
        assert!(ledger.record(first));

        let second = snap("b", vec![file("01_意匠図/A-01.pdf", Some("x"))]);
        assert!(!ledger.record(second), "中身が同じなら追加しない");
        assert_eq!(ledger.snapshots.len(), 1);
        assert_eq!(ledger.latest().unwrap().id, "a");
        assert_eq!(
            ledger.latest().unwrap().confidence,
            Confidence::Confirmed,
            "確定は保たれる"
        );
    }

    #[test]
    fn record_appends_on_change_and_never_drops_old() {
        let mut ledger = SourcesLedger::default();
        ledger.record(snap("a", vec![file("A-01.pdf", Some("x"))]));
        let changed = ledger.record(snap(
            "b",
            vec![
                file("A-01.pdf", Some("x")),
                file("20260715/S-201.pdf", Some("y")),
            ],
        ));
        assert!(changed);
        assert_eq!(ledger.snapshots.len(), 2);
        assert_eq!(
            ledger.snapshots[0].id, "a",
            "旧スナップショットは残る（pin の根拠）"
        );
        assert_eq!(ledger.latest().unwrap().id, "b");
    }

    #[test]
    fn record_detects_content_change_of_same_path() {
        let mut ledger = SourcesLedger::default();
        ledger.record(snap("a", vec![file("S-201.pdf", Some("old"))]));
        assert!(ledger.record(snap("b", vec![file("S-201.pdf", Some("new"))])));
    }

    #[test]
    fn apply_patch_confirms_when_a_human_touches_it() {
        let mut ledger = SourcesLedger::default();
        let mut s = snap("a", vec![file("A-01.pdf", Some("x"))]);
        s.received_at = Some("2026-05-08".into());
        ledger.record(s);

        let changed = ledger
            .update_snapshot(
                "a",
                &SnapshotPatch {
                    issuer: Some("  ○○設計事務所 ".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(changed);
        let l = ledger.latest().unwrap();
        assert_eq!(
            l.issuer.as_deref(),
            Some("○○設計事務所"),
            "前後の空白は落とす"
        );
        assert_eq!(
            l.received_at.as_deref(),
            Some("2026-05-08"),
            "無いキーは触らない"
        );
        assert_eq!(l.confidence, Confidence::Confirmed);

        let p = SnapshotPatch {
            received_at: Some("2026-07-15".into()),
            label: Some("7月15日受領図".into()),
            ..Default::default()
        };
        assert!(ledger.update_snapshot("a", &p).unwrap());
        assert!(
            !ledger.update_snapshot("a", &p).unwrap(),
            "同じ値は変化なし"
        );
        assert_eq!(
            ledger.latest().unwrap().received_at.as_deref(),
            Some("2026-07-15")
        );

        assert!(
            ledger
                .update_snapshot(
                    "a",
                    &SnapshotPatch {
                        received_at: Some("".into()),
                        confidence: Some(Confidence::Assumed),
                        ..Default::default()
                    }
                )
                .unwrap()
        );
        let l = ledger.latest().unwrap();
        assert_eq!(l.received_at, None);
        assert_eq!(l.confidence, Confidence::Assumed, "明示の確度が勝つ");

        for bad in ["2026-13-40", "2026/07/15", "7月15日"] {
            let before = ledger.clone();
            assert!(
                ledger
                    .update_snapshot(
                        "a",
                        &SnapshotPatch {
                            received_at: Some(bad.into()),
                            ..Default::default()
                        }
                    )
                    .is_err(),
                "{bad}"
            );
            assert_eq!(ledger, before);
        }
        assert!(
            ledger
                .update_snapshot("nope", &SnapshotPatch::default())
                .is_err()
        );
    }

    #[test]
    fn contract_fixture_round_trips_exactly() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../sample/fixtures/gfp-sources/sources.json");
        let raw = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("fixture {}: {e}", path.display()));
        let ledger: SourcesLedger = serde_json::from_str(&raw).expect("gfp-app の形で読める");
        assert_eq!(ledger.snapshots.len(), 2);
        assert_eq!(
            ledger.latest().unwrap().id,
            "01992a3c-0000-7000-8000-000000000002"
        );
        let expected: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(
            serde_json::to_value(&ledger).unwrap(),
            expected,
            "書き戻すと fixture と同じ JSON（キーの取捨も含めて一致）"
        );
    }

    #[test]
    fn ledger_round_trips_and_missing_is_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let case = tmp.path().join("架空製作所第1工場");
        assert_eq!(
            SourcesLedger::load(&case).unwrap(),
            SourcesLedger::default(),
            "無ければ空"
        );

        let mut ledger = SourcesLedger::default();
        ledger.record(snap("a", vec![file("A-01.pdf", Some("x"))]));
        std::fs::create_dir_all(&case).unwrap();
        ledger.save(&case).unwrap();
        assert!(
            workspace::case_sources_kdl(&case)
                .with_extension("kdl")
                .is_file(),
            "新規資料台帳はKDL"
        );
        assert!(
            workspace::case_sources_kdl(&case).exists(),
            "<案件>/GFP/sources.json"
        );
        assert_eq!(SourcesLedger::load(&case).unwrap(), ledger);

        let raw = std::fs::read_to_string(workspace::case_sources_kdl(&case).with_extension("kdl"))
            .unwrap();
        assert!(
            !raw.contains(&*tmp.path().to_string_lossy()),
            "絶対パスを含まない"
        );
    }

    #[test]
    fn broken_ledger_is_reported_without_changing_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        let case = tmp.path().join("案件");
        let path = workspace::case_sources_kdl(&case);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{ not json").unwrap();
        assert!(SourcesLedger::load(&case).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ not json");
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
    }

    #[test]
    fn newer_ledger_is_never_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        let case = tmp.path().join("案件");
        let path = workspace::case_sources_kdl(&case);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let future = r#"{"version": 99, "snapshots": [{"future": true}]}"#;
        std::fs::write(&path, future).unwrap();

        assert!(SourcesLedger::load(&case).is_err());
        let mut ledger = SourcesLedger::default();
        assert!(ledger.record(snap("a", vec![file("A-01.pdf", Some("x"))])));
        assert!(ledger.save(&case).is_err(), "save は拒否");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            future,
            "ファイルは無傷"
        );
        assert!(temp_files(&case).is_empty(), "temp も残さない");
    }

    fn temp_files(case: &Path) -> Vec<String> {
        std::fs::read_dir(workspace::case_gfp_dir(case))
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| n.starts_with("sources.kdl.tmp"))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn save_leaves_no_temp_file() {
        let tmp = tempfile::tempdir().unwrap();
        let case = tmp.path().join("案件");
        let mut ledger = SourcesLedger::default();
        ledger.record(snap("a", vec![file("A-01.pdf", Some("x"))]));
        std::fs::create_dir_all(&case).unwrap();
        ledger.save(&case).unwrap();
        let path = workspace::case_sources_kdl(&case);
        assert!(path.exists());
        assert!(temp_files(&case).is_empty(), "temp の残骸なし");
        assert_eq!(SourcesLedger::load(&case).unwrap(), ledger);
    }

    #[test]
    fn record_ignores_mtime_only_changes() {
        let mut ledger = SourcesLedger::default();
        ledger.record(snap("a", vec![file("A-01.pdf", Some("x"))]));
        let mut resynced = file("A-01.pdf", Some("x"));
        resynced.mtime_ms = 9_999_999;
        assert!(
            !ledger.record(snap("b", vec![resynced])),
            "sha256 が同じなら同じ受領物"
        );
        assert_eq!(ledger.snapshots.len(), 1);
    }

    #[test]
    fn latest_diff_compares_last_two_snapshots() {
        let mut ledger = SourcesLedger::default();
        assert!(ledger.latest_diff().is_none(), "台帳が空");
        ledger.record(snap("a", vec![file("A-01.pdf", Some("x"))]));
        let d = ledger.latest_diff().unwrap();
        assert_eq!(d.prev, None, "初回は比較相手なし");
        assert!(d.is_empty());
        ledger.record(snap(
            "b",
            vec![
                file("A-01.pdf", Some("x")),
                file("20260715/S-201.pdf", Some("y")),
            ],
        ));
        let d = ledger.latest_diff().unwrap();
        assert_eq!(d.prev.as_ref().map(|p| p.id.as_str()), Some("a"));
        assert_eq!(
            d.other_files.added,
            vec!["20260715/S-201.pdf".to_string()],
            "このテストの snap は sheets を持たないので other_files 側"
        );
    }

    #[test]
    fn contract_fixture_diff_reports_new_sheets() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../sample/fixtures/gfp-sources/sources.json");
        let ledger: SourcesLedger =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let d = ledger.latest_diff().unwrap();
        assert_eq!(
            d.prev.as_ref().map(|p| p.id.as_str()),
            Some("01992a3c-0000-7000-8000-000000000001")
        );
        assert_eq!(
            d.new_sheets
                .iter()
                .map(|r| (r.file.as_str(), r.page))
                .collect::<Vec<_>>(),
            vec![
                ("20260715/S-201 基礎伏図.pdf", 1),
                ("20260715/S-201 基礎伏図.pdf", 2)
            ]
        );
        assert!(d.revised_sheets.is_empty() && d.removed_sheets.is_empty());
        assert_eq!(
            d.other_files.added,
            vec!["Box/未ダウンロード.pdf".to_string()]
        );
        assert!(d.other_files.changed.is_empty() && d.other_files.removed.is_empty());
        assert!(d.duplicates.is_empty());
    }

    #[test]
    fn json_shape_matches_spec_vocabulary() {
        let s = snap("a", vec![file("A-01.pdf", None)]);
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["confidence"], "assumed");
        assert_eq!(v["files"][0]["kind"], "pdf");
        assert_eq!(v["files"][0]["status"], "indexed");
        assert!(v["files"][0].get("sha256").is_none(), "None は省略");
        assert!(
            v.get("received_at").is_none(),
            "未入力は省略（入力を必須にしない）"
        );
    }
}
