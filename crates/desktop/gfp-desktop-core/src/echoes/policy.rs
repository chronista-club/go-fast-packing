use std::path::{Component, Path, PathBuf};

use unicode_normalization::UnicodeNormalization as _;

use super::host::PermissionDecision;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathPolicy {
    pub gfp_dir: Option<PathBuf>,
    pub case_dir: Option<PathBuf>,
    pub references: Vec<PathBuf>,
}

impl PathPolicy {
    pub fn none() -> Self {
        Self::default()
    }

    pub fn for_case(case_dir: &Path) -> Self {
        Self {
            gfp_dir: Some(super::workspace::case_gfp_dir(case_dir)),
            case_dir: Some(case_dir.to_path_buf()),
            references: Vec::new(),
        }
    }
}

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

// tempdir や Drive ルート等の祖先 symlink で誤拒否しないよう base より下の要素だけ symlink 検査する。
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
            Err(_) => return false,
        }
    }
    false
}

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

pub fn decide(
    tool_name: &str,
    input: &serde_json::Value,
    policy: &PathPolicy,
) -> Option<PermissionDecision> {
    let class = classify(tool_name);
    if class == ToolClass::Other {
        return None;
    }
    let (Some(gfp_dir), Some(case_dir)) = (policy.gfp_dir.as_deref(), policy.case_dir.as_deref())
    else {
        return None;
    };
    let target = target_path(tool_name, input, gfp_dir)?;
    let gfp_dir = normalize(gfp_dir);
    let case_dir = normalize(case_dir);

    // cwd（GFP/）配下は読み書きとも allow。ただし Write 系は外向き脱出を防ぐため木の中の symlink 越しなら自動許可しない。
    if target.starts_with(&gfp_dir) {
        if class == ToolClass::Write && crosses_symlink(&target, &gfp_dir) {
            return None;
        }
        return Some(allow());
    }
    let in_case = target.starts_with(&case_dir);
    let in_refs = policy
        .references
        .iter()
        .any(|r| target.starts_with(normalize(r)));
    if !(in_case || in_refs) {
        return None;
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

    #[test]
    fn read_of_drawing_in_case_folder_is_auto_allowed() {
        let d = decide(
            "Read",
            &json!({"file_path": "/Users/x/Box/架空製作所第1工場/01_意匠図/A-07.pdf"}),
            &policy(),
        );
        assert!(is_allow(&d));
    }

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
        let Some(PermissionDecision::Deny { message }) = decide(
            "Edit",
            &json!({"file_path": "/Users/x/Box/架空製作所第1工場/見積依頼書.pdf"}),
            &policy(),
        ) else {
            panic!()
        };
        assert!(message.contains("読み取り専用"));
        let gfp_dir =
            normalize(&std::path::Path::new("/Users/x/Box/架空製作所第1工場").join("GFP"));
        assert!(message.contains(gfp_dir.to_string_lossy().as_ref()));
    }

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
        assert!(
            decide(
                "Read",
                &json!({"file_path": "../../別案件/x.pdf"}),
                &policy()
            )
            .is_none()
        );
    }

    #[test]
    fn sibling_folder_with_common_prefix_is_not_inside() {
        let d = decide(
            "Read",
            &json!({"file_path": "/Users/x/Box/架空製作所第1工場_旧/A.pdf"}),
            &policy(),
        );
        assert!(d.is_none(), "前方一致で誤って allow しない");
    }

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

    #[test]
    fn bash_is_never_decided() {
        let d = decide(
            "Bash",
            &json!({"command": "sed -i s/a/b/ ../01_意匠図/A-07.pdf"}),
            &policy(),
        );
        assert!(d.is_none());
    }

    #[test]
    fn no_case_dir_means_no_decision() {
        let d = decide(
            "Read",
            &json!({"file_path": "/anything"}),
            &PathPolicy::none(),
        );
        assert!(d.is_none());
    }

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

    #[test]
    fn nfd_case_dir_matches_nfc_tool_input() {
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
        let p2 = PathPolicy::for_case(Path::new(nfc));
        assert!(is_allow(&decide(
            "Read",
            &json!({"file_path": format!("{nfd}/01_意匠図/A.pdf")}),
            &p2
        )));
    }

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
        for tool in ["Glob", "Grep", "LS"] {
            assert!(
                is_allow(&decide(tool, &json!({}), &policy())),
                "{tool} は cwd 既定"
            );
        }
    }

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
