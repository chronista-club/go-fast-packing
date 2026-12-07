//! 外観の操作窓。本体の状態を表示し、外観の操作だけを本体へ返す。
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tao::{
    dpi::LogicalSize,
    event_loop::EventLoopWindowTarget,
    window::{Window, WindowBuilder, WindowId},
};
use wry::{WebView, WebViewBuilder};

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    Open,
    Close,
    State { state: Value },
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PanelCommand {
    Ready,
    Close,
    Action { action: Action },
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Action {
    pub client_id: String,
    pub seq: u64,
    pub theme: String,
    pub epoch: u64,
    #[serde(flatten)]
    pub intent: Intent,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "intent", rename_all = "snake_case")]
pub enum Intent {
    ChooseTheme { theme_id: String },
    CreatePreset { name: String },
    ChoosePreset { name: String },
    ReloadPresets,
    UpdateDefault,
    Set { field: String, value: Value },
    ResetField { field: String },
    Save,
    Restore,
    Reset,
    Reload,
}

/// Editor窓からは案件・Agent・ファイル保存のIPCを直接受け付けない。
fn parse_panel(raw: &str) -> Option<PanelCommand> {
    #[derive(Deserialize)]
    struct Envelope {
        kind: String,
        cmd: PanelCommand,
    }
    let message: Envelope = serde_json::from_str(raw).ok()?;
    (message.kind == "appearance_window").then_some(message.cmd)
}

pub(crate) struct EditorWindow {
    // WebViewを先にdropし、ホストWindowより長生きさせない。
    pub webview: WebView,
    pub window: Window,
    pub ready: bool,
}

impl EditorWindow {
    pub fn build<T: 'static>(
        target: &EventLoopWindowTarget<T>,
        html: &'static str,
        on_command: impl Fn(WindowId, PanelCommand) + 'static,
    ) -> anyhow::Result<Self> {
        let window = WindowBuilder::new()
            .with_title("GFPエディタ")
            .with_inner_size(LogicalSize::new(440.0, 760.0))
            .with_min_inner_size(LogicalSize::new(360.0, 460.0))
            .build(target)?;
        let id = window.id();
        let builder = WebViewBuilder::new()
            .with_initialization_script("window.__GFP_APPEARANCE_WINDOW__ = true;")
            .with_navigation_handler(|url| {
                url == "about:blank"
                    || url == "gfp-appearance://localhost/"
                    || url == "http://gfp-appearance.localhost/"
            })
            .with_ipc_handler(move |request| {
                if let Some(command) = parse_panel(request.body()) {
                    on_command(id, command);
                }
            });
        // WindowsのNavigateToStringには2MB制限がある。本体と同様、静的protocolで配信する。
        #[cfg(target_os = "windows")]
        let builder = builder
            .with_custom_protocol("gfp-appearance".into(), move |_id, _request| {
                wry::http::Response::builder()
                    .header(wry::http::header::CONTENT_TYPE, "text/html; charset=utf-8")
                    .body(std::borrow::Cow::Borrowed(html.as_bytes()))
                    .expect("静的HTMLレスポンス")
            })
            .with_url("gfp-appearance://localhost/");
        #[cfg(not(target_os = "windows"))]
        let builder = builder.with_html(html);
        Ok(Self {
            webview: builder.build(&window)?,
            window,
            ready: false,
        })
    }

    pub fn show_state(&self, state: &Value) {
        if self.ready
            && let Err(error) = self
                .webview
                .evaluate_script(&event_js("gfp:appearance-view", state))
        {
            tracing::warn!("外観ウィンドウへ状態を送れません: {error}");
        }
    }
}

pub(crate) fn event_js(name: &str, detail: &Value) -> String {
    format!(
        "window.dispatchEvent(new CustomEvent({},{{detail:{detail}}}));",
        serde_json::to_string(name).expect("固定のイベント名")
    )
}

#[derive(Debug, PartialEq)]
pub(crate) enum CloseTarget {
    Main,
    Editor,
    Other,
}

pub(crate) fn close_target<T: Eq>(main: T, editor: Option<T>, closing: T) -> CloseTarget {
    if closing == main {
        CloseTarget::Main
    } else if editor.as_ref() == Some(&closing) {
        CloseTarget::Editor
    } else {
        CloseTarget::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_accepts_appearance_intents_but_not_app_or_file_commands() {
        assert!(parse_panel(r#"{"kind":"appearance_window","cmd":{"type":"action","action":{"client_id":"panel-1","seq":2,"theme":"mint","epoch":2,"intent":"reset_field","field":"color.header.background"}}}"#).is_some());
        assert!(parse_panel(r##"{"kind":"appearance_window","cmd":{"type":"action","action":{"client_id":"panel-1","seq":1,"theme":"mint","epoch":2,"intent":"set","field":"color.text.primary","value":"#eeeeee"}}}"##).is_some());
        for raw in [
            r#"{"kind":"echoes","cmd":{"type":"submit","text":"unexpected"}}"#,
            r#"{"kind":"appearance","cmd":{"type":"save","theme":"mint","values":{}}}"#,
            r#"{"kind":"appearance_window","cmd":{"type":"state","state":{}}}"#,
            r#"{"kind":"appearance_window","cmd":{"type":"action","action":{"client_id":"panel-1","seq":1,"theme":"mint","epoch":2,"intent":"submit"}}}"#,
        ] {
            assert!(parse_panel(raw).is_none(), "{raw}");
        }
    }

    #[test]
    fn closing_editor_or_stale_window_never_means_exit_app() {
        assert_eq!(close_target(1, Some(2), 2), CloseTarget::Editor);
        assert_eq!(close_target(1, Some(3), 2), CloseTarget::Other);
        assert_eq!(close_target(1, None, 2), CloseTarget::Other);
        assert_eq!(close_target(1, Some(2), 1), CloseTarget::Main);
    }

    #[test]
    fn editor_theme_choice_is_an_appearance_intent() {
        let raw = r#"{"kind":"appearance_window","cmd":{"type":"action","action":{"client_id":"panel-1","seq":2,"theme":"oldschool","epoch":1,"intent":"choose_theme","theme_id":"mint"}}}"#;
        assert!(parse_panel(raw).is_some());
    }
}
