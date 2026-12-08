use std::path::{Path, PathBuf};

use cad_plan::edit::Command;
use cad_plan::store::{self, Actor, Change, StoreError, UpdateError};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Preview {
    pub document: String,
    pub base_version: String,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added: Option<String>,
    pub report: cad_plan::Report,
    pub floors: Vec<crate::plan_view::FloorValues>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orbit: Option<cad_plan::axo::OrbitScene>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub message: String,
    pub conflict: bool,
}

impl Failure {
    fn other(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            conflict: false,
        }
    }
}

impl From<StoreError> for Failure {
    fn from(error: StoreError) -> Self {
        Self {
            conflict: matches!(error, StoreError::Conflict { .. }),
            message: error.to_string(),
        }
    }
}

fn resolve(case_dir: &Path, document: &str) -> Result<PathBuf, String> {
    let refuse = || format!("図面文書として扱えない: {document}");
    let name = document.strip_prefix("GFP/").ok_or_else(refuse)?;
    let mut parts = Path::new(name).components();
    let single = matches!(
        (parts.next(), parts.next()),
        (Some(std::path::Component::Normal(part)), None) if part == std::ffi::OsStr::new(name)
    );
    if !single
        || name.contains(['/', '\\', ':'])
        || name.starts_with('.')
        || !name.ends_with(".gfp")
        || name.len() <= ".gfp".len()
    {
        return Err(refuse());
    }
    let path = case_dir.join("GFP").join(name);
    // symlink は扱わない（案件フォルダの外を指しうる。`plan_view::gather` も配らない）。まだ無い文書は、読む側・書く側が止める。
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if !meta.is_file() => Err(refuse()),
        _ => Ok(path),
    }
}

pub fn preview(case_dir: &Path, document: &str, command: &Command) -> Result<Preview, String> {
    let path = resolve(case_dir, document)?;
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{document} を読めない: {e}"))?;
    let applied = cad_plan::edit::apply_with_summary(&text, command).map_err(|e| e.to_string())?;
    let (plan, report) = cad_plan::validate(&applied.text).map_err(|e| e.to_string())?;
    let (orbit, floors) =
        crate::plan_view::derive_from_plan(Some(&plan), &[], crate::plan_gpu::active());
    // プレビューの形も、GPU の表示域で見られるようにする。
    crate::plan_gpu::register(floors.iter().filter_map(|f| f.scene.as_ref()));
    Ok(Preview {
        document: document.to_string(),
        base_version: store::version_of(&text),
        summary: applied.summary().to_string(),
        added: applied.added().map(str::to_string),
        report,
        floors,
        orbit,
    })
}

pub fn adopt(
    case_dir: &Path,
    document: &str,
    base_version: &str,
    command: &Command,
) -> Result<(), Failure> {
    let path = resolve(case_dir, document).map_err(Failure::other)?;
    // 見出しは、排他の中で読んだ本文に当てて決める（足す開口の名前は、その本文で採番する）。
    store::update_with_change(&path, Some(base_version), |text| {
        let applied =
            cad_plan::edit::apply_with_summary(text, command).map_err(|e| e.to_string())?;
        let (_, report) = cad_plan::validate(&applied.text).map_err(|e| e.to_string())?;
        if !report.is_ok() {
            let issues: Vec<&str> = report.errors.iter().map(|i| i.message.as_str()).collect();
            return Err(format!(
                "検証に通らないので書いていない: {}",
                issues.join(" / ")
            ));
        }
        let change = Change {
            actor: Actor::Gui,
            label: applied.summary().to_string(),
        };
        Ok((applied.text, change))
    })
    .map(|_| ())
    .map_err(|error| match error {
        UpdateError::Store(error) => error.into(),
        UpdateError::Edit(message) => Failure::other(message),
    })
}

