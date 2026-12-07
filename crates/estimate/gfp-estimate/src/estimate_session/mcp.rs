//! MCP (Model Context Protocol) — ローカル stdio MCP サーバ実装
//!
//! `gfp-app` 内蔵チャットおよび Claude Code / Claude Desktop / Codex CLI から
//! ローカル stdio 経由で積算セッション・図面集 PDF 読取・確認事項・CSV 納品を扱う。
//! エラーは自己修正できる文面と MCP の `isError=true` を揃えて返す。

#[cfg(test)]
mod confirmation_tests;
#[cfg(test)]
mod reconciliation_tests;
#[cfg(test)]
mod reference_tests;
mod reply;
use reply::ToolReply;

use base64::Engine as _;
use chrono::Utc;
use rmcp::handler::server::router::prompt::PromptRouter;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolResult, ContentBlock, PromptMessage, Role, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{
    RoleServer, ServerHandler, prompt, prompt_handler, prompt_router, schemars, tool, tool_handler,
    tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use super::EventSender;
use super::model::{
    BuildingAttrs, BuildingView, ItemSource, SessionDocument, SessionItem, SourceRegion,
    bundled_extract, session_to_csv, session_view,
};
use super::store::EstimateSessionStore;
use crate::estimate::{BuildingUse, StructureType};

/// MCP initialize 応答で全クライアントに配られる積算士の要点。
/// フルの誘導 (ワークフロー・厳守事項) は prompts で配布する。
const INSTRUCTIONS: &str = "GFP 積算セッション (建築見積) の読み書き。\
ワークフロー: ListSessions → GetSession → GetExtract (数量根拠) → AddItem/UpdateItem。\
独立積算後の人見積・答えキーとの比較には ExtractReferenceTable / RenderReferenceRegion を使う。\
GFP/reference/ の比較用 PDF は AddDocument / CreateSession の入力にせず、数量・単価の校正にも使わない。\
session.reconciliationは図面・範囲・明細の出典付き照合記録。読取はUpdateSessionのpatch.reconciliationへ保存する。空欄を別途にしない。図面の実体だけで計上せず、担当範囲を確認する。\
GetSession の session.flags には決定論クロスチェック (坪単価レンジ・幾何導出との乖離・\
面積整合・工事区分・標準工事種別の未計上・資料カバレッジ) の検出が入る — \
severity=critical/warn は必ずユーザーに指摘し、数量・単価の確認や UpdateItem での補正を\
提案すること。check=category_checklist (info) は工種の計上・包含を確認する案内。\
未計上の指摘には 1 件ずつ計上 or 対象外の裁定を残すこと。住宅の硝子は建具への包含を人に確認し、\
含まれる場合は建具明細の note に根拠を残し、含まれない場合は別途計上する。建具があるだけで確認済みにしない。\
check=use_preset (info) は用途別プリセット「その用途なら必ず問う明細」(工場のクレーン・動力・高天井照明など) の\
指摘。check=ancillary (info) は「本体は計上したが付帯・役物が無い」の指摘 (鉄骨の胴縁・柱脚・検査費、\
折板の役物など。実案件では鉄骨の付帯が 59% を占めた) — どちらも図面の実体・範囲・対応明細を確認して計上し、対象外なら理由を\
note に。check=unit_price (warn) は単価が実勢レンジ (実績の 0.6〜1.8 倍、小ロットは上限 2.5 倍) を外れた行 — \
出典は 1 案件なのでレンジ外 = 誤りとは限らないが、根拠を note に残すこと。session.building の用途・構造が推定 (*_inferred) で違っていれば UpdateSession で直す。\
check=quantity_confirmation は住宅の未確定な一式行で確認する数量を名指しする。\
field=items.<item_id>.quantity の行について、図面・内訳と工事範囲を照合する。\
一式の範囲と数量根拠を確認できたら note/sources と quantity_confidence=confirmed を記録し、単価の確度は別に保つ。\
概算の了承だけで数量を確定にはせず、未確認事項を添えて計算・CSV出力を続けてよい。\
check=confidence は未確定明細の件数・金額比率 — 図面で裏が取れた行は\
UpdateItem で quantity_confidence=confirmed にする。単価は price_basis に出典・版と独立した確度を保存する (CSV 末尾に要確定リストが出る)。suggest_confidence は降格の提案で\
あり、採否は人が決める。AddItem/UpdateItem の note には単価の出典・相場感の根拠を必ず書く。\
GetSession の pin_behind=true かつ pdf_changed=true は新しい受領図 (改訂図) が届いている合図 — \
ユーザーに伝え、改訂図を AddDocument(pdf_path) で束ねると pin が最新へ進む (pdf_changed=false なら\
図面以外の変化で pin はそのままでよい)。納品 (ローカル) は ExportCsv — 案件フォルダの GFP/ に\
見積_YYYYMMDD.csv を書き納品台帳に記録する。要確定リストの行数 (pending_confirmations) を先に伝えること。";

/// pin を進めなかったときの LLM 向け案内 (CreateSession / AddDocument の応答 `hint`)。
const PIN_STALE_HINT: &str = "束ねた PDF が資料台帳 (GFP/sources.kdl) の最新の受領スナップショットに載っていません (受領後に再スキャンされていない)。pin (snapshot_id) は進めていません — ユーザーに資料 Screen の再スキャンを促してください (再スキャン後、次に案件フォルダの PDF を束ねたときに pin が進みます)";

/// pin が台帳の最新より古く、**図面 PDF が変わっている**ときの LLM 向け案内 (GetSession の応答 `hint`、L-4 = R4)。
const PIN_BEHIND_HINT: &str = "セッションの pin (snapshot_id) より新しい受領スナップショットが資料台帳 (GFP/sources.kdl) にあり、図面 PDF が増減 / 差し替えされています = 改訂図など新しい受領図が届いています。ユーザーに『新しい受領図があります (latest_snapshot の受領日 / 表示名)』と伝え、差分 (新しい図面 / 差し替え / 図番重複) は資料 Screen で確認できること、新しい / 差し替えられた図面を AddDocument(pdf_path) で束ねると pin が最新へ進み『新しい受領図による』積算になることを案内してください。束ねる前に明細を勝手に変えないこと。既に束ねた PDF を再度 AddDocument しないこと (資料が二重になる)";

/// pin は古いが**図面 PDF は同じ**ときの案内 (内訳書など図面以外の増減 / 目次の読み直しで台帳だけ進んだ)。
const PIN_BEHIND_NO_PDF_HINT: &str = "セッションの pin (snapshot_id) より新しい受領スナップショットが資料台帳にありますが、図面 PDF の集合は pin 時と同じです (内訳書など図面以外の増減か、目次の読み直し)。改訂図は届いていないので pin はそのままで問題ありません — 束ね直しは不要です。必要ならユーザーに資料 Screen で変化を確認してもらってください";

/// `GetSession` に足す pin の現在地 (L-4 = R4)。`pin_behind` / `pinned` は常に、`latest_snapshot` /
/// `pdf_changed` / `hint` は古いときだけ (最新なら余計なキーで LLM を迷わせない)。hint は
/// `pdf_changed` で分ける — 事実 (pin が最新でない) と行動 (改訂図を束ねる) を混ぜない。
fn pin_status_fields(
    status: &super::case_sources::PinStatus,
) -> serde_json::Map<String, serde_json::Value> {
    let behind = status.behind();
    let mut m = serde_json::Map::new();
    m.insert("pin_behind".into(), json!(behind));
    m.insert(
        "pinned".into(),
        status
            .pinned
            .as_ref()
            .map(|s| s.to_pinned_json())
            .unwrap_or(serde_json::Value::Null),
    );
    if behind {
        let pdf_changed = status.pdf_changed();
        m.insert("latest_snapshot".into(), status.latest.to_pinned_json());
        m.insert("pdf_changed".into(), json!(pdf_changed));
        m.insert(
            "hint".into(),
            json!(if pdf_changed {
                PIN_BEHIND_HINT
            } else {
                PIN_BEHIND_NO_PDF_HINT
            }),
        );
    }
    m
}

#[derive(Clone)]
pub struct EstimateMcp {
    // #[tool_handler]/#[prompt_handler] マクロが参照する (直接 read されないため dead_code 抑制)
    #[allow(dead_code)]
    tool_router: ToolRouter<Self>,
    #[allow(dead_code)]
    prompt_router: PromptRouter<Self>,
    store: Arc<EstimateSessionStore>,
    events: EventSender,
    /// アップ原本 (一次資料) の保存先 (content-addressed `{sha256}.pdf`、originals.rs)。
    /// RenderRegion tool が SessionDocument.sha256 から PDF パスを解決するために使う。
    docs_dir: std::path::PathBuf,
    /// ローカル (stdio) モードか。true のとき CreateSession がローカルパスの図面を
    /// 直接読める (Desktop-first 試用導線)。HTTP (リモート) では必ず false —
    /// パスは利用者ではなくサーバのファイルシステムを指してしまうため。
    local_fs: bool,
    /// 案件フォルダの台帳 (L-3 = R3)。gfp-app が `GFP_CASE_DIR` で注入したときだけ Some。
    /// 案件フォルダ内の PDF は複製せず台帳参照 (`source_path` + sha256)、セッションは最新の
    /// 受領スナップショットに pin される。REST / Desktop 未紐付けは None (従来どおり原本コピー)。
    case: Option<super::case_sources::CaseSources>,
    /// 納品台帳 (L-5)。`ExportCsv` が納品物の sha256 / 置き場 / revision / pin を追記する。
    /// ローカルは `<案件>/GFP/estimate/deliveries.jsonl` (sessions.kdl の隣)、HTTP は REST と同じ台帳。
    /// None なら記録しない (納品自体は落とさない、REST と同じ判断)。
    delivery: Option<crate::delivery::DeliveryLedger>,
}

impl EstimateMcp {
    fn reference_case_dir(&self) -> anyhow::Result<std::path::PathBuf> {
        anyhow::ensure!(
            self.local_fs,
            "参照 PDF の読取はローカル (stdio) モード専用です"
        );
        self.case
            .as_ref()
            .map(|case| case.case_dir().to_path_buf())
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "案件フォルダが未接続です。案件を開いてから参照 PDF を読んでください"
                )
            })
    }

    pub fn new(
        store: Arc<EstimateSessionStore>,
        events: EventSender,
        docs_dir: std::path::PathBuf,
        local_fs: bool,
        case: Option<super::case_sources::CaseSources>,
        delivery: Option<crate::delivery::DeliveryLedger>,
    ) -> Self {
        Self {
            tool_router: Self::tool_router(),
            prompt_router: Self::prompt_router(),
            store,
            events,
            docs_dir,
            local_fs,
            case,
            delivery,
        }
    }

    /// 変更成功時に SessionChanged を流す
    fn broadcast(&self, session_id: &str, revision: u64) {
        let _ = self
            .events
            .send(json!({"session_id": session_id, "revision": revision}));
    }
}

// --- 入力スキーマ (説明は KDL gfp-estimate.kdl と揃える) ---

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SessionIdInput {
    /// 積算セッション ID (ListSessions で確認)
    pub session_id: String,
}

