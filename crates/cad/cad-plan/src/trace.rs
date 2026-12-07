//! 下図の取り込み: 既存図面 (PDF) の頁から線・文字・縮尺・壁候補を拾い、文書に入れる `underlay` と `sketch` を作る。
//!
//! - 座標は**表示の向き** (`/Rotate` 適用後、左下原点・y 上向きの pt) に揃える。pdf_oxide の抽出は回転前の
//!   MediaBox 座標、pdftoppm の描画は回転後なので、ここで写す ([`to_displayed`])。
//! - 縮尺は寸法の列から出す ([`scale_from_dimensions`]: 隣り合う寸法文字の間隔は 2 つの値の平均に当たる)。
//!   列が無ければ線と寸法文字の推定 (cad-pdf `detect_scale`)、どちらも無ければ `scale` を求める ([`parse_scale`])。
//! - 壁候補は平行線のペア (cad-pdf `detect_walls`)。短い候補は捨て、長い順に上限まで残す。
//! - 原点は候補の bbox の左下 (か、呼び手が渡した点) → 候補の座標は (0, 0) から始まり、Agent がそのまま通り芯に写せる。
//!   `underlay` には同じ変換 (mm-per-pt と原点) を書くので、描画の頁画像と候補線がずれない。
//! - 寸法文字 (poppler `pdftotext -bbox`) の中心を同じ mm に写して返す。チェーン (995 / 1,650 / 995 …) の
//!   各文字は区間の中点に置かれるので、通り芯と開口の位置がそこから exact に出る。候補線より確実な入力。
//! - 同一直線上で隙間の小さい候補は 1 本に繋ぐ ([`merge_collinear`])。開口で切れた断片は残る (隙間が大きい)。

use std::path::Path;

use cad_core::Point2D;
use cad_pdf::extract::{ExtractedLine, ExtractedPaths, ExtractedText};
use cad_pdf::table::extract_words;
use cad_pdf::{ScaleInfo, page_geometry};
use serde::Serialize;

use crate::model::{Mm, SketchLine};

/// 頁の中で見る範囲 (左上原点の比率 0〜1。積算 MCP の RenderRegion と同じ向き)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

#[derive(Debug, Clone)]
pub struct TraceOptions {
    /// mm/pt。None なら寸法文字から検出する ([`parse_scale`] が "1:100" から作る)
    pub scale: Option<f64>,
    /// 頁の中で見る範囲。None なら全頁
    pub region: Option<Region>,
    /// 文書の (0, 0) に当たる頁の点 (表示座標 pt、左下原点)。None なら候補の bbox の左下。
    /// 前回の `origin_pt` を寸法文字で補正して渡す (外壁の芯に合わせる) と、候補も文字もその原点基準になる
    pub origin_pt: Option<(f64, f64)>,
    /// これより短い候補は捨てる (mm)
    pub min_length_mm: f64,
    /// 候補の上限 (長い順に残す)
    pub max_lines: usize,
    /// 同一直線上の候補を繋ぐ隙間の上限 (mm)。0 なら繋がない
    pub merge_gap_mm: f64,
    /// 返す文字の上限 (数字が先、次にそれ以外)
    pub max_texts: usize,
    /// 文字を拾う範囲は `region` より少し広く取る (頁の寸法に対する比率)。寸法のチェーンは図の外にあるため
    pub text_margin: f64,
}

impl Default for TraceOptions {
    fn default() -> Self {
        Self {
            scale: None,
            region: None,
            origin_pt: None,
            min_length_mm: 300.0,
            max_lines: 400,
            merge_gap_mm: 300.0,
            max_texts: 300,
            text_margin: 0.12,
        }
    }
}

/// 頁の文字 1 つ (寸法文字や部屋名)。位置は文字の中心、文書の原点基準の mm
#[derive(Debug, Clone, Serialize)]
pub struct TraceText {
    pub x: f64,
    pub y: f64,
    pub text: String,
    /// 縦書き (縦の寸法文字)
    pub vertical: bool,
}

/// 頁の文字 1 つ (`pdftotext -bbox`)。位置は文字の中心、表示の向き・左下原点の pt
#[derive(Debug, Clone)]
pub struct PageWord {
    pub x: f64,
    pub y: f64,
    /// 縦書き (縦の寸法文字)
    pub vertical: bool,
    pub text: String,
}

