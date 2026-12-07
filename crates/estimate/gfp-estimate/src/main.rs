mod delivery;
use gfp_estimate_core::estimate;
mod estimate_session;
mod extract;
mod file_boundary;
mod json_file;
mod pdf_jobs;
mod pdf_worker;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // PDF 抽出だけを行う内部 child。store・MCP を初期化しない。
    let args: Vec<_> = std::env::args_os().collect();
    if args.get(1).is_some_and(|arg| arg == "--pdf-extract-worker") {
        anyhow::ensure!(
            args.len() == 4,
            "PDF worker requires input and output paths"
        );
        return pdf_worker::extract_to_file(Path::new(&args[2]), Path::new(&args[3]));
    }

    match args.get(1).and_then(|a| a.to_str()) {
        Some("--version" | "-V") if args.len() == 2 => {
            // `--version`: gfp-app がローカル注入時に版を突き合わせる (docs/LOCAL-FIRST.md L-1)。
            println!("gfp-estimate {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        None | Some("--mcp-stdio") if args.len() <= 2 => {}
        _ => anyhow::bail!("usage: gfp-estimate [--mcp-stdio | --version]"),
    }

    // ローカル stdio MCP モード（既定、および `--mcp-stdio` 明示指定）
    run_mcp_stdio().await
}

/// `--mcp-stdio`: MCP tools を stdio で serve するローカルモード。
///
/// データは手元（案件フォルダ `GFP/estimate/` または app support dir）に置き、図面はマシンから出ない。
async fn run_mcp_stdio() -> anyhow::Result<()> {
    // stdout は JSON-RPC 専用線。ログを混ぜると protocol が壊れるため stderr へ出す。
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with_writer(std::io::stderr)
        .init();

    let root = std::env::var("GFP_APP_SUPPORT_DIR")
        .map(PathBuf::from)
        .ok()
        .or_else(|| dirs::data_local_dir().map(|d| d.join("works.gfp.app")))
        .unwrap_or_else(|| PathBuf::from("."));
    let case = estimate_session::case_sources::CaseSources::from_env();
    let store_path = std::env::var("GFP_ESTIMATE_STORE_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            case.as_ref()
                .map(|case| case.case_dir().join("GFP/estimate/sessions.kdl"))
                .unwrap_or_else(|| root.join("estimate/sessions.kdl"))
        });
    let docs_dir = std::env::var("GFP_ESTIMATE_DOCS_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|_| root.join("estimate").join("docs"));
    // 案件フォルダの有無を、保存先の作成より先に確定する。未マウント先は再作成しない。
    let delivery_path = std::env::var("GFP_DELIVERY_STORE_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|_| delivery::default_local_ledger_path(&store_path, &root));
    let case_root = case.as_ref().map(|c| c.case_dir().to_path_buf());
    if let Some(case_root) = case_root.as_deref() {
        anyhow::ensure!(case_root.is_dir(), "案件フォルダが見つかりません");
        for path in [&store_path, &delivery_path] {
            let relative = file_boundary::relative(case_root, path)?;
            anyhow::ensure!(
                relative.starts_with("GFP"),
                "案件の保存先は GFP/ 配下に限定されます"
            );
            file_boundary::create_dirs(
                case_root,
                relative
                    .parent()
                    .ok_or_else(|| anyhow::anyhow!("保存先の親がありません"))?,
            )?;
        }
    } else if let Some(parent) = store_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::create_dir_all(&docs_dir).await?;
    if let Ok(temporary) = std::env::var("GFP_MCP_TEMP_DIR") {
        // gfp-app が TMPDIR と同じ専用パスを固定して渡す。
        anyhow::ensure!(
            Path::new(&temporary) == root.join("estimate/mcp-tmp"),
            "MCP の一時保存先が不正です"
        );
        tokio::fs::create_dir_all(temporary).await?;
    }
    let delivery =
        delivery::DeliveryLedger::open_scoped(delivery_path.clone(), case_root.clone()).await?;
    let store = Arc::new(
        estimate_session::store::EstimateSessionStore::open_scoped(
            store_path.clone(),
            Some(root.join("locks")),
            case_root,
        )
        .await?
        .with_docs_dir(docs_dir.clone()),
    );
    let events = estimate_session::new_event_bus();
    tracing::info!(
        store = %store_path.display(),
        docs = %docs_dir.display(),
        case = %case.as_ref().map(|c| c.case_dir().display().to_string()).unwrap_or_else(|| "-".into()),
        delivery = %delivery_path.display(),
        "gfp-estimate MCP (stdio) 起動 — ローカルモード (手元データ)"
    );

    use rmcp::ServiceExt as _;
    let service = estimate_session::mcp::EstimateMcp::new(
        Arc::clone(&store),
        events,
        docs_dir,
        true,
        case,
        Some(delivery),
    )
    .serve(rmcp::transport::stdio())
    .await?;
    service.waiting().await?;
    Ok(())
}
