//! GFP design-spec (KDL) → cad-core BIM thin 翻訳層 (solver の前段)
//!
//! ## 役割
//!
//! 3 層 architecture の **前段 → 後段の翻訳** を担う:
//!
//! ```text
//! 前段 design-spec.kdl (program / constraint / intent)
//!    │
//!    ↓ parse_design_spec  (このクレート)
//! 中間 DesignSpec (Rust struct)
//!    │
//!    ├─ emit_warnings  (このクレート、残る制約)
//!    │
//!    ↓ translate         (このクレート、モデル転写 + 4候補の配置生成)
//! 後段 cad-core::Project + SolverReport
//! ```
//!
//! ## 公開 API
//!
//! - [`parse_design_spec`] — KDL text → [`DesignSpec`]
//! - [`emit_warnings`] — 未対応項目を [`UnsupportedFeature`] として列挙
//! - [`translate`] / [`translate_with_report`] — DesignSpec → cad-core::Project
//!   (P6 solver が placement、report に infeasibility / adjacency)
//! - [`check_regulation`] — A1 法規 check (bcr/far/height 実測 + 法定選択肢照合)
//! - [`check_materials`] — A8 forbidden material check
//! - [`check_visual_axes`] — A6 視覚軸 check
//!
//! ## 現状 (P5/P6 時点) の制約
//!
//! - 配置は構成的 solver (region-fit 矩形 + obstacle avoid + feasibility 報告 +
//!   adjacency swap 改善 + 順序戦略 4 種の候補 ranking)。大域最適は保証しない
//! - axis 整列は soft (exact 整列は他 program と幾何的に両立しないケースがある)。
//!   「軸が遮られない」要件自体は [`check_visual_axes`] が検証し、未解決は合格にしない
//! - A2 intent は測定可能分のみ penalty 化 (美学的宣言は Noted 記録)。
//!   A9 は metadata persist のみ (principle 別の幾何 rubric は将来 phase)
//! - A8 の external-skin / internal / details は Wall 実体未生成のため未配布
//!
//! 詳細: `docs/DESIGN-SPEC-MAPPING.md`

pub mod anchor;
pub mod material_check;
pub mod parse;
pub mod regulation;
pub mod solver;
pub mod spec;
pub mod translate;
pub mod unsupported;
pub mod visual_axis;
pub mod wing;
pub mod zoning;

pub use material_check::{MaterialCheck, MaterialSurface, MaterialViolation, check_materials};
pub use parse::{ParseError, parse_design_spec};
pub use regulation::{
    BcrCheck, FarCheck, HeightCheck, RegulationCheck, ZoningStatutoryCheck, check_regulation,
};
pub use solver::{
    CandidateSummary, Infeasibility, IntentEntry, IntentReport, IntentStatus, OrderStrategy,
    Placement, PrePlaced, Rect, SolverReport,
};
pub use spec::DesignSpec;
pub use translate::{TranslateError, translate, translate_with_report};
pub use unsupported::{UnsupportedFeature, emit_warnings};
pub use visual_axis::{AxisResult, AxisStatus, VisualAxisCheck, check_visual_axes};
pub use wing::{Wing, collect_wings, resolve_wing_centroid};
pub use zoning::ZoningKind;
