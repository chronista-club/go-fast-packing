//! スナップショット差分と図番重複（`docs/PROJECT-SOURCES.md` §2.6、R4 = L-4）— 純関数。
//!
//! 「改訂図の差分が分かる」（persona の欲しいもの ③）を、台帳の**最新**と**1 つ前**の受領
//! スナップショットから導く。台帳には書かない — 差分は 2 つのスナップショットから毎回同じ答えが
//! 出る派生物で、`sources.json` の schema（両 crate の契約 fixture）はこの段で変えない。
//!
//! ## 判定の語彙（UI の「新 / 差替 / 消えた / 重複」に対応）
//!
//! | 図面の変化 | 条件 |
//! |---|---|
//! | `new_sheets` | 前回はそのファイルの図面目次が**無かった**（ファイルが増えた / 未ダウンロードだった / 目次を読めなかった） |
//! | `revised_sheets` | 前回も目次があり、ファイルの中身（[`SourceFile::identity`] = sha256 等）が変わった。同じ図番で内容が違う改訂図 |
//! | `removed_sheets` | 前回にあったファイルが今回は**無い** |
//! | `duplicates` | 最新の中で同じ図番が 2 枚以上（同じファイルの別頁でも、日付フォルダの別ファイルでも）。改訂図の混在の疑い |
//!
//! 図面目次に出ないファイル（内訳書 / 未ダウンロード / 読めない PDF）の増減は `other_files` に
//! **だけ**載せる — 新しい PDF を「新しい図面 n 枚」と「ファイル +1」で二重に数えない。
//!
//! **mtime だけの変化は差分にしない**（identity が mtime を含まない。Box / Drive の再同期で
//! 「差し替え」を誤報しない、`mod.rs` レビュー指摘 4 と同じ理由）。前回と identity が同じで
//! 目次だけ違う（cad-pdf の改良で図面名が読めるようになった）場合は図面の増減として出さない。
//! 比較相手が**空**（空フォルダをスキャンした初回の台帳）なら初回と同じ扱い — 「受領図（受領日
//! 未設定）から: 新しい図面 17 枚」は情報が無い。同じ中身のファイルをフォルダ整理で動かしただけでも
//! 「消えた 1 / 新しい 1」になる（「移動」に畳むのは未対応。テストで現挙動を固定）。
//!
//! 図番の照合は [`normalize_drawing_no`]（空白 / 全角 / 大小を揃える）。cad-pdf は表記を変えずに
//! 返す（正規化は照合側の責務、`index_sheets.rs`）ので、ここで揃える。
//!
//! data: [`SnapshotDiff`] / [`SnapshotHead`] / [`SheetRef`] / [`DuplicateDrawingNo`] / [`OtherFilesDelta`]
//! calculations: [`SnapshotDiff::between`] / [`duplicates_in`]

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

use super::{Confidence, SheetEntry, Snapshot, SourceFile};

/// 比較相手（1 つ前）の見出し。UI が「6月30日受領図（推定）から」を組む材料で、`files` / `sheets` は運ばない。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SnapshotHead {
    pub id: String,
    pub received_at: Option<String>,
    pub label: Option<String>,
    pub confidence: Confidence,
}

impl SnapshotHead {
    fn of(s: &Snapshot) -> Self {
        Self {
            id: s.id.clone(),
            received_at: s.received_at.clone(),
            label: s.label.clone(),
            confidence: s.confidence,
        }
    }
}

/// 図面 1 枚の参照（表の行 `file#page` と突き合わせる鍵 + 消えた図面を名指しする材料）。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct SheetRef {
    pub file: String,
    pub page: usize,
    pub drawing_no: Option<String>,
    pub name: Option<String>,
}

impl SheetRef {
    fn of(s: &SheetEntry) -> Self {
        Self {
            file: s.file.clone(),
            page: s.page,
            drawing_no: s.drawing_no.clone(),
            name: s.name.clone(),
        }
    }
}

