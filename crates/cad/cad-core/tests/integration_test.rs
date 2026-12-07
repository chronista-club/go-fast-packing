//! 統合テスト: 現実の小規模住宅をモデル化して検証
//!
//! 8,190mm × 9,100mm のコンパクト住宅（日曜のサンプルPDFベース）

use cad_core::*;

#[test]
fn test_build_residential_house() {
    // === プロジェクト ===
    let mut project = Project::new("テスト住宅 新築工事");
    project.client = Some("サンプル建築主".into());
    project.designer = Some("gfp-cad".into());

    // === 敷地 (意-001〜003) ===
    let mut site = Site::new("東京都港区サンプル敷地");
    site.address = Some("東京都港区虎ノ門1-1-1".into());
    site.north_direction_deg = 0.0;

    // 矩形敷地 12m × 15m
    site.boundaries = vec![
        Boundary::new(
            "①",
            BoundaryKind::RoadBoundary,
            vec![Point2D::new(0.0, 0.0), Point2D::new(12_000.0, 0.0)],
        ),
        Boundary::new(
            "②",
            BoundaryKind::NeighborBoundary,
            vec![
                Point2D::new(12_000.0, 0.0),
                Point2D::new(12_000.0, 15_000.0),
            ],
        ),
        Boundary::new(
            "③",
            BoundaryKind::NeighborBoundary,
            vec![
                Point2D::new(12_000.0, 15_000.0),
                Point2D::new(0.0, 15_000.0),
            ],
        ),
        Boundary::new(
            "④",
            BoundaryKind::NeighborBoundary,
            vec![Point2D::new(0.0, 15_000.0), Point2D::new(0.0, 0.0)],
        ),
    ];

    // === 建物 ===
    let mut building = Building::new("住宅本体");
    building.metadata = BuildingMetadata {
        primary_use: Some("専用住宅".into()),
        structure: Some(StructuralMaterial::Wood {
            species: "米松".into(),
            grade: "特一等".into(),
        }),
        stories_above_ground: Some(2),
        stories_below_ground: Some(0),
        max_height: Some(9_000.0),
        max_eave_height: Some(6_500.0),
        application_date: None,
        primary_material: None,
    };

    // 通り芯 (意-004): 910mm モジュール
    building.grid = GridSystem {
        x_axes: vec![
            GridAxis::new("X1", 0.0),
            GridAxis::new("X2", 1_820.0),
            GridAxis::new("X3", 3_640.0),
            GridAxis::new("X4", 5_460.0),
            GridAxis::new("X5", 7_280.0),
            GridAxis::new("X6", 8_190.0),
        ],
        y_axes: vec![
            GridAxis::new("Y1", 0.0),
            GridAxis::new("Y2", 1_820.0),
            GridAxis::new("Y3", 3_640.0),
            GridAxis::new("Y4", 5_460.0),
            GridAxis::new("Y5", 7_280.0),
            GridAxis::new("Y6", 9_100.0),
        ],
    };

    // === 1階 (意-005) ===
    let mut floor_1f = Floor::new("1F", 0.0, 2_900.0);
    floor_1f.ceiling_height = 2_400.0;

    // LDK (意-012)
    let ldk = Space::new(
        "LDK",
        vec![
            Point2D::new(150.0, 150.0),
            Point2D::new(5_310.0, 150.0),
            Point2D::new(5_310.0, 5_310.0),
            Point2D::new(150.0, 5_310.0),
        ],
        SpaceUseType::LivingRoom,
    );
    assert!(ldk.is_habitable);
    assert!((ldk.area() - 26.6256).abs() < 0.01); // 約 5.16 × 5.16 = 26.6

    floor_1f.spaces.push(ldk);

    // 床面積求積領域 (意-014)
    floor_1f.area_zones.push(AreaZone::new(
        "①",
        AreaZoneKind::FloorArea,
        vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(8_190.0, 0.0),
            Point2D::new(8_190.0, 9_100.0),
            Point2D::new(0.0, 9_100.0),
        ],
    ));

    // 外壁 (意-006): 南面
    floor_1f.walls.push(Wall::new(
        "EW-S",
        Point2D::new(0.0, 0.0),
        Point2D::new(8_190.0, 0.0),
        150.0,
        WallKind::Exterior,
    ));

    // === 2階 ===
    let mut floor_2f = Floor::new("2F", 2_900.0, 2_900.0);
    floor_2f.area_zones.push(AreaZone::new(
        "②",
        AreaZoneKind::FloorArea,
        vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(8_190.0, 0.0),
            Point2D::new(8_190.0, 9_100.0),
            Point2D::new(0.0, 9_100.0),
        ],
    ));

    building.add_floor(floor_1f);
    building.add_floor(floor_2f);

    // 建築面積求積 (意-013)
    building.building_area_zones.push(AreaZone::new(
        "BA1",
        AreaZoneKind::BuildingArea,
        vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(8_190.0, 0.0),
            Point2D::new(8_190.0, 9_100.0),
            Point2D::new(0.0, 9_100.0),
        ],
    ));

    // === 検証 ===
    // 建築面積: 8.19 × 9.1 ≈ 74.529 sqm
    assert!((building.building_area() - 74.529).abs() < 0.01);
    // 延べ面積: 建築面積 × 2階分 = 149.058 sqm
    assert!((building.total_floor_area() - 149.058).abs() < 0.01);
    // 階数
    assert_eq!(building.stories_above_ground(), 2);
    assert_eq!(building.stories_below_ground(), 0);
    // 最高高さ
    assert!((building.max_height() - 5_800.0).abs() < 0.01);

    // 通り芯のスパン
    let x_spans = building.grid.x_spans();
    assert_eq!(x_spans.len(), 5);
    assert!((x_spans[0].1 - 1_820.0).abs() < 0.01);

    site.buildings.push(building);
    project.add_site(site);

    // === シリアライズ検証 ===
    let json = serde_json::to_string(&project).unwrap();
    assert!(json.contains("テスト住宅"));
    assert!(json.contains("LDK"));
    assert!(json.contains("RoadBoundary"));

    // ラウンドトリップ
    let restored: Project = serde_json::from_str(&json).unwrap();
    assert_eq!(restored.name, "テスト住宅 新築工事");
    assert_eq!(restored.sites.len(), 1);
    assert_eq!(restored.sites[0].buildings[0].floors.len(), 2);
}