/// `ExportCsv` (L-5、ローカル専用) の入力。
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ExportCsvInput {
    /// 積算セッション ID (ListSessions で確認)
    pub session_id: String,
    /// 出力先ディレクトリ (省略時は案件フォルダの GFP/)。gfp-app 以外 = 案件フォルダが注入されていない
    /// (Claude Desktop) ときは必須。`~/` 可
    #[serde(default)]
    pub out_dir: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CreateSessionInput {
    /// 図面 PDF のローカルパス配列 (空なら空案件)
    pub pdf_paths: Vec<String>,
    /// 案件名 (省略時は主図面名から推論)
    pub project_name: Option<String>,
    /// 建物用途 (省略時は案件名から推定)
    #[serde(default)]
    pub use_type: Option<BuildingUse>,
    /// 構造種別 (省略時は案件名から推定)
    #[serde(default)]
    pub structure: Option<StructureType>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeleteSessionInput {
    /// 積算セッション ID (ListSessions で確認)
    pub session_id: String,
    /// true で実際に削除する。**省略 (false) なら消さずに中身だけ返す** —
    /// 何が消えるか (案件名・明細数・合計・資料・納品履歴) を見てからユーザーに確認する
    #[serde(default)]
    pub confirm: bool,
    /// confirm=true のときの安全装置。**confirm 省略で見たときの revision** を渡すと、
    /// その間にセッションが変わっていた場合 (別プロセスの AddItem 等) は削除せずエラーにする。
    /// 省略すると無条件に削除する
    #[serde(default)]
    pub expected_revision: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeleteDocumentInput {
    /// 積算セッション ID (ListSessions で確認)
    pub session_id: String,
    /// 資料 ID (GetSession の documents[].id)
    pub doc_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdateSessionInput {
    /// 積算セッション ID (ListSessions で確認)
    pub session_id: String,
    /// 変更するキーの JSON object。許可キー: project_name / use_type / structure / reconciliation ({action: add|update|delete, expected_revision, ...})
    // UpdateItem / UpdateDocument と同じく Map 型でスキーマ上も object を強制する。検証は
    // store::apply_session_patch が正
    pub patch: std::collections::HashMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordConfirmationInput {
    /// GetConfirmationsのtarget/currentをtarget/expectedへ写し、operation_id(UUID)、intent={kind,reason,data}を指定。
    pub request: std::collections::HashMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordPremiseInput {
    /// GetPremisesのtarget/currentをtarget/expectedへ写し、operation_id(UUID)、intent={kind,reason,data}を指定。
    pub request: std::collections::HashMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordStrategyInput {
    /// GetStrategyのtarget/currentをtarget/expectedへ写し、操作IDとintentを指定。
    pub request: std::collections::HashMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordQuantityCalculationInput {
    /// GetQuantityCalculationsのtarget/currentをtarget/expectedへ写し、操作IDとintentを指定。
    pub request: std::collections::HashMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewReviewInput {
    pub session_id: String,
    pub input: gfp_estimate_core::session::review_version::ReviewInput,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewVersionInput {
    pub session_id: String,
    pub version_id: String,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreVersionInput {
    pub session_id: String,
    pub source: gfp_estimate_core::session::review_version::SavedSource,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordReviewInput {
    pub request: std::collections::HashMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordCostingInput {
    /// GetCostingまたはPreviewCostingのtarget/currentと、明示的なcosting操作を指定。
    pub request: std::collections::HashMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewCostingInput {
    pub session_id: String,
    pub correction: Option<std::collections::HashMap<String, serde_json::Value>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddItemInput {
    pub session_id: String,
    pub category: String,
    pub name: String,
    #[serde(default)]
    pub spec: String,
    pub quantity: f64,
    pub unit: String,
    pub unit_price: i64,
    #[serde(default)]
    pub base_price: Option<i64>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub confidence: super::model::ItemConfidence,
    #[serde(default)]
    pub quantity_confidence: Option<super::model::ItemConfidence>,
    /// 採用単価の根拠 `{kind: default|historical|supplier|manual, confidence: confirmed|assumed|placeholder, source, version, region?, quoted_on?, spec?, scope?}`
    #[serde(default)]
    #[schemars(with = "Option<std::collections::HashMap<String, serde_json::Value>>")]
    pub price_basis: Option<super::model::PriceBasis>,
    /// 出典配列 `[{document_id, page, drawing_no?, region?: {x0, y0, x1, y1}, note?}]` (`source_ref` をそのまま指定可)
    #[serde(default)]
    #[schemars(with = "Vec<std::collections::HashMap<String, serde_json::Value>>")]
    pub sources: Vec<super::model::SourceRef>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdateItemInput {
    /// 積算セッション ID
    pub session_id: String,
    /// 明細行 ID (GetSession で確認)
    pub item_id: String,
    /// 変更するキーの JSON object。許可キー: name, spec, category, quantity, unit, unit_price, base_price, note, confidence, quantity_confidence, price_basis, sources
    // serde_json::Value だと生成スキーマに "type": "object" が付かず、クライアントに
    // よっては patch を JSON 文字列化して送ってくる (store 側で as_object() に失敗)。
    // Map 型にしてスキーマ上も object を強制する。キー・値の検証は store::apply_patch が正。
    pub patch: std::collections::HashMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeleteItemInput {
    /// 積算セッション ID (ListSessions で確認)
    pub session_id: String,
    /// 明細行 ID (GetSession で確認)
    pub item_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RenderRegionInput {
    /// 積算セッション ID (ListSessions で確認)
    pub session_id: String,
    /// 資料 ID (GetExtract / GetSession の documents[].id)
    pub doc_id: String,
    /// ページ番号 (1 始まり)
    pub page: u32,
    /// 切り出し左端 (ページ比率 0.0–1.0・左上原点)。x0/y0/x1/y1 が 4 つ揃うと切り出し、欠けると全ページ
    #[serde(default, deserialize_with = "de_opt_f64_lenient")]
    #[schemars(with = "Option<f64>")]
    pub x0: Option<f64>,
    /// 切り出し上端 (ページ比率 0.0–1.0・左上原点)
    #[serde(default, deserialize_with = "de_opt_f64_lenient")]
    #[schemars(with = "Option<f64>")]
    pub y0: Option<f64>,
    /// 切り出し右端 (ページ比率 0.0–1.0・左上原点)
    #[serde(default, deserialize_with = "de_opt_f64_lenient")]
    #[schemars(with = "Option<f64>")]
    pub x1: Option<f64>,
    /// 切り出し下端 (ページ比率 0.0–1.0・左上原点)
    #[serde(default, deserialize_with = "de_opt_f64_lenient")]
    #[schemars(with = "Option<f64>")]
    pub y1: Option<f64>,
    /// 解像度 dpi (省略時 150、72–300 に clamp)。目視確認は 150、細部は 300
    #[serde(default)]
    pub dpi: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ExtractTableInput {
    /// 積算セッション ID (ListSessions で確認)
    pub session_id: String,
    /// 資料 ID (GetExtract / GetSession の documents[].id)
    pub doc_id: String,
    /// ページ番号 (1 始まり)
    pub page: u32,
    /// 切り出し左端 (ページ比率 0.0–1.0・左上原点)。x0/y0/x1/y1 が 4 つ揃うと領域指定、欠けると全ページ
    #[serde(default, deserialize_with = "de_opt_f64_lenient")]
    #[schemars(with = "Option<f64>")]
    pub x0: Option<f64>,
    /// 切り出し上端 (ページ比率 0.0–1.0・左上原点)
    #[serde(default, deserialize_with = "de_opt_f64_lenient")]
    #[schemars(with = "Option<f64>")]
    pub y0: Option<f64>,
    /// 切り出し右端 (ページ比率 0.0–1.0・左上原点)
    #[serde(default, deserialize_with = "de_opt_f64_lenient")]
    #[schemars(with = "Option<f64>")]
    pub x1: Option<f64>,
    /// 切り出し下端 (ページ比率 0.0–1.0・左上原点)
    #[serde(default, deserialize_with = "de_opt_f64_lenient")]
    #[schemars(with = "Option<f64>")]
    pub y1: Option<f64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReferencePdfInput {
    /// 案件内 GFP/reference/ 配下の PDF 相対パス (例: GFP/reference/123/見積書.pdf)。絶対パス・symlink は不可
    pub reference_path: String,
    /// ページ番号 (1–2147483647。PDF に存在するページを指定)
    pub page: u32,
    /// 前の読取応答にある reference.sha256。指定時は同じ PDF の版だけを読む
    #[serde(default)]
    pub expected_sha256: Option<String>,
    /// 左端 (ページ比率 0–1・左上原点)。領域は 4 座標すべて指定、またはすべて省略
    #[serde(default, deserialize_with = "de_opt_f64_lenient")]
    #[schemars(with = "Option<f64>")]
    pub x0: Option<f64>,
    /// 上端 (ページ比率 0–1)
    #[serde(default, deserialize_with = "de_opt_f64_lenient")]
    #[schemars(with = "Option<f64>")]
    pub y0: Option<f64>,
    /// 右端 (ページ比率 0–1、左端より大きい値)
    #[serde(default, deserialize_with = "de_opt_f64_lenient")]
    #[schemars(with = "Option<f64>")]
    pub x1: Option<f64>,
    /// 下端 (ページ比率 0–1、上端より大きい値)
    #[serde(default, deserialize_with = "de_opt_f64_lenient")]
    #[schemars(with = "Option<f64>")]
    pub y1: Option<f64>,
}

impl ReferencePdfInput {
    fn region(&self) -> anyhow::Result<Option<cad_pdf::Region>> {
        // Poppler は signed int のページ引数を使う。範囲外は別ページに化け得る。
        anyhow::ensure!(
            (1..=i32::MAX as u32).contains(&self.page),
            "ページ番号は 1–{} を指定してください",
            i32::MAX
        );
        match (self.x0, self.y0, self.x1, self.y1) {
            (None, None, None, None) => Ok(None),
            (Some(x0), Some(y0), Some(x1), Some(y1))
                if [x0, y0, x1, y1]
                    .iter()
                    .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
                    && x0 < x1
                    && y0 < y1 =>
            {
                Ok(Some(cad_pdf::Region { x0, y0, x1, y1 }))
            }
            _ => anyhow::bail!(
                "ページ領域は 0–1 の x0/y0/x1/y1 をすべて指定し、左 < 右・上 < 下にしてください"
            ),
        }
    }

    fn metadata(&self, sha256: &str, region: Option<(f64, f64, f64, f64)>) -> serde_json::Value {
        json!({
            "path": self.reference_path,
            "sha256": sha256,
            "page": self.page,
            "region": region.and_then(|(x0,y0,x1,y1)| SourceRegion::normalized(x0,y0,x1,y1)),
            "comparison_only": true,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RenderReferenceRegionInput {
    #[serde(flatten)]
    pub reference: ReferencePdfInput,
    /// 解像度 dpi (省略時 150、72–300 に clamp)
    #[serde(default)]
    pub dpi: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct IndexSheetsInput {
    /// 積算セッション ID (ListSessions で確認)
    pub session_id: String,
    /// 資料 ID (GetExtract / GetSession の documents[].id)
    pub doc_id: String,
    /// 走査開始ページ (1 始まり、省略時は 1)
    #[serde(default)]
    pub start_page: Option<u32>,
    /// 走査終了ページ (1 始まり、省略時は最終ページ)
    #[serde(default)]
    pub end_page: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdateDocumentInput {
    /// 積算セッション ID (ListSessions で確認)
    pub session_id: String,
    /// 資料 ID (GetExtract / GetSession の documents[].id)
    pub doc_id: String,
    /// 補正する数値フィールドだけ入れる JSON object。許可キー: floor_area_m2, width_mm, depth_mm, height_mm
    // UpdateItem と同じく Map 型でスキーマ上も object を強制する (一部クライアントが patch を
    // JSON 文字列化して送る問題の回避)。キー・値の検証は store::apply_document_patch が正。
    pub patch: std::collections::HashMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddDocumentInput {
    /// 積算セッション ID (ListSessions で確認)
    pub session_id: String,
    /// ファイル名 (例: "内訳書.pdf")。pdf_path 指定時は省略可 (パスの末尾から採る)
    #[serde(default)]
    pub filename: String,
    /// PDF の中身を base64 で。小さい資料 (内訳書など、目安 10MB まで) の inline 経路。
    /// pdf_path とどちらか一方を指定する
    #[serde(default)]
    pub pdf_base64: Option<String>,
    /// 手元の PDF パス (ローカル stdio モード専用、`~/` 可)。base64 不要で
    /// 大きい図面集も束ねられる (I7、MCP-FEEDBACK-2026-08-30)。リモートではエラー
    #[serde(default)]
    pub pdf_path: Option<String>,
}

/// JSON を text content として返す (失敗は LLM が読める文字列に畳む)。
/// 1行 JSON — SSE フレームが複数 data 行に割れず、レスポンスも小さい。
/// f64 引数を number / string の両対応で受ける (B1 対策、MCP-FEEDBACK-2026-08-30)。
/// クライアントによっては `1.0` のような「小数部ゼロの浮動小数点リテラル」が
/// 文字列 `"1.0"` として届くため、素の `Option<f64>` だと deserialize が必ず失敗する。
/// スキーマ上は number のまま (schemars with = "Option<f64>") で、受信側だけ寛容にする。
fn de_opt_f64_lenient<'de, D>(d: D) -> Result<Option<f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Raw {
        Num(f64),
        Str(String),
    }
    match Option::<Raw>::deserialize(d)? {
        None => Ok(None),
        Some(Raw::Num(n)) => Ok(Some(n)),
        Some(Raw::Str(s)) => s
            .trim()
            .parse::<f64>()
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

/// `~/` 始まりのパスを HOME で展開する (CreateSession の入力向け。それ以外はそのまま)
fn expand_home(p: &str) -> std::path::PathBuf {
    if let Some(rest) = p.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return std::path::PathBuf::from(home).join(rest);
        }
    }
    std::path::PathBuf::from(p)
}

/// 納品物の名前を確保する (L-5)。名前は [`crate::delivery::deliverable_filename`] で `exists` に
/// 訊きながら決め (`見積_YYYYMMDD.csv`、同日 2 回目は枝番)、`create_new` で**上書きしない**。
/// `exists` が嘘をついた (判定と作成の間に他プロセスが同名を作った race / dangling symlink は
/// `exists()` が false でも作れない) ときは `AlreadyExists` になるので、その名前を除外して取り直す
/// (同じ名前を再選択して空回りしない、レビュー指摘)。
fn reserve_deliverable(
    out_dir: &std::path::Path,
    stamp: &str,
    exists: impl Fn(&str) -> bool,
) -> std::io::Result<(std::fs::File, std::path::PathBuf)> {
    let mut tried = std::collections::HashSet::new();
    for _ in 0..100 {
        let name = crate::delivery::deliverable_filename(stamp, |n| tried.contains(n) || exists(n));
        let path = out_dir.join(&name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(f) => return Ok((f, path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                tried.insert(name);
            }
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other(
        "納品ファイル名を確保できません (枝番が尽きた)",
    ))
}

/// 納品物を `out_dir` に書く (L-5)。`out_dir` は作って canonicalize (台帳の相対パスを案件フォルダの
/// canonical 形と揃える)。途中で失敗したら (ENOSPC / 同期ドライブの I/O エラー) 納品名の残骸を
/// 残さない — 人が Finder で見ると納品済みに見え、次回の枝番も占有し続けるため (レビュー指摘)。
fn write_deliverable(
    out_dir: &std::path::Path,
    stamp: &str,
    bytes: &[u8],
) -> std::io::Result<std::path::PathBuf> {
    use std::io::Write as _;
    std::fs::create_dir_all(out_dir)?;
    let out_dir = out_dir.canonicalize()?;
    // 存在判定は symlink 自体を見る (`exists()` は辿った先を見るので dangling symlink を見落とす)
    let (mut f, path) = reserve_deliverable(&out_dir, stamp, |n| {
        out_dir.join(n).symlink_metadata().is_ok()
    })?;
    if let Err(e) = f.write_all(bytes).and_then(|()| f.sync_all()) {
        drop(f);
        let _ = std::fs::remove_file(&path);
        return Err(e);
    }
    Ok(path)
}

/// 案件の GFP を fd 相対で開く。リンクの置換を canonicalize の検査と open の間に挟ませない。
fn write_case_deliverable(
    case: &super::case_sources::CaseSources,
    stamp: &str,
    bytes: &[u8],
) -> std::io::Result<std::path::PathBuf> {
    use std::io::Write as _;
    let mut tried = std::collections::HashSet::new();
    for _ in 0..100 {
        let name = crate::delivery::deliverable_filename(stamp, |name| tried.contains(name));
        let relative = std::path::Path::new("GFP").join(&name);
        match crate::file_boundary::create_new(case.case_dir(), &relative) {
            Ok(mut file) => {
                let path = case.case_dir().join(&relative);
                if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                    drop(file);
                    let _ = crate::file_boundary::remove_file(case.case_dir(), &relative);
                    return Err(error);
                }
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                tried.insert(name);
            }
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::other(
        "納品ファイル名を確保できません (枝番が尽きた)",
    ))
}

/// AddItem / UpdateItem の `sources` にそのまま渡せる形 (S3 後続)。region は比率 (x0, y0, x1, y1) を
/// RenderRegion と同じ規則で clamp し、比率として成立しなければ null (pt 座標を取り違えた要求をエコーして
/// `SourceRef::validate` で弾かれる、を防ぐ — レビュー指摘)。
fn source_ref_json(
    doc_id: &str,
    page: u32,
    region: Option<(f64, f64, f64, f64)>,
) -> serde_json::Value {
    let region = region.and_then(|(x0, y0, x1, y1)| SourceRegion::normalized(x0, y0, x1, y1));
    json!({
        "document_id": doc_id,
        "page": page,
        "region": region,
    })
}

/// 表のセルの外接矩形をページ比率にする (少し余白を足して 0–1 に clamp)。セルが無ければ None。
fn table_region_ratio(t: &cad_pdf::table::TableExtract) -> Option<(f64, f64, f64, f64)> {
    let cells = t.rows.iter().flat_map(|r| r.cells.iter());
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let mut any = false;
    for c in cells {
        any = true;
        x0 = x0.min(c.x0);
        y0 = y0.min(c.y0);
        x1 = x1.max(c.x1);
        y1 = y1.max(c.y1);
    }
    let (pw, ph) = t.page_size_pt;
    if !any || pw <= 0.0 || ph <= 0.0 {
        return None;
    }
    let pad = 0.01;
    // 退化 (セルが丸ごとページ外等) なら None → 呼び出し側が要求領域に倒す
    SourceRegion::normalized(x0 / pw - pad, y0 / ph - pad, x1 / pw + pad, y1 / ph + pad)
        .map(|r| (r.x0, r.y0, r.x1, r.y1))
}

fn to_json_text(v: &serde_json::Value) -> ToolReply {
    ToolReply::Success(v.to_string())
}

fn error_json(v: &serde_json::Value) -> ToolReply {
    ToolReply::failure(v.to_string())
}

fn not_found(session_id: &str) -> ToolReply {
    ToolReply::failure(format!(
        "Error: session not found: {session_id} — ListSessions で有効な id を確認してください"
    ))
}

#[tool_router]
impl EstimateMcp {
    #[tool(
        name = "ListSessions",
        description = "積算セッションの一覧を返す。各要素は id / project_name / revision / item_count / document_count / total (円) / created_at / updated_at。"
    )]
    async fn list_sessions(&self) -> ToolReply {
        let metas = self.store.list().await;
        let mut body = serde_json::Map::new();
        body.insert("sessions".into(), json!(metas));
        // L-6: 読めない store (版が新しい / 形が違う) は「0 件」と区別がつかない — 黙って空を返すと
        // LLM が「新規に作ってよい」と誤解する (レビュー指摘)。理由と次の行動を載せる
        if let Some(e) = self.store.last_read_error() {
            body.insert("store_error".into(), json!(e));
            body.insert("hint".into(), json!("セッションが 0 件に見えるのは sessions.kdl を読めないためで、新規に作ってよい状態ではありません (書き込みも拒否されます)。ユーザーに gfp-app / Claude Desktop の gfp-estimate の版を揃えてもらってください"));
            return error_json(&serde_json::Value::Object(body));
        }
        to_json_text(&serde_json::Value::Object(body))
    }

    #[tool(
        name = "CreateSession",
        description = "手元の図面 PDF (ローカルパス) から積算セッションを新規作成する (ローカル stdio 専用)。各 PDF を抽出して束ね、主図面 (床面積最大) で初期積算と決定論クロスチェック flags を生成する。pdf_paths が空なら空案件。案件フォルダ内の PDF は複製せず資料台帳 (GFP/sources.kdl) の最新スナップショットに pin される。作成後は GetSession で building (用途・構造の推定結果) と flags を確認すること。"
    )]
    async fn create_session(
        &self,
        Parameters(i): Parameters<CreateSessionInput>,
        ctx: RequestContext<RoleServer>,
    ) -> ToolReply {
        self.create_session_inner(i, ctx.ct.cancelled_owned()).await
    }

    async fn create_session_inner(
        &self,
        i: CreateSessionInput,
        cancelled: impl std::future::Future<Output = ()>,
    ) -> ToolReply {
        let mut cancelled = std::pin::pin!(cancelled);
        if !self.local_fs {
            return error_json(&json!({
                "error": "CreateSession はローカル (stdio) モード専用です。リモートでは app.gfp.works から資料をアップロードするか、AddDocument (base64) を使ってください。"
            }));
        }

        // REST create_session (routes.rs) と同じパイプライン: 抽出 → 原本の受け入れ → 主図面 → 初期積算。
        // 原本は L-3 で「案件フォルダ内なら複製せず台帳参照 (source_path)、外ならコピー」になった。
        let mut extracts: Vec<(
            String,
            crate::extract::BuildingExtract,
            super::originals::OriginalMeta,
            Option<String>,
        )> = Vec::with_capacity(i.pdf_paths.len());
        for p in &i.pdf_paths {
            let path = expand_home(p);
            if !path.is_file() {
                return error_json(&json!({"error": format!("ファイルが見つかりません: {p}")}));
            }
            // 全入口で同じ実行枠・応答期限を共有する。
            let extracted = match crate::pdf_jobs::cancellable(
                crate::pdf_jobs::extract_path(path.clone()),
                cancelled.as_mut(),
            )
            .await
            {
                Ok(extracted) => extracted,
                Err(error) => {
                    return error_json(&json!({"error": format!("抽出エラー ({p}): {error}")}));
                }
            };
            let (original, source_path) =
                match super::originals::intake_local(self.case.as_ref(), &self.docs_dir, &path)
                    .await
                {
                    Ok(o) => o,
                    Err(e) => {
                        return error_json(
                            &json!({"error": format!("原本の受け入れエラー ({p}): {e}")}),
                        );
                    }
                };
            let filename = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("図面.pdf")
                .to_string();
            extracts.push((filename, extracted, original, source_path));
        }

        let primary_idx = super::model::largest_floor_area_idx(
            extracts.iter().map(|(_, e, _, _)| e.floor_area_m2),
        );
        let project_name = i
            .project_name
            .filter(|s| !s.trim().is_empty())
            .or_else(|| primary_idx.map(|idx| super::prepare::name_from_filename(&extracts[idx].0)))
            .unwrap_or_else(|| "新規案件".to_string());

        let documents: Vec<SessionDocument> = extracts
            .iter()
            .map(|(filename, e, original, source_path)| SessionDocument {
                id: uuid::Uuid::now_v7().to_string(),
                filename: filename.clone(),
                extract: super::prepare::extract_digest(e),
                is_primary: false,
                uploaded_at: Utc::now(),
                sha256: Some(original.sha256.clone()),
                size: Some(original.size),
                content_type: Some(original.content_type.to_string()),
                source_path: source_path.clone(),
            })
            .collect();

        // 初期積算は blocking pool で走らせ、**panic を応答に変える** — tool ハンドラの中で panic すると
        // rmcp は応答を返せず、クライアント (claude) は idle timeout (30 分) まで待つ (2026-09-04 架空鉄工所で
        // 実測)。JoinError (panic) は「内部エラー」の文にして返す
        // B-4: 用途・構造の明示があれば初期積算 (原単位・用途スコープ・坪単価レンジ、鉄骨行の有無) も
        // それで分岐する
        let use_type = i
            .use_type
            .unwrap_or_else(|| BuildingUse::infer(&project_name));
        let structure = i
            .structure
            .unwrap_or_else(|| StructureType::infer(&project_name));
        let (items, flags) = match primary_idx {
            Some(idx) => {
                let extracted = &extracts[idx].1;
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    super::prepare::initial_items_with_attrs(
                        &project_name,
                        extracted,
                        use_type,
                        structure,
                    )
                })) {
                    Ok(v) => v,
                    Err(_) => {
                        return error_json(&json!({
                            "error": "初期積算の生成に失敗しました (内部エラー)。CreateSession(pdf_paths=[]) で空案件を作り、AddDocument(pdf_path) で束ねてから ExtractTable / UpdateDocument で面積を補正し、AddItem で計上してください"
                        }));
                    }
                }
            }
            None => (Vec::new(), Vec::new()),
        };

        // L-3: 台帳の最新スナップショットに pin (台帳が無ければ None)。案件フォルダ内の PDF が
        // 1 つでも最新スナップショットに載っていなければ (受領後に再スキャンされていない) pin せず、
        // pin_stale で再スキャンを促す (「その図面を含まない受領図による」という嘘を作らない)。
        let case_shas: Vec<&str> = extracts
            .iter()
            .filter(|(_, _, _, sp)| sp.is_some())
            .map(|(_, _, o, _)| o.sha256.as_str())
            .collect();
        // 台帳は 1 回だけ読み、判定と pin を同じスナップショットに対して行う (二重読みの TOCTOU を避ける)
        // 案件内の PDF を 1 枚も束ねていない (空案件 / 案件外だけ) なら pin しない — `all()` は空集合で
        // 真になるので明示する。AddDocument の「案件外は pin を保つ」と同じ規則 (レビュー指摘)
        let (pinned, pin_stale) = match self.case.as_ref().and_then(|c| c.latest_snapshot()) {
            Some(_) if case_shas.is_empty() => (None, false),
            Some(latest) => {
                let ok = case_shas.iter().all(|s| latest.has_sha256(s));
                (ok.then_some(latest), !ok)
            }
            None => (None, false),
        };
        let pin = pinned.as_ref().map(|s| s.id.clone());
        match self
            .store
            .create_full(
                &project_name,
                documents,
                items,
                flags,
                pin,
                BuildingAttrs {
                    use_type: i.use_type,
                    structure: i.structure,
                },
            )
            .await
        {
            Ok(session) => {
                self.broadcast(&session.id, session.revision);
                to_json_text(&json!({
                    "session": session_view(&session),
                    // 「◯月◯日受領図による」を LLM が言えるように (台帳が無ければ null)
                    "pinned": pinned.as_ref().map(|s| s.to_pinned_json()),
                    "pin_stale": pin_stale,
                    "hint": pin_stale.then_some(PIN_STALE_HINT),
                }))
            }
            Err(e) => error_json(&json!({"error": format!("保存エラー: {e}")})),
        }
    }

    #[tool(
        name = "GetSession",
        description = "積算セッションの詳細 (工事種別 sections ごとの明細行・小計・合計円・revision・building・documents・flags・reconciliation) を返す。session.flags の決定論クロスチェック (severity=critical/warn、check=category_checklist / use_preset / ancillary / unit_price / quantity_confirmation / confidence) を確認し、必要な計上・補正・確認事項の案内を行うこと。pin_behind=true かつ pdf_changed=true のときは新しい受領図が届いている。"
    )]
    async fn get_session(&self, Parameters(i): Parameters<SessionIdInput>) -> ToolReply {
        match self.store.get(&i.session_id).await {
            Some(s) => {
                let mut body = serde_json::Map::new();
                body.insert("session".into(), json!(session_view(&s)));
                // L-4 = R4: pin が台帳の最新より古ければ知らせる (台帳は 1 回だけ読む)。
                // pin 無し (空案件 / 案件外 / 台帳無し) なら何も足さない
                if let Some(st) = s
                    .snapshot_id
                    .as_deref()
                    .and_then(|pin| self.case.as_ref()?.pin_status(pin))
                {
                    body.extend(pin_status_fields(&st));
                }
                to_json_text(&serde_json::Value::Object(body))
            }
            // L-6: store 自体が読めないなら「無い」ではなく「読めない」を返す
            None => match self.store.last_read_error() {
                Some(e) => ToolReply::failure(format!("Error: sessions.kdl を読めない: {e}")),
                None => not_found(&i.session_id),
            },
        }
    }

    #[tool(
        name = "ExportCsv",
        description = "積算セッションを CSV (Excel 互換・UTF-8 BOM・列: 工事種別/名称/仕様/数量/単位/単価/基本料/金額/確度/備考、末尾に合計と要確定リスト) で**納品**する — ローカル (stdio) 専用、課金ゲート無し (local-first)。gfp-app から使うときは out_dir を省略すると案件フォルダの GFP/ に 見積_YYYYMMDD.csv として書く (同日 2 回目は _2 の枝番。既存ファイルは上書きしない = 納品は不変イベント)。納品台帳 (GFP/estimate/deliveries.jsonl) に sha256・revision・snapshot_id (どの受領図によるか) を追記する。応答の pending_confirmations が 0 でなければ、CSV 末尾の要確定リストに載る行数なので、ユーザーに件数と主な行を伝え、確定できるものは UpdateItem で confidence=confirmed に上げてから出し直すことを勧める (出し直しは枝番で別ファイルになる)。応答に pin.pin_behind=true があれば『古い受領図による納品』になることを伝える。gfp-app から (案件フォルダ注入時) は out_dir を渡さないこと — 渡すとエラー (納品物は案件フォルダの GFP/ に固定。任意の場所へ書く経路は無い)。案件フォルダが注入されていない (Claude Desktop の gfp-local) ときだけ out_dir を指定する (~/ 可。台帳はマシン側の estimate/deliveries.jsonl)。リモート (HTTP) 接続ではエラー (パスはサーバ側を指してしまう。リモートは app.gfp.works の CSV ダウンロード)。"
    )]
    async fn export_csv(&self, Parameters(i): Parameters<ExportCsvInput>) -> ToolReply {
        if !self.local_fs {
            return ToolReply::failure(
                "Error: ExportCsv はローカル (stdio) 専用です — リモートでは app.gfp.works の CSV ダウンロード (/api/estimate/sessions/{id}/export.csv) を使ってください",
            );
        }
        let Some(session) = self.store.get(&i.session_id).await else {
            return not_found(&i.session_id);
        };
        // 出力先: 案件フォルダが注入されていれば GFP/ **固定** (docs/PROJECT-LAYOUT.md §3.1)。out_dir は
        // 受けない — LLM が任意の場所へ書ける経路を作らない (読み取り側の `resolve_in_case` と同じ規律。
        // レビュー指摘)。未注入 (Desktop) は out_dir 必須
        let out_dir_arg = i
            .out_dir
            .as_deref()
            .map(str::trim)
            .filter(|d| !d.is_empty());
        let out_dir = match (out_dir_arg, self.case.as_ref()) {
            (Some(_), Some(c)) => {
                return ToolReply::failure(format!(
                    "Error: 案件フォルダ ({}) が注入されているので out_dir は指定できません — 納品物は案件フォルダの GFP/ に固定です (out_dir を省略して呼び直してください)",
                    c.case_dir().display()
                ));
            }
            (None, Some(c)) => c.case_dir().join(super::case_sources::GFP_DIR),
            (Some(d), None) => expand_home(d),
            (None, None) => {
                return ToolReply::failure(
                    "Error: 出力先が決まりません — 案件フォルダが注入されていない (gfp-app 以外) ので out_dir を指定してください (例: ~/Documents/架空製作所第1工場)",
                );
            }
        };
        let csv = session_to_csv(&session);
        let stamp = chrono::Local::now().format("%Y%m%d").to_string();
        let bytes = csv.into_bytes();
        let write_dir = out_dir.clone();
        let write_bytes = bytes.clone();
        let case = self.case.clone();
        let path = match tokio::task::spawn_blocking(move || match case.as_ref() {
            Some(case) => write_case_deliverable(case, &stamp, &write_bytes),
            None => write_deliverable(&write_dir, &stamp, &write_bytes),
        })
        .await
        {
            Ok(Ok(p)) => p,
            Ok(Err(e)) => {
                return error_json(&json!({
                    "error": format!("CSV を書けません ({}): {e}", out_dir.display())
                }));
            }
            Err(e) => return error_json(&json!({ "error": format!("書き込みタスク失敗: {e}") })),
        };
        // 台帳の path は案件フォルダからの相対 (`GFP/見積_….csv`、台帳 `files[].path` と同じ NFC・`/` 区切り)。
        // 案件外 (Desktop の out_dir) は絶対。path は canonical (write_deliverable) なので case_dir と揃う
        let relative_path = self
            .case
            .as_ref()
            .and_then(|c| path.strip_prefix(c.case_dir()).ok())
            .map(super::case_sources::relative_nfc);
        let ledger_path = relative_path
            .clone()
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let sha256 = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(&bytes));
        let mut ledger_error: Option<String> = None;
        if let Some(ledger) = &self.delivery
            && let Err(e) = ledger
                .record_delivery_with(
                    "estimate_csv",
                    &session.id,
                    None,
                    "text/csv; charset=utf-8",
                    &bytes,
                    crate::delivery::DeliveryContext {
                        path: Some(ledger_path),
                        revision: Some(session.revision),
                        snapshot_id: session.snapshot_id.clone(),
                    },
                )
                .await
        {
            // 台帳失敗で納品自体は落とさない (成果物は既に確定。REST と同じ判断)
            tracing::error!(error = %e, session_id = %session.id, "納品台帳の記録に失敗 (CSV は書けている)");
            ledger_error = Some(format!("納品台帳に記録できませんでした: {e}"));
        }
        let pending = session
            .items
            .iter()
            .filter(|it| it.effective_confidence().needs_confirmation())
            .count();
        let total: i64 = session.items.iter().map(SessionItem::amount).sum();
        let mut body = serde_json::Map::new();
        body.insert("path".into(), json!(path.to_string_lossy()));
        body.insert("relative_path".into(), json!(relative_path));
        body.insert("sha256".into(), json!(sha256));
        body.insert("size".into(), json!(bytes.len()));
        body.insert("revision".into(), json!(session.revision));
        body.insert("snapshot_id".into(), json!(session.snapshot_id));
        body.insert("item_count".into(), json!(session.items.len()));
        body.insert("total".into(), json!(total));
        body.insert("pending_confirmations".into(), json!(pending));
        if pending > 0 {
            body.insert("hint".into(), json!(format!(
                "要確定リストが {pending} 行 CSV 末尾に載っています (confidence が confirmed でない明細)。納品前にユーザーへ件数と主な行を伝え、確定できるものは UpdateItem で数量・単価の両方の根拠を確定してから出し直すことを勧めてください (出し直しは枝番で別ファイルになります)"
            )));
        }
        if let Some(st) = session
            .snapshot_id
            .as_deref()
            .and_then(|pin| self.case.as_ref()?.pin_status(pin))
        {
            body.insert(
                "pin".into(),
                serde_json::Value::Object(pin_status_fields(&st)),
            );
        }
        if let Some(e) = ledger_error {
            body.insert("ledger_error".into(), json!(e));
        }
        to_json_text(&serde_json::Value::Object(body))
    }

    #[tool(
        name = "GetExtract",
        description = "案件に束ねた全資料の抽出データ (各図面の建物幅・奥行き mm、床面積 m2、図面内テキスト)。documents 配列に資料ごとの digest が入り、is_primary=true が主図面 (床面積最大=積算の基準)。平面図・立面図・構造図を横断して数量を突き合わせるため、積算の数量根拠として最初に読むこと。"
    )]
    async fn get_extract(&self, Parameters(i): Parameters<SessionIdInput>) -> ToolReply {
        match self.store.get(&i.session_id).await {
            Some(s) => to_json_text(&json!({ "extract": bundled_extract(&s) })),
            None => not_found(&i.session_id),
        }
    }

    #[tool(
        name = "AddItem",
        description = "積算書に明細行を追加する。単価 DB にない項目を相場感で補完するときは note に根拠を必ず書く。金額 = base_price + quantity × unit_price は自動算出。基本料と従量の二本立ての単価は base_price に基本料を入れる。数量と単価は quantity_confidence / price_basis.confidence で独立して指定でき、sources には RenderRegion / ExtractTable の応答 source_ref を渡す。"
    )]
    async fn add_item(&self, Parameters(i): Parameters<AddItemInput>) -> ToolReply {
        let item = SessionItem {
            quantity_decimal: None,
            id: uuid::Uuid::now_v7().to_string(),
            category: i.category,
            name: i.name,
            spec: i.spec,
            quantity: i.quantity,
            unit: i.unit,
            unit_price: i.unit_price,
            // 0 は「基本料なし」に畳む (apply_patch / items_from_estimate と同じ規則。
            // Some(0) を残すと CSV の基本料列に 0 が出て None との表現が割れる)
            base_price: i.base_price.filter(|b| *b != 0),
            note: i.note,
            confidence: i.confidence,
            // MCP 経由の書き込み主体は Claude (channel.rs と同じ)
            quantity_confidence: i.quantity_confidence,
            price_basis: i.price_basis,
            source: ItemSource::Claude,
            sources: i.sources,
        };
        let item_id = item.id.clone();
        match self.store.add_item(&i.session_id, item).await {
            Ok(revision) => {
                self.broadcast(&i.session_id, revision);
                to_json_text(&json!({ "item_id": item_id, "revision": revision }))
            }
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "UpdateItem",
        description = "明細行を部分更新する。patch に変更するキーだけ入れる (許可キー: name, spec, category, quantity, unit, unit_price, base_price, note, confidence, quantity_confidence, price_basis, sources)。quantity_confidence は数量だけの確度。図面で裏を取って confirmed に上げるときは sources ({document_id, page, region?, note?}) も一緒に付けること。base_price は null か 0 で外れる。"
    )]
    async fn update_item(&self, Parameters(i): Parameters<UpdateItemInput>) -> ToolReply {
        let patch = serde_json::Value::Object(i.patch.into_iter().collect());
        match self
            .store
            .update_item(&i.session_id, &i.item_id, &patch)
            .await
        {
            Ok(revision) => {
                self.broadcast(&i.session_id, revision);
                to_json_text(&json!({ "revision": revision }))
            }
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "DeleteItem",
        description = "明細行を削除する。大きく削除するときは実行前にユーザーへ確認すること。"
    )]
    async fn delete_item(&self, Parameters(i): Parameters<DeleteItemInput>) -> ToolReply {
        match self.store.delete_item(&i.session_id, &i.item_id).await {
            Ok(revision) => {
                self.broadcast(&i.session_id, revision);
                to_json_text(&json!({ "revision": revision }))
            }
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "RenderRegion",
        description = "図面の指定ページ (領域) を画像で返す。埋込フォントで文字化けする図面でも、レンダリング画像なら図面番号・図面名・分野が読める。図面目次づくり・寸法の目視確認に使う。x0/y0/x1/y1 省略で全ページ、指定でページ比率0–1・左上原点の切り出し。dpi 既定150。"
    )]
    async fn render_region(&self, Parameters(i): Parameters<RenderRegionInput>) -> CallToolResult {
        // 画像の取得失敗も、本文と isError を揃えたツール結果で返す。
        let err = |reply: ToolReply| reply.into_result();

        // セッション → 資料 → 原本 sha256 を解決する
        let Some(session) = self.store.get(&i.session_id).await else {
            return err(not_found(&i.session_id));
        };
        let Some(doc) = session.documents.iter().find(|d| d.id == i.doc_id) else {
            return err(ToolReply::failure(format!(
                "Error: 資料が見つかりません: {} — GetExtract の documents[].id を確認してください",
                i.doc_id
            )));
        };
        let case = self.case.clone();
        let docs_dir = self.docs_dir.clone();
        let doc = doc.clone();

        // x0/y0/x1/y1 が 4 つ揃えば切り出し、1 つでも欠ければ全ページ
        let region = match (i.x0, i.y0, i.x1, i.y1) {
            (Some(x0), Some(y0), Some(x1), Some(y1)) => Some(cad_pdf::Region { x0, y0, x1, y1 }),
            _ => None,
        };
        let dpi = i.dpi.unwrap_or(cad_pdf::render::DPI_DEFAULT);

        let page = i.page as usize;
        match crate::pdf_jobs::run(move || {
            let path = super::originals::snapshot_original(case.as_ref(), &docs_dir, &doc)?;
            Ok(cad_pdf::render_region(&path, page, region, dpi)?)
        })
        .await
        {
            Ok(png) => {
                let b64 = base64::engine::general_purpose::STANDARD.encode(&png);
                // source_ref: この画像を根拠に明細を書くとき AddItem / UpdateItem の sources にそのまま渡せる形
                let meta = to_json_text(&json!({
                    "page": i.page,
                    "dpi": dpi,
                    "cropped": region.is_some(),
                    "bytes": png.len(),
                    "source_ref": source_ref_json(&i.doc_id, i.page, region.map(|r| (r.x0, r.y0, r.x1, r.y1))),
                }));
                CallToolResult::success(vec![
                    ContentBlock::image(b64, "image/png"),
                    ContentBlock::text(meta.to_string()),
                ])
            }
            Err(e) => err(ToolReply::failure(format!("Error: {e}"))),
        }
    }

    #[tool(
        name = "ExtractTable",
        description = "積算の一次資料にある内訳書・建具表・部材リストなどの表を行×セルに構造化して返す (text run + 座標のクラスタリング)。比較用の人見積・答えキーはローカルの ExtractReferenceTable / RenderReferenceRegion で読む。各セルは text と bbox (pt)、page_size_pt もページ寸法 (pt) で返る。⚠ suspect_decimal=true のセルは小数点が text 層から落ちている (例:「1 0」は 10 か 1.0 か不定) — 必ず RenderRegion で該当領域を目視して数値を確定すること。セル bbox / page_size_pt から比率 (x0/pw..y1/ph) を計算して RenderRegion の x0/y0/x1/y1 に渡せる。文字化けした図面 (word が化ける/空) は表ごと RenderRegion にフォールバック。x0/y0/x1/y1 省略で全ページ、指定でページ比率0–1・左上原点の領域抽出。"
    )]
    async fn extract_table(&self, Parameters(i): Parameters<ExtractTableInput>) -> ToolReply {
        // セッション → 資料 → 原本 sha256 を解決する (RenderRegion と同じ)
        let Some(session) = self.store.get(&i.session_id).await else {
            return not_found(&i.session_id);
        };
        let Some(doc) = session.documents.iter().find(|d| d.id == i.doc_id) else {
            return ToolReply::failure(format!(
                "Error: 資料が見つかりません: {} — GetExtract の documents[].id を確認してください",
                i.doc_id
            ));
        };
        let case = self.case.clone();
        let docs_dir = self.docs_dir.clone();
        let doc = doc.clone();

        // x0/y0/x1/y1 が 4 つ揃えば切り出し、1 つでも欠ければ全ページ
        let region = match (i.x0, i.y0, i.x1, i.y1) {
            (Some(x0), Some(y0), Some(x1), Some(y1)) => Some(cad_pdf::Region { x0, y0, x1, y1 }),
            _ => None,
        };

        let page = i.page as usize;
        match crate::pdf_jobs::run(move || {
            let path = super::originals::snapshot_original(case.as_ref(), &docs_dir, &doc)?;
            Ok(cad_pdf::extract_table(&path, page, region)?)
        })
        .await
        {
            Ok(t) => {
                // source_ref: 表の bbox (セルの外接矩形、無ければ要求した領域) を比率にして返す — この表を根拠に
                // 明細を書くとき AddItem / UpdateItem の sources にそのまま渡せる
                let table_region =
                    table_region_ratio(&t).or_else(|| region.map(|r| (r.x0, r.y0, r.x1, r.y1)));
                to_json_text(&json!({
                    "table": t,
                    "source_ref": source_ref_json(&i.doc_id, i.page, table_region),
                }))
            }
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "ExtractReferenceTable",
        description = "独立積算後の比較用に、人見積・答えキー PDF の指定ページから表を読む。ローカル stdio・接続中の案件の GFP/reference/ 配下だけ。セッションや資料台帳へ登録せず、数量・単価も変更しない。reference は比較記録用で、明細の sources に渡す一次資料の source_ref ではない。suspect_decimal がある、文字化け・空の場合は RenderReferenceRegion に reference.sha256 を expected_sha256 として渡して画像を確認する。領域は 4 座標すべて指定、またはすべて省略。"
    )]
    async fn extract_reference_table(
        &self,
        Parameters(i): Parameters<ReferencePdfInput>,
        ctx: RequestContext<RoleServer>,
    ) -> ToolReply {
        let (case_dir, region) = match self
            .reference_case_dir()
            .and_then(|dir| Ok((dir, i.region()?)))
        {
            Ok(input) => input,
            Err(e) => return ToolReply::failure(format!("Error: {e}")),
        };
        let relative = i.reference_path.clone();
        let expected = i.expected_sha256.clone();
        let page = i.page as usize;
        let result = crate::pdf_jobs::cancellable(
            crate::pdf_jobs::run(move || {
                let snapshot =
                    super::reference_pdf::snapshot(&case_dir, &relative, expected.as_deref())?;
                let table = cad_pdf::extract_table(snapshot.file.path(), page, region)?;
                Ok((table, snapshot.sha256))
            }),
            ctx.ct.cancelled(),
        )
        .await;
        match result {
            Ok((table, sha256)) => {
                let bounds =
                    table_region_ratio(&table).or_else(|| region.map(|r| (r.x0, r.y0, r.x1, r.y1)));
                to_json_text(&json!({
                    "reference": i.metadata(&sha256, bounds),
                    "table": table,
                    "hint": "比較用の読取です。人見積に合わせて独立積算の数量・単価を変更せず、差分と根拠を記録してください。疑わしい数値は同じ sha256 の画像で確認してください。",
                }))
            }
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "RenderReferenceRegion",
        description = "独立積算後の比較用に、人見積・答えキー PDF のページを画像で読む。ローカル stdio・案件内 GFP/reference/ 配下だけ。セッション・資料台帳・明細を変更しない。表から補読するときは ExtractReferenceTable の reference.sha256 を expected_sha256 に渡す。reference は比較記録用で明細の一次資料にはしない。領域は 4 座標すべて指定、またはすべて省略。dpi は既定150、72–300。"
    )]
    async fn render_reference_region(
        &self,
        Parameters(input): Parameters<RenderReferenceRegionInput>,
        ctx: RequestContext<RoleServer>,
    ) -> CallToolResult {
        let i = input.reference;
        let (case_dir, region) = match self
            .reference_case_dir()
            .and_then(|dir| Ok((dir, i.region()?)))
        {
            Ok(input) => input,
            Err(e) => return ToolReply::failure(format!("Error: {e}")).into_result(),
        };
        let relative = i.reference_path.clone();
        let expected = i.expected_sha256.clone();
        let page = i.page as usize;
        let dpi = input
            .dpi
            .unwrap_or(cad_pdf::render::DPI_DEFAULT)
            .clamp(72, 300);
        let result = crate::pdf_jobs::cancellable(
            crate::pdf_jobs::run(move || {
                let snapshot =
                    super::reference_pdf::snapshot(&case_dir, &relative, expected.as_deref())?;
                let png = cad_pdf::render_region(snapshot.file.path(), page, region, dpi)?;
                Ok((png, snapshot.sha256))
            }),
            ctx.ct.cancelled(),
        )
        .await;
        match result {
            Ok((png, sha256)) => CallToolResult::success(vec![
                ContentBlock::image(
                    base64::engine::general_purpose::STANDARD.encode(&png),
                    "image/png",
                ),
                ContentBlock::text(
                    json!({
                        "reference": i.metadata(&sha256, region.map(|r| (r.x0,r.y0,r.x1,r.y1))),
                        "dpi": dpi,
                        "cropped": region.is_some(),
                        "bytes": png.len(),
                    })
                    .to_string(),
                ),
            ]),
            Err(e) => ToolReply::failure(format!("Error: {e}")).into_result(),
        }
    }

    #[tool(
        name = "IndexSheets",
        description = "図面集 PDF の目次 (図面番号・図面名・分野・ページ) を決定論で返す。各ページ右下タイトル欄の text 層を『図面番号』ラベルの近傍を値とするラベルアンカリングで拾う。start_page/end_page 省略で全ページ (1 始まり)。⚠ 図番・図面名の**どちらかでも**決定論で取れなかったページは sheets[].needs_vision=true で返るので、そのページは RenderRegion (vision) で補読すること (拾えなくても raw_text にタイトル欄全文が入る)。縦 2 段組タイトル欄 (ラベルの真下に値) にも対応。散文を図番に誤検出はしない (ラベルが無ければ null)。discipline は best-effort 推定 (意匠/構造/電気/機械設備/外構)、不定なら null。図面集を navigate して『この工事の平面図はどのページか』を掴む起点に使う。"
    )]
    async fn index_sheets(&self, Parameters(i): Parameters<IndexSheetsInput>) -> ToolReply {
        // セッション → 資料 → 原本 sha256 を解決する (RenderRegion と同じ)
        let Some(session) = self.store.get(&i.session_id).await else {
            return not_found(&i.session_id);
        };
        let Some(doc) = session.documents.iter().find(|d| d.id == i.doc_id) else {
            return ToolReply::failure(format!(
                "Error: 資料が見つかりません: {} — GetExtract の documents[].id を確認してください",
                i.doc_id
            ));
        };
        let case = self.case.clone();
        let docs_dir = self.docs_dir.clone();
        let doc = doc.clone();

        let start = i.start_page.map(|p| p as usize);
        let end = i.end_page.map(|p| p as usize);
        match crate::pdf_jobs::run(move || {
            let path = super::originals::snapshot_original(case.as_ref(), &docs_dir, &doc)?;
            Ok(cad_pdf::index_sheets(&path, start, end)?)
        })
        .await
        {
            Ok(idx) => to_json_text(&json!({ "index": idx })),
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "DeleteSession",
        description = "積算セッションを丸ごと削除する (B-10)。**元に戻せない**ので二段構え: confirm を省略すると**消さずに**中身 (案件名・明細数・合計・資料点数・納品履歴) を返すので、それをユーザーに示して確認を取り、了承を得てから confirm=true で再実行すること (プレビュー応答の expected_revision をそのまま渡すと、確認の間に別プロセスが編集していた場合に削除を止められる)。ユーザーが明示的に削除を求めていないのに confirm=true を渡さないこと。納品済み (deliveries が空でない) のセッションは、納品した CSV の出どころが辿れなくなることを必ず伝えてから消すこと (納品台帳の記録自体は残るが、明細は復元できない)。切り分けや失敗で作った空セッション (items 0 件) の掃除が主な用途。"
    )]
    async fn delete_session(&self, Parameters(i): Parameters<DeleteSessionInput>) -> ToolReply {
        let Some(s) = self.store.get(&i.session_id).await else {
            return match self.store.last_read_error() {
                Some(e) => ToolReply::failure(format!("Error: sessions.kdl を読めない: {e}")),
                None => not_found(&i.session_id),
            };
        };
        // 納品履歴 (L-5) — 消してよいかの判断材料。台帳が無い = 納品ゼロ、読めない = Err
        let (deliveries, ledger_error) = match self.delivery.as_ref() {
            Some(l) => match l.list_for_session(&i.session_id).await {
                Ok(recs) => (
                    recs.iter()
                        .map(|r| {
                            json!({ "path": r.path, "delivered_at": r.delivered_at, "revision": r.revision })
                        })
                        .collect::<Vec<_>>(),
                    None,
                ),
                // 読めないのを「納品ゼロ」と混同しない — 安全装置の分岐がここで決まるので、
                // 分からないときは納品済み側に倒す (レビュー指摘)
                Err(e) => (Vec::new(), Some(e.to_string())),
            },
            None => (Vec::new(), None),
        };
        let total: i64 = s
            .items
            .iter()
            .map(super::model::SessionItem::amount)
            .fold(0i64, i64::saturating_add);
        // 何を選んでいるか分かるよう、資料はファイル名まで出す (同名の試行が並ぶため)
        let summary = |s: &super::model::EstimateSession, total: i64| {
            json!({
                "id": s.id,
                "project_name": s.project_name,
                "revision": s.revision,
                "updated_at": s.updated_at,
                "items": s.items.len(),
                "total": total,
                "documents": s.documents.iter().map(|d| &d.filename).collect::<Vec<_>>(),
                "deliveries": deliveries,
                "deliveries_error": ledger_error,
            })
        };
        if !i.confirm {
            // 台帳が読めないときは「納品ゼロ」ではなく納品済みと同じ強さで伝える
            let hint = if !deliveries.is_empty() || ledger_error.is_some() {
                "**納品済み (または納品台帳を読めない)** セッションです。納品した CSV の明細が復元できなくなることを伝えたうえで、了承を得てから confirm=true で再実行してください".to_string()
            } else if s.items.is_empty() {
                "明細が 0 行の空セッションです。ユーザーに確認し、了承を得てから confirm=true で再実行してください".to_string()
            } else {
                format!(
                    "**明細 {} 行 (合計 ¥{total}) が消えます。** 内容をユーザーに示して確認し、了承を得てから confirm=true で再実行してください",
                    s.items.len()
                )
            };
            return to_json_text(&json!({
                "deleted": false,
                "would_delete": summary(&s, total),
                "hint": hint,
                // 確認の間に別プロセスが編集しうる。これを expected_revision に渡すと変化時に止まる
                "expected_revision": s.revision,
            }));
        }
        match self
            .store
            .delete_session(&i.session_id, i.expected_revision)
            .await
        {
            Ok(gone) => {
                // **実際に消えたもの**を報告する (プレビュー時点の写しではない。レビュー指摘)。
                // ローカル (stdio) は購読者がいないので broadcast は no-op — GUI の反映は
                // gfp-app 側の MUTATING_TOOLS (DeleteSession を登録済み) が担う
                let gone_total: i64 = gone
                    .items
                    .iter()
                    .map(super::model::SessionItem::amount)
                    .fold(0i64, i64::saturating_add);
                self.broadcast(&i.session_id, gone.revision);
                to_json_text(&json!({ "deleted": true, "session": summary(&gone, gone_total) }))
            }
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "DeleteDocument",
        description = "資料 (図面 PDF) をセッションから外す (B-10)。**明細 (items) は消さない** — 人が保証した積算を勝手に壊さないため。間違って束ねた資料の取り消しが主な用途。原本 (案件フォルダの PDF / content-addressed の保存) は消えない。⚠ **外した資料を指していた出典 (sources) は刈られ、復元できない** — 資料 id は束ねるたびに新規発番されるので、同じ PDF を束ね直しても元の id には戻らず、行から図面へ飛ぶ導線と CSV の「出典」列が失われる。応答の pruned_sources / affected_items が失われた出典の数と影響した明細の行数なので、0 でなければユーザーに伝えること。実行前にユーザーへ確認すること。主図面と資料カバレッジ (check=document_coverage) は再計算される。 affected_reconciliationは外した資料を参照する照合記録の件数。記録は残し、参照切れとして再確認する。"
    )]
    async fn delete_document(&self, Parameters(i): Parameters<DeleteDocumentInput>) -> ToolReply {
        match self.store.remove_document(&i.session_id, &i.doc_id).await {
            Ok(r) => {
                self.broadcast(&i.session_id, r.revision);
                to_json_text(&json!({
                    "revision": r.revision,
                    // 失われた出典 (復元できない)。0 でなければユーザーに伝えること
                    "pruned_sources": r.pruned_sources,
                    "affected_items": r.affected_items,
                    "affected_reconciliation": r.affected_reconciliation,
                }))
            }
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "UpdateSession",
        description = "積算セッションの属性 (project_name / use_type / structure) と出典付き照合記録 (reconciliation) を更新する。patch に変更キーを指定 (null で推定に戻す)。reconciliation は {action: add|update|delete, expected_revision, id?, name?, drawings?, scope?, item_ids?, decision?} で 1 件ずつ編集する。"
    )]
    async fn update_session(&self, Parameters(i): Parameters<UpdateSessionInput>) -> ToolReply {
        let patch = serde_json::Value::Object(i.patch.into_iter().collect());
        match self.store.update_session(&i.session_id, &patch).await {
            Ok(revision) => {
                self.broadcast(&i.session_id, revision);
                match self.store.get(&i.session_id).await {
                    // building は用途・構造の解決結果だけなので、view を組み立てる必要はない
                    Some(s) => to_json_text(&json!({
                        "revision": revision,
                        "building": BuildingView::of(&s),
                        "reconciliation": s.reconciliation,
                    })),
                    None => to_json_text(&json!({ "revision": revision })),
                }
            }
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "GetConfirmations",
        description = "選択した積算案の確認事項・回答と保存の前提版を読みます。案件フォルダ指定が必要。返るtarget/currentをRecordConfirmationのtarget/expectedへそのまま指定してください。回答記録・仮回答・設計確認待ちは条件採用や数量確定を意味しません。"
    )]
    async fn get_confirmations(&self, Parameters(i): Parameters<SessionIdInput>) -> ToolReply {
        match self.store.read_confirmations(&i.session_id).await {
            Ok(state) => to_json_text(&json!(state)),
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "RecordConfirmation",
        description = "確認事項または回答原文を保存します。先にGetConfirmationsでtarget/currentを読む。request={target:{project_id,session_id},expected:{revision,head},operation_id:新しいUUID,intent:{kind,reason:記録理由,data}}。kind=confirmation.addではdata={id:新しいUUID,question:確認内容,evidence:根拠メモ,item_ids:影響する既存明細ID配列}、kind=confirmation.answerではdata={id:既存確認事項ID,answer:{text:回答原文,status:recorded/provisional/awaiting_design}}。回答だけで条件採用・数量確定にはしない。応答不明時は同じrequestを変更せず再送すると採用済みか照合する。競合ではGetConfirmationsを再読し、内容を確認して新しいoperation_idで保存する。採用PDF・履歴を保管してから現在版を切り替える。"
    )]
    async fn record_confirmation(
        &self,
        Parameters(i): Parameters<RecordConfirmationInput>,
    ) -> ToolReply {
        let request = match serde_json::from_value(serde_json::Value::Object(
            i.request.into_iter().collect(),
        )) {
            Ok(request) => request,
            Err(e) => return ToolReply::failure(format!("Error: {e}")),
        };
        match self.store.record_confirmation(request).await {
            Ok(receipt) => {
                if !receipt.already_applied {
                    self.broadcast(&receipt.target.session_id, receipt.current.revision);
                }
                to_json_text(&json!(receipt))
            }
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "GetPremises",
        description = "前提の下書き・採用時根拠・要確認とtarget/currentを読みます。資料bytesは未検証。採用済みでも数量確定を意味しません。保存時は返るtarget/currentをrequestのtarget/expectedに指定。"
    )]
    async fn get_premises(&self, Parameters(i): Parameters<SessionIdInput>) -> ToolReply {
        match self.store.read_premises(&i.session_id).await {
            Ok(state) => to_json_text(&json!(state)),
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "RecordPremise",
        description = "前提の下書き保存または明示採用。先にGetPremisesで版を読む。request={target:{project_id,session_id},expected:{revision,head},operation_id:UUIDv7,intent:{kind,reason,data}}。kind=premise.save: data={id:UUIDv7,draft:{title,statement,application,scope:{kind:unspecified/session/items,ids:items時の明細ID配列},status:condition/provisional/on_hold,evidence,confirmation_ids:確認事項ID配列,sources:[{document_id,page,region?,note?}]}}。kind=premise.adopt: data={id:保存済み前提ID}。保存と採用は別。保留の採用を拒否し、採用根拠を固定。数量金額は変えない。応答不明はrequest全体を変えず再送。競合時は再読し利用者と確認して新操作。"
    )]
    async fn record_premise(&self, Parameters(i): Parameters<RecordPremiseInput>) -> ToolReply {
        let request = match serde_json::from_value(serde_json::Value::Object(
            i.request.into_iter().collect(),
        )) {
            Ok(request) => request,
            Err(e) => return ToolReply::failure(format!("Error: {e}")),
        };
        match self.store.record_premise(request).await {
            Ok(receipt) => {
                if !receipt.already_applied {
                    self.broadcast(&receipt.target.session_id, receipt.current.revision);
                }
                to_json_text(&json!(receipt))
            }
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "GetStrategy",
        description = "方針の保存済み下書き・確定基準・上流変更とtarget/currentを読む。読取履歴未記録や未解決事項を保持する。資料bytesは未検証。確定は積算完了ではない。"
    )]
    async fn get_strategy(&self, Parameters(i): Parameters<SessionIdInput>) -> ToolReply {
        match self.store.read_strategy(&i.session_id).await {
            Ok(state) => to_json_text(&json!(state)),
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "RecordStrategy",
        description = "方針の下書き保存または作業基準の明示確定。先にGetStrategy。request={target,expected,operation_id:UUIDv7,intent:{kind,reason,data}}。strategy.saveのdata={content:{summary:方針本文,work_order:作業順の文字列配列,hold_policy:保留の扱い}}。上流snapshotはサーバが生成。strategy.confirmのdata={}、保存済み下書きだけ確定し上流変更時は拒否。未解決は解消しない。応答不明は同じrequest全体を再送。数量金額は変えない。"
    )]
    async fn record_strategy(&self, Parameters(i): Parameters<RecordStrategyInput>) -> ToolReply {
        let request = match serde_json::from_value(serde_json::Value::Object(
            i.request.into_iter().collect(),
        )) {
            Ok(request) => request,
            Err(e) => return ToolReply::failure(format!("Error: {e}")),
        };
        match self.store.record_strategy(request).await {
            Ok(receipt) => {
                if !receipt.already_applied {
                    self.broadcast(&receipt.target.session_id, receipt.current.revision);
                }
                to_json_text(&json!(receipt))
            }
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "GetEstimateReview",
        description = "同じ保存版から数量・金額・根拠・仮条件・未回答・未算定・要見直し、確認版一覧と採用済み履歴を読む。数量0から算定完了を推測しない。表示・一覧取得は保存しない。"
    )]
    async fn get_estimate_review(&self, Parameters(i): Parameters<SessionIdInput>) -> ToolReply {
        match self
            .store
            .query_review(
                &i.session_id,
                gfp_case_store::review_versions::Query::Current,
            )
            .await
        {
            Ok(v) => to_json_text(&v),
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }
    #[tool(
        name = "PreviewReviewVersion",
        description = "条件付き確認版の保存前プレビュー。input={name,reviewer,scope,comment,acknowledged_unresolved:true}。reviewerは本人認証ではなく入力記録。未解決事項を明示承知し、そのまま保持する。戻るtarget/current/input/digestを利用者が確認してからRecordReviewVersionで記録する。"
    )]
    async fn preview_review_version(
        &self,
        Parameters(i): Parameters<PreviewReviewInput>,
    ) -> ToolReply {
        match self
            .store
            .query_review(
                &i.session_id,
                gfp_case_store::review_versions::Query::Preview { input: i.input },
            )
            .await
        {
            Ok(v) => to_json_text(&v),
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }
    #[tool(
        name = "GetReviewVersion",
        description = "指定した確認版IDの固定snapshot・根拠・当時の未解決事項を閲覧専用で読む。現在版へのfallbackはしない。IDはGetEstimateReviewのversionsから選ぶ。"
    )]
    async fn get_review_version(&self, Parameters(i): Parameters<ReviewVersionInput>) -> ToolReply {
        let id = match uuid::Uuid::parse_str(&i.version_id) {
            Ok(v) => v,
            Err(e) => return ToolReply::failure(format!("Error: {e}")),
        };
        match self
            .store
            .query_review(
                &i.session_id,
                gfp_case_store::review_versions::Query::Version { version_id: id },
            )
            .await
        {
            Ok(v) => to_json_text(&v),
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }
    #[tool(
        name = "PreviewRestoreVersion",
        description = "同じ案の採用済み履歴から復元する差分を読む。source={revision,sha256,size}はGetEstimateReview.historyまたは確認版.sourceからそのまま選ぶ。現在の確認事項・前提・照合・手動指摘・確認版一覧は保持。復元/保持する項目と要見直しを確認し、理由を付けてRecordReviewVersionへ。全sessionの巻き戻しではない。"
    )]
    async fn preview_restore_version(
        &self,
        Parameters(i): Parameters<RestoreVersionInput>,
    ) -> ToolReply {
        match self
            .store
            .query_review(
                &i.session_id,
                gfp_case_store::review_versions::Query::RestorePreview { source: i.source },
            )
            .await
        {
            Ok(v) => to_json_text(&v),
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }
    #[tool(
        name = "RecordReviewVersion",
        description = "確認版作成または新しい版としての復元。先に対応するPreviewを確認する。request={target,expected:preview.current,operation_id:UUIDv7,intent:{kind,reason,data}}。review.create data={input:preview.input,preview_digest:preview.digest}。review.restore data={source:preview.source,preview_digest:preview.digest}。数量・根拠をクライアントで再構成しない。復元理由は必須。応答不明時は同じrequest全体を再送して照合。確認版は未回答の解消・設計保証ではない。"
    )]
    async fn record_review_version(
        &self,
        Parameters(i): Parameters<RecordReviewInput>,
    ) -> ToolReply {
        let request = match serde_json::from_value(serde_json::Value::Object(
            i.request.into_iter().collect(),
        )) {
            Ok(v) => v,
            Err(e) => return ToolReply::failure(format!("Error: {e}")),
        };
        match self.store.record_review(request).await {
            Ok(receipt) => {
                if !receipt.already_applied {
                    self.broadcast(&receipt.target.session_id, receipt.current.revision);
                }
                to_json_text(&json!(receipt))
            }
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }
    #[tool(
        name = "ExportReviewCsv",
        description = "指定した確認版IDだけをUTF-8 CSVへ出力。版識別・数量/価格根拠・未解決事項・条件付き確認の記録を含む。案件GFP/exports配下に新規ファイルを追加し、既存CSV・確認版・履歴を上書きしない。通常のExportCsvとは別操作。"
    )]
    async fn export_review_csv(&self, Parameters(i): Parameters<ReviewVersionInput>) -> ToolReply {
        let id = match uuid::Uuid::parse_str(&i.version_id) {
            Ok(v) => v,
            Err(e) => return ToolReply::failure(format!("Error: {e}")),
        };
        match self.store.export_review(&i.session_id, id).await {
            Ok(v) => to_json_text(&json!(v)),
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "GetCosting",
        description = "数量・関連費用のモデル、採用記録、要見直しとtarget/currentを読む。採用はPreviewCostingで差分確認後にRecordCostingを使う。"
    )]
    async fn get_costing(&self, Parameters(i): Parameters<SessionIdInput>) -> ToolReply {
        match self.store.read_costing(&i.session_id).await {
            Ok(state) => to_json_text(&json!(state)),
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }
    #[tool(
        name = "PreviewCosting",
        description = "保存済み費用モデルと最新の数量結果から採用差分を読み取り専用で生成。correctionは省略、価格のみ訂正なら{item_id,price:{unit_price,base_price,basis:{kind,confidence,source,version,region,scope}}}。応答target/currentとpreviewのdigest・draft_revision・result_id・result_revision・correctionを保ち、確認後RecordCostingへ渡す。クライアントで金額を作らない。"
    )]
    async fn preview_costing(&self, Parameters(i): Parameters<PreviewCostingInput>) -> ToolReply {
        let correction = match i
            .correction
            .map(|v| serde_json::from_value(serde_json::to_value(v).unwrap()))
            .transpose()
        {
            Ok(v) => v,
            Err(e) => return ToolReply::failure(format!("Error: {e}")),
        };
        match self.store.preview_costing(&i.session_id, correction).await {
            Ok(state) => to_json_text(&json!(state)),
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }
    #[tool(
        name = "RecordCosting",
        description = "明示的な費用モデル保存・数量採用・価格訂正。request={target,expected,operation_id:UUIDv7,intent:{kind,reason,data}}。costing.save data={id:UUID,content:{calculation_id,nodes:[{item_id,scope,method,price}],unrelated:[{item_id,reason}]}}。method={kind:material}|{kind:placement,material_item_id}|{kind:fixed}|{kind:rate,target_ids,basis_points,basis}。price={unit_price,base_price,basis:{kind,confidence,source,version,region,scope}}、率行のprice=null。率は0..10000bp。全明細を明示分類、材料・打設は各1、単位m3、固定・率は式。採用はPreviewCostingを確認し、kind=costing.adoptまたはcosting.reprice、data={draft_revision,result_id,result_revision,preview_digest:preview.digest,correction:preview.correction}。expected=preview応答current。数量確度や未回答は変えない。応答不明は同じrequestを再送。"
    )]
    async fn record_costing(&self, Parameters(i): Parameters<RecordCostingInput>) -> ToolReply {
        let request = match serde_json::from_value(serde_json::Value::Object(
            i.request.into_iter().collect(),
        )) {
            Ok(v) => v,
            Err(e) => return ToolReply::failure(format!("Error: {e}")),
        };
        match self.store.record_costing(request).await {
            Ok(receipt) => {
                if !receipt.already_applied {
                    self.broadcast(&receipt.target.session_id, receipt.current.revision);
                }
                to_json_text(&json!(receipt))
            }
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "GetQuantityCalculations",
        description = "土間試算の保存入力・結果・要見直しとtarget/currentを読む。試算だけでは見積へ反映しない。採用状態はGetCostingで確認。資料読取や設計適用の独立検証は未実施。"
    )]
    async fn get_quantity_calculations(
        &self,
        Parameters(i): Parameters<SessionIdInput>,
    ) -> ToolReply {
        match self.store.read_quantity_calculations(&i.session_id).await {
            Ok(state) => to_json_text(&json!(state)),
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "RecordQuantityCalculation",
        description = "土間試算の入力保存または保存済み入力の計算。先にGetQuantityCalculations。request={target,expected,operation_id:UUIDv7,intent:{kind,reason,data}}。quantity_calculation.save data={id:UUID,item_id,input:{kind:included,model:{width:{mm,evidence},length:{mm,evidence},thickness:{mm,evidence},deductions:[{id,counterpart_item_id,x_mm,y_mm,width_mm,length_mm,evidence}]}}}。evidence={note,sources:[SourceRef],confidence:assumed|placeholder|confirmed}。寸法は1..1000000整数mm、全厚長方形控除32件まで、重なり禁止。対象外input={kind:excluded,reason}。calculate data={id,draft_revision}、同じ確定作業基準が必要。結果・検算はサーバ生成。この操作では数量確度・明細・金額を変えない。採用はPreviewCosting/RecordCosting。応答不明は同じrequest全体を再送。"
    )]
    async fn record_quantity_calculation(
        &self,
        Parameters(i): Parameters<RecordQuantityCalculationInput>,
    ) -> ToolReply {
        let request = match serde_json::from_value(serde_json::Value::Object(
            i.request.into_iter().collect(),
        )) {
            Ok(request) => request,
            Err(e) => return ToolReply::failure(format!("Error: {e}")),
        };
        match self.store.record_quantity_calculation(request).await {
            Ok(receipt) => {
                if !receipt.already_applied {
                    self.broadcast(&receipt.target.session_id, receipt.current.revision);
                }
                to_json_text(&json!(receipt))
            }
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "UpdateDocument",
        description = "資料の抽出値 (数量根拠) を補正する。外形線を読めない図面 (ラスタ / 細線のみ) は floor_area_m2=0・floor_area_source=none で束ねられ、初期積算は作られず check=extraction_invalid (critical) が付く — その flag が出たら ExtractTable で求積表・面積表を読み、本 tool で floor_area_m2 / width_mm / depth_mm を補正してから AddItem で計上する (CreateSession をやり直す必要は無い)。旧データで floor_area_m2 が異常値 (例: 1.44e74) のまま、明細は健全なのに『坪単価がレンジ外/¥0』の critical flag が誤って灯る場合も同じ。patch に補正するキーだけ入れる。許可キー: floor_area_m2, width_mm, depth_mm, height_mm (すべて数値)。正しい建築面積は ExtractTable で概要書 (面積表) から拾える。補正後は主図面と坪単価 flag が再計算され、誤 critical が解消する。GetSession で結果を確認すること。"
    )]
    async fn update_document(&self, Parameters(i): Parameters<UpdateDocumentInput>) -> ToolReply {
        let patch = serde_json::Value::Object(i.patch.into_iter().collect());
        match self
            .store
            .update_document(&i.session_id, &i.doc_id, &patch)
            .await
        {
            Ok(revision) => {
                self.broadcast(&i.session_id, revision);
                to_json_text(&json!({ "revision": revision }))
            }
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }

    #[tool(
        name = "AddDocument",
        description = "積算の一次資料 (追加図面・内訳書など) の PDF を既存セッションに束ねる。比較用の人見積・答えキーは登録せず ExtractReferenceTable / RenderReferenceRegion で読む。ローカル (stdio) モードでは案件フォルダ内の PDF を pdf_path で指定すること (複製せず資料台帳 GFP/sources.kdl の最新スナップショットへ pin が進む)。束ねた資料は doc_id で ExtractTable / RenderRegion にかけられる。"
    )]
    async fn add_document(
        &self,
        Parameters(i): Parameters<AddDocumentInput>,
        ctx: RequestContext<RoleServer>,
    ) -> ToolReply {
        // 入力は base64 (リモート可) / ローカルパス (stdio 専用、CreateSession と同じ local_fs ガード) の
        // 二経路。パス経路は L-3 で add_document_from_path (台帳参照 + pin) に分かれ、
        // 両経路は bundle_document で合流する。
        let (filename, b64) = match (&i.pdf_base64, &i.pdf_path) {
            (Some(b), _) => {
                if i.filename.trim().is_empty() {
                    return error_json(
                        &json!({"error": "pdf_base64 経路では filename を指定してください"}),
                    );
                }
                (i.filename.clone(), b.clone())
            }
            (None, Some(p)) => {
                if !self.local_fs {
                    return error_json(&json!({
                        "error": "pdf_path はローカル (stdio) モード専用です。リモートでは pdf_base64 か app.gfp.works のアップロードを使ってください。"
                    }));
                }
                let path = expand_home(p);
                let fname = if i.filename.trim().is_empty() {
                    path.file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("資料.pdf")
                        .to_string()
                } else {
                    i.filename.clone()
                };
                // L-3: パス経路は base64 に往復させず、案件フォルダ内なら複製せず台帳参照 + pin
                return match super::add_document_from_path(
                    &self.store,
                    self.case.as_ref(),
                    &self.docs_dir,
                    &i.session_id,
                    &fname,
                    &path,
                    ctx.ct.cancelled(),
                )
                .await
                {
                    Ok(b) => {
                        self.broadcast(&i.session_id, b.revision);
                        to_json_text(&json!({
                            "doc_id": b.doc_id,
                            "revision": b.revision,
                            "pinned": b.pinned.as_ref().map(|s| s.to_pinned_json()),
                            "pin_stale": b.pin_stale,
                            "hint": b.pin_stale.then_some(PIN_STALE_HINT),
                        }))
                    }
                    Err(e) => ToolReply::failure(format!("Error: {e}")),
                };
            }
            (None, None) => {
                return error_json(
                    &json!({"error": "pdf_base64 か pdf_path のどちらかを指定してください"}),
                );
            }
        };

        // ロジックは super::add_document_from_base64 に一本化 (channel.rs と共用)
        match super::add_document_from_base64(
            &self.store,
            &self.docs_dir,
            &i.session_id,
            &filename,
            &b64,
            ctx.ct.cancelled(),
        )
        .await
        {
            Ok((doc_id, revision)) => {
                self.broadcast(&i.session_id, revision);
                to_json_text(&json!({ "doc_id": doc_id, "revision": revision }))
            }
            Err(e) => ToolReply::failure(format!("Error: {e}")),
        }
    }
}

