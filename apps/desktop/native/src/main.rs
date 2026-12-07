//! gfp-app バイナリエントリポイント
//!
//! Windows GUI subsystem で build (console window 抑制)。
//! VP の vp-app pattern 踏襲。
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["--creo-mcp-stdio"] {
        return gfp_app::creo::stdio::run();
    }
    if args.first().map(String::as_str) == Some("--control") {
        return gfp_app::control::run_cli(&args[1..]);
    }
    anyhow::ensure!(
        args.is_empty(),
        "GFPは起動引数を受け付けません。保存形式はKDLのみです。"
    );
    // GUI アプリはコンソールが無いので、起動失敗をダイアログで見せてから終える（crate::startup）。
    gfp_app::app::run().inspect_err(gfp_app::startup::report_fatal)
}
