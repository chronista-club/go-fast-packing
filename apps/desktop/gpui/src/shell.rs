//! GFP ネイティブ GPUI シェル（Design 50 Phase 1）。
//!
//! - Top Bar: アプリタイトル・案件名・5 画面ナビ・4 テーマ即切替（OldSchool / Mint / Sora / Contrast）
//! - Left Rail: 案件一覧（クリックで切替・履歴リプレイ・応答中インジケータ）
//! - Center Stage: 選択案件の概要・図面サマリ（Phase 2 で `cad-render` wgpu ビューポートを直結）
//! - Right Panel: チャットパネル（Claude / Gemini / Codex 切替・`CreoTextarea`・`今すぐ送信` / `応答後に送信`・停止）

use std::collections::HashMap;

use creo_ui_gpui::{
    CreoAppThemeExt, CreoButton, CreoButtonSize, CreoButtonVariant, CreoTextarea, CreoTheme,
    TextareaSubmitMode, logical_px, to_rgba,
};
use gfp_desktop_core::echoes::{EngineKind, ProjectRow};
use gfp_desktop_core::plan_view::PlanView;
use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::chat_model::{
    AssistantBlock, ChatTurn, ComposerMode, GfpTheme, ProjectChatState, ScreenId, composer_mode_of,
    engine_label, parse_engine_str,
};
use crate::runtime::{RuntimeCmd, RuntimeEvent, RuntimeHandle};

pub struct GfpShell {
    runtime: RuntimeHandle,
    focus_handle: FocusHandle,
    projects: Vec<ProjectRow>,
    active_project_id: Option<String>,
    active_screen: ScreenId,
    engine: EngineKind,
    theme: GfpTheme,
    settings_error: Option<String>,
    chats: HashMap<String, ProjectChatState>,
    plans: HashMap<String, PlanView>,
    composer: Entity<CreoTextarea>,
}

