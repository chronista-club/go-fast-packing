//! GFP ネイティブ GPUI シェル（Design 50 Phase 1）。
//!
//! - Top Bar: アプリタイトル・案件名・5 画面ナビ・4 テーマ即切替（OldSchool / Mint / Sora / Contrast）
//! - Left Rail: 案件一覧（クリックで切替・履歴リプレイ・応答中インジケータ）
//! - Center Stage: 選択案件の概要・図面サマリ（Phase 2 で `cad-render` wgpu ビューポートを直結）
//! - Right Panel: チャットパネル（Claude / Gemini / Codex 切替・`CreoTextarea`・`今すぐ送信` / `応答後に送信`・停止）

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use cad_plan::display_list::RoomLabelMode;
use cad_plan::{MaterialPalette, MaterialParams, MaterialSlot, SurfaceFinish};
use cad_render::adapter::solar_location_from_site;
use cad_render::camera::Camera;
use cad_render::scene3d::{
    Camera3d, CameraPreset, LensMm, Render3dStyle, SolarDateTime, SolarLocation, SolarPosition,
    SolarSeason, compute_solar_position, sun_light_from_solar,
};
use creo_ui_gpui::{
    CreoAppEditorExt, CreoAppThemeExt, CreoButton, CreoButtonSize, CreoButtonVariant,
    CreoEditorHost, CreoTextarea, CreoTheme, TextareaSubmitMode, logical_px, to_hsla, to_rgba,
};
use gfp_desktop_core::echoes::{EngineKind, ProjectRow};
use gfp_desktop_core::estimate::SessionView;
use gfp_desktop_core::phases::PhaseFacts;
use gfp_desktop_core::plan_view::PlanView;
use gfp_desktop_core::sources::{FileStatus, SourcesLedger};
use gfp_estimate_core::session::review_version::ReviewInput;
use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, Bounds, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement,
    PathBuilder, PathPromptOptions, Pixels, Point, Render, RenderImage, ScrollDelta, ScrollEvent,
    SharedString, StatefulInteractiveElement, Styled, StyledImage, Subscription, Window, canvas,
    div, img, point, px,
};
use serde_json::Value;
use uuid::Uuid;

use crate::cad_viewport::{
    CadDocumentBundle, CadFloorScene, CadGpuRenderer, CadPeekTab, CadRender3dRequest,
    CadRenderRequest, CadViewMode, CanvasAppearance, PickedElement, hit_test, is_dark_rgb,
    mention_prompt, palette_from_creo_theme, room_summary_rows,
};
use crate::chat_model::{
    ActionStep, ChatTurn, ComposerMode, ConversationSummary, EngineConfigState, GfpTheme,
    GroupedBlock, ProjectChatState, ScreenId, composer_mode_of, engine_label,
    group_assistant_blocks, parse_engine_str,
};
use crate::docs_model::{
    cad_export_chat_prompt, collect_cad_exports, confidence_label, deliverables_counts,
    document_chat_prompt, estimate_delivery_chat_prompt, file_kind_label, file_status_label,
    format_bytes,
};
use crate::editor_link::{
    GFP_DECK_KDL, GFP_LINK_PORT, apply_editor_field_update, gfp_editor_fields,
    gfp_editor_link_config, snapshot_field_values,
};
use crate::estimate_model::{
    EstimateSessionRow, EstimateTab, EstimateVersionRow, RestorePreviewView, ReviewPreviewView,
    ReviewReadView, build_review_create_request, build_review_restore_request,
    calculation_needs_review, confidence_badge, estimate_new_chat_prompt,
    estimate_step_chat_prompt, format_calculation_summary, format_jpy, format_qty,
    format_signed_jpy, quantity_confidence_badge, short_timestamp, summarize_session,
    summarize_takeoff,
};
use crate::rack_host::{GfpRackHost, SharedGearShutdownSlot};
use crate::runtime::{
    CreoCmdAction, CreoStatusView, DriveRootStatus, RuntimeCmd, RuntimeEvent, RuntimeHandle,
};

const DRAG_SLOP_PX: f32 = 4.0;
const MIN_CAD_SCALE: f32 = 0.004;
const MAX_CAD_SCALE: f32 = 4.0;
const SOLAR_HOUR_HALF_COUNT: u8 = 48; // 00:00 ..= 23:30 (30 分刻み)

