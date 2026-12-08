use serde::Serialize;

pub const SQM_PER_TSUBO: f64 = 3.3058;

pub fn default_unit_cost_jpy_per_tsubo(category: &str) -> f64 {
    match category {
        "residential" => 750_000.0,
        "commercial" => 550_000.0,
        "office" => 800_000.0,
        "factory" => 450_000.0,
        _ => 600_000.0,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct EstimateResult {
    pub floor_area_sqm: f64,
    pub floor_area_tsubo: f64,
    pub unit_cost_jpy_per_tsubo: f64,
    pub total_jpy: f64,
    pub source: String,
}

impl EstimateResult {
    pub fn total_jpy_formatted(&self) -> String {
        format_yen(self.total_jpy)
    }
}

pub fn estimate_cost(
    floor_area_sqm: f64,
    unit_cost_jpy_per_tsubo: f64,
    source: impl Into<String>,
) -> EstimateResult {
    let tsubo = floor_area_sqm / SQM_PER_TSUBO;
    let total = tsubo * unit_cost_jpy_per_tsubo;
    EstimateResult {
        floor_area_sqm,
        floor_area_tsubo: tsubo,
        unit_cost_jpy_per_tsubo,
        total_jpy: total,
        source: source.into(),
    }
}

pub fn format_yen(yen: f64) -> String {
    let abs = yen.abs();
    if abs >= 100_000_000.0 {
        format!("{:.2}億円", yen / 100_000_000.0)
    } else if abs >= 10_000.0 {
        let man = (yen / 10_000.0).round() as i64;
        format!("{}万円", format_int_with_commas(man))
    } else {
        format!("{:.0}円", yen)
    }
}

fn format_int_with_commas(n: i64) -> String {
    let s = n.abs().to_string();
    let mut result = String::new();
    for (i, c) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            result.push(',');
        }
        result.push(c);
    }
    if n < 0 {
        result.push('-');
    }
    result.chars().rev().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_unit_cost() {
        assert_eq!(default_unit_cost_jpy_per_tsubo("residential"), 750_000.0);
        assert_eq!(default_unit_cost_jpy_per_tsubo("commercial"), 550_000.0);
        assert_eq!(default_unit_cost_jpy_per_tsubo("unknown"), 600_000.0);
    }

    #[test]
    fn test_estimate_sample_store() {
        let r = estimate_cost(780.0, 550_000.0, "category-default");
        assert!((r.floor_area_tsubo - 235.94).abs() < 0.1);
        assert!((r.total_jpy - 129_770_000.0).abs() < 100_000.0);
    }

    #[test]
    fn test_format_yen_okuen() {
        assert_eq!(format_yen(123_456_789.0), "1.23億円");
    }

    #[test]
    fn test_format_yen_man() {
        assert_eq!(format_yen(15_800_000.0), "1,580万円");
    }

    #[test]
    fn test_format_int_with_commas() {
        assert_eq!(format_int_with_commas(1234), "1,234");
        assert_eq!(format_int_with_commas(123_456_789), "123,456,789");
    }
}
