//! WebView ↔ Native の IPC 契約（JSON envelope）および PKCE ユーティリティ。

pub mod pkce;
pub mod store {
    /// OS 資格情報ストア（Creo OAuth 等）および app support dir の共通サービス識別子。
    pub const SERVICE: &str = "works.gfp.app";
}

use serde::Deserialize;

use crate::echoes::PermissionDecision;

/// WebView → Rust の IPC メッセージ (JSON envelope)。
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum IpcMessage {
    /// WebView のタイトルバーから native ウインドウを操作する。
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
    /// console bridge: SPA の console 出力を tracing へ転送する。
    Console {
        level: String,
        host: String,
        msg: String,
    },
    /// Echoes 会話コマンド (ChatWindow → engine)。D4 で cmd 形式へ拡張。
    Echoes {
        cmd: EchoesCommand,
    },
    /// Box 案件フォルダ一覧の読取。
    Box {
        request_id: String,
    },
    CaseOpen {
        #[serde(flatten)]
        request: crate::case_setup::OpenRequest,
    },
    DriveSettings {
        request_id: String,
        action: crate::drive_settings::Action,
    },
    /// 平面図の GPU の表示域（design 42）。使えるかの問い合わせと、図を描く・やめるの指示。
    #[serde(rename = "plan_gpu")]
    PlanGpu {
        cmd: crate::plan_gpu::Command,
    },
    Creo {
        request_id: String,
        project_id: String,
        action: crate::creo::Action,
    },
    BoxOpen {
        request_id: String,
        folder_id: String,
    },
    BoxReveal {
        item_id: String,
    },
    BoxBrowse {
        request_id: String,
        folder_id: String,
    },
    /// 外部リンクをシステムブラウザで開く (C2 markdown のリンク経由)。
    ///
    /// WebView 内で `<a href>` の遷移を許すと、単一 HTML を焼き込んでいる gfp-app では
    /// **戻る手段が無く復帰不能になる**（2026-08-28 実機で発生 → アプリ強制終了）。
    /// そのため JS 側で遷移を preventDefault し、本 kind で native に委譲する。
    /// 許可するのは http/https のみ（file:// 等は受領セット判定ができる S2 以降に検討）。
    Open {
        url: String,
    },
    /// 画面 state（`docs/PANE-MECHANISM.md` §4、S2）: PhaseStrip の操作 / チャットの開閉 / 左右切替で
    /// GUI が送る。native が project 単位で永続化する（SSOT）。**echo back はしない**（無限 loop 防止。
    /// 復元は attach 時の `gfp:pane-state` だけ）。
    Pane {
        cmd: PaneCommand,
    },
}

/// ウインドウ操作は許可したコマンドだけを受け付ける。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowCommand {
    Drag,
}

/// 画面 state のコマンド（`{kind:"pane"}`）。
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
    /// S3: 図面ページの描画要求（積算 Screen の図面側）。`file` は案件フォルダからの相対パス（台帳の
    /// `files[].path` / セッションの `documents[].source_path`）、`page` は 1 始まり。native は案件
    /// フォルダに閉じ込めて解き（`sources::resolve::resolve_in_case`）、pdftoppm で描いた PNG を
    /// `gfp:page` で**必ず 1 回**返す（失敗も `error` 付きで返す）。
    RenderPage {
        project_id: String,
        #[serde(default)]
        request_id: Option<String>,
        file: String,
        page: usize,
        /// 省略時は cad-pdf の既定（150）。
        #[serde(default)]
        dpi: Option<u32>,
    },
    /// 図面文書を画面のコマンドで直す（design 39 単位 3c）。プレビューは書かない。`document` は `GFP/<名前>.gfp`。
    PlanPreview {
        project_id: String,
        request_id: String,
        document: String,
        command: cad_plan::edit::Command,
    },
    /// プレビューしたコマンドを書く。文書が `base_version`（プレビューを作ったときの版）のままのときだけ。
    PlanAdopt {
        project_id: String,
        request_id: String,
        document: String,
        base_version: String,
        command: cad_plan::edit::Command,
    },
    /// 一つ前の版へ戻す。文書が `expected_version`（画面が見ている版）のままのときだけ。
    PlanUndo {
        project_id: String,
        request_id: String,
        document: String,
        expected_version: String,
    },
    /// 一つ先の版へ進める（取り消した版をやり直す）。
    PlanRedo {
        project_id: String,
        request_id: String,
        document: String,
        expected_version: String,
    },
    /// 手書き図面・実測メモ（画像または PDF）を案件フォルダへ連番等で保存し、資料台帳を再スキャンする。
    ImportSketch {
        project_id: String,
        request_id: String,
        target_path: String,
        data_base64: String,
    },
}

