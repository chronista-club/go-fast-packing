//! パスポリシー — `can_use_tool` に GFP が**自動で**答える部分（`docs/PROJECT-LAYOUT.md` §4.5）。
//!
//! §1.5 の実測: cwd（`<案件>/GFP/`）の**外**に出た操作は `acceptEdits` でも必ず関所に来る。
//! そして `--add-dir` を渡すとその境界が消える（§1.5 ②）。だから `--add-dir` は渡さず、
//! 図面（cwd の外）へのアクセスは**ここで**判断する。人にカードを出すのは判断できないものだけ。
//!
//! | 場所 | Read 系 | Write 系 |
//! |---|---|---|
//! | `<案件>/GFP/`（cwd） | allow | allow |
//! | `<案件>/` のその他（図面原本・見積依頼書） | **自動 allow** | **自動 deny** |
//! | `references` 配下 | 自動 allow | 自動 deny |
//! | その他 | 判断しない（カード） | 判断しない（カード） |
//!
//! 「自動」は人を介さないという意味。図面 30 枚を読ませても人は 1 度も押さない（§7-6c）。
//! deny の `message` は Agent への説明チャネル（`host.rs` の `PermissionDecision::Deny`）で、
//! 「原本は読み取り専用、成果物は `GFP/` へ」と返すと Agent は代替に切り替える（実測 2026-08-28）。
//!
//! **Bash は判断しない**（§8-10）。コマンド文字列からパスを確実に取れないため、常にカードへ。
//!
//! data / calculations / actions:
//! - data: [`PathPolicy`]
//! - calculations: [`decide`]（純関数。fs に触れない — Write 先は未存在でよく、Drive の
//!   placeholder も実体化させない）

use std::path::{Component, Path, PathBuf};

use unicode_normalization::UnicodeNormalization as _;

use super::host::PermissionDecision;

/// 1 プロジェクトぶんのポリシー入力（`docs/PROJECT-LAYOUT.md` §4.4: `case_dir` と `references`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathPolicy {
    /// engine の cwd = `<案件>/GFP/`。ここは読み書きとも allow。
    pub gfp_dir: Option<PathBuf>,
    /// 案件フォルダ `<案件>/`。`gfp_dir` の外側は Read allow / Write deny。
    pub case_dir: Option<PathBuf>,
    /// 参考資料（過去案件 / 標準仕様書 / 単価表）。Read allow / Write deny。L4 で設定画面から入る。
    pub references: Vec<PathBuf>,
}

impl PathPolicy {
    /// 案件フォルダ未紐付け（何も自動判断しない = 全部カード）。
    pub fn none() -> Self {
        Self::default()
    }

    /// 案件フォルダから組み立てる（`gfp_dir` は `<案件>/GFP/`）。
    pub fn for_case(case_dir: &Path) -> Self {
        Self {
            gfp_dir: Some(super::workspace::case_gfp_dir(case_dir)),
            case_dir: Some(case_dir.to_path_buf()),
            references: Vec::new(),
        }
    }
}

/// tool の種別。Read 系 / Write 系 / それ以外（Bash・MCP・不明）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolClass {
    Read,
    Write,
    Other,
}

fn classify(tool_name: &str) -> ToolClass {
    match tool_name {
        "Read" | "Glob" | "Grep" | "LS" => ToolClass::Read,
        "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => ToolClass::Write,
        _ => ToolClass::Other,
    }
}

