pub use gfp_desktop_core::plan_edit::*;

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