/// 同じ図番を持つ図面の組（最新スナップショットの中）。`sheets` は (file, page) 順。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DuplicateDrawingNo {
    pub drawing_no: String,
    pub sheets: Vec<SheetRef>,
}

/// 図面目次に出ないファイルの増減（相対パス、名前順）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct OtherFilesDelta {
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
}

/// 最新スナップショットの差分（1 つ前との比較）+ 図番重複。
///
/// `prev` が None（初回スキャン）のときは図面の増減を出さない — 「図面 17 枚」と「新しい図面 17 枚」を
/// 並べても情報が無い。図番重複は初回から出す（最新だけの性質）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SnapshotDiff {
    pub prev: Option<SnapshotHead>,
    pub new_sheets: Vec<SheetRef>,
    pub revised_sheets: Vec<SheetRef>,
    pub removed_sheets: Vec<SheetRef>,
    pub duplicates: Vec<DuplicateDrawingNo>,
    pub other_files: OtherFilesDelta,
}

impl SnapshotDiff {
    /// `prev` → `next` の差分と、`next` の図番重複（純関数）。出力は (file, page) / パス順で決定論。
    pub fn between(prev: Option<&Snapshot>, next: &Snapshot) -> Self {
        let duplicates = duplicates_in(next);
        // 空の前回（空フォルダの初回台帳）は比較相手にしない（module doc）
        let Some(prev) = prev.filter(|p| !p.files.is_empty()) else {
            return Self {
                duplicates,
                ..Self::default()
            };
        };
        let prev_files: HashMap<&str, &SourceFile> =
            prev.files.iter().map(|f| (f.path.as_str(), f)).collect();
        let next_files: HashMap<&str, &SourceFile> =
            next.files.iter().map(|f| (f.path.as_str(), f)).collect();
        // 「そのファイルに図面目次があるか」— 図面側に載せるか other_files に載せるかの分岐。
        let prev_indexed: HashSet<&str> = prev.sheets.iter().map(|s| s.file.as_str()).collect();
        let next_indexed: HashSet<&str> = next.sheets.iter().map(|s| s.file.as_str()).collect();
        let changed: HashSet<&str> = next
            .files
            .iter()
            .filter(|f| {
                prev_files
                    .get(f.path.as_str())
                    .is_some_and(|p| p.identity() != f.identity())
            })
            .map(|f| f.path.as_str())
            .collect();

        let mut new_sheets = Vec::new();
        let mut revised_sheets = Vec::new();
        for s in &next.sheets {
            let file = s.file.as_str();
            if !prev_indexed.contains(file) {
                new_sheets.push(SheetRef::of(s));
            } else if changed.contains(file) {
                revised_sheets.push(SheetRef::of(s));
            }
        }
        let mut removed_sheets: Vec<SheetRef> = prev
            .sheets
            .iter()
            .filter(|s| !next_files.contains_key(s.file.as_str()))
            .map(SheetRef::of)
            .collect();
        new_sheets.sort();
        revised_sheets.sort();
        removed_sheets.sort();

        let mut other_files = OtherFilesDelta {
            added: next
                .files
                .iter()
                .filter(|f| !prev_files.contains_key(f.path.as_str()))
                .filter(|f| !next_indexed.contains(f.path.as_str()))
                .map(|f| f.path.clone())
                .collect(),
            changed: changed
                .iter()
                .filter(|p| !next_indexed.contains(*p))
                .map(|p| p.to_string())
                .collect(),
            removed: prev
                .files
                .iter()
                .filter(|f| !next_files.contains_key(f.path.as_str()))
                .filter(|f| !prev_indexed.contains(f.path.as_str()))
                .map(|f| f.path.clone())
                .collect(),
        };
        other_files.added.sort();
        other_files.changed.sort();
        other_files.removed.sort();

        Self {
            prev: Some(SnapshotHead::of(prev)),
            new_sheets,
            revised_sheets,
            removed_sheets,
            duplicates,
            other_files,
        }
    }

