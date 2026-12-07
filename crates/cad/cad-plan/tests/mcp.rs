//! stdio MCP の 5 tool を、プロセスを立てずに直接呼ぶ。パスは `<案件>/GFP/` の中だけ。

use cad_plan::mcp::{ExportInput, PatchInput, PlanMcp, ReadInput, RenderInput, WriteInput};
use cad_plan::text::Edit;
use rmcp::handler::server::wrapper::Parameters;

const SAMPLE: &str = include_str!("fixtures/sample-house.gfp");

fn mcp() -> (tempfile::TempDir, PlanMcp) {
    let case = tempfile::tempdir().unwrap();
    let m = PlanMcp::new(case.path().to_path_buf());
    (case, m)
}

fn json(reply: &str) -> serde_json::Value {
    serde_json::from_str(reply).unwrap_or_else(|e| panic!("JSON でない: {e}\n{reply}"))
}

#[tokio::test]
async fn write_then_read_round_trips_and_reports_areas() {
    let (case, m) = mcp();
    let r = m
        .plan_write(Parameters(WriteInput {
            path: None,
            kdl: SAMPLE.to_string(),
        }))
        .await;
    assert!(r.is_success(), "{r}");
    let v = json(&r);
    assert_eq!(v["path"], "GFP/plan.gfp");
    assert!((v["report"]["floors"][0]["floor_area_m2"].as_f64().unwrap() - 52.9984).abs() < 1e-6);
    assert!(case.path().join("GFP/plan.gfp").is_file());

    let r = m.plan_read(Parameters(ReadInput { path: None })).await;
    assert!(r.is_success(), "{r}");
    let v = json(&r);
    assert_eq!(v["text"], SAMPLE, "書いたテキストのまま");
}

#[tokio::test]
async fn write_refuses_invalid_documents_and_keeps_the_old_one() {
    let (case, m) = mcp();
    m.plan_write(Parameters(WriteInput {
        path: None,
        kdl: SAMPLE.to_string(),
    }))
    .await;
    let broken = SAMPLE.replace("at=1365 width=780", "at=100 width=780");
    let r = m
        .plan_write(Parameters(WriteInput {
            path: None,
            kdl: broken,
        }))
        .await;
    assert!(!r.is_success(), "違反は書かない");
    assert!(r.contains("D1"), "{r}");
    assert_eq!(
        std::fs::read_to_string(case.path().join("GFP/plan.gfp")).unwrap(),
        SAMPLE
    );
}

#[tokio::test]
async fn patch_applies_edits_and_returns_the_new_text() {
    let (_case, m) = mcp();
    m.plan_write(Parameters(WriteInput {
        path: None,
        kdl: SAMPLE.to_string(),
    }))
    .await;
    let r = m
        .plan_patch(Parameters(PatchInput {
            path: None,
            edits: vec![Edit {
                before: r#"x "X3" 3640"#.into(),
                after: r#"x "X3" 2730"#.into(),
            }],
        }))
        .await;
    assert!(r.is_success(), "{r}");
    let v = json(&r);
    assert!(v["text"].as_str().unwrap().contains(r#"x "X3" 2730"#));
    let ldk = &v["report"]["floors"][0]["rooms"][0];
    assert_eq!(ldk["name"], "LDK");
    assert!((ldk["area_m2"].as_f64().unwrap() - 2.73 * 4.55).abs() < 1e-6);
}

#[tokio::test]
async fn render_writes_svg_and_png_beside_the_plan() {
    let (case, m) = mcp();
    m.plan_write(Parameters(WriteInput {
        path: None,
        kdl: SAMPLE.to_string(),
    }))
    .await;
    let r = m
        .plan_render(Parameters(RenderInput {
            path: None,
            floor: "1F".into(),
            format: None,
            view: None,
            from: None,
        }))
        .await;
    assert!(r.is_success(), "{r}");
    let v = json(&r);
    assert_eq!(v["png_path"], "GFP/plan-1F.png");
    assert!(case.path().join("GFP/plan-1F.png").is_file());
    assert!(case.path().join("GFP/plan-1F.svg").is_file());
}

#[tokio::test]
async fn export_writes_dxf_and_glb() {
    let (case, m) = mcp();
    m.plan_write(Parameters(WriteInput {
        path: None,
        kdl: SAMPLE.to_string(),
    }))
    .await;
    for (format, file) in [("dxf", "GFP/plan.dxf"), ("glb", "GFP/plan.glb")] {
        let r = m
            .plan_export(Parameters(ExportInput {
                path: None,
                format: format.into(),
            }))
            .await;
        assert!(r.is_success(), "{r}");
        assert_eq!(json(&r)["path"], file);
        assert!(case.path().join(file).is_file());
    }
}

#[tokio::test]
async fn paths_outside_the_gfp_folder_are_refused() {
    let (_case, m) = mcp();
    for bad in ["../plan.gfp", "/etc/plan.gfp", "sub/../../x.gfp", ""] {
        let r = m
            .plan_write(Parameters(WriteInput {
                path: Some(bad.into()),
                kdl: SAMPLE.to_string(),
            }))
            .await;
        assert!(!r.is_success(), "{bad:?} は拒否: {r}");
    }
}

#[tokio::test]
async fn read_of_a_missing_plan_says_so() {
    let (_case, m) = mcp();
    let r = m.plan_read(Parameters(ReadInput { path: None })).await;
    assert!(!r.is_success());
    assert!(r.contains("plan.gfp"), "{r}");
}
