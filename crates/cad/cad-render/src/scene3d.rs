//! 緻密な建築 3D シーンの Pure Core（`cad_plan` 非依存・決定論）。
//!
//! 座標系は建築標準の **Z-up・単位 mm**（x = 東, y = 北, z = 高さ）。
//! - `opaque`: 壁・スラブ・サッシ枠・ドア枠/扉パネル・地盤（Shadow Map 投影対象）
//! - `glass`: 窓ガラス（Fresnel 反射＋透過、Shadow Map 非投影）
//! - `edges`: 壁稜線・開口縁・スラブ輪郭・地盤グリッド（建築エッジ線）

use bytemuck::{Pod, Zeroable};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Render3dStyle {
    /// 建築白模型（マットな白＋柔らかい影＋くっきりしたエッジ線）
    #[default]
    WhiteModel,
    /// 建築ビジュアライゼーション寄り（外壁・内壁・床・アルミサッシ・建具の色分け＋PBR質感）
    ArchitecturalPbr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SunPreset {
    Morning,
    #[default]
    Noon,
    Evening,
}

impl SunPreset {
    pub const ALL: [Self; 3] = [Self::Morning, Self::Noon, Self::Evening];

    pub fn label(self) -> &'static str {
        match self {
            Self::Morning => "朝",
            Self::Noon => "昼",
            Self::Evening => "夕",
        }
    }

    pub fn sun(self) -> SunLight {
        match self {
            Self::Morning => SunLight {
                azimuth_deg: 115.0,
                elevation_deg: 30.0,
                color: [1.0, 0.94, 0.84],
                intensity: 1.25,
            },
            Self::Noon => SunLight {
                azimuth_deg: 155.0,
                elevation_deg: 54.0,
                color: [1.0, 0.98, 0.94],
                intensity: 1.35,
            },
            Self::Evening => SunLight {
                azimuth_deg: 235.0,
                elevation_deg: 24.0,
                color: [1.0, 0.82, 0.64],
                intensity: 1.25,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SunLight {
    /// 方位角（度、0 = 北, 90 = 東, 180 = 南, 270 = 西）
    pub azimuth_deg: f32,
    /// 太陽高度角（度、5〜85）
    pub elevation_deg: f32,
    pub color: [f32; 3],
    pub intensity: f32,
}

impl SunLight {
    /// 光源へ向かう正規化ベクトル（Z-up: +X = 東, +Y = 北, +Z = 上）
    pub fn direction_to_sun(self) -> [f32; 3] {
        let az = self.azimuth_deg.to_radians();
        let el = self.elevation_deg.clamp(5.0, 85.0).to_radians();
        let ce = el.cos();
        normalize3([ce * az.sin(), ce * az.cos(), el.sin()])
    }

    /// シーン境界をぴったり包む Shadow Map 用正射影 View-Projection 行列（列優先 4×4）
    pub fn light_view_proj(self, bounds_min: [f32; 3], bounds_max: [f32; 3]) -> [[f32; 4]; 4] {
        let center = [
            (bounds_min[0] + bounds_max[0]) * 0.5,
            (bounds_min[1] + bounds_max[1]) * 0.5,
            (bounds_min[2] + bounds_max[2]) * 0.5,
        ];
        let ext = [
            (bounds_max[0] - bounds_min[0]) * 0.5,
            (bounds_max[1] - bounds_min[1]) * 0.5,
            (bounds_max[2] - bounds_min[2]) * 0.5,
        ];
        let radius = (ext[0] * ext[0] + ext[1] * ext[1] + ext[2] * ext[2])
            .sqrt()
            .max(1000.0);
        let dir = self.direction_to_sun();
        let eye = [
            center[0] + dir[0] * radius * 2.5,
            center[1] + dir[1] * radius * 2.5,
            center[2] + dir[2] * radius * 2.5,
        ];
        let up = if dir[2].abs() > 0.98 {
            [0.0, 1.0, 0.0]
        } else {
            [0.0, 0.0, 1.0]
        };
        let view = look_at(eye, center, up);
        let pad = radius * 1.25;
        let proj = ortho_wgpu(-pad, pad, -pad, pad, 100.0, radius * 6.0);
        mul_mat4(proj, view)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct MeshVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 4],
    /// `[roughness, metallic, ao_hint, is_glass]`
    pub material: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct EdgeVertex {
    pub position: [f32; 3],
    pub color: [f32; 4],
}

#[derive(Debug, Clone)]
pub struct Scene3d {
    pub opaque_vertices: Vec<MeshVertex>,
    pub opaque_indices: Vec<u32>,
    pub glass_vertices: Vec<MeshVertex>,
    pub glass_indices: Vec<u32>,
    pub edge_vertices: Vec<EdgeVertex>,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub floor_names: Vec<String>,
}

impl Default for Scene3d {
    fn default() -> Self {
        Self {
            opaque_vertices: Vec::new(),
            opaque_indices: Vec::new(),
            glass_vertices: Vec::new(),
            glass_indices: Vec::new(),
            edge_vertices: Vec::new(),
            bounds_min: [f32::INFINITY; 3],
            bounds_max: [f32::NEG_INFINITY; 3],
            floor_names: Vec::new(),
        }
    }
}

impl Scene3d {
    pub fn is_empty(&self) -> bool {
        self.opaque_indices.is_empty() && self.glass_indices.is_empty()
    }

    pub fn safe_bounds(&self) -> ([f32; 3], [f32; 3]) {
        if self.bounds_min[0].is_finite() && self.bounds_max[0].is_finite() {
            (self.bounds_min, self.bounds_max)
        } else {
            ([-5000.0, -5000.0, 0.0], [5000.0, 5000.0, 3000.0])
        }
    }

    fn expand_bounds(&mut self, p: [f32; 3]) {
        for i in 0..3 {
            self.bounds_min[i] = self.bounds_min[i].min(p[i]);
            self.bounds_max[i] = self.bounds_max[i].max(p[i]);
        }
    }

    pub fn push_edge(&mut self, a: [f32; 3], b: [f32; 3], color: [f32; 4]) {
        self.edge_vertices.push(EdgeVertex { position: a, color });
        self.edge_vertices.push(EdgeVertex { position: b, color });
    }

    fn push_quad(
        vertices: &mut Vec<MeshVertex>,
        indices: &mut Vec<u32>,
        pts: [[f32; 3]; 4],
        normal: [f32; 3],
        color: [f32; 4],
        material: [f32; 4],
    ) {
        let base = vertices.len() as u32;
        for position in pts {
            vertices.push(MeshVertex {
                position,
                normal,
                color,
                material,
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// 4 点の底面 `foot`（反時計回り）と高さ `[z0, z1]` から 6 面ボックスを追加する。
    /// `edge_color` を指定すると 12 本の建築エッジ線も同時に追加する。
    #[allow(clippy::too_many_arguments)]
    pub fn push_prism_box(
        &mut self,
        foot: [[f32; 2]; 4],
        z0: f32,
        z1: f32,
        color: [f32; 4],
        material: [f32; 4],
        is_glass: bool,
        edge_color: Option<[f32; 4]>,
    ) {
        if z1 <= z0 + 1e-3 {
            return;
        }
        let b = [
            [foot[0][0], foot[0][1], z0],
            [foot[1][0], foot[1][1], z0],
            [foot[2][0], foot[2][1], z0],
            [foot[3][0], foot[3][1], z0],
        ];
        let t = [
            [foot[0][0], foot[0][1], z1],
            [foot[1][0], foot[1][1], z1],
            [foot[2][0], foot[2][1], z1],
            [foot[3][0], foot[3][1], z1],
        ];
        for p in b.iter().chain(t.iter()) {
            self.expand_bounds(*p);
        }
        let (verts, idxs) = if is_glass {
            (&mut self.glass_vertices, &mut self.glass_indices)
        } else {
            (&mut self.opaque_vertices, &mut self.opaque_indices)
        };
        // 底面の向きを確認し、常に外向き法線になるように並べる
        let signed = (foot[1][0] - foot[0][0]) * (foot[2][1] - foot[0][1])
            - (foot[1][1] - foot[0][1]) * (foot[2][0] - foot[0][0]);
        let ccw = signed >= 0.0;
        let (b, t) = if ccw {
            (b, t)
        } else {
            ([b[0], b[3], b[2], b[1]], [t[0], t[3], t[2], t[1]])
        };
        // 天面 (+Z)
        Self::push_quad(verts, idxs, t, [0.0, 0.0, 1.0], color, material);
        // 底面 (-Z)
        Self::push_quad(
            verts,
            idxs,
            [b[0], b[3], b[2], b[1]],
            [0.0, 0.0, -1.0],
            color,
            material,
        );
        // 4 側面（外向き法線）
        for i in 0..4 {
            let j = (i + 1) % 4;
            let p0 = b[i];
            let p1 = b[j];
            let p2 = t[j];
            let p3 = t[i];
            let e1 = sub3(p1, p0);
            let e2 = sub3(p3, p0);
            let n = normalize3(cross3(e1, e2));
            Self::push_quad(verts, idxs, [p0, p1, p2, p3], n, color, material);
        }
        if let Some(ec) = edge_color {
            for i in 0..4 {
                let j = (i + 1) % 4;
                self.push_edge(b[i], b[j], ec);
                self.push_edge(t[i], t[j], ec);
                self.push_edge(b[i], t[i], ec);
            }
        }
    }

    /// 多角形スラブ（床・天井）を押し出し追加する（耳切り三角形分割）。
    #[allow(clippy::too_many_arguments)]
    pub fn push_polygon_slab(
        &mut self,
        poly: &[[f32; 2]],
        z0: f32,
        z1: f32,
        color: [f32; 4],
        material: [f32; 4],
        edge_color: Option<[f32; 4]>,
    ) {
        if poly.len() < 3 || z1 <= z0 + 1e-3 {
            return;
        }
        // 重複頂点（閉じた末尾重複含む）と共線頂点を除いて ear_clip_2d の欠落を防ぐ
        let mut ring: Vec<[f32; 2]> = Vec::with_capacity(poly.len());
        for &p in poly {
            if !p[0].is_finite() || !p[1].is_finite() {
                continue;
            }
            if ring
                .last()
                .is_none_or(|prev| (p[0] - prev[0]).hypot(p[1] - prev[1]) > 1e-2)
            {
                ring.push(p);
            }
        }
        while ring.len() >= 2
            && (ring[0][0] - ring[ring.len() - 1][0]).hypot(ring[0][1] - ring[ring.len() - 1][1])
                <= 1e-2
        {
            ring.pop();
        }
        // 共線頂点の除去
        let mut cleaned: Vec<[f32; 2]> = Vec::with_capacity(ring.len());
        for i in 0..ring.len() {
            let prev = ring[(i + ring.len() - 1) % ring.len()];
            let curr = ring[i];
            let next = ring[(i + 1) % ring.len()];
            let cross = (curr[0] - prev[0]) * (next[1] - curr[1])
                - (curr[1] - prev[1]) * (next[0] - curr[0]);
            if cross.abs() > 1e-2 {
                cleaned.push(curr);
            }
        }
        if cleaned.len() >= 3 {
            ring = cleaned;
        }
        if ring.len() < 3 {
            return;
        }
        if signed_area_2d(&ring) < 0.0 {
            ring.reverse();
        }
        for p in &ring {
            self.expand_bounds([p[0], p[1], z0]);
            self.expand_bounds([p[0], p[1], z1]);
        }
        let tris = ear_clip_2d(&ring);
        // 天面 (+Z)
        let top_base = self.opaque_vertices.len() as u32;
        for p in &ring {
            self.opaque_vertices.push(MeshVertex {
                position: [p[0], p[1], z1],
                normal: [0.0, 0.0, 1.0],
                color,
                material,
            });
        }
        for [a, b, c] in &tris {
            self.opaque_indices
                .extend_from_slice(&[top_base + *a, top_base + *b, top_base + *c]);
        }
        // 底面 (-Z)
        let bot_base = self.opaque_vertices.len() as u32;
        for p in &ring {
            self.opaque_vertices.push(MeshVertex {
                position: [p[0], p[1], z0],
                normal: [0.0, 0.0, -1.0],
                color,
                material,
            });
        }
        for [a, b, c] in &tris {
            self.opaque_indices
                .extend_from_slice(&[bot_base + *a, bot_base + *c, bot_base + *b]);
        }
        // 外周側面
        let n = ring.len();
        for i in 0..n {
            let j = (i + 1) % n;
            let p0 = [ring[i][0], ring[i][1], z0];
            let p1 = [ring[j][0], ring[j][1], z0];
            let p2 = [ring[j][0], ring[j][1], z1];
            let p3 = [ring[i][0], ring[i][1], z1];
            let normal = normalize3(cross3(sub3(p1, p0), sub3(p3, p0)));
            Self::push_quad(
                &mut self.opaque_vertices,
                &mut self.opaque_indices,
                [p0, p1, p2, p3],
                normal,
                color,
                material,
            );
            if let Some(ec) = edge_color {
                self.push_edge(p3, p2, ec);
            }
        }
    }

    /// 窓開口に 4 辺アルミサッシ枠＋中央の半透明ガラス板（＋中桟）を生成する。
    #[allow(clippy::too_many_arguments)]
    pub fn push_window_assembly(
        &mut self,
        origin: [f32; 2],
        u: [f32; 2],
        n: [f32; 2],
        width: f32,
        thickness: f32,
        z0: f32,
        z1: f32,
        frame_color: [f32; 4],
        glass_color: [f32; 4],
        edge_color: Option<[f32; 4]>,
    ) {
        let height = z1 - z0;
        if width < 120.0 || height < 120.0 {
            return;
        }
        let frame_w = 45.0_f32.min(width * 0.12).min(height * 0.12);
        let frame_d = (thickness * 0.65).clamp(45.0, 90.0);
        let glass_d = 16.0_f32;
        let frame_mat = [0.32, 0.72, 1.0, 0.0];
        let glass_mat = [0.06, 0.12, 1.0, 1.0];

        let rect = |s0: f32, s1: f32, d: f32| {
            let hd = d * 0.5;
            let pt = |s: f32, k: f32| {
                [
                    origin[0] + u[0] * s + n[0] * k,
                    origin[1] + u[1] * s + n[1] * k,
                ]
            };
            [pt(s0, -hd), pt(s1, -hd), pt(s1, hd), pt(s0, hd)]
        };

        // 上下枠
        self.push_prism_box(
            rect(0.0, width, frame_d),
            z0,
            z0 + frame_w,
            frame_color,
            frame_mat,
            false,
            edge_color,
        );
        self.push_prism_box(
            rect(0.0, width, frame_d),
            z1 - frame_w,
            z1,
            frame_color,
            frame_mat,
            false,
            edge_color,
        );
        // 左右枠
        self.push_prism_box(
            rect(0.0, frame_w, frame_d),
            z0 + frame_w,
            z1 - frame_w,
            frame_color,
            frame_mat,
            false,
            edge_color,
        );
        self.push_prism_box(
            rect(width - frame_w, width, frame_d),
            z0 + frame_w,
            z1 - frame_w,
            frame_color,
            frame_mat,
            false,
            edge_color,
        );
        // 幅 1200mm 以上なら引き違い中央縦框を 1 本追加して建築ディテールを上げる
        if width >= 1200.0 {
            let mid = width * 0.5;
            let mullion = 28.0_f32;
            self.push_prism_box(
                rect(mid - mullion * 0.5, mid + mullion * 0.5, frame_d * 0.75),
                z0 + frame_w,
                z1 - frame_w,
                frame_color,
                frame_mat,
                false,
                edge_color,
            );
        }
        // 半透明ガラス板
        self.push_prism_box(
            rect(frame_w, width - frame_w, glass_d),
            z0 + frame_w,
            z1 - frame_w,
            glass_color,
            glass_mat,
            true,
            None,
        );
    }

    /// ドア開口に 3 辺枠＋扉パネルを生成する。
    #[allow(clippy::too_many_arguments)]
    pub fn push_door_assembly(
        &mut self,
        origin: [f32; 2],
        u: [f32; 2],
        n: [f32; 2],
        width: f32,
        thickness: f32,
        z0: f32,
        z1: f32,
        frame_color: [f32; 4],
        panel_color: [f32; 4],
        edge_color: Option<[f32; 4]>,
    ) {
        let height = z1 - z0;
        if width < 120.0 || height < 200.0 {
            return;
        }
        let frame_w = 36.0_f32.min(width * 0.1);
        let frame_d = (thickness * 0.85).clamp(50.0, 120.0);
        let panel_d = 38.0_f32;
        let frame_mat = [0.55, 0.15, 1.0, 0.0];
        let panel_mat = [0.68, 0.04, 1.0, 0.0];

        let rect = |s0: f32, s1: f32, d: f32| {
            let hd = d * 0.5;
            let pt = |s: f32, k: f32| {
                [
                    origin[0] + u[0] * s + n[0] * k,
                    origin[1] + u[1] * s + n[1] * k,
                ]
            };
            [pt(s0, -hd), pt(s1, -hd), pt(s1, hd), pt(s0, hd)]
        };

        // 上枠＋左右枠
        self.push_prism_box(
            rect(0.0, width, frame_d),
            z1 - frame_w,
            z1,
            frame_color,
            frame_mat,
            false,
            edge_color,
        );
        self.push_prism_box(
            rect(0.0, frame_w, frame_d),
            z0,
            z1 - frame_w,
            frame_color,
            frame_mat,
            false,
            edge_color,
        );
        self.push_prism_box(
            rect(width - frame_w, width, frame_d),
            z0,
            z1 - frame_w,
            frame_color,
            frame_mat,
            false,
            edge_color,
        );
        // 扉パネル（枠の内側にわずかに奥まって収まる）
        self.push_prism_box(
            rect(frame_w + 2.0, width - frame_w - 2.0, panel_d),
            z0 + 4.0,
            z1 - frame_w - 2.0,
            panel_color,
            panel_mat,
            false,
            edge_color,
        );
    }

    /// 敷地地盤プレート＋建築グリッド線を Z=0 の下に敷く。
    pub fn push_ground_and_grid(
        &mut self,
        bounds_min: [f32; 3],
        bounds_max: [f32; 3],
        ground_color: [f32; 4],
        grid_color: [f32; 4],
    ) {
        let cx = (bounds_min[0] + bounds_max[0]) * 0.5;
        let cy = (bounds_min[1] + bounds_max[1]) * 0.5;
        let span = (bounds_max[0] - bounds_min[0])
            .max(bounds_max[1] - bounds_min[1])
            .max(6000.0);
        let half = span * 0.95;
        let foot = [
            [cx - half, cy - half],
            [cx + half, cy - half],
            [cx + half, cy + half],
            [cx - half, cy + half],
        ];
        // 地盤は z = [-40, -2] に敷いて 1F スラブ（z=0）と Z-fighting しないようにする
        let saved_min = self.bounds_min;
        let saved_max = self.bounds_max;
        self.push_prism_box(
            foot,
            -40.0,
            -2.0,
            ground_color,
            [0.92, 0.0, 0.95, 0.0],
            false,
            None,
        );
        // カメラ fit 境界は建物本体基準を保つ
        self.bounds_min = saved_min;
        self.bounds_max = saved_max;

        let step = 1000.0_f32;
        let x0 = ((cx - half) / step).ceil() * step;
        let x1 = ((cx + half) / step).floor() * step;
        let y0 = ((cy - half) / step).ceil() * step;
        let y1 = ((cy + half) / step).floor() * step;
        let mut x = x0;
        while x <= x1 {
            self.push_edge([x, cy - half, 0.0], [x, cy + half, 0.0], grid_color);
            x += step;
        }
        let mut y = y0;
        while y <= y1 {
            self.push_edge([cx - half, y, 0.0], [cx + half, y, 0.0], grid_color);
            y += step;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera3d {
    pub target: [f32; 3],
    /// 水平角（ラジアン、0 = +X 東側から見る、-45° = 南東）
    pub yaw: f32,
    /// 仰角（ラジアン、0.1〜1.48）
    pub pitch: f32,
    /// ターゲットからの距離 (mm)
    pub distance: f32,
    pub perspective: bool,
    pub fov_y_rad: f32,
}

impl Camera3d {
    pub fn fit_bounds(bounds_min: [f32; 3], bounds_max: [f32; 3], perspective: bool) -> Self {
        let target = [
            (bounds_min[0] + bounds_max[0]) * 0.5,
            (bounds_min[1] + bounds_max[1]) * 0.5,
            (bounds_min[2] + bounds_max[2]) * 0.5,
        ];
        let ext = [
            (bounds_max[0] - bounds_min[0]) * 0.5,
            (bounds_max[1] - bounds_min[1]) * 0.5,
            (bounds_max[2] - bounds_min[2]) * 0.5,
        ];
        let radius = (ext[0] * ext[0] + ext[1] * ext[1] + ext[2] * ext[2])
            .sqrt()
            .max(2000.0);
        Self {
            target,
            yaw: -0.78,  // 南東（建築パースの王道アングル）
            pitch: 0.56, // 俯角 ~32°
            distance: radius * 2.75,
            perspective,
            fov_y_rad: 36.0_f32.to_radians(),
        }
    }

    pub fn eye(self) -> [f32; 3] {
        let cp = self.pitch.cos();
        [
            self.target[0] + self.distance * cp * self.yaw.cos(),
            self.target[1] + self.distance * cp * self.yaw.sin(),
            self.target[2] + self.distance * self.pitch.sin(),
        ]
    }

    pub fn orbit(self, delta_yaw: f32, delta_pitch: f32) -> Self {
        Self {
            yaw: self.yaw - delta_yaw,
            pitch: (self.pitch + delta_pitch).clamp(0.08, 1.48),
            ..self
        }
    }

    pub fn pan(self, delta_x_px: f32, delta_y_px: f32, viewport_h_px: f32) -> Self {
        let h = viewport_h_px.max(1.0);
        let world_per_px = (2.0 * self.distance * (self.fov_y_rad * 0.5).tan()) / h;
        let eye = self.eye();
        let forward = normalize3(sub3(self.target, eye));
        let right = normalize3(cross3(forward, [0.0, 0.0, 1.0]));
        let up = normalize3(cross3(right, forward));
        let dx = -delta_x_px * world_per_px;
        let dy = delta_y_px * world_per_px;
        Self {
            target: [
                self.target[0] + right[0] * dx + up[0] * dy,
                self.target[1] + right[1] * dx + up[1] * dy,
                self.target[2] + right[2] * dx + up[2] * dy,
            ],
            ..self
        }
    }

    pub fn zoom(self, factor: f32) -> Self {
        if !factor.is_finite() || factor <= 0.0 {
            return self;
        }
        Self {
            distance: (self.distance / factor).clamp(1500.0, 250_000.0),
            ..self
        }
    }

    pub fn view_proj(self, aspect: f32) -> [[f32; 4]; 4] {
        let aspect = aspect.max(0.1);
        let view = look_at(self.eye(), self.target, [0.0, 0.0, 1.0]);
        let near = (self.distance * 0.02).max(50.0);
        let far = (self.distance * 8.0).max(120_000.0);
        let proj = if self.perspective {
            perspective_wgpu(self.fov_y_rad, aspect, near, far)
        } else {
            let half_h = self.distance * (self.fov_y_rad * 0.5).tan();
            let half_w = half_h * aspect;
            ortho_wgpu(-half_w, half_w, -half_h, half_h, -far * 0.5, far)
        };
        mul_mat4(proj, view)
    }
}

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = dot3(v, v).sqrt();
    if len < 1e-8 {
        [0.0, 0.0, 1.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

fn look_at(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> [[f32; 4]; 4] {
    let f = normalize3(sub3(target, eye));
    let s = normalize3(cross3(f, up));
    let u = cross3(s, f);
    [
        [s[0], u[0], -f[0], 0.0],
        [s[1], u[1], -f[1], 0.0],
        [s[2], u[2], -f[2], 0.0],
        [-dot3(s, eye), -dot3(u, eye), dot3(f, eye), 1.0],
    ]
}

/// WebGPU NDC (Z in 0..1) 向けの右手透視投影行列（列優先）
fn perspective_wgpu(fov_y_rad: f32, aspect: f32, near: f32, far: f32) -> [[f32; 4]; 4] {
    let f = 1.0 / (fov_y_rad * 0.5).tan();
    let nf = 1.0 / (near - far);
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, far * nf, -1.0],
        [0.0, 0.0, far * near * nf, 0.0],
    ]
}

/// WebGPU NDC (Z in 0..1) 向けの右手正射影行列（列優先）
fn ortho_wgpu(left: f32, right: f32, bottom: f32, top: f32, near: f32, far: f32) -> [[f32; 4]; 4] {
    let rl = 1.0 / (right - left);
    let tb = 1.0 / (top - bottom);
    let nf = 1.0 / (near - far);
    [
        [2.0 * rl, 0.0, 0.0, 0.0],
        [0.0, 2.0 * tb, 0.0, 0.0],
        [0.0, 0.0, nf, 0.0],
        [-(right + left) * rl, -(top + bottom) * tb, near * nf, 1.0],
    ]
}

fn mul_mat4(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0_f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] =
                a[0][r] * b[c][0] + a[1][r] * b[c][1] + a[2][r] * b[c][2] + a[3][r] * b[c][3];
        }
    }
    out
}

fn signed_area_2d(poly: &[[f32; 2]]) -> f32 {
    let mut area = 0.0;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        area += a[0] * b[1] - b[0] * a[1];
    }
    area * 0.5
}

fn ear_clip_2d(poly: &[[f32; 2]]) -> Vec<[u32; 3]> {
    let n = poly.len();
    if n < 3 {
        return Vec::new();
    }
    let mut idx: Vec<usize> = (0..n).collect();
    let mut out = Vec::with_capacity(n - 2);
    let mut guard = n * n;
    while idx.len() > 3 && guard > 0 {
        guard -= 1;
        let m = idx.len();
        let mut clipped = false;
        for i in 0..m {
            let prev = idx[(i + m - 1) % m];
            let curr = idx[i];
            let next = idx[(i + 1) % m];
            let (a, b, c) = (poly[prev], poly[curr], poly[next]);
            let cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if cross <= 1e-6 {
                continue;
            }
            let has_inside = idx
                .iter()
                .any(|&k| k != prev && k != curr && k != next && point_in_tri_2d(poly[k], a, b, c));
            if !has_inside {
                out.push([prev as u32, curr as u32, next as u32]);
                idx.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break;
        }
    }
    if idx.len() == 3 {
        out.push([idx[0] as u32, idx[1] as u32, idx[2] as u32]);
    }
    out
}

fn point_in_tri_2d(p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> bool {
    let sign = |p1: [f32; 2], p2: [f32; 2], p3: [f32; 2]| {
        (p1[0] - p3[0]) * (p2[1] - p3[1]) - (p2[0] - p3[0]) * (p1[1] - p3[1])
    };
    let d1 = sign(p, a, b);
    let d2 = sign(p, b, c);
    let d3 = sign(p, c, a);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_assembly_emits_opaque_sash_and_translucent_glass() {
        let mut s = Scene3d::default();
        s.push_window_assembly(
            [0.0, 0.0],
            [1.0, 0.0],
            [0.0, 1.0],
            1650.0,
            150.0,
            900.0,
            2100.0,
            [0.25, 0.27, 0.3, 1.0],
            [0.65, 0.82, 0.94, 0.35],
            Some([0.1, 0.1, 0.1, 0.5]),
        );
        // 4 辺枠 + 中央縦框 = 5 ボックス（各 36 index）
        assert_eq!(s.opaque_indices.len(), 5 * 36);
        // ガラス板 1 ボックス
        assert_eq!(s.glass_indices.len(), 36);
        assert!(!s.edge_vertices.is_empty());
    }

    #[test]
    fn camera3d_orbit_and_view_proj_produce_finite_matrices() {
        let cam = Camera3d::fit_bounds([0.0, 0.0, 0.0], [10000.0, 8000.0, 6000.0], true);
        let moved = cam.orbit(0.3, 0.2).pan(10.0, -5.0, 800.0).zoom(1.4);
        let vp = moved.view_proj(1.5);
        assert!(vp.iter().flatten().all(|v| v.is_finite()));
        let sun_vp = SunPreset::Noon
            .sun()
            .light_view_proj([0.0, 0.0, 0.0], [10000.0, 8000.0, 6000.0]);
        assert!(sun_vp.iter().flatten().all(|v| v.is_finite()));
    }
}
