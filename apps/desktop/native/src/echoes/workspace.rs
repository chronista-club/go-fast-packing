//! App support dir — GFP がマシン側に持つ `~/Library/Application Support/works.gfp.app/`
//! （`docs/PROJECT-LAYOUT.md` §3.2）。
//!
//! ここに置くのは **このマシンでの作業に属するもの**だけ（会話状態 / engine の作業位置 /
//! アプリ設定）。**案件に属するもの**（`project.json` / 資料台帳 / 成果物）は案件フォルダ側の
//! `<案件>/GFP/` に置く（§2.1。L2 で実装）。
//!
//! - **project dir**: `projects/<uuid>/`。engine の cwd。ディレクトリ名は ProjectId 裸
//!   （P1 決定①）— 名前を path に混ぜない（#51 の sanitize 縮退を断つ）。
//!   **L2 で cwd は `<案件>/GFP/` へ移る**（PROJECT-LAYOUT §4.1）。ここはそれまでの位置。
//! - **共通積算ルール**: `rules/estimate.md` を spawn 時に `--append-system-prompt-file` で渡す
//!   （§4.3、L2d）。L1 までは root 直下の `CLAUDE.md` を祖先継承で届けていたが、cwd が案件フォルダ
//!   （= ユーザーの Box）へ出た L2 以降、その祖先は GFP の所有物ではなく継承は成立しない。
//!
//! `.mcp.json` の seed は**廃止した**。`--mcp-config` 注入（`ECHOES-MCP-AUTH.md`）で既に
//! 積算 MCP が届いており、祖先継承の `gfp-oauth` は二重だった（PROJECT-LAYOUT §1.2）。
//!
//! data / calculations / actions:
//! - calculations: [`root`] / [`projects_dir`] / [`project_dir`] / [`sessions_dir`] /
//!   [`replay_log_path`]（純関数、env と OS の既定 dir だけに依存）
//! - actions: [`ensure_scaffold`]（root / projects 作成 + config plane seed）

use std::path::PathBuf;

/// root を差し替える env（テストと開発用）。旧 `GFP_WORKSPACE_ROOT` から改名 — 指すものが
/// 「GFP が所有する workspace」から「マシン側の app support dir」に変わったため。
pub const ENV_ROOT: &str = "GFP_APP_SUPPORT_DIR";

/// app support dir の名前。Keychain / Credential Manager の service 名
/// （[`crate::auth::store::SERVICE`]）と一致させる — 3 OS で識別子を 1 つに揃える。
pub const APP_DIR: &str = "works.gfp.app";

