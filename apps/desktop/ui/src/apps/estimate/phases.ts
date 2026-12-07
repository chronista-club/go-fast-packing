/**
 * 工程（S2、docs/PANE-MECHANISM.md §6）— 純関数。
 *
 * native は案件フォルダの 3 ファイル（sources.json / estimate/sessions.json / estimate/deliveries.jsonl）
 * から**事実**（`PhaseFacts`）を集めて `gfp:phases` で配るだけ。現在地・完了・未着手の判定と、
 * 工程ビューの文はここで決める（UI 語彙に近く、bun で安く回帰できる）。
 *
 * 工程は 5 段（資料 → 抽出 → 積算 → 精緻化 → 納品）。承認（検印）は v1 では出さない（別 spec）。
 * 各工程に Screen がある: 資料は SourcesScreen、他は工程ビュー（PhaseScreen）。
 */
import type { CompanionSide } from "../../shell/components/AppShell";
import { receivedLabel } from "../../workspace/sources";
import { isEstimateStep, type EstimateStep } from "./workspace";
import { SCREENS, type EntryScreen } from "../../shell/packages";
import { isCadStep, type CadStep } from "../cad/workspace";

export type PhaseKind = "sources" | "extract" | "estimate" | "refine" | "deliver";
/** 共通・専門パッケージの入口（shell/packages.ts）、旧積算入口と既存の積算工程。 */
export type ScreenKind = PhaseKind | "estimate-tool" | EntryScreen;
export type PhaseState = "todo" | "doing" | "done";

export const PHASES: { kind: PhaseKind; label: string }[] = [
  { kind: "sources", label: "資料" },
  { kind: "extract", label: "抽出" },
  { kind: "estimate", label: "積算" },
  { kind: "refine", label: "精緻化" },
  { kind: "deliver", label: "納品" },
];

const SCREEN_KINDS: ReadonlySet<string> = new Set(["estimate-tool", ...SCREENS.map(s => s.screen), ...PHASES.map(p => p.kind)]);

export function isPhaseScreen(screen: ScreenKind): screen is PhaseKind {
  return PHASES.some(p => p.kind === screen);
}

export function isScreenKind(v: unknown): v is ScreenKind {
  return typeof v === "string" && SCREEN_KINDS.has(v);
}

// ---------------------------------------------------------------------------
// 事実（Rust `phases::PhaseFacts` の serde 表現）
// ---------------------------------------------------------------------------

export interface SourcesFacts {
  snapshots: number;
  files: number;
  sheets: number;
  received_at: string | null;
  label: string | null;
  confidence: "confirmed" | "assumed" | "placeholder";
}

export interface SessionFacts {
  id: string;
  project_name: string;
  revision: number;
  item_count: number;
  /** confirmed でない明細の数（CSV 末尾の要確定リストと同じ規則）。 */
  pending_confirmations: number;
  document_count: number;
  snapshot_id: string | null;
  updated_at: string;
}

export interface DeliveryFacts {
  session_id: string;
  path: string | null;
  revision: number | null;
  snapshot_id: string | null;
  delivered_at: string;
  size: number;
}

export interface PhaseFacts {
  sources: SourcesFacts | null;
  /** 更新の新しい順（先頭 = 現在のセッション）。 */
  sessions: SessionFacts[];
  /** 新しい順。 */
  deliveries: DeliveryFacts[];
  /** 資料/積算/納品台帳を読めなかった理由（版が新しい等）。 */
  store_error?: string;
}

/** `gfp:phases` の detail。 */
export interface PhasesEvent {
  project_id: string;
  facts: PhaseFacts;
  /** 集め始めた順の番号（native、増えるだけ）。古い配信を捨てるのに使う */
  seq?: number;
}

export const EMPTY_FACTS: PhaseFacts = { sources: null, sessions: [], deliveries: [] };

// ---------------------------------------------------------------------------
// 画面 state（Rust `PaneState`、docs/PANE-MECHANISM.md §3）
// ---------------------------------------------------------------------------

