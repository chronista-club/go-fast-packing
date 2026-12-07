//! cad-core への一方向の橋。文書を `cad_core::Building` に写し、既存の派生 (dxf / glb / JSON) を
//! そのまま使う。cad-core 側は変えない (「別々に変更できる」原則)。

use std::collections::HashMap;

use cad_core::{
    AreaZone, AreaZoneKind, Building, Floor as CoreFloor, GridAxis, Opening, OpeningKind, Point2D,
    Space, SpaceUseType, Wall as CoreWall, WallKind as CoreWallKind,
};

use crate::check::{exterior_loops, is_void_use, points};
use crate::geom::Pt;
use crate::model::{Plan, WallKind};

fn p2(p: Pt) -> Point2D {
    Point2D::new(p.x, p.y)
}

/// 文書 → cad-core Building。解決できない要素 (未定義の点を参照する壁など) は写さない。
pub fn to_building(plan: &Plan) -> Building {
    let mut b = Building::new(&plan.building.name);
    b.metadata.primary_use = plan.building.use_.clone();
    if let Some(g) = &plan.building.grid {
        for a in &g.x {
            b.grid.x_axes.push(GridAxis::new(&a.name, a.position.0));
        }
        for a in &g.y {
            b.grid.y_axes.push(GridAxis::new(&a.name, a.position.0));
        }
    }
    for (index, floor) in plan.building.floors.iter().enumerate() {
        let pts = points(plan, floor);
        let mut f = CoreFloor::new(&floor.name, floor.level.0, floor.height.0);
        let mut wall_ids: HashMap<&str, uuid::Uuid> = HashMap::new();
        for w in &floor.walls {
            let (Some(a), Some(bp)) = (pts.resolve(&w.from), pts.resolve(&w.to)) else {
                continue;
            };
            let kind = match w.kind {
                WallKind::Exterior => CoreWallKind::Exterior,
                WallKind::Partition => CoreWallKind::Partition,
            };
            let mut cw = CoreWall::new(&w.name, p2(a), p2(bp), w.thickness.0, kind);
            cw.height = w.height.map(|h| h.0);
            wall_ids.insert(&w.name, cw.id);
            f.walls.push(cw);
        }
        for d in &floor.doors {
            let Some(&wid) = wall_ids.get(d.wall.as_str()) else {
                continue;
            };
            let o = Opening::new_door(
                &d.name,
                wid,
                d.at.0,
                d.width.0,
                d.height.0,
                door_kind(d.kind.as_deref()),
            );
            link(&mut f, wid, o.id);
            f.openings.push(o);
        }
        for w in &floor.windows {
            let Some(&wid) = wall_ids.get(w.wall.as_str()) else {
                continue;
            };
            let o = Opening::new_window(
                &w.name,
                wid,
                w.at.0,
                w.width.0,
                w.height.0,
                w.sill.map(|s| s.0).unwrap_or(0.0),
                window_kind(w.kind.as_deref()),
            );
            link(&mut f, wid, o.id);
            f.openings.push(o);
        }
        for r in &floor.rooms {
            let poly: Option<Vec<Point2D>> =
                r.corners.iter().map(|c| pts.resolve(c).map(p2)).collect();
            let Some(poly) = poly else { continue };
            let mut s = Space::new(&r.name, poly, use_type(r.use_.as_deref()));
            s.symbol = r.name.clone();
            f.spaces.push(s);
        }
        if let Ok(loops) = exterior_loops(plan, floor) {
            for (i, l) in loops.iter().enumerate() {
                let boundary: Vec<Point2D> = l.iter().copied().map(p2).collect();
                f.area_zones.push(AreaZone::new(
                    format!("{}-{}", floor.name, i + 1),
                    AreaZoneKind::FloorArea,
                    boundary.clone(),
                ));
                // 建築面積は最初の階 (最下階) の外壁の輪で近似する
                if index == 0 {
                    b.building_area_zones.push(AreaZone::new(
                        format!("BA-{}", i + 1),
                        AreaZoneKind::BuildingArea,
                        boundary,
                    ));
                }
            }
        }
        b.add_floor(f);
    }
    b
}

