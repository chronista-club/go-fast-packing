//! 資料台帳 — KDL正本の受領スナップショット（`docs/PROJECT-SOURCES.md` §2.2、R2）。
//!
//! 「どの図面を前提に積算したか」を案件の記録として残す。案件フォルダ（root = `GFP/` の親）を
//! 再帰的に見て、読めた PDF を `IndexSheets` で目次化した**時点**が 1 スナップショット。
//! フォルダ構成に規約を仮定しない（日付フォルダ / 分野フォルダ / ベタ置き、どれでも同じ形の
//! 台帳になる = §2.0「規約を要求しない」）。
//!
//! ## 2 層（files / sheets）
//!
//! - `files[]`: root 配下の**全ファイル**（PDF 以外も）。相対パス・サイズ・mtime を持ち、
//!   PDF だけ sha256 を持つ。DXF / Excel / 写真が混ざっていても壊れない（§5-2b）
//! - `sheets[]`: PDF の 1 ページ = 1 行（図番・図面名・分野）。`files[]` から**導出**される
//!
//! 読めないファイルは `sheets` に載らないだけで、スキャン自体は成功する。
//!
//! ## 置き場と不変条件
//!
//! - `<案件>/GFP/sources.json`（[`crate::echoes::workspace::case_sources_kdl`]）。**案件に属する**
//!   ので案件フォルダ側（`docs/PROJECT-LAYOUT.md` §2.1）
//! - **絶対パスを書かない**。`files[].path` は root からの相対パス（`/` 区切り・NFC）。
//!   フォルダを移動しても腐らない（PROJECT-LAYOUT §3.1）
//! - **スナップショットは消さない**。改訂図は新しいスナップショットとして**追加**する（§2.3）。
//!   前回と中身が同じなら積み上げない（[`SourcesLedger::record`]）
//! - **受領日 / 発行元 / 表示名は人が確定する**（R3、`update_snapshot`）。GFP は mtime から推定して
//!   `assumed` で置き、人が触ると `confirmed` になる（[`Snapshot::apply_patch`]）
//! - **積算側（gfp-estimate）はこの台帳を読む**（L-3 = R3）: 最新の `snapshots[].id` を積算セッションの
//!   pin に、`files[].sha256` を原本の再解決に使う。別 crate なので型は共有せず、
//!   `sample/fixtures/gfp-sources/sources.json` を両側のテストが読んで形を固定する（契約テスト）
//!
//! data / calculations / actions:
//! - data: [`SourcesLedger`] / [`Snapshot`] / [`SourceFile`] / [`SheetEntry`] / [`SnapshotPatch`]
//! - calculations: [`Snapshot::same_contents`] / [`Snapshot::apply_patch`] / [`SourcesLedger::record`] /
//!   [`SourcesLedger::update_snapshot`]（純関数）
//! - actions: [`SourcesLedger::load`] / [`SourcesLedger::save`] / [`scan::scan`]（fs 走査 +
//!   indexer 経由の子プロセス。id / taken_at 以外は入力に対して決定論的）

pub mod diff;
pub mod resolve;
pub mod scan;
pub(crate) mod service;

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::echoes::workspace;

/// 資料正本のschema版。読めない版はエラーとし、空台帳で上書きしない。
pub use gfp_case_store::codec::SOURCES_VERSION as LEDGER_VERSION;

/// ファイル種別（拡張子から機械的に決める。UI のアイコンと「目次化の対象か」の判定用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    /// 図面 PDF（`IndexSheets` の対象）
    Pdf,
    /// CAD 図面（DXF / DWG / JWW）
    Cad,
    /// 写真・画像
    Image,
    /// 内訳書・特記仕様書等（Excel / Word / PowerPoint / CSV）
    Office,
    Other,
}

