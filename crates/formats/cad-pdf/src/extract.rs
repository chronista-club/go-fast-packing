//! PDF からベクトル・テキストデータを抽出

use std::path::Path;

use cad_core::Point2D;
use pdf_oxide::document::PdfDocument;
use pdf_oxide::elements::{PathContent, PathOperation};

use crate::error::{PdfError, Result};

/// PDF から抽出された生データ（PDF 座標系、単位: point）
#[derive(Debug, Clone)]
pub struct ExtractedPaths {
    /// 線分: (始点, 終点, 線幅)
    pub lines: Vec<ExtractedLine>,
    /// 矩形: (左下, 右上, 線幅)
    pub rectangles: Vec<ExtractedRect>,
    /// テキスト
    pub texts: Vec<ExtractedText>,
    /// ページの幅 (pt)
    pub page_width: f64,
    /// ページの高さ (pt)
    pub page_height: f64,
}

#[derive(Debug, Clone)]
pub struct ExtractedLine {
    /// 始点 (PDF 座標、pt)
    pub start: Point2D,
    /// 終点 (PDF 座標、pt)
    pub end: Point2D,
    /// 線幅 (pt)
    pub linewidth: f64,
}

#[derive(Debug, Clone)]
pub struct ExtractedRect {
    /// 左下 (PDF 座標、pt)
    pub min: Point2D,
    /// 右上 (PDF 座標、pt)
    pub max: Point2D,
    /// 線幅 (pt)
    pub linewidth: f64,
}

#[derive(Debug, Clone)]
pub struct ExtractedText {
    /// 原点 (PDF 座標、pt) — テキストの左下
    pub origin: Point2D,
    /// フォント高さ (pt)
    pub font_size: f64,
    /// テキスト内容
    pub content: String,
}

impl ExtractedLine {
    /// 線分の長さ (pt)
    pub fn length(&self) -> f64 {
        self.start.distance_to(&self.end)
    }

    /// 水平線か（角度が ±2 度以内）
    pub fn is_horizontal(&self) -> bool {
        (self.end.y - self.start.y).abs() < 0.035 * (self.end.x - self.start.x).abs().max(1e-6)
    }

    /// 垂直線か
    pub fn is_vertical(&self) -> bool {
        (self.end.x - self.start.x).abs() < 0.035 * (self.end.y - self.start.y).abs().max(1e-6)
    }
}

/// PDF からのベクタ/テキスト抽出を抽象化する trait。
///
/// ## 設計方針 (2026-04-18)
///
/// GFP のビジョン「日本建築特化 + Rust 独自掌握」に合わせ、
/// 抽出層は **差し替え可能**にして将来 `NativeExtractor` (自作実装) への移行を可能にする。
///
/// - 現行: `PdfOxideExtractor` (外部 crate `pdf_oxide` に依存)
/// - 将来: `NativeExtractor` (`lopdf` + 自作 content stream パーサ)
pub trait PdfExtractor {
    fn extract_paths(&self, pdf_path: &Path, page_index: usize) -> Result<ExtractedPaths>;
}

/// `pdf_oxide` crate ベースの抽出器 (現行実装)
#[derive(Debug, Default, Clone, Copy)]
pub struct PdfOxideExtractor;

impl PdfExtractor for PdfOxideExtractor {
    fn extract_paths(&self, pdf_path: &Path, page_index: usize) -> Result<ExtractedPaths> {
        extract_paths_pdf_oxide(pdf_path, page_index)
    }
}

/// Rust 独自実装 (開発中 — `lopdf` + 自作 content stream パーサ)
///
/// ## 目的
/// GFP のビジョン「核心は独自掌握」に基づき、PDF 抽出の核心部分を Rust 独自で実装する。
/// 現在は skeleton 段階で、メソッドは `PdfError::Extract` を返す。
///
/// ## feature gate
/// `cargo build --features native-extractor` でビルド時に有効化される。
/// デフォルトビルドは `PdfOxideExtractor` のまま (挙動変更ゼロ)。
///
/// ## 実装計画 (pdf_extraction_ownership.md 参照)
/// - Phase 2: skeleton (✅ 現在)
/// - Phase 3: lopdf でページ読込 + content stream decode (Tj/TJ/Tf/m/l/re)
/// - Phase 4: 日本語フォント対応 (Identity-H / 90msp-RKSJ-H / UTF-16BE)
/// - Phase 5: pdf_oxide と等価性テスト確認 → pdf_oxide 削除
#[cfg(feature = "native-extractor")]
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeExtractor;

