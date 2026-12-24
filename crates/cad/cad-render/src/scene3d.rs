//! 緻密な建築 3D シーンの Pure Core（`cad_plan` 非依存・決定論）。
//!
//! 座標系は建築標準の **Z-up・単位 mm**（x = 東, y = 北, z = 高さ）。
//! - `opaque`: 壁・スラブ・サッシ枠・ドア枠/扉パネル・地盤（Shadow Map 投影対象）
//! - `glass`: 窓ガラス（Fresnel 反射＋透過、Shadow Map 非投影）
//! - `edges`: 壁稜線・開口縁・スラブ輪郭・地盤グリッド（建築エッジ線）

use bytemuck::{Pod, Zeroable};

/// 3D 表現スタイル（3 モード構成）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Render3dStyle {
    /// 建築白模型（平行投影既定・マットな白＋柔らかい影＋くっきりしたエッジ線）
    #[default]
    WhiteModel,
    /// スタディ（平行投影既定・外壁/内壁/床/建具の色分け PBR＋控えめエッジ線）
    ArchitecturalPbr,
    /// 写実パース（透視投影既定・プロシージャル建築素材＋物理ベース空ドーム＋ソフト影）
    PhotorealPersp,
}

impl Render3dStyle {
    pub const ALL: [Self; 3] = [
        Self::WhiteModel,
        Self::ArchitecturalPbr,
        Self::PhotorealPersp,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::WhiteModel => "白模型",
            Self::ArchitecturalPbr => "スタディ",
            Self::PhotorealPersp => "写実パース",
        }
    }

    pub fn default_perspective(self) -> bool {
        matches!(self, Self::PhotorealPersp)
    }

    pub fn shader_mode(self) -> f32 {
        match self {
            Self::WhiteModel => 0.0,
            Self::ArchitecturalPbr => 1.0,
            Self::PhotorealPersp => 2.0,
        }
    }
}

/// WGSL ライブマテリアル 1 部位分（`cad_plan` 非依存の Pure Core 転送型）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialSlotUniform {
    /// `[srgb.r, srgb.g, srgb.b, finish_id]`
    pub color_finish: [f32; 4],
    /// `[roughness, grain, scale, metallic]`
    pub params: [f32; 4],
}

/// 4 部位（外壁 / 内壁 / 床 / サッシ）のライブマテリアル Uniform 束。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Materials3dUniform {
    pub exterior: MaterialSlotUniform,
    pub interior: MaterialSlotUniform,
    pub floor: MaterialSlotUniform,
    pub frame: MaterialSlotUniform,
}

impl Default for Materials3dUniform {
    fn default() -> Self {
        Self {
            exterior: MaterialSlotUniform {
                color_finish: [0.892, 0.884, 0.868, 0.0],
                params: [0.76, 0.45, 1.0, 0.0],
            },
            interior: MaterialSlotUniform {
                color_finish: [0.944, 0.941, 0.936, 0.0],
                params: [0.84, 0.25, 1.0, 0.0],
            },
            floor: MaterialSlotUniform {
                color_finish: [0.776, 0.686, 0.584, 3.0],
                params: [0.42, 0.50, 1.0, 0.0],
            },
            frame: MaterialSlotUniform {
                color_finish: [0.184, 0.197, 0.216, 2.0],
                params: [0.30, 0.20, 1.0, 0.78],
            },
        }
    }
}

/// WGSL プロシージャル素材 ID（`MeshVertex::material[3]` に格納）。
pub mod material_id {
    pub const GENERIC: f32 = 0.0;
    pub const EXTERIOR_STUCCO: f32 = 1.0;
    pub const INTERIOR_WALL: f32 = 2.0;
    pub const OAK_FLOOR: f32 = 3.0;
    pub const TILE: f32 = 4.0;
    pub const TATAMI: f32 = 5.0;
    pub const STONE: f32 = 6.0;
    pub const WOOD_DOOR: f32 = 7.0;
    pub const ALUMINUM: f32 = 8.0;
    pub const GROUND: f32 = 9.0;
    pub const GLASS: f32 = 10.0;
}

