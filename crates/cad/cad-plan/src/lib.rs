//! cad-plan — 建築 CAD の最初の一切れ。
//!
//! 1 建物 = 1 つの KDL 文書 (`<案件>/GFP/plan.gfp`)。**文書が状態**であり、UUID を持たず
//! 記号で参照する。通り芯の交点 `"X3/Y1"` と名前付きの点 `"P1"` を壁・部屋・寸法が
//! 共有するので、点を動かせば全部が一緒に動く (docs/design/16-cad-plan.md)。
//!
//! - [`parse`] — 文書を読む (構文エラーは行・列付き、新しい版は触らない)
//! - [`check`] — 参照を解決し、不変条件を検証し、面積を報告する
//! - [`patch`] — Agent のテキスト編集を当てる (コメントと整形はそのまま残る)
//! - [`display_list::floor_display_list`] — 平面図の配置・表現・元要素を未丸めの表示リストへ導く
//! - [`svg::render_floor`] — 平面図を SVG に描く (png は vision 用、[`svg::render_png`])
//! - [`geometry::floor_geometry`] — 平面図と同じ座標・多角形を選択用データとして返す
//! - [`axo::orbit_scene`] — 文書から立体の階・メッシュ・開口の選択用形状を返す
//! - [`elev::render_elevation`] — 実測メモから起こした部屋の面を展開図に描く (未記入・仮置き・要確認を描き分ける)
//! - [`qty::quantities`] — 展開図から積算の明細行に渡す数量 (壁・天井・床・廻り縁・幅木・建具) を出す
//! - [`unfold::unfold`] — 平面の部屋から展開図を起こす (内法の輪の辺が面、壁の上のドア・窓が開口)
//! - [`trace::trace_pdf`] — 既存図面 (PDF) の頁から壁候補の線と下図の配置を起こす
//! - [`pdf::document_pdf`] — 平面図と展開図を A3 の頁にした清書の PDF (原寸で印刷すると縮尺どおり)
//! - [`bridge::to_building`] — cad-core へ一方向に写し、既存の派生で dxf / glb を出す
//! - [`mcp::PlanMcp`] — stdio MCP の 8 tool (`gfp-plan --mcp-stdio`)
//!
//! サーバは型から文書を再生成しない。書き戻すのは Agent が書いたテキストそのもの。

pub mod axo;
pub mod bridge;
pub mod check;
pub mod display_list;
pub mod edit;
pub mod elev;
pub mod geom;
pub mod geometry;
mod layout;
pub mod mcp;
pub mod model;
pub mod pdf;
mod png;
pub mod qty;
pub mod render_types;
pub mod store;
pub mod svg;
pub mod text;
pub mod trace;
pub mod unfold;

pub use check::{FloorReport, Issue, Report, RoomReport, check};
pub use model::*;
pub use text::{
    Edit, ElevationTextError, PatchError, TraceTextError, insert_elevation, insert_trace, patch,
};

/// この実装が読める `gfp version` の上限。これより新しい文書は触らない (読みも書きも)。
pub const SUPPORTED_VERSION: u32 = 1;

/// 文書を読む時のエラー。
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// KDL として読めない、または型に写せない (club-kdl のメッセージに行・列が付く)。
    #[error("KDL を読めない: {0}")]
    Syntax(club_kdl::Error),
    /// この実装より新しい版の文書。壊さないために触らない。
    #[error(
        "この文書は gfp version={found} で、この実装が読めるのは version={supported} まで。新しい gfp-plan で開いてください"
    )]
    Version { found: u32, supported: u32 },
}

/// KDL テキストを [`Plan`] に読む。構文と版だけ見る (参照や不変条件は [`check`])。
pub fn parse(text: &str) -> Result<Plan, Error> {
    let plan: Plan = club_kdl::from_str(text).map_err(Error::Syntax)?;
    if plan.gfp.version > SUPPORTED_VERSION {
        return Err(Error::Version {
            found: plan.gfp.version,
            supported: SUPPORTED_VERSION,
        });
    }
    Ok(plan)
}

/// 読んで検証する (MCP の write / patch が使う一本道)。
pub fn validate(text: &str) -> Result<(Plan, Report), Error> {
    let plan = parse(text)?;
    let report = check(&plan);
    Ok((plan, report))
}
