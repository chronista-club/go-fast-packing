use std::path::Path;

fn main() {
    let html = Path::new("../ui/dist/index.html");
    println!("cargo:rerun-if-changed={}", html.display());
    if !html.is_file() {
        panic!(
            "apps/desktop/ui/dist/index.html が未生成です。\n\
             先に `mise run build-ui`（または `cd apps/desktop/ui && bun install --frozen-lockfile && bun run build`）を実行してください。"
        );
    }
}
