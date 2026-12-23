use club_kdl::KdlDeserialize;
use serde::Serialize;

use crate::model::{GfpHeader, Num};
use crate::{Error, SUPPORTED_VERSION};

/// マテリアル調整の対象部位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize)]
pub enum MaterialSlot {
    #[default]
    Exterior,
    Interior,
    Floor,
    Frame,
}

impl MaterialSlot {
    pub const ALL: [Self; 4] = [Self::Exterior, Self::Interior, Self::Floor, Self::Frame];

    pub fn id(self) -> &'static str {
        match self {
            Self::Exterior => "exterior",
            Self::Interior => "interior",
            Self::Floor => "floor",
            Self::Frame => "frame",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Exterior => "外壁",
            Self::Interior => "内壁",
            Self::Floor => "床",
            Self::Frame => "サッシ",
        }
    }

    pub fn parse_id(raw: &str) -> Option<Self> {
        match raw.trim() {
            "exterior" => Some(Self::Exterior),
            "interior" => Some(Self::Interior),
            "floor" => Some(Self::Floor),
            "frame" => Some(Self::Frame),
            _ => None,
        }
    }
}

/// 3D シェーダの仕上げパターン。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum SurfaceFinish {
    /// 左官スタッコ / ジョリパット
    #[default]
    Stucco,
    /// RC 打放し（型枠目地＋Pコン）
    Concrete,
    /// 縦ガルバリウム（リブ）
    GalvaRib,
    /// 横サイディング / タイル目地
    SidingTile,
}

impl SurfaceFinish {
    pub const ALL: [Self; 4] = [
        Self::Stucco,
        Self::Concrete,
        Self::GalvaRib,
        Self::SidingTile,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Stucco => "stucco",
            Self::Concrete => "concrete",
            Self::GalvaRib => "galva",
            Self::SidingTile => "siding",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Stucco => "左官スタッコ",
            Self::Concrete => "RC打放し",
            Self::GalvaRib => "縦ガルバ",
            Self::SidingTile => "横目地・タイル",
        }
    }

    pub fn shader_id(self) -> f32 {
        match self {
            Self::Stucco => 0.0,
            Self::Concrete => 1.0,
            Self::GalvaRib => 2.0,
            Self::SidingTile => 3.0,
        }
    }

    pub fn from_norm(t: f32) -> Self {
        let clamped = t.clamp(0.0, 0.9999);
        let idx = (clamped * Self::ALL.len() as f32) as usize;
        Self::ALL[idx.min(Self::ALL.len() - 1)]
    }

    pub fn parse_id(raw: &str) -> Option<Self> {
        match raw.trim() {
            "stucco" => Some(Self::Stucco),
            "concrete" => Some(Self::Concrete),
            "galva" => Some(Self::GalvaRib),
            "siding" => Some(Self::SidingTile),
            _ => None,
        }
    }
}

/// 1 部位の色・質感パラメータ（Pure Core・決定論）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MaterialParams {
    /// 色相（0.0..=360.0）
    pub hue: f32,
    /// 彩度（0.0..=1.0）
    pub saturation: f32,
    /// 明度（0.05..=0.98）
    pub lightness: f32,
    /// 粗さ（0.10..=0.98）
    pub roughness: f32,
    /// 凹凸・質感強度（0.0..=1.0）
    pub grain: f32,
    /// パターン粒度・スケール（0.25..=3.0）
    pub scale: f32,
    /// メタリック（0.0..=0.95）
    pub metallic: f32,
    /// 仕上げパターン
    pub finish: SurfaceFinish,
}

impl MaterialParams {
    pub fn clamped(self) -> Self {
        Self {
            hue: if self.hue.is_finite() {
                self.hue.rem_euclid(360.0)
            } else {
                0.0
            },
            saturation: if self.saturation.is_finite() {
                self.saturation.clamp(0.0, 1.0)
            } else {
                0.0
            },
            lightness: if self.lightness.is_finite() {
                self.lightness.clamp(0.05, 0.98)
            } else {
                0.85
            },
            roughness: if self.roughness.is_finite() {
                self.roughness.clamp(0.10, 0.98)
            } else {
                0.76
            },
            grain: if self.grain.is_finite() {
                self.grain.clamp(0.0, 1.0)
            } else {
                0.45
            },
            scale: if self.scale.is_finite() {
                self.scale.clamp(0.25, 3.0)
            } else {
                1.0
            },
            metallic: if self.metallic.is_finite() {
                self.metallic.clamp(0.0, 0.95)
            } else {
                0.0
            },
            finish: self.finish,
        }
    }

