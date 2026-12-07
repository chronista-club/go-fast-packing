/**
 * Echoes ChatView — ChatLog（会話ログ + widget）。
 *
 * turn / block の描画意味論は VP `chatview.tsx`（doc 57: chat tool tree）を踏襲
 * （ActivityTree による tool / thinking 連続塊の折りたたみ、連続同名 tool の ×N 集約、
 * input / result の詳細展開、plan の ✓▶○）。state は App が持つ store を props で受け取り、
 * component は描画に徹する。
 */
import { createMemo, createSignal, For, Match, Show, Switch, type Accessor } from "solid-js";
import {
  activityRunStatus,
  classifyActivityRun,
  classifyToolRun,
  ctxPct,
  engineLabel,
  formatToolInput,
  formatToolResult,
  headLine,
  toolGroupStatus,
  toolOneLiner,
  type AgyConfigView,
  type Block,
  type ChatState,
  type EngineId,
  type ModelAlias,
  type PermissionDecision,
  type PermissionMode,
  type PlanEntry,
  type ToolBlock,
} from "../echoes";
import Markdown from "../../../shared/components/Markdown";
import PermissionCard from "./PermissionCard";
import CodexRequestCard from "./CodexRequestCard";
import type { CodexResponse } from "../echoes";

const TOOL_DETAIL_MAX = 4000;

function clampToolDetail(text: string, max = TOOL_DETAIL_MAX): { text: string; omitted: number } {
  if (text.length <= max) return { text, omitted: 0 };
  return { text: text.slice(0, max), omitted: text.length - max };
}

/** thinking ブロック — default 閉、streaming 中の末尾ブロックは live 表示。木の中では冒頭 1 行を添える。 */
function ThinkingBlock(props: { text: string; active: Accessor<boolean>; liner?: boolean }) {
  const [open, setOpen] = createSignal(false);
  return (
    <div class="echoes-thinking">
      <button
        class={["echoes-thinking-toggle", { live: props.active() }]}
        onClick={() => setOpen(!open())}
      >
        <span class={["echoes-thinking-caret", { open: open() }]}>
          ▸
        </span>
        <span class="echoes-thinking-label">思考</span>
        <Show when={props.liner && headLine(props.text)}>
          {(t) => <span class="echoes-tool-summary">{t()}</span>}
        </Show>
      </button>
      <Show when={open()}>
        <div class="echoes-thinking-body">{props.text}</div>
      </Show>
    </div>
  );
}

/** tool detail の 1 節（input / result）。長文は clamp し、省略数を明示する。 */
function ToolDetail(props: { label: string; text: string }) {
  const clamped = createMemo(() => clampToolDetail(props.text));
  return (
    <div class="echoes-tool-detail">
      <div class="echoes-tool-detail-label">{props.label}</div>
      <pre class="echoes-tool-detail-body">{clamped().text}</pre>
      <Show when={clamped().omitted > 0}>
        <div class="echoes-tool-detail-omitted">…{clamped().omitted} 文字省略</div>
      </Show>
    </div>
  );
}

/** tool 行 — アイコン + name + input 要約、✓/✗、input / result 折りたたみ。 */
function ToolRow(props: { block: ToolBlock }) {
  const [open, setOpen] = createSignal(false);
  const inputText = createMemo(() => formatToolInput(props.block.input));
  const resultText = createMemo(() => formatToolResult(props.block.result));
  const hasDetail = createMemo(() => inputText() !== null || resultText() !== null);
  const oneLiner = createMemo(
    () => toolOneLiner(props.block.name, props.block.input) ?? (props.block.summary || null),
  );
  return (
    <div class="echoes-tool-wrap">
      <div
        class={[
          "echoes-tool",
          {
            done: props.block.done,
            error: props.block.error,
            clickable: hasDetail(),
          },
        ]}
        onClick={() => hasDetail() && setOpen(!open())}
      >
        <Show when={hasDetail()}>
          <span class={["echoes-thinking-caret", { open: open() }]}>▸</span>
        </Show>
        <span class="echoes-tool-spinner" />
        <span class="echoes-tool-icon">🔧</span>
        <span class="echoes-tool-name">{props.block.name}</span>
        <Show when={oneLiner()}>
          {(t) => (
            <span class="echoes-tool-summary" title={props.block.fullPath ?? t()}>
              {t()}
            </span>
          )}
        </Show>
        <span class="echoes-tool-status">
          {props.block.error ? "✗" : props.block.done ? "✓" : "実行中…"}
        </span>
      </div>
      <Show when={open() && hasDetail()}>
        <div class="echoes-tool-body">
          <Show when={inputText()}>{(t) => <ToolDetail label="input" text={t()} />}</Show>
          <Show when={resultText()}>{(t) => <ToolDetail label="result" text={t()} />}</Show>
        </div>
      </Show>
    </div>
  );
}