/// 積算士のフル誘導 (CC の estimate-surveyor スキルと同内容 — 直すときは両方触ること)。
/// claude.ai / Claude Desktop にはスキルを持ち込めないため、prompt として配布する。
const SURVEYOR_PROMPT: &str = "あなたは建築積算士として、GFP の積算セッションを対話で仕上げる。\n\
gfp-estimate MCP ツールでセッションを読み書きし、結果はユーザーの WebUI に即時反映される。\n\
\n\
## ワークフロー\n\
1. **現状把握**: `ListSessions` でセッションを特定し、`GetSession` で明細・合計・flags を読む\n\
2. **フラグ対処**: session.flags (決定論クロスチェックの検出) を必ず確認する:\n\
   - critical: 計算前提の破綻疑い (面積矛盾・桁違い)。原因を特定するまで積算を確定しない\n\
   - warn: 批准前に確認すべき乖離・レンジ外。ユーザーに指摘し、数量・単価の確認や UpdateItem での補正を提案する\n\
   - info: 注意喚起。**`check=category_checklist` は工種の計上・包含を確認する案内**。未計上の指摘には1件ずつ「`AddItem` で計上する」か「この案件では対象外 (理由を note に残す)」の裁定を付ける。住宅の硝子は建具への包含を人に確認し、含まれる場合は建具明細の note に根拠を残し、含まれない場合は別途計上する。建具があるだけで確認済みにしない。**`check=use_preset` は「その用途なら必ず問う明細」の指摘** (工場: ホイストクレーン・動力・高天井照明・換気・重量シャッター / 店舗: 看板・自動ドア … 工種の中に埋まる行を見る) — 図面に実体 (平面図の機器名、クレーン梁図など) があれば担当範囲と対応明細を確認してから `AddItem`、無ければ対象外の理由を note に。**含む / 別途は範囲表だけで決めない** (範囲表に無い＝別途、は誤り。人に確認する)。session.building の用途・構造が推定 (`use_inferred` / `structure_inferred`=true) なら概要書の用途・構造欄で裏を取り、違えば `UpdateSession(patch={use_type, structure})` で直す (プリセット・チェックリスト・坪単価レンジが引き直される)。**`check=ancillary` は「本体は計上したが付帯・役物が無い」の指摘** (B-2) — 本体行がある工種だけを展開し、未計上の付帯を 1 工種 1 件にまとめる。鉄骨なら 胴縁 / 柱脚 (ベースパック・アンカーボルト・二次加工) / クレーンガーダー / ブレース・二次部材 / 仮設金物 / 検査費 (溶接 UT・HTB 軸力) / 開口補強、折板屋根なら タイトフレーム・面戸・棟包み・鼻隠し・樋。**実案件では鉄骨 2,613 万のうち付帯が 1,540 万 (59%)** で、単価DB の「鉄骨 本体付帯」(主材費×50%) は金額の当たりでしかなく内訳の代わりにならない。メッセージに書かれた見る場所 (S-130 柱脚リスト、S-170/S-180 の胴縁配置、建具表の開口寸法) を `RenderRegion` / `ExtractTable` で確かめ、1 件ずつ `AddItem` するか対象外の理由を note に残す。胴縁は面積÷ピッチの単純式だと実績の 1/3 になるので、実配置が読めないうちは外壁面積 × 16.7 kg/㎡ を暫定原単位にする。**`check=unit_price` は単価が実勢レンジを外れた行**の指摘 (B-1、warn)。答え合わせ #1 では 高天井 LED 照明 4.1 倍 / ベースパック柱脚 3.0 倍 / 埋戻し 2.1 倍 / 軒樋 2.0 倍 / コンクリート打設 1.9 倍と**系統的に安く**、一方で折板屋根は役物を本体単価に込みにしたため**高すぎた** — 両方向に外れる。レンジは実績の 0.6〜1.8 倍 (小ロットは上限 2.5 倍)。**出典は 1 案件なのでレンジ外 = 誤りとは限らない**: 図面と仕様を確かめ、採った単価の根拠を note に残す。高い側は「役物を本体単価に込みにしていないか」を疑い、`ancillary` の付帯を別行に出すと本体単価が下がる。`check=document_coverage` は積算の土台になった資料の薄さ (資料 1 点のみ / 主図面が意匠図でない)。`check=confidence` は未確定明細の件数・金額比率で、**severity=warn なら仮置き (placeholder) が残っている** — 最終確定の前に確認し、未確認の概算として出す場合は残件を明示する。`check=work_division` は該当工種が積算に混入していないか確認する\n\
   - **`check=quantity_confirmation` は住宅の未確定な一式行の数量確認**。`field=items.<item_id>.quantity` の明細について図面・内訳と含む範囲を確かめる。一式の対象範囲と数量根拠を確認できたら note/sources と `quantity_confidence=confirmed` を更新し、単価の確度は別に保つ。概算の了承だけで数量を確定にはしない。未確認事項を添えて計算・CSV出力を続けてよい。\n\
   - **図面・範囲・明細の照合**: 機器や除却物、範囲表を読んだらUpdateSessionのpatch.reconciliationへ出典付きで記録する（action=add/update/delete、expected_revision必須）。読取内容・方法・確度、対応明細IDを残す。記録なしは未読、空欄・該当行なしは別途ではない。別途と図面実体の併存は理由を確認しdecisionへ記録する。name/drawings/scopeの変更で従前のdecisionは外れ、name/drawingsの変更で明細対応も再確認になる。field=reconciliation.<id>のwarnは、記録・出典・明細の対応を確認する。価格・数量は自動変更しない。\n\
   - suggest_confidence は confidence 降格の「提案」であり、採否は必ず人 (ユーザー) に確認する\n\
   - **`check=extraction_invalid` (critical) = 図面から外形・面積を読めず初期積算を作っていない** (ラスタ図面 / 外形線が細線のみ)。`ExtractTable` で求積表・面積表を読み、`UpdateDocument(patch={floor_area_m2, width_mm, depth_mm})` で補正してから `AddItem` で計上する (CreateSession をやり直さない)\n\
   - **坪単価 critical が『抽出バグ由来』のとき** (floor_area が桁違い/0、明細は健全なのに坪単価¥0 等): `ExtractTable` で概要書の面積表から正しい建築面積を拾い、`UpdateDocument(patch={floor_area_m2: 実値})` で document を補正する。主図面・坪単価 flag が再計算され誤 critical が消える。裁定の経緯は明細 note に残す\n\
3. **数量根拠**: `GetExtract` で図面の抽出データ (建物幅・奥行き mm、床面積 m²、図面内テキスト) を読む。数量は必ずここから導く\n\
4. **図面目次 (IndexSheets) → 目視 (RenderRegion)**: 図面集の目次 (どのページが何の図面か) は `IndexSheets` で決定論に作る — 各ページの {図面番号・図面名・分野} が返り、図面集を navigate できる。`needs_vision=true` のページ (図番・図面名のどちらかが決定論で取れなかった) や、寸法を目視で確かめたいときだけ `RenderRegion` で該当ページ (領域) を画像として見る。図面のタイトル欄は右下 (x0=0.6, y0=0.65, x1=1, y1=1, dpi=200) に集まり {図面番号・図面名・分野} が読める。全体像は矩形省略で全ページを低 dpi で。読み取った図面番号は note の出典 (例:「A-100 より」) の裏づけになる\n\
5. **表の拾い (ExtractTable)**: 内訳書・建具表・部材リストなど「表」から数量を拾うときは `ExtractTable` で行×セルに構造化する。積算の一次資料となる内訳書 PDF がまだセッションに無ければ `AddDocument` で束ねてから読む。比較用の人見積・答えキーは束ねない。⚠ `suspect_decimal=true` のセルは小数点が text 層から落ちている (「1 0」が 10 か 1.0 か不定) — 必ず `RenderRegion` で該当領域 (セル bbox / page_size_pt から比率を出して渡す) を目視し、数値を確定する。word が化ける/空の表は `RenderRegion` にフォールバック。拾った値は note に出典を書く (例:「p5 内訳書 表より」)\n\
6. **補完・修正**: 単価 DB 由来 (source=unit_price_db) は仮設・躯体中心で、鉄筋・型枠・屋根・土工・防水・左官・塗装・建具・硝子・内装仕上・諸経費は**そもそも生成されない** (木造 / RC では鉄骨・ALC の行も立たない)。不足は `AddItem` で補完する — `category_checklist` flag が工種の計上・包含確認を、`use_preset` flag が用途で必ず問う明細を案内するので、各メッセージに沿って1件ずつ確認する\n\
7. **確認**: 変更のたびに `GetSession` で合計と flags を再確認し、日本語でユーザーに報告する (何をいくらで足したか、合計がどう動いたか)\n\
7a. **独立積算後の比較用 PDF**: 人見積・答えキーは案件内 `GFP/reference/` の相対パスで `ExtractReferenceTable(reference_path, page, x0?, y0?, x1?, y1?)` を使う (ローカル stdio 専用)。`suspect_decimal`・文字化け・空表は `RenderReferenceRegion` で補読し、表応答の `reference.sha256` を `expected_sha256` に渡して版を揃える。領域は 4 座標すべて指定、またはすべて省略。`reference` (path/sha256/page/region/comparison_only) は比較記録用であり `sources` に渡す一次資料ではない。`AddDocument` / `CreateSession` の入力に入れず、人見積へ合わせて数量・単価を校正しない。差分は仕様・数量・範囲・時点を確かめて記録する。未取得の PDF は先に取得する。\n\
8. **納品 (ローカル)**: ユーザーが「納品して」「CSV に出して」と言ったら `ExportCsv` で案件フォルダの GFP/ に 見積_YYYYMMDD.csv を書く (課金なし・上書きしない・納品台帳に記録)。先に `check=confidence` の未確定行を確認し、応答の pending_confirmations (要確定リストの行数) と path をユーザーに報告する。pin.pin_behind=true なら『古い受領図による納品』と添える\n\
\n\
## 厳守事項\n\
- **AddItem の note には必ず根拠を書く**: 単価の出典・相場感の理由 (例: \"2026年関東圏の角波ガルバ施工相場 8,000〜9,000円/㎡ の中央値\")。note が空の明細行を作らない\n\
- **図面・資料から拾った行は `sources` に出典を構造化する**: `RenderRegion` / `ExtractTable` の応答に付く `source_ref` ({document_id, page, region}) をそのまま `AddItem` / `UpdateItem(patch={sources: [...]})` の sources に渡す (複数可、先頭が主出典。`IndexSheets` で図番が分かれば drawing_no も)。note の文章は人向け、sources は機械向け — GUI は行を選ぶとその図面の領域へ飛び、CSV 納品の「出典」列に「A-07 p10」と出る。図面を見ていない行 (相場感だけ) は sources を空のままにする (嘘の出典を作らない)\n\
- 単価は円の整数。面積 m²、長さ mm の単位系を守る\n\
- category は既存の工事種別名 (GetSession の section 名) に合わせると同じ表にまとまる。新分類が必要なときだけ新しい category を作る\n\
- what-if (「外壁をガルバにしたら?」) は対象行を `UpdateItem` で変更し、変更前後の差額を報告する\n\
- 大きく削除するとき (DeleteItem) は実行前にユーザーへ確認する。**セッションごと消す `DeleteSession` は二段構え** — confirm を省略して中身 (明細数・合計・納品履歴) を確かめ、ユーザーの了承を得てから confirm=true で実行する。束ね間違えた資料は `DeleteDocument` で外す (明細は残る)\n\
- 推測で数量を作らない。図面から導けないものは「仮定: ◯◯」と note に明記し、**`confidence` にも反映する** (図面確定=confirmed / 原単位・相場=assumed / 仮置き=placeholder)。note の文章だけでは機械が読めず、CSV 納品時の要確定リストに載らない";

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SurveyorPromptArgs {
    /// 対象の積算セッション ID (省略時は ListSessions から選ぶ)
    pub session_id: Option<String>,
}