pub fn undo(case_dir: &Path, document: &str, expected_version: &str) -> Result<(), Failure> {
    let path = resolve(case_dir, document).map_err(Failure::other)?;
    store::undo(&path, Some(expected_version))
        .map(|_| ())
        .map_err(Into::into)
}

pub fn redo(case_dir: &Path, document: &str, expected_version: &str) -> Result<(), Failure> {
    let path = resolve(case_dir, document).map_err(Failure::other)?;
    store::redo(&path, Some(expected_version))
        .map(|_| ())
        .map_err(Into::into)
}

pub fn preview_to_js(
    project_id: &str,
    request_id: &str,
    result: &Result<Preview, String>,
) -> String {
    let detail = match result {
        Ok(preview) => {
            serde_json::json!({"project_id":project_id,"request_id":request_id,"error":null,"preview":preview})
        }
        Err(error) => {
            serde_json::json!({"project_id":project_id,"request_id":request_id,"error":error,"preview":null})
        }
    };
    crate::appearance_window::event_js("gfp:plan-preview", &detail)
}

pub fn edit_to_js(project_id: &str, request_id: &str, result: &Result<(), Failure>) -> String {
    let detail = match result {
        Ok(()) => {
            serde_json::json!({"project_id":project_id,"request_id":request_id,"error":null,"conflict":false})
        }
        Err(failure) => {
            serde_json::json!({"project_id":project_id,"request_id":request_id,"error":failure.message,"conflict":failure.conflict})
        }
    };
    crate::appearance_window::event_js("gfp:plan-edit", &detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str =
        include_str!("../../../../crates/cad/cad-plan/tests/fixtures/sample-house.gfp");

    fn case() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let gfp = tmp.path().join("GFP");
        std::fs::create_dir(&gfp).unwrap();
        std::fs::write(gfp.join("plan.gfp"), SAMPLE).unwrap();
        (tmp, gfp)
    }

    fn thicker() -> Command {
        Command::SetWall {
            floor: "1F".into(),
            name: "W1".into(),
            thickness: Some(180.0),
            kind: None,
        }
    }

    #[test]
    fn preview_shows_the_applied_shape_without_writing() {
        let (tmp, gfp) = case();
        let p = preview(tmp.path(), "GFP/plan.gfp", &thicker()).unwrap();
        assert_eq!(p.document, "GFP/plan.gfp");
        assert!(p.floors.iter().all(|f| f.scene.is_none()));
        assert_eq!(p.base_version, store::version_of(SAMPLE));
        assert_eq!(p.summary, thicker().summary());
        assert!(p.report.is_ok(), "{:?}", p.report.errors);
        let floor = p.floors.iter().find(|f| f.floor == "1F").unwrap();
        assert!(
            floor
                .geometry
                .walls
                .iter()
                .any(|w| w.name == "W1" && w.thickness_mm == 180.0)
        );
        let next = cad_plan::edit::apply(SAMPLE, &thicker()).unwrap();
        let drawn = cad_plan::svg::render_floor(&cad_plan::parse(&next).unwrap(), "1F").unwrap();
        assert_eq!(floor.svg.as_deref(), Some(drawn.as_str()));
        assert!(p.floors.iter().all(|f| f.svg.is_some()));
        assert!(p.orbit.is_some());
        assert_eq!(
            std::fs::read_to_string(gfp.join("plan.gfp")).unwrap(),
            SAMPLE
        );
        assert!(!gfp.join("plan.history").exists());
        let json = serde_json::to_string(&p).unwrap();
        for key in [
            "\"document\"",
            "\"base_version\"",
            "\"summary\"",
            "\"report\"",
            "\"floors\"",
            "\"orbit\"",
        ] {
            assert!(json.contains(key), "{key}");
        }
    }

    #[test]
    fn preview_reports_violations_and_rejects_what_cannot_be_applied() {
        let (tmp, gfp) = case();
        let outside = Command::SetOpening {
            floor: "1F".into(),
            name: "D1".into(),
            at: Some(99_999.0),
            width: None,
        };
        let p = preview(tmp.path(), "GFP/plan.gfp", &outside).unwrap();
        assert!(!p.report.is_ok());
        let missing = Command::SetWall {
            floor: "1F".into(),
            name: "no-such-wall".into(),
            thickness: Some(100.0),
            kind: None,
        };
        assert!(
            preview(tmp.path(), "GFP/plan.gfp", &missing)
                .unwrap_err()
                .contains("対象が無い")
        );
        let same = Command::SetWall {
            floor: "1F".into(),
            name: "W1".into(),
            thickness: Some(120.0),
            kind: None,
        };
        assert!(preview(tmp.path(), "GFP/plan.gfp", &same).is_err());
        std::fs::create_dir(gfp.join("sub")).unwrap();
        std::fs::write(gfp.join("sub/plan.gfp"), SAMPLE).unwrap();
        std::fs::write(tmp.path().join("outside.gfp"), SAMPLE).unwrap();
        let version = store::version_of(SAMPLE);
        for bad in [
            "GFP/sub/plan.gfp",
            "GFP/../outside.gfp",
            "outside.gfp",
            "GFP/plan.txt",
            "GFP/.gfp",
            "GFP/plan.history/snapshots/x.gfp",
            "GFP/C:plan.gfp",
            "GFP/..gfp",
            "",
        ] {
            assert!(
                preview(tmp.path(), bad, &thicker())
                    .unwrap_err()
                    .contains("図面文書として扱えない"),
                "{bad}"
            );
            for failure in [
                adopt(tmp.path(), bad, &version, &thicker()).unwrap_err(),
                undo(tmp.path(), bad, &version).unwrap_err(),
                redo(tmp.path(), bad, &version).unwrap_err(),
            ] {
                assert!(
                    failure.message.contains("図面文書として扱えない") && !failure.conflict,
                    "{bad}: {failure:?}"
                );
            }
        }
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("outside.gfp")).unwrap(),
            SAMPLE
        );
        assert_eq!(
            std::fs::read_to_string(gfp.join("sub/plan.gfp")).unwrap(),
            SAMPLE
        );
    }

    /// symlink の図面文書は読まない（案件フォルダの外を指しうる。`plan_view::gather` も配らない）。
    #[cfg(unix)]
    #[test]
    fn preview_does_not_follow_a_symlinked_document() {
        let (tmp, gfp) = case();
        let outside = tmp.path().join("outside.gfp");
        std::fs::write(&outside, SAMPLE).unwrap();
        std::os::unix::fs::symlink(&outside, gfp.join("link.gfp")).unwrap();
        let error = preview(tmp.path(), "GFP/link.gfp", &thicker()).unwrap_err();
        assert!(error.contains("図面文書として扱えない"), "{error}");
        let failure = adopt(
            tmp.path(),
            "GFP/link.gfp",
            &store::version_of(SAMPLE),
            &thicker(),
        )
        .unwrap_err();
        assert!(!failure.conflict, "{failure:?}");
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), SAMPLE);
    }

    #[test]
    fn a_new_wall_is_named_in_the_preview_and_removing_a_wall_takes_its_openings() {
        let (tmp, gfp) = case();
        let add: Command = serde_json::from_str(
            r#"{"op":"add_wall","floor":"1F","from":"X2/Y1","to":"X2/Y3","kind":"partition","thickness":120,"height":null,"name":null}"#,
        )
        .unwrap();
        let p = preview(tmp.path(), "GFP/plan.gfp", &add).unwrap();
        assert_eq!(p.added.as_deref(), Some("W3"));
        assert!(p.report.is_ok(), "{:?}", p.report.errors);
        let floor = p.floors.iter().find(|f| f.floor == "1F").unwrap();
        assert!(floor.geometry.walls.iter().any(|w| w.name == "W3"));
        assert_eq!(
            std::fs::read_to_string(gfp.join("plan.gfp")).unwrap(),
            SAMPLE
        );

        let remove: Command =
            serde_json::from_str(r#"{"op":"remove_wall","floor":"1F","name":"W1"}"#).unwrap();
        let p = preview(tmp.path(), "GFP/plan.gfp", &remove).unwrap();
        assert_eq!(p.added, None);
        assert!(p.summary.contains("D1"), "{}", p.summary);
        let floor = p.floors.iter().find(|f| f.floor == "1F").unwrap();
        assert!(!floor.geometry.walls.iter().any(|w| w.name == "W1"));
        assert!(!floor.geometry.openings.iter().any(|o| o.name == "D1"));
        adopt(
            tmp.path(),
            "GFP/plan.gfp",
            &store::version_of(SAMPLE),
            &remove,
        )
        .unwrap();
        let doc = gfp.join("plan.gfp");
        let now = store::version_of(&std::fs::read_to_string(&doc).unwrap());
        undo(tmp.path(), "GFP/plan.gfp", &now).unwrap();
        assert_eq!(std::fs::read_to_string(&doc).unwrap(), SAMPLE);
    }

    #[test]
    fn splitting_a_room_names_the_new_room_in_the_preview_and_undo_restores_both() {
        let (tmp, gfp) = case();
        let split: Command = serde_json::from_str(
            r#"{"op":"split_room","floor":"1F","room":"LDK","from":"X2/Y1","to":"X2/Y3","name":"LDK-2","wall":{"kind":"partition","thickness":120}}"#,
        )
        .unwrap();
        let p = preview(tmp.path(), "GFP/plan.gfp", &split).unwrap();
        assert_eq!(p.added.as_deref(), Some("LDK-2"));
        assert!(p.report.is_ok(), "{:?}", p.report.errors);
        let floor = p.floors.iter().find(|f| f.floor == "1F").unwrap();
        assert!(floor.geometry.rooms.iter().any(|r| r.name == "LDK"));
        assert!(floor.geometry.rooms.iter().any(|r| r.name == "LDK-2"));
        assert_eq!(floor.geometry.walls.len(), 7);
        assert_eq!(
            std::fs::read_to_string(gfp.join("plan.gfp")).unwrap(),
            SAMPLE
        );
        adopt(
            tmp.path(),
            "GFP/plan.gfp",
            &store::version_of(SAMPLE),
            &split,
        )
        .unwrap();
        let doc = gfp.join("plan.gfp");
        let now = store::version_of(&std::fs::read_to_string(&doc).unwrap());
        undo(tmp.path(), "GFP/plan.gfp", &now).unwrap();
        assert_eq!(std::fs::read_to_string(&doc).unwrap(), SAMPLE);
    }

    #[test]
    fn inline_points_for_wall_and_room_split_are_numbered_and_undone_in_one_step() {
        let (tmp, gfp) = case();
        let split_with_points: Command = serde_json::from_str(
            r#"{"op":"split_room","floor":"1F","room":"LDK","from":"新しい点 (910, 0)","to":"新しい点 (910, 4550)","points":[{"name":"新しい点 (910, 0)","x":910,"y":0},{"name":"新しい点 (910, 4550)","x":910,"y":4550}],"name":"LDK-2","wall":{"kind":"partition","thickness":120}}"#,
        )
        .unwrap();
        let p = preview(tmp.path(), "GFP/plan.gfp", &split_with_points).unwrap();
        assert_eq!(p.added.as_deref(), Some("LDK-2"));
        assert!(p.report.is_ok(), "{:?}", p.report.errors);
        assert!(
            p.summary.contains("点 \"P2\"・\"P3\" を足す"),
            "{}",
            p.summary
        );
        let floor = p.floors.iter().find(|f| f.floor == "1F").unwrap();
        assert!(
            floor
                .geometry
                .points
                .iter()
                .any(|pt| pt.name == "P2" && pt.doc_x == 910.0 && pt.doc_y == 0.0)
        );
        assert!(
            floor
                .geometry
                .points
                .iter()
                .any(|pt| pt.name == "P3" && pt.doc_x == 910.0 && pt.doc_y == 4550.0)
        );
        adopt(
            tmp.path(),
            "GFP/plan.gfp",
            &store::version_of(SAMPLE),
            &split_with_points,
        )
        .unwrap();
        let doc = gfp.join("plan.gfp");
        let now = store::version_of(&std::fs::read_to_string(&doc).unwrap());
        undo(tmp.path(), "GFP/plan.gfp", &now).unwrap();
        assert_eq!(std::fs::read_to_string(&doc).unwrap(), SAMPLE);
    }

    fn add_door() -> Command {
        serde_json::from_str(
            r#"{"op":"add_opening","floor":"1F","kind":"door","wall":"W1","at":3500,"width":780,"height":2000,"sill":null,"name":null}"#,
        )
        .unwrap()
    }

    #[test]
    fn a_new_opening_is_named_from_the_document_in_the_preview_and_the_history() {
        let (tmp, gfp) = case();
        let p = preview(tmp.path(), "GFP/plan.gfp", &add_door()).unwrap();
        let applied = cad_plan::edit::apply_with_summary(SAMPLE, &add_door()).unwrap();
        assert_eq!(p.summary, applied.summary());
        assert!(p.summary.contains("D2"), "{}", p.summary);
        let floor = p.floors.iter().find(|f| f.floor == "1F").unwrap();
        assert!(floor.geometry.openings.iter().any(|o| o.name == "D2"));
        assert_eq!(p.added.as_deref(), Some("D2"));
        assert!(
            serde_json::to_string(&p)
                .unwrap()
                .contains("\"added\":\"D2\"")
        );
        assert_eq!(
            std::fs::read_to_string(gfp.join("plan.gfp")).unwrap(),
            SAMPLE
        );

        let doc = gfp.join("plan.gfp");
        adopt(
            tmp.path(),
            "GFP/plan.gfp",
            &store::version_of(SAMPLE),
            &add_door(),
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&doc).unwrap(), applied.text);
        let h = store::history(&doc).unwrap();
        assert_eq!(h.entries[h.head].label, applied.summary());

        let remove: Command =
            serde_json::from_str(r#"{"op":"remove_opening","floor":"1F","name":"D2"}"#).unwrap();
        let now = store::version_of(&applied.text);
        let removed = cad_plan::edit::apply_with_summary(&applied.text, &remove).unwrap();
        let p = preview(tmp.path(), "GFP/plan.gfp", &remove).unwrap();
        assert_eq!(p.summary, removed.summary());
        assert_eq!(p.added, None);
        assert!(!serde_json::to_string(&p).unwrap().contains("\"added\""));
        adopt(tmp.path(), "GFP/plan.gfp", &now, &remove).unwrap();
        assert_eq!(std::fs::read_to_string(&doc).unwrap(), SAMPLE);
        let h = store::history(&doc).unwrap();
        assert_eq!(h.entries[h.head].label, removed.summary());
    }

    #[test]
    fn adopt_writes_once_and_undo_redo_walk_the_versions() {
        let (tmp, gfp) = case();
        let doc = gfp.join("plan.gfp");
        let base = store::version_of(SAMPLE);
        adopt(tmp.path(), "GFP/plan.gfp", &base, &thicker()).unwrap();
        let edited = cad_plan::edit::apply(SAMPLE, &thicker()).unwrap();
        assert_eq!(std::fs::read_to_string(&doc).unwrap(), edited);
        let h = store::history(&doc).unwrap();
        assert_eq!(h.entries.len(), 2);
        assert_eq!(h.head, 1);
        assert_eq!(h.entries[1].actor, Actor::Gui);
        assert_eq!(h.entries[1].label, thicker().summary());
        assert_eq!(h.entries[1].version, store::version_of(&edited));

        let other = Command::SetWall {
            floor: "1F".into(),
            name: "W2".into(),
            thickness: Some(150.0),
            kind: None,
        };
        let stale = adopt(tmp.path(), "GFP/plan.gfp", &base, &other).unwrap_err();
        assert!(stale.conflict, "{stale:?}");
        assert_eq!(std::fs::read_to_string(&doc).unwrap(), edited);

        let outside = Command::SetOpening {
            floor: "1F".into(),
            name: "D1".into(),
            at: Some(99_999.0),
            width: None,
        };
        let now = store::version_of(&edited);
        let invalid = adopt(tmp.path(), "GFP/plan.gfp", &now, &outside).unwrap_err();
        assert!(!invalid.conflict);
        assert!(invalid.message.contains("検証に通らない"), "{invalid:?}");
        assert_eq!(std::fs::read_to_string(&doc).unwrap(), edited);
        assert_eq!(store::history(&doc).unwrap().entries.len(), 2);

        undo(tmp.path(), "GFP/plan.gfp", &now).unwrap();
        assert_eq!(std::fs::read_to_string(&doc).unwrap(), SAMPLE);
        let wrong = undo(tmp.path(), "GFP/plan.gfp", &now).unwrap_err();
        assert!(wrong.conflict, "版が違えば動かさない: {wrong:?}");
        let first = undo(tmp.path(), "GFP/plan.gfp", &base).unwrap_err();
        assert!(!first.conflict, "これより前の版は無い: {first:?}");
        redo(tmp.path(), "GFP/plan.gfp", &base).unwrap();
        assert_eq!(std::fs::read_to_string(&doc).unwrap(), edited);
        assert!(redo(tmp.path(), "GFP/plan.gfp", &now).is_err());
    }

    #[test]
    fn moving_a_grid_line_previews_and_writes_its_document_position() {
        let (tmp, gfp) = case();
        let command = Command::MoveGrid {
            axis: cad_plan::edit::Axis::X,
            name: "X3".into(),
            at: 3700.0,
        };
        let p = preview(tmp.path(), "GFP/plan.gfp", &command).unwrap();
        assert!(p.report.is_ok(), "{:?}", p.report.errors);
        for floor in &p.floors {
            let line = floor
                .geometry
                .grid
                .x
                .iter()
                .find(|l| l.name == "X3")
                .unwrap();
            assert_eq!(line.at_mm, 3700.0);
        }
        let before = cad_plan::validate(SAMPLE).unwrap().1;
        assert_ne!(
            before.floors[0].rooms[0].area_m2,
            p.report.floors[0].rooms[0].area_m2
        );
        adopt(tmp.path(), "GFP/plan.gfp", &p.base_version, &command).unwrap();
        let written = std::fs::read_to_string(gfp.join("plan.gfp")).unwrap();
        assert!(written.contains("x \"X3\" 3700"));
        assert_eq!(written, cad_plan::edit::apply(SAMPLE, &command).unwrap());
    }

    #[test]
    fn replies_carry_the_request_id_and_say_whether_it_was_a_conflict() {
        let js = edit_to_js("p\"1", "r1", &Ok(()));
        assert!(js.starts_with("window.dispatchEvent(new CustomEvent(\"gfp:plan-edit\","));
        assert!(js.contains(r#""project_id":"p\"1""#) && js.contains(r#""request_id":"r1""#));
        assert!(js.contains(r#""error":null"#) && js.contains(r#""conflict":false"#));
        let conflict = Failure {
            message: "文書の版が変わった".into(),
            conflict: true,
        };
        let js = edit_to_js("p1", "r2", &Err(conflict));
        assert!(js.contains(r#""conflict":true"#) && js.contains("文書の版が変わった"));
        let js = preview_to_js("p1", "r3", &Err("対象が無い".into()));
        assert!(js.contains("gfp:plan-preview") && js.contains(r#""preview":null"#));
        assert!(js.contains("対象が無い"));
    }
}