    /// HSL → sRGB `[r, g, b]`（0..=1）。
    pub fn to_srgb(self) -> [f32; 3] {
        let p = self.clamped();
        let c = (1.0 - (2.0 * p.lightness - 1.0).abs()) * p.saturation;
        let h_prime = p.hue / 60.0;
        let x = c * (1.0 - (h_prime.rem_euclid(2.0) - 1.0).abs());
        let (r1, g1, b1) = if h_prime < 1.0 {
            (c, x, 0.0)
        } else if h_prime < 2.0 {
            (x, c, 0.0)
        } else if h_prime < 3.0 {
            (0.0, c, x)
        } else if h_prime < 4.0 {
            (0.0, x, c)
        } else if h_prime < 5.0 {
            (x, 0.0, c)
        } else {
            (c, 0.0, x)
        };
        let m = p.lightness - c * 0.5;
        [
            (r1 + m).clamp(0.0, 1.0),
            (g1 + m).clamp(0.0, 1.0),
            (b1 + m).clamp(0.0, 1.0),
        ]
    }

    /// 0..=1 の正規化ノブ値（K1〜K8 = `knob_idx` 0..8）をパラメータへ適用する。
    pub fn apply_knob(&mut self, knob_idx: u8, norm: f32) {
        let t = norm.clamp(0.0, 1.0);
        match knob_idx {
            0 => self.hue = t * 360.0,
            1 => self.saturation = t * 0.72,
            2 => self.lightness = 0.12 + t * 0.84,
            3 => self.roughness = 0.14 + t * 0.82,
            4 => self.grain = t,
            5 => self.scale = 0.35 + t * 2.15,
            6 => self.metallic = t * 0.88,
            7 => self.finish = SurfaceFinish::from_norm(t),
            _ => {}
        }
    }

    /// 部位ごとの既定パラメータ。
    pub fn default_for(slot: MaterialSlot) -> Self {
        match slot {
            MaterialSlot::Exterior => Self {
                hue: 38.0,
                saturation: 0.10,
                lightness: 0.88,
                roughness: 0.76,
                grain: 0.45,
                scale: 1.0,
                metallic: 0.0,
                finish: SurfaceFinish::Stucco,
            },
            MaterialSlot::Interior => Self {
                hue: 40.0,
                saturation: 0.06,
                lightness: 0.94,
                roughness: 0.84,
                grain: 0.25,
                scale: 1.0,
                metallic: 0.0,
                finish: SurfaceFinish::Stucco,
            },
            MaterialSlot::Floor => Self {
                hue: 32.0,
                saturation: 0.30,
                lightness: 0.68,
                roughness: 0.42,
                grain: 0.50,
                scale: 1.0,
                metallic: 0.0,
                finish: SurfaceFinish::SidingTile,
            },
            MaterialSlot::Frame => Self {
                hue: 215.0,
                saturation: 0.08,
                lightness: 0.20,
                roughness: 0.30,
                grain: 0.20,
                scale: 1.0,
                metallic: 0.78,
                finish: SurfaceFinish::GalvaRib,
            },
        }
    }

