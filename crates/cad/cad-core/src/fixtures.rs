use crate::{
    Building, Floor, GridAxis, Opening, OpeningKind, Point2D, Space, SpaceUseType, Wall, WallKind,
};

pub fn sample_building() -> Building {
    let mut b = Building::new("GoldenSample");

    b.grid.x_axes.push(GridAxis::new("X1", 0.0));
    b.grid.x_axes.push(GridAxis::new("X2", 6000.0));
    b.grid.y_axes.push(GridAxis::new("Y1", 0.0));
    b.grid.y_axes.push(GridAxis::new("Y2", 4000.0));

    let mut f = Floor::new("1F", 0.0, 2900.0);

    // 外周 4 壁 (外壁・厚 150mm)。反時計回りに一周。
    let south = Wall::new(
        "EW-S",
        Point2D::new(0.0, 0.0),
        Point2D::new(6000.0, 0.0),
        150.0,
        WallKind::Exterior,
    );
    let south_id = south.id;
    f.walls.push(south);
    f.walls.push(Wall::new(
        "EW-E",
        Point2D::new(6000.0, 0.0),
        Point2D::new(6000.0, 4000.0),
        150.0,
        WallKind::Exterior,
    ));
    f.walls.push(Wall::new(
        "EW-N",
        Point2D::new(6000.0, 4000.0),
        Point2D::new(0.0, 4000.0),
        150.0,
        WallKind::Exterior,
    ));
    f.walls.push(Wall::new(
        "EW-W",
        Point2D::new(0.0, 4000.0),
        Point2D::new(0.0, 0.0),
        150.0,
        WallKind::Exterior,
    ));

    f.openings.push(Opening::new_door(
        "D-1",
        south_id,
        3000.0,
        900.0,
        2000.0,
        OpeningKind::SingleDoor,
    ));

    f.spaces.push(Space::new(
        "リビング",
        vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(6000.0, 0.0),
            Point2D::new(6000.0, 4000.0),
            Point2D::new(0.0, 4000.0),
        ],
        SpaceUseType::LivingRoom,
    ));

    b.add_floor(f);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_building_has_expected_shape() {
        let b = sample_building();
        assert_eq!(b.floors.len(), 1);
        let f = &b.floors[0];
        assert_eq!(f.walls.len(), 4);
        assert_eq!(f.openings.len(), 1);
        assert_eq!(f.spaces.len(), 1);
        let door = &f.openings[0];
        assert!(f.walls.iter().any(|w| w.id == door.wall_id));
    }
}
