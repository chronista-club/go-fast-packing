//! チャット状態・入力モード・テーマ写像の Pure Core（GUI 非依存・決定論）。

use std::collections::VecDeque;

use creo_ui_gpui::CreoThemeId;
use gfp_desktop_core::echoes::{EchoesEvent, EngineKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposerMode {
    Idle,
    SteerStreaming,
    QueueOnlyStreaming,
}

/// 応答中の即時送信（mid-turn steer）に対応するエンジン。
/// Claude (`stream-json` stdin) と Gemini (`agy` / ACP `HostOptions::steer`) が対応。
pub fn supports_steer(engine: EngineKind) -> bool {
    matches!(engine, EngineKind::Claude | EngineKind::Agy)
}

/// 応答中・停止処理中の状態から入力モードを決める（純関数）。
/// 停止処理中（`cancel_grace`）は誤 steer を防ぐため `QueueOnlyStreaming` へ倒す。
pub fn composer_mode_of(busy: bool, engine: EngineKind, stopping: bool) -> ComposerMode {
    if !busy {
        return ComposerMode::Idle;
    }
    if stopping {
        return ComposerMode::QueueOnlyStreaming;
    }
    if supports_steer(engine) {
        ComposerMode::SteerStreaming
    } else {
        ComposerMode::QueueOnlyStreaming
    }
}

pub fn engine_label(engine: EngineKind) -> &'static str {
    match engine {
        EngineKind::Claude => "Claude",
        EngineKind::Codex => "Codex",
        EngineKind::Agy => "Gemini",
    }
}

pub fn parse_engine_str(raw: &str) -> Option<EngineKind> {
    match raw.trim() {
        "claude" => Some(EngineKind::Claude),
        "codex" => Some(EngineKind::Codex),
        "agy" => Some(EngineKind::Agy),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GfpTheme {
    OldSchool,
    Mint,
    Sora,
    Contrast,
}

impl GfpTheme {
    pub const ALL: [Self; 4] = [Self::OldSchool, Self::Mint, Self::Sora, Self::Contrast];

    pub fn id(self) -> &'static str {
        match self {
            Self::OldSchool => "oldschool",
            Self::Mint => "mint",
            Self::Sora => "sora",
            Self::Contrast => "contrast",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::OldSchool => "OldSchool",
            Self::Mint => "Mint",
            Self::Sora => "Sora",
            Self::Contrast => "Contrast",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::OldSchool => Self::Mint,
            Self::Mint => Self::Sora,
            Self::Sora => Self::Contrast,
            Self::Contrast => Self::OldSchool,
        }
    }

    pub fn from_saved(raw: Option<&str>) -> Self {
        Self::from_saved_with_mode(raw).0
    }

    pub fn from_saved_with_mode(raw: Option<&str>) -> (Self, bool) {
        let s = raw.map(str::trim).unwrap_or("");
        let dark = !s.ends_with("-light");
        let base = s
            .strip_suffix("-dark")
            .or_else(|| s.strip_suffix("-light"))
            .unwrap_or(s);
        let theme = match base {
            "mint" => Self::Mint,
            "sora" => Self::Sora,
            "contrast" => Self::Contrast,
            _ => Self::OldSchool,
        };
        (theme, dark)
    }

    pub fn saved_id(self, dark: bool) -> String {
        format!("{}-{}", self.id(), if dark { "dark" } else { "light" })
    }

    pub fn creo_theme_id(self) -> CreoThemeId {
        self.creo_theme_id_with(true)
    }

    pub fn creo_theme_id_with(self, dark: bool) -> CreoThemeId {
        match (self, dark) {
            (Self::OldSchool, true) => CreoThemeId::OldschoolDark,
            (Self::OldSchool, false) => CreoThemeId::OldschoolLight,
            (Self::Mint, true) => CreoThemeId::MintDark,
            (Self::Mint, false) => CreoThemeId::MintLight,
            (Self::Sora, true) => CreoThemeId::SoraDark,
            (Self::Sora, false) => CreoThemeId::SoraLight,
            (Self::Contrast, true) => CreoThemeId::ContrastDark,
            (Self::Contrast, false) => CreoThemeId::ContrastLight,
        }
    }
}

/// チャット下部コンポーザに表示するモデル・思考・モード設定（Pure Core）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineConfigState {
    pub model: String,
    pub thinking: String,
    pub mode: String,
}

