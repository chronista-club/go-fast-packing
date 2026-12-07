//! 文書の型 (GFP plan、`gfp version=1`)。club-kdl の derive でそのまま写る。
//!
//! 単位は mm、面積は ㎡ (報告側で換算)。同一性は記号 (`name`) で、UUID は無い。
//! 点の参照は `"X3/Y1"` (通り芯の交点) か `"P1"` (名前付きの点)。

use club_kdl::KdlDeserialize;
use serde::Serialize;

/// 整数 (`150`) も小数 (`150.5`) も受ける数値の newtype を作る
/// (club-kdl 0.14 の `f64` は小数リテラルしか受けないので、文書側に `.0` を強いない)。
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

/// 文書全体。top-level は `gfp` と `building` の 2 ノード。
#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(document)]
pub struct Plan {
    #[kdl(child)]
    pub gfp: GfpHeader,
    #[kdl(child)]
    pub building: Building,
}

/// `gfp version=1` — 文書の版。読める上限は [`crate::SUPPORTED_VERSION`]。
#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "gfp")]
pub struct GfpHeader {
    #[kdl(property)]
    pub version: u32,
}

/// `building "青葉邸" use="専用住宅" structure="wood" { grid ...; floor ... }`
#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "building")]
pub struct Building {
    #[kdl(argument)]
    pub name: String,
    /// 主要用途 (自由記述。確認申請の用途名をそのまま)
    #[kdl(property(rename = "use"))]
    pub use_: Option<String>,
    /// 構造 (自由記述。"wood" / "steel" / "rc" 等)
    #[kdl(property)]
    pub structure: Option<String>,
    /// 通り芯。階をまたいで共有する
    #[kdl(child)]
    pub grid: Option<Grid>,
    #[kdl(children)]
    pub floors: Vec<Floor>,
}

/// `grid { x "X1" 0; y "Y1" 0 }` — 通り芯。交点 `"X1/Y1"` が点になる。
#[derive(Debug, Clone, Default, Serialize, KdlDeserialize)]
#[kdl(name = "grid")]
pub struct Grid {
    #[kdl(children)]
    pub x: Vec<XAxis>,
    #[kdl(children)]
    pub y: Vec<YAxis>,
}

/// `x "X1" 0` — X 方向の通り芯 (位置は mm)
#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "x")]
pub struct XAxis {
    #[kdl(argument)]
    pub name: String,
    #[kdl(argument)]
    pub position: Mm,
}

/// `y "Y1" 0` — Y 方向の通り芯 (位置は mm)
#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "y")]
pub struct YAxis {
    #[kdl(argument)]
    pub name: String,
    #[kdl(argument)]
    pub position: Mm,
}

/// `floor "1F" level=0 height=2900 { point / wall / door / window / room / dim }`
#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "floor")]
pub struct Floor {
    #[kdl(argument)]
    pub name: String,
    /// FL (mm、GL 基準)
    #[kdl(property)]
    pub level: Mm,
    /// 階高 (mm)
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
    /// 下図 (既存図面 PDF の頁)。階に 1 つ
    #[kdl(child)]
    pub underlay: Option<Underlay>,
    /// 未解釈の線 (壁候補など)。面積や外壁の輪には入らない
    #[kdl(children)]
    pub sketches: Vec<Sketch>,
    /// 展開図 (部屋の内側から見た壁の面。実測メモから起こす)
    #[kdl(children)]
    pub elevations: Vec<Elevation>,
}

/// `point "P1" x=4550 y=2730` — 通り芯に乗らない点だけ名前を付ける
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

/// `wall "EW-S" from="X1/Y1" to="X5/Y1" kind="exterior" thickness=150`
///
/// 壁芯は from → to。厚さは芯から両側 thickness/2。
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
    /// 壁高 (mm)。省略時は階高
    #[kdl(property)]
    pub height: Option<Mm>,
}

/// 壁の種別。外壁 (`exterior`) が閉じた輪を作ると、その面積が床面積になる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, KdlDeserialize)]
pub enum WallKind {
    #[kdl(rename = "exterior")]
    Exterior,
    #[kdl(rename = "partition")]
    Partition,
}

/// `door "D1" wall="W1" at=1365 width=780 height=2000 kind="sliding"`
///
/// `at` は壁の from からの距離で、**開口の中心** (mm)。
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
    /// 開き方 (自由記述。"sliding" / "hinged" / "folding" 等)
    #[kdl(property)]
    pub kind: Option<String>,
}

/// `window "AW1" wall="EW-S" at=1820 width=1650 height=2000 sill=0 kind="sliding"`
///
/// `at` は壁の from からの距離で、**開口の中心** (mm)。`sill` は床からの腰高 (省略時 0)。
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

/// `room "LDK" use="living" { corners "X1/Y1" "X3/Y1" "X3/Y3" "X1/Y3" }`
///
/// corners は芯の点の輪。面積は芯面積 = 床面積の内訳。
#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "room")]
pub struct Room {
    #[kdl(argument)]
    pub name: String,
    /// 用途 (自由記述。"living" / "bedroom" / "kitchen" 等)
    #[kdl(property(rename = "use"))]
    pub use_: Option<String>,
    #[kdl(child, unwrap_args)]
    pub corners: Vec<String>,
}

