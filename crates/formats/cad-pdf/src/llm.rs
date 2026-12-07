//! Anthropic Claude API 非同期クライアント (Phase 2)
//!
//! ## 方針
//! - 決定論パス (Layer 1) の補助として動作
//! - 環境変数 `ANTHROPIC_API_KEY` があれば有効、無ければ静かに無効化
//! - tokio async runtime 上で動作、複数サンプル並列処理可能
//!
//! ## 提供するメソッド
//! - `classify_label`: 不定形Space ラベル → SpaceUseType
//! - `infer_building_area`: 敷地図ラベル群 → 建築面積候補
//! - `explain_violation`: 規則違反の原因を日本語で説明
//!
//! ## 使い方
//! ```ignore
//! use cad_pdf::llm::AnthropicClient;
//! # async fn demo() {
//! if let Some(client) = AnthropicClient::from_env() {
//!     let result = client.classify_label("Cm売場").await.unwrap();
//!     println!("{:?}", result);
//! }
//! # }
//! ```

use serde::{Deserialize, Serialize};

const API_URL: &str = "https://api.anthropic.com/v1/messages";
const DEFAULT_MODEL: &str = "claude-sonnet-4-6";
const DEFAULT_MAX_TOKENS: u32 = 1024;

/// Claude API クライアント
#[derive(Debug, Clone)]
pub struct AnthropicClient {
    api_key: String,
    model: String,
    max_tokens: u32,
    http: reqwest::Client,
}