impl Focusable for GfpShell {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl GfpShell {
    pub fn new(
        runtime: RuntimeHandle,
        event_rx: async_channel::Receiver<RuntimeEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let weak = cx.weak_entity();
        let composer = cx.new(|cx| {
            CreoTextarea::new("チャットを入力（Enter で送信 / Shift+Enter で改行）…", cx)
                .with_submit_mode(TextareaSubmitMode::EnterSubmits)
                .with_rows(2, Some(6))
                .on_submit(move |_text, window, cx| {
                    let weak = weak.clone();
                    // CreoTextarea の exclusive lease を抜けてから読み取り・クリアする
                    window.defer(cx, move |window, cx| {
                        let _ = weak.update(cx, |shell, cx| {
                            shell.on_primary_submit(window, cx);
                        });
                    });
                })
        });

        // バックグラウンド Tokio ランタイムからのイベントを GPUI スレッドで受信
        let weak_ev = cx.weak_entity();
        cx.spawn_in(window, async move |_, cx| {
            while let Ok(event) = event_rx.recv().await {
                let ok = cx.update(|window, cx| {
                    weak_ev
                        .update(cx, |shell, cx| {
                            shell.apply_runtime_event(event, window, cx);
                        })
                        .is_ok()
                });
                if !ok.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();

        runtime.send(RuntimeCmd::LoadInitial);

        Self {
            runtime,
            focus_handle: cx.focus_handle(),
            projects: Vec::new(),
            active_project_id: None,
            active_screen: ScreenId::Home,
            engine: EngineKind::Claude,
            theme: GfpTheme::OldSchool,
            settings_error: None,
            chats: HashMap::new(),
            plans: HashMap::new(),
            composer,
        }
    }

    fn apply_runtime_event(
        &mut self,
        event: RuntimeEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            RuntimeEvent::InitialLoaded {
                projects,
                active_project_id,
                engine,
                theme,
                settings_error,
            } => {
                self.projects = projects;
                self.active_project_id = active_project_id;
                self.engine = engine;
                self.theme = theme;
                self.settings_error = settings_error;
                cx.set_creo_theme_id(theme.creo_theme_id());
            }
            RuntimeEvent::ProjectsUpdated {
                projects,
                active_project_id,
            } => {
                self.projects = projects;
                if active_project_id.is_some() {
                    self.active_project_id = active_project_id;
                }
            }
            RuntimeEvent::ChatEvent { project_id, event } => {
                let next_followup = {
                    let chat = self.chats.entry(project_id.clone()).or_default();
                    chat.fold_event(&event)
                };
                if let Some(text) = next_followup {
                    self.dispatch_submit(project_id, text);
                }
            }
            RuntimeEvent::BusyChanged { project_id, busy } => {
                let chat = self.chats.entry(project_id).or_default();
                chat.busy = busy;
                if !busy {
                    chat.stopping = false;
                }
            }
            RuntimeEvent::PlanLoaded { project_id, view } => {
                self.plans.insert(project_id, view);
            }
            RuntimeEvent::EngineChanged { engine, error } => {
                self.engine = engine;
                self.settings_error = error;
            }
            RuntimeEvent::StopFailed {
                project_id,
                message,
            } => {
                let chat = self.chats.entry(project_id).or_default();
                chat.stopping = false;
                let _ = chat.fold_event(&gfp_desktop_core::echoes::EchoesEvent::Notice { message });
            }
        }
        cx.notify();
    }

    fn active_project(&self) -> Option<&ProjectRow> {
        let id = self.active_project_id.as_deref()?;
        self.projects.iter().find(|p| p.id == id)
    }

    fn active_engine(&self) -> EngineKind {
        let busy = self.active_chat().is_some_and(|c| c.busy);
        if !busy {
            return self.engine;
        }
        self.active_project()
            .and_then(|p| parse_engine_str(&p.engine))
            .unwrap_or(self.engine)
    }

    fn active_chat(&self) -> Option<&ProjectChatState> {
        let id = self.active_project_id.as_deref()?;
        self.chats.get(id)
    }

    fn active_composer_mode(&self) -> ComposerMode {
        let (busy, stopping) = self
            .active_chat()
            .map(|c| (c.busy, c.stopping))
            .unwrap_or((false, false));
        composer_mode_of(busy, self.active_engine(), stopping)
    }

    fn select_project(&mut self, project_id: String, cx: &mut Context<Self>) {
        if self.active_project_id.as_deref() == Some(project_id.as_str()) {
            return;
        }
        self.active_project_id = Some(project_id.clone());
        self.runtime.send(RuntimeCmd::AttachProject { project_id });
        cx.notify();
    }

    fn select_theme(&mut self, theme: GfpTheme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.set_creo_theme_id(theme.creo_theme_id());
        self.runtime.send(RuntimeCmd::SetTheme { theme });
        cx.notify();
    }

    fn select_engine(&mut self, engine: EngineKind, cx: &mut Context<Self>) {
        self.engine = engine;
        self.runtime.send(RuntimeCmd::SwitchEngine { engine });
        cx.notify();
    }

    fn take_composer_text(&mut self, window: &Window, cx: &mut Context<Self>) -> String {
        let raw = self.composer.read(cx).text().trim().to_string();
        if !raw.is_empty() {
            self.composer.update(cx, |input, cx| {
                input.set_text("", window, cx);
            });
        }
        raw
    }

    fn dispatch_submit(&mut self, project_id: String, text: String) {
        let chat = self.chats.entry(project_id.clone()).or_default();
        chat.push_user(text.clone());
        chat.busy = true;
        self.runtime.send(RuntimeCmd::Submit { project_id, text });
    }

    fn on_primary_submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project_id) = self.active_project_id.clone() else {
            return;
        };
        let text = self.take_composer_text(window, cx);
        if text.is_empty() {
            return;
        }
        match self.active_composer_mode() {
            ComposerMode::Idle | ComposerMode::SteerStreaming => {
                self.dispatch_submit(project_id, text);
            }
            ComposerMode::QueueOnlyStreaming => {
                let chat = self.chats.entry(project_id).or_default();
                chat.enqueue_followup(text);
            }
        }
        cx.notify();
    }

