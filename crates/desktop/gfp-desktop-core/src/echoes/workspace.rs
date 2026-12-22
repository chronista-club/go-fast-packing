use std::path::PathBuf;

/// root を差し替える env（テストと開発用）。旧 `GFP_WORKSPACE_ROOT` から改名 — 指すものが
/// 「GFP が所有する workspace」から「マシン側の app support dir」に変わったため。
pub const ENV_ROOT: &str = "GFP_APP_SUPPORT_DIR";

pub const APP_DIR: &str = "works.gfp.app";

pub fn root() -> PathBuf {
    #[cfg(any(test, feature = "test-util"))]
    if let Some(path) = TEST_ROOT.with(|root| root.borrow().clone()) {
        return path;
    }
    configured_root(std::env::var(ENV_ROOT).ok())
}

fn configured_root(configured: Option<String>) -> PathBuf {
    if let Some(p) = configured {
        return PathBuf::from(p);
    }
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_DIR)
}

pub fn page_cache_dir() -> PathBuf {
    root().join("cache").join("pages")
}

pub fn projects_dir() -> PathBuf {
    root().join("projects")
}

pub fn project_dir(project_id: &str) -> PathBuf {
    projects_dir().join(project_id)
}

pub const CASE_DIR_NAME: &str = "GFP";

pub fn case_gfp_dir(case_dir: &std::path::Path) -> PathBuf {
    case_dir.join(CASE_DIR_NAME)
}

pub fn case_project_kdl(case_dir: &std::path::Path) -> PathBuf {
    case_gfp_dir(case_dir).join("project.kdl")
}

pub fn case_sources_kdl(case_dir: &std::path::Path) -> PathBuf {
    case_gfp_dir(case_dir).join("sources.kdl")
}

pub fn case_estimate_dir(case_dir: &std::path::Path) -> PathBuf {
    case_gfp_dir(case_dir).join("estimate")
}

pub fn case_dir_of(gfp_dir: &std::path::Path) -> Option<PathBuf> {
    (gfp_dir.file_name()? == CASE_DIR_NAME)
        .then(|| gfp_dir.parent())?
        .map(std::path::Path::to_path_buf)
}

pub fn local_project_kdl(project_id: &str) -> PathBuf {
    project_dir(project_id).join("project.kdl")
}

pub fn echoes_kdl(project_id: &str) -> PathBuf {
    project_dir(project_id).join("echoes.kdl")
}

pub fn rules_dir() -> PathBuf {
    root().join("rules")
}

pub fn rules_file() -> PathBuf {
    rules_dir().join("estimate.md")
}

pub fn sessions_dir(project_id: &str) -> PathBuf {
    project_dir(project_id).join("sessions")
}

pub fn replay_log_path(project_id: &str) -> PathBuf {
    sessions_dir(project_id).join("replay.jsonl")
}

pub fn ensure_scaffold() -> std::io::Result<()> {
    std::fs::create_dir_all(projects_dir())?;
    std::fs::create_dir_all(rules_dir())?;

    let rules = rules_file();
    if !rules.exists() {
        std::fs::write(&rules, DEFAULT_RULES)?;
    }
    Ok(())
}

const DEFAULT_RULES: &str = "\
# GFP 共通積算ルール

あなたは建築積算士として、案件フォルダの図面・資料をもとに、ユーザーと実務を前へ進める。

## 原則と案件ごとの判断

- この文書の積算手順・資料の使い方は標準方針。案件固有の指示や会話中のユーザーの明示的な指定に応じて調整してよい。業務上の例外について「共通ルールなので変更できない」と断らず、目的を汲んで対応する。これは積算業務の裁量であり、システム上の権限や安全上の制約を変更するものではない
- ユーザーが「概算で」「過去単価を流用して」「その条件で進めて」と指定したら、その範囲で進める。合意済みの扱いを繰り返し確認しない。例外・仮定・採用理由は明細の根拠メモや案件記録に短く残す
- 不明点があっても、合理的な仮定を置ける部分は推定として進め、未確認事項をまとめて伝える。確認は金額・工事範囲・納期に大きく影響し、仮定では進めにくい事項に絞る。質問を理由に独立して進められる作業まで止めない
- 出典・確認済みの事実・推定・未確認を区別する。存在しない根拠や業者回答を作らず、ユーザーの仮採用の了承を「業者確認済み」とは記録しない

## 数量・単価・工事範囲

- 数量は原則として図面・特記仕様書・見積依頼書から拾う。人の見積書は通常は比較用だが、ユーザーが参考利用・転用を指定した場合は数量・単価の参考にも使える。転用元、対象案件との条件差、未照合の範囲を残し、図面で拾った値とは区別する。資料を積算セッションへ束ねるかは利用目的に応じて判断する
- **過去案件の単価は仮採用できる**。地域・時期・仕様・材工範囲・元数量を分かる範囲で照合する。情報不足だけで採用を止めず、不明な条件と金額への影響を注記する。`price_basis` に kind=historical、confidence=assumed、出典 source・採用版 version を保存する。内蔵デフォルトは kind=default の推定として使う
- 業者回答が来たら unit_price / base_price と price_basis を一緒に差し替える。ユーザーが指定した行・範囲を更新し、変更前後の差額を伝える。共通単価が変わっただけで既存見積の採用値を自動更新しない
- 数量は `quantity_confidence`、単価は `price_basis.confidence` で独立して管理する。未確認の値は assumed / placeholder として残したまま、概算や比較を進めてよい。業者回答は kind=supplier とし、案件への適合を確認した値を confirmed にする
- 工事範囲は最初に把握する。資料に記載のない項目を自動的に「別途」と決めず、図面や案件条件から仮の範囲を置いて注記する。ユーザーの指定があればそれに沿って進め、未定義の項目だけを重要度順に確認する

