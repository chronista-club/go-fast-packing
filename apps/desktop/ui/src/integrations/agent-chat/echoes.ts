import { basename } from "../../shared/path";

export type CodexPermission = "ask" | "standard" | "auto_review" | "full_access";
export interface CodexPermissionState {
  conversation_key: string; selected: CodexPermission; effective: CodexPermission | null; error: string | null;
}
export interface CodexRequest {
  request_id: string;
  kind: string;
  title: string;
  detail: unknown;
  can_accept: boolean;
  /** 「この会話では許可」を出せるか（Codex が MCP ツール承認で session の記憶を示したときだけ）。旧 native では欠ける */
  can_remember?: boolean;
  questions: { id: string; header: string; question: string; isSecret: boolean; isOther: boolean; options: { label: string; description: string }[] | null }[];
}
export type CodexResponse = { behavior: "allow" | "allow_session" | "deny" | "cancel" } | { behavior: "answer"; answers: Record<string, string[]> };

/**
 * 承認カードに「この会話では許可」を出すか（純関数）。MCP ツール承認で、許可でき、かつ Codex が
 * 会話中の記憶を示したときだけ。`can_remember` を欠く旧 native の event では出さない。
 */
export function canAllowForSession(r: CodexRequest): boolean {
  return r.kind === "mcp_approval" && r.can_accept && r.can_remember === true;
}

/**
 * Echoes ChatView の型と純関数（D5a）。
 *
 * ここには engine 非依存の描画モデルと、EchoesEvent を会話状態へ畳み込む純関数
 * （fold）だけを置く。IPC 配線や signal は App.tsx（container）が持ち、component は
 * この module の型と関数だけに依存する。
 *
 * 設計の肝（spec §2）: **live と replay は同じ `foldInto` を通る** — replay は同じ
 * EchoesEvent 列が envelope で届くだけなので、reducer を 1 本に寄せれば両者は必ず
 * 同じ最終状態に収束する（冪等）。fold を純関数化しておくことで単体テストも効く。
 */

/** engine 非依存の構造化イベント（Rust `EchoesEvent` の serde 表現、tag=kind / snake_case）。 */
export type { ConversationEvent as EchoesEvent } from '@chronista-club/agent-chat/protocol';
import type { ConversationEvent as EchoesEvent, CodexConfigView, CodexQueueView } from '@chronista-club/agent-chat/protocol';

/**
 * 承認要求（C3、Rust `EchoesEvent::PermissionRequest`）。
 *
 * ⚠️ engine は**これに答えるまで当該 tool を実行せず turn を止めている**（実測 2026-08-28）。
 * カードを出したら必ず終端させること — 放置すると会話が無言で固まる。
 */
export interface PermissionRequest {
  /** control protocol の request_id。応答でそのまま返す。 */
  request_id: string;
  /** tool 名（`Bash` / `Edit` / `mcp__gfp__…`）。 */
  tool_name: string;
  /** 表示用ラベル（無ければ tool_name を出す）。 */
  display_name?: string;
  /** 人向けの説明（Bash なら description）。 */
  description?: string;
  /** tool の入力そのまま（カードの本体）。 */
  input: unknown;
  /** CLI が提案する「常に許可」の中身（解釈せず往復させる）。 */
  suggestions?: unknown[];
  tool_use_id?: string;
}

/** 承認カードの判断（Rust `PermissionDecision`、IPC でそのまま送る）。 */
export type PermissionDecision =
  | { behavior: "allow"; updated_permissions?: unknown[] }
  | { behavior: "deny"; message: string };

// ---------------------------------------------------------------------------
// 承認モード（C3）— CC 流のモード切替
// ---------------------------------------------------------------------------

/**
 * claude の承認モード（CC の `--permission-mode`）。**値もラベルも CC のものをそのまま使う**。
 *
 * GFP 独自の語彙を作らない — dev を含む CC 熟知者にとって、独自ラベルは
 * 「CC のどのモードのことか」を毎回翻訳させるコストになる。
 *
 * **claude 専用**。codex は承認機構が別系で、`codex exec` では承認要求に応答できない
 * （`docs/ECHOES-PERMISSION.md` §8）ため、codex ではセレクタもカードも出さない。
 *
 * `manual` は `default` のエイリアス（CLI の choices には `manual` があるが、内部値と
 * TUI 表示は `default` / "manual mode"）。GUI は内部値 `default` を送る。
 */
export type PermissionMode =
  | "default"
  | "acceptEdits"
  | "plan"
  | "auto"
  | "bypassPermissions"
  | "dontAsk";