fn link(f: &mut CoreFloor, wall_id: uuid::Uuid, opening_id: uuid::Uuid) {
    if let Some(w) = f.walls.iter_mut().find(|w| w.id == wall_id) {
        w.opening_ids.push(opening_id);
    }
}

fn door_kind(kind: Option<&str>) -> OpeningKind {
    match kind.map(|k| k.trim().to_ascii_lowercase()).as_deref() {
        Some("sliding") => OpeningKind::SlidingDoor,
        Some("sliding-double") => OpeningKind::SlidingDoorDouble,
        Some("double") => OpeningKind::DoubleDoor,
        Some("folding") => OpeningKind::FoldingDoor,
        Some("automatic") => OpeningKind::AutomaticDoor,
        _ => OpeningKind::SingleDoor,
    }
}

fn window_kind(kind: Option<&str>) -> OpeningKind {
    match kind.map(|k| k.trim().to_ascii_lowercase()).as_deref() {
        Some("fixed") => OpeningKind::FixedWindow,
        Some("hung") => OpeningKind::HungWindow,
        Some("casement") => OpeningKind::CasementWindow,
        Some("awning") => OpeningKind::AwningWindow,
        Some("jalousie") => OpeningKind::Jalousie,
        Some("skylight") => OpeningKind::Skylight,
        _ => OpeningKind::SlidingWindow,
    }
}

fn use_type(use_: Option<&str>) -> SpaceUseType {
    if is_void_use(use_) {
        return SpaceUseType::Void;
    }
    match use_.map(|u| u.trim().to_ascii_lowercase()).as_deref() {
        Some("living" | "living-room" | "ldk") => SpaceUseType::LivingRoom,
        Some("bedroom") => SpaceUseType::Bedroom,
        Some("children-room" | "kids") => SpaceUseType::ChildrenRoom,
        Some("kitchen") => SpaceUseType::Kitchen,
        Some("dining") => SpaceUseType::Dining,
        Some("bathroom" | "bath") => SpaceUseType::Bathroom,
        Some("washroom") => SpaceUseType::Washroom,
        Some("toilet" | "wc") => SpaceUseType::Toilet,
        Some("entrance") => SpaceUseType::Entrance,
        Some("entrance-hall" | "hall") => SpaceUseType::EntranceHall,
        Some("hallway" | "corridor") => SpaceUseType::Hallway,
        Some("stairway" | "stairs") => SpaceUseType::Stairway,
        Some("storage") => SpaceUseType::Storage,
        Some("closet") => SpaceUseType::Closet,
        Some("storage-room") => SpaceUseType::StorageRoom,
        Some("earthen-floor" | "doma") => SpaceUseType::EarthenFloor,
        Some("office") => SpaceUseType::Office,
        Some("meeting-room") => SpaceUseType::MeetingRoom,
        Some("sales-floor" | "shop") => SpaceUseType::SalesFloor,
        Some("warehouse") => SpaceUseType::Warehouse,
        Some("machine-room") => SpaceUseType::MachineRoom,
        Some("parking" | "parking-space" | "garage") => SpaceUseType::ParkingSpace,
        _ => SpaceUseType::Unknown,
    }
}

/// DXF (R12)。`encoding` は "jwcad" (Shift-JIS、既定) か "autocad" (UTF-8)。
pub fn export_dxf(plan: &Plan, encoding: &str) -> Result<Vec<u8>, String> {
    let b = to_building(plan);
    let exporter = match encoding.trim().to_ascii_lowercase().as_str() {
        "autocad" | "utf8" | "utf-8" => cad_dxf::DxfExporter::for_autocad(),
        _ => cad_dxf::DxfExporter::for_jwcad(),
    };
    let mut out = Vec::new();
    exporter.export(&b, &mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// glTF (.glb)。壁は箱、部屋は薄板 (既存 cad-gltf のまま)。
pub fn export_glb(plan: &Plan) -> Result<Vec<u8>, String> {
    Ok(cad_gltf::export_building(&to_building(plan)).0)
}

/// cad-core Building の serde JSON (gfp-estimate の `/api/render/*` が受ける形)。
pub fn export_json(plan: &Plan) -> Result<Vec<u8>, String> {
    serde_json::to_vec_pretty(&to_building(plan)).map_err(|e| e.to_string())
}
