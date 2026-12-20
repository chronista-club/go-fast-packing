#![deny(unsafe_code)]

pub mod estimate;
pub mod money;
pub mod session;
pub mod storage;
pub mod update;

pub fn item_amount(quantity: f64, unit_price: i64, base_price: Option<i64>) -> i64 {
    base_price.unwrap_or(0) + (quantity * unit_price as f64).round() as i64
}
