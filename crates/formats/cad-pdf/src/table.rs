//! 表の構造化抽出 — 図面集リーダー層 第二スライス (ExtractTable)。
//!
//! ## 位置づけ (2026-07-13)
//!
//! 内訳書・建具表・部材リストなど「表」を text run + 座標から行×セルに再構成する。
//! 実案件 (参考内訳書・sample-retail 見積) の検証で分かった事実に基づく設計:
//!
//! - `pdftotext -layout` は列を割る (「1.0」→「1 0」)。**小数点グリフは text 層に存在しない**
//!   (「1」と「0」が別 word で、間の「.」は描画されるだけで抽出不能)。よって座標で
//!   セルに固め直しても「10」か「1.0」かは決定論では決まらない
//! - → 数字のみの複数 word が 1 セルに固まったものは `suspect_decimal` を立て、
//!   **数値の確定は RenderRegion (render + vision) に委ねる**。セル bbox を比率 Region に
//!   変換できる形で返し、そのまま RenderRegion に渡して目視確認できるようにする
//! - 埋込 CID フォントの CAD 図面 (複数表混在型) は pdftotext でも decode 不能 → 表ごと
//!   render + vision へフォールバック (この関数の守備範囲外、skill が判断する)
//!
//! ## 2 層設計 (証拠 vs 解釈)
//!
//! この関数は**証拠層**: 行×セルの構造・各セルの text と bbox・decimal 疑いフラグまで。
//! 列の意味づけ (「これは数量列」) や数値の確定は解釈層 (skill / 積算士の Claude) が担う。
//!
//! ## テキスト源 = poppler (pdftotext -bbox)
//!
//! render.rs と同じ poppler 系で統一 (実行時依存は poppler-utils 一つ)。pdf_oxide の
//! extract_words は複数表混在型で文字化けするため使わない。
//!
//! ## ページ寸法は /Rotate 適用後 (2026-09-02、工場意匠図で実測)
//!
//! `pdftotext -bbox` の `<page width height>` は **MediaBox のまま** (/Rotate 非適用) だが、
//! word 座標は **回転後の表示空間** で返る。CAD 出力の A3 横図面は「MediaBox 縦 + /Rotate 90」
//! が普通で、右下タイトル欄の word が `x > width` に出て領域 filter に全落ちしていた
//! (IndexSheets が全ページ needs_vision)。寸法は render.rs と同じ pdfinfo の実効寸法
//! ([`crate::render::effective_page_size_pt`]) に揃える。`page_size_pt` は常に word 座標系と一致する。

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use crate::error::{PdfError, Result};
use crate::render::Region;

/// 表セル。text は構成 word を空白結合したもの。bbox は pt (左上原点、pdftotext -bbox 準拠)。
#[derive(Debug, Clone, Serialize)]
pub struct TableCell {
    /// セル内テキスト (word を半角空白で結合)
    pub text: String,
    /// bbox 左端 (pt)
    pub x0: f64,
    /// bbox 上端 (pt)
    pub y0: f64,
    /// bbox 右端 (pt)
    pub x1: f64,
    /// bbox 下端 (pt)
    pub y1: f64,
    /// 数字 word が複数固まったセル。小数点グリフは text 層に無いため
    /// 「1 0」が 10 か 1.0 か決定論では決まらない — RenderRegion で目視確認すること
    pub suspect_decimal: bool,
}

/// 表の 1 行 (y でクラスタした word 群を x ギャップでセルに分けたもの)。
#[derive(Debug, Clone, Serialize)]
pub struct TableRow {
    /// 行の代表 y (構成 word の y0 最小値, pt)
    pub y: f64,
    pub cells: Vec<TableCell>,
}

/// 表抽出の結果。page_size_pt を添えるのは、セル bbox → ページ比率 Region への変換
/// (= RenderRegion での目視確認) を呼び出し側で完結させるため。
#[derive(Debug, Clone, Serialize)]
pub struct TableExtract {
    /// ページ寸法 (幅, 高さ) pt — /Rotate 適用後の表示空間 (word 座標と同じ系)
    pub page_size_pt: (f64, f64),
    pub rows: Vec<TableRow>,
    /// suspect_decimal セルの総数 (呼び出し側が「目視確認が要る」と即断できるように)
    pub suspect_count: usize,
}

