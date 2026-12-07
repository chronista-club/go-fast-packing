//! stdio MCP — Agent が建物を作る 8 つの tool。
//!
//! - `plan_read` / `plan_write` / `plan_patch`: 文書を読む・書く・直す (毎回、文書全体を検証)
//! - `plan_render`: 平面図 (svg / png)。階に `underlay` があれば頁の画像を半透明で敷く。
//!   `view="axo"` ならその階までを積んだ建物の立体 (アクソメ、`GFP/<文書名>-3D`)、`view="elev"` なら
//!   階の展開図 (実測メモから清書、`GFP/<文書名>-展開-<室名>`)
//! - `plan_export`: cad-core に写して dxf / glb / json、清書の PDF (平面図と展開図を A3 の頁に)
//! - `plan_quantities`: 展開図から積算の明細行に渡す数量 (確度と式つき。単価は出さない)
//! - `plan_trace`: 既存図面 (PDF) の頁から下図 (`underlay`) と壁候補 (`sketch`) を起こして文書に入れる
//! - `plan_unfold`: 平面の部屋から展開図 (`elevation`) を起こして文書に入れる (天井高は呼び手が渡す)
//!
//! サーバは状態を持たない。書くパスは `<案件>/GFP/` からの相対パスだけ、読む PDF は案件フォルダからの
//! 相対パスだけ (絶対・`..`・外向き symlink は拒否 — 積算 MCP の `resolve_in_case` と同じ規律)。
//! 書き込みは temp + rename。

use std::path::{Component, Path, PathBuf};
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

use crate::axo::{self, ViewFrom};
use crate::check::Report;
use crate::model::{Plan, Underlay};
use crate::svg::UnderlayImage;
use crate::text::Edit;
use crate::trace::{self, Region, TraceOptions};
use crate::{
    bridge, elev, insert_elevation, insert_trace, parse, patch, pdf, qty, store, svg, unfold,
    validate,
};

/// 文書の既定のファイル名 (`<案件>/GFP/plan.gfp`)
pub const DEFAULT_PLAN: &str = "plan.gfp";
/// 案件フォルダ直下の GFP の可視フォルダ (gfp-app `workspace::CASE_DIR_NAME` と同じ値)
pub const GFP_DIR: &str = "GFP";
/// 案件フォルダを渡す env (gfp-app の注入と gfp-estimate の `case_sources` と同じ値)
pub const ENV_CASE_DIR: &str = "GFP_CASE_DIR";
/// 下図の頁を描く dpi。A3 で 1654 × 1170 px、png は数百 KB (SVG に data URI で埋めるので抑える)
pub const UNDERLAY_DPI: u32 = 100;

/// tool の返答。本文は JSON テキスト 1 本 (成功も失敗も)。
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
    fn fail(v: serde_json::Value) -> Self {
        Self::Failure(v.to_string())
    }
    fn message(msg: impl Into<String>) -> Self {
        Self::fail(json!({ "error": msg.into() }))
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

impl std::fmt::Display for ToolReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self)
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

/// 案件フォルダの `GFP/` に閉じたパス解決。
#[derive(Debug, Clone)]
pub struct Case {
    case_dir: PathBuf,
}

impl Case {
    pub fn new(case_dir: PathBuf) -> Self {
        Self { case_dir }
    }

    pub fn gfp_dir(&self) -> PathBuf {
        self.case_dir.join(GFP_DIR)
    }

    /// `GFP/` からの相対パス → 絶対パス。空・絶対・`..`・prefix は拒否し、親が外を指す symlink も落とす。
    /// ファイル自体は無くてよい (write 用)。`GFP/` は無ければ作る。
    pub fn resolve(&self, rel: &str) -> Result<PathBuf, String> {
        let p = Path::new(rel);
        if rel.trim().is_empty()
            || p.is_absolute()
            || p.components().any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err(format!(
                "path は {GFP_DIR}/ からの相対パス (例: {DEFAULT_PLAN})。{rel:?} は使えない"
            ));
        }
        let gfp = self.gfp_dir();
        std::fs::create_dir_all(&gfp).map_err(|e| format!("{} を作れない: {e}", gfp.display()))?;
        let gfp_real = gfp
            .canonicalize()
            .map_err(|e| format!("{} を解決できない: {e}", gfp.display()))?;
        let full = gfp.join(p);
        if let Some(parent) = full.parent()
            && let Ok(real) = parent.canonicalize()
            && !real.starts_with(&gfp_real)
        {
            return Err(format!("{rel:?} は {GFP_DIR}/ の外を指す"));
        }
        if let Ok(real) = full.canonicalize()
            && !real.starts_with(&gfp_real)
        {
            return Err(format!("{rel:?} は {GFP_DIR}/ の外を指す (symlink)"));
        }
        Ok(full)
    }

    /// 案件フォルダからの相対パスで**読む**ファイル (下図の PDF)。空・絶対・`..` は拒否し、
    /// 実体 (symlink の先) が案件フォルダの中にあること。無いファイルは読めない。
    pub fn resolve_source(&self, rel: &str) -> Result<PathBuf, String> {
        let p = Path::new(rel);
        if rel.trim().is_empty()
            || p.is_absolute()
            || p.components().any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err(format!(
                "pdf は案件フォルダからの相対パス (例: 設計図/01 建築図.pdf)。{rel:?} は使えない"
            ));
        }
        let case_real = self.case_dir.canonicalize().map_err(|e| {
            format!(
                "案件フォルダ {} を解決できない: {e}",
                self.case_dir.display()
            )
        })?;
        let full = self.case_dir.join(p);
        let real = full
            .canonicalize()
            .map_err(|e| format!("{rel} を読めない: {e}"))?;
        if !real.starts_with(&case_real) {
            return Err(format!("{rel:?} は案件フォルダの外を指す"));
        }
        if !real.is_file() {
            return Err(format!("{rel} はファイルではない"));
        }
        Ok(full)
    }
}

/// ファイル名に使えない文字 (`/` と `\\`) を `_` に
fn file_tag(s: &str) -> String {
    s.chars()
        .map(|c| if c == '/' || c == '\\' { '_' } else { c })
        .collect()
}

/// png の (幅, 高さ) px (IHDR)。png でなければ None
fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" || &png[12..16] != b"IHDR" {
        return None;
    }
    let be = |i: usize| u32::from_be_bytes([png[i], png[i + 1], png[i + 2], png[i + 3]]);
    Some((be(16), be(20)))
}

