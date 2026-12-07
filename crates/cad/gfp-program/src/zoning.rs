//! 用途地域 (都市計画法第 8 条、 2018 改正後の 13 種)
//!
//! Phase P3.10 (A1 zoning regulation 完成方向): design-spec の `site.zoning` を
//! type-safe な enum で扱う。文字列の typo / 未知値は parse 時に drop され、
//! [`crate::parse`] が tracing::warn! で報告する (= forward-compat policy)。
//!
//! ## 法的位置付け
//!
//! 都市計画法第 8 条 1 項 1 号で 13 種が指定されている (2018 改正で田園住居地域
//! が追加され従来の 12 種から 1 つ増えた)。各 用途地域 ごとに **建ぺい率 (bcr) /
//! 容積率 (far) / 高さ制限** の **法定上限の範囲** が定まっており、自治体が具体
//! 値を都市計画決定する。本 enum は zone identity のみ保持し、bcr/far/height 値
//! は引き続き [`crate::spec::SiteSpec`] の 個別 field から取得する (= 自治体決定値
//! を直接 spec.kdl に書く前提)。
//!
//! ## kebab-case 表記
//!
//! design-spec.kdl では `zoning "type-1-low-residential"` 等の **kebab-case** で
//! 記述する。enum との往復は [`ZoningKind::from_kebab_case`] / [`as_kebab_case`]
//! で行う。

use serde::{Deserialize, Serialize};

/// 用途地域 (13 種、 都市計画法第 8 条)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ZoningKind {
    /// 第一種低層住居専用地域
    Type1LowResidential,
    /// 第二種低層住居専用地域
    Type2LowResidential,
    /// 第一種中高層住居専用地域
    Type1MediumHighResidential,
    /// 第二種中高層住居専用地域
    Type2MediumHighResidential,
    /// 第一種住居地域
    Type1Residential,
    /// 第二種住居地域
    Type2Residential,
    /// 準住居地域
    QuasiResidential,
    /// 田園住居地域 (2018 改正で追加)
    CountrysideResidential,
    /// 近隣商業地域
    NeighborhoodCommercial,
    /// 商業地域
    Commercial,
    /// 準工業地域
    QuasiIndustrial,
    /// 工業地域
    Industrial,
    /// 工業専用地域
    IndustrialExclusive,
}

impl ZoningKind {
    /// 全 variant を法定順 (都市計画法第 8 条 1 項 1 号の列挙順) で列挙
    pub const ALL: [ZoningKind; 13] = [
        Self::Type1LowResidential,
        Self::Type2LowResidential,
        Self::Type1MediumHighResidential,
        Self::Type2MediumHighResidential,
        Self::Type1Residential,
        Self::Type2Residential,
        Self::QuasiResidential,
        Self::CountrysideResidential,
        Self::NeighborhoodCommercial,
        Self::Commercial,
        Self::QuasiIndustrial,
        Self::Industrial,
        Self::IndustrialExclusive,
    ];

