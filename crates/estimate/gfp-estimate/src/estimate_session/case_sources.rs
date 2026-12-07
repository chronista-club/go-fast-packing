//! 案件フォルダの資料台帳 (`<案件>/GFP/sources.json`) を積算側から**読む** (L-3 = R3)。
//!
//! 台帳は gfp-app が書く (`apps/desktop/native/src/sources/`、`docs/PROJECT-SOURCES.md` §2.2)。
//! 積算 MCP は読むだけで書かない。要るのは
//! - 最新スナップショットの id (= セッションの pin、`EstimateSession::snapshot_id`)
//! - sha256 → 相対パス (原本が動いた / 改訂されたときの再解決、`originals::resolve_original`)
//!
//! だけなので、schema の**部分集合**を serde で読む (未知のキーは無視)。gfp-app とはプロセスも
//! crate も別で、`GFP_APP_SUPPORT_DIR` と同じく「コードは共有せず同じ SPEC を参照」する。
//! 形の一致は `sample/fixtures/gfp-sources/sources.json` を**両 crate のテストが読む**ことで担保する
//! (契約テスト。gfp-app 側は round-trip、こちらは読み出し)。
//!
//! 案件フォルダは gfp-app が注入時に env [`ENV_CASE_DIR`] で渡す (`echoes/mcp_local.rs`)。
//! Claude Desktop の `gfp-local` (手書き設定) や REST では未設定 = 台帳無し (従来どおり原本コピー)。

use std::path::{Path, PathBuf};

use serde::Deserialize;
use unicode_normalization::UnicodeNormalization;

/// 案件フォルダの env。gfp-app が `--mcp-config` の `env` で渡す。
pub const ENV_CASE_DIR: &str = "GFP_CASE_DIR";
/// 案件フォルダ直下の GFP 所有ディレクトリ (`docs/PROJECT-LAYOUT.md` §2.1)。台帳の対象外。
pub const GFP_DIR: &str = "GFP";
/// 台帳ファイル名 (`<案件>/GFP/sources.json`)。
pub const SOURCES_KDL: &str = "sources.kdl";

/// 案件フォルダ (canonicalize 済み) と、その台帳の読み口。
#[derive(Debug, Clone)]
pub struct CaseSources {
    case_dir: PathBuf,
}

/// `sources.json` の部分集合 (`SourcesLedger`)。
#[derive(Debug, Clone, Deserialize)]
struct LedgerMin {
    #[serde(default)]
    snapshots: Vec<SnapshotMin>,
}

/// 受領スナップショットの部分集合 (`Snapshot`)。pin と、LLM への応答 (「◯月◯日受領図に pin した」)
/// に要るものだけ。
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
    /// その sha256 の PDF がこのスナップショットに載っているか (pin の妥当性、レビュー指摘)。
    /// 受領後に**再スキャンされていない** PDF を束ねても pin を進めない — 「その図面を含まない
    /// 受領図による」という嘘を作らないため (`mod.rs::add_document_from_path`)。
    /// 判定と pin は**同じ 1 回の読み**のスナップショットに対して行う (台帳を 2 回読むと、間に
    /// gfp-app のスキャンが挟まって「古い最新で判定 → 新しい最新に pin」が起きる)。
    pub fn has_sha256(&self, sha256: &str) -> bool {
        self.files
            .iter()
            .any(|f| f.sha256.as_deref() == Some(sha256))
    }

    /// 台帳に載る図面 PDF の集合 (sha256)。PDF 以外 / placeholder は sha256 が無いので含まれない。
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

/// pin の現在地 (L-4 = R4、`GetSession` の応答)。
#[derive(Debug, Clone)]
pub struct PinStatus {
    /// 台帳の最新スナップショット
    pub latest: SnapshotMin,
    /// セッションが pin しているスナップショット。台帳に無ければ None (台帳を作り直した等)
    pub pinned: Option<SnapshotMin>,
}

impl PinStatus {
    /// pin が最新より古い (台帳が更新されている)。台帳に無い pin も「古い」扱い。
    pub fn behind(&self) -> bool {
        self.pinned.as_ref().is_none_or(|p| p.id != self.latest.id)
    }