/** 連続同名 tool run（Read ×N 等）を 1 行に畳む accordion（VP `ToolGroupRow` 踏襲）。 */
function ToolGroupRow(props: { name: string; tools: Accessor<ToolBlock[]> }) {
  const [open, setOpen] = createSignal(false);
  const count = () => props.tools().length;
  const status = createMemo(() => toolGroupStatus(props.tools()));
  const anyError = createMemo(() => props.tools().some((t) => t.error));
  const headLiner = createMemo(() => {
    const first = props.tools()[0];
    if (!first) return null;
    return toolOneLiner(first.name, first.input) ?? (first.summary || null);
  });
  return (
    <div class="echoes-tool-wrap">
      <button
        type="button"
        class={[
          "echoes-tool",
          "echoes-toolgroup-toggle",
          {
            done: !status().running && !anyError(),
            error: !status().running && anyError(),
            clickable: true,
          },
        ]}
        onClick={() => setOpen(!open())}
      >
        <span class={["echoes-thinking-caret", { open: open() }]}>▸</span>
        <Show when={status().running}>
          <span class="echoes-tool-spinner" />
        </Show>
        <span class="echoes-tool-icon">🔧</span>
        <span class="echoes-tool-name">{props.name}</span>
        <span class="echoes-toolgroup-count">×{count()}</span>
        <Show when={headLiner()}>
          {(t) => <span class="echoes-tool-summary">{t()} ほか</span>}
        </Show>
        <span class="echoes-tool-status">{status().label}</span>
      </button>
      <Show when={open()}>
        <div class="echoes-toolgroup-body">
          <For each={props.tools()}>{(t) => <ToolRow block={t} />}</For>
        </div>
      </Show>
    </div>
  );
}

/** 塊（activity run）の開閉の記憶。key = 先頭 tool の id（表示所有権は利用者 — VP doc 57 §4.5）。 */
const activityOpen = new Map<string, boolean>();

/**
 * activity run（tool / thinking の連続塊）を 1 root の木に畳む（VP `ActivityTree` 踏襲、doc 57 §4.2-4.3）。
 *
 * 走行中は畳んだまま root が「現在の 1 ライナー + (done/total)」を生更新し、完了で
 * 「✓ N tools」に収束する。既定 = 畳み。利用者が開いたら stream 追記でも turn 完了でも閉じない。
 */