/// 建築 3D カメラの視点プリセット。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CameraPreset {
    /// 鳥瞰（俯角 ~32°）
    #[default]
    Birdseye,
    /// アイレベル（GL+1500mm 付近から見上げる建築パース視点）
    EyeLevel,
}

impl CameraPreset {
    pub const ALL: [Self; 2] = [Self::Birdseye, Self::EyeLevel];

    pub fn label(self) -> &'static str {
        match self {
            Self::Birdseye => "鳥瞰",
            Self::EyeLevel => "アイレベル",
        }
    }
}

/// 透視投影時の焦点距離（35mm フルサイズ換算）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LensMm {
    Wide24,
    #[default]
    Standard35,
    Tele50,
}

impl LensMm {
    pub fn label(self) -> &'static str {
        match self {
            Self::Wide24 => "24mm",
            Self::Standard35 => "35mm",
            Self::Tele50 => "50mm",
        }
    }

    pub fn fov_y_rad(self) -> f32 {
        match self {
            Self::Wide24 => 53.0_f32.to_radians(),
            Self::Standard35 => 37.8_f32.to_radians(),
            Self::Tele50 => 27.0_f32.to_radians(),
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Wide24 => Self::Standard35,
            Self::Standard35 => Self::Tele50,
            Self::Tele50 => Self::Wide24,
        }
    }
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
                true_elevation_deg: 30.0,
                color: [1.0, 0.94, 0.84],
                intensity: 1.25,
            },
            Self::Noon => SunLight {
                azimuth_deg: 155.0,
                elevation_deg: 54.0,
                true_elevation_deg: 54.0,
                color: [1.0, 0.98, 0.94],
                intensity: 1.35,
            },
            Self::Evening => SunLight {
                azimuth_deg: 235.0,
                elevation_deg: 24.0,
                true_elevation_deg: 10.0,
                color: [1.0, 0.82, 0.64],
                intensity: 1.25,
            },
        }
    }
}

/// 敷地の地理座標・タイムゾーン・真北方位（`cad_plan` 非依存の Pure Core 型）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolarLocation {
    /// 緯度（度、-89.9..=89.9、北緯が正）
    pub lat_deg: f32,
    /// 経度（度、-180.0..=180.0、東経が正）
    pub lon_deg: f32,
    /// UTC オフセット（時間、-12.0..=14.0、JST = +9.0）
    pub tz_offset_hours: f32,
    /// 図面 +Y 軸に対する真北の時計回り角度（度、0.0 = +Y が真北）
    pub north_deg: f32,
}

impl Default for SolarLocation {
    /// 既定値: 東京駅付近（北緯 35.6812°, 東経 139.7671°, JST +9.0, +Y = 真北）
    fn default() -> Self {
        Self {
            lat_deg: 35.6812,
            lon_deg: 139.7671,
            tz_offset_hours: 9.0,
            north_deg: 0.0,
        }
    }
}

impl SolarLocation {
    /// 非有限値を既定値で補正し、物理的に妥当な範囲へクランプする。
    pub fn sanitized(self) -> Self {
        let d = Self::default();
        let lat = if self.lat_deg.is_finite() {
            self.lat_deg.clamp(-89.9, 89.9)
        } else {
            d.lat_deg
        };
        let lon = if self.lon_deg.is_finite() {
            self.lon_deg.clamp(-180.0, 180.0)
        } else {
            d.lon_deg
        };
        let tz = if self.tz_offset_hours.is_finite() {
            self.tz_offset_hours.clamp(-12.0, 14.0)
        } else {
            d.tz_offset_hours
        };
        let north = if self.north_deg.is_finite() {
            self.north_deg.rem_euclid(360.0)
        } else {
            d.north_deg
        };
        Self {
            lat_deg: lat,
            lon_deg: lon,
            tz_offset_hours: tz,
            north_deg: north,
        }
    }

