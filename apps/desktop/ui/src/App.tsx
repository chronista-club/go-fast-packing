/**
 * GFP gfp-app WebView — Echoes ChatView container（Project 軸、docs/ECHOES-PROJECTS.md）。
 *
 * signal / store（state）と IPC 配線だけを持つ container。会話の畳み込みは echoes.ts の
 * 純関数 `foldInto` に寄せ（live と replay が同じ fold を通る）、描画は components/ が担う。
 *
 * 主キーは **project_id（uuid）**。cwd は GFP 所有の `projects/<uuid>/` として
 * native が持ち、GUI は知らない（envelope / sessions event は project_id で運ばれる）。
 */
import { createEffect, createMemo, createSignal, createStore, For, onCleanup, Show } from "solid-js";
import {
  computeRows,
  ctxPct,
  DEFAULT_CHAT_CONTROL_PLACEMENT,
  DEFAULT_MODEL_ALIAS,
  DEFAULT_PERMISSION_MODE,
  dropPermission,
  emptyChatState,
  ENGINE_IDS,
  engineLabel,
  foldInto,
  gfpMcpStatus,
  gfpPlanMcpStatus,
  modelIdToAlias,
  toggleChatControlPlacement,
  type AgyConfigEvent,
  type AgyConfigView,
  type ChatControlPlacement,
  type EchoesEnvelope,
  type EngineId,
  type McpAuthEvent,
  type ModelAlias,
  type PermissionDecision,
  type PermissionMode,
  type ProjectMeta,
  type SessionsEvent,
} from "./integrations/agent-chat/echoes";
import { type SnapshotPatch, type SourcesEvent } from "./workspace/sources";
import BoxDiscovery, { type BoxLocation } from "./workspace/components/BoxDiscovery";
import Sidebar from "./shell/components/Sidebar";
import DriveSettings from "./shell/components/DriveSettings";
import CreoSettings from "./shell/components/CreoSettings";
import ToolStatus from "./shell/components/ToolStatus";
import CaseOpenDialog, {type CaseOpening} from "./workspace/components/CaseOpenDialog";
import AppSettings from "./shell/components/AppSettings";
import DisclaimerBanner from "./shell/components/DisclaimerBanner";
import { acceptDisclaimer, isDisclaimerAccepted } from "./shell/disclaimer";
import AppearanceEditor from "./shell/components/AppearanceEditor";
import { postAppearanceWindow } from "./shell/appearance-window";
import { applyTheme, DEFAULT_THEME } from "./shared/theme";
import ConversationHistory from "./integrations/agent-chat/components/ConversationHistory";
import NewConversation from "./integrations/agent-chat/components/NewConversation";
import { emptySettings, receiveSettings, requestId, type SettingsEvent } from "./integrations/agent-chat/ai-settings";
import ChatControlBar from "./integrations/agent-chat/components/ChatControlBar";
import ChatLog from "./integrations/agent-chat/components/ChatLog";
import Composer from "./integrations/agent-chat/components/Composer";
import { CodexQueuePanel } from "@chronista-club/agent-chat/codex-queue";
import { createImageAttachments, toWirePayload } from "@chronista-club/agent-chat/images";
import AppShell from "./shell/components/AppShell";
import AppHeader from "./shell/components/AppHeader";
import PackageEntry from "./shell/components/PackageEntry";
import { screenEntry } from "./shell/packages";
import { sceneOf, shellRouteOf } from "./shell/route";
import Companion from "./integrations/agent-chat/components/Companion";
import SourcesScreen from "./workspace/components/SourcesScreen";
import DeliveryScreen from "./workspace/components/DeliveryScreen";
import { deliveryMessage, resolveDeliverySessionId } from "./workspace/delivery";
import EstimateWorkspace from "./apps/estimate/components/EstimateWorkspace";
import { estimateMessage } from "./apps/estimate/workspace";
import CadWorkspace from "./apps/cad/components/CadWorkspace";
import { appendMention, cadMessage } from "./apps/cad/workspace";
import ProjectWorkflow from "./workspace/components/ProjectWorkflow";
import {
  currentPhase,
  EMPTY_FACTS,
  paneStateOf,
  phaseStates,
  type PaneStateEvent,
  type PhaseFacts,
  type PhasesEvent,
  type ScreenKind,
  type ShellState,
} from "./apps/estimate/phases";
import {
  type EstimateEvent,
  type PageEvent,
} from "./apps/estimate/estimate";
import { EMPTY_PLAN, currentDocument, type PlanEvent, type PlanView } from "./apps/cad/plan";

import {
  beginPaneSave,
  editPane,
  receivePaneSaved,
  type PaneSavedEvent,
  activateProject,
  forgetProject,
  beginPage,
  emptyProjectView,
  receiveEstimate,
  receiveFacts,
  receivePlan,
  receivePage,
  receivePane,
  receiveSources,
} from "./workspace/project-view";

declare global {
  interface Window {
    ipc?: { postMessage(msg: string): void };
  }
}

/** IPC 送信の薄い helper（envelope 組み立ての一元化）。 */
function send(cmd: Record<string, unknown>) {
  window.ipc?.postMessage(JSON.stringify({ kind: "echoes", cmd }));
}

/** 画面 state の通知（`{kind:"pane"}`、docs/PANE-MECHANISM.md §4）。native が永続化する。 */
function sendPane(cmd: Record<string, unknown>) {
  window.ipc?.postMessage(JSON.stringify({ kind: "pane", cmd }));
}