function ActivityTree(props: { run: Accessor<Block[]>; tailStreaming: Accessor<boolean> }) {
  const key = (props.run().find((i) => i.kind === "tool") as ToolBlock | undefined)?.id ?? "";
  const [open, setOpenRaw] = createSignal(activityOpen.get(key) ?? false);
  const setOpen = (v: boolean) => {
    if (key) activityOpen.set(key, v);
    setOpenRaw(v);
  };
  const st = createMemo(() => activityRunStatus(props.run(), props.tailStreaming()));
  const doneLabel = () => {
    const s = st();
    return `${s.anyError ? "✗" : "✓"} ${s.totalTools} tools`;
  };
  return (
    <div
      class={[
        "echoes-activity",
        {
          done: !st().running && !st().anyError,
          error: !st().running && st().anyError,
        },
      ]}
    >
      <button type="button" class="echoes-activity-head" onClick={() => setOpen(!open())}>
        <span class={["echoes-thinking-caret", { open: open() }]}>▸</span>
        <Show
          when={st().running}
          fallback={<span class="echoes-activity-summary">{doneLabel()}</span>}
        >
          <span class="echoes-tool-spinner" />
          <span class="echoes-tool-summary">{st().liner ?? "作業中"}</span>
          <span class="echoes-activity-count">
            ({st().doneTools}/{st().totalTools})
          </span>
        </Show>
      </button>
      <Show when={open()}>
        <div class="echoes-activity-body">
          <For each={props.run()}>
            {(block, i) => {
              if (block.kind === "thinking") {
                return (
                  <ThinkingBlock
                    text={block.text}
                    liner
                    active={() => props.tailStreaming() && i() === props.run().length - 1}
                  />
                );
              }
              if (block.kind !== "tool") return null;
              const role = createMemo(() => classifyToolRun(props.run(), i()));
              return (
                <Switch>
                  <Match when={role().role === "member"}>{null}</Match>
                  <Match when={role().role === "head"}>
                    <ToolGroupRow
                      name={block.name}
                      tools={() => (role() as { role: "head"; run: ToolBlock[] }).run}
                    />
                  </Match>
                  <Match when={true}>
                    <ToolRow block={block} />
                  </Match>
                </Switch>
              );
            }}
          </For>
        </div>
      </Show>
    </div>
  );
}

/** plan ウィジェット — 最新 Plan を 1 個。completed=✓打消し / in_progress=▶強調 / pending=○。 */
function PlanWidget(props: { entries: Accessor<PlanEntry[]> }) {
  return (
    <Show when={props.entries().length > 0}>
      <div class="echoes-plan">
        <div class="echoes-plan-title">Plan</div>
        <For each={props.entries()}>
          {(e) => (
            <div class={["echoes-plan-item", { [e.status]: true }]}>
              <span class="echoes-plan-mark">
                {e.status === "completed" ? "✓" : e.status === "in_progress" ? "▶" : "○"}
              </span>
              <span class="echoes-plan-text">
                {e.status === "in_progress" ? (e.active_form ?? e.content) : e.content}
              </span>
            </div>
          )}
        </For>
      </div>
    </Show>
  );
}

interface ChatLogProps {
  readOnly?: boolean;
  busy?: boolean;
  state: ChatState;
  /** 最下部追従のため App が ref を受け取る（scroll 制御は App が持つ）。 */
  logRef: (el: HTMLDivElement) => void;
  /** active セッションの engine。 */
  engine: EngineId;
  /** D5c: picker が表示中の alias（明示選択 > 実測 > default）。 */
  modelValue: ModelAlias;
  /** D5c: 選択 ≠ 実測（次メッセージから適用）を示すか。 */
  modelPending: boolean;
  /** D5c: picker 変更ハンドラ（set_model を送る）。 */
  onModelChange: (alias: ModelAlias) => void;
  /** C3: セレクタが表示する承認モード（engine 観測値 or 選択値）。 */
  codexPermissionPending?: boolean;
  onCodexPermissionChange?: (mode: import("../echoes").CodexPermission) => void;
  /** Codex の model / effort の保存（host が `codex_config` を出すときだけ使う）。 */
  onCodexRefresh?: () => void;
  onCodexSelection?: (model: string, effort: string) => void;
  /** Codex のモード（通常 / Plan）の変更。 */
  onCodexMode?: (mode: string) => void;
  permissionMode: PermissionMode;
  /** C3: 承認モード変更ハンドラ（set_permission_mode を送る。即反映）。 */
  onPermissionModeChange: (mode: PermissionMode) => void;
  /** C3: 承認カードの判断ハンドラ（respond_permission を送り、カードを閉じる）。 */
  onPermissionDecide: (requestId: string, decision: PermissionDecision) => void;
  onCodexRespond?: (requestId: string, response: CodexResponse) => void;
  /** Gemini (`agy`) の設定面（モデル・思考の深さ・進め方、design 44）。 */
  agyConfig?: AgyConfigView | null;
  onAgyConfigChange?: (configId: string, value: string) => void;
}