#[test]
fn test_fire_compartment_compliance() {
    // カー用品店舗規模 (782 sqm) で面積区画を設定
    let mut fc = FireCompartment::new(
        "FA1",
        FireCompartmentKind::Area {
            max_area_sqm: 1_500.0, // 1500 sqm までOK
        },
        vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(30_000.0, 0.0),
            Point2D::new(30_000.0, 26_000.0),
            Point2D::new(0.0, 26_000.0),
        ],
    );
    // 780 sqm
    assert!(fc.area() < 1_500.0);
    assert!(fc.is_within_max_area());

    // 壁 IDを関連付け
    let wall = Wall::new(
        "FW1",
        Point2D::new(0.0, 0.0),
        Point2D::new(30_000.0, 0.0),
        150.0,
        WallKind::FirePartition,
    );
    fc.wall_ids.push(wall.id);
    assert_eq!(fc.wall_ids.len(), 1);
}

#[test]
fn test_opening_fire_rating() {
    let wall_id = uuid::Uuid::now_v7();
    let mut door = Opening::new_door(
        "D1",
        wall_id,
        1_000.0,
        900.0,
        2_000.0,
        OpeningKind::SingleDoor,
    );
    door.fire_rating = Some(FireRating {
        kind: FireRatingKind::SpecificFireDoor,
        closure: ClosureMode::AutoClosed {
            smoke_detector: true,
            heat_detector: false,
        },
        smoke_seal: true,
        heat_shield: false,
    });

    assert!(door.fire_rating.is_some());
    assert!((door.area() - 1.8).abs() < 0.01);
}