/// tool 入力から対象パスを取る。相対パスは cwd（`gfp_dir`）基準に解決する。
///
/// **path が取れないときの既定は tool ごとに違う**（レビュー指摘 A、2026-09-02）:
/// - `Glob` / `Grep` / `LS` は `path` 省略 = cwd（CLI の仕様どおり）
/// - `Read` / `Write` / `Edit` 系は path が**必須**。空 / 欠落 / 非文字列なら `None` を返し、
///   呼び元は判断しない（カード）。ここを cwd に倒すと `Write {"file_path": ""}` が allow に
///   なる — **判断材料が無いときの既定が allow 側**という構造そのものが穴だった
fn target_path(tool_name: &str, input: &serde_json::Value, gfp_dir: &Path) -> Option<PathBuf> {
    let raw = ["file_path", "notebook_path", "path"]
        .iter()
        .find_map(|k| input.get(*k).and_then(|v| v.as_str()))
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let p = match raw {
        Some(s) => {
            let p = PathBuf::from(s);
            if p.is_absolute() { p } else { gfp_dir.join(p) }
        }
        None if matches!(tool_name, "Glob" | "Grep" | "LS") => gfp_dir.to_path_buf(),
        None => return None,
    };
    Some(normalize(&p))
}

/// `base` より**下**の実在する要素のどれかが symlink なら true（レビュー指摘 C）。
///
/// `Read` / `Edit` / `Write` は sandbox を通らず承認システムだけを見る（公式 docs）。許可した木
/// （`<案件>/GFP/` / 案件フォルダ / references）の中に外向きの symlink（Box / Drive の共有フォルダには
/// エイリアスが混ざる）が 1 本あれば、字句上は配下でも実体は外 — Write 系の allow を返す前に
/// ここで弾いてカードへ落とす。fs に触れる唯一の箇所（純関数性はここだけ諦める）。
///
/// **`base` より上は見ない。** 脅威は「許可した木の中から外へ出る」ことであり、祖先の symlink
/// （macOS の `/var` → `/private/var`、ユーザーが掘ったエイリアス）は環境であって escape ではない。
/// 根から辿ると tempdir も Drive も全部 symlink 越しになり、cwd 内の Write が全て
/// カード送りになる（テストで発覚）。未存在の末尾要素は見ない（Write の新規ファイル）。
fn crosses_symlink(target: &Path, base: &Path) -> bool {
    let Ok(rest) = target.strip_prefix(base) else {
        return false;
    };
    let mut cur = base.to_path_buf();
    for c in rest.components() {
        cur.push(c.as_os_str());
        match std::fs::symlink_metadata(&cur) {
            Ok(m) if m.file_type().is_symlink() => return true,
            Ok(_) => {}
            Err(_) => return false, // ここから先は未存在
        }
    }
    false
}

/// `..` / `.` を字句的に畳み、各要素を **NFC** に揃える（fs に触れない）。
///
/// - `../01_意匠図/A-07.pdf` のような相対指定を正しく案件フォルダ配下と判定するために `..` を畳む
/// - APFS / Google Drive は NFD（`ト` + 結合濁点）を返し、rfd の picker もそれを `case_dir` に
///   入れる。一方 Agent が tool 入力に書くパスは NFC。`マイドライブ` を含む Drive 配下の案件は全部
///   この不一致を踏むので、両辺を NFC に正規化してから比べる（§1.8、2026-09-02 実機）
///
/// symlink は解決しない（escape 手段になりうるが、案件フォルダ内に symlink を置くのは利用者自身で
/// あり、脅威モデルの外）。
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => {
                let s: String = other.as_os_str().to_string_lossy().nfc().collect();
                out.push(s);
            }
        }
    }
    out
}