    /// design-spec.kdl 上の kebab-case 表現を返す
    pub const fn as_kebab_case(self) -> &'static str {
        match self {
            Self::Type1LowResidential => "type-1-low-residential",
            Self::Type2LowResidential => "type-2-low-residential",
            Self::Type1MediumHighResidential => "type-1-medium-high-residential",
            Self::Type2MediumHighResidential => "type-2-medium-high-residential",
            Self::Type1Residential => "type-1-residential",
            Self::Type2Residential => "type-2-residential",
            Self::QuasiResidential => "quasi-residential",
            Self::CountrysideResidential => "countryside-residential",
            Self::NeighborhoodCommercial => "neighborhood-commercial",
            Self::Commercial => "commercial",
            Self::QuasiIndustrial => "quasi-industrial",
            Self::Industrial => "industrial",
            Self::IndustrialExclusive => "industrial-exclusive",
        }
    }

    /// 日本語名称 (確認申請書等での表示用)
    pub const fn display_name_ja(self) -> &'static str {
        match self {
            Self::Type1LowResidential => "第一種低層住居専用地域",
            Self::Type2LowResidential => "第二種低層住居専用地域",
            Self::Type1MediumHighResidential => "第一種中高層住居専用地域",
            Self::Type2MediumHighResidential => "第二種中高層住居専用地域",
            Self::Type1Residential => "第一種住居地域",
            Self::Type2Residential => "第二種住居地域",
            Self::QuasiResidential => "準住居地域",
            Self::CountrysideResidential => "田園住居地域",
            Self::NeighborhoodCommercial => "近隣商業地域",
            Self::Commercial => "商業地域",
            Self::QuasiIndustrial => "準工業地域",
            Self::Industrial => "工業地域",
            Self::IndustrialExclusive => "工業専用地域",
        }
    }

    /// kebab-case 文字列から ZoningKind を逆引き。未知の文字列は None。
    pub fn from_kebab_case(s: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|k| k.as_kebab_case() == s)
    }

    /// 住居系か (= 第一種低層 〜 田園住居)
    pub const fn is_residential(self) -> bool {
        matches!(
            self,
            Self::Type1LowResidential
                | Self::Type2LowResidential
                | Self::Type1MediumHighResidential
                | Self::Type2MediumHighResidential
                | Self::Type1Residential
                | Self::Type2Residential
                | Self::QuasiResidential
                | Self::CountrysideResidential
        )
    }

    /// 商業系か (= 近隣商業 / 商業)
    pub const fn is_commercial(self) -> bool {
        matches!(self, Self::NeighborhoodCommercial | Self::Commercial)
    }

    /// 工業系か (= 準工業 / 工業 / 工業専用)
    pub const fn is_industrial(self) -> bool {
        matches!(
            self,
            Self::QuasiIndustrial | Self::Industrial | Self::IndustrialExclusive
        )
    }

    /// 低層系か (= 一低 / 二低 / 田園住居)。絶対高さ制限 (建基法 55 条) の対象
    pub const fn is_low_rise(self) -> bool {
        matches!(
            self,
            Self::Type1LowResidential | Self::Type2LowResidential | Self::CountrysideResidential
        )
    }

    /// 建ぺい率の法定選択肢 (建築基準法 53 条 1 項)。比率表現 (0.3 = 30%)。
    ///
    /// 自治体はこの選択肢の中から都市計画決定する。spec に書かれた bcr が
    /// この集合に含まれなければ「法的に存在し得ない都市計画」= spec の誤り。
    ///
    /// 注: 角地 +10% / 防火地域内耐火建築 +10% の緩和 (53 条 3 項) は spec に
    /// 入力 field が無いため対象外 (P4.3 スコープ)。
    pub const fn bcr_options(self) -> &'static [f64] {
        match self {
            // 一低 / 二低 / 田園住居 / 一中高 / 二中高 / 工専
            Self::Type1LowResidential
            | Self::Type2LowResidential
            | Self::CountrysideResidential
            | Self::Type1MediumHighResidential
            | Self::Type2MediumHighResidential
            | Self::IndustrialExclusive => &[0.3, 0.4, 0.5, 0.6],
            // 一住 / 二住 / 準住 / 準工
            Self::Type1Residential
            | Self::Type2Residential
            | Self::QuasiResidential
            | Self::QuasiIndustrial => &[0.5, 0.6, 0.8],
            Self::NeighborhoodCommercial => &[0.6, 0.8],
            Self::Commercial => &[0.8],
            Self::Industrial => &[0.5, 0.6],
        }
    }

    /// 容積率の法定選択肢 (建築基準法 52 条 1 項)。比率表現 (1.0 = 100%)。
    ///
    /// 注: 前面道路幅員による低減 (52 条 2 項) は道路幅員が spec に無いため対象外。
    pub const fn far_options(self) -> &'static [f64] {
        match self {
            // 低層系
            Self::Type1LowResidential
            | Self::Type2LowResidential
            | Self::CountrysideResidential => &[0.5, 0.6, 0.8, 1.0, 1.5, 2.0],
            // 中高層 / 住居 / 準住居 / 近商 / 準工
            Self::Type1MediumHighResidential
            | Self::Type2MediumHighResidential
            | Self::Type1Residential
            | Self::Type2Residential
            | Self::QuasiResidential
            | Self::NeighborhoodCommercial
            | Self::QuasiIndustrial => &[1.0, 1.5, 2.0, 3.0, 4.0, 5.0],
            Self::Commercial => &[
                2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0,
            ],
            Self::Industrial | Self::IndustrialExclusive => &[1.0, 1.5, 2.0, 3.0, 4.0],
        }
    }

    /// 絶対高さ制限の選択肢 (建築基準法 55 条 1 項、m)。
    /// 低層系 (一低 / 二低 / 田園住居) のみ 10m or 12m。他は None (絶対高さ制限なし、
    /// 高度地区・斜線制限は別制度)。
    pub const fn absolute_height_options_m(self) -> Option<&'static [f64]> {
        if self.is_low_rise() {
            Some(&[10.0, 12.0])
        } else {
            None
        }
    }
}

