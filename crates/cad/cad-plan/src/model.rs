use club_kdl::KdlDeserialize;
use serde::Serialize;

// club-kdl の f64 は小数リテラルのみ受けるため整数・小数の両方を受ける newtype を使う。
macro_rules! number_newtype {
    ($name:ident, $doc:literal, $expect:literal) => {
        #[doc = $doc]
        #[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default, Serialize)]
        #[serde(transparent)]
        pub struct $name(pub f64);

        impl<'de> club_kdl::FromKdlValue<'de> for $name {
            fn from_kdl_value(value: &'de club_kdl::Value<'de>) -> club_kdl::Result<Self> {
                match value {
                    club_kdl::Value::Integer(i) => Ok($name(*i as f64)),
                    club_kdl::Value::Float(f) => Ok($name(*f)),
                    other => Err(club_kdl::Error::type_mismatch($expect, other)),
                }
            }
        }

        impl From<$name> for f64 {
            fn from(v: $name) -> f64 {
                v.0
            }
        }
    };
}

number_newtype!(
    Mm,
    "長さ (mm)。KDL の整数 (`150`) も小数 (`150.5`) も受ける。",
    "number (mm)"
);
number_newtype!(
    Num,
    "単位を持たない数値 (pt や比)。下図の `mm-per-pt` と原点に使う。",
    "number"
);

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(document)]
pub struct Plan {
    #[kdl(child)]
    pub gfp: GfpHeader,
    #[kdl(child)]
    pub building: Building,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "gfp")]
pub struct GfpHeader {
    #[kdl(property)]
    pub version: u32,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "building")]
pub struct Building {
    #[kdl(argument)]
    pub name: String,
    #[kdl(property(rename = "use"))]
    pub use_: Option<String>,
    #[kdl(property)]
    pub structure: Option<String>,
    #[kdl(child)]
    pub grid: Option<Grid>,
    #[kdl(children)]
    pub floors: Vec<Floor>,
}

#[derive(Debug, Clone, Default, Serialize, KdlDeserialize)]
#[kdl(name = "grid")]
pub struct Grid {
    #[kdl(children)]
    pub x: Vec<XAxis>,
    #[kdl(children)]
    pub y: Vec<YAxis>,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "x")]
pub struct XAxis {
    #[kdl(argument)]
    pub name: String,
    #[kdl(argument)]
    pub position: Mm,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "y")]
pub struct YAxis {
    #[kdl(argument)]
    pub name: String,
    #[kdl(argument)]
    pub position: Mm,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "floor")]
pub struct Floor {
    #[kdl(argument)]
    pub name: String,
    #[kdl(property)]
    pub level: Mm,
    #[kdl(property)]
    pub height: Mm,
    #[kdl(children)]
    pub points: Vec<Point>,
    #[kdl(children)]
    pub walls: Vec<Wall>,
    #[kdl(children)]
    pub doors: Vec<Door>,
    #[kdl(children)]
    pub windows: Vec<Window>,
    #[kdl(children)]
    pub rooms: Vec<Room>,
    #[kdl(children)]
    pub dims: Vec<Dim>,
    #[kdl(child)]
    pub underlay: Option<Underlay>,
    #[kdl(children)]
    pub sketches: Vec<Sketch>,
    #[kdl(children)]
    pub elevations: Vec<Elevation>,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "point")]
pub struct Point {
    #[kdl(argument)]
    pub name: String,
    #[kdl(property)]
    pub x: Mm,
    #[kdl(property)]
    pub y: Mm,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "wall")]
pub struct Wall {
    #[kdl(argument)]
    pub name: String,
    #[kdl(property)]
    pub from: String,
    #[kdl(property)]
    pub to: String,
    #[kdl(property)]
    pub kind: WallKind,
    #[kdl(property)]
    pub thickness: Mm,
    #[kdl(property)]
    pub height: Option<Mm>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, KdlDeserialize)]
pub enum WallKind {
    #[kdl(rename = "exterior")]
    Exterior,
    #[kdl(rename = "partition")]
    Partition,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "door")]