    /// 建築外壁プリセット（パッドや UI ボタンからワンタッチ切替）。
    pub fn exterior_presets() -> &'static [(&'static str, MaterialParams)] {
        const PRESETS: &[(&str, MaterialParams)] = &[
            (
                "白左官",
                MaterialParams {
                    hue: 38.0,
                    saturation: 0.10,
                    lightness: 0.88,
                    roughness: 0.76,
                    grain: 0.45,
                    scale: 1.0,
                    metallic: 0.0,
                    finish: SurfaceFinish::Stucco,
                },
            ),
            (
                "RC打放し",
                MaterialParams {
                    hue: 210.0,
                    saturation: 0.03,
                    lightness: 0.67,
                    roughness: 0.82,
                    grain: 0.62,
                    scale: 1.0,
                    metallic: 0.0,
                    finish: SurfaceFinish::Concrete,
                },
            ),
            (
                "黒ガルバ",
                MaterialParams {
                    hue: 218.0,
                    saturation: 0.08,
                    lightness: 0.18,
                    roughness: 0.36,
                    grain: 0.65,
                    scale: 1.0,
                    metallic: 0.76,
                    finish: SurfaceFinish::GalvaRib,
                },
            ),
            (
                "ベージュ左官",
                MaterialParams {
                    hue: 34.0,
                    saturation: 0.28,
                    lightness: 0.78,
                    roughness: 0.84,
                    grain: 0.58,
                    scale: 1.15,
                    metallic: 0.0,
                    finish: SurfaceFinish::Stucco,
                },
            ),
            (
                "チャコール",
                MaterialParams {
                    hue: 28.0,
                    saturation: 0.08,
                    lightness: 0.22,
                    roughness: 0.78,
                    grain: 0.72,
                    scale: 1.35,
                    metallic: 0.05,
                    finish: SurfaceFinish::SidingTile,
                },
            ),
            (
                "テラコッタ",
                MaterialParams {
                    hue: 16.0,
                    saturation: 0.44,
                    lightness: 0.52,
                    roughness: 0.74,
                    grain: 0.60,
                    scale: 1.1,
                    metallic: 0.0,
                    finish: SurfaceFinish::SidingTile,
                },
            ),
            (
                "ブルーグレー",
                MaterialParams {
                    hue: 208.0,
                    saturation: 0.22,
                    lightness: 0.46,
                    roughness: 0.42,
                    grain: 0.42,
                    scale: 1.0,
                    metallic: 0.55,
                    finish: SurfaceFinish::GalvaRib,
                },
            ),
        ];
        PRESETS
    }

    /// GPU シェーダキャッシュキー用のビット表現。
    pub fn bits(self) -> [u32; 8] {
        [
            self.hue.to_bits(),
            self.saturation.to_bits(),
            self.lightness.to_bits(),
            self.roughness.to_bits(),
            self.grain.to_bits(),
            self.scale.to_bits(),
            self.metallic.to_bits(),
            self.finish.shader_id().to_bits(),
        ]
    }
}

/// 案件全体の部位別マテリアルパレット（`GFP/materials.gfp` の正本）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MaterialPalette {
    pub exterior: MaterialParams,
    pub interior: MaterialParams,
    pub floor: MaterialParams,
    pub frame: MaterialParams,
}

impl Default for MaterialPalette {
    fn default() -> Self {
        Self {
            exterior: MaterialParams::default_for(MaterialSlot::Exterior),
            interior: MaterialParams::default_for(MaterialSlot::Interior),
            floor: MaterialParams::default_for(MaterialSlot::Floor),
            frame: MaterialParams::default_for(MaterialSlot::Frame),
        }
    }
}

impl MaterialPalette {
    pub fn get(&self, slot: MaterialSlot) -> MaterialParams {
        match slot {
            MaterialSlot::Exterior => self.exterior,
            MaterialSlot::Interior => self.interior,
            MaterialSlot::Floor => self.floor,
            MaterialSlot::Frame => self.frame,
        }
    }

    pub fn get_mut(&mut self, slot: MaterialSlot) -> &mut MaterialParams {
        match slot {
            MaterialSlot::Exterior => &mut self.exterior,
            MaterialSlot::Interior => &mut self.interior,
            MaterialSlot::Floor => &mut self.floor,
            MaterialSlot::Frame => &mut self.frame,
        }
    }

    pub fn bits(&self) -> [[u32; 8]; 4] {
        [
            self.exterior.bits(),
            self.interior.bits(),
            self.floor.bits(),
            self.frame.bits(),
        ]
    }
}

#[derive(Debug, Clone, KdlDeserialize)]
#[kdl(document)]
struct MaterialsDoc {
    #[kdl(child)]
    gfp: GfpHeader,
    #[kdl(child)]
    materials: MaterialsBlock,
}

#[derive(Debug, Clone, Default, KdlDeserialize)]
#[kdl(name = "materials")]
struct MaterialsBlock {
    #[kdl(children)]
    slots: Vec<SlotNode>,
}

#[derive(Debug, Clone, KdlDeserialize)]
#[kdl(name = "slot")]
struct SlotNode {
    #[kdl(argument)]
    name: String,
    #[kdl(property)]
    finish: Option<String>,
    #[kdl(property)]
    hue: Option<Num>,
    #[kdl(property)]
    saturation: Option<Num>,
    #[kdl(property)]
    lightness: Option<Num>,
    #[kdl(property)]
    roughness: Option<Num>,
    #[kdl(property)]
    grain: Option<Num>,
    #[kdl(property)]
    scale: Option<Num>,
    #[kdl(property)]
    metallic: Option<Num>,
}

