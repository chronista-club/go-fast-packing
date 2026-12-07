//! app-server の逆方向要求。台帳（受理・許可可否・応答の形）は共有 `agent-chat-host`、
//! ここは GFP の表示への射影と、GFP 固有の会話設定（フルアクセスの自動許可）だけを持つ。
use serde_json::{Map, Value, json};

use agent_chat_host::codex_interactions::{
    self as shared, Decision, Interaction, InteractionKind, Notice,
};

use super::codex_permissions::CodexPermission;

pub use agent_chat_protocol::codex_requests::{Question, QuestionOption, Request, Response};

/// GFP 自身が注入する積算 MCP（`mcp_local::inject` のサーバー名）。
const GFP_MCP_SERVER: &str = "gfp-estimate";
/// GFP 自身が注入する図面 MCP（`mcp_local::PLAN_SERVER_NAME`、design 16）。
const GFP_PLAN_MCP_SERVER: &str = super::mcp_local::PLAN_SERVER_NAME;
/// 回答 1 件の上限（入力欄の maxlength と同じ）。
const MAX_ANSWER_BYTES: usize = 16384;

#[derive(Default)]
pub struct Interactions(shared::Interactions);

impl Interactions {
    pub fn snapshot(&self) -> Vec<Request> {
        self.0.snapshot().iter().map(project).collect()
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn observe(&mut self, method: &str, p: &Value) {
        self.0.observe(method, p);
    }
    pub fn receive(
        &mut self,
        id: Value,
        method: &str,
        p: &Value,
        thread: &str,
        turn: Option<&str>,
    ) -> anyhow::Result<String> {
        self.0
            .receive(&id, method, p, Some(thread), turn)
            .map_err(anyhow::Error::msg)
    }

    /// フルアクセスの turn なら、GFP 自身の積算 MCP のツール承認をカードを出さずに許可する応答を返す。
    ///
    /// Codex は `approvalPolicy=never` でも MCP ツールの承認を別に求める（2026-09-17 の記録で確認）。
    /// 会話の権限表示と実際の挙動を揃えるため、ここで人の代わりに許可する。個人設定の MCP サーバー・
    /// 未対応フォーム・それ以外の要求は対象外（カードで人に聞く）。
    pub fn auto_accept(&self, id: &str, mode: CodexPermission) -> Option<Value> {
        (mode == CodexPermission::FullAccess)
            .then(|| {
                self.0
                    .auto_accept(id, &[GFP_MCP_SERVER, GFP_PLAN_MCP_SERVER])
            })
            .flatten()
    }

    /// actor が書き込み→finish まで直列化する。検証エラーでは要求を消さない。
    pub fn response(&self, id: &str, response: &Response) -> anyhow::Result<Value> {
        let view = self
            .0
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("要求は解決済み、または別の会話のものです"))?;
        let decision = match response {
            Response::Answer { answers } => {
                anyhow::ensure!(
                    view.kind == InteractionKind::Question,
                    "質問への回答ではありません"
                );
                let mut out = Map::new();
                for (id, a) in answers {
                    anyhow::ensure!(
                        a.len() == 1 && !a[0].trim().is_empty() && a[0].len() <= MAX_ANSWER_BYTES,
                        "回答が空、または長すぎます"
                    );
                    out.insert(id.clone(), json!(a[0]));
                }
                Decision::Allow {
                    answers: Some(Value::Object(out)),
                }
            }
            // GFP の UI は一般の MCP フォームを描けないので、許可は受けない（拒否・中断だけ）。
            Response::Allow | Response::AllowSession
                if view.kind == InteractionKind::McpElicitation =>
            {
                anyhow::bail!("この要求は許可できません")
            }
            Response::Allow if view.kind == InteractionKind::Question => {
                anyhow::bail!("この要求は許可できません")
            }
            Response::Allow => Decision::Allow { answers: None },
            Response::AllowSession => Decision::AllowSession,
            Response::Deny => Decision::Deny,
            Response::Cancel => Decision::Cancel,
        };
        self.0.response(id, &decision).map_err(anyhow::Error::msg)
    }
    pub fn finish(&mut self, id: &str) {
        self.0.finish_response(id);
    }
    /// command/file の cancel は Codex 自身が turn を中断する。
    pub fn needs_interrupt(&self, id: &str) -> bool {
        self.0.needs_interrupt(id)
    }
}

