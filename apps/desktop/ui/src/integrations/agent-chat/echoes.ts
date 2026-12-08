import { basename } from "../../shared/path";
import type {
  CodexConfigView,
  CodexPermission,
  CodexQueueView,
  ConversationEvent as EchoesEvent,
  McpServerStatus,
  PlanEntry,
  Request as ProtocolCodexRequest,
} from "@chronista-club/agent-chat/protocol";

export type { CodexPermission, EchoesEvent, McpServerStatus, PlanEntry };
export interface CodexPermissionState {
  conversation_key: string; selected: CodexPermission; effective: CodexPermission | null; error: string | null;
}
/** `can_remember` を欠く旧イベントも受けられるよう、生成型 `Request` から optional 化する。 */
export type CodexRequest = Omit<ProtocolCodexRequest, "can_remember"> & { can_remember?: boolean };
export type CodexResponse = { behavior: "allow" | "allow_session" | "deny" | "cancel" } | { behavior: "answer"; answers: Record<string, string[]> };

export function canAllowForSession(r: CodexRequest): boolean {
  return r.kind === "mcp_approval" && r.can_accept && r.can_remember === true;
}


export interface PermissionRequest {
  request_id: string;
  tool_name: string;
  display_name?: string;
  description?: string;
  input: unknown;
  suggestions?: unknown[];
  tool_use_id?: string;
}

export type PermissionDecision =
  | { behavior: "allow"; updated_permissions?: unknown[] }
  | { behavior: "deny"; message: string };


export type PermissionMode =
  | "default"
  | "acceptEdits"
  | "plan"
  | "auto"
  | "bypassPermissions"
  | "dontAsk";

export const DEFAULT_PERMISSION_MODE: PermissionMode = "auto";

export const PERMISSION_MODE_OPTIONS: {
  mode: PermissionMode;
  label: string;
  hint: string;
}[] = [
  { mode: "default", label: "manual mode", hint: "危険な操作のたびに確認する（CC の default）" },
  { mode: "acceptEdits", label: "accept edits", hint: "ファイル編集と一般的なファイル操作を自動承認" },
  { mode: "plan", label: "plan mode", hint: "実行せず計画だけ立てる" },
  { mode: "auto", label: "auto mode", hint: "安全性を自動判定して危険なものだけ確認（既定）" },
  { mode: "bypassPermissions", label: "bypass permissions", hint: "確認しない（自分のマシンでのみ）" },
  { mode: "dontAsk", label: "don't ask", hint: "確認せず、承認が要るものは自動で拒否" },
];

export function permissionModeLabel(mode: string | null): string {
  return PERMISSION_MODE_OPTIONS.find((o) => o.mode === mode)?.label ?? (mode ?? "");
}

export function sessionScopedSuggestions(req: PermissionRequest): unknown[] | null {
  const src = req.suggestions ?? [];
  const scoped = src
    .filter((x): x is Record<string, unknown> => !!x && typeof x === "object")
    .filter((x) => x.type === "addRules")
    .map((x) => ({ ...x, destination: "session" }));
  return scoped.length > 0 ? scoped : null;
}

export const GFP_MCP_SERVER_PREFIX = "gfp-estimate";

export interface McpAuthEvent {
  error?: string | null;
  local_binary?: string | null;
  local_version?: string | null;
  local_version_ok?: boolean | null;
  local_plan_binary?: string | null;
}

export interface McpRowState {
  auth: McpAuthEvent | null;
  live: string | null;
}

export function mcpRowLabel(m: McpRowState): string {
  if (m.auth == null) return "状態を確認中…";
  if (!m.auth.local_binary)
    return "gfp-estimate が見つかりません（cargo build -p gfp-estimate → 次の送信で再探索）";
  if (m.auth.local_version_ok === false)
    return `ローカル・版が違います（gfp-estimate ${m.auth.local_version ?? "?"}）`;
  switch (m.live) {
    case "connected":
      return "ローカル・接続中";
    case "failed":
      return "ローカル・起動に失敗（ログを確認）";
    case "disconnected":
    case null:
      return "ローカル（次の送信で接続）";
    default:
      return `ローカル・${m.live}`;
  }
}

