//! 工程の現在地の材料（`docs/PANE-MECHANISM.md` §6、S2）— 案件フォルダの 3 ファイルから**事実**を集める。
//!
//! 判定（現在地・完了・未着手）は apps/desktop/ui の純関数 `phaseStates` が行う（UI 語彙に近く、bun で
//! 安く回帰できる）。native は事実を配るだけ（`gfp:phases`）。
//!
//! | 読むもの | 書き手 | 使う事実 |
//! |---|---|---|
//! | `<案件>/GFP/sources.json` | gfp-app 自身（[`crate::sources`]） | 受領図の有無・図面枚数・受領日 |
//! | `<案件>/GFP/estimate/sessions.json` | gfp-estimate（v3、`store.rs`） | セッションの明細数・要確定数・資料数・revision・pin |
//! | `<案件>/GFP/estimate/deliveries.jsonl` | gfp-estimate（`delivery.rs`） | 納品の置き場・revision・時刻 |
//!
//! gfp-estimate のファイルは**部分集合の serde**で読む（型は共有しない。`sample/fixtures/gfp-sessions/` を
//! 両 crate のテストが読む契約テスト、L-3 の `case_sources.rs` と同じ流儀）。金額は**再計算しない**
//! （行数と要確定の数だけ — `amount()` の規則を 2 箇所に持たない）。`sessions.json` の版が自分の知る版
//! （core の `SESSIONS_VERSION`）より新しければ事実は空にして `store_error` で知らせる（L-6 の規律）。
//! 読み取りは FS を変えない。資料/積算/納品の読取失敗は store_error に集約する。

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::echoes::workspace;
use crate::session_snapshot::{SessionsSnapshot, cmp_newest_first};
use crate::sources::{Confidence, SourcesLedger};

/// 工程の判定材料（`gfp:phases` の detail）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PhaseFacts {
    /// 受領図（台帳の最新スナップショット）。台帳が無ければ None
    pub sources: Option<SourcesFacts>,
    /// 積算セッション（更新の新しい順）
    pub sessions: Vec<SessionFacts>,
    /// 納品（新しい順）
    pub deliveries: Vec<DeliveryFacts>,
    /// 資料/積算/納品台帳を読めなかった理由。None = 読めた（不在も正常扱い）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourcesFacts {
    pub snapshots: usize,
    pub files: usize,
    pub sheets: usize,
    pub received_at: Option<String>,
    pub label: Option<String>,
    pub confidence: Confidence,
}