/// 共有台帳の要求を GFP のカード（`codex_requests` の語彙）へ写す。
fn project(view: &Interaction) -> Request {
    // 一般の MCP フォームは GFP では未対応のツール承認カードとして見せる。
    let (kind, title) = match view.kind {
        InteractionKind::Question => ("question", "Codex からの質問"),
        InteractionKind::Command | InteractionKind::Network => ("command", "コマンド実行の確認"),
        InteractionKind::FileChange => ("file_change", "ファイル変更の確認"),
        InteractionKind::Permissions => ("permissions", "追加権限の確認（このターンのみ）"),
        InteractionKind::McpApproval | InteractionKind::McpElicitation => {
            ("mcp_approval", "MCP ツール実行の確認")
        }
    };
    let detail = if view.kind == InteractionKind::Question {
        Value::Null
    } else {
        let mut detail = Map::new();
        for (key, label) in [
            ("command", "コマンド"),
            ("cwd", "作業フォルダ"),
            ("reason", "理由"),
            ("environmentId", "実行環境"),
            ("networkApprovalContext", "接続先"),
            ("grantRoot", "書き込み許可先"),
            ("permissions", "追加権限"),
            ("additionalPermissions", "追加権限"),
            ("serverName", "サーバー"),
            ("message", "確認内容"),
            ("tool_title", "ツール"),
            ("tool_description", "説明"),
            ("tool_params", "引数"),
            ("changes", "changes"),
        ] {
            if let Some(value) = view.detail.get(key) {
                detail.insert(label.into(), value.clone());
            }
        }
        let notice = match (&view.notice, view.kind) {
            (_, InteractionKind::McpElicitation) => {
                Some("このMCPフォームは未対応です。拒否または中断してください。")
            }
            (Some(Notice::MissingChanges), _) => Some("変更内容を取得できないため許可できません。"),
            (Some(Notice::MissingTarget), _) => Some("承認対象を取得できないため許可できません。"),
            (Some(Notice::InvalidPermissions(_)), _) => {
                Some("この権限要求の形式には未対応です。拒否してください。")
            }
            (Some(Notice::UnsupportedMcp(_)), _) | (None, _) => None,
        };
        if let Some(notice) = notice {
            detail.insert("表示".into(), json!(notice));
        }
        Value::Object(detail)
    };
    let questions = if view.kind == InteractionKind::Question {
        view.questions
            .iter()
            .map(|q| Question {
                id: q.id.clone(),
                header: q.header.clone(),
                question: q.question.clone(),
                is_secret: q.is_secret,
                is_other: q.is_other,
                options: (!q.options.is_empty()).then(|| q.options.clone()),
            })
            .collect()
    } else {
        Vec::new()
    };
    Request {
        request_id: view.request_id.clone(),
        kind: kind.into(),
        title: title.into(),
        detail,
        questions,
        can_accept: view.can_accept && view.kind != InteractionKind::McpElicitation,
        can_remember: view.can_remember,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn mcp_request(server: &str, persist: Value) -> Value {
        json!({"threadId":"thread","turnId":"turn","serverName":server,
            "mode":"form","message":"Allow GetSession?",
            "requestedSchema":{"type":"object","properties":{}},
            "_meta":{"codex_approval_kind":"mcp_tool_call","persist":persist,"tool_params":{"session_id":"s"}}})
    }

    /// Codex が「この会話中は記憶」を選べると示した要求だけ、会話中の許可を返せる（2026-09-29）。
    /// 「always」は個人の Codex 設定へ書かれうるので使わない（08-codex-permissions の方針）。
    #[test]
    fn mcp_approval_can_be_remembered_for_the_session() {
        let mut i = Interactions::default();
        let id = i
            .receive(
                json!(42),
                "mcpServer/elicitation/request",
                &mcp_request("gfp-estimate", json!(["session", "always"])),
                "thread",
                Some("turn"),
            )
            .unwrap();
        let view = &i.snapshot()[0];
        assert_eq!(view.request_id, id);
        assert!(view.can_remember);
        assert_eq!(
            i.response(&id, &Response::AllowSession).unwrap(),
            json!({"id":42,"result":{"action":"accept","_meta":{"persist":"session"}}})
        );

        // Codex が session を示さない要求では記憶できない
        let mut j = Interactions::default();
        let id = j
            .receive(
                json!(7),
                "mcpServer/elicitation/request",
                &mcp_request("gfp-estimate", json!(["always"])),
                "thread",
                Some("turn"),
            )
            .unwrap();
        assert!(!j.snapshot()[0].can_remember);
        assert!(j.response(&id, &Response::AllowSession).is_err());
    }

    /// フルアクセスの turn では、GFP 自身の積算 MCP のツール承認だけを自動で許可する。
    /// 個人設定の MCP サーバー・標準の turn・未対応フォームは従来どおりカードで人に聞く。
    #[test]
    fn full_access_auto_accepts_only_gfp_estimate_tool_calls() {
        let accept = json!({"id":1,"result":{"action":"accept"}});
        let mut i = Interactions::default();
        let id = i
            .receive(
                json!(1),
                "mcpServer/elicitation/request",
                &mcp_request("gfp-estimate", json!(["session"])),
                "thread",
                Some("turn"),
            )
            .unwrap();
        assert_eq!(
            i.auto_accept(&id, CodexPermission::FullAccess),
            Some(accept)
        );
        for mode in [
            CodexPermission::Ask,
            CodexPermission::Standard,
            CodexPermission::AutoReview,
        ] {
            assert_eq!(i.auto_accept(&id, mode), None, "{mode:?}");
        }

        let mut personal = Interactions::default();
        let id = personal
            .receive(
                json!(2),
                "mcpServer/elicitation/request",
                &mcp_request("personal", json!(["session"])),
                "thread",
                Some("turn"),
            )
            .unwrap();
        assert_eq!(personal.auto_accept(&id, CodexPermission::FullAccess), None);

        let mut form = mcp_request("gfp-estimate", json!(["session"]));
        form["requestedSchema"]["properties"] = json!({"password":{"type":"string"}});
        let mut f = Interactions::default();
        let id = f
            .receive(
                json!(3),
                "mcpServer/elicitation/request",
                &form,
                "thread",
                Some("turn"),
            )
            .unwrap();
        assert_eq!(f.auto_accept(&id, CodexPermission::FullAccess), None);

        let mut c = Interactions::default();
        let id = c
            .receive(
                json!(4),
                "item/commandExecution/requestApproval",
                &json!({"threadId":"thread","turnId":"turn","command":"ls"}),
                "thread",
                Some("turn"),
            )
            .unwrap();
        assert_eq!(c.auto_accept(&id, CodexPermission::FullAccess), None);
    }
    #[test]
    fn mcp_tool_approval_is_visible_and_never_remembered() {
        let mut i = Interactions::default();
        let p = json!({"threadId":"thread","turnId":"turn","serverName":"gfp-estimate",
            "mode":"form","message":"Allow ListSessions?",
            "requestedSchema":{"type":"object","properties":{}},
            "_meta":{"codex_approval_kind":"mcp_tool_call","persist":["session","always"],"tool_params":{"session_id":"s"}}});
        i.receive(
            json!(42),
            "mcpServer/elicitation/request",
            &p,
            "thread",
            Some("turn"),
        )
        .unwrap();
        let view = &i.snapshot()[0];
        assert_eq!(view.kind, "mcp_approval");
        assert_eq!(view.detail["サーバー"], "gfp-estimate");
        assert_eq!(view.detail["引数"], p["_meta"]["tool_params"]);
        assert!(view.can_accept);
        for (response, action) in [
            (Response::Allow, "accept"),
            (Response::Deny, "decline"),
            (Response::Cancel, "cancel"),
        ] {
            assert_eq!(
                i.response(&view.request_id, &response).unwrap(),
                json!({"id":42,"result":{"action":action}})
            );
        }
        assert!(i.needs_interrupt(&view.request_id));
        let mut form = p.clone();
        form["requestedSchema"]["properties"] = json!({"password":{"type":"string"}});
        i.receive(
            json!(43),
            "mcpServer/elicitation/request",
            &form,
            "thread",
            Some("turn"),
        )
        .unwrap();
        let unsupported = i
            .snapshot()
            .into_iter()
            .find(|v| v.request_id != view.request_id)
            .unwrap();
        assert!(!unsupported.can_accept);
        assert!(
            i.response(&unsupported.request_id, &Response::Allow)
                .is_err()
        );
        assert_eq!(
            i.response(&unsupported.request_id, &Response::Deny)
                .unwrap()["result"]["action"],
            "decline"
        );
    }
    fn command() -> Value {
        json!({"threadId":"thread","turnId":"turn","itemId":"i","command":"cat ../図面.txt","cwd":"/案件/GFP"})
    }
    #[test]
    fn responses_preserve_native_id_and_expire() {
        let mut a = Interactions::default();
        let mut b = Interactions::default();
        for (i, id) in [&mut a, &mut b].into_iter().zip([json!(7), json!("7")]) {
            i.receive(
                id,
                "item/commandExecution/requestApproval",
                &command(),
                "thread",
                Some("turn"),
            )
            .unwrap();
        }
        let id = a.snapshot()[0].request_id.clone();
        assert!(b.response(&id, &Response::Allow).is_err());
        assert_eq!(
            a.response(&id, &Response::Allow).unwrap(),
            json!({"id":7,"result":{"decision":"accept"}})
        );
        a.finish(&id);
        assert!(a.response(&id, &Response::Allow).is_err());
        let id = b.snapshot()[0].request_id.clone();
        assert_eq!(b.response(&id, &Response::Deny).unwrap()["id"], "7");
        b.observe("serverRequest/resolved", &json!({"requestId":"7"}));
        assert!(b.snapshot().is_empty());
    }
    #[test]
    fn questions_validate_answers_and_turn_identity() {
        let mut i = Interactions::default();
        let p = json!({"threadId":"thread","turnId":"turn","itemId":"q","questions":[{"id":"choice","header":"対象","question":"どちら？","options":null}]});
        assert!(
            i.receive(
                json!(1),
                "item/tool/requestUserInput",
                &p,
                "other",
                Some("turn")
            )
            .is_err()
        );
        i.receive(
            json!(1),
            "item/tool/requestUserInput",
            &p,
            "thread",
            Some("turn"),
        )
        .unwrap();
        let id = i.snapshot()[0].request_id.clone();
        assert!(i.response(&id, &Response::Allow).is_err());
        assert!(
            i.response(
                &id,
                &Response::Answer {
                    answers: BTreeMap::new()
                }
            )
            .is_err()
        );
        let answers = BTreeMap::from([("choice".into(), vec!["平面図".into()])]);
        assert_eq!(
            i.response(&id, &Response::Answer { answers }).unwrap()["result"],
            json!({"answers":{"choice":{"answers":["平面図"]}}})
        );
        i.observe("turn/completed", &json!({"turn":{"id":"turn"}}));
        assert!(i.snapshot().is_empty());
    }
    #[test]
    fn file_approval_requires_displayable_changes() {
        let mut i = Interactions::default();
        let p = command();
        i.receive(
            json!(1),
            "item/fileChange/requestApproval",
            &p,
            "thread",
            Some("turn"),
        )
        .unwrap();
        assert!(!i.snapshot()[0].can_accept);
        i.observe("item/started",&json!({"turnId":"turn","item":{"id":"i","type":"fileChange","changes":[{"path":"/案件/GFP/a","diff":"+a"}]}}));
        i.receive(
            json!(2),
            "item/fileChange/requestApproval",
            &p,
            "thread",
            Some("turn"),
        )
        .unwrap();
        assert!(
            i.snapshot()
                .iter()
                .any(|r| r.can_accept && r.detail["changes"][0]["diff"] == "+a")
        );
    }

    #[test]
    fn permissions_grant_only_the_requested_profile_for_one_turn() {
        let mut i = Interactions::default();
        let mut p = command();
        p["permissions"] = json!({"network":{"enabled":true},"fileSystem":{"read":["/資料"]}});
        i.receive(
            json!(1),
            "item/permissions/requestApproval",
            &p,
            "thread",
            Some("turn"),
        )
        .unwrap();
        let id = i.snapshot()[0].request_id.clone();
        assert_eq!(
            i.response(&id, &Response::Allow).unwrap()["result"],
            json!({"permissions":p["permissions"],"scope":"turn"})
        );
        assert_eq!(
            i.response(&id, &Response::Deny).unwrap()["result"],
            json!({"permissions":{},"scope":"turn"})
        );
        assert!(i.needs_interrupt(&id));
        assert!(
            i.receive(
                json!(1),
                "item/permissions/requestApproval",
                &p,
                "thread",
                Some("turn")
            )
            .is_err()
        );
        i.clear();
        assert!(i.response(&id, &Response::Allow).is_err());
    }
}