/// 取り込みの数字 (Agent が縮尺や範囲を見直す材料)
#[derive(Debug, Clone, Serialize)]
pub struct TraceStats {
    /// 頁 (range の中) の線の本数
    pub lines_total: usize,
    pub texts_total: usize,
    /// 平行線ペアから見つけた壁候補 (短いものを捨てる前)
    pub walls_found: usize,
    /// sketch に入れた本数
    pub lines_kept: usize,
    /// 表示の向きでの頁の寸法 (pt)
    pub page_width_pt: f64,
    pub page_height_pt: f64,
    /// `/Rotate` (0 / 90 / 180 / 270)
    pub rotate: i32,
    /// 縮尺の決め方: "指定" (scale を渡した) / "寸法の列" ([`scale_from_dimensions`]) / "線と寸法文字の推定"
    pub scale_from: &'static str,
    /// 寸法の列から出した mm/pt と、そろった隣どうしの組の数 (scale を渡しても参考に出す)
    pub dims_mm_per_pt: Option<f64>,
    pub dims_pairs: usize,
    /// 線と寸法文字から推定した mm/pt (cad-pdf。参考に出す)
    pub detected_mm_per_pt: Option<f64>,
    /// 頁にある縮尺らしい文字 ("1/50" など)
    pub scale_texts: Vec<String>,
    /// 候補の広がり (幅, 高さ) mm
    pub bbox_mm: (f64, f64),
    /// 文字を読めなかったとき (pdftotext が無い等)。候補線は返す
    pub text_error: Option<String>,
}

/// 寸法の列 (チェーン)。並んだ寸法文字の各々が区間の中点にあるもの
#[derive(Debug, Clone, Serialize)]
pub struct DimChain {
    /// "x" (横に並ぶ列。刻みは x) か "y" (縦に並ぶ列。刻みは y)
    pub axis: &'static str,
    /// 列の位置 (横の列は y、縦の列は x。mm)
    pub at: f64,
    /// 寸法の値 (左から / 下から、mm)
    pub values: Vec<f64>,
    /// 刻み (値の数 + 1。mm、文書の原点基準)
    pub ticks: Vec<f64>,
    /// 文字の中心と、刻みから出した区間の中点のずれの最大 (mm)
    pub residual: f64,
}

/// 通り芯の候補 (寸法の列の外側の刻み)
#[derive(Debug, Clone, Serialize)]
pub struct GridCandidate {
    /// x の刻み (西から、mm)
    pub x: Vec<f64>,
    /// y の刻み (南から、mm)
    pub y: Vec<f64>,
    /// どの列から取ったか (`"北の列 (y=10,507): 1,820 / 1,820 / 1,820 / 2,730"`)
    pub from: Vec<String>,
    /// 文書に書くときの `grid { … }` (X1… / Y1…)
    pub kdl: String,
    /// 気づいたこと (外側の刻みが 0 から始まらない = 原点が通り芯からずれているかもしれない)
    pub notes: Vec<String>,
}

/// 取り込みの結果。`lines` の座標は候補の左下を (0, 0) とした mm
#[derive(Debug, Clone)]
pub struct Traced {
    pub page: u32,
    pub mm_per_pt: f64,
    /// 文書の (0, 0) に当たる頁の点 (表示座標 pt)
    pub origin_pt: (f64, f64),
    pub lines: Vec<SketchLine>,
    /// 頁の文字 (寸法文字が先)。文書には入れず、結果として Agent に返す
    pub texts: Vec<TraceText>,
    /// 寸法の列 (文字から組んだもの。外側は通り芯、内側は開口の端の刻みが多い)
    pub chains: Vec<DimChain>,
    /// 通り芯の候補 (列が無ければ None)。文書には入れない — 下図と見比べて Agent が書く
    pub grid: Option<GridCandidate>,
    pub stats: TraceStats,
}

#[derive(Debug, thiserror::Error)]
pub enum TraceError {
    #[error("頁番号は 1 始まり")]
    Page,
    #[error("PDF を読めない: {0}")]
    Pdf(String),
    #[error("頁 {page} に線が無い (範囲の外か、ラスタ画像の PDF)")]
    NoLines { page: u32 },
    #[error("縮尺が分からない。scale を指定する (例 \"1:100\"){hint}")]
    NoScale { hint: String },
}

/// 縮尺の文字 ("1:100" / "1/50" / "100" / "S=1:100"、全角も可) → mm/pt
pub fn parse_scale(s: &str) -> Result<f64, String> {
    let t: String = s
        .trim()
        .chars()
        .map(|c| match c {
            '：' => ':',
            '／' => '/',
            '＝' => '=',
            _ => c,
        })
        .collect();
    let t = t.trim();
    let t = t
        .strip_prefix("S=")
        .or_else(|| t.strip_prefix("s="))
        .unwrap_or(t)
        .trim();
    let num = |x: &str| -> Result<f64, String> {
        x.trim()
            .parse::<f64>()
            .map_err(|_| format!("縮尺 {s:?} を読めない。\"1:100\" か \"100\" の形"))
    };
    let denominator = match t.split_once([':', '/']) {
        Some((a, b)) => {
            let (a, b) = (num(a)?, num(b)?);
            if a <= 0.0 || b <= 0.0 {
                return Err(format!("縮尺 {s:?} は 0 より大きい数で"));
            }
            b / a
        }
        None => num(t)?,
    };
    if !(denominator > 0.0 && denominator.is_finite()) {
        return Err(format!("縮尺 {s:?} は 0 より大きい数で"));
    }
    Ok(denominator * 25.4 / 72.0)
}