impl SourcesFacts {
    fn of(ledger: &SourcesLedger) -> Option<Self> {
        let latest = ledger.latest()?;
        Some(Self {
            snapshots: ledger.snapshots.len(),
            files: latest.files.len(),
            sheets: latest.sheets.len(),
            received_at: latest.received_at.clone(),
            label: latest.label.clone(),
            confidence: latest.confidence,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionFacts {
    pub id: String,
    pub project_name: String,
    pub revision: u64,
    pub item_count: usize,
    /// confirmed でない明細の数（CSV 末尾の要確定リストの行数と同じ規則）
    pub pending_confirmations: usize,
    pub document_count: usize,
    pub snapshot_id: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeliveryFacts {
    pub session_id: String,
    pub path: Option<String>,
    pub revision: Option<u64>,
    pub snapshot_id: Option<String>,
    pub delivered_at: String,
    pub size: u64,
}

/// `sessions.json` の部分集合（gfp-estimate `EstimateSession`）。未知キーは無視。
#[derive(Deserialize)]
struct SessionMin {
    id: String,
    #[serde(default)]
    project_name: String,
    #[serde(default)]
    revision: u64,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    snapshot_id: Option<String>,
    #[serde(default)]
    items: Vec<ItemMin>,
    #[serde(default)]
    documents: Vec<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
struct ItemMin {
    /// 無ければ推定（gfp-estimate の既定 `Assumed` と同じ = 要確定側）
    #[serde(default)]
    confidence: Option<String>,
}

impl SessionFacts {
    fn of(s: SessionMin) -> Self {
        Self {
            id: s.id,
            project_name: s.project_name,
            revision: s.revision,
            item_count: s.items.len(),
            pending_confirmations: s
                .items
                .iter()
                .filter(|i| i.confidence.as_deref() != Some("confirmed"))
                .count(),
            document_count: s.documents.len(),
            snapshot_id: s.snapshot_id,
            updated_at: s.updated_at,
        }
    }
}

/// `deliveries.jsonl` の 1 行の部分集合（gfp-estimate `DeliveryRecord`）。
#[derive(Deserialize)]
struct DeliveryMin {
    session_id: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    revision: Option<u64>,
    #[serde(default)]
    snapshot_id: Option<String>,
    #[serde(default)]
    delivered_at: String,
    #[serde(default)]
    size: u64,
}

/// 案件フォルダの 3 ファイルから事実を集める（読み取りのみ）。
pub fn gather(case_dir: &Path) -> PhaseFacts {
    gather_with_sessions(case_dir, &SessionsSnapshot::load(case_dir))
}

pub(crate) fn gather_with_sessions(case_dir: &Path, snapshot: &SessionsSnapshot) -> PhaseFacts {
    let mut errors = Vec::new();
    let sources = match SourcesLedger::load(case_dir) {
        Ok(ledger) => SourcesFacts::of(&ledger),
        Err(error) => {
            errors.push(error.to_string());
            None
        }
    };
    let estimate_dir = workspace::case_estimate_dir(case_dir);
    let (sessions, store_error) = read_sessions(snapshot);
    if let Some(error) = store_error {
        errors.push(error);
    }
    let (deliveries, delivery_error) = read_deliveries(&estimate_dir.join("deliveries.jsonl"));
    if let Some(error) = delivery_error {
        errors.push(error);
    }
    let store_error = (!errors.is_empty()).then(|| errors.join("\n"));
    PhaseFacts {
        sources,
        sessions,
        deliveries,
        store_error,
    }
}

/// `sessions.json` を読む。無い / 空 → 空。版が新しい / 壊れている / 形が違う → 空 + 理由。
fn read_sessions(snapshot: &SessionsSnapshot) -> (Vec<SessionFacts>, Option<String>) {
    let map: HashMap<String, SessionMin> = match snapshot.project() {
        Ok(m) => m,
        Err(e) => return (Vec::new(), Some(e)),
    };
    let mut out: Vec<SessionFacts> = map.into_values().map(SessionFacts::of).collect();
    out.sort_by(|a, b| cmp_newest_first((&a.updated_at, &a.id), (&b.updated_at, &b.id)));
    (out, None)
}

/// 読めた納品行を保持し、不正行・I/O失敗も知らせる。新しい順。
fn read_deliveries(path: &Path) -> (Vec<DeliveryFacts>, Option<String>) {
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), None),
        Err(error) => {
            return (
                Vec::new(),
                Some(format!("deliveries.jsonl を読めない: {error}")),
            );
        }
    };
    let mut invalid_lines = Vec::new();
    let mut out: Vec<DeliveryFacts> = raw
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .filter_map(
            |(index, line)| match serde_json::from_str::<DeliveryMin>(line) {
                Ok(delivery) => Some(delivery),
                Err(_) => {
                    invalid_lines.push((index + 1).to_string());
                    None
                }
            },
        )
        .map(|d| DeliveryFacts {
            session_id: d.session_id,
            path: d.path,
            revision: d.revision,
            snapshot_id: d.snapshot_id,
            delivered_at: d.delivered_at,
            size: d.size,
        })
        .collect();
    out.sort_by(|a, b| b.delivered_at.cmp(&a.delivered_at));
    let error = (!invalid_lines.is_empty()).then(|| {
        format!(
            "deliveries.jsonl の {} 行目を読めない",
            invalid_lines.join(", ")
        )
    });
    (out, error)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 設計記録: 工程の読取失敗を空案件/未納品に変換しない。
    #[test]
    fn source_read_failure_is_visible_without_moving_the_ledger() {
        let tmp = tempfile::tempdir().unwrap();
        let path = workspace::case_sources_kdl(tmp.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"broken source ledger").unwrap();
        let facts = gather(tmp.path());
        assert!(facts.store_error.is_some(), "資料台帳の失敗が利用者へ届く");
        assert_eq!(std::fs::read(&path).unwrap(), b"broken source ledger");
    }

    #[test]
    fn unreadable_deliveries_are_reported_without_losing_valid_rows() {
        let tmp = tempfile::tempdir().unwrap();
        let path = workspace::case_estimate_dir(tmp.path()).join("deliveries.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{\"session_id\":\"s1\"}\ntruncated\n").unwrap();
        let facts = gather(tmp.path());
        assert_eq!(facts.deliveries.len(), 1);
        assert!(
            facts
                .store_error
                .as_deref()
                .unwrap_or("")
                .contains("deliveries.jsonl")
        );
    }

    // 設計記録: 読めない保存先を「まだ積算していない」と表示しない。
    #[test]
    fn unreadable_sessions_are_reported_in_both_views() {
        let tmp = tempfile::tempdir().unwrap();
        let path = workspace::case_estimate_dir(tmp.path()).join("sessions.json");
        // PermissionDenied は実行ユーザーに左右されるため、ディレクトリで読取失敗を作る。
        std::fs::create_dir_all(&path).unwrap();
        let facts = gather(tmp.path());
        let estimate = crate::estimate::gather(tmp.path());
        assert!(
            facts.store_error.is_some(),
            "工程: 読取失敗を空案件にしない"
        );
        assert!(
            estimate.store_error.is_some(),
            "明細: 読取失敗を空案件にしない"
        );
        assert!(path.is_dir(), "読取は保存先を変更しない");
    }

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../sample/fixtures")
            .join(name)
    }

    fn write_sessions(dir: &Path, json: &str) -> String {
        let raw = gfp_case_store::codec::encode(
            gfp_case_store::codec::Kind::Sessions,
            &serde_json::from_str(json).unwrap(),
        )
        .unwrap();
        std::fs::write(dir.join("sessions.kdl"), &raw).unwrap();
        raw
    }

    /// 3 ファイルを置いた案件フォルダを作る（fixture は両 crate の契約）。
    fn case_with_fixtures(dir: &Path) -> std::path::PathBuf {
        let case = dir.join("架空製作所第1工場");
        let est = workspace::case_estimate_dir(&case);
        std::fs::create_dir_all(&est).unwrap();
        std::fs::copy(
            fixture("gfp-sources/sources.json"),
            workspace::case_sources_kdl(&case),
        )
        .unwrap();
        std::fs::copy(
            fixture("gfp-sessions/sessions.json"),
            est.join("sessions.json"),
        )
        .unwrap();
        std::fs::copy(
            fixture("gfp-sessions/deliveries.jsonl"),
            est.join("deliveries.jsonl"),
        )
        .unwrap();
        for (path, kind) in [
            (
                workspace::case_sources_kdl(&case),
                gfp_case_store::codec::Kind::Sources,
            ),
            (
                est.join("sessions.json"),
                gfp_case_store::codec::Kind::Sessions,
            ),
        ] {
            let value: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            std::fs::remove_file(&path).unwrap();
            gfp_case_store::store::CaseFile::new(path, kind)
                .scoped(&case)
                .save(&value)
                .unwrap();
        }
        case
    }

    /// **契約テスト（S2）**: gfp-estimate が書く形の fixture から、工程の材料が取れる。
    #[test]
    fn gathers_facts_from_contract_fixtures() {
        let tmp = tempfile::tempdir().unwrap();
        let case = case_with_fixtures(tmp.path());
        let f = gather(&case);
        let src = f.sources.expect("台帳あり");
        assert_eq!((src.snapshots, src.files, src.sheets), (2, 4, 3));
        assert_eq!(src.received_at.as_deref(), Some("2026-07-15"));
        assert_eq!(src.label.as_deref(), Some("7月15日受領図（構造差替）"));
        assert_eq!(src.confidence, Confidence::Confirmed);
        assert_eq!(f.sessions.len(), 1);
        let s = &f.sessions[0];
        assert_eq!(s.project_name, "架空製作所第1工場");
        assert_eq!(
            (
                s.revision,
                s.item_count,
                s.pending_confirmations,
                s.document_count
            ),
            (3, 2, 1, 1)
        );
        assert_eq!(
            s.snapshot_id.as_deref(),
            Some("01992a3c-0000-7000-8000-000000000002")
        );
        assert_eq!(f.deliveries.len(), 1);
        let d = &f.deliveries[0];
        assert_eq!(d.path.as_deref(), Some("GFP/見積_20260904.csv"));
        assert_eq!(d.revision, Some(2));
        assert_eq!(d.session_id, s.id);
        assert!(f.store_error.is_none());
    }

    /// 何も無い案件フォルダは空の事実（エラーではない）。台帳はあるがスナップショット無しも sources: None。
    #[test]
    fn missing_files_yield_empty_facts() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(gather(tmp.path()), PhaseFacts::default());
        SourcesLedger::default().save(tmp.path()).unwrap();
        assert_eq!(
            gather(tmp.path()),
            PhaseFacts::default(),
            "スナップショット 0 は台帳なしと同じ"
        );
    }

    /// L-6 の規律: 版が新しい sessions.json は読まず、理由を載せる（ファイルは触らない）。壊れていても同じ。
    #[test]
    fn newer_or_broken_sessions_are_reported_not_parsed() {
        let tmp = tempfile::tempdir().unwrap();
        let est = workspace::case_estimate_dir(tmp.path());
        std::fs::create_dir_all(&est).unwrap();
        let future = r#"{"version": 99, "sessions": {"s": {"id": "s"}}}"#;
        let future = write_sessions(&est, future);
        let f = gather(tmp.path());
        assert!(f.sessions.is_empty());
        assert!(f.store_error.as_deref().unwrap().contains("版が新しい"));
        assert_eq!(
            std::fs::read_to_string(est.join("sessions.kdl")).unwrap(),
            future
        );

        std::fs::write(est.join("sessions.kdl"), "{ broken").unwrap();
        let f = gather(tmp.path());
        assert!(f.sessions.is_empty());
        assert!(f.store_error.as_deref().unwrap().contains("line 1"));
        assert_eq!(
            std::fs::read_to_string(est.join("sessions.kdl")).unwrap(),
            "{ broken"
        );
    }

    /// 明示変換したL-5以前の裸map（v1）もKDLとして読める。
    #[test]
    fn migrated_v1_map_is_read() {
        let tmp = tempfile::tempdir().unwrap();
        let est = workspace::case_estimate_dir(tmp.path());
        std::fs::create_dir_all(&est).unwrap();
        write_sessions(
            &est,
            r#"{"s1": {"id": "s1", "project_name": "旧", "revision": 1, "updated_at": "2026-09-01T00:00:00Z", "items": [{"confidence": "confirmed"}, {}]}}"#,
        );
        let f = gather(tmp.path());
        assert_eq!(f.sessions.len(), 1);
        assert_eq!(f.sessions[0].item_count, 2);
        assert_eq!(
            f.sessions[0].pending_confirmations, 1,
            "confidence 無しは要確定側"
        );
        assert!(f.store_error.is_none());
    }

    /// 納品台帳の読めない行は飛ばし、新しい順に並ぶ。セッションも更新の新しい順。
    #[test]
    fn deliveries_skip_bad_lines_and_sort_newest_first() {
        let tmp = tempfile::tempdir().unwrap();
        let est = workspace::case_estimate_dir(tmp.path());
        std::fs::create_dir_all(&est).unwrap();
        std::fs::write(
            est.join("deliveries.jsonl"),
            "{\"session_id\":\"a\",\"delivered_at\":\"2026-09-01T00:00:00Z\",\"size\":1}\nnot json\n{\"session_id\":\"b\",\"delivered_at\":\"2026-09-04T00:00:00Z\",\"size\":2,\"path\":\"GFP/x.csv\"}\n",
        )
        .unwrap();
        write_sessions(
            &est,
            r#"{"version": 2, "sessions": {"old": {"id": "old", "updated_at": "2026-09-01T00:00:00Z"}, "new": {"id": "new", "updated_at": "2026-09-03T00:00:00Z"}}}"#,
        );
        let f = gather(tmp.path());
        assert_eq!(
            f.deliveries
                .iter()
                .map(|d| d.session_id.as_str())
                .collect::<Vec<_>>(),
            vec!["b", "a"]
        );
        assert_eq!(f.deliveries[0].path.as_deref(), Some("GFP/x.csv"));
        assert_eq!(
            f.sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            vec!["new", "old"],
            "store_error: {:?}",
            f.store_error
        );
    }

    /// 版はあるが `sessions` が無い / 形が違う → 読まずに理由。同一 updated_at は id 順で決定論。
    #[test]
    fn v2_without_sessions_is_a_mismatch_and_ties_sort_by_id() {
        let tmp = tempfile::tempdir().unwrap();
        let est = workspace::case_estimate_dir(tmp.path());
        std::fs::create_dir_all(&est).unwrap();
        write_sessions(&est, r#"{"version": 2}"#);
        let f = gather(tmp.path());
        assert!(f.sessions.is_empty());
        assert!(
            f.store_error
                .as_deref()
                .unwrap()
                .contains("sessionsの形が不正")
        );

        write_sessions(
            &est,
            r#"{"version": 2, "sessions": {"b": {"id": "b", "updated_at": "2026-09-01T00:00:00Z"}, "a": {"id": "a", "updated_at": "2026-09-01T00:00:00Z"}}}"#,
        );
        let f = gather(tmp.path());
        assert_eq!(
            f.sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            vec!["a", "b"]
        );
    }

    /// 空フォルダのスナップショット（files 0）は枚数 0 のまま（None ではない = 台帳はある）。
    #[test]
    fn empty_snapshot_yields_zero_counts() {
        let tmp = tempfile::tempdir().unwrap();
        let mut ledger = SourcesLedger::default();
        ledger.record(crate::sources::Snapshot {
            id: "a".into(),
            taken_at: "2026-09-04T00:00:00Z".into(),
            received_at: None,
            issuer: None,
            label: None,
            confidence: Confidence::Assumed,
            files: Vec::new(),
            sheets: Vec::new(),
        });
        ledger.save(tmp.path()).unwrap();
        let f = gather(tmp.path());
        let src = f.sources.expect("台帳はある");
        assert_eq!((src.snapshots, src.files, src.sheets), (1, 0, 0));
        assert_eq!(src.received_at, None);
    }

    /// serde の表現（TS `PhaseFacts` と同じ形）: snake_case、store_error は無ければ省略。
    #[test]
    fn json_shape_matches_ts_contract() {
        let v = serde_json::to_value(PhaseFacts::default()).unwrap();
        assert_eq!(
            v,
            serde_json::json!({ "sources": null, "sessions": [], "deliveries": [] })
        );
    }
}