export interface PaneState {
  /** null = 未 pin（工程の現在地に追従中）。人が Screen を選ぶと入る。 */
  last_screen: ScreenKind | null;
  companion_open: boolean;
  companion_side: CompanionSide;
  estimate_step?: EstimateStep;
  estimate_session_id?: string | null;
  /** CAD で閲覧中の STEP（design 39）。図面文書の確定・完了状態ではない。 */
  cad_step?: CadStep;
}

/** `gfp:pane-state` の detail（native の記録そのまま。未記録なら null）。 */
export interface PaneStateEvent {
  project_id: string;
  pane: { last_screen?: string; companion_open?: boolean; companion_side?: string; estimate_step?: string; estimate_session_id?: string | null; cad_step?: string } | null;
}

/**
 * 復元値の検証（純関数）。未記録（null / undefined）は null。記録があれば、`last_screen` は既知の Screen
 * だけ受け、未知（S1 の "chat" 等）は null = 「工程の現在地」に倒す — **チャットの開閉 / 左右は捨てない**。
 * companion_side の不正は right。native は中身を解釈しないので、ここが唯一の砦。
 */
export function normalizePaneState(raw: PaneStateEvent["pane"] | undefined): PaneState | null {
  if (!raw) return null;
  return {
    last_screen: isScreenKind(raw.last_screen) ? raw.last_screen : null,
    companion_open: raw.companion_open === true,
    companion_side: raw.companion_side === "left" ? "left" : "right",
    ...(isEstimateStep(raw.estimate_step) ? {estimate_step:raw.estimate_step} : {}),
    ...(typeof raw.estimate_session_id === "string" && raw.estimate_session_id ? {estimate_session_id:raw.estimate_session_id} : {}),
    ...(isCadStep(raw.cad_step) ? {cad_step:raw.cad_step} : {}),
  };
}

// ---------------------------------------------------------------------------
// 器の state（App.tsx の配線を純関数に）
// ---------------------------------------------------------------------------

/** AppShell の器の state（GUI 側）。`pinned` = 復元 / ユーザー操作で Screen が決まった（false = 現在地に追従）。 */
export interface ShellState {
  screen: ScreenKind;
  pinned: boolean;
  companionOpen: boolean;
  companionSide: CompanionSide;
  estimateStep?: EstimateStep;
  estimateSessionId?: string | null;
  cadStep?: CadStep;
}

/** 起動直後は案件ホーム。積算の事実が届いても自動で工程画面へ移動しない。 */
export const DEFAULT_SHELL: ShellState = {
  screen: "project",
  pinned: true,
  companionOpen: true,
  companionSide: "right",
};

/**
 * `gfp:pane-state`（attach 時の復元）を器に当てる（純関数）。active でない project の分は無視。
 * 未記録なら案件ホーム（チャットは開く。左右は前の project の好みを引き継ぐ）。
 * 記録があれば `last_screen` が null（追従中に記録された）なら追従、あれば pin。
 */
export function applyPaneState(
  prev: ShellState,
  ev: PaneStateEvent,
  activeId: string | null,
  facts: PhaseFacts,
): ShellState {
  if (ev.project_id !== activeId) return prev;
  const pane = normalizePaneState(ev.pane);
  if (!pane) return { ...prev, screen: "project", pinned: true, companionOpen: true };
  return {
    screen: pane.last_screen ?? defaultScreen(facts),
    pinned: pane.last_screen != null,
    companionOpen: pane.companion_open,
    companionSide: pane.companion_side,
    ...(pane.estimate_step ? {estimateStep:pane.estimate_step} : {}),
    ...(pane.estimate_session_id ? {estimateSessionId:pane.estimate_session_id} : {}),
    ...(pane.cad_step ? {cadStep:pane.cad_step} : {}),
  };
}

/** `gfp:phases`（事実の更新）を器に当てる（純関数）。追従中（!pinned）の active project だけ Screen が動く。 */
export function applyPhases(prev: ShellState, ev: PhasesEvent, activeId: string | null): ShellState {
  if (ev.project_id !== activeId || prev.pinned) return prev;
  const next = defaultScreen(ev.facts);
  return next === prev.screen ? prev : { ...prev, screen: next };
}

