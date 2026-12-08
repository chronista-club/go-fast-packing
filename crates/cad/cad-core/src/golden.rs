use std::path::Path;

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