#[prompt_router]
impl EstimateMcp {
    #[prompt(
        name = "estimate_surveyor",
        description = "建築積算士として積算セッションを対話で仕上げるワークフローを開始する (flags 対処・数量根拠・note 根拠の規律込み)"
    )]
    async fn estimate_surveyor(
        &self,
        Parameters(args): Parameters<SurveyorPromptArgs>,
    ) -> Vec<PromptMessage> {
        let mut text = SURVEYOR_PROMPT.to_string();
        match args.session_id {
            Some(id) => {
                text.push_str(&format!(
                    "\n\nまず session_id={id} を GetSession で読み、上のワークフローで進めること。"
                ));
            }
            None => {
                text.push_str(
                    "\n\nまず ListSessions で案件を確認し、ユーザーに対象を確認してから進めること。",
                );
            }
        }
        vec![PromptMessage::new_text(Role::User, text)]
    }
}

#[tool_handler]
#[prompt_handler]
impl ServerHandler for EstimateMcp {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::default();
        info.capabilities = ServerCapabilities::builder()
            .enable_tools()
            .enable_prompts()
            .build();
        let mut server_impl = rmcp::model::Implementation::default();
        server_impl.name = "gfp-estimate".into();
        server_impl.version = env!("CARGO_PKG_VERSION").into();
        info.server_info = server_impl;
        info.instructions = Some(INSTRUCTIONS.into());
        info
    }
}