/// `dim from="X1/Y1" to="X5/Y1" offset=-1200` — 任意の寸法線 (表示のみ、値は導出)
#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "dim")]
pub struct Dim {
    #[kdl(property)]
    pub from: String,
    #[kdl(property)]
    pub to: String,
    /// 寸法線を置く側のオフセット (mm、from→to の左が正)
    #[kdl(property)]
    pub offset: Option<Mm>,
}

/// `underlay "設計図/01 建築図.pdf" page=15 mm-per-pt=17.6357 origin-x=291.5 origin-y=23.0`
///
/// 下図。案件フォルダからの相対パスの PDF と頁 (1 始まり)。頁の表示座標 (pt、左下原点・y 上向き、
/// `/Rotate` 適用後) を `mm = (pt − origin) × mm-per-pt` で文書の mm に写す。描画は頁の画像を半透明で敷く。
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

/// `sketch source="設計図/01 建築図.pdf" page=15 { line x1=0 y1=0 x2=7280 y2=0 thickness=150 }`
///
/// 未解釈の線 (plan_trace が入れる壁候補など、mm)。面積・外壁の輪・書き出しには入らない。
/// Agent が読んで `grid` / `wall` を書く材料。要らなくなったら消す。
#[derive(Debug, Clone, Default, Serialize, KdlDeserialize)]
#[kdl(name = "sketch")]
pub struct Sketch {
    /// 出どころ (PDF の相対パスなど、自由記述)
    #[kdl(property)]
    pub source: Option<String>,
    #[kdl(property)]
    pub page: Option<u32>,
    #[kdl(children)]
    pub lines: Vec<SketchLine>,
}

/// `line x1=0 y1=0 x2=7280 y2=0 thickness=150` — 候補の線 (芯、mm)。`thickness` は壁候補の厚さ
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

/// `elevation "和室" height=2320 source="実測メモ.jpg" { face "東" … }` — 部屋の展開図
///
/// 部屋の内側から見た壁の面を並べる。平面 (点・壁) とは別に持つ — 実測メモは面ごとに測るので、
/// 向かい合う面の幅が数 mm 違っても合わせずにそのまま残す (違いは注意で知らせる)。
#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "elevation")]
pub struct Elevation {
    #[kdl(argument)]
    pub name: String,
    /// 天井高 (mm)。省略時は階高
    #[kdl(property)]
    pub height: Option<Mm>,
    /// 原資料 (実測メモの写真のファイル名など、自由記述)
    #[kdl(property)]
    pub source: Option<String>,
    /// 平面から起こした部屋 (`room "和室"` の名前。`plan_unfold` が書く)。あれば天井・床の面積は
    /// その部屋の内法の輪から出し、平面を直して面の幅が合わなくなれば注意が出る
    #[kdl(property)]
    pub room: Option<String>,
    /// 工事の範囲と仕上 (書いた部位だけが数量の行になる)
    #[kdl(children)]
    pub finishes: Vec<Finish>,
    #[kdl(children)]
    pub faces: Vec<Face>,
}

/// `finish "壁" "クロス張替"` — 仕上げる部位 (壁 / 天井 / 床 / 廻り縁 / 幅木) と仕様 (自由記述、省略可)
#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "finish")]
pub struct Finish {
    #[kdl(argument)]
    pub part: String,
    #[kdl(argument)]
    pub spec: Option<String>,
}

/// `face "東" width=2950 { chain #null 830 170 990 70; opening …; column …; band …; note … }`
///
/// `chain` は部屋の内側から壁を見て**左から**の寸法の列。`#null` は未記入で、全幅 (`width`) との
/// 差引で出す。`width` が無ければ列の合計が全幅。列が無ければ全幅 1 区間。
#[derive(Debug, Clone, Serialize, KdlDeserialize)]
#[kdl(name = "face")]
pub struct Face {
    #[kdl(argument)]
    pub name: String,
    #[kdl(property)]
    pub width: Option<Mm>,
    /// 天井高 (mm)。省略時は elevation の height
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

/// `opening "窓" span=4 height=925 sill=1050 guess="sill"` — 寸法の列の区間 (1 始まり) に乗る開口
///
/// `sill` は床からの下端 (省略時 0)。`height` を省くと上の帯 (`band`) の下端まで (差引)。
/// `guess` は書いていない値 (仮置き) の項目名を空白区切りで (`span` / `height` / `sill`)。
/// `keep` は建具の扱い: `#true` そのまま残す、`#false` 交換・新設する、書かない = 未確認。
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
    /// 種類 (自由記述。"窓" / "押入" / "ふすま" 等)
    #[kdl(property)]
    pub kind: Option<String>,
    #[kdl(property)]
    pub guess: Option<String>,
    #[kdl(property)]
    pub keep: Option<bool>,
}

/// `column "柱" span=4` — 区間いっぱいの縦の部材 (柱・見切り)。床から天井まで。`guess` は `span`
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

/// `band "上部" depth=230` — 天井から `depth` までの横の帯 (小壁・欄間)。`guess` は `depth`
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

/// `line tick=2` (区間の境の縦線、床から天井。0 が左端) か `line span=2 y=1820` (区間の幅の横線、床から y)
///
/// メモに描いてある線 (見切り・鴨居・柱の縁) で、開口や柱とまでは言えないもの。`guess` は `tick` / `span` / `y`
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

/// `note "パテ？" span=2 check=#true` — 書き込み。`span` があればその区間に、無ければ面の横に書く。
/// `check=#true` は要確認 (報告の `to_confirm` と図の横の一覧に出る)。`y` は床からの高さ (mm)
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
