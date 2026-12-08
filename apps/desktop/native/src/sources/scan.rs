use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

use super::{Confidence, FileKind, FileStatus, SheetEntry, Snapshot, SourceFile};
use crate::echoes::workspace::CASE_DIR_NAME;

pub type Indexer<'a> = &'a dyn Fn(&Path) -> Option<cad_pdf::SheetIndex>;

#[derive(Debug, Clone, Default)]
pub struct SheetCache {
    by_sha256: std::collections::HashMap<String, Vec<SheetEntry>>,
}

impl SheetCache {
    pub(super) fn insert(&mut self, sha256: String, sheets: Vec<SheetEntry>) {
        self.by_sha256.entry(sha256).or_insert(sheets);
    }

    fn get(&self, sha256: &str) -> Option<&[SheetEntry]> {
        self.by_sha256.get(sha256).map(|v| v.as_slice())
    }
}

pub fn scan(root: &Path, indexer: Indexer) -> Snapshot {
    scan_with_cache(root, indexer, &SheetCache::default())
}

pub fn scan_with_cache(root: &Path, indexer: Indexer, cache: &SheetCache) -> Snapshot {
    let mut paths = Vec::new();
    walk(root, root, &mut paths);

    let mut files = Vec::with_capacity(paths.len());
    let mut sheets = Vec::new();
    for abs in paths {
        let rel = relative_nfc(root, &abs);
        // symlink を辿らない（`walk` で弾いているが、race で現れても metadata で再確認）。
        let Ok(md) = std::fs::symlink_metadata(&abs) else {
            files.push(SourceFile {
                path: rel,
                kind: kind_of(&abs),
                size: 0,
                mtime_ms: 0,
                sha256: None,
                status: FileStatus::Unreadable,
            });
            continue;
        };
        let kind = kind_of(&abs);
        let size = md.len();
        let mtime_ms = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);

        let (sha256, status) = if is_dataless(&md) {
            (None, FileStatus::CloudPlaceholder)
        } else if kind != FileKind::Pdf {
            (None, FileStatus::Listed)
        } else {
            match sha256_of(&abs) {
                Err(e) => {
                    tracing::warn!(target: "sources", "読めない: {}: {e}", abs.display());
                    (None, FileStatus::Unreadable)
                }
                Ok(sha) => match cache.get(&sha) {
                    Some(cached) => {
                        sheets.extend(cached.iter().cloned().map(|mut s| {
                            s.file = rel.clone();
                            s
                        }));
                        (Some(sha), FileStatus::Indexed)
                    }
                    None => match indexer(&abs) {
                        Some(idx) => {
                            sheets.extend(idx.sheets.into_iter().map(|s| SheetEntry {
                                file: rel.clone(),
                                page: s.page,
                                drawing_no: s.drawing_no,
                                name: s.name,
                                discipline: s.discipline,
                                needs_vision: s.needs_vision,
                            }));
                            (Some(sha), FileStatus::Indexed)
                        }
                        None => (Some(sha), FileStatus::IndexFailed),
                    },
                },
            }
        };
        files.push(SourceFile {
            path: rel,
            kind,
            size,
            mtime_ms,
            sha256,
            status,
        });
    }

    let received_at = received_at_of(&files);
    Snapshot {
        id: uuid::Uuid::now_v7().to_string(),
        taken_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        received_at,
        issuer: None,
        label: None,
        confidence: Confidence::Assumed,
        files,
        sheets,
    }
}

pub fn poppler_indexer(pdf: &Path) -> Option<cad_pdf::SheetIndex> {
    match cad_pdf::index_sheets(pdf, None, None) {
        Ok(idx) => Some(idx),
        Err(e) => {
            tracing::warn!(target: "sources", "IndexSheets 失敗: {}: {e}", pdf.display());
            None
        }
    }
}

pub fn scan_with_poppler(root: &Path, cache: &SheetCache) -> Snapshot {
    scan_with_cache(root, &poppler_indexer, cache)
}

