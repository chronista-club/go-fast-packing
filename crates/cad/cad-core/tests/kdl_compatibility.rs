//! club-kdl 更新時の Blueprint 入出力契約。
//! Creo: 設計記録

use cad_core::{Building, GfpProject};

#[test]
fn project_strings_with_control_characters_round_trip() {
    let name = "住宅\"A\"\\調査\n第1版\u{7}";
    let project = GfpProject::new(name, Building::new("母屋\t増築"));

    let text = club_kdl::to_string_pretty(&project).expect("write project KDL");
    let restored: GfpProject = club_kdl::from_str(&text).expect("read exported project KDL");

    assert_eq!(restored.id, project.id);
    assert_eq!(restored.name, name);
    assert_eq!(restored.building.name, project.building.name);
}

#[test]
fn optional_project_metadata_accepts_explicit_null() {
    let text = r#"project id="null-metadata" name="住宅" {
    llm-interpretation confidence=#null {
        note #null
    }
    site area-m2=#null {
        usage-zone #null
        coverage-limit-pct #null
    }
    building name="母屋"
}"#;

    let project: GfpProject = club_kdl::from_str(text).expect("read optional null metadata");
    let interpretation = project.llm_interpretation.as_ref().unwrap();
    assert_eq!(interpretation.confidence, None);
    assert_eq!(interpretation.note, None);
    let site = project.site.as_ref().unwrap();
    assert_eq!(site.area_m2, None);
    assert_eq!(site.usage_zone, None);
    assert_eq!(site.coverage_limit_pct, None);

    let exported = club_kdl::to_string(&project).expect("write project KDL");
    let restored: GfpProject = club_kdl::from_str(&exported).expect("read exported project KDL");
    assert_eq!(
        serde_json::to_value(restored).unwrap(),
        serde_json::to_value(project).unwrap()
    );
}