    /// フレームキャッシュ比較用のビット表現。
    pub fn bits(self) -> [u32; 4] {
        let s = self.sanitized();
        [
            s.lat_deg.to_bits(),
            s.lon_deg.to_bits(),
            s.tz_offset_hours.to_bits(),
            s.north_deg.to_bits(),
        ]
    }
}

/// 建築日照検討の代表 4 季節（春分・夏至・秋分・冬至）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SolarSeason {
    SpringEquinox,
    #[default]
    SummerSolstice,
    AutumnEquinox,
    WinterSolstice,
}

impl SolarSeason {
    pub const ALL: [Self; 4] = [
        Self::SpringEquinox,
        Self::SummerSolstice,
        Self::AutumnEquinox,
        Self::WinterSolstice,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::SpringEquinox => "春分",
            Self::SummerSolstice => "夏至",
            Self::AutumnEquinox => "秋分",
            Self::WinterSolstice => "冬至",
        }
    }

    pub fn month_day(self) -> (u8, u8) {
        match self {
            Self::SpringEquinox => (3, 20),
            Self::SummerSolstice => (6, 21),
            Self::AutumnEquinox => (9, 23),
            Self::WinterSolstice => (12, 21),
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::SpringEquinox => Self::SummerSolstice,
            Self::SummerSolstice => Self::AutumnEquinox,
            Self::AutumnEquinox => Self::WinterSolstice,
            Self::WinterSolstice => Self::SpringEquinox,
        }
    }
}

/// 現地標準時の日付と時刻（平年 365 日ベース）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolarDateTime {
    pub month: u8,
    pub day: u8,
    /// 現地標準時（時間、0.0..24.0。例: 13.5 = 13:30）
    pub hour: f32,
}

impl SolarDateTime {
    pub fn from_season_hour(season: SolarSeason, hour: f32) -> Self {
        let (month, day) = season.month_day();
        Self { month, day, hour }
    }
}

/// 決定論的に算出された太陽位置。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolarPosition {
    /// 真北基準の方位角（度、0 = 北, 90 = 東, 180 = 南, 270 = 西）
    pub true_azimuth_deg: f32,
    /// 図面座標系（+Y 基準、`north_deg` 補正済み）の方位角（度、0..360）
    pub scene_azimuth_deg: f32,
    /// 太陽高度角（度、-90..=90。負は地平線下）
    pub elevation_deg: f32,
    /// 地平線より上にあるか（`elevation_deg > 0.0`）
    pub above_horizon: bool,
}