impl EngineConfigState {
    pub fn default_for(engine: EngineKind) -> Self {
        match engine {
            EngineKind::Claude => Self {
                model: "sonnet".into(),
                thinking: "medium".into(),
                mode: "auto".into(),
            },
            EngineKind::Agy => Self {
                model: "Gemini Neon".into(),
                thinking: "Medium".into(),
                mode: "default".into(),
            },
            EngineKind::Codex => Self {
                model: "gpt-5.4".into(),
                thinking: "high".into(),
                mode: "default".into(),
            },
        }
    }

    pub fn model_options(engine: EngineKind) -> &'static [(&'static str, &'static str)] {
        match engine {
            EngineKind::Claude => &[("sonnet", "Sonnet"), ("opus", "Opus"), ("haiku", "Haiku")],
            EngineKind::Agy => &[
                ("Gemini Neon", "Gemini Neon"),
                ("Gemini Carbon", "Gemini Carbon"),
                ("Gemini Helium", "Gemini Helium"),
            ],
            EngineKind::Codex => &[
                ("gpt-5.4", "gpt-5.4"),
                ("gpt-5.3-codex", "gpt-5.3-codex"),
                ("o4-mini", "o4-mini"),
            ],
        }
    }

    pub fn thinking_options(engine: EngineKind) -> &'static [(&'static str, &'static str)] {
        match engine {
            EngineKind::Claude => &[("low", "素早く"), ("medium", "標準"), ("high", "じっくり")],
            EngineKind::Agy => &[
                ("Low", "素早く"),
                ("Medium", "標準"),
                ("High", "じっくり"),
                ("XHigh", "徹底"),
            ],
            EngineKind::Codex => &[
                ("low", "low"),
                ("medium", "medium"),
                ("high", "high"),
                ("xhigh", "xhigh"),
            ],
        }
    }

    pub fn mode_options(engine: EngineKind) -> &'static [(&'static str, &'static str)] {
        match engine {
            EngineKind::Claude => &[
                ("auto", "自動"),
                ("acceptEdits", "自動編集"),
                ("plan", "計画のみ"),
                ("default", "確認あり"),
            ],
            EngineKind::Agy => &[("default", "通常"), ("plan", "計画")],
            EngineKind::Codex => &[],
        }
    }

    pub fn cycle_in(options: &[(&'static str, &'static str)], current: &str) -> String {
        if options.is_empty() {
            return current.to_string();
        }
        let idx = options
            .iter()
            .position(|(v, _)| *v == current)
            .map(|i| (i + 1) % options.len())
            .unwrap_or(0);
        options[idx].0.to_string()
    }

    pub fn display_of(options: &[(&'static str, &'static str)], current: &str) -> String {
        options
            .iter()
            .find(|(v, _)| *v == current)
            .map(|(_, label)| (*label).to_string())
            .unwrap_or_else(|| current.to_string())
    }
}

/// 左レールのチャットツリーにぶら下げる会話サマリ（Pure Core）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationSummary {
    pub key: String,
    pub title: String,
    pub engine: EngineKind,
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScreenId {
    #[default]
    Home,
    Sources,
    Cad,
    Estimate,
    Delivery,
}

