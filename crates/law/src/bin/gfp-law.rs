//! `gfp-law --mcp-stdio` — 日本法令コーパス（houritsu）の PageIndex 階層ツリー探索 MCP をローカル (stdio) で serve する。
//!
//! gfp-app が Claude / Codex / Gemini にローカル注入する。
//! コーパス置き場は env `GFP_HOURITSU_DIR` または `--dir <path>`（省略時は `GFP_APP_SUPPORT_DIR/houritsu` → `~/.gfp/houritsu`）。

use std::path::PathBuf;

use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("gfp-law {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if !args.iter().any(|a| a == "--mcp-stdio") {
        eprintln!(
            "usage: gfp-law --mcp-stdio [--dir <houritsuコーパスdir>]   (env GFP_HOURITSU_DIR でも可)"
        );
        std::process::exit(2);
    }
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with_writer(std::io::stderr)
        .init();

    let service = if let Some(dir) = args
        .windows(2)
        .find(|w| w[0] == "--dir")
        .map(|w| PathBuf::from(&w[1]))
    {
        tracing::info!(dir = %dir.display(), "gfp-law MCP (stdio) 起動");
        gfp_law::mcp::LawMcp::new(dir)
    } else {
        let mcp = gfp_law::mcp::LawMcp::from_env();
        tracing::info!("gfp-law MCP (stdio) 起動");
        mcp
    };

    use rmcp::ServiceExt as _;
    let running = service.serve(rmcp::transport::stdio()).await?;
    running.waiting().await?;
    Ok(())
}