    /// pin と最新で**図面 PDF の集合** (sha256) が違う = 改訂図の受領 / 図面の増減。積算士が取るべき
    /// 行動 (改訂図を束ねて pin を進める) はこのときだけ — 内訳書の差し替えや目次の読み直しでも
    /// スナップショットは増えるが、束ねる図面が無い (レビュー指摘: hint が毎回「改訂図が届いた」と
    /// 言うのは誤り)。pin が台帳に無ければ分からないので true (慎重側)。
    pub fn pdf_changed(&self) -> bool {
        self.pinned
            .as_ref()
            .is_none_or(|p| p.pdf_shas() != self.latest.pdf_shas())
    }
}

/// `files[]` の部分集合 (`SourceFile`)。PDF 以外 / placeholder は sha256 が無い。
#[derive(Debug, Clone, Deserialize)]
struct FileMin {
    path: String,
    #[serde(default)]
    sha256: Option<String>,
}

impl CaseSources {
    /// env [`ENV_CASE_DIR`] から。未設定 / 空なら None。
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

    /// `<案件>/GFP/sources.json`
    pub fn ledger_path(&self) -> PathBuf {
        self.case_dir.join(GFP_DIR).join(SOURCES_KDL)
    }

    /// 台帳を読む。無い / 読めない → None (warn)。積算側は台帳が無くても動く (pin が無いだけ)。
    fn load(&self) -> Option<LedgerMin> {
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
            Ok(l) => Some(l),
            Err(e) => {
                tracing::warn!(path = %path.display(), "sources.kdl を読めない (pin 無しで続行): {e}");
                None
            }
        }
    }

    /// 最新の受領スナップショット (= 台帳末尾)。無ければ None。
    pub fn latest_snapshot(&self) -> Option<SnapshotMin> {
        self.load()?.snapshots.pop()
    }

    /// pin の現在地 (L-4 = R4): 台帳を **1 回**読んで、pin したスナップショットと最新を同時に見る
    /// (2 回読むと間に gfp-app のスキャンが挟まり「古い最新」と比べうる)。台帳が無い / 空なら None。
    pub fn pin_status(&self, pin: &str) -> Option<PinStatus> {
        let ledger = self.load()?;
        let pinned = ledger.snapshots.iter().find(|s| s.id == pin).cloned();
        let latest = ledger.snapshots.into_iter().last()?;
        Some(PinStatus { latest, pinned })
    }

    /// 案件フォルダからの相対パス (`/` 区切り・NFC、台帳の `files[].path` と同じ形)。
    ///
    /// 案件フォルダの外、または root 直下の `GFP/` 配下 (台帳の対象外 = GFP 自身の成果物) は None。
    /// 実在するファイルだけ扱う (canonicalize が要る)。
    pub fn relative_path(&self, abs: &Path) -> Option<String> {
        let abs = abs.canonicalize().ok()?;
        let rel = abs.strip_prefix(&self.case_dir).ok()?;
        let first = rel.components().next()?;
        if first.as_os_str() == GFP_DIR {
            return None;
        }
        Some(relative_nfc(rel))
    }

    /// 台帳 / セッション由来の相対パスを**案件フォルダ内に閉じ込めて**解決する (レビュー指摘、セキュリティ)。
    ///
    /// `source_path` (`sessions.json`) も `files[].path` (`sources.json`) も案件フォルダ内の可視ファイルで、
    /// Box 共有の相手が書ける。`Path::join` は絶対パスでベースを捨て `..` も素通りするので、
    /// 絶対パス / `..` / prefix を拒否し、canonicalize 後も `case_dir` 配下か再確認する
    /// (案件内から外を指す symlink もここで落ちる)。無い / 外なら None。
    pub fn resolve_in_case(&self, rel: &str) -> Option<PathBuf> {
        let p = Path::new(rel);
        if p.components().next().is_none()
            || p.is_absolute()
            || p.components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return None;
        }
        // 原本は通常ファイルだけ (空パス → case_dir 自身、ディレクトリ、デバイスは None)
        self.case_dir
            .join(p)
            .canonicalize()
            .ok()
            .filter(|c| c.starts_with(&self.case_dir) && c.is_file())
    }

    /// sha256 に一致する台帳上のパス (相対) を**新しいスナップショットから順に**返す (重複なし)。
    /// 原本が動いた / 改訂されたときの再解決に使う。
    pub fn paths_for_sha256(&self, sha256: &str) -> Vec<String> {
        let Some(ledger) = self.load() else {
            return Vec::new();
        };
        let mut out: Vec<String> = Vec::new();
        for snap in ledger.snapshots.iter().rev() {
            for f in &snap.files {
                if f.sha256.as_deref() == Some(sha256) && !out.contains(&f.path) {
                    out.push(f.path.clone());
                }
            }
        }
        out
    }
}