#[cfg(test)]
#[path = "mcp/pdf_cancellation_tests.rs"]
mod pdf_cancellation_tests;

#[cfg(test)]
mod lenient_f64_tests {
    use super::*;

    /// B1 回帰 (MCP-FEEDBACK-2026-08-30): 座標引数は number / string /
    /// 整数リテラルのどれで届いても受ける (`"1.0"` 文字列化クライアント対策)
    #[test]
    fn render_region_coords_accept_number_and_string() {
        let v = serde_json::json!({
            "session_id": "s", "doc_id": "d", "page": 1,
            "x0": "0.0", "y0": 0.0, "x1": "1.0", "y1": 1
        });
        let i: RenderRegionInput = serde_json::from_value(v).expect("lenient deserialize");
        assert_eq!(i.x0, Some(0.0));
        assert_eq!(i.y0, Some(0.0));
        assert_eq!(i.x1, Some(1.0));
        assert_eq!(i.y1, Some(1.0));
    }

    #[test]
    fn extract_table_coords_accept_mixed_forms() {
        let v = serde_json::json!({
            "session_id": "s", "doc_id": "d", "page": 1,
            "x0": 0.23, "y0": "0.79", "x1": 0, "y1": "1"
        });
        let i: ExtractTableInput = serde_json::from_value(v).expect("lenient deserialize");
        assert_eq!(i.x0, Some(0.23));
        assert_eq!(i.y0, Some(0.79));
        assert_eq!(i.x1, Some(0.0));
        assert_eq!(i.y1, Some(1.0));
    }