export function mcpDotClass(m: McpRowState): "ok" | "ng" | "" {
  if (m.auth == null) return "";
  if (!m.auth.local_binary) return "ng";
  if (m.auth.local_version_ok === false) return "ng";
  if (m.live === "connected") return "ok";
  if (m.live === "failed") return "ng";
  return "";
}

export const GFP_PLAN_MCP_SERVER = "gfp-plan";

export function gfpPlanMcpStatus(header: ChatState["header"]): string | null {
  const s = header?.mcp?.find((m) => m.name === GFP_PLAN_MCP_SERVER);
  return s ? s.status : null;
}

export function planRowLabel(auth: McpAuthEvent | null, live: string | null): string {
  if (auth == null) return "状態を確認中…";
  if (!auth.local_plan_binary)
    return "gfp-plan が見つかりません（cargo build -p cad-plan → 次の送信で再探索）";
  switch (live) {
    case "connected":
      return "ローカル・接続中";
    case "failed":
      return "ローカル・起動に失敗（ログを確認）";
    case "disconnected":
    case null:
      return "ローカル（案件フォルダを紐付けた会話で接続）";
    default:
      return `ローカル・${live}`;
  }
}

export function planDotClass(auth: McpAuthEvent | null, live: string | null): "ok" | "ng" | "" {
  if (auth == null) return "";
  if (!auth.local_plan_binary) return "ng";
  if (live === "connected") return "ok";
  if (live === "failed") return "ng";
  return "";
}

export function gfpMcpStatus(header: ChatState["header"]): string | null {
  const s = header?.mcp?.find((m) => m.name === GFP_MCP_SERVER_PREFIX);
  return s ? s.status : null;
}

export interface EchoesEnvelope {
  project_id: string;
  event: EchoesEvent;
}

export type EngineId = "claude" | "codex" | "agy";

export type ChatControlPlacement = "composer" | "header";

export const DEFAULT_CHAT_CONTROL_PLACEMENT: ChatControlPlacement = "composer";

export function toggleChatControlPlacement(
  current: ChatControlPlacement,
): ChatControlPlacement {
  return current === "composer" ? "header" : "composer";
}

export const ENGINE_IDS: readonly EngineId[] = ["claude", "codex", "agy"] as const;

export function engineLabel(engine: EngineId | string | null | undefined): string {
  switch (engine) {
    case "codex":
      return "Codex";
    case "agy":
      return "Gemini";
    case "claude":
    default:
      return "Claude";
  }
}

export interface AgyConfigChoice {
  value: string;
  name: string;
  description?: string;
}

export interface AgyConfigOption {
  id: string;
  name: string;
  current_value: string;
  choices: AgyConfigChoice[];
}

export interface AgyConfigView {
  options: AgyConfigOption[];
  error?: string | null;
}

export interface AgyConfigEvent {
  project_id: string;
  request_id?: string | null;
  config: AgyConfigView;
}

export interface StopTurnEvent {
  project_id: string;
  request_id?: string | null;
  error?: string | null;
}

export function agyOptionLabel(id: string, fallbackName: string): string {
  switch (id) {
    case "model":
      return "モデル";
    case "thought_level":
      return "思考の深さ";
    case "mode":
      return "進め方";
    default:
      return fallbackName;
  }
}

export function agyChoiceLabel(optionId: string, value: string, fallbackName: string): string {
  if (optionId === "thought_level") {
    switch (value) {
      case "low":
        return "軽め";
      case "medium":
        return "標準";
      case "high":
        return "じっくり";
      case "xhigh":
        return "最大";
    }
  }
  if (optionId === "mode") {
    switch (value) {
      case "default":
        return "通常";
      case "accept-edits":
        return "編集を自動承認";
      case "auto":
        return "自動";
      case "plan":
        return "計画してから実行";
    }
  }
  return fallbackName;
}

