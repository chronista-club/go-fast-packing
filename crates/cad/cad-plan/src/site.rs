use club_kdl::KdlDeserialize;
use serde::Serialize;

use crate::model::{GfpHeader, Mm};
use crate::{Error, SUPPORTED_VERSION};

/// `GFP/site.gfp`（周辺環境レイヤー）のルート文書。
///
/// 建物本体（`GFP/plan.gfp`）とは独立したレイヤーとして敷地境界・前面道路・隣棟ボリュームを保持し、
/// 同じ mm 座標系で 3D / 配置図へ合成する。
#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(document)]
pub struct SiteFile {
    #[kdl(child)]
    pub gfp: GfpHeader,
    #[kdl(child)]
    pub site: SiteContext,
}

#[derive(Debug, Clone, Default, Serialize, KdlDeserialize)]
#[kdl(name = "site")]
pub struct SiteContext {
    #[kdl(child)]
    pub boundary: Option<SiteBoundary>,
    #[kdl(children)]
    pub roads: Vec<SiteRoad>,
    #[kdl(children)]
    pub neighbors: Vec<SiteNeighbor>,
}

#[derive(Debug, Clone, Default, Serialize, KdlDeserialize)]
#[kdl(name = "boundary")]
pub struct SiteBoundary {
    #[kdl(children)]
    pub pts: Vec<SitePt>,
}

#[derive(Debug, Clone, Copy, Serialize, KdlDeserialize)]
#[kdl(name = "pt")]
pub struct SitePt {
    #[kdl(property)]
    pub x: Mm,
    #[kdl(property)]
    pub y: Mm,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "road")]
pub struct SiteRoad {
    #[kdl(argument)]
    pub name: Option<String>,
    #[kdl(property)]
    pub width: Mm,
    #[kdl(property)]
    pub sidewalk: Option<Mm>,
    #[kdl(child)]
    pub from: SiteFrom,
    #[kdl(child)]
    pub to: SiteTo,
}

#[derive(Debug, Clone, Copy, Serialize, KdlDeserialize)]
#[kdl(name = "from")]
pub struct SiteFrom {
    #[kdl(property)]
    pub x: Mm,
    #[kdl(property)]
    pub y: Mm,
}

#[derive(Debug, Clone, Copy, Serialize, KdlDeserialize)]
#[kdl(name = "to")]
pub struct SiteTo {
    #[kdl(property)]
    pub x: Mm,
    #[kdl(property)]
    pub y: Mm,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "neighbor")]
pub struct SiteNeighbor {
    #[kdl(argument)]
    pub name: Option<String>,
    #[kdl(property)]
    pub height: Mm,
    #[kdl(property)]
    pub base: Option<Mm>,
    #[kdl(children)]
    pub pts: Vec<SitePt>,
}

pub fn parse_site(text: &str) -> Result<SiteFile, Error> {
    let doc: SiteFile = club_kdl::from_str(text).map_err(Error::Syntax)?;
    if doc.gfp.version > SUPPORTED_VERSION {
        return Err(Error::Version {
            found: doc.gfp.version,
            supported: SUPPORTED_VERSION,
        });
    }
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_site_reads_boundary_roads_and_neighbors() {
        let kdl = r#"
gfp version=1
site {
    boundary {
        pt x=-1500 y=-2000
        pt x=13000 y=-2000
        pt x=13000 y=13500
        pt x=-1500 y=13500
    }
    road "茶沢通り" width=10000 sidewalk=1800 {
        from x=-18000 y=-7000
        to x=30000 y=-7000
    }
    neighbor "西側テナントビル" height=11000 {
        pt x=-11000 y=0
        pt x=-2500 y=0
        pt x=-2500 y=12000
        pt x=-11000 y=12000
    }
}
"#;
        let doc = parse_site(kdl).expect("site.gfp should parse");
        assert_eq!(doc.gfp.version, 1);
        assert_eq!(doc.site.boundary.as_ref().unwrap().pts.len(), 4);
        assert_eq!(doc.site.roads.len(), 1);
        assert_eq!(doc.site.roads[0].name.as_deref(), Some("茶沢通り"));
        assert_eq!(doc.site.roads[0].width.0, 10000.0);
        assert_eq!(doc.site.roads[0].sidewalk.map(|m| m.0), Some(1800.0));
        assert_eq!(doc.site.neighbors.len(), 1);
        assert_eq!(doc.site.neighbors[0].height.0, 11000.0);
        assert_eq!(doc.site.neighbors[0].pts.len(), 4);
    }

    #[test]
    fn parse_site_rejects_future_version() {
        let kdl = "gfp version=99\nsite {}\n";
        assert!(matches!(
            parse_site(kdl),
            Err(Error::Version { found: 99, .. })
        ));
    }
}