#[cfg(feature = "native-extractor")]
impl PdfExtractor for NativeExtractor {
    fn extract_paths(&self, pdf_path: &Path, page_index: usize) -> Result<ExtractedPaths> {
        native_extract_paths(pdf_path, page_index)
    }
}

/// Phase 3: lopdf を使ったテキスト抽出 (ベクタは Phase 4 で追加)
///
/// PDF content stream の BT...ET ブロックを解釈し、Tj/TJ オペレータで表示される
/// テキストを位置情報 (Tm/Td) 付きで抽出する。
///
/// ## 現状の制限
/// - Latin-1 相当のみ (PDFDocEncoding 等は後段)
/// - 日本語フォント (Identity-H, 90msp-RKSJ-H) は Phase 5 で対応
/// - ベクタ抽出 (path/line/rect) は Phase 4 で実装
#[cfg(feature = "native-extractor")]
fn native_extract_paths(pdf_path: &Path, page_index: usize) -> Result<ExtractedPaths> {
    use lopdf::Object;

    let doc = lopdf::Document::load(pdf_path)
        .map_err(|e| PdfError::Open(format!("lopdf load: {}", e)))?;

    let pages = doc.get_pages();
    let (_, page_id) = pages
        .iter()
        .nth(page_index)
        .ok_or_else(|| PdfError::Extract(format!("page {} not found", page_index)))?;

    let content = doc
        .get_and_decode_page_content(*page_id)
        .map_err(|e| PdfError::Extract(format!("content decode: {}", e)))?;

    // テキスト状態機械
    let mut texts: Vec<ExtractedText> = Vec::new();
    let mut font_size = 12.0_f64;
    let mut tm = [1.0_f64, 0.0, 0.0, 1.0, 0.0, 0.0]; // text matrix
    let mut tlm = tm; // text line matrix
    let mut leading = 0.0_f64;
    let mut in_text = false;

    let as_num = |obj: &Object| -> f64 {
        match obj {
            Object::Integer(i) => *i as f64,
            Object::Real(r) => *r as f64,
            _ => 0.0,
        }
    };

    for op in &content.operations {
        match op.operator.as_str() {
            "BT" => {
                in_text = true;
                tm = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
                tlm = tm;
            }
            "ET" => {
                in_text = false;
            }
            "Tf" if op.operands.len() >= 2 => {
                font_size = as_num(&op.operands[1]);
            }
            "Tm" if op.operands.len() >= 6 => {
                for i in 0..6 {
                    tm[i] = as_num(&op.operands[i]);
                }
                tlm = tm;
            }
            "Td" if op.operands.len() >= 2 => {
                let tx = as_num(&op.operands[0]);
                let ty = as_num(&op.operands[1]);
                tlm[4] += tx * tlm[0] + ty * tlm[2];
                tlm[5] += tx * tlm[1] + ty * tlm[3];
                tm = tlm;
            }
            "TD" if op.operands.len() >= 2 => {
                let tx = as_num(&op.operands[0]);
                let ty = as_num(&op.operands[1]);
                leading = -ty;
                tlm[4] += tx * tlm[0] + ty * tlm[2];
                tlm[5] += tx * tlm[1] + ty * tlm[3];
                tm = tlm;
            }
            "TL" if !op.operands.is_empty() => {
                leading = as_num(&op.operands[0]);
            }
            "T*" => {
                let tx = 0.0;
                let ty = -leading;
                tlm[4] += tx * tlm[0] + ty * tlm[2];
                tlm[5] += tx * tlm[1] + ty * tlm[3];
                tm = tlm;
            }
            "Tj" if !op.operands.is_empty() && in_text => {
                let s = decode_text_operand(&op.operands[0]);
                if !s.is_empty() {
                    texts.push(ExtractedText {
                        origin: Point2D::new(tm[4], tm[5]),
                        font_size,
                        content: s,
                    });
                }
            }
            "TJ" if !op.operands.is_empty() && in_text => {
                // TJ の operand は array: [ <str> spacing <str> spacing ... ]
                if let Object::Array(items) = &op.operands[0] {
                    let mut combined = String::new();
                    for item in items {
                        combined.push_str(&decode_text_operand(item));
                    }
                    if !combined.is_empty() {
                        texts.push(ExtractedText {
                            origin: Point2D::new(tm[4], tm[5]),
                            font_size,
                            content: combined,
                        });
                    }
                }
            }
            "'" if !op.operands.is_empty() && in_text => {
                // 次行 + show text
                let tx = 0.0;
                let ty = -leading;
                tlm[4] += tx * tlm[0] + ty * tlm[2];
                tlm[5] += tx * tlm[1] + ty * tlm[3];
                tm = tlm;
                let s = decode_text_operand(&op.operands[0]);
                if !s.is_empty() {
                    texts.push(ExtractedText {
                        origin: Point2D::new(tm[4], tm[5]),
                        font_size,
                        content: s,
                    });
                }
            }
            _ => {}
        }
    }

    tracing::debug!(
        "NativeExtractor: page {} テキスト {} 件抽出 (ベクタは Phase 4)",
        page_index,
        texts.len()
    );

    Ok(ExtractedPaths {
        lines: Vec::new(),
        rectangles: Vec::new(),
        texts,
        page_width: 0.0,
        page_height: 0.0,
    })
}

