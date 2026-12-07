//! Creo連携。認証情報はnativeに閉じ、案件のAtlasだけをKDLへ保存する。
use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
pub mod connection;
pub mod stdio;

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Check,
    Connect,
    Disconnect,
    Select { atlas_id: String },
    Clear,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Atlas {
    pub id: String,
    pub name: String,
    #[serde(default, rename = "displayName")]
    pub display_name: Option<String>,
    #[serde(default)]
    pub path: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    version: u32,
    project_id: String,
    atlas: Option<Atlas>,
}
pub fn selection(directory: &Path, project: &str) -> Result<Option<Atlas>> {
    let file = gfp_case_store::store::CaseFile::new(
        directory.join("creo.kdl"),
        gfp_case_store::codec::Kind::Preferences,
    )
    .scoped(directory);
    let Some(value) = file.read_value()? else {
        return Ok(None);
    };
    let saved: Saved = serde_json::from_value(value)?;
    ensure!(
        saved.version == 1 && saved.project_id == project,
        "Creo設定の版または案件が一致しません"
    );
    Ok(saved.atlas)
}
pub fn save_selection(
    directory: &Path,
    project: &str,
    atlas: Option<&str>,
    available: &[Atlas],
) -> Result<()> {
    ensure!(directory.is_dir(), "案件フォルダが見つかりません");
    selection(directory, project)?;
    let atlas = atlas
        .map(|id| {
            available
                .iter()
                .find(|a| a.id == id)
                .cloned()
                .ok_or_else(|| anyhow!("Atlasが見つかりません。接続を再確認してください"))
        })
        .transpose()?;
    gfp_case_store::store::CaseFile::new(
        directory.join("creo.kdl"),
        gfp_case_store::codec::Kind::Preferences,
    )
    .scoped(directory)
    .save(&serde_json::to_value(Saved {
        version: 1,
        project_id: project.into(),
        atlas,
    })?)
}
fn callback_code(target: &str, state: &str) -> Result<String> {
    let url = url::Url::parse(&format!("http://127.0.0.1{target}"))?;
    ensure!(url.path() == "/callback", "認証の戻り先が一致しません");
    let pairs: Vec<_> = url.query_pairs().collect();
    let unique = |key: &str| -> Result<String> {
        let values: Vec<_> = pairs
            .iter()
            .filter(|(k, _)| k == key)
            .map(|(_, v)| v.to_string())
            .collect();
        ensure!(
            values.len() == 1 && !values[0].is_empty(),
            "認証応答が不正です"
        );
        Ok(values[0].clone())
    };
    ensure!(
        unique("state")? == state,
        "認証要求が一致しません。再接続してください"
    );
    ensure!(
        !pairs.iter().any(|(k, _)| k == "error"),
        "認証がキャンセルされました"
    );
    unique("code")
}
/// SSEは完了したeventだけを読み、通知と他の要求への応答を除く。
fn rpc_message(body: &str, sse: bool, id: &Value) -> Result<Option<Value>> {
    let messages = if sse {
        let normalized = body.replace("\r\n", "\n");
        let mut events: Vec<_> = normalized.split("\n\n").collect();
        events.pop(); // 未完の末尾
        events
            .into_iter()
            .filter_map(|event| {
                let data = event
                    .lines()
                    .filter_map(|line| {
                        line.strip_prefix("data:")
                            .map(|s| s.strip_prefix(' ').unwrap_or(s))
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                (!data.is_empty()).then_some(data)
            })
            .collect::<Vec<_>>()
    } else {
        vec![body.to_owned()]
    };
    for message in messages {
        let value: Value =
            serde_json::from_str(&message).map_err(|_| anyhow!("Creoの応答を読めません"))?;
        if value.get("id") == Some(id)
            && (value.get("result").is_some() || value.get("error").is_some())
        {
            return Ok(Some(value));
        }
    }
    Ok(None)
}
fn atlas_list(result: Value) -> Result<Vec<Atlas>> {
    ensure!(
        result.get("isError") != Some(&Value::Bool(true)),
        "Atlas一覧を取得できません。再接続してください"
    );
    let items = result
        .pointer("/structuredContent/items")
        .ok_or_else(|| anyhow!("CreoのAtlas一覧を読めません"))?;
    let atlases: Vec<Atlas> =
        serde_json::from_value(items.clone()).map_err(|_| anyhow!("CreoのAtlas一覧が不正です"))?;
    ensure!(
        atlases.iter().all(|a| !a.id.is_empty()),
        "AtlasのIDがありません"
    );
    Ok(atlases)
}
pub fn chat_context(text: &str, atlas: Option<&Atlas>) -> String {
    match atlas {
        None => text.into(),
        Some(atlas) => format!(
            "[GFPの案件設定]\nCreo MemoriesのAtlas ID: {}\nこの案件の記憶操作にはこのIDを明示する。設定の切替だけで会話や記憶を自動送信・自動保存しない。利用者が依頼した範囲で利用する。\n[/GFPの案件設定]\n\n{text}",
            json!(atlas.id)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn atlas() -> Atlas {
        Atlas {
            id: "atl_real".into(),
            name: "case".into(),
            display_name: Some("案件".into()),
            path: "/case".into(),
        }
    }

    #[test]
    fn callback_rejects_wrong_state_path_and_duplicate_parameters() {
        assert_eq!(
            callback_code("/callback?code=abc&state=expected", "expected").unwrap(),
            "abc"
        );
        for target in [
            "/callback?code=abc&state=wrong",
            "/wrong?code=abc&state=expected",
            "/callback?code=abc&state=expected&state=expected",
            "/callback?code=a&code=b&state=expected",
            "/callback?error=denied&state=expected",
            "/callback?code=&state=expected",
        ] {
            assert!(callback_code(target, "expected").is_err(), "{target}");
        }
    }
    #[test]
    fn json_and_sse_match_response_id_and_reject_rpc_error() {
        let response = json!({"jsonrpc":"2.0","id":2,"result":{"ok":true}});
        assert_eq!(
            rpc_message(&response.to_string(), false, &json!(2)).unwrap(),
            Some(response.clone())
        );
        let sse = format!(
            "event: message\ndata: {{\"method\":\"notifications/progress\"}}\n\nevent: message\ndata: {response}\n\n"
        );
        assert_eq!(rpc_message(&sse, true, &json!(2)).unwrap(), Some(response));
        assert!(
            rpc_message("data: {\"id\":3,\"result\":{}}\n\n", true, &json!(2))
                .unwrap()
                .is_none()
        );
        assert!(
            rpc_message("data: {\"id\":2,\"result\":{}", true, &json!(2))
                .unwrap()
                .is_none(),
            "未完のeventを採用しない"
        );
        assert!(atlas_list(json!({"isError":true,"structuredContent":{"items":[]}})).is_err());
        assert!(
            atlas_list(json!({"content":[]})).is_err(),
            "応答があっても一覧を読めないなら未接続"
        );
        assert_eq!(
            atlas_list(json!({"structuredContent":{"items":[atlas()]}})).unwrap(),
            vec![atlas()]
        );
    }
    #[test]
    fn selection_roundtrip_is_project_bound_and_only_accepts_returned_ids() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        assert_eq!(selection(a.path(), "A").unwrap(), None);
        save_selection(a.path(), "A", Some("atl_real"), &[atlas()]).unwrap();
        assert_eq!(selection(a.path(), "A").unwrap(), Some(atlas()));
        assert_eq!(selection(b.path(), "B").unwrap(), None);
        assert!(
            selection(a.path(), "B").is_err(),
            "別案件の設定を採用しない"
        );
        assert!(save_selection(a.path(), "A", Some("guessed"), &[atlas()]).is_err());
        assert_eq!(selection(a.path(), "A").unwrap(), Some(atlas()));
        save_selection(a.path(), "A", None, &[]).unwrap();
        assert_eq!(selection(a.path(), "A").unwrap(), None);
    }
    #[test]
    fn unreadable_or_future_settings_are_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("creo.kdl"), "broken {{{").unwrap();
        assert!(save_selection(dir.path(), "A", None, &[]).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("creo.kdl")).unwrap(),
            "broken {{{"
        );
        std::fs::write(
            dir.path().join("creo.kdl"),
            gfp_case_store::codec::encode(
                gfp_case_store::codec::Kind::Preferences,
                &json!({"version":2,"project_id":"A","atlas":null}),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(selection(dir.path(), "A").is_err());
        assert!(save_selection(dir.path(), "A", None, &[]).is_err());
    }
    #[test]
    fn chat_receives_only_explicit_atlas_and_no_automatic_write_instruction() {
        assert_eq!(chat_context("質問", None), "質問");
        let context = chat_context("質問", Some(&atlas()));
        assert!(context.contains("atl_real"));
        assert!(context.contains("自動送信・自動保存しない"));
        assert!(context.ends_with("質問"));
    }
}
