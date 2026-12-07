//! SVG → png (resvg)。システムのフォントで文字を描く (日本語の部屋名のため)。

use std::sync::{Arc, OnceLock};

use resvg::{tiny_skia, usvg};

use crate::svg::RenderError;

/// システムフォントの読み込みは遅い (数十〜数百 ms) のでプロセスで 1 回だけ
pub(crate) fn fonts() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    Arc::clone(FONTS.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        Arc::new(db)
    }))
}

/// `scale` 倍の解像度で描く (SVG の width/height は 1 px = 10 mm)
pub fn render(svg: &str, scale: f32) -> Result<Vec<u8>, RenderError> {
    let opt = usvg::Options {
        fontdb: fonts(),
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(svg, &opt).map_err(|e| RenderError::Png(e.to_string()))?;
    let size = tree.size();
    let w = ((size.width() * scale).ceil() as u32).max(1);
    let h = ((size.height() * scale).ceil() as u32).max(1);
    let mut pixmap = tiny_skia::Pixmap::new(w, h)
        .ok_or_else(|| RenderError::Png(format!("{w}×{h} の画像を確保できない")))?;
    pixmap.fill(tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap
        .encode_png()
        .map_err(|e| RenderError::Png(e.to_string()))
}
