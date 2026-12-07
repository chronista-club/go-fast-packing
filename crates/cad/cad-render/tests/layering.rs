//! 層の決まりを見張る。図面文書の crate を知ってよいのは `adapter` だけ（docs/design/41）。

use std::path::{Path, PathBuf};

/// `dir` の下の Rust のファイルを、入れ子の folder まで集める。
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in
        std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{} を読めない: {e}", dir.display()))
    {
        let path = entry.expect("folder の中を読めない").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// 説明文を除いた、コードの部分。
fn code(line: &str) -> &str {
    line.split("//").next().unwrap_or("")
}

/// `adapter` の外で見つかった、図面文書の crate への参照。
fn references_outside_the_adapter(src: &Path) -> Vec<String> {
    let adapter = src.join("adapter.rs");
    let mut files = Vec::new();
    rust_files(src, &mut files);
    let mut found = Vec::new();
    for path in files {
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{} を読めない: {e}", path.display()));
        for (i, line) in text.lines().enumerate() {
            let code = code(line);
            // adapter の外では、参照そのものを見つける。adapter の中では、外へ出し直す書き方
            // （`pub use` と `pub type`）を見つける。出し直すと、ほかのファイルが adapter 経由で使えてしまう。
            let outward = code.trim_start().starts_with("pub")
                && (code.contains("use ") || code.contains("type "));
            let bad = code.contains("cad_plan") && (path != adapter || outward);
            if bad {
                found.push(format!("{}:{}", path.display(), i + 1));
            }
        }
    }
    found
}

#[test]
fn only_the_adapter_knows_the_plan_crate() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let found = references_outside_the_adapter(&src);
    assert!(
        found.is_empty(),
        "adapter 以外が cad_plan を参照している、または adapter が外へ出し直している: {found:?}"
    );
}

#[test]
fn the_guard_sees_nested_folders_and_re_exports() {
    // 見張りそのものの検査。仮の src を作り、見つけるべき 3 つと、見逃してよい 2 つを置く。
    let root = std::env::temp_dir().join(format!("cad-render-layering-{}", std::process::id()));
    let src = root.join("src");
    std::fs::create_dir_all(src.join("inner")).unwrap();
    let write = |name: &str, text: &str| std::fs::write(src.join(name), text).unwrap();
    write(
        "adapter.rs",
        "use cad_plan::display_list::DisplayList;\npub use cad_plan::display_list as plan;\npub fn drawing(list: &DisplayList) {}\n",
    );
    write("camera.rs", "// cad_plan の説明だけ\nfn fit() {}\n");
    write("scene.rs", "use cad_plan::Plan;\n");
    write(
        "inner/mod.rs",
        "pub fn text() { let _ = cad_plan::parse; }\n",
    );
    let mut found = references_outside_the_adapter(&src);
    found.sort();
    std::fs::remove_dir_all(&root).unwrap();
    let names: Vec<String> = found
        .iter()
        .map(|f| f.rsplit("/src/").next().unwrap_or(f).to_string())
        .collect();
    assert_eq!(names, vec!["adapter.rs:2", "inner/mod.rs:1", "scene.rs:1"]);
}
