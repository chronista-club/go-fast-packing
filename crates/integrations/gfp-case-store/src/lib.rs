//! 案件正本の共通保存adapter。業務モデルと通信JSONの契約は呼出元が所有する。
#![deny(unsafe_code)]
pub use gfp_case_format as codec;
pub mod boundary;
pub mod confirmations;
pub mod costing;
pub mod history;
mod mutation;
pub mod premises;
pub mod store;
pub mod strategies;

pub mod quantity_calculations;

pub mod review_versions;
