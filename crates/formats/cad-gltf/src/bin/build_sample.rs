//! Simplified sample JSON → Building → .glb (+ .gfp Blueprint bundle)
//!
//! 使い方:
//! ```
//! cargo run -p cad-gltf --bin cad-gltf-build-sample -- <input.json> <output.glb> [<output.gfp>] [<output.building.json>]
//! ```
//!
//! 第 3 引数の `<output.gfp>` を省略した場合、`<output.glb>` の拡張子を `.gfp` に
//! 変えたパスが自動使用される (例: residence14.glb → residence14.gfp)。
//! 第 4 引数を渡すと cad-core `Building` の serde JSON も出力する
//! (interactive.html = path B+C の入力形式)。
//!
//! 入力 JSON フォーマット (subagent が返す簡易形式):
//! ```json
//! {
//!   "name": "...",
//!   "floor": {"name": "1F", "level": 0, "height": 2900, "ceiling_height": 2400},
//!   "walls": [{"symbol":"EW-S","x1":0,"y1":0,"x2":...,"y2":0,"thickness":150,"kind":"exterior"}],
//!   "spaces": [{"name":"LDK","use_type":"living-room","is_habitable":true,"boundary":[{"x":..,"y":..}]}]
//! }
//! ```
//!
//! 出力 .gfp は GFP Format (KDL superset) で以下 top-level group を含む:
//! - `project { ... }` — Building + Floor + Wall + Space を KDL 本文として同梱
//! - `assets { model-ref format="glb" ... sha256=... }` — 同梱 .glb への pointer
//! - `history { revision id=1 ... }` — 初回生成を記録
//! - `metadata { name slug blueprint-version gfp-format ... }`

use cad_core::{
    BpAssets, BpChange, BpHistory, BpMetadata, BpMetric, BpModelRef, BpRevision, Building, Floor,
    GfpProject, Point2D, Space, SpaceUseType, Wall, WallKind, WallMaterial,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Deserialize)]
struct SampleInput {
    name: String,
    floor: FloorInput,
    walls: Vec<WallInput>,
    spaces: Vec<SpaceInput>,
}

#[derive(Debug, Deserialize)]
struct FloorInput {
    name: String,
    level: f64,
    height: f64,
    ceiling_height: f64,
}

#[derive(Debug, Deserialize)]
struct WallInput {
    symbol: String,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    thickness: f64,
    kind: String,
}

#[derive(Debug, Deserialize)]
struct SpaceInput {
    name: String,
    use_type: String,
    #[serde(default)]
    is_habitable: bool,
    boundary: Vec<PointInput>,
}

#[derive(Debug, Deserialize)]
struct PointInput {
    x: f64,
    y: f64,
}

fn parse_wall_kind(s: &str) -> WallKind {
    match s.to_lowercase().as_str() {
        "exterior" => WallKind::Exterior,
        "partition" => WallKind::Partition,
        "party-wall" | "party_wall" => WallKind::PartyWall,
        "fire-partition" | "fire_partition" => WallKind::FirePartition,
        "separation-wall" | "separation_wall" => WallKind::SeparationWall,
        "load-bearing" | "load_bearing" => WallKind::LoadBearing,
        _ => WallKind::Partition,
    }
}