/** 既定モード（Rust `DEFAULT_PERMISSION_MODE` と一致。CC の既定でもある）。 */
export const DEFAULT_PERMISSION_MODE: PermissionMode = "auto";

/**
 * セレクタの選択肢。**CC の Shift+Tab 循環集合と同じ 6 つ・同じ順**
 * （`["default","acceptEdits","plan","auto","bypassPermissions","dontAsk"]`）。
 * ラベルは CC の UI 文言そのまま、hint だけ日本語で補う。
 */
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

/** モード文字列 → 表示ラベル（未知の値はそのまま返す）。純関数。 */
export function permissionModeLabel(mode: string | null): string {
  return PERMISSION_MODE_OPTIONS.find((o) => o.mode === mode)?.label ?? (mode ?? "");
}

/**
 * 「このセッション中は許可」で返す updatedPermissions を作る（純関数）。
 *
 * CLI の提案（`addRules`）をそのまま使いつつ **destination だけ `session` に寄せる**。
 * 提案は既定で `localSettings`（= ディスクの settings ファイルに恒久ルールを書く）で届くが、
 * ユーザーが「今回の会話では」と思って押したボタンで恒久ルールを無断で書き足すのは筋が悪い。
 * session でも 2 回目以降は承認なしで通ることを実測で確認済み（2026-08-28）。
 *
 * 提案が無い要求では null（呼び元はボタンを出さない）。
 */
export function sessionScopedSuggestions(req: PermissionRequest): unknown[] | null {
  const src = req.suggestions ?? [];
  const scoped = src
    .filter((x): x is Record<string, unknown> => !!x && typeof x === "object")
    // setMode 提案（「以後 acceptEdits にする」）はモードセレクタの領域なので混ぜない。
    .filter((x) => x.type === "addRules")
    .map((x) => ({ ...x, destination: "session" }));
  return scoped.length > 0 ? scoped : null;
}

/**
 * MCP サーバ 1 本の接続状態（Rust `McpServerStatus`、claude `system/init.mcp_servers[]`）。
 * status は engine の語彙そのまま（`connected` / `needs-auth` / `failed` / `pending` …）。
 */
export interface McpServerStatus {
  name: string;
  status: string;
}

/**
 * 積算 MCP の注入サーバ名 prefix（Rust `mcp_auth::SERVER_PREFIX`）。実名は credential ごとに
 * `gfp-estimate-<キーid末尾>` へ回転する（一度 401 を踏んだ server 名に needs-auth が永続
 * キャッシュされる実測への対策 — Logout → Login が除染になる）。`.mcp.json` の `gfp-oauth` とは別名。
 */
export const GFP_MCP_SERVER_PREFIX = "gfp-estimate";

/**
 * 積算 MCP の credential 状態（`gfp:echoes-mcp-auth` の detail、docs/ECHOES-MCP-AUTH.md §3.2）。
 * credentialed = Keychain にキーがあるか（VP #962 の credentialed/anonymous 相当）。生きた接続の
 * 状態は別途 session_init の mcp_servers が運ぶ — GUI は 2 つを別々に描く。
 */
export interface McpAuthEvent {
  credentialed: boolean;
  name?: string | null;
  error?: string | null;
  /**
   * 注入モード（docs/LOCAL-FIRST.md）。`local` = 手元の `gfp-estimate --mcp-stdio`（既定、鍵なし）、
   * `live` = HTTP MCP + API キー（凍結、opt-in）。旧 native の event では欠ける（= live 扱い）。
   */
  mode?: "local" | "live";
  /** local のとき解決した gfp-estimate のパス。null = 見つからない（注入されていない）。 */
  local_binary?: string | null;
  /** `gfp-estimate --version` の応答（不明なら null）。 */
  local_version?: string | null;
  /** 版が gfp-app と一致するか。false = 別の場所の古いバイナリを掴んでいる。null = 不明。 */
  local_version_ok?: boolean | null;
  /** 図面 MCP `gfp-plan`（design 16）が隣に見つかったか。null = 見つからない（積算だけ注入）。 */
  local_plan_binary?: string | null;
}

/** 積算 MCP 行の描画材料（docs/ECHOES-MCP-AUTH.md §4）。auth = credential / mode、live = 生きた接続。 */
export interface McpRowState {
  /** credential / mode の状態（null = 未取得）。 */
  auth: McpAuthEvent | null;
  /** 直近 SessionInit の `gfp-estimate*` status（null = 未観測）。 */
  live: string | null;
  /** Login / Logout の往復中。 */
  pending: boolean;
}