    /// 伝えることが何も無い（初回で重複も無い / 前回から増減なし）。
    pub fn is_empty(&self) -> bool {
        self.new_sheets.is_empty()
            && self.revised_sheets.is_empty()
            && self.removed_sheets.is_empty()
            && self.duplicates.is_empty()
            && self.other_files == OtherFilesDelta::default()
    }
}

/// 最新スナップショットの中で同じ図番を持つ図面の組（図番順、組の中は (file, page) 順）。
/// 図番の無い頁（`needs_vision`）は数えない。前後の空白だけ落とす（表記揺れの正規化はしない —
/// 図番は同じ indexer が同じ規則で読んでいる）。
pub fn duplicates_in(snapshot: &Snapshot) -> Vec<DuplicateDrawingNo> {
    let mut groups: BTreeMap<String, Vec<SheetRef>> = BTreeMap::new();
    for s in &snapshot.sheets {
        let Some(no) = s
            .drawing_no
            .as_deref()
            .map(normalize_drawing_no)
            .filter(|n| !n.is_empty())
        else {
            continue;
        };
        groups.entry(no).or_default().push(SheetRef::of(s));
    }
    groups
        .into_iter()
        .filter(|(_, sheets)| sheets.len() >= 2)
        .map(|(drawing_no, mut sheets)| {
            sheets.sort();
            DuplicateDrawingNo { drawing_no, sheets }
        })
        .collect()
}