pub struct Door {
    #[kdl(argument)]
    pub name: String,
    #[kdl(property)]
    pub wall: String,
    #[kdl(property)]
    pub at: Mm,
    #[kdl(property)]
    pub width: Mm,
    #[kdl(property)]
    pub height: Mm,
    #[kdl(property)]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "window")]
pub struct Window {
    #[kdl(argument)]
    pub name: String,
    #[kdl(property)]
    pub wall: String,
    #[kdl(property)]
    pub at: Mm,
    #[kdl(property)]
    pub width: Mm,
    #[kdl(property)]
    pub height: Mm,
    #[kdl(property)]
    pub sill: Option<Mm>,
    #[kdl(property)]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "room")]
pub struct Room {
    #[kdl(argument)]
    pub name: String,
    #[kdl(property(rename = "use"))]
    pub use_: Option<String>,
    #[kdl(child, unwrap_args)]
    pub corners: Vec<String>,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "dim")]
pub struct Dim {
    #[kdl(property)]
    pub from: String,
    #[kdl(property)]
    pub to: String,
    #[kdl(property)]
    pub offset: Option<Mm>,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "underlay")]
pub struct Underlay {
    #[kdl(argument)]
    pub pdf: String,
    #[kdl(property)]
    pub page: u32,
    #[kdl(property(rename = "mm-per-pt"))]
    pub mm_per_pt: Num,
    #[kdl(property(rename = "origin-x"))]
    pub origin_x: Num,
    #[kdl(property(rename = "origin-y"))]
    pub origin_y: Num,
}

#[derive(Debug, Clone, Default, Serialize, KdlDeserialize)]
#[kdl(name = "sketch")]
pub struct Sketch {
    #[kdl(property)]
    pub source: Option<String>,
    #[kdl(property)]
    pub page: Option<u32>,
    #[kdl(children)]
    pub lines: Vec<SketchLine>,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "line")]
pub struct SketchLine {
    #[kdl(property)]
    pub x1: Mm,
    #[kdl(property)]
    pub y1: Mm,
    #[kdl(property)]
    pub x2: Mm,
    #[kdl(property)]
    pub y2: Mm,
    #[kdl(property)]
    pub thickness: Option<Mm>,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "elevation")]
pub struct Elevation {
    #[kdl(argument)]
    pub name: String,
    #[kdl(property)]
    pub height: Option<Mm>,
    #[kdl(property)]
    pub source: Option<String>,
    #[kdl(property)]
    pub room: Option<String>,
    #[kdl(children)]
    pub finishes: Vec<Finish>,
    #[kdl(children)]
    pub faces: Vec<Face>,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "finish")]
pub struct Finish {
    #[kdl(argument)]
    pub part: String,
    #[kdl(argument)]
    pub spec: Option<String>,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "face")]
pub struct Face {
    #[kdl(argument)]
    pub name: String,
    #[kdl(property)]
    pub width: Option<Mm>,
    #[kdl(property)]
    pub height: Option<Mm>,
    #[kdl(child, unwrap_args)]
    pub chain: Vec<Option<Mm>>,
    #[kdl(children)]
    pub openings: Vec<FaceOpening>,
    #[kdl(children)]
    pub columns: Vec<Column>,
    #[kdl(children)]
    pub bands: Vec<Band>,
    #[kdl(children)]
    pub lines: Vec<FaceLine>,
    #[kdl(children)]
    pub notes: Vec<Note>,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "opening")]
pub struct FaceOpening {
    #[kdl(argument)]
    pub name: Option<String>,
    #[kdl(property)]
    pub span: u32,
    #[kdl(property)]
    pub height: Option<Mm>,
    #[kdl(property)]
    pub sill: Option<Mm>,
    #[kdl(property)]
    pub kind: Option<String>,
    #[kdl(property)]
    pub guess: Option<String>,
    #[kdl(property)]
    pub keep: Option<bool>,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "column")]
pub struct Column {
    #[kdl(argument)]
    pub name: Option<String>,
    #[kdl(property)]
    pub span: u32,
    #[kdl(property)]
    pub guess: Option<String>,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "band")]
pub struct Band {
    #[kdl(argument)]
    pub name: Option<String>,
    #[kdl(property)]
    pub depth: Mm,
    #[kdl(property)]
    pub guess: Option<String>,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "line")]
pub struct FaceLine {
    #[kdl(property)]
    pub tick: Option<u32>,
    #[kdl(property)]
    pub span: Option<u32>,
    #[kdl(property)]
    pub y: Option<Mm>,
    #[kdl(property)]
    pub guess: Option<String>,
}

#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "note")]
pub struct Note {
    #[kdl(argument)]
    pub text: String,
    #[kdl(property)]
    pub span: Option<u32>,
    #[kdl(property)]
    pub y: Option<Mm>,
    #[kdl(property)]
    pub check: Option<bool>,
}
