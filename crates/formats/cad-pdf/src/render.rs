//! PDF ページの領域を画像 (PNG) に描く — 図面集リーダー層の土台 (RenderRegion)。
//!
//! ## なぜレンダリングか (2026-07-12)
//!
//! 実案件 PDF (サンプル施設 意匠図) で、埋込 CID 和文フォントは text 抽出すると**文字化け**する
//! (「展開図」→ `ᒎ㛤ᅗ`)。決定論のキーワード照合は成立しない。一方、**レンダリングは
//! グリフ輪郭を描くので ToUnicode が壊れていても正しい絵が出る** — 積算士が鉄骨平屋案件で
//! 実際にやった「300dpi 切り出し目視」そのもの。RenderRegion はこれをツール化する。
//!
//! ## レンダラ = poppler (pdftoppm)
//!
//! pdf_oxide の pure-Rust レンダラ (tiny-skia+fontdb+rustybuzz) は同 PDF で和文を脱落させた
//! (実証済み)。CJK 忠実度で poppler を採用。`pdftoppm` (poppler-utils) を実行時に要求する。
//! 「核心は Rust 独自掌握」方針での将来の置換対象 (`crate::extract` の NativeExtractor と同じ立場)。
//!
//! ## 座標系
//!
//! `Region` は**ページ比率 0.0–1.0・左上原点**。dpi やページ寸法に依存せず、
//! 「右 30%・下 20%」のような vision caller に優しい指定ができる。省略時は全ページ。

use std::{collections::BTreeMap, path::Path};

use crate::error::{PdfError, Result};

/// 描画する領域。ページ比率 0.0–1.0、**左上原点** (画像を見たときの直感に一致)。
/// `x0 < x1`, `y0 < y1`。範囲外は clamp される。
#[derive(Debug, Clone, Copy)]
pub struct Region {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Region {
    /// タイトル欄が集まりやすい右下 (右 40% × 下 35%) のプリセット。
    pub fn title_block() -> Self {
        Region {
            x0: 0.60,
            y0: 0.65,
            x1: 1.0,
            y1: 1.0,
        }
    }
}

/// dpi の下限・上限・既定。上限は MCP ペイロード肥大 (base64 PNG) を避けるため。
pub const DPI_MIN: u32 = 72;
pub const DPI_MAX: u32 = 300;
pub const DPI_DEFAULT: u32 = 150;

/// PDF の 1 ページ (領域) を PNG bytes に描く。
///
/// - `page` は **1 始まり**
/// - `region` 省略時は全ページ
/// - `dpi` は [`DPI_MIN`, `DPI_MAX`] に clamp される
///
/// `pdftoppm` (poppler) を子プロセスで呼ぶ。未インストール時は分かる文言でエラーにする。
pub fn render_region(
    pdf_path: &Path,
    page: usize,
    region: Option<Region>,
    dpi: u32,
) -> Result<Vec<u8>> {
    let dpi = dpi.clamp(DPI_MIN, DPI_MAX);

    // poppler ビルドによっては stdout(-) に PNG を出さない (空を返す) ため、
    // 一時ディレクトリにファイル出力させて読み戻す。TempDir は drop で掃除される。
    let tmp = tempfile::TempDir::new()
        .map_err(|e| PdfError::Extract(format!("一時ディレクトリ作成失敗: {e}")))?;
    // -singlefile 時、出力は `{prefix}.png` (ページ番号 suffix なし)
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

    // 領域指定があれば、実効ページ寸法 (pt) から pixel crop に変換して -x -y -W -H を付ける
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

/// ページの幾何 (pdfinfo)。`width_pt` / `height_pt` は MediaBox (回転**非適用**)、`rotate` は `/Rotate`。
///
/// pdf_oxide の抽出座標は回転非適用の MediaBox 空間、pdftoppm の描画は回転後。両者を合わせる側
/// (cad-plan の下図取り込み) がこれを見て座標を写す。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageGeometry {
    pub width_pt: f64,
    pub height_pt: f64,
    /// 0 / 90 / 180 / 270 (pdfinfo の `Page rot`)
    pub rotate: i32,
}

impl PageGeometry {
    /// 表示 (pdftoppm の描画) 時の (幅, 高さ) pt。rot 90 / 270 で幅と高さが入れ替わる
    pub fn displayed_size_pt(&self) -> (f64, f64) {
        if self.rotate.rem_euclid(180) == 90 {
            (self.height_pt, self.width_pt)
        } else {
            (self.width_pt, self.height_pt)
        }
    }
}

/// ページの幾何を pdfinfo から取る (`page` は **1 始まり**)。`/Rotate` の継承も poppler が解く。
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
        // "Page   37 size:  842 x 1191 pts (A3)" — 数字 2 個 (幅・高) を拾う。
        // "File size: 12345 bytes" は数字 1 個なので size に採らない。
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

/// 走査範囲の幾何を1回のpdfinfoで読む。欠けた寸法はmapに入れず、呼出元がbboxへ倒す。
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
        // "Page   37 size: 842 x 1191 pts (A3)" / "Page   37 rot: 90"。
        // 配列の順番ではなくページ番号で結ぶ。File sizeや文書metadataは採らない。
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

/// ページの**実効寸法** (幅, 高さ) pt。
///
/// pdftoppm は /Rotate を適用して描くので、crop の pixel 換算も回転後の寸法で行う必要がある。
/// pdf_oxide の media box は回転非適用 (縦横が実描画と食い違う) ため使わず、poppler 系で統一する。
///
/// `table.rs` の word 層も同じ寸法を使う — `pdftotext -bbox` の `<page width height>` は
/// /Rotate 非適用の MediaBox のままだが、word 座標は回転後の表示空間で返るため
/// （工場意匠図 A3 縦 MediaBox + /Rotate 90 で実測、2026-09-02）。
pub(crate) fn effective_page_size_pt(pdf_path: &Path, page: usize) -> Result<(f64, f64)> {
    Ok(page_geometry(pdf_path, page)?.displayed_size_pt())
}

/// ページ比率の `Region` (左上原点) を、dpi 時の pixel crop (x, y, w, h) に変換する。
/// pdftoppm の -x/-y/-W/-H は pixel・左上原点。比率は [0,1] に clamp。
fn crop_px(r: Region, w_pt: f64, h_pt: f64, dpi: u32) -> (u32, u32, u32, u32) {
    let scale = dpi as f64 / 72.0;
    let pw = w_pt * scale; // ページ pixel 幅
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
        // 全面 (0..1) は原点 0・ページ pixel サイズそのもの
        let r = Region {
            x0: 0.0,
            y0: 0.0,
            x1: 1.0,
            y1: 1.0,
        };
        // A3 横 842pt × 1191pt を 72dpi → そのまま pt=px
        let (x, y, w, h) = crop_px(r, 842.0, 1191.0, 72);
        assert_eq!((x, y), (0, 0));
        assert_eq!((w, h), (842, 1191));
    }

