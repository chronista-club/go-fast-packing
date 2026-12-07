//! C2: 空隙と未分類の室を区別する。Creo: 設計記録

use cad_core::{Floor, Space};

#[test]
fn void_round_trip_preserves_boundary_but_excludes_floor_area() {
    let text = r#"space name="courtyard" use-type="void" is-habitable=#false {
        boundary { point x=0.0 y=0.0; point x=6000.0 y=0.0; point x=6000.0 y=6000.0; point x=0.0 y=6000.0; }
    }"#;
    let space: Space = club_kdl::from_str(text).expect("void is a supported space type");
    let space: Space = serde_json::from_slice(&serde_json::to_vec(&space).unwrap()).unwrap();
    let space: Space = club_kdl::from_str(&club_kdl::to_string(&space).unwrap()).unwrap();
    assert_eq!(space.use_type.as_str(), "void");
    assert_eq!(space.area(), 36.0);
    assert!(space.required_daylight_area().is_none());
    let mut floor = Floor::new("1F", 0.0, 3000.0);
    let mut room = space.clone();
    room.use_type = cad_core::SpaceUseType::Unknown;
    room.name = "用途未分類の室".into();
    floor.spaces.extend([space, room]);
    assert_eq!(
        floor.total_space_area(),
        36.0,
        "Unknown室は従来どおり床に算入する"
    );
    assert_eq!(floor.floor_area_by_use().len(), 1);
}
