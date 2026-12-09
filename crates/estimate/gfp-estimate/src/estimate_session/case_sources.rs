use std::path::{Path, PathBuf};

use serde::Deserialize;
use unicode_normalization::UnicodeNormalization;

pub const ENV_CASE_DIR: &str = "GFP_CASE_DIR";
pub const GFP_DIR: &str = "GFP";
pub const SOURCES_KDL: &str = "sources.kdl";

#[derive(Debug, Clone)]
pub struct CaseSources {
    case_dir: PathBuf,
}

#[derive(Debug, Clone, Deserialize)]
struct LedgerMin {
    #[serde(default)]
    snapshots: Vec<SnapshotMin>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SnapshotMin {
    pub id: String,
    #[serde(default)]
    pub received_at: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    files: Vec<FileMin>,
}

impl SnapshotMin {
    pub fn has_sha256(&self, sha256: &str) -> bool {
        self.files
            .iter()
            .any(|f| f.sha256.as_deref() == Some(sha256))
    }

    fn pdf_shas(&self) -> std::collections::BTreeSet<&str> {
        self.files
            .iter()
            .filter_map(|f| f.sha256.as_deref())
            .collect()
    }

    /// tool 応答用 (`pinned`)。LLM が「7月15日受領図による」と言えるように受領日 / 表示名を添える。
    pub fn to_pinned_json(&self) -> serde_json::Value {
        serde_json::json!({
            "snapshot_id": self.id,
            "received_at": self.received_at,
            "label": self.label,
        })
    }
}

/// 1 回の `sources.kdl` 読取から復元された資料台帳スナップショット証跡。
/// [`PinStatus`] は本型を消費する [`Self::pin_status`] からしか構築できず、複数回読取を跨いだ不整合比較を型で封じる。
#[derive(Debug, Clone)]
pub struct LoadedLedger {
    snapshots: Vec<SnapshotMin>,
}

impl LoadedLedger {
    #[cfg(test)]
    pub(crate) fn from_snapshots(snapshots: Vec<SnapshotMin>) -> Self {
        Self { snapshots }
    }

    pub fn into_latest(mut self) -> Option<SnapshotMin> {
        self.snapshots.pop()
    }

    pub fn pin_status(self, pin: &str) -> Option<PinStatus> {
        let pinned = self.snapshots.iter().find(|s| s.id == pin).cloned();
        let latest = self.snapshots.into_iter().last()?;
        Some(PinStatus { latest, pinned })
    }

    fn paths_for_sha256(&self, sha256: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for snap in self.snapshots.iter().rev() {
            for f in &snap.files {
                if f.sha256.as_deref() == Some(sha256) && !out.contains(&f.path) {
                    out.push(f.path.clone());
                }
            }
        }
        out
    }
}

#[derive(Debug, Clone)]
pub struct PinStatus {
    latest: SnapshotMin,
    pinned: Option<SnapshotMin>,
}

impl PinStatus {
    pub fn latest(&self) -> &SnapshotMin {
        &self.latest
    }

    pub fn pinned(&self) -> Option<&SnapshotMin> {
        self.pinned.as_ref()
    }

    pub fn behind(&self) -> bool {
        self.pinned.as_ref().is_none_or(|p| p.id != self.latest.id)
    }

    pub fn pdf_changed(&self) -> bool {
        self.pinned
            .as_ref()
            .is_none_or(|p| p.pdf_shas() != self.latest.pdf_shas())
    }
}

#[derive(Debug, Clone, Deserialize)]
struct FileMin {
    path: String,
    #[serde(default)]
    sha256: Option<String>,
}

impl CaseSources {
    pub fn from_env() -> Option<Self> {
        std::env::var(ENV_CASE_DIR)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(|s| Self::new(PathBuf::from(s)))
    }

    /// 案件フォルダを canonicalize して持つ (symlink / `..` 違いで `relative_path` が外れないため)。
    pub fn new(case_dir: PathBuf) -> Self {
        let case_dir = case_dir.canonicalize().unwrap_or(case_dir);
        Self { case_dir }
    }

    pub fn case_dir(&self) -> &Path {
        &self.case_dir
    }

