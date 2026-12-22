#[cfg(target_os = "macos")]
pub mod host;

pub use gfp_desktop_core::plan_gpu::*;

pub fn status_js(enabled: bool) -> String {
    crate::appearance_window::event_js("gfp:plan-gpu", &serde_json::json!({ "enabled": enabled }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_message_carries_the_command_and_the_answer_names_the_event() {
        use crate::auth::IpcMessage;
        assert!(matches!(
            IpcMessage::parse(r#"{"kind":"plan_gpu","cmd":{"op":"query"}}"#),
            Some(IpcMessage::PlanGpu {
                cmd: Command::Query
            })
        ));
        assert!(matches!(
            IpcMessage::parse(
                r#"{"kind":"plan_gpu","cmd":{"op":"show","key":"k","rect":[0,0,10,10],"dpr":2,"center":[0,0],"zoom":1,"background":[0,0,0]}}"#
            ),
            Some(IpcMessage::PlanGpu {
                cmd: Command::Show(_)
            })
        ));
        assert!(IpcMessage::parse(r#"{"kind":"plan_gpu","cmd":{"op":"draw"}}"#).is_none());
        let no = status_js(false);
        assert!(no.contains(r#"CustomEvent("gfp:plan-gpu""#), "{no}");
        assert!(
            no.contains(r#""enabled":false"#) && !no.contains(r#""enabled":true"#),
            "{no}"
        );
        let yes = status_js(true);
        assert!(
            yes.contains(r#""enabled":true"#) && !yes.contains(r#""enabled":false"#),
            "{yes}"
        );
        assert!(!active());
    }
}
