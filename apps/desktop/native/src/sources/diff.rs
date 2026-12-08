use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

use super::{Confidence, SheetEntry, Snapshot, SourceFile};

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DuplicateDrawingNo {
    pub drawing_no: String,
    pub sheets: Vec<SheetRef>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct OtherFilesDelta {
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
}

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
    pub fn between(prev: Option<&Snapshot>, next: &Snapshot) -> Self {
        let duplicates = duplicates_in(next);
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

    pub fn is_empty(&self) -> bool {
        self.new_sheets.is_empty()
            && self.revised_sheets.is_empty()
            && self.removed_sheets.is_empty()
            && self.duplicates.is_empty()
            && self.other_files == OtherFilesDelta::default()
    }
}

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
        assert_eq!(SnapshotDiff::between(None, &s).duplicates, dups);
    }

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

    #[test]
    fn evicted_pdf_is_a_changed_other_file_not_a_removed_sheet() {
        let a = snap("a", &[pdf("S-301.pdf", "z")]);
        let mut b = snap("b", &[]);
        b.files.push(file("S-301.pdf", None));
        let d = SnapshotDiff::between(Some(&a), &b);
        assert!(d.removed_sheets.is_empty());
        assert_eq!(d.other_files.changed, vec!["S-301.pdf".to_string()]);
    }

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

    #[test]
    fn sheets_only_change_yields_empty_diff() {
        let a = snap("a", &[pdf("A-01.pdf", "x")]);
        let mut b = snap("b", &[pdf("A-01.pdf", "x")]);
        b.sheets[0].name = Some("配置図".into());
        let d = SnapshotDiff::between(Some(&a), &b);
        assert!(d.is_empty());
        assert!(d.prev.is_some(), "比較はしている（初回扱いではない）");
    }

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
        s.sheets[0].drawing_no = Some("   ".into());
        s.sheets[1].drawing_no = Some("   ".into());
        assert!(duplicates_in(&s).is_empty());
    }

    #[test]
    fn moved_file_is_reported_as_removed_plus_new() {
        let a = snap("a", &[pdf("S-201.pdf", "same")]);
        let b = snap("b", &[pdf("20260715/S-201.pdf", "same")]);
        let d = SnapshotDiff::between(Some(&a), &b);
        assert_eq!(refs(&d.removed_sheets), vec![("S-201.pdf", 1)]);
        assert_eq!(refs(&d.new_sheets), vec![("20260715/S-201.pdf", 1)]);
        assert!(d.duplicates.is_empty(), "旧ファイルは無いので重複ではない");
    }

    #[test]
    fn empty_previous_snapshot_is_treated_as_first() {
        let a = snap("a", &[]);
        let b = snap("b", &[pdf("A-01.pdf", "x")]);
        let d = SnapshotDiff::between(Some(&a), &b);
        assert_eq!(d.prev, None);
        assert!(d.is_empty());
    }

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