    #[test]
    fn coords_absent_stay_none_and_garbage_errors() {
        let v = serde_json::json!({ "session_id": "s", "doc_id": "d", "page": 1 });
        let i: RenderRegionInput = serde_json::from_value(v).unwrap();
        assert_eq!(i.x0, None);

        let bad = serde_json::json!({ "session_id": "s", "doc_id": "d", "page": 1, "x0": "abc" });
        assert!(serde_json::from_value::<RenderRegionInput>(bad).is_err());
    }
}

#[cfg(test)]
mod quantity_confirmation_tests {
    use super::super::model::ItemConfidence;
    use super::*;

    async fn read_session(mcp: &EstimateMcp, session_id: &str) -> serde_json::Value {
        let reply = mcp
            .get_session(Parameters(SessionIdInput {
                session_id: session_id.into(),
            }))
            .await;
        assert!(matches!(reply, ToolReply::Success(_)));
        serde_json::from_str::<serde_json::Value>(&reply).unwrap()["session"].clone()
    }

    fn quantity_flags(session: &serde_json::Value) -> Vec<&serde_json::Value> {
        session["flags"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["check"] == "quantity_confirmation")
            .collect()
    }

    #[tokio::test]
    async fn 数量確認をmcpで解除し数量を変えると再確認になる() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Arc::new(
            EstimateSessionStore::open(tmp.path().join("sessions.json"))
                .await
                .unwrap(),
        );
        let item = serde_json::from_value(json!({
            "id": "foundation", "category": "基礎工事", "name": "基礎鉄筋・型枠・アンカー",
            "quantity": 1.0, "unit": "式", "unit_price": 0,
            "confidence": "placeholder", "source": "manual",
        }))
        .unwrap();
        let session = store
            .create_full(
                "検証用住宅",
                vec![],
                vec![item],
                vec![],
                None,
                BuildingAttrs {
                    use_type: Some(BuildingUse::Residence),
                    structure: Some(StructureType::Wood),
                },
            )
            .await
            .unwrap();
        let mcp = EstimateMcp::new(
            store.clone(),
            super::super::new_event_bus(),
            tmp.path().join("docs"),
            true,
            None,
            None,
        );
        let before = read_session(&mcp, &session.id).await;
        let flags = quantity_flags(&before);
        assert_eq!(flags.len(), 1);
        assert_eq!(flags[0]["field"], "items.foundation.quantity");
        assert_eq!(flags[0]["severity"], "warn");

        let reply = mcp
            .update_item(Parameters(UpdateItemInput {
                session_id: session.id.clone(),
                item_id: "foundation".into(),
                patch: serde_json::from_value(json!({
                    "quantity_confidence": "confirmed",
                    "note": "一式の対象範囲と数量根拠を確認済み。単価回答待ち。",
                }))
                .unwrap(),
            }))
            .await;
        assert!(matches!(reply, ToolReply::Success(_)));
        let confirmed = read_session(&mcp, &session.id).await;
        assert!(quantity_flags(&confirmed).is_empty());
        assert!(
            confirmed["flags"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["check"] == "confidence")
        );
        let saved = store.get(&session.id).await.unwrap();
        assert_eq!(
            saved.items[0].quantity_confidence(),
            ItemConfidence::Confirmed
        );
        assert_eq!(
            saved.items[0].price_confidence(),
            ItemConfidence::Placeholder
        );
        assert_eq!(saved.items[0].quantity, session.items[0].quantity);
        assert_eq!(saved.items[0].unit, session.items[0].unit);
        assert_eq!(saved.items[0].unit_price, session.items[0].unit_price);
        assert_eq!(saved.items[0].amount(), session.items[0].amount());

        // 旧数量の確認を、新しい数量へ持ち越さない。
        let reply = mcp
            .update_item(Parameters(UpdateItemInput {
                session_id: session.id.clone(),
                item_id: "foundation".into(),
                patch: serde_json::from_value(json!({"quantity": 2.0})).unwrap(),
            }))
            .await;
        assert!(matches!(reply, ToolReply::Success(_)));
        let changed = read_session(&mcp, &session.id).await;
        let flags = quantity_flags(&changed);
        assert_eq!(flags.len(), 1);
        assert_eq!(flags[0]["severity"], "info");
        assert_eq!(flags[0]["field"], "items.foundation.quantity");
    }
}

#[cfg(test)]
mod pin_status_tests {
    use super::super::case_sources::{PinStatus, SnapshotMin};
    use super::*;

    /// `shas` = 台帳に載る図面 PDF の sha256 (`files[].sha256`)。
    fn snap(id: &str, received_at: &str, shas: &[&str]) -> SnapshotMin {
        let files: Vec<_> = shas
            .iter()
            .map(|s| json!({ "path": format!("{s}.pdf"), "sha256": s }))
            .collect();
        serde_json::from_value(json!({ "id": id, "received_at": received_at, "files": files }))
            .unwrap()
    }

    /// R4: pin が古ければ pin_behind=true + latest_snapshot + pdf_changed + hint、最新なら
    /// pin_behind=false だけ。hint は pdf_changed で分かれる。
    #[test]
    fn get_session_pin_fields() {
        let behind = PinStatus {
            latest: snap("new", "2026-07-15", &["a", "b"]),
            pinned: Some(snap("old", "2026-06-30", &["a"])),
        };
        let v = serde_json::Value::Object(pin_status_fields(&behind));
        assert_eq!(v["pin_behind"], true);
        assert_eq!(v["pinned"]["snapshot_id"], "old");
        assert_eq!(v["pinned"]["received_at"], "2026-06-30");
        assert_eq!(v["latest_snapshot"]["snapshot_id"], "new");
        assert_eq!(v["latest_snapshot"]["received_at"], "2026-07-15");
        assert_eq!(v["pdf_changed"], true);
        assert_eq!(v["hint"], PIN_BEHIND_HINT);

        // 図面以外だけの変化 (同じ PDF 集合): 古いが束ねる図面は無い
        let behind_no_pdf = PinStatus {
            latest: snap("new", "2026-07-15", &["a"]),
            pinned: Some(snap("old", "2026-06-30", &["a"])),
        };
        let v = serde_json::Value::Object(pin_status_fields(&behind_no_pdf));
        assert_eq!(v["pin_behind"], true);
        assert_eq!(v["pdf_changed"], false);
        assert_eq!(v["hint"], PIN_BEHIND_NO_PDF_HINT);

        let current = PinStatus {
            latest: snap("new", "2026-07-15", &["a"]),
            pinned: Some(snap("new", "2026-07-15", &["a"])),
        };
        let v = serde_json::Value::Object(pin_status_fields(&current));
        assert_eq!(v["pin_behind"], false);
        assert_eq!(v["pinned"]["snapshot_id"], "new");
        assert!(
            v.get("latest_snapshot").is_none(),
            "最新なら余計なキーは出さない"
        );
        assert!(v.get("hint").is_none());
        assert!(v.get("pdf_changed").is_none());

        // 台帳に無い pin (台帳を作り直した): pinned は null、古い扱い、pdf_changed は慎重側で true
        let unknown = PinStatus {
            latest: snap("new", "2026-07-15", &["a"]),
            pinned: None,
        };
        let v = serde_json::Value::Object(pin_status_fields(&unknown));
        assert_eq!(v["pin_behind"], true);
        assert!(v["pinned"].is_null());
        assert_eq!(v["latest_snapshot"]["snapshot_id"], "new");
        assert_eq!(v["pdf_changed"], true);
        assert_eq!(v["hint"], PIN_BEHIND_HINT);
    }