/** ローカル注入か（旧 event は mode を欠くので live 扱い）。純関数。 */
export function mcpIsLocal(m: McpRowState): boolean {
  return m.auth?.mode === "local";
}

/**
 * 積算 MCP 行のラベル（純関数）。
 *
 * local: 鍵は無いので credential は見ない。「バイナリが見つかったか」と「生きた接続」だけ言う。
 * live: credential と生きた接続を別々に言う（旧来どおり）。
 */
export function mcpRowLabel(m: McpRowState): string {
  if (m.pending) return "処理中…";
  if (m.auth == null) return "状態を確認中…";
  if (mcpIsLocal(m)) {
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
  if (!m.auth.credentialed) {
    return m.auth.error ? `未ログイン — ${m.auth.error}` : "未ログイン";
  }
  switch (m.live) {
    case "connected":
      return "接続中";
    case "needs-auth":
      return "needs-auth（キーが無効？ Logout → Login で再発行）";
    case "failed":
      return "接続失敗（サーバ / ネットワーク）";
    case null:
      return m.auth.error ? `キーあり — ${m.auth.error}` : "キーあり・未接続（次の送信で接続）";
    default:
      return m.live;
  }
}

/** ドットの色分け（純関数）: ok / ng / 不明。 */
export function mcpDotClass(m: McpRowState): "ok" | "ng" | "" {
  if (m.auth == null) return "";
  if (mcpIsLocal(m)) {
    if (!m.auth.local_binary) return "ng";
    if (m.auth.local_version_ok === false) return "ng";
    if (m.live === "connected") return "ok";
    if (m.live === "failed") return "ng";
    return "";
  }
  if (!m.auth.credentialed) return "";
  if (m.live === "connected") return "ok";
  if (m.live === "needs-auth" || m.live === "failed") return "ng";
  return "";
}

/** Login / Logout ボタンを出すか（純関数）。local には鍵が無いので出さない。 */
export function mcpShowsButton(m: McpRowState): boolean {
  return m.auth != null && !mcpIsLocal(m);
}

/** 図面 MCP の注入サーバ名（Rust `mcp_local::PLAN_SERVER_NAME`、design 16）。回転しない。 */
export const GFP_PLAN_MCP_SERVER = "gfp-plan";

/** header（直近 SessionInit）から図面 MCP の生きた接続状態を引く（純関数）。未観測は null。 */
export function gfpPlanMcpStatus(header: ChatState["header"]): string | null {
  const s = header?.mcp?.find((m) => m.name === GFP_PLAN_MCP_SERVER);
  return s ? s.status : null;
}

/**
 * 図面 MCP 行のラベル（純関数）。鍵は無いので credential は見ない。「バイナリが見つかったか」と
 * 「生きた接続」だけ言う。案件フォルダが紐付いていない会話には注入されないので、未接続は異常ではない。
 */
export function planRowLabel(auth: McpAuthEvent | null, live: string | null): string {
  if (auth == null) return "状態を確認中…";
  if (auth.mode !== "local") return "ローカル注入のときだけ使えます（live では注入されません）";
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

/** 図面 MCP 行のドット（純関数）: ok / ng / 不明。 */
export function planDotClass(auth: McpAuthEvent | null, live: string | null): "ok" | "ng" | "" {
  if (auth == null || auth.mode !== "local") return "";
  if (!auth.local_plan_binary) return "ng";
  if (live === "connected") return "ok";
  if (live === "failed") return "ng";
  return "";
}

/**
 * header（直近 SessionInit）から積算 MCP の生きた接続状態を引く（純関数）。
 * 未観測（attach 直後 / 未送信）は null。
 */
export function gfpMcpStatus(header: ChatState["header"]): string | null {
  const s = header?.mcp?.find(
    (m) => m.name === GFP_MCP_SERVER_PREFIX || m.name.startsWith(`${GFP_MCP_SERVER_PREFIX}-`),
  );
  return s ? s.status : null;
}

/**
 * plan（TodoWrite）1 項目。Rust `PlanEntry` の serde 表現。
 * active_form は `in_progress` 表示用（無い版もあるため optional）。
 */
export interface PlanEntry {
  content: string;
  /** "pending" | "in_progress" | "completed"（claude の status をそのまま運ぶ）。 */
  status: string;
  active_form?: string;
}

/**
 * envelope（SPEC §4.2）: 多 host 化で「どのプロジェクトの会話の増分か」を GUI が識別する
 * ため、app 層が project_id を付けて EchoesEvent を包む。engine 語彙は EchoesEvent のまま不変。
 */
export interface EchoesEnvelope {
  project_id: string;
  event: EchoesEvent;
}

/** engine 種別（E1 / design 44、Rust の EngineKind と一致）。 */
export type EngineId = "claude" | "codex" | "agy";

/** チャット設定バー（`<ChatControlBar />`）の配置先（design 44 §1.6）。 */
export type ChatControlPlacement = "composer" | "header";

/** チャット設定バーの既定位置（下部 Composer 内）。 */
export const DEFAULT_CHAT_CONTROL_PLACEMENT: ChatControlPlacement = "composer";

/** チャット設定バーの位置を上（`header`）と下（`composer`）で切り替える（純関数）。 */
export function toggleChatControlPlacement(
  current: ChatControlPlacement,
): ChatControlPlacement {
  return current === "composer" ? "header" : "composer";
}

/** 選択可能な全 EngineId（設定画面・ピッカーの SSOT）。 */
export const ENGINE_IDS: readonly EngineId[] = ["claude", "codex", "agy"] as const;

/** EngineId の画面表示名（純関数、design 44: `"agy"` は業務利用者向けに `"Gemini"` と表示）。 */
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

/** Gemini (`agy`) の設定候補 1 件（ACP `AcpConfigChoice`）。 */
export interface AgyConfigChoice {
  value: string;
  name: string;
  description?: string;
}

/** Gemini (`agy`) の設定軸 1 つ（ACP `AcpConfigOption`）。 */
export interface AgyConfigOption {
  id: string;
  name: string;
  current_value: string;
  choices: AgyConfigChoice[];
}

/** Gemini (`agy`) の設定面（ACP `AcpConfigView`）。 */
export interface AgyConfigView {
  options: AgyConfigOption[];
  error?: string | null;
}

/** `gfp:agy-config` イベントの payload（design 44）。 */
export interface AgyConfigEvent {
  project_id: string;
  request_id?: string | null;
  config: AgyConfigView;
}

/** Gemini (`agy`) の設定軸 ID を利用者向け日本語ラベルへ写す（純関数）。 */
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

/** Gemini (`agy`) の設定候補の値を利用者向け日本語ラベルへ写す（純関数）。 */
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

/** sidebar 用の 1 プロジェクト（native が last_active 降順で送る）。 */
export interface ProjectMeta {
  conversation_key?: string | null;
  /** ProjectId（uuid v7、= cad-core Project.id）。 */
  id: string;
  /** 表示名（cad-core Project.name。人が付ける・rename 可）。 */
  name: string;
  last_active_ms: number;
  /** engine 種別。旧 native からの event では欠けうる（= claude 扱い）。 */
  engine?: EngineId;
  /** 保存済みモデル（alias または実測 ID）。live SessionInit 未取得時の選択欄に使う。 */
  model?: string | null;
  /**
   * 案件フォルダが読めているか（docs/PROJECT-LAYOUT.md §4.2）。false は削除ではなく
   * 「見つからない」（Box オフライン / 外付け未接続 / Drive のアカウント変更）。
   * 旧 native からの event では欠けうる（= 読めている扱い）。
   */
  available?: boolean;
}

/** `gfp:echoes-sessions`（SPEC §4.2）: active_project_id 同期のソース。 */
export interface SessionsEvent {
  active_project_id: string;
  projects: ProjectMeta[];
}

/** sidebar の 1 行が描画に使う正規化済みモデル。 */
export interface Row {
  id: string;
  name: string;
  lastActiveMs: number;
  engine: EngineId;
  /** 案件フォルダが読めているか（false = 「見つからない」バッジ + 再リンク導線）。 */
  available: boolean;
}

// ---------------------------------------------------------------------------
// モデル picker（D5c）— alias ⇄ 実測 model ID の写像と選択肢定義
// ---------------------------------------------------------------------------

/** picker の CLI alias（Rust の EchoesCommand::SetModel.model と一致）。 */
export type ModelAlias = "opus" | "fable" | "sonnet" | "haiku";

/** picker の default（Opus 5）。Rust の DEFAULT_MODEL と一致（最新 opus に追従）。 */
export const DEFAULT_MODEL_ALIAS: ModelAlias = "opus";

/**
 * picker の選択肢（表示名 + alias）。表示名は現行の世代を明示する。
 *
 * alias は「最新の <family>」を指す moving target なので、**世代が上がったらラベルを直す**。
 * 2026-08-29 に `--model opus` で実測 → `claude-opus-5`（それまでラベルは "Opus 4.8" で
 * 嘘になっていた）。実測手順:
 * `echo '<user msg json>' | claude -p --input-format stream-json --output-format stream-json \
 *   --verbose --model opus | rg -m1 '"subtype":"init"'` の `model` を見る。
 */
export const MODEL_OPTIONS: { alias: ModelAlias; label: string }[] = [
  { alias: "opus", label: "Opus 5" },
  { alias: "fable", label: "Fable 5" },
  { alias: "sonnet", label: "Sonnet 5" },
  { alias: "haiku", label: "Haiku 4.5" },
];

/**
 * SessionInit の実測 model（full ID、例 `claude-opus-5` / `claude-fable-5`）を picker の
 * alias へ写像する（純関数）。判定は `claude-<family>-` の startsWith（version 番号に依存
 * しないので世代更新に強い）。未知の ID は `null`（呼び元は生の ID をそのまま表示する）。
 */
export function modelIdToAlias(modelId: string | undefined | null): ModelAlias | null {
  if (!modelId) return null;
  for (const { alias } of MODEL_OPTIONS) {
    // `claude-opus-5` → "claude-opus-" で hit。素の alias（`opus`）でも hit させる。
    if (modelId.startsWith(`claude-${alias}-`) || modelId === alias) return alias;
  }
  return null;
}

// ---------------------------------------------------------------------------
// 会話モデル — turn 構造（EchoesEvent を UI 単位に畳む）
// ---------------------------------------------------------------------------

/** assistant turn 内の 1 ブロック（本文 / 思考 / tool 行の列）。 */
export type Block =
  | { kind: "notice"; text: string }
  // message_chunk は末尾 text に append。codex_message は itemId 一致の text へ追記 / 置換。
  | { kind: "text"; text: string; itemId?: string }
  | { kind: "thinking"; text: string; at?: number } // thought_chunk を末尾 thinking に append
  | {
      // tool_call → 行を立て、tool_call_update（tool_use_id 一致）で done 化。
      kind: "tool";
      id: string;
      name: string;
      summary: string;
      done: boolean;
      error: boolean;
      /** tool 入力そのまま（詳細展開の表示源）。 */
      input?: unknown;
      /** result 本文（折りたたみ表示）。update 到着で埋まる。 */
      result: string;
      /** title 属性用のフルパス等（basename 要約時のみ）。 */
      fullPath?: string;
      /** 受信 / 完了時刻（経過時間導出の材料）。 */
      at?: number;
      doneAt?: number;
    };

/** tool ブロック（ActivityTree / ToolGroupRow の集約対象）。 */
export type ToolBlock = Extract<Block, { kind: "tool" }>;

/** 会話の 1 turn。user は text 1 本、assistant は block 列。 */
export type Turn =
  | { role: "user"; text: string }
  | { role: "assistant"; blocks: Block[] };

/** 描画に必要な会話状態の全て（header / plan / ゲージ / cost を含む）。 */
export interface ChatState {
  codexPermission: CodexPermissionState | null;
  /** Codex の入力設定（model / effort / モード / 実効権限）の host snapshot。null = host が未提供。 */
  codexConfig: CodexConfigView | null;
  /** model / effort の保存結果待ちの要求 ID。 */
  codexSettingsRequest: string | null;
  codexSettingsError: string | null;
  /** Codex 本体の送信待ちの列（host の snapshot）。null = host が未提供（列の UI と画像添付を出さない）。 */
  codexQueue: CodexQueueView | null;
  /** 列の行ごとの編集中テキスト（WebView だけの下書き）。 */
  codexQueueEdits: Record<string, string>;
  /** 列への操作（codex_input）の送信中 / 失敗。失敗した入力は入力欄へ戻せる。 */
  codexInput: CodexInput | null;
  codexRequests: CodexRequest[];
  codexSending: string[];
  codexErrors: Record<string, string>;
  /** 直近 SessionInit。mcp は接続状態（積算 MCP 行の SSOT、docs/ECHOES-MCP-AUTH.md §2）。 */
  header: { model?: string; sessionId?: string; mcp?: McpServerStatus[] } | null;
  turns: Turn[];
  plan: PlanEntry[];
  streaming: boolean;
  cost: number | null;
  /** context ゲージ（Act I statusline の bar :context 相当）。turn_completed で更新。 */
  contextTokens: number | null;
  contextWindow: number | null;
  /**
   * 未応答の承認要求（C3）。engine は応答まで turn を止めているので必ず終端させる。
   *
   * 配列で持つ理由: claude は複数 tool を並列に呼ぶことがあり、その場合 control_request も
   * 同時に複数飛ぶ。1 個しか持てないと後から来た要求が上書きで消え、engine が永久に待つ。
   */
  pendingPermissions: PermissionRequest[];
  /** 承認モード（セレクタ表示の SSOT）。null = 未観測。 */
  permissionMode: string | null;
}

/** 列への操作 1 件（送信中 / 失敗）。画像は wire 形（`{media_type, data}`）。 */
export interface CodexInput {
  id: string;
  text: string;
  images: { media_type: string; data: string }[];
  status: "sending" | "failed";
  error: string | null;
}

/** 空の ChatState（store 初期値 + テスト用）。 */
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

/**
 * 承認カードに出す input の本文（純関数）。**省略しない**。
 *
 * tool 行の `toolSummary` は読みやすさのため input を要約する（パスを basename にする等）が、
 * 承認カードでそれをやると `rm -rf` の目的語が隠れた状態で許可を押せてしまう。許可の可否を
 * 決める画面なので、Bash は command を全文、他の tool は JSON 全体をそのまま見せる。
 */
export function permissionInputBody(req: PermissionRequest): string {
  const rec =
    req.input && typeof req.input === "object" ? (req.input as Record<string, unknown>) : {};
  // Bash / 類似（command を持つ tool）は本体が 1 本の文字列なのでそのまま出す。
  if (typeof rec.command === "string") return rec.command;
  if (req.input == null) return "";
  try {
    return JSON.stringify(req.input, null, 2);
  } catch {
    return String(req.input);
  }
}

/**
 * 拒否時に Agent へ返す説明（純関数）。
 *
 * message は tool_result に is_error で入り Agent が読む（実測 2026-08-28）ため、単なる
 * 「拒否」ではなく**次の行動を選べる文言**にする。これで Agent が代替案に切り替わる。
 */
export function denyMessage(): string {
  return "ユーザーがこの操作を拒否しました。別の手段を検討するか、なぜこの操作が必要かを説明してください。";
}

/**
 * 承認カードを 1 枚取り除く（純関数）。応答送信後に GUI が自分で消すために使う。
 *
 * native は「解決した」イベントを返さない（engine も返さない）ので、カードの寿命は
 * GUI が握る。fold は engine 由来イベントだけを扱う原則を守るため、これは fold の
 * case ではなく独立した関数にしている。
 */
export function dropPermission(s: ChatState, requestId: string): void {
  s.pendingPermissions = s.pendingPermissions.filter((p) => p.request_id !== requestId);
}

/** 末尾の assistant turn を返す。無ければ新規に足してから返す（block 追記の共通前処理）。 */
function currentAssistantTurn(s: ChatState): Extract<Turn, { role: "assistant" }> {
  const last = s.turns[s.turns.length - 1];
  if (last && last.role === "assistant") return last;
  const turn: Extract<Turn, { role: "assistant" }> = { role: "assistant", blocks: [] };
  s.turns.push(turn);
  return turn;
}

/**
 * EchoesEvent を ChatState に畳み込む純粋 mutation（reducer 本体）。
 *
 * solid の `produce` draft でも plain object でも同じに動く（＝ store 非依存 = 単体テスト可能）。
 * 会話モデリングの肝: message_chunk / thought_chunk は末尾同種 block に append（accumulate）、
 * tool_call_update は id 一致で done 化。ここが D5a の描画正しさの中核。
 */
export function foldInto(s: ChatState, ev: EchoesEvent): void {
  if (ev.kind === "error" || ev.kind === "replay_start" || ev.kind === "turn_completed") {
    s.codexRequests = []; s.codexSending = []; s.codexErrors = {};
  }
  switch (ev.kind) {
    case "codex_permission_state":
      s.codexPermission = {conversation_key:ev.conversation_key, selected:ev.selected, effective:ev.effective, error:ev.error};
      break;
    case "codex_queue":
      // 列の中身は snapshot（request_id なし）だけが変える。操作の結果は現在の入力にだけ効く。
      if (ev.queue && !ev.request_id) s.codexQueue = ev.queue;
      if (ev.request_id && s.codexInput?.id === ev.request_id) {
        if (ev.error) { s.codexInput.status = "failed"; s.codexInput.error = ev.error; }
        else s.codexInput = null;
      }
      break;
    case "engine_exited":
      if (s.codexQueue) { s.codexQueue.ready = false; s.codexQueue.turn_id = null; }
      break;
    case "codex_config":
      // 保存結果（request_id あり）は現在の要求にだけ効き、設定値は host の snapshot だけが変える
      // （遅れた成功 ACK が新しい snapshot を巻き戻さない。VP と同じ規律、design 11）。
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
      // 承認カードも消す（過去会話の replay に生きた要求は無い）。
      s.pendingPermissions = [];
      break;

    case "user_message":
      // replay 専用（live は submit 時に App が optimistic に足す）。常に新 turn。
      s.turns.push({ role: "user", text: ev.text });
      break;

    case "session_init":
      // mcp_servers は status 付きで運ばれる（積算 MCP の needs-auth を黙らせない）。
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
      // Codex の発話は item 単位（design 11）。delta は同じ item へ追記し、completed の全文で置き換える。
      // 別 item の全文が後から届いても、末尾の本文に混ぜない。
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
      // thinking も active turn の一部（extended thinking は本文より前に来る）。
      // streaming を立てることで末尾 thinking の live 判定（shimmer 演出）に使える。
      s.streaming = true;
      const turn = currentAssistantTurn(s);
      const last = turn.blocks[turn.blocks.length - 1];
      if (last && last.kind === "thinking") last.text += ev.text;
      else turn.blocks.push({ kind: "thinking", text: ev.text });
      break;
    }

    case "tool_call": {
      // 旧版がCodexの診断itemをToolUseとして保存したログも、書き換えずに読み直す。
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
      // 対応の取れない update（replay 先頭欠け等）は黙って捨てる（spec §2）。
      break;
    }

    case "plan":
      // 最新の Plan で置換（1 個だけ持つ）。
      s.plan = ev.entries;
      break;

    case "turn_completed":
      s.streaming = false;
      // 累計 cost（cost_usd の総和）。欠落 turn では前値を保つ。
      if (ev.cost_usd != null) s.cost = (s.cost ?? 0) + ev.cost_usd;
      // 欠落 turn（engine が値を運ばない版）では前値を保つ — ゲージが点滅しないように。
      s.contextTokens = ev.context_tokens ?? s.contextTokens;
      s.contextWindow = ev.context_window ?? s.contextWindow;
      break;

    case "notice":
      // 診断は完了・失敗ではない。実行状態と現在の承認要求を保つ。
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
      // engine 途絶時にカードを残さない — 応答先が消えているので押しても届かず、
      // 「押しても何も起きないボタン」が画面に残るのが最悪の状態。
      s.pendingPermissions = [];
      currentAssistantTurn(s).blocks.push({
        kind: "text",
        text: `⚠️ ${ev.message}`,
      });
      break;

    case "permission_request": {
      // 同 request_id の重複は無視（再接続で二重に届いても増やさない = 冪等）。
      if (s.pendingPermissions.some((p) => p.request_id === ev.request_id)) break;
      const { kind: _kind, ...req } = ev;
      s.pendingPermissions.push(req);
      break;
    }

    case "permission_cancelled":
      // turn 中断 / 他クライアントが先に答えた → カードを閉じる（応答は不要）。
      dropPermission(s, ev.request_id);
      break;

    case "permission_mode":
      s.permissionMode = ev.mode;
      break;
  }
}

/** tool_use_id 一致の tool block を全 turn から探す（後方優先）。 */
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

// ---------------------------------------------------------------------------
// tool input 要約（spec §3）+ ActivityTree（VP doc 57 踏襲: tool / thinking の塊の木）
// ---------------------------------------------------------------------------

/** input を安全に record として読む（unknown → 文字列 field 取り出し）。 */
function asRecord(input: unknown): Record<string, unknown> {
  return input && typeof input === "object" ? (input as Record<string, unknown>) : {};
}

/** 1 行目を ~limit 文字に truncate（tool 要約用）。 */
function firstLine(text: string, limit = 80): string {
  const line = text.split("\n", 1)[0] ?? "";
  return line.length > limit ? line.slice(0, limit) + "…" : line;
}

/** 複数行 text の先頭の意味ある 1 行（1 ライナーの正規化 / thinking 節の冒頭、VP doc 57 §6-3）。 */
export function headLine(s: string): string | null {
  const t = s.split("\n").find((l) => l.trim().length > 0);
  return t ? t.trim() : null;
}

/**
 * path を「親 1 段 + basename」へ短縮する純関数（VP doc 57 §6-1）。
 * 末尾（ファイル名）が情報の主役で幅は有限 — full path は展開した input 詳細または title が持つ。
 * 区切りは `/` と `\` の両対応。
 */
export function shortenPath(p: string): string {
  const seg = p.split(/[\\/]/).filter((s) => s.length > 0);
  return seg.length <= 2 ? seg.join("/") : seg.slice(-2).join("/");
}

/**
 * tool の 1 ライナーを input から導く純関数（VP doc 57 §4.4 の表駆動 + agy `toolSummary` 対応）。
 */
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
      // agy の MCP 呼び出しは `toolSummary` を持つことが多い。file path があれば短縮。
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

/**
 * tool 呼び出しの input 要約（spec §3）。tool 名で分岐し、要約文字列を返す。
 * fullPath は file 系 tool のときのみ（title 属性でフルパスを見せる用）。純関数。
 */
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

/** tool の input を表示用テキストへ整形する純関数（空なら null）。 */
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

/** tool の result を表示用テキストへ（空文字は null）。 */
export function formatToolResult(result: string | undefined): string | null {
  if (result === undefined || result === null) return null;
  return result.length > 0 ? result : null;
}

/** 連続同名 tool の run における位置の役割（VP `classifyToolRun` 踏襲）。 */
export type ToolRunRole =
  | { role: "single" }
  | { role: "head"; run: ToolBlock[] }
  | { role: "member" };

/**
 * blocks[idx]（tool 前提）が属する「連続同名 tool run」での役割を返す純関数。
 * 描画時のみ集約し、reducer（foldInto）は触らない。
 */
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

/** ToolGroupRow header の集約 status を導く純関数（1 件でも未 done なら running）。 */
export function toolGroupStatus(tools: ToolBlock[]): { running: boolean; label: string } {
  const doneCount = tools.filter((t) => t.done).length;
  if (doneCount < tools.length) return { running: true, label: `${doneCount}/${tools.length}` };
  return { running: false, label: tools.some((t) => t.error) ? "✗" : "✓" };
}

/** activity block（塊 = 木の対象、VP doc 57 §4.1）。text / notice は区切り側 = 幹に残る。 */
function isActivityBlock(b: Block): boolean {
  return b.kind === "tool" || b.kind === "thinking";
}

/** activity run（tool/thinking の連続塊）における位置の役割（VP doc 57 §4.1）。 */
export type ActivityRunRole =
  | { role: "plain" } // 単発 tool / thinking のみの塊 / 非対象 kind → 従来描画
  | { role: "head"; run: Block[] } // run 先頭 → 塊全体を ActivityTree 1 本で描く
  | { role: "member" }; // head に吸収（非描画）

/**
 * blocks[idx] が属する activity run での役割を返す純関数（VP doc 57 §4.1）。
 * root 化は「長さ ≥ 2 かつ tool を 1 つ以上含む」run のみ。
 */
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

/** 塊の root 行に出す集約 status（VP doc 57 §4.2）。 */
export interface ActivityStatus {
  running: boolean;
  doneTools: number;
  totalTools: number;
  anyError: boolean;
  /** 走行中の「現在」の 1 行 = 未 done の最新 tool（無ければ末尾 block）。完了時は null。 */
  liner: string | null;
}

/**
 * activity run の root 行の集約を導く純関数（VP doc 57 §4.2）。
 * 1 件でも未 done または tailStreaming 中なら running。
 */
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

// ---------------------------------------------------------------------------
// sidebar / ヘッダ 描画補助（純関数）
// ---------------------------------------------------------------------------

/**
 * last_active_ms（epoch ms）からの相対時刻を日本語で簡易フォーマット（純関数）。
 * spec §4/W4: 「たった今 / N分前 / N時間前 / N日前」。now は test しやすいよう注入可能。
 */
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

/**
 * sidebar に描く行（純関数）。純粋な正規化マップ。
 *
 * Project 軸では identity（project_id）が create 時に確定し、attach 前に必ず store へ載る
 * （create → attach → sessions event はそのプロジェクトを含む）ため、旧 D4c の provisional 行
 * （catalog 未登録の active を補完描画する）は不要になった。
 */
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

/**
 * サイドバーの名前編集を確定するか（純関数）。送る名前、または送らないなら null。
 *
 * 削除して同じ案件フォルダを追加し直すと `<案件>/GFP/project.json` の名前が採用されるため
 * （移動した案件を開き直す仕様）、付け間違えた名前は一覧から直す。空は native も無視するので送らない。
 * 無変更も送らない（project.json の mtime を汚さない）。
 */
export function renameIntent(draft: string, current: string): string | null {
  const name = draft.trim();
  if (name === "" || name === current.trim()) return null;
  return name;
}

/**
 * context ゲージの % を返す（分子分母が揃わなければ null = 非表示）。純関数。
 * 閾値の意味論は cc-status 踏襲（>=60% warn / >=85% critical）— 判定は component 側。
 */
export function ctxPct(tokens: number | null, window: number | null): number | null {
  if (tokens == null || !window) return null;
  return Math.min(100, Math.round((tokens / window) * 100));
}