    pub fn ledger_path(&self) -> PathBuf {
        self.case_dir.join(GFP_DIR).join(SOURCES_KDL)
    }

    pub fn load_ledger(&self) -> Option<LoadedLedger> {
        let path = self.ledger_path();
        let value =
            match gfp_case_store::store::CaseFile::new(&path, gfp_case_store::codec::Kind::Sources)
                .scoped(&self.case_dir)
                .read_value()
            {
                Ok(Some(value)) => value,
                Ok(None) => return None,
                Err(error) => {
                    tracing::warn!("資料正本を読めない: {error}");
                    return None;
                }
            };
        match serde_json::from_value::<LedgerMin>(value) {
            Ok(l) => Some(LoadedLedger {
                snapshots: l.snapshots,
            }),
            Err(e) => {
                tracing::warn!(path = %path.display(), "sources.kdl を読めない (pin 無しで続行): {e}");
                None
            }
        }
    }

    pub fn latest_snapshot(&self) -> Option<SnapshotMin> {
        self.load_ledger()?.into_latest()
    }

    pub fn pin_status(&self, pin: &str) -> Option<PinStatus> {
        self.load_ledger()?.pin_status(pin)
    }

    pub fn relative_path(&self, abs: &Path) -> Option<String> {
        let abs = abs.canonicalize().ok()?;
        let rel = abs.strip_prefix(&self.case_dir).ok()?;
        let first = rel.components().next()?;
        if first.as_os_str() == GFP_DIR {
            return None;
        }
        Some(relative_nfc(rel))
    }

    pub fn resolve_in_case(&self, rel: &str) -> Option<PathBuf> {
        let p = Path::new(rel);
        if p.components().next().is_none()
            || p.is_absolute()
            || p.components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return None;
        }
        self.case_dir
            .join(p)
            .canonicalize()
            .ok()
            .filter(|c| c.starts_with(&self.case_dir) && c.is_file())
    }

    pub fn paths_for_sha256(&self, sha256: &str) -> Vec<String> {
        self.load_ledger()
            .map_or_else(Vec::new, |ledger| ledger.paths_for_sha256(sha256))
    }
}

#[cfg(target_os = "macos")]
pub fn is_dataless(md: &std::fs::Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    const SF_DATALESS: u32 = 0x4000_0000;
    md.st_flags() & SF_DATALESS != 0
}

#[cfg(not(target_os = "macos"))]
pub fn is_dataless(_md: &std::fs::Metadata) -> bool {
    false
}