/// ポリシーで判断できれば `Some(決定)`、できなければ `None`（= GUI にカードを出す）。純関数。
pub fn decide(
    tool_name: &str,
    input: &serde_json::Value,
    policy: &PathPolicy,
) -> Option<PermissionDecision> {
    let class = classify(tool_name);
    if class == ToolClass::Other {
        return None; // Bash / MCP / 不明 — パス判定できない（§8-10）
    }
    let (Some(gfp_dir), Some(case_dir)) = (policy.gfp_dir.as_deref(), policy.case_dir.as_deref())
    else {
        return None; // 案件フォルダ未紐付け — 判断材料が無い
    };
    let target = target_path(tool_name, input, gfp_dir)?;
    let gfp_dir = normalize(gfp_dir);
    let case_dir = normalize(case_dir);

    // cwd（GFP/）配下は読み書きとも allow。acceptEdits なら来ないが manual では来る。
    // ただし Write 系は木の中の symlink 越しなら判断しない（実体が外にありうる、指摘 C）。
    if target.starts_with(&gfp_dir) {
        if class == ToolClass::Write && crosses_symlink(&target, &gfp_dir) {
            return None;
        }
        return Some(allow());
    }
    // 案件フォルダの他の場所 = 図面原本・見積依頼書。Read は素通し、Write は止める。
    let in_case = target.starts_with(&case_dir);
    let in_refs = policy
        .references
        .iter()
        .any(|r| target.starts_with(normalize(r)));
    if !(in_case || in_refs) {
        return None; // 想定外の場所 — 人に聞く
    }
    // 案件フォルダ / references は Write を deny するので symlink 判定は不要（deny は安全側）。
    Some(match class {
        ToolClass::Read => allow(),
        ToolClass::Write => PermissionDecision::Deny {
            message: format!(
                "{} は読み取り専用です（図面原本 / 参考資料）。成果物は {} に書いてください。",
                target.display(),
                gfp_dir.display()
            ),
        },
        ToolClass::Other => unreachable!("Other は先頭で弾いている"),
    })
}