/// temp + rename で書く (書きかけを残さない)。
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = path.with_extension(format!("tmp-{}-{nanos}", std::process::id()));
    std::fs::write(&tmp, bytes).map_err(|e| format!("{} を書けない: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{} へ置けない: {e}", path.display())
    })
}

/// 相対パスの表示 (`GFP/plan.gfp`)
fn shown(rel: &str) -> String {
    format!("{GFP_DIR}/{rel}")
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReadInput {
    /// `GFP/` からの相対パス (既定 `plan.gfp`)
    pub path: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WriteInput {
    /// `GFP/` からの相対パス (既定 `plan.gfp`)
    pub path: Option<String>,
    /// 文書全体 (KDL)。検証に通った時だけ書く
    pub kdl: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PatchInput {
    /// `GFP/` からの相対パス (既定 `plan.gfp`)
    pub path: Option<String>,
    /// 順に当てる置換。どれか 1 つでも当たらなければ何も変えない
    pub edits: Vec<Edit>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RenderInput {
    /// `GFP/` からの相対パス (既定 `plan.gfp`)
    pub path: Option<String>,
    /// 階の名前 (例 "1F")。view="axo" ではその階までを積んで描く
    pub floor: String,
    /// "png" (既定、vision で確認する) か "svg" (本文も返す)
    pub format: Option<String>,
    /// "plan" (既定、平面図) / "axo" (建物を斜め上から見た立体、GFP/<文書名>-3D.png) /
    /// "elev" (階の展開図 elevation を 1 室 1 枚、GFP/<文書名>-展開-<室名>.png)
    pub view: Option<String>,
    /// view="axo" で見る方角: "se" (既定、南東) / "sw" / "ne" / "nw"
    pub from: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ExportInput {
    /// `GFP/` からの相対パス (既定 `plan.gfp`)
    pub path: Option<String>,
    /// "dxf" (Jw_cad 向け Shift-JIS) / "glb" / "json" (cad-core Building) /
    /// "pdf" (清書: 階ごとの平面図と展開図を A3 横の頁に。原寸で印刷すると縮尺どおり)
    pub format: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct QuantitiesInput {
    /// `GFP/` からの相対パス (既定 `plan.gfp`)
    pub path: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UnfoldInput {
    /// `GFP/` からの相対パス (既定 `plan.gfp`)
    pub path: Option<String>,
    /// 階の名前 (例 "1F")
    pub floor: String,
    /// 平面の部屋の名前 (room "和室" の "和室")。展開図もこの名前になる
    pub room: String,
    /// 天井高 (mm)。平面には無いので、利用者に聞くか矩計図・仕上表から読む (推測で入れない)
    pub height: f64,
    /// 同じ名前の展開図があれば置き換える (既定 false = 止める。書き足した finish・keep も消える)
    pub replace: Option<bool>,
}

/// 頁の中で見る範囲 (左上原点の比率 0〜1)
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
pub struct RegionInput {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TraceInput {
    /// `GFP/` からの相対パス (既定 `plan.gfp`)
    pub path: Option<String>,
    /// 下図にする PDF (案件フォルダからの相対パス。例 "設計図/01 建築図.pdf")
    pub pdf: String,
    /// 頁番号 (1 始まり)
    pub page: u32,
    /// 下図を付ける階 (例 "1F")。文書にその floor があること
    pub floor: String,
    /// 縮尺 ("1:100" / "1/50" / "100")。省略時は頁の寸法文字から検出する
    pub scale: Option<String>,
    /// 頁の中で見る範囲 (左上原点の比率 0〜1)。1 枚に複数の図があるときに絞る。省略時は全頁
    pub region: Option<RegionInput>,
    /// 文書の (0,0) に当たる頁の点 [x, y] (表示座標 pt、左下原点)。省略時は候補の bbox の左下。
    /// 前回の結果の origin_pt を texts (寸法文字) で補正して渡すと、外壁の芯が (0,0) になる
    pub origin: Option<[f64; 2]>,
}

#[derive(Clone)]
pub struct PlanMcp {
    #[allow(dead_code)]
    tool_router: ToolRouter<Self>,
    case: Arc<Case>,
}

#[tool_router]
impl PlanMcp {
    pub fn new(case_dir: PathBuf) -> Self {
        Self {
            tool_router: Self::tool_router(),
            case: Arc::new(Case::new(case_dir)),
        }
    }

    /// (絶対パス, 表示用の相対パス)
    fn locate(&self, path: Option<&str>) -> Result<(PathBuf, String), ToolReply> {
        let rel = path
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .unwrap_or(DEFAULT_PLAN);
        if path.is_some_and(|p| p.trim().is_empty()) {
            return Err(ToolReply::message(format!(
                "path が空。省略すると {DEFAULT_PLAN} になる"
            )));
        }
        let abs = self.case.resolve(rel).map_err(ToolReply::message)?;
        Ok((abs, rel.to_string()))
    }

    fn read_text(&self, abs: &Path, rel: &str) -> Result<String, ToolReply> {
        std::fs::read_to_string(abs).map_err(|e| {
            ToolReply::message(format!(
                "{} を読めない: {e}。まだ無ければ plan_write で作る",
                shown(rel)
            ))
        })
    }

    /// 現在の本文の読取・編集・検証・版記録・文書公開までstoreの同じ排他に入れる。
    fn validate_and_write(
        &self,
        abs: &Path,
        rel: &str,
        label: String,
        edit: impl FnOnce(&str) -> Result<String, ToolReply>,
    ) -> Result<(serde_json::Value, String), ToolReply> {
        let mut report = None;
        let saved = store::update(
            abs,
            None,
            store::Change {
                actor: store::Actor::Agent,
                label,
            },
            |current| {
                let text = edit(current)?;
                let (_, checked) = validate(&text)
                    .map_err(|e| ToolReply::fail(json!({ "error": e.to_string() })))?;
                if !checked.is_ok() {
                    return Err(ToolReply::fail(json!({
                        "error": "検証に通らないので書いていない",
                        "errors": checked.errors,
                        "warnings": checked.warnings,
                    })));
                }
                report = Some(checked);
                Ok(text)
            },
        )
        .map_err(|e| match e {
            store::UpdateError::Edit(reply) => reply,
            store::UpdateError::Store(error) => ToolReply::message(error.to_string()),
        })?;
        Ok((
            json!({ "path": shown(rel), "report": report.unwrap() }),
            saved.text,
        ))
    }

    #[tool(
        name = "plan_read",
        description = "図面文書 (<案件>/GFP/plan.gfp) を読む。本文 (text) と検証の報告 (report: 部屋ごとの芯面積・階の床面積・Σ部屋・通り芯のスパン・違反と注意) を返す。読めても検証に通らない文書は parse_error を付けて返すので、plan_patch か plan_write で直す。"
    )]
    pub async fn plan_read(&self, Parameters(i): Parameters<ReadInput>) -> ToolReply {
        let (abs, rel) = match self.locate(i.path.as_deref()) {
            Ok(x) => x,
            Err(e) => return e,
        };
        let text = match self.read_text(&abs, &rel) {
            Ok(t) => t,
            Err(e) => return e,
        };
        match validate(&text) {
            Ok((_, report)) => {
                ToolReply::ok(json!({ "path": shown(&rel), "text": text, "report": report }))
            }
            Err(e) => ToolReply::ok(
                json!({ "path": shown(&rel), "text": text, "parse_error": e.to_string() }),
            ),
        }
    }

    #[tool(
        name = "plan_write",
        description = "図面文書を丸ごと書く (新規作成も)。文書全体を検証し、違反 (未定義の点、範囲外や重なる開口、記号の重複、自己交差する部屋) があれば書かずに違反を記号名で返す。通れば temp + rename で保存し、報告 (面積と注意) を返す。書式は server の instructions にある例のとおり。"
    )]
    pub async fn plan_write(&self, Parameters(i): Parameters<WriteInput>) -> ToolReply {
        let (abs, rel) = match self.locate(i.path.as_deref()) {
            Ok(x) => x,
            Err(e) => return e,
        };
        match self.validate_and_write(&abs, &rel, format!("plan_write {}", shown(&rel)), |_| {
            Ok(i.kdl)
        }) {
            Ok((v, _)) => ToolReply::ok(v),
            Err(e) => e,
        }
    }

    #[tool(
        name = "plan_patch",
        description = "図面文書に文字列置換を当てて直す (壁の移動・厚さ変更・窓の移動・部屋の分割など、複数箇所を 1 回で)。各 before は文書の中でちょうど 1 箇所に当たること。当てた後の文書全体を検証し、違反があれば何も変えずに違反を返す。通れば保存し、新しい本文 (text) と報告を返す。コメントと整形はそのまま残る。"
    )]
    pub async fn plan_patch(&self, Parameters(i): Parameters<PatchInput>) -> ToolReply {
        let (abs, rel) = match self.locate(i.path.as_deref()) {
            Ok(x) => x,
            Err(e) => return e,
        };
        match self.validate_and_write(
            &abs,
            &rel,
            format!("plan_patch {} ({}箇所)", shown(&rel), i.edits.len()),
            |current| patch(current, &i.edits).map_err(|e| ToolReply::message(e.to_string())),
        ) {
            Ok((mut v, next)) => {
                v["text"] = json!(next);
                v["applied"] = json!(i.edits.len());
                ToolReply::ok(v)
            }
            Err(e) => e,
        }
    }

    #[tool(
        name = "plan_render",
        description = "階の平面図を描く。svg は文書の隣 (GFP/<文書名>-<階>.svg) に必ず書き、format=\"png\" (既定) なら png も書いてそのパスを返す — png を Read (画像) で見て、壁・開口・部屋名と面積・通り芯とスパン寸法を確かめる。format=\"svg\" なら本文 (svg) も返す。view=\"axo\" なら、その階までを積んだ建物を斜め上 (from: \"se\" 既定 / \"sw\" / \"ne\" / \"nw\") から見た立体を GFP/<文書名>-3D.svg / .png に描く — GUI の3Dタブではマウスで回転・ズーム・移動できる。png でも開口の位置・腰壁と垂れ壁・階の重なりと張り出しを確かめる (部屋名は床が見えている部屋だけ)。view=\"elev\" なら、その階の展開図 (elevation) を 1 室 1 枚の A3 (GFP/<文書名>-展開-<室名>.png) に描き、to_confirm (要確認の一覧) も返す — 実測メモの写真と見比べ、要確認を利用者に聞く。検証に通らない文書も描けるところまで描く (errors を併記)。"
    )]
    pub async fn plan_render(&self, Parameters(i): Parameters<RenderInput>) -> ToolReply {
        let (abs, rel) = match self.locate(i.path.as_deref()) {
            Ok(x) => x,
            Err(e) => return e,
        };
        let text = match self.read_text(&abs, &rel) {
            Ok(t) => t,
            Err(e) => return e,
        };
        let (plan, report) = match validate(&text) {
            Ok(x) => x,
            Err(e) => return ToolReply::message(e.to_string()),
        };
        let view = i.view.as_deref().map(str::trim).filter(|v| !v.is_empty());
        if view == Some("elev") {
            return self.render_elevations(&plan, &report, &rel, &i.floor, i.format.as_deref());
        }
        let axo_from = match view {
            None | Some("plan") => None,
            Some("axo") => match i.from.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
                None => Some(ViewFrom::Se),
                Some(f) => match ViewFrom::parse(f) {
                    Some(v) => Some(v),
                    None => {
                        return ToolReply::message(format!(
                            "from は \"se\" / \"sw\" / \"ne\" / \"nw\" (今 {f:?})"
                        ));
                    }
                },
            },
            Some(v) => {
                return ToolReply::message(format!(
                    "view は \"plan\" (既定、平面図) / \"axo\" (立体) / \"elev\" (展開図) (今 {v:?})"
                ));
            }
        };
        // 下図 (平面図の階に underlay があれば頁を描いて敷く。描けなくても平面図は返す)
        let mut underlay_error: Option<String> = None;
        let rendered = match axo_from {
            Some(from) => axo::render_axo(&plan, &i.floor, from),
            None => {
                let image = plan
                    .building
                    .floors
                    .iter()
                    .find(|f| f.name == i.floor)
                    .and_then(|f| f.underlay.as_ref())
                    .and_then(|u| match self.load_underlay(u) {
                        Ok(img) => Some(img),
                        Err(e) => {
                            underlay_error = Some(e);
                            None
                        }
                    });
                svg::render_floor_with(&plan, &i.floor, image.as_ref())
            }
        };
        let svg_text = match rendered {
            Ok(s) => s,
            Err(e) => return ToolReply::message(e.to_string()),
        };
        let stem = Path::new(&rel)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("plan")
            .to_string();
        // 立体は 1 枚 (`<文書名>-3D`)。図面パネルでは階のタブの隣に「3D」として出る
        let floor_tag: String = match axo_from {
            Some(_) => "3D".to_string(),
            None => i
                .floor
                .chars()
                .map(|c| if c == '/' || c == '\\' { '_' } else { c })
                .collect(),
        };
        let base = format!("{stem}-{floor_tag}");
        let svg_rel = format!("{base}.svg");
        let svg_abs = match self.case.resolve(&svg_rel) {
            Ok(p) => p,
            Err(e) => return ToolReply::message(e),
        };
        if let Err(e) = write_atomic(&svg_abs, svg_text.as_bytes()) {
            return ToolReply::message(e);
        }
        let want_svg_text = i
            .format
            .as_deref()
            .map(|f| f.trim().eq_ignore_ascii_case("svg"))
            .unwrap_or(false);
        let mut out = json!({
            "floor": i.floor,
            "view": if axo_from.is_some() { "axo" } else { "plan" },
            "svg_path": shown(&svg_rel),
            "errors": report.errors,
            "warnings": report.warnings,
        });
        if let Some(e) = underlay_error {
            out["underlay_error"] = json!(e);
        }
        if want_svg_text {
            out["svg"] = json!(svg_text);
        } else {
            let png = match svg::render_png(&svg_text) {
                Ok(b) => b,
                Err(e) => return ToolReply::message(e.to_string()),
            };
            let png_rel = format!("{base}.png");
            let png_abs = match self.case.resolve(&png_rel) {
                Ok(p) => p,
                Err(e) => return ToolReply::message(e),
            };
            if let Err(e) = write_atomic(&png_abs, &png) {
                return ToolReply::message(e);
            }
            out["png_path"] = json!(shown(&png_rel));
            out["png_abs_path"] = json!(png_abs.to_string_lossy());
        }
        ToolReply::ok(out)
    }

    /// 階の展開図を 1 室 1 枚で描く (`GFP/<文書名>-展開-<室名>.svg` / png、同じ室名が別の階にもあれば
    /// `<文書名>-展開-<階> <室名>`)。図面パネルではタブになる
    fn render_elevations(
        &self,
        plan: &Plan,
        report: &Report,
        rel: &str,
        floor: &str,
        format: Option<&str>,
    ) -> ToolReply {
        if !plan.building.floors.iter().any(|f| f.name == floor) {
            return ToolReply::message(format!("階 {floor} が無い"));
        }
        let names = elev::elevation_names(plan, floor);
        if names.is_empty() {
            return ToolReply::message(format!(
                "階 {floor} に展開図 (elevation) が無い。実測メモから起こすときは floor の中に elevation \"室名\" {{ face \"東\" … }} を書く (instructions の例)"
            ));
        }
        let stem = Path::new(rel)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("plan")
            .to_string();
        let want_svg_text = format
            .map(|f| f.trim().eq_ignore_ascii_case("svg"))
            .unwrap_or(false);
        let mut sheets = Vec::new();
        for name in names {
            let svg_text = match elev::render_elevation(plan, floor, &name) {
                Ok(s) => s,
                Err(e) => return ToolReply::message(e.to_string()),
            };
            // 同じ名前の展開図が別の階にもあれば階を前に付ける (plan-展開-2F WC.svg)
            let label = elev::elevation_label(plan, floor, &name);
            let base = format!("{stem}-展開-{}", file_tag(&label));
            if label != name {
                // 1 つの階にしか無かった時に描いた図 (階なしの名前) は、どの階のものか分からないので消す
                for ext in ["svg", "png"] {
                    let old_rel = format!("{stem}-展開-{}.{ext}", file_tag(&name));
                    if let Ok(old) = self.case.resolve(&old_rel)
                        && std::fs::symlink_metadata(&old).is_ok_and(|m| m.is_file())
                    {
                        let _ = std::fs::remove_file(&old);
                    }
                }
            }
            let svg_rel = format!("{base}.svg");
            let svg_abs = match self.case.resolve(&svg_rel) {
                Ok(p) => p,
                Err(e) => return ToolReply::message(e),
            };
            if let Err(e) = write_atomic(&svg_abs, svg_text.as_bytes()) {
                return ToolReply::message(e);
            }
            let mut sheet = json!({ "elevation": name, "svg_path": shown(&svg_rel) });
            if want_svg_text {
                sheet["svg"] = json!(svg_text);
            } else {
                let png = match svg::render_png(&svg_text) {
                    Ok(b) => b,
                    Err(e) => return ToolReply::message(e.to_string()),
                };
                let png_rel = format!("{base}.png");
                let png_abs = match self.case.resolve(&png_rel) {
                    Ok(p) => p,
                    Err(e) => return ToolReply::message(e),
                };
                if let Err(e) = write_atomic(&png_abs, &png) {
                    return ToolReply::message(e);
                }
                sheet["png_path"] = json!(shown(&png_rel));
                sheet["png_abs_path"] = json!(png_abs.to_string_lossy());
            }
            sheets.push(sheet);
        }
        let to_confirm: Vec<&String> = report
            .floors
            .iter()
            .filter(|f| f.name == floor)
            .flat_map(|f| f.elevations.iter().flat_map(|e| e.to_confirm.iter()))
            .collect();
        ToolReply::ok(json!({
            "floor": floor,
            "view": "elev",
            "sheets": sheets,
            "to_confirm": to_confirm,
            "errors": report.errors,
            "warnings": report.warnings,
        }))
    }

    /// 階の `underlay` の頁を pdftoppm で描く (SVG に埋める画像)
    fn load_underlay(&self, u: &Underlay) -> Result<UnderlayImage, String> {
        let abs = self.case.resolve_source(&u.pdf)?;
        let png = cad_pdf::render_region(&abs, u.page as usize, None, UNDERLAY_DPI)
            .map_err(|e| format!("下図 {} p.{} を描けない: {e}", u.pdf, u.page))?;
        let (width_px, height_px) = png_size(&png)
            .ok_or_else(|| format!("下図 {} p.{} の png を読めない", u.pdf, u.page))?;
        Ok(UnderlayImage {
            png,
            width_px,
            height_px,
            dpi: UNDERLAY_DPI as f64,
        })
    }

    #[tool(
        name = "plan_trace",
        description = "既存図面 (PDF) の頁を階の下図にする。頁の線から壁候補 (平行線のペア) を拾い、階の直下に underlay (頁の配置: mm-per-pt と原点) と sketch (候補の線、mm。左下が 0,0) を入れる (前の underlay / sketch は置き換え)。結果に頁の寸法文字 (texts)、それを組んだ寸法の列 (chains: 刻みの mm) と、外側の列から出した通り芯の候補 (grid_candidate: grid のテキスト。文書には入れない) が付く。縮尺は寸法文字から検出し、取れなければ scale (例 \"1:50\") を求める。1 枚に複数の図があれば region で絞る。続けて plan_render で頁の画像 (半透明) と候補線 (青) を見て、grid / wall / room を書く。"
    )]
    pub async fn plan_trace(&self, Parameters(i): Parameters<TraceInput>) -> ToolReply {
        let (abs, rel) = match self.locate(i.path.as_deref()) {
            Ok(x) => x,
            Err(e) => return e,
        };
        let pdf_abs = match self.case.resolve_source(&i.pdf) {
            Ok(p) => p,
            Err(e) => return ToolReply::message(e),
        };
        let scale = match i.scale.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => match trace::parse_scale(s) {
                Ok(k) => Some(k),
                Err(e) => return ToolReply::message(e),
            },
            None => None,
        };
        let opts = TraceOptions {
            scale,
            region: i.region.map(|r| Region {
                x0: r.x0,
                y0: r.y0,
                x1: r.x1,
                y1: r.y1,
            }),
            origin_pt: i.origin.map(|o| (o[0], o[1])),
            ..TraceOptions::default()
        };
        let traced = match trace::trace_pdf(&pdf_abs, i.page, &opts) {
            Ok(t) => t,
            Err(e) => return ToolReply::message(e.to_string()),
        };
        let block = trace::format_block(&i.pdf, &traced);
        match self.validate_and_write(
            &abs,
            &rel,
            format!(
                "plan_trace {} floor={:?} pdf={:?} page={}",
                shown(&rel),
                i.floor,
                i.pdf,
                i.page
            ),
            |text| {
                let plan = parse(text).map_err(|e| ToolReply::message(e.to_string()))?;
                if !plan.building.floors.iter().any(|f| f.name == i.floor) {
                    let names: Vec<&str> = plan
                        .building
                        .floors
                        .iter()
                        .map(|f| f.name.as_str())
                        .collect();
                    return Err(ToolReply::message(format!(
                        "階 {:?} が文書に無い (ある階: {})。plan_patch で floor を足してから",
                        i.floor,
                        names.join(", ")
                    )));
                }
                insert_trace(text, &i.floor, &block).map_err(|e| ToolReply::message(e.to_string()))
            },
        ) {
            Ok((mut v, _)) => {
                v["floor"] = json!(i.floor);
                v["pdf"] = json!(i.pdf);
                v["page"] = json!(i.page);
                v["scale"] = json!(trace::scale_label(traced.mm_per_pt));
                v["mm_per_pt"] = json!(traced.mm_per_pt);
                v["origin_pt"] = json!([traced.origin_pt.0, traced.origin_pt.1]);
                v["sketch_lines"] = json!(traced.lines.len());
                v["texts"] = json!(traced.texts);
                v["chains"] = json!(traced.chains);
                v["grid_candidate"] = json!(traced.grid);
                v["stats"] = json!(traced.stats);
                v["inserted"] = json!(block);
                v["next"] = json!(
                    "grid_candidate は寸法の列の外側 (北・南・西・東) の刻みから組んだ通り芯の候補 (文書には入れていない)。plan_render で下図と見比べ、合っていれば kdl を plan_patch で grid に書く (原点が芯に合っていなければ先に origin)。chains の内側の列は開口の端の刻み (窓・ドアの位置と幅)。texts (寸法文字の中心、mm。数字が先) のチェーンから通り芯と開口の位置を出す (各文字は区間の中点)。原点が外壁の芯からずれていれば origin を補正して plan_trace をやり直す (候補線と文字がその原点基準になる)。plan_render で頁の画像と候補線 (青) を見る。縮尺が合わなければ scale を渡す"
                );
                ToolReply::ok(v)
            }
            Err(e) => e,
        }
    }

    #[tool(
        name = "plan_unfold",
        description = "平面の部屋 (room) から展開図 (elevation) を起こして、その階に入れる。部屋の芯の輪から壁の厚さの半分ずつ内側に入った内法の輪の辺が面 (北を見る面から右回り、部屋の内側から見て左から右)、壁の上の door / window が開口 (腰高・高さ・kind つき)、辺に壁が無い所は「壁なし」の開口 (keep=#true)。天井高 height は平面に無いので渡す (利用者に聞くか矩計図・仕上表から。推測で入れない)。工事の範囲 finish と建具の扱い keep は書かない — plan_quantities が聞いてくるので、答えを plan_patch で書く。同じ名前の展開図があれば止める (replace=true で置き換え。書き足した finish・keep は消える)。続けて plan_render view=\"elev\" で見る。"
    )]
    pub async fn plan_unfold(&self, Parameters(i): Parameters<UnfoldInput>) -> ToolReply {
        let (abs, rel) = match self.locate(i.path.as_deref()) {
            Ok(x) => x,
            Err(e) => return e,
        };
        let mut unfolded = None;
        let result = self.validate_and_write(
            &abs,
            &rel,
            format!(
                "plan_unfold {} floor={:?} room={:?} height={}",
                shown(&rel),
                i.floor,
                i.room,
                i.height
            ),
            |text| {
                let (plan, report) =
                    validate(text).map_err(|e| ToolReply::message(e.to_string()))?;
                if !report.is_ok() {
                    return Err(ToolReply::fail(json!({
                        "error": "検証に通らない文書からは起こさない。違反を直してから",
                        "errors": report.errors,
                    })));
                }
                let u = unfold::unfold(&plan, &i.floor, &i.room, i.height)
                    .map_err(ToolReply::message)?;
                let next = insert_elevation(
                    text,
                    &i.floor,
                    &i.room,
                    &u.block,
                    i.replace.unwrap_or(false),
                )
                .map_err(|e| ToolReply::message(e.to_string()))?;
                unfolded = Some(u);
                Ok(next)
            },
        );
        match result {
            Ok((mut v, _)) => {
                let u = unfolded.unwrap();
                let to_confirm: Vec<String> = v["report"]["floors"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|f| f["name"] == i.floor.as_str())
                    .flat_map(|f| f["elevations"].as_array().cloned().unwrap_or_default())
                    .filter(|e| e["name"] == i.room.as_str())
                    .flat_map(|e| e["to_confirm"].as_array().cloned().unwrap_or_default())
                    .filter_map(|c| c.as_str().map(str::to_string))
                    .chain(u.notes.iter().cloned())
                    .collect();
                v["elevation"] = json!(i.room);
                v["faces"] = json!(
                    u.faces
                        .iter()
                        .map(|(name, w)| json!({ "name": name, "width_mm": w }))
                        .collect::<Vec<_>>()
                );
                v["inner_area_m2"] = json!((u.inner_area_mm2 / 1e4).round() / 100.0);
                v["to_confirm"] = json!(to_confirm);
                v["inserted"] = json!(u.block);
                v["next"] = json!(format!(
                    "plan_render floor=\"{}\" view=\"elev\" で展開図を見る。積算に入れるなら plan_quantities — 工事の範囲 (finish \"壁\" \"クロス張替\" 等) と建具の扱い (opening の keep) を聞いてくるので、利用者に聞いて plan_patch で書く。平面を直したら replace=true で起こし直す (finish・keep は書き直す)",
                    i.floor
                ));
                ToolReply::ok(v)
            }
            Err(e) => e,
        }
    }

    #[tool(
        name = "plan_quantities",
        description = "展開図 (elevation) から、積算の明細行に渡す数量を出す: 内装仕上工事の壁 (面の正味。開口と柱の見付を引く)・天井・床 (面の幅から、矩形とみなす)・廻り縁 (周長)・幅木 (周長 − 床まで届く開口) のうち finish に書いた部位、建具工事は keep=#false (交換・新設) の開口 (種類と内法の寸法ごとの箇所)。未指定の部位と扱い未記入の建具は行にしない。工事範囲・仕様・建具の扱いを to_confirm で聞く。finish に仕様だけが無い場合は仕様未記入の行と問いを返す。各行は category / name / spec / quantity / unit / quantity_confidence と式 basis。未記入の差引・列の合計の全幅・仮置き・向かい合う面の幅の差に頼る数量は quantity_confidence=assumed で、理由が assumptions に入る。単価は出さない。積算への登録は応答 hint の対象ID・金額モデルの条件を確かめ、basis と assumptions を note に原文で保つ。計算記録や採用状態は作らない。"
    )]
    pub async fn plan_quantities(&self, Parameters(i): Parameters<QuantitiesInput>) -> ToolReply {
        let (abs, rel) = match self.locate(i.path.as_deref()) {
            Ok(x) => x,
            Err(e) => return e,
        };
        let text = match self.read_text(&abs, &rel) {
            Ok(t) => t,
            Err(e) => return e,
        };
        let (plan, report) = match validate(&text) {
            Ok(x) => x,
            Err(e) => return ToolReply::message(e.to_string()),
        };
        if !report.is_ok() {
            return ToolReply::fail(json!({
                "error": "検証に通らない文書の数量は出さない。違反を直してから",
                "errors": report.errors,
            }));
        }
        if plan.building.floors.iter().all(|f| f.elevations.is_empty()) {
            return ToolReply::message(format!(
                "{} に展開図 (elevation) が無いので数量を出せない。実測メモから起こすときは floor の中に elevation を書く (instructions の例)",
                shown(&rel)
            ));
        }
        let q = qty::quantities(&plan);
        // 工事の範囲・建具の扱い (行にする前に聞く) を先に、展開図の要確認 (数量の確度) を後に
        let to_confirm: Vec<&String> = q
            .to_confirm
            .iter()
            .chain(
                report
                    .floors
                    .iter()
                    .flat_map(|f| f.elevations.iter().flat_map(|e| e.to_confirm.iter())),
            )
            .collect();
        ToolReply::ok(json!({
            "path": shown(&rel),
            "items": q.items,
            "to_confirm": to_confirm,
            "hint": concat!(
                "行になるのは工事の範囲として書いてあるものだけ: 仕上はelevationのfinish（壁 / 天井 / 床 / 廻り縁 / 幅木）、建具はopeningのkeep=#false（交換・新設。keep=#trueは残す）。",
                "to_confirmを利用者に聞き、plan_patchでfinishとkeepを書いてから出し直す。finishあり・仕様未記入は数量行と問いの両方を返す。",
                "積算へはGetSessionで案件・案・対象と保存版を確認する。costing導入済みの案は旧AddItem/UpdateItemによる金額に関わる項目の変更と行の追加が拒否されるので、別案を使うか利用者に確かめる（勝手に別案を作らない）。",
                "新しい行はAddItemへcategory / name / spec / quantity / unit / unit_price / quantity_confidenceを渡し、成功で返るitem_idを対象IDとして保つ。",
                "既存行は確認した完全item_idでUpdateItemする。名前だけで対象を選ばない。応答不明時にAddItemを再送せず、保存結果と対象を照合する。",
                "basisとassumptionsはnoteに原文で残す。数量のconfirmedは計算記録・U7基準確定・採用済みを意味せず、assumedは確認回答なしに昇格しない。",
                "unit_priceとprice_basis（単価の根拠・確度）は積算側で別に決める。AddItemにはunit_priceが必須。単価が決まらない行は利用者に確かめるか、仮の単価を仮置きと明示してprice_basis.confidence=placeholderとnoteに理由を記して入れる。単価不明を0円で埋めない。",
                "sourcesのSourceRefには実在する積算資料のdocument_id/page/regionだけを渡し、CADパスや室名を入れない。対応する資料がなければCAD文書・階・展開図をnoteに記す。",
                "この引継ぎは通常明細の登録であり、土間専用の計算記録・明示採用とは別。自動同期・再計算は行わない。"
            ),
        }))
    }

    #[tool(
        name = "plan_export",
        description = "書き出す: format=\"dxf\" (Jw_cad 向け R12、Shift-JIS) / \"glb\" (3D) / \"json\" (cad-core Building) は cad-core に写して、\"pdf\" は清書 (階ごとの平面図を標準の縮尺で、続けてその階の展開図を、A3 横の頁に。下図と壁候補は入れない。原寸で印刷すると縮尺どおり)。文書の隣 (GFP/<文書名>.<拡張子>) に書き、パスとサイズ (pdf は頁の題 sheets も) を返す。検証に通らない文書は書かない。"
    )]
    pub async fn plan_export(&self, Parameters(i): Parameters<ExportInput>) -> ToolReply {
        let (abs, rel) = match self.locate(i.path.as_deref()) {
            Ok(x) => x,
            Err(e) => return e,
        };
        let text = match self.read_text(&abs, &rel) {
            Ok(t) => t,
            Err(e) => return e,
        };
        let (plan, report) = match validate(&text) {
            Ok(x) => x,
            Err(e) => return ToolReply::message(e.to_string()),
        };
        if !report.is_ok() {
            return ToolReply::fail(json!({
                "error": "検証に通らないので書き出していない",
                "errors": report.errors,
            }));
        }
        let format = i.format.trim().to_ascii_lowercase();
        // 清書の PDF は図面の題 (頁の並び) も返す
        let mut sheet_titles: Vec<String> = Vec::new();
        let (ext, bytes) = match format.as_str() {
            "dxf" => ("dxf", bridge::export_dxf(&plan, "jwcad")),
            "glb" => ("glb", bridge::export_glb(&plan)),
            "json" => ("json", bridge::export_json(&plan)),
            "pdf" => match pdf::sheets(&plan) {
                Ok(sheets) if sheets.is_empty() => {
                    return ToolReply::message(
                        "図が無い (平面の壁・部屋も展開図も無い)。plan_write で書いてから",
                    );
                }
                Ok(sheets) => {
                    sheet_titles = sheets.iter().map(|(t, _)| t.clone()).collect();
                    ("pdf", pdf::sheets_pdf(&sheets))
                }
                Err(e) => return ToolReply::message(e.to_string()),
            },
            other => {
                return ToolReply::message(format!(
                    "format {other:?} は無い。dxf / glb / json / pdf"
                ));
            }
        };
        let bytes = match bytes {
            Ok(b) => b,
            Err(e) => return ToolReply::message(e),
        };
        let stem = Path::new(&rel)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("plan")
            .to_string();
        let out_rel = format!("{stem}.{ext}");
        let out_abs = match self.case.resolve(&out_rel) {
            Ok(p) => p,
            Err(e) => return ToolReply::message(e),
        };
        if let Err(e) = write_atomic(&out_abs, &bytes) {
            return ToolReply::message(e);
        }
        let mut v = json!({
            "path": shown(&out_rel),
            "abs_path": out_abs.to_string_lossy(),
            "bytes": bytes.len(),
            "warnings": report.warnings,
        });
        if ext == "pdf" {
            v["sheets"] = json!(sheet_titles);
            v["next"] = json!(
                "A3 横。原寸 (100%、用紙に合わせない) で印刷すると図の縮尺どおり。利用者に abs_path を伝える (Finder で開ける)"
            );
        }
        ToolReply::ok(v)
    }
}