export interface ProjectMeta {
  conversation_key?: string | null;
  id: string;
  /** 表示名（cad-core Project.name。人が付ける・rename 可）。 */
  name: string;
  last_active_ms: number;
  engine?: EngineId;
  model?: string | null;
  available?: boolean;
}

export interface SessionsEvent {
  active_project_id: string;
  projects: ProjectMeta[];
}

export interface Row {
  id: string;
  name: string;
  lastActiveMs: number;
  engine: EngineId;
  available: boolean;
}


export type ModelAlias = "opus" | "fable" | "sonnet" | "haiku";

export const DEFAULT_MODEL_ALIAS: ModelAlias = "opus";

export const MODEL_OPTIONS: { alias: ModelAlias; label: string }[] = [
  { alias: "opus", label: "Opus 5" },
  { alias: "fable", label: "Fable 5" },
  { alias: "sonnet", label: "Sonnet 5" },
  { alias: "haiku", label: "Haiku 4.5" },
];

export function modelIdToAlias(modelId: string | undefined | null): ModelAlias | null {
  if (!modelId) return null;
  for (const { alias } of MODEL_OPTIONS) {
    if (modelId.startsWith(`claude-${alias}-`) || modelId === alias) return alias;
  }
  return null;
}


export type Block =
  | { kind: "notice"; text: string }
  | { kind: "text"; text: string; itemId?: string }
  | { kind: "thinking"; text: string; at?: number }
  | {
      kind: "tool";
      id: string;
      name: string;
      summary: string;
      done: boolean;
      error: boolean;
      input?: unknown;
      result: string;
      fullPath?: string;
      at?: number;
      doneAt?: number;
    };

export type ToolBlock = Extract<Block, { kind: "tool" }>;

export type Turn =
  | { role: "user"; text: string }
  | { role: "assistant"; blocks: Block[] };

export interface ChatState {
  codexPermission: CodexPermissionState | null;
  codexConfig: CodexConfigView | null;
  codexSettingsRequest: string | null;
  codexSettingsError: string | null;
  codexQueue: CodexQueueView | null;
  codexQueueEdits: Record<string, string>;
  codexInput: CodexInput | null;
  codexRequests: CodexRequest[];
  codexSending: string[];
  codexErrors: Record<string, string>;
  header: { model?: string; sessionId?: string; mcp?: McpServerStatus[] } | null;
  turns: Turn[];
  plan: PlanEntry[];
  streaming: boolean;
  cost: number | null;
  contextTokens: number | null;
  contextWindow: number | null;
  pendingPermissions: PermissionRequest[];
  permissionMode: string | null;
}

export interface CodexInput {
  id: string;
  text: string;
  images: { media_type: string; data: string }[];
  status: "sending" | "failed";
  error: string | null;
}

export function emptyChatState(): ChatState {
  return {
    codexPermission: null,
    codexConfig: null, codexSettingsRequest: null, codexSettingsError: null,
    codexQueue: null, codexQueueEdits: {}, codexInput: null,
    codexRequests: [], codexSending: [], codexErrors: {},
    header: null,
    turns: [],
    plan: [],
    streaming: false,
    cost: null,
    contextTokens: null,
    contextWindow: null,
    pendingPermissions: [],
    permissionMode: null,
  };
}

export function permissionInputBody(req: PermissionRequest): string {
  const rec =
    req.input && typeof req.input === "object" ? (req.input as Record<string, unknown>) : {};
  if (typeof rec.command === "string") return rec.command;
  if (req.input == null) return "";
  try {
    return JSON.stringify(req.input, null, 2);
  } catch {
    return String(req.input);
  }
}

export function denyMessage(): string {
  return "ユーザーがこの操作を拒否しました。別の手段を検討するか、なぜこの操作が必要かを説明してください。";
}

export function dropPermission(s: ChatState, requestId: string): void {
  s.pendingPermissions = s.pendingPermissions.filter((p) => p.request_id !== requestId);
}

