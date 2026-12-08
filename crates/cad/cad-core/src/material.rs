use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum StructuralMaterial {
    ReinforcedConcrete {
        concrete_grade: String,
        rebar_grade: String,
    },
    Steel {
        grade: String,
    },
    Wood {
        species: String,
        grade: String,
    },
    SRC {
        concrete_grade: String,
        steel_grade: String,
    },
    CLT {
        grade: String,
    },
    Other(String),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub enum WallMaterial {
    RC,
    #[default]
    LGS,
    Wood,
    ALC,
    CB,
    ECP,
    FireResistantCoating {
        minutes: u32,
    },
    Other(String),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Finish {
    pub material: Option<String>,
    pub substrate: Option<String>,
    pub ministerial_approval: Option<String>,
    pub note: Option<String>,
}

/// 内装制限の不燃区分（令第129条）
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub enum InteriorFireResistance {
    NonCombustible,
    SemiNonCombustible,
    FlameResistant,
    #[default]
    None,
}

/// 防火区画の種別（令第112条、第114条）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FireCompartmentKind {
    /// 面積区画（令第112条第1項）
    Area { max_area_sqm: f64 },
    /// 高層区画（令第112条第7-10項）
    HighRise,
    /// 竪穴区画（令第112条第11-16項）
    Stairwell,
    /// 異種用途区画（令第112条第18項）
    UseType,
    /// 界壁（令第114条第1項）
    PartyWall,
    /// 防火上主要な間仕切壁（令第114条第2項）
    FirePartition,
    /// 隔壁（令第114条第3項）
    SeparationWall,
}

/// 防火設備の等級（法第2条、令第112条）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FireRatingKind {
    /// 特定防火設備（令第112条第1項）— 60分遮炎
    SpecificFireDoor,
    FireDoor,
    /// 10分間防火設備（令第112条第12項）
    FireDoor10Min,
    FireShutter,
    NonCombustibleDoor,
    /// 遮煙性能を有する戸（令第112条第19項第2号）
    SmokeSealDoor,
    Standard,
}

/// 防火設備の閉鎖方式（令第112条第19項）
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum ClosureMode {
    /// 常時閉鎖式（令第112条第19項第1号）
    AlwaysClosed,
    /// 随時閉鎖式（令第112条第19項第2号）— 煙/熱感知連動
    AutoClosed {
        smoke_detector: bool,
        heat_detector: bool,
    },
    None,
}

/// 排煙設備の種別（令第126条の2）
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum SmokeExhaustKind {
    Natural,
    Mechanical,
    /// 令第126条の2第1項各号による適用除外
    Exempt,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_serde_structural_material() {
        let mat = StructuralMaterial::ReinforcedConcrete {
            concrete_grade: "Fc21N".to_string(),
            rebar_grade: "SD345".to_string(),
        };
        let json = serde_json::to_string(&mat).unwrap();
        assert!(json.contains("Fc21N"));
        assert!(json.contains("SD345"));
    }
}
