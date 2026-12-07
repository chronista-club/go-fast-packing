//! 積算の共通ドメイン。HTTP / MCP / GUI / ファイル I/O に依存しない。
pub mod estimate;
pub mod money;
pub mod session;
pub mod storage;
pub mod update;

/// 円単位の金額。基本料 + 数量 × 単価（四捨五入）。
pub fn item_amount(quantity: f64, unit_price: i64, base_price: Option<i64>) -> i64 {
    base_price.unwrap_or(0) + (quantity * unit_price as f64).round() as i64
}
