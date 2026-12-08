use std::path::Path;

use serde::Serialize;

use crate::error::{PdfError, Result};
use crate::render::Region;
use crate::table::{TextWord, extract_words_with_page_size};

#[derive(Debug, Clone, Serialize)]
pub struct SheetEntry {
    pub page: usize,
    pub drawing_no: Option<String>,
    pub name: Option<String>,
    pub discipline: Option<String>,
    pub needs_vision: bool,
    pub raw_text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SheetIndex {
    pub page_count: usize,
    pub sheets: Vec<SheetEntry>,
}

pub fn index_sheets(
    pdf_path: &Path,
    start_page: Option<usize>,
    end_page: Option<usize>,
) -> Result<SheetIndex> {
    let total = page_count(pdf_path)?;
    if total == 0 {
        return Ok(SheetIndex {
            page_count: 0,
            sheets: Vec::new(),
        });
    }
    let start = start_page.unwrap_or(1).max(1);
    let end = end_page.unwrap_or(total).min(total);

    let mut sheets = Vec::new();
    if start > end {
        return Ok(SheetIndex {
            page_count: total,
            sheets,
        });
    }
    let geometries = match crate::render::page_geometries(pdf_path, start, end) {
        Ok(geometries) => geometries,
        Err(error @ PdfError::ExecutionLimit(_)) => return Err(error),
        Err(error) => {
            tracing::warn!("pdfinfo の一括寸法を読めず bbox の寸法へ倒す: {error}");
            Default::default()
        }
    };
    for page in start..=end {
        let page_size = geometries
            .get(&page)
            .map(|geometry| geometry.displayed_size_pt());
        if page_size.is_none() {
            tracing::warn!("pdfinfo の実効寸法が無いため bbox の寸法へ倒す (page {page})");
        }
        let entry = page_entry(
            page,
            extract_words_with_page_size(pdf_path, page, Some(Region::title_block()), page_size),
        )?;
        sheets.push(entry);
    }

    Ok(SheetIndex {
        page_count: total,
        sheets,
    })
}

fn page_entry(page: usize, extracted: Result<crate::table::WordLayer>) -> Result<SheetEntry> {
    Ok(match extracted {
        Ok(layer) => classify_page(page, &layer.words),
        Err(error @ PdfError::ExecutionLimit(_)) => return Err(error),
        Err(_) => SheetEntry {
            page,
            drawing_no: None,
            name: None,
            discipline: None,
            needs_vision: true,
            raw_text: String::new(),
        },
    })
}

pub fn page_count(pdf_path: &Path) -> Result<usize> {
    let output = crate::process::output(crate::process::command("pdfinfo").arg(pdf_path))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(PdfError::Extract(format!(
            "pdfinfo がページ数の取得に失敗: {}",
            stderr.trim()
        )));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .find_map(|l| l.strip_prefix("Pages:"))
        .and_then(|rest| rest.trim().parse::<usize>().ok())
        .ok_or_else(|| PdfError::Extract("pdfinfo 出力から Pages: を読めませんでした".to_string()))
}

fn classify_page(page: usize, words: &[TextWord]) -> SheetEntry {
    let raw_text = raw_text_of(words);

    let drawing_no = value_after_label(words, "図面番号").map(|v| normalize_drawing_no(&v));
    let name = value_after_label(words, "図面名称").or_else(|| value_after_label(words, "図面名"));
    let discipline = classify_discipline(name.as_deref(), drawing_no.as_deref());

    let needs_vision = drawing_no.is_none() || name.is_none();

    SheetEntry {
        page,
        drawing_no,
        name,
        discipline,
        needs_vision,
        raw_text,
    }
}

fn raw_text_of(words: &[TextWord]) -> String {
    let mut ws: Vec<&TextWord> = words.iter().collect();
    ws.sort_by(|a, b| a.y0.total_cmp(&b.y0).then(a.x0.total_cmp(&b.x0)));
    ws.iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

const H_CAP_MIN_PT: f64 = 120.0;

fn normalize_drawing_no(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    let is_dash = |c: char| matches!(c, '-' | '－' | '‐' | '–' | '—');
    for (i, &c) in chars.iter().enumerate() {
        if c.is_whitespace() {
            let prev_dash = out.chars().last().is_some_and(is_dash);
            let next_dash = chars[i + 1..]
                .iter()
                .find(|c| !c.is_whitespace())
                .is_some_and(|c| is_dash(*c));
            if prev_dash || next_dash {
                continue;
            }
        }
        out.push(c);
    }
    out.trim().to_string()
}

fn value_after_label(words: &[TextWord], label: &str) -> Option<String> {
    let anchor = words.iter().find(|w| w.text.contains(label))?;
    let ah = (anchor.y1 - anchor.y0).abs().max(1.0);
    let aw = (anchor.x1 - anchor.x0).abs().max(1.0);
    let acy = (anchor.y0 + anchor.y1) / 2.0;
    let v_tol = ah * 2.5;
    let h_cap = (aw * 2.0).max(ah * 6.0).max(H_CAP_MIN_PT);

    let others = || {
        words
            .iter()
            .filter(|w| !std::ptr::eq(*w, anchor))
            .filter(|w| !looks_like_label(&w.text))
    };

    let cell_end = words
        .iter()
        .filter(|w| looks_like_label(&w.text))
        .filter(|w| (center_y(w) - acy).abs() <= ah && w.x0 > anchor.x1 + 0.5)
        .map(|w| w.x0)
        .fold(f64::INFINITY, f64::min);

    let mut right: Vec<&TextWord> = others()
        .filter(|w| w.x0 >= anchor.x1 - 2.0 && w.x0 < cell_end - 0.5)
        .filter(|w| w.x0 - anchor.x1 <= h_cap)
        .filter(|w| (center_y(w) - acy).abs() <= v_tol)
        .collect();
    right.sort_by(|a, b| {
        (a.x0 - anchor.x1).total_cmp(&(b.x0 - anchor.x1)).then(
            (center_y(a) - acy)
                .abs()
                .total_cmp(&(center_y(b) - acy).abs()),
        )
    });
    let same_row = right
        .first()
        .filter(|w| (center_y(w) - acy).abs() <= ah)
        .copied();

    let mut below: Vec<&TextWord> = others()
        .filter(|w| w.x1 > anchor.x0 - 2.0 && w.x0 < anchor.x1 + aw)
        .filter(|w| {
            let dy = center_y(w) - acy;
            dy > ah * 0.5 && dy <= ah * 3.5
        })
        .collect();
    below.sort_by(|a, b| {
        (center_y(a) - acy).total_cmp(&(center_y(b) - acy)).then(
            (a.x0 - anchor.x0)
                .abs()
                .total_cmp(&(b.x0 - anchor.x0).abs()),
        )
    });

    let seed: &TextWord = same_row
        .or_else(|| below.first().copied())
        .or_else(|| right.first().copied())?;
    let scy = center_y(seed);
    let sh = (seed.y1 - seed.y0).abs().max(1.0);

    let mut run: Vec<&TextWord> = words
        .iter()
        .filter(|w| (center_y(w) - scy).abs() <= sh * 0.7)
        .filter(|w| w.x0 >= seed.x0 - 0.5 && w.x0 < cell_end - 0.5)
        .collect();
    run.sort_by(|a, b| a.x0.total_cmp(&b.x0));

    let mut out: Vec<&TextWord> = Vec::new();
    for w in run {
        match out.last() {
            None => out.push(w),
            Some(prev) if w.x0 - prev.x1 <= sh * 3.0 => out.push(w),
            _ => break,
        }
    }
    let text = out
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let text = text.trim().to_string();
    if text.is_empty() { None } else { Some(text) }
}

fn center_y(w: &TextWord) -> f64 {
    (w.y0 + w.y1) / 2.0
}

fn looks_like_label(text: &str) -> bool {
    [
        "図面番号",
        "図面名称",
        "工事名称",
        "設計年月日",
        "設計完了日",
        "依頼番号",
        "縮尺",
        "尺度",
        "JOB",
        "TEL",
        "承認",
        "検図",
    ]
    .iter()
    .any(|l| text.contains(l))
}

pub use cad_core::drawing::classify_discipline;

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::table::extract_words;
    use std::process::Command;

    #[test]
    fn index_generated_pdf() {
        let tmp = tempfile::tempdir().unwrap();
        let path = crate::test_fixture::write_rotated_fixture(tmp.path(), true);
        let index = index_sheets(&path, None, None).unwrap();
        assert_eq!(index.page_count, 1);
        assert_eq!(index.sheets.len(), 1);
        assert_eq!(index.sheets[0].page, 1);
        assert_eq!(index.sheets[0].raw_text, "TITLE");
        assert!(index.sheets[0].needs_vision);
    }

    #[cfg(unix)]
    fn run_counted_index(mode: &str, expected_info: usize, expected_text: usize) -> Vec<String> {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let pdf = crate::test_fixture::write_mixed_geometry_fixture(tmp.path());
        let log = tmp.path().join("calls.log");
        for program in ["pdfinfo", "pdftotext"] {
            let script = tmp.path().join(program);
            let failure = if program == "pdfinfo" {
                "if [ \"$1\" = -f ]; then
case \"$GFP_INDEX_TEST_MODE\" in
failed_info) exit 1;;
missing_page) \"$GFP_REAL_pdfinfo\" \"$@\" | sed '/^Page *2 size:/d'; exit $?;;
info_limit) dd if=/dev/zero bs=1048576 count=17 2>/dev/null; exit 0;;
esac
fi\n"
            } else {
                "if [ \"$GFP_INDEX_TEST_MODE\" = failed_text ] && [ \"$3\" = 3 ]; then exit 1; fi\n"
            };
            std::fs::write(&script, format!(
                "#!/bin/sh\nprintf '{program} %s\\n' \"$*\" >> \"$GFP_INDEX_TEST_LOG\"\n{failure}exec \"$GFP_REAL_{program}\" \"$@\"\n"
            )).unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "index_sheets::tests::counted_index_fixture",
                "--ignored",
                "--nocapture",
            ])
            .env("GFP_POPPLER_DIR", tmp.path())
            .env(
                "GFP_REAL_pdfinfo",
                crate::process::command("pdfinfo").get_program(),
            )
            .env(
                "GFP_REAL_pdftotext",
                crate::process::command("pdftotext").get_program(),
            )
            .env("GFP_INDEX_TEST_MODE", mode)
            .env("GFP_INDEX_TEST_PDF", &pdf)
            .env("GFP_INDEX_TEST_LOG", &log)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "child: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let calls: Vec<String> = std::fs::read_to_string(log)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(
            calls.iter().filter(|s| s.starts_with("pdfinfo ")).count(),
            expected_info,
            "{calls:?}"
        );
        assert_eq!(
            calls.iter().filter(|s| s.starts_with("pdftotext ")).count(),
            expected_text,
            "{calls:?}"
        );
        calls
    }

    #[cfg(unix)]
    #[test]
    fn index_batches_geometry_and_preserves_mixed_rotations() {
        let calls = run_counted_index("full", 2, 4);
        assert!(calls.iter().any(|s| s.starts_with("pdfinfo -f 1 -l 4 ")));
    }

    #[cfg(unix)]
    #[test]
    fn index_batches_only_requested_pages() {
        let calls = run_counted_index("range", 2, 2);
        assert!(calls.iter().any(|s| s.starts_with("pdfinfo -f 2 -l 3 ")));
    }

    #[cfg(unix)]
    #[test]
    fn index_empty_range_only_reads_page_count() {
        run_counted_index("empty", 1, 0);
    }

    #[cfg(unix)]
    #[test]
    fn index_geometry_failure_keeps_bbox_fallback_without_per_page_retry() {
        run_counted_index("failed_info", 2, 4);
    }

    #[cfg(unix)]
    #[test]
    fn index_missing_page_geometry_does_not_shift_other_pages() {
        run_counted_index("missing_page", 2, 4);
    }

    #[cfg(unix)]
    #[test]
    fn index_text_failure_still_returns_a_vision_entry() {
        run_counted_index("failed_text", 2, 4);
    }

    #[cfg(unix)]
    #[test]
    fn index_geometry_execution_limit_aborts_before_reading_pages() {
        run_counted_index("info_limit", 2, 0);
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "run_counted_indexから隔離processとして実行"]
    fn counted_index_fixture() {
        let path = std::path::PathBuf::from(std::env::var_os("GFP_INDEX_TEST_PDF").unwrap());
        let mode = std::env::var("GFP_INDEX_TEST_MODE").unwrap();
        if mode == "info_limit" {
            assert!(matches!(
                index_sheets(&path, None, None),
                Err(PdfError::ExecutionLimit(_))
            ));
            return;
        }
        let (start, end) = match mode.as_str() {
            "range" => (2, 3),
            "empty" => (5, 4),
            _ => (1, 4),
        };
        let expected: Vec<SheetEntry> = (start..=end)
            .map(|page| {
                page_entry(
                    page,
                    extract_words(&path, page, Some(Region::title_block())),
                )
                .unwrap()
            })
            .collect();
        if mode != "failed_info" && mode != "missing_page" {
            for entry in &expected {
                let title = if mode == "failed_text" && entry.page == 3 {
                    String::new()
                } else {
                    format!("TITLE-{}", entry.page)
                };
                assert_eq!(entry.raw_text, title);
                assert!(entry.needs_vision);
            }
        }
        std::fs::write(std::env::var_os("GFP_INDEX_TEST_LOG").unwrap(), "").unwrap();
        let index = index_sheets(&path, Some(start), Some(end)).unwrap();
        assert_eq!(index.page_count, 4);
        assert_eq!(
            serde_json::to_value(index.sheets).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
    }

    #[test]
    fn execution_limit_aborts_indexing_instead_of_becoming_vision_fallback() {
        let result = page_entry(2, Err(PdfError::ExecutionLimit("timeout".into())));
        assert!(matches!(result, Err(PdfError::ExecutionLimit(_))));
        let unreadable = page_entry(1, Err(PdfError::Extract("unreadable text".into()))).unwrap();
        assert!(unreadable.needs_vision);
        assert_eq!(unreadable.page, 1);
    }

    fn tw(text: &str, x0: f64, y0: f64, x1: f64, y1: f64) -> TextWord {
        TextWord {
            text: text.into(),
            x0,
            y0,
            x1,
            y1,
        }
    }

    fn yamato_title_block() -> Vec<TextWord> {
        vec![
            tw("工事名称", 846.12, 766.58, 872.63, 773.21),
            tw("図面名称", 846.12, 785.30, 872.63, 791.93),
            tw("（仮称）さくらドラッグ東店", 873.60, 772.41, 984.09, 781.61),
            tw("新築工事", 993.30, 772.41, 1030.13, 781.61),
            tw("工事区分表(1)", 873.60, 791.01, 933.45, 800.21),
            tw("依頼番号", 928.92, 803.42, 955.43, 810.17),
            tw("図面番号", 1011.96, 803.54, 1038.47, 810.17),
            tw("75-5001", 966.60, 810.67, 994.96, 818.78),
            tw("AG-01", 1049.52, 810.67, 1069.77, 818.78),
        ]
    }

    #[test]
    fn drawing_no_anchored_to_label() {
        let no = value_after_label(&yamato_title_block(), "図面番号");
        assert_eq!(no.as_deref(), Some("AG-01"));
    }

    #[test]
    fn date_stamp_on_the_label_row_does_not_beat_the_adjacent_value() {
        let mut words = yamato_title_block();
        words.extend([
            tw("年", 1116.41, 809.27, 1123.77, 816.64),
            tw("月", 1131.14, 809.27, 1138.51, 816.64),
            tw("日", 1145.87, 809.27, 1153.24, 816.64),
        ]);
        assert_eq!(
            value_after_label(&words, "図面番号").as_deref(),
            Some("AG-01")
        );
    }

    #[test]
    fn drawing_name_anchored_to_label() {
        let name = value_after_label(&yamato_title_block(), "図面名称");
        assert_eq!(name.as_deref(), Some("工事区分表(1)"));
    }

    #[test]
    fn full_page_classification() {
        let e = classify_page(1, &yamato_title_block());
        assert_eq!(e.page, 1);
        assert_eq!(e.drawing_no.as_deref(), Some("AG-01"));
        assert_eq!(e.name.as_deref(), Some("工事区分表(1)"));
        assert_eq!(e.discipline.as_deref(), Some("意匠"));
        assert!(!e.needs_vision);
        assert!(e.raw_text.contains("図面番号"));
    }

    #[test]
    fn empty_words_need_vision() {
        let e = classify_page(3, &[]);
        assert!(e.needs_vision);
        assert!(e.drawing_no.is_none());
        assert!(e.name.is_none());
        assert_eq!(e.raw_text, "");
    }

    #[test]
    fn unlabeled_prose_not_misdetected_as_drawing_no() {
        let words = vec![
            tw("担当者サイン", 800.0, 760.0, 860.0, 768.0),
            tw("A4", 900.0, 760.0, 915.0, 768.0),
            tw("H600", 950.0, 760.0, 985.0, 768.0),
            tw("3-1-46", 1000.0, 770.0, 1040.0, 778.0),
            tw("No.2", 1050.0, 770.0, 1080.0, 778.0),
        ];
        let e = classify_page(5, &words);
        assert_eq!(e.drawing_no, None, "ラベル無しの散文を図番に誤認しない");
        assert_eq!(e.name, None);
        assert!(e.needs_vision, "決定論で取れない → vision へ倒す");
        assert!(e.raw_text.contains("3-1-46"), "raw_text はロスレス");
    }

    #[test]
    fn discipline_from_name_keywords() {
        assert_eq!(
            classify_discipline(Some("1階 平面図"), None).as_deref(),
            Some("意匠")
        );
        assert_eq!(
            classify_discipline(Some("基礎伏図"), None).as_deref(),
            Some("構造")
        );
        assert_eq!(
            classify_discipline(Some("電気設備図"), None).as_deref(),
            Some("電気")
        );
        assert_eq!(
            classify_discipline(Some("機械設備図"), None).as_deref(),
            Some("機械設備")
        );
        assert_eq!(
            classify_discipline(Some("外構図"), None).as_deref(),
            Some("外構")
        );
        assert_eq!(classify_discipline(Some("天井伏図"), None), None);
        assert_eq!(classify_discipline(Some("工事区分表"), None), None);
    }

    #[test]
    fn two_row_title_block_anchors_below() {
        let words = vec![
            tw("工事名称", 500.0, 760.0, 526.0, 768.0),
            tw("図面名称", 700.0, 760.0, 726.0, 768.0),
            tw("図面番号", 950.0, 760.0, 976.0, 768.0),
            tw("縮尺", 1000.0, 760.0, 1014.0, 768.0),
            tw("架空製作所第1工場新築工事", 490.0, 772.0, 690.0, 780.0),
            tw("衛生設備平面図", 695.0, 772.0, 800.0, 780.0),
            tw("Ｍ－003", 948.0, 772.0, 980.0, 780.0),
            tw("1/200", 1000.0, 772.0, 1030.0, 780.0),
        ];
        assert_eq!(
            value_after_label(&words, "図面番号").as_deref(),
            Some("Ｍ－003"),
            "右隣の「縮尺」ラベルではなく真下の値を拾う"
        );
        let e = classify_page(1, &words);
        assert_eq!(e.drawing_no.as_deref(), Some("Ｍ－003"));
        assert_eq!(e.name.as_deref(), Some("衛生設備平面図"));
        assert_eq!(e.discipline.as_deref(), Some("機械設備"), "衛生 キーワード");
        assert!(!e.needs_vision);
    }

    #[test]
    fn missing_drawing_no_needs_vision_even_if_name_found() {
        let words = vec![
            tw("図面名称", 700.0, 760.0, 726.0, 768.0),
            tw("衛生設備平面図", 730.0, 760.0, 800.0, 768.0),
        ];
        let e = classify_page(1, &words);
        assert_eq!(e.name.as_deref(), Some("衛生設備平面図"));
        assert!(e.drawing_no.is_none());
        assert!(e.needs_vision, "図番欠落は黙って通さず vision へ");
    }

    fn sample_wide_title_block() -> Vec<TextWord> {
        vec![
            tw("工事名", 981.09, 772.96, 989.49, 775.76),
            tw("架空工業株式会社", 1001.73, 774.80, 1079.97, 781.31),
            tw("工場棟増築工事", 1086.51, 774.80, 1132.11, 781.31),
            tw("図面名", 981.09, 784.48, 989.49, 787.28),
            tw("構内配置", 1040.85, 787.52, 1066.89, 794.03),
            tw("平面図", 1073.49, 787.52, 1092.99, 794.03),
            tw("縮尺", 980.67, 797.40, 989.13, 801.64),
            tw("1/500", 1001.73, 805.30, 1020.00, 812.34),
            tw("図面番号", 1079.91, 797.40, 1096.89, 801.64),
            tw("E", 1105.95, 805.30, 1109.49, 812.34),
            tw("-", 1113.03, 805.30, 1116.57, 812.34),
            tw("02", 1120.11, 805.30, 1127.19, 812.34),
        ]
    }

    #[test]
    fn tiny_label_reaches_wide_value_cell() {
        let words = sample_wide_title_block();
        assert_eq!(
            value_after_label(&words, "図面名").as_deref(),
            Some("構内配置 平面図"),
            "51pt 右の値セルを拾う (工事名の値行は拾わない)"
        );
        let e = classify_page(2, &words);
        assert_eq!(
            e.drawing_no.as_deref(),
            Some("E-02"),
            "割れた word を詰める"
        );
        assert_eq!(e.name.as_deref(), Some("構内配置 平面図"));
        assert_eq!(
            e.discipline.as_deref(),
            Some("電気"),
            "平面図 より E プレフィックスを信じる"
        );
        assert!(!e.needs_vision);
    }

    #[test]
    fn centered_short_value_within_widened_cap() {
        let words = vec![
            tw("図面名", 981.09, 784.60, 989.49, 787.40),
            tw("配置図", 1057.0, 787.40, 1076.0, 793.90),
            tw("TEL", 949.0, 788.60, 954.0, 792.00),
            tw("000(000)0000", 956.0, 788.60, 976.0, 792.00),
            tw("縮尺", 980.0, 797.30, 989.0, 801.60),
            tw("JOB", 1037.0, 797.30, 1044.0, 801.60),
            tw("No,", 1048.0, 797.30, 1054.0, 801.60),
            tw("図面番号", 1080.0, 797.30, 1097.0, 801.60),
            tw("設計完了日", 953.0, 798.00, 970.0, 801.40),
            tw("A1:****", 995.0, 801.50, 1020.0, 808.50),
            tw("26001", 1049.0, 805.50, 1066.0, 812.60),
            tw("A", 1106.0, 805.50, 1109.0, 812.60),
            tw("-", 1113.0, 805.50, 1116.0, 812.60),
            tw("06", 1120.0, 805.50, 1127.0, 812.60),
        ];
        assert_eq!(
            value_after_label(&words, "図面名").as_deref(),
            Some("配置図")
        );
        let e = classify_page(7, &words);
        assert_eq!(
            e.drawing_no.as_deref(),
            Some("A-06"),
            "JOB No の 26001 を図番にしない"
        );
        assert_eq!(e.name.as_deref(), Some("配置図"));
        assert_eq!(e.discipline.as_deref(), Some("意匠"));
        assert!(!e.needs_vision);
    }

    #[test]
    fn empty_cell_does_not_steal_neighbour_value() {
        let words = vec![
            tw("図面番号", 950.0, 760.0, 976.0, 768.0),
            tw("縮尺", 1000.0, 760.0, 1014.0, 768.0),
            tw("1/200", 1000.0, 772.0, 1030.0, 780.0),
        ];
        assert_eq!(value_after_label(&words, "図面番号"), None);
        assert_eq!(
            value_after_label(&words, "縮尺").as_deref(),
            Some("1/200"),
            "縮尺自身の値は取れる"
        );
    }

    #[test]
    fn drawing_no_whitespace_is_normalized() {
        assert_eq!(normalize_drawing_no("E - 02"), "E-02");
        assert_eq!(normalize_drawing_no("A - 06A"), "A-06A");
        assert_eq!(normalize_drawing_no("Ｍ－003"), "Ｍ－003", "全角はそのまま");
        assert_eq!(
            normalize_drawing_no("S ー 01"),
            "S ー 01",
            "長音符はハイフン扱いしない"
        );
        assert_eq!(normalize_drawing_no(" AG-01 "), "AG-01");
    }

    #[test]
    fn drawing_type_words_yield_to_prefix() {
        assert_eq!(
            classify_discipline(Some("構内配置 平面図"), Some("E-02")).as_deref(),
            Some("電気")
        );
        assert_eq!(
            classify_discipline(Some("空調設備 平面図"), Some("A-99")).as_deref(),
            Some("機械設備"),
            "分野固有語はプレフィックスより先"
        );
        assert_eq!(
            classify_discipline(Some("1階 平面図"), Some("A-08")).as_deref(),
            Some("意匠")
        );
        assert_eq!(
            classify_discipline(Some("1階 平面図"), None).as_deref(),
            Some("意匠")
        );
        assert_eq!(
            classify_discipline(Some("基礎伏図"), Some("S-08")).as_deref(),
            Some("構造")
        );
    }

    #[test]
    fn index_sheets_unlabeled_pdf_falls_back_to_vision() {
        if Command::new("pdfinfo").arg("-v").output().is_err() {
            eprintln!("pdfinfo 不在のため skip");
            return;
        }
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../sample/fixtures/pdf/sample-drawing-ja.pdf");
        if !fixture.exists() {
            eprintln!("fixture 不在のため skip: {}", fixture.display());
            return;
        }

        let idx = index_sheets(&fixture, None, None).expect("目次抽出");
        assert_eq!(idx.page_count, 1);
        assert!(
            idx.sheets.iter().all(|s| s.drawing_no.is_none()),
            "散文を図番に誤認しない"
        );
        assert!(
            idx.sheets.iter().all(|s| s.needs_vision),
            "全頁 needs_vision で RenderRegion へ誘導"
        );
    }
}