export default function App() {
  const [settingsOpen, setSettingsOpen] = createSignal(false);
  const [appearanceOpen, setAppearanceOpen] = createSignal(false);
  const [settings, setSettings] = createSignal(emptySettings());
  const requestSettings = (engine?: EngineId) => {
    const request_id = requestId();
    setSettings(s => ({...s, pending: request_id}));
    send(engine ? {type:"set_engine", engine, request_id} : {type:"get_settings", request_id});
  };
  // 会話状態は store で持つ（foldInto を produce draft に流す）。
  const [chat, setChat] = createStore(emptyChatState());
  const [codexPermissionPending, setCodexPermissionPending] = createSignal(false);
  const [agyConfig, setAgyConfig] = createSignal<AgyConfigView | null>(null);
  const [controlPlacement, setControlPlacement] = createSignal<ChatControlPlacement>(
    DEFAULT_CHAT_CONTROL_PLACEMENT,
  );
  const [interrupt, setInterrupt] = createSignal<{project_id: string; conversation_key: string; request_id: string; error: string | null} | null>(null);
  const [codexRequestProject, setCodexRequestProject] = createSignal<string | null>(null);
  const [input, setInput] = createSignal("");
  // GUI のテーマ（creo-ui の 4 系統）。WebView は null origin で localStorage が使えないので、
  // native の settings.json に保存する（set_theme / gfp:ai-settings の theme）。画面に出すテーマは
  // 手元の選択で持ち、native がテーマを返したときだけ合わせる（旧 native の theme 無し応答で既定へ戻さない）。
  const [theme, setTheme] = createSignal<string>(DEFAULT_THEME);
  const [disclaimerAccepted, setDisclaimerAccepted] = createSignal<boolean>(isDisclaimerAccepted());
  const handleAcceptDisclaimer = () => {
    acceptDisclaimer();
    setDisclaimerAccepted(true);
    send({ type: "accept_disclaimer" });
  };
  createEffect(theme, (t) => applyTheme(t));
  const saveTheme = (id: string) => {
    const request_id = requestId();
    setTheme(id);
    setSettings(s => ({ ...s, themePending: request_id, themeError: null }));
    send({ type: "set_theme", theme: id, request_id });
    setTimeout(() => {
      if (settings().themePending !== request_id) return;
      setSettings(s => ({ ...s, themePending: null, themeError: "テーマを保存できませんでした。再起動すると前のテーマに戻ります。" }));
    }, 10_000);
  };
  // 画像の添付（design 12 / design 44）。Codex または Gemini（agy）の会話で受け付ける。
  // 送信時に engine へ渡すだけで、会話の記録には残さない。
  const images = createImageAttachments(() => chat.codexQueue != null || effectiveEngine() === "agy");
  // busy は project_id 単位。active でない background host の turn 完了も解除できるよう Map で持つ。
  const [busy, setBusy] = createSignal<Map<string, boolean>>(new Map());
  // active な会話の project_id。初期 null（onMount で list → 自動 attach か、ユーザー操作で確定）。
  const [boxLocation, setBoxLocation] = createSignal<BoxLocation>();
  const [boxLocalPath, setBoxLocalPath] = createSignal<{projectId: string; path: string}>();
  const [boxOpen, setBoxOpen] = createSignal<CaseOpening>({pending:false});
  let boxOpenTimer: ReturnType<typeof setTimeout> | undefined;
  function requestCase(target: {path?: string; folder_id?: string; name?: string; fingerprint?: string; convert?: boolean}) {
    if (boxOpen().pending) return;
    if (!window.ipc) { setBoxOpen({pending:false,error:"GFP デスクトップアプリで利用できます。"}); return; }
    const id=requestId();
    setBoxOpen({requestId:id,pending:true,path:target.path,name:target.name,message:"案件を検査しています…"});
    clearTimeout(boxOpenTimer);
    boxOpenTimer=setTimeout(()=>setBoxOpen({pending:false,error:"準備の結果を確認できませんでした。案件フォルダを確認してから開き直してください。"}),610000);
    window.ipc.postMessage(JSON.stringify({kind:"caseopen",request_id:id,...target}));
  }
  const openBoxCase=(folder: BoxLocation)=>requestCase({folder_id:folder.id,name:folder.name});
  const onBoxOpen = (event: Event) => {
    const reply=(event as CustomEvent).detail;
    if (!boxOpen().requestId || reply?.request_id !== boxOpen().requestId) return;
    if (reply.pending) {setBoxOpen(s=>({...s,message:reply.message}));return;}
    clearTimeout(boxOpenTimer);
    setBoxOpen(s=>({pending:false,path:reply.path ?? s.path,name:s.name,legacy:reply.legacy,fingerprint:reply.fingerprint,error:reply.error}));
    if (reply.project_id) {
      setBoxLocalPath({projectId:reply.project_id,path:reply.path});
      setBoxLocation(undefined); setPickedCaseDir(null);
    }
  };
  window.addEventListener("gfp:case-open",onBoxOpen);
  onCleanup(()=>{clearTimeout(boxOpenTimer);window.removeEventListener("gfp:case-open",onBoxOpen);});


  const [viewState, setViewState] = createSignal(emptyProjectView());
  const activeId = createMemo(() => viewState().activeId);
  const setActiveId = (id: string | null) => {
    if (id !== activeId()) {
      setCodexRequestProject(null);
      setInterrupt(null);
      setCodexPermissionPending(false);
      setAgyConfig(null);
      // attach の応答前に前案件の権限を変更できないよう、案件 ID と同時に失効させる。
      setChat(s => {
        s.codexRequests = []; s.codexSending = []; s.codexErrors = {}; s.codexPermission = null;
        // 入力設定・送信待ちの列も同じ理由で失効させる（前案件の列を操作させない）。
        s.codexConfig = null; s.codexSettingsRequest = null; s.codexSettingsError = null;
        s.codexQueue = null; s.codexQueueEdits = {}; s.codexInput = null;
      });
      images.clear();
    }
    setViewState((state) => activateProject(state, id));
  };
  // sidebar のプロジェクト索引。native が last_active 降順で送るので並び替え不要。
  const [projects, setProjects] = createSignal<ProjectMeta[]>([]);
  // インライン 2 段階削除の確認待ち project_id（window.confirm は WKWebView で表示されない
  // 可能性があるため使わない）。削除ボタン → この id をセット（「確認」表示）→ 再クリックで実行。
  const [confirmRemoveId, setConfirmRemoveId] = createSignal<string | null>(null);
  let confirmTimer: number | undefined;

  // D5c: picker の**明示選択** alias。null = このプロジェクトでは未選択（実測 → 保存値 →
  // default に委ねる）。active 切替時に null へリセットし、切替先のモデルを表示する。
  const [selectedModel, setSelectedModel] = createSignal<ModelAlias | null>(null);
  // C3: 承認モードの**明示選択**。null = 未選択（engine 観測値 → 既定 auto に委ねる）。
  // model と違い「次のメッセージから」は無い — 選んだ時点で走っている会話に効く。
  const [selectedPermissionMode, setSelectedPermissionMode] =
    createSignal<PermissionMode | null>(null);

  // 積算 MCP の credential 状態（docs/ECHOES-MCP-AUTH.md §4）。null = 未取得（mount 時に mcp_status で
  // 要求）。pending は Login / Logout の往復中（ボタンを塞ぐ。native の event で解ける）。
  const [mcpAuth, setMcpAuth] = createSignal<McpAuthEvent | null>(null);
  const [mcpPending, setMcpPending] = createSignal(false);

  // S2: AppShell の器の state（PANE-MECHANISM §3）= `ShellState`。project 単位で native が永続化し、
  // attach 時に `gfp:pane-state` で復元する。GUI は楽観更新して `sendPane` で通知し、保存結果を `gfp:pane-saved` で受ける。
  // 案件表示の遷移は project-view.ts、工程の判定は phases.ts。チャットパネルは既定で開く（会話がここにある）。
  // 値が変わった購読先だけ更新する。図面応答などでChatのscroll effectを発火させない。
  const shell = createMemo(() => viewState().shell);
  const setShell = (change: (state: ShellState) => ShellState) => setViewState((state) => ({ ...state, shell: change(state.shell) }));
  const canonicalScreen = (value: ScreenKind): ScreenKind => screenEntry(value)?.screen ?? value;
  const screen = createMemo(() => canonicalScreen(shell().screen));
  const packageEntry = createMemo(() => {
    const entry = screenEntry(screen());
    return entry && !entry.ready ? entry : undefined;
  });
  const companionOpen = createMemo(() => shell().companionOpen);
  const companionSide = createMemo(() => shell().companionSide);

  let logEl: HTMLDivElement | undefined;
  // S2: 頼むボタン（「チャットに依頼文を入れる」など）でフォーカスする入力欄。
  let composerEl: HTMLTextAreaElement | undefined;

  // busy map の immutable 更新（Solid の signal 変更検知のため新 Map を返す）。
  const setBusyFor = (id: string, value: boolean) =>
    setBusy((m) => {
      const next = new Map(m);
      next.set(id, value);
      return next;
    });

  // active project の busy 状態。active 未確定（null）の間は非 busy 扱い。
  const activeBusy = () => {
    const id = activeId();
    return id != null && busy().get(id) === true;
  };

  // active プロジェクトの engine（projects 一覧から引く。未登録 = claude）。
  // model picker の表示制御（codex は切替非対応）と header バッジに使う。
  const activeEngine = (): EngineId => {
    const id = activeId();
    if (id == null) return "claude";
    return projects().find((p) => p.id === id)?.engine ?? "claude";
  };

  // 次回送信で実際に使われる engine（非 busy 時に Agent を切り替えたら設定バーや画像添付も即座に追随させる）。
  const effectiveEngine = (): EngineId =>
    !activeBusy() && settings().engine ? settings().engine! : activeEngine();

  // D5c: SessionInit の実測 model（header）を alias へ写像。未知 / 未取得は null。
  const measuredAlias = () => modelIdToAlias(chat.header?.model);
  // Claude の transcript replay は SessionInit を持たないため、最初の送信前は保存値を使う。
  const storedAlias = () => modelIdToAlias(projects().find((p) => p.id === activeId())?.model);
  // picker が表示する alias: 明示選択 > 実測 > 保存値 > default。
  const pickerValue = (): ModelAlias =>
    selectedModel() ?? measuredAlias() ?? storedAlias() ?? DEFAULT_MODEL_ALIAS;
  // 選択 ≠ 実測（かつ実測が取れている）なら「次のメッセージから適用」を示す。
  const pendingModel = () => {
    const sel = selectedModel();
    const measured = measuredAlias();
    return sel != null && measured != null && sel !== measured;
  };

  // picker 変更: 明示選択を更新し、set_model を native へ送る（適用は次メッセージから）。
  const changeModel = (alias: ModelAlias) => {
    setSelectedModel(alias);
    send({ type: "set_model", model: alias });
  };

  // C3: セレクタが表示する承認モード: 明示選択 > engine 観測値 > 既定
  // （Rust の resolve_permission_mode と同型の優先順位）。
  const permissionModeValue = (): PermissionMode =>
    selectedPermissionMode() ??
    (chat.permissionMode as PermissionMode | null) ??
    DEFAULT_PERMISSION_MODE;

  // C3: モード変更。走っている engine に control_request で即反映される（再起動なし）。
  const changePermissionMode = (mode: PermissionMode) => {
    setSelectedPermissionMode(mode);
    send({ type: "set_permission_mode", mode });
  };

  // C3: 承認カードの判断を native へ送り、カードを閉じる。
  //
  // 閉じるのを GUI 側でやるのは、native も engine も「解決した」イベントを返さないため
  // （control_response は engine への一方通行）。送信と同時に閉じることで二重送信も防ぐ。
  const decidePermission = (requestId: string, decision: PermissionDecision) => {
    send({ type: "respond_permission", request_id: requestId, decision });
    setChat((s) => dropPermission(s, requestId));
  };

  // envelope を捌く（SPEC §4.2）: project_id 単位の busy 更新は常に行い、会話 fold は active のみ。
  const applyEnvelope = (env: EchoesEnvelope) => {
    const { project_id, event } = env;

    // fallback（同期手段 b）: active 未確定なら最初に届いた envelope の project_id を採用。
    // sessions event（a）が後から来れば active_project_id で上書きされる。
    let currentActiveId = activeId();
    if (currentActiveId == null) {
      setActiveId(project_id);
      currentActiveId = project_id;
    }

    // busy の解除は active でなくても該当 project に対して行う（background host の turn 完了）。
    if (event.kind === "turn_completed" || event.kind === "error") {
      setBusyFor(project_id, false);
      if (interrupt()?.project_id === project_id) setInterrupt(null);
    }

    // native のキューから始まった応答も、通常送信と同じ実行中表示にする。
    // turn ID のない取得途中 snapshot や ACK では終了扱いにしない。
    if (event.kind === "codex_queue" && !event.request_id && event.queue?.turn_id) setBusyFor(project_id, true);

    // 会話 fold は active な会話の増分のみ。それ以外は busy 更新だけで捨てる。
    if (project_id === currentActiveId) {
      const failedStop = event.kind === "codex_queue" && !!event.request_id && event.request_id === interrupt()?.request_id && !!event.error;
      if (failedStop) setInterrupt(current => current && ({...current, error: event.error}));
      if (event.kind === "codex_permission_state") setCodexPermissionPending(false);
      if (event.kind === "codex_requests") setCodexRequestProject(project_id);
      setChat((s) => foldInto(s, event));
      // 停止の失敗は停止の表示だけに出す。送信中の入力として残すと次の操作（次に実行など）をふさぐ。
      if (failedStop && chat.codexInput?.id === event.request_id) setChat((s) => { s.codexInput = null; });
    }
    // S2: 承認要求はチャットの中（ChatLog）に出る。畳んでいると気づけず engine が待ち続けるので開く
    // （人が畳んだ記録は上書きしない = 通知しない。次回 attach では記録どおりに戻る）。
    if (project_id === currentActiveId && (event.kind === "permission_request" || (event.kind === "codex_requests" && event.requests.length > 0)) && !companionOpen()) {
      setShell((s) => ({ ...s, companionOpen: true }));
    }
  };

  {
    const onSettings = (e: Event) => {
      const detail = (e as CustomEvent<SettingsEvent>).detail;
      const before = settings();
      const after = receiveSettings(before, detail);
      setSettings(after);
      if (before.themePending != null && before.themePending === detail.request_id) {
        // 保存に失敗したら、確定しているテーマへ戻す。
        if (detail.error) setTheme(after.theme ?? DEFAULT_THEME);
      } else if (before.pending === detail.request_id && detail.theme) {
        setTheme(detail.theme);
      }
      if (detail.disclaimer_accepted === true) {
        setDisclaimerAccepted(true);
      }
    };
    window.addEventListener("gfp:ai-settings", onSettings);
    onCleanup(() => window.removeEventListener("gfp:ai-settings", onSettings));
    requestSettings();
    // replayに含まれる過去の完了とは別に、nativeの現在の実行状態を復元する。
    const onConversationStatus = (e: Event) => {
      const detail = (e as CustomEvent<{project_id: string; busy: boolean}>).detail;
      setBusyFor(detail.project_id, detail.busy);
    };
    window.addEventListener("gfp:conversation-status", onConversationStatus);
    onCleanup(() => window.removeEventListener("gfp:conversation-status", onConversationStatus));
    // gfp:echoes-event — detail は envelope（{project_id, event}）。
    const onEvent = (e: Event) =>
      applyEnvelope((e as CustomEvent).detail as EchoesEnvelope);
    window.addEventListener("gfp:echoes-event", onEvent);
    onCleanup(() => window.removeEventListener("gfp:echoes-event", onEvent));

    // gfp:echoes-sessions（同期手段 a）— active_project_id を採用 + sidebar 一覧を置換。
    // active_project_id が空文字のときは採用しない（= active 削除時の remove イベント。native は
    // 「関知しない」を表明しており、GUI 側の optimistic 遷移が正 — 採用すると削除済み project へ
    // 巻き戻る race になる。SPEC §4.2 注記）。
    const onSessions = (e: Event) => {
      const detail = (e as CustomEvent).detail as SessionsEvent;
      if (detail.active_project_id) setActiveId(detail.active_project_id);
      setProjects(detail.projects ?? []);
    };
    window.addEventListener("gfp:echoes-sessions", onSessions);
    onCleanup(() => window.removeEventListener("gfp:echoes-sessions", onSessions));

    // gfp:case-dir-picked — 作成前の案件フォルダ選択の結果（docs/PROJECT-SOURCES.md §3.1）。
    // native の picker（main thread）から返る。作成前なので project_id は無い。
    const onCaseDirPicked = (e: Event) => {
      setPickedCaseDir((e as CustomEvent).detail as { path: string; suggested_name: string });
    };
    window.addEventListener("gfp:case-dir-picked", onCaseDirPicked);
    onCleanup(() => window.removeEventListener("gfp:case-dir-picked", onCaseDirPicked));

    // gfp:echoes-mcp-auth — 積算 MCP の credential 状態（mcp_status 応答 / login・logout 後）。
    const onMcpAuth = (e: Event) => {
      setMcpAuth((e as CustomEvent).detail as McpAuthEvent);
      setMcpPending(false);
    };
    window.addEventListener("gfp:echoes-mcp-auth", onMcpAuth);
    onCleanup(() => window.removeEventListener("gfp:echoes-mcp-auth", onMcpAuth));

    // 案件表示の遷移はproject-viewへ。DOM listenerはこのmountの寿命だけ持つ。
    const listen = <T,>(name: string, apply: (detail: T) => void) => {
      const handler = (event: Event) => apply((event as CustomEvent<T>).detail);
      window.addEventListener(name, handler);
      onCleanup(() => window.removeEventListener(name, handler));
    };
    listen<SourcesEvent>("gfp:sources", (event) => setViewState((state) => receiveSources(state, event)));
    listen<PaneStateEvent>("gfp:pane-state", (event) => {
      const before = viewState();
      const restored = receivePane(before, event);
      if (restored !== before && restored.paneSaveDeferred) {
        notifyPane(restored);
      } else {
        setViewState(restored);
      }
    });
    listen<PhasesEvent>("gfp:phases", (event) => setViewState((state) => receiveFacts(state, event)));
    listen<EstimateEvent>("gfp:estimate", (event) => setViewState((state) => receiveEstimate(state, event)));
    listen<PlanEvent>("gfp:plan", (event) => setViewState((state) => receivePlan(state, event)));
    listen<PageEvent>("gfp:page", (event) => setViewState((state) => receivePage(state, event)));
    listen<PaneSavedEvent>("gfp:pane-saved", (event) => setViewState((state) => receivePaneSaved(state, event)));
    listen<AgyConfigEvent>("gfp:agy-config", (event) => {
      if (event.project_id === activeId()) {
        setAgyConfig(event.config);
      }
    });

    // 起動時はプロジェクト一覧を要求するだけ（engine は起動しない）。
    // 一覧が届いたら下の createEffect が最新プロジェクトへ自動 attach する。
    send({ type: "list" });
    // 積算 MCP 行の初期化（credential の有無）。
    send({ type: "mcp_status" });
  }

  // 積算 MCP の Login / Logout（native が Auth0 → キー鋳造 / 確認ダイアログ → 失効を担う）。
  const mcpLogin = () => {
    if (mcpPending()) return;
    setMcpPending(true);
    send({ type: "mcp_login" });
  };
  const mcpLogout = () => {
    if (mcpPending()) return;
    setMcpPending(true);
    send({ type: "mcp_logout" });
  };

  // 起動時の自動 attach: active 未確定でプロジェクトがあれば、最新（先頭）へ attach する。
  // active が付いた後は発火しない（projects 変化だけでは再 attach しない）。
  createEffect(
    () => ({ id: activeId(), first: projects()[0]?.id ?? null }),
    ({ id, first }) => {
      if (id == null && first != null) {
        switchTo(first);
      }
    },
  );

  // D5c: active 切替で picker の明示選択をリセットする（前会話の明示選択を持ち越さない）。
  createEffect(
    activeId,
    (id, prev) => {
      if (prev !== undefined && prev !== id) {
        setSelectedModel(null);
        // C3: 承認モードもプロジェクト単位の性質なので持ち越さない（native が attach 時に
        // store の記録から解決して permission_mode で通知してくる）。
        setSelectedPermissionMode(null);
        setCodexPermissionPending(false);
      }
    },
  );

  // Gemini へ切り替えた時点で設定面（モデル・思考の深さ・進め方）を未取得なら即座に取得する。
  createEffect(
    () => ({ id: activeId(), engine: effectiveEngine(), hasConfig: agyConfig() != null }),
    ({ id, engine, hasConfig }) => {
      if (id != null && engine === "agy" && !hasConfig) {
        send({ type: "agy_config", project_id: id, request_id: requestId() });
      }
    },
  );

  // 会話が伸びたら最下部へ追従。turns の増減 + 末尾 block の text 伸長（streaming）双方に反応。
  createEffect(
    () => {
      const s = chat;
      const lastTurn = s.turns[s.turns.length - 1];
      let rev = s.turns.length;
      if (lastTurn) {
        if (lastTurn.role === "user") rev += lastTurn.text.length;
        else {
          const b = lastTurn.blocks[lastTurn.blocks.length - 1];
          if (b && "text" in b) rev += b.text.length;
        }
      }
      return { rev, open: companionOpen() };
    },
    ({ open }) => {
      // チャットを畳んでいる間は scrollHeight が 0（レイアウトボックスが無い）ので触らない。
      // companionOpen() を読むことで「開いた瞬間」にも再実行され、末尾へ追従し直す
      // — WKWebView は display:none でスクロール位置を捨てる（レビュー指摘）。
      if (!open) return;
      if (logEl) logEl.scrollTop = logEl.scrollHeight;
    },
  );

  const doSend = () => {
    const text = input().trim();
    if (!text || activeBusy() || activeId() == null || settings().pending != null || settings().engine == null) return;
    const message = withScreenContext(text);
    setChat((s) => { s.turns.push({ role: "user", text: message }); }); // optimistic。再生時と同じ対象文脈を残す。
    const id = activeId();
    if (id != null) setBusyFor(id, true);
    const attached = toWirePayload(images.attachments());
    send(attached.length > 0 ? { type: "submit", text: message, project_id: id, images: attached } : { type: "submit", text: message, project_id: id });
    setInput("");
    images.clear();
  };

  /**
   * Codex 本体の送信待ちの列への操作（design 12）。結果は `codex_queue` の request_id 一致で受ける。
   * 戻り値 = 送れたか。ready でない列には `refresh` 以外を送らない。45 秒結果が無ければ失敗として知らせる。
   */
  const sendCodexInput = (action: Record<string, unknown>, text = "", attached: { media_type: string; data: string }[] = []): string | null => {
    const project_id = activeId();
    const queue = chat.codexQueue;
    const conversation_key = chat.codexPermission?.conversation_key;
    if (!project_id || !conversation_key || !queue || chat.codexInput || (!queue.ready && action.kind !== "refresh" && action.kind !== "interrupt")) return null;
    const request_id = requestId();
    setChat(s => { s.codexInput = { id: request_id, text, images: attached, status: "sending", error: null }; });
    send({ type: "codex_input", project_id, conversation_key, thread_id: queue.thread_id, request_id,
      action: { ...action, images: attached, client_id: request_id } });
    setTimeout(() => {
      if (chat.codexInput?.id !== request_id || chat.codexInput.status !== "sending") return;
      setChat(s => foldInto(s, { kind: "codex_queue", queue: null, request_id,
        error: "送信結果を確認できません。自動再送はしていません。送信待ちの列と会話を確認してください。" }));
    }, 45_000);
    return request_id;
  };
  const stopResponse = () => {
    const project_id = activeId();
    if (!project_id || !activeBusy() || (interrupt() && !interrupt()?.error)) return;
    if (activeEngine() === "agy") {
      const request_id = requestId();
      setInterrupt({ project_id, conversation_key: "agy", request_id, error: null });
      send({ type: "stop_turn", project_id, request_id });
      setTimeout(() => {
        if (interrupt()?.request_id !== request_id) return;
        setInterrupt(current => current && ({ ...current, error: "停止結果を確認できませんでした。応答の状態を確認して再試行してください。" }));
      }, 45_000);
      return;
    }
    const conversation_key = chat.codexPermission?.conversation_key;
    const turn_id = chat.codexQueue?.turn_id;
    if (!conversation_key || !turn_id) return;
    if (chat.codexInput?.status === "failed") setChat((s) => { s.codexInput = null; });
    const request_id = sendCodexInput({kind: "interrupt", turn_id});
    if (!request_id) return;
    setInterrupt({project_id, conversation_key, request_id, error: null});
    // RPC の ACK と turn 終了は別。完了イベントが来なければ再試行可能にする。
    setTimeout(() => {
      if (interrupt()?.request_id !== request_id) return;
      setInterrupt(current => current && ({...current, error: "停止結果を確認できませんでした。応答の状態を確認して再試行してください。"}));
      if (chat.codexInput?.id === request_id) setChat((s) => { s.codexInput = null; });
    }, 45_000);
  };
  /** 応答中の入力を送信待ちの列へ積む（入力欄と添付を空にする）。 */
  const queueInput = () => {
    const text = input().trim();
    if (!text || !sendCodexInput({ kind: "add", text: withScreenContext(text) }, text, toWirePayload(images.attachments()))) return;
    setInput("");
    images.clear();
  };

  // sidebar に描く行（純粋な正規化マップ）。
  const rows = createMemo(() => computeRows(projects()));

  // 2 段階削除の確認待ちをクリア（他行クリック / timeout / 実行後に呼ぶ）。
  const clearConfirm = () => {
    if (confirmTimer !== undefined) {
      clearTimeout(confirmTimer);
      confirmTimer = undefined;
    }
    setConfirmRemoveId(null);
  };
  onCleanup(clearConfirm);

  // 行クリック → 切替（SPEC §4）。active を楽観更新してから attach を送る。
  const switchTo = (id: string) => {
    clearConfirm();
    if (id === activeId()) return; // 同一 project は no-op（無駄な replay を避ける）
    setActiveId(id);
    send({ type: "attach", project_id: id });
  };

  // 作成フローで選んだ案件フォルダ（docs/PROJECT-SOURCES.md §3.1）。作成時に消える。
  const [pickedCaseDir, setPickedCaseDir] = createSignal<{
    path: string;
    suggested_name: string;
  } | null>(null);

  // 案件フォルダを選ぶ（native の picker を main thread で開く）。結果は
  // gfp:case-dir-picked で返り、名前欄の placeholder になる。
  const pickCaseDir = () => send({ type: "pick_case_dir" });

  // 「＋ 新規プロジェクト」→ native が <案件>/GFP/ を作り、そのまま attach する。
  // 作成後は native 側で sessions event が届く（GUI は送るだけ）。Agent はアプリ設定に従う。
  // case_dir は必須（フォルダ → 名前 → 作成、PROJECT-SOURCES §3.1）— 無いと「見つからない」
  // レコードになるだけなので、Sidebar 側でフォルダ未選択のうちは作成ボタンを押せなくする。
  const createProject = (name: string) => {
    clearConfirm();
    requestCase({name,path:pickedCaseDir()?.path});
  };

  // 「見つからない」行の再リンク（docs/PROJECT-LAYOUT.md §7-3）。native の picker → set_case_dir。
  const relinkCaseDir = (id: string) => send({ type: "set_case_dir", project_id: id });

  // 削除ボタン: 1 回目 = 確認待ちへ（数秒 timeout で自動復帰）、2 回目 = 実行。
  const onRemoveClick = (id: string) => {
    if (confirmRemoveId() === id) {
      performRemove(id);
    } else {
      setConfirmRemoveId(id);
      if (confirmTimer !== undefined) clearTimeout(confirmTimer);
      confirmTimer = setTimeout(() => setConfirmRemoveId(null), 4000) as unknown as number;
    }
  };

  // 削除の実行（SPEC §4）+ 削除後の遷移は GUI が決定論的に判断する。
  const performRemove = (id: string) => {
    clearConfirm();
    const wasActive = id === activeId();
    const remaining = projects().filter((p) => p.id !== id);
    // 楽観更新: 一覧から即消す（native の sessions event が後から正とする）。
    setProjects(remaining);
    setBusy((m) => {
      if (!m.has(id)) return m;
      const next = new Map(m);
      next.delete(id);
      return next;
    });
    setViewState((state) => forgetProject(state, id));
    send({ type: "remove", project_id: id });

    if (!wasActive) return;
    // 削除対象が active だった → GUI が次を決める（SPEC §4）。
    const next = remaining[0];
    if (next) {
      setActiveId(next.id);
      send({ type: "attach", project_id: next.id });
    } else {
      // 残りが無い → active を外して空ペインにする（新規作成を待つ）。
      setActiveId(null);
      setChat(() => emptyChatState());
    }
  };

  // active プロジェクト名（Header 表示用。未確定なら null）。
  const activeName = () => projects().find((p) => p.id === activeId())?.name ?? null;

  // R2: active プロジェクトの資料台帳（未受信なら null）と「今すぐ見に行く」。
  const activeSources = createMemo((): SourcesEvent | null => {
    const id = activeId();
    return id == null ? null : (viewState().sources.get(id) ?? null);
  });
  const rescanSources = () => {
    const id = activeId();
    if (id != null) send({ type: "rescan", project_id: id });
  };
  // R3: 受領日 / 発行元 / 表示名の確定。結果は gfp:sources で返る（同じ listener）。
  const updateSnapshot = (snapshotId: string, patch: SnapshotPatch) => {
    const id = activeId();
    if (id != null) send({ type: "update_snapshot", project_id: id, snapshot_id: snapshotId, patch });
  };

  // S2: active プロジェクトの工程の事実と判定（純関数）。
  const activeFacts = createMemo((): PhaseFacts => {
    const id = activeId();
    return (id == null ? null : viewState().facts.get(id)) ?? EMPTY_FACTS;
  });
  const states = createMemo(() => phaseStates(activeFacts()));
  const current = createMemo(() => currentPhase(states()));

  // S3: active プロジェクトの積算 Screen の材料とページキャッシュ。描画要求は project 単位で null を置いて
  // 二重要求を防ぐ（応答で置き換わる）。再試行はキャッシュを消して要求し直す。
  // design 16: active プロジェクトの図面文書（CadTool の図面パネル）。
  const activePlan = createMemo((): PlanView => {
    const id = activeId();
    return (id == null ? null : viewState().plans.get(id)) ?? EMPTY_PLAN;
  });
  const activePages = createMemo((): Map<string, PageEvent | null> => {
    const id = activeId();
    return (id == null ? null : viewState().pages.get(id)) ?? new Map();
  });
  const startPage = (file: string, page: number, retry = false) => {
    const result = beginPage(viewState(), file, page, retry);
    setViewState(result.state);
    if (result.request) sendPane(result.request);
  };
  const requestPage = (file: string, page: number) => startPage(file, page);
  const retryPage = (file: string, page: number) => startPage(file, page, true);

  // S2: 画面 state を native へ通知（楽観更新の後。project 単位）。
  const notifyPane = (currentView = viewState()) => {
    const result = beginPaneSave(currentView);
    setViewState(result.state);
    if (result.request) sendPane({ type: "screen_changed", ...result.request, ...paneStateOf(result.state.shell) });
  };
  const changePane = (patch: Partial<ShellState>) => {
    const next = editPane(viewState(), patch);
    notifyPane(next);
  };
  const selectScreen = (next: ScreenKind) => changePane({ screen: canonicalScreen(next), pinned: true });
  const toggleCompanion = () => {
    changePane({ companionOpen: !shell().companionOpen });
  };
  // 作業場（積算・CAD）が `onAsk` で呼ぶ（「チャットで確認する」「この修正をチャットで頼む」など）。チャットを開き、入力欄が空なら依頼文を入れる。
  // 空でなければ入れない（呼んだ側がそう知らせる）。入力欄には毎回フォーカスする。送信はしない（文を整えてから Enter で送るのは人）。
  // 図面タスクの「チャットに依頼文を入れる」はここを通らない。ProjectWorkflow に渡す `onAskCompanion` が、入力中の文章の末尾に足す。
  // 開く→フォーカスは DOM 更新後（display:none の間は focus できない）なので 1 tick 待つ。
  const askCompanion = (prompt: string) => {
    if (!companionOpen()) toggleCompanion();
    const inserted = input().trim() === "";
    if (inserted) setInput(prompt);
    setTimeout(() => composerEl?.focus(), 0);
    return inserted;
  };
  // 選んだ部材の参照を入力欄へ足す（design 39 単位 3b）。入力中の文章は置き換えず次の行に足し、
  // 空なら閲覧対象を添えた形で入れる（`appendMention`）。送信は人。足したら true、同じ行がすでにあれば false。
  const mentionCompanion = (line: (elsewhere: boolean) => string, document: string | null, standalone: string) => {
    if (!companionOpen()) toggleCompanion();
    const previous = input();
    const next = appendMention(previous, line, document, standalone, currentDocument(activePlan())?.path ?? null);
    setInput(next);
    setTimeout(() => composerEl?.focus(), 0);
    return next !== previous;
  };
  const toggleCompanionSide = () => {
    changePane({ companionSide: shell().companionSide === "right" ? "left" : "right" });
  };
  const [historyContext, setHistoryContext] = createSignal<{projectId:string;sessionId:string|null;revision:number|null} | null>(null);
  const historyRevision = () => historyContext()?.projectId === activeId() && historyContext()?.sessionId === (shell().estimateSessionId ?? null) ? historyContext()?.revision : null;
  // 送信文に、その時点の画面の閲覧対象を添える（積算v2 = 案・STEP・版、CAD = 図面文書・STEP。design 24 / 39）。
  const withScreenContext = (text: string) => {
    const id = activeId();
    if (!id) return text;
    if (screen() === "estimate-v2") return estimateMessage(text,id,shell().estimateSessionId ?? null,shell().estimateStep ?? "documents",historyRevision());
    if (screen() === "cad") return cadMessage(text,id,currentDocument(activePlan())?.path ?? null,shell().cadStep ?? "underlay");
    if (screen() === "delivery") return deliveryMessage(text,id,{
      documentPath: currentDocument(activePlan())?.path ?? null,
      sessionId: resolveDeliverySessionId(activeFacts().sessions, shell().estimateSessionId),
    });
    return text;
  };

  const shellRoute = createMemo(() => shellRouteOf({
    projectId: activeId(),
    screen: screen(),
    boxOpen: boxLocation() != null,
    settingsOpen: settingsOpen(),
  }));

  const renderControlBar = (placement: ChatControlPlacement) => (
    <ChatControlBar
      placement={placement}
      onTogglePlacement={() => setControlPlacement((p) => toggleChatControlPlacement(p))}
      engine={effectiveEngine()}
      busy={activeBusy()}
      state={chat}
      modelValue={pickerValue()}
      modelPending={pendingModel()}
      onModelChange={changeModel}
      permissionMode={permissionModeValue()}
      onPermissionModeChange={changePermissionMode}
      codexPermissionPending={codexPermissionPending()}
      onCodexPermissionChange={(mode) => {
        const project_id = activeId();
        const state = chat.codexPermission;
        if (!project_id || !state || codexPermissionPending()) return;
        setCodexPermissionPending(true);
        send({ type: "set_codex_permission", project_id, conversation_key: state.conversation_key, mode });
      }}
      onCodexRefresh={() => {
        const project_id = activeId();
        const conversation_key = chat.codexPermission?.conversation_key;
        if (!project_id || !conversation_key || chat.codexSettingsRequest) return;
        const request_id = requestId();
        setChat(s => { s.codexSettingsRequest = request_id; s.codexSettingsError = null; });
        send({ type: "codex_config", project_id, conversation_key, request_id });
        setTimeout(() => {
          if (chat.codexSettingsRequest !== request_id) return;
          setChat(s => { s.codexSettingsRequest = null; s.codexSettingsError = "設定を取得できませんでした。再試行してください。"; });
        }, 35_000);
      }}
      onCodexSelection={(model, effort) => {
        const project_id = activeId();
        const conversation_key = chat.codexPermission?.conversation_key;
        if (!project_id || !conversation_key || chat.codexSettingsRequest) return;
        const request_id = requestId();
        setChat(s => { s.codexSettingsRequest = request_id; s.codexSettingsError = null; });
        send({ type: "set_codex_selection", project_id, conversation_key, model, effort, request_id });
        setTimeout(() => {
          if (chat.codexSettingsRequest !== request_id) return;
          setChat(s => {
            s.codexSettingsRequest = null;
            s.codexSettingsError = "設定変更の結果を確認できませんでした。表示を確認して再試行してください。";
          });
        }, 30_000);
      }}
      agyConfig={agyConfig()}
      onAgyConfigChange={(config_id, value) => {
        const project_id = activeId();
        if (!project_id) return;
        send({ type: "set_agy_config", project_id, config_id, value, request_id: requestId() });
      }}
    />
  );

  return (
    <>
    <AppSettings open={settingsOpen()} state={settings()} onClose={() => setSettingsOpen(false)} onSave={engine => requestSettings(engine)} onReload={() => requestSettings()}
      storage={<DriveSettings open={settingsOpen()} onChanged={()=>setBoxLocation(undefined)} />}
      integrations={<CreoSettings open={settingsOpen()} projectId={activeId()} projectName={activeName()} />}
      tools={<ToolStatus mcp={{auth:mcpAuth(),live:gfpMcpStatus(chat.header),pending:mcpPending()}} planLive={gfpPlanMcpStatus(chat.header)} onMcpLogin={mcpLogin} onMcpLogout={mcpLogout} />}
      theme={theme()} onTheme={saveTheme} onAppearance={() => {
        setSettingsOpen(false);
        if (appearanceOpen()) postAppearanceWindow({type:"open"});
        else setAppearanceOpen(true);
      }} />
    <CaseOpenDialog state={boxOpen()} onClose={()=>setBoxOpen({pending:false})} onConvert={()=>requestCase({path:boxOpen().path,name:boxOpen().name,fingerprint:boxOpen().fingerprint,convert:true})} />
    <AppearanceEditor ready={settings().installed != null} onPresetTheme={saveTheme} theme={theme()} themeSaving={settings().themePending != null} themeError={settings().themeError} onTheme={saveTheme}
      open={appearanceOpen()} onOpen={() => setAppearanceOpen(true)} onClose={() => setAppearanceOpen(false)} />
    <AppShell
      companionSide={companionSide()}
      route={shellRoute()}
      scene={sceneOf(shellRoute())}
      onSelectRail={rail => {
        if (rail === "cases") {
          setSettingsOpen(false);
          setBoxLocation(undefined);
        } else if (rail === "drive") {
          setSettingsOpen(false);
          setBoxLocation({ id: "drive:", name: "Box Drive" });
        } else if (rail === "settings") {
          setSettingsOpen(true);
        }
      }}
      header={
        <AppHeader
          projectName={activeName()}
          screen={screen()}
          states={states()}
          current={current()}
          onScreenChange={next => { setBoxLocation(undefined); selectScreen(next); }}
          companionSide={companionSide()}
          onToggleCompanionSide={toggleCompanionSide}
        />
      }
      sidebar={
        <Sidebar
          onBrowseBox={setBoxLocation}
          rows={rows()}
          activeId={activeId()}
          busy={busy()}
          confirmRemoveId={confirmRemoveId()}
          onCreateProject={createProject}
          onCancelCreate={() => setPickedCaseDir(null)}
          onSettings={() => setSettingsOpen(true)}
          pickedCaseDir={pickedCaseDir()}
          onPickCaseDir={pickCaseDir}
          onRelinkCaseDir={relinkCaseDir}
          onSwitch={id => { setBoxLocation(undefined); switchTo(id); }}
          onRemoveClick={onRemoveClick}
          onRename={(id, name) => send({ type: "rename", project_id: id, name })}
          mcp={{ auth: mcpAuth(), live: gfpMcpStatus(chat.header), pending: mcpPending() }}
          planLive={gfpPlanMcpStatus(chat.header)}
          onMcpLogin={mcpLogin}
          onMcpLogout={mcpLogout}
        />
      }
      stage={
        // 案件ホーム → ツール作業場 → 既存の資料・積算工程。同じ Project ID を維持する。
        // 会話は Screen ではなくチャットパネル（Companion）へ引っ越した。project が無ければ空状態。
        <>
        <DisclaimerBanner
          accepted={
            disclaimerAccepted() ||
            (typeof window !== "undefined" &&
              typeof window.ipc?.postMessage === "function" &&
              settings().installed == null)
          }
          onAccept={handleAcceptDisclaimer}
        />
        <Show when={boxLocalPath()?.projectId === activeId() && !boxLocation()}><p class="box-local-path">案件フォルダ: {boxLocalPath()?.path} <button onClick={() => setBoxLocalPath(undefined)}>閉じる</button></p></Show>
        <Show when={boxLocation()}>{folder => <BoxDiscovery folder={folder()} onClose={() => setBoxLocation(undefined)} onOpenCase={openBoxCase} opening={boxOpen()} />}</Show>
        <div style={{display: boxLocation() ? "none" : "contents"}}>
        <Show
          when={activeId() != null}
          fallback={
            <p class="stage-empty">
              左のサイドバーでプロジェクトを選ぶか、案件フォルダを選んで新しく作ってください。
            </p>
          }
        >
          <Show when={viewState().paneErrors.get(activeId() ?? "")}>
            <p class="sources-error" role="alert">画面設定を保存できませんでした: {viewState().paneErrors.get(activeId() ?? "")} <button onClick={() => notifyPane()}>再試行</button></p>
          </Show>
          <Show when={activeFacts().store_error}>
            <p class="sources-error" role="alert">案件情報の一部を読み込めませんでした: {activeFacts().store_error}</p>
          </Show>
          <div style={{display:["project", "cad", "estimate-v2"].includes(screen()) ? "contents" : "none"}}>
            <ProjectWorkflow projectId={activeId()} projectName={activeName()} screen={screen()} sources={activeSources()} pages={activePages()} plan={activePlan()} facts={activeFacts()}
              onNavigate={selectScreen}
              onOpenEstimateSession={id => changePane({ screen: "estimate-v2", pinned: true, estimateSessionId: id })}
              onRenderPage={requestPage} onRetryPage={retryPage} onAsk={askCompanion} onAskCompanion={prompt => {
              if (!companionOpen()) toggleCompanion();
              setInput(previous => previous.trim() ? `${previous}\n\n${prompt}` : prompt);
              setTimeout(() => composerEl?.focus(), 0);
            }} renderEstimate={workTasks => <EstimateWorkspace workTasks={workTasks} projectId={activeId()!} projectName={activeName() ?? ""}
              sessionId={shell().estimateSessionId ?? null} step={shell().estimateStep ?? "documents"} sources={activeSources()}
              onSession={id => changePane({estimateSessionId:id})}
              onHistory={revision => setHistoryContext({projectId:activeId()!,sessionId:shell().estimateSessionId ?? null,revision})}
              onStep={step => changePane({estimateStep:step})} onAsk={askCompanion}
              onOpenCadQuantities={() => changePane({ screen: "cad", pinned: true, cadStep: "quantities" })}
              onOpenDelivery={() => selectScreen("delivery")} />}
              renderCad={workTasks => <CadWorkspace workTasks={workTasks} projectId={activeId()!} projectName={activeName() ?? ""} plan={activePlan()} sources={activeSources()}
                pages={activePages()} onRenderPage={requestPage} onRetryPage={retryPage}
                step={shell().cadStep ?? "underlay"} onStep={step => changePane({cadStep:step})} onAsk={askCompanion} onMention={mentionCompanion}
                onRescanSources={rescanSources}
                onOpenEstimateQuantities={() => changePane({ screen: "estimate-v2", pinned: true, estimateStep: "quantities" })}
                onOpenDelivery={() => selectScreen("delivery")} />} />
          </div>
          <Show when={packageEntry()}>{entry => <PackageEntry entry={entry()} projectName={activeName() ?? ""} onNavigate={selectScreen} />}</Show>
          <Show when={screen() === "sources"}>
            <SourcesScreen sources={activeSources()} onRescan={rescanSources} onUpdateSnapshot={updateSnapshot} />
          </Show>
          <Show when={screen() === "delivery"}>
            <DeliveryScreen
              projectId={activeId()!}
              projectName={activeName() ?? ""}
              plan={activePlan()}
              facts={activeFacts()}
              selectedSessionId={shell().estimateSessionId ?? null}
              onSelectSession={id => changePane({ estimateSessionId: id })}
              onOpenCadExport={() => changePane({ screen: "cad", pinned: true, cadStep: "export" })}
              onOpenEstimateReview={id => changePane({ screen: "estimate-v2", pinned: true, estimateStep: "review", ...(id ? { estimateSessionId: id } : {}) })}
              onAsk={askCompanion}
            />
          </Show>
        </Show>
        </div>
        </>
      }
      companion={
        <Companion open={companionOpen()} busy={activeBusy()} onToggle={toggleCompanion}>
          {/* チャットは **unmount せず display:none で隠す**（Companion 側の規律）。 */}
          <div class="companion-chat" data-control-placement={controlPlacement()}>
            <div class="conversation-toolbar">
              <select
                class="echoes-model-select conversation-agent-select"
                aria-label="使用する Agent"
                title="使用する Agent（変更は次の送信から新しい会話で適用）"
                value={settings().engine ?? activeEngine()}
                disabled={settings().pending != null}
                onChange={(e) => requestSettings(e.currentTarget.value as EngineId)}
              >
                <For each={ENGINE_IDS}>
                  {(engine) => (
                    <option value={engine}>
                      {engineLabel(engine)}
                    </option>
                  )}
                </For>
              </select>
              <NewConversation projectId={activeId()} busy={activeBusy()}
                conversationKey={projects().find(p => p.id === activeId())?.conversation_key ?? "legacy"} send={send} />
              <ConversationHistory projectId={activeId()} engine={activeEngine()} send={send} />
              <span class="chat-head-right">
                <Show when={chat.cost != null}>
                  <span class="echoes-cost">${chat.cost!.toFixed(4)}</span>
                </Show>
                <Show when={ctxPct(chat.contextTokens, chat.contextWindow) !== null}>
                  {(() => {
                    const pct = () => ctxPct(chat.contextTokens, chat.contextWindow);
                    return (
                      <span
                        class={["echoes-context", { warn: (pct() ?? 0) >= 60, crit: (pct() ?? 0) >= 85 }]}
                        title={`会話の容量 ${chat.contextTokens?.toLocaleString()} / ${chat.contextWindow?.toLocaleString()} tokens`}
                      >
                        <span class="echoes-context-bar">
                          <span class="echoes-context-fill" style={{ width: `${pct()}%` }} />
                        </span>
                        <span class="echoes-context-pct">{pct()}%</span>
                      </span>
                    );
                  })()}
                </Show>
              </span>
            </div>
            <Show when={settings().engine && settings().engine !== activeEngine()}>
              <p class="ai-switch-note">{activeBusy() ? "処理が終わった後、次の送信から" : "次の送信から"} {engineLabel(settings().engine)} で新しい会話を始めます。</p>
            </Show>
            <Show when={settings().error}><p class="sources-error" role="alert">{settings().error}</p></Show>
            <Show when={controlPlacement() === "header"}>
              {renderControlBar("header")}
            </Show>
            <ChatLog
              busy={activeBusy()}
              state={chat}
              logRef={(el) => (logEl = el)}
              engine={activeEngine()}
              modelValue={pickerValue()}
              modelPending={pendingModel()}
              onModelChange={changeModel}
              permissionMode={permissionModeValue()}
              onPermissionModeChange={changePermissionMode}
              onPermissionDecide={decidePermission}
              onCodexRespond={(requestId, response) => {
                const project_id = codexRequestProject();
                if (!project_id || project_id !== activeId()) return;
                if (!chat.codexRequests.some(req => req.request_id === requestId)) return;
                if (chat.codexSending.includes(requestId)) return;
                setChat(s => { s.codexSending.push(requestId); delete s.codexErrors[requestId]; });
                send({ type: "respond_codex", project_id, request_id: requestId, response });
              }}
            />
            {/* Codex 本体の送信待ちの列（host が出す会話だけ、design 12）。 */}
            <Show when={chat.codexQueue}>{queue => (
              <CodexQueuePanel queue={queue()} busy={!!chat.codexInput} edits={chat.codexQueueEdits}
                edit={(id, text) => setChat(s => {
                  if (text === undefined) delete s.codexQueueEdits[id]; else s.codexQueueEdits[id] = text;
                })}
                act={(action, text) => {
                  const sent = sendCodexInput(action, text) != null;
                  if (sent && action.kind === "update" && typeof action.id === "string") {
                    const id = action.id;
                    setChat(s => { delete s.codexQueueEdits[id]; });
                  }
                  return sent;
                }} />
            )}</Show>
            <Show when={chat.codexInput?.status === "failed"}>
              <div class="codex-queue" role="status">
                <div>{chat.codexInput?.error}</div>
                <Show when={chat.codexInput?.text}>
                  <button disabled={!!input().trim() || images.attachments().length > 0} onClick={() => {
                    if (input().trim() || images.attachments().length) return;
                    setInput(chat.codexInput?.text ?? "");
                    images.restore(chat.codexInput?.images ?? []);
                    setChat(s => { s.codexInput = null; });
                    composerEl?.focus();
                  }}>入力を戻す</button>
                </Show>
                <button onClick={() => setChat(s => { s.codexInput = null; })}>閉じる</button>
              </div>
            </Show>
            <Show when={interrupt()?.error}><p class="chat-stop-error" role="alert">{interrupt()?.error}</p></Show>
            <Composer
              onStop={(activeEngine() === "codex" || activeEngine() === "agy") && activeBusy() ? stopResponse : undefined}
              stopDisabled={activeEngine() === "codex" ? (!chat.codexQueue?.turn_id || (!!chat.codexInput && chat.codexInput.status === "sending")) : false}
              stopping={!!interrupt() && !interrupt()?.error}
              value={input()}
              busy={activeBusy() || settings().pending != null || settings().engine == null}
              onInput={setInput}
              onSend={doSend}
              inputRef={(el) => (composerEl = el)}
              images={chat.codexQueue || effectiveEngine() === "agy" ? images : undefined}
              queue={chat.codexQueue && activeBusy() ? {
                disabled: !input().trim() || !chat.codexQueue.ready || !!chat.codexInput,
                onQueue: queueInput,
              } : undefined}
              controls={
                <Show when={controlPlacement() === "composer"}>
                  {renderControlBar("composer")}
                </Show>
              }
            />
          </div>
        </Companion>
      }
    />
    </>
  );
}