/// app support dir。[`ENV_ROOT`] があればそれ、なければ `data_local_dir()/works.gfp.app`。
///
/// **`dirs::data_dir()` ではなく [`dirs::data_local_dir`]**（`docs/PROJECT-LAYOUT.md` §3.2）。
/// Windows では前者が Roaming AppData に落ち、**マシン固有であるべき値**（案件フォルダの path /
/// engine のセッション / バイナリ）が Active Directory の移動プロファイルでマシン間に同期されて
/// しまう。macOS / Linux では両者同一（`dirs-6.0.0/src/{mac,lin}.rs`）。
pub fn root() -> PathBuf {
    #[cfg(test)]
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

/// 図面ページのディスクキャッシュ `<root>/cache/pages`（PROJECT-LAYOUT §3.2、PANE-MECHANISM §8 Q6）。
/// マシンに属する派生物 — 消してよい。
pub fn page_cache_dir() -> PathBuf {
    root().join("cache").join("pages")
}

/// プロジェクト置き場 `<root>/projects`。
pub fn projects_dir() -> PathBuf {
    root().join("projects")
}

/// 1 プロジェクトのディレクトリ `<root>/projects/<uuid>`（= engine の cwd）。
pub fn project_dir(project_id: &str) -> PathBuf {
    projects_dir().join(project_id)
}

/// 案件フォルダ直下の可視フォルダ名（`docs/PROJECT-LAYOUT.md` §3.1）。
///
/// **dotfile にしない。** 建築実務者は `.gfp` に気づかない。成果物（見積 CSV）を置く以上、
/// Finder で見えなければならない。
pub const CASE_DIR_NAME: &str = "GFP";

/// 案件フォルダ配下の GFP フォルダ `<案件>/GFP`（= engine の cwd、§4.1）。
pub fn case_gfp_dir(case_dir: &std::path::Path) -> PathBuf {
    case_dir.join(CASE_DIR_NAME)
}

/// `<案件>/GFP/project.json`（cad-core Project = L2 背骨）。
///
/// **案件に属する**ので案件フォルダ側に置く（§2.1）。案件フォルダごとコピーすれば
/// 案件が復元できる、という性質はここから来る。
pub fn case_project_kdl(case_dir: &std::path::Path) -> PathBuf {
    case_gfp_dir(case_dir).join("project.kdl")
}

/// `<案件>/GFP/sources.json`（資料台帳 = roots / snapshots、`PROJECT-SOURCES.md` §2.2）。
///
/// **案件フォルダ自身の絶対パスは書かない。** `roots[0]` は「`GFP/` の親」として導出する
/// （§3.1）。中に絶対パスを持つと、フォルダを移動した瞬間に腐る。
pub fn case_sources_kdl(case_dir: &std::path::Path) -> PathBuf {
    case_gfp_dir(case_dir).join("sources.kdl")
}

/// `<案件>/GFP/estimate/`（積算セッションの置き場、`docs/LOCAL-FIRST.md` L-2）。
///
/// 積算セッション（`sessions.json`）は**案件に属する**ので案件フォルダ側に置く（PROJECT-LAYOUT §2.1）。
/// 案件フォルダごとコピーすれば明細・flags・資料一覧まで復元する。原本のコピー（`docs/<sha256>.pdf`）は
/// ここには置かない — 図面は案件フォルダに既にあり、ハッシュ名の複製が Box に同期されるのは
/// 「GFP の都合は隠す」（§2.0）に反する。原本は L-3 で台帳 `sources.json` の sha256 参照に置き換える
/// までマシン側（app support `estimate/docs/`）に残す。
pub fn case_estimate_dir(case_dir: &std::path::Path) -> PathBuf {
    case_gfp_dir(case_dir).join("estimate")
}

/// `<案件>/GFP/` から案件フォルダを導く（[`case_gfp_dir`] の逆）。
///
/// `roots[0]` の導出に使う。末尾が [`CASE_DIR_NAME`] でなければ `None`。
pub fn case_dir_of(gfp_dir: &std::path::Path) -> Option<PathBuf> {
    (gfp_dir.file_name()? == CASE_DIR_NAME)
        .then(|| gfp_dir.parent())?
        .map(std::path::Path::to_path_buf)
}

/// **旧配置**の project.json `<root>/projects/<uuid>/project.json`（L2 移行前 / 案件フォルダ未紐付け）。
///
/// L2 で `project.json` は `<案件>/GFP/` へ移ったが、(1) 移行前のレコードはここに実データを持ち、
/// (2) 案件フォルダ無しで作られたレコードは他に書き先が無い。`load()` は案件側が読めないとき
/// ここへ倒し、`set_case_dir` が案件側へ**移行**する（レビュー指摘 E-1 / F、2026-09-02）。
pub fn local_project_kdl(project_id: &str) -> PathBuf {
    project_dir(project_id).join("project.kdl")
}

/// echoes.json（engine / model / data_dirs / sessions = L4 状態）の path。
pub fn echoes_kdl(project_id: &str) -> PathBuf {
    project_dir(project_id).join("echoes.kdl")
}

/// 共通積算ルールの置き場 `<root>/rules`。
pub fn rules_dir() -> PathBuf {
    root().join("rules")
}

/// 全案件共通の積算ルール `<root>/rules/estimate.md`（`docs/PROJECT-LAYOUT.md` §3.2 / §4.3）。
///
/// spawn 時に `--append-system-prompt-file` で engine へ渡す。**ファイル継承に依存しない**ので、
/// 案件フォルダがどこにあっても（Box / Drive / NAS / 外付け）同じように効く。案件固有の指示は
/// `<案件>/GFP/CLAUDE.md`（cwd 直下 = Claude Code が自動で読む）に書く。
pub fn rules_file() -> PathBuf {
    rules_dir().join("estimate.md")
}

/// セッション置き場 `<project>/sessions`（replay log / 将来の N session）。
pub fn sessions_dir(project_id: &str) -> PathBuf {
    project_dir(project_id).join("sessions")
}

/// replay log の path `<project>/sessions/replay.jsonl`。
///
/// P1 は 1 プロジェクト 1 セッションなので固定名。E2（1 project = N session）で
/// `<session-id>.jsonl` へ分割する（SPEC §3.1）。**sanitize / hash は不要**（親が uuid で
/// 一意 — #51 の bug クラスはここで消える）。
pub fn replay_log_path(project_id: &str) -> PathBuf {
    sessions_dir(project_id).join("replay.jsonl")
}

/// workspace の骨組みを用意する（起動時に 1 回）。既存には触れない（冪等）。
///
/// - `projects/` を作る（プロジェクト scan の土台）。
/// - `rules/estimate.md`（全案件共通の積算ルール）を **不在時のみ** seed する。既存はユーザーの
///   編集を尊重して上書きしない。
/// - **L1 以前の root 直下 `CLAUDE.md` があれば `rules/estimate.md` へ移す**（内容を保つ）。L2 で
///   cwd が案件フォルダへ出たため祖先継承は成立せず、残すと「効いているつもり」になる。
///
/// `.mcp.json` は seed しない（廃止、モジュール doc 参照）。
pub fn ensure_scaffold() -> std::io::Result<()> {
    std::fs::create_dir_all(projects_dir())?;
    std::fs::create_dir_all(rules_dir())?;

    let rules = rules_file();
    let legacy_claude_md = root().join("CLAUDE.md");
    if !rules.exists() {
        if legacy_claude_md.exists() {
            // 移行: 中身をそのまま rules へ。ユーザーが編集していれば編集ごと引き継ぐ。
            std::fs::rename(&legacy_claude_md, &rules)?;
            tracing::info!(
                "共通ルールを移行: {} → {}",
                legacy_claude_md.display(),
                rules.display()
            );
        } else {
            std::fs::write(&rules, DEFAULT_RULES)?;
        }
    } else if legacy_claude_md.exists() {
        // rules が既にあるなら旧 CLAUDE.md は役目を終えている（祖先継承はもう成立しない）。
        // **消さずに `.bak` へ退避**する — 旧パスへ手書きされたものを無警告で unlink しない
        // （レビュー指摘、2026-09-02）。二重化は残さず、可逆性は保つ。
        let bak = root().join("CLAUDE.md.bak");
        std::fs::rename(&legacy_claude_md, &bak)?;
        tracing::info!(
            "旧 CLAUDE.md は祖先継承されないため退避: {} → {}",
            legacy_claude_md.display(),
            bak.display()
        );
    }
    Ok(())
}

/// 共通積算ルールの雛形。ユーザー編集可（GFP は上書きしない）。
///
/// `--append-system-prompt-file` で **system prompt に追記**されるので、CLAUDE.md の文体
/// （「このファイルは…」）ではなく、積算士への指示として書く。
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
#[cfg(test)]
thread_local! {
    static TEST_ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// 呼出スレッドだけrootを差し込む。panic・入れ子でも前の設定を復元する。
#[cfg(test)]
pub(crate) fn with_env_root(val: &std::path::Path, f: impl FnOnce()) {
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
        // rootの切替中に別スレッドが読む。Fileを指定して漏れを決定論的に検出する。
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

    /// path 計算は project_id を素直に連結する（sanitize しない = uuid 裸、決定①）。
    #[test]
    fn project_paths_use_bare_id() {
        // root を明示してテストを OS の既定 dir 非依存にする。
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

    /// 既定の root は OS の app support dir 配下の [`APP_DIR`]（env 未設定時）。
    ///
    /// `data_dir()` に戻すと Windows で Roaming に落ち、マシン固有であるべき値が AD の移動
    /// プロファイルで同期される（`docs/PROJECT-LAYOUT.md` §3.2）。それは macOS のテストでは
    /// 現れないため、ここでは **末尾が APP_DIR であること**だけを見張る。
    #[test]
    fn root_defaults_to_app_support_dir() {
        let r = configured_root(None);
        assert_eq!(r.file_name().and_then(|s| s.to_str()), Some(APP_DIR));
        // `.` フォールバックに落ちていない（= OS の既定 dir が解決できている）。
        assert!(r.parent().is_some_and(|p| p != std::path::Path::new("")));
    }

    /// ディレクトリ名は Keychain / Credential Manager の service 名と一致する。
    ///
    /// 3 OS で識別子を 1 つに揃えるという決定（`docs/PROJECT-LAYOUT.md` §3.2/§3.3）。
    /// 片方だけ変えると、認証は通るのにデータが見つからない（あるいはその逆）という
    /// 切り分けにくい壊れ方をするため、ここで縛る。
    #[test]
    fn app_dir_matches_keychain_service() {
        assert_eq!(APP_DIR, crate::auth::store::SERVICE);
    }

    /// scaffold は rules/estimate.md を seed し、既存はユーザー編集を尊重して触らない。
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

    /// L1 以前の root 直下 CLAUDE.md は内容ごと rules/estimate.md へ移り、元は消える（L2d）。
    #[test]
    fn scaffold_migrates_legacy_root_claude_md_into_rules() {
        let tmp = tempfile::tempdir().unwrap();
        with_env_root(tmp.path(), || {
            std::fs::create_dir_all(root()).unwrap();
            std::fs::write(root().join("CLAUDE.md"), "編集済みの共通ルール").unwrap();
            ensure_scaffold().unwrap();
            assert_eq!(
                std::fs::read_to_string(rules_file()).unwrap(),
                "編集済みの共通ルール",
                "編集内容を保って移る"
            );
            assert!(
                !root().join("CLAUDE.md").exists(),
                "祖先継承しない旧ファイルは残さない"
            );
        });
    }

    /// rules が既にあるとき旧 CLAUDE.md は **消さず `.bak` へ退避**し、rules は触らない（分岐 3）。
    #[test]
    fn scaffold_parks_legacy_claude_md_when_rules_already_exist() {
        let tmp = tempfile::tempdir().unwrap();
        with_env_root(tmp.path(), || {
            std::fs::create_dir_all(rules_dir()).unwrap();
            std::fs::write(rules_file(), "現行ルール").unwrap();
            std::fs::write(root().join("CLAUDE.md"), "旧パスへの手書き").unwrap();
            ensure_scaffold().unwrap();
            assert_eq!(
                std::fs::read_to_string(rules_file()).unwrap(),
                "現行ルール",
                "rules は無傷"
            );
            assert!(
                !root().join("CLAUDE.md").exists(),
                "旧パスは空ける（祖先継承しない）"
            );
            assert_eq!(
                std::fs::read_to_string(root().join("CLAUDE.md.bak")).unwrap(),
                "旧パスへの手書き",
                "消さずに退避する（可逆）"
            );
        });
    }

    /// 日本語を含む「名前」は path に現れない（identity は uuid のみ）→ #51 の縮退が構造的に不可能。
    #[test]
    fn japanese_name_never_enters_path() {
        with_env_root(std::path::Path::new("/tmp/ws2"), || {
            // 2 つの別 uuid は、名前が同じでも別 path になる（衝突しえない）。
            let a = project_dir("aaaaaaaa-0000-7000-8000-000000000001");
            let b = project_dir("bbbbbbbb-0000-7000-8000-000000000002");
            assert_ne!(a, b);
        });
    }
}