impl ScreenId {
    pub const ALL: [Self; 5] = [
        Self::Home,
        Self::Sources,
        Self::Cad,
        Self::Estimate,
        Self::Delivery,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "ホーム",
            Self::Sources => "資料",
            Self::Cad => "CAD",
            Self::Estimate => "積算",
            Self::Delivery => "成果品・納品",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssistantBlock {
    Text(String),
    Thinking(String),
    Tool {
        id: String,
        name: String,
        done: bool,
        is_error: bool,
    },
    Notice(String),
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatTurn {
    User(String),
    Assistant { blocks: Vec<AssistantBlock> },
}

#[derive(Debug, Clone, Default)]
pub struct ProjectChatState {
    pub turns: Vec<ChatTurn>,
    pub busy: bool,
    pub stopping: bool,
    pub replaying: bool,
    pub followups: VecDeque<(u64, String)>,
    pub model: Option<String>,
    next_followup_id: u64,
}

impl ProjectChatState {
    pub fn push_user(&mut self, text: String) {
        self.turns.push(ChatTurn::User(text));
    }

    pub fn enqueue_followup(&mut self, text: String) -> u64 {
        self.next_followup_id += 1;
        let id = self.next_followup_id;
        self.followups.push_back((id, text));
        id
    }

    pub fn remove_followup(&mut self, id: u64) {
        self.followups.retain(|(item_id, _)| *item_id != id);
    }

    pub fn pop_followup(&mut self) -> Option<String> {
        self.followups.pop_front().map(|(_, text)| text)
    }

    fn ensure_assistant_blocks(&mut self) -> &mut Vec<AssistantBlock> {
        let needs_new = !matches!(self.turns.last(), Some(ChatTurn::Assistant { .. }));
        if needs_new {
            self.turns.push(ChatTurn::Assistant { blocks: Vec::new() });
        }
        match self.turns.last_mut() {
            Some(ChatTurn::Assistant { blocks }) => blocks,
            _ => unreachable!(),
        }
    }

    /// `EchoesEvent` をチャット状態へ畳み込む（純関数）。
    /// `TurnCompleted` かつ停止割り込みでなかった場合、応答後送信キューの先頭を返す。
    pub fn fold_event(&mut self, event: &EchoesEvent) -> Option<String> {
        match event {
            EchoesEvent::ReplayStart => {
                self.turns.clear();
                self.busy = false;
                self.stopping = false;
                self.replaying = true;
            }
            EchoesEvent::ReplayEnd { in_flight } => {
                self.replaying = false;
                self.busy = *in_flight;
                if !in_flight {
                    self.stopping = false;
                }
            }
            EchoesEvent::SessionInit { model: Some(m), .. } => {
                self.model = Some(m.clone());
            }
            EchoesEvent::UserMessage { text } => {
                self.turns.push(ChatTurn::User(text.clone()));
            }
            EchoesEvent::MessageChunk { text } => {
                let blocks = self.ensure_assistant_blocks();
                if let Some(AssistantBlock::Text(buf)) = blocks.last_mut() {
                    buf.push_str(text);
                } else {
                    blocks.push(AssistantBlock::Text(text.clone()));
                }
            }
            EchoesEvent::CodexMessage { text, append, .. } => {
                let blocks = self.ensure_assistant_blocks();
                if *append {
                    if let Some(AssistantBlock::Text(buf)) = blocks.last_mut() {
                        buf.push_str(text);
                    } else {
                        blocks.push(AssistantBlock::Text(text.clone()));
                    }
                } else if let Some(AssistantBlock::Text(buf)) = blocks.last_mut() {
                    *buf = text.clone();
                } else {
                    blocks.push(AssistantBlock::Text(text.clone()));
                }
            }
            EchoesEvent::ThoughtChunk { text } => {
                let blocks = self.ensure_assistant_blocks();
                if let Some(AssistantBlock::Thinking(buf)) = blocks.last_mut() {
                    buf.push_str(text);
                } else {
                    blocks.push(AssistantBlock::Thinking(text.clone()));
                }
            }
            EchoesEvent::ToolCall { id, name, .. } => {
                let blocks = self.ensure_assistant_blocks();
                blocks.push(AssistantBlock::Tool {
                    id: id.clone(),
                    name: name.clone(),
                    done: false,
                    is_error: false,
                });
            }
            EchoesEvent::ToolCallUpdate {
                tool_use_id,
                is_error,
                ..
            } => {
                for turn in self.turns.iter_mut().rev() {
                    if let ChatTurn::Assistant { blocks } = turn
                        && let Some(AssistantBlock::Tool {
                            done,
                            is_error: err_flag,
                            ..
                        }) = blocks.iter_mut().rev().find(
                            |b| matches!(b, AssistantBlock::Tool { id, .. } if id == tool_use_id),
                        )
                    {
                        *done = true;
                        *err_flag = *is_error;
                        break;
                    }
                }
            }
            EchoesEvent::Notice { message } => {
                let blocks = self.ensure_assistant_blocks();
                blocks.push(AssistantBlock::Notice(message.clone()));
            }
            EchoesEvent::Error { message } => {
                let blocks = self.ensure_assistant_blocks();
                blocks.push(AssistantBlock::Error(message.clone()));
                self.busy = false;
                self.stopping = false;
            }
            EchoesEvent::EngineExited { message } => {
                let blocks = self.ensure_assistant_blocks();
                blocks.push(AssistantBlock::Error(message.clone()));
                self.busy = false;
                self.stopping = false;
            }
            EchoesEvent::TurnCompleted { .. } => {
                let was_stopping = self.stopping;
                self.busy = false;
                self.stopping = false;
                if !self.replaying && !was_stopping {
                    return self.pop_followup();
                }
            }
            EchoesEvent::CodexHistory {
                events, in_flight, ..
            } => {
                self.turns.clear();
                let prev = self.replaying;
                self.replaying = true;
                for ev in events {
                    let _ = self.fold_event(ev);
                }
                self.replaying = prev;
                self.busy = *in_flight;
                if !in_flight {
                    self.stopping = false;
                }
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composer_mode_matches_vp_steer_and_stopping_contract() {
        assert_eq!(
            composer_mode_of(false, EngineKind::Agy, false),
            ComposerMode::Idle
        );
        assert_eq!(
            composer_mode_of(true, EngineKind::Claude, false),
            ComposerMode::SteerStreaming
        );
        assert_eq!(
            composer_mode_of(true, EngineKind::Agy, false),
            ComposerMode::SteerStreaming
        );
        assert_eq!(
            composer_mode_of(true, EngineKind::Codex, false),
            ComposerMode::QueueOnlyStreaming
        );
        // 停止処理中（cancel_grace）は誤 steer を防ぐため応答後送信モードへ倒す
        assert_eq!(
            composer_mode_of(true, EngineKind::Agy, true),
            ComposerMode::QueueOnlyStreaming
        );
        assert_eq!(
            composer_mode_of(true, EngineKind::Claude, true),
            ComposerMode::QueueOnlyStreaming
        );
    }

    #[test]
    fn followup_queue_flushes_on_turn_completed_but_not_on_error_or_stop() {
        let mut st = ProjectChatState {
            busy: true,
            ..Default::default()
        };
        let id1 = st.enqueue_followup("一通目".into());
        let id2 = st.enqueue_followup("二通目".into());
        st.remove_followup(id1);
        assert_eq!(st.followups.len(), 1);
        assert_eq!(st.followups.front().map(|(id, _)| *id), Some(id2));

        // Notice では busy が落ちずキューも流れない
        assert_eq!(
            st.fold_event(&EchoesEvent::Notice {
                message: "一時通知".into()
            }),
            None
        );
        assert!(st.busy);

        // 停止操作後の TurnCompleted ではキューを自動送信しない
        st.stopping = true;
        assert_eq!(
            st.fold_event(&EchoesEvent::TurnCompleted {
                session_id: "s1".into(),
                cost_usd: None,
                context_tokens: None,
                context_window: None,
            }),
            None
        );
        assert!(!st.busy);
        assert_eq!(st.followups.len(), 1);

        // 通常完了で FIFO 取り出し
        st.busy = true;
        let next = st.fold_event(&EchoesEvent::TurnCompleted {
            session_id: "s1".into(),
            cost_usd: None,
            context_tokens: None,
            context_window: None,
        });
        assert_eq!(next.as_deref(), Some("二通目"));
        assert!(st.followups.is_empty());
    }

    #[test]
    fn replay_turn_completed_never_pops_queued_followups() {
        let mut st = ProjectChatState::default();
        st.enqueue_followup("残すべき予約".into());
        assert_eq!(st.fold_event(&EchoesEvent::ReplayStart), None);
        assert_eq!(
            st.fold_event(&EchoesEvent::TurnCompleted {
                session_id: "hist-1".into(),
                cost_usd: None,
                context_tokens: None,
                context_window: None,
            }),
            None
        );
        assert_eq!(
            st.fold_event(&EchoesEvent::ReplayEnd { in_flight: false }),
            None
        );
        assert_eq!(st.followups.len(), 1);
    }

    #[test]
    fn theme_round_trip_maps_all_four_gfp_themes() {
        for theme in GfpTheme::ALL {
            for dark in [true, false] {
                let saved = theme.saved_id(dark);
                let (parsed, parsed_dark) = GfpTheme::from_saved_with_mode(Some(&saved));
                assert_eq!(parsed, theme);
                assert_eq!(parsed_dark, dark);
                let _ = theme.creo_theme_id_with(dark);
            }
        }
        assert_eq!(
            GfpTheme::from_saved_with_mode(Some("unknown")),
            (GfpTheme::OldSchool, true)
        );
        assert_eq!(
            GfpTheme::from_saved_with_mode(None),
            (GfpTheme::OldSchool, true)
        );
        assert_eq!(GfpTheme::OldSchool.next(), GfpTheme::Mint);
        assert_eq!(GfpTheme::Contrast.next(), GfpTheme::OldSchool);
    }

    #[test]
    fn engine_config_state_cycles_and_formats_options() {
        let claude = EngineConfigState::default_for(EngineKind::Claude);
        let next_model = EngineConfigState::cycle_in(
            EngineConfigState::model_options(EngineKind::Claude),
            &claude.model,
        );
        assert_eq!(next_model, "opus");
        assert_eq!(
            EngineConfigState::display_of(
                EngineConfigState::model_options(EngineKind::Claude),
                &next_model
            ),
            "Opus"
        );
        // Codex の mode_options は空なので cycle_in は現在値を保持する
        let codex = EngineConfigState::default_for(EngineKind::Codex);
        assert!(EngineConfigState::mode_options(EngineKind::Codex).is_empty());
        assert_eq!(
            EngineConfigState::cycle_in(
                EngineConfigState::mode_options(EngineKind::Codex),
                &codex.mode
            ),
            codex.mode
        );
    }
}
