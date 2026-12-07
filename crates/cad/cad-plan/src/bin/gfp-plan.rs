//! `gfp-plan --mcp-stdio` — 図面文書の MCP をローカル (stdio) で serve する。
//!
//! gfp-app が claude / codex に `--mcp-config` で注入する (積算 MCP `gfp-estimate --mcp-stdio` と同じ形)。
//! 案件フォルダは env `GFP_CASE_DIR` (gfp-app が渡す) か `--case <dir>`。
//! stdout は JSON-RPC 専用線なのでログは stderr。

use std::path::PathBuf;

use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("gfp-plan {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if !args.iter().any(|a| a == "--mcp-stdio") {
        eprintln!(
            "usage: gfp-plan --mcp-stdio [--case <案件フォルダ>]   (env GFP_CASE_DIR でも可)"
        );
        std::process::exit(2);
    }
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with_writer(std::io::stderr)
        .init();

    let case_dir = args
        .windows(2)
        .find(|w| w[0] == "--case")
        .map(|w| PathBuf::from(&w[1]))
        .or_else(|| std::env::var_os(cad_plan::mcp::ENV_CASE_DIR).map(PathBuf::from))
        .ok_or_else(|| {
            anyhow::anyhow!("案件フォルダが分からない: env GFP_CASE_DIR か --case <dir> で渡す")
        })?;
    anyhow::ensure!(
        case_dir.is_dir(),
        "案件フォルダが無い: {}",
        case_dir.display()
    );
    tracing::info!(case = %case_dir.display(), "gfp-plan MCP (stdio) 起動 — ローカルモード (手元データ)");

    use rmcp::ServiceExt as _;
    let service = cad_plan::mcp::PlanMcp::new(case_dir)
        .serve(rmcp::transport::stdio())
        .await?;
    service.waiting().await?;
    Ok(())
}
