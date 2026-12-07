//! engine 軸の語彙（[`EngineKind`]）と host の束ね（[`ChatHost`]）— E1（`docs/ECHOES-ENGINES.md`）
//!
//! VP `echoes/engine.rs` の GFP-local 移植。CadApp は BYO-agent の 2 本立て
//! （claude | codex）で、cursor / agy は入れない（spec §5 非目標）。
//!
//! engine は会話単位の属性。アプリ設定で変更すると同じ案件に新しい会話を作る（design05）。
//! 判定は必ず [`EngineKind::parse`] を
//! 通し、stringly 比較を散在させない（対応表をここ 1 箇所に閉じる）。

use tokio::sync::broadcast;

use super::agy_host::AgyAgentHost;
use super::codex_host::CodexAgentHost;
use super::event::EchoesEvent;
use super::host::{EchoesAgentHost, PermissionDecision};

/// engine 軸の語彙（どの頭脳か）。catalog / IPC を流れる文字列から導く。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    /// claude — 常駐 stream-json host（[`EchoesAgentHost`]）。既定。
    #[default]
    Claude,
    /// OpenAI Codex CLI — 常駐 app-server（[`CodexAgentHost`]）。
    /// ChatGPT サブスクの sign-in で使える = BYO-ChatGPT の入口。
    Codex,
    /// Google Gemini (agy CLI) — 常駐 ACP v1 host（[`AgyAgentHost`]、design 44）。
    /// 画面上の表示は `Gemini`、catalog / IPC 上の識別子は `"agy"`。
    Agy,
}

impl EngineKind {
    /// 全 engine の列挙（GUI の engine 選択肢の導出元）。
    ///
    /// 新 engine は [`Self::parse`] / [`Self::as_str`] と併せてここにも足す —
    /// roundtrip テストが片側だけの追加を検知する（VP moody 指摘の継承）。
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

    /// canonical な文字列（[`Self::parse`] の逆写像。catalog / IPC に書く値）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Agy => "agy",
        }
    }

    /// model 切替（D5c set_model）に対応するか。codex / agy は専用の設定面を使う。
    pub fn model_switchable(self) -> bool {
        matches!(self, Self::Claude)
    }

    /// Claude の承認モード切替（C3）に対応するか。Codex の要求は専用カードで扱う。
    pub fn permission_switchable(self) -> bool {
        matches!(self, Self::Claude)
    }
}

/// app 層の host 束ね — [`super::pool::LanePool`] のスロット型。
///
/// engine ごとに host の通信形式が違うが、
/// app.rs（attach / submit / remove）からは同じ操作面で扱えるよう透過する。
/// Claude 側は Box — variant サイズ差で
/// enum 全体が肥大するのを避ける（clippy::large_enum_variant）。
pub enum ChatHost {
    Claude(Box<EchoesAgentHost>),
    Codex(CodexAgentHost),
    Agy(AgyAgentHost),
}

impl ChatHost {
    /// EchoesEvent の broadcast receiver を得る（pump が購読）。
    pub fn subscribe(&self) -> broadcast::Receiver<EchoesEvent> {
        match self {
            Self::Claude(h) => h.subscribe(),
            Self::Codex(h) => h.subscribe(),
            Self::Agy(h) => h.subscribe(),
        }
    }

    /// ユーザープロンプトを投入する（1 ターン開始）。
    pub async fn submit(&self, prompt: &str) -> anyhow::Result<()> {
        match self {
            Self::Claude(h) => h.submit(prompt).await,
            Self::Codex(h) => h.submit(prompt).await,
            Self::Agy(h) => h.submit(prompt).await,
        }
    }

    /// Claude 承認カードの判断を返す（C3）。Codex / Gemini への誤配送は拒否する。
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

    /// 承認モードを実行中の engine に適用する（C3）。codex / agy は非対応なので no-op。
    pub async fn set_permission_mode(&self, mode: &str) -> anyhow::Result<()> {
        match self {
            Self::Claude(h) => h.set_permission_mode(mode).await,
            Self::Codex(_) | Self::Agy(_) => Ok(()),
        }
    }

    /// engine を停止する（evict / remove / model 差し替えの撤収経路）。
    pub async fn stop(&mut self) {
        match self {
            Self::Claude(h) => {
                let _ = h.stop().await;
            }
            Self::Codex(h) => h.stop(),
            Self::Agy(h) => h.stop(),
        }
    }

    /// この host の engine 種別（pool hit 時の engine 不一致検知に使う）。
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

    /// parse ⇄ as_str の roundtrip が ALL の全要素で成立する
    /// （新 engine の片側だけの追加をここで検知する）。
    #[test]
    fn engine_kind_roundtrip_covers_all() {
        for kind in EngineKind::ALL {
            assert_eq!(EngineKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(EngineKind::parse("cursor"), None, "非対応 engine は None");
        assert_eq!(EngineKind::parse(""), None);
    }

    /// 既定は claude（catalog の engine 未記録 = 既存セッションの後方互換）。
    #[test]
    fn default_is_claude() {
        assert_eq!(EngineKind::default(), EngineKind::Claude);
    }

    /// 承認（C3）は claude のみ（codex でセレクタを隠す / no-op になる根拠）。
    #[test]
    fn only_claude_is_permission_switchable() {
        assert!(EngineKind::Claude.permission_switchable());
        assert!(!EngineKind::Codex.permission_switchable());
    }

    /// model 切替は claude のみ（codex の set_model は no-op になる根拠）。
    #[test]
    fn only_claude_is_model_switchable() {
        assert!(EngineKind::Claude.model_switchable());
        assert!(!EngineKind::Codex.model_switchable());
    }
}