/** native へ送る画面 state（`screen_changed` の payload）。追従中は `screen: null`（記録しても pin にならない）。 */
export function paneStateOf(shell: ShellState): {
  screen: ScreenKind | null;
  companion_open: boolean;
  companion_side: CompanionSide;
  estimate_step?: EstimateStep;
  estimate_session_id?: string | null;
  cad_step?: CadStep;
} {
  return {
    screen: shell.pinned ? shell.screen : null,
    companion_open: shell.companionOpen,
    companion_side: shell.companionSide,
    ...(shell.estimateStep ? {estimate_step:shell.estimateStep} : {}),
    ...(shell.estimateSessionId !== undefined ? {estimate_session_id:shell.estimateSessionId} : {}),
    ...(shell.cadStep ? {cad_step:shell.cadStep} : {}),
  };
}

// ---------------------------------------------------------------------------
// 判定
// ---------------------------------------------------------------------------

/** 現在のセッション（更新の新しい順の先頭）。 */
const primary = (f: PhaseFacts): SessionFacts | null => f.sessions[0] ?? null;

/** 現在のセッションの最新の納品（他セッションの納品は数えない）。 */
function latestDelivery(f: PhaseFacts): DeliveryFacts | null {
  const s = primary(f);
  if (!s) return null;
  return f.deliveries.find((d) => d.session_id === s.id) ?? null;
}

/**
 * 工程の状態（純関数）。
 *
 * | 工程 | done | doing | todo |
 * |---|---|---|---|
 * | 資料 | 図面の目次がある | ファイルはあるが読めていない（未DL / 目次失敗） | 台帳なし / 空 |
 * | 抽出 | 資料を束ねたセッションがある | セッションはあるが資料 0 | セッションなし |
 * | 積算 | 明細がある | セッションはあるが明細 0 | セッションなし |
 * | 精緻化 | 全行 confirmed | 確定した行がある（手が入っている）が要確定が残る | 明細なし / 全行が要確定（初期積算のまま） |
 * | 納品 | 最新の revision で納品済み（版不明の旧記録も済み扱い） | 納品の後にセッションが進んだ（再納品が要るかも） | 納品なし |
 *
 * 「手が入った」を revision で見ない: AddItem / AddDocument でも revision は進む（gfp-estimate `mutate`）ので
 * 初期積算でも > 1 になる（レビュー指摘）。確定行の有無なら明細側の事実だけで決まる。
 */
export function phaseStates(f: PhaseFacts): Record<PhaseKind, PhaseState> {
  const src = f.sources;
  const sources: PhaseState = !src ? "todo" : src.sheets > 0 ? "done" : src.files > 0 ? "doing" : "todo";
  const s = primary(f);
  const extract: PhaseState = !s ? "todo" : s.document_count > 0 ? "done" : "doing";
  const estimate: PhaseState = !s ? "todo" : s.item_count > 0 ? "done" : "doing";
  const refine: PhaseState =
    !s || s.item_count === 0
      ? "todo"
      : s.pending_confirmations === 0
        ? "done"
        : s.item_count - s.pending_confirmations > 0
          ? "doing"
          : "todo";
  const d = latestDelivery(f);
  const deliver: PhaseState =
    !s || !d ? "todo" : d.revision == null || d.revision === s.revision ? "done" : "doing";
  return { sources, extract, estimate, refine, deliver };
}

/** 現在地 = 左から最初の未完了。全部完了なら納品。 */
export function currentPhase(states: Record<PhaseKind, PhaseState>): PhaseKind {
  return PHASES.find((p) => states[p.kind] !== "done")?.kind ?? "deliver";
}

/** state が無い project の Screen = 工程の現在地（データ未紐付けは資料）。 */
export function defaultScreen(f: PhaseFacts): ScreenKind {
  if (!f.sources && f.sessions.length === 0) return "sources";
  return currentPhase(phaseStates(f));
}

// ---------------------------------------------------------------------------
// 工程ビューの文
// ---------------------------------------------------------------------------

/** ISO 時刻 → `YYYY-MM-DD`（表示用。時刻は要らない）。 */
const ymd = (iso: string): string => iso.slice(0, 10);

