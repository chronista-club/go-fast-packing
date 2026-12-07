//! Codexのプロセス限定設定。個人config.tomlには書かない。
use super::mcp_auth::McpInject;

pub fn config_overrides(mcp: &McpInject, rules: &str) -> anyhow::Result<Vec<String>> {
    let value: serde_json::Value = serde_json::from_str(&mcp.mcp_config_json)?;
    let servers = value
        .get("mcpServers")
        .and_then(|v| v.as_object())
        .ok_or_else(|| anyhow::anyhow!("積算MCPの設定がありません"))?;
    anyhow::ensure!(!servers.is_empty(), "積算MCPの設定がありません");
    anyhow::ensure!(
        mcp.api_key.is_none(),
        "Codexの積算MCPはローカルモードに対応しています"
    );
    #[derive(serde::Deserialize, serde::Serialize)]
    struct Stdio {
        command: String,
        args: Vec<String>,
        env: std::collections::BTreeMap<String, String>,
    }
    // Per-process only. Codex otherwise unions personal writable_roots into
    // runtimeWorkspaceRoots and implicitly permits $TMPDIR and /tmp.
    let mut out = vec![
        "sandbox_workspace_write.writable_roots=[]".into(),
        "sandbox_workspace_write.network_access=false".into(),
        "sandbox_workspace_write.exclude_slash_tmp=true".into(),
        "sandbox_workspace_write.exclude_tmpdir_env_var=true".into(),
    ];
    // GFP 自身が注入するサーバーだけを渡す（積算 MCP・図面 MCP・法令 MCP・Creo MCP、design 16/45）。個人設定の MCP は触らない。
    for (name, config) in servers {
        anyhow::ensure!(
            (name == super::mcp_local::SERVER_NAME
                || name == super::mcp_local::PLAN_SERVER_NAME
                || name == super::mcp_local::LAW_SERVER_NAME
                || name == crate::creo::connection::SERVER_NAME)
                && config["type"] == "stdio",
            "Codexの{name}はローカルモードに対応しています"
        );
        let stdio: Stdio = serde_json::from_value(config.clone())?;
        anyhow::ensure!(
            !stdio.command.trim().is_empty(),
            "{name}の実行ファイルがありません"
        );
        let mut server = toml::Value::try_from(stdio)?;
        let table = server.as_table_mut().expect("stdio config is a table");
        table.insert(
            "required".into(),
            toml::Value::Boolean(
                name != crate::creo::connection::SERVER_NAME
                    && name != super::mcp_local::LAW_SERVER_NAME,
            ),
        );
        table.insert("enabled".into(), toml::Value::Boolean(true));
        table.insert("startup_timeout_sec".into(), toml::Value::Integer(30));
        table.insert("tool_timeout_sec".into(), toml::Value::Integer(180));
        out.push(format!("mcp_servers.{name}={server}"));
    }
    out.push(format!(
        "developer_instructions={}",
        toml::Value::String(rules.to_string())
    ));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_owned_creo_stdio_is_injected_without_tokens_or_personal_config_changes() {
        let injection = McpInject {
            api_key: None,
            mcp_config_json: serde_json::json!({"mcpServers":{
                "gfp-creo":{"type":"stdio","command":"/Applications/GFP.app/Contents/MacOS/gfp-app",
                "args":["--creo-mcp-stdio"],"env":{"GFP_CREO_CONNECTION_ID":"connection-id"}}
            }})
            .to_string(),
        };
        let overrides = config_overrides(&injection, "rules").unwrap();
        assert!(
            overrides
                .iter()
                .any(|v| v.starts_with("mcp_servers.gfp-creo="))
        );
        assert!(
            !overrides
                .iter()
                .any(|v| v.contains("access_token") || v.contains("refresh_token"))
        );
        let config: toml::Value = toml::from_str(&overrides.join("\n")).unwrap();
        assert_eq!(
            config["mcp_servers"]["gfp-creo"]["required"].as_bool(),
            Some(false),
            "Creoの障害でローカル作業全体を止めない"
        );
    }
    use std::path::Path;

    #[test]
    fn personal_write_roots_and_temporary_directories_are_not_inherited() {
        let injection = crate::echoes::mcp_local::inject(
            Path::new("/app/gfp-estimate"),
            Path::new("/support"),
            Some(Path::new("/case")),
        );
        let values = config_overrides(&injection, "rules").unwrap();
        let config: toml::Value = toml::from_str(&values.join("\n")).unwrap();
        let policy = &config["sandbox_workspace_write"];
        assert_eq!(policy["writable_roots"].as_array().unwrap().len(), 0);
        assert_eq!(policy["network_access"].as_bool(), Some(false));
        assert_eq!(policy["exclude_slash_tmp"].as_bool(), Some(true));
        assert_eq!(policy["exclude_tmpdir_env_var"].as_bool(), Some(true));
    }

    #[test]
    fn codex_receives_case_scoped_mcp_and_rules() {
        let case = Path::new("/資料/案件 \"A\"");
        let injection = crate::echoes::mcp_local::inject(
            Path::new("/app path/gfp-estimate"),
            Path::new("/support"),
            Some(case),
        );
        let values = config_overrides(&injection, "積算ルール\n引用: \"GFP\"").unwrap();
        let merged: toml::Value = toml::from_str(&values.join("\n")).unwrap();
        let server = &merged["mcp_servers"]["gfp-estimate"];
        #[cfg(target_os = "macos")]
        {
            assert_eq!(server["command"].as_str(), Some("/usr/bin/sandbox-exec"));
            assert_eq!(server["args"][0].as_str(), Some("-p"));
            assert_eq!(server["args"][2].as_str(), Some("/app path/gfp-estimate"));
            assert_eq!(server["args"][3].as_str(), Some("--mcp-stdio"));
        }
        #[cfg(not(target_os = "macos"))]
        assert_eq!(server["command"].as_str(), Some("/app path/gfp-estimate"));
        assert_eq!(
            server["env"]["GFP_CASE_DIR"].as_str(),
            Some("/資料/案件 \"A\"")
        );
        assert_eq!(
            server["env"]["GFP_ESTIMATE_STORE_PATH"].as_str(),
            Some("/資料/案件 \"A\"/GFP/estimate/sessions.kdl")
        );
        assert_eq!(server["required"].as_bool(), Some(true));
        assert_eq!(server["tool_timeout_sec"].as_integer(), Some(180));
        assert_eq!(
            merged["developer_instructions"].as_str(),
            Some("積算ルール\n引用: \"GFP\"")
        );
        assert_eq!(merged["mcp_servers"].as_table().unwrap().len(), 1);
    }

    #[test]
    fn unsupported_transport_is_not_silently_ignored() {
        let injection = McpInject {api_key:None, mcp_config_json:r#"{"mcpServers":{"gfp-estimate":{"type":"http","url":"https://example.invalid/mcp"}}}"#.into()};
        assert!(config_overrides(&injection, "rules").is_err());
    }

    /// design 16: 図面 MCP が一緒に注入されていれば、Codex にも 2 サーバとも渡す。
    #[test]
    fn codex_receives_the_plan_server_too() {
        let case = Path::new("/資料/青葉邸");
        let injection = crate::echoes::mcp_local::inject_with_plan(
            Path::new("/app/gfp-estimate"),
            Some(Path::new("/app/gfp-plan")),
            Path::new("/support"),
            Some(case),
        );
        let values = config_overrides(&injection, "ルール").unwrap();
        let merged: toml::Value = toml::from_str(&values.join("\n")).unwrap();
        let plan = &merged["mcp_servers"]["gfp-plan"];
        assert_eq!(plan["command"].as_str(), Some("/app/gfp-plan"));
        assert_eq!(plan["env"]["GFP_CASE_DIR"].as_str(), Some("/資料/青葉邸"));
        assert_eq!(plan["required"].as_bool(), Some(true));
        assert!(
            merged["mcp_servers"]["gfp-estimate"].is_table(),
            "積算 MCP も渡る"
        );
    }
}