pub fn parse_materials(text: &str) -> Result<MaterialPalette, Error> {
    let doc: MaterialsDoc = club_kdl::from_str(text).map_err(Error::Syntax)?;
    if doc.gfp.version > SUPPORTED_VERSION {
        return Err(Error::Version {
            found: doc.gfp.version,
            supported: SUPPORTED_VERSION,
        });
    }
    let mut pal = MaterialPalette::default();
    for node in doc.materials.slots {
        let Some(slot) = MaterialSlot::parse_id(&node.name) else {
            continue;
        };
        let target = pal.get_mut(slot);
        if let Some(f) = node.finish.as_deref().and_then(SurfaceFinish::parse_id) {
            target.finish = f;
        }
        if let Some(v) = node.hue {
            target.hue = v.0 as f32;
        }
        if let Some(v) = node.saturation {
            target.saturation = v.0 as f32;
        }
        if let Some(v) = node.lightness {
            target.lightness = v.0 as f32;
        }
        if let Some(v) = node.roughness {
            target.roughness = v.0 as f32;
        }
        if let Some(v) = node.grain {
            target.grain = v.0 as f32;
        }
        if let Some(v) = node.scale {
            target.scale = v.0 as f32;
        }
        if let Some(v) = node.metallic {
            target.metallic = v.0 as f32;
        }
        *target = target.clamped();
    }
    Ok(pal)
}

pub fn format_materials_kdl(palette: &MaterialPalette) -> String {
    let mut out = String::from(
        "// 仕上げ・マテリアルレイヤー（GFP/materials.gfp）\ngfp version=1\n\nmaterials {\n",
    );
    for slot in MaterialSlot::ALL {
        let p = palette.get(slot).clamped();
        out.push_str(&format!(
            "    slot \"{}\" finish=\"{}\" hue={:.1} saturation={:.3} lightness={:.3} roughness={:.3} grain={:.3} scale={:.3} metallic={:.3}\n",
            slot.id(),
            p.finish.id(),
            p.hue,
            p.saturation,
            p.lightness,
            p.roughness,
            p.grain,
            p.scale,
            p.metallic,
        ));
    }
    out.push_str("}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn materials_kdl_round_trips_all_slots() {
        let mut pal = MaterialPalette::default();
        pal.exterior.finish = SurfaceFinish::Concrete;
        pal.exterior.hue = 210.0;
        pal.exterior.saturation = 0.04;
        pal.exterior.lightness = 0.66;
        pal.exterior.roughness = 0.82;
        pal.exterior.grain = 0.65;
        pal.exterior.scale = 1.25;
        pal.exterior.metallic = 0.05;

        let kdl = format_materials_kdl(&pal);
        let parsed = parse_materials(&kdl).expect("materials.gfp should round-trip");
        assert_eq!(parsed.exterior.finish, SurfaceFinish::Concrete);
        assert!((parsed.exterior.hue - 210.0).abs() < 0.2);
        assert!((parsed.exterior.lightness - 0.66).abs() < 0.002);
        assert!((parsed.exterior.grain - 0.65).abs() < 0.002);
        assert!((parsed.exterior.scale - 1.25).abs() < 0.002);
    }

    #[test]
    fn hsl_to_srgb_produces_expected_achromatic_and_primary_colors() {
        let gray = MaterialParams {
            hue: 0.0,
            saturation: 0.0,
            lightness: 0.5,
            ..MaterialParams::default_for(MaterialSlot::Exterior)
        }
        .to_srgb();
        assert!((gray[0] - 0.5).abs() < 1e-4);
        assert!((gray[1] - 0.5).abs() < 1e-4);
        assert!((gray[2] - 0.5).abs() < 1e-4);

        let red = MaterialParams {
            hue: 0.0,
            saturation: 1.0,
            lightness: 0.5,
            ..MaterialParams::default_for(MaterialSlot::Exterior)
        }
        .to_srgb();
        assert!((red[0] - 1.0).abs() < 1e-4);
        assert!(red[1].abs() < 1e-4);
        assert!(red[2].abs() < 1e-4);
    }

    #[test]
    fn apply_knob_maps_k8_to_all_four_finishes() {
        let mut p = MaterialParams::default_for(MaterialSlot::Exterior);
        p.apply_knob(7, 0.05);
        assert_eq!(p.finish, SurfaceFinish::Stucco);
        p.apply_knob(7, 0.35);
        assert_eq!(p.finish, SurfaceFinish::Concrete);
        p.apply_knob(7, 0.65);
        assert_eq!(p.finish, SurfaceFinish::GalvaRib);
        p.apply_knob(7, 0.95);
        assert_eq!(p.finish, SurfaceFinish::SidingTile);
    }
}