/// 図番の照合キー: 前後の空白を落とし、NFKC（全角英数 / 全角ハイフン → 半角）+ 大文字化。
/// 別ソフトから出力された改訂図の `Ｓ－２０１` と `S-201` を同じ図番として扱う。
/// 重複の表示にはこのキーを使う（揺れた表記のどれを代表にするか迷わない）。
fn normalize_drawing_no(raw: &str) -> String {
    raw.trim().nfkc().collect::<String>().to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::super::{FileKind, FileStatus};
    use super::*;

    fn file(path: &str, sha: Option<&str>) -> SourceFile {
        SourceFile {
            path: path.into(),
            kind: if path.ends_with(".pdf") {
                FileKind::Pdf
            } else {
                FileKind::Office
            },
            size: 100,
            mtime_ms: 1,
            sha256: sha.map(str::to_string),
            status: if sha.is_some() {
                FileStatus::Indexed
            } else if path.ends_with(".pdf") {
                FileStatus::CloudPlaceholder
            } else {
                FileStatus::Listed
            },
        }
    }

    fn sheet(file: &str, page: usize, no: Option<&str>) -> SheetEntry {
        SheetEntry {
            file: file.into(),
            page,
            drawing_no: no.map(str::to_string),
            name: no.map(|n| format!("{n} 図")),
            discipline: Some("意匠".into()),
            needs_vision: no.is_none(),
        }
    }

    /// PDF 1 本 = 1 頁、図番 = ファイル名の stem（scan.rs の偽 indexer と同じ流儀）。
    fn pdf(path: &str, sha: &str) -> (SourceFile, SheetEntry) {
        let stem = path.rsplit('/').next().unwrap().trim_end_matches(".pdf");
        (file(path, Some(sha)), sheet(path, 1, Some(stem)))
    }

    fn snap(id: &str, pdfs: &[(SourceFile, SheetEntry)]) -> Snapshot {
        Snapshot {
            id: id.into(),
            taken_at: "2026-09-02T00:00:00Z".into(),
            received_at: Some("2026-06-30".into()),
            issuer: None,
            label: None,
            confidence: Confidence::Assumed,
            files: pdfs.iter().map(|(f, _)| f.clone()).collect(),
            sheets: pdfs.iter().map(|(_, s)| s.clone()).collect(),
        }
    }

    fn refs(v: &[SheetRef]) -> Vec<(&str, usize)> {
        v.iter().map(|r| (r.file.as_str(), r.page)).collect()
    }

    /// 初回（前回なし）は図面の増減を出さない。図番重複だけは出す。
    #[test]
    fn first_snapshot_has_no_changes_but_reports_duplicates() {
        let mut s = snap("a", &[pdf("意匠図.pdf", "x")]);
        s.sheets.push(sheet("意匠図.pdf", 7, Some("A-06")));
        s.sheets.push(sheet("意匠図.pdf", 8, Some("A-06")));
        let d = SnapshotDiff::between(None, &s);
        assert_eq!(d.prev, None);
        assert!(d.new_sheets.is_empty() && d.revised_sheets.is_empty());
        assert_eq!(d.duplicates.len(), 1);
        assert_eq!(d.duplicates[0].drawing_no, "A-06");
        assert!(!d.is_empty(), "重複があれば伝えることがある");
        assert!(SnapshotDiff::between(None, &snap("b", &[pdf("A-01.pdf", "x")])).is_empty());
    }

    /// 検収 3: 間に図面を 1 枚足すと「新しい図面 1 枚」。前回の見出しが付く。
    #[test]
    fn adding_one_drawing_is_reported_as_new() {
        let a = snap("a", &[pdf("A-01.pdf", "x")]);
        let mut b = snap("b", &[pdf("A-01.pdf", "x"), pdf("20260715/S-201.pdf", "y")]);
        b.received_at = Some("2026-07-15".into());
        let d = SnapshotDiff::between(Some(&a), &b);
        assert_eq!(
            d.prev,
            Some(SnapshotHead {
                id: "a".into(),
                received_at: Some("2026-06-30".into()),
                label: None,
                confidence: Confidence::Assumed,
            })
        );
        assert_eq!(refs(&d.new_sheets), vec![("20260715/S-201.pdf", 1)]);
        assert!(d.revised_sheets.is_empty());
        assert!(d.removed_sheets.is_empty());
        assert!(d.duplicates.is_empty());
        assert_eq!(
            d.other_files,
            OtherFilesDelta::default(),
            "図面は other_files に二重計上しない"
        );
    }

    /// 同じパスで sha256 が変わった = 差し替え（図番が同じで内容が違う）。mtime だけなら変化なし。
    #[test]
    fn same_path_new_sha256_is_revised_but_mtime_only_is_not() {
        let a = snap("a", &[pdf("S-201.pdf", "old")]);
        let b = snap("b", &[pdf("S-201.pdf", "new")]);
        let d = SnapshotDiff::between(Some(&a), &b);
        assert_eq!(refs(&d.revised_sheets), vec![("S-201.pdf", 1)]);
        assert!(d.new_sheets.is_empty() && d.removed_sheets.is_empty());

        let mut resynced = snap("c", &[pdf("S-201.pdf", "old")]);
        resynced.files[0].mtime_ms = 9_999_999;
        assert!(SnapshotDiff::between(Some(&a), &resynced).is_empty());
    }

    /// 消えたファイルの図面は removed に名指しされる（図番・図面名付き）。
    #[test]
    fn removed_file_lists_its_sheets_as_removed() {
        let a = snap("a", &[pdf("A-01.pdf", "x"), pdf("旧/S-201.pdf", "y")]);
        let b = snap("b", &[pdf("A-01.pdf", "x")]);
        let d = SnapshotDiff::between(Some(&a), &b);
        assert_eq!(d.removed_sheets.len(), 1);
        assert_eq!(d.removed_sheets[0].drawing_no.as_deref(), Some("S-201"));
        assert_eq!(d.removed_sheets[0].name.as_deref(), Some("S-201 図"));
        assert!(
            d.other_files.removed.is_empty(),
            "図面のあったファイルは removed_sheets 側"
        );
    }

    /// 図番重複: 同じファイルの別頁（A-06 ×2）も、日付フォルダの別ファイル（S-201 ×2）も 1 組ずつ。
    /// 図番順、組の中は (file, page) 順。図番の無い頁は数えない。
    #[test]
    fn duplicate_drawing_nos_within_and_across_files() {
        let mut s = snap(
            "b",
            &[
                pdf("S-201.pdf", "old"),
                pdf("20260715/S-201.pdf", "new"),
                pdf("意匠図.pdf", "x"),
            ],
        );
        s.sheets.push(sheet("意匠図.pdf", 8, Some("A-06")));
        s.sheets.push(sheet("意匠図.pdf", 7, Some("A-06")));
        s.sheets.push(sheet("意匠図.pdf", 9, None));
        s.sheets.push(sheet("意匠図.pdf", 10, None));
        let dups = duplicates_in(&s);
        assert_eq!(
            dups.iter()
                .map(|d| d.drawing_no.as_str())
                .collect::<Vec<_>>(),
            vec!["A-06", "S-201"]
        );
        assert_eq!(
            refs(&dups[0].sheets),
            vec![("意匠図.pdf", 7), ("意匠図.pdf", 8)]
        );
        assert_eq!(
            refs(&dups[1].sheets),
            vec![("20260715/S-201.pdf", 1), ("S-201.pdf", 1)]
        );
        // between でも同じものが載る
        assert_eq!(SnapshotDiff::between(None, &s).duplicates, dups);
    }

    /// 未ダウンロード → 読めた: 前回は目次が無かったので「新しい図面」。
    #[test]
    fn newly_readable_file_counts_as_new() {
        let a = snap("a", &[(file("Box/S-301.pdf", None), sheet("", 0, None))]);
        let a = Snapshot {
            sheets: Vec::new(),
            ..a
        };
        let b = snap("b", &[pdf("Box/S-301.pdf", "z")]);
        let d = SnapshotDiff::between(Some(&a), &b);
        assert_eq!(refs(&d.new_sheets), vec![("Box/S-301.pdf", 1)]);
        assert!(d.revised_sheets.is_empty());
        assert!(
            d.other_files.changed.is_empty(),
            "目次が付いたファイルは図面側に載る"
        );
    }

    /// 図面目次に出ないファイルの増減は other_files にだけ載る（内訳書の差し替え / placeholder の追加 / 消えた写真）。
    #[test]
    fn non_sheet_files_are_reported_at_file_level_only() {
        let mut a = snap("a", &[pdf("A-01.pdf", "x")]);
        a.files.push(file("内訳書.xlsx", None));
        a.files.push(file("写真.jpg", None));
        let mut b = snap("b", &[pdf("A-01.pdf", "x")]);
        let mut xlsx = file("内訳書.xlsx", None);
        xlsx.size = 200;
        b.files.push(xlsx);
        b.files.push(file("Box/未DL.pdf", None));
        let d = SnapshotDiff::between(Some(&a), &b);
        assert!(
            d.new_sheets.is_empty() && d.revised_sheets.is_empty() && d.removed_sheets.is_empty()
        );
        assert_eq!(
            d.other_files,
            OtherFilesDelta {
                added: vec!["Box/未DL.pdf".into()],
                changed: vec!["内訳書.xlsx".into()],
                removed: vec!["写真.jpg".into()],
            }
        );
    }

    /// 読めていた PDF が未ダウンロードに戻った（Box の「オンラインのみ」）: 目次は消えるが
    /// ファイルは残る → removed_sheets ではなく other_files.changed（その他の資料に「未ダウンロード」で並ぶ）。
    #[test]
    fn evicted_pdf_is_a_changed_other_file_not_a_removed_sheet() {
        let a = snap("a", &[pdf("S-301.pdf", "z")]);
        let mut b = snap("b", &[]);
        b.files.push(file("S-301.pdf", None));
        let d = SnapshotDiff::between(Some(&a), &b);
        assert!(d.removed_sheets.is_empty());
        assert_eq!(d.other_files.changed, vec!["S-301.pdf".to_string()]);
    }

    /// 出力は名前順で決定論（入力の順に依らない）。
    #[test]
    fn outputs_are_sorted_by_path_then_page() {
        let a = snap("a", &[pdf("z/Z-01.pdf", "0")]);
        let b = snap(
            "b",
            &[
                pdf("z/Z-01.pdf", "0"),
                pdf("b/B-01.pdf", "1"),
                pdf("a/A-01.pdf", "2"),
            ],
        );
        let d = SnapshotDiff::between(Some(&a), &b);
        assert_eq!(
            refs(&d.new_sheets),
            vec![("a/A-01.pdf", 1), ("b/B-01.pdf", 1)]
        );
    }

    /// 前回と identity が同じで目次だけ違う（cad-pdf の改良で図面名が読めるようになった）→ 差分は空。
    #[test]
    fn sheets_only_change_yields_empty_diff() {
        let a = snap("a", &[pdf("A-01.pdf", "x")]);
        let mut b = snap("b", &[pdf("A-01.pdf", "x")]);
        b.sheets[0].name = Some("配置図".into());
        let d = SnapshotDiff::between(Some(&a), &b);
        assert!(d.is_empty());
        assert!(d.prev.is_some(), "比較はしている（初回扱いではない）");
    }

    /// 図番の照合は空白 / 全角 / 大小を揃える（別ソフトから出た改訂図の `Ｓ－２０１` も同じ図番）。
    #[test]
    fn duplicates_normalize_whitespace_width_and_case() {
        let mut s = snap(
            "b",
            &[pdf("S-201.pdf", "old"), pdf("20260715/改訂.pdf", "new")],
        );
        s.sheets[0].drawing_no = Some(" s-201 ".into());
        s.sheets[1].drawing_no = Some("Ｓ－２０１".into());
        let dups = duplicates_in(&s);
        assert_eq!(dups.len(), 1);
        assert_eq!(dups[0].drawing_no, "S-201", "表示は照合キー");
        assert_eq!(dups[0].sheets.len(), 2);
        // 空白だけの図番は数えない
        s.sheets[0].drawing_no = Some("   ".into());
        s.sheets[1].drawing_no = Some("   ".into());
        assert!(duplicates_in(&s).is_empty());
    }

    /// 同じ中身のファイルをフォルダ整理で動かしただけ → 現挙動は「消えた 1 / 新しい 1」（§2.6 の語彙どおり。
    /// 「移動」に畳むのは未対応 — この挙動を固定しておく）。
    #[test]
    fn moved_file_is_reported_as_removed_plus_new() {
        let a = snap("a", &[pdf("S-201.pdf", "same")]);
        let b = snap("b", &[pdf("20260715/S-201.pdf", "same")]);
        let d = SnapshotDiff::between(Some(&a), &b);
        assert_eq!(refs(&d.removed_sheets), vec![("S-201.pdf", 1)]);
        assert_eq!(refs(&d.new_sheets), vec![("20260715/S-201.pdf", 1)]);
        assert!(d.duplicates.is_empty(), "旧ファイルは無いので重複ではない");
    }

    /// 比較相手が空（空フォルダの初回台帳）なら初回と同じ扱い — 全部「新」を並べない。
    #[test]
    fn empty_previous_snapshot_is_treated_as_first() {
        let a = snap("a", &[]);
        let b = snap("b", &[pdf("A-01.pdf", "x")]);
        let d = SnapshotDiff::between(Some(&a), &b);
        assert_eq!(d.prev, None);
        assert!(d.is_empty());
    }

    /// serde の表現（TS `SnapshotDiff` と同じ形）: snake_case、prev は null になりうる。
    #[test]
    fn json_shape_matches_ts_contract() {
        let s = snap("b", &[pdf("A-01.pdf", "x")]);
        let v = serde_json::to_value(SnapshotDiff::between(None, &s)).unwrap();
        assert!(v["prev"].is_null());
        assert_eq!(v["new_sheets"], serde_json::json!([]));
        assert_eq!(v["other_files"]["added"], serde_json::json!([]));
        let a = snap("a", &[pdf("Z.pdf", "0")]);
        let v = serde_json::to_value(SnapshotDiff::between(Some(&a), &s)).unwrap();
        assert_eq!(v["prev"]["confidence"], "assumed");
        assert_eq!(v["prev"]["received_at"], "2026-06-30");
        assert!(
            v["prev"]["label"].is_null(),
            "無い値は null（省略ではなく）"
        );
        assert_eq!(v["new_sheets"][0]["drawing_no"], "A-01");
    }
}