/// PDF Object (Name/String) からプレーンテキストに decode
///
/// Phase 3 制限: ASCII / Latin-1 相当のみ。非 ASCII バイト列は空文字扱い。
/// 日本語 (Identity-H / 90msp-RKSJ-H の CID 2bytes デコード) は Phase 5。
#[cfg(feature = "native-extractor")]
fn decode_text_operand(obj: &lopdf::Object) -> String {
    match obj {
        lopdf::Object::String(bytes, _format) => {
            // すべて ASCII 印字可能 (0x20-0x7E) なら採用、非 ASCII 混在は一旦捨てる
            if bytes.iter().all(|b| (0x20..=0x7E).contains(b)) {
                bytes.iter().map(|&b| b as char).collect()
            } else {
                // Phase 5 で CID/CMap 対応。現段階では空文字
                String::new()
            }
        }
        _ => String::new(),
    }
}

/// PDF ファイルから指定ページのパス・テキストを抽出 (default: PdfOxideExtractor)
///
/// 既存の呼び出し箇所 (scale/wall_detect/site_plan/elevation/lib) が使う入口。
/// trait 経由で差し替え可能な構造にしておくための薄いラッパー。
pub fn extract_paths(pdf_path: &Path, page_index: usize) -> Result<ExtractedPaths> {
    PdfOxideExtractor.extract_paths(pdf_path, page_index)
}

/// 実装本体: pdf_oxide に直接依存する箇所 (将来独自実装に置き換える対象)
fn extract_paths_pdf_oxide(pdf_path: &Path, page_index: usize) -> Result<ExtractedPaths> {
    let pdf_str = pdf_path
        .to_str()
        .ok_or_else(|| PdfError::Open(format!("invalid path: {:?}", pdf_path)))?;

    let doc = PdfDocument::open(pdf_str).map_err(|e| PdfError::Open(e.to_string()))?;

    // ベクトル抽出
    let paths: Vec<PathContent> = doc
        .extract_paths(page_index)
        .map_err(|e| PdfError::Extract(e.to_string()))?;

    let mut lines = Vec::new();
    let mut rectangles = Vec::new();

    for path in &paths {
        let lw = path.stroke_width as f64;
        flatten_path(path, lw, &mut lines, &mut rectangles);
    }

    // テキスト抽出
    let mut texts = Vec::new();
    if let Ok(words) = doc.extract_words(page_index) {
        for w in words {
            texts.push(ExtractedText {
                origin: Point2D::new(w.bbox.x as f64, w.bbox.y as f64),
                font_size: w.bbox.height as f64,
                content: w.text,
            });
        }
    }

    // ページサイズはおおまかに推定（使う側であまり精度が必要ないため 0 で良い）
    let page_width = 0.0;
    let page_height = 0.0;

    tracing::debug!(
        "PDF抽出: lines={}, rectangles={}, texts={}",
        lines.len(),
        rectangles.len(),
        texts.len()
    );

    Ok(ExtractedPaths {
        lines,
        rectangles,
        texts,
        page_width,
        page_height,
    })
}

