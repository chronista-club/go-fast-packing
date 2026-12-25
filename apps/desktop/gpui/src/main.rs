#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["--creo-mcp-stdio"] {
        return gfp_desktop_core::creo::stdio::run();
    }
    gfp_gpui::run()
}