/// クラウド同期の placeholder か (macOS `SF_DATALESS`)。gfp-app `scan::is_dataless` と同じ。
/// **中身を読むと暗黙ダウンロードが走る** (`docs/PROJECT-SOURCES.md` §6-2)。他 OS は常に false。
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

/// `/` 区切り・NFC。APFS / Drive が返す NFD を揃える (gfp-app `scan::relative_nfc` と同じ規則)。
pub(crate) fn relative_nfc(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().nfc().collect::<String>())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// 両 crate が読む契約 fixture (`sample/fixtures/gfp-sources/sources.json`)。
    pub(crate) fn fixture() -> String {
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../sample/fixtures/gfp-sources/sources.json");
        std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("fixture {}: {e}", p.display()))
    }

    /// fixture を `<案件>/GFP/sources.json` に置いた案件フォルダを作る。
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

    /// 契約テスト: gfp-app が書く形 (fixture) から pin と sha256 → パスが取れる。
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

        // 2 つのスナップショットに載る A-01 は 1 回だけ、新しい方から
        assert_eq!(
            case.paths_for_sha256(&"a".repeat(64)),
            vec!["01_意匠図/A-01 配置図.pdf".to_string()]
        );
        // 新しいスナップショットにだけ載る S-201
        assert_eq!(
            case.paths_for_sha256(&"b".repeat(64)),
            vec!["20260715/S-201 基礎伏図.pdf".to_string()]
        );
        // 無い sha256 / sha256 の無い placeholder は空
        assert!(case.paths_for_sha256(&"f".repeat(64)).is_empty());

        // pin の妥当性: 同じ 1 回の読みのスナップショットに対して判定する
        assert!(latest.has_sha256(&"b".repeat(64)));
        assert!(!latest.has_sha256(&"f".repeat(64)), "無い sha256");
        assert!(
            !latest.has_sha256(""),
            "sha256 の無い placeholder は一致しない"
        );
    }

    /// R4 (L-4): pin の現在地。台帳を 1 回読んで pin と最新を同時に見る。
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
        assert_eq!(st.latest.id, new);
        assert_eq!(st.pinned.as_ref().map(|p| p.id.as_str()), Some(old));
        assert_eq!(
            st.pinned.as_ref().and_then(|p| p.received_at.as_deref()),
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
        assert!(st.pinned.is_none());
        assert!(st.pdf_changed(), "分からなければ慎重側 (true)");
        let none = CaseSources::new(tmp.path().join("台帳なし"));
        assert!(none.pin_status(old).is_none(), "台帳が無ければ None");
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

    /// R4: 図面以外 (内訳書) だけが変わって台帳が進んだ → pin は古いが図面 PDF は同じ (束ねる図面が無い)。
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

    /// 台帳が無い案件でも動く (pin が無いだけ)。壊れた台帳も None。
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

    /// 相対パス: 案件内は NFC の `/` 区切り、`GFP/` 配下と案件外は None。
    #[test]
    fn relative_path_is_nfc_and_excludes_gfp_and_outside() {
        let tmp = tempfile::tempdir().unwrap();
        let case_dir = tmp.path().join("案件");
        // NFD の「ガ」(U+30AB U+3099) を含むフォルダ名 — APFS が返す形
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
