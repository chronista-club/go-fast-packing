//! 納品台帳 (Delivery Ledger) — 「何を・誰に・いつ納品したか」の追記型記録。
//!
//! `fix() = deliver = Gate A 課金の瞬間`（[[gfp-objectrecords-alignment]]）。納品物(export)は
//! 不変イベントなので **append-only JSONL** で記録する（OR の immutable 哲学と同型）。
//!
//! 二重の意味:
//! - **商売上の台帳**: 「顧客に何を納品したか」の証跡（紛争・監査・請求根拠）
//! - **ObjectRecords Fixed record の布石**: 納品物 sha256 は将来そのまま OR の Fixed record 化
//!
//! 納品元(session)・生成物(sha256)の連鎖で「納品物 → セッション → 原本(SessionDocument.sha256)」
//! まで辿れる。ゲート有無に関係なく全納品を記録する（台帳は課金と独立）。

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;

/// 1 納品イベント（immutable、append-only）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeliveryRecord {
    /// UUID v7（時系列順）
    pub id: String,
    /// 納品物の種別: "estimate_csv" / "building_stl" / ...
    pub kind: String,
    /// 納品元（積算セッション id / project）
    pub session_id: String,
    /// 誰が納品したか（認証済 sub。未認証=ungated 時は None）
    pub user_sub: Option<String>,
    /// 納品物の content hash（hex 64）
    pub sha256: String,
    /// 納品物サイズ (bytes)
    pub size: u64,
    /// 納品物 MIME
    pub content_type: String,
    pub delivered_at: DateTime<Utc>,
    /// 納品物の置き場 (L-5)。案件フォルダに書いたときは root からの相対パス (`GFP/見積_20260904.csv`)、
    /// 案件外 (out_dir 指定) は絶対パス。HTTP のダウンロード納品は None
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// 納品時点のセッション revision (どの版の明細を納品したか)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    /// 納品時点の pin = どの受領図によるか (`docs/PROJECT-SOURCES.md` §2.3)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_id: Option<String>,
}

/// 納品の文脈 (L-5)。[`DeliveryLedger::record_delivery_with`] に渡す。無ければ [`Default`]
/// (= 従来の [`DeliveryLedger::record_delivery`] と同じ)。
#[derive(Debug, Clone, Default)]
pub struct DeliveryContext {
    pub path: Option<String>,
    pub revision: Option<u64>,
    pub snapshot_id: Option<String>,
}

/// 案件フォルダに落とす納品物のファイル名 (`docs/PROJECT-LAYOUT.md` §3.1 の `見積_20260831.csv`)。
/// 同じ日に 2 回納品したら `_2`, `_3` … と枝番を付け、**既存を上書きしない** (納品は不変イベント)。
/// `exists` はその名前が既に使われているか (純関数にするため注入)。
pub fn deliverable_filename(stamp: &str, exists: impl Fn(&str) -> bool) -> String {
    let base = format!("見積_{stamp}.csv");
    if !exists(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("見積_{stamp}_{n}.csv"))
        .find(|name| !exists(name))
        .expect("枝番は無限に増やせる")
}

/// stdio (ローカル) の納品台帳の既定位置 (L-5): `sessions.json` の隣 `deliveries.jsonl`。
/// gfp-app は `GFP_ESTIMATE_STORE_PATH` を `<案件>/GFP/estimate/` に向けるので、台帳も案件に属する。
/// store のパスに親が無ければ app support の `estimate/`。env `GFP_DELIVERY_STORE_PATH` はこれより優先
/// (呼び元で解く)。
pub fn default_local_ledger_path(store_path: &std::path::Path, root: &std::path::Path) -> PathBuf {
    store_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join("deliveries.jsonl"))
        .unwrap_or_else(|| root.join("estimate").join("deliveries.jsonl"))
}

/// 追記型 JSONL 台帳。1 レコード=1 行。プロセス内書き込みは Mutex で直列化し
/// 行の interleave を防ぐ。読みは都度ファイル走査（納品は低頻度・台帳は小さい）。
#[derive(Clone)]
pub struct DeliveryLedger {
    path: PathBuf,
    case_root: Option<PathBuf>,
    write_lock: Arc<Mutex<()>>,
}

impl DeliveryLedger {
    /// path の親ディレクトリを作って台帳ハンドルを返す（ファイルは初回 record で生成）。
    #[cfg(test)]
    pub async fn open(path: PathBuf) -> anyhow::Result<Self> {
        Self::open_scoped(path, None).await
    }