fn format_hour_half(half: u8) -> String {
    let wrapped = half % SOLAR_HOUR_HALF_COUNT;
    format!("{:02}:{:02}", wrapped / 2, (wrapped % 2) * 30)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResizeTarget {
    LeftRail,
    CadRpeek,
    ChatPanel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CadFrameKey {
    Plan2d {
        revision: u64,
        doc_path: String,
        floor: String,
        label_mode: RoomLabelMode,
        appearance: CanvasAppearance,
        theme: GfpTheme,
        theme_dark: bool,
        width: u32,
        height: u32,
        cam_bits: [u32; 3],
    },
    Orbit3d {
        revision: u64,
        doc_path: String,
        max_floor: Option<String>,
        style: Render3dStyle,
        season: SolarSeason,
        hour_half: u8,
        solar_loc_bits: [u32; 4],
        show_site: bool,
        materials_bits: [[u32; 8]; 4],
        appearance: CanvasAppearance,
        theme: GfpTheme,
        theme_dark: bool,
        width: u32,
        height: u32,
        perspective: bool,
        cam_bits: [u32; 7],
    },
}

pub struct GfpShell {
    runtime: RuntimeHandle,
    focus_handle: FocusHandle,
    projects: Vec<ProjectRow>,
    conversations: HashMap<String, Vec<ConversationSummary>>,
    expanded_projects: HashSet<String>,
    expanded_action_trees: HashSet<String>,
    active_project_id: Option<String>,
    active_screen: ScreenId,
    engine: EngineKind,
    engine_configs: HashMap<&'static str, EngineConfigState>,
    agent_picker_open: bool,
    theme: GfpTheme,
    theme_dark: bool,
    settings_error: Option<String>,
    settings_open: bool,
    drive_status: DriveRootStatus,
    creo_status: CreoStatusView,
    creo_gen: u64,
    creo_busy: bool,
    case_notice: Option<(bool, String)>,
    chats: HashMap<String, ProjectChatState>,
    plans: HashMap<String, PlanView>,
    plan_gens: HashMap<String, u64>,
    cad_bundles: HashMap<String, CadDocumentBundle>,
    cad_bundle_gens: HashMap<String, u64>,
    sources_ledgers: HashMap<String, SourcesLedger>,
    phase_facts: HashMap<String, PhaseFacts>,
    docs_gens: HashMap<String, u64>,
    docs_scanning: HashSet<String>,
    docs_errors: HashMap<String, String>,
    selected_source_path: Option<String>,
    estimate_sessions: HashMap<String, Vec<EstimateSessionRow>>,
    estimate_active: HashMap<String, SessionView>,
    estimate_versions: HashMap<String, Vec<EstimateVersionRow>>,
    estimate_archived: HashMap<String, bool>,
    estimate_historical: HashMap<String, bool>,
    estimate_gens: HashMap<String, u64>,
    estimate_errors: HashMap<String, String>,
    estimate_tab: EstimateTab,
    review_states: HashMap<(String, String), ReviewReadView>,
    review_errors: HashMap<(String, String), String>,
    review_read_gens: HashMap<(String, String), u64>,
    review_op_gen: u64,
    review_busy: bool,
    review_preview: Option<(String, String, ReviewPreviewView, Uuid)>,
    restore_preview: Option<(String, String, RestorePreviewView, Uuid)>,
    review_notice: Option<(bool, String, Option<String>)>,
    review_ack_unresolved: bool,
    review_name_input: Entity<CreoTextarea>,
    review_reviewer_input: Entity<CreoTextarea>,
    review_scope_input: Entity<CreoTextarea>,
    review_comment_input: Entity<CreoTextarea>,
    restore_reason_input: Entity<CreoTextarea>,
    cad_mode: CadViewMode,
    cad_floor: Option<String>,
    cad_label_mode: RoomLabelMode,
    cad_rpeek_open: bool,
    cad_rpeek_tab: CadPeekTab,
    cad_3d_max_floor: Option<String>,
    cad_3d_style: Render3dStyle,
    cad_3d_perspective: bool,
    cad_3d_preset: CameraPreset,
    cad_3d_lens: LensMm,
    cad_3d_season: SolarSeason,
    /// 30 分刻みの時刻インデックス（10 = 05:00 ..= 38 = 19:00、既定 24 = 12:00）
    cad_3d_hour_half: u8,
    cad_3d_show_site: bool,
    cad_materials: MaterialPalette,
    cad_material_slot: MaterialSlot,
    cad_material_preset_idx: usize,
    cad_materials_dirty: bool,
    rack_open: bool,
    rack_host: Entity<GfpRackHost>,
    _rack_host_obs: Subscription,
    editor_host: Entity<CreoEditorHost>,
    pending_host_changes: Rc<RefCell<Vec<(String, Value)>>>,
    suppress_host_inbound: Rc<Cell<bool>>,
    _editor_host_obs: Subscription,
    lpd8_last_status: Option<String>,
    cad_appearance: CanvasAppearance,
    cad_camera: Option<Camera>,
    cad_3d_camera: Option<Camera3d>,
    cad_viewport_bounds: Rc<Cell<Bounds<Pixels>>>,
    cad_drag: Option<(Point<Pixels>, Camera, bool)>,
    cad_3d_drag: Option<(Point<Pixels>, Camera3d, bool)>,
    cad_picked: Option<PickedElement>,
    cad_gpu: Option<CadGpuRenderer>,
    cad_frame: Option<Arc<RenderImage>>,
    cad_frame_key: Option<CadFrameKey>,
    cad_render_error: Option<String>,
    chat_panel_open: bool,
    left_rail_width: f32,
    cad_rpeek_width: f32,
    chat_panel_width: f32,
    panel_resize: Option<(ResizeTarget, Pixels, f32)>,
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
        gear_shutdown_slot: SharedGearShutdownSlot,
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

        let review_name_input = cx.new(|cx| {
            CreoTextarea::new("確認版名（例: 第1回 試算確認版）", cx).with_rows(1, Some(2))
        });
        let review_reviewer_input = cx.new(|cx| {
            CreoTextarea::new("確認者（本人認証ではなく入力記録）", cx).with_rows(1, Some(2))
        });
        let review_scope_input = cx.new(|cx| {
            CreoTextarea::new("確認範囲（例: 1F土間コンクリート・内装概算）", cx)
                .with_rows(1, Some(3))
        });
        let review_comment_input =
            cx.new(|cx| CreoTextarea::new("コメント・条件メモ（任意）", cx).with_rows(2, Some(4)));
        let restore_reason_input = cx.new(|cx| {
            CreoTextarea::new("復元理由を入力（必須・新版の履歴に記録されます）", cx)
                .with_rows(2, Some(4))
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

        // LNX + creo-ui-inspector 埋込み LPD8 Rack ホストを起動（物理リースは起動時 OFF）
        let rack_host = cx.new(|_cx| GfpRackHost::new(gear_shutdown_slot));
        let rack_host_obs = cx.observe(&rack_host, |_, _, cx| cx.notify());

        let initial_materials = MaterialPalette::default();
        let initial_slot = MaterialSlot::Exterior;
        let pending_host_changes: Rc<RefCell<Vec<(String, Value)>>> =
            Rc::new(RefCell::new(Vec::new()));
        let suppress_host_inbound = Rc::new(Cell::new(false));
        let queue_for_cb = pending_host_changes.clone();
        let suppress_for_cb = suppress_host_inbound.clone();

        let fields = gfp_editor_fields(&initial_materials, initial_slot);
        let config = gfp_editor_link_config(GFP_LINK_PORT);
        let editor_host = cx.new(|cx| {
            let mut host = CreoEditorHost::new(config, fields, cx);
            host.set_deck(GFP_DECK_KDL, None, cx);
            host.add_on_value_change(move |id, val| {
                if !suppress_for_cb.get() {
                    queue_for_cb
                        .borrow_mut()
                        .push((id.to_string(), val.clone()));
                }
            });
            host
        });
        cx.set_creo_editor_host(editor_host.clone());

        let editor_host_obs = cx.observe(&editor_host, |this, _, cx| {
            this.drain_editor_host_changes(cx);
        });

        runtime.send(RuntimeCmd::LoadInitial);

        let mut engine_configs = HashMap::new();
        for eng in [EngineKind::Claude, EngineKind::Agy, EngineKind::Codex] {
            engine_configs.insert(engine_label(eng), EngineConfigState::default_for(eng));
        }

        Self {
            runtime,
            focus_handle: cx.focus_handle(),
            projects: Vec::new(),
            conversations: HashMap::new(),
            expanded_projects: HashSet::new(),
            expanded_action_trees: HashSet::new(),
            active_project_id: None,
            active_screen: ScreenId::Cad,
            engine: EngineKind::Claude,
            engine_configs,
            agent_picker_open: false,
            theme: GfpTheme::OldSchool,
            theme_dark: true,
            settings_error: None,
            settings_open: false,
            drive_status: DriveRootStatus::default(),
            creo_status: CreoStatusView::default(),
            creo_gen: 0,
            creo_busy: false,
            case_notice: None,
            chats: HashMap::new(),
            plans: HashMap::new(),
            plan_gens: HashMap::new(),
            cad_bundles: HashMap::new(),
            cad_bundle_gens: HashMap::new(),
            sources_ledgers: HashMap::new(),
            phase_facts: HashMap::new(),
            docs_gens: HashMap::new(),
            docs_scanning: HashSet::new(),
            docs_errors: HashMap::new(),
            selected_source_path: None,
            estimate_sessions: HashMap::new(),
            estimate_active: HashMap::new(),
            estimate_versions: HashMap::new(),
            estimate_archived: HashMap::new(),
            estimate_historical: HashMap::new(),
            estimate_gens: HashMap::new(),
            estimate_errors: HashMap::new(),
            estimate_tab: EstimateTab::Takeoff,
            review_states: HashMap::new(),
            review_errors: HashMap::new(),
            review_read_gens: HashMap::new(),
            review_op_gen: 0,
            review_busy: false,
            review_preview: None,
            restore_preview: None,
            review_notice: None,
            review_ack_unresolved: false,
            review_name_input,
            review_reviewer_input,
            review_scope_input,
            review_comment_input,
            restore_reason_input,
            cad_mode: CadViewMode::Plan2d,
            cad_floor: None,
            cad_label_mode: RoomLabelMode::Hybrid,
            cad_rpeek_open: true,
            cad_rpeek_tab: CadPeekTab::Rooms,
            cad_3d_max_floor: None,
            cad_3d_style: Render3dStyle::PhotorealPersp,
            cad_3d_perspective: true,
            cad_3d_preset: CameraPreset::Birdseye,
            cad_3d_lens: LensMm::Standard35,
            cad_3d_season: SolarSeason::SummerSolstice,
            cad_3d_hour_half: 24,
            cad_3d_show_site: true,
            cad_materials: initial_materials,
            cad_material_slot: initial_slot,
            cad_material_preset_idx: 0,
            cad_materials_dirty: false,
            rack_open: false,
            rack_host,
            _rack_host_obs: rack_host_obs,
            editor_host,
            pending_host_changes,
            suppress_host_inbound,
            _editor_host_obs: editor_host_obs,
            lpd8_last_status: None,
            cad_appearance: CanvasAppearance::Theme,
            cad_camera: None,
            cad_3d_camera: None,
            cad_viewport_bounds: Rc::new(Cell::new(Bounds::default())),
            cad_drag: None,
            cad_3d_drag: None,
            cad_picked: None,
            cad_gpu: CadGpuRenderer::new(),
            cad_frame: None,
            cad_frame_key: None,
            cad_render_error: None,
            chat_panel_open: true,
            left_rail_width: 220.0,
            cad_rpeek_width: 228.0,
            chat_panel_width: 420.0,
            panel_resize: None,
            composer,
        }
    }

    fn apply_runtime_event(
        &mut self,
        event: RuntimeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            RuntimeEvent::InitialLoaded {
                projects,
                conversations,
                active_project_id,
                engine,
                theme,
                theme_dark,
                settings_error,
            } => {
                self.projects = projects;
                self.conversations = conversations;
                if let Some(ref pid) = active_project_id {
                    self.expanded_projects.insert(pid.clone());
                }
                self.active_project_id = active_project_id;
                self.engine = engine;
                self.theme = theme;
                self.theme_dark = theme_dark;
                self.settings_error = settings_error;
                self.cad_frame_key = None;
                cx.set_creo_theme_id(theme.creo_theme_id_with(theme_dark));
            }
            RuntimeEvent::ProjectsUpdated {
                projects,
                conversations,
                active_project_id,
            } => {
                self.projects = projects;
                self.conversations = conversations;
                if let Some(pid) = active_project_id {
                    self.expanded_projects.insert(pid.clone());
                    if self.active_project_id.as_deref() != Some(pid.as_str()) {
                        self.reset_review_drafts(window, cx);
                    }
                    self.active_project_id = Some(pid);
                }
            }
            RuntimeEvent::ChatEvent { project_id, event } => {
                if matches!(
                    event,
                    gfp_desktop_core::echoes::EchoesEvent::ReplayStart
                        | gfp_desktop_core::echoes::EchoesEvent::CodexHistory { .. }
                ) {
                    let prefix = format!("{project_id}:");
                    self.expanded_action_trees
                        .retain(|k| !k.starts_with(&prefix));
                }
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
            RuntimeEvent::PlanLoaded {
                project_id,
                generation,
                view,
            } => {
                if self.plan_gens.get(&project_id).copied().unwrap_or(0) <= generation {
                    self.plan_gens.insert(project_id.clone(), generation);
                    self.plans.insert(project_id, view);
                }
            }
            RuntimeEvent::CaseDocsLoaded {
                project_id,
                generation,
                ledger,
                phases,
                scanning,
                error,
            } => {
                if self.docs_gens.get(&project_id).copied().unwrap_or(0) > generation {
                    return;
                }
                self.docs_gens.insert(project_id.clone(), generation);
                self.sources_ledgers.insert(project_id.clone(), ledger);
                self.phase_facts.insert(project_id.clone(), phases);
                if scanning {
                    self.docs_scanning.insert(project_id.clone());
                } else {
                    self.docs_scanning.remove(&project_id);
                }
                if let Some(err) = error {
                    self.docs_errors.insert(project_id, err);
                } else {
                    self.docs_errors.remove(&project_id);
                }
            }
            RuntimeEvent::SourcesScanFinished {
                project_id,
                generation,
                ledger,
                phases,
                error,
            } => {
                self.docs_scanning.remove(&project_id);
                if self.docs_gens.get(&project_id).copied().unwrap_or(0) > generation {
                    return;
                }
                self.docs_gens.insert(project_id.clone(), generation);
                self.sources_ledgers.insert(project_id.clone(), ledger);
                self.phase_facts.insert(project_id.clone(), phases);
                if let Some(err) = error {
                    self.docs_errors.insert(project_id, err);
                } else {
                    self.docs_errors.remove(&project_id);
                }
            }
            RuntimeEvent::EstimateLoaded {
                project_id,
                generation,
                sessions,
                session,
                versions,
                archived,
                historical,
                error,
            } => {
                if self.estimate_gens.get(&project_id).copied().unwrap_or(0) > generation {
                    return;
                }
                self.estimate_gens.insert(project_id.clone(), generation);
                self.estimate_sessions.insert(project_id.clone(), sessions);
                self.estimate_versions.insert(project_id.clone(), versions);
                self.estimate_archived.insert(project_id.clone(), archived);
                self.estimate_historical
                    .insert(project_id.clone(), historical);
                if historical {
                    self.review_preview = None;
                    self.restore_preview = None;
                }
                if let Some(s) = session {
                    let sid = s.id.clone();
                    self.estimate_active.insert(project_id.clone(), *s);
                    let key = (project_id.clone(), sid.clone());
                    let next_gen = self
                        .review_read_gens
                        .get(&key)
                        .copied()
                        .unwrap_or(0)
                        .saturating_add(1);
                    self.review_read_gens.insert(key, next_gen);
                    self.runtime.send(RuntimeCmd::LoadReviewState {
                        project_id: project_id.clone(),
                        session_id: sid,
                        generation: next_gen,
                    });
                } else {
                    self.estimate_active.remove(&project_id);
                }
                if let Some(err) = error {
                    self.estimate_errors.insert(project_id, err);
                } else {
                    self.estimate_errors.remove(&project_id);
                }
            }
            RuntimeEvent::ReviewStateLoaded {
                project_id,
                session_id,
                generation,
                state,
                error,
            } => {
                let key = (project_id, session_id);
                if generation < self.review_read_gens.get(&key).copied().unwrap_or(0) {
                    return;
                }
                if let Some(s) = state {
                    let cur_rev = s.current.revision;
                    if self
                        .review_preview
                        .as_ref()
                        .is_some_and(|(p, sid, prev, _)| {
                            p == &key.0 && sid == &key.1 && prev.current.revision != cur_rev
                        })
                    {
                        self.review_preview = None;
                    }
                    if self
                        .restore_preview
                        .as_ref()
                        .is_some_and(|(p, sid, prev, _)| {
                            p == &key.0 && sid == &key.1 && prev.current.revision != cur_rev
                        })
                    {
                        self.restore_preview = None;
                    }
                    self.review_states.insert(key.clone(), *s);
                } else {
                    self.review_states.remove(&key);
                }
                if let Some(err) = error {
                    self.review_errors.insert(key, err);
                } else {
                    self.review_errors.remove(&key);
                }
            }
            RuntimeEvent::ReviewPreviewLoaded {
                project_id,
                session_id,
                generation,
                preview,
                error,
            } => {
                if generation != self.review_op_gen {
                    return;
                }
                self.review_busy = false;
                if let Some(p) = preview {
                    self.review_preview = Some((project_id, session_id, *p, Uuid::now_v7()));
                    self.review_notice = None;
                } else if let Some(err) = error {
                    self.review_preview = None;
                    self.review_notice = Some((true, err, None));
                }
            }
            RuntimeEvent::RestorePreviewLoaded {
                project_id,
                session_id,
                generation,
                preview,
                error,
            } => {
                if generation != self.review_op_gen {
                    return;
                }
                self.review_busy = false;
                if let Some(p) = preview {
                    self.restore_preview = Some((project_id, session_id, *p, Uuid::now_v7()));
                    self.review_notice = None;
                } else if let Some(err) = error {
                    self.restore_preview = None;
                    self.review_notice = Some((true, err, None));
                }
            }
            RuntimeEvent::ReviewActionCompleted {
                project_id: _,
                session_id: _,
                generation,
                ok,
                message,
                exported_path,
            } => {
                if generation != self.review_op_gen {
                    return;
                }
                self.review_busy = false;
                if ok {
                    if exported_path.is_none() {
                        // 保存・復元成功時のみプレビューと入力欄をクリア（失敗時は同一 operation_id で再送可能に保持）
                        self.review_preview = None;
                        self.restore_preview = None;
                        self.review_ack_unresolved = false;
                        for input in [
                            &self.review_name_input,
                            &self.review_reviewer_input,
                            &self.review_scope_input,
                            &self.review_comment_input,
                            &self.restore_reason_input,
                        ] {
                            input.update(cx, |ta, cx| ta.set_text("", window, cx));
                        }
                    }
                    self.review_notice = Some((false, message, exported_path));
                } else {
                    self.review_notice = Some((true, message, None));
                }
            }
            RuntimeEvent::DriveStatusLoaded { status } => {
                self.drive_status = status;
            }
            RuntimeEvent::CaseActionNotice { error, message } => {
                self.case_notice = Some((error, message));
            }
            RuntimeEvent::CreoUpdated { generation, view } => {
                if generation != self.creo_gen {
                    return;
                }
                self.creo_busy = false;
                self.creo_status = view;
            }
            RuntimeEvent::CadBundleLoaded {
                project_id,
                generation,
                bundle,
            } => {
                if self.cad_bundle_gens.get(&project_id).copied().unwrap_or(0) > generation {
                    return;
                }
                self.cad_bundle_gens.insert(project_id.clone(), generation);
                let is_active = self.active_project_id.as_deref() == Some(project_id.as_str());
                match bundle {
                    Some(b) => {
                        if is_active {
                            let floor_exists = self
                                .cad_floor
                                .as_deref()
                                .is_some_and(|f| b.floors.iter().any(|fl| fl.floor == f));
                            if !floor_exists {
                                self.cad_floor = b.floors.first().map(|fl| fl.floor.clone());
                                self.cad_camera = None;
                                self.cad_picked = None;
                            }
                            let max_exists = self
                                .cad_3d_max_floor
                                .as_deref()
                                .is_none_or(|f| b.floors.iter().any(|fl| fl.floor == f));
                            if !max_exists {
                                self.cad_3d_max_floor = None;
                            }
                            if !self.cad_materials_dirty {
                                self.cad_materials = b.materials;
                                self.sync_editor_host(cx);
                            }
                            self.cad_frame_key = None;
                        }
                        self.cad_bundles.insert(project_id, b);
                    }
                    None => {
                        self.cad_bundles.remove(&project_id);
                        if is_active {
                            self.cad_floor = None;
                            self.cad_3d_max_floor = None;
                            self.cad_camera = None;
                            self.cad_3d_camera = None;
                            self.cad_picked = None;
                            self.cad_frame_key = None;
                        }
                    }
                }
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

    fn select_project(&mut self, project_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.expanded_projects.insert(project_id.clone());
        if self.active_project_id.as_deref() == Some(project_id.as_str()) {
            cx.notify();
            return;
        }
        self.expanded_action_trees.clear();
        self.reset_review_drafts(window, cx);
        self.reset_cad_for_project(&project_id, cx);
        self.active_project_id = Some(project_id.clone());
        self.runtime.send(RuntimeCmd::AttachProject { project_id });
        cx.notify();
    }

    fn select_conversation(
        &mut self,
        project_id: String,
        key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.expanded_projects.insert(project_id.clone());
        if self.active_project_id.as_deref() != Some(project_id.as_str()) {
            self.reset_review_drafts(window, cx);
            self.reset_cad_for_project(&project_id, cx);
            self.active_project_id = Some(project_id.clone());
        }
        self.chat_panel_open = true;
        self.runtime
            .send(RuntimeCmd::SelectConversation { project_id, key });
        cx.notify();
    }

    fn reset_cad_for_project(&mut self, project_id: &str, cx: &mut Context<Self>) {
        self.cad_floor = self
            .cad_bundles
            .get(project_id)
            .and_then(|b| b.floors.first().map(|f| f.floor.clone()));
        self.cad_materials = self
            .cad_bundles
            .get(project_id)
            .map(|b| b.materials)
            .unwrap_or_default();
        self.cad_materials_dirty = false;
        self.sync_editor_host(cx);
        self.cad_3d_max_floor = None;
        self.cad_camera = None;
        self.cad_3d_camera = None;
        self.cad_drag = None;
        self.cad_3d_drag = None;
        self.cad_picked = None;
        self.cad_frame_key = None;
        self.cad_render_error = None;
    }

    fn save_materials(&mut self, cx: &mut Context<Self>) {
        if let Some(project_id) = self.active_project_id.clone() {
            let palette = self.cad_materials;
            if let Some(bundle) = self.cad_bundles.get_mut(&project_id) {
                bundle.materials = palette;
            }
            self.cad_materials_dirty = false;
            self.lpd8_last_status = Some("GFP/materials.gfp に保存".to_string());
            self.runtime.send(RuntimeCmd::SaveMaterials {
                project_id,
                palette,
            });
            cx.notify();
        }
    }

    fn sync_editor_host(&self, cx: &mut Context<Self>) {
        let snapshot = snapshot_field_values(&self.cad_materials, self.cad_material_slot);
        self.suppress_host_inbound.set(true);
        self.editor_host.update(cx, |host, cx| {
            for (id, val) in snapshot {
                if host.core().get_value(&id) != Some(&val) {
                    let _ = host.set_value(&id, val, cx);
                }
            }
        });
        self.suppress_host_inbound.set(false);
    }

    fn drain_editor_host_changes(&mut self, cx: &mut Context<Self>) {
        let updates: Vec<(String, Value)> =
            self.pending_host_changes.borrow_mut().drain(..).collect();
        if updates.is_empty() {
            return;
        }
        let mut needs_redraw = false;
        let mut needs_resync = false;
        let mut wants_save = false;
        for (id, val) in updates {
            let res = apply_editor_field_update(
                &mut self.cad_materials,
                &mut self.cad_material_slot,
                &mut self.cad_material_preset_idx,
                &id,
                &val,
            );
            if res.dirty {
                self.cad_materials_dirty = true;
                self.cad_frame_key = None;
                needs_redraw = true;
            }
            if res.resync_host {
                needs_resync = true;
                needs_redraw = true;
            }
            if res.request_save {
                wants_save = true;
            }
            if let Some(msg) = res.status {
                self.lpd8_last_status = Some(msg);
                needs_redraw = true;
            }
        }
        if wants_save {
            self.save_materials(cx);
        }
        if needs_resync {
            self.sync_editor_host(cx);
        }
        if needs_redraw {
            cx.notify();
        }
    }

    fn active_cad_bundle(&self) -> Option<&CadDocumentBundle> {
        let id = self.active_project_id.as_deref()?;
        self.cad_bundles.get(id)
    }

    fn active_cad_floor(&self) -> Option<&CadFloorScene> {
        let bundle = self.active_cad_bundle()?;
        if let Some(name) = self.cad_floor.as_deref()
            && let Some(fl) = bundle.floors.iter().find(|f| f.floor == name)
        {
            return Some(fl);
        }
        bundle.floors.first()
    }

    fn viewport_px(&self) -> [f32; 2] {
        let b = self.cad_viewport_bounds.get();
        let w = f32::from(b.size.width).max(1.0);
        let h = f32::from(b.size.height).max(1.0);
        [w, h]
    }

    fn effective_cad_camera(&self, floor: &CadFloorScene) -> Camera {
        if let Some(cam) = self.cad_camera {
            return cam;
        }
        let vp = self.viewport_px();
        let list = floor.list_for(self.cad_label_mode);
        let size_mm = [
            (list.view_box[2] as f32).max(1.0),
            (list.view_box[3] as f32).max(1.0),
        ];
        Camera::fit(size_mm, vp)
    }

    fn current_solar_position(
        &self,
        site: Option<&cad_plan::SiteContext>,
    ) -> (SolarLocation, SolarPosition) {
        let loc = solar_location_from_site(site);
        let hour = (self.cad_3d_hour_half % SOLAR_HOUR_HALF_COUNT) as f32 * 0.5;
        let pos = compute_solar_position(
            loc,
            SolarDateTime::from_season_hour(self.cad_3d_season, hour),
        );
        (loc, pos)
    }

    fn ensure_cad_frame(&mut self, theme: &CreoTheme, window: &mut Window) {
        let Some(bundle) = self.active_cad_bundle().cloned() else {
            if let Some(old) = self.cad_frame.take() {
                let _ = window.drop_image(old);
            }
            self.cad_frame_key = None;
            return;
        };
        let vp = self.viewport_px();
        if vp[0] < 8.0 || vp[1] < 8.0 {
            return;
        }
        let scale_factor = window.scale_factor().clamp(1.0, 2.0);
        // 4096px テクスチャ上限に収まるよう X/Y 共通の実効倍率で揃え、
        // wgpu 出力画像と GPUI オーバーレイのアスペクト比・座標を完全一致させる
        let effective_scale = scale_factor.min(4096.0 / vp[0]).min(4096.0 / vp[1]);
        let pw = (vp[0] * effective_scale).round().clamp(1.0, 4096.0) as u32;
        let ph = (vp[1] * effective_scale).round().clamp(1.0, 4096.0) as u32;

        if self.cad_mode == CadViewMode::Orbit3d {
            let Some(plan) = bundle.plan.clone() else {
                if let Some(old) = self.cad_frame.take() {
                    let _ = window.drop_image(old);
                }
                self.cad_frame_key = None;
                return;
            };
            let dark_bg = self.cad_appearance == CanvasAppearance::Theme
                && is_dark_rgb(theme.surface_bg_base);
            let clear = match self.cad_appearance {
                CanvasAppearance::Theme => [
                    theme.surface_bg_base.r as f64 / 255.0,
                    theme.surface_bg_base.g as f64 / 255.0,
                    theme.surface_bg_base.b as f64 / 255.0,
                    1.0,
                ],
                CanvasAppearance::Paper => [0.95, 0.96, 0.98, 1.0],
            };
            let (solar_loc, solar_pos) = self.current_solar_position(bundle.site.as_deref());
            let Some(gpu) = self.cad_gpu.as_mut() else {
                self.cad_render_error =
                    Some("wgpu ヘッドレスデバイスを初期化できませんでした".into());
                return;
            };
            let site_ctx = if self.cad_3d_show_site {
                bundle.site.as_deref()
            } else {
                None
            };
            let mut cam3d = match self.cad_3d_camera {
                Some(c) => c,
                None => match gpu.ensure_3d_bounds(
                    bundle.revision,
                    &bundle.path,
                    &plan,
                    site_ctx,
                    self.cad_3d_max_floor.as_deref(),
                    self.cad_3d_style,
                    dark_bg,
                ) {
                    Ok((bmin, bmax)) => {
                        let fitted = Camera3d::fit_with_preset(
                            bmin,
                            bmax,
                            self.cad_3d_perspective,
                            self.cad_3d_preset,
                            self.cad_3d_lens,
                        );
                        self.cad_3d_camera = Some(fitted);
                        fitted
                    }
                    Err(err) => {
                        self.cad_render_error = Some(format!("3D シーン生成エラー: {err}"));
                        return;
                    }
                },
            };
            cam3d.perspective = self.cad_3d_perspective;
            cam3d.fov_y_rad = self.cad_3d_lens.fov_y_rad();
            let cam_bits = [
                cam3d.target[0].to_bits(),
                cam3d.target[1].to_bits(),
                cam3d.target[2].to_bits(),
                cam3d.yaw.to_bits(),
                cam3d.pitch.to_bits(),
                cam3d.distance.to_bits(),
                cam3d.fov_y_rad.to_bits(),
            ];
            let key = CadFrameKey::Orbit3d {
                revision: bundle.revision,
                doc_path: bundle.path.clone(),
                max_floor: self.cad_3d_max_floor.clone(),
                style: self.cad_3d_style,
                season: self.cad_3d_season,
                hour_half: self.cad_3d_hour_half,
                solar_loc_bits: solar_loc.bits(),
                show_site: site_ctx.is_some(),
                materials_bits: self.cad_materials.bits(),
                appearance: self.cad_appearance,
                theme: self.theme,
                theme_dark: self.theme_dark,
                width: pw,
                height: ph,
                perspective: self.cad_3d_perspective,
                cam_bits,
            };
            if self.cad_frame_key.as_ref() == Some(&key) && self.cad_frame.is_some() {
                return;
            }
            match gpu.render_3d_frame(&CadRender3dRequest {
                revision: bundle.revision,
                doc_path: &bundle.path,
                plan: &plan,
                site: site_ctx,
                materials: self.cad_materials,
                max_floor: self.cad_3d_max_floor.as_deref(),
                style: self.cad_3d_style,
                sun: sun_light_from_solar(solar_pos),
                dark_bg,
                clear,
                camera: cam3d,
                width: pw,
                height: ph,
            }) {
                Ok(next_img) => {
                    if let Some(old) = self.cad_frame.replace(next_img) {
                        let _ = window.drop_image(old);
                    }
                    self.cad_frame_key = Some(key);
                    self.cad_render_error = None;
                }
                Err(err) => {
                    self.cad_render_error = Some(format!("3D GPU 描画エラー: {err}"));
                }
            }
            return;
        }

        let Some(floor) = self.active_cad_floor().cloned() else {
            if let Some(old) = self.cad_frame.take() {
                let _ = window.drop_image(old);
            }
            self.cad_frame_key = None;
            return;
        };
        let cam_logical = self.effective_cad_camera(&floor);
        let cam_bits = [
            cam_logical.center[0].to_bits(),
            cam_logical.center[1].to_bits(),
            cam_logical.px_per_mm.to_bits(),
        ];
        let key = CadFrameKey::Plan2d {
            revision: bundle.revision,
            doc_path: bundle.path.clone(),
            floor: floor.floor.clone(),
            label_mode: self.cad_label_mode,
            appearance: self.cad_appearance,
            theme: self.theme,
            theme_dark: self.theme_dark,
            width: pw,
            height: ph,
            cam_bits,
        };
        if self.cad_frame_key.as_ref() == Some(&key) && self.cad_frame.is_some() {
            return;
        }
        let Some(gpu) = self.cad_gpu.as_mut() else {
            self.cad_render_error = Some("wgpu ヘッドレスデバイスを初期化できませんでした".into());
            return;
        };
        let palette = palette_from_creo_theme(theme);
        let cam_device = Camera {
            center: cam_logical.center,
            px_per_mm: cam_logical.px_per_mm * effective_scale,
        };
        let theme_cache_id = self.theme.saved_id(self.theme_dark);
        match gpu.render_frame(&CadRenderRequest {
            revision: bundle.revision,
            doc_path: &bundle.path,
            floor: &floor,
            label_mode: self.cad_label_mode,
            appearance: self.cad_appearance,
            theme_id: &theme_cache_id,
            palette: &palette,
            camera: cam_device,
            width: pw,
            height: ph,
        }) {
            Ok(next_img) => {
                if let Some(old) = self.cad_frame.replace(next_img) {
                    let _ = window.drop_image(old);
                }
                self.cad_frame_key = Some(key);
                self.cad_render_error = None;
            }
            Err(err) => {
                self.cad_render_error = Some(format!("図面 GPU 描画エラー: {err}"));
            }
        }
    }

    fn insert_draft_into_composer(
        &mut self,
        snippet: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let existing = self.composer.read(cx).text().to_string();
        let next = if existing.trim().is_empty() {
            snippet
        } else if existing.ends_with('\n') {
            format!("{existing}{snippet}")
        } else {
            format!("{existing}\n{snippet}")
        };
        self.chat_panel_open = true;
        self.composer.update(cx, |input, cx| {
            input.set_text(next, window, cx);
        });
        cx.notify();
    }

    fn insert_mention_into_composer(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(picked) = self.cad_picked.clone() else {
            return;
        };
        let Some(bundle) = self.active_cad_bundle() else {
            return;
        };
        let Some(floor) = self.active_cad_floor() else {
            return;
        };
        let snippet = mention_prompt(&bundle.path, &floor.floor, &picked);
        self.insert_draft_into_composer(snippet, window, cx);
    }

    fn prompt_open_case_folder(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("案件フォルダを選択".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| {
                    this.runtime.send(RuntimeCmd::OpenCaseFolder { path });
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn prompt_pick_drive_root(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("案件ルートフォルダ（Box Drive 等）を選択".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| {
                    this.runtime.send(RuntimeCmd::SetDriveRoot { path });
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn dispatch_creo_action(
        &mut self,
        project_id: String,
        action: CreoCmdAction,
        cx: &mut Context<Self>,
    ) {
        self.creo_gen = self.creo_gen.saturating_add(1);
        self.creo_busy = true;
        self.runtime.send(RuntimeCmd::CreoAction {
            generation: self.creo_gen,
            project_id,
            action,
        });
        cx.notify();
    }

    fn cycle_theme(&mut self, cx: &mut Context<Self>) {
        let next = self.theme.next();
        self.theme = next;
        self.cad_frame_key = None;
        cx.set_creo_theme_id(next.creo_theme_id_with(self.theme_dark));
        self.runtime.send(RuntimeCmd::SetTheme {
            theme: next,
            dark: self.theme_dark,
        });
        cx.notify();
    }

    fn toggle_theme_dark(&mut self, cx: &mut Context<Self>) {
        self.theme_dark = !self.theme_dark;
        self.cad_frame_key = None;
        cx.set_creo_theme_id(self.theme.creo_theme_id_with(self.theme_dark));
        self.runtime.send(RuntimeCmd::SetTheme {
            theme: self.theme,
            dark: self.theme_dark,
        });
        cx.notify();
    }

    fn select_engine(&mut self, engine: EngineKind, cx: &mut Context<Self>) {
        self.engine = engine;
        self.agent_picker_open = false;
        self.runtime.send(RuntimeCmd::SwitchEngine { engine });
        cx.notify();
    }

    fn cycle_engine_config(&mut self, engine: EngineKind, field: &str, cx: &mut Context<Self>) {
        let cfg = self
            .engine_configs
            .entry(engine_label(engine))
            .or_insert_with(|| EngineConfigState::default_for(engine));
        match field {
            "model" => {
                cfg.model = EngineConfigState::cycle_in(
                    EngineConfigState::model_options(engine),
                    &cfg.model,
                );
            }
            "thinking" => {
                cfg.thinking = EngineConfigState::cycle_in(
                    EngineConfigState::thinking_options(engine),
                    &cfg.thinking,
                );
            }
            "mode" => {
                cfg.mode =
                    EngineConfigState::cycle_in(EngineConfigState::mode_options(engine), &cfg.mode);
            }
            _ => return,
        }
        let snapshot = cfg.clone();
        if let Some(project_id) = self.active_project_id.clone() {
            self.runtime.send(RuntimeCmd::UpdateEngineConfig {
                project_id,
                engine,
                model: snapshot.model,
                thinking: snapshot.thinking,
                mode: snapshot.mode,
            });
        }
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
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(logical_px(6.0))
                    .child(
                        CreoButton::new("lpd8-rack-toggle", "LPD8 Rack")
                            .variant(if self.rack_open {
                                CreoButtonVariant::Primary
                            } else {
                                CreoButtonVariant::Ghost
                            })
                            .size(CreoButtonSize::S)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.rack_open = !this.rack_open;
                                let enable_hw = this.rack_open;
                                this.rack_host.update(cx, |host, cx| {
                                    host.set_hardware_enabled(enable_hw, cx);
                                });
                                cx.notify();
                            })),
                    )
                    .child(
                        CreoButton::new("chat-panel-toggle", "チャット")
                            .variant(if self.chat_panel_open {
                                CreoButtonVariant::Primary
                            } else {
                                CreoButtonVariant::Ghost
                            })
                            .size(CreoButtonSize::S)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.chat_panel_open = !this.chat_panel_open;
                                cx.notify();
                            })),
                    ),
            )
    }

    fn render_bottom_edge(&self, theme: &CreoTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let project_name = self
            .active_project()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "案件未選択".to_string());
        let left_status = format!("{project_name} · {}", self.active_screen.label());
        let mode_glyph = if self.theme_dark { "◐" } else { "◑" };
        let lpd8_connected = self.rack_host.read(cx).hardware_enabled();
        let lpd8_hint = self.lpd8_last_status.clone();

        div()
            .flex()
            .items_center()
            .justify_between()
            .h(logical_px(26.0))
            .flex_shrink_0()
            .px(logical_px(12.0))
            .bg(to_rgba(theme.surface_bg_subtle))
            .border_t_1()
            .border_color(to_rgba(theme.surface_border_subtle))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(logical_px(10.0))
                    .child(
                        div()
                            .text_size(logical_px(11.0))
                            .text_color(to_rgba(theme.text_tertiary))
                            .child(left_status),
                    )
                    .when(lpd8_connected, |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(logical_px(4.0))
                                .text_size(logical_px(11.0))
                                .text_color(to_rgba(theme.text_secondary))
                                .child(
                                    div()
                                        .w(logical_px(6.0))
                                        .h(logical_px(6.0))
                                        .rounded(px(99.0))
                                        .bg(to_rgba(theme.brand_primary)),
                                )
                                .child("LPD8"),
                        )
                    })
                    .when_some(lpd8_hint, |el, msg| {
                        el.child(
                            div()
                                .text_size(logical_px(11.0))
                                .text_color(to_rgba(theme.text_tertiary))
                                .child(msg),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(logical_px(8.0))
                    .child(
                        div()
                            .id("theme-dark-toggle")
                            .flex()
                            .items_center()
                            .justify_center()
                            .px(logical_px(4.0))
                            .py(logical_px(1.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_size(logical_px(13.0))
                            .text_color(to_rgba(theme.text_secondary))
                            .hover(|s| s.text_color(to_rgba(theme.text_primary)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_theme_dark(cx);
                            }))
                            .child(mode_glyph),
                    )
                    .child(
                        div()
                            .w(px(1.0))
                            .h(logical_px(12.0))
                            .bg(to_rgba(theme.surface_border_subtle)),
                    )
                    .child(
                        div()
                            .id("theme-cycle-chip")
                            .flex()
                            .items_center()
                            .gap(logical_px(5.0))
                            .px(logical_px(4.0))
                            .py(logical_px(1.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_size(logical_px(11.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(to_rgba(theme.text_secondary))
                            .hover(|s| s.text_color(to_rgba(theme.text_primary)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.cycle_theme(cx);
                            }))
                            .child(
                                div()
                                    .w(logical_px(7.0))
                                    .h(logical_px(7.0))
                                    .rounded(px(99.0))
                                    .bg(to_rgba(theme.brand_primary)),
                            )
                            .child(self.theme.label()),
                    )
                    .child(
                        div()
                            .id("bottom-settings-toggle")
                            .flex()
                            .items_center()
                            .gap(logical_px(4.0))
                            .px(logical_px(7.0))
                            .py(logical_px(2.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_size(logical_px(11.0))
                            .text_color(if self.settings_open {
                                to_rgba(theme.text_primary)
                            } else {
                                to_rgba(theme.text_secondary)
                            })
                            .hover(|s| s.text_color(to_rgba(theme.text_primary)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings_open = !this.settings_open;
                                if this.settings_open {
                                    this.runtime.send(RuntimeCmd::LoadDriveStatus);
                                    if !this.creo_busy {
                                        let pid =
                                            this.active_project_id.clone().unwrap_or_default();
                                        this.dispatch_creo_action(pid, CreoCmdAction::Check, cx);
                                        return;
                                    }
                                }
                                cx.notify();
                            }))
                            .child("⚙ 設定"),
                    ),
            )
    }

    fn render_settings_overlay(
        &self,
        theme: &CreoTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let drive_path = self
            .drive_status
            .path
            .clone()
            .unwrap_or_else(|| "未設定".to_string());
        let drive_state = if self.drive_status.available {
            if self.drive_status.env_override {
                "利用可能（環境変数 GFP_BOX_DRIVE_ROOT で上書き中）".to_string()
            } else {
                "利用可能".to_string()
            }
        } else {
            self.drive_status
                .error
                .clone()
                .unwrap_or_else(|| "未接続".to_string())
        };

        div()
            .id("settings-backdrop")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgba(0x00000088))
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_open = false;
                cx.notify();
            }))
            .child(
                div()
                    .id("settings-dialog")
                    .flex()
                    .flex_col()
                    .w(logical_px(520.0))
                    .max_h(logical_px(560.0))
                    .rounded(px(10.0))
                    .bg(to_rgba(theme.surface_bg_base))
                    .border_1()
                    .border_color(to_rgba(theme.surface_border_subtle))
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    // ヘッダ
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(logical_px(16.0))
                            .py(logical_px(12.0))
                            .border_b_1()
                            .border_color(to_rgba(theme.surface_border_subtle))
                            .bg(to_rgba(theme.surface_bg_subtle))
                            .child(
                                div()
                                    .text_size(logical_px(14.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(to_rgba(theme.text_primary))
                                    .child("設定"),
                            )
                            .child(
                                CreoButton::new("settings-close", "閉じる")
                                    .variant(CreoButtonVariant::Ghost)
                                    .size(CreoButtonSize::S)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.settings_open = false;
                                        cx.notify();
                                    })),
                            ),
                    )
                    // 通知帯
                    .when_some(self.case_notice.clone(), |el, (is_err, msg)| {
                        el.child(
                            div()
                                .px(logical_px(16.0))
                                .py(logical_px(8.0))
                                .bg(if is_err {
                                    to_rgba(theme.semantic_error_subtle)
                                } else {
                                    to_rgba(theme.brand_primary_subtle)
                                })
                                .text_size(logical_px(12.0))
                                .text_color(if is_err {
                                    to_rgba(theme.semantic_error_text)
                                } else {
                                    to_rgba(theme.text_primary)
                                })
                                .child(msg),
                        )
                    })
                    // 本体（スクロール可能）
                    .child(
                        div()
                            .id("settings-body-scroll")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h(px(0.0))
                            .overflow_y_scroll()
                            .p(logical_px(16.0))
                            .gap(logical_px(16.0))
                            // 1. 案件ルートフォルダ
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(logical_px(6.0))
                                    .pb(logical_px(12.0))
                                    .border_b_1()
                                    .border_color(to_rgba(theme.surface_border_subtle))
                                    .child(
                                        div()
                                            .text_size(logical_px(12.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(to_rgba(theme.text_primary))
                                            .child("案件ルートフォルダ（Box Drive 等）"),
                                    )
                                    .child(
                                        div()
                                            .text_size(logical_px(12.0))
                                            .text_color(to_rgba(theme.text_secondary))
                                            .child(drive_path),
                                    )
                                    .child(
                                        div()
                                            .text_size(logical_px(11.0))
                                            .text_color(if self.drive_status.available {
                                                to_rgba(theme.text_tertiary)
                                            } else {
                                                to_rgba(theme.semantic_error_text)
                                            })
                                            .child(drive_state),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(logical_px(6.0))
                                            .pt(logical_px(4.0))
                                            .child(
                                                CreoButton::new(
                                                    "settings-pick-drive",
                                                    "フォルダを変更",
                                                )
                                                .variant(CreoButtonVariant::Primary)
                                                .size(CreoButtonSize::S)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.prompt_pick_drive_root(cx);
                                                })),
                                            )
                                            .child(
                                                CreoButton::new(
                                                    "settings-open-drive",
                                                    gfp_desktop_core::file_manager::open_label(),
                                                )
                                                .variant(CreoButtonVariant::Ghost)
                                                .size(CreoButtonSize::S)
                                                .on_click(cx.listener(|this, _, _, _| {
                                                    this.runtime
                                                        .send(RuntimeCmd::OpenDriveRootInFinder);
                                                })),
                                            ),
                                    ),
                            )
                            // 2. 既定の Agent
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(logical_px(6.0))
                                    .pb(logical_px(12.0))
                                    .border_b_1()
                                    .border_color(to_rgba(theme.surface_border_subtle))
                                    .child(
                                        div()
                                            .text_size(logical_px(12.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(to_rgba(theme.text_primary))
                                            .child("既定の Agent"),
                                    )
                                    .child(
                                        div().flex().items_center().gap(logical_px(6.0)).children(
                                            [
                                                EngineKind::Claude,
                                                EngineKind::Agy,
                                                EngineKind::Codex,
                                            ]
                                            .into_iter()
                                            .map(
                                                |eng| {
                                                    let active = self.engine == eng;
                                                    CreoButton::new(
                                                        SharedString::from(format!(
                                                            "settings-eng-{}",
                                                            eng.as_str()
                                                        )),
                                                        engine_label(eng),
                                                    )
                                                    .variant(if active {
                                                        CreoButtonVariant::Primary
                                                    } else {
                                                        CreoButtonVariant::Ghost
                                                    })
                                                    .size(CreoButtonSize::S)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.engine = eng;
                                                        this.runtime.send(
                                                            RuntimeCmd::SwitchEngine {
                                                                engine: eng,
                                                            },
                                                        );
                                                        cx.notify();
                                                    }))
                                                },
                                            ),
                                        ),
                                    ),
                            )
                            // 3. 外観テーマ
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(logical_px(6.0))
                                    .child(
                                        div()
                                            .text_size(logical_px(12.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(to_rgba(theme.text_primary))
                                            .child("外観テーマ"),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(logical_px(6.0))
                                            .children(GfpTheme::ALL.into_iter().map(|t| {
                                                let active = self.theme == t;
                                                CreoButton::new(
                                                    SharedString::from(format!(
                                                        "settings-theme-{}",
                                                        t.label()
                                                    )),
                                                    t.label(),
                                                )
                                                .variant(if active {
                                                    CreoButtonVariant::Primary
                                                } else {
                                                    CreoButtonVariant::Ghost
                                                })
                                                .size(CreoButtonSize::S)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.theme = t;
                                                    this.cad_frame_key = None;
                                                    cx.set_creo_theme_id(
                                                        t.creo_theme_id_with(this.theme_dark),
                                                    );
                                                    this.runtime.send(RuntimeCmd::SetTheme {
                                                        theme: t,
                                                        dark: this.theme_dark,
                                                    });
                                                    cx.notify();
                                                }))
                                            }))
                                            .child(
                                                CreoButton::new(
                                                    "settings-dark-toggle",
                                                    if self.theme_dark { "Dark" } else { "Light" },
                                                )
                                                .variant(CreoButtonVariant::Ghost)
                                                .size(CreoButtonSize::S)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.toggle_theme_dark(cx);
                                                })),
                                            ),
                                    ),
                            )
                            // 4. Creo Memories 連携 & 案件 Atlas 選択
                            .child({
                                let active_pid = self.active_project_id.clone().unwrap_or_default();
                                let matches_active = self.creo_status.project_id == active_pid;
                                let selected_atlas = if matches_active {
                                    self.creo_status.selected.clone()
                                } else {
                                    None
                                };
                                let connected = self.creo_status.connected;
                                let busy = self.creo_busy;
                                let status_text = if busy {
                                    "確認中…".to_string()
                                } else if connected {
                                    format!(
                                        "接続済（取得 Atlas {} 件）",
                                        self.creo_status.atlases.len()
                                    )
                                } else {
                                    self.creo_status
                                        .error
                                        .clone()
                                        .unwrap_or_else(|| "未接続".to_string())
                                };
                                let case_err = if matches_active {
                                    self.creo_status.case_error.clone()
                                } else {
                                    None
                                };
                                let atlases = self.creo_status.atlases.clone();
                                let pid_connect = active_pid.clone();
                                let pid_check = active_pid.clone();
                                let pid_disconnect = active_pid.clone();
                                let pid_clear = active_pid.clone();

                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(logical_px(6.0))
                                    .pt(logical_px(12.0))
                                    .border_t_1()
                                    .border_color(to_rgba(theme.surface_border_subtle))
                                    .child(
                                        div()
                                            .text_size(logical_px(12.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(to_rgba(theme.text_primary))
                                            .child("Creo Memories 連携"),
                                    )
                                    .child(
                                        div()
                                            .text_size(logical_px(11.0))
                                            .text_color(if connected || busy {
                                                to_rgba(theme.text_secondary)
                                            } else {
                                                to_rgba(theme.semantic_error_text)
                                            })
                                            .child(status_text),
                                    )
                                    .when_some(case_err, |el, err| {
                                        el.child(
                                            div()
                                                .text_size(logical_px(11.0))
                                                .text_color(to_rgba(theme.semantic_error_text))
                                                .child(err),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(logical_px(6.0))
                                            .when(!connected, |el| {
                                                el.child(
                                                    CreoButton::new(
                                                        "settings-creo-connect",
                                                        "ブラウザで接続",
                                                    )
                                                    .variant(CreoButtonVariant::Primary)
                                                    .size(CreoButtonSize::S)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if this.creo_busy {
                                                            return;
                                                        }
                                                        this.dispatch_creo_action(
                                                            pid_connect.clone(),
                                                            CreoCmdAction::Connect,
                                                            cx,
                                                        );
                                                    })),
                                                )
                                            })
                                            .child(
                                                CreoButton::new("settings-creo-check", "再確認")
                                                    .variant(CreoButtonVariant::Ghost)
                                                    .size(CreoButtonSize::S)
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            if this.creo_busy {
                                                                return;
                                                            }
                                                            this.dispatch_creo_action(
                                                                pid_check.clone(),
                                                                CreoCmdAction::Check,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                            .when(connected, |el| {
                                                el.child(
                                                    CreoButton::new(
                                                        "settings-creo-disconnect",
                                                        "切断",
                                                    )
                                                    .variant(CreoButtonVariant::Ghost)
                                                    .size(CreoButtonSize::S)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if this.creo_busy {
                                                            return;
                                                        }
                                                        this.dispatch_creo_action(
                                                            pid_disconnect.clone(),
                                                            CreoCmdAction::Disconnect,
                                                            cx,
                                                        );
                                                    })),
                                                )
                                            }),
                                    )
                                    .when(connected && !active_pid.is_empty(), |el| {
                                        let sel_label = selected_atlas
                                            .as_ref()
                                            .map(|a| {
                                                a.display_name
                                                    .as_deref()
                                                    .filter(|s| !s.trim().is_empty())
                                                    .unwrap_or(a.name.as_str())
                                                    .to_string()
                                            })
                                            .unwrap_or_else(|| "未選択".to_string());
                                        let sel_id = selected_atlas.as_ref().map(|a| a.id.clone());
                                        el.child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .pt(logical_px(6.0))
                                                .child(
                                                    div()
                                                        .text_size(logical_px(11.0))
                                                        .text_color(to_rgba(theme.text_secondary))
                                                        .child(format!(
                                                            "この案件の Atlas: {sel_label}"
                                                        )),
                                                )
                                                .when(selected_atlas.is_some(), |d| {
                                                    d.child(
                                                        CreoButton::new(
                                                            "settings-creo-clear",
                                                            "解除",
                                                        )
                                                        .variant(CreoButtonVariant::Ghost)
                                                        .size(CreoButtonSize::S)
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                if this.creo_busy {
                                                                    return;
                                                                }
                                                                this.dispatch_creo_action(
                                                                    pid_clear.clone(),
                                                                    CreoCmdAction::Clear,
                                                                    cx,
                                                                );
                                                            },
                                                        )),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .id("settings-creo-atlas-list")
                                                .flex()
                                                .flex_col()
                                                .max_h(logical_px(140.0))
                                                .overflow_y_scroll()
                                                .border_1()
                                                .border_color(to_rgba(theme.surface_border_subtle))
                                                .rounded(px(6.0))
                                                .children(atlases.into_iter().enumerate().map(
                                                    |(i, a)| {
                                                        let is_sel = sel_id.as_deref()
                                                            == Some(a.id.as_str());
                                                        let title = a
                                                            .display_name
                                                            .as_deref()
                                                            .filter(|s| !s.trim().is_empty())
                                                            .unwrap_or(a.name.as_str())
                                                            .to_string();
                                                        let path_txt = a.path.clone();
                                                        let aid = a.id.clone();
                                                        let pid_sel = active_pid.clone();
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "settings-creo-atlas-{i}"
                                                            )))
                                                            .flex()
                                                            .items_center()
                                                            .justify_between()
                                                            .px(logical_px(10.0))
                                                            .py(logical_px(5.0))
                                                            .cursor_pointer()
                                                            .border_b_1()
                                                            .border_color(to_rgba(
                                                                theme.surface_border_subtle,
                                                            ))
                                                            .when(is_sel, |d| {
                                                                d.bg(to_rgba(
                                                                    theme.brand_primary_subtle,
                                                                ))
                                                            })
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    if this.creo_busy {
                                                                        return;
                                                                    }
                                                                    this.dispatch_creo_action(
                                                                        pid_sel.clone(),
                                                                        CreoCmdAction::Select(
                                                                            aid.clone(),
                                                                        ),
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child(
                                                                div()
                                                                    .text_size(logical_px(12.0))
                                                                    .text_color(to_rgba(
                                                                        theme.text_primary,
                                                                    ))
                                                                    .child(title),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_size(logical_px(10.0))
                                                                    .text_color(to_rgba(
                                                                        theme.text_tertiary,
                                                                    ))
                                                                    .child(path_txt),
                                                            )
                                                    },
                                                )),
                                        )
                                    })
                            }),
                    ),
            )
    }

    fn render_vertical_splitter(
        &self,
        id: &'static str,
        target: ResizeTarget,
        theme: &CreoTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.panel_resize.is_some_and(|(t, _, _)| t == target);
        let line_color = if active {
            to_rgba(theme.brand_primary)
        } else {
            to_rgba(theme.surface_border_subtle)
        };
        let hover_color = to_rgba(theme.brand_primary);
        div()
            .id(id)
            .flex()
            .justify_center()
            .w(px(5.0))
            .flex_shrink_0()
            .h_full()
            .bg(to_rgba(theme.surface_bg_subtle))
            .cursor_col_resize()
            .hover(move |s| s.bg(hover_color))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    let start_w = match target {
                        ResizeTarget::LeftRail => this.left_rail_width,
                        ResizeTarget::CadRpeek => this.cad_rpeek_width,
                        ResizeTarget::ChatPanel => this.chat_panel_width,
                    };
                    this.panel_resize = Some((target, ev.position.x, start_w));
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(div().w(px(1.0)).h_full().bg(line_color))
    }

    fn render_left_rail(&self, theme: &CreoTheme, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .w(logical_px(self.left_rail_width))
            .flex_shrink_0()
            .h_full()
            .bg(to_rgba(theme.surface_bg_subtle))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(logical_px(12.0))
                    .py(logical_px(7.0))
                    .child(
                        div()
                            .text_size(logical_px(11.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(to_rgba(theme.text_tertiary))
                            .child(format!("案件 ({})", self.projects.len())),
                    )
                    .child(
                        div()
                            .id("left-rail-open-case")
                            .px(logical_px(6.0))
                            .py(logical_px(2.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_size(logical_px(11.0))
                            .text_color(to_rgba(theme.text_secondary))
                            .hover(|s| {
                                s.bg(to_rgba(theme.surface_bg_emphasis))
                                    .text_color(to_rgba(theme.text_primary))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.prompt_open_case_folder(cx);
                            }))
                            .child("+ 開く"),
                    ),
            )
            .when_some(self.case_notice.clone(), |el, (is_err, msg)| {
                el.child(
                    div()
                        .id("left-rail-case-notice")
                        .mx(logical_px(8.0))
                        .mb(logical_px(4.0))
                        .px(logical_px(8.0))
                        .py(logical_px(5.0))
                        .rounded(px(5.0))
                        .cursor_pointer()
                        .bg(if is_err {
                            to_rgba(theme.semantic_error_subtle)
                        } else {
                            to_rgba(theme.brand_primary_subtle)
                        })
                        .text_size(logical_px(11.0))
                        .text_color(if is_err {
                            to_rgba(theme.semantic_error_text)
                        } else {
                            to_rgba(theme.text_primary)
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.case_notice = None;
                            cx.notify();
                        }))
                        .child(msg),
                )
            })
            .child(
                div()
                    .id("project-list-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .overflow_y_scroll()
                    .px(logical_px(6.0))
                    .pb(logical_px(8.0))
                    .gap(logical_px(2.0))
                    .children(self.projects.iter().map(|proj| {
                        let pid = proj.id.clone();
                        let pid_toggle = proj.id.clone();
                        let pid_new = proj.id.clone();
                        let selected = self.active_project_id.as_deref() == Some(proj.id.as_str());
                        let expanded = self.expanded_projects.contains(&proj.id);
                        let busy = self.chats.get(&proj.id).is_some_and(|chat| chat.busy);
                        let convs: Vec<ConversationSummary> = self
                            .conversations
                            .get(&proj.id)
                            .cloned()
                            .unwrap_or_default();

                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .id(SharedString::from(format!("proj-{}", proj.id)))
                                    .flex()
                                    .items_center()
                                    .gap(logical_px(4.0))
                                    .px(logical_px(6.0))
                                    .py(logical_px(5.0))
                                    .rounded(px(5.0))
                                    .when(selected, |el| el.bg(to_rgba(theme.surface_bg_emphasis)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.select_project(pid.clone(), window, cx);
                                    }))
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "proj-toggle-{}",
                                                proj.id
                                            )))
                                            .w(logical_px(14.0))
                                            .flex_shrink_0()
                                            .text_size(logical_px(10.0))
                                            .text_color(to_rgba(theme.text_tertiary))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if !this.expanded_projects.remove(&pid_toggle) {
                                                    this.expanded_projects
                                                        .insert(pid_toggle.clone());
                                                }
                                                cx.stop_propagation();
                                                cx.notify();
                                            }))
                                            .child(if expanded { "▾" } else { "▸" }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .text_size(logical_px(12.5))
                                            .font_weight(if selected {
                                                gpui::FontWeight::SEMIBOLD
                                            } else {
                                                gpui::FontWeight::NORMAL
                                            })
                                            .text_color(to_rgba(theme.text_primary))
                                            .child(truncate_chars(&proj.name, 18)),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "proj-new-conv-{}",
                                                proj.id
                                            )))
                                            .px(logical_px(4.0))
                                            .rounded(px(4.0))
                                            .text_size(logical_px(12.0))
                                            .text_color(to_rgba(theme.text_tertiary))
                                            .hover(|s| s.text_color(to_rgba(theme.text_primary)))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.expanded_projects.insert(pid_new.clone());
                                                if this.active_project_id.as_deref()
                                                    != Some(pid_new.as_str())
                                                {
                                                    this.reset_cad_for_project(&pid_new, cx);
                                                    this.active_project_id = Some(pid_new.clone());
                                                    this.runtime.send(RuntimeCmd::AttachProject {
                                                        project_id: pid_new.clone(),
                                                    });
                                                }
                                                this.chat_panel_open = true;
                                                this.runtime.send(RuntimeCmd::NewConversation {
                                                    project_id: pid_new.clone(),
                                                });
                                                cx.stop_propagation();
                                                cx.notify();
                                            }))
                                            .child("+"),
                                    ),
                            )
                            .when(expanded && !convs.is_empty(), |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .ml(logical_px(12.0))
                                        .pl(logical_px(8.0))
                                        .py(logical_px(2.0))
                                        .gap(logical_px(1.0))
                                        .border_l_1()
                                        .border_color(to_rgba(theme.surface_border_subtle))
                                        .children(convs.into_iter().enumerate().map(
                                            |(idx, conv)| {
                                                let is_cur = selected && conv.active;
                                                let c_pid = proj.id.clone();
                                                let c_key = conv.key.clone();
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "conv-{}-{idx}",
                                                        proj.id
                                                    )))
                                                    .flex()
                                                    .items_center()
                                                    .gap(logical_px(6.0))
                                                    .px(logical_px(6.0))
                                                    .py(logical_px(4.0))
                                                    .rounded(px(4.0))
                                                    .when(is_cur, |row| {
                                                        row.bg(to_rgba(theme.brand_primary_subtle))
                                                    })
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.select_conversation(
                                                                c_pid.clone(),
                                                                c_key.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .text_size(logical_px(11.0))
                                                            .text_color(engine_color(
                                                                conv.engine,
                                                                theme,
                                                            ))
                                                            .child(engine_icon(conv.engine)),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w(px(0.0))
                                                            .text_size(logical_px(11.5))
                                                            .font_weight(if is_cur {
                                                                gpui::FontWeight::MEDIUM
                                                            } else {
                                                                gpui::FontWeight::NORMAL
                                                            })
                                                            .text_color(if is_cur {
                                                                to_rgba(theme.text_primary)
                                                            } else {
                                                                to_rgba(theme.text_secondary)
                                                            })
                                                            .child(truncate_chars(&conv.title, 18)),
                                                    )
                                                    .when(is_cur && busy, |row| {
                                                        row.child(
                                                            div()
                                                                .w(logical_px(6.0))
                                                                .h(logical_px(6.0))
                                                                .flex_shrink_0()
                                                                .rounded(px(99.0))
                                                                .bg(to_rgba(theme.brand_primary)),
                                                        )
                                                    })
                                            },
                                        )),
                                )
                            })
                    })),
            )
    }

    fn render_center_stage(
        &mut self,
        theme: &CreoTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        match self.active_screen {
            ScreenId::Home => self.render_home_stage(theme, cx).into_any_element(),
            ScreenId::Sources => self.render_sources_stage(theme, cx).into_any_element(),
            ScreenId::Cad => self.render_cad_stage(theme, window, cx).into_any_element(),
            ScreenId::Estimate => self.render_estimate_stage(theme, cx).into_any_element(),
            ScreenId::Delivery => self.render_delivery_stage(theme, cx).into_any_element(),
        }
    }

    fn render_home_stage(&mut self, theme: &CreoTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let project_id = self.active_project_id.clone();
        let project_name = self
            .active_project()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "案件未選択".to_string());

        let ledger = project_id
            .as_deref()
            .and_then(|id| self.sources_ledgers.get(id));
        let latest_snap = ledger.and_then(|l| l.latest());
        let src_files = latest_snap.map_or(0, |s| s.files.len());
        let src_sheets = latest_snap.map_or(0, |s| s.sheets.len());

        let bundle = self.active_cad_bundle();
        let cad_floors = bundle.map_or(0, |b| b.floors.len());
        let cad_warnings = bundle.map_or(0, |b| b.warnings.len());
        let cad_has_site = bundle.is_some_and(|b| b.site.is_some());
        let (cad_rooms_total, cad_area_total_m2) = bundle.map_or((0usize, 0.0_f64), |b| {
            b.floors.iter().fold((0usize, 0.0_f64), |(rc, area), f| {
                let (rows, floor_m2) = room_summary_rows(&f.geometry);
                (rc + rows.len(), area + floor_m2)
            })
        });

        let plan = project_id.as_deref().and_then(|id| self.plans.get(id));
        let phases = project_id
            .as_deref()
            .and_then(|id| self.phase_facts.get(id));
        let (cad_exports, est_sessions, deliveries) = deliverables_counts(plan, phases);

        let est_active = project_id
            .as_deref()
            .and_then(|id| self.estimate_active.get(id));
        let est_summary = est_active.map(summarize_session);
        let takeoff_summary = est_active.map(summarize_takeoff);
        let est_archived = project_id
            .as_deref()
            .and_then(|id| self.estimate_archived.get(id))
            .copied()
            .unwrap_or(false);
        let est_historical_note = project_id
            .as_deref()
            .and_then(|id| self.estimate_historical.get(id).copied())
            .filter(|h| *h)
            .and_then(|_| est_active.map(|s| format!(" · 過去版 v{} 閲覧中", s.revision)))
            .unwrap_or_default();

        let pid_folder = project_id.clone();
        let pid_refresh = project_id.clone();

        let step_row = |id: &'static str,
                        eyebrow: &'static str,
                        title: &'static str,
                        summary: String,
                        btn_label: &'static str,
                        target: ScreenId,
                        target_tab: Option<EstimateTab>,
                        cx: &mut Context<Self>| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_between()
                .px(logical_px(14.0))
                .py(logical_px(12.0))
                .border_b_1()
                .border_color(to_rgba(theme.surface_border_subtle))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(logical_px(3.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(logical_px(8.0))
                                .child(
                                    div()
                                        .text_size(logical_px(10.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(to_rgba(theme.text_tertiary))
                                        .child(eyebrow),
                                )
                                .child(
                                    div()
                                        .text_size(logical_px(14.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(to_rgba(theme.text_primary))
                                        .child(title),
                                ),
                        )
                        .child(
                            div()
                                .text_size(logical_px(12.0))
                                .text_color(to_rgba(theme.text_secondary))
                                .child(summary),
                        ),
                )
                .child(
                    CreoButton::new(SharedString::from(format!("{id}-btn")), btn_label)
                        .variant(CreoButtonVariant::Ghost)
                        .size(CreoButtonSize::S)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.active_screen = target;
                            if let Some(tab) = target_tab {
                                this.estimate_tab = tab;
                            }
                            cx.notify();
                        })),
                )
        };

        let s1 = if latest_snap.is_some() {
            format!("受領ファイル {src_files} 件 · シート索引 {src_sheets} 件")
        } else {
            "受領資料はまだスキャンされていません".to_string()
        };
        let s2 = if cad_floors > 0 {
            format!(
                "{cad_floors} 階分の図面 · 注意 {cad_warnings} 件 · 周辺環境 {}",
                if cad_has_site { "あり" } else { "未設定" }
            )
        } else {
            "図面文書（GFP/plan.gfp）はまだありません".to_string()
        };
        let s3_takeoff = match (&takeoff_summary, cad_floors > 0) {
            (Some(t), true) => format!(
                "図面 {cad_rooms_total} 室（床面積計 {cad_area_total_m2:.2} m²） · 数量算定 {} 件 · 拾い明細 {} 件（数量確定 {}）{est_historical_note}",
                t.calculation_count, t.item_count, t.quantity_confirmed_count
            ),
            (Some(t), false) => format!(
                "数量算定 {} 件 · 拾い明細 {} 件（数量確定 {} · 出典あり {}）{est_historical_note}",
                t.calculation_count, t.item_count, t.quantity_confirmed_count, t.sourced_item_count
            ),
            (None, true) => format!(
                "図面 {cad_rooms_total} 室（床面積計 {cad_area_total_m2:.2} m²） · 積算側の数量台帳は未作成"
            ),
            (None, false) => "図面・数量台帳はまだありません".to_string(),
        };
        let s4_estimate = match &est_summary {
            Some(sum) => format!(
                "積算案 {est_sessions} 件 · 試算合計 {} · 未確定確認 {} 件{}{est_historical_note}",
                format_jpy(sum.total_jpy),
                sum.pending_confirmations,
                if est_archived {
                    " · 確認版履歴あり"
                } else {
                    ""
                },
            ),
            None if est_sessions == 0 => "積算案はまだありません（未作成）".to_string(),
            None => format!("積算案 {est_sessions} 件（詳細読取中…）"),
        };
        let s5_delivery =
            format!("CAD 清書物 {cad_exports} 件 · 納品台帳の積算 CSV {deliveries} 件");

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .bg(to_rgba(theme.surface_bg_base))
            // ヘッダ
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(logical_px(16.0))
                    .py(logical_px(10.0))
                    .border_b_1()
                    .border_color(to_rgba(theme.surface_border_subtle))
                    .bg(to_rgba(theme.surface_bg_subtle))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(logical_px(2.0))
                            .child(
                                div()
                                    .text_size(logical_px(14.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(to_rgba(theme.text_primary))
                                    .child(format!("{project_name} — 案件ホーム")),
                            )
                            .child(
                                div()
                                    .text_size(logical_px(11.0))
                                    .text_color(to_rgba(theme.text_secondary))
                                    .child("資料を整え、形をつくり、数量を拾い、見積もる。"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(logical_px(6.0))
                            .child(
                                CreoButton::new("home-open-folder", "案件フォルダを開く")
                                    .variant(CreoButtonVariant::Ghost)
                                    .size(CreoButtonSize::S)
                                    .on_click(cx.listener(move |this, _, _, _| {
                                        if let Some(pid) = pid_folder.clone() {
                                            this.runtime.send(RuntimeCmd::RevealInFinder {
                                                project_id: pid,
                                                rel_path: String::new(),
                                            });
                                        }
                                    })),
                            )
                            .child(
                                CreoButton::new("home-refresh", "更新")
                                    .variant(CreoButtonVariant::Ghost)
                                    .size(CreoButtonSize::S)
                                    .on_click(cx.listener(move |this, _, _, _| {
                                        if let Some(pid) = pid_refresh.clone() {
                                            this.runtime
                                                .send(RuntimeCmd::ReloadCad { project_id: pid });
                                        }
                                    })),
                            ),
                    ),
            )
            // 5 STEP リスト（資料 → 形 → 数量を拾う → 見積もる → 成果品・納品）
            .child(
                div()
                    .id("home-workflow-list")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .child(step_row(
                        "home-step-sources",
                        "STEP 1",
                        "資料を整える",
                        s1,
                        "資料を開く",
                        ScreenId::Sources,
                        None,
                        cx,
                    ))
                    .child(step_row(
                        "home-step-cad",
                        "STEP 2",
                        "形をつくる（CAD 2D / 3D）",
                        s2,
                        "CAD を開く",
                        ScreenId::Cad,
                        None,
                        cx,
                    ))
                    .child(step_row(
                        "home-step-takeoff",
                        "STEP 3",
                        "数量を拾う",
                        s3_takeoff,
                        "数量を開く",
                        ScreenId::Estimate,
                        Some(EstimateTab::Takeoff),
                        cx,
                    ))
                    .child(step_row(
                        "home-step-estimate",
                        "STEP 4",
                        "見積もる（単価・金額）",
                        s4_estimate,
                        "見積を開く",
                        ScreenId::Estimate,
                        Some(EstimateTab::Items),
                        cx,
                    ))
                    .child(step_row(
                        "home-step-delivery",
                        "STEP 5",
                        "成果品・納品",
                        s5_delivery,
                        "成果品を開く",
                        ScreenId::Delivery,
                        None,
                        cx,
                    )),
            )
    }

    fn render_estimate_stage(
        &mut self,
        theme: &CreoTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let project_id = self.active_project_id.clone();
        let project_name = self
            .active_project()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "案件未選択".to_string());
        let sessions = project_id
            .as_deref()
            .and_then(|id| self.estimate_sessions.get(id))
            .cloned()
            .unwrap_or_default();
        let active_session = project_id
            .as_deref()
            .and_then(|id| self.estimate_active.get(id))
            .cloned();
        let versions = project_id
            .as_deref()
            .and_then(|id| self.estimate_versions.get(id))
            .cloned()
            .unwrap_or_default();
        let archived = project_id
            .as_deref()
            .and_then(|id| self.estimate_archived.get(id))
            .copied()
            .unwrap_or(false);
        let historical = project_id
            .as_deref()
            .and_then(|id| self.estimate_historical.get(id))
            .copied()
            .unwrap_or(false);
        let error = project_id
            .as_deref()
            .and_then(|id| self.estimate_errors.get(id))
            .cloned();
        let active_tab = self.estimate_tab;
        let summary = active_session.as_ref().map(summarize_session);
        let takeoff_summary = active_session.as_ref().map(summarize_takeoff);
        let cad_floor_areas: Vec<(String, usize, f64)> = self
            .active_cad_bundle()
            .map(|b| {
                b.floors
                    .iter()
                    .map(|f| {
                        let (rows, m2) = room_summary_rows(&f.geometry);
                        (f.floor.clone(), rows.len(), m2)
                    })
                    .collect()
            })
            .unwrap_or_default();

        let pid_refresh = project_id.clone();
        let pid_latest = project_id.clone();
        let sid_latest = active_session.as_ref().map(|s| s.id.clone());
        let pid_chat = project_id.clone().unwrap_or_default();
        let active_for_chat = active_session.clone();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .bg(to_rgba(theme.surface_bg_base))
            // ヘッダバー
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(logical_px(16.0))
                    .py(logical_px(10.0))
                    .border_b_1()
                    .border_color(to_rgba(theme.surface_border_subtle))
                    .bg(to_rgba(theme.surface_bg_subtle))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(logical_px(2.0))
                            .child(
                                div()
                                    .text_size(logical_px(14.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(to_rgba(theme.text_primary))
                                    .child(format!("{project_name} — 積算（数量を拾う / 見積もる）")),
                            )
                            .child(
                                div()
                                    .text_size(logical_px(11.0))
                                    .text_color(to_rgba(theme.text_secondary))
                                    .child(match (&active_session, &summary) {
                                        (Some(s), Some(sum)) => format!(
                                            "{} v{}{} · 試算合計 {} · 明細 {} 件（確定 {}） · 未確定確認 {} 件 · 指摘 {} 件",
                                            if historical { "過去版" } else { "保存版" },
                                            s.revision,
                                            if archived { "（確認版履歴あり）" } else { "" },
                                            format_jpy(sum.total_jpy),
                                            sum.item_count,
                                            sum.confirmed_item_count,
                                            sum.pending_confirmations,
                                            sum.flag_count,
                                        ),
                                        _ => "この案件の積算案はまだありません".to_string(),
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(logical_px(6.0))
                            .child(
                                CreoButton::new("estimate-refresh", "更新")
                                    .variant(CreoButtonVariant::Ghost)
                                    .size(CreoButtonSize::S)
                                    .on_click(cx.listener(move |this, _, _, _| {
                                        if let Some(pid) = pid_refresh.clone() {
                                            let cur_id = this
                                                .estimate_active
                                                .get(&pid)
                                                .map(|s| s.id.clone());
                                            let cur_rev = if this
                                                .estimate_historical
                                                .get(&pid)
                                                .copied()
                                                .unwrap_or(false)
                                            {
                                                this.estimate_active.get(&pid).map(|s| s.revision)
                                            } else {
                                                None
                                            };
                                            this.runtime.send(RuntimeCmd::LoadEstimate {
                                                project_id: pid,
                                                session_id: cur_id,
                                                revision: cur_rev,
                                            });
                                        }
                                    })),
                            )
                            .child(
                                CreoButton::new("estimate-open-delivery", "成果品・納品を開く")
                                    .variant(CreoButtonVariant::Ghost)
                                    .size(CreoButtonSize::S)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.active_screen = ScreenId::Delivery;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                CreoButton::new("estimate-ask-chat", "チャットで頼む")
                                    .variant(CreoButtonVariant::Primary)
                                    .size(CreoButtonSize::S)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let draft = match &active_for_chat {
                                            Some(s) => estimate_step_chat_prompt(
                                                &pid_chat, s, active_tab, historical,
                                            ),
                                            None => estimate_new_chat_prompt(&pid_chat),
                                        };
                                        this.insert_draft_into_composer(draft, window, cx);
                                    })),
                            ),
                    ),
            )
            // 免責バナー（DISCLAIMER.md 境界）
            .child(
                div()
                    .px(logical_px(16.0))
                    .py(logical_px(7.0))
                    .border_b_1()
                    .border_color(to_rgba(theme.surface_border_subtle))
                    .text_size(logical_px(11.0))
                    .text_color(to_rgba(theme.text_tertiary))
                    .child(
                        "表示される数量・金額・確認状況は試算・作業中の値であり、数量確定・金額確定・有資格者の承認を意味しません。",
                    ),
            )
            // 過去版閲覧バナー（読取専用）
            .when(historical, |el| {
                let rev = active_session.as_ref().map_or(0, |s| s.revision);
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(logical_px(16.0))
                        .py(logical_px(7.0))
                        .border_b_1()
                        .border_color(to_rgba(theme.surface_border_subtle))
                        .bg(to_rgba(theme.surface_bg_subtle))
                        .child(
                            div()
                                .text_size(logical_px(12.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(to_rgba(theme.text_primary))
                                .child(format!(
                                    "過去版 v{rev} を閲覧中です（読取専用・現在の作業版は変更されません）"
                                )),
                        )
                        .child(
                            CreoButton::new("estimate-back-latest", "最新版へ戻る")
                                .variant(CreoButtonVariant::Primary)
                                .size(CreoButtonSize::S)
                                .on_click(cx.listener(move |this, _, _, _| {
                                    if let Some(pid) = pid_latest.clone() {
                                        this.runtime.send(RuntimeCmd::LoadEstimate {
                                            project_id: pid,
                                            session_id: sid_latest.clone(),
                                            revision: None,
                                        });
                                    }
                                })),
                        ),
                )
            })
            .when_some(error, |el, err| {
                el.child(
                    div()
                        .px(logical_px(16.0))
                        .py(logical_px(8.0))
                        .bg(to_rgba(theme.semantic_error_subtle))
                        .text_size(logical_px(12.0))
                        .text_color(to_rgba(theme.semantic_error_text))
                        .child(err),
                )
            })
            // 積算案切替バー（複数案がある場合）
            .when(sessions.len() > 1, |el| {
                let cur_id = active_session.as_ref().map(|s| s.id.as_str());
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(logical_px(6.0))
                        .px(logical_px(16.0))
                        .py(logical_px(6.0))
                        .border_b_1()
                        .border_color(to_rgba(theme.surface_border_subtle))
                        .children(sessions.iter().enumerate().map(|(i, row)| {
                            let selected = cur_id == Some(row.id.as_str());
                            let label = if row.project_name.trim().is_empty() {
                                format!("{} (v{})", row.id, row.revision)
                            } else {
                                format!("{} (v{})", row.project_name, row.revision)
                            };
                            let pid_sel = project_id.clone();
                            let sid = row.id.clone();
                            CreoButton::new(SharedString::from(format!("est-sess-{i}")), label)
                                .variant(if selected {
                                    CreoButtonVariant::Primary
                                } else {
                                    CreoButtonVariant::Ghost
                                })
                                .size(CreoButtonSize::S)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Some(pid) = pid_sel.clone() {
                                        this.reset_review_drafts(window, cx);
                                        this.runtime.send(RuntimeCmd::LoadEstimate {
                                            project_id: pid,
                                            session_id: Some(sid.clone()),
                                            revision: None,
                                        });
                                    }
                                }))
                        })),
                )
            })
            // 保存版履歴セレクタバー（2 版以上のアーカイブがある場合）
            .when(versions.len() > 1, |el| {
                let cur_rev = active_session.as_ref().map(|s| s.revision);
                let latest_rev = versions.first().map(|v| v.revision);
                let cur_sid = active_session.as_ref().map(|s| s.id.clone());
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(logical_px(6.0))
                        .px(logical_px(16.0))
                        .py(logical_px(6.0))
                        .border_b_1()
                        .border_color(to_rgba(theme.surface_border_subtle))
                        .child(
                            div()
                                .text_size(logical_px(11.0))
                                .text_color(to_rgba(theme.text_tertiary))
                                .child("保存版履歴:"),
                        )
                        .children(versions.iter().enumerate().map(|(i, ver)| {
                            let is_latest = latest_rev == Some(ver.revision);
                            let selected = cur_rev == Some(ver.revision);
                            let ts = short_timestamp(&ver.updated_at);
                            let label = if is_latest {
                                format!("v{} 最新 ({ts})", ver.revision)
                            } else {
                                format!("v{} ({ts})", ver.revision)
                            };
                            let pid_ver = project_id.clone();
                            let sid_ver = cur_sid.clone();
                            let target_rev = if is_latest { None } else { Some(ver.revision) };
                            CreoButton::new(SharedString::from(format!("est-ver-{i}")), label)
                                .variant(if selected {
                                    CreoButtonVariant::Primary
                                } else {
                                    CreoButtonVariant::Ghost
                                })
                                .size(CreoButtonSize::S)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Some(pid) = pid_ver.clone() {
                                        this.reset_review_drafts(window, cx);
                                        this.runtime.send(RuntimeCmd::LoadEstimate {
                                            project_id: pid,
                                            session_id: sid_ver.clone(),
                                            revision: target_rev,
                                        });
                                    }
                                }))
                        })),
                )
            })
            // タブバー
            .when(active_session.is_some(), |el| {
                let sum = summary.clone().unwrap_or_default();
                let takeoff = takeoff_summary.clone().unwrap_or_default();
                let review_count = project_id
                    .as_deref()
                    .zip(active_session.as_ref().map(|s| s.id.as_str()))
                    .and_then(|(pid, sid)| {
                        self.review_states
                            .get(&(pid.to_string(), sid.to_string()))
                            .map(|r| r.versions.len())
                    })
                    .unwrap_or(0);
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(logical_px(6.0))
                        .px(logical_px(16.0))
                        .py(logical_px(8.0))
                        .border_b_1()
                        .border_color(to_rgba(theme.surface_border_subtle))
                        .children(EstimateTab::ALL.into_iter().map(|tab| {
                            let count = match tab {
                                EstimateTab::Takeoff => takeoff.item_count + takeoff.calculation_count,
                                EstimateTab::Items => sum.item_count,
                                EstimateTab::Confirmations => sum.pending_confirmations,
                                EstimateTab::Flags => sum.flag_count,
                                EstimateTab::Premises => sum.premise_count,
                                EstimateTab::Reviews => review_count,
                            };
                            let active = active_tab == tab;
                            CreoButton::new(
                                SharedString::from(format!("est-tab-{}", tab.label())),
                                format!("{} ({count})", tab.label()),
                            )
                            .variant(if active {
                                CreoButtonVariant::Primary
                            } else {
                                CreoButtonVariant::Ghost
                            })
                            .size(CreoButtonSize::S)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.estimate_tab = tab;
                                cx.notify();
                            }))
                        })),
                )
            })
            // 本体スクロール領域
            .child(
                div()
                    .id("estimate-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .p(logical_px(16.0))
                    .gap(logical_px(16.0))
                    .when_none(&active_session, |el| {
                        el.child(
                            div()
                                .text_size(logical_px(12.0))
                                .text_color(to_rgba(theme.text_tertiary))
                                .child(
                                    "この案件の積算案はまだありません。右上の「チャットで頼む」から Agent に積算案の作成を依頼できます。",
                                ),
                        )
                    })
                    .when_some(active_session, |el, session| {
                        let sum = summary.unwrap_or_default();
                        let takeoff = takeoff_summary.unwrap_or_default();
                        match active_tab {
                            EstimateTab::Takeoff => el
                                // セクション 1: 図面からの室面積サマリ（CAD 連携）
                                .when(!cad_floor_areas.is_empty(), |d| {
                                    let total_m2: f64 =
                                        cad_floor_areas.iter().map(|(_, _, m2)| *m2).sum();
                                    let total_rooms: usize =
                                        cad_floor_areas.iter().map(|(_, rc, _)| *rc).sum();
                                    d.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(logical_px(4.0))
                                            .child(
                                                div()
                                                    .pb(logical_px(4.0))
                                                    .border_b_1()
                                                    .border_color(to_rgba(
                                                        theme.surface_border_subtle,
                                                    ))
                                                    .text_size(logical_px(12.0))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(to_rgba(theme.text_secondary))
                                                    .child(format!(
                                                        "CAD 図面からの床面積サマリ（全 {total_rooms} 室 · 計 {total_m2:.2} m²）"
                                                    )),
                                            )
                                            .children(cad_floor_areas.iter().enumerate().map(
                                                |(i, (floor, rc, m2))| {
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "est-takeoff-floor-{i}"
                                                        )))
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .py(logical_px(4.0))
                                                        .border_b_1()
                                                        .border_color(to_rgba(
                                                            theme.surface_border_subtle,
                                                        ))
                                                        .text_size(logical_px(12.0))
                                                        .child(
                                                            div()
                                                                .text_color(to_rgba(
                                                                    theme.text_primary,
                                                                ))
                                                                .child(format!(
                                                                    "{floor}（{rc} 室）"
                                                                )),
                                                        )
                                                        .child(
                                                            div()
                                                                .font_weight(
                                                                    gpui::FontWeight::SEMIBOLD,
                                                                )
                                                                .text_color(to_rgba(
                                                                    theme.text_primary,
                                                                ))
                                                                .child(format!("{m2:.2} m²")),
                                                        )
                                                },
                                            )),
                                    )
                                })
                                // セクション 2: 数量算定（quantity_calculations）
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(logical_px(4.0))
                                        .child(
                                            div()
                                                .pb(logical_px(4.0))
                                                .border_b_1()
                                                .border_color(to_rgba(theme.surface_border_subtle))
                                                .text_size(logical_px(12.0))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(to_rgba(theme.text_secondary))
                                                .child(format!(
                                                    "数量算定（{} 件 · 算定済 {} · 対象外 {}）",
                                                    takeoff.calculation_count,
                                                    takeoff.computed_calculation_count,
                                                    takeoff.excluded_calculation_count,
                                                )),
                                        )
                                        .when(session.quantity_calculations.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .py(logical_px(6.0))
                                                    .text_size(logical_px(12.0))
                                                    .text_color(to_rgba(theme.text_tertiary))
                                                    .child("数量算定レコードはまだありません。"),
                                            )
                                        })
                                        .children(
                                            session.quantity_calculations.iter().enumerate().map(
                                                |(i, calc)| {
                                                    let (badge, detail) =
                                                        format_calculation_summary(calc);
                                                    let needs_review = session
                                                        .quantity_calculation_reviews
                                                        .iter()
                                                        .find(|r| r.id == calc.id)
                                                        .is_some_and(calculation_needs_review);
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "est-calc-{i}"
                                                        )))
                                                        .flex()
                                                        .flex_col()
                                                        .gap(logical_px(2.0))
                                                        .py(logical_px(6.0))
                                                        .border_b_1()
                                                        .border_color(to_rgba(
                                                            theme.surface_border_subtle,
                                                        ))
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .items_center()
                                                                .gap(logical_px(8.0))
                                                                .text_size(logical_px(12.0))
                                                                .child(
                                                                    div()
                                                                        .font_weight(
                                                                            gpui::FontWeight::SEMIBOLD,
                                                                        )
                                                                        .text_color(to_rgba(
                                                                            theme.text_primary,
                                                                        ))
                                                                        .child(format!(
                                                                            "{}（{}）",
                                                                            calc.draft.target.name,
                                                                            calc.draft.target.unit
                                                                        )),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_size(logical_px(10.0))
                                                                        .text_color(to_rgba(
                                                                            theme.text_secondary,
                                                                        ))
                                                                        .child(badge),
                                                                )
                                                                .when(needs_review, |d| {
                                                                    d.child(
                                                                        div()
                                                                            .text_size(logical_px(
                                                                                10.0,
                                                                            ))
                                                                            .text_color(to_rgba(
                                                                                theme
                                                                                    .semantic_error_text,
                                                                            ))
                                                                            .child("要再確認"),
                                                                    )
                                                                }),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(logical_px(11.0))
                                                                .text_color(to_rgba(
                                                                    theme.text_tertiary,
                                                                ))
                                                                .child(detail),
                                                        )
                                                },
                                            ),
                                        ),
                                )
                                // セクション 3: 数量台帳（単価・金額を切り離した拾い一覧）
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(logical_px(2.0))
                                        .child(
                                            div()
                                                .pb(logical_px(4.0))
                                                .border_b_1()
                                                .border_color(to_rgba(theme.surface_border_subtle))
                                                .text_size(logical_px(12.0))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(to_rgba(theme.text_secondary))
                                                .child(format!(
                                                    "数量台帳（{} 件 · 数量確定 {} · 出典あり {} · 単価/金額は「見積もる」タブで管理）",
                                                    takeoff.item_count,
                                                    takeoff.quantity_confirmed_count,
                                                    takeoff.sourced_item_count,
                                                )),
                                        )
                                        .children(session.items.iter().enumerate().map(|(i, it)| {
                                            let q_badge = quantity_confidence_badge(it);
                                            let source_info = if !it.sources.is_empty() {
                                                format!("出典 {} 件", it.sources.len())
                                            } else if !it.source.trim().is_empty() {
                                                format!("出典: {}", it.source.trim())
                                            } else {
                                                "出典未設定".to_string()
                                            };
                                            div()
                                                .id(SharedString::from(format!(
                                                    "est-takeoff-item-{i}"
                                                )))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .py(logical_px(6.0))
                                                .border_b_1()
                                                .border_color(to_rgba(theme.surface_border_subtle))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(logical_px(2.0))
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .items_center()
                                                                .gap(logical_px(8.0))
                                                                .text_size(logical_px(12.0))
                                                                .child(
                                                                    div()
                                                                        .text_color(to_rgba(
                                                                            theme.text_tertiary,
                                                                        ))
                                                                        .child(it.category.clone()),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .font_weight(
                                                                            gpui::FontWeight::SEMIBOLD,
                                                                        )
                                                                        .text_color(to_rgba(
                                                                            theme.text_primary,
                                                                        ))
                                                                        .child(it.name.clone()),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_size(logical_px(10.0))
                                                                        .text_color(to_rgba(
                                                                            theme.text_secondary,
                                                                        ))
                                                                        .child(q_badge),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(logical_px(11.0))
                                                                .text_color(to_rgba(
                                                                    theme.text_tertiary,
                                                                ))
                                                                .child(if it.spec.trim().is_empty() {
                                                                    source_info
                                                                } else {
                                                                    format!(
                                                                        "{} · {source_info}",
                                                                        it.spec.trim()
                                                                    )
                                                                }),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(logical_px(12.0))
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(to_rgba(theme.text_primary))
                                                        .child(format!(
                                                            "{} {}",
                                                            format_qty(
                                                                it.quantity,
                                                                it.quantity_decimal.as_deref(),
                                                            ),
                                                            it.unit
                                                        )),
                                                )
                                        })),
                                ),
                            EstimateTab::Items => el
                                // 工種別小計
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(logical_px(4.0))
                                        .child(
                                            div()
                                                .pb(logical_px(4.0))
                                                .border_b_1()
                                                .border_color(to_rgba(theme.surface_border_subtle))
                                                .text_size(logical_px(12.0))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(to_rgba(theme.text_secondary))
                                                .child(format!(
                                                    "工種別小計（合計 {}）",
                                                    format_jpy(sum.total_jpy)
                                                )),
                                        )
                                        .children(sum.categories.iter().enumerate().map(
                                            |(i, cat)| {
                                                div()
                                                    .id(SharedString::from(format!("est-cat-{i}")))
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .py(logical_px(4.0))
                                                    .border_b_1()
                                                    .border_color(to_rgba(
                                                        theme.surface_border_subtle,
                                                    ))
                                                    .text_size(logical_px(12.0))
                                                    .child(
                                                        div()
                                                            .text_color(to_rgba(theme.text_primary))
                                                            .child(format!(
                                                                "{}（{} 件）",
                                                                cat.category, cat.count
                                                            )),
                                                    )
                                                    .child(
                                                        div()
                                                            .font_weight(
                                                                gpui::FontWeight::SEMIBOLD,
                                                            )
                                                            .text_color(to_rgba(theme.text_primary))
                                                            .child(format_jpy(cat.amount_jpy)),
                                                    )
                                            },
                                        )),
                                )
                                // 明細一覧
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(logical_px(2.0))
                                        .child(
                                            div()
                                                .pb(logical_px(4.0))
                                                .border_b_1()
                                                .border_color(to_rgba(theme.surface_border_subtle))
                                                .text_size(logical_px(12.0))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(to_rgba(theme.text_secondary))
                                                .child(format!("明細一覧（{} 件）", session.items.len())),
                                        )
                                        .children(session.items.iter().enumerate().map(|(i, it)| {
                                            div()
                                                .id(SharedString::from(format!("est-item-{i}")))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .py(logical_px(6.0))
                                                .border_b_1()
                                                .border_color(to_rgba(theme.surface_border_subtle))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(logical_px(2.0))
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .items_center()
                                                                .gap(logical_px(8.0))
                                                                .text_size(logical_px(12.0))
                                                                .child(
                                                                    div()
                                                                        .text_color(to_rgba(
                                                                            theme.text_tertiary,
                                                                        ))
                                                                        .child(it.category.clone()),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .font_weight(
                                                                            gpui::FontWeight::SEMIBOLD,
                                                                        )
                                                                        .text_color(to_rgba(
                                                                            theme.text_primary,
                                                                        ))
                                                                        .child(it.name.clone()),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_size(logical_px(10.0))
                                                                        .text_color(to_rgba(
                                                                            theme.text_secondary,
                                                                        ))
                                                                        .child(confidence_badge(
                                                                            &it.confidence,
                                                                        )),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(logical_px(11.0))
                                                                .text_color(to_rgba(
                                                                    theme.text_tertiary,
                                                                ))
                                                                .child(format!(
                                                                    "{} {} × {} {}",
                                                                    format_qty(
                                                                        it.quantity,
                                                                        it.quantity_decimal
                                                                            .as_deref(),
                                                                    ),
                                                                    it.unit,
                                                                    format_jpy(it.unit_price),
                                                                    if it.spec.trim().is_empty() {
                                                                        String::new()
                                                                    } else {
                                                                        format!("· {}", it.spec)
                                                                    },
                                                                )),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(logical_px(12.0))
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(to_rgba(theme.text_primary))
                                                        .child(format_jpy(it.amount)),
                                                )
                                        })),
                                ),
                            EstimateTab::Confirmations => el
                                .when(session.confirmations.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_size(logical_px(12.0))
                                            .text_color(to_rgba(theme.text_tertiary))
                                            .child("確認事項はありません。"),
                                    )
                                })
                                .children(session.confirmations.iter().enumerate().map(|(i, c)| {
                                    let status = match &c.answer {
                                        Some(ans) => format!("回答済: {}", ans.text),
                                        None => "未回答".to_string(),
                                    };
                                    div()
                                        .id(SharedString::from(format!("est-conf-{i}")))
                                        .flex()
                                        .flex_col()
                                        .gap(logical_px(3.0))
                                        .py(logical_px(8.0))
                                        .border_b_1()
                                        .border_color(to_rgba(theme.surface_border_subtle))
                                        .child(
                                            div()
                                                .text_size(logical_px(12.0))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(to_rgba(theme.text_primary))
                                                .child(c.question.clone()),
                                        )
                                        .when(!c.evidence.trim().is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .text_size(logical_px(11.0))
                                                    .text_color(to_rgba(theme.text_secondary))
                                                    .child(format!("根拠: {}", c.evidence)),
                                            )
                                        })
                                        .child(
                                            div()
                                                .text_size(logical_px(11.0))
                                                .text_color(if c.answer.is_none() {
                                                    to_rgba(theme.semantic_error_text)
                                                } else {
                                                    to_rgba(theme.text_tertiary)
                                                })
                                                .child(status),
                                        )
                                })),
                            EstimateTab::Flags => el
                                .when(session.flags.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_size(logical_px(12.0))
                                            .text_color(to_rgba(theme.text_tertiary))
                                            .child("クロスチェック指摘はありません。"),
                                    )
                                })
                                .children(session.flags.iter().enumerate().map(|(i, f)| {
                                    div()
                                        .id(SharedString::from(format!("est-flag-{i}")))
                                        .flex()
                                        .flex_col()
                                        .gap(logical_px(2.0))
                                        .py(logical_px(8.0))
                                        .border_b_1()
                                        .border_color(to_rgba(theme.surface_border_subtle))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(logical_px(8.0))
                                                .text_size(logical_px(11.0))
                                                .child(
                                                    div()
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(to_rgba(
                                                            theme.semantic_error_text,
                                                        ))
                                                        .child(f.severity.to_uppercase()),
                                                )
                                                .child(
                                                    div()
                                                        .text_color(to_rgba(theme.text_tertiary))
                                                        .child(f.check.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(logical_px(12.0))
                                                .text_color(to_rgba(theme.text_primary))
                                                .child(f.message.clone()),
                                        )
                                })),
                            EstimateTab::Premises => el
                                .child(
                                    div()
                                        .pb(logical_px(6.0))
                                        .border_b_1()
                                        .border_color(to_rgba(theme.surface_border_subtle))
                                        .text_size(logical_px(12.0))
                                        .text_color(to_rgba(theme.text_secondary))
                                        .child(format!(
                                            "積算方針: {} · 前提条件 {} 件（採用 {} 件）",
                                            if sum.strategy_confirmed {
                                                "確認済"
                                            } else if session.strategy.is_some() {
                                                "下書き"
                                            } else {
                                                "未作成"
                                            },
                                            sum.premise_count,
                                            sum.adopted_premise_count,
                                        )),
                                )
                                .when(session.premises.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_size(logical_px(12.0))
                                            .text_color(to_rgba(theme.text_tertiary))
                                            .child("前提条件はまだ登録されていません。"),
                                    )
                                })
                                .children(session.premises.iter().enumerate().map(|(i, p)| {
                                    div()
                                        .id(SharedString::from(format!("est-prem-{i}")))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .py(logical_px(6.0))
                                        .border_b_1()
                                        .border_color(to_rgba(theme.surface_border_subtle))
                                        .child(
                                            div()
                                                .text_size(logical_px(12.0))
                                                .text_color(to_rgba(theme.text_primary))
                                                .child(p.draft.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(logical_px(11.0))
                                                .text_color(to_rgba(theme.text_secondary))
                                                .child(if p.adopted.is_some() {
                                                    "採用済"
                                                } else {
                                                    "案"
                                                }),
                                        )
                                })),
                            EstimateTab::Reviews => {
                                let pid = project_id.clone().unwrap_or_default();
                                el.child(self.render_estimate_reviews_tab(
                                    &pid,
                                    &session.id,
                                    historical,
                                    theme,
                                    cx,
                                ))
                            }
                        }
                    }),
            )
    }

    fn reset_review_drafts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.review_op_gen = self.review_op_gen.saturating_add(1);
        self.review_busy = false;
        self.review_preview = None;
        self.restore_preview = None;
        self.review_notice = None;
        self.review_ack_unresolved = false;
        for input in [
            &self.review_name_input,
            &self.review_reviewer_input,
            &self.review_scope_input,
            &self.review_comment_input,
            &self.restore_reason_input,
        ] {
            input.update(cx, |ta, cx| ta.set_text("", window, cx));
        }
    }

    fn current_review_input(&self, cx: &Context<Self>) -> ReviewInput {
        ReviewInput {
            name: self.review_name_input.read(cx).text().trim().into(),
            reviewer: self.review_reviewer_input.read(cx).text().trim().into(),
            scope: self.review_scope_input.read(cx).text().trim().into(),
            comment: self.review_comment_input.read(cx).text().trim().into(),
            acknowledged_unresolved: self.review_ack_unresolved,
        }
    }

    fn render_estimate_reviews_tab(
        &mut self,
        project_id: &str,
        session_id: &str,
        historical: bool,
        theme: &CreoTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let key = (project_id.to_string(), session_id.to_string());
        let state = self.review_states.get(&key).cloned();
        let read_err = self.review_errors.get(&key).cloned();
        let busy = self.review_busy;
        let ack = self.review_ack_unresolved;
        let notice = self.review_notice.clone();

        let active_review_preview = (!historical)
            .then(|| {
                self.review_preview
                    .as_ref()
                    .filter(|(p, s, _, _)| p == project_id && s == session_id)
                    .cloned()
            })
            .flatten();
        let active_restore_preview = (!historical)
            .then(|| {
                self.restore_preview
                    .as_ref()
                    .filter(|(p, s, _, _)| p == project_id && s == session_id)
                    .cloned()
            })
            .flatten();
        let current_input = self.current_review_input(cx);

        let pid_str = project_id.to_string();
        let sid_str = session_id.to_string();
        let pid_prev = pid_str.clone();
        let sid_prev = sid_str.clone();
        let pid_finder = pid_str.clone();

        let has_history = state.as_ref().is_some_and(|s| !s.history.is_empty());

        div()
            .flex()
            .flex_col()
            .gap(logical_px(16.0))
            // U10 免責注記
            .child(
                div()
                    .px(logical_px(12.0))
                    .py(logical_px(8.0))
                    .rounded(logical_px(6.0))
                    .border_1()
                    .border_color(to_rgba(theme.surface_border_subtle))
                    .bg(to_rgba(theme.surface_bg_subtle))
                    .text_size(logical_px(11.0))
                    .text_color(to_rgba(theme.text_secondary))
                    .child(
                        "確認版の記録は「確認者の入力記録・条件付きスナップショット」であり、未解決事項の解消・数量確定・金額確定・有資格者の設計承認を意味しません。復元は旧履歴や採用 PDF を消さず、新しい保存版として記録します。",
                    ),
            )
            // 読取エラー
            .when_some(read_err, |d, err| {
                d.child(
                    div()
                        .px(logical_px(12.0))
                        .py(logical_px(8.0))
                        .rounded(logical_px(6.0))
                        .bg(to_rgba(theme.semantic_error_subtle))
                        .text_size(logical_px(12.0))
                        .text_color(to_rgba(theme.semantic_error_text))
                        .child(err),
                )
            })
            // アクション通知（保存・復元・CSV出力）
            .when_some(notice, |d, (is_err, msg, exported_path)| {
                let pid_f = pid_finder.clone();
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(logical_px(8.0))
                        .px(logical_px(12.0))
                        .py(logical_px(8.0))
                        .rounded(logical_px(6.0))
                        .border_1()
                        .border_color(to_rgba(theme.surface_border_subtle))
                        .bg(if is_err {
                            to_rgba(theme.semantic_error_subtle)
                        } else {
                            to_rgba(theme.surface_bg_subtle)
                        })
                        .child(
                            div()
                                .text_size(logical_px(12.0))
                                .text_color(if is_err {
                                    to_rgba(theme.semantic_error_text)
                                } else {
                                    to_rgba(theme.text_primary)
                                })
                                .child(msg),
                        )
                        .when_some(exported_path, |row, rel| {
                            row.child(
                                CreoButton::new(
                                    "review-open-csv-finder",
                                    gfp_desktop_core::file_manager::open_label(),
                                )
                                    .variant(CreoButtonVariant::Ghost)
                                    .size(CreoButtonSize::S)
                                    .on_click(cx.listener(move |this, _, _, _| {
                                        this.runtime.send(RuntimeCmd::RevealInFinder {
                                            project_id: pid_f.clone(),
                                            rel_path: rel.clone(),
                                        });
                                    })),
                            )
                        }),
                )
            })
            // セクション 1: 新しい確認版を保存（2 ステップ: プレビュー → 確定保存）
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(logical_px(8.0))
                    .child(
                        div()
                            .pb(logical_px(4.0))
                            .border_b_1()
                            .border_color(to_rgba(theme.surface_border_subtle))
                            .text_size(logical_px(12.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(to_rgba(theme.text_secondary))
                            .child("新しい確認版を保存（条件付きスナップショット）"),
                    )
                    .when(historical, |d| {
                        d.child(
                            div()
                                .text_size(logical_px(11.0))
                                .text_color(to_rgba(theme.semantic_error_text))
                                .child(
                                    "過去版を閲覧中（読取専用）のため、確認版の保存と復元は実行できません。上部の「最新版へ戻る」から最新版へ戻ってください。",
                                ),
                        )
                    })
                    .when(!historical && !has_history, |d| {
                        d.child(
                            div()
                                .text_size(logical_px(11.0))
                                .text_color(to_rgba(theme.text_tertiary))
                                .child(
                                    "※ この積算案はまだ保存履歴が記録されていないため、確認版の保存・過去版復元を行うには先に積算案を 1 回以上更新・保存してください。",
                                ),
                        )
                    })
                    .when(!historical, |sec| {
                        sec.child(self.review_name_input.clone())
                            .child(self.review_reviewer_input.clone())
                            .child(self.review_scope_input.clone())
                            .child(self.review_comment_input.clone())
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .flex_wrap()
                                    .gap(logical_px(8.0))
                                    .child(
                                        CreoButton::new(
                                            "review-ack-toggle",
                                            if ack {
                                                "[✓] 未解決事項を含む条件付き確認であることを承知する"
                                            } else {
                                                "[ ] 未解決事項を含む条件付き確認であることを承知する"
                                            },
                                        )
                                        .variant(CreoButtonVariant::Ghost)
                                        .size(CreoButtonSize::S)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.review_ack_unresolved = !this.review_ack_unresolved;
                                            this.review_preview = None;
                                            cx.notify();
                                        })),
                                    )
                                    .child(
                                        CreoButton::new(
                                            "review-preview-btn",
                                            if busy {
                                                "処理中…"
                                            } else {
                                                "保存前プレビューを確認"
                                            },
                                        )
                                        .variant(if busy || !has_history {
                                            CreoButtonVariant::Ghost
                                        } else {
                                            CreoButtonVariant::Primary
                                        })
                                        .size(CreoButtonSize::S)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if this.review_busy
                                                || !has_history
                                                || this
                                                    .estimate_historical
                                                    .get(&pid_prev)
                                                    .copied()
                                                    .unwrap_or(false)
                                            {
                                                return;
                                            }
                                            let input = this.current_review_input(cx);
                                            this.review_op_gen =
                                                this.review_op_gen.saturating_add(1);
                                            this.review_busy = true;
                                            this.review_notice = None;
                                            this.runtime.send(RuntimeCmd::PreviewReviewVersion {
                                                project_id: pid_prev.clone(),
                                                session_id: sid_prev.clone(),
                                                input,
                                                generation: this.review_op_gen,
                                            });
                                            cx.notify();
                                        })),
                                    ),
                            )
                    })
                    // 確認版プレビュー確認ボックス
                    .when_some(active_review_preview, |d, (p_pid, p_sid, preview, op_id)| {
                        let short_digest: String = preview.digest.chars().take(12).collect();
                        let input_diverged = current_input != preview.input;
                        let unresolved_items: Vec<String> = preview
                            .summary
                            .issues
                            .iter()
                            .take(5)
                            .map(|iss| format!("・[{}] {}", iss.kind, iss.message))
                            .collect();
                        let extra_issues = preview.summary.issues.len().saturating_sub(5);
                        let preview_for_commit = preview.clone();
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(logical_px(6.0))
                                .p(logical_px(12.0))
                                .rounded(logical_px(6.0))
                                .border_1()
                                .border_color(to_rgba(theme.surface_border_subtle))
                                .bg(to_rgba(theme.surface_bg_subtle))
                                .child(
                                    div()
                                        .text_size(logical_px(12.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(to_rgba(theme.text_primary))
                                        .child(format!(
                                            "保存前プレビュー: {}（元保存版 v{} / 合計 {}）",
                                            preview.input.name,
                                            preview.source.revision,
                                            format_jpy(preview.summary.total),
                                        )),
                                )
                                .child(
                                    div()
                                        .text_size(logical_px(11.0))
                                        .text_color(to_rgba(theme.text_secondary))
                                        .child(format!(
                                            "確認者: {} · 範囲: {} · 明細 {} 件 · 未解決事項 {} 件 · digest {short_digest}…",
                                            preview.input.reviewer,
                                            preview.input.scope,
                                            preview.summary.rows.len(),
                                            preview.summary.issues.len(),
                                        )),
                                )
                                .when(!unresolved_items.is_empty(), |box_el| {
                                    box_el.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(logical_px(2.0))
                                            .text_size(logical_px(11.0))
                                            .text_color(to_rgba(theme.text_tertiary))
                                            .children(unresolved_items)
                                            .when(extra_issues > 0, |l| {
                                                l.child(format!("…ほか {extra_issues} 件"))
                                            }),
                                    )
                                })
                                .when(input_diverged, |box_el| {
                                    box_el.child(
                                        div()
                                            .text_size(logical_px(11.0))
                                            .text_color(to_rgba(theme.semantic_error_text))
                                            .child(
                                                "入力内容がプレビュー取得時から変更されています。もう一度「保存前プレビューを確認」を押してください。",
                                            ),
                                    )
                                })
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(logical_px(8.0))
                                        .child(
                                            CreoButton::new(
                                                "review-commit-btn",
                                                if busy {
                                                    "保存中…"
                                                } else {
                                                    "この内容で確認版を保存"
                                                },
                                            )
                                            .variant(if busy || input_diverged {
                                                CreoButtonVariant::Ghost
                                            } else {
                                                CreoButtonVariant::Primary
                                            })
                                            .size(CreoButtonSize::S)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if this.review_busy
                                                    || this
                                                        .estimate_historical
                                                        .get(&p_pid)
                                                        .copied()
                                                        .unwrap_or(false)
                                                {
                                                    return;
                                                }
                                                if this.current_review_input(cx)
                                                    != preview_for_commit.input
                                                {
                                                    this.review_notice = Some((
                                                        true,
                                                        "入力内容が変更されています。もう一度「保存前プレビューを確認」を押してください。".into(),
                                                        None,
                                                    ));
                                                    cx.notify();
                                                    return;
                                                }
                                                match build_review_create_request(
                                                    &preview_for_commit,
                                                    op_id,
                                                ) {
                                                    Ok(req) => {
                                                        this.review_op_gen =
                                                            this.review_op_gen.saturating_add(1);
                                                        this.review_busy = true;
                                                        this.review_notice = None;
                                                        this.runtime.send(
                                                            RuntimeCmd::CommitReviewVersion {
                                                                project_id: p_pid.clone(),
                                                                session_id: p_sid.clone(),
                                                                request: Box::new(req),
                                                                generation: this.review_op_gen,
                                                            },
                                                        );
                                                    }
                                                    Err(err) => {
                                                        this.review_notice =
                                                            Some((true, err, None));
                                                    }
                                                }
                                                cx.notify();
                                            })),
                                        )
                                        .child(
                                            CreoButton::new("review-cancel-btn", "キャンセル")
                                                .variant(CreoButtonVariant::Ghost)
                                                .size(CreoButtonSize::S)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.review_preview = None;
                                                    cx.notify();
                                                })),
                                        ),
                                ),
                        )
                    }),
            )
            // セクション 2: 確認版一覧 & 確認版 CSV 出力
            .child({
                let versions = state
                    .as_ref()
                    .map(|s| s.versions.clone())
                    .unwrap_or_default();
                let pid_list = pid_str.clone();
                let sid_list = sid_str.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(logical_px(4.0))
                    .child(
                        div()
                            .pb(logical_px(4.0))
                            .border_b_1()
                            .border_color(to_rgba(theme.surface_border_subtle))
                            .text_size(logical_px(12.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(to_rgba(theme.text_secondary))
                            .child(format!("保存済みの確認版（{} 件）", versions.len())),
                    )
                    .when(versions.is_empty(), |d| {
                        d.child(
                            div()
                                .py(logical_px(6.0))
                                .text_size(logical_px(12.0))
                                .text_color(to_rgba(theme.text_tertiary))
                                .child("保存済みの確認版はまだありません。"),
                        )
                    })
                    .children(versions.into_iter().rev().enumerate().map(|(i, v)| {
                        let ts = short_timestamp(&v.created_at.to_rfc3339());
                        let pid_csv = pid_list.clone();
                        let sid_csv = sid_list.clone();
                        let pid_view = pid_list.clone();
                        let sid_view = sid_list.clone();
                        let vid = v.id;
                        let src_rev = v.source.revision;
                        div()
                            .id(SharedString::from(format!("est-rev-ver-{i}")))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(logical_px(8.0))
                            .py(logical_px(8.0))
                            .border_b_1()
                            .border_color(to_rgba(theme.surface_border_subtle))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(logical_px(2.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(logical_px(8.0))
                                            .text_size(logical_px(12.0))
                                            .child(
                                                div()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(to_rgba(theme.text_primary))
                                                    .child(v.input.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(logical_px(11.0))
                                                    .text_color(to_rgba(theme.text_secondary))
                                                    .child(format!(
                                                        "元保存版 v{} · {} · {ts}",
                                                        v.source.revision,
                                                        format_jpy(v.summary.total),
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(logical_px(11.0))
                                            .text_color(to_rgba(theme.text_tertiary))
                                            .child(format!(
                                                "確認者: {} · 範囲: {} · 未解決 {} 件{}",
                                                v.input.reviewer,
                                                v.input.scope,
                                                v.summary.issues.len(),
                                                if v.input.comment.trim().is_empty() {
                                                    String::new()
                                                } else {
                                                    format!(" · {}", v.input.comment.trim())
                                                }
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(logical_px(6.0))
                                    .child(
                                        CreoButton::new(
                                            SharedString::from(format!("est-rev-view-{i}")),
                                            "元版を閲覧",
                                        )
                                        .variant(CreoButtonVariant::Ghost)
                                        .size(CreoButtonSize::S)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.reset_review_drafts(window, cx);
                                            this.runtime.send(RuntimeCmd::LoadEstimate {
                                                project_id: pid_view.clone(),
                                                session_id: Some(sid_view.clone()),
                                                revision: Some(src_rev),
                                            });
                                        })),
                                    )
                                    .child(
                                        CreoButton::new(
                                            SharedString::from(format!("est-rev-csv-{i}")),
                                            "確認版 CSV 出力",
                                        )
                                        .variant(CreoButtonVariant::Ghost)
                                        .size(CreoButtonSize::S)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if this.review_busy {
                                                return;
                                            }
                                            this.review_op_gen =
                                                this.review_op_gen.saturating_add(1);
                                            this.review_busy = true;
                                            this.review_notice = None;
                                            this.runtime.send(RuntimeCmd::ExportReviewCsv {
                                                project_id: pid_csv.clone(),
                                                session_id: sid_csv.clone(),
                                                version_id: vid,
                                                generation: this.review_op_gen,
                                            });
                                            cx.notify();
                                        })),
                                    ),
                            )
                    }))
            })
            // セクション 3: 採用済み履歴 & 過去版からの復元（2 ステップ: 差分プレビュー → 理由入力・復元）
            .child({
                let cur_rev = state.as_ref().map_or(0, |s| s.current.revision);
                let history = state
                    .as_ref()
                    .map(|s| s.history.clone())
                    .unwrap_or_default();
                let pid_hist = pid_str;
                let sid_hist = sid_str;
                div()
                    .flex()
                    .flex_col()
                    .gap(logical_px(6.0))
                    .child(
                        div()
                            .pb(logical_px(4.0))
                            .border_b_1()
                            .border_color(to_rgba(theme.surface_border_subtle))
                            .text_size(logical_px(12.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(to_rgba(theme.text_secondary))
                            .child(format!("採用済み履歴と過去版からの復元（{} 版）", history.len())),
                    )
                    .when(history.is_empty(), |d| {
                        d.child(
                            div()
                                .py(logical_px(6.0))
                                .text_size(logical_px(12.0))
                                .text_color(to_rgba(theme.text_tertiary))
                                .child("採用済み履歴はまだありません。"),
                        )
                    })
                    // 復元差分プレビューボックス
                    .when_some(active_restore_preview, |d, (r_pid, r_sid, preview, op_id)| {
                        let preview_for_commit = preview.clone();
                        let changed = if preview.changed_fields.is_empty() {
                            "差分なし".to_string()
                        } else {
                            preview.changed_fields.join(" / ")
                        };
                        let retained = preview.retained_fields.join(" / ");
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(logical_px(6.0))
                                .p(logical_px(12.0))
                                .rounded(logical_px(6.0))
                                .border_1()
                                .border_color(to_rgba(theme.surface_border_subtle))
                                .bg(to_rgba(theme.surface_bg_subtle))
                                .child(
                                    div()
                                        .text_size(logical_px(12.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(to_rgba(theme.text_primary))
                                        .child(format!(
                                            "復元プレビュー: v{} → 新版（現在 v{} の次版として記録）",
                                            preview.source.revision, preview.current.revision
                                        )),
                                )
                                .child(
                                    div()
                                        .text_size(logical_px(11.0))
                                        .text_color(to_rgba(theme.text_secondary))
                                        .child(format!(
                                            "試算合計: {} → {}（差額 {}）",
                                            format_jpy(preview.before.total),
                                            format_jpy(preview.after.total),
                                            format_signed_jpy(preview.difference),
                                        )),
                                )
                                .child(
                                    div()
                                        .text_size(logical_px(11.0))
                                        .text_color(to_rgba(theme.text_secondary))
                                        .child(format!("変わる項目: {changed}")),
                                )
                                .child(
                                    div()
                                        .text_size(logical_px(11.0))
                                        .text_color(to_rgba(theme.text_tertiary))
                                        .child(format!("そのまま保持される項目: {retained}")),
                                )
                                .child(self.restore_reason_input.clone())
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(logical_px(8.0))
                                        .child(
                                            CreoButton::new(
                                                "restore-commit-btn",
                                                if busy {
                                                    "復元中…"
                                                } else {
                                                    "理由を記録して新しい版として復元"
                                                },
                                            )
                                            .variant(CreoButtonVariant::Primary)
                                            .size(CreoButtonSize::S)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if this.review_busy
                                                    || this
                                                        .estimate_historical
                                                        .get(&r_pid)
                                                        .copied()
                                                        .unwrap_or(false)
                                                {
                                                    return;
                                                }
                                                let reason = this
                                                    .restore_reason_input
                                                    .read(cx)
                                                    .text()
                                                    .to_string();
                                                match build_review_restore_request(
                                                    &preview_for_commit,
                                                    &reason,
                                                    op_id,
                                                ) {
                                                    Ok(req) => {
                                                        this.review_op_gen =
                                                            this.review_op_gen.saturating_add(1);
                                                        this.review_busy = true;
                                                        this.review_notice = None;
                                                        this.runtime.send(
                                                            RuntimeCmd::CommitRestoreVersion {
                                                                project_id: r_pid.clone(),
                                                                session_id: r_sid.clone(),
                                                                request: Box::new(req),
                                                                generation: this.review_op_gen,
                                                            },
                                                        );
                                                    }
                                                    Err(err) => {
                                                        this.review_notice =
                                                            Some((true, err, None));
                                                    }
                                                }
                                                cx.notify();
                                            })),
                                        )
                                        .child(
                                            CreoButton::new("restore-cancel-btn", "キャンセル")
                                                .variant(CreoButtonVariant::Ghost)
                                                .size(CreoButtonSize::S)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.restore_preview = None;
                                                    cx.notify();
                                                })),
                                        ),
                                ),
                        )
                    })
                    .children(history.into_iter().enumerate().map(|(i, h)| {
                        let rev = h.source.revision;
                        let is_current = rev == cur_rev;
                        let short_sha: String = h.source.sha256.chars().take(8).collect();
                        let pid_v = pid_hist.clone();
                        let sid_v = sid_hist.clone();
                        let pid_r = pid_hist.clone();
                        let sid_r = sid_hist.clone();
                        let source_for_restore = h.source;
                        div()
                            .id(SharedString::from(format!("est-hist-row-{i}")))
                            .flex()
                            .items_center()
                            .justify_between()
                            .py(logical_px(6.0))
                            .border_b_1()
                            .border_color(to_rgba(theme.surface_border_subtle))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(logical_px(8.0))
                                    .text_size(logical_px(12.0))
                                    .child(
                                        div()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(to_rgba(theme.text_primary))
                                            .child(if is_current {
                                                format!("v{rev}（現在版）")
                                            } else {
                                                format!("v{rev}")
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_color(to_rgba(theme.text_secondary))
                                            .child(format_jpy(h.total)),
                                    )
                                    .child(
                                        div()
                                            .text_size(logical_px(10.0))
                                            .text_color(to_rgba(theme.text_tertiary))
                                            .child(format!("sha256:{short_sha}")),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(logical_px(6.0))
                                    .child(
                                        CreoButton::new(
                                            SharedString::from(format!("est-hist-view-{i}")),
                                            if is_current { "現在版を表示" } else { "閲覧（読取専用）" },
                                        )
                                        .variant(CreoButtonVariant::Ghost)
                                        .size(CreoButtonSize::S)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.reset_review_drafts(window, cx);
                                            this.runtime.send(RuntimeCmd::LoadEstimate {
                                                project_id: pid_v.clone(),
                                                session_id: Some(sid_v.clone()),
                                                revision: if is_current { None } else { Some(rev) },
                                            });
                                        })),
                                    )
                                    .when(!historical && !is_current && rev < cur_rev, |row| {
                                        row.child(
                                            CreoButton::new(
                                                SharedString::from(format!("est-hist-rest-{i}")),
                                                "復元差分をプレビュー",
                                            )
                                            .variant(CreoButtonVariant::Ghost)
                                            .size(CreoButtonSize::S)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if this.review_busy
                                                    || this
                                                        .estimate_historical
                                                        .get(&pid_r)
                                                        .copied()
                                                        .unwrap_or(false)
                                                {
                                                    return;
                                                }
                                                this.review_op_gen =
                                                    this.review_op_gen.saturating_add(1);
                                                this.review_busy = true;
                                                this.review_notice = None;
                                                this.runtime.send(
                                                    RuntimeCmd::PreviewRestoreVersion {
                                                        project_id: pid_r.clone(),
                                                        session_id: sid_r.clone(),
                                                        source: source_for_restore.clone(),
                                                        generation: this.review_op_gen,
                                                    },
                                                );
                                                cx.notify();
                                            })),
                                        )
                                    }),
                            )
                    }))
            })
    }

    fn render_sources_stage(
        &mut self,
        theme: &CreoTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let project_id = self.active_project_id.clone();
        let project_name = self
            .active_project()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "案件未選択".to_string());
        let ledger = project_id
            .as_deref()
            .and_then(|id| self.sources_ledgers.get(id))
            .cloned();
        let scanning = project_id
            .as_deref()
            .is_some_and(|id| self.docs_scanning.contains(id));
        let error = project_id
            .as_deref()
            .and_then(|id| self.docs_errors.get(id))
            .cloned();

        let latest = ledger.as_ref().and_then(|l| l.latest()).cloned();
        let files = latest.as_ref().map(|s| s.files.clone()).unwrap_or_default();
        let sheets = latest
            .as_ref()
            .map(|s| s.sheets.clone())
            .unwrap_or_default();

        let selected_path = self
            .selected_source_path
            .as_deref()
            .filter(|p| files.iter().any(|f| f.path == *p))
            .map(str::to_string)
            .or_else(|| files.first().map(|f| f.path.clone()));
        let selected_file = selected_path
            .as_deref()
            .and_then(|p| files.iter().find(|f| f.path == p))
            .cloned();
        let selected_sheets: Vec<_> = selected_path
            .as_deref()
            .map(|p| sheets.iter().filter(|s| s.file == p).cloned().collect())
            .unwrap_or_default();

        let summary_line = match &latest {
            Some(snap) => {
                let date = snap
                    .received_at
                    .as_deref()
                    .unwrap_or(snap.taken_at.as_str());
                format!(
                    "{} · ファイル {} 件 · シート {} 件 · {}",
                    date,
                    snap.files.len(),
                    snap.sheets.len(),
                    confidence_label(snap.confidence),
                )
            }
            None => "受領資料はまだスキャンされていません".to_string(),
        };

        let pid_scan = project_id.clone();
        let pid_folder = project_id.clone();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .bg(to_rgba(theme.surface_bg_base))
            // ヘッダバー
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(logical_px(16.0))
                    .py(logical_px(10.0))
                    .border_b_1()
                    .border_color(to_rgba(theme.surface_border_subtle))
                    .bg(to_rgba(theme.surface_bg_subtle))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(logical_px(2.0))
                            .child(
                                div()
                                    .text_size(logical_px(14.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(to_rgba(theme.text_primary))
                                    .child(format!("{project_name} — 資料")),
                            )
                            .child(
                                div()
                                    .text_size(logical_px(11.0))
                                    .text_color(to_rgba(theme.text_secondary))
                                    .child(summary_line),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(logical_px(6.0))
                            .child(
                                CreoButton::new(
                                    "sources-open-folder",
                                    "案件フォルダを開く",
                                )
                                .variant(CreoButtonVariant::Ghost)
                                .size(CreoButtonSize::S)
                                .on_click(cx.listener(move |this, _, _, _| {
                                    if let Some(pid) = pid_folder.clone() {
                                        this.runtime.send(RuntimeCmd::RevealInFinder {
                                            project_id: pid,
                                            rel_path: String::new(),
                                        });
                                    }
                                })),
                            )
                            .child(
                                CreoButton::new(
                                    "sources-rescan",
                                    if scanning { "スキャン中…" } else { "再スキャン" },
                                )
                                .variant(CreoButtonVariant::Primary)
                                .size(CreoButtonSize::S)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if scanning {
                                        return;
                                    }
                                    if let Some(pid) = pid_scan.clone() {
                                        this.docs_scanning.insert(pid.clone());
                                        this.runtime.send(RuntimeCmd::ScanSources {
                                            project_id: pid,
                                        });
                                        cx.notify();
                                    }
                                })),
                            ),
                    ),
            )
            // エラー帯
            .when_some(error, |el, err| {
                el.child(
                    div()
                        .px(logical_px(16.0))
                        .py(logical_px(8.0))
                        .bg(to_rgba(theme.semantic_error_subtle))
                        .text_size(logical_px(12.0))
                        .text_color(to_rgba(theme.semantic_error_text))
                        .child(err),
                )
            })
            // 2 ペイン本体
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .min_w(px(0.0))
                    // 左: ファイル一覧
                    .child(
                        div()
                            .id("sources-file-list")
                            .flex()
                            .flex_col()
                            .w(logical_px(340.0))
                            .flex_shrink_0()
                            .h_full()
                            .overflow_y_scroll()
                            .border_r_1()
                            .border_color(to_rgba(theme.surface_border_subtle))
                            .when(files.is_empty(), |el| {
                                el.child(
                                    div()
                                        .p(logical_px(16.0))
                                        .text_size(logical_px(12.0))
                                        .text_color(to_rgba(theme.text_tertiary))
                                        .child(
                                            "受領ファイルはまだありません。案件フォルダへ PDF・図面・画像を配置して「再スキャン」を実行してください。",
                                        ),
                                )
                            })
                            .children(files.iter().enumerate().map(|(idx, f)| {
                                let is_sel = selected_path.as_deref() == Some(f.path.as_str());
                                let path_for_click = f.path.clone();
                                let warn_status = matches!(
                                    f.status,
                                    FileStatus::CloudPlaceholder
                                        | FileStatus::IndexFailed
                                        | FileStatus::Unreadable
                                );
                                div()
                                    .id(SharedString::from(format!("source-row-{idx}")))
                                    .flex()
                                    .flex_col()
                                    .gap(logical_px(2.0))
                                    .px(logical_px(12.0))
                                    .py(logical_px(8.0))
                                    .cursor_pointer()
                                    .border_b_1()
                                    .border_color(to_rgba(theme.surface_border_subtle))
                                    .when(is_sel, |d| d.bg(to_rgba(theme.surface_bg_subtle)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.selected_source_path = Some(path_for_click.clone());
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .text_size(logical_px(12.0))
                                            .font_weight(if is_sel {
                                                gpui::FontWeight::SEMIBOLD
                                            } else {
                                                gpui::FontWeight::NORMAL
                                            })
                                            .text_color(to_rgba(theme.text_primary))
                                            .child(f.path.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(logical_px(8.0))
                                            .text_size(logical_px(11.0))
                                            .text_color(if warn_status {
                                                to_rgba(theme.semantic_error_text)
                                            } else {
                                                to_rgba(theme.text_tertiary)
                                            })
                                            .child(file_kind_label(f.kind))
                                            .child(format_bytes(f.size))
                                            .child(file_status_label(f.status)),
                                    )
                            })),
                    )
                    // 右: 選択ファイルの詳細とシート索引
                    .child(
                        div()
                            .id("sources-detail-pane")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            .overflow_y_scroll()
                            .p(logical_px(16.0))
                            .gap(logical_px(12.0))
                            .when_none(&selected_file, |el| {
                                el.child(
                                    div()
                                        .text_size(logical_px(12.0))
                                        .text_color(to_rgba(theme.text_tertiary))
                                        .child("左の一覧から資料を選ぶと、シート索引と操作を表示します。"),
                                )
                            })
                            .when_some(selected_file, |el, file| {
                                let pid_reveal = project_id.clone();
                                let rel_reveal = file.path.clone();
                                let pid_chat = project_id.clone().unwrap_or_default();
                                let draft_file = file.clone();
                                let sheet_count = selected_sheets.len();
                                el.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .pb(logical_px(10.0))
                                        .border_b_1()
                                        .border_color(to_rgba(theme.surface_border_subtle))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(logical_px(2.0))
                                                .child(
                                                    div()
                                                        .text_size(logical_px(14.0))
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(to_rgba(theme.text_primary))
                                                        .child(file.path.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(logical_px(11.0))
                                                        .text_color(to_rgba(theme.text_secondary))
                                                        .child(format!(
                                                            "{} · {} · {}",
                                                            file_kind_label(file.kind),
                                                            format_bytes(file.size),
                                                            file_status_label(file.status),
                                                        )),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(logical_px(6.0))
                                                .child(
                                                    CreoButton::new(
                                                        "source-reveal",
                                                        gfp_desktop_core::file_manager::reveal_label(),
                                                    )
                                                    .variant(CreoButtonVariant::Ghost)
                                                    .size(CreoButtonSize::S)
                                                    .on_click(cx.listener(move |this, _, _, _| {
                                                        if let Some(pid) = pid_reveal.clone() {
                                                            this.runtime.send(
                                                                RuntimeCmd::RevealInFinder {
                                                                    project_id: pid,
                                                                    rel_path: rel_reveal.clone(),
                                                                },
                                                            );
                                                        }
                                                    })),
                                                )
                                                .child(
                                                    CreoButton::new(
                                                        "source-ask-chat",
                                                        "チャットで頼む",
                                                    )
                                                    .variant(CreoButtonVariant::Primary)
                                                    .size(CreoButtonSize::S)
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            let draft = document_chat_prompt(
                                                                &pid_chat,
                                                                &draft_file,
                                                                sheet_count,
                                                            );
                                                            this.insert_draft_into_composer(
                                                                draft, window, cx,
                                                            );
                                                        },
                                                    )),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(logical_px(12.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(to_rgba(theme.text_secondary))
                                        .child(format!("シート索引（{sheet_count} 件）")),
                                )
                                .when(selected_sheets.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_size(logical_px(12.0))
                                            .text_color(to_rgba(theme.text_tertiary))
                                            .child("このファイルから抽出されたシート索引はありません。"),
                                    )
                                })
                                .children(selected_sheets.iter().enumerate().map(|(i, sh)| {
                                    let no = sh
                                        .drawing_no
                                        .as_deref()
                                        .unwrap_or("—");
                                    let title = sh
                                        .name
                                        .as_deref()
                                        .unwrap_or("（無題シート）");
                                    let disc = sh
                                        .discipline
                                        .as_deref()
                                        .unwrap_or("");
                                    div()
                                        .id(SharedString::from(format!("source-sheet-{i}")))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .py(logical_px(6.0))
                                        .border_b_1()
                                        .border_color(to_rgba(theme.surface_border_subtle))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(logical_px(10.0))
                                                .text_size(logical_px(12.0))
                                                .child(
                                                    div()
                                                        .text_color(to_rgba(theme.text_tertiary))
                                                        .child(format!("p.{}", sh.page)),
                                                )
                                                .child(
                                                    div()
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(to_rgba(theme.text_primary))
                                                        .child(no.to_string()),
                                                )
                                                .child(
                                                    div()
                                                        .text_color(to_rgba(theme.text_primary))
                                                        .child(title.to_string()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(logical_px(11.0))
                                                .text_color(to_rgba(theme.text_secondary))
                                                .child(if sh.needs_vision {
                                                    format!("{disc} · 要画像確認").trim().to_string()
                                                } else {
                                                    disc.to_string()
                                                }),
                                        )
                                }))
                            }),
                    ),
            )
    }

    fn render_delivery_stage(
        &mut self,
        theme: &CreoTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let project_id = self.active_project_id.clone();
        let project_name = self
            .active_project()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "案件未選択".to_string());
        let plan = project_id
            .as_deref()
            .and_then(|id| self.plans.get(id))
            .cloned();
        let phases = project_id
            .as_deref()
            .and_then(|id| self.phase_facts.get(id))
            .cloned();

        let cad_exports = collect_cad_exports(plan.as_ref());
        let (cad_count, session_count, delivery_count) =
            deliverables_counts(plan.as_ref(), phases.as_ref());
        let primary_doc_path = plan
            .as_ref()
            .and_then(|p| p.documents.first())
            .map(|d| d.path.clone());
        let sessions = phases
            .as_ref()
            .map(|p| p.sessions.clone())
            .unwrap_or_default();
        let deliveries = phases
            .as_ref()
            .map(|p| p.deliveries.clone())
            .unwrap_or_default();
        let store_error = phases.as_ref().and_then(|p| p.store_error.clone());

        let pid_refresh = project_id.clone();
        let pid_cad_chat = project_id.clone().unwrap_or_default();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .bg(to_rgba(theme.surface_bg_base))
            // ヘッダバー
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(logical_px(16.0))
                    .py(logical_px(10.0))
                    .border_b_1()
                    .border_color(to_rgba(theme.surface_border_subtle))
                    .bg(to_rgba(theme.surface_bg_subtle))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(logical_px(2.0))
                            .child(
                                div()
                                    .text_size(logical_px(14.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(to_rgba(theme.text_primary))
                                    .child(format!("{project_name} — 成果品・納品")),
                            )
                            .child(
                                div()
                                    .text_size(logical_px(11.0))
                                    .text_color(to_rgba(theme.text_secondary))
                                    .child(format!(
                                        "CAD 清書物 {cad_count} 件 · 積算案 {session_count} 件 · 納品台帳 {delivery_count} 件"
                                    )),
                            ),
                    )
                    .child(
                        CreoButton::new("delivery-refresh", "更新")
                            .variant(CreoButtonVariant::Ghost)
                            .size(CreoButtonSize::S)
                            .on_click(cx.listener(move |this, _, _, _| {
                                if let Some(pid) = pid_refresh.clone() {
                                    this.runtime.send(RuntimeCmd::ReloadCad { project_id: pid });
                                }
                            })),
                    ),
            )
            // 免責バナー（DISCLAIMER.md 境界）
            .child(
                div()
                    .px(logical_px(16.0))
                    .py(logical_px(8.0))
                    .border_b_1()
                    .border_color(to_rgba(theme.surface_border_subtle))
                    .text_size(logical_px(11.0))
                    .text_color(to_rgba(theme.text_tertiary))
                    .child(
                        "この案件の CAD 清書物と積算の確認版 CSV 出力・納品台帳をまとめて表示します。ファイルや出力履歴が一覧にあることは、検収済み・承認済みを意味しません。",
                    ),
            )
            .when_some(store_error, |el, err| {
                el.child(
                    div()
                        .px(logical_px(16.0))
                        .py(logical_px(8.0))
                        .bg(to_rgba(theme.semantic_error_subtle))
                        .text_size(logical_px(12.0))
                        .text_color(to_rgba(theme.semantic_error_text))
                        .child(err),
                )
            })
            // スクロール本体（3 セクション）
            .child(
                div()
                    .id("delivery-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .p(logical_px(16.0))
                    .gap(logical_px(20.0))
                    // 1. CAD 清書物
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(logical_px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .pb(logical_px(6.0))
                                    .border_b_1()
                                    .border_color(to_rgba(theme.surface_border_subtle))
                                    .child(
                                        div()
                                            .text_size(logical_px(13.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(to_rgba(theme.text_primary))
                                            .child(format!("CAD 清書物（{cad_count} 件）")),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(logical_px(6.0))
                                            .child(
                                                CreoButton::new("delivery-open-cad", "CAD を開く")
                                                    .variant(CreoButtonVariant::Ghost)
                                                    .size(CreoButtonSize::S)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.active_screen = ScreenId::Cad;
                                                        cx.notify();
                                                    })),
                                            )
                                            .child(
                                                CreoButton::new(
                                                    "delivery-cad-chat",
                                                    "チャットで頼む",
                                                )
                                                .variant(CreoButtonVariant::Primary)
                                                .size(CreoButtonSize::S)
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    let draft = cad_export_chat_prompt(
                                                        &pid_cad_chat,
                                                        primary_doc_path.as_deref(),
                                                    );
                                                    this.insert_draft_into_composer(
                                                        draft, window, cx,
                                                    );
                                                })),
                                            ),
                                    ),
                            )
                            .when(cad_exports.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_size(logical_px(12.0))
                                        .text_color(to_rgba(theme.text_tertiary))
                                        .child("GFP/ 配下に書き出された CAD 清書物はまだありません。"),
                                )
                            })
                            .children(cad_exports.iter().enumerate().map(|(i, row)| {
                                let pid_rev = project_id.clone();
                                let rel_rev = row.path.clone();
                                div()
                                    .id(SharedString::from(format!("delivery-cad-{i}")))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .py(logical_px(6.0))
                                    .border_b_1()
                                    .border_color(to_rgba(theme.surface_border_subtle))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(logical_px(10.0))
                                            .child(
                                                div()
                                                    .text_size(logical_px(10.0))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(to_rgba(theme.text_secondary))
                                                    .child(row.kind.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(logical_px(12.0))
                                                    .text_color(to_rgba(theme.text_primary))
                                                    .child(row.path.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(logical_px(11.0))
                                                    .text_color(to_rgba(theme.text_tertiary))
                                                    .child(match row.size {
                                                        Some(sz) => format!(
                                                            "{} · {}",
                                                            row.detail,
                                                            format_bytes(sz)
                                                        ),
                                                        None => row.detail.clone(),
                                                    }),
                                            ),
                                    )
                                    .child(
                                        CreoButton::new(
                                            SharedString::from(format!("delivery-cad-open-{i}")),
                                            gfp_desktop_core::file_manager::reveal_label(),
                                        )
                                        .variant(CreoButtonVariant::Ghost)
                                        .size(CreoButtonSize::S)
                                        .on_click(cx.listener(move |this, _, _, _| {
                                            if let Some(pid) = pid_rev.clone() {
                                                this.runtime.send(RuntimeCmd::RevealInFinder {
                                                    project_id: pid,
                                                    rel_path: rel_rev.clone(),
                                                });
                                            }
                                        })),
                                    )
                            })),
                    )
                    // 2. 積算の成果品と確認版 CSV 出力
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(logical_px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .pb(logical_px(6.0))
                                    .border_b_1()
                                    .border_color(to_rgba(theme.surface_border_subtle))
                                    .child(
                                        div()
                                            .text_size(logical_px(13.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(to_rgba(theme.text_primary))
                                            .child(format!(
                                                "積算の成果品と確認版出力（{session_count} 件）"
                                            )),
                                    )
                                    .child(
                                        CreoButton::new("delivery-open-est", "積算を開く")
                                            .variant(CreoButtonVariant::Ghost)
                                            .size(CreoButtonSize::S)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.active_screen = ScreenId::Estimate;
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .when(sessions.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_size(logical_px(12.0))
                                        .text_color(to_rgba(theme.text_tertiary))
                                        .child("この案件の積算案はまだありません。"),
                                )
                            })
                            .children(sessions.iter().enumerate().map(|(i, sess)| {
                                let pid_est = project_id.clone().unwrap_or_default();
                                let sess_for_chat = sess.clone();
                                let title = if sess.project_name.trim().is_empty() {
                                    sess.id.clone()
                                } else {
                                    sess.project_name.clone()
                                };
                                div()
                                    .id(SharedString::from(format!("delivery-sess-{i}")))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .py(logical_px(6.0))
                                    .border_b_1()
                                    .border_color(to_rgba(theme.surface_border_subtle))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(logical_px(2.0))
                                            .child(
                                                div()
                                                    .text_size(logical_px(12.0))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(to_rgba(theme.text_primary))
                                                    .child(format!(
                                                        "{title}（保存版 {}）",
                                                        sess.revision
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_size(logical_px(11.0))
                                                    .text_color(to_rgba(theme.text_tertiary))
                                                    .child(format!(
                                                        "明細 {} 件 · 未確定確認 {} 件 · 更新 {}",
                                                        sess.item_count,
                                                        sess.pending_confirmations,
                                                        sess.updated_at,
                                                    )),
                                            ),
                                    )
                                    .child(
                                        CreoButton::new(
                                            SharedString::from(format!("delivery-sess-chat-{i}")),
                                            "チャットで頼む",
                                        )
                                        .variant(CreoButtonVariant::Primary)
                                        .size(CreoButtonSize::S)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            let draft = estimate_delivery_chat_prompt(
                                                &pid_est,
                                                &sess_for_chat,
                                            );
                                            this.insert_draft_into_composer(draft, window, cx);
                                        })),
                                    )
                            })),
                    )
                    // 3. 納品台帳（出力済み積算 CSV 履歴）
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(logical_px(8.0))
                            .child(
                                div()
                                    .pb(logical_px(6.0))
                                    .border_b_1()
                                    .border_color(to_rgba(theme.surface_border_subtle))
                                    .text_size(logical_px(13.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(to_rgba(theme.text_primary))
                                    .child(format!(
                                        "納品台帳（出力済み積算 CSV 履歴 · {delivery_count} 件）"
                                    )),
                            )
                            .when(deliveries.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_size(logical_px(12.0))
                                        .text_color(to_rgba(theme.text_tertiary))
                                        .child("納品台帳の記録はまだありません。"),
                                )
                            })
                            .children(deliveries.iter().enumerate().map(|(i, d)| {
                                let pid_del = project_id.clone();
                                let rel_del = d.path.clone();
                                let rev_label = d
                                    .revision
                                    .map(|r| format!("保存版 {r}"))
                                    .unwrap_or_else(|| "版不明".to_string());
                                div()
                                    .id(SharedString::from(format!("delivery-ledger-{i}")))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .py(logical_px(6.0))
                                    .border_b_1()
                                    .border_color(to_rgba(theme.surface_border_subtle))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(logical_px(2.0))
                                            .child(
                                                div()
                                                    .text_size(logical_px(12.0))
                                                    .text_color(to_rgba(theme.text_primary))
                                                    .child(
                                                        d.path
                                                            .clone()
                                                            .unwrap_or_else(|| "（出力先不明）".into()),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(logical_px(11.0))
                                                    .text_color(to_rgba(theme.text_tertiary))
                                                    .child(format!(
                                                        "{} · {} · {}",
                                                        d.delivered_at,
                                                        rev_label,
                                                        format_bytes(d.size),
                                                    )),
                                            ),
                                    )
                                    .when_some(rel_del, |row_el, rel_path| {
                                        row_el.child(
                                            CreoButton::new(
                                                SharedString::from(format!(
                                                    "delivery-ledger-open-{i}"
                                                )),
                                                gfp_desktop_core::file_manager::reveal_label(),
                                            )
                                            .variant(CreoButtonVariant::Ghost)
                                            .size(CreoButtonSize::S)
                                            .on_click(cx.listener(move |this, _, _, _| {
                                                if let Some(pid) = pid_del.clone() {
                                                    this.runtime.send(
                                                        RuntimeCmd::RevealInFinder {
                                                            project_id: pid,
                                                            rel_path: rel_path.clone(),
                                                        },
                                                    );
                                                }
                                            })),
                                        )
                                    })
                            })),
                    ),
            )
    }

    fn render_cad_stage(
        &mut self,
        theme: &CreoTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.ensure_cad_frame(theme, window);
        let bundle = self.active_cad_bundle().cloned();
        let active_floor = self.active_cad_floor().cloned();
        let floor_names: Vec<String> = bundle
            .as_ref()
            .map(|b| b.floors.iter().map(|f| f.floor.clone()).collect())
            .unwrap_or_default();
        let active_floor_name = active_floor.as_ref().map(|f| f.floor.clone());
        let doc_path = bundle
            .as_ref()
            .map(|b| b.path.clone())
            .unwrap_or_else(|| "GFP/plan.gfp".to_string());
        let warning_count = bundle.as_ref().map(|b| b.warnings.len()).unwrap_or(0);
        let parse_error = bundle.as_ref().and_then(|b| b.parse_error.clone());
        let frame = self.cad_frame.clone();
        let bounds_cell = Rc::clone(&self.cad_viewport_bounds);
        let picked = self.cad_picked.clone();
        let picked_poly: Option<Vec<[f64; 2]>> = picked.as_ref().map(|p| p.polygon().to_vec());
        let overlay_cam = active_floor.as_ref().map(|f| self.effective_cad_camera(f));
        let overlay_origin = active_floor.as_ref().map(|f| {
            let list = f.list_for(self.cad_label_mode);
            [list.view_box[0], list.view_box[1]]
        });
        let highlight_color = to_hsla(theme.brand_primary);
        let highlight_fill = gpui::hsla(
            highlight_color.h,
            highlight_color.s,
            highlight_color.l,
            0.22,
        );
        let is_3d = self.cad_mode == CadViewMode::Orbit3d;
        let max_floor_3d = self.cad_3d_max_floor.clone();
        let canvas_bg = match (is_3d, self.cad_appearance) {
            (_, CanvasAppearance::Theme) => to_rgba(theme.surface_bg_base),
            (false, CanvasAppearance::Paper) => gpui::rgba(0xffffffff),
            (true, CanvasAppearance::Paper) => gpui::rgba(0xf2f5faff),
        };
        let active_pid = self.active_project_id.clone();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .bg(to_rgba(theme.surface_bg_base))
            // CAD Toolbar (アイコン主体・コンパクト)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(logical_px(10.0))
                    .py(logical_px(5.0))
                    .bg(to_rgba(theme.surface_bg_subtle))
                    .border_b_1()
                    .border_color(to_rgba(theme.surface_border_subtle))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(logical_px(6.0))
                            // [2D | 3D] セグメント
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .p(px(2.0))
                                    .rounded(px(6.0))
                                    .bg(to_rgba(theme.surface_bg_base))
                                    .border_1()
                                    .border_color(to_rgba(theme.surface_border_subtle))
                                    .child(
                                        cad_tool_chip("cad-mode-2d", "2D", !is_3d, theme)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if this.cad_mode != CadViewMode::Plan2d {
                                                    this.cad_mode = CadViewMode::Plan2d;
                                                    this.cad_3d_drag = None;
                                                    this.cad_frame_key = None;
                                                    this.cad_render_error = None;
                                                    cx.notify();
                                                }
                                            })),
                                    )
                                    .child(
                                        cad_tool_chip("cad-mode-3d", "3D", is_3d, theme).on_click(
                                            cx.listener(|this, _, _, cx| {
                                                if this.cad_mode != CadViewMode::Orbit3d {
                                                    this.cad_mode = CadViewMode::Orbit3d;
                                                    this.cad_drag = None;
                                                    this.cad_frame_key = None;
                                                    this.cad_render_error = None;
                                                    cx.notify();
                                                }
                                            }),
                                        ),
                                    ),
                            )
                            .when(!is_3d, |el| {
                                el.children(floor_names.iter().cloned().map(|fl| {
                                    let is_cur = active_floor_name.as_deref() == Some(fl.as_str());
                                    let fl_click = fl.clone();
                                    cad_tool_chip(
                                        SharedString::from(format!("cad-fl-{fl}")),
                                        fl,
                                        is_cur,
                                        theme,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.cad_floor = Some(fl_click.clone());
                                        this.cad_camera = None;
                                        this.cad_picked = None;
                                        this.cad_frame_key = None;
                                        cx.notify();
                                    }))
                                }))
                            })
                            .when(is_3d && !floor_names.is_empty(), |el| {
                                let all_active = max_floor_3d.is_none();
                                el.child(
                                    cad_tool_chip("cad-3d-fl-all", "全", all_active, theme)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.cad_3d_max_floor = None;
                                            this.cad_frame_key = None;
                                            cx.notify();
                                        })),
                                )
                                .children(floor_names.iter().map(|fl| {
                                    let is_cur = max_floor_3d.as_deref() == Some(fl.as_str());
                                    let fl_click = fl.clone();
                                    cad_tool_chip(
                                        SharedString::from(format!("cad-3d-fl-{fl}")),
                                        fl.clone(),
                                        is_cur,
                                        theme,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.cad_3d_max_floor = Some(fl_click.clone());
                                        this.cad_frame_key = None;
                                        cx.notify();
                                    }))
                                }))
                            })
                            .child(
                                div()
                                    .ml(logical_px(4.0))
                                    .text_size(logical_px(11.0))
                                    .text_color(to_rgba(theme.text_tertiary))
                                    .child(doc_path),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(logical_px(3.0))
                            .when(!is_3d, |el| {
                                let is_legend = self.cad_label_mode == RoomLabelMode::Legend;
                                el.child(
                                    cad_tool_chip("cad-label-mode", "#", is_legend, theme)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.cad_label_mode =
                                                this.cad_label_mode.toggle_modern();
                                            this.cad_camera = None;
                                            this.cad_frame_key = None;
                                            cx.notify();
                                        })),
                                )
                            })
                            .when(is_3d, |el| {
                                let time_text = format_hour_half(self.cad_3d_hour_half);
                                let lens_short = match self.cad_3d_lens {
                                    LensMm::Wide24 => "24",
                                    LensMm::Standard35 => "35",
                                    LensMm::Tele50 => "50",
                                };
                                el.children(Render3dStyle::ALL.into_iter().map(|style| {
                                    let active = self.cad_3d_style == style;
                                    let glyph = match style {
                                        Render3dStyle::WhiteModel => "◇",
                                        Render3dStyle::ArchitecturalPbr => "◆",
                                        Render3dStyle::PhotorealPersp => "✦",
                                    };
                                    cad_tool_chip(
                                        SharedString::from(format!(
                                            "cad-3d-style-{}",
                                            style.label()
                                        )),
                                        glyph,
                                        active,
                                        theme,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.cad_3d_style = style;
                                        let persp = style.default_perspective();
                                        this.cad_3d_perspective = persp;
                                        if let Some(cam) = this.cad_3d_camera.as_mut() {
                                            cam.perspective = persp;
                                        }
                                        this.cad_frame_key = None;
                                        cx.notify();
                                    }))
                                }))
                                .child(cad_tool_divider(theme))
                                .child(
                                    cad_tool_chip(
                                        "cad-3d-proj",
                                        if self.cad_3d_perspective {
                                            "⊿"
                                        } else {
                                            "⊞"
                                        },
                                        self.cad_3d_perspective,
                                        theme,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.cad_3d_perspective = !this.cad_3d_perspective;
                                        if let Some(cam) = this.cad_3d_camera.as_mut() {
                                            cam.perspective = this.cad_3d_perspective;
                                        }
                                        this.cad_frame_key = None;
                                        cx.notify();
                                    })),
                                )
                                .child(
                                    cad_tool_chip(
                                        "cad-3d-preset",
                                        match self.cad_3d_preset {
                                            CameraPreset::Birdseye => "◎",
                                            CameraPreset::EyeLevel => "◉",
                                        },
                                        self.cad_3d_preset == CameraPreset::EyeLevel,
                                        theme,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let next = match this.cad_3d_preset {
                                            CameraPreset::Birdseye => CameraPreset::EyeLevel,
                                            CameraPreset::EyeLevel => CameraPreset::Birdseye,
                                        };
                                        this.cad_3d_preset = next;
                                        if next == CameraPreset::EyeLevel {
                                            this.cad_3d_perspective = true;
                                        }
                                        this.cad_3d_camera = None;
                                        this.cad_frame_key = None;
                                        cx.notify();
                                    })),
                                )
                                .when(self.cad_3d_perspective, |el| {
                                    el.child(
                                        cad_tool_chip("cad-3d-lens", lens_short, false, theme)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let next = this.cad_3d_lens.next();
                                                this.cad_3d_lens = next;
                                                if let Some(cam) = this.cad_3d_camera.as_mut() {
                                                    *cam = cam.with_lens(next);
                                                }
                                                this.cad_frame_key = None;
                                                cx.notify();
                                            })),
                                    )
                                })
                                .child(cad_tool_divider(theme))
                                .child(
                                    cad_tool_chip(
                                        "cad-3d-season",
                                        self.cad_3d_season.label(),
                                        false,
                                        theme,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.cad_3d_season = this.cad_3d_season.next();
                                        this.cad_frame_key = None;
                                        cx.notify();
                                    })),
                                )
                                .child(
                                    cad_tool_chip("cad-3d-time-prev", "◀", false, theme).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.cad_3d_hour_half = (this.cad_3d_hour_half
                                                + SOLAR_HOUR_HALF_COUNT
                                                - 1)
                                                % SOLAR_HOUR_HALF_COUNT;
                                            this.cad_frame_key = None;
                                            cx.notify();
                                        }),
                                    ),
                                )
                                .child(
                                    cad_tool_chip("cad-3d-time-now", time_text, false, theme)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.cad_3d_hour_half = 24;
                                            this.cad_frame_key = None;
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    cad_tool_chip("cad-3d-time-next", "▶", false, theme).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.cad_3d_hour_half = (this.cad_3d_hour_half + 1)
                                                % SOLAR_HOUR_HALF_COUNT;
                                            this.cad_frame_key = None;
                                            cx.notify();
                                        }),
                                    ),
                                )
                                .when(bundle.as_ref().is_some_and(|b| b.site.is_some()), |el| {
                                    el.child(
                                        cad_tool_chip(
                                            "cad-3d-site",
                                            "⌂",
                                            self.cad_3d_show_site,
                                            theme,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.cad_3d_show_site = !this.cad_3d_show_site;
                                            this.cad_frame_key = None;
                                            cx.notify();
                                        })),
                                    )
                                })
                            })
                            .when(
                                !is_3d || self.cad_3d_style != Render3dStyle::PhotorealPersp,
                                |el| {
                                    el.child(
                                        cad_tool_chip(
                                            "cad-appearance",
                                            "▭",
                                            self.cad_appearance == CanvasAppearance::Paper,
                                            theme,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.cad_appearance = match this.cad_appearance {
                                                CanvasAppearance::Theme => CanvasAppearance::Paper,
                                                CanvasAppearance::Paper => CanvasAppearance::Theme,
                                            };
                                            this.cad_frame_key = None;
                                            cx.notify();
                                        })),
                                    )
                                },
                            )
                            .child(cad_tool_divider(theme))
                            .child(cad_tool_chip("cad-zoom-out", "−", false, theme).on_click(
                                cx.listener(|this, _, _, cx| {
                                    if this.cad_mode == CadViewMode::Orbit3d {
                                        if let Some(cam) = this.cad_3d_camera {
                                            this.cad_3d_camera = Some(cam.zoom(0.8));
                                            cx.notify();
                                        }
                                        return;
                                    }
                                    if let Some(fl) = this.active_cad_floor().cloned() {
                                        let vp = this.viewport_px();
                                        let cam = this.effective_cad_camera(&fl);
                                        this.cad_camera = Some(cam.zoom_at(
                                            0.8,
                                            [vp[0] / 2.0, vp[1] / 2.0],
                                            vp,
                                            MIN_CAD_SCALE,
                                            MAX_CAD_SCALE,
                                        ));
                                        cx.notify();
                                    }
                                }),
                            ))
                            .child(cad_tool_chip("cad-fit", "⤢", false, theme).on_click(
                                cx.listener(|this, _, _, cx| {
                                    if this.cad_mode == CadViewMode::Orbit3d {
                                        this.cad_3d_camera = None;
                                    } else {
                                        this.cad_camera = None;
                                    }
                                    cx.notify();
                                }),
                            ))
                            .child(cad_tool_chip("cad-zoom-in", "+", false, theme).on_click(
                                cx.listener(|this, _, _, cx| {
                                    if this.cad_mode == CadViewMode::Orbit3d {
                                        if let Some(cam) = this.cad_3d_camera {
                                            this.cad_3d_camera = Some(cam.zoom(1.25));
                                            cx.notify();
                                        }
                                        return;
                                    }
                                    if let Some(fl) = this.active_cad_floor().cloned() {
                                        let vp = this.viewport_px();
                                        let cam = this.effective_cad_camera(&fl);
                                        this.cad_camera = Some(cam.zoom_at(
                                            1.25,
                                            [vp[0] / 2.0, vp[1] / 2.0],
                                            vp,
                                            MIN_CAD_SCALE,
                                            MAX_CAD_SCALE,
                                        ));
                                        cx.notify();
                                    }
                                }),
                            ))
                            .child(cad_tool_chip("cad-reload", "↻", false, theme).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(pid) = active_pid.clone() {
                                        this.runtime
                                            .send(RuntimeCmd::ReloadCad { project_id: pid });
                                        cx.notify();
                                    }
                                }),
                            ))
                            .child(
                                cad_tool_chip("cad-rpeek-toggle", "◫", self.cad_rpeek_open, theme)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.cad_rpeek_open = !this.cad_rpeek_open;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            // Error banner if any
            .when_some(
                parse_error.clone().or_else(|| self.cad_render_error.clone()),
                |el, err| {
                    el.child(
                        div()
                            .px(logical_px(12.0))
                            .py(logical_px(6.0))
                            .bg(to_rgba(theme.semantic_error_subtle))
                            .text_size(logical_px(12.0))
                            .text_color(to_rgba(theme.semantic_error_text))
                            .child(err),
                    )
                },
            )
            // 2-Layer Viewport + CAD Right Peek (RPeek)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .min_w(px(0.0))
                    .child(
                        div()
                            .id("cad-wgpu-viewport")
                            .relative()
                            .flex_1()
                            .min_h(px(0.0))
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .bg(canvas_bg)
                            .cursor_grab()
                    .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                        let dy = match ev.delta {
                            ScrollDelta::Lines(d) => d.y * 24.0,
                            ScrollDelta::Pixels(d) => f32::from(d.y),
                        };
                        if dy.abs() < 1e-3 {
                            return;
                        }
                        let factor = (dy * 0.0025).exp().clamp(0.5, 2.0);
                        if this.cad_mode == CadViewMode::Orbit3d {
                            if let Some(cam) = this.cad_3d_camera {
                                this.cad_3d_camera = Some(cam.zoom(factor));
                                cx.notify();
                            }
                            return;
                        }
                        let Some(fl) = this.active_cad_floor().cloned() else {
                            return;
                        };
                        let b = this.cad_viewport_bounds.get();
                        let vp = this.viewport_px();
                        let cursor = [
                            f32::from(ev.position.x - b.origin.x),
                            f32::from(ev.position.y - b.origin.y),
                        ];
                        let cam = this.effective_cad_camera(&fl);
                        this.cad_camera = Some(cam.zoom_at(
                            factor,
                            cursor,
                            vp,
                            MIN_CAD_SCALE,
                            MAX_CAD_SCALE,
                        ));
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, _, _| {
                            if this.cad_mode == CadViewMode::Orbit3d {
                                if let Some(cam) = this.cad_3d_camera {
                                    this.cad_3d_drag =
                                        Some((ev.position, cam, ev.modifiers.shift));
                                }
                                return;
                            }
                            if let Some(fl) = this.active_cad_floor().cloned() {
                                let cam = this.effective_cad_camera(&fl);
                                this.cad_drag = Some((ev.position, cam, false));
                            }
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, ev: &MouseDownEvent, _, _| {
                            if this.cad_mode == CadViewMode::Orbit3d
                                && let Some(cam) = this.cad_3d_camera
                            {
                                this.cad_3d_drag = Some((ev.position, cam, true));
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                        if this.cad_mode == CadViewMode::Orbit3d {
                            let Some((start_pos, start_cam, is_pan)) = this.cad_3d_drag else {
                                return;
                            };
                            if !matches!(
                                ev.pressed_button,
                                Some(MouseButton::Left | MouseButton::Right)
                            ) {
                                this.cad_3d_drag = None;
                                return;
                            }
                            let dx = f32::from(ev.position.x - start_pos.x);
                            let dy = f32::from(ev.position.y - start_pos.y);
                            let vp = this.viewport_px();
                            this.cad_3d_camera = Some(if is_pan {
                                start_cam.pan(dx, dy, vp[1])
                            } else {
                                start_cam.orbit(dx * 0.007, dy * 0.007)
                            });
                            cx.notify();
                            return;
                        }
                        let Some((start_pos, start_cam, mut dragged)) = this.cad_drag else {
                            return;
                        };
                        if !ev.dragging() {
                            this.cad_drag = None;
                            return;
                        }
                        let dx = f32::from(ev.position.x - start_pos.x);
                        let dy = f32::from(ev.position.y - start_pos.y);
                        if !dragged && dx.hypot(dy) > DRAG_SLOP_PX {
                            dragged = true;
                        }
                        if dragged {
                            this.cad_drag = Some((start_pos, start_cam, true));
                            this.cad_camera = Some(start_cam.pan_px([dx, dy]));
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Right,
                        cx.listener(|this, _, _, _| {
                            this.cad_3d_drag = None;
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseUpEvent, _, cx| {
                            if this.cad_mode == CadViewMode::Orbit3d {
                                this.cad_3d_drag = None;
                                return;
                            }
                            let Some((_, _, dragged)) = this.cad_drag.take() else {
                                return;
                            };
                            if dragged {
                                return;
                            }
                            let Some(fl) = this.active_cad_floor().cloned() else {
                                return;
                            };
                            let b = this.cad_viewport_bounds.get();
                            let vp = this.viewport_px();
                            let cam = this.effective_cad_camera(&fl);
                            let local = [
                                f32::from(ev.position.x - b.origin.x),
                                f32::from(ev.position.y - b.origin.y),
                            ];
                            let rel_mm = cam.from_px(local, vp);
                            let list = fl.list_for(this.cad_label_mode);
                            let world = [
                                rel_mm[0] as f64 + list.view_box[0],
                                rel_mm[1] as f64 + list.view_box[1],
                            ];
                            this.cad_picked = hit_test(&fl.geometry, world);
                            cx.notify();
                        }),
                    )
                    .when_some(frame, |el, frame_img| {
                        el.child(
                            img(frame_img)
                                .size_full()
                                .object_fit(ObjectFit::Fill),
                        )
                    })
                    .when(is_3d, |el| {
                        let site_ref = bundle.as_ref().and_then(|b| b.site.as_deref());
                        let (solar_loc, solar_pos) = self.current_solar_position(site_ref);
                        let yaw = self
                            .cad_3d_camera
                            .map(|c| c.yaw)
                            .unwrap_or(-std::f32::consts::FRAC_PI_2);
                        let north_rad = solar_loc.north_deg.to_radians() + yaw;
                        let sun_rad = solar_pos.scene_azimuth_deg.to_radians() + yaw;
                        let sun_elev_cos = solar_pos
                            .elevation_deg
                            .clamp(0.0, 90.0)
                            .to_radians()
                            .cos();
                        let above_horizon = solar_pos.above_horizon;

                        // コンパス半径（58px ボックスの中心 = 29px）
                        let size = 58.0_f32;
                        let half = size * 0.5;
                        let n_label_r = 20.5_f32;
                        let nx = half + north_rad.cos() * n_label_r;
                        let ny = half + north_rad.sin() * n_label_r;
                        let sun_r = if above_horizon {
                            (22.0 * sun_elev_cos).clamp(4.0, 22.0)
                        } else {
                            22.5
                        };
                        let sx = half + sun_rad.cos() * sun_r;
                        let sy = half + sun_rad.sin() * sun_r;

                        let north_color = gpui::rgba(0xE85349FF);
                        let south_color = to_rgba(theme.text_tertiary);
                        let ring_color = to_rgba(theme.surface_border_subtle);
                        let bg_color = to_hsla(theme.surface_bg_subtle).opacity(0.82);

                        let target_yaw = -std::f32::consts::FRAC_PI_2 - solar_loc.north_deg.to_radians();

                        el.child(
                            div()
                                .id("cad-3d-compass")
                                .absolute()
                                .top(logical_px(12.0))
                                .right(logical_px(12.0))
                                .w(logical_px(size))
                                .h(logical_px(size))
                                .rounded(logical_px(half))
                                .bg(bg_color)
                                .border_1()
                                .border_color(ring_color)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_mouse_down(MouseButton::Right, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(cam) = this.cad_3d_camera.as_mut() {
                                        cam.yaw = target_yaw;
                                        this.cad_frame_key = None;
                                        cx.notify();
                                    }
                                }))
                                .child(
                                    canvas(
                                        move |_, _, _| {},
                                        move |bounds, _, window, _| {
                                            let cx_px = bounds.origin.x + bounds.size.width * 0.5;
                                            let cy_px = bounds.origin.y + bounds.size.height * 0.5;
                                            let c = point(cx_px, cy_px);
                                            let dir = [north_rad.cos(), north_rad.sin()];
                                            let perp = [-dir[1], dir[0]];
                                            let tip_n = point(
                                                cx_px + px(dir[0] * 13.0),
                                                cy_px + px(dir[1] * 13.0),
                                            );
                                            let tip_s = point(
                                                cx_px - px(dir[0] * 12.0),
                                                cy_px - px(dir[1] * 12.0),
                                            );
                                            let side_l = point(
                                                cx_px + px(perp[0] * 3.2),
                                                cy_px + px(perp[1] * 3.2),
                                            );
                                            let side_r = point(
                                                cx_px - px(perp[0] * 3.2),
                                                cy_px - px(perp[1] * 3.2),
                                            );

                                            // 北針（赤三角）
                                            let mut nb = PathBuilder::fill();
                                            nb.move_to(tip_n);
                                            nb.line_to(side_l);
                                            nb.line_to(side_r);
                                            nb.close();
                                            if let Ok(path) = nb.build() {
                                                window.paint_path(path, north_color);
                                            }
                                            // 南針（控えめ三角）
                                            let mut sb = PathBuilder::fill();
                                            sb.move_to(tip_s);
                                            sb.line_to(side_l);
                                            sb.line_to(side_r);
                                            sb.close();
                                            if let Ok(path) = sb.build() {
                                                window.paint_path(path, south_color);
                                            }
                                            // 太陽方向ライン（中心 → 太陽点）
                                            let sun_pt = point(
                                                cx_px + px(sun_rad.cos() * sun_r),
                                                cy_px + px(sun_rad.sin() * sun_r),
                                            );
                                            let mut lb = PathBuilder::stroke(px(1.0));
                                            lb.move_to(c);
                                            lb.line_to(sun_pt);
                                            if let Ok(path) = lb.build() {
                                                let line_col = if above_horizon {
                                                    gpui::rgba(0xF5B94288)
                                                } else {
                                                    gpui::rgba(0x7EA4E866)
                                                };
                                                window.paint_path(path, line_col);
                                            }
                                        },
                                    )
                                    .absolute()
                                    .inset_0()
                                    .size_full(),
                                )
                                // N 文字バッジ
                                .child(
                                    div()
                                        .absolute()
                                        .left(logical_px(nx - 5.0))
                                        .top(logical_px(ny - 6.0))
                                        .w(logical_px(10.0))
                                        .h(logical_px(12.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(logical_px(9.0))
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(north_color)
                                        .child("N"),
                                )
                                // 太陽ドット（昼・夕は琥珀発光、地平線下は月色リング）
                                .child(
                                    div()
                                        .absolute()
                                        .left(logical_px(sx - 3.5))
                                        .top(logical_px(sy - 3.5))
                                        .w(logical_px(7.0))
                                        .h(logical_px(7.0))
                                        .rounded(logical_px(3.5))
                                        .when(above_horizon, |d| {
                                            d.bg(gpui::rgba(0xF5B942FF))
                                                .border_1()
                                                .border_color(gpui::rgba(0xFFF3C4CC))
                                        })
                                        .when(!above_horizon, |d| {
                                            d.bg(gpui::rgba(0x1E2A48CC))
                                                .border_1()
                                                .border_color(gpui::rgba(0x8BB2F0DD))
                                        }),
                                ),
                        )
                    })
                    .when(active_floor.is_none() && parse_error.is_none(), |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size_full()
                                .text_size(logical_px(13.0))
                                .text_color(to_rgba(theme.text_tertiary))
                                .child("図面文書（GFP/plan.gfp）はまだありません。右のチャットから Agent に作図を頼めます。"),
                        )
                    })
                    .child(
                        canvas(
                            move |bounds, window, _cx| {
                                let prev = bounds_cell.get();
                                if prev != bounds {
                                    bounds_cell.set(bounds);
                                    window.refresh();
                                }
                            },
                            move |bounds, _, window, _cx| {
                                if is_3d {
                                    return;
                                }
                                let (Some(poly), Some(cam), Some(origin)) =
                                    (&picked_poly, overlay_cam, overlay_origin)
                                else {
                                    return;
                                };
                                if poly.len() < 3 {
                                    return;
                                }
                                let vp = [
                                    f32::from(bounds.size.width).max(1.0),
                                    f32::from(bounds.size.height).max(1.0),
                                ];
                                let pts: Vec<Point<Pixels>> = poly
                                    .iter()
                                    .map(|[x, y]| {
                                        let p = cam.to_px(
                                            [(*x - origin[0]) as f32, (*y - origin[1]) as f32],
                                            vp,
                                        );
                                        point(bounds.origin.x + px(p[0]), bounds.origin.y + px(p[1]))
                                    })
                                    .collect();
                                let mut fill_builder = PathBuilder::fill();
                                fill_builder.move_to(pts[0]);
                                for p in &pts[1..] {
                                    fill_builder.line_to(*p);
                                }
                                fill_builder.close();
                                if let Ok(path) = fill_builder.build() {
                                    window.paint_path(path, highlight_fill);
                                }
                                let mut stroke_builder = PathBuilder::stroke(px(2.0));
                                stroke_builder.move_to(pts[0]);
                                for p in &pts[1..] {
                                    stroke_builder.line_to(*p);
                                }
                                stroke_builder.close();
                                if let Ok(path) = stroke_builder.build() {
                                    window.paint_path(path, highlight_color);
                                }
                            },
                        )
                        .absolute()
                        .inset_0()
                        .size_full(),
                    ),
                    )
                    .when(self.cad_rpeek_open, |el| {
                        el.child(self.render_vertical_splitter(
                            "splitter-cad-rpeek",
                            ResizeTarget::CadRpeek,
                            theme,
                            cx,
                        ))
                        .child(self.render_cad_rpeek(
                            theme,
                            active_floor.as_ref(),
                            bundle.as_ref(),
                            cx,
                        ))
                    }),
            )
            // Embedded LNX / LPD8 Rack dock（トグルで開閉）
            .when(self.rack_open, |el| {
                el.child(
                    div()
                        .h(logical_px(276.0))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .border_t_1()
                        .border_color(to_rgba(theme.surface_border_subtle))
                        .bg(to_rgba(theme.surface_bg_subtle))
                        .child(self.rack_host.clone()),
                )
            })
            // Bottom HUD bar
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(logical_px(12.0))
                    .py(logical_px(6.0))
                    .bg(to_rgba(theme.surface_bg_subtle))
                    .border_t_1()
                    .border_color(to_rgba(theme.surface_border_subtle))
                    .child(
                        div()
                            .text_size(logical_px(12.0))
                            .text_color(to_rgba(theme.text_secondary))
                            .child(match &picked {
                                Some(p) => format!("選択中: {}", p.summary_label()),
                                None if is_3d => {
                                    let site_ref = bundle.as_ref().and_then(|b| b.site.as_deref());
                                    let (solar_loc, solar_pos) =
                                        self.current_solar_position(site_ref);
                                    let loc_label = match site_ref.and_then(|s| s.location.as_ref())
                                    {
                                        Some(l) => l
                                            .name
                                            .as_deref()
                                            .map(str::trim)
                                            .filter(|n| !n.is_empty())
                                            .map(str::to_string)
                                            .unwrap_or_else(|| {
                                                format!(
                                                    "{:.2}°,{:.2}°",
                                                    solar_loc.lat_deg, solar_loc.lon_deg
                                                )
                                            }),
                                        None => "東京(既定)".to_string(),
                                    };
                                    let elev_label = if solar_pos.above_horizon {
                                        format!("高度 {:.1}°", solar_pos.elevation_deg)
                                    } else if self.cad_3d_hour_half < 24 {
                                        format!("高度 {:.1}° (日出前)", solar_pos.elevation_deg)
                                    } else {
                                        format!("高度 {:.1}° (日没後)", solar_pos.elevation_deg)
                                    };
                                    format!(
                                        "3D {}（{} · {} {} {} · 方位 {:.0}° {} · 左ドラッグ: 回転 · Shift/右ドラッグ: 移動 · ホイール: 拡縮）",
                                        self.cad_3d_style.label(),
                                        if self.cad_3d_perspective {
                                            format!("透視 {}", self.cad_3d_lens.label())
                                        } else {
                                            "平行".to_string()
                                        },
                                        loc_label,
                                        self.cad_3d_season.label(),
                                        format_hour_half(self.cad_3d_hour_half),
                                        solar_pos.true_azimuth_deg,
                                        elev_label
                                    )
                                }
                                None => match &active_floor {
                                    Some(fl) => format!(
                                        "部屋 {} · 壁 {} · 開口 {} · 注意 {} 件（ドラッグ移動 / ホイール拡縮 / クリック選択）",
                                        fl.geometry.rooms.len(),
                                        fl.geometry.walls.len(),
                                        fl.geometry.openings.len(),
                                        warning_count
                                    ),
                                    None => "CAD ビューポート待機中".to_string(),
                                },
                            }),
                    )
                    .when(picked.is_some(), |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(logical_px(6.0))
                                .child(
                                    CreoButton::new("cad-ask-chat", "チャットで頼む")
                                        .variant(CreoButtonVariant::Primary)
                                        .size(CreoButtonSize::S)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.insert_mention_into_composer(window, cx);
                                        })),
                                )
                                .child(
                                    CreoButton::new("cad-clear-pick", "解除")
                                        .variant(CreoButtonVariant::Ghost)
                                        .size(CreoButtonSize::S)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.cad_picked = None;
                                            cx.notify();
                                        })),
                                ),
                        )
                    }),
            )
    }

    fn render_cad_rpeek(
        &self,
        theme: &CreoTheme,
        active_floor: Option<&CadFloorScene>,
        bundle: Option<&CadDocumentBundle>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let warnings: Vec<String> = bundle.map(|b| b.warnings.clone()).unwrap_or_default();
        let (room_rows, floor_total_m2) = active_floor
            .map(|fl| room_summary_rows(&fl.geometry))
            .unwrap_or_default();
        let floor_label = active_floor
            .map(|fl| fl.floor.clone())
            .unwrap_or_else(|| "-".to_string());
        let picked = self.cad_picked.clone();
        let tab = self.cad_rpeek_tab;

        let opening_count = active_floor.map(|f| f.geometry.openings.len()).unwrap_or(0);
        let wall_count = active_floor.map(|f| f.geometry.walls.len()).unwrap_or(0);

        div()
            .flex()
            .flex_col()
            .w(logical_px(self.cad_rpeek_width))
            .flex_shrink_0()
            .h_full()
            .bg(to_rgba(theme.surface_bg_subtle))
            // Header + flat text tabs
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(logical_px(10.0))
                    .px(logical_px(12.0))
                    .py(logical_px(7.0))
                    .border_b_1()
                    .border_color(to_rgba(theme.surface_border_subtle))
                    .children(CadPeekTab::ALL.into_iter().map(|t| {
                        let active = tab == t;
                        let label = match t {
                            CadPeekTab::Rooms => format!("{} {}", t.label(), room_rows.len()),
                            CadPeekTab::Elements => {
                                format!("{} {}", t.label(), opening_count + wall_count)
                            }
                            CadPeekTab::Materials => {
                                if self.cad_materials_dirty {
                                    format!("{}*", t.label())
                                } else {
                                    t.label().to_string()
                                }
                            }
                            CadPeekTab::Warnings => format!("{} {}", t.label(), warnings.len()),
                        };
                        div()
                            .id(SharedString::from(format!("cad-rpeek-tab-{}", t.label())))
                            .cursor_pointer()
                            .text_size(logical_px(11.5))
                            .font_weight(if active {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(if active {
                                to_rgba(theme.text_primary)
                            } else {
                                to_rgba(theme.text_tertiary)
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.cad_rpeek_tab = t;
                                cx.notify();
                            }))
                            .child(label)
                    })),
            )
            // Body (card-free flat list)
            .child(
                div()
                    .id("cad-rpeek-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .py(logical_px(4.0))
                    .when(tab == CadPeekTab::Rooms, |el| {
                        if room_rows.is_empty() {
                            el.child(
                                div()
                                    .px(logical_px(12.0))
                                    .py(logical_px(8.0))
                                    .text_size(logical_px(12.0))
                                    .text_color(to_rgba(theme.text_tertiary))
                                    .child("部屋データがありません"),
                            )
                        } else {
                            el.children(room_rows.iter().cloned().map(|row| {
                                let selected = matches!(
                                    &picked,
                                    Some(PickedElement::Room { name, polygon })
                                        if *name == row.name && *polygon == row.polygon
                                );
                                let row_name = row.name.clone();
                                let row_poly = row.polygon.clone();
                                div()
                                    .id(SharedString::from(format!(
                                        "cad-rpeek-room-{}",
                                        row.number
                                    )))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(logical_px(6.0))
                                    .px(logical_px(12.0))
                                    .py(logical_px(5.0))
                                    .when(selected, |el| el.bg(to_rgba(theme.brand_primary_subtle)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.cad_picked = Some(PickedElement::Room {
                                            name: row_name.clone(),
                                            polygon: row_poly.clone(),
                                        });
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(logical_px(6.0))
                                            .min_w(px(0.0))
                                            .child(
                                                div()
                                                    .w(logical_px(14.0))
                                                    .flex_shrink_0()
                                                    .text_size(logical_px(10.5))
                                                    .text_color(to_rgba(theme.text_tertiary))
                                                    .child(row.number.to_string()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(logical_px(12.0))
                                                    .font_weight(if selected {
                                                        gpui::FontWeight::SEMIBOLD
                                                    } else {
                                                        gpui::FontWeight::NORMAL
                                                    })
                                                    .text_color(if row.counted {
                                                        to_rgba(theme.text_primary)
                                                    } else {
                                                        to_rgba(theme.text_secondary)
                                                    })
                                                    .child(row.name),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(logical_px(11.0))
                                            .text_color(to_rgba(theme.text_secondary))
                                            .child(format!("{:.2} ㎡", row.area_m2)),
                                    )
                            }))
                        }
                    })
                    .when(tab == CadPeekTab::Elements, |el| {
                        let Some(fl) = active_floor else {
                            return el.child(
                                div()
                                    .px(logical_px(12.0))
                                    .py(logical_px(8.0))
                                    .text_size(logical_px(12.0))
                                    .text_color(to_rgba(theme.text_tertiary))
                                    .child("部材データがありません"),
                            );
                        };
                        let openings: Vec<_> = fl.geometry.openings.clone();
                        let walls: Vec<_> = fl.geometry.walls.clone();
                        if openings.is_empty() && walls.is_empty() {
                            return el.child(
                                div()
                                    .px(logical_px(12.0))
                                    .py(logical_px(8.0))
                                    .text_size(logical_px(12.0))
                                    .text_color(to_rgba(theme.text_tertiary))
                                    .child("部材データがありません"),
                            );
                        }
                        el.when(!openings.is_empty(), |el| {
                            el.child(
                                div()
                                    .px(logical_px(12.0))
                                    .pt(logical_px(4.0))
                                    .pb(logical_px(2.0))
                                    .text_size(logical_px(10.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(to_rgba(theme.text_tertiary))
                                    .child(format!("開口 ({})", openings.len())),
                            )
                            .children(
                                openings.into_iter().enumerate().map(|(i, o)| {
                                    let selected = matches!(
                                        &picked,
                                        Some(PickedElement::Opening { name, polygon, .. })
                                            if *name == o.name && polygon.as_slice() == o.polygon
                                    );
                                    let pick_val = PickedElement::Opening {
                                        name: o.name.clone(),
                                        kind: o.kind.to_string(),
                                        wall: o.wall.clone(),
                                        width_mm: o.width_mm,
                                        polygon: o.polygon.to_vec(),
                                    };
                                    div()
                                        .id(SharedString::from(format!("cad-rpeek-op-{i}")))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .px(logical_px(12.0))
                                        .py(logical_px(4.0))
                                        .when(selected, |el| {
                                            el.bg(to_rgba(theme.brand_primary_subtle))
                                        })
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.cad_picked = Some(pick_val.clone());
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .text_size(logical_px(12.0))
                                                .text_color(to_rgba(theme.text_primary))
                                                .child(format!("{} ({})", o.name, o.kind)),
                                        )
                                        .child(
                                            div()
                                                .text_size(logical_px(11.0))
                                                .text_color(to_rgba(theme.text_secondary))
                                                .child(format!("{:.0} mm", o.width_mm)),
                                        )
                                }),
                            )
                        })
                        .when(!walls.is_empty(), |el| {
                            el.child(
                                div()
                                    .px(logical_px(12.0))
                                    .pt(logical_px(8.0))
                                    .pb(logical_px(2.0))
                                    .text_size(logical_px(10.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(to_rgba(theme.text_tertiary))
                                    .child(format!("壁 ({})", walls.len())),
                            )
                            .children(
                                walls.into_iter().enumerate().map(|(i, w)| {
                                    let selected = matches!(
                                        &picked,
                                        Some(PickedElement::Wall { name, polygon, .. })
                                            if *name == w.name && polygon.as_slice() == w.polygon
                                    );
                                    let pick_val = PickedElement::Wall {
                                        name: w.name.clone(),
                                        kind: w.kind.to_string(),
                                        thickness_mm: w.thickness_mm,
                                        from: w.from.clone(),
                                        to: w.to.clone(),
                                        polygon: w.polygon.to_vec(),
                                    };
                                    div()
                                        .id(SharedString::from(format!("cad-rpeek-wall-{i}")))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .px(logical_px(12.0))
                                        .py(logical_px(4.0))
                                        .when(selected, |el| {
                                            el.bg(to_rgba(theme.brand_primary_subtle))
                                        })
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.cad_picked = Some(pick_val.clone());
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .text_size(logical_px(12.0))
                                                .text_color(to_rgba(theme.text_primary))
                                                .child(w.name),
                                        )
                                        .child(
                                            div()
                                                .text_size(logical_px(11.0))
                                                .text_color(to_rgba(theme.text_secondary))
                                                .child(format!("t={:.0}", w.thickness_mm)),
                                        )
                                }),
                            )
                        })
                    })
                    .when(tab == CadPeekTab::Materials, |el| {
                        let slot = self.cad_material_slot;
                        let cur = self.cad_materials.get(slot);
                        let swatch_rgb = cur.to_srgb();
                        let swatch_rgba = gpui::Rgba {
                            r: swatch_rgb[0],
                            g: swatch_rgb[1],
                            b: swatch_rgb[2],
                            a: 1.0,
                        };
                        let rows: [(&str, u8, f32, String); 7] = [
                            ("K1 色相", 0, cur.hue / 360.0, format!("{:.0}°", cur.hue)),
                            (
                                "K2 彩度",
                                1,
                                (cur.saturation / 0.72).clamp(0.0, 1.0),
                                format!("{:.0}%", cur.saturation * 100.0),
                            ),
                            (
                                "K3 明度",
                                2,
                                ((cur.lightness - 0.12) / 0.84).clamp(0.0, 1.0),
                                format!("{:.0}%", cur.lightness * 100.0),
                            ),
                            (
                                "K4 粗さ",
                                3,
                                ((cur.roughness - 0.14) / 0.82).clamp(0.0, 1.0),
                                format!("{:.2}", cur.roughness),
                            ),
                            (
                                "K5 凹凸",
                                4,
                                cur.grain,
                                format!("{:.0}%", cur.grain * 100.0),
                            ),
                            (
                                "K6 粒度",
                                5,
                                ((cur.scale - 0.35) / 2.15).clamp(0.0, 1.0),
                                format!("{:.2}x", cur.scale),
                            ),
                            (
                                "K7 金属",
                                6,
                                (cur.metallic / 0.88).clamp(0.0, 1.0),
                                format!("{:.0}%", cur.metallic * 100.0),
                            ),
                        ];

                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(logical_px(8.0))
                                .px(logical_px(10.0))
                                .py(logical_px(6.0))
                                // 部位切替（P1–P4）
                                .child(div().flex().items_center().gap(logical_px(4.0)).children(
                                    MaterialSlot::ALL.into_iter().map(|s| {
                                        cad_tool_chip(
                                            SharedString::from(format!("mat-slot-{}", s.id())),
                                            s.label(),
                                            slot == s,
                                            theme,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.cad_material_slot = s;
                                                this.sync_editor_host(cx);
                                                cx.notify();
                                            }),
                                        )
                                    }),
                                ))
                                // プレビュー色＋仕上げ切替（K8）
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(logical_px(6.0))
                                        .child(
                                            div()
                                                .w(logical_px(18.0))
                                                .h(logical_px(18.0))
                                                .flex_shrink_0()
                                                .rounded(px(4.0))
                                                .bg(swatch_rgba)
                                                .border_1()
                                                .border_color(to_rgba(theme.surface_border_subtle)),
                                        )
                                        .child(
                                            div().flex().flex_wrap().gap(logical_px(3.0)).children(
                                                SurfaceFinish::ALL.into_iter().map(|f| {
                                                    let short = match f {
                                                        SurfaceFinish::Stucco => "左官",
                                                        SurfaceFinish::Concrete => "RC",
                                                        SurfaceFinish::GalvaRib => "ガルバ",
                                                        SurfaceFinish::SidingTile => "目地",
                                                    };
                                                    cad_tool_chip(
                                                        SharedString::from(format!(
                                                            "mat-fin-{}",
                                                            f.id()
                                                        )),
                                                        short,
                                                        cur.finish == f,
                                                        theme,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.cad_materials
                                                            .get_mut(this.cad_material_slot)
                                                            .finish = f;
                                                        this.cad_materials_dirty = true;
                                                        this.cad_frame_key = None;
                                                        this.sync_editor_host(cx);
                                                        cx.notify();
                                                    }))
                                                }),
                                            ),
                                        ),
                                )
                                // K1–K7 パラメータ（LPD8 連動バー＋クリック微調整）
                                .children(rows.into_iter().map(|(label, idx, norm, val)| {
                                    let down = (norm - 0.08).clamp(0.0, 1.0);
                                    let up = (norm + 0.08).clamp(0.0, 1.0);
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(logical_px(6.0))
                                        .child(
                                            div()
                                                .w(logical_px(50.0))
                                                .flex_shrink_0()
                                                .text_size(logical_px(11.0))
                                                .text_color(to_rgba(theme.text_secondary))
                                                .child(label),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(logical_px(4.0))
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .child(
                                                    cad_tool_chip(
                                                        SharedString::from(format!(
                                                            "mat-dec-{idx}"
                                                        )),
                                                        "−",
                                                        false,
                                                        theme,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.cad_materials
                                                            .get_mut(this.cad_material_slot)
                                                            .apply_knob(idx, down);
                                                        this.cad_materials_dirty = true;
                                                        this.cad_frame_key = None;
                                                        this.sync_editor_host(cx);
                                                        cx.notify();
                                                    })),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .h(logical_px(4.0))
                                                        .rounded(px(2.0))
                                                        .bg(to_rgba(theme.surface_bg_base))
                                                        .child(
                                                            div()
                                                                .h_full()
                                                                .w(gpui::relative(norm))
                                                                .rounded(px(2.0))
                                                                .bg(to_rgba(theme.brand_primary)),
                                                        ),
                                                )
                                                .child(
                                                    cad_tool_chip(
                                                        SharedString::from(format!(
                                                            "mat-inc-{idx}"
                                                        )),
                                                        "+",
                                                        false,
                                                        theme,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.cad_materials
                                                            .get_mut(this.cad_material_slot)
                                                            .apply_knob(idx, up);
                                                        this.cad_materials_dirty = true;
                                                        this.cad_frame_key = None;
                                                        this.sync_editor_host(cx);
                                                        cx.notify();
                                                    })),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .w(logical_px(34.0))
                                                .flex_shrink_0()
                                                .text_size(logical_px(10.5))
                                                .text_color(to_rgba(theme.text_tertiary))
                                                .child(val),
                                        )
                                }))
                                // プリセット（P5/P6 相当）
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap(logical_px(4.0))
                                        .pt(logical_px(4.0))
                                        .border_t_1()
                                        .border_color(to_rgba(theme.surface_border_subtle))
                                        .children(
                                            MaterialParams::exterior_presets()
                                                .iter()
                                                .enumerate()
                                                .map(|(pi, (name, preset))| {
                                                    let p = *preset;
                                                    cad_tool_chip(
                                                        SharedString::from(format!(
                                                            "mat-preset-{pi}"
                                                        )),
                                                        *name,
                                                        false,
                                                        theme,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        *this
                                                            .cad_materials
                                                            .get_mut(this.cad_material_slot) = p;
                                                        this.cad_material_preset_idx = pi;
                                                        this.cad_materials_dirty = true;
                                                        this.cad_frame_key = None;
                                                        this.sync_editor_host(cx);
                                                        cx.notify();
                                                    }))
                                                }),
                                        ),
                                )
                                // リセット・保存（P7/P8 相当）
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .pt(logical_px(4.0))
                                        .child(
                                            cad_tool_chip("mat-reset", "リセット", false, theme)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    let s = this.cad_material_slot;
                                                    *this.cad_materials.get_mut(s) =
                                                        MaterialParams::default_for(s);
                                                    this.cad_materials_dirty = true;
                                                    this.cad_frame_key = None;
                                                    this.sync_editor_host(cx);
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            cad_tool_chip(
                                                "mat-save",
                                                if self.cad_materials_dirty {
                                                    "保存*"
                                                } else {
                                                    "保存"
                                                },
                                                self.cad_materials_dirty,
                                                theme,
                                            )
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.save_materials(cx);
                                                }),
                                            ),
                                        ),
                                ),
                        )
                    })
                    .when(tab == CadPeekTab::Warnings, |el| {
                        if warnings.is_empty() {
                            el.child(
                                div()
                                    .px(logical_px(12.0))
                                    .py(logical_px(8.0))
                                    .text_size(logical_px(12.0))
                                    .text_color(to_rgba(theme.text_tertiary))
                                    .child("指摘事項はありません"),
                            )
                        } else {
                            el.children(warnings.into_iter().enumerate().map(|(i, msg)| {
                                div()
                                    .id(SharedString::from(format!("cad-rpeek-warn-{i}")))
                                    .px(logical_px(12.0))
                                    .py(logical_px(5.0))
                                    .border_b_1()
                                    .border_color(to_rgba(theme.surface_border_subtle))
                                    .text_size(logical_px(11.5))
                                    .text_color(to_rgba(theme.text_primary))
                                    .child(msg)
                            }))
                        }
                    }),
            )
            // Footer summary (floor area total)
            .when(tab == CadPeekTab::Rooms && !room_rows.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(logical_px(12.0))
                        .py(logical_px(8.0))
                        .border_t_1()
                        .border_color(to_rgba(theme.surface_border_subtle))
                        .child(
                            div()
                                .text_size(logical_px(11.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(to_rgba(theme.text_secondary))
                                .child(format!("{floor_label} 床面積合計")),
                        )
                        .child(
                            div()
                                .text_size(logical_px(12.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(to_rgba(theme.text_primary))
                                .child(format!("{floor_total_m2:.2} ㎡")),
                        ),
                )
            })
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
        let cfg = self
            .engine_configs
            .get(engine_label(engine))
            .cloned()
            .unwrap_or_else(|| EngineConfigState::default_for(engine));
        let model_label =
            EngineConfigState::display_of(EngineConfigState::model_options(engine), &cfg.model);
        let thinking_label = EngineConfigState::display_of(
            EngineConfigState::thinking_options(engine),
            &cfg.thinking,
        );
        let mode_opts = EngineConfigState::mode_options(engine);
        let mode_label = if mode_opts.is_empty() {
            None
        } else {
            Some(EngineConfigState::display_of(mode_opts, &cfg.mode))
        };

        div()
            .flex()
            .flex_col()
            .w(logical_px(self.chat_panel_width))
            .flex_shrink_0()
            .h_full()
            .bg(to_rgba(theme.surface_bg_subtle))
            // Header（表示時はアイコンのみ・押下でテキスト付き Agent 選択を展開）
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(logical_px(12.0))
                    .py(logical_px(7.0))
                    .border_b_1()
                    .border_color(to_rgba(theme.surface_border_subtle))
                    .child(
                        div()
                            .id("chat-agent-toggle")
                            .flex()
                            .items_center()
                            .gap(logical_px(4.0))
                            .px(logical_px(6.0))
                            .py(logical_px(3.0))
                            .rounded(px(5.0))
                            .when(self.agent_picker_open, |el| {
                                el.bg(to_rgba(theme.surface_bg_emphasis))
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.agent_picker_open = !this.agent_picker_open;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_size(logical_px(13.0))
                                    .text_color(engine_color(engine, theme))
                                    .child(engine_icon(engine)),
                            )
                            .child(
                                div()
                                    .text_size(logical_px(10.0))
                                    .text_color(to_rgba(theme.text_tertiary))
                                    .child(if self.agent_picker_open { "▴" } else { "▾" }),
                            ),
                    )
                    .child(
                        div()
                            .id("new-conv")
                            .px(logical_px(6.0))
                            .py(logical_px(2.0))
                            .rounded(px(5.0))
                            .cursor_pointer()
                            .text_size(logical_px(14.0))
                            .text_color(to_rgba(theme.text_secondary))
                            .hover(|s| s.text_color(to_rgba(theme.text_primary)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(pid) = active_pid.clone() {
                                    this.runtime
                                        .send(RuntimeCmd::NewConversation { project_id: pid });
                                    cx.notify();
                                }
                            }))
                            .child("+"),
                    ),
            )
            // Agent 選択行（選ぶ時はアイコン + テキスト）
            .when(self.agent_picker_open, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(logical_px(4.0))
                        .px(logical_px(10.0))
                        .py(logical_px(6.0))
                        .bg(to_rgba(theme.surface_bg_base))
                        .border_b_1()
                        .border_color(to_rgba(theme.surface_border_subtle))
                        .children(
                            [EngineKind::Claude, EngineKind::Agy, EngineKind::Codex]
                                .into_iter()
                                .map(|e| {
                                    let active = engine == e;
                                    div()
                                        .id(SharedString::from(format!("eng-{}", engine_label(e))))
                                        .flex()
                                        .items_center()
                                        .gap(logical_px(4.0))
                                        .px(logical_px(8.0))
                                        .py(logical_px(3.0))
                                        .rounded(px(5.0))
                                        .when(active, |b| b.bg(to_rgba(theme.brand_primary_subtle)))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.select_engine(e, cx);
                                        }))
                                        .child(
                                            div()
                                                .text_size(logical_px(11.5))
                                                .text_color(engine_color(e, theme))
                                                .child(engine_icon(e)),
                                        )
                                        .child(
                                            div()
                                                .text_size(logical_px(11.5))
                                                .font_weight(if active {
                                                    gpui::FontWeight::SEMIBOLD
                                                } else {
                                                    gpui::FontWeight::NORMAL
                                                })
                                                .text_color(if active {
                                                    to_rgba(theme.text_primary)
                                                } else {
                                                    to_rgba(theme.text_secondary)
                                                })
                                                .child(engine_label(e)),
                                        )
                                }),
                        ),
                )
            })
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
                        let tree_scope = self
                            .active_project_id
                            .as_deref()
                            .unwrap_or("default")
                            .to_string();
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
                            ChatTurn::Assistant { blocks } => {
                                let grouped = group_assistant_blocks(&blocks);
                                div()
                                    .id(SharedString::from(format!("turn-a-{idx}")))
                                    .flex()
                                    .flex_col()
                                    .gap(logical_px(6.0))
                                    .children(grouped.into_iter().enumerate().map(
                                        |(gidx, item)| match item {
                                            GroupedBlock::ActionTree {
                                                steps,
                                                running,
                                                has_error,
                                                summary,
                                            } => {
                                                let key = format!("{tree_scope}:{idx}:{gidx}");
                                                let expanded =
                                                    self.expanded_action_trees.contains(&key);
                                                let toggle_key = key.clone();
                                                let hover_fg = to_rgba(theme.text_primary);
                                                let glyph = if running {
                                                    "…"
                                                } else if has_error {
                                                    "✗"
                                                } else {
                                                    "✓"
                                                };
                                                let glyph_color = if running {
                                                    to_rgba(theme.brand_primary)
                                                } else if has_error {
                                                    to_rgba(theme.semantic_error_text)
                                                } else {
                                                    to_rgba(theme.text_tertiary)
                                                };

                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(logical_px(2.0))
                                                    .child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "act-tree-{idx}-{gidx}"
                                                            )))
                                                            .flex()
                                                            .items_center()
                                                            .gap(logical_px(5.0))
                                                            .py(logical_px(2.0))
                                                            .cursor_pointer()
                                                            .text_size(logical_px(11.5))
                                                            .text_color(if running || expanded {
                                                                to_rgba(theme.text_secondary)
                                                            } else {
                                                                to_rgba(theme.text_tertiary)
                                                            })
                                                            .hover(move |s| s.text_color(hover_fg))
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    if !this
                                                                        .expanded_action_trees
                                                                        .remove(&toggle_key)
                                                                    {
                                                                        this.expanded_action_trees
                                                                            .insert(
                                                                                toggle_key.clone(),
                                                                            );
                                                                    }
                                                                    cx.notify();
                                                                },
                                                            ))
                                                            .child(
                                                                div()
                                                                    .w(logical_px(10.0))
                                                                    .flex_shrink_0()
                                                                    .text_size(logical_px(10.0))
                                                                    .text_color(to_rgba(
                                                                        theme.text_tertiary,
                                                                    ))
                                                                    .child(if expanded {
                                                                        "▾"
                                                                    } else {
                                                                        "▸"
                                                                    }),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_shrink_0()
                                                                    .text_color(glyph_color)
                                                                    .child(glyph),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_w(px(0.0))
                                                                    .child(summary),
                                                            ),
                                                    )
                                                    .when(expanded, |el| {
                                                        el.child(
                                                            div()
                                                                .flex()
                                                                .flex_col()
                                                                .ml(logical_px(5.0))
                                                                .pl(logical_px(10.0))
                                                                .py(logical_px(2.0))
                                                                .gap(logical_px(3.0))
                                                                .border_l_1()
                                                                .border_color(to_rgba(
                                                                    theme.surface_border_subtle,
                                                                ))
                                                                .children(steps.into_iter().map(
                                                                    |step| match step {
                                                                        ActionStep::Thinking(
                                                                            text,
                                                                        ) => div()
                                                                            .flex()
                                                                            .items_start()
                                                                            .gap(logical_px(5.0))
                                                                            .text_size(logical_px(
                                                                                11.0,
                                                                            ))
                                                                            .text_color(to_rgba(
                                                                                theme.text_tertiary,
                                                                            ))
                                                                            .child("◦")
                                                                            .child(
                                                                                div()
                                                                                    .flex_1()
                                                                                    .min_w(px(0.0))
                                                                                    .child(
                                                                                        truncate_chars(
                                                                                            &compact_line(&text),
                                                                                            140,
                                                                                        ),
                                                                                    ),
                                                                            ),
                                                                        ActionStep::Tool {
                                                                            name,
                                                                            done,
                                                                            is_error,
                                                                        } => div()
                                                                            .flex()
                                                                            .items_start()
                                                                            .gap(logical_px(5.0))
                                                                            .text_size(logical_px(
                                                                                11.0,
                                                                            ))
                                                                            .text_color(
                                                                                if is_error {
                                                                                    to_rgba(
                                                                                        theme
                                                                                            .semantic_error_text,
                                                                                    )
                                                                                } else {
                                                                                    to_rgba(
                                                                                        theme
                                                                                            .text_secondary,
                                                                                    )
                                                                                },
                                                                            )
                                                                            .child(if is_error {
                                                                                "✗"
                                                                            } else if done {
                                                                                "✓"
                                                                            } else {
                                                                                "…"
                                                                            })
                                                                            .child(
                                                                                div()
                                                                                    .flex_1()
                                                                                    .min_w(px(0.0))
                                                                                    .child(
                                                                                        truncate_chars(
                                                                                            &compact_line(&name),
                                                                                            96,
                                                                                        ),
                                                                                    ),
                                                                            ),
                                                                    },
                                                                )),
                                                        )
                                                    })
                                            }
                                            GroupedBlock::Text(text) => div()
                                                .text_size(logical_px(13.0))
                                                .text_color(to_rgba(theme.text_primary))
                                                .child(text),
                                            GroupedBlock::Notice(msg) => div()
                                                .px(logical_px(10.0))
                                                .py(logical_px(6.0))
                                                .rounded(px(6.0))
                                                .bg(to_rgba(theme.surface_bg_emphasis))
                                                .text_size(logical_px(12.0))
                                                .text_color(to_rgba(theme.text_secondary))
                                                .child(msg),
                                            GroupedBlock::Error(msg) => div()
                                                .px(logical_px(10.0))
                                                .py(logical_px(6.0))
                                                .rounded(px(6.0))
                                                .bg(to_rgba(theme.semantic_error_subtle))
                                                .text_size(logical_px(12.0))
                                                .text_color(to_rgba(theme.semantic_error_text))
                                                .child(msg),
                                        },
                                    ))
                            }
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
                            // 地側コンポーザ設定チップ（モデル / 思考 / モード）
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(logical_px(8.0))
                                    .min_w(px(0.0))
                                    .child(
                                        composer_config_chip("cfg-model", &model_label, theme)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.cycle_engine_config(engine, "model", cx);
                                            })),
                                    )
                                    .child(
                                        composer_config_chip(
                                            "cfg-thinking",
                                            &thinking_label,
                                            theme,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.cycle_engine_config(engine, "thinking", cx);
                                            }),
                                        ),
                                    )
                                    .when_some(mode_label, |row, lbl| {
                                        row.child(
                                            composer_config_chip("cfg-mode", &lbl, theme).on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.cycle_engine_config(engine, "mode", cx);
                                                }),
                                            ),
                                        )
                                    })
                                    .when(stopping || busy, |row| {
                                        row.child(
                                            div()
                                                .text_size(logical_px(10.5))
                                                .text_color(to_rgba(theme.brand_primary))
                                                .child(if stopping {
                                                    "停止中"
                                                } else {
                                                    "応答中"
                                                }),
                                        )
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

fn engine_icon(engine: EngineKind) -> &'static str {
    match engine {
        EngineKind::Claude => "✦",
        EngineKind::Agy => "◈",
        EngineKind::Codex => "⬡",
    }
}

fn engine_color(engine: EngineKind, theme: &CreoTheme) -> gpui::Rgba {
    match engine {
        EngineKind::Claude => gpui::rgba(0xd97757ff),
        EngineKind::Agy => gpui::rgba(0x4f9cf9ff),
        EngineKind::Codex => to_rgba(theme.brand_primary),
    }
}

fn cad_tool_chip(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    theme: &CreoTheme,
) -> gpui::Stateful<gpui::Div> {
    let hover_bg = to_rgba(theme.surface_bg_emphasis);
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .min_w(logical_px(22.0))
        .h(logical_px(22.0))
        .px(logical_px(6.0))
        .rounded(px(5.0))
        .when(active, |el| el.bg(to_rgba(theme.brand_primary_subtle)))
        .hover(move |s| s.bg(hover_bg))
        .cursor_pointer()
        .text_size(logical_px(11.5))
        .font_weight(if active {
            gpui::FontWeight::SEMIBOLD
        } else {
            gpui::FontWeight::NORMAL
        })
        .text_color(if active {
            to_rgba(theme.text_primary)
        } else {
            to_rgba(theme.text_secondary)
        })
        .child(label.into())
}

fn cad_tool_divider(theme: &CreoTheme) -> gpui::Div {
    div()
        .w(px(1.0))
        .h(logical_px(14.0))
        .mx(logical_px(2.0))
        .bg(to_rgba(theme.surface_border_subtle))
}

fn composer_config_chip(
    id: &'static str,
    value: &str,
    theme: &CreoTheme,
) -> gpui::Stateful<gpui::Div> {
    let hover_fg = to_rgba(theme.text_primary);
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(logical_px(2.0))
        .cursor_pointer()
        .text_size(logical_px(11.0))
        .text_color(to_rgba(theme.text_secondary))
        .hover(move |s| s.text_color(hover_fg))
        .child(value.to_string())
        .child(
            div()
                .text_size(logical_px(9.5))
                .text_color(to_rgba(theme.text_tertiary))
                .child("▾"),
        )
}

fn compact_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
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
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(to_rgba(theme.surface_bg_base))
            .text_color(to_rgba(theme.text_primary))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                let Some((target, start_x, start_w)) = this.panel_resize else {
                    return;
                };
                if !ev.dragging() {
                    this.panel_resize = None;
                    cx.notify();
                    return;
                }
                let dx = f32::from(ev.position.x - start_x);
                match target {
                    ResizeTarget::LeftRail => {
                        this.left_rail_width = (start_w + dx).clamp(160.0, 360.0);
                    }
                    ResizeTarget::CadRpeek => {
                        this.cad_rpeek_width = (start_w - dx).clamp(170.0, 420.0);
                    }
                    ResizeTarget::ChatPanel => {
                        this.chat_panel_width = (start_w - dx).clamp(280.0, 720.0);
                    }
                }
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.panel_resize.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .child(self.render_top_bar(&theme, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(self.render_left_rail(&theme, cx))
                    .child(self.render_vertical_splitter(
                        "splitter-left-rail",
                        ResizeTarget::LeftRail,
                        &theme,
                        cx,
                    ))
                    .child(self.render_center_stage(&theme, window, cx))
                    .when(self.chat_panel_open, |el| {
                        el.child(self.render_vertical_splitter(
                            "splitter-chat-panel",
                            ResizeTarget::ChatPanel,
                            &theme,
                            cx,
                        ))
                        .child(self.render_chat_panel(&theme, cx))
                    }),
            )
            .child(self.render_bottom_edge(&theme, cx))
            .when(self.settings_open, |el| {
                el.child(self.render_settings_overlay(&theme, cx))
            })
    }
}
