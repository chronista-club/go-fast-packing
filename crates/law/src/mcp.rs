//! `gfp-law --mcp-stdio` — 日本法令コーパス（`houritsu`）の PageIndex 階層ツリー探索 stdio MCP。
//!
//! 5 つの tool:
//! - `law_browse`: 分野（`category`）や題名・略称（`"建基法"`, `"施行令"`, `"建設業法"` 等）から法令カタログを検索
//! - `law_structure`: 指定した `law_id` の PageIndex 階層ツリー（章・節・条の見出しと `node_id`、行範囲）を取得
//! - `law_content`: 指定した `law_id` と `node_ids` または `articles`（`"第2条"`, `"21"` 等）の正確な条文本文・`revision_id`・未施行改正（`upcoming`）差分を取得
//! - `law_search`: 条番号が分からないときにキーワードで条文を高速検索し、該当する `node_id` と抜粋スニペットを取得
//! - `law_sync`: ローカルの `houritsu` コーパス（`main` & `upcoming`）の同期状態を確認、または GitHub から取得・更新

use std::path::PathBuf;
use std::sync::Arc;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::IntoCallToolResult;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolResponse, CallToolResult, ContentBlock, ServerCapabilities, ServerConfig,
};
use rmcp::{ServerHandler, schemars, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use crate::corpus::LawCorpus;
use crate::frontmatter::parse_frontmatter;
use crate::tree::{build_tree, extract_nodes, filter_tree};

/// tool の返答（JSON 文字列 1 本）。
#[derive(Debug, serde::Serialize)]
#[serde(untagged)]
pub enum ToolReply {
    Success(String),
    Failure(String),
}

impl ToolReply {
    pub fn is_success(&self) -> bool {
        matches!(self, Self::Success(_))
    }
    fn ok(v: serde_json::Value) -> Self {
        Self::Success(v.to_string())
    }
    fn message(msg: impl Into<String>) -> Self {
        Self::Failure(json!({ "error": msg.into() }).to_string())
    }
}

impl std::ops::Deref for ToolReply {
    type Target = str;
    fn deref(&self) -> &str {
        match self {
            Self::Success(t) | Self::Failure(t) => t,
        }
    }
}

impl IntoCallToolResult for ToolReply {
    fn into_call_tool_result(self) -> Result<CallToolResponse, rmcp::ErrorData> {
        Ok(match self {
            Self::Success(t) => CallToolResult::success(vec![ContentBlock::text(t)]).into(),
            Self::Failure(t) => CallToolResult::error(vec![ContentBlock::text(t)]).into(),
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BrowseArgs {
    /// 分野フィルタ（例: `"建築・住宅"`, `"消防"`, `"労働"`）。省略時は全分野。
    pub category: Option<String>,
    /// 法令名・略称・法令番号・ID の部分一致クエリ（例: `"建築基準法"`, `"建基法"`, `"施行令"`, `"建設業法"`）。
    pub query: Option<String>,
    /// true のとき、未施行改正（`upcoming`）がある法令だけに絞る（既定 false）。
    pub only_upcoming: Option<bool>,
    /// 返す最大件数（既定 50、最大 200）。
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct StructureArgs {
    /// e-Gov 法令ID（例: `"325AC0000000201"` = 建築基準法、`"325CO0000000338"` = 建築基準法施行令）。`law_browse` で調べる。
    pub law_id: String,
    /// 特定の章・節（例: `"0001"`）の配下だけを掘り下げるときに指定する親 `node_id`。省略時は法令全体のルートから返す。
    pub parent_node_id: Option<String>,
    /// 返すツリーの最大深さ（例: `2` なら章・節まで。省略時は条まで全階層）。長大な政令でまず章・節だけ見たいときに使う。
    pub max_depth: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ContentArgs {
    /// e-Gov 法令ID（例: `"325AC0000000201"`）。
    pub law_id: String,
    /// `law_structure` または `law_search` で得た `node_id` のリスト（例: `["0002", "0003"]`）。
    pub node_ids: Option<Vec<String>>,
    /// 条番号のリスト（例: `["第2条", "第28条"]` または `["2", "21", "7-2"]`、附則は `"附則第1条"`）。`node_ids` と併用可。
    pub articles: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SearchArgs {
    /// 条文本文から探すキーワード（例: `"延焼のおそれのある部分"`, `"天井の高さ"`, `"採光"`）。
    pub query: String,
    /// 分野フィルタ（例: `"建築・住宅"`）。
    pub category: Option<String>,
    /// 検索対象の `law_id` を限定する場合に指定（例: `["325AC0000000201", "325CO0000000338"]`）。省略時はコーパス全体。
    pub law_ids: Option<Vec<String>>,
    /// 返す最大法令数（既定 10、最大 50）。
    pub max_laws: Option<usize>,
    /// 1 法令あたり返す最大ヒット数（既定 5、最大 20）。
    pub max_hits_per_law: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SyncArgs {
    /// `"status"`（既定: 現在のローカル同期状態を確認するだけ）または `"sync"`（GitHub `Kohei-Wada/houritsu` から `main` と `upcoming` を shallow clone / fetch 更新する）。
    pub action: Option<String>,
}

#[derive(Clone)]
pub struct LawMcp {
    corpus: Arc<LawCorpus>,
    #[allow(dead_code)]
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl LawMcp {
    pub fn new(root_dir: PathBuf) -> Self {
        Self {
            corpus: Arc::new(LawCorpus::new(root_dir)),
            tool_router: Self::tool_router(),
        }
    }

    pub fn from_env() -> Self {
        Self {
            corpus: Arc::new(LawCorpus::from_env()),
            tool_router: Self::tool_router(),
        }
    }

    #[tool(
        description = "日本の法令カタログを分野（category: \"建築・住宅\" 等）や題名・略称（\"建基法\", \"施行令\", \"建設業法\" 等）で検索し、law_id・revision_id・e-Gov URL・未施行改正（upcoming）の有無を一覧する。"
    )]
    pub fn law_browse(&self, Parameters(args): Parameters<BrowseArgs>) -> ToolReply {
        let entries = self.corpus.browse(
            args.category.as_deref(),
            args.query.as_deref(),
            args.only_upcoming.unwrap_or(false),
            args.limit.unwrap_or(50),
        );
        let status = self.corpus.status();
        ToolReply::ok(json!({
            "count": entries.len(),
            "corpus_status": status,
            "laws": entries,
        }))
    }

    #[tool(
        description = "PageIndex 階層ツリー取得: 指定した law_id の章・節・条（見出し付き）の階層目次ツリー（node_id・article・行範囲）を返す。条文本文を読む前にこれで構造を把握し、必要な node_id や条番号を特定する。"
    )]
    pub fn law_structure(&self, Parameters(args): Parameters<StructureArgs>) -> ToolReply {
        let (main_md, upcoming_md, origin) = match self.corpus.load_law_markdown(&args.law_id) {
            Ok(v) => v,
            Err(e) => return ToolReply::message(e),
        };
        let meta = match parse_frontmatter(&main_md) {
            Ok(m) => m,
            Err(e) => return ToolReply::message(e),
        };
        let up_meta = upcoming_md
            .as_deref()
            .and_then(|u| parse_frontmatter(u).ok());
        let has_upcoming = up_meta
            .as_ref()
            .is_some_and(|u| u.revision_id != meta.revision_id);
        let full_tree = build_tree(&main_md);
        let filtered = filter_tree(&full_tree, args.parent_node_id.as_deref(), args.max_depth);

        ToolReply::ok(json!({
            "law_id": meta.law_id,
            "law_num": meta.law_num,
            "title": meta.title,
            "abbrev": meta.abbrev,
            "category": meta.category,
            "revision_id": meta.revision_id,
            "source": meta.source,
            "origin": origin,
            "has_upcoming_amendment": has_upcoming,
            "upcoming_revision_id": up_meta.as_ref().filter(|_| has_upcoming).map(|u| &u.revision_id),
            "upcoming_amendment": up_meta.filter(|_| has_upcoming).and_then(|u| u.amendment),
            "structure": filtered,
        }))
    }

    #[tool(
        description = "PageIndex 条文抽出: 指定した law_id と node_ids（例: [\"0002\"]）または articles（例: [\"第2条\", \"第28条\"]）の正確な条文本文・revision_id・e-Gov URL を返す。未施行の改正（upcoming）がある場合は条単位の変更有無と改正後条文も返す。根拠に記録するときは必ず返却された revision_id を添えること。"
    )]
    pub fn law_content(&self, Parameters(args): Parameters<ContentArgs>) -> ToolReply {
        let node_ids = args.node_ids.unwrap_or_default();
        let articles = args.articles.unwrap_or_default();
        if node_ids.is_empty() && articles.is_empty() {
            return ToolReply::message(
                "node_ids または articles の少なくとも一方を指定してください",
            );
        }
        let (main_md, upcoming_md, origin) = match self.corpus.load_law_markdown(&args.law_id) {
            Ok(v) => v,
            Err(e) => return ToolReply::message(e),
        };
        let meta = match parse_frontmatter(&main_md) {
            Ok(m) => m,
            Err(e) => return ToolReply::message(e),
        };
        let nodes = extract_nodes(&main_md, &node_ids, &articles, upcoming_md.as_deref());
        ToolReply::ok(json!({
            "law_id": meta.law_id,
            "law_num": meta.law_num,
            "title": meta.title,
            "abbrev": meta.abbrev,
            "revision_id": meta.revision_id,
            "source": meta.source,
            "origin": origin,
            "nodes": nodes,
        }))
    }

    #[tool(
        description = "条番号が分からないときにキーワードで条文本文を高速検索し、マッチした条の PageIndex node_id・見出し・抜粋スニペットを返す。見つけた node_id または article を law_content に渡して条文全文を読むこと。"
    )]
    pub fn law_search(&self, Parameters(args): Parameters<SearchArgs>) -> ToolReply {
        if args.query.trim().is_empty() {
            return ToolReply::message("query が空です");
        }
        let results = self.corpus.search(
            &args.query,
            args.category.as_deref(),
            &args.law_ids.unwrap_or_default(),
            args.max_laws.unwrap_or(10),
            args.max_hits_per_law.unwrap_or(5),
        );
        ToolReply::ok(json!({
            "query": args.query,
            "count": results.len(),
            "results": results,
        }))
    }

    #[tool(
        description = "ローカルの日本法令コーパス（Kohei-Wada/houritsu の main 現行施行版・upcoming 未施行改正版）の同期状態を確認（action=\"status\"）、または GitHub から取得・更新（action=\"sync\"）する。"
    )]
    pub fn law_sync(&self, Parameters(args): Parameters<SyncArgs>) -> ToolReply {
        let action = args.action.as_deref().unwrap_or("status").trim();
        match action {
            "status" => ToolReply::ok(json!({
                "status": self.corpus.status(),
            })),
            "sync" => match self.corpus.sync_from_remote(None) {
                Ok(st) => ToolReply::ok(json!({
                    "synced": true,
                    "status": st,
                })),
                Err(e) => ToolReply::message(e),
            },
            other => ToolReply::message(format!(
                "action は \"status\" または \"sync\" を指定してください（指定値: {other:?}）"
            )),
        }
    }
}