function currentAssistantTurn(s: ChatState): Extract<Turn, { role: "assistant" }> {
  const last = s.turns[s.turns.length - 1];
  if (last && last.role === "assistant") return last;
  const turn: Extract<Turn, { role: "assistant" }> = { role: "assistant", blocks: [] };
  s.turns.push(turn);
  return turn;
}

export function foldInto(s: ChatState, ev: EchoesEvent): void {
  if (ev.kind === "error" || ev.kind === "replay_start" || ev.kind === "turn_completed") {
    s.codexRequests = []; s.codexSending = []; s.codexErrors = {};
  }
  switch (ev.kind) {
    case "codex_permission_state":
      s.codexPermission = {conversation_key:ev.conversation_key, selected:ev.selected, effective:ev.effective, error:ev.error};
      break;
    case "codex_queue":
      if (ev.queue && !ev.request_id) s.codexQueue = ev.queue;
      if (ev.request_id && s.codexInput?.id === ev.request_id) {
        if (ev.error) { s.codexInput.status = "failed"; s.codexInput.error = ev.error; }
        else s.codexInput = null;
      }
      break;
    case "engine_exited":
      s.streaming = false;
      s.pendingPermissions = [];
      if (s.codexQueue) { s.codexQueue.ready = false; s.codexQueue.turn_id = null; }
      break;
    case "codex_config":
      if (ev.request_id && ev.request_id !== s.codexSettingsRequest) break;
      if (!ev.request_id) {
        if (ev.config) s.codexConfig = ev.config;
        s.codexSettingsError = ev.error;
      }
      if (ev.request_id) {
        s.codexSettingsRequest = null;
        s.codexSettingsError = ev.error;
      }
      break;
    case "codex_permission_applied":
      if (s.codexPermission) s.codexPermission.effective = ev.mode;
      break;
    case "codex_requests":
      s.codexRequests = ev.requests;
      s.codexSending = s.codexSending.filter(id => ev.requests.some(r => r.request_id === id));
      s.codexErrors = Object.fromEntries(Object.entries(s.codexErrors).filter(([id]) => ev.requests.some(r => r.request_id === id)));
      break;
    case "codex_response":
      s.codexSending = s.codexSending.filter(id => id !== ev.request_id);
      if (ev.error) s.codexErrors[ev.request_id] = ev.error;
      else { s.codexRequests = s.codexRequests.filter(r => r.request_id !== ev.request_id); delete s.codexErrors[ev.request_id]; }
      break;
    case "replay_start":
      s.codexPermission = null;
      s.codexConfig = null; s.codexSettingsRequest = null; s.codexSettingsError = null;
      s.codexQueue = null; s.codexQueueEdits = {}; s.codexInput = null;
      // 冪等 replay: 会話をクリアしてから後続を畳み直す（再接続の二重化を防ぐ）。
      // plan / ゲージ / model バッジ / cost も turn 構造ごとリセットする（spec §2）。
      // active フィルタの内側で呼ばれるため、active cwd の replay だけが state を消す。
      s.turns = [];
      s.plan = [];
      s.streaming = false;
      s.cost = null;
      s.header = null;
      s.contextTokens = null;
      s.contextWindow = null;
      s.pendingPermissions = [];
      break;

    case "replay_end":
      s.streaming = ev.in_flight;
      break;

    case "user_message":
      s.turns.push({ role: "user", text: ev.text });
      break;

    case "session_init":
      s.header = { model: ev.model, sessionId: ev.session_id, mcp: ev.mcp_servers ?? [] };
      break;

    case "message_chunk": {
      s.streaming = true;
      const turn = currentAssistantTurn(s);
      const last = turn.blocks[turn.blocks.length - 1];
      if (last && last.kind === "text") last.text += ev.text;
      else turn.blocks.push({ kind: "text", text: ev.text });
      break;
    }

    case "codex_message": {
      s.streaming = true;
      const last = s.turns[s.turns.length - 1];
      const block =
        last?.role === "assistant"
          ? last.blocks.find((b): b is Extract<Block, { kind: "text" }> => b.kind === "text" && b.itemId === ev.item_id)
          : undefined;
      if (block) block.text = ev.append ? block.text + ev.text : ev.text;
      else if (ev.text) currentAssistantTurn(s).blocks.push({ kind: "text", text: ev.text, itemId: ev.item_id });
      break;
    }

    case "thought_chunk": {
      s.streaming = true;
      const turn = currentAssistantTurn(s);
      const last = turn.blocks[turn.blocks.length - 1];
      if (last && last.kind === "thinking") last.text += ev.text;
      else turn.blocks.push({ kind: "thinking", text: ev.text });
      break;
    }

    case "tool_call": {
      if (ev.name === "error" && ev.input && typeof ev.input === "object"
        && "type" in ev.input && ev.input.type === "error"
        && "message" in ev.input && typeof ev.input.message === "string") {
        currentAssistantTurn(s).blocks.push({ kind: "notice", text: ev.input.message });
        break;
      }
      const turn = currentAssistantTurn(s);
      const { summary, fullPath } = toolSummary(ev.name, ev.input);
      turn.blocks.push({
        kind: "tool",
        id: ev.id,
        name: ev.name,
        summary,
        fullPath,
        input: ev.input,
        done: false,
        error: false,
        result: "",
      });
      break;
    }

    case "tool_call_update": {
      // tool_use_id 一致の tool 行を done 化。全 turn を後方から走査する
      // （直近 turn の末尾にあることが多いが、確実性のため全体を見る）。
      const t = findToolBlock(s, ev.tool_use_id);
      if (t) {
        t.done = true;
        t.error = ev.is_error ?? false;
        t.result = ev.content;
      }
      break;
    }

    case "plan":
      s.plan = ev.entries;
      break;

    case "turn_completed":
      s.streaming = false;
      if (ev.cost_usd != null) s.cost = (s.cost ?? 0) + ev.cost_usd;
      // 欠落 turn（engine が値を運ばない版）では前値を保つ — ゲージが点滅しないように。
      s.contextTokens = ev.context_tokens ?? s.contextTokens;
      s.contextWindow = ev.context_window ?? s.contextWindow;
      break;

    case "notice":
      currentAssistantTurn(s).blocks.push({ kind: "notice", text: ev.message });
      break;

    case "mcp_status":
      if (s.header) {
        s.header.mcp ??= [];
        const server = s.header.mcp.find(m => m.name === ev.server);
        if (server) server.status = ev.status;
        else s.header.mcp.push({name: ev.server, status: ev.status});
      }
      break;

    case "error":
      if (s.codexPermission) s.codexPermission.effective = null;
      s.streaming = false;
      s.pendingPermissions = [];
      currentAssistantTurn(s).blocks.push({
        kind: "text",
        text: `⚠️ ${ev.message}`,
      });
      break;

    case "permission_request": {
      if (s.pendingPermissions.some((p) => p.request_id === ev.request_id)) break;
      const { kind: _kind, ...req } = ev;
      s.pendingPermissions.push(req);
      break;
    }

    case "permission_cancelled":
      dropPermission(s, ev.request_id);
      break;

    case "permission_mode":
      s.permissionMode = ev.mode;
      break;
  }
}

