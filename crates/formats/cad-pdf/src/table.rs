use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use crate::error::{PdfError, Result};
use crate::render::Region;

#[derive(Debug, Clone, Serialize)]
pub struct TableCell {
    pub text: String,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub suspect_decimal: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TableRow {
    pub y: f64,
    pub cells: Vec<TableCell>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TableExtract {
    pub page_size_pt: (f64, f64),
    pub rows: Vec<TableRow>,
    pub suspect_count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct TextWord {
    pub text: String,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct WordLayer {
    pub page_size_pt: (f64, f64),
    pub words: Vec<TextWord>,
}

#[derive(Debug, Clone)]
struct Word {
    text: String,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

static PAGE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"<page width="([0-9.]+)" height="([0-9.]+)""#).unwrap());
static WORD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"<word xMin="([0-9.-]+)" yMin="([0-9.-]+)" xMax="([0-9.-]+)" yMax="([0-9.-]+)">([^<]*)</word>"#,
    )
    .unwrap()
});
static NUMERIC_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9][0-9,]*$").unwrap());

pub fn extract_table(pdf_path: &Path, page: usize, region: Option<Region>) -> Result<TableExtract> {
    let ((pw, ph), words) = run_pdftotext_words(pdf_path, page, region, PageSize::Read)?;

    let rows = cluster_rows(words);
    let rows: Vec<TableRow> = rows.into_iter().map(row_to_cells).collect();
    let suspect_count = rows
        .iter()
        .flat_map(|r| &r.cells)
        .filter(|c| c.suspect_decimal)
        .count();

    Ok(TableExtract {
        page_size_pt: (pw, ph),
        rows,
        suspect_count,
    })
}

pub fn extract_words(pdf_path: &Path, page: usize, region: Option<Region>) -> Result<WordLayer> {
    extract_words_impl(pdf_path, page, region, PageSize::Read)
}

pub(crate) fn extract_words_with_page_size(
    pdf_path: &Path,
    page: usize,
    region: Option<Region>,
    page_size: Option<(f64, f64)>,
) -> Result<WordLayer> {
    extract_words_impl(pdf_path, page, region, PageSize::Supplied(page_size))
}

enum PageSize {
    Read,
    Supplied(Option<(f64, f64)>),
}

fn extract_words_impl(
    pdf_path: &Path,
    page: usize,
    region: Option<Region>,
    page_size: PageSize,
) -> Result<WordLayer> {
    let ((pw, ph), words) = run_pdftotext_words(pdf_path, page, region, page_size)?;
    Ok(WordLayer {
        page_size_pt: (pw, ph),
        words: words
            .into_iter()
            .map(|w| TextWord {
                text: w.text,
                x0: w.x0,
                y0: w.y0,
                x1: w.x1,
                y1: w.y1,
            })
            .collect(),
    })
}

fn run_pdftotext_words(
    pdf_path: &Path,
    page: usize,
    region: Option<Region>,
    page_size: PageSize,
) -> Result<((f64, f64), Vec<Word>)> {
    let output = crate::process::output(
        crate::process::command("pdftotext")
            .arg("-bbox")
            .arg("-f")
            .arg(page.to_string())
            .arg("-l")
            .arg(page.to_string())
            .arg(pdf_path)
            .arg("-"),
    )?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(PdfError::Extract(format!(
            "pdftotext がページ {page} の抽出に失敗: {}",
            stderr.trim()
        )));
    }

    let xml = String::from_utf8_lossy(&output.stdout);
    let (bbox_w, bbox_h) = PAGE_RE
        .captures(&xml)
        .map(|c| {
            (
                c[1].parse::<f64>().unwrap_or(0.0),
                c[2].parse::<f64>().unwrap_or(0.0),
            )
        })
        .ok_or_else(|| {
            PdfError::Extract(format!(
                "pdftotext -bbox からページ {page} の寸法を読めませんでした (ページは存在しますか?)"
            ))
        })?;
    // pdftotext -bbox の <page> は /Rotate 未適用寸法を返すため表示空間の pdfinfo 寸法を優先する。
    let size = match page_size {
        PageSize::Supplied(size) => size,
        PageSize::Read => match crate::render::effective_page_size_pt(pdf_path, page) {
            Ok(size) => Some(size),
            Err(e) => {
                tracing::warn!("pdfinfo の実効寸法を読めず bbox の寸法へ倒す (page {page}): {e}");
                None
            }
        },
    };
    let (pw, ph) = size.unwrap_or((bbox_w, bbox_h));