pub const INSTRUCTIONS: &str = r#"gfp-law — 日本の法令（houritsu コーパス）を PageIndex 階層ツリー（Vectorless Reasoning RAG）で探索し、正確な条文・revision_id・未施行改正（upcoming）を引く MCP。

使い方（PageIndex 2段階探索）:
1. 法令を探す: `law_browse(category="建築・住宅")` や `law_browse(query="建築基準法")` で対象の `law_id`（例: 建築基準法 = `325AC0000000201`、建築基準法施行令 = `325CO0000000338`、建設業法 = `324AC0000000100`）と `revision_id` を確認する。
2. 目次ツリーを見る: `law_structure(law_id="325AC0000000201")`（長大な政令は `max_depth=2` で章・節を先に見てから `parent_node_id` で掘る）で章・節・条の階層ツリーと `node_id` を確認する。条番号が分からないときは `law_search(query="延焼のおそれのある部分")` で該当する条の `node_id` を逆引きする。
3. 条文全文と未施行改正を読む: `law_content(law_id="325AC0000000201", articles=["第2条", "第28条"])`（または `node_ids=["0003"]`）で条文全文と `upcoming_diff`（未施行改正がある場合の変更内容と施行予定日）を読む。
4. 根拠の記録規律: 図面レビュー・CAD の確認事項・積算の前提条件や明細メモ（`note`）に法規根拠を書くときは、記憶で条文を要約せず、必ず `law_content` が返した条番号・`revision_id`（`<法令ID>_<施行日>_<改正法令ID>`）・`source`（e-Gov URL）を添えること（git の commit SHA は使わない）。
5. フルコーパス同期: 初回状態でも主要コア法令（建基法・施行令・建設業法）は内蔵シード（`origin: "embedded_seed"`）で即座に引ける。全 9,000 法令や政省令・告示・最新 `upcoming` が必要なときは `law_sync(action="sync")` を呼ぶと `~/.gfp/houritsu` に shallow 同期される。
"#;

