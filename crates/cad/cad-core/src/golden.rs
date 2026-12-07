//! golden-file テストの共有ヘルパ (`test-support` feature)。
//!
//! 派生層は `fn(&Project) -> Bytes` の純関数群 (`docs/ARCHITECTURE.md` P2)。
//! この契約を「文書」から「実行時強制」へ格上げするのが golden テスト:
//! 正典 fixture ([`crate::fixtures`]) を派生に通し、**確定した出力バイト列**を
//! golden file として凍結する。以後、派生ロジックが意図せず変われば byte 差で即検知。
//!
//! 全派生 crate がこの 1 ヘルパを共有する (DRY) = golden の扱いが 1 箇所に集約。

use std::path::Path;

/// バイト列を golden file と厳密 (byte-exact) 比較する。
///
/// - 一致 → OK
/// - 不一致 → panic (最初の差分位置とサイズを提示)
/// - 環境変数 `UPDATE_GOLDEN` が設定されている → 比較せず golden を上書き生成
///   (初回作成 / 派生ロジックを意図的に変えた時の更新用)
///
/// # 引数
/// - `manifest_dir`: 呼び出し側 crate の `env!("CARGO_MANIFEST_DIR")`
/// - `rel`: そこからの相対パス (例 `"tests/golden/sample.glb"`)
/// - `actual`: 派生が生成した実バイト列
///
/// # 使い方
/// ```ignore
/// const DIR: &str = env!("CARGO_MANIFEST_DIR");
/// assert_golden(DIR, "tests/golden/sample.glb", &bytes);
/// // 初回 / 更新: UPDATE_GOLDEN=1 cargo test
/// ```
pub fn assert_golden(manifest_dir: &str, rel: &str, actual: &[u8]) {
    let path = Path::new(manifest_dir).join(rel);

    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|e| {
                panic!("golden ディレクトリ作成失敗 {}: {e}", parent.display())
            });
        }
        std::fs::write(&path, actual)
            .unwrap_or_else(|e| panic!("golden 書き込み失敗 {}: {e}", path.display()));
        eprintln!(
            "UPDATE_GOLDEN: wrote {} ({} bytes)",
            path.display(),
            actual.len()
        );
        return;
    }

    let expected = std::fs::read(&path).unwrap_or_else(|e| {
        panic!(
            "golden 読み込み失敗 {}: {e}\n\
             初回生成は `UPDATE_GOLDEN=1 cargo test` で。",
            path.display()
        )
    });

    if expected != actual {
        panic!(
            "golden 不一致: {}\n  \
             expected {} bytes / actual {} bytes\n  {}\n  \
             → 派生を意図的に変えたなら `UPDATE_GOLDEN=1 cargo test` で更新。\
             意図しない変化ならリグレッション。",
            path.display(),
            expected.len(),
            actual.len(),
            describe_first_diff(&expected, actual),
        );
    }
}

/// 最初のバイト差分位置を人間可読に記述する (デバッグ補助)。
fn describe_first_diff(expected: &[u8], actual: &[u8]) -> String {
    let common = expected.len().min(actual.len());
    for i in 0..common {
        if expected[i] != actual[i] {
            return format!(
                "first diff @ byte {i}: expected 0x{:02x}, actual 0x{:02x}",
                expected[i], actual[i]
            );
        }
    }
    if expected.len() != actual.len() {
        format!("共通接頭辞 {common} bytes は一致、長さが相違")
    } else {
        "内容一致 (差分なし)".to_string()
    }
}