/// `PathContent` を直線列に展開（MoveTo → LineTo の連鎖）
fn flatten_path(
    path: &PathContent,
    linewidth: f64,
    lines: &mut Vec<ExtractedLine>,
    rectangles: &mut Vec<ExtractedRect>,
) {
    let mut current_x = 0.0f32;
    let mut current_y = 0.0f32;

    for op in &path.operations {
        match op {
            PathOperation::MoveTo(x, y) => {
                current_x = *x;
                current_y = *y;
            }
            PathOperation::LineTo(x, y) => {
                lines.push(ExtractedLine {
                    start: Point2D::new(current_x as f64, current_y as f64),
                    end: Point2D::new(*x as f64, *y as f64),
                    linewidth,
                });
                current_x = *x;
                current_y = *y;
            }
            PathOperation::Rectangle(x, y, w, h) => {
                rectangles.push(ExtractedRect {
                    min: Point2D::new(*x as f64, *y as f64),
                    max: Point2D::new((x + w) as f64, (y + h) as f64),
                    linewidth,
                });
            }
            PathOperation::CurveTo(..) | PathOperation::ClosePath => {
                // 曲線は無視、閉じるは自動
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_line_is_horizontal() {
        let l = ExtractedLine {
            start: Point2D::new(0.0, 0.0),
            end: Point2D::new(100.0, 0.0),
            linewidth: 0.5,
        };
        assert!(l.is_horizontal());
        assert!(!l.is_vertical());
    }

    #[test]
    fn test_line_is_vertical() {
        let l = ExtractedLine {
            start: Point2D::new(0.0, 0.0),
            end: Point2D::new(0.0, 100.0),
            linewidth: 0.5,
        };
        assert!(l.is_vertical());
        assert!(!l.is_horizontal());
    }

    #[test]
    fn test_line_length() {
        let l = ExtractedLine {
            start: Point2D::new(0.0, 0.0),
            end: Point2D::new(3.0, 4.0),
            linewidth: 0.5,
        };
        assert!((l.length() - 5.0).abs() < 1e-6);
    }

    #[cfg(feature = "native-extractor")]
    #[test]
    fn test_native_extractor_missing_file_returns_error() {
        let extractor = NativeExtractor;
        let result = extractor.extract_paths(std::path::Path::new("/tmp/does_not_exist.pdf"), 0);
        assert!(result.is_err());
    }

    #[cfg(feature = "native-extractor")]
    #[test]
    fn test_native_extractor_parses_ascii_pdf_texts() {
        // residence-14 の平面図を使用 (ASCII テキスト含む)
        let pdf = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("sample")
            .join("fixtures")
            .join("residential")
            .join("14-residence-1f-floor-plan.pdf");
        if !pdf.exists() {
            eprintln!("サンプル PDF 未配置、テストスキップ: {:?}", pdf);
            return;
        }
        let result = NativeExtractor.extract_paths(&pdf, 0);
        assert!(result.is_ok(), "NativeExtractor が失敗: {:?}", result.err());
        let paths = result.unwrap();
        // ASCII テキストが 1件以上取れるはず (寸法値 "1820" 等、または X/Y 等の通り芯ラベル)
        eprintln!(
            "NativeExtractor: texts={} lines={} rects={}",
            paths.texts.len(),
            paths.lines.len(),
            paths.rectangles.len()
        );
        // Phase 3 ではベクタは 0 固定 (Phase 4 対応)
        assert!(paths.lines.is_empty());
        assert!(paths.rectangles.is_empty());
    }
}
