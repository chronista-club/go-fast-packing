#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub center: [f32; 2],
    pub px_per_mm: f32,
}

impl Camera {
    pub fn fit(size_mm: [f32; 2], viewport_px: [f32; 2]) -> Self {
        let scale = (viewport_px[0] / size_mm[0]).min(viewport_px[1] / size_mm[1]);
        Self {
            center: [size_mm[0] / 2.0, size_mm[1] / 2.0],
            px_per_mm: scale,
        }
    }

    pub fn to_px(&self, point_mm: [f32; 2], viewport_px: [f32; 2]) -> [f32; 2] {
        [
            (point_mm[0] - self.center[0]) * self.px_per_mm + viewport_px[0] / 2.0,
            (point_mm[1] - self.center[1]) * self.px_per_mm + viewport_px[1] / 2.0,
        ]
    }

    /// `to_px` の逆変換。ビューポート内ピクセル座標を図面座標 (mm) へ戻す。
    pub fn from_px(&self, point_px: [f32; 2], viewport_px: [f32; 2]) -> [f32; 2] {
        let scale = self.px_per_mm.max(1e-6);
        [
            (point_px[0] - viewport_px[0] / 2.0) / scale + self.center[0],
            (point_px[1] - viewport_px[1] / 2.0) / scale + self.center[1],
        ]
    }

    /// ドラッグ量（ピクセル）だけカメラをパンした新しいカメラを返す。
    pub fn pan_px(&self, delta_px: [f32; 2]) -> Self {
        let scale = self.px_per_mm.max(1e-6);
        Self {
            center: [
                self.center[0] - delta_px[0] / scale,
                self.center[1] - delta_px[1] / scale,
            ],
            px_per_mm: self.px_per_mm,
        }
    }

    /// `cursor_px` の下の図面座標を固定したまま倍率を掛ける。
    pub fn zoom_at(
        &self,
        factor: f32,
        cursor_px: [f32; 2],
        viewport_px: [f32; 2],
        min_scale: f32,
        max_scale: f32,
    ) -> Self {
        if !factor.is_finite() || factor <= 0.0 {
            return *self;
        }
        let world_before = self.from_px(cursor_px, viewport_px);
        let next_scale = (self.px_per_mm * factor).clamp(min_scale, max_scale);
        let next_center = [
            world_before[0] - (cursor_px[0] - viewport_px[0] / 2.0) / next_scale,
            world_before[1] - (cursor_px[1] - viewport_px[1] / 2.0) / next_scale,
        ];
        Self {
            center: next_center,
            px_per_mm: next_scale,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_px_is_inverse_of_to_px() {
        let cam = Camera::fit([12000.0, 9000.0], [800.0, 600.0]);
        let pt = [3450.0, 6120.0];
        let px = cam.to_px(pt, [800.0, 600.0]);
        let back = cam.from_px(px, [800.0, 600.0]);
        assert!((back[0] - pt[0]).abs() < 1e-3);
        assert!((back[1] - pt[1]).abs() < 1e-3);
    }

    #[test]
    fn zoom_at_keeps_world_point_under_cursor_fixed() {
        let vp = [1000.0, 800.0];
        let cursor = [260.0, 540.0];
        let cam = Camera::fit([12000.0, 9000.0], vp);
        let before = cam.from_px(cursor, vp);
        let zoomed = cam.zoom_at(1.8, cursor, vp, 0.005, 5.0);
        let after = zoomed.from_px(cursor, vp);
        assert!((after[0] - before[0]).abs() < 1e-2);
        assert!((after[1] - before[1]).abs() < 1e-2);
    }
}