#[tool_handler]
impl ServerHandler for LawMcp {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::default();
        info.capabilities = ServerCapabilities::builder().enable_tools().build();
        let mut server_impl = rmcp::model::Implementation::default();
        server_impl.name = "gfp-law".into();
        server_impl.version = env!("CARGO_PKG_VERSION").into();
        info.server_info = server_impl;
        info.instructions = Some(INSTRUCTIONS.into());
        info
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmcp::ServiceExt as _;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    #[tokio::test]
    async fn survives_stateless_server_discover_probe_from_agy() {
        let dir = tempfile::tempdir().unwrap();
        let service = LawMcp::new(dir.path().to_path_buf());
        let (client_io, server_io) = tokio::io::duplex(16 * 1024);
        let server_task = tokio::spawn(async move { service.serve(server_io).await });

        let (read_half, mut write_half) = tokio::io::split(client_io);
        let mut lines = BufReader::new(read_half).lines();

        // agy が initialize 前に送る server/discover probe に対し、EOF クラッシュせず JSON-RPC 応答を返すこと
        write_half
            .write_all(
                b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"server/discover\",\"params\":{}}\n",
            )
            .await
            .unwrap();
        write_half.flush().await.unwrap();

        let resp_line = lines
            .next_line()
            .await
            .unwrap()
            .expect("server/discover に対して JSON-RPC 1 行が返る");
        let resp: serde_json::Value = serde_json::from_str(&resp_line).unwrap();
        assert_eq!(resp["id"], 1);
        assert!(
            resp.get("result").is_some() || resp.get("error").is_some(),
            "unexpected response: {resp}"
        );

        drop(write_half);
        drop(lines);
        let _ = server_task.await;
    }
}