fn allow() -> PermissionDecision {
    PermissionDecision::Allow {
        updated_permissions: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn policy() -> PathPolicy {
        PathPolicy::for_case(Path::new("/Users/x/Box/架空製作所第1工場"))
    }
    fn is_allow(d: &Option<PermissionDecision>) -> bool {
        matches!(d, Some(PermissionDecision::Allow { .. }))
    }
    fn is_deny(d: &Option<PermissionDecision>) -> bool {
        matches!(d, Some(PermissionDecision::Deny { .. }))
    }

    /// 図面原本の Read は自動 allow（§7-6c: 図面 30 枚で人は 0 回）。
    #[test]
    fn read_of_drawing_in_case_folder_is_auto_allowed() {
        let d = decide(
            "Read",
            &json!({"file_path": "/Users/x/Box/架空製作所第1工場/01_意匠図/A-07.pdf"}),
            &policy(),
        );
        assert!(is_allow(&d));
    }

    /// 図面原本の Edit / Write は自動 deny（§7-6b: acceptEdits でも原本は書き換わらない）。
    #[test]
    fn write_to_drawing_in_case_folder_is_auto_denied_with_guidance() {
        for tool in ["Edit", "Write", "MultiEdit"] {
            let d = decide(
                tool,
                &json!({"file_path": "/Users/x/Box/架空製作所第1工場/01_意匠図/A-07.pdf"}),
                &policy(),
            );
            assert!(is_deny(&d), "{tool} は deny");
        }
        // deny message は Agent への説明: 書き先を示す。
        let Some(PermissionDecision::Deny { message }) = decide(
            "Edit",
            &json!({"file_path": "/Users/x/Box/架空製作所第1工場/見積依頼書.pdf"}),
            &policy(),
        ) else {
            panic!()
        };
        assert!(message.contains("読み取り専用"));
        // 書き先は decide と同じ normalize を通った表記で出る（区切り文字は OS 依存）。
        let gfp_dir =
            normalize(&std::path::Path::new("/Users/x/Box/架空製作所第1工場").join("GFP"));
        assert!(message.contains(gfp_dir.to_string_lossy().as_ref()));
    }

    /// cwd（GFP/）配下は読み書きとも allow。
    #[test]
    fn inside_gfp_dir_is_allowed_for_read_and_write() {
        assert!(is_allow(&decide(
            "Write",
            &json!({"file_path": "/Users/x/Box/架空製作所第1工場/GFP/見積.csv"}),
            &policy()
        )));
        assert!(is_allow(&decide(
            "Read",
            &json!({"file_path": "/Users/x/Box/架空製作所第1工場/GFP/project.json"}),
            &policy()
        )));
    }

    /// 相対パス `../01_意匠図/…` は cwd 基準で畳んで案件フォルダ配下と判定する
    /// （§1.5 の実測はまさにこの形で図面を読んでいた）。
    #[test]
    fn relative_path_from_cwd_is_normalized() {
        assert!(is_allow(&decide(
            "Read",
            &json!({"file_path": "../01_意匠図/A-07.pdf"}),
            &policy()
        )));
        assert!(is_deny(&decide(
            "Edit",
            &json!({"file_path": "../01_意匠図/A-07.pdf"}),
            &policy()
        )));
        // `..` で案件フォルダの外へ出ると判断しない（カードへ）。
        assert!(
            decide(
                "Read",
                &json!({"file_path": "../../別案件/x.pdf"}),
                &policy()
            )
            .is_none()
        );
    }

    /// 案件フォルダ名の前方一致では通さない（`架空製作所第1工場` と `架空製作所第1工場_旧`）。
    #[test]
    fn sibling_folder_with_common_prefix_is_not_inside() {
        let d = decide(
            "Read",
            &json!({"file_path": "/Users/x/Box/架空製作所第1工場_旧/A.pdf"}),
            &policy(),
        );
        assert!(d.is_none(), "前方一致で誤って allow しない");
    }

    /// Glob / Grep の path 省略は cwd 扱い → allow。明示なら判定に載る。
    #[test]
    fn glob_and_grep_default_to_cwd() {
        assert!(is_allow(&decide(
            "Grep",
            &json!({"pattern": "延床"}),
            &policy()
        )));
        assert!(is_allow(&decide(
            "Glob",
            &json!({"pattern": "*.pdf", "path": "/Users/x/Box/架空製作所第1工場/02_構造図"}),
            &policy()
        )));
    }

    /// Bash は判断しない（§8-10）— コマンド文字列からパスを確実に取れない。
    #[test]
    fn bash_is_never_decided() {
        let d = decide(
            "Bash",
            &json!({"command": "sed -i s/a/b/ ../01_意匠図/A-07.pdf"}),
            &policy(),
        );
        assert!(d.is_none());
    }

    /// 案件フォルダ未紐付けなら何も判断しない（全部カード）。
    #[test]
    fn no_case_dir_means_no_decision() {
        let d = decide(
            "Read",
            &json!({"file_path": "/anything"}),
            &PathPolicy::none(),
        );
        assert!(d.is_none());
    }

    /// references は Read allow / Write deny（§4.4）。
    #[test]
    fn references_are_read_only() {
        let mut p = policy();
        p.references.push(PathBuf::from("/Users/x/社内/標準単価表"));
        assert!(is_allow(&decide(
            "Read",
            &json!({"file_path": "/Users/x/社内/標準単価表/2026.xlsx"}),
            &p
        )));
        assert!(is_deny(&decide(
            "Write",
            &json!({"file_path": "/Users/x/社内/標準単価表/2026.xlsx"}),
            &p
        )));
    }

    /// **NFD と NFC が混ざっても同じパスとして判定する**（2026-09-02 実機）。
    ///
    /// APFS / Google Drive はパスを NFD（`ト` + 結合濁点）で返し、rfd の picker もそれを
    /// そのまま `case_dir` に入れる。一方 Agent が tool 入力に書くパスは NFC（`ド` 1 文字）。
    /// `マイドライブ` を含む Google Drive 配下の案件は**全部**この不一致を踏み、`starts_with` が
    /// 外れて自動 allow が効かなくなる（安全側だが §7-6c「人は 0 回」が崩れる）。
    #[test]
    fn nfd_case_dir_matches_nfc_tool_input() {
        // case_dir は FS 由来（NFD）、tool 入力は Agent 由来（NFC）。
        let nfd = "/Users/x/Library/CloudStorage/GoogleDrive-a@b/マイト\u{3099}ライフ\u{3099}/案件/架空製作所第1工場";
        let nfc =
            "/Users/x/Library/CloudStorage/GoogleDrive-a@b/マイドライブ/案件/架空製作所第1工場";
        assert_ne!(nfd, nfc, "前提: 生の文字列は別物");
        let p = PathPolicy::for_case(Path::new(nfd));
        assert!(is_allow(&decide(
            "Read",
            &json!({"file_path": format!("{nfc}/01_意匠図/A.pdf")}),
            &p
        )));
        assert!(is_deny(&decide(
            "Edit",
            &json!({"file_path": format!("{nfc}/01_意匠図/A.pdf")}),
            &p
        )));
        // 逆向き（case_dir が NFC、入力が NFD）も同じ。
        let p2 = PathPolicy::for_case(Path::new(nfc));
        assert!(is_allow(&decide(
            "Read",
            &json!({"file_path": format!("{nfd}/01_意匠図/A.pdf")}),
            &p2
        )));
    }

    /// **path が取れない Write / Edit は allow に落とさない**（レビュー指摘 A）。
    /// 空 / 欠落 / 非文字列 / null のいずれも `None`（カード）。
    #[test]
    fn write_without_usable_path_is_not_decided() {
        for input in [
            json!({"file_path": ""}),
            json!({"file_path": "   "}),
            json!({"content": "x"}),
            json!({"file_path": 123}),
            json!({"file_path": null}),
        ] {
            for tool in ["Write", "Edit", "MultiEdit", "NotebookEdit", "Read"] {
                assert!(
                    decide(tool, &input, &policy()).is_none(),
                    "{tool} {input} は判断しない（allow に落とさない）"
                );
            }
        }
        // Glob / Grep / LS だけは path 省略 = cwd で allow。
        for tool in ["Glob", "Grep", "LS"] {
            assert!(
                is_allow(&decide(tool, &json!({}), &policy())),
                "{tool} は cwd 既定"
            );
        }
    }

    /// `GFP/` 配下の symlink が外を指していても Write を自動 allow しない（レビュー指摘 C）。
    ///
    /// unix 限定 — Windows の symlink 作成は開発者モード / 管理者権限を要求するので、
    /// テスト環境によって成否が変わる。
    #[cfg(unix)]
    #[test]
    fn write_through_symlink_inside_gfp_dir_is_not_auto_allowed() {
        let tmp = tempfile::tempdir().unwrap();
        let case = tmp.path().join("案件");
        let outside = tmp.path().join("外");
        std::fs::create_dir_all(case.join("GFP")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, case.join("GFP").join("link")).unwrap();
        let p = PathPolicy::for_case(&case);
        let target = case.join("GFP").join("link").join("A-07.pdf");
        assert!(
            decide("Write", &json!({"file_path": target.to_string_lossy()}), &p).is_none(),
            "symlink 越しの Write はカードへ"
        );
        // 同じ場所でも Read は影響なし（読み取りは危険側ではない）。
        assert!(is_allow(&decide(
            "Read",
            &json!({"file_path": target.to_string_lossy()}),
            &p
        )));
        // symlink を経由しない通常の GFP/ 配下は従来どおり allow。
        assert!(is_allow(&decide(
            "Write",
            &json!({"file_path": case.join("GFP").join("x.csv").to_string_lossy()}),
            &p
        )));
    }

    /// 案件フォルダの外（無関係な場所）は判断しない。
    #[test]
    fn unrelated_path_is_left_to_the_card() {
        assert!(decide("Read", &json!({"file_path": "/etc/hosts"}), &policy()).is_none());
        assert!(
            decide(
                "Write",
                &json!({"file_path": "/Users/x/Desktop/x.txt"}),
                &policy()
            )
            .is_none()
        );
    }
}
