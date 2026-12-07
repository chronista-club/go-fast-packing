//! 図面 mm と画面 px の対応。図面は x 右・y 下、画面も同じ向き。

/// 表示域の中心にくる図面の点と、拡大率。座標は描画の原点（表示範囲の左上）からの mm。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub center: [f32; 2],
    /// 1 mm が何物理 px か。
    pub px_per_mm: f32,
}

impl Camera {
    /// 図面の範囲（幅・高さ mm）を、表示域（物理 px）に縦横比を保って収める。
    /// SVG の `xMidYMid meet` と同じ置き方。
    pub fn fit(size_mm: [f32; 2], viewport_px: [f32; 2]) -> Self {
        let scale = (viewport_px[0] / size_mm[0]).min(viewport_px[1] / size_mm[1]);
        Self {
            center: [size_mm[0] / 2.0, size_mm[1] / 2.0],
            px_per_mm: scale,
        }
    }

    /// 図面の点が、表示域の左上を原点とする何 px にくるか。
    pub fn to_px(&self, point_mm: [f32; 2], viewport_px: [f32; 2]) -> [f32; 2] {
        [
            (point_mm[0] - self.center[0]) * self.px_per_mm + viewport_px[0] / 2.0,
            (point_mm[1] - self.center[1]) * self.px_per_mm + viewport_px[1] / 2.0,
        ]
    }
}