/// 再帰走査（決定論: 名前順）。root 直下の `GFP/`・dot・`~$`・symlink を除く。
fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') || name_str.starts_with("~$") {
            continue;
        }
        // symlink は種類を問わず辿らない（`file_type()` は symlink を追わない）。
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            if dir == root && name_str == CASE_DIR_NAME {
                continue;
            }
            walk(root, &path, out);
        } else if ft.is_file() {
            out.push(path);
        }
    }
}

/// APFS / Drive が返す NFD を文字列比較用に NFC の `/` 区切り相対パスへ揃える。
fn relative_nfc(root: &Path, abs: &Path) -> String {
    let rel = abs.strip_prefix(root).unwrap_or(abs);
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().nfc().collect::<String>())
        .collect::<Vec<_>>()
        .join("/")
}

fn kind_of(path: &Path) -> FileKind {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "pdf" => FileKind::Pdf,
        "dxf" | "dwg" | "jww" | "jwc" | "sfc" | "p21" => FileKind::Cad,
        "jpg" | "jpeg" | "png" | "heic" | "heif" | "tif" | "tiff" | "gif" | "bmp" | "webp" => {
            FileKind::Image
        }
        "xlsx" | "xls" | "xlsm" | "csv" | "docx" | "doc" | "pptx" | "ppt" | "txt" | "md" => {
            FileKind::Office
        }
        _ => FileKind::Other,
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn is_dataless(md: &std::fs::Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    const SF_DATALESS: u32 = 0x4000_0000;
    md.st_flags() & SF_DATALESS != 0
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn is_dataless(_md: &std::fs::Metadata) -> bool {
    false
}

pub(crate) fn sha256_of(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn received_at_of(files: &[SourceFile]) -> Option<String> {
    let max = files.iter().map(|f| f.mtime_ms).max().filter(|m| *m > 0)?;
    let dt = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(max as i64)?;
    Some(
        dt.with_timezone(&chrono::Local)
            .format("%Y-%m-%d")
            .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fake_indexer(pdf: &Path) -> Option<cad_pdf::SheetIndex> {
        let stem = pdf.file_stem()?.to_string_lossy().into_owned();
        Some(cad_pdf::SheetIndex {
            page_count: 1,
            sheets: vec![cad_pdf::SheetEntry {
                page: 1,
                drawing_no: Some(stem),
                name: Some("平面図".into()),
                discipline: Some("意匠".into()),
                needs_vision: false,
                raw_text: String::new(),
            }],
        })
    }

    fn touch(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn three_folder_styles_yield_same_shape() {
        let tmp = tempfile::tempdir().unwrap();
        let by_date = tmp.path().join("date");
        touch(&by_date.join("20260508_受領/A-01.pdf"), b"a");
        touch(&by_date.join("20260715_構造図差替/S-201.pdf"), b"s");
        let by_disc = tmp.path().join("disc");
        touch(&by_disc.join("01_意匠図/A-01.pdf"), b"a");
        touch(&by_disc.join("02_構造図/S-201.pdf"), b"s");
        let flat = tmp.path().join("flat");
        touch(&flat.join("A-01.pdf"), b"a");
        touch(&flat.join("S-201.pdf"), b"s");

        for root in [&by_date, &by_disc, &flat] {
            let s = scan(root, &fake_indexer);
            assert_eq!(s.files.len(), 2, "{}", root.display());
            assert_eq!(s.sheets.len(), 2);
            let nos: Vec<_> = s
                .sheets
                .iter()
                .filter_map(|x| x.drawing_no.clone())
                .collect();
            assert_eq!(nos, vec!["A-01", "S-201"], "名前順で決定論");
            assert!(s.files.iter().all(|f| f.status == FileStatus::Indexed));
            assert!(
                s.files.iter().all(|f| f.sha256.is_some()),
                "PDF は sha256 を持つ"
            );
            assert_eq!(s.confidence, Confidence::Assumed);
        }
    }

    #[test]
    fn mixed_files_do_not_break_scan() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        touch(&root.join("01_意匠図/A-01.pdf"), b"a");
        touch(&root.join("01_意匠図/A-01.dxf"), b"dxf");
        touch(&root.join("内訳書.xlsx"), b"x");
        touch(&root.join("~$内訳書.xlsx"), b"lock");
        touch(&root.join("現地写真.JPG"), b"jpg");
        touch(&root.join(".DS_Store"), b"ds");
        touch(&root.join(".claude/settings.local.json"), b"{}");
        touch(&root.join("GFP/sources.json"), b"{}");
        touch(&root.join("GFP/見積_20260831.csv"), b"csv");
        touch(&root.join("下層/GFP/メモ.pdf"), b"deep");

        let s = scan(root, &fake_indexer);
        let paths: Vec<_> = s.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "01_意匠図/A-01.dxf",
                "01_意匠図/A-01.pdf",
                "下層/GFP/メモ.pdf",
                "内訳書.xlsx",
                "現地写真.JPG",
            ]
        );
        let by_path = |p: &str| s.files.iter().find(|f| f.path == p).unwrap();
        assert_eq!(by_path("01_意匠図/A-01.dxf").kind, FileKind::Cad);
        assert_eq!(by_path("01_意匠図/A-01.dxf").status, FileStatus::Listed);
        assert_eq!(
            by_path("現地写真.JPG").kind,
            FileKind::Image,
            "拡張子は大文字でも判定"
        );
        assert!(
            by_path("内訳書.xlsx").sha256.is_none(),
            "PDF 以外は中身を読まない"
        );
        assert_eq!(s.sheets.len(), 2);
        assert!(s.sheets.iter().all(|x| x.file.ends_with(".pdf")));
    }

    #[test]
    fn index_failure_keeps_file_listed() {
        let tmp = tempfile::tempdir().unwrap();
        touch(&tmp.path().join("A-01.pdf"), b"a");
        let s = scan(tmp.path(), &|_| None);
        assert_eq!(s.files.len(), 1);
        assert_eq!(s.files[0].status, FileStatus::IndexFailed);
        assert!(s.files[0].sha256.is_some(), "原本の識別子は取れている");
        assert!(s.sheets.is_empty());
    }

    #[test]
    fn paths_are_relative_and_nfc() {
        let tmp = tempfile::tempdir().unwrap();
        let nfd = "マイト\u{3099}ライフ\u{3099}";
        touch(&tmp.path().join(nfd).join("A-01.pdf"), b"a");
        let s = scan(tmp.path(), &fake_indexer);
        assert_eq!(s.files[0].path, "マイドライブ/A-01.pdf", "NFC に揃う");
        assert_eq!(s.sheets[0].file, "マイドライブ/A-01.pdf");
        assert!(!s.files[0].path.starts_with('/'));
    }

    /// symlink は辿らない（案件フォルダの外へ出ない）。
    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let outside = tmp.path().join("outside");
        touch(&outside.join("秘密.pdf"), b"x");
        let root = tmp.path().join("root");
        touch(&root.join("A-01.pdf"), b"a");
        std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
        std::os::unix::fs::symlink(outside.join("秘密.pdf"), root.join("link.pdf")).unwrap();
        let s = scan(&root, &fake_indexer);
        let paths: Vec<_> = s.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["A-01.pdf"]);
    }

    #[test]
    fn received_at_is_latest_mtime_date() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("A-01.pdf");
        touch(&a, b"a");
        let s = scan(tmp.path(), &fake_indexer);
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        assert_eq!(s.received_at.as_deref(), Some(today.as_str()));
        assert_eq!(
            s.confidence,
            Confidence::Assumed,
            "推定であって確定ではない"
        );

        let empty = tempfile::tempdir().unwrap();
        assert_eq!(scan(empty.path(), &fake_indexer).received_at, None);
    }

    #[test]
    fn rescan_without_change_does_not_stack() {
        let tmp = tempfile::tempdir().unwrap();
        touch(&tmp.path().join("A-01.pdf"), b"a");
        let mut ledger = super::super::SourcesLedger::default();
        assert!(ledger.record(scan(tmp.path(), &fake_indexer)));
        assert!(!ledger.record(scan(tmp.path(), &fake_indexer)));
        touch(&tmp.path().join("S-201.pdf"), b"s");
        assert!(
            ledger.record(scan(tmp.path(), &fake_indexer)),
            "1 枚足すと差分"
        );
        assert_eq!(ledger.snapshots.len(), 2);
    }

    #[test]
    fn diff_between_two_scans_reports_added_then_revised_drawing() {
        let tmp = tempfile::tempdir().unwrap();
        touch(&tmp.path().join("A-01.pdf"), b"a");
        let mut ledger = super::super::SourcesLedger::default();
        ledger.record(scan(tmp.path(), &fake_indexer));
        assert!(
            ledger.latest_diff().unwrap().is_empty(),
            "初回は伝えることなし"
        );

        touch(&tmp.path().join("20260715/S-201.pdf"), b"s");
        ledger.record(scan(tmp.path(), &fake_indexer));
        let d = ledger.latest_diff().unwrap();
        assert_eq!(d.new_sheets.len(), 1, "新しい図面 1 枚");
        assert_eq!(d.new_sheets[0].drawing_no.as_deref(), Some("S-201"));
        assert_eq!(
            d.prev.as_ref().map(|p| p.id.as_str()),
            Some(ledger.snapshots[0].id.as_str()),
            "比較相手は 1 つ前"
        );
        assert!(d.revised_sheets.is_empty() && d.removed_sheets.is_empty());

        touch(&tmp.path().join("20260715/S-201.pdf"), b"s-rev");
        ledger.record(scan(tmp.path(), &fake_indexer));
        let d = ledger.latest_diff().unwrap();
        assert_eq!(d.revised_sheets.len(), 1, "差し替え 1 枚");
        assert!(d.new_sheets.is_empty());
        assert_eq!(ledger.snapshots.len(), 3, "旧スナップショットは残る");
    }

    #[test]
    fn real_pdf_with_poppler() {
        if std::process::Command::new("pdfinfo")
            .arg("-v")
            .output()
            .is_err()
        {
            eprintln!("pdfinfo 不在のため skip");
            return;
        }
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../sample/fixtures/pdf/sample-drawing-ja.pdf");
        if !fixture.exists() {
            eprintln!("fixture 不在のため skip");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        fs::copy(&fixture, tmp.path().join("ガイドライン.pdf")).unwrap();
        let s = scan_with_poppler(tmp.path(), &SheetCache::default());
        assert_eq!(s.files.len(), 1);
        assert_eq!(s.files[0].status, FileStatus::Indexed);
        assert!(!s.sheets.is_empty(), "ページ数ぶんの行が立つ");
        assert!(s.sheets.iter().all(|x| x.file == s.files[0].path));
    }

    #[test]
    #[ignore]
    fn scan_env_dir() {
        let Ok(dir) = std::env::var("GFP_SCAN_DIR") else {
            eprintln!("GFP_SCAN_DIR 未設定");
            return;
        };
        let s = scan_with_poppler(Path::new(&dir), &SheetCache::default());
        println!("{}", serde_json::to_string_pretty(&s).unwrap());
    }

    #[test]
    fn unchanged_pdf_reuses_the_ledger_index() {
        let tmp = tempfile::tempdir().unwrap();
        touch(&tmp.path().join("01_意匠図/A-01.pdf"), b"a");
        let calls = std::cell::Cell::new(0usize);
        let counting = |p: &Path| {
            calls.set(calls.get() + 1);
            fake_indexer(p)
        };

        let mut ledger = super::super::SourcesLedger::default();
        let first = scan_with_cache(tmp.path(), &counting, &SheetCache::default());
        ledger.record(first.clone());
        assert_eq!(calls.get(), 1, "初回は目次を引く");

        let again = scan_with_cache(tmp.path(), &counting, &ledger.sheet_cache());
        assert_eq!(calls.get(), 1, "2 回目は poppler を呼ばない");
        assert_eq!(again.sheets, first.sheets, "目次は前回と同じ");
        assert_eq!(again.files[0].status, FileStatus::Indexed);
        assert!(
            !ledger.record(again),
            "同じ台帳になるのでスナップショットは積み上がらない"
        );
    }

    #[test]
    fn changed_pdf_is_reindexed() {
        let tmp = tempfile::tempdir().unwrap();
        let pdf = tmp.path().join("A-01.pdf");
        touch(&pdf, b"a");
        let calls = std::cell::Cell::new(0usize);
        let counting = |p: &Path| {
            calls.set(calls.get() + 1);
            fake_indexer(p)
        };

        let mut ledger = super::super::SourcesLedger::default();
        ledger.record(scan_with_cache(
            tmp.path(),
            &counting,
            &SheetCache::default(),
        ));
        touch(&pdf, b"a-rev");
        let s = scan_with_cache(tmp.path(), &counting, &ledger.sheet_cache());
        assert_eq!(calls.get(), 2, "sha256 が変わったら引き直す");
        assert_eq!(s.files[0].status, FileStatus::Indexed);
    }

    #[test]
    fn moved_pdf_reuses_by_content() {
        let tmp = tempfile::tempdir().unwrap();
        touch(&tmp.path().join("A-01.pdf"), b"a");
        let calls = std::cell::Cell::new(0usize);
        let counting = |p: &Path| {
            calls.set(calls.get() + 1);
            fake_indexer(p)
        };

        let mut ledger = super::super::SourcesLedger::default();
        ledger.record(scan_with_cache(
            tmp.path(),
            &counting,
            &SheetCache::default(),
        ));

        fs::create_dir_all(tmp.path().join("01_意匠図")).unwrap();
        fs::rename(
            tmp.path().join("A-01.pdf"),
            tmp.path().join("01_意匠図/A-01.pdf"),
        )
        .unwrap();
        let s = scan_with_cache(tmp.path(), &counting, &ledger.sheet_cache());
        assert_eq!(calls.get(), 1, "中身が同じなら移動しても引き直さない");
        assert_eq!(s.sheets.len(), 1);
        assert_eq!(s.sheets[0].file, "01_意匠図/A-01.pdf", "パスは付け替わる");
    }

    #[test]
    fn index_failure_is_not_cached() {
        let tmp = tempfile::tempdir().unwrap();
        touch(&tmp.path().join("A-01.pdf"), b"a");
        let mut ledger = super::super::SourcesLedger::default();
        ledger.record(scan_with_cache(
            tmp.path(),
            &|_| None,
            &SheetCache::default(),
        ));
        assert_eq!(
            ledger.latest().unwrap().files[0].status,
            FileStatus::IndexFailed
        );

        let calls = std::cell::Cell::new(0usize);
        let counting = |p: &Path| {
            calls.set(calls.get() + 1);
            fake_indexer(p)
        };
        let s = scan_with_cache(tmp.path(), &counting, &ledger.sheet_cache());
        assert_eq!(calls.get(), 1, "失敗は覚えない（次で拾い直す）");
        assert_eq!(s.files[0].status, FileStatus::Indexed);
    }

    #[test]
    fn empty_index_is_cached_too() {
        let tmp = tempfile::tempdir().unwrap();
        touch(&tmp.path().join("空.pdf"), b"e");
        let calls = std::cell::Cell::new(0usize);
        let empty = |_: &Path| {
            calls.set(calls.get() + 1);
            Some(cad_pdf::SheetIndex {
                page_count: 0,
                sheets: Vec::new(),
            })
        };

        let mut ledger = super::super::SourcesLedger::default();
        ledger.record(scan_with_cache(tmp.path(), &empty, &SheetCache::default()));
        let s = scan_with_cache(tmp.path(), &empty, &ledger.sheet_cache());
        assert_eq!(calls.get(), 1, "空の目次もキャッシュ hit");
        assert!(s.sheets.is_empty());
        assert_eq!(s.files[0].status, FileStatus::Indexed);
    }
}
