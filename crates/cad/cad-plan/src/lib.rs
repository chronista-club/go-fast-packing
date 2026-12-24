pub mod axo;
pub mod bridge;
pub mod check;
pub mod display_list;
pub mod edit;
pub mod elev;
pub mod geom;
pub mod geometry;
mod layout;
pub mod materials;
pub mod mcp;
pub mod model;
pub mod pdf;
mod png;
pub mod qty;
pub mod render_types;
pub mod site;
pub mod store;
pub mod svg;
pub mod text;
pub mod trace;
pub mod unfold;
mod wall_join;

pub use check::{FloorReport, Issue, Report, RoomReport, check};
pub use materials::{
    MaterialPalette, MaterialParams, MaterialSlot, SurfaceFinish, format_materials_kdl,
    parse_materials,
};
pub use model::*;
pub use site::{
    SiteBoundary, SiteContext, SiteFile, SiteLocation, SiteNeighbor, SitePt, SiteRoad, parse_site,
};
pub use text::{
    Edit, ElevationTextError, PatchError, TraceTextError, insert_elevation, insert_trace, patch,
};

pub const SUPPORTED_VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("KDL を読めない: {0}")]
    Syntax(club_kdl::Error),
    #[error(
        "この文書は gfp version={found} で、この実装が読めるのは version={supported} まで。新しい gfp-plan で開いてください"
    )]
    Version { found: u32, supported: u32 },
}

pub fn parse(text: &str) -> Result<Plan, Error> {
    let plan: Plan = club_kdl::from_str(text).map_err(Error::Syntax)?;
    if plan.gfp.version > SUPPORTED_VERSION {
        return Err(Error::Version {
            found: plan.gfp.version,
            supported: SUPPORTED_VERSION,
        });
    }
    Ok(plan)
}

pub fn validate(text: &str) -> Result<(Plan, Report), Error> {
    let plan = parse(text)?;
    let report = check(&plan);
    Ok((plan, report))
}
