//! 描画先に依らない入力とエラー。SVG・表示リスト・他の描画先で共有する。

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("3D形状に非有限の数値がある: {0}")]
    NonFiniteGeometry(String),
    #[error("階 {0} が無い")]
    NoSuchFloor(String),
    #[error("階 {0} に展開図 {1} が無い")]
    NoSuchElevation(String, String),
    #[error("png に描けない: {0}")]
    Png(String),
}

/// 下図の画像 (pdftoppm で描いた頁の png)。表示座標の 1 pt = dpi / 72 px、左上が pt (0, 頁の高さ)
pub struct UnderlayImage {
    pub png: Vec<u8>,
    pub width_px: u32,
    pub height_px: u32,
    pub dpi: f64,
}