function findToolBlock(
  s: ChatState,
  toolUseId: string,
): Extract<Block, { kind: "tool" }> | undefined {
  for (let i = s.turns.length - 1; i >= 0; i--) {
    const turn = s.turns[i];
    if (turn.role !== "assistant") continue;
    for (let j = turn.blocks.length - 1; j >= 0; j--) {
      const b = turn.blocks[j];
      if (b.kind === "tool" && b.id === toolUseId) return b;
    }
  }
  return undefined;
}


function asRecord(input: unknown): Record<string, unknown> {
  return input && typeof input === "object" ? (input as Record<string, unknown>) : {};
}

function firstLine(text: string, limit = 80): string {
  const line = text.split("\n", 1)[0] ?? "";
  return line.length > limit ? line.slice(0, limit) + "…" : line;
}

export function headLine(s: string): string | null {
  const t = s.split("\n").find((l) => l.trim().length > 0);
  return t ? t.trim() : null;
}

export function shortenPath(p: string): string {
  const seg = p.split(/[\\/]/).filter((s) => s.length > 0);
  return seg.length <= 2 ? seg.join("/") : seg.slice(-2).join("/");
}

export function toolOneLiner(name: string, input: unknown): string | null {
  if (typeof input === "string") return headLine(input);
  if (input === null || typeof input !== "object") return null;
  const rec = input as Record<string, unknown>;
  const str = (k: string): string | null => {
    const v = rec[k];
    return typeof v === "string" && v.trim().length > 0 ? v.trim() : null;
  };
  switch (name) {
    case "Bash":
    case "run_command": {
      const s = str("description") ?? str("toolSummary") ?? str("command") ?? str("CommandLine");
      return s ? headLine(s) : null;
    }
    case "Edit":
    case "Write":
    case "Read":
    case "read_file":
    case "edit_file":
    case "write_file": {
      const p = str("file_path") ?? str("Path") ?? str("path");
      return p ? shortenPath(p) : null;
    }
    case "NotebookEdit": {
      const p = str("notebook_path") ?? str("file_path");
      return p ? shortenPath(p) : null;
    }
    case "Grep":
    case "Glob":
      return str("pattern");
    case "TodoWrite":
    case "update_steps":
      return "plan 更新";
    case "Task":
    case "Agent":
    case "invoke_subagent": {
      const s = str("description") ?? str("Role") ?? str("prompt") ?? str("Prompt");
      return s ? headLine(s) : null;
    }
    case "Skill":
      return str("skill");
    case "WebFetch":
      return str("url");
    case "WebSearch":
    case "search_web":
      return str("query");
    default: {
      const filePath = str("file_path") ?? str("Path") ?? str("pdf_path");
      if (filePath) return shortenPath(filePath);
      const explicit = str("toolSummary") ?? str("description") ?? str("project_name") ?? str("query");
      if (explicit) return headLine(explicit);
      for (const v of Object.values(rec)) {
        if (typeof v === "string" && v.trim().length > 0) return headLine(v);
      }
      return null;
    }
  }
}