export default function ChatLog(props: ChatLogProps) {
  const s = () => props.state;
  const pct = () => ctxPct(s().contextTokens, s().contextWindow);

  return (
    <>
      <Show when={props.readOnly}>
        <header class="chat-head">
          <span class="echoes-engine-badge" title="過去の会話（閲覧のみ）">
            {engineLabel(props.engine)}
          </span>
          <span class="chat-head-right">
            <Show when={s().cost != null}>
              <span class="echoes-cost">${s().cost!.toFixed(4)}</span>
            </Show>
            <Show when={pct() !== null}>
              <span
                class={["echoes-context", { warn: pct()! >= 60, crit: pct()! >= 85 }]}
                title={`context ${s().contextTokens?.toLocaleString()} / ${s().contextWindow?.toLocaleString()} tokens`}
              >
                <span class="echoes-context-bar">
                  <span class="echoes-context-fill" style={{ width: `${pct()}%` }} />
                </span>
                <span class="echoes-context-pct">{pct()}%</span>
              </span>
            </Show>
          </span>
        </header>
      </Show>
      <PlanWidget entries={() => s().plan} />
      <div class="chat-log" ref={props.logRef}>
        <For each={s().turns}>
          {(turn, turnIdx) => {
            if (turn.role === "user") {
              return <div class="msg user">{turn.text}</div>;
            }
            const isLastTurn = () => turnIdx() === s().turns.length - 1;
            return (
              <div class="echoes-turn">
                <For each={turn.blocks}>
                  {(block, blockIdx) => {
                    if (block.kind === "thinking" || block.kind === "tool") {
                      const arole = createMemo(() => classifyActivityRun(turn.blocks, blockIdx()));
                      const tailStreaming = () => {
                        const r = arole();
                        return (
                          r.role === "head" &&
                          isLastTurn() &&
                          r.run[r.run.length - 1] === turn.blocks[turn.blocks.length - 1] &&
                          s().streaming
                        );
                      };
                      return (
                        <Switch>
                          <Match when={arole().role === "member"}>{null}</Match>
                          <Match when={arole().role === "head"}>
                            <ActivityTree
                              run={() => (arole() as { role: "head"; run: Block[] }).run}
                              tailStreaming={tailStreaming}
                            />
                          </Match>
                          <Match when={true}>
                            {(() => {
                              if (block.kind === "thinking") {
                                return (
                                  <ThinkingBlock
                                    text={block.text}
                                    // 末尾 block かつ末尾 turn 進行中 = 今まさに考え中 → live 表示。
                                    active={() =>
                                      isLastTurn() &&
                                      blockIdx() === turn.blocks.length - 1 &&
                                      s().streaming
                                    }
                                  />
                                );
                              }
                              return <ToolRow block={block} />;
                            })()}
                          </Match>
                        </Switch>
                      );
                    }
                    if (block.kind === "notice") {
                      return <details class="echoes-notice"><summary>Agent からの通知</summary><p>{block.text}</p></details>;
                    }
                    return <Markdown class="msg assistant" text={block.text} />;
                  }}
                </For>
              </div>
            );
          }}
        </For>
        {/* C3: 承認カード。engine は応答まで turn を止めているので、cursor より前
            （= 会話の最前線）に置いて必ず目に入る位置にする。 */}
        <For each={s().pendingPermissions}>
          {(req) => (
            <PermissionCard
              req={req}
              onDecide={(d) => props.onPermissionDecide(req.request_id, d)}
            />
          )}
        </For>
        <Show when={props.onCodexRespond}>
          <For each={s().codexRequests.map(req => req.request_id)}>{id => <CodexRequestCard
            request={s().codexRequests.find(req => req.request_id === id)!}
            sending={s().codexSending.includes(id)} error={s().codexErrors[id]}
            onRespond={response => props.onCodexRespond?.(id, response)} />}</For>
        </Show>
        <Show when={s().streaming}>
          <div class="echoes-cursor" />
        </Show>
      </div>
    </>
  );
}