/** 工程ビューに出す事実の行（純関数）。空の工程は「まだ〜ありません」の 1 行。 */
export function phaseSummary(kind: PhaseKind, f: PhaseFacts): string[] {
  const s = primary(f);
  if (kind !== "sources" && f.store_error) {
    return [`積算セッションを読めません: ${f.store_error}`];
  }
  switch (kind) {
    case "sources": {
      const src = f.sources;
      if (!src) return ["案件フォルダの図面がまだ台帳にありません"];
      const head = receivedLabel({
        id: "",
        received_at: src.received_at,
        label: src.label,
        confidence: src.confidence,
      });
      return [head, `図面 ${src.sheets} 枚 / ファイル ${src.files} / 受領図 ${src.snapshots} セット`];
    }
    case "extract": {
      if (!s) return ["図面を読んだ積算セッションがまだありません"];
      return [
        `積算セッション「${s.project_name}」（revision ${s.revision}）`,
        s.document_count > 0 ? `資料 ${s.document_count} 件を束ねています` : "資料をまだ束ねていません（空案件）",
        s.snapshot_id ? "受領図に pin 済み" : "受領図に pin されていません（案件フォルダの図面を束ねると付きます）",
      ];
    }
    case "estimate": {
      if (!s) return ["積算セッションがまだありません"];
      return [s.item_count > 0 ? `明細 ${s.item_count} 行` : "明細がまだありません"];
    }
    case "refine": {
      if (!s || s.item_count === 0) return ["明細がまだありません"];
      const confirmed = s.item_count - s.pending_confirmations;
      if (s.pending_confirmations === 0) return [`全 ${s.item_count} 行が確定`];
      return [`要確定 ${s.pending_confirmations} 行 / 確定 ${confirmed} 行（明細 ${s.item_count} 行）`];
    }
    case "deliver": {
      const d = latestDelivery(f);
      if (!s || !d) return ["まだ納品していません"];
      const lines = [
        `最新の納品: ${d.path ?? "(置き場不明)"}（revision ${d.revision ?? "?"}、${ymd(d.delivered_at)}）`,
      ];
      if (d.revision != null && d.revision !== s.revision) {
        lines.push(
          `セッションはその後 revision ${s.revision} に進んでいます（明細が変わっていれば再納品が要ります）`,
        );
      }
      return lines;
    }
  }
}

/**
 * 「チャットに依頼文を入れる」で入力欄に入れる文（純関数）。完了 / 人の作業（資料）は空 = ボタンを出さない。
 * `nextStepHint` の説明文ではなく、そのまま送れる依頼文。
 */
export function nextStepPrompt(kind: PhaseKind, state: PhaseState): string {
  if (state === "done") return "";
  switch (kind) {
    case "sources":
      return "";
    case "extract":
      return "案件フォルダの図面を読んで積算セッションを作って";
    case "estimate":
      return "積算して、明細と決定論クロスチェックを出して";
    case "refine":
      return "要確定の明細を見直して、図面で裏が取れた行は確定に上げて";
    case "deliver":
      return "納品して";
  }
}

/** 次の一手（Agent に何を頼むか）。完了なら空。 */
export function nextStepHint(kind: PhaseKind, state: PhaseState): string {
  if (state === "done") return "";
  switch (kind) {
    case "sources":
      return state === "doing"
        ? "読めていない図面があります。未ダウンロードなら Finder で開き、資料画面の「再スキャン」を押してください"
        : "案件フォルダに図面（PDF）を置くと、開いたときに自動で読みます";
    case "extract":
      return "チャットで「図面を読んで積算セッションを作って」と頼むと、案件フォルダの図面から抽出します";
    case "estimate":
      return "チャットで「積算して」と頼むと、明細と決定論クロスチェックが作られます";
    case "refine":
      return "チャットで「要確定を潰して」「図面で裏が取れた行を確定に上げて」と頼みます";
    case "deliver":
      return state === "doing"
        ? "明細が進んでいます。チャットで「納品して」と頼むと新しい版の CSV が GFP/ に落ちます"
        : "チャットで「納品して」と頼むと GFP/見積_YYYYMMDD.csv が落ち、納品台帳に残ります";
  }
}