// APFS や Google Drive が返す NFD を NFC に揃えて台帳パスと一致させる。
pub(crate) fn relative_nfc(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().nfc().collect::<String>())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn fixture() -> String {
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../sample/fixtures/gfp-sources/sources.json");
        std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("fixture {}: {e}", p.display()))
    }

    pub(crate) fn case_with_fixture(dir: &Path) -> CaseSources {
        let case = dir.join("架空製作所第1工場");
        std::fs::create_dir_all(case.join(GFP_DIR)).unwrap();
        let file = gfp_case_store::store::CaseFile::new(
            case.join(GFP_DIR).join(SOURCES_KDL),
            gfp_case_store::codec::Kind::Sources,
        )
        .scoped(&case);
        file.save(&serde_json::from_str(&fixture()).unwrap())
            .unwrap();
        CaseSources::new(case)
    }

    #[test]
    fn reads_contract_fixture() {
        let tmp = tempfile::tempdir().unwrap();
        let case = case_with_fixture(tmp.path());
        let latest = case.latest_snapshot().expect("最新スナップショット");
        assert_eq!(
            latest.id, "01992a3c-0000-7000-8000-000000000002",
            "末尾が最新"
        );
        assert_eq!(latest.received_at.as_deref(), Some("2026-07-15"));
        assert_eq!(latest.label.as_deref(), Some("7月15日受領図（構造差替）"));

        assert_eq!(
            case.paths_for_sha256(&"a".repeat(64)),
            vec!["01_意匠図/A-01 配置図.pdf".to_string()]
        );
        assert_eq!(
            case.paths_for_sha256(&"b".repeat(64)),
            vec!["20260715/S-201 基礎伏図.pdf".to_string()]
        );
        assert!(case.paths_for_sha256(&"f".repeat(64)).is_empty());

        assert!(latest.has_sha256(&"b".repeat(64)));
        assert!(!latest.has_sha256(&"f".repeat(64)), "無い sha256");
        assert!(
            !latest.has_sha256(""),
            "sha256 の無い placeholder は一致しない"
        );
    }

    #[test]
    fn pin_status_reports_behind_from_one_read() {
        let tmp = tempfile::tempdir().unwrap();
        let case = case_with_fixture(tmp.path());
        let old = "01992a3c-0000-7000-8000-000000000001";
        let new = "01992a3c-0000-7000-8000-000000000002";
        let st = case.pin_status(old).expect("台帳あり");
        assert!(st.behind(), "古い受領図に pin したまま");
        assert!(
            st.pdf_changed(),
            "S-201 が増えている = 図面 PDF の集合が違う"
        );
        assert_eq!(st.latest().id, new);
        assert_eq!(st.pinned().map(|p| p.id.as_str()), Some(old));
        assert_eq!(
            st.pinned().and_then(|p| p.received_at.as_deref()),
            Some("2026-06-30"),
            "pin 側の受領日も LLM に見せる"
        );
        let st = case.pin_status(new).unwrap();
        assert!(!st.behind(), "最新に pin 済み");
        let st = case.pin_status("nope").unwrap();
        assert!(
            st.behind(),
            "台帳に無い pin (台帳を作り直した) も『古い』扱い"
        );
        assert!(st.pinned().is_none());
        assert!(st.pdf_changed(), "分からなければ慎重側 (true)");
        let none = CaseSources::new(tmp.path().join("台帳なし"));
        assert!(none.pin_status(old).is_none(), "台帳が無ければ None");

        let loaded = case.load_ledger().expect("単一読取証跡");
        let equal_pin = loaded.pin_status(new).expect("スナップショット存在");
        assert_eq!(equal_pin.pinned().map(|p| p.id.as_str()), Some(new));
        assert!(!equal_pin.behind());
    }

    #[cfg(unix)]
    #[test]
    fn boundary_does_not_read_linked_sources_ledger() {
        let tmp = tempfile::tempdir().unwrap();
        let case = case_with_fixture(tmp.path());
        let outside = tmp.path().join("outside-sources.json");
        std::fs::rename(case.ledger_path(), &outside).unwrap();
        std::os::unix::fs::symlink(&outside, case.ledger_path()).unwrap();
        assert!(
            case.latest_snapshot().is_none(),
            "shared ledger must not follow a symlink"
        );
    }

    #[test]
    fn pin_status_pdf_unchanged_when_only_other_files_changed() {
        let tmp = tempfile::tempdir().unwrap();
        let case_dir = tmp.path().join("案件");
        std::fs::create_dir_all(case_dir.join(GFP_DIR)).unwrap();
        let ledger = serde_json::json!({
            "version": 1,
            "snapshots": [
                { "id": "s1", "taken_at": "2026-07-01T00:00:00Z", "confidence": "assumed",
                  "files": [
                    { "path": "A-01.pdf", "kind": "pdf", "size": 1, "mtime_ms": 0, "sha256": "a", "status": "indexed" },
                    { "path": "内訳書.xlsx", "kind": "office", "size": 10, "mtime_ms": 0, "status": "listed" } ],
                  "sheets": [] },
                { "id": "s2", "taken_at": "2026-07-02T00:00:00Z", "confidence": "assumed",
                  "files": [
                    { "path": "A-01.pdf", "kind": "pdf", "size": 1, "mtime_ms": 0, "sha256": "a", "status": "indexed" },
                    { "path": "内訳書.xlsx", "kind": "office", "size": 20, "mtime_ms": 0, "status": "listed" },
                    { "path": "Box/未DL.pdf", "kind": "pdf", "size": 1, "mtime_ms": 0, "status": "cloud_placeholder" } ],
                  "sheets": [] }
            ]
        });
        gfp_case_store::store::CaseFile::new(
            case_dir.join(GFP_DIR).join(SOURCES_KDL),
            gfp_case_store::codec::Kind::Sources,
        )
        .scoped(&case_dir)
        .save(&ledger)
        .unwrap();
        let case = CaseSources::new(case_dir);
        let st = case.pin_status("s1").unwrap();
        assert!(st.behind(), "台帳は進んでいる");
        assert!(
            !st.pdf_changed(),
            "図面 PDF (sha256) の集合は同じ — placeholder は sha256 が無いので数えない"
        );
    }

    #[test]
    fn missing_or_broken_ledger_yields_none() {
        let tmp = tempfile::tempdir().unwrap();
        let case = CaseSources::new(tmp.path().to_path_buf());
        assert!(case.latest_snapshot().is_none());
        assert!(case.paths_for_sha256("x").is_empty());
        std::fs::create_dir_all(case.ledger_path().parent().unwrap()).unwrap();
        std::fs::write(case.ledger_path(), "{ broken").unwrap();
        assert!(case.latest_snapshot().is_none());
        assert!(
            case.pin_status("x").is_none(),
            "壊れた台帳でも GetSession は従来どおり動く"
        );
    }

    #[test]
    fn relative_path_is_nfc_and_excludes_gfp_and_outside() {
        let tmp = tempfile::tempdir().unwrap();
        let case_dir = tmp.path().join("案件");
        let nfd_dir = case_dir.join("01_意匠\u{30AB}\u{3099}");
        std::fs::create_dir_all(&nfd_dir).unwrap();
        std::fs::write(nfd_dir.join("A-01.pdf"), b"%PDF").unwrap();
        std::fs::create_dir_all(case_dir.join("GFP/estimate")).unwrap();
        std::fs::write(case_dir.join("GFP/estimate/x.pdf"), b"%PDF").unwrap();
        std::fs::write(tmp.path().join("outside.pdf"), b"%PDF").unwrap();

        let case = CaseSources::new(case_dir.clone());
        let rel = case
            .relative_path(&nfd_dir.join("A-01.pdf"))
            .expect("案件内");
        assert_eq!(rel, "01_意匠\u{30AC}/A-01.pdf", "NFC に揃う");
        assert!(rel.contains('/') && !rel.contains('\\'));
        assert_eq!(
            case.relative_path(&case_dir.join("GFP/estimate/x.pdf")),
            None,
            "GFP/ 配下は台帳の対象外"
        );
        assert_eq!(case.relative_path(&tmp.path().join("outside.pdf")), None);
        assert_eq!(case.relative_path(&case_dir.join("無い.pdf")), None);
    }

    /// 閉じ込め: 案件内の相対パスだけ解決し、絶対パス / `..` / 外向き symlink / 無いものは None。
    #[cfg(unix)]
    #[test]
    fn resolve_in_case_rejects_escapes() {
        let tmp = tempfile::tempdir().unwrap();
        let case_dir = tmp.path().join("案件");
        std::fs::create_dir_all(case_dir.join("01")).unwrap();
        std::fs::write(case_dir.join("01/A.pdf"), b"%PDF").unwrap();
        let outside = tmp.path().join("outside.pdf");
        std::fs::write(&outside, b"%PDF").unwrap();
        std::os::unix::fs::symlink(&outside, case_dir.join("link.pdf")).unwrap();
        let case = CaseSources::new(case_dir.clone());

        assert_eq!(
            case.resolve_in_case("01/A.pdf"),
            Some(case.case_dir().join("01/A.pdf"))
        );
        for bad in [
            "../outside.pdf",
            "01/../../outside.pdf",
            "/etc/hosts",
            outside.to_str().unwrap(),
            "link.pdf",
            "無い.pdf",
            "",
        ] {
            assert_eq!(case.resolve_in_case(bad), None, "{bad}");
        }
    }

    #[test]
    fn env_is_trimmed_and_empty_is_none() {
        // env を触るテストは他と競合しうるので、値の解釈だけ from_env と同じ規則で確認する
        let interpret = |v: &str| {
            let s = v.trim().to_string();
            (!s.is_empty()).then(|| CaseSources::new(PathBuf::from(s)))
        };
        assert!(interpret("   ").is_none());
        assert_eq!(
            interpret(" /tmp ").unwrap().case_dir(),
            Path::new("/tmp").canonicalize().unwrap()
        );
    }
}