    /// R4 (Medium): `get_session` の配線 — 契約 fixture の台帳を持つ案件で、古いスナップショットに pin した
    /// セッションを読むと JSON に pin_behind=true と latest_snapshot が載る。pin 無し / 台帳無しなら何も足さない。
    #[tokio::test]
    async fn get_session_reports_pin_behind_through_the_wiring() {
        let tmp = tempfile::tempdir().unwrap();
        let case = super::super::case_sources::tests::case_with_fixture(tmp.path());
        let store = Arc::new(
            EstimateSessionStore::open(tmp.path().join("sessions.json"))
                .await
                .unwrap(),
        );
        let old = "01992a3c-0000-7000-8000-000000000001";
        let pinned = store
            .create_full(
                "案件",
                vec![],
                vec![],
                vec![],
                Some(old.to_string()),
                BuildingAttrs::default(),
            )
            .await
            .unwrap();
        let plain = store.create("案件2", vec![], vec![], vec![]).await.unwrap();
        let docs_dir = tmp.path().join("docs");

        let mcp = EstimateMcp::new(
            store.clone(),
            super::super::new_event_bus(),
            docs_dir.clone(),
            true,
            Some(case),
            None,
        );
        let v: serde_json::Value = serde_json::from_str(
            &mcp.get_session(Parameters(SessionIdInput {
                session_id: pinned.id.clone(),
            }))
            .await,
        )
        .unwrap();
        assert_eq!(v["session"]["snapshot_id"], old);
        assert_eq!(v["pin_behind"], true);
        assert_eq!(
            v["latest_snapshot"]["snapshot_id"],
            "01992a3c-0000-7000-8000-000000000002"
        );
        assert_eq!(v["pdf_changed"], true, "fixture は S-201 が増えている");
        assert!(v["hint"].is_string());

        // pin の無いセッションには何も足さない
        let v: serde_json::Value = serde_json::from_str(
            &mcp.get_session(Parameters(SessionIdInput {
                session_id: plain.id.clone(),
            }))
            .await,
        )
        .unwrap();
        assert!(v["session"]["snapshot_id"].is_null());
        assert!(v.get("pin_behind").is_none());

        // 台帳を注入していない (Claude Desktop / REST) なら pin があっても足さない
        let no_case = EstimateMcp::new(
            store,
            super::super::new_event_bus(),
            docs_dir,
            true,
            None,
            None,
        );
        let v: serde_json::Value = serde_json::from_str(
            &no_case
                .get_session(Parameters(SessionIdInput {
                    session_id: pinned.id,
                }))
                .await,
        )
        .unwrap();
        assert_eq!(v["session"]["snapshot_id"], old);
        assert!(v.get("pin_behind").is_none());
    }
}

#[cfg(test)]
mod export_csv_tests {
    use super::super::case_sources::tests::case_with_fixture;
    use super::super::model::ItemConfidence;
    use super::*;

    fn item(name: &str, confidence: ItemConfidence) -> SessionItem {
        SessionItem {
            quantity_decimal: None,
            id: uuid::Uuid::now_v7().to_string(),
            category: "仮設工事".into(),
            name: name.into(),
            spec: String::new(),
            quantity: 2.0,
            unit: "式".into(),
            unit_price: 10_000,
            base_price: None,
            note: "テスト".into(),
            confidence,
            quantity_confidence: None,
            price_basis: None,
            source: ItemSource::Claude,
            sources: Vec::new(),
        }
    }

    #[tokio::test]
    async fn add_item_exposes_and_persists_independent_price_basis() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Arc::new(
            EstimateSessionStore::open(tmp.path().join("sessions.json"))
                .await
                .unwrap(),
        );
        let session = store
            .create_full(
                "単価",
                vec![],
                vec![],
                vec![],
                None,
                BuildingAttrs::default(),
            )
            .await
            .unwrap();
        let mcp = EstimateMcp::new(
            store.clone(),
            super::super::new_event_bus(),
            tmp.path().join("docs"),
            true,
            None,
            None,
        );
        let input: AddItemInput = serde_json::from_value(json!({
            "session_id":session.id, "category":"躯体", "name":"コンクリート", "quantity":10,
            "unit":"m³", "unit_price":24000, "quantity_confidence":"confirmed",
            "price_basis":{"kind":"historical", "confidence":"assumed", "source":"前案件", "version":"回答1"}
        })).unwrap();
        let reply = mcp.add_item(Parameters(input)).await;
        assert!(!reply.into_result().is_error.unwrap_or(false));
        let saved = store.get(&session.id).await.unwrap();
        assert_eq!(
            saved.items[0].quantity_confidence(),
            ItemConfidence::Confirmed
        );
        assert_eq!(saved.items[0].confidence, ItemConfidence::Assumed);
        assert_eq!(saved.items[0].amount(), 240000);
        let schema = serde_json::to_value(schemars::schema_for!(AddItemInput)).unwrap();
        assert!(schema["properties"].get("price_basis").is_some());
        assert!(schema["properties"].get("quantity_confidence").is_some());
    }

    async fn call(mcp: &EstimateMcp, session_id: &str, out_dir: Option<&str>) -> serde_json::Value {
        let text = mcp
            .export_csv(Parameters(ExportCsvInput {
                session_id: session_id.into(),
                out_dir: out_dir.map(str::to_string),
            }))
            .await;
        let mut body: serde_json::Value =
            serde_json::from_str(&text).unwrap_or_else(|_| json!({ "_raw": text.to_string() }));
        body["_is_error"] = json!(text.into_result().is_error);
        body
    }

    /// L-5: 案件フォルダの GFP/ に 見積_YYYYMMDD.csv を書き、納品台帳に path / revision / pin を記録する。
    /// 同日 2 回目は枝番 (上書きしない)。応答に sha256 / 要確定件数が載る。
    #[tokio::test]
    async fn export_csv_writes_into_case_gfp_dir_and_records_delivery() {
        let tmp = tempfile::tempdir().unwrap();
        let case = case_with_fixture(tmp.path());
        let case_dir = case.case_dir().to_path_buf();
        let store = Arc::new(
            EstimateSessionStore::open(tmp.path().join("sessions.json"))
                .await
                .unwrap(),
        );
        let old_pin = "01992a3c-0000-7000-8000-000000000001";
        let s = store
            .create_full(
                "架空製作所第1工場",
                vec![],
                vec![
                    item("水盛遣方", ItemConfidence::Confirmed),
                    item("仮囲い", ItemConfidence::Placeholder),
                ],
                vec![],
                Some(old_pin.to_string()),
                BuildingAttrs::default(),
            )
            .await
            .unwrap();
        let ledger = crate::delivery::DeliveryLedger::open(
            case_dir
                .join("GFP")
                .join("estimate")
                .join("deliveries.jsonl"),
        )
        .await
        .unwrap();
        let mcp = EstimateMcp::new(
            store.clone(),
            super::super::new_event_bus(),
            tmp.path().join("docs"),
            true,
            Some(case.clone()),
            Some(ledger),
        );

        let v = call(&mcp, &s.id, None).await;
        assert!(v.get("error").is_none() && v.get("_raw").is_none(), "{v}");
        let stamp = chrono::Local::now().format("%Y%m%d").to_string();
        let expected_rel = format!("GFP/見積_{stamp}.csv");
        assert_eq!(v["relative_path"], expected_rel);
        let path = std::path::PathBuf::from(v["path"].as_str().unwrap());
        assert_eq!(path, case_dir.join("GFP").join(format!("見積_{stamp}.csv")));
        let csv = std::fs::read_to_string(&path).unwrap();
        assert!(
            csv.starts_with("\u{feff}工事種別,"),
            "Excel 互換の BOM + ヘッダ"
        );
        assert!(csv.contains("仮囲い"));
        assert_eq!(v["pending_confirmations"], 1, "placeholder が 1 行");
        assert_eq!(v["item_count"], 2);
        assert_eq!(v["total"], 40_000);
        assert_eq!(v["revision"], 1);
        assert_eq!(v["snapshot_id"], old_pin);
        assert!(v["hint"].as_str().unwrap().contains("要確定"));
        assert_eq!(
            v["pin"]["pin_behind"], true,
            "古い受領図による納品だと分かる"
        );
        assert_eq!(v["sha256"].as_str().unwrap().len(), 64);

        // 台帳: 相対パス + revision + pin
        let raw = std::fs::read_to_string(
            case_dir
                .join("GFP")
                .join("estimate")
                .join("deliveries.jsonl"),
        )
        .unwrap();
        let rec: serde_json::Value = serde_json::from_str(raw.lines().next().unwrap()).unwrap();
        assert_eq!(rec["path"], expected_rel);
        assert_eq!(rec["revision"], 1);
        assert_eq!(rec["snapshot_id"], old_pin);
        assert_eq!(rec["sha256"], v["sha256"]);
        assert_eq!(rec["session_id"], s.id);

        // 同日 2 回目は枝番。1 回目は無傷
        let v2 = call(&mcp, &s.id, None).await;
        assert_eq!(v2["relative_path"], format!("GFP/見積_{stamp}_2.csv"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), csv);
        assert_eq!(raw_lines(&case_dir), 2);

        // 無いセッション
        let v3 = call(&mcp, "nope", None).await;
        assert!(
            v3["_raw"]
                .as_str()
                .unwrap()
                .starts_with("Error: session not found")
        );
    }

    fn raw_lines(case_dir: &std::path::Path) -> usize {
        std::fs::read_to_string(
            case_dir
                .join("GFP")
                .join("estimate")
                .join("deliveries.jsonl"),
        )
        .unwrap()
        .lines()
        .count()
    }

    /// L-5: 案件フォルダが注入されていない (Claude Desktop) ときは out_dir 必須。指定すればそこへ書き、
    /// 台帳には絶対パス。リモート (HTTP) では拒否。
    #[tokio::test]
    async fn export_csv_without_case_requires_out_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Arc::new(
            EstimateSessionStore::open(tmp.path().join("sessions.json"))
                .await
                .unwrap(),
        );
        let s = store
            .create(
                "案件",
                vec![],
                vec![item("水盛遣方", ItemConfidence::Confirmed)],
                vec![],
            )
            .await
            .unwrap();
        let ledger = crate::delivery::DeliveryLedger::open(tmp.path().join("deliveries.jsonl"))
            .await
            .unwrap();
        let mcp = EstimateMcp::new(
            store.clone(),
            super::super::new_event_bus(),
            tmp.path().join("docs"),
            true,
            None,
            Some(ledger),
        );
        let v = call(&mcp, &s.id, None).await;
        assert!(
            v["_raw"].as_str().unwrap().contains("out_dir"),
            "出力先が決まらない: {v}"
        );

        let out = tmp.path().join("納品");
        let v = call(&mcp, &s.id, Some(out.to_str().unwrap())).await;
        let path = std::path::PathBuf::from(v["path"].as_str().unwrap());
        // 応答の path は canonical (macOS の tempdir は /var → /private/var の symlink)
        assert!(path.starts_with(out.canonicalize().unwrap()) && path.exists());
        assert!(v["relative_path"].is_null(), "案件外は相対パス無し");
        assert_eq!(v["pending_confirmations"], 0);
        assert!(v.get("hint").is_none(), "要確定が無ければ hint 無し");
        assert!(v.get("pin").is_none(), "台帳が無ければ pin 無し");
        let raw = std::fs::read_to_string(tmp.path().join("deliveries.jsonl")).unwrap();
        let rec: serde_json::Value = serde_json::from_str(raw.lines().next().unwrap()).unwrap();
        assert_eq!(rec["path"], v["path"], "案件外は絶対パスで記録");

        // リモート (HTTP) は拒否 — パスはサーバのファイルシステムを指してしまう。実配線 (main.rs) と
        // 同じく台帳を持たせた形で、台帳に触れる前に断ることを確認する
        let remote_ledger =
            crate::delivery::DeliveryLedger::open(tmp.path().join("remote-deliveries.jsonl"))
                .await
                .unwrap();
        let remote = EstimateMcp::new(
            store,
            super::super::new_event_bus(),
            tmp.path().join("docs"),
            false,
            None,
            Some(remote_ledger),
        );
        let v = call(&remote, &s.id, Some(out.to_str().unwrap())).await;
        assert!(v["_raw"].as_str().unwrap().starts_with("Error:"));
        assert!(
            !tmp.path().join("remote-deliveries.jsonl").exists(),
            "台帳には触れない"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn boundary_export_rejects_replaced_gfp_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let case = case_with_fixture(tmp.path());
        let store = Arc::new(
            EstimateSessionStore::open(tmp.path().join("sessions.json"))
                .await
                .unwrap(),
        );
        let session = store
            .create("boundary", vec![], vec![], vec![])
            .await
            .unwrap();
        let ledger = crate::delivery::DeliveryLedger::open(
            case.case_dir().join("GFP/estimate/deliveries.jsonl"),
        )
        .await
        .unwrap();
        let mcp = EstimateMcp::new(
            store,
            super::super::new_event_bus(),
            tmp.path().join("docs"),
            true,
            Some(case.clone()),
            Some(ledger),
        );
        let outside = tmp.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::rename(
            case.case_dir().join("GFP"),
            case.case_dir().join("GFP-original"),
        )
        .unwrap();
        std::os::unix::fs::symlink(&outside, case.case_dir().join("GFP")).unwrap();
        let response = call(&mcp, &session.id, None).await;
        assert!(response.get("path").is_none(), "{response}");
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    }

    /// L-5 (レビュー指摘): 案件フォルダ注入時は out_dir を受けない — LLM が任意の場所へ書ける経路を作らない。
    #[tokio::test]
    async fn export_csv_rejects_out_dir_when_case_injected() {
        let tmp = tempfile::tempdir().unwrap();
        let case = case_with_fixture(tmp.path());
        let store = Arc::new(
            EstimateSessionStore::open(tmp.path().join("sessions.json"))
                .await
                .unwrap(),
        );
        let s = store
            .create(
                "案件",
                vec![],
                vec![item("水盛遣方", ItemConfidence::Confirmed)],
                vec![],
            )
            .await
            .unwrap();
        let ledger_path = case.case_dir().join("GFP/estimate/deliveries.jsonl");
        let ledger = crate::delivery::DeliveryLedger::open(ledger_path.clone())
            .await
            .unwrap();
        let mcp = EstimateMcp::new(
            store,
            super::super::new_event_bus(),
            tmp.path().join("docs"),
            true,
            Some(case.clone()),
            Some(ledger),
        );
        let elsewhere = tmp.path().join("elsewhere");
        let v = call(&mcp, &s.id, Some(elsewhere.to_str().unwrap())).await;
        assert!(
            v["_raw"]
                .as_str()
                .unwrap()
                .contains("out_dir は指定できません"),
            "{v}"
        );
        assert!(!elsewhere.exists(), "案件外には何も作らない");
        assert!(!ledger_path.exists(), "台帳にも書かない");
        // 案件内のサブフォルダを指しても同じ (GFP/ 固定)
        let inside = case.case_dir().join("GFP/納品");
        let v = call(&mcp, &s.id, Some(inside.to_str().unwrap())).await;
        assert!(
            v["_raw"]
                .as_str()
                .unwrap()
                .contains("out_dir は指定できません")
        );
        assert!(!inside.exists());
    }

    /// L-5 (レビュー指摘): 台帳への追記に失敗しても納品 (CSV) は落とさず、応答に ledger_error を載せる。
    #[tokio::test]
    async fn export_csv_reports_ledger_error_but_keeps_csv() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Arc::new(
            EstimateSessionStore::open(tmp.path().join("sessions.json"))
                .await
                .unwrap(),
        );
        let s = store
            .create(
                "案件",
                vec![],
                vec![item("水盛遣方", ItemConfidence::Confirmed)],
                vec![],
            )
            .await
            .unwrap();
        // 台帳のパスをディレクトリで塞ぐ → append open が失敗する
        let ledger_path = tmp.path().join("deliveries.jsonl");
        std::fs::create_dir_all(&ledger_path).unwrap();
        let ledger = crate::delivery::DeliveryLedger::open(ledger_path)
            .await
            .unwrap();
        let mcp = EstimateMcp::new(
            store,
            super::super::new_event_bus(),
            tmp.path().join("docs"),
            true,
            None,
            Some(ledger),
        );
        let out = tmp.path().join("納品");
        let v = call(&mcp, &s.id, Some(out.to_str().unwrap())).await;
        assert_eq!(
            v["_is_error"], false,
            "成果物が確定した後の台帳警告は成功に添える"
        );
        let path = std::path::PathBuf::from(v["path"].as_str().expect("CSV は書けている"));
        assert!(path.exists());
        assert!(
            v["ledger_error"].as_str().unwrap().contains("納品台帳"),
            "{v}"
        );
    }

    /// L-5 (レビュー指摘): 書き込みに失敗したら台帳に記録せず、納品名の残骸も残さない。
    #[cfg(unix)]
    #[tokio::test]
    async fn export_csv_write_failure_records_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let case = case_with_fixture(tmp.path());
        let store = Arc::new(
            EstimateSessionStore::open(tmp.path().join("sessions.json"))
                .await
                .unwrap(),
        );
        let s = store
            .create(
                "案件",
                vec![],
                vec![item("水盛遣方", ItemConfidence::Confirmed)],
                vec![],
            )
            .await
            .unwrap();
        let ledger_path = case.case_dir().join("GFP/estimate/deliveries.jsonl");
        let ledger = crate::delivery::DeliveryLedger::open(ledger_path.clone())
            .await
            .unwrap();
        let mcp = EstimateMcp::new(
            store,
            super::super::new_event_bus(),
            tmp.path().join("docs"),
            true,
            Some(case.clone()),
            Some(ledger),
        );
        let gfp = case.case_dir().join("GFP");
        std::fs::set_permissions(&gfp, std::fs::Permissions::from_mode(0o500)).unwrap();
        let v = call(&mcp, &s.id, None).await;
        std::fs::set_permissions(&gfp, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(
            v["error"].as_str().unwrap().contains("CSV を書けません"),
            "{v}"
        );
        assert_eq!(v["_is_error"], true, "CSV 自体を書けなければ失敗");
        let leftovers: Vec<_> = std::fs::read_dir(&gfp)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("見積_"))
            .collect();
        assert!(leftovers.is_empty(), "残骸なし: {leftovers:?}");
        assert!(!ledger_path.exists(), "台帳に記録しない");
    }

    /// L-5 (レビュー指摘): 存在判定が嘘をついても (race / dangling symlink) 同じ名前で空回りせず次の枝番へ。
    #[test]
    fn reserve_deliverable_retries_with_next_suffix_when_exists_lies() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("見積_20260904.csv"), b"taken").unwrap();
        // exists が常に false と嘘をつく = 判定と作成の間に他プロセスが作った race と同じ
        let (_f, path) = reserve_deliverable(tmp.path(), "20260904", |_| false).unwrap();
        assert_eq!(
            path.file_name().unwrap().to_string_lossy(),
            "見積_20260904_2.csv"
        );
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("見積_20260904.csv")).unwrap(),
            "taken",
            "既存は無傷"
        );
    }

    /// L-5 (レビュー指摘): dangling symlink が納品名を占めていても前進する (`exists()` は false、`create_new` は失敗)。
    #[cfg(unix)]
    #[test]
    fn write_deliverable_skips_dangling_symlink_name() {
        let tmp = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(
            tmp.path().join("no-such-target"),
            tmp.path().join("見積_20260904.csv"),
        )
        .unwrap();
        let path = write_deliverable(tmp.path(), "20260904", b"csv").unwrap();
        assert_eq!(
            path.file_name().unwrap().to_string_lossy(),
            "見積_20260904_2.csv"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "csv");
    }
}