impl AnthropicClient {
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            model: DEFAULT_MODEL.into(),
            max_tokens: DEFAULT_MAX_TOKENS,
            http: reqwest::Client::new(),
        }
    }

    /// `ANTHROPIC_API_KEY` 環境変数から生成、無ければ None
    pub fn from_env() -> Option<Self> {
        std::env::var("ANTHROPIC_API_KEY").ok().map(Self::new)
    }

    /// raw API 呼出: system + user で1ターン
    async fn ask(&self, system: &str, user: &str) -> Result<String, LlmError> {
        #[derive(Serialize)]
        struct Message<'a> {
            role: &'a str,
            content: &'a str,
        }
        #[derive(Serialize)]
        struct Req<'a> {
            model: &'a str,
            max_tokens: u32,
            system: &'a str,
            messages: Vec<Message<'a>>,
        }
        #[derive(Deserialize, Debug)]
        struct RespContent {
            text: String,
        }
        #[derive(Deserialize, Debug)]
        struct Resp {
            content: Vec<RespContent>,
        }

        let body = Req {
            model: &self.model,
            max_tokens: self.max_tokens,
            system,
            messages: vec![Message {
                role: "user",
                content: user,
            }],
        };

        let resp = self
            .http
            .post(API_URL)
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", "2023-06-01")
            .header("content-type", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| LlmError::Http(e.to_string()))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(LlmError::Api(format!("status={}: {}", status, text)));
        }

        let parsed: Resp = resp
            .json()
            .await
            .map_err(|e| LlmError::Parse(e.to_string()))?;

        parsed
            .content
            .into_iter()
            .next()
            .map(|c| c.text)
            .ok_or_else(|| LlmError::Parse("empty content".into()))
    }

    /// 不定形 Space ラベルを SpaceUseType (文字列) に分類する
    ///
    /// 返り値: (use_type 名, confidence 0.0〜1.0)。判定不能なら None。
    pub async fn classify_label(&self, label: &str) -> Result<Option<(String, f64)>, LlmError> {
        let system = r#"あなたは建築の専門家です。建築平面図上の部屋ラベルを、以下の SpaceUseType のいずれかに分類してください。

候補 (この中から1つ):
LivingRoom, Bedroom, ChildrenRoom, Kitchen, Dining, Bathroom, Washroom, Toilet,
Entrance, EntranceHall, Hallway, Stairway, Storage, Closet, StorageRoom, EarthenFloor,
Office, MeetingRoom, SalesFloor, Backyard, Warehouse, MachineRoom, ParkingSpace,
PipeSpace, ElectricalShaft, DuctSpace, ElevatorShaft, Other

返答形式: JSON のみ
{"use_type": "<候補>", "confidence": <0.0〜1.0>}

確信できない場合 {"use_type": null, "confidence": 0.0}"#;

        let user = format!(
            "ラベル: \"{}\"\n\nこのラベルの SpaceUseType を分類してください。",
            label
        );
        let response = self.ask(system, &user).await?;

        let json_str = extract_json(&response);
        #[derive(Deserialize)]
        struct Parsed {
            use_type: Option<String>,
            #[serde(default)]
            confidence: f64,
        }
        let parsed: Parsed = serde_json::from_str(json_str)
            .map_err(|e| LlmError::Parse(format!("{}: raw={}", e, response)))?;

        Ok(parsed
            .use_type
            .filter(|_| parsed.confidence >= 0.3)
            .map(|ut| (ut, parsed.confidence)))
    }

    /// 敷地図の面積ラベル群から建築面積を判定
    pub async fn infer_building_area(
        &self,
        labels: &[(String, f64)],
    ) -> Result<Option<(String, f64)>, LlmError> {
        if labels.is_empty() {
            return Ok(None);
        }

        let labels_str: String = labels
            .iter()
            .map(|(l, v)| format!("- \"{}\" = {:.2} m²", l, v))
            .collect::<Vec<_>>()
            .join("\n");

        let system = r#"あなたは建築・不動産の専門家です。敷地図から抽出された面積ラベルのリストから、
建物の「建築面積」(= 1F 水平投影面積、建蔽率計算に使う) に該当するラベルを1つ選んでください。

判断基準:
- 敷地面積は除外
- 延床面積 (多階合算) は除外
- 各部屋個別ではなく、1Fの建物合計面積を選ぶ
- 「1F」「建築面積」「建物合計」等の集約ラベル優先

返答形式: JSON のみ
{"label": "<選んだラベル文字列>", "confidence": <0.0〜1.0>}

確信できない場合 {"label": null, "confidence": 0.0}"#;

        let user = format!("ラベル一覧:\n{}\n\n建築面積を選んでください。", labels_str);
        let response = self.ask(system, &user).await?;

        let json_str = extract_json(&response);
        #[derive(Deserialize)]
        struct Parsed {
            label: Option<String>,
            #[serde(default)]
            confidence: f64,
        }
        let parsed: Parsed = serde_json::from_str(json_str)
            .map_err(|e| LlmError::Parse(format!("{}: raw={}", e, response)))?;

        if let Some(label) = parsed.label.filter(|_| parsed.confidence >= 0.3)
            && let Some((l, v)) = labels.iter().find(|(l, _)| l == &label)
        {
            return Ok(Some((l.clone(), *v)));
        }
        Ok(None)
    }

    /// 規則違反の原因を日本語で説明する
    pub async fn explain_violation(
        &self,
        rule_id: &str,
        rule_title: &str,
        context: &str,
    ) -> Result<String, LlmError> {
        let system = "あなたは建築基準法・建築法規の専門家です。与えられた規則違反について、\n\
                      建築設計者に向けて 200 字程度で原因と対応策を日本語で説明してください。";
        let user = format!(
            "規則 ID: {}\n規則タイトル: {}\n文脈: {}",
            rule_id, rule_title, context
        );
        self.ask(system, &user).await
    }

    /// 複数ラベルを並列で分類する (futures::join_all 使用)
    pub async fn classify_labels_batch(
        &self,
        labels: &[String],
    ) -> Vec<Result<Option<(String, f64)>, LlmError>> {
        use futures::future::join_all;
        let futures_iter = labels.iter().map(|l| self.classify_label(l));
        join_all(futures_iter).await
    }
}

/// 返答文字列から JSON ブロックを抽出 (LLM が余分な文字を付けても対応)
fn extract_json(s: &str) -> &str {
    let start = s.find('{').unwrap_or(0);
    let end = s.rfind('}').map(|i| i + 1).unwrap_or(s.len());
    &s[start..end]
}

/// LLM エラー
#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("HTTP error: {0}")]
    Http(String),
    #[error("API error: {0}")]
    Api(String),
    #[error("Parse error: {0}")]
    Parse(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_json_from_wrapped() {
        let s = "ここから JSON: {\"label\": \"1F\", \"confidence\": 0.9} 以上";
        assert_eq!(extract_json(s), "{\"label\": \"1F\", \"confidence\": 0.9}");
    }

    #[test]
    fn from_env_returns_none_if_unset() {
        unsafe {
            std::env::remove_var("ANTHROPIC_API_KEY");
        }
        assert!(AnthropicClient::from_env().is_none());
    }
}