export function toolSummary(
  name: string,
  input: unknown,
): { summary: string; fullPath?: string } {
  const rec = asRecord(input);
  const str = (k: string): string => (typeof rec[k] === "string" ? (rec[k] as string) : "");
  switch (name) {
    case "Bash":
      return { summary: firstLine(str("description") || str("command")) };
    case "Read":
    case "Edit":
    case "Write":
    case "NotebookEdit": {
      const path = str("file_path") || str("notebook_path");
      return { summary: shortenPath(path) || basename(path), fullPath: path || undefined };
    }
    case "Grep":
    case "Glob":
      return { summary: str("pattern") };
    case "TodoWrite":
      return { summary: "plan 更新" };
    case "Task":
    case "Agent":
      return { summary: firstLine(str("description") || str("prompt")) };
    default: {
      const liner = toolOneLiner(name, input);
      if (liner) return { summary: firstLine(liner) };
      return { summary: firstLine(JSON.stringify(input)) };
    }
  }
}

export function formatToolInput(input: unknown): string | null {
  if (input === undefined || input === null) return null;
  if (typeof input === "string") return input.length > 0 ? input : null;
  try {
    const s = JSON.stringify(input, null, 2);
    if (!s || s === "{}" || s === "[]") return null;
    return s;
  } catch {
    return String(input);
  }
}

export function formatToolResult(result: string | undefined): string | null {
  if (result === undefined || result === null) return null;
  return result.length > 0 ? result : null;
}

export type ToolRunRole =
  | { role: "single" }
  | { role: "head"; run: ToolBlock[] }
  | { role: "member" };