/// Agent が最初に読む案内。書式の要点と例をここに置く (docs を読みに行かなくて済むように)。
pub const INSTRUCTIONS: &str = r##"gfp-plan — 建築の図面文書 (KDL) を作る・直す・見る・数量を出す。1 建物 = 1 ファイル (<案件>/GFP/plan.gfp)。

流れ: plan_write で文書を書く → 報告 (面積・違反・注意) を見る → plan_render で png を描いて Read で見る → plan_patch で直す → plan_export で dxf / glb。清書を渡すときは plan_export format="pdf" (平面図と展開図を A3 の頁に。原寸で印刷すると縮尺どおり) → abs_path を利用者に伝える。
立体で確かめるとき: plan_render floor="2F" view="axo" (その階までを積む。1 つ下の階だけなら floor="1F"。裏側は from="nw" 等) → GFP/<文書名>-3D.png を Read で見る。GUI の3Dタブではドラッグで回転、ホイールでズーム、右ドラッグで移動できる。旧図面は plan_render で描き直すと操作できる。壁の高さは wall の height (手摺壁・腰壁は height=1100 等。省略すると階高)、窓は sill と height で腰壁・垂れ壁が決まる。
既存の図面 (PDF) から起こすとき: plan_write で building と floor の骨だけ書く → plan_trace pdf="設計図/01 建築図.pdf" page=15 floor="1F" (縮尺が取れなければ scale="1:50"、1 枚に複数の図があれば region で平面図の範囲に絞る。絞らないと図枠の線が候補になる) → 階に underlay (頁の配置) と sketch (壁候補の線、mm、左下が 0,0) が入り、結果の texts に寸法文字の中心 (mm) が返る → 寸法のチェーン (995 / 1,650 / 995 …、各文字は区間の中点) から通り芯と開口の位置を出す (結果の chains がチェーンを組んだ刻み、grid_candidate が外側の列から出した通り芯の候補。下図と見比べて合えば grid に書く)。原点 (0,0) が外壁の芯からずれていれば origin (origin_pt を補正した pt) を渡して plan_trace をやり直す → plan_render で頁の画像 (半透明) と候補線 (青) を見る → grid / wall / door / window / room を書く → 要らなくなった sketch は plan_patch で消す (underlay は残してよい)。バルコニー・ポーチ・吹抜は use="balcony" 等で部屋にすると床面積の内訳から外れる。
手描きの実測メモ (写真) から清書するとき: 写真を見て、面ごとに elevation の face を書く (下の例) → plan_write の報告の to_confirm (未記入の差引・仮置き・要確認・向かい合う面の幅の差) を利用者に聞く → 答えを plan_patch で入れる (guess を外す・値を直す) → plan_render floor="1F" view="elev" → png を写真と見比べる。積算へ渡すときは、何をする工事かを利用者に聞いて elevation に finish (部位と仕様) を、建具の opening に keep を書く → plan_quantities (finish に書いた部位の数量と、keep=#false の建具の箇所。書いていなければ行は出ず、聞くことが to_confirm に返る) → 応答hintの契約に従って積算の対象IDと金額モデルを照合し、通常明細へ引き継ぐ (単価は積算の側で)。名前一致だけの更新や応答不明時のAddItem再送はしない。読めない値を作らない: 書いていない区間は #null、書いていない高さや位置は値を仮に置いて guess に項目名、読めない書き込みは note … check=#true。
平面の部屋から展開図を起こすとき: 天井高を利用者に聞く (矩計図・仕上表にあればそこから。平面には無い) → plan_unfold floor="1F" room="和室" height=2400 → 面 (内法の幅)・開口 (平面の door / window、壁の無い所は「壁なし」) が入った elevation が階に入る → plan_render floor="1F" view="elev" で見る → 積算へは上と同じ (finish と keep を聞いて書く → plan_quantities。天井・床は部屋の内法の輪の面積)。平面を直したら replace=true で起こし直す。

書式 (gfp version=1):
- 長さは mm。同一性は記号 (UUID は無い)。点は通り芯の交点 "X3/Y1" か、名前付きの点 "P1"。
- 壁は 2 点 (from → to)、厚さは芯から両側 t/2。kind は exterior / partition。外壁が閉じた輪を作ると、その面積が床面積。
- 開口 (door / window) は壁の記号と、壁の from からの距離 at (開口の中心)。at ± width/2 が壁長の中。sill は床からの腰高。
- 部屋は点の輪 corners (芯)。面積は芯面積 = 床面積の内訳。辺の下に壁が無くてもよい (注意が出るだけ)。
- 寸法 dim は 2 点と offset (表示のみ)。通り芯のスパン寸法は描画が自動で付ける。
- 点を動かすと、それを参照する壁・部屋・寸法が一緒に動く。通り芯の位置を変えるのが一番楽。
- 下図 underlay は頁の配置 (pdf・page・mm-per-pt・origin-x/y) で、plan_trace が書く。sketch の line は未解釈の候補 (面積・輪・書き出しに入らない)。
- 展開図 elevation "室名" height=天井高 source="写真のファイル名" { face … } は floor の中に書く (平面の壁・部屋とは別。展開図だけの階でもよいが、floor の level と height は要る — 階高が分からなければ天井高を入れる)。face "東" width=全幅 は部屋の内側から見た壁 1 面 (子が無ければ { } は要らない)。chain は左からの寸法の列で、#null は未記入 (全幅との差引で出す。width を省くと列の合計が全幅)。
- 区間 (span、1 始まり) に乗るもの: opening "窓1" span height sill (床からの下端、既定 0) kind (引違い窓 / 開き戸 / ふすま 等。名前が無ければ図の文字になる) keep (#true そのまま残す / #false 交換・新設。書かない = 未確認。height を省くと上の band の下端まで — 差引)、column "柱" span (床から天井)、note "文" span y (床からの高さ。省略すると区間の下の方から上へ積む)。乗らないもの: band "上部" depth (天井からの帯)、line tick=2 (区間の境の縦線。0 が左端) / line span=2 y=1820 (区間の幅の横線。見切り・鴨居などメモの線)、span の無い note (面の横に書く)。開口・柱の名前は面の中で重ねない (窓1 / 窓2)。ふすま・障子・戸は、残すものも opening + kind で書く (書かないと壁として数える。「ふすま そのまま」なら keep=#true)。
- elevation の room="和室" は平面から起こした印 (plan_unfold が書く)。天井・床の面積をその部屋の内法の輪から出し、平面を直して面の幅が合わなくなると注意が出る。現地で測って面を直したら room を外す。
- 工事の範囲 finish "壁" "クロス張替" は elevation の中に face と並べて書く。部位は 壁 / 天井 / 床 / 廻り縁 / 幅木、仕様は自由記述 (省略可)。書いた部位だけが数量の行になる。メモに無ければ書かない (利用者に聞いてから)。
- 書いていない値を作らない: 区間の未記入は #null。高さ・腰高・位置を描くために仮に置いたら guess="height sill span" (破線になり寸法を付けない。値は目安でよい — 窓の上端を他の開口にそろえる等)。確かめたいことは note "…は？" check=#true と問いの形で書く (文がそのまま to_confirm に出る)。読めない字・室名・建物名は仮の名前にして check の note で聞く。向かい合う面 (東西・南北) の幅が違っても合わせない (注意が出る)。

例:
gfp version=1

building "青葉邸" use="専用住宅" structure="wood" {
    grid {
        x "X1" 0
        x "X3" 3640
        x "X5" 7280
        y "Y1" 0
        y "Y3" 4550
        y "Y4" 7280
    }
    floor "1F" level=0 height=2900 {
        point "P1" x=4550 y=2730
        wall "EW-S" from="X1/Y1" to="X5/Y1" kind="exterior"  thickness=150
        wall "EW-E" from="X5/Y1" to="X5/Y4" kind="exterior"  thickness=150
        wall "EW-N" from="X5/Y4" to="X1/Y4" kind="exterior"  thickness=150
        wall "EW-W" from="X1/Y4" to="X1/Y1" kind="exterior"  thickness=150
        wall "W1"   from="X3/Y1" to="X3/Y3" kind="partition" thickness=120
        wall "W2"   from="X1/Y3" to="X5/Y3" kind="partition" thickness=120
        door   "D1"  wall="W1"   at=1365 width=780  height=2000 kind="sliding"
        window "AW1" wall="EW-S" at=1820 width=1650 height=2000 sill=0 kind="sliding"
        room "LDK"   use="living"   { corners "X1/Y1" "X3/Y1" "X3/Y3" "X1/Y3" }
        room "和室"  use="bedroom"  { corners "X3/Y1" "X5/Y1" "X5/Y3" "X3/Y3" }
        room "水回り" use="washroom" { corners "X1/Y3" "X5/Y3" "X5/Y4" "X1/Y4" }
        dim from="X1/Y1" to="X5/Y1" offset=-1200
    }
}

展開図の例 (実測メモ):
    floor "1F" level=0 height=2400 {
        elevation "洋室" height=2400 source="実測メモ.jpg" {
            finish "壁" "クロス張替"
            finish "天井" "クロス張替"
            face "北" width=3640 {
                chain 600 #null 600
                opening "窓" span=2 height=1100 sill=900 kind="引違い窓" keep=#true
                note "カーテンレールあり" span=2 y=2150
            }
            face "東" width=2730 {
                chain 1820 130 780
                column "柱" span=2
                opening "ドア" span=3 height=2000 kind="開き戸" guess="height" keep=#false
                line span=1 y=900
                note "腰の見切りの材は？" check=#true
            }
            face "南" width=3640 {
                chain 1820 1820
                band "垂れ壁" depth=400
                opening "押入" span=2 kind="ふすま" keep=#true
            }
            face "西" width=2730
        }
    }

違反 (書かない): 未定義の点、記号の重複、範囲外や重なる開口、自己交差する部屋、underlay の page が 0 や mm-per-pt が 0、展開図の幅や位置が決まらない (未記入が 2 つ・差引が 0 以下・区間の外・天井を超える開口・同じ区間の開口と柱・面の中で同じ名前・高さも上の band も無い開口)、知らない部位や 2 回目の finish、平面に無い room。注意 (書く): 外壁が閉じていない、辺の下に壁が無い、Σ部屋と床面積の差、展開図の寸法の列の合計と全幅の差・向かい合う面の幅の差、room のある展開図の面の幅が平面の内法と違う。
"##;

#[tool_handler]
impl ServerHandler for PlanMcp {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::default();
        info.capabilities = ServerCapabilities::builder().enable_tools().build();
        let mut server_impl = rmcp::model::Implementation::default();
        server_impl.name = "gfp-plan".into();
        server_impl.version = env!("CARGO_PKG_VERSION").into();
        info.server_info = server_impl;
        info.instructions = Some(INSTRUCTIONS.into());
        info
    }
}