#[cfg(test)]
mod estimate_workspace_contract_tests {
    // 設計記録: 案を明示した読取と、閲覧位置の保存契約。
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

    /// design 39: CAD の閲覧中 STEP も案件別の画面設定として往復する（成果の完了状態ではない）。
    #[test]
    fn pane_round_trip_preserves_cad_step() {
        let raw = serde_json::json!({"last_screen":"cad", "companion_open":true,
            "companion_side":"right", "cad_step":"elevation"});
        let pane: crate::echoes::store::PaneState = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(serde_json::to_value(pane).unwrap(), raw);
    }
}

/// Echoes コマンド種別（ChatWindow → engine）。
///
/// Project 軸（`docs/ECHOES-PROJECTS.md`）で主キーは **project_id（uuid）**。cwd（path）は
/// identity から降り、app support dir の `projects/<uuid>/` に置く（GUI は知らない）。
/// L2 で `<案件フォルダ>/GFP/` へ移る（`docs/PROJECT-LAYOUT.md` §4.1）。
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
    /// 既存プロジェクトに attach（過去会話 replay）。engine spawn はせず disk read のみ（lazy 維持）。
    /// engine はプロジェクトの不変属性なので attach では指定しない（create 時に確定済み）。
    Attach {
        project_id: String,
    },
    /// プロンプト投入（1 ターン開始）。初回は engine を lazy spawn する。
    Submit {
        text: String,
        #[serde(default)]
        project_id: Option<String>,
        #[serde(default)]
        images: Vec<serde_json::Value>,
    },
    /// プロジェクト一覧を要求（sidebar）。現在の active_project_id と store から
    /// sessions event を発火させるだけ。
    List,
    /// プロジェクトを store（+ pool）から削除する。pool 常駐 host があれば stop で撤収し、
    /// `projects/<uuid>/` ごと消す。**削除後にどこへ attach するかは native は関知しない**
    /// （GUI が判断して attach を送る。SPEC §4.2 の責務分離）。
    Remove {
        project_id: String,
    },
    /// 新規プロジェクトを作る → attach する（`docs/PROJECT-LAYOUT.md` §3.1）。
    ///
    /// `case_dir` = 案件フォルダ。指定されると `<案件>/GFP/project.json` が作られ、cwd も
    /// そこになる（§4.1）。**未指定は「見つからない」状態のレコードになる**ため、UI は
    /// フォルダ選択を先に踏ませる（picker は L2b）。`name` は表示名、`engine` は不変属性。
    CreateProject {
        name: String,
        #[serde(default)]
        engine: Option<String>,
        #[serde(default)]
        case_dir: Option<String>,
    },
    /// プロジェクトの表示名を変更する（cad-core Project.name。identity は不変）。
    Rename {
        project_id: String,
        name: String,
    },
    /// 案件フォルダを紐付ける（`docs/PROJECT-LAYOUT.md` §4.2）。フォルダ選択ダイアログを開き、
    /// 選んだパスを `case_dir` に据える。**旧 `AddDataDir` の後継** — `--add-dir` への投影では
    /// なく、案件そのものの錨である（1 プロジェクトに 1 つ）。picker は main thread 必須
    /// （macOS NSOpenPanel）なので main event loop へ委譲する（`UserEvent::PickFolder`）。
    SetCaseDir {
        project_id: String,
    },
    /// **プロジェクト作成前**に案件フォルダを選ぶ（`docs/PROJECT-SOURCES.md` §3.1 の 1 段目）。
    ///
    /// `SetCaseDir` と違い project_id を取らない — まだプロジェクトが無い。選んだパスと
    /// フォルダ名（名前欄の placeholder 用）を `gfp:case-dir-picked` で GUI に返し、GUI が
    /// `CreateProject.case_dir` に載せて送り返す。picker は main thread 必須なので委譲する。
    PickCaseDir,
    /// 資料台帳を今すぐ作り直す（`docs/PROJECT-SOURCES.md` §3.2、R2）。
    ///
    /// スキャンは attach 時に**自動**で走るので、これは「今見に行って」の手動トリガに過ぎない
    /// （これを叩かないと資料が入らない、という設計にはしない = §2.0）。結果は差分の有無に
    /// かかわらず `gfp:sources` で返す。
    Rescan {
        project_id: String,
    },
    /// 受領スナップショットの受領日 / 発行元 / 表示名を**人が確定する**（R3、
    /// `docs/PROJECT-SOURCES.md` §3.2 / §5-5）。GFP は mtime から推定して `assumed` で置き、
    /// 人が触ると `confirmed` になる。patch のキーが無ければ触らない、空文字は消す
    /// （[`crate::sources::Snapshot::apply_patch`]）。結果は `gfp:sources` で返す。
    UpdateSnapshot {
        project_id: String,
        snapshot_id: String,
        #[serde(default)]
        patch: crate::sources::SnapshotPatch,
    },
    /// active な会話の使用モデルを変更する（D5c）。`model` は CLI alias（`opus` /
    /// `fable` / `sonnet` / `haiku`）。**`model = None` は明示選択のクリア**（= default に
    /// 戻す）。適用は**次メッセージから** — 実行中ターンは殺さない。永続もするので
    /// 再起動後に復元される（`ProjectStore::set_model`）。
    SetModel {
        #[serde(default)]
        model: Option<String>,
    },
    /// ローカル MCP バイナリの解決状態を問い合わせる（`gfp:echoes-mcp-auth` で返る）。
    McpStatus,
    /// 旧ログイン要求（互換 no-op: 現在のローカル MCP 解決状態を返す）。
    McpLogin,
    /// 旧ログアウト要求（互換 no-op: 現在のローカル MCP 解決状態を返す）。
    McpLogout,
    /// 実務利用に関する免責確認をアプリサポート領域に永続化する（macOS null origin 対応）。
    AcceptDisclaimer,
    /// 承認カードの判断を engine へ返す（C3）。
    ///
    /// `decision` の形（`behavior` tag）:
    /// - `{"behavior":"allow"}` — 1 回だけ許可
    /// - `{"behavior":"allow","updated_permissions":[…]}` — 以後も許可（提案をそのまま渡す）
    /// - `{"behavior":"deny","message":"…"}` — 拒否（message は Agent への説明）
    ///
    /// ⚠️ engine はこの応答まで turn を止めている。GUI はカードを必ず終端させること。
    RespondPermission {
        request_id: String,
        decision: PermissionDecision,
    },
    RespondCodex {
        project_id: String,
        request_id: String,
        response: crate::echoes::codex_interactions::Response,
    },
    /// 承認モードを変更する（C3、claude 専用）。**実行中の engine に即反映**
    /// （プロセス再起動なし）し、プロジェクトへ永続する。model 切替（host 差し替え）とは違う経路。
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
    /// Gemini (`agy`) の設定面（モデル・思考の深さ・進め方）を問い合わせる（design 44）。
    AgyConfig {
        project_id: String,
        #[serde(default)]
        request_id: Option<String>,
    },
    /// Gemini (`agy`) の設定項目 1 軸を切り替える（design 44）。
    SetAgyConfig {
        project_id: String,
        config_id: String,
        value: String,
        #[serde(default)]
        request_id: Option<String>,
    },
    /// Gemini (`agy`) の実行中ターンを中断する（design 44）。
    StopTurn {
        project_id: String,
        #[serde(default)]
        request_id: Option<String>,
    },
}