/// NOAA / Spencer 近似式による決定論的な太陽位置計算（Pure Core・外部クレート非依存）。
pub fn compute_solar_position(loc: SolarLocation, dt: SolarDateTime) -> SolarPosition {
    const DAYS_IN_MONTH: [u8; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let loc = loc.sanitized();
    let month = dt.month.clamp(1, 12) as usize;
    let max_day = DAYS_IN_MONTH[month - 1];
    let day = dt.day.clamp(1, max_day) as usize;
    let doy: usize = DAYS_IN_MONTH[..month - 1]
        .iter()
        .map(|&d| d as usize)
        .sum::<usize>()
        + day;

    let hour = if dt.hour.is_finite() {
        (dt.hour as f64).rem_euclid(24.0)
    } else {
        12.0
    };

    // 年内分数角 gamma (rad)
    let gamma = (2.0 * std::f64::consts::PI / 365.0) * ((doy as f64 - 1.0) + (hour - 12.0) / 24.0);

    // 均時差 (分) — Spencer (1971) / NOAA
    let eqtime = 229.18
        * (0.000075 + 0.001868 * gamma.cos()
            - 0.032077 * gamma.sin()
            - 0.014615 * (2.0 * gamma).cos()
            - 0.040849 * (2.0 * gamma).sin());

    // 太陽赤緯 (rad) — Spencer (1971) / NOAA
    let decl = 0.006918 - 0.399912 * gamma.cos() + 0.070257 * gamma.sin()
        - 0.006758 * (2.0 * gamma).cos()
        + 0.000907 * (2.0 * gamma).sin()
        - 0.002697 * (3.0 * gamma).cos()
        + 0.00148 * (3.0 * gamma).sin();

    // 真太陽時 (分) と時角 (rad)
    let time_offset = eqtime + 4.0 * loc.lon_deg as f64 - 60.0 * loc.tz_offset_hours as f64;
    let tst = hour * 60.0 + time_offset;
    let ha = (tst / 4.0 - 180.0).to_radians();

    let lat = (loc.lat_deg as f64).to_radians();
    let cos_zenith = (lat.sin() * decl.sin() + lat.cos() * decl.cos() * ha.cos()).clamp(-1.0, 1.0);
    let zenith = cos_zenith.acos();
    let elevation_deg = (90.0 - zenith.to_degrees()) as f32;

    // 球面三角法による真北基準の方位角（0 = 北, 90 = 東, 180 = 南, 270 = 西）
    let sin_az = -decl.cos() * ha.sin();
    let cos_az = decl.sin() * lat.cos() - decl.cos() * lat.sin() * ha.cos();
    let true_azimuth_deg = sin_az.atan2(cos_az).to_degrees().rem_euclid(360.0) as f32;
    let scene_azimuth_deg = (true_azimuth_deg + loc.north_deg).rem_euclid(360.0);

    SolarPosition {
        true_azimuth_deg,
        scene_azimuth_deg,
        elevation_deg,
        above_horizon: elevation_deg > 0.0,
    }
}

/// 算出された `SolarPosition` を物理ベースの `SunLight`（色温度・強度・影方向）へ変換する。
pub fn sun_light_from_solar(pos: SolarPosition) -> SunLight {
    let el = if pos.elevation_deg.is_finite() {
        pos.elevation_deg
    } else {
        45.0
    };
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t.clamp(0.0, 1.0);
    let lerp3 = |a: [f32; 3], b: [f32; 3], t: f32| {
        [
            lerp(a[0], b[0], t),
            lerp(a[1], b[1], t),
            lerp(a[2], b[2], t),
        ]
    };

    let (color, intensity) = if el <= -6.0 {
        ([0.35, 0.45, 0.70], 0.22)
    } else if el <= 0.0 {
        let t = (el + 6.0) / 6.0;
        (
            lerp3([0.35, 0.45, 0.70], [1.0, 0.66, 0.42], t),
            lerp(0.22, 0.60, t),
        )
    } else if el <= 15.0 {
        let t = el / 15.0;
        (
            lerp3([1.0, 0.66, 0.42], [1.0, 0.90, 0.78], t),
            lerp(0.60, 1.18, t),
        )
    } else if el <= 45.0 {
        let t = (el - 15.0) / 30.0;
        (
            lerp3([1.0, 0.90, 0.78], [1.0, 0.98, 0.94], t),
            lerp(1.18, 1.35, t),
        )
    } else {
        let t = ((el - 45.0) / 35.0).clamp(0.0, 1.0);
        (
            lerp3([1.0, 0.98, 0.94], [1.0, 0.99, 0.96], t),
            lerp(1.35, 1.40, t),
        )
    };

    SunLight {
        azimuth_deg: if pos.scene_azimuth_deg.is_finite() {
            pos.scene_azimuth_deg.rem_euclid(360.0)
        } else {
            180.0
        },
        elevation_deg: el.clamp(5.0, 85.0),
        true_elevation_deg: el.clamp(-90.0, 90.0),
        color,
        intensity,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SunLight {
    /// 方位角（度、0 = 北, 90 = 東, 180 = 南, 270 = 西）
    pub azimuth_deg: f32,
    /// Shadow Map 投影用の太陽高度角（度、5〜85 にクランプ）
    pub elevation_deg: f32,
    /// 実際の太陽高度角（度、-90〜90。負は地平線下で薄明・夜景・室内灯制御に使用）
    pub true_elevation_deg: f32,
    pub color: [f32; 3],
    pub intensity: f32,
}

impl SunLight {
    /// 実際の太陽高度から大気・照明演出係数 `[evening_warmth, night_factor, interior_glow, sun_disk_vis]` を算出する（Pure Core）。
    pub fn atmosphere_factors(self) -> [f32; 4] {
        let smoothstep = |edge0: f32, edge1: f32, x: f32| {
            let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let el = if self.true_elevation_deg.is_finite() {
            self.true_elevation_deg
        } else if self.elevation_deg.is_finite() {
            self.elevation_deg
        } else {
            45.0
        };

        // ゴールデンアワー〜薄明（-6°..18°、ピーク 4°）の茜色係数
        let eve_rise = smoothstep(18.0, 4.0, el);
        let eve_fade = smoothstep(-7.5, -0.5, el);
        let eve_by_elev = eve_rise * eve_fade;
        let color_diff = self.color[0] - self.color[2];
        let eve_by_color = if color_diff.is_finite() {
            ((color_diff - 0.18) * 5.5).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let evening_warmth = eve_by_elev.max(eve_by_color * eve_fade).clamp(0.0, 1.0);

        // 日没後の夜景係数（+2° で 0.0、-7° で 1.0）
        let night_factor = smoothstep(2.0, -7.0, el);

        // 建築室内照明の自動点灯係数（夕方 14° からじわっと点き、-3° で 1.0）
        let interior_glow = smoothstep(14.0, -3.0, el)
            .max(evening_warmth * 0.45)
            .clamp(0.0, 1.0);

        // 太陽ディスク・Mie 散乱の可視度（地平線下で 0.0）
        let sun_disk_vis = smoothstep(-0.8, 2.0, el);

        [evening_warmth, night_factor, interior_glow, sun_disk_vis]
    }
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
    /// `[roughness, metallic, ao_hint, material_id]`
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
        let frame_mat = [0.30, 0.78, 1.0, material_id::ALUMINUM];
        let glass_mat = [0.06, 0.12, 1.0, material_id::GLASS];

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
        let frame_mat = [0.55, 0.15, 1.0, material_id::WOOD_DOOR];
        let panel_mat = [0.62, 0.04, 1.0, material_id::WOOD_DOOR];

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
    /// `wide_horizon` が true のとき（写実パース等）はアイレベルでも地平線が途切れにくい広い敷地を敷く。
    pub fn push_ground_and_grid(
        &mut self,
        bounds_min: [f32; 3],
        bounds_max: [f32; 3],
        ground_color: [f32; 4],
        grid_color: Option<[f32; 4]>,
        wide_horizon: bool,
    ) {
        let cx = (bounds_min[0] + bounds_max[0]) * 0.5;
        let cy = (bounds_min[1] + bounds_max[1]) * 0.5;
        let span = (bounds_max[0] - bounds_min[0])
            .max(bounds_max[1] - bounds_min[1])
            .max(6000.0);
        let half = if wide_horizon {
            (span * 5.0).max(45_000.0)
        } else {
            span * 0.95
        };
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
            [0.92, 0.0, 0.96, material_id::GROUND],
            false,
            None,
        );
        // カメラ fit 境界は建物本体基準を保つ
        self.bounds_min = saved_min;
        self.bounds_max = saved_max;

        if let Some(gc) = grid_color {
            let grid_half = span * 0.95;
            let step = 1000.0_f32;
            let x0 = ((cx - grid_half) / step).ceil() * step;
            let x1 = ((cx + grid_half) / step).floor() * step;
            let y0 = ((cy - grid_half) / step).ceil() * step;
            let y1 = ((cy + grid_half) / step).floor() * step;
            let mut x = x0;
            while x <= x1 {
                self.push_edge([x, cy - grid_half, 0.0], [x, cy + grid_half, 0.0], gc);
                x += step;
            }
            let mut y = y0;
            while y <= y1 {
                self.push_edge([cx - grid_half, y, 0.0], [cx + grid_half, y, 0.0], gc);
                y += step;
            }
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
        Self::fit_with_preset(
            bounds_min,
            bounds_max,
            perspective,
            CameraPreset::Birdseye,
            LensMm::Standard35,
        )
    }

    pub fn fit_with_preset(
        bounds_min: [f32; 3],
        bounds_max: [f32; 3],
        perspective: bool,
        preset: CameraPreset,
        lens: LensMm,
    ) -> Self {
        let cx = (bounds_min[0] + bounds_max[0]) * 0.5;
        let cy = (bounds_min[1] + bounds_max[1]) * 0.5;
        let cz = (bounds_min[2] + bounds_max[2]) * 0.5;
        let ext = [
            (bounds_max[0] - bounds_min[0]) * 0.5,
            (bounds_max[1] - bounds_min[1]) * 0.5,
            (bounds_max[2] - bounds_min[2]) * 0.5,
        ];
        let radius = (ext[0] * ext[0] + ext[1] * ext[1] + ext[2] * ext[2])
            .sqrt()
            .max(2000.0);
        let fov_y_rad = lens.fov_y_rad();
        match preset {
            CameraPreset::Birdseye => Self {
                target: [cx, cy, cz],
                yaw: -0.78,  // 南東（建築パースの王道アングル）
                pitch: 0.56, // 俯角 ~32°
                distance: radius * 2.65,
                perspective,
                fov_y_rad,
            },
            CameraPreset::EyeLevel => {
                // GL+1500mm 付近の目線から建物中心を自然に見渡す外観パース
                let horiz_r = ext[0].hypot(ext[1]).max(3000.0);
                let dist = (horiz_r * 2.15).max(8500.0);
                let target_z = (bounds_min[2] + 1850.0).min(cz + 600.0).max(1400.0);
                let desired_eye_z = bounds_min[2].max(0.0) + 1550.0;
                let pitch = ((desired_eye_z - target_z) / dist)
                    .clamp(-0.08, 0.14)
                    .asin();
                Self {
                    target: [cx, cy, target_z],
                    yaw: -0.92,
                    pitch,
                    distance: dist,
                    perspective,
                    fov_y_rad,
                }
            }
        }
    }

    pub fn with_lens(self, lens: LensMm) -> Self {
        Self {
            fov_y_rad: lens.fov_y_rad(),
            ..self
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
            pitch: (self.pitch + delta_pitch).clamp(-0.15, 1.48),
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

    /// 物理ベース空ドームシェーダ用：カメラ平行移動を除いた回転のみの逆 View-Projection 行列。
    /// 平行投影でも空ドームが単色潰れしないよう常に透視投影で視線レイを展開し、
    /// 座標が数万 mm 離れても `f32` 精度劣化ゼロで正確なワールド視線方向を復元できる。
    pub fn sky_inv_view_proj(self, aspect: f32) -> [[f32; 4]; 4] {
        let aspect = aspect.max(0.1);
        let dir = normalize3(sub3(self.target, self.eye()));
        let view_rot = look_at([0.0, 0.0, 0.0], dir, [0.0, 0.0, 1.0]);
        let proj = perspective_wgpu(self.fov_y_rad, aspect, 0.1, 100.0);
        invert_mat4(mul_mat4(proj, view_rot)).unwrap_or([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ])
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

/// 列優先 4×4 行列の汎用逆行列（ガウス・ジョルダン法）。
fn invert_mat4(m: [[f32; 4]; 4]) -> Option<[[f32; 4]; 4]> {
    let mut a = [[0.0_f64; 8]; 4];
    for r in 0..4 {
        for c in 0..4 {
            a[r][c] = m[c][r] as f64;
        }
        a[r][4 + r] = 1.0;
    }
    for col in 0..4 {
        let mut pivot = col;
        let mut best = a[col][col].abs();
        for (r, row) in a.iter().enumerate().skip(col + 1) {
            if row[col].abs() > best {
                best = row[col].abs();
                pivot = r;
            }
        }
        if best < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        let div = a[col][col];
        for v in &mut a[col] {
            *v /= div;
        }
        for r in 0..4 {
            if r == col {
                continue;
            }
            let factor = a[r][col];
            if factor == 0.0 {
                continue;
            }
            for k in 0..8 {
                a[r][k] -= factor * a[col][k];
            }
        }
    }
    let mut inv = [[0.0_f32; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            inv[c][r] = a[r][4 + c] as f32;
        }
    }
    Some(inv)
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

        // sky_inv_view_proj は有限かつ非特異であること
        let sky_inv = moved.sky_inv_view_proj(1.5);
        assert!(sky_inv.iter().flatten().all(|v| v.is_finite()));
        let dir = normalize3(sub3(moved.target, moved.eye()));
        let view_rot = look_at([0.0, 0.0, 0.0], dir, [0.0, 0.0, 1.0]);
        let proj = perspective_wgpu(moved.fov_y_rad, 1.5, 0.1, 100.0);
        let prod = mul_mat4(sky_inv, mul_mat4(proj, view_rot));
        for (c, col) in prod.iter().enumerate() {
            for (r, &v) in col.iter().enumerate() {
                let expected = if c == r { 1.0 } else { 0.0 };
                assert!(
                    (v - expected).abs() < 1e-4,
                    "sky_inv*vp mismatch at ({c},{r}): {v}"
                );
            }
        }

        // 平行投影でも sky_inv_view_proj は上下で異なる視線レイを展開し、空が単色潰れしないこと
        let ortho_cam = Camera3d {
            perspective: false,
            ..moved
        };
        let ortho_sky = ortho_cam.sky_inv_view_proj(1.5);
        let unproj = |ndc_y: f32| {
            let mul = |z: f32| {
                let mut v = [0.0_f32; 4];
                for (r, out) in v.iter_mut().enumerate() {
                    *out = ortho_sky[1][r] * ndc_y + ortho_sky[2][r] * z + ortho_sky[3][r];
                }
                [v[0] / v[3], v[1] / v[3], v[2] / v[3]]
            };
            normalize3(sub3(mul(1.0), mul(0.0)))
        };
        let ray_top = unproj(0.8);
        let ray_bot = unproj(-0.8);
        assert!(
            (ray_top[2] - ray_bot[2]).abs() > 0.2,
            "ortho sky rays should diverge vertically: top={ray_top:?}, bot={ray_bot:?}"
        );

        // アイレベルプリセットは GL+1500mm 付近の目線高さに配置されること
        let eye_cam = Camera3d::fit_with_preset(
            [0.0, 0.0, 0.0],
            [10000.0, 8000.0, 6000.0],
            true,
            CameraPreset::EyeLevel,
            LensMm::Wide24,
        );
        let eye = eye_cam.eye();
        assert!((1000.0..=2200.0).contains(&eye[2]), "eye z = {}", eye[2]);
    }

    #[test]
    fn deterministic_solar_position_matches_tokyo_solstices_and_equinox() {
        let sancha = SolarLocation {
            lat_deg: 35.6437,
            lon_deg: 139.671,
            tz_offset_hours: 9.0,
            north_deg: 0.0,
        };

        // 夏至 12:00（東京）: 南中高度 ~77.8°、方位は真南付近（180° ± 15°）
        let summer = compute_solar_position(
            sancha,
            SolarDateTime::from_season_hour(SolarSeason::SummerSolstice, 12.0),
        );
        assert!(summer.above_horizon);
        assert!(
            (summer.elevation_deg - 77.5).abs() < 2.0,
            "summer noon elevation = {}",
            summer.elevation_deg
        );
        assert!(
            (summer.true_azimuth_deg - 180.0).abs() < 20.0,
            "summer noon azimuth = {}",
            summer.true_azimuth_deg
        );

        // 冬至 12:00（東京）: 南中高度 ~30.9°、方位は真南付近（180° ± 8°）
        let winter = compute_solar_position(
            sancha,
            SolarDateTime::from_season_hour(SolarSeason::WinterSolstice, 12.0),
        );
        assert!(winter.above_horizon);
        assert!(
            (winter.elevation_deg - 30.9).abs() < 1.5,
            "winter noon elevation = {}",
            winter.elevation_deg
        );
        assert!(
            (winter.true_azimuth_deg - 180.0).abs() < 10.0,
            "winter noon azimuth = {}",
            winter.true_azimuth_deg
        );

        // 春分 9:00 は東側（90°〜150°）、15:00 は西側（210°〜270°）
        let eq_am = compute_solar_position(
            sancha,
            SolarDateTime::from_season_hour(SolarSeason::SpringEquinox, 9.0),
        );
        let eq_pm = compute_solar_position(
            sancha,
            SolarDateTime::from_season_hour(SolarSeason::SpringEquinox, 15.0),
        );
        assert!(
            (95.0..=145.0).contains(&eq_am.true_azimuth_deg),
            "spring 09:00 az = {}",
            eq_am.true_azimuth_deg
        );
        assert!(
            (215.0..=265.0).contains(&eq_pm.true_azimuth_deg),
            "spring 15:00 az = {}",
            eq_pm.true_azimuth_deg
        );

        // 真北回転（north_deg = 90°）でシーン方位角が +90° 回転すること
        let rotated = compute_solar_position(
            SolarLocation {
                north_deg: 90.0,
                ..sancha
            },
            SolarDateTime::from_season_hour(SolarSeason::WinterSolstice, 12.0),
        );
        let diff = (rotated.scene_azimuth_deg - winter.true_azimuth_deg).rem_euclid(360.0);
        assert!((diff - 90.0).abs() < 0.05, "north rotation diff = {diff}");

        // 深夜（02:00）は地平線下だが、sun_light_from_solar は有限かつ安全な Shadow Map 高度を返す
        let night = compute_solar_position(
            sancha,
            SolarDateTime::from_season_hour(SolarSeason::WinterSolstice, 2.0),
        );
        assert!(!night.above_horizon);
        let night_sun = sun_light_from_solar(night);
        assert!(night_sun.elevation_deg >= 5.0);
        assert!(night_sun.true_elevation_deg < -10.0);
        assert!(night_sun.intensity < 0.3);
        let [eve_n, night_n, glow_n, disk_n] = night_sun.atmosphere_factors();
        assert!(
            eve_n < 0.05,
            "deep night should not be golden hour: {eve_n}"
        );
        assert!(
            night_n > 0.95,
            "deep night factor should be ~1.0: {night_n}"
        );
        assert!(
            glow_n > 0.95,
            "interior glow should be ~1.0 at night: {glow_n}"
        );
        assert!(
            disk_n < 0.01,
            "sun disk must be hidden below horizon: {disk_n}"
        );

        // 夏至正午は昼空・室内灯オフ・太陽ディスク表示
        let [eve_d, night_d, glow_d, disk_d] = sun_light_from_solar(summer).atmosphere_factors();
        assert!(eve_d < 0.05 && night_d < 0.01 && glow_d < 0.01 && disk_d > 0.99);

        // NaN / Inf を渡しても安全にフォールバックすること
        let bad = compute_solar_position(
            SolarLocation {
                lat_deg: f32::NAN,
                lon_deg: f32::INFINITY,
                tz_offset_hours: f32::NEG_INFINITY,
                north_deg: f32::NAN,
            },
            SolarDateTime {
                month: 0,
                day: 99,
                hour: f32::NAN,
            },
        );
        assert!(bad.true_azimuth_deg.is_finite());
        assert!(bad.scene_azimuth_deg.is_finite());
        assert!(bad.elevation_deg.is_finite());
    }
}