fn parse_space_use(s: &str) -> SpaceUseType {
    match s.to_lowercase().as_str() {
        "living-room" | "living_room" | "livingroom" => SpaceUseType::LivingRoom,
        "bedroom" => SpaceUseType::Bedroom,
        "children-room" | "children_room" => SpaceUseType::ChildrenRoom,
        "kitchen" => SpaceUseType::Kitchen,
        "dining" => SpaceUseType::Dining,
        "bathroom" => SpaceUseType::Bathroom,
        "washroom" => SpaceUseType::Washroom,
        "toilet" => SpaceUseType::Toilet,
        "entrance" => SpaceUseType::Entrance,
        "entrance-hall" | "entrance_hall" => SpaceUseType::EntranceHall,
        "hallway" => SpaceUseType::Hallway,
        "stairway" => SpaceUseType::Stairway,
        "storage" => SpaceUseType::Storage,
        "closet" => SpaceUseType::Closet,
        "storage-room" | "storage_room" => SpaceUseType::StorageRoom,
        "earthen-floor" | "earthen_floor" => SpaceUseType::EarthenFloor,
        "office" => SpaceUseType::Office,
        "meeting-room" | "meeting_room" => SpaceUseType::MeetingRoom,
        "sales-floor" | "sales_floor" | "salesfloor" => SpaceUseType::SalesFloor,
        "backyard" => SpaceUseType::Backyard,
        "warehouse" => SpaceUseType::Warehouse,
        "machine-room" | "machine_room" => SpaceUseType::MachineRoom,
        "parking-space" | "parking_space" => SpaceUseType::ParkingSpace,
        "pipe-space" | "pipe_space" | "ps" => SpaceUseType::PipeSpace,
        "electrical-shaft" | "electrical_shaft" | "eps" => SpaceUseType::ElectricalShaft,
        "duct-space" | "duct_space" | "ds" => SpaceUseType::DuctSpace,
        "elevator-shaft" | "elevator_shaft" | "ev" => SpaceUseType::ElevatorShaft,
        "void" => SpaceUseType::Void,
        _ => SpaceUseType::Unknown,
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!(
            "Usage: {} <input.json> <output.glb> [<output.gfp>]",
            args[0]
        );
        std::process::exit(2);
    }
    let input_path = PathBuf::from(&args[1]);
    let glb_path = PathBuf::from(&args[2]);
    let gfp_path = if args.len() >= 4 {
        PathBuf::from(&args[3])
    } else {
        glb_path.with_extension("gfp")
    };
    let building_json_path = args.get(4).map(PathBuf::from);

    let text = fs::read_to_string(&input_path)?;
    let input: SampleInput = serde_json::from_str(&text)?;

    // Building + Floor 構築
    let mut building = Building::new(&input.name);
    let mut floor = Floor::new(&input.floor.name, input.floor.level, input.floor.height);
    floor.ceiling_height = input.floor.ceiling_height;

    // Walls
    for w in &input.walls {
        let mut wall = Wall::new(
            &w.symbol,
            Point2D::new(w.x1, w.y1),
            Point2D::new(w.x2, w.y2),
            w.thickness,
            parse_wall_kind(&w.kind),
        );
        wall.material = WallMaterial::LGS;
        floor.walls.push(wall);
    }

    // Spaces
    for s in &input.spaces {
        let boundary: Vec<Point2D> = s.boundary.iter().map(|p| Point2D::new(p.x, p.y)).collect();
        let mut space = Space::new(&s.name, boundary, parse_space_use(&s.use_type));
        space.is_habitable = s.is_habitable;
        floor.spaces.push(space);
    }

    building.add_floor(floor);

    // Axis A: 3D derivation (.glb)
    let (glb, stats) = cad_gltf::export_building(&building);
    fs::write(&glb_path, &glb)?;

    // GFP Blueprint bundle (.gfp) — project + assets + history + metadata
    let gfp_text = build_gfp_bundle(&input, &building, &glb_path, &glb)?;
    fs::write(&gfp_path, &gfp_text)?;

    // interactive.html (path B+C) 用の cad-core Building JSON
    if let Some(json_path) = &building_json_path {
        fs::write(json_path, serde_json::to_string_pretty(&building)?)?;
        println!("出力 (.json) : {}", json_path.display());
    }

    println!("=== cad-gltf-build-sample ===");
    println!("入力         : {}", input_path.display());
    println!("出力 (.glb)  : {}", glb_path.display());
    println!("出力 (.gfp)  : {}", gfp_path.display());
    println!("建物         : {}", input.name);
    println!("壁メッシュ   : {}", stats.wall_meshes);
    println!("空間メッシュ : {}", stats.space_meshes);
    println!("頂点数       : {}", stats.vertices);
    println!("三角形数     : {}", stats.indices / 3);
    println!(".glb サイズ  : {:.1} KB", glb.len() as f64 / 1024.0);
    println!(".gfp サイズ  : {:.1} KB", gfp_text.len() as f64 / 1024.0);

    Ok(())
}

/// GFP Blueprint bundle (.gfp) を生成。
/// project / assets / history / metadata の 4 top-level group を text 連結。
fn build_gfp_bundle(
    input: &SampleInput,
    building: &Building,
    glb_path: &std::path::Path,
    glb_bytes: &[u8],
) -> Result<String, Box<dyn std::error::Error>> {
    let now = chrono::Utc::now();
    let slug = glb_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("blueprint")
        .to_string();
    let glb_sha = {
        let mut hasher = Sha256::new();
        hasher.update(glb_bytes);
        format!("{:x}", hasher.finalize())
    };
    // viewer/samples/{slug}.gfp から見た相対参照として /viewer/models/{slug}.glb を想定
    let glb_rel = format!("/viewer/models/{slug}.glb");

    // project — Building を埋め込んで KDL 出力
    let project = GfpProject::new(&input.name, building.clone());
    let project_kdl = club_kdl::to_string(&project)?;

    // assets — 生成した .glb への pointer
    let assets = BpAssets {
        models: vec![BpModelRef {
            format: "glb".into(),
            path: glb_rel,
            sha256: Some(glb_sha),
        }],
        drawings: vec![],
        simplified: vec![],
        material_libraries: vec![],
    };
    let assets_kdl = club_kdl::to_string(&assets)?;

    // history — 初回生成 revision
    let area_m2 = building_area_m2(building);
    let history = BpHistory {
        revisions: vec![BpRevision {
            id: 1,
            at: now.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
            by: "cad-gltf-build-sample (LLM 建築家入力より)".into(),
            changes: vec![BpChange {
                change_type: "initial".into(),
                summary: Some(
                    "簡易 JSON から cad-core Building を構築、.glb と .gfp を同時出力".into(),
                ),
            }],
            metrics: vec![BpMetric {
                name: "建築面積".into(),
                value_m2: Some(area_m2),
                diff_pct: None,
            }],
        }],
    };
    let history_kdl = club_kdl::to_string(&history)?;

    // metadata — file-level info
    let metadata = BpMetadata {
        name: Some(input.name.clone()),
        slug: Some(slug.clone()),
        blueprint_version: Some("0.1".into()),
        gfp_format: Some("KDL".into()),
        gfp_format_version: Some(2),
        created_at: Some(now.format("%Y-%m-%dT%H:%M:%SZ").to_string()),
        updated_at: Some(now.format("%Y-%m-%dT%H:%M:%SZ").to_string()),
    };
    let metadata_kdl = club_kdl::to_string(&metadata)?;

    // 連結 — 各 group を空行区切りで並べる
    let bundle = format!(
        "// GFP Blueprint — {} (auto-generated by cad-gltf-build-sample)\n// Generated: {}\n\n{project_kdl}\n{assets_kdl}\n{history_kdl}\n{metadata_kdl}",
        input.name,
        now.format("%Y-%m-%dT%H:%M:%SZ"),
    );
    Ok(bundle)
}

/// Building 全階の空隙を除く室床面積 (m²)
fn building_area_m2(building: &Building) -> f64 {
    building
        .floors
        .iter()
        .flat_map(|f| f.spaces.iter())
        .map(|s| s.floor_area())
        .sum()
}