impl IpcMessage {
    /// IPC 文字列を envelope としてパースする。旧来の非 JSON 文字列は `None`。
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

    // 設計記録: 外観は案件・Agent の設定と独立した保存入口を持つ。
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
        // 「この会話では許可」（MCP ツール承認の session 記憶）は受け付ける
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
    fn parses_box_case_open_request() {
        assert!(
            IpcMessage::parse(r#"{"kind":"boxopen","request_id":"open-1","folder_id":"100002"}"#)
                .is_some()
        );
        assert!(IpcMessage::parse(r#"{"kind":"boxopen","request_id":"open-1"}"#).is_none());
    }

    // 設計記録: ツールの操作は案件と要求に紐づく。
    #[test]
    fn parses_project_workflow_request() {
        let request = r#"{"kind":"pane","cmd":{"type":"workflow","project_id":"p1","request_id":"r1","action":{"type":"load"}}}"#;
        assert!(IpcMessage::parse(request).is_some());
        assert!(IpcMessage::parse(&request.replace("\"project_id\":\"p1\",", "")).is_none());
        assert!(IpcMessage::parse(&request.replace("\"request_id\":\"r1\",", "")).is_none());
    }

    #[test]
    fn parses_box_folder_request() {
        assert!(IpcMessage::parse(r#"{"kind":"box","request_id":"collections-1"}"#).is_some());
        assert!(IpcMessage::parse(r#"{"kind":"box"}"#).is_none());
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

    /// C3: 承認コマンドが GUI の送信形（apps/desktop/ui の `send()`）から解ける。
    ///
    /// ここが食い違うと承認応答が native に届かず、engine は応答待ちで止まったまま
    /// 会話が無言で固まる — 最も壊れやすく、壊れたときに最も分かりにくい接合部。
    #[test]
    fn parses_permission_commands() {
        // 1 回だけ許可。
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

        // 「この会話では許可」— GUI が destination を session に寄せた提案を運ぶ。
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

        // 拒否 — message は Agent への説明としてそのまま運ばれる。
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

        // モード切替（値は CC の内部値そのまま）。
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

        // attach は project_id を必須で運ぶ（engine は指定しない — create 時に確定済み）。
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
        // list は sessions event を要求するだけ（引数なし）。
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
        // remove は削除対象 project_id を必須で運ぶ。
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
    fn parses_echoes_create_project() {
        // engine 省略（claude 既定）。
        let create = IpcMessage::parse(
            r#"{"kind":"echoes","cmd":{"type":"create_project","name":"サンプル施設"}}"#,
        )
        .expect("should parse create_project");
        match create {
            IpcMessage::Echoes {
                cmd: EchoesCommand::CreateProject { name, engine, .. },
            } => {
                assert_eq!(name, "サンプル施設");
                assert_eq!(engine, None);
            }
            _ => panic!("expected echoes create_project"),
        }

        // engine 付き（不変属性 codex）。
        let create_codex = IpcMessage::parse(
            r#"{"kind":"echoes","cmd":{"type":"create_project","name":"p","engine":"codex"}}"#,
        )
        .expect("should parse create_project engine");
        match create_codex {
            IpcMessage::Echoes {
                cmd: EchoesCommand::CreateProject { engine, .. },
            } => assert_eq!(engine.as_deref(), Some("codex")),
            _ => panic!("expected echoes create_project engine"),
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

        // pick_case_dir（project_id を取らない = 作成前に呼ぶ、PROJECT-SOURCES §3.1）。
        let pick = IpcMessage::parse(r#"{"kind":"echoes","cmd":{"type":"pick_case_dir"}}"#)
            .expect("should parse pick_case_dir");
        assert!(matches!(
            pick,
            IpcMessage::Echoes {
                cmd: EchoesCommand::PickCaseDir
            }
        ));

        // create_project に case_dir を載せる（GUI が picker の結果を送り返す形）。
        let create = IpcMessage::parse(
            r#"{"kind":"echoes","cmd":{"type":"create_project","name":"第4工場","case_dir":"/Users/x/Box/案件"}}"#,
        )
        .expect("should parse create_project with case_dir");
        match create {
            IpcMessage::Echoes {
                cmd: EchoesCommand::CreateProject { case_dir, .. },
            } => assert_eq!(case_dir.as_deref(), Some("/Users/x/Box/案件")),
            _ => panic!("expected echoes create_project"),
        }
    }

    #[test]
    fn parses_echoes_rescan() {
        // R2: 資料台帳の手動再スキャン（project_id 必須）。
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

    /// S2: `{kind:"pane"}` の screen_changed。companion_side 省略は right。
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
        // 追従中は screen が null で来る（チャットの開閉だけ記録。pin にはならない）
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

    /// design 39 単位 3c: 図面文書を画面のコマンドで直す 4 つの依頼。コマンドは cad-plan の JSON の形のまま通す。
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
        // 版や文書の無い依頼は受けない（どの版に当てるかを黙って決めない）。
        assert!(
            IpcMessage::parse(r#"{"kind":"pane","cmd":{"type":"plan_adopt","project_id":"0198","request_id":"r2","document":"GFP/plan.gfp","command":{"op":"move_point","floor":"1F","name":"P1","x":1,"y":2}}}"#)
                .is_none()
        );
    }

    /// S3: `{kind:"pane"}` の render_page。dpi は省略可。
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
        // R3: 受領日 / 発行元の確定。patch は部分（無いキーは触らない）。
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
        // patch 省略も通る（何も触らない）
        assert!(
            IpcMessage::parse(
                r#"{"kind":"echoes","cmd":{"type":"update_snapshot","project_id":"0198","snapshot_id":"snp"}}"#
            )
            .is_some()
        );
    }

    #[test]
    fn parses_echoes_set_model() {
        // model 明示: alias 文字列を運ぶ。
        let set =
            IpcMessage::parse(r#"{"kind":"echoes","cmd":{"type":"set_model","model":"fable"}}"#)
                .expect("should parse set_model");
        match set {
            IpcMessage::Echoes {
                cmd: EchoesCommand::SetModel { model },
            } => assert_eq!(model.as_deref(), Some("fable")),
            _ => panic!("expected echoes set_model"),
        }

        // model 省略 = 明示選択のクリア（None）。
        let clear = IpcMessage::parse(r#"{"kind":"echoes","cmd":{"type":"set_model"}}"#)
            .expect("should parse set_model clear");
        match clear {
            IpcMessage::Echoes {
                cmd: EchoesCommand::SetModel { model },
            } => assert_eq!(model, None),
            _ => panic!("expected echoes set_model clear"),
        }

        // model:null も同じく None として扱う。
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