impl std::fmt::Display for ZoningKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_kebab_case())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_kebab_case() {
        for k in ZoningKind::ALL {
            let s = k.as_kebab_case();
            assert_eq!(
                ZoningKind::from_kebab_case(s),
                Some(k),
                "round-trip failed for {s}"
            );
        }
    }

    #[test]
    fn unknown_string_returns_none() {
        assert_eq!(ZoningKind::from_kebab_case("type-1-residential-typo"), None);
        assert_eq!(ZoningKind::from_kebab_case(""), None);
        assert_eq!(ZoningKind::from_kebab_case("Type-1-Low-Residential"), None); // case-sensitive
    }

    #[test]
    fn all_has_13_variants() {
        // 2018 改正後の法定 13 種。 変動時はこの test が fail して気づく
        assert_eq!(ZoningKind::ALL.len(), 13);
    }

    #[test]
    fn courtyard_atelier_sample_parses() {
        // sample/courtyard-house/design-spec.kdl の zoning "type-1-low-residential" が読める
        assert_eq!(
            ZoningKind::from_kebab_case("type-1-low-residential"),
            Some(ZoningKind::Type1LowResidential)
        );
    }

    #[test]
    fn categories_partition_correctly() {
        // 13 種が住居 8 + 商業 2 + 工業 3 = 13 にちょうど割れる
        let r = ZoningKind::ALL
            .iter()
            .filter(|k| k.is_residential())
            .count();
        let c = ZoningKind::ALL.iter().filter(|k| k.is_commercial()).count();
        let i = ZoningKind::ALL.iter().filter(|k| k.is_industrial()).count();
        assert_eq!(r, 8);
        assert_eq!(c, 2);
        assert_eq!(i, 3);
        assert_eq!(r + c + i, 13);
    }

    #[test]
    fn display_uses_kebab_case() {
        assert_eq!(
            format!("{}", ZoningKind::Type1LowResidential),
            "type-1-low-residential"
        );
    }

    // ── P4.3: 法定選択肢 lookup ──────────────────────────────

    #[test]
    fn all_zones_have_nonempty_options() {
        for k in ZoningKind::ALL {
            assert!(!k.bcr_options().is_empty(), "{k} bcr_options empty");
            assert!(!k.far_options().is_empty(), "{k} far_options empty");
        }
    }

    #[test]
    fn commercial_bcr_is_fixed_80() {
        // 商業地域の建ぺい率は 80% の一択 (建基法 53 条 1 項 4 号)
        assert_eq!(ZoningKind::Commercial.bcr_options(), &[0.8]);
    }

    #[test]
    fn low_rise_height_options_are_10_or_12() {
        // 絶対高さ制限 (55 条) は低層系 3 種のみ
        for k in ZoningKind::ALL {
            let opts = k.absolute_height_options_m();
            if k.is_low_rise() {
                assert_eq!(opts, Some([10.0, 12.0].as_slice()), "{k}");
            } else {
                assert_eq!(opts, None, "{k}");
            }
        }
    }

    #[test]
    fn industrial_far_caps_at_400() {
        // 工業 / 工専の容積率上限は 400%
        for k in [ZoningKind::Industrial, ZoningKind::IndustrialExclusive] {
            let max = k.far_options().iter().fold(0.0_f64, |a, &b| a.max(b));
            assert!((max - 4.0).abs() < 1e-9, "{k} far max = {max}");
        }
    }
}