    let mut words: Vec<Word> = WORD_RE
        .captures_iter(&xml)
        .map(|c| Word {
            x0: c[1].parse().unwrap_or(0.0),
            y0: c[2].parse().unwrap_or(0.0),
            x1: c[3].parse().unwrap_or(0.0),
            y1: c[4].parse().unwrap_or(0.0),
            text: unescape_xml(&c[5]),
        })
        .filter(|w| !w.text.trim().is_empty())
        .collect();

    if let Some(r) = region {
        let (rx0, ry0, rx1, ry1) = (r.x0 * pw, r.y0 * ph, r.x1 * pw, r.y1 * ph);
        words.retain(|w| {
            let cx = (w.x0 + w.x1) / 2.0;
            let cy = (w.y0 + w.y1) / 2.0;
            cx >= rx0 && cx <= rx1 && cy >= ry0 && cy <= ry1
        });
    }

    Ok(((pw, ph), words))
}

// 二重展開を防ぐため &amp; は最後に置換する。
fn unescape_xml(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn cluster_rows(mut words: Vec<Word>) -> Vec<Vec<Word>> {
    if words.is_empty() {
        return Vec::new();
    }
    words.sort_by(|a, b| a.y0.total_cmp(&b.y0).then(a.x0.total_cmp(&b.x0)));

    let mut rows: Vec<Vec<Word>> = Vec::new();
    for w in words {
        let h = (w.y1 - w.y0).abs().max(1.0);
        match rows.last_mut() {
            Some(row) if (w.y0 - row[0].y0).abs() <= h * 0.5 => row.push(w),
            _ => rows.push(vec![w]),
        }
    }
    for row in &mut rows {
        row.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    }
    rows
}

fn row_to_cells(row: Vec<Word>) -> TableRow {
    let y = row.iter().map(|w| w.y0).fold(f64::INFINITY, f64::min);
    let mut cells: Vec<Vec<Word>> = Vec::new();

    for w in row {
        let h = (w.y1 - w.y0).abs().max(1.0);
        let gap_threshold = h * 1.2;
        match cells.last_mut() {
            Some(cell) if w.x0 - cell.last().unwrap().x1 <= gap_threshold => cell.push(w),
            _ => cells.push(vec![w]),
        }
    }

    let cells = cells
        .into_iter()
        .map(|ws| {
            let suspect_decimal = ws.len() >= 2 && ws.iter().all(|w| NUMERIC_RE.is_match(&w.text));
            let text = ws
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            TableCell {
                text,
                x0: ws.iter().map(|w| w.x0).fold(f64::INFINITY, f64::min),
                y0: ws.iter().map(|w| w.y0).fold(f64::INFINITY, f64::min),
                x1: ws.iter().map(|w| w.x1).fold(f64::NEG_INFINITY, f64::max),
                y1: ws.iter().map(|w| w.y1).fold(f64::NEG_INFINITY, f64::max),
                suspect_decimal,
            }
        })
        .collect();

    TableRow { y, cells }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn w(text: &str, x0: f64, x1: f64, y0: f64) -> Word {
        Word {
            text: text.into(),
            x0,
            x1,
            y0,
            y1: y0 + 11.0,
        }
    }

    #[test]
    fn rows_cluster_by_y() {
        let rows = cluster_rows(vec![
            w("A", 10.0, 20.0, 100.0),
            w("B", 30.0, 40.0, 100.2),
            w("C", 10.0, 20.0, 126.0),
        ]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].len(), 2);
    }

    #[test]
    fn cells_split_by_x_gap() {
        let row = vec![
            w("直接仮設工事", 69.8, 135.9, 167.8),
            w("1", 466.0, 471.5, 167.8),
            w("0", 476.9, 482.4, 167.8),
            w("式", 510.5, 521.5, 167.8),
        ];
        let r = row_to_cells(row);
        assert_eq!(r.cells.len(), 3, "名称 | 数量 | 単位 の 3 セル");
        assert_eq!(r.cells[0].text, "直接仮設工事");
        assert_eq!(r.cells[1].text, "1 0");
        assert!(
            r.cells[1].suspect_decimal,
            "数字 2 word 固まり = decimal 疑い"
        );
        assert_eq!(r.cells[2].text, "式");
        assert!(!r.cells[2].suspect_decimal);
    }

    #[test]
    fn kanji_words_join_without_suspect() {
        let row = vec![
            w("規", 298.0, 309.1, 86.4),
            w("格・寸", 320.0, 353.0, 86.4),
            w("法", 363.9, 375.0, 86.4),
        ];
        let r = row_to_cells(row);
        assert_eq!(r.cells.len(), 1);
        assert_eq!(r.cells[0].text, "規 格・寸 法");
        assert!(!r.cells[0].suspect_decimal);
    }

    #[test]
    fn single_number_not_suspect() {
        let row = vec![w("5,607,800", 642.5, 691.9, 167.8)];
        let r = row_to_cells(row);
        assert!(!r.cells[0].suspect_decimal, "単独の数字 word は疑いなし");
    }

    #[test]
    #[ignore]
    fn table_probe() {
        let path = std::env::var("GFP_DUMP_PDF").unwrap();
        let pg: usize = std::env::var("GFP_TABLE_PAGE").unwrap().parse().unwrap();
        let t = extract_table(Path::new(&path), pg, None).unwrap();
        eprintln!(
            "=== p{} size={:?} rows={} suspect={} ===",
            pg,
            t.page_size_pt,
            t.rows.len(),
            t.suspect_count
        );
        for r in t.rows.iter().take(20) {
            let line: Vec<String> = r
                .cells
                .iter()
                .map(|c| {
                    if c.suspect_decimal {
                        format!("⚠[{}]", c.text)
                    } else {
                        format!("[{}]", c.text)
                    }
                })
                .collect();
            eprintln!("y={:>6.1} {}", r.y, line.join(" "));
        }
    }

    #[test]
    fn rotated_page_words_use_display_space() {
        if Command::new("pdftotext").arg("-v").output().is_err() {
            eprintln!("pdftotext 不在のため skip");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();

        let rot90 = crate::test_fixture::write_rotated_fixture(tmp.path(), true);
        let all = extract_words(&rot90, 1, None).expect("全 word");
        assert_eq!(all.page_size_pt, (842.0, 595.0), "回転後の表示空間 (横)");
        assert_eq!(all.words.len(), 2);
        for w in &all.words {
            assert!(w.x1 <= 842.0 && w.y1 <= 595.0, "word は寸法の内側: {w:?}");
        }
        let tb = extract_words(&rot90, 1, Some(Region::title_block())).expect("右下");
        let texts: Vec<_> = tb.words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(texts, vec!["TITLE"], "右下のタイトル欄だけが残る");

        let rot0 = crate::test_fixture::write_rotated_fixture(tmp.path(), false);
        let all0 = extract_words(&rot0, 1, None).expect("全 word");
        assert_eq!(all0.page_size_pt, (595.0, 842.0));
    }

    #[test]
    fn extract_table_sample_pdf() {
        if Command::new("pdftotext").arg("-v").output().is_err() {
            eprintln!("pdftotext 不在のため skip");
            return;
        }
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../sample/fixtures/pdf/sample-drawing-ja.pdf");
        if !fixture.exists() {
            eprintln!("fixture 不在のため skip: {}", fixture.display());
            return;
        }

        let t = extract_table(&fixture, 1, None).expect("表抽出");
        assert!(
            t.page_size_pt.0 > 800.0,
            "A4 横のはず: {:?}",
            t.page_size_pt
        );
        assert!(!t.rows.is_empty(), "文字行が取れる: {} 行", t.rows.len());
    }
}
