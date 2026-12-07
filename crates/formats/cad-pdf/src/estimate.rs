//! 積算 (工事費推定) モジュール
//!
//! 坪単価 × 延床面積 で建築工事費を概算する。
//! 単価は用途 (category) と manifest 指定 (unit_cost_jpy_per_tsubo) から決定。

use serde::Serialize;

/// 1㎡ あたりの坪数 (1坪 = 3.3058㎡)
pub const SQM_PER_TSUBO: f64 = 3.3058;

/// category 別のデフォルト坪単価 (円/坪、2026年相場参考値)
///
/// 実案件は個別見積もりが原則だが、初期提示として使う概算値。
pub fn default_unit_cost_jpy_per_tsubo(category: &str) -> f64 {
    match category {
        "residential" => 750_000.0, // 戸建住宅 (木造): 75万円/坪
        "commercial" => 550_000.0,  // 小売店舗・スーパー: 55万円/坪
        "office" => 800_000.0,      // 事務所ビル (RC): 80万円/坪
        "factory" => 450_000.0,     // 工場・倉庫: 45万円/坪
        _ => 600_000.0,             // 未分類
    }
}

/// 積算結果
#[derive(Debug, Clone, Serialize)]
pub struct EstimateResult {
    /// 延床面積 (m²)
    pub floor_area_sqm: f64,
    /// 延床面積 (坪)
    pub floor_area_tsubo: f64,
    /// 坪単価 (円)
    pub unit_cost_jpy_per_tsubo: f64,
    /// 推定工事費 (円)
    pub total_jpy: f64,
    /// 単価の出所 (manifest / category-default)
    pub source: String,
}

impl EstimateResult {
    /// 日本語表示向け、千円単位でフォーマット (例: "1,234,567千円")
    pub fn total_jpy_formatted(&self) -> String {
        format_yen(self.total_jpy)
    }
}

/// 延床面積と単価から積算を計算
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

/// 円金額を「X,XXX万円」形式にフォーマット (1万円以上なら万円単位)
pub fn format_yen(yen: f64) -> String {
    let abs = yen.abs();
    if abs >= 100_000_000.0 {
        // 1億円以上: X.X億円
        format!("{:.2}億円", yen / 100_000_000.0)
    } else if abs >= 10_000.0 {
        // 1万円以上: X,XXX万円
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
        // サンプル店舗 床面積 780m², 55万円/坪
        let r = estimate_cost(780.0, 550_000.0, "category-default");
        // 780 / 3.3058 ≒ 235.9 坪
        assert!((r.floor_area_tsubo - 235.94).abs() < 0.1);
        // 235.94 × 550,000 ≒ 1.298億円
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