/// スキャン時にそのファイルをどこまで読めたか。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    /// PDF を読み、`IndexSheets` で目次化できた（`sheets[]` に行がある。図番が取れたかは別）
    Indexed,
    /// 一覧に載せただけ（PDF 以外 = 中身は読まない）
    Listed,
    /// PDF は読めた（sha256 あり）が目次化に失敗した — poppler 不在 / 壊れた PDF
    IndexFailed,
    /// クラウド同期の placeholder（Box Drive / Dropbox / Google Drive の未ダウンロード）。
    /// **中身を読むと暗黙ダウンロードが走る**ので読まない（`docs/PROJECT-SOURCES.md` §6-2）。
    /// ユーザーが開く / オフライン利用にすると次のスキャンで読める。
    CloudPlaceholder,
    /// 読み取りエラー（権限 / I/O）
    Unreadable,
}

/// root 配下の 1 ファイル（受領物の単位）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceFile {
    /// root からの相対パス（`/` 区切り・NFC）。絶対パスは持たない。
    pub path: String,
    pub kind: FileKind,
    pub size: u64,
    /// 更新日時（UNIX epoch ms）。受領日の推定材料。
    pub mtime_ms: u64,
    /// 原本の sha256（PDF のみ。placeholder / 読めないものは None）。積算の pin と差分検出の識別子。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub status: FileStatus,
}

/// 図面 1 枚（= PDF の 1 ページ）。`cad_pdf::SheetEntry` の台帳向け写し。
///
/// `raw_text`（タイトル欄全文）は持たない — 台帳はユーザーの案件フォルダに置く可視ファイルで
/// あり、目視用の生テキストで膨らませない。必要なら積算士が `IndexSheets` を直接呼ぶ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SheetEntry {
    /// 属するファイル（`SourceFile::path`）。
    pub file: String,
    /// ページ番号（1 始まり）。
    pub page: usize,
    pub drawing_no: Option<String>,
    pub name: Option<String>,
    /// 分野（意匠 / 構造 / 電気 / 機械設備 / 外構）。best-effort、不定なら None。
    pub discipline: Option<String>,
    /// 図番**または**図面名が決定論で取れなかった（vision で補読すべきページ）。
    #[serde(default)]
    pub needs_vision: bool,
}

/// 受領日 / 発行元 / 表示名の確度。round2 の `ItemConfidence` と同じ語彙
/// （`docs/PROJECT-SOURCES.md` §2.2: 明細と同じ型を資料にも適用する）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// 人が確定した
    Confirmed,
    /// GFP が推定した（既定）
    Assumed,
    /// 仮置き
    Placeholder,
}

/// 受領スナップショット = ある時点の資料台帳。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// uuid v7（プロジェクトと同じ流儀。SPEC 草稿の `snp_` prefix は付けない）。
    pub id: String,
    /// GFP がスキャンした時刻（RFC3339、機械的事実。常に埋まる）。
    pub taken_at: String,
    // ── ここから下は**すべて任意**。空のままで積算できる（§2.0「入力を必須にしない」）──
    /// 受領日（`YYYY-MM-DD`）。ファイル mtime から推定、人が確定できる。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received_at: Option<String>,
    /// 発行元。推定できないので人が埋める。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issuer: Option<String>,
    /// 表示名。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// 上 3 つの確度。
    pub confidence: Confidence,
    pub files: Vec<SourceFile>,
    pub sheets: Vec<SheetEntry>,
}

impl SourceFile {
    /// 「同じ受領物か」の識別子。**mtime は含めない** — Box / Dropbox / Drive の再同期は内容を
    /// 変えずに mtime を更新するので、含めるとスナップショットが単調に積み上がる（レビュー指摘 4）。
    /// mtime は受領日の推定材料として `Snapshot` 側に残るので情報は失わない。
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
    /// 中身（files / sheets）が同じか。id / taken_at / 受領日等の**人が付ける属性は見ない**。
    /// files は [`SourceFile::identity`]（mtime 抜き）で比べる —
    /// 「前回と差分が無ければ新しいスナップショットは作らない」の判定に使う。
    pub fn same_contents(&self, other: &Self) -> bool {
        self.files.len() == other.files.len()
            && self
                .files
                .iter()
                .zip(&other.files)
                .all(|(a, b)| a.identity() == b.identity())
            && self.sheets == other.sheets
    }

