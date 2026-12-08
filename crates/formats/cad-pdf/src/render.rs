use std::{collections::BTreeMap, path::Path};

use crate::error::{PdfError, Result};

#[derive(Debug, Clone, Copy)]
pub struct Region {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Region {
    pub fn title_block() -> Self {
        Region {
            x0: 0.60,
            y0: 0.65,
            x1: 1.0,
            y1: 1.0,
        }
    }
}

pub const DPI_MIN: u32 = 72;
pub const DPI_MAX: u32 = 300;
pub const DPI_DEFAULT: u32 = 150;

pub fn render_region(
    pdf_path: &Path,
    page: usize,
    region: Option<Region>,
    dpi: u32,
) -> Result<Vec<u8>> {
    let dpi = dpi.clamp(DPI_MIN, DPI_MAX);

    // Poppler のビルドによっては stdout(-) へ PNG を出さず空を返すため一時ファイル経由で読む。
    let tmp = tempfile::TempDir::new()
        .map_err(|e| PdfError::Extract(format!("一時ディレクトリ作成失敗: {e}")))?;
    let prefix = tmp.path().join("page");

    let mut cmd = crate::process::command("pdftoppm");
    cmd.arg("-png")
        .arg("-singlefile")
        .arg("-r")
        .arg(dpi.to_string())
        .arg("-f")
        .arg(page.to_string())
        .arg("-l")
        .arg(page.to_string());

    if let Some(r) = region {
        let (w_pt, h_pt) = effective_page_size_pt(pdf_path, page)?;
        let (x, y, w, h) = crop_px(r, w_pt, h_pt, dpi);
        cmd.arg("-x")
            .arg(x.to_string())
            .arg("-y")
            .arg(y.to_string())
            .arg("-W")
            .arg(w.to_string())
            .arg("-H")
            .arg(h.to_string());
    }

    cmd.arg(pdf_path).arg(&prefix);

    let output = crate::process::output(&mut cmd)?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(PdfError::Extract(format!(
            "pdftoppm がページ {page} の描画に失敗: {}",
            stderr.trim()
        )));
    }