    #[test]
    fn crop_px_title_block_bottom_right() {
        // 右下プリセットは右 40%・下 35% の pixel 矩形
        let r = Region::title_block();
        let (x, y, w, h) = crop_px(r, 1000.0, 1000.0, 72);
        assert_eq!(x, 600); // 0.60 * 1000
        assert_eq!(y, 650); // 0.65 * 1000
        assert_eq!(w, 400); // (1.0-0.60) * 1000
        assert_eq!(h, 350); // (1.0-0.65) * 1000
    }

    #[test]
    fn crop_px_dpi_scales() {
        // dpi 2 倍で pixel も 2 倍
        let r = Region {
            x0: 0.0,
            y0: 0.0,
            x1: 0.5,
            y1: 0.5,
        };
        let (_, _, w, h) = crop_px(r, 100.0, 100.0, 144);
        assert_eq!((w, h), (100, 100)); // 0.5 * 100pt * (144/72) = 100px
    }

    /// PNG シグネチャ (89 50 4E 47)。
    const PNG_MAGIC: [u8; 4] = [0x89, 0x50, 0x4E, 0x47];

    // 設計記録: 業務fixture不在でもpdfinfo/pdftoppmを検証する。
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
        // PNGのIHDR寸法で、全ページ/領域とDPIの契約を確かめる。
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

    /// 実 PDF で全ページ描画・領域 crop の両方が PNG になることを確認する。
    /// pdftoppm (poppler) が無い環境や fixture 欠落時は skip (CI 互換)。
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

        // 全ページ
        let full = render_region(&fixture, 1, None, 100).expect("全ページ描画");
        assert!(full.starts_with(&PNG_MAGIC), "PNG シグネチャ (full)");
        assert!(full.len() > 1000, "画像が小さすぎる: {}", full.len());

        // 領域 crop も PNG。crop は全ページより小さいはず
        let crop = render_region(&fixture, 1, Some(Region::title_block()), 150).expect("crop 描画");
        assert!(crop.starts_with(&PNG_MAGIC), "PNG シグネチャ (crop)");
        assert!(crop.len() > 100, "crop が空に近い: {}", crop.len());
    }

    #[test]
    fn crop_px_clamps_out_of_range() {
        // 範囲外は [0,1] に clamp、x1<x0 でも破綻しない
        let r = Region {
            x0: -0.5,
            y0: 0.5,
            x1: 2.0,
            y1: 0.2,
        };
        let (x, y, w, h) = crop_px(r, 100.0, 100.0, 72);
        assert_eq!(x, 0); // -0.5 → 0
        assert_eq!(x + w, 100); // x1=2.0 → 1.0
        assert_eq!(y, 50); // 0.5
        // y1=0.2 < y0=0.5 → max(y0) で 0 高さを避ける
        assert!(h >= 1);
    }
}