/// 縮尺 (mm/pt) の表示 ("1:100"。割り切れなければ "1:99.6")
pub fn scale_label(mm_per_pt: f64) -> String {
    let d = mm_per_pt * 72.0 / 25.4;
    if (d - d.round()).abs() < 0.05 {
        format!("1:{:.0}", d.round())
    } else {
        format!("1:{d:.1}")
    }
}

/// 回転前の MediaBox 座標 (幅 `w`、高さ `h`) を、`/Rotate` 適用後の表示座標に写す (どちらも左下原点・y 上向き)
pub fn to_displayed((x, y): (f64, f64), w: f64, h: f64, rotate: i32) -> (f64, f64) {
    match rotate.rem_euclid(360) {
        90 => (y, w - x),
        180 => (w - x, h - y),
        270 => (h - y, x),
        _ => (x, y),
    }
}

/// PDF の頁 (1 始まり) から壁候補と下図の配置を起こす。
pub fn trace_pdf(pdf: &Path, page: u32, opts: &TraceOptions) -> Result<Traced, TraceError> {
    if page == 0 {
        return Err(TraceError::Page);
    }
    let geo = page_geometry(pdf, page as usize).map_err(|e| TraceError::Pdf(e.to_string()))?;
    let paths = cad_pdf::extract::extract_paths(pdf, page as usize - 1)
        .map_err(|e| TraceError::Pdf(e.to_string()))?;
    let (dw, dh) = geo.displayed_size_pt();
    let map = |p: Point2D| {
        let (x, y) = to_displayed((p.x, p.y), geo.width_pt, geo.height_pt, geo.rotate);
        Point2D::new(x, y)
    };
    let inside = |p: Point2D| match opts.region {
        None => true,
        Some(r) => {
            let (x0, x1) = (r.x0.min(r.x1) * dw, r.x0.max(r.x1) * dw);
            let (y_top, y_bottom) = ((1.0 - r.y0.min(r.y1)) * dh, (1.0 - r.y0.max(r.y1)) * dh);
            p.x >= x0 && p.x <= x1 && p.y >= y_bottom && p.y <= y_top
        }
    };
    let lines: Vec<ExtractedLine> = paths
        .lines
        .iter()
        .map(|l| ExtractedLine {
            start: map(l.start),
            end: map(l.end),
            linewidth: l.linewidth,
        })
        .filter(|l| inside(l.start) && inside(l.end))
        .collect();
    let texts: Vec<ExtractedText> = paths
        .texts
        .iter()
        .map(|t| ExtractedText {
            origin: map(t.origin),
            font_size: t.font_size,
            content: t.content.clone(),
        })
        .filter(|t| inside(t.origin))
        .collect();
    if lines.is_empty() {
        return Err(TraceError::NoLines { page });
    }
    let displayed = ExtractedPaths {
        lines,
        rectangles: Vec::new(),
        texts,
        page_width: dw,
        page_height: dh,
    };

    let scale_texts = scale_hints(&displayed.texts);
    let detected = cad_pdf::detect_scale(&displayed).ok().map(|s| s.mm_per_pt);
    // 文字 (poppler)。寸法の列は縮尺の一番の手がかり。読めなくても (pdftotext が無い等) 線の推定で進む
    let (words, text_error) = match page_words(pdf, page, opts, dh) {
        Ok(w) => (w, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    let dims = scale_from_dimensions(&words);
    // 縮尺: 渡された値 → 寸法の列 → 線と寸法文字の推定 (同じ値が等間隔に並ぶ前提。離れて並ぶ同じ値で外れる)
    let (mm_per_pt, scale_from) = match (opts.scale, dims, detected) {
        (Some(s), _, _) => (s, "指定"),
        (None, Some((s, _)), _) => (s, "寸法の列"),
        (None, None, Some(s)) => (snap_scale(s), "線と寸法文字の推定"),
        (None, None, None) => {
            let hint = if scale_texts.is_empty() {
                String::new()
            } else {
                format!("。頁にある縮尺らしい文字: {}", scale_texts.join(", "))
            };
            return Err(TraceError::NoScale { hint });
        }
    };

    // 壁候補 (mm、原点はまだ頁の左下)
    let probe = ScaleInfo {
        mm_per_pt,
        origin_pt: Point2D::new(0.0, 0.0),
    };
    let walls = cad_pdf::detect_walls(&displayed, &probe);
    let walls_found = walls.len();
    let segs: Vec<Seg> = walls
        .iter()
        .map(|w| Seg {
            a: (w.start.x, w.start.y),
            b: (w.end.x, w.end.y),
            t: w.thickness,
        })
        .collect();
    let segs = if opts.merge_gap_mm > 0.0 {
        merge_segments(segs, opts.merge_gap_mm, MERGE_OFFSET_MM)
    } else {
        segs
    };
    let mut kept: Vec<Seg> = segs
        .into_iter()
        .filter(|s| s.length() >= opts.min_length_mm)
        .collect();
    kept.sort_by(|p, q| q.length().total_cmp(&p.length()));
    kept.truncate(opts.max_lines);

    // 候補の広がりと、原点 = 呼び手の点 か 候補の bbox の左下 (候補が無ければ全線の左下)
    let mut bbox = BBox::default();
    if kept.is_empty() {
        for l in &displayed.lines {
            bbox.add(l.start.x * mm_per_pt, l.start.y * mm_per_pt);
            bbox.add(l.end.x * mm_per_pt, l.end.y * mm_per_pt);
        }
    } else {
        for s in &kept {
            bbox.add(s.a.0, s.a.1);
            bbox.add(s.b.0, s.b.1);
        }
    }
    let (min_x, min_y) = match opts.origin_pt {
        Some((x, y)) => (x * mm_per_pt, y * mm_per_pt),
        None => (bbox.min_x, bbox.min_y),
    };
    let mut lines: Vec<SketchLine> = kept
        .iter()
        .map(|s| {
            let (mut p, mut q) = (
                ((s.a.0 - min_x).round(), (s.a.1 - min_y).round()),
                ((s.b.0 - min_x).round(), (s.b.1 - min_y).round()),
            );
            if (p.1, p.0) > (q.1, q.0) {
                std::mem::swap(&mut p, &mut q);
            }
            SketchLine {
                x1: Mm(p.0),
                y1: Mm(p.1),
                x2: Mm(q.0),
                y2: Mm(q.1),
                thickness: Some(Mm(s.t.round())),
            }
        })
        .collect();
    lines.sort_by(|p, q| {
        (p.y1.0, p.x1.0, p.y2.0, p.x2.0)
            .partial_cmp(&(q.y1.0, q.x1.0, q.y2.0, q.x2.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let bbox_mm = if kept.is_empty() {
        (0.0, 0.0)
    } else {
        (bbox.max_x - bbox.min_x, bbox.max_y - bbox.min_y)
    };

    let texts = place_texts(&words, mm_per_pt, (min_x, min_y), opts.max_texts);
    let chains = dimension_chains(&texts, mm_per_pt);
    let grid = grid_candidate(&chains);

    Ok(Traced {
        page,
        mm_per_pt,
        origin_pt: (min_x / mm_per_pt, min_y / mm_per_pt),
        stats: TraceStats {
            lines_total: displayed.lines.len(),
            texts_total: displayed.texts.len(),
            walls_found,
            lines_kept: lines.len(),
            page_width_pt: dw,
            page_height_pt: dh,
            rotate: geo.rotate,
            scale_from,
            dims_mm_per_pt: dims.map(|d| d.0),
            dims_pairs: dims.map(|d| d.1).unwrap_or(0),
            detected_mm_per_pt: detected,
            scale_texts,
            bbox_mm,
            text_error,
        },
        lines,
        texts,
        chains,
        grid,
    })
}

/// 頁の文字を `pdftotext -bbox` で読む (中心、表示の向き・左下原点の pt)
fn page_words(
    pdf: &Path,
    page: u32,
    opts: &TraceOptions,
    displayed_height_pt: f64,
) -> Result<Vec<PageWord>, String> {
    // region は壁候補のために図枠を外す向きで絞られる。寸法のチェーンはその外側にあるので少し広げる
    let m = opts.text_margin.max(0.0);
    let region = opts.region.map(|r| cad_pdf::Region {
        x0: (r.x0.min(r.x1) - m).max(0.0),
        y0: (r.y0.min(r.y1) - m).max(0.0),
        x1: (r.x0.max(r.x1) + m).min(1.0),
        y1: (r.y0.max(r.y1) + m).min(1.0),
    });
    let layer = extract_words(pdf, page as usize, region).map_err(|e| e.to_string())?;
    Ok(layer
        .words
        .into_iter()
        .filter_map(|w| {
            let text = w.text.trim().to_string();
            if text.is_empty() {
                return None;
            }
            // bbox は表示の向き・左上原点 → 左下原点 y 上向きの pt
            let vertical = text.chars().count() >= 2 && (w.y1 - w.y0) > (w.x1 - w.x0);
            Some(PageWord {
                x: (w.x0 + w.x1) / 2.0,
                y: displayed_height_pt - (w.y0 + w.y1) / 2.0,
                vertical,
                text,
            })
        })
        .collect())
}

/// 頁の文字を文書の原点基準の mm に写す。数字 (寸法文字) が先、それぞれ上から下・左から右
fn place_texts(
    words: &[PageWord],
    mm_per_pt: f64,
    origin_mm: (f64, f64),
    max_texts: usize,
) -> Vec<TraceText> {
    let mut nums = Vec::new();
    let mut others = Vec::new();
    for w in words {
        let t = TraceText {
            x: (w.x * mm_per_pt - origin_mm.0).round(),
            y: (w.y * mm_per_pt - origin_mm.1).round(),
            vertical: w.vertical,
            text: w.text.clone(),
        };
        if looks_numeric(&t.text) {
            nums.push(t);
        } else {
            others.push(t);
        }
    }
    let by_place =
        |p: &TraceText, q: &TraceText| q.y.total_cmp(&p.y).then_with(|| p.x.total_cmp(&q.x));
    nums.sort_by(by_place);
    others.sort_by(by_place);
    let mut out = nums;
    out.extend(others);
    out.truncate(max_texts);
    out
}

/// 寸法の列から縮尺 (mm/pt) を出す。同じ行 (横書きは y、縦書きは x が 2 pt 以内でそろう) で隣り合う寸法文字の
/// 中心の間隔は、2 つの値の平均に当たる (各文字は区間の中点)。隣どうしの比を集め、一番多くの組がそろう値
/// (±1.5%) の平均を標準の縮尺に寄せて返す (そろった組の数つき)。3 組に満たなければ None (推測しない)。
///
/// 同じ値が等間隔に並ぶことを前提にしないので、窓の 1,650 が離れて並ぶ図 (青葉邸 2F) でも外れない。
pub fn scale_from_dimensions(words: &[PageWord]) -> Option<(f64, usize)> {
    const ROW_TOL_PT: f64 = 2.0;
    const AGREE: f64 = 0.015;
    let mut ratios: Vec<f64> = Vec::new();
    for vertical in [false, true] {
        // (行の位置, 並びの位置, 値)
        let mut items: Vec<(f64, f64, f64)> = words
            .iter()
            .filter(|w| w.vertical == vertical)
            .filter_map(|w| {
                let v = dim_value(&w.text)?;
                Some(if vertical {
                    (w.x, w.y, v)
                } else {
                    (w.y, w.x, v)
                })
            })
            .collect();
        items.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let mut rows: Vec<Vec<(f64, f64, f64)>> = Vec::new();
        for it in items {
            match rows.last_mut() {
                Some(row) if (it.0 - row[row.len() - 1].0).abs() <= ROW_TOL_PT => row.push(it),
                _ => rows.push(vec![it]),
            }
        }
        for mut row in rows {
            row.sort_by(|a, b| a.1.total_cmp(&b.1));
            for pair in row.windows(2) {
                let gap = pair[1].1 - pair[0].1;
                if gap > 1.0 {
                    ratios.push((pair[0].2 + pair[1].2) / 2.0 / gap);
                }
            }
        }
    }
    let (mean, votes) = ratios
        .iter()
        .map(|&r| {
            let near: Vec<f64> = ratios
                .iter()
                .copied()
                .filter(|x| (x / r - 1.0).abs() <= AGREE)
                .collect();
            (near.iter().sum::<f64>() / near.len() as f64, near.len())
        })
        .max_by(|a, b| a.1.cmp(&b.1))?;
    (votes >= 3).then(|| (snap_scale(mean), votes))
}

/// 標準の縮尺 (1:50、1:100 …) に 0.5% 以内なら、その縮尺ちょうどに寄せる (文字の位置は ±1 pt ほどしか分からない)
fn snap_scale(mm_per_pt: f64) -> f64 {
    const DENOMINATORS: [f64; 20] = [
        1.0, 2.0, 5.0, 10.0, 20.0, 25.0, 30.0, 40.0, 50.0, 60.0, 75.0, 100.0, 150.0, 200.0, 250.0,
        300.0, 400.0, 500.0, 600.0, 1000.0,
    ];
    DENOMINATORS
        .iter()
        .map(|d| d * 25.4 / 72.0)
        .find(|v| ((mm_per_pt - v) / v).abs() < 0.005)
        .unwrap_or(mm_per_pt)
}

/// 寸法文字の値 (`"1,650"` / `"337.5"` / `"１８２０"` → mm)
fn dim_value(s: &str) -> Option<f64> {
    let ascii: String = s
        .chars()
        .filter(|c| !matches!(c, ',' | '，'))
        .map(|c| match c {
            '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
            '．' => '.',
            c => c,
        })
        .collect();
    let v: f64 = ascii.parse().ok()?;
    (10.0..=100_000.0).contains(&v).then_some(v)
}

/// 頁の寸法文字から寸法の列 (チェーン) を組む。
///
/// 同じ行 (横書きは y、縦書きは x がそろう) の数字を並べ、となりどうしの中心の間隔が 2 つの値の平均に合う
/// (各文字が区間の中点にある) 間をつなぐ。2 つ以上つながったものが列。刻みは値の累計で、原点は文字の中心と
/// 区間の中点のずれの平均で決め (1 つの文字の位置に頼らない)、5 mm 単位に丸める。
pub fn dimension_chains(texts: &[TraceText], mm_per_pt: f64) -> Vec<DimChain> {
    // 同じ行の幅と、中点のずれの許容 (頁の上の pt を mm に)
    let row_tol = 2.0 * mm_per_pt;
    let mid_tol = 2.5 * mm_per_pt;
    let mut out = Vec::new();
    for (axis, vertical) in [("x", false), ("y", true)] {
        // (列の位置, 並びの位置, 値)
        let mut items: Vec<(f64, f64, f64)> = texts
            .iter()
            .filter(|t| t.vertical == vertical)
            .filter_map(|t| {
                let v = dim_value(&t.text)?;
                Some(if vertical {
                    (t.x, t.y, v)
                } else {
                    (t.y, t.x, v)
                })
            })
            .collect();
        items.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        // 行に分ける (列の位置が row_tol 以内で続くもの)
        let mut rows: Vec<Vec<(f64, f64, f64)>> = Vec::new();
        for it in items {
            match rows.last_mut() {
                Some(row) if (it.0 - row[row.len() - 1].0).abs() <= row_tol => row.push(it),
                _ => rows.push(vec![it]),
            }
        }
        for mut row in rows {
            row.sort_by(|a, b| a.1.total_cmp(&b.1));
            let mut run: Vec<(f64, f64, f64)> = Vec::new();
            let mut flush = |run: &mut Vec<(f64, f64, f64)>| {
                if run.len() >= 2 {
                    out.push(chain_of(axis, run));
                }
                run.clear();
            };
            for it in row {
                if let Some(prev) = run.last() {
                    let gap = it.1 - prev.1;
                    let expected = (prev.2 + it.2) / 2.0;
                    if (gap - expected).abs() > mid_tol.max(0.02 * expected) {
                        flush(&mut run);
                    }
                }
                run.push(it);
            }
            flush(&mut run);
        }
    }
    out
}

/// つながった文字の並び → 列 (刻みと、原点の合わせ)
fn chain_of(axis: &'static str, run: &[(f64, f64, f64)]) -> DimChain {
    let values: Vec<f64> = run.iter().map(|r| r.2).collect();
    let mut rel = vec![0.0];
    for v in &values {
        rel.push(rel[rel.len() - 1] + v);
    }
    let mids: Vec<f64> = (0..values.len())
        .map(|i| (rel[i] + rel[i + 1]) / 2.0)
        .collect();
    // 原点のずれは 5 mm 単位に丸める (文字の位置は ±2 mm 程度しか分からない。値の累計は exact)
    let offset = run.iter().zip(&mids).map(|(r, m)| r.1 - m).sum::<f64>() / run.len() as f64;
    let offset = (offset / 5.0).round() * 5.0;
    let residual = run
        .iter()
        .zip(&mids)
        .map(|(r, m)| (r.1 - m - offset).abs())
        .fold(0.0, f64::max);
    let at = run.iter().map(|r| r.0).sum::<f64>() / run.len() as f64;
    DimChain {
        axis,
        at: (at * 10.0).round() / 10.0,
        values,
        ticks: rel
            .iter()
            .map(|t| ((t + offset) * 10.0).round() / 10.0)
            .collect(),
        residual: (residual * 10.0).round() / 10.0,
    }
}

/// 寸法の列の外側 (北と南の横の列、西と東の縦の列) の刻みを通り芯の候補にする。
///
/// 外側ほど通り芯・全体の寸法で、内側は開口の端の刻みが多い (日本の平面図の書き方)。列の広がりが一番広い列の
/// 半分に満たない列 (図枠・表の数字のまとまり) は外側とみなさない。近い刻み (5 mm 以内) は 1 本にする。
pub fn grid_candidate(chains: &[DimChain]) -> Option<GridCandidate> {
    let mut from = Vec::new();
    let mut pick = |axis: &str, sides: [&str; 2]| -> Vec<f64> {
        let on: Vec<&DimChain> = chains.iter().filter(|c| c.axis == axis).collect();
        let span = |c: &DimChain| c.ticks[c.ticks.len() - 1] - c.ticks[0];
        let widest = on.iter().map(|c| span(c)).fold(0.0, f64::max);
        let wide: Vec<&DimChain> = on.into_iter().filter(|c| span(c) >= widest * 0.5).collect();
        let low = wide.iter().min_by(|a, b| a.at.total_cmp(&b.at));
        let high = wide.iter().max_by(|a, b| a.at.total_cmp(&b.at));
        let mut ticks = Vec::new();
        let mut used: Vec<&DimChain> = Vec::new();
        for (side, c) in [(sides[0], low), (sides[1], high)] {
            let Some(c) = c else { continue };
            // 列が 1 つだけなら両側が同じ列
            if used.iter().any(|u| std::ptr::eq(*u, *c)) {
                continue;
            }
            used.push(c);
            from.push(format!(
                "{side}の列 ({}={}): {}",
                if axis == "x" { "y" } else { "x" },
                crate::elev::mm(c.at.round()),
                chain_label(c)
            ));
            ticks.extend(c.ticks.iter().copied());
        }
        merge_ticks(ticks)
    };
    let x = pick("x", ["南", "北"]);
    let y = pick("y", ["西", "東"]);
    if x.is_empty() && y.is_empty() {
        return None;
    }
    // 外側の列の最初の刻みが 0 の近くで 0 でない → 原点 (0,0) が通り芯からずれているかもしれない。
    // 大きく離れている → 原点 (候補の左下) が建物の外。頁のほかの図や図枠の線が候補に入っている
    let mut notes = Vec::new();
    for (ticks, axis, side) in [(&x, "x", "西"), (&y, "y", "南")] {
        let Some(&first) = ticks.first() else {
            continue;
        };
        if first != 0.0 && first.abs() < 1000.0 {
            notes.push(format!(
                "{axis} の最初の刻みが {} mm — 原点が{side}の通り芯から {} mm ずれているかもしれない (下図で確かめ、origin を補正して plan_trace をやり直す)",
                crate::elev::mm(first),
                crate::elev::mm(first.abs())
            ));
        } else if first.abs() >= 1000.0 {
            notes.push(format!(
                "{axis} の最初の刻みが {} mm — 原点 (候補の線の左下) が建物から離れている。頁のほかの図や図枠の線が候補に入っているかもしれない (下図を見て region で平面図に絞るか、origin を渡して plan_trace をやり直す)",
                crate::elev::mm(first)
            ));
        }
    }
    let mut kdl = String::from("grid {\n");
    for (i, v) in x.iter().enumerate() {
        kdl.push_str(&format!("    x \"X{}\" {v}\n", i + 1));
    }
    for (i, v) in y.iter().enumerate() {
        kdl.push_str(&format!("    y \"Y{}\" {v}\n", i + 1));
    }
    kdl.push_str("}\n");
    Some(GridCandidate {
        x,
        y,
        from,
        kdl,
        notes,
    })
}

/// 列の値の並び (`"1,820 / 1,820 / 2,730"`)
fn chain_label(c: &DimChain) -> String {
    c.values
        .iter()
        .map(|v| crate::elev::mm(*v))
        .collect::<Vec<_>>()
        .join(" / ")
}

/// 刻みを並べ、5 mm 以内は平均して 1 本に。mm の整数に丸める
fn merge_ticks(mut ticks: Vec<f64>) -> Vec<f64> {
    ticks.sort_by(f64::total_cmp);
    let mut groups: Vec<Vec<f64>> = Vec::new();
    for t in ticks {
        match groups.last_mut() {
            Some(g) if t - g[g.len() - 1] <= 5.0 => g.push(t),
            _ => groups.push(vec![t]),
        }
    }
    groups
        .iter()
        .map(|g| (g.iter().sum::<f64>() / g.len() as f64).round() + 0.0)
        .collect()
}

/// 寸法文字らしい ("1,650" / "910" / "１８２０")
fn looks_numeric(s: &str) -> bool {
    let mut digits = 0;
    for c in s.chars() {
        match c {
            '0'..='9' | '０'..='９' => digits += 1,
            ',' | '.' | '，' => {}
            _ => return false,
        }
    }
    digits > 0
}

/// 候補 1 本 (mm、頁の左下原点)
#[derive(Debug, Clone, Copy)]
struct Seg {
    a: (f64, f64),
    b: (f64, f64),
    t: f64,
}

/// 同一直線とみなす、線からのずれ (mm)
const MERGE_OFFSET_MM: f64 = 30.0;

impl Seg {
    fn length(&self) -> f64 {
        ((self.a.0 - self.b.0).powi(2) + (self.a.1 - self.b.1).powi(2)).sqrt()
    }
    fn dir(&self) -> (f64, f64) {
        let n = self.length();
        if n < 1e-9 {
            (1.0, 0.0)
        } else {
            ((self.b.0 - self.a.0) / n, (self.b.1 - self.a.1) / n)
        }
    }
    /// 自分の直線上での位置 (a を 0 とする)
    fn param(&self, p: (f64, f64)) -> f64 {
        let u = self.dir();
        (p.0 - self.a.0) * u.0 + (p.1 - self.a.1) * u.1
    }
    /// 自分の直線からの距離
    fn offset(&self, p: (f64, f64)) -> f64 {
        let u = self.dir();
        ((p.0 - self.a.0) * u.1 - (p.1 - self.a.1) * u.0).abs()
    }
}

/// 同一直線上 (平行で、ずれが `offset_mm` 以内) で隙間が `gap_mm` 以内の候補を 1 本に繋ぐ。
/// 繋いだ線は長い方の直線に乗せ、厚さも長い方のもの。
fn merge_segments(mut segs: Vec<Seg>, gap_mm: f64, offset_mm: f64) -> Vec<Seg> {
    let parallel = |p: &Seg, q: &Seg| {
        let (u, v) = (p.dir(), q.dir());
        (u.0 * v.1 - u.1 * v.0).abs() < 0.0175 // 1° 以内
    };
    loop {
        let mut merged_any = false;
        let mut i = 0;
        while i < segs.len() {
            let mut j = i + 1;
            while j < segs.len() {
                let (p, q) = (segs[i], segs[j]);
                // 長い方の直線を軸にする
                let (base, other) = if p.length() >= q.length() {
                    (p, q)
                } else {
                    (q, p)
                };
                let on_line = parallel(&base, &other)
                    && base.offset(other.a) <= offset_mm
                    && base.offset(other.b) <= offset_mm;
                if on_line {
                    let (b0, b1) = (0.0, base.length());
                    let (mut o0, mut o1) = (base.param(other.a), base.param(other.b));
                    if o0 > o1 {
                        std::mem::swap(&mut o0, &mut o1);
                    }
                    let gap = (o0 - b1).max(b0 - o1).max(0.0);
                    if gap <= gap_mm {
                        let (lo, hi) = (b0.min(o0), b1.max(o1));
                        let u = base.dir();
                        let merged = Seg {
                            a: (base.a.0 + u.0 * lo, base.a.1 + u.1 * lo),
                            b: (base.a.0 + u.0 * hi, base.a.1 + u.1 * hi),
                            t: base.t,
                        };
                        segs[i] = merged;
                        segs.remove(j);
                        merged_any = true;
                        continue;
                    }
                }
                j += 1;
            }
            i += 1;
        }
        if !merged_any {
            return segs;
        }
    }
}

/// 同一直線上で隙間が `gap_mm` 以内の候補線を 1 本に繋ぐ (mm)。[`trace_pdf`] が候補に当てるのと同じ規則。
pub fn merge_collinear(lines: Vec<SketchLine>, gap_mm: f64) -> Vec<SketchLine> {
    let segs: Vec<Seg> = lines
        .iter()
        .map(|l| Seg {
            a: (l.x1.0, l.y1.0),
            b: (l.x2.0, l.y2.0),
            t: l.thickness.map(|t| t.0).unwrap_or(0.0),
        })
        .collect();
    let had_thickness: Vec<bool> = lines.iter().map(|l| l.thickness.is_some()).collect();
    let any_thickness = had_thickness.iter().any(|b| *b);
    merge_segments(segs, gap_mm, MERGE_OFFSET_MM)
        .into_iter()
        .map(|s| SketchLine {
            x1: Mm(s.a.0),
            y1: Mm(s.a.1),
            x2: Mm(s.b.0),
            y2: Mm(s.b.1),
            thickness: any_thickness.then_some(Mm(s.t)),
        })
        .collect()
}

#[derive(Debug)]
struct BBox {
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
}

impl Default for BBox {
    fn default() -> Self {
        Self {
            min_x: f64::INFINITY,
            min_y: f64::INFINITY,
            max_x: f64::NEG_INFINITY,
            max_y: f64::NEG_INFINITY,
        }
    }
}

impl BBox {
    fn add(&mut self, x: f64, y: f64) {
        self.min_x = self.min_x.min(x);
        self.min_y = self.min_y.min(y);
        self.max_x = self.max_x.max(x);
        self.max_y = self.max_y.max(y);
    }
}

/// 頁の文字から縮尺らしいもの ("1/50"、"1:100") を拾う (重複なし、8 つまで)
fn scale_hints(texts: &[ExtractedText]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in texts {
        let norm: String = t
            .content
            .chars()
            .map(|c| match c {
                '：' => ':',
                '／' => '/',
                '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
                _ => c,
            })
            .collect();
        let bytes = norm.as_bytes();
        let mut i = 0;
        while i + 2 < bytes.len() {
            if bytes[i] == b'1'
                && (bytes[i + 1] == b':' || bytes[i + 1] == b'/')
                && bytes[i + 2].is_ascii_digit()
                && (i == 0 || !bytes[i - 1].is_ascii_digit())
            {
                let mut j = i + 2;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                let hit = &norm[i..j];
                if !out.iter().any(|s| s == hit) && out.len() < 8 {
                    out.push(hit.to_string());
                }
                i = j;
            } else {
                i += 1;
            }
        }
    }
    out
}

/// 文書に入れる `underlay` + `sketch` のテキスト (字下げ無し。[`crate::insert_trace`] が階に入れる)
pub fn format_block(pdf_rel: &str, traced: &Traced) -> String {
    use std::fmt::Write as _;
    let pdf = kdl_quote(pdf_rel);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "underlay {pdf} page={} mm-per-pt={:.4} origin-x={:.2} origin-y={:.2}",
        traced.page, traced.mm_per_pt, traced.origin_pt.0, traced.origin_pt.1
    );
    let _ = writeln!(out, "sketch source={pdf} page={} {{", traced.page);
    if traced.lines.is_empty() {
        let _ = writeln!(
            out,
            "    // 壁候補なし (線は {} 本)。scale か region を見直すか、下図を見て手で書く",
            traced.stats.lines_total
        );
    }
    for l in &traced.lines {
        let _ = write!(
            out,
            "    line x1={:.0} y1={:.0} x2={:.0} y2={:.0}",
            l.x1.0, l.y1.0, l.x2.0, l.y2.0
        );
        if let Some(t) = l.thickness {
            let _ = write!(out, " thickness={:.0}", t.0);
        }
        out.push('\n');
    }
    out.push('}');
    out
}

/// KDL の引用文字列 (`\` と `"` をエスケープ)
fn kdl_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}
