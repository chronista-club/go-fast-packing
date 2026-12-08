use std::path::Path;

use cad_core::Point2D;
use pdf_oxide::document::PdfDocument;
use pdf_oxide::elements::{PathContent, PathOperation};

use crate::error::{PdfError, Result};

#[derive(Debug, Clone)]
pub struct ExtractedPaths {
    pub lines: Vec<ExtractedLine>,
    pub rectangles: Vec<ExtractedRect>,
    pub texts: Vec<ExtractedText>,
    pub page_width: f64,
    pub page_height: f64,
}

#[derive(Debug, Clone)]
pub struct ExtractedLine {
    pub start: Point2D,
    pub end: Point2D,
    pub linewidth: f64,
}

#[derive(Debug, Clone)]
pub struct ExtractedRect {
    pub min: Point2D,
    pub max: Point2D,
    pub linewidth: f64,
}

#[derive(Debug, Clone)]
pub struct ExtractedText {
    pub origin: Point2D,
    pub font_size: f64,
    pub content: String,
}

impl ExtractedLine {
    pub fn length(&self) -> f64 {
        self.start.distance_to(&self.end)
    }

    pub fn is_horizontal(&self) -> bool {
        (self.end.y - self.start.y).abs() < 0.035 * (self.end.x - self.start.x).abs().max(1e-6)
    }

    pub fn is_vertical(&self) -> bool {
        (self.end.x - self.start.x).abs() < 0.035 * (self.end.y - self.start.y).abs().max(1e-6)
    }
}

pub trait PdfExtractor {
    fn extract_paths(&self, pdf_path: &Path, page_index: usize) -> Result<ExtractedPaths>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct PdfOxideExtractor;

impl PdfExtractor for PdfOxideExtractor {
    fn extract_paths(&self, pdf_path: &Path, page_index: usize) -> Result<ExtractedPaths> {
        extract_paths_pdf_oxide(pdf_path, page_index)
    }
}

#[cfg(feature = "native-extractor")]
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeExtractor;

#[cfg(feature = "native-extractor")]
impl PdfExtractor for NativeExtractor {
    fn extract_paths(&self, pdf_path: &Path, page_index: usize) -> Result<ExtractedPaths> {
        native_extract_paths(pdf_path, page_index)
    }
}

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

    let mut texts: Vec<ExtractedText> = Vec::new();
    let mut font_size = 12.0_f64;
    let mut tm = [1.0_f64, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut tlm = tm;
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

#[cfg(feature = "native-extractor")]
fn decode_text_operand(obj: &lopdf::Object) -> String {
    match obj {
        lopdf::Object::String(bytes, _format) => {
            if bytes.iter().all(|b| (0x20..=0x7E).contains(b)) {
                bytes.iter().map(|&b| b as char).collect()
            } else {
                String::new()
            }
        }
        _ => String::new(),
    }
}

pub fn extract_paths(pdf_path: &Path, page_index: usize) -> Result<ExtractedPaths> {
    PdfOxideExtractor.extract_paths(pdf_path, page_index)
}

fn extract_paths_pdf_oxide(pdf_path: &Path, page_index: usize) -> Result<ExtractedPaths> {
    let pdf_str = pdf_path
        .to_str()
        .ok_or_else(|| PdfError::Open(format!("invalid path: {:?}", pdf_path)))?;

    let doc = PdfDocument::open(pdf_str).map_err(|e| PdfError::Open(e.to_string()))?;

    let paths: Vec<PathContent> = doc
        .extract_paths(page_index)
        .map_err(|e| PdfError::Extract(e.to_string()))?;

    let mut lines = Vec::new();
    let mut rectangles = Vec::new();

    for path in &paths {
        let lw = path.stroke_width as f64;
        flatten_path(path, lw, &mut lines, &mut rectangles);
    }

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
            PathOperation::CurveTo(..) | PathOperation::ClosePath => {}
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
        eprintln!(
            "NativeExtractor: texts={} lines={} rects={}",
            paths.texts.len(),
            paths.lines.len(),
            paths.rectangles.len()
        );
        assert!(paths.lines.is_empty());
        assert!(paths.rectangles.is_empty());
    }
}