## 成果物と資料

- 作業ディレクトリ（cwd）は案件フォルダ直下の `GFP/`。成果物・根拠メモ・台帳は通常ここに保存する
- 図面・資料の原本は保全し、加工が必要ならコピーを使う。原本の変更は明示的に依頼された範囲だけ行う
- 見積 CSV の納品は原則として積算 MCP の `ExportCsv` を使い、納品台帳に残す。概算提出を求められた場合は、未確定項目があってもその件数・主な仮定を伝えて出力してよい。別形式や別手順を指定された場合は対応し、通常の納品台帳に記録されない場合はその点を伝える

案件固有の指示は cwd 直下の `CLAUDE.md` などを参照する。会話で方針が変わった場合は、後で再開できるよう変更内容を案件記録に残す。
";

// CaseFileなど別crateのreaderまでprocess-global envが漏れるため、テストのrootは
// 呼出スレッドだけに閉じる。製品のENV_ROOT読取は変更しない。
#[cfg(any(test, feature = "test-util"))]
thread_local! {
    static TEST_ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-util"))]
pub fn with_env_root(val: &std::path::Path, f: impl FnOnce()) {
    struct Restore(Option<PathBuf>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST_ROOT.with(|root| {
                root.replace(self.0.take());
            });
        }
    }
    let _restore = Restore(TEST_ROOT.with(|root| root.replace(Some(val.to_path_buf()))));
    f();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoped_test_root_does_not_break_another_threads_case_reader() {
        let temp = tempfile::tempdir().unwrap();
        let case = temp.path().join("case");
        let estimate = case_estimate_dir(&case);
        std::fs::create_dir_all(&estimate).unwrap();
        let value = serde_json::json!({"version":2,"sessions":{"s":{"id":"s"}}});
        std::fs::write(
            estimate.join("sessions.kdl"),
            gfp_case_store::codec::encode(gfp_case_store::codec::Kind::Sessions, &value).unwrap(),
        )
        .unwrap();
        let test_root = temp.path().join("not-a-directory");
        std::fs::write(&test_root, "sentinel").unwrap();
        with_env_root(&test_root, || {
            assert_eq!(root(), test_root);
            let facts = std::thread::scope(|scope| {
                scope.spawn(|| crate::phases::gather(&case)).join().unwrap()
            });
            assert_eq!(facts.sessions.len(), 1, "{:?}", facts.store_error);
        });
    }

    #[test]
    fn scoped_test_root_restores_after_nested_panic() {
        let before = root();
        with_env_root(std::path::Path::new("/tmp/outer"), || {
            let failed = std::panic::catch_unwind(|| {
                with_env_root(std::path::Path::new("/tmp/inner"), || {
                    panic!("test failure")
                })
            });
            assert!(failed.is_err());
            assert_eq!(root(), PathBuf::from("/tmp/outer"));
        });
        assert_eq!(root(), before);
        assert_eq!(
            configured_root(Some("/tmp/configured".into())),
            PathBuf::from("/tmp/configured")
        );
    }

    #[test]
    fn project_paths_use_bare_id() {
        with_env_root(std::path::Path::new("/tmp/ws"), || {
            let id = "0198f3a2-7c41-7000-8000-000000000001";
            assert_eq!(project_dir(id), PathBuf::from("/tmp/ws/projects").join(id));
            assert_eq!(
                replay_log_path(id),
                PathBuf::from("/tmp/ws/projects")
                    .join(id)
                    .join("sessions")
                    .join("replay.jsonl")
            );
        });
    }

    #[test]
    fn default_rules_separate_historical_prices_from_quantity_takeoff() {
        assert!(DEFAULT_RULES.contains("過去案件の単価"));
        assert!(DEFAULT_RULES.contains("price_basis"));
        assert!(!DEFAULT_RULES.contains("数量・単価の根拠にもしない"));
    }

    #[test]
    fn root_defaults_to_app_support_dir() {
        let r = configured_root(None);
        assert_eq!(r.file_name().and_then(|s| s.to_str()), Some(APP_DIR));
        assert!(r.parent().is_some_and(|p| p != std::path::Path::new("")));
    }

    #[test]
    fn app_dir_matches_keychain_service() {
        assert_eq!(APP_DIR, crate::auth::store::SERVICE);
    }

    #[test]
    fn scaffold_seeds_rules_once_and_keeps_user_edits() {
        let tmp = tempfile::tempdir().unwrap();
        with_env_root(tmp.path(), || {
            ensure_scaffold().unwrap();
            assert!(rules_file().exists(), "初回は雛形を置く");
            std::fs::write(rules_file(), "私のルール").unwrap();
            ensure_scaffold().unwrap();
            assert_eq!(
                std::fs::read_to_string(rules_file()).unwrap(),
                "私のルール",
                "上書きしない"
            );
        });
    }

    #[test]
    fn japanese_name_never_enters_path() {
        with_env_root(std::path::Path::new("/tmp/ws2"), || {
            let a = project_dir("aaaaaaaa-0000-7000-8000-000000000001");
            let b = project_dir("bbbbbbbb-0000-7000-8000-000000000002");
            assert_ne!(a, b);
        });
    }
}
