//! sessions.kdl の版と読取契約。ファイルの取得・書き戻し・退避は adapter の責務。
use std::collections::HashMap;

/// v6 = 図面・範囲・明細の照合記録。v5は数量確度と採用単価の根拠。
pub use gfp_case_format::SESSIONS_VERSION;

/// 部分集合の型でも読める。明示変換した旧schemaの裸mapもKDLとして読む。
pub fn decode_sessions<T: serde::de::DeserializeOwned>(
    raw: &str,
) -> Result<HashMap<String, T>, String> {
    let value = gfp_case_format::decode(gfp_case_format::Kind::Sessions, raw)
        .map_err(|e| format!("sessions.kdl を読めない: {e}"))?;
    crate::session::costing::guard::validate_read(&value)
        .map_err(|e| format!("金額記録を読めない: {e}"))?;
    crate::session::review_version::guard::validate_read(&value)
        .map_err(|e| format!("確認版を読めない: {e}"))?;
    match value.get("version").and_then(serde_json::Value::as_u64) {
        Some(v) if v > u64::from(SESSIONS_VERSION) => Err(format!(
            "sessions.kdl の版が新しい ({v} > {SESSIONS_VERSION}) — GFP を更新してください"
        )),
        Some(_) => value
            .get("sessions")
            .cloned()
            .and_then(|s| serde_json::from_value::<HashMap<String, T>>(s).ok())
            .ok_or_else(|| "sessions.kdl の形が読めない (sessions が無い / 形が違う)".to_string()),
        None => serde_json::from_value::<HashMap<String, T>>(value)
            .map_err(|e| format!("sessions.kdl の形が読めない: {e}")),
    }
}

#[cfg(test)]
mod kdl_tests {
    use super::*;

    #[test]
    fn sessions_require_kdl_instead_of_json_or_empty_text() {
        for raw in [r#"{"version":6,"sessions":{}}"#, "{}", "", "  "] {
            assert!(
                decode_sessions::<serde_json::Value>(raw).is_err(),
                "{raw:?}"
            );
        }
    }

    #[test]
    fn kdl_preserves_numbers_nested_extraction_and_order() {
        let raw = r#"
gfp-sessions version=1 {
    version 6
    sessions type="object" {
        s1 type="object" {
            id "s1"
            revision 18446744073709551615
            amount -9223372036854775808
            quantity 1.25
            extraction type="object" {
                empty-map type="object"
                empty-array type="array"
                values type="array" {
                    item #null
                    item #true
                    item "日本語\n図面"
                    item 2
                }
            }
        }
    }
}
"#;
        let sessions = decode_sessions::<serde_json::Value>(raw).unwrap();
        let value = &sessions["s1"];
        assert_eq!(value["revision"].as_u64(), Some(u64::MAX));
        assert_eq!(value["amount"].as_i64(), Some(i64::MIN));
        assert_eq!(value["quantity"], 1.25);
        assert_eq!(value["extraction"]["empty-map"], serde_json::json!({}));
        assert_eq!(value["extraction"]["empty-array"], serde_json::json!([]));
        assert_eq!(
            value["extraction"]["values"],
            serde_json::json!([null, true, "日本語\n図面", 2])
        );
    }
}