export function classifyToolRun(blocks: Block[], idx: number): ToolRunRole {
  const it = blocks[idx];
  if (!it || it.kind !== "tool") return { role: "single" };
  const name = it.name;
  let start = idx;
  while (start - 1 >= 0) {
    const p = blocks[start - 1];
    if (p.kind !== "tool" || p.name !== name) break;
    start--;
  }
  let end = idx;
  while (end + 1 < blocks.length) {
    const n = blocks[end + 1];
    if (n.kind !== "tool" || n.name !== name) break;
    end++;
  }
  if (end - start + 1 < 2) return { role: "single" };
  if (idx === start) return { role: "head", run: blocks.slice(start, end + 1) as ToolBlock[] };
  return { role: "member" };
}

export function toolGroupStatus(tools: ToolBlock[]): { running: boolean; label: string } {
  const doneCount = tools.filter((t) => t.done).length;
  if (doneCount < tools.length) return { running: true, label: `${doneCount}/${tools.length}` };
  return { running: false, label: tools.some((t) => t.error) ? "✗" : "✓" };
}

function isActivityBlock(b: Block): boolean {
  return b.kind === "tool" || b.kind === "thinking";
}

export type ActivityRunRole =
  | { role: "plain" }
  | { role: "head"; run: Block[] }
  | { role: "member" };

export function classifyActivityRun(blocks: Block[], idx: number): ActivityRunRole {
  const it = blocks[idx];
  if (!it || !isActivityBlock(it)) return { role: "plain" };
  let start = idx;
  while (start - 1 >= 0 && isActivityBlock(blocks[start - 1])) start--;
  let end = idx;
  while (end + 1 < blocks.length && isActivityBlock(blocks[end + 1])) end++;
  const run = blocks.slice(start, end + 1);
  if (run.length < 2 || !run.some((r) => r.kind === "tool")) return { role: "plain" };
  return idx === start ? { role: "head", run } : { role: "member" };
}

export interface ActivityStatus {
  running: boolean;
  doneTools: number;
  totalTools: number;
  anyError: boolean;
  liner: string | null;
}

export function activityRunStatus(run: Block[], tailStreaming = false): ActivityStatus {
  const tools = run.filter((r): r is ToolBlock => r.kind === "tool");
  const doneTools = tools.filter((t) => t.done).length;
  const running = doneTools < tools.length || tailStreaming;
  const anyError = tools.some((t) => t.error);
  let liner: string | null = null;
  if (running) {
    const current = [...tools].reverse().find((t) => !t.done);
    if (current) {
      liner = toolOneLiner(current.name, current.input) ?? (current.summary || current.name);
    } else {
      const last = run[run.length - 1];
      if (last) {
        liner =
          last.kind === "thinking"
            ? headLine(last.text)
            : last.kind === "tool"
              ? (toolOneLiner(last.name, last.input) ?? (last.summary || last.name))
              : null;
      }
    }
  }
  return { running, doneTools, totalTools: tools.length, anyError, liner };
}


export function relativeTime(lastActiveMs: number, now = Date.now()): string {
  const diff = now - lastActiveMs;
  if (diff < 60_000) return "たった今";
  const min = Math.floor(diff / 60_000);
  if (min < 60) return `${min}分前`;
  const hour = Math.floor(min / 60);
  if (hour < 24) return `${hour}時間前`;
  const day = Math.floor(hour / 24);
  return `${day}日前`;
}

export function computeRows(projects: ProjectMeta[]): Row[] {
  return projects.map((p) => ({
    id: p.id,
    name: p.name,
    lastActiveMs: p.last_active_ms,
    // engine を欠く event は claude 扱い（後方互換）。
    engine: p.engine ?? "claude",
    // available を欠く event は読めている扱い（後方互換）。
    available: p.available ?? true,
  }));
}

export function renameIntent(draft: string, current: string): string | null {
  const name = draft.trim();
  if (name === "" || name === current.trim()) return null;
  return name;
}

export function ctxPct(tokens: number | null, window: number | null): number | null {
  if (tokens == null || !window) return null;
  return Math.min(100, Math.round((tokens / window) * 100));
}