    pub async fn open_scoped(path: PathBuf, case_root: Option<PathBuf>) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            if let Some(root) = case_root.as_deref() {
                crate::file_boundary::create_dirs(
                    root,
                    crate::file_boundary::relative(root, parent)?,
                )?;
            } else {
                tokio::fs::create_dir_all(parent).await.with_context(|| {
                    format!("納品台帳ディレクトリ作成に失敗: {}", parent.display())
                })?;
            }
        }
        Ok(Self {
            path,
            case_root,
            write_lock: Arc::new(Mutex::new(())),
        })
    }

    /// 納品物 bytes から sha256/size を算出し、1 レコードを追記する。`ctx` は納品の文脈
    /// (置き場 / revision / pin、L-5)。無ければ [`DeliveryContext::default`] (旧行と同じ形で書かれる)。
    pub async fn record_delivery_with(
        &self,
        kind: &str,
        session_id: &str,
        user_sub: Option<String>,
        content_type: &str,
        bytes: &[u8],
        ctx: DeliveryContext,
    ) -> anyhow::Result<DeliveryRecord> {
        let rec = DeliveryRecord {
            id: uuid::Uuid::now_v7().to_string(),
            kind: kind.to_string(),
            session_id: session_id.to_string(),
            user_sub,
            sha256: hex::encode(Sha256::digest(bytes)),
            size: bytes.len() as u64,
            content_type: content_type.to_string(),
            delivered_at: Utc::now(),
            path: ctx.path,
            revision: ctx.revision,
            snapshot_id: ctx.snapshot_id,
        };
        let line = serde_json::to_string(&rec).context("納品レコードの serialize に失敗")?;

        let _guard = self.write_lock.lock().await;
        let path = self.path.clone();
        let root = self.case_root.clone();
        let file = tokio::task::spawn_blocking(move || -> std::io::Result<std::fs::File> {
            let scoped = root.is_some();
            let root = match root {
                Some(root) => root,
                None => path
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .unwrap_or(std::path::Path::new("."))
                    .canonicalize()?,
            };
            let relative = if path.starts_with(&root) {
                crate::file_boundary::relative(&root, &path)?
            } else if !scoped && path.file_name().is_some() {
                std::path::Path::new(path.file_name().unwrap())
            } else {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "納品台帳のファイル名がありません",
                ));
            };
            crate::file_boundary::open_append(&root, relative)
        })
        .await??;
        let mut f = tokio::fs::File::from_std(file);
        f.write_all(line.as_bytes()).await?;
        f.write_all(b"\n").await?;
        f.flush().await?;
        Ok(rec)
    }

    /// あるセッションの納品履歴（時系列）。**台帳が無いのと読めないのを区別する** — 呼び出し側
    /// (`DeleteSession` の hint) が「納品ゼロ」と「分からない」を取り違えると、安全装置が最も
    /// 安全側に倒すべきケースで裏返る（レビュー指摘。`ExportCsv` の `ledger_error` と同じ規律）。
    /// ファイルが無いのは「納品ゼロ」= Ok(空)。読めない / 壊れているのは Err。
    pub async fn list_for_session(&self, session_id: &str) -> anyhow::Result<Vec<DeliveryRecord>> {
        let path = self.path.clone();
        let root = self.case_root.clone();
        let text = match tokio::task::spawn_blocking(move || {
            crate::file_boundary::read_string(root.as_deref(), &path)
        })
        .await?
        {
            Ok(t) => t,
            // 台帳がまだ無い = 一度も納品していない
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::new();
        for (i, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let rec: DeliveryRecord = serde_json::from_str(line)
                .map_err(|e| anyhow::anyhow!("納品台帳の {} 行目を読めない: {e}", i + 1))?;
            if rec.session_id == session_id {
                out.push(rec);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn boundary_does_not_append_to_symlinked_delivery_ledger() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("deliveries.jsonl");
        let ledger = DeliveryLedger::open(path.clone()).await.unwrap();
        let outside = tmp.path().join("outside.jsonl");
        std::fs::write(&outside, b"untouched\n").unwrap();
        std::os::unix::fs::symlink(&outside, &path).unwrap();
        let result = ledger
            .record_delivery_with(
                "estimate_csv",
                "s1",
                None,
                "text/csv",
                b"csv",
                DeliveryContext::default(),
            )
            .await;
        assert!(result.is_err(), "symlinked ledger must be rejected");
        assert_eq!(std::fs::read(&outside).unwrap(), b"untouched\n");
    }

    /// B-10: **台帳が無いのと読めないのを区別する**。無い = 納品ゼロ (Ok 空)、
    /// 壊れている = Err。`DeleteSession` の hint がこの区別で安全側に倒れるので、ここで固定する。
    #[tokio::test]
    async fn list_for_session_distinguishes_missing_from_broken() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deliveries.jsonl");
        let ledger = DeliveryLedger::open(path.clone()).await.expect("open");
        // 台帳ファイルがまだ無い = 一度も納品していない
        assert!(
            ledger
                .list_for_session("s1")
                .await
                .expect("無いのは Ok")
                .is_empty(),
            "台帳が無いのは「納品ゼロ」"
        );
        // 壊れた行がある = 読めない (黙って空にしない)
        tokio::fs::write(&path, "{\"broken\": true\n")
            .await
            .unwrap();
        let err = ledger
            .list_for_session("s1")
            .await
            .expect_err("壊れた台帳は Err")
            .to_string();
        assert!(err.contains("1 行目"), "{err}");
    }

    #[tokio::test]
    async fn relative_leaf_path_records_and_reads_deliveries() {
        // cwd は変更せず、同じ場所に一意な一時ファイルだけを作る。
        let temporary = tempfile::NamedTempFile::new_in(".").unwrap();
        let relative = PathBuf::from(temporary.path().file_name().unwrap());
        let ledger = DeliveryLedger::open(relative).await.unwrap();
        let record = ledger
            .record_delivery_with(
                "estimate_csv",
                "relative-session",
                None,
                "text/csv",
                b"relative ledger",
                DeliveryContext::default(),
            )
            .await
            .expect("leaf-only relative paths remain supported");
        let rows = ledger.list_for_session("relative-session").await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, record.id);
    }

    #[tokio::test]
    async fn record_appends_and_lists() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = DeliveryLedger::open(dir.path().join("ledger/x.jsonl"))
            .await
            .expect("open");

        let body = "category,name\n直接仮設,水盛\n".as_bytes();
        let rec = ledger
            .record_delivery_with(
                "estimate_csv",
                "sess-1",
                Some("auth0|u1".into()),
                "text/csv; charset=utf-8",
                body,
                DeliveryContext::default(),
            )
            .await
            .expect("record");

        // sha256 が納品物と一致
        assert_eq!(rec.sha256, hex::encode(Sha256::digest(body)));
        assert_eq!(rec.size, body.len() as u64);
        assert_eq!(rec.user_sub.as_deref(), Some("auth0|u1"));

        // 別セッションの納品を追記
        ledger
            .record_delivery_with(
                "estimate_csv",
                "sess-2",
                None,
                "text/csv",
                b"other",
                DeliveryContext::default(),
            )
            .await
            .expect("record 2");

        // session でフィルタして辿れる（追記型=両方残る）
        let s1 = ledger.list_for_session("sess-1").await;
        let s1 = s1.expect("読める台帳");
        assert_eq!(s1.len(), 1);
        assert_eq!(s1[0].id, rec.id);
        assert_eq!(ledger.list_for_session("sess-2").await.unwrap().len(), 1);
        assert_eq!(ledger.list_for_session("nope").await.unwrap().len(), 0);
    }

    /// L-5: 同日 2 回目は枝番、既存は上書きしない。
    #[test]
    fn deliverable_filename_avoids_collisions() {
        let none = |_: &str| false;
        assert_eq!(deliverable_filename("20260904", none), "見積_20260904.csv");
        let taken = ["見積_20260904.csv", "見積_20260904_2.csv"];
        assert_eq!(
            deliverable_filename("20260904", |n| taken.contains(&n)),
            "見積_20260904_3.csv"
        );
    }

    /// L-5: 台帳の既定位置は sessions.json の隣。親が無ければ app support の estimate/。
    #[test]
    fn default_local_ledger_path_sits_next_to_sessions_json() {
        let root = std::path::Path::new("/support");
        assert_eq!(
            default_local_ledger_path(
                std::path::Path::new("/Box/案件/GFP/estimate/sessions.json"),
                root
            ),
            PathBuf::from("/Box/案件/GFP/estimate/deliveries.jsonl")
        );
        assert_eq!(
            default_local_ledger_path(std::path::Path::new("sessions.json"), root),
            PathBuf::from("/support/estimate/deliveries.jsonl"),
            "親が無ければ app support"
        );
    }

    /// L-5: 旧行 (path / revision / snapshot_id 無し) も読める。新行は文脈を持つ。
    #[tokio::test]
    async fn context_fields_are_optional_and_backward_compatible() {
        let old_line = r#"{"id":"01","kind":"estimate_csv","session_id":"s","user_sub":null,"sha256":"ab","size":2,"content_type":"text/csv","delivered_at":"2026-09-01T00:00:00Z"}"#;
        let rec: DeliveryRecord = serde_json::from_str(old_line).unwrap();
        assert!(rec.path.is_none() && rec.revision.is_none() && rec.snapshot_id.is_none());

        let dir = tempfile::tempdir().unwrap();
        let ledger = DeliveryLedger::open(dir.path().join("deliveries.jsonl"))
            .await
            .unwrap();
        let rec = ledger
            .record_delivery_with(
                "estimate_csv",
                "sess-1",
                None,
                "text/csv; charset=utf-8",
                b"x",
                DeliveryContext {
                    path: Some("GFP/見積_20260904.csv".into()),
                    revision: Some(7),
                    snapshot_id: Some("snap".into()),
                },
            )
            .await
            .unwrap();
        assert_eq!(rec.path.as_deref(), Some("GFP/見積_20260904.csv"));
        let listed = ledger.list_for_session("sess-1").await.expect("読める台帳");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].revision, Some(7));
        assert_eq!(listed[0].snapshot_id.as_deref(), Some("snap"));
        // 文脈なしはキーごと省略される (旧 reader と同じ形)
        ledger
            .record_delivery_with(
                "estimate_csv",
                "sess-2",
                None,
                "text/csv",
                b"y",
                DeliveryContext::default(),
            )
            .await
            .unwrap();
        let raw = std::fs::read_to_string(dir.path().join("deliveries.jsonl")).unwrap();
        assert!(!raw.lines().nth(1).unwrap().contains("\"path\""));
    }
}