    /// 人の確定を当てる（純関数、R3 `update_snapshot`）。戻り値は「変わったか」。
    ///
    /// - キーが**無い**フィールドは触らない。空文字は**消す**（None）。前後の空白は落とす
    /// - `received_at` は `YYYY-MM-DD` の実在する日付だけ受ける（`2026-13-40` は Err）
    /// - 3 つのどれかを人が触れば `confidence` は `Confirmed`（明示の `confidence` があればそれ）。
    ///   推定と確定の境界は「人が触ったか」であり、値の有無ではない（受領日を消すのも人の判断）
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

/// `update_snapshot`（IPC、`docs/PROJECT-SOURCES.md` §3.2）の patch。
/// キーが無い = 触らない、空文字 = 消す。[`Snapshot::apply_patch`] が解釈する。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct SnapshotPatch {
    #[serde(default)]
    pub received_at: Option<String>,
    #[serde(default)]
    pub issuer: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    /// 明示の確度。無ければ「人が触ったら confirmed」。
    #[serde(default)]
    pub confidence: Option<Confidence>,
}

/// `sources.json` 全体。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourcesLedger {
    #[serde(default = "default_version")]
    pub version: u32,
    /// 追加の root（案件が複数フォルダに分かれている場合）。`roots[0]` は常に `GFP/` の親として
    /// **導出**するので書かない（PROJECT-LAYOUT §3.1）。R2 では空のまま（構造だけ持つ）。
    #[serde(default)]
    pub extra_roots: Vec<String>,
    /// 古い順。末尾が最新。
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
    /// 最新のスナップショット（無ければ None）。
    pub fn latest(&self) -> Option<&Snapshot> {
        self.snapshots.last()
    }

    /// スキャン結果を台帳に載せる（純関数的 — ディスクには触れない）。
    ///
    /// 最新と中身が同じなら**積み上げない**（`false`）。人が確定した受領日 / 発行元も、その
    /// スナップショットに残ったままになる。違えば末尾に追加する（`true`）。**古いものは消さない**
    /// （§2.3: 旧セットを消すと過去の積算の根拠が消える）。
    pub fn record(&mut self, scanned: Snapshot) -> bool {
        if self.latest().is_some_and(|l| l.same_contents(&scanned)) {
            return false;
        }
        self.snapshots.push(scanned);
        true
    }

    /// 台帳に残っている目次を sha256 で引ける形にする（[`scan::SheetCache`]）。
    ///
    /// 再スキャンで poppler を呼び直さないための材料。**新しいスナップショットが勝つ**
    /// （同じ内容の目次が複数の世代にあれば最新の解釈を採る — 抽出ロジックが育ったとき、
    /// 古い解釈に引きずられないため）。目次化に失敗した世代（`IndexFailed`）は載せないので、
    /// poppler を入れれば次のスキャンで拾い直せる。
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
                // 目次が 0 行の PDF も「引いた」ことは覚える（毎回引き直さない）。
                let sheets = by_file.remove(file.path.as_str()).unwrap_or_default();
                cache.insert(sha.to_string(), sheets);
            }
        }
        cache
    }

    /// 最新スナップショットの差分（1 つ前との比較 + 図番重複、R4）。台帳が空なら None。
    /// 派生物なので毎回計算する（[`diff::SnapshotDiff::between`]、台帳には書かない）。
    pub fn latest_diff(&self) -> Option<diff::SnapshotDiff> {
        let latest = self.latest()?;
        let prev = self
            .snapshots
            .len()
            .checked_sub(2)
            .map(|i| &self.snapshots[i]);
        Some(diff::SnapshotDiff::between(prev, latest))
    }

    /// id のスナップショットに人の確定を当てる（純関数的 — ディスクには触れない）。
    /// 無い id は Err（古い画面からの操作。黙って別のスナップショットを書き換えない）。
    pub fn update_snapshot(&mut self, id: &str, patch: &SnapshotPatch) -> anyhow::Result<bool> {
        let snap = self
            .snapshots
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or_else(|| anyhow::anyhow!("スナップショットが見つからない: {id}"))?;
        snap.apply_patch(patch)
    }

    /// 台帳が無い場合だけ空台帳。読取・構文・版の失敗は返し、元ファイルを変更しない。
    pub fn load(case_dir: &Path) -> anyhow::Result<Self> {
        let Some(value) = source_store(case_dir).read_value()? else {
            return Ok(Self::default());
        };
        serde_json::from_value(value).map_err(Into::into)
    }

    /// KDLへ保存する。旧JSON・壊れた正本を上書きしない。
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

    /// 同じ中身は積み上げない（id / taken_at が違っても）。人が確定した属性も残る。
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

    /// 図面が 1 枚増えると新しいスナップショットが**追加**され、旧は消えない（検収 3 / 4）。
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

    /// 同じパスでも中身（sha256）が変われば別物 — 図番が同じで内容が違う改訂図（§2.3）。
    #[test]
    fn record_detects_content_change_of_same_path() {
        let mut ledger = SourcesLedger::default();
        ledger.record(snap("a", vec![file("S-201.pdf", Some("old"))]));
        assert!(ledger.record(snap("b", vec![file("S-201.pdf", Some("new"))])));
    }

    /// R3: 人が受領日 / 発行元を確定すると confirmed になる。空文字は消す、無いキーは触らない。
    #[test]
    fn apply_patch_confirms_when_a_human_touches_it() {
        let mut ledger = SourcesLedger::default();
        let mut s = snap("a", vec![file("A-01.pdf", Some("x"))]);
        s.received_at = Some("2026-05-08".into()); // GFP の推定
        ledger.record(s);

        // 発行元だけ入れる → 受領日は推定値のまま残り、確度は confirmed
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

        // 受領日を直す + 表示名。同じ値をもう一度当てても changed=false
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

        // 空文字は消す（人の判断で「受領日なし」）。確度は明示で戻せる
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

        // 実在しない日付 / 形式違いは Err（台帳は変わらない）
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
        // 無い id は Err
        assert!(
            ledger
                .update_snapshot("nope", &SnapshotPatch::default())
                .is_err()
        );
    }

    /// **契約テスト（L-3）**: gfp-estimate `case_sources.rs` が読む fixture は、この crate が書く形
    /// そのものである（往復で JSON が変わらない）。片方の schema を変えたら fixture と両テストを直す。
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

    /// JSON 往復。無い台帳は空、書いたものはそのまま戻る。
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

        // 絶対パスを書いていない（フォルダを移動しても腐らない、PROJECT-LAYOUT §3.1）。
        let raw = std::fs::read_to_string(workspace::case_sources_kdl(&case).with_extension("kdl"))
            .unwrap();
        assert!(
            !raw.contains(&*tmp.path().to_string_lossy()),
            "絶対パスを含まない"
        );
    }

    /// 壊れた台帳は読取エラーとして返す。修復/退避を読取の副作用にしない。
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

    /// 新しすぎる版は読み飛ばし、**save も拒否**する（将来の台帳を旧版で潰さない）。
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

    /// `<案件>/GFP/` に残っている `sources.kdl.tmp-*`。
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

    /// save は temp + rename（書き終えた後に temp が残らない）。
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

    /// mtime だけ変わっても中身が同じなら積み上げない（クラウド再同期で単調増加しない、指摘 4）。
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

    /// R4: latest_diff は台帳の末尾 2 つを比べる。空なら None、1 つなら prev 無し。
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

    /// R4: 契約 fixture の 2 スナップショットの差分 — S-201（2 頁）が新しい図面、placeholder は
    /// その他の資料の追加、A-01 は変わらず。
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

    /// serde の表現: enum は snake_case、任意項目は無ければ省略される。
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
