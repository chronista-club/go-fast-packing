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