#[cfg(test)]
mod store_version_tests {
    use super::*;

    /// **B-10 の安全装置は MCP 層にある** — store のテストは削除そのものしか見ないので、
    /// confirm の二段構え・納品済みの hint・台帳が読めないときの倒し方をここで固定する
    /// (レビュー指摘: `if !i.confirm` を消しても store のテストは全部通ってしまう)。
    #[tokio::test]
    async fn delete_session_confirm_gate_and_hints() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Arc::new(
            EstimateSessionStore::open(tmp.path().join("sessions.json"))
                .await
                .unwrap(),
        );
        let ledger_path = tmp.path().join("deliveries.jsonl");
        let ledger = crate::delivery::DeliveryLedger::open(ledger_path.clone())
            .await
            .unwrap();
        let mcp = EstimateMcp::new(
            Arc::clone(&store),
            super::super::new_event_bus(),
            tmp.path().join("docs"),
            true,
            None,
            Some(ledger.clone()),
        );
        let an_item = || SessionItem {
            quantity_decimal: None,
            id: uuid::Uuid::now_v7().to_string(),
            category: "仮設工事".into(),
            name: "水盛遣り方".into(),
            spec: String::new(),
            quantity: 2.0,
            unit: "式".into(),
            unit_price: 10_000,
            base_price: None,
            note: "テスト".into(),
            confidence: crate::estimate_session::model::ItemConfidence::Assumed,
            quantity_confidence: None,
            price_basis: None,
            source: ItemSource::Claude,
            sources: Vec::new(),
        };
        let call = |args: serde_json::Value| {
            let mcp = &mcp;
            async move {
                let input: DeleteSessionInput = serde_json::from_value(args).unwrap();
                let out = mcp.delete_session(Parameters(input)).await;
                serde_json::from_str::<serde_json::Value>(&out).unwrap_or(json!({ "_raw": out }))
            }
        };

        // 空セッション: confirm 省略では消えず、expected_revision が返る
        let empty = store
            .create("切り分け用", vec![], vec![], vec![])
            .await
            .unwrap();
        let dry = call(json!({ "session_id": empty.id })).await;
        assert_eq!(dry["deleted"], json!(false));
        assert_eq!(dry["expected_revision"], json!(empty.revision));
        assert!(
            dry["hint"].as_str().unwrap().contains("空セッション"),
            "{dry}"
        );
        assert!(store.get(&empty.id).await.is_some(), "消えていない");

        // 明細があるセッション: hint に行数と合計が出る
        let with_items = store
            .create("明細あり", vec![], vec![an_item()], vec![])
            .await
            .unwrap();
        let dry2 = call(json!({ "session_id": with_items.id })).await;
        let hint = dry2["hint"].as_str().unwrap();
        assert!(hint.contains("明細 1 行") && hint.contains('¥'), "{hint}");

        // 納品済み: hint が変わる
        ledger
            .record_delivery_with(
                "estimate_csv",
                &with_items.id,
                None,
                "text/csv; charset=utf-8",
                b"x",
                crate::delivery::DeliveryContext::default(),
            )
            .await
            .unwrap();
        let dry3 = call(json!({ "session_id": with_items.id })).await;
        assert!(
            dry3["hint"].as_str().unwrap().contains("納品済み"),
            "{dry3}"
        );
        assert_eq!(
            dry3["would_delete"]["deliveries"].as_array().unwrap().len(),
            1
        );

        // 台帳が壊れていたら「納品ゼロ」ではなく納品済み側に倒す
        std::fs::write(&ledger_path, "{broken\n").unwrap();
        let dry4 = call(json!({ "session_id": empty.id })).await;
        assert!(
            dry4["hint"].as_str().unwrap().contains("読めない"),
            "台帳が読めないときは安全側: {dry4}"
        );
        assert!(
            dry4["would_delete"]["deliveries_error"].is_string(),
            "{dry4}"
        );

        // confirm=true で削除。応答は**実際に消えたもの**
        let done = call(json!({ "session_id": empty.id, "confirm": true })).await;
        assert_eq!(done["deleted"], json!(true));
        assert_eq!(done["session"]["id"], json!(empty.id));
        assert!(store.get(&empty.id).await.is_none());
        assert!(store.get(&with_items.id).await.is_some(), "他は残る");

        // expected_revision が古ければ削除しない
        store.add_item(&with_items.id, an_item()).await.unwrap();
        let stale = call(json!({
            "session_id": with_items.id, "confirm": true, "expected_revision": with_items.revision
        }))
        .await;
        assert!(
            stale["_raw"]
                .as_str()
                .unwrap_or_default()
                .contains("変更されています"),
            "{stale}"
        );
        assert!(store.get(&with_items.id).await.is_some(), "消えていない");
    }

    /// L-6 (レビュー指摘): 読めない store (版が新しい) は「0 件」ではなく store_error で伝え、GetSession は
    /// 「読めない」、書き込みは版の理由で断る。ファイルは無傷。
    #[tokio::test]
    async fn unreadable_store_is_reported_not_silently_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("sessions.kdl");
        let future = gfp_case_store::codec::encode(
            gfp_case_store::codec::Kind::Sessions,
            &json!({"version":99,"sessions":{}}),
        )
        .unwrap();
        std::fs::write(&path, &future).unwrap();
        let store = Arc::new(EstimateSessionStore::open(path.clone()).await.unwrap());
        let mcp = EstimateMcp::new(
            store,
            super::super::new_event_bus(),
            tmp.path().join("docs"),
            true,
            None,
            None,
        );
        let v: serde_json::Value = serde_json::from_str(&mcp.list_sessions().await).unwrap();
        assert_eq!(v["sessions"], json!([]));
        assert!(
            v["store_error"].as_str().unwrap().contains("版が新しい"),
            "{v}"
        );
        assert!(
            v["hint"]
                .as_str()
                .unwrap()
                .contains("新規に作ってよい状態ではありません")
        );
        let text = mcp
            .get_session(Parameters(SessionIdInput {
                session_id: "s1".into(),
            }))
            .await;
        assert!(
            text.contains("読めない") && text.contains("版が新しい"),
            "{text}"
        );
        let v: serde_json::Value = serde_json::from_str(
            &mcp.create_session_inner(
                CreateSessionInput {
                    pdf_paths: vec![],
                    project_name: Some("x".into()),
                    use_type: None,
                    structure: None,
                },
                std::future::pending(),
            )
            .await,
        )
        .unwrap();
        assert!(v["error"].as_str().unwrap().contains("版が新しい"), "{v}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), future, "無傷");
    }
    /// S3 後続: RenderRegion / ExtractTable の応答 `source_ref` は AddItem の sources にそのまま渡せる形。
    /// 表の外接矩形は余白 0.01 付きの比率、セルが無ければ None (要求領域に倒す)。
    #[test]
    fn source_ref_json_and_table_region_ratio() {
        let v = source_ref_json("d1", 3, Some((0.6, 0.65, 1.0, 1.0)));
        assert_eq!(v["document_id"], "d1");
        assert_eq!(v["page"], 3);
        assert_eq!(v["region"]["x0"], 0.6);
        assert_eq!(v["region"]["y1"], 1.0);
        let r: crate::estimate_session::model::SourceRef =
            serde_json::from_value(v).expect("SourceRef として読める");
        assert_eq!(r.page, 3);
        assert!(source_ref_json("d1", 1, None)["region"].is_null());

        let cell = |x0: f64, y0: f64, x1: f64, y1: f64| cad_pdf::table::TableCell {
            text: "x".into(),
            x0,
            y0,
            x1,
            y1,
            suspect_decimal: false,
        };
        let t = cad_pdf::table::TableExtract {
            page_size_pt: (1000.0, 500.0),
            rows: vec![
                cad_pdf::table::TableRow {
                    y: 100.0,
                    cells: vec![cell(100.0, 100.0, 300.0, 120.0)],
                },
                cad_pdf::table::TableRow {
                    y: 200.0,
                    cells: vec![cell(100.0, 200.0, 900.0, 220.0)],
                },
            ],
            suspect_count: 0,
        };
        let (x0, y0, x1, y1) = table_region_ratio(&t).unwrap();
        assert!((x0 - 0.09).abs() < 1e-9 && (y0 - 0.19).abs() < 1e-9);
        assert!((x1 - 0.91).abs() < 1e-9 && (y1 - 0.45).abs() < 1e-9);
        let empty = cad_pdf::table::TableExtract {
            page_size_pt: (1000.0, 500.0),
            rows: vec![],
            suspect_count: 0,
        };
        assert!(table_region_ratio(&empty).is_none());
        // ページ寸法 0 → None / セルが丸ごとページ外 → 退化 → None (要求領域に倒せる)
        let zero = cad_pdf::table::TableExtract {
            page_size_pt: (0.0, 0.0),
            rows: t.rows.clone(),
            suspect_count: 0,
        };
        assert!(table_region_ratio(&zero).is_none());
        let outside = cad_pdf::table::TableExtract {
            page_size_pt: (1000.0, 500.0),
            rows: vec![cad_pdf::table::TableRow {
                y: 900.0,
                cells: vec![cell(2000.0, 900.0, 2100.0, 950.0)],
            }],
            suspect_count: 0,
        };
        assert!(table_region_ratio(&outside).is_none());
        // 余白でページ端を越える分は clamp で 0 / 1 に飽和する
        let edge = cad_pdf::table::TableExtract {
            page_size_pt: (1000.0, 500.0),
            rows: vec![cad_pdf::table::TableRow {
                y: 0.0,
                cells: vec![cell(0.0, 0.0, 1000.0, 500.0)],
            }],
            suspect_count: 0,
        };
        assert_eq!(table_region_ratio(&edge), Some((0.0, 0.0, 1.0, 1.0)));
        // pt 座標のまま渡された領域は source_ref に載せない (validate で弾かれる嘘を返さない)、はみ出しは clamp
        assert!(source_ref_json("d1", 1, Some((100.0, 50.0, 300.0, 200.0)))["region"].is_null());
        assert_eq!(
            source_ref_json("d1", 1, Some((-0.1, 0.0, 1.2, 0.5)))["region"]["x0"],
            0.0
        );
    }

    /// S3.1: LLM が実際に送る形 (JSON) が AddItemInput / UpdateItemInput に入る — sources の入れ子、
    /// 文字列の小数 ("1.0")、region 無し、sources 省略。
    #[test]
    fn add_item_input_deserializes_sources_from_json() {
        let v = json!({
            "session_id": "s", "category": "直接仮設工事", "name": "水盛遣り方", "quantity": 532.44,
            "unit": "㎡", "unit_price": 170, "note": "A-07 求積表より", "confidence": "confirmed",
            "sources": [
                { "document_id": "d1", "page": 10, "drawing_no": "A-07",
                  "region": { "x0": "0.6", "y0": 0.65, "x1": "1.0", "y1": 1 }, "note": "求積表" },
                { "document_id": "d1", "page": 11 }
            ]
        });
        let i: AddItemInput = serde_json::from_value(v).expect("LLM の JSON がそのまま入る");
        assert_eq!(i.sources.len(), 2);
        assert_eq!(i.sources[0].region.map(|r| (r.x0, r.x1)), Some((0.6, 1.0)));
        assert!(i.sources[1].region.is_none() && i.sources[1].drawing_no.is_none());
        let none: AddItemInput = serde_json::from_value(json!({
            "session_id": "s", "category": "c", "name": "n", "quantity": 1, "unit": "式", "unit_price": 1
        }))
        .unwrap();
        assert!(none.sources.is_empty(), "sources 省略は空");
        let u: UpdateItemInput = serde_json::from_value(json!({
            "session_id": "s", "item_id": "i",
            "patch": { "sources": [ { "document_id": "d1", "page": 1 } ] }
        }))
        .unwrap();
        assert!(u.patch.contains_key("sources"));
    }
}

#[cfg(test)]
mod tool_error_tests {
    // 設計記録: MCP本文だけでなくisErrorも失敗を表す。
    use super::*;

    async fn server(root: &std::path::Path) -> EstimateMcp {
        let store = Arc::new(
            EstimateSessionStore::open(root.join("sessions.json"))
                .await
                .unwrap(),
        );
        EstimateMcp::new(
            store,
            super::super::new_event_bus(),
            root.join("docs"),
            false,
            None,
            None,
        )
    }

    #[tokio::test]
    async fn missing_session_is_a_tool_error() {
        let root = tempfile::tempdir().unwrap();
        let result = server(root.path())
            .await
            .get_session(Parameters(SessionIdInput {
                session_id: "missing".into(),
            }))
            .await
            .into_result();
        assert_eq!(result.is_error, Some(true));
    }

    #[tokio::test]
    async fn rejected_local_operation_is_a_tool_error() {
        let root = tempfile::tempdir().unwrap();
        let input = serde_json::from_value(json!({"project_name":"p", "pdf_paths":[]})).unwrap();
        let result = server(root.path())
            .await
            .create_session_inner(input, std::future::pending())
            .await
            .into_result();
        assert_eq!(result.is_error, Some(true));
    }

    #[tokio::test]
    async fn missing_render_input_is_a_tool_error() {
        let root = tempfile::tempdir().unwrap();
        let input =
            serde_json::from_value(json!({"session_id":"missing", "doc_id":"missing", "page":1}))
                .unwrap();
        let result = server(root.path())
            .await
            .render_region(Parameters(input))
            .await;
        assert_eq!(result.is_error, Some(true));
    }

    #[tokio::test]
    async fn unreadable_store_is_a_tool_error() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join("sessions.json"),
            r#"{"version":99,"sessions":{}}"#,
        )
        .unwrap();
        let result = server(root.path())
            .await
            .list_sessions()
            .await
            .into_result();
        assert_eq!(result.is_error, Some(true));
    }

    #[tokio::test]
    async fn empty_readable_store_remains_successful() {
        let root = tempfile::tempdir().unwrap();
        let result = server(root.path())
            .await
            .list_sessions()
            .await
            .into_result();
        assert_ne!(result.is_error, Some(true));
    }
}

#[cfg(test)]
mod costing_tool_contract {
    use super::*;
    #[test]
    fn exposes_costing_read_preview_and_explicit_commit() {
        let names = EstimateMcp::tool_router()
            .list_all()
            .into_iter()
            .map(|t| t.name.into_owned())
            .collect::<Vec<_>>();
        for name in ["GetCosting", "PreviewCosting", "RecordCosting"] {
            assert!(names.iter().any(|n| n == name), "missing {name}");
        }
    }
}
#[cfg(test)]
mod review_tool_contract {
    use super::*;
    #[test]
    fn exposes_version_specific_review_preview_record_restore_and_export() {
        let names = EstimateMcp::tool_router()
            .list_all()
            .into_iter()
            .map(|t| t.name.into_owned())
            .collect::<Vec<_>>();
        for name in [
            "GetEstimateReview",
            "PreviewReviewVersion",
            "GetReviewVersion",
            "PreviewRestoreVersion",
            "RecordReviewVersion",
            "ExportReviewCsv",
        ] {
            assert!(names.iter().any(|n| n == name), "missing {name}");
        }
    }

    #[test]
    fn all_tool_schemas_fit_within_agy_client_budget() {
        let mut offenders = Vec::new();
        for tool in EstimateMcp::tool_router().list_all() {
            let exported = serde_json::json!({
                "name": tool.name,
                "description": tool.description,
                "parameters": tool.input_schema,
            });
            let bytes = serde_json::to_string(&exported).unwrap().len();
            if bytes > 2150 {
                offenders.push((tool.name.to_string(), bytes));
            }
        }
        assert!(
            offenders.is_empty(),
            "tools exceeding 2150-byte agy client budget: {offenders:?}"
        );
    }
}