    fn on_queue_followup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project_id) = self.active_project_id.clone() else {
            return;
        };
        let text = self.take_composer_text(window, cx);
        if text.is_empty() {
            return;
        }
        let chat = self.chats.entry(project_id).or_default();
        chat.enqueue_followup(text);
        cx.notify();
    }

    fn on_stop_turn(&mut self, cx: &mut Context<Self>) {
        let Some(project_id) = self.active_project_id.clone() else {
            return;
        };
        let chat = self.chats.entry(project_id.clone()).or_default();
        if !chat.busy || chat.stopping {
            return;
        }
        chat.stopping = true;
        self.runtime.send(RuntimeCmd::StopTurn { project_id });
        cx.notify();
    }

    fn render_top_bar(&self, theme: &CreoTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let active_name = self
            .active_project()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "案件未選択".to_string());

        div()
            .flex()
            .items_center()
            .justify_between()
            .h(logical_px(44.0))
            .px(logical_px(14.0))
            .bg(to_rgba(theme.surface_bg_subtle))
            .border_b_1()
            .border_color(to_rgba(theme.surface_border_subtle))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(logical_px(10.0))
                    .child(
                        div()
                            .text_size(logical_px(13.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(to_rgba(theme.text_primary))
                            .child("GFP"),
                    )
                    .child(
                        div()
                            .text_size(logical_px(12.0))
                            .text_color(to_rgba(theme.text_secondary))
                            .child(active_name),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(logical_px(4.0))
                            .ml(logical_px(12.0))
                            .children(ScreenId::ALL.into_iter().map(|screen| {
                                let selected = self.active_screen == screen;
                                let bg = if selected {
                                    to_rgba(theme.brand_primary_subtle)
                                } else {
                                    to_rgba(theme.surface_bg_subtle)
                                };
                                let fg = if selected {
                                    to_rgba(theme.text_primary)
                                } else {
                                    to_rgba(theme.text_secondary)
                                };
                                div()
                                    .id(SharedString::from(format!("nav-{}", screen.label())))
                                    .px(logical_px(8.0))
                                    .py(logical_px(4.0))
                                    .rounded(px(6.0))
                                    .bg(bg)
                                    .text_size(logical_px(12.0))
                                    .text_color(fg)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.active_screen = screen;
                                        cx.notify();
                                    }))
                                    .child(screen.label())
                            })),
                    ),
            )
            .child(div().flex().items_center().gap(logical_px(4.0)).children(
                GfpTheme::ALL.into_iter().map(|t| {
                    let active = self.theme == t;
                    CreoButton::new(SharedString::from(format!("theme-{}", t.id())), t.label())
                        .variant(if active {
                            CreoButtonVariant::Primary
                        } else {
                            CreoButtonVariant::Ghost
                        })
                        .size(CreoButtonSize::S)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_theme(t, cx);
                        }))
                }),
            ))
    }

    fn render_left_rail(&self, theme: &CreoTheme, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .w(logical_px(220.0))
            .flex_shrink_0()
            .h_full()
            .bg(to_rgba(theme.surface_bg_subtle))
            .border_r_1()
            .border_color(to_rgba(theme.surface_border_subtle))
            .child(
                div()
                    .px(logical_px(12.0))
                    .py(logical_px(10.0))
                    .text_size(logical_px(11.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(to_rgba(theme.text_tertiary))
                    .child(format!("案件一覧 ({})", self.projects.len())),
            )
            .child(
                div()
                    .id("project-list-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .overflow_y_scroll()
                    .px(logical_px(8.0))
                    .gap(logical_px(4.0))
                    .children(self.projects.iter().map(|proj| {
                        let pid = proj.id.clone();
                        let selected = self.active_project_id.as_deref() == Some(proj.id.as_str());
                        let busy = self.chats.get(&proj.id).is_some_and(|chat| chat.busy);
                        let eng = parse_engine_str(&proj.engine)
                            .map(engine_label)
                            .unwrap_or("Claude");
                        let bg = if selected {
                            to_rgba(theme.surface_bg_emphasis)
                        } else {
                            to_rgba(theme.surface_bg_subtle)
                        };
                        div()
                            .id(SharedString::from(format!("proj-{}", proj.id)))
                            .flex()
                            .flex_col()
                            .px(logical_px(10.0))
                            .py(logical_px(8.0))
                            .rounded(px(8.0))
                            .bg(bg)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_project(pid.clone(), cx);
                            }))
                            .child(
                                div()
                                    .text_size(logical_px(13.0))
                                    .font_weight(if selected {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::NORMAL
                                    })
                                    .text_color(to_rgba(theme.text_primary))
                                    .child(proj.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(logical_px(11.0))
                                    .text_color(to_rgba(theme.text_tertiary))
                                    .child(if busy {
                                        format!("{eng} · 応答中…")
                                    } else {
                                        eng.to_string()
                                    }),
                            )
                    })),
            )
    }

    fn render_center_stage(&self, theme: &CreoTheme) -> impl IntoElement {
        let project = self.active_project();
        let plan_summary = self
            .active_project_id
            .as_deref()
            .and_then(|id| self.plans.get(id))
            .map(|view| {
                if let Some(doc) = view.documents.first() {
                    let floor_count = doc.floors.len().max(doc.sheets.len());
                    format!("{}（{} 階分の図面を検出）", doc.path, floor_count)
                } else {
                    "図面文書（plan.gfp）はまだありません".to_string()
                }
            })
            .unwrap_or_else(|| "図面読取待機中…".to_string());

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .p(logical_px(20.0))
            .gap(logical_px(14.0))
            .bg(to_rgba(theme.surface_bg_base))
            .child(
                div()
                    .text_size(logical_px(18.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(to_rgba(theme.text_primary))
                    .child(format!(
                        "{} — {}",
                        project.map(|p| p.name.as_str()).unwrap_or("Go Fast Packing"),
                        self.active_screen.label()
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .p(logical_px(16.0))
                    .gap(logical_px(8.0))
                    .rounded(px(10.0))
                    .bg(to_rgba(theme.surface_bg_subtle))
                    .border_1()
                    .border_color(to_rgba(theme.surface_border_subtle))
                    .child(
                        div()
                            .text_size(logical_px(12.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(to_rgba(theme.text_secondary))
                            .child("Design 50 Phase 1 — GPUI ネイティブシェル並走モード"),
                    )
                    .child(
                        div()
                            .text_size(logical_px(13.0))
                            .text_color(to_rgba(theme.text_primary))
                            .child(format!("図面状況: {plan_summary}")),
                    )
                    .child(
                        div()
                            .text_size(logical_px(12.0))
                            .text_color(to_rgba(theme.text_tertiary))
                            .child(
                                "Phase 2 でこの中央エリアに cad-render (wgpu) 2D CAD ビューポート＋ GPUI オーバーレイを直結します。",
                            ),
                    ),
            )
    }

    fn render_chat_panel(&self, theme: &CreoTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let engine = self.active_engine();
        let mode = self.active_composer_mode();
        let chat = self.active_chat();
        let busy = chat.is_some_and(|c| c.busy);
        let stopping = chat.is_some_and(|c| c.stopping);
        let turns: Vec<ChatTurn> = chat.map(|c| c.turns.clone()).unwrap_or_default();
        let followups: Vec<(u64, String)> = chat
            .map(|c| c.followups.iter().cloned().collect())
            .unwrap_or_default();

        let primary_label = match mode {
            ComposerMode::Idle => "送信",
            ComposerMode::SteerStreaming => "今すぐ送信",
            ComposerMode::QueueOnlyStreaming => "応答後に送信",
        };

        let active_pid = self.active_project_id.clone();

        div()
            .flex()
            .flex_col()
            .w(logical_px(420.0))
            .flex_shrink_0()
            .h_full()
            .bg(to_rgba(theme.surface_bg_subtle))
            .border_l_1()
            .border_color(to_rgba(theme.surface_border_subtle))
            // Header
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(logical_px(12.0))
                    .py(logical_px(8.0))
                    .border_b_1()
                    .border_color(to_rgba(theme.surface_border_subtle))
                    .child(
                        div().flex().items_center().gap(logical_px(4.0)).children(
                            [EngineKind::Claude, EngineKind::Agy, EngineKind::Codex]
                                .into_iter()
                                .map(|e| {
                                    let active = engine == e;
                                    CreoButton::new(
                                        SharedString::from(format!("eng-{}", engine_label(e))),
                                        engine_label(e),
                                    )
                                    .variant(if active {
                                        CreoButtonVariant::Primary
                                    } else {
                                        CreoButtonVariant::Ghost
                                    })
                                    .size(CreoButtonSize::S)
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.select_engine(e, cx);
                                        },
                                    ))
                                }),
                        ),
                    )
                    .child(
                        CreoButton::new("new-conv", "新しい会話")
                            .variant(CreoButtonVariant::Ghost)
                            .size(CreoButtonSize::S)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(pid) = active_pid.clone() {
                                    this.runtime
                                        .send(RuntimeCmd::NewConversation { project_id: pid });
                                    cx.notify();
                                }
                            })),
                    ),
            )
            // Timeline
            .child(
                div()
                    .id("chat-timeline-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .overflow_y_scroll()
                    .p(logical_px(12.0))
                    .gap(logical_px(10.0))
                    .children(turns.into_iter().enumerate().map(|(idx, turn)| {
                        match turn {
                            ChatTurn::User(text) => div()
                                .id(SharedString::from(format!("turn-u-{idx}")))
                                .ml_auto()
                                .max_w(logical_px(340.0))
                                .px(logical_px(12.0))
                                .py(logical_px(8.0))
                                .rounded(px(10.0))
                                .bg(to_rgba(theme.brand_primary_subtle))
                                .text_size(logical_px(13.0))
                                .text_color(to_rgba(theme.text_primary))
                                .child(text),
                            ChatTurn::Assistant { blocks } => div()
                                .id(SharedString::from(format!("turn-a-{idx}")))
                                .flex()
                                .flex_col()
                                .gap(logical_px(6.0))
                                .children(blocks.into_iter().map(|block| {
                                    match block {
                                        AssistantBlock::Text(text) => div()
                                            .text_size(logical_px(13.0))
                                            .text_color(to_rgba(theme.text_primary))
                                            .child(text),
                                        AssistantBlock::Thinking(text) => div()
                                            .px(logical_px(10.0))
                                            .py(logical_px(6.0))
                                            .rounded(px(6.0))
                                            .bg(to_rgba(theme.surface_bg_base))
                                            .text_size(logical_px(11.0))
                                            .text_color(to_rgba(theme.text_tertiary))
                                            .child(format!("思考: {}", truncate_chars(&text, 240))),
                                        AssistantBlock::Tool {
                                            name,
                                            done,
                                            is_error,
                                            ..
                                        } => div()
                                            .px(logical_px(10.0))
                                            .py(logical_px(4.0))
                                            .rounded(px(6.0))
                                            .bg(to_rgba(theme.surface_bg_base))
                                            .text_size(logical_px(11.0))
                                            .text_color(to_rgba(theme.text_secondary))
                                            .child(format!(
                                                "{} {}",
                                                if is_error {
                                                    "✗"
                                                } else if done {
                                                    "✓"
                                                } else {
                                                    "…"
                                                },
                                                name
                                            )),
                                        AssistantBlock::Notice(msg) => div()
                                            .px(logical_px(10.0))
                                            .py(logical_px(6.0))
                                            .rounded(px(6.0))
                                            .bg(to_rgba(theme.surface_bg_emphasis))
                                            .text_size(logical_px(12.0))
                                            .text_color(to_rgba(theme.text_secondary))
                                            .child(msg),
                                        AssistantBlock::Error(msg) => div()
                                            .px(logical_px(10.0))
                                            .py(logical_px(6.0))
                                            .rounded(px(6.0))
                                            .bg(to_rgba(theme.semantic_error_subtle))
                                            .text_size(logical_px(12.0))
                                            .text_color(to_rgba(theme.semantic_error_text))
                                            .child(msg),
                                    }
                                })),
                        }
                    })),
            )
            // Follow-up queue dock
            .when(!followups.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(logical_px(4.0))
                        .px(logical_px(12.0))
                        .py(logical_px(8.0))
                        .border_t_1()
                        .border_color(to_rgba(theme.surface_border_subtle))
                        .bg(to_rgba(theme.surface_bg_base))
                        .child(
                            div()
                                .text_size(logical_px(11.0))
                                .text_color(to_rgba(theme.text_tertiary))
                                .child(format!("応答後に送信 ({} 件)", followups.len())),
                        )
                        .children(followups.into_iter().map(|(fid, ftext)| {
                            let pid = self.active_project_id.clone();
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(logical_px(8.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(logical_px(12.0))
                                        .text_color(to_rgba(theme.text_secondary))
                                        .child(truncate_chars(&ftext, 80)),
                                )
                                .child(
                                    CreoButton::new(
                                        SharedString::from(format!("rm-fu-{fid}")),
                                        "取消",
                                    )
                                    .variant(CreoButtonVariant::Ghost)
                                    .size(CreoButtonSize::S)
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if let Some(pid) = &pid
                                                && let Some(c) = this.chats.get_mut(pid)
                                            {
                                                c.remove_followup(fid);
                                                cx.notify();
                                            }
                                        },
                                    )),
                                )
                        })),
                )
            })
            // Composer deck
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(logical_px(8.0))
                    .p(logical_px(10.0))
                    .border_t_1()
                    .border_color(to_rgba(theme.surface_border_subtle))
                    .child(self.composer.clone())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(logical_px(6.0))
                            .child(
                                div()
                                    .text_size(logical_px(11.0))
                                    .text_color(to_rgba(theme.text_tertiary))
                                    .child(if stopping {
                                        "停止中…"
                                    } else if busy {
                                        "応答中"
                                    } else {
                                        "待機中"
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(logical_px(6.0))
                                    .when(busy && engine == EngineKind::Agy, |row| {
                                        row.child(
                                            CreoButton::new(
                                                "stop-btn",
                                                if stopping { "停止中…" } else { "停止" },
                                            )
                                            .variant(CreoButtonVariant::Secondary)
                                            .size(CreoButtonSize::S)
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.on_stop_turn(cx);
                                                }),
                                            ),
                                        )
                                    })
                                    .when(mode == ComposerMode::SteerStreaming, |row| {
                                        row.child(
                                            CreoButton::new("queue-btn", "応答後に送信")
                                                .variant(CreoButtonVariant::Secondary)
                                                .size(CreoButtonSize::S)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.on_queue_followup(window, cx);
                                                })),
                                        )
                                    })
                                    .child(
                                        CreoButton::new("send-btn", primary_label)
                                            .variant(CreoButtonVariant::Primary)
                                            .size(CreoButtonSize::S)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.on_primary_submit(window, cx);
                                            })),
                                    ),
                            ),
                    ),
            )
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

impl Render for GfpShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.creo_theme_for_window(window);
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(to_rgba(theme.surface_bg_base))
            .text_color(to_rgba(theme.text_primary))
            .child(self.render_top_bar(&theme, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(self.render_left_rail(&theme, cx))
                    .child(self.render_center_stage(&theme))
                    .child(self.render_chat_panel(&theme, cx)),
            )
    }
}
