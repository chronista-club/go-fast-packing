//! spec 16 REQ-PLAN-019: 文書を書く各MCP toolは同じ履歴に1段ずつ積む。
use cad_plan::{
    mcp::{PatchInput, PlanMcp, TraceInput, UnfoldInput, WriteInput},
    store::{self, Actor},
    text::Edit,
};
use rmcp::handler::server::wrapper::Parameters;
const SAMPLE: &str = include_str!("fixtures/sample-house.gfp");

#[tokio::test]
async fn every_document_writer_records_one_agent_entry_and_failed_validation_records_none() {
    let case = tempfile::tempdir().unwrap();
    let m = PlanMcp::new(case.path().into());
    let doc = case.path().join("GFP/plan.gfp");
    let check = |count: usize, prefix: &str| {
        let h = store::history(&doc).unwrap();
        assert_eq!(h.entries.len(), count);
        assert_eq!(h.head, count - 1);
        assert!(!h.external_change);
        assert_eq!(h.entries.last().unwrap().actor, Actor::Agent);
        assert!(h.entries.last().unwrap().label.starts_with(prefix));
    };
    let r = m
        .plan_write(Parameters(WriteInput {
            path: None,
            kdl: SAMPLE.into(),
        }))
        .await;
    assert!(r.is_success(), "{r}");
    check(1, "plan_write");
    let r = m
        .plan_patch(Parameters(PatchInput {
            path: None,
            edits: vec![Edit {
                before: "x=4550 y=2730".into(),
                after: "x=4555 y=2730".into(),
            }],
        }))
        .await;
    assert!(r.is_success(), "{r}");
    check(2, "plan_patch");
    let r = m
        .plan_unfold(Parameters(UnfoldInput {
            path: None,
            floor: "1F".into(),
            room: "和室".into(),
            height: 2400.0,
            replace: None,
        }))
        .await;
    assert!(r.is_success(), "{r}");
    check(3, "plan_unfold");
    std::fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/house-1-100.pdf"
        ),
        case.path().join("source.pdf"),
    )
    .unwrap();
    let r = m
        .plan_trace(Parameters(TraceInput {
            path: None,
            pdf: "source.pdf".into(),
            page: 1,
            floor: "1F".into(),
            scale: Some("1:100".into()),
            region: None,
            origin: None,
        }))
        .await;
    assert!(r.is_success(), "{r}");
    check(4, "plan_trace");
    let before = std::fs::read(&doc).unwrap();
    let r = m
        .plan_write(Parameters(WriteInput {
            path: None,
            kdl: SAMPLE.replace("at=1365", "at=1"),
        }))
        .await;
    assert!(!r.is_success(), "{r}");
    check(4, "plan_trace");
    assert_eq!(std::fs::read(&doc).unwrap(), before);
    store::undo(&doc, None).unwrap();
    store::undo(&doc, None).unwrap();
    assert_eq!(store::undo(&doc, None).unwrap().text, SAMPLE);
}

#[tokio::test]
async fn stored_snapshots_cannot_be_targeted_as_editable_documents() {
    let case = tempfile::tempdir().unwrap();
    let m = PlanMcp::new(case.path().into());
    let r = m
        .plan_write(Parameters(WriteInput {
            path: None,
            kdl: SAMPLE.into(),
        }))
        .await;
    assert!(r.is_success());
    let rel = format!("plan.history/snapshots/{}.gfp", store::version_of(SAMPLE));
    let r = m
        .plan_write(Parameters(WriteInput {
            path: Some(rel.clone()),
            kdl: SAMPLE.replace("x=4550", "x=4560"),
        }))
        .await;
    assert!(!r.is_success(), "履歴内部は編集対象ではない: {r}");
    assert_eq!(
        std::fs::read_to_string(case.path().join("GFP").join(rel)).unwrap(),
        SAMPLE
    );
}