/// 座標付き word (pdftotext -bbox の 1 語)。行×セルに固める前の生の text 層。
/// bbox は pt (左上原点)。タイトル欄のラベルアンカリング (IndexSheets) 等に使う。
#[derive(Debug, Clone, Serialize)]
pub struct TextWord {
    pub text: String,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

/// [`extract_words`] の結果。ページ寸法 (pt) と word 群。
#[derive(Debug, Clone, Serialize)]
pub struct WordLayer {
    /// ページ寸法 (幅, 高さ) pt — /Rotate 適用後の表示空間 (word 座標と同じ系)
    pub page_size_pt: (f64, f64),
    pub words: Vec<TextWord>,
}

/// pdftotext -bbox が返す word。内部表現。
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
/// 数字 word (桁区切りカンマ含む)。suspect_decimal 判定に使う
static NUMERIC_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9][0-9,]*$").unwrap());

/// PDF の 1 ページ (領域) を表として構造化する。
///
/// - `page` は **1 始まり**
/// - `region` 省略時は全ページ。指定時はページ比率 0–1・左上原点 (render.rs と同じ座標系)
///
/// `pdftotext -bbox` (poppler) を子プロセスで呼ぶ。text 層が decode 不能な PDF
/// (埋込 CID の CAD 図面等) では word が化ける/空になる — その場合は空行が返るので、
/// 呼び出し側は RenderRegion (render + vision) にフォールバックすること。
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

/// PDF の 1 ページ (領域) の word を座標付きでそのまま返す (行×セルに固めない生の text 層)。
///
/// タイトル欄のようなラベル付きミニ帳票は、行クラスタリングするとラベルと値が別行に
/// 割れて空間関係が失われる。IndexSheets はこの word 層でラベルアンカリングするために使う。
/// pdftotext -bbox 由来なので座標系は左上原点・pt。`page` は **1 始まり**。
/// text 層が decode 不能な PDF では word が空になる (呼び出し側で needs_vision 判定)。
pub fn extract_words(pdf_path: &Path, page: usize, region: Option<Region>) -> Result<WordLayer> {
    extract_words_impl(pdf_path, page, region, PageSize::Read)
}

/// IndexSheetsが一括取得した表示寸法を使う。Noneはbboxへ倒し、pdfinfoを再実行しない。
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

/// pdftotext -bbox を呼び、ページ寸法 (pt) と word 群を返す共通処理。
/// [`extract_table`] (行×セルに固める) と [`extract_words`] (word 層をそのまま返す) の土台。
/// `region` 指定時は word の中心点で filter する (比率 → pt、左上原点)。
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
    // `<page>` の寸法は /Rotate 非適用。word 座標は回転後なので、寸法も回転後 (pdfinfo の
    // 実効寸法) に揃える。pdfinfo が読めないときだけ bbox の値へ倒す (回転ページでは領域が
    // ずれるが、全ページ抽出は成立する)。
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

    // 領域指定があれば word の中心点で filter (比率 → pt)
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

/// pdftotext -bbox の実体参照を戻す (&amp; 等。word 内に現れうる最小集合)。
fn unescape_xml(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// word を y 帯で行にクラスタする。y0 が近い (word 高さの半分以内) word は同じ行。
/// 表の行は y が揃っている (実データで同一行は yMin が一致) ため単純な帯分けで足りる。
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
    // 行内は x 順に
    for row in &mut rows {
        row.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    }
    rows
}

/// 行内の word を x ギャップでセルに分ける。
///
/// 実データ (工場案件/sample-retail 内訳書) の観測: セル内 word 間ギャップ ≤ 文字高さ程度
/// (漢字 ~11pt)、セル間ギャップはその 2 倍超 (~24pt+)。閾値 = 文字高さ × 1.2。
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
            // 数字 word が 2 個以上固まったセル = 小数点が text 層から落ちている疑い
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
            w("B", 30.0, 40.0, 100.2), // 同じ行 (y 差 < 高さ半分)
            w("C", 10.0, 20.0, 126.0), // 次の行
        ]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].len(), 2);
    }

    #[test]
    fn cells_split_by_x_gap() {
        // 実データ形: 「直接仮設工事」(1 word) | gap 28pt | 「1」「0」(5pt gap) | gap 28pt | 「式」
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
        // 「規」「格・寸」「法」は ~11pt gap で 1 セル、数字でないので suspect false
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

    // 一時 probe: GFP_DUMP_PDF=<path> GFP_TABLE_PAGE=<1始まり> cargo test -p cad-pdf table_probe -- --ignored --nocapture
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

    /// /Rotate 90 のページでも `page_size_pt` と領域 filter が word 座標系 (表示空間) に揃う。
    ///
    /// 修正前は `<page>` の 595×842 を使っていたため、右下タイトル欄 (x≈700) が x 上限 595 で
    /// 落ち、IndexSheets が全ページ needs_vision になった (工場意匠図、2026-09-02)。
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

        // 対照: 回転なしは従来どおり (縦 595×842)。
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
