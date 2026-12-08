use std::path::Path;

use cad_core::Point2D;
use cad_pdf::extract::{ExtractedLine, ExtractedPaths, ExtractedText};
use cad_pdf::table::extract_words;
use cad_pdf::{ScaleInfo, page_geometry};
use serde::Serialize;

use crate::model::{Mm, SketchLine};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

#[derive(Debug, Clone)]
pub struct TraceOptions {
    pub scale: Option<f64>,
    pub region: Option<Region>,
    pub origin_pt: Option<(f64, f64)>,
    pub min_length_mm: f64,
    pub max_lines: usize,
    pub merge_gap_mm: f64,
    pub max_texts: usize,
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

#[derive(Debug, Clone, Serialize)]
pub struct TraceText {
    pub x: f64,
    pub y: f64,
    pub text: String,
    pub vertical: bool,
}

#[derive(Debug, Clone)]
pub struct PageWord {
    pub x: f64,
    pub y: f64,
    pub vertical: bool,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TraceStats {
    pub lines_total: usize,
    pub texts_total: usize,
    pub walls_found: usize,
    pub lines_kept: usize,
    pub page_width_pt: f64,
    pub page_height_pt: f64,
    pub rotate: i32,
    pub scale_from: &'static str,
    pub dims_mm_per_pt: Option<f64>,
    pub dims_pairs: usize,
    pub detected_mm_per_pt: Option<f64>,
    pub scale_texts: Vec<String>,
    pub bbox_mm: (f64, f64),
    pub text_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DimChain {
    pub axis: &'static str,
    pub at: f64,
    pub values: Vec<f64>,
    pub ticks: Vec<f64>,
    pub residual: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct GridCandidate {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub from: Vec<String>,
    pub kdl: String,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Traced {
    pub page: u32,
    pub mm_per_pt: f64,
    pub origin_pt: (f64, f64),
    pub lines: Vec<SketchLine>,
    pub texts: Vec<TraceText>,
    pub chains: Vec<DimChain>,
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
    let (words, text_error) = match page_words(pdf, page, opts, dh) {
        Ok(w) => (w, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    let dims = scale_from_dimensions(&words);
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

fn page_words(
    pdf: &Path,
    page: u32,
    opts: &TraceOptions,
    displayed_height_pt: f64,
) -> Result<Vec<PageWord>, String> {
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

pub fn scale_from_dimensions(words: &[PageWord]) -> Option<(f64, usize)> {
    const ROW_TOL_PT: f64 = 2.0;
    const AGREE: f64 = 0.015;
    let mut ratios: Vec<f64> = Vec::new();
    for vertical in [false, true] {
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

pub fn dimension_chains(texts: &[TraceText], mm_per_pt: f64) -> Vec<DimChain> {
    let row_tol = 2.0 * mm_per_pt;
    let mid_tol = 2.5 * mm_per_pt;
    let mut out = Vec::new();
    for (axis, vertical) in [("x", false), ("y", true)] {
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

fn chain_of(axis: &'static str, run: &[(f64, f64, f64)]) -> DimChain {
    let values: Vec<f64> = run.iter().map(|r| r.2).collect();
    let mut rel = vec![0.0];
    for v in &values {
        rel.push(rel[rel.len() - 1] + v);
    }
    let mids: Vec<f64> = (0..values.len())
        .map(|i| (rel[i] + rel[i + 1]) / 2.0)
        .collect();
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

fn chain_label(c: &DimChain) -> String {
    c.values
        .iter()
        .map(|v| crate::elev::mm(*v))
        .collect::<Vec<_>>()
        .join(" / ")
}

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

#[derive(Debug, Clone, Copy)]
struct Seg {
    a: (f64, f64),
    b: (f64, f64),
    t: f64,
}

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
    fn param(&self, p: (f64, f64)) -> f64 {
        let u = self.dir();
        (p.0 - self.a.0) * u.0 + (p.1 - self.a.1) * u.1
    }
    fn offset(&self, p: (f64, f64)) -> f64 {
        let u = self.dir();
        ((p.0 - self.a.0) * u.1 - (p.1 - self.a.1) * u.0).abs()
    }
}

fn merge_segments(mut segs: Vec<Seg>, gap_mm: f64, offset_mm: f64) -> Vec<Seg> {
    let parallel = |p: &Seg, q: &Seg| {
        let (u, v) = (p.dir(), q.dir());
        (u.0 * v.1 - u.1 * v.0).abs() < 0.0175
    };
    loop {
        let mut merged_any = false;
        let mut i = 0;
        while i < segs.len() {
            let mut j = i + 1;
            while j < segs.len() {
                let (p, q) = (segs[i], segs[j]);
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
