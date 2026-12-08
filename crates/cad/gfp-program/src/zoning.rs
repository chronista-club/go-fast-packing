use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ZoningKind {
    Type1LowResidential,
    Type2LowResidential,
    Type1MediumHighResidential,
    Type2MediumHighResidential,
    Type1Residential,
    Type2Residential,
    QuasiResidential,
    CountrysideResidential,
    NeighborhoodCommercial,
    Commercial,
    QuasiIndustrial,
    Industrial,
    IndustrialExclusive,
}

impl ZoningKind {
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

    pub fn from_kebab_case(s: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|k| k.as_kebab_case() == s)
    }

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

    pub const fn is_commercial(self) -> bool {
        matches!(self, Self::NeighborhoodCommercial | Self::Commercial)
    }

    pub const fn is_industrial(self) -> bool {
        matches!(
            self,
            Self::QuasiIndustrial | Self::Industrial | Self::IndustrialExclusive
        )
    }

    pub const fn is_low_rise(self) -> bool {
        matches!(
            self,
            Self::Type1LowResidential | Self::Type2LowResidential | Self::CountrysideResidential
        )
    }

    pub const fn bcr_options(self) -> &'static [f64] {
        match self {
            Self::Type1LowResidential
            | Self::Type2LowResidential
            | Self::CountrysideResidential
            | Self::Type1MediumHighResidential
            | Self::Type2MediumHighResidential
            | Self::IndustrialExclusive => &[0.3, 0.4, 0.5, 0.6],
            Self::Type1Residential
            | Self::Type2Residential
            | Self::QuasiResidential
            | Self::QuasiIndustrial => &[0.5, 0.6, 0.8],
            Self::NeighborhoodCommercial => &[0.6, 0.8],
            Self::Commercial => &[0.8],
            Self::Industrial => &[0.5, 0.6],
        }
    }

    pub const fn far_options(self) -> &'static [f64] {
        match self {
            Self::Type1LowResidential
            | Self::Type2LowResidential
            | Self::CountrysideResidential => &[0.5, 0.6, 0.8, 1.0, 1.5, 2.0],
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
        assert_eq!(ZoningKind::from_kebab_case("Type-1-Low-Residential"), None);
    }

    #[test]
    fn all_has_13_variants() {
        assert_eq!(ZoningKind::ALL.len(), 13);
    }

    #[test]
    fn courtyard_atelier_sample_parses() {
        assert_eq!(
            ZoningKind::from_kebab_case("type-1-low-residential"),
            Some(ZoningKind::Type1LowResidential)
        );
    }

    #[test]
    fn categories_partition_correctly() {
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

    #[test]
    fn all_zones_have_nonempty_options() {
        for k in ZoningKind::ALL {
            assert!(!k.bcr_options().is_empty(), "{k} bcr_options empty");
            assert!(!k.far_options().is_empty(), "{k} far_options empty");
        }
    }

    #[test]
    fn commercial_bcr_is_fixed_80() {
        assert_eq!(ZoningKind::Commercial.bcr_options(), &[0.8]);
    }

    #[test]
    fn low_rise_height_options_are_10_or_12() {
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
        for k in [ZoningKind::Industrial, ZoningKind::IndustrialExclusive] {
            let max = k.far_options().iter().fold(0.0_f64, |a, &b| a.max(b));
            assert!((max - 4.0).abs() < 1e-9, "{k} far max = {max}");
        }
    }
}
