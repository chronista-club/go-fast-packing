//! 表示リストを既存の選択用データへ写す。配置は再計算せず、公開契約の桁だけを丸める。

use serde::Serialize;

use crate::display_list::{self, Command, DisplayList, ElementData, Shape};
use crate::model::Plan;
use crate::render_types::RenderError;

/// 平面図への当たり判定用。保存・検証結果や永続IDではない。
#[derive(Debug, Clone, Serialize)]
pub struct FloorGeometry {
    pub view_box: [f64; 4],
    /// SVG座標 (0, 0) に対応する文書座標。doc_x=origin[0]+svg_x、doc_y=origin[1]-svg_y。
    pub origin: [f64; 2],
    /// 階に明示された名前付き点。通り芯の交点は grid から導く。
    pub points: Vec<PointGeometry>,
    pub grid: GridGeometry,
    pub walls: Vec<WallGeometry>,
    pub openings: Vec<OpeningGeometry>,
    pub rooms: Vec<RoomGeometry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PointGeometry {
    pub name: String,
    pub x: f64,
    pub y: f64,
    /// 文書に記入された mm 値。丸めなし、y 上向き。
    pub doc_x: f64,
    pub doc_y: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct GridGeometry {
    pub x: Vec<GridXGeometry>,
    pub y: Vec<GridYGeometry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GridXGeometry {
    pub name: String,
    pub x: f64,
    /// 文書に記入された位置 (mm)。SVG座標への変換・丸めなし。
    pub at_mm: f64,
    /// 描画する破線の始点・終点 (SVG座標)。符号のバブルは含まない。
    pub line: [[f64; 2]; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bubble: Option<GridBubbleGeometry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GridYGeometry {
    pub name: String,
    pub y: f64,
    /// 文書に記入された位置 (mm)。SVG座標への変換・丸めなし。
    pub at_mm: f64,
    /// 描画する破線の始点・終点 (SVG座標)。符号のバブルは含まない。
    pub line: [[f64; 2]; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bubble: Option<GridBubbleGeometry>,
}

/// 通り芯の符号を囲む円。SVGと同じく、中心は小数1桁、半径は整数。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct GridBubbleGeometry {
    pub center: [f64; 2],
    pub radius: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct WallGeometry {
    pub name: String,
    /// exterior または partition（KDL の綴り）。
    pub kind: &'static str,
    pub thickness_mm: f64,
    /// 解決前の点参照名（例: X1/Y1）。座標ではない。
    pub from: String,
    pub to: String,
    /// 壁の芯の from → to（SVG座標、通り芯のlineと同じ小数1桁）。
    pub axis: [[f64; 2]; 2],
    pub polygon: [[f64; 2]; 4],
}

#[derive(Debug, Clone, Serialize)]
pub struct OpeningGeometry {
    pub name: String,
    /// door または window。開き方の自由記述 kind とは別。
    pub kind: &'static str,
    pub wall: String,
    /// 壁 from から開口中心までの距離。
    pub at_mm: f64,
    pub width_mm: f64,
    pub polygon: [[f64; 2]; 4],
}

#[derive(Debug, Clone, Serialize)]
pub struct RoomGeometry {
    pub name: String,
    #[serde(rename = "use")]
    pub use_: Option<String>,
    pub polygon: Vec<[f64; 2]>,
}

/// 表示リストの主形状と通り芯の円を選択用契約へ写す。座標だけを描画と同じ桁に丸める。
/// 下図画像なしのrender_floorに対応する。明示点・通り芯の文書値と寸法は丸めない。
pub fn floor_geometry(plan: &Plan, floor: &str) -> Result<FloorGeometry, RenderError> {
    Ok(display_list::floor_display_list(plan, floor, None)?.geometry())
}

impl DisplayList {
    /// 導出済みのリストを再利用する入口。主形状と通り芯の円を読み、配置は再計算しない。
    /// 円がなくても通り芯は残し、bubbleだけNoneにする。円が複数あれば最初を使う。
    pub fn geometry(&self) -> FloorGeometry {
        let mut g = FloorGeometry {
            view_box: self.view_box.map(|v| number(v, 0)),
            origin: self.origin,
            points: vec![],
            grid: GridGeometry {
                x: vec![],
                y: vec![],
            },
            walls: vec![],
            openings: vec![],
            rooms: vec![],
        };
        // 主形状の線とは別の命令にある円をsourceで結ぶ。配置や半径は逆算しない。
        let mut bubbles = vec![None; self.elements.len()];
        for command in &self.commands {
            if let Command::Draw(draw) = command
                && let Some(source) = draw.source
                && let Shape::Circle { center, radius } = &draw.shape
                && let Some(bubble) = bubbles.get_mut(source)
            {
                bubble.get_or_insert(GridBubbleGeometry {
                    center: rounded(*center),
                    radius: number(*radius, 0),
                });
            }
        }
        for (source, e) in self.elements.iter().enumerate() {
            let Some(Command::Draw(draw)) = self.commands.get(e.command) else {
                continue;
            };
            let name = || e.name.clone().unwrap_or_default();
            match (&e.data, &draw.shape) {
                (ElementData::Point { doc_x, doc_y }, Shape::Point { at }) => {
                    g.points.push(PointGeometry {
                        name: name(),
                        x: number(at[0], 1),
                        y: number(at[1], 1),
                        doc_x: *doc_x,
                        doc_y: *doc_y,
                    })
                }
                (ElementData::GridX { at_mm }, Shape::Line { from, to }) => {
                    g.grid.x.push(GridXGeometry {
                        name: name(),
                        x: number(from[0], 1),
                        at_mm: *at_mm,
                        line: [rounded(*from), rounded(*to)],
                        bubble: bubbles[source],
                    })
                }
                (ElementData::GridY { at_mm }, Shape::Line { from, to }) => {
                    g.grid.y.push(GridYGeometry {
                        name: name(),
                        y: number(from[1], 1),
                        at_mm: *at_mm,
                        line: [rounded(*from), rounded(*to)],
                        bubble: bubbles[source],
                    })
                }
                (
                    ElementData::Wall {
                        wall_kind,
                        thickness_mm,
                        from,
                        to,
                        axis,
                    },
                    Shape::Polygon { points },
                ) => {
                    if let Ok(p) = <&[[f64; 2]; 4]>::try_from(points.as_slice()) {
                        g.walls.push(WallGeometry {
                            name: name(),
                            kind: if wall_kind == "exterior" {
                                "exterior"
                            } else {
                                "partition"
                            },
                            thickness_mm: *thickness_mm,
                            from: from.clone(),
                            to: to.clone(),
                            axis: axis.map(rounded),
                            polygon: p.map(rounded),
                        });
                    }
                }
                (
                    ElementData::Door {
                        wall,
                        at_mm,
                        width_mm,
                    }
                    | ElementData::Window {
                        wall,
                        at_mm,
                        width_mm,
                    },
                    Shape::Polygon { points },
                ) => {
                    if let Ok(p) = <&[[f64; 2]; 4]>::try_from(points.as_slice()) {
                        g.openings.push(OpeningGeometry {
                            name: name(),
                            kind: if matches!(e.data, ElementData::Door { .. }) {
                                "door"
                            } else {
                                "window"
                            },
                            wall: wall.clone(),
                            at_mm: *at_mm,
                            width_mm: *width_mm,
                            polygon: p.map(rounded),
                        });
                    }
                }
                (ElementData::Room { use_ }, Shape::Polygon { points }) => {
                    g.rooms.push(RoomGeometry {
                        name: name(),
                        use_: use_.clone(),
                        polygon: points.iter().copied().map(rounded).collect(),
                    })
                }
                _ => {}
            }
        }
        g
    }
}
fn rounded(p: [f64; 2]) -> [f64; 2] {
    p.map(|v| number(v, 1))
}
// RustのSVG書式と同じ丸め。f64::roundへ置換しない。
fn number(value: f64, precision: usize) -> f64 {
    format!("{value:.precision$}")
        .parse()
        .expect("formatted f64")
}
