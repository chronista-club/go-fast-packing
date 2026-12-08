use tokio::sync::broadcast;

use super::agy_host::AgyAgentHost;
use super::codex_host::CodexAgentHost;
use super::event::EchoesEvent;
use super::host::{EchoesAgentHost, PermissionDecision};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    #[default]
    Claude,
    Codex,
    Agy,
}

impl EngineKind {
    pub const ALL: [EngineKind; 3] = [Self::Claude, Self::Codex, Self::Agy];

    /// 文字列 → engine。対応表の SSOT（catalog の engine 値 / IPC の engine field を解く）。
    /// （`from_str` 名は std の `FromStr` と紛らわしい（clippy）ため `parse`。）
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "claude" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            "agy" => Some(Self::Agy),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Agy => "agy",
        }
    }

    pub fn model_switchable(self) -> bool {
        matches!(self, Self::Claude)
    }

    pub fn permission_switchable(self) -> bool {
        matches!(self, Self::Claude)
    }
}

pub enum ChatHost {
    Claude(Box<EchoesAgentHost>),
    Codex(CodexAgentHost),
    Agy(AgyAgentHost),
}

impl ChatHost {
    pub fn subscribe(&self) -> broadcast::Receiver<EchoesEvent> {
        match self {
            Self::Claude(h) => h.subscribe(),
            Self::Codex(h) => h.subscribe(),
            Self::Agy(h) => h.subscribe(),
        }
    }

    pub async fn submit(&self, prompt: &str) -> anyhow::Result<()> {
        match self {
            Self::Claude(h) => h.submit(prompt).await,
            Self::Codex(h) => h.submit(prompt).await,
            Self::Agy(h) => h.submit(prompt).await,
        }
    }

    pub async fn respond_permission(
        &self,
        request_id: &str,
        decision: &PermissionDecision,
    ) -> anyhow::Result<()> {
        match self {
            Self::Claude(h) => h.respond_permission(request_id, decision).await,
            Self::Codex(_) => anyhow::bail!("Codex の要求には専用の回答経路を使ってください"),
            Self::Agy(_) => anyhow::bail!("Gemini は自動承認モードで動作しています"),
        }
    }

    pub async fn set_permission_mode(&self, mode: &str) -> anyhow::Result<()> {
        match self {
            Self::Claude(h) => h.set_permission_mode(mode).await,
            Self::Codex(_) | Self::Agy(_) => Ok(()),
        }
    }

    pub async fn stop(&mut self) {
        match self {
            Self::Claude(h) => {
                let _ = h.stop().await;
            }
            Self::Codex(h) => h.stop(),
            Self::Agy(h) => h.stop(),
        }
    }

    pub fn engine(&self) -> EngineKind {
        match self {
            Self::Claude(_) => EngineKind::Claude,
            Self::Codex(_) => EngineKind::Codex,
            Self::Agy(_) => EngineKind::Agy,
        }
    }
}

impl std::fmt::Debug for ChatHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Claude(_) => "ChatHost::Claude",
            Self::Codex(_) => "ChatHost::Codex",
            Self::Agy(_) => "ChatHost::Agy",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_kind_roundtrip_covers_all() {
        for kind in EngineKind::ALL {
            assert_eq!(EngineKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(EngineKind::parse("cursor"), None, "非対応 engine は None");
        assert_eq!(EngineKind::parse(""), None);
    }

    #[test]
    fn default_is_claude() {
        assert_eq!(EngineKind::default(), EngineKind::Claude);
    }

    #[test]
    fn only_claude_is_permission_switchable() {
        assert!(EngineKind::Claude.permission_switchable());
        assert!(!EngineKind::Codex.permission_switchable());
    }

    #[test]
    fn only_claude_is_model_switchable() {
        assert!(EngineKind::Claude.model_switchable());
        assert!(!EngineKind::Codex.model_switchable());
    }
}
