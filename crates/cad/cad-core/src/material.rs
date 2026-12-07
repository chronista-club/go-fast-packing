//! 材料・構造種別定義
//!
//! 国交省入出力基準に準拠した材料分類。
//! RC造、S造、W造、SRC造をカバー。

use serde::{Deserialize, Serialize};

/// 構造材料（構造躯体用）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum StructuralMaterial {
    /// 鉄筋コンクリート造
    ReinforcedConcrete {
        /// コンクリート種別・強度（例: "Fc21N", "Fc24N"）
        concrete_grade: String,
        /// 鉄筋種別・強度（例: "SD295A", "SD345"）
        rebar_grade: String,
    },
    /// 鉄骨造
    Steel {
        /// 鋼材種別（例: "SN400B", "SS400"）
        grade: String,
    },
    /// 木造
    Wood {
        /// 樹種（例: "米松", "ヒノキ", "集成材"）
        species: String,
        /// 等級（例: "特一等", "E105-F300"）
        grade: String,
    },
    /// 鉄骨鉄筋コンクリート造
    SRC {
        concrete_grade: String,
        steel_grade: String,
    },
    /// CLT（直交集成板）
    CLT { grade: String },
    /// その他
    Other(String),
}

/// 壁材料（非構造含む）
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub enum WallMaterial {
    RC,
    /// 軽量鉄骨壁 (集合住宅・商業で最も多い、デフォルト)
    #[default]
    LGS,
    Wood,
    /// ALC板
    ALC,
    /// コンクリートブロック
    CB,
    /// ECP（押出成形セメント板）
    ECP,
    /// 耐火被覆
    FireResistantCoating {
        /// 時間（分）
        minutes: u32,
    },
    Other(String),
}

/// 仕上げ（内装・外装）
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Finish {
    /// 仕上げ材料名（例: "ビニールクロス", "珪藻土"）
    pub material: Option<String>,
    /// 下地（例: "PB t12.5", "合板 t12"）
    pub substrate: Option<String>,
    /// 大臣認定番号（防火材料の場合）
    pub ministerial_approval: Option<String>,
    /// 備考
    pub note: Option<String>,
}

/// 内装制限の不燃区分（令第129条）
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub enum InteriorFireResistance {
    /// 不燃材料
    NonCombustible,
    /// 準不燃材料
    SemiNonCombustible,
    /// 難燃材料
    FlameResistant,
    /// 制限なし (デフォルト)
    #[default]
    None,
}

/// 防火区画の種別（令第112条、第114条）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FireCompartmentKind {
    /// 面積区画（令第112条第1項）
    Area {
        /// 最大区画面積 (sqm)
        max_area_sqm: f64,
    },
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
    /// 防火設備（法第2条第9号の2ロ）— 20分遮炎
    FireDoor,
    /// 10分間防火設備（令第112条第12項）
    FireDoor10Min,
    /// 防火シャッター
    FireShutter,
    /// 不燃戸
    NonCombustibleDoor,
    /// 遮煙性能を有する戸（令第112条第19項第2号）
    SmokeSealDoor,
    /// 一般戸（制限なし）
    Standard,
}

/// 防火設備の閉鎖方式（令第112条第19項）
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum ClosureMode {
    /// 常時閉鎖式（令第112条第19項第1号）
    AlwaysClosed,
    /// 随時閉鎖式（令第112条第19項第2号）— 煙/熱感知連動
    AutoClosed {
        /// 煙感知器連動
        smoke_detector: bool,
        /// 熱感知器連動
        heat_detector: bool,
    },
    /// 作動しない（通常の建具）
    None,
}

/// 排煙設備の種別（令第126条の2）
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum SmokeExhaustKind {
    /// 自然排煙
    Natural,
    /// 機械排煙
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
