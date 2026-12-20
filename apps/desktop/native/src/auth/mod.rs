pub mod pkce;
pub mod store {
    pub const SERVICE: &str = "works.gfp.app";
}

use serde::Deserialize;

use crate::echoes::PermissionDecision;

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum IpcMessage {
    Window {
        cmd: WindowCommand,
    },
    Appearance {
        cmd: crate::appearance::Command,
    },
    #[serde(rename = "appearance_window")]
    AppearanceWindow {
        cmd: crate::appearance_window::Command,
    },
    Console {
        level: String,
        host: String,
        msg: String,
    },
    Echoes {
        cmd: EchoesCommand,
    },
    CaseOpen {
        #[serde(flatten)]
        request: crate::case_setup::OpenRequest,
    },
    DriveSettings {
        request_id: String,
        action: crate::drive_settings::Action,
    },
    #[serde(rename = "plan_gpu")]
    PlanGpu {
        cmd: crate::plan_gpu::Command,
    },
    Creo {
        request_id: String,
        project_id: String,
        action: crate::creo::Action,
    },
    BoxReveal {
        item_id: String,
    },
    BoxBrowse {
        request_id: String,
        folder_id: String,
    },
    Open {
        url: String,
    },
    Pane {
        cmd: PaneCommand,
    },
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowCommand {
    Drag,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PaneCommand {
    EstimateDocument {
        #[serde(flatten)]
        request: crate::estimate_documents::DocumentRequest,
    },
    ConfirmationUpdate {
        project_id: String,
        request_id: String,
        request: gfp_estimate_core::update::UpdateRequest,
    },
    PremiseUpdate {
        project_id: String,
        request_id: String,
        request: gfp_estimate_core::update::UpdateRequest,
    },
    StrategyUpdate {
        project_id: String,
        request_id: String,
        request: gfp_estimate_core::update::UpdateRequest,
    },
    ReviewRead {
        project_id: String,
        request_id: String,
        session_id: String,
        query: gfp_case_store::review_versions::Query,
    },
    ReviewUpdate {
        project_id: String,
        request_id: String,
        request: gfp_estimate_core::update::UpdateRequest,
    },
    ReviewExport {
        project_id: String,
        request_id: String,
        session_id: String,
        version_id: uuid::Uuid,
    },
    CostingPreview {
        project_id: String,
        request_id: String,
        session_id: String,
        correction: Option<gfp_estimate_core::session::costing::PriceCorrection>,
    },
    CostingUpdate {
        project_id: String,
        request_id: String,
        request: gfp_estimate_core::update::UpdateRequest,
    },
    QuantityCalculationUpdate {
        project_id: String,
        request_id: String,
        request: gfp_estimate_core::update::UpdateRequest,
    },
    EstimateRead {
        project_id: String,
        request_id: String,
        session_id: Option<String>,
        revision: Option<u64>,
        compare_revision: Option<u64>,
    },
    Workflow {
        project_id: String,
        request_id: String,
        action: crate::workflow::WorkflowAction,
    },
    /// Screen / チャットの状態が変わった。`project_id` を明示する（切替直後の遅延到着で別 project に
    /// 書かないため）。
    ScreenChanged {
        project_id: String,
        #[serde(default)]
        request_id: Option<String>,
        #[serde(flatten)]
        pane: crate::echoes::store::PaneState,
    },
    RenderPage {
        project_id: String,
        #[serde(default)]
        request_id: Option<String>,
        file: String,
        page: usize,
        #[serde(default)]
        dpi: Option<u32>,
    },
    PlanPreview {
        project_id: String,
        request_id: String,
        document: String,
        command: cad_plan::edit::Command,
    },
    PlanAdopt {
        project_id: String,
        request_id: String,
        document: String,
        base_version: String,
        command: cad_plan::edit::Command,
    },
    PlanUndo {
        project_id: String,
        request_id: String,
        document: String,
        expected_version: String,
    },
    PlanRedo {
        project_id: String,
        request_id: String,
        document: String,
        expected_version: String,
    },
    ImportSketch {
        project_id: String,
        request_id: String,
        target_path: String,
        data_base64: String,
        #[serde(default)]
        floor: Option<String>,
    },
    SketchStateUpdate {
        project_id: String,
        request_id: String,
        #[serde(flatten)]
        update: crate::sketch_state::SketchStateUpdateInput,
    },
}

#[cfg(test)]
mod estimate_workspace_contract_tests {
    use super::*;
    #[test]
    fn estimate_document_requires_complete_view_identity() {
        let request = serde_json::json!({"kind":"pane","cmd":{"type":"estimate_document",
            "project_id":"case-a","request_id":"pdf:1","session_id":"older",
            "revision":3,"document_id":"doc","original":"adopted","page":2}});
        assert!(
            IpcMessage::parse(&request.to_string()).is_some(),
            "選択版のPDFを開く入口"
        );
        for field in [
            "project_id",
            "request_id",
            "session_id",
            "revision",
            "document_id",
            "original",
            "page",
        ] {
            let mut missing = request.clone();
            missing["cmd"].as_object_mut().unwrap().remove(field);
            assert!(
                IpcMessage::parse(&missing.to_string()).is_none(),
                "{field} must be explicit"
            );
        }
        let mut invalid = request;
        invalid["cmd"]["original"] = serde_json::json!("fallback");
        assert!(IpcMessage::parse(&invalid.to_string()).is_none());
    }

    #[test]
    fn estimate_read_requires_request_and_project_identity() {
        let request = r#"{"kind":"pane","cmd":{"type":"estimate_read","project_id":"case-a","request_id":"view:2","session_id":"older-plan"}}"#;
        assert!(
            IpcMessage::parse(request).is_some(),
            "明示した案の読取を受け付ける"
        );
        assert!(IpcMessage::parse(&request.replace("\"request_id\":\"view:2\",", "")).is_none());
        assert!(IpcMessage::parse(&request.replace("\"project_id\":\"case-a\",", "")).is_none());
    }

    #[test]
    fn confirmation_write_requires_explicit_expected_head_and_operation_identity() {
        let request = serde_json::json!({"kind":"pane","cmd":{"type":"confirmation_update","project_id":"p","request_id":"r",
            "request":{"target":{"project_id":"p","session_id":"s"},"expected":{"revision":3,"head":null},
            "operation_id":"01900000-0000-7000-8000-000000000001","intent":{"kind":"confirmation.add","reason":"確認","data":{}}}}});
        assert!(IpcMessage::parse(&request.to_string()).is_some());
        let mut no_head = request.clone();
        no_head["cmd"]["request"]["expected"]
            .as_object_mut()
            .unwrap()
            .remove("head");
        assert!(IpcMessage::parse(&no_head.to_string()).is_none());
        let mut no_operation = request;
        no_operation["cmd"]["request"]
            .as_object_mut()
            .unwrap()
            .remove("operation_id");
        assert!(IpcMessage::parse(&no_operation.to_string()).is_none());
    }

    #[test]
    fn pane_round_trip_preserves_step_and_explicit_estimate_id() {
        let raw = serde_json::json!({"last_screen":"estimate-v2", "companion_open":true,
            "companion_side":"right", "estimate_step":"quantities", "estimate_session_id":"older-plan"});
        let pane: crate::echoes::store::PaneState = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(serde_json::to_value(pane).unwrap(), raw);
    }

    #[test]
    fn pane_round_trip_preserves_cad_step() {
        let raw = serde_json::json!({"last_screen":"cad", "companion_open":true,
            "companion_side":"right", "cad_step":"elevation"});
        let pane: crate::echoes::store::PaneState = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(serde_json::to_value(pane).unwrap(), raw);
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EchoesCommand {
    NewConversation {
        project_id: String,
        conversation_key: String,
        request_id: String,
    },
    GetSettings {
        request_id: String,
    },
    SetTheme {
        theme: String,
        request_id: String,
    },
    SetEngine {
        engine: crate::echoes::EngineKind,
        request_id: String,
    },
    ConversationHistory {
        project_id: String,
        key: Option<String>,
        request_id: String,
    },
    Attach {
        project_id: String,
    },
    Submit {
        text: String,
        #[serde(default)]
        project_id: Option<String>,
        #[serde(default)]
        images: Vec<serde_json::Value>,
    },
    List,
    Remove {
        project_id: String,
    },
    Rename {
        project_id: String,
        name: String,
    },
    SetCaseDir {
        project_id: String,
    },
    PickCaseDir,
    Rescan {
        project_id: String,
    },
    UpdateSnapshot {
        project_id: String,
        snapshot_id: String,
        #[serde(default)]
        patch: crate::sources::SnapshotPatch,
    },
    SetModel {
        #[serde(default)]
        model: Option<String>,
    },
    McpStatus,
    AcceptDisclaimer,
    RespondPermission {
        request_id: String,
        decision: PermissionDecision,
    },
    RespondCodex {
        project_id: String,
        request_id: String,
        response: crate::echoes::codex_interactions::Response,
    },
    SetPermissionMode {
        mode: String,
    },
    CodexConfig {
        project_id: String,
        conversation_key: String,
        request_id: String,
    },
    SetCodexSelection {
        project_id: String,
        conversation_key: String,
        request_id: String,
        model: String,
        effort: String,
    },
    CodexInput {
        project_id: String,
        conversation_key: String,
        request_id: String,
        thread_id: String,
        action: serde_json::Value,
    },
    SetCodexPermission {
        project_id: String,
        conversation_key: String,
        mode: crate::echoes::codex_permissions::CodexPermission,
    },
    AgyConfig {
        project_id: String,
        #[serde(default)]
        request_id: Option<String>,
    },
    SetAgyConfig {
        project_id: String,
        config_id: String,
        value: String,
        #[serde(default)]
        request_id: Option<String>,
    },
    StopTurn {
        project_id: String,
        #[serde(default)]
        request_id: Option<String>,
    },
}

impl IpcMessage {
    pub fn parse(raw: &str) -> Option<Self> {
        serde_json::from_str(raw).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_open_and_drive_settings_commands_keep_confirmation_identity() {
        let parsed=IpcMessage::parse(r#"{"kind":"caseopen","request_id":"open-2","path":"/tmp/case","name":"案件","convert":true,"fingerprint":"checked"}"#).unwrap();
        match parsed {
            IpcMessage::CaseOpen { request } => {
                assert_eq!(request.request_id, "open-2");
                assert_eq!(request.path.as_deref(), Some("/tmp/case"));
                assert_eq!(request.fingerprint.as_deref(), Some("checked"));
                assert!(request.convert);
            }
            _ => panic!("caseopen command"),
        }
        assert!(matches!(
            IpcMessage::parse(
                r#"{"kind":"drivesettings","request_id":"settings-1","action":"pick"}"#
            ),
            Some(IpcMessage::DriveSettings {
                action: crate::drive_settings::Action::Pick,
                ..
            })
        ));
        assert!(
            IpcMessage::parse(
                r#"{"kind":"drivesettings","request_id":"settings-1","action":"delete"}"#
            )
            .is_none()
        );
    }

    #[test]
    fn parses_window_drag_and_rejects_unknown_window_commands() {
        assert!(IpcMessage::parse(r#"{"kind":"window","cmd":"drag"}"#).is_some());
        assert!(IpcMessage::parse(r#"{"kind":"window","cmd":"delete"}"#).is_none());
    }

    #[test]
    fn parses_set_theme() {
        assert!(IpcMessage::parse(r#"{"kind":"echoes","cmd":{"type":"set_theme","theme":"mint","request_id":"theme-1"}}"#).is_some());
    }

    #[test]
    fn parses_appearance_load_and_save() {
        for cmd in [
            serde_json::json!({"type":"get","preset":"fuji","theme":"oldschool","request_id":"a1"}),
            serde_json::json!({"type":"save","preset":"fuji","theme":"oldschool","request_id":"a2",
                "values":{"color.text.primary":"#f4f1e8","color.surface.bg.base":"#171a18"}}),
        ] {
            assert!(
                IpcMessage::parse(&serde_json::json!({"kind":"appearance","cmd":cmd}).to_string())
                    .is_some()
            );
        }
    }
    #[test]
    fn parses_appearance_window_open_and_state() {
        for cmd in [
            serde_json::json!({"type":"open"}),
            serde_json::json!({"type":"state","state":{"version":1,"theme":"mint"}}),
            serde_json::json!({"type":"close"}),
        ] {
            assert!(
                IpcMessage::parse(
                    &serde_json::json!({"kind":"appearance_window","cmd":cmd}).to_string()
                )
                .is_some()
            );
        }
    }

    #[test]
    fn parses_codex_input_interrupt_contract() {
        let raw = r#"{"kind":"echoes","cmd":{"type":"codex_input","project_id":"p","conversation_key":"legacy","thread_id":"thread","request_id":"r","action":{"kind":"interrupt","turn_id":"turn"}}}"#;
        assert!(serde_json::from_str::<IpcMessage>(raw).is_ok());
    }

    #[test]
    fn parses_chat_controls() {
        for command in [
            r#"{"kind":"echoes","cmd":{"type":"set_codex_selection","project_id":"p","conversation_key":"legacy","request_id":"r","model":"fixture","effort":"high"}}"#,
            r#"{"kind":"echoes","cmd":{"type":"codex_input","project_id":"p","conversation_key":"legacy","thread_id":"thread","request_id":"r","action":{"kind":"interrupt","turn_id":"turn"}}}"#,
        ] {
            assert!(IpcMessage::parse(command).is_some(), "{command}");
        }
    }

    #[test]
    fn codex_response_requires_explicit_project_and_typed_action() {
        let valid = r#"{"kind":"echoes","cmd":{"type":"respond_codex","project_id":"p","request_id":"host:1","response":{"behavior":"answer","answers":{"q":["平面図"]}}}}"#;
        assert!(matches!(
            IpcMessage::parse(valid),
            Some(IpcMessage::Echoes {
                cmd: EchoesCommand::RespondCodex { .. }
            })
        ));
        assert!(IpcMessage::parse(&valid.replace("\"project_id\":\"p\",", "")).is_none());
        assert!(IpcMessage::parse(&valid.replace("\"answer\"", "\"always_allow\"")).is_none());
        let session = r#"{"kind":"echoes","cmd":{"type":"respond_codex","project_id":"p","request_id":"host:1","response":{"behavior":"allow_session"}}}"#;
        assert!(matches!(
            IpcMessage::parse(session),
            Some(IpcMessage::Echoes {
                cmd: EchoesCommand::RespondCodex {
                    response: crate::echoes::codex_interactions::Response::AllowSession,
                    ..
                }
            })
        ));
    }

    #[test]
    fn parses_project_workflow_request() {
        let request = r#"{"kind":"pane","cmd":{"type":"workflow","project_id":"p1","request_id":"r1","action":{"type":"load"}}}"#;
        assert!(IpcMessage::parse(request).is_some());
        assert!(IpcMessage::parse(&request.replace("\"project_id\":\"p1\",", "")).is_none());
        assert!(IpcMessage::parse(&request.replace("\"request_id\":\"r1\",", "")).is_none());
    }

    #[test]
    fn parses_console_envelope() {
        let msg = IpcMessage::parse(
            r#"{"kind":"console","level":"log","host":"localhost:5173","msg":"hi"}"#,
        )
        .expect("should parse");
        match msg {
            IpcMessage::Console { level, host, msg } => {
                assert_eq!(level, "log");
                assert_eq!(host, "localhost:5173");
                assert_eq!(msg, "hi");
            }
            _ => panic!("expected console"),
        }
    }

    #[test]
    fn parses_permission_commands() {
        let once = IpcMessage::parse(
            r#"{"kind":"echoes","cmd":{"type":"respond_permission","request_id":"rid-1","decision":{"behavior":"allow"}}}"#,
        )
        .expect("should parse respond_permission(allow)");
        match once {
            IpcMessage::Echoes {
                cmd:
                    EchoesCommand::RespondPermission {
                        request_id,
                        decision,
                    },
            } => {
                assert_eq!(request_id, "rid-1");
                match decision {
                    PermissionDecision::Allow {
                        updated_permissions,
                    } => assert!(updated_permissions.is_empty()),
                    other => panic!("expected allow: {other:?}"),
                }
            }
            _ => panic!("expected respond_permission"),
        }

        let always = IpcMessage::parse(
            r#"{"kind":"echoes","cmd":{"type":"respond_permission","request_id":"rid-2","decision":{"behavior":"allow","updated_permissions":[{"type":"addRules","destination":"session"}]}}}"#,
        )
        .expect("should parse respond_permission(allow+updated)");
        match always {
            IpcMessage::Echoes {
                cmd: EchoesCommand::RespondPermission { decision, .. },
            } => match decision {
                PermissionDecision::Allow {
                    updated_permissions,
                } => {
                    assert_eq!(updated_permissions.len(), 1);
                    assert_eq!(updated_permissions[0]["destination"], "session");
                }
                other => panic!("expected allow: {other:?}"),
            },
            _ => panic!("expected respond_permission"),
        }

        let deny = IpcMessage::parse(
            r#"{"kind":"echoes","cmd":{"type":"respond_permission","request_id":"rid-3","decision":{"behavior":"deny","message":"やめて"}}}"#,
        )
        .expect("should parse respond_permission(deny)");
        match deny {
            IpcMessage::Echoes {
                cmd: EchoesCommand::RespondPermission { decision, .. },
            } => match decision {
                PermissionDecision::Deny { message } => assert_eq!(message, "やめて"),
                other => panic!("expected deny: {other:?}"),
            },
            _ => panic!("expected respond_permission"),
        }

        let mode = IpcMessage::parse(
            r#"{"kind":"echoes","cmd":{"type":"set_permission_mode","mode":"default"}}"#,
        )
        .expect("should parse set_permission_mode");
        match mode {
            IpcMessage::Echoes {
                cmd: EchoesCommand::SetPermissionMode { mode },
            } => assert_eq!(mode, "default"),
            _ => panic!("expected set_permission_mode"),
        }
    }

    #[test]
    fn parses_echoes_submit_and_attach() {
        let submit =
            IpcMessage::parse(r#"{"kind":"echoes","cmd":{"type":"submit","text":"こんにちは"}}"#)
                .expect("should parse submit");
        match submit {
            IpcMessage::Echoes {
                cmd: EchoesCommand::Submit { text, .. },
            } => assert_eq!(text, "こんにちは"),
            _ => panic!("expected echoes submit"),
        }

        let attach = IpcMessage::parse(
            r#"{"kind":"echoes","cmd":{"type":"attach","project_id":"0198f3a2-7c41"}}"#,
        )
        .expect("should parse attach");
        match attach {
            IpcMessage::Echoes {
                cmd: EchoesCommand::Attach { project_id },
            } => assert_eq!(project_id, "0198f3a2-7c41"),
            _ => panic!("expected echoes attach"),
        }
    }

    #[test]
    fn parses_echoes_list() {
        let list = IpcMessage::parse(r#"{"kind":"echoes","cmd":{"type":"list"}}"#)
            .expect("should parse list");
        match list {
            IpcMessage::Echoes {
                cmd: EchoesCommand::List,
            } => {}
            _ => panic!("expected echoes list"),
        }
    }

    #[test]
    fn parses_echoes_remove() {
        let remove = IpcMessage::parse(
            r#"{"kind":"echoes","cmd":{"type":"remove","project_id":"0198f3a2-7c41"}}"#,
        )
        .expect("should parse remove");
        match remove {
            IpcMessage::Echoes {
                cmd: EchoesCommand::Remove { project_id },
            } => assert_eq!(project_id, "0198f3a2-7c41"),
            _ => panic!("expected echoes remove"),
        }
    }

    #[test]
    fn parses_echoes_rename_and_set_case_dir() {
        let rename = IpcMessage::parse(
            r#"{"kind":"echoes","cmd":{"type":"rename","project_id":"0198","name":"新名"}}"#,
        )
        .expect("should parse rename");
        match rename {
            IpcMessage::Echoes {
                cmd: EchoesCommand::Rename { project_id, name },
            } => {
                assert_eq!(project_id, "0198");
                assert_eq!(name, "新名");
            }
            _ => panic!("expected echoes rename"),
        }

        let add = IpcMessage::parse(
            r#"{"kind":"echoes","cmd":{"type":"set_case_dir","project_id":"0198"}}"#,
        )
        .expect("should parse set_case_dir");
        match add {
            IpcMessage::Echoes {
                cmd: EchoesCommand::SetCaseDir { project_id },
            } => assert_eq!(project_id, "0198"),
            _ => panic!("expected echoes set_case_dir"),
        }

        let pick = IpcMessage::parse(r#"{"kind":"echoes","cmd":{"type":"pick_case_dir"}}"#)
            .expect("should parse pick_case_dir");
        assert!(matches!(
            pick,
            IpcMessage::Echoes {
                cmd: EchoesCommand::PickCaseDir
            }
        ));
    }

    #[test]
    fn parses_echoes_rescan() {
        let rescan =
            IpcMessage::parse(r#"{"kind":"echoes","cmd":{"type":"rescan","project_id":"0198"}}"#)
                .expect("should parse rescan");
        match rescan {
            IpcMessage::Echoes {
                cmd: EchoesCommand::Rescan { project_id },
            } => assert_eq!(project_id, "0198"),
            _ => panic!("expected echoes rescan"),
        }
    }

    #[test]
    fn parses_pane_screen_changed() {
        let m = IpcMessage::parse(
            r#"{"kind":"pane","cmd":{"type":"screen_changed","project_id":"0198","screen":"estimate","companion_open":true,"companion_side":"left"}}"#,
        )
        .expect("parse");
        match m {
            IpcMessage::Pane {
                cmd:
                    PaneCommand::ScreenChanged {
                        project_id, pane, ..
                    },
            } => {
                assert_eq!(project_id, "0198");
                assert_eq!(pane.last_screen.as_deref(), Some("estimate"));
                assert!(pane.companion_open);
                assert_eq!(pane.companion_side, "left");
            }
            other => panic!("expected pane screen_changed: {other:?}"),
        }
        let m = IpcMessage::parse(
            r#"{"kind":"pane","cmd":{"type":"screen_changed","project_id":"0198","screen":"sources"}}"#,
        )
        .expect("parse");
        match m {
            IpcMessage::Pane {
                cmd: PaneCommand::ScreenChanged { pane, .. },
            } => {
                assert!(!pane.companion_open);
                assert_eq!(pane.companion_side, "right");
            }
            other => panic!("{other:?}"),
        }
        let m = IpcMessage::parse(
            r#"{"kind":"pane","cmd":{"type":"screen_changed","project_id":"0198","screen":null,"companion_open":false,"companion_side":"right"}}"#,
        )
        .expect("parse");
        match m {
            IpcMessage::Pane {
                cmd: PaneCommand::ScreenChanged { pane, .. },
            } => assert_eq!(pane.last_screen, None),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn parses_pane_plan_edit_commands() {
        let m = IpcMessage::parse(
            r#"{"kind":"pane","cmd":{"type":"plan_preview","project_id":"0198","request_id":"r1","document":"GFP/plan.gfp","command":{"op":"set_wall","floor":"1F","name":"W1","thickness":150,"kind":null}}}"#,
        )
        .expect("parse");
        match m {
            IpcMessage::Pane {
                cmd:
                    PaneCommand::PlanPreview {
                        project_id,
                        request_id,
                        document,
                        command,
                    },
            } => {
                assert_eq!(
                    (project_id.as_str(), request_id.as_str(), document.as_str()),
                    ("0198", "r1", "GFP/plan.gfp")
                );
                assert_eq!(
                    command,
                    cad_plan::edit::Command::SetWall {
                        floor: "1F".into(),
                        name: "W1".into(),
                        thickness: Some(150.0),
                        kind: None,
                    }
                );
            }
            other => panic!("expected pane plan_preview: {other:?}"),
        }
        let m = IpcMessage::parse(
            r#"{"kind":"pane","cmd":{"type":"plan_adopt","project_id":"0198","request_id":"r2","document":"GFP/plan.gfp","base_version":"abc","command":{"op":"move_point","floor":"1F","name":"P1","x":4600,"y":2730}}}"#,
        )
        .expect("parse");
        assert!(matches!(
            m,
            IpcMessage::Pane {
                cmd: PaneCommand::PlanAdopt { ref base_version, command: cad_plan::edit::Command::MovePoint { x, .. }, .. },
            } if base_version == "abc" && x == 4600.0
        ));
        for (kind, undo) in [("plan_undo", true), ("plan_redo", false)] {
            let m = IpcMessage::parse(&format!(
                r#"{{"kind":"pane","cmd":{{"type":"{kind}","project_id":"0198","request_id":"r3","document":"GFP/plan.gfp","expected_version":"abc"}}}}"#
            ))
            .expect("parse");
            match m {
                IpcMessage::Pane {
                    cmd:
                        PaneCommand::PlanUndo {
                            expected_version, ..
                        },
                } if undo => assert_eq!(expected_version, "abc"),
                IpcMessage::Pane {
                    cmd:
                        PaneCommand::PlanRedo {
                            expected_version, ..
                        },
                } if !undo => assert_eq!(expected_version, "abc"),
                other => panic!("expected pane {kind}: {other:?}"),
            }
        }
        assert!(
            IpcMessage::parse(r#"{"kind":"pane","cmd":{"type":"plan_adopt","project_id":"0198","request_id":"r2","document":"GFP/plan.gfp","command":{"op":"move_point","floor":"1F","name":"P1","x":1,"y":2}}}"#)
                .is_none()
        );
    }

    #[test]
    fn parses_pane_render_page() {
        let m = IpcMessage::parse(
            r#"{"kind":"pane","cmd":{"type":"render_page","project_id":"0198","file":"01_意匠図/A-01 配置図.pdf","page":3,"dpi":110}}"#,
        )
        .expect("parse");
        match m {
            IpcMessage::Pane {
                cmd:
                    PaneCommand::RenderPage {
                        project_id,
                        file,
                        page,
                        dpi,
                        ..
                    },
            } => {
                assert_eq!(project_id, "0198");
                assert_eq!(file, "01_意匠図/A-01 配置図.pdf");
                assert_eq!(page, 3);
                assert_eq!(dpi, Some(110));
            }
            other => panic!("expected pane render_page: {other:?}"),
        }
        let m = IpcMessage::parse(
            r#"{"kind":"pane","cmd":{"type":"render_page","project_id":"0198","file":"a.pdf","page":1}}"#,
        )
        .expect("parse");
        match m {
            IpcMessage::Pane {
                cmd: PaneCommand::RenderPage { dpi, .. },
            } => assert_eq!(dpi, None),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn parses_echoes_update_snapshot() {
        let msg = IpcMessage::parse(
            r#"{"kind":"echoes","cmd":{"type":"update_snapshot","project_id":"0198","snapshot_id":"snp","patch":{"received_at":"2026-07-15","issuer":"○○設計事務所"}}}"#,
        )
        .expect("should parse update_snapshot");
        match msg {
            IpcMessage::Echoes {
                cmd:
                    EchoesCommand::UpdateSnapshot {
                        project_id,
                        snapshot_id,
                        patch,
                    },
            } => {
                assert_eq!(project_id, "0198");
                assert_eq!(snapshot_id, "snp");
                assert_eq!(patch.received_at.as_deref(), Some("2026-07-15"));
                assert_eq!(patch.issuer.as_deref(), Some("○○設計事務所"));
                assert_eq!(patch.label, None, "無いキーは None（触らない）");
                assert_eq!(patch.confidence, None);
            }
            _ => panic!("expected echoes update_snapshot"),
        }
        assert!(
            IpcMessage::parse(
                r#"{"kind":"echoes","cmd":{"type":"update_snapshot","project_id":"0198","snapshot_id":"snp"}}"#
            )
            .is_some()
        );
    }

    #[test]
    fn parses_echoes_set_model() {
        let set =
            IpcMessage::parse(r#"{"kind":"echoes","cmd":{"type":"set_model","model":"fable"}}"#)
                .expect("should parse set_model");
        match set {
            IpcMessage::Echoes {
                cmd: EchoesCommand::SetModel { model },
            } => assert_eq!(model.as_deref(), Some("fable")),
            _ => panic!("expected echoes set_model"),
        }

        let clear = IpcMessage::parse(r#"{"kind":"echoes","cmd":{"type":"set_model"}}"#)
            .expect("should parse set_model clear");
        match clear {
            IpcMessage::Echoes {
                cmd: EchoesCommand::SetModel { model },
            } => assert_eq!(model, None),
            _ => panic!("expected echoes set_model clear"),
        }

        let null =
            IpcMessage::parse(r#"{"kind":"echoes","cmd":{"type":"set_model","model":null}}"#)
                .expect("should parse set_model null");
        match null {
            IpcMessage::Echoes {
                cmd: EchoesCommand::SetModel { model },
            } => assert_eq!(model, None),
            _ => panic!("expected echoes set_model null"),
        }
    }

    #[test]
    fn non_json_and_unknown_kind_return_none() {
        assert!(IpcMessage::parse("[log] localhost plain string").is_none());
        assert!(IpcMessage::parse(r#"{"kind":"other"}"#).is_none());
    }
}

#[cfg(test)]
mod new_conversation_tests {
    #[test]
    fn creo_selection_requires_request_project_and_atlas_identity() {
        let request = serde_json::json!({"kind":"creo", "request_id":"r1", "project_id":"p1",
            "action":{"type":"select", "atlas_id":"atl_known"}});
        assert!(
            super::IpcMessage::parse(&request.to_string()).is_some(),
            "Creo連携を受け付ける"
        );
        for key in ["request_id", "project_id"] {
            let mut invalid = request.clone();
            invalid.as_object_mut().unwrap().remove(key);
            assert!(super::IpcMessage::parse(&invalid.to_string()).is_none());
        }
        let mut invalid = request;
        invalid["action"]
            .as_object_mut()
            .unwrap()
            .remove("atlas_id");
        assert!(super::IpcMessage::parse(&invalid.to_string()).is_none());
    }

    #[test]
    fn accepts_new_conversation_bound_to_project_and_current_key() {
        let result = serde_json::from_value::<super::EchoesCommand>(serde_json::json!({
            "type":"new_conversation", "project_id":"p", "conversation_key":"legacy", "request_id":"r"
        }));
        assert!(
            result.is_ok(),
            "新しい会話の操作をIPCで受け付ける: {result:?}"
        );
    }
}

#[cfg(test)]
mod costing_command_contract {
    use super::*;
    #[test]
    fn accepts_read_only_costing_preview_command() {
        assert!(serde_json::from_value::<PaneCommand>(serde_json::json!({"type":"costing_preview","project_id":"p","request_id":"r","session_id":"s","correction":null})).is_ok());
    }
}
#[cfg(test)]
mod review_contract_tests {
    use super::*;
    #[test]
    fn review_read_and_export_keep_explicit_session_and_version_identity() {
        let read = serde_json::json!({"type":"review_read","project_id":"p","session_id":"s","request_id":"r","query":{"kind":"current"}});
        assert!(serde_json::from_value::<PaneCommand>(read).is_ok());
        let export = serde_json::json!({"type":"review_export","project_id":"p","session_id":"s","request_id":"r","version_id":"01900000-0000-7000-8000-000000000001"});
        assert!(serde_json::from_value::<PaneCommand>(export).is_ok());
    }
}
