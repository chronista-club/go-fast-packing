//! 採用数量の正確な千分量と円演算。旧float数量はこの契約へ暗黙変換しない。
use anyhow::{Result, ensure};

pub const MAX_SAFE: i64 = 9_007_199_254_740_991;

pub fn safe(value: i128) -> Result<i64> {
    ensure!(
        value.unsigned_abs() <= MAX_SAFE as u128,
        "金額が安全整数の上限を超えています"
    );
    Ok(value as i64)
}

pub fn milli(value: &str) -> Result<u64> {
    let (whole, fraction) = value
        .split_once('.')
        .ok_or_else(|| anyhow::anyhow!("正確数量は小数3桁です"))?;
    ensure!(
        !whole.is_empty()
            && whole.len() <= 10
            && fraction.len() == 3
            && whole.bytes().all(|c| c.is_ascii_digit())
            && fraction.bytes().all(|c| c.is_ascii_digit())
            && (whole == "0" || !whole.starts_with('0')),
        "正確数量は非負・小数3桁の標準表記です"
    );
    let result = whole
        .parse::<u64>()?
        .checked_mul(1000)
        .and_then(|n| n.checked_add(fraction.parse::<u64>().ok()?))
        .ok_or_else(|| anyhow::anyhow!("正確数量が上限を超えています"))?;
    ensure!(result <= 1_000_000_000_000, "正確数量が上限を超えています");
    Ok(result)
}

pub fn decimal(value: u64) -> String {
    format!("{}.{:03}", value / 1000, value % 1000)
}

pub fn exact_amount(
    quantity: f64,
    exact: &str,
    unit_price: i64,
    base_price: Option<i64>,
) -> Result<i64> {
    let q = milli(exact)?;
    ensure!(
        quantity.is_finite() && quantity == exact.parse::<f64>()?,
        "正確数量と表示数量が一致しません"
    );
    let base = base_price.unwrap_or(0);
    ensure!(
        (0..=1_000_000_000_000).contains(&unit_price) && (0..=1_000_000_000_000).contains(&base),
        "管理行の単価・基本料は非負で上限以内です"
    );
    safe((i128::from(q) * i128::from(unit_price) + 500) / 1000 + i128::from(base))
}
