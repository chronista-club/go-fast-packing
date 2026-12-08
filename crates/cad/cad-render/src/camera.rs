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
}