    let png_path = prefix.with_extension("png");
    let bytes = std::fs::read(&png_path).map_err(|e| {
        PdfError::Extract(format!(
            "描画結果の読み取り失敗 (ページ {page} は存在しますか?): {e}"
        ))
    })?;
    if bytes.is_empty() {
        return Err(PdfError::Extract(format!(
            "pdftoppm が空の画像を返しました (ページ {page})"
        )));
    }
    Ok(bytes)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageGeometry {
    pub width_pt: f64,
    pub height_pt: f64,
    pub rotate: i32,
}

impl PageGeometry {
    pub fn displayed_size_pt(&self) -> (f64, f64) {
        if self.rotate.rem_euclid(180) == 90 {
            (self.height_pt, self.width_pt)
        } else {
            (self.width_pt, self.height_pt)
        }
    }
}

pub fn page_geometry(pdf_path: &Path, page: usize) -> Result<PageGeometry> {
    let output = crate::process::output(
        crate::process::command("pdfinfo")
            .arg("-f")
            .arg(page.to_string())
            .arg("-l")
            .arg(page.to_string())
            .arg(pdf_path),
    )?;
    if !output.status.success() {
        return Err(PdfError::Extract(format!(
            "pdfinfo がページ {page} の情報取得に失敗"
        )));
    }

    let text = String::from_utf8_lossy(&output.stdout);
    let mut size: Option<(f64, f64)> = None;
    let mut rot: i32 = 0;
    for line in text.lines() {
        if size.is_none()
            && let Some(idx) = line.find("size:")
        {
            let nums: Vec<f64> = line[idx + 5..]
                .split(|c: char| !c.is_ascii_digit() && c != '.')
                .filter_map(|s| s.parse::<f64>().ok())
                .collect();
            if nums.len() >= 2 {
                size = Some((nums[0], nums[1]));
            }
        }
        if let Some(idx) = line.find("rot:")
            && let Some(n) = line[idx + 4..].split_whitespace().next()
        {
            rot = n.parse().unwrap_or(0);
        }
    }

    let (width_pt, height_pt) = size.ok_or_else(|| {
        PdfError::Extract(format!(
            "pdfinfo からページ {page} の寸法を読めませんでした"
        ))
    })?;
    Ok(PageGeometry {
        width_pt,
        height_pt,
        rotate: rot.rem_euclid(360),
    })
}

pub(crate) fn page_geometries(
    pdf_path: &Path,
    start: usize,
    end: usize,
) -> Result<BTreeMap<usize, PageGeometry>> {
    let output = crate::process::output(
        crate::process::command("pdfinfo")
            .arg("-f")
            .arg(start.to_string())
            .arg("-l")
            .arg(end.to_string())
            .arg(pdf_path),
    )?;
    if !output.status.success() {
        return Err(PdfError::Extract(format!(
            "pdfinfo がページ {start}–{end} の情報取得に失敗"
        )));
    }
    Ok(parse_page_geometries(
        &String::from_utf8_lossy(&output.stdout),
        start,
        end,
    ))
}

fn parse_page_geometries(text: &str, start: usize, end: usize) -> BTreeMap<usize, PageGeometry> {
    let mut sizes = BTreeMap::new();
    let mut rotations = BTreeMap::new();
    for line in text.lines() {
        let Some((page, field)) = line
            .strip_prefix("Page ")
            .and_then(|rest| rest.trim_start().split_once(char::is_whitespace))
        else {
            continue;
        };
        let Ok(page) = page.parse::<usize>() else {
            continue;
        };
        if !(start..=end).contains(&page) {
            continue;
        }
        let field = field.trim_start();
        if let Some(size) = field.strip_prefix("size:") {
            let mut parts = size.split_whitespace();
            let width = parts.next().and_then(|v| v.parse::<f64>().ok());
            let separator = parts.next();
            let height = parts.next().and_then(|v| v.parse::<f64>().ok());
            if let (Some(width), Some("x"), Some(height)) = (width, separator, height)
                && width.is_finite()
                && height.is_finite()
                && width > 0.0
                && height > 0.0
            {
                sizes.insert(page, (width, height));
            }
        } else if let Some(rot) = field.strip_prefix("rot:") {
            rotations.insert(page, rot.trim().parse::<i32>().unwrap_or(0).rem_euclid(360));
        }
    }
    sizes
        .into_iter()
        .map(|(page, (width_pt, height_pt))| {
            (
                page,
                PageGeometry {
                    width_pt,
                    height_pt,
                    rotate: rotations.get(&page).copied().unwrap_or(0),
                },
            )
        })
        .collect()
}

pub(crate) fn effective_page_size_pt(pdf_path: &Path, page: usize) -> Result<(f64, f64)> {
    Ok(page_geometry(pdf_path, page)?.displayed_size_pt())
}

fn crop_px(r: Region, w_pt: f64, h_pt: f64, dpi: u32) -> (u32, u32, u32, u32) {
    let scale = dpi as f64 / 72.0;
    let pw = w_pt * scale;
    let ph = h_pt * scale;

    let x0 = r.x0.clamp(0.0, 1.0);
    let y0 = r.y0.clamp(0.0, 1.0);
    let x1 = r.x1.clamp(0.0, 1.0).max(x0);
    let y1 = r.y1.clamp(0.0, 1.0).max(y0);

    let x = (x0 * pw).round() as u32;
    let y = (y0 * ph).round() as u32;
    let w = (((x1 - x0) * pw).round() as u32).max(1);
    let h = (((y1 - y0) * ph).round() as u32).max(1);
    (x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn batch_geometry_keeps_each_pages_size_and_inherited_rotation() {
        let tmp = tempfile::tempdir().unwrap();
        let path = crate::test_fixture::write_mixed_geometry_fixture(tmp.path());
        let geometries = page_geometries(&path, 1, 4).unwrap();
        assert_eq!(geometries.len(), 4);
        for (page, (width_pt, height_pt, rotate)) in [
            (600.0, 800.0, 0),
            (500.0, 900.0, 90),
            (1000.0, 700.0, 180),
            (700.0, 1100.0, 270),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, g)| (i + 1, g))
        {
            let geometry = geometries[&page];
            assert_eq!(
                geometry,
                PageGeometry {
                    width_pt,
                    height_pt,
                    rotate
                }
            );
            assert_eq!(geometry, page_geometry(&path, page).unwrap());
            let region = Some(Region::title_block());
            let single = crate::table::extract_words(&path, page, region).unwrap();
            let batch = crate::table::extract_words_with_page_size(
                &path,
                page,
                region,
                Some(geometry.displayed_size_pt()),
            )
            .unwrap();
            assert_eq!(batch.page_size_pt, geometry.displayed_size_pt());
            assert_eq!(
                serde_json::to_value(batch).unwrap(),
                serde_json::to_value(single).unwrap()
            );
        }
    }

    #[test]
    fn batch_geometry_parser_matches_page_numbers_and_ignores_non_page_sizes() {
        let geometries = parse_page_geometries(
            "Title: Page 4 size: 10 x 20 pts\nFile size: 12 x 34 bytes\n\
            Page   4 rot: -90\nPage   2 size: 500.5 x 900.25 pts\n\
            Page   4 size: 700 x 1100 pts\nPage 3 size: broken\n\
            Page 5 size: NaN x 800 pts\nPage 6 size: 0 x 800 pts\n\
            Page 1 size: 600 x 800 pts\n",
            2,
            6,
        );
        assert_eq!(geometries.keys().copied().collect::<Vec<_>>(), [2, 4]);
        assert_eq!(geometries[&2].displayed_size_pt(), (500.5, 900.25));
        assert_eq!(geometries[&4].rotate, 270);
        assert_eq!(geometries[&4].displayed_size_pt(), (1100.0, 700.0));
    }

    #[test]
    fn crop_px_full_page() {
        let r = Region {
            x0: 0.0,
            y0: 0.0,
            x1: 1.0,
            y1: 1.0,
        };
        let (x, y, w, h) = crop_px(r, 842.0, 1191.0, 72);
        assert_eq!((x, y), (0, 0));
        assert_eq!((w, h), (842, 1191));
    }

    #[test]
    fn crop_px_title_block_bottom_right() {
        let r = Region::title_block();
        let (x, y, w, h) = crop_px(r, 1000.0, 1000.0, 72);
        assert_eq!(x, 600);
        assert_eq!(y, 650);
        assert_eq!(w, 400);
        assert_eq!(h, 350);
    }

    #[test]
    fn crop_px_dpi_scales() {
        let r = Region {
            x0: 0.0,
            y0: 0.0,
            x1: 0.5,
            y1: 0.5,
        };
        let (_, _, w, h) = crop_px(r, 100.0, 100.0, 144);
        assert_eq!((w, h), (100, 100));
    }

    const PNG_MAGIC: [u8; 4] = [0x89, 0x50, 0x4E, 0x47];

    #[test]
    fn render_generated_pdf() {
        let tmp = tempfile::tempdir().unwrap();
        let path = crate::test_fixture::write_rotated_fixture(tmp.path(), true);
        assert_eq!(effective_page_size_pt(&path, 1).unwrap(), (842.0, 595.0));
        let full = render_region(&path, 1, None, 100).unwrap();
        let crop = render_region(&path, 1, Some(Region::title_block()), 100).unwrap();
        for png in [&full, &crop] {
            assert!(png.starts_with(&PNG_MAGIC));
            assert!(png.len() > 100);
        }
        let size = |png: &[u8]| {
            (
                u32::from_be_bytes(png[16..20].try_into().unwrap()),
                u32::from_be_bytes(png[20..24].try_into().unwrap()),
            )
        };
        assert_eq!(size(&full), (1170, 827));
        let (w, h) = size(&crop);
        assert!(w > 0 && w < 1170 && h > 0 && h < 827);
    }

    #[test]
    fn render_region_real_pdf() {
        if Command::new("pdftoppm").arg("-v").output().is_err() {
            eprintln!("pdftoppm 不在のため skip");
            return;
        }
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../sample/fixtures/pdf/sample-drawing-ja.pdf");
        if !fixture.exists() {
            eprintln!("fixture 不在のため skip: {}", fixture.display());
            return;
        }

        let full = render_region(&fixture, 1, None, 100).expect("全ページ描画");
        assert!(full.starts_with(&PNG_MAGIC), "PNG シグネチャ (full)");
        assert!(full.len() > 1000, "画像が小さすぎる: {}", full.len());

        let crop = render_region(&fixture, 1, Some(Region::title_block()), 150).expect("crop 描画");
        assert!(crop.starts_with(&PNG_MAGIC), "PNG シグネチャ (crop)");
        assert!(crop.len() > 100, "crop が空に近い: {}", crop.len());
    }

    #[test]
    fn crop_px_clamps_out_of_range() {
        let r = Region {
            x0: -0.5,
            y0: 0.5,
            x1: 2.0,
            y1: 0.2,
        };
        let (x, y, w, h) = crop_px(r, 100.0, 100.0, 72);
        assert_eq!(x, 0);
        assert_eq!(x + w, 100);
        assert_eq!(y, 50);
        assert!(h >= 1);
    }
}
