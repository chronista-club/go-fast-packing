pub use gfp_desktop_core::plan_view::*;

pub fn to_js(project_id: &str, view: &PlanView, seq: u64) -> String {
    crate::appearance_window::event_js(
        "gfp:plan",
        &serde_json::json!({ "project_id": project_id, "view": view, "seq": seq }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_carries_project_id_and_view() {
        let view = PlanView {
            documents: vec![PlanDocument {
                path: "GFP/plan.gfp".into(),
                mtime_ms: 1,
                sheets: vec![PlanSheet {
                    floor: "1F".into(),
                    path: "GFP/plan-1F.svg".into(),
                    mtime_ms: 2,
                    svg: "<svg/>".into(),
                    geometry: None,
                    stale: false,
                }],
                report: None,
                parse_error: None,
                exports: vec![],
                orbit: None,
                floors: vec![],
                version: None,
                history: None,
                history_error: None,
            }],
            error: None,
            sketch_state: None,
        };
        let js = to_js("p1", &view, 42);
        assert!(js.starts_with("window.dispatchEvent(new CustomEvent(\"gfp:plan\",{detail:"));
        let detail: serde_json::Value = serde_json::from_str(
            js.trim_start_matches("window.dispatchEvent(new CustomEvent(\"gfp:plan\",{detail:")
                .trim_end_matches("}));"),
        )
        .unwrap();
        assert_eq!(detail["project_id"], "p1");
        assert_eq!(detail["view"]["documents"][0]["sheets"][0]["floor"], "1F");
        assert_eq!(detail["seq"], 42);
    }
}
