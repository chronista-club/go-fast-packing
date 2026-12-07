/** 案件表示の状態遷移。Chatの状態やDOM/IPCは持たない。 */
import {
  DEFAULT_SHELL,
  EMPTY_FACTS,
  applyPaneState,
  applyPhases,
  type ShellState,
  type PhaseFacts,
  type PhasesEvent,
  type PaneStateEvent,
} from "../apps/estimate/phases";
import { mergeSourcesEvent, type SourcesEvent } from "./sources";
import {
  mergeEstimateEvent,
  pageKey,
  withPageCapped,
  type EstimateView,
  type EstimateEvent,
  type PageEvent,
} from "../apps/estimate/estimate";
import type { PlanEvent, PlanView } from "../apps/cad/plan";
export interface ProjectViewState {
  activeId: string | null;
  pending: Map<string, string>;
  sequence: number;
  epoch: string;
  panePending: Map<string, string>;
  paneErrors: Map<string, string>;
  /** attach後の初回復元を待ち、未読の設定を既定値で上書きしない。 */
  paneRestored: boolean;
  paneEdits: Partial<ShellState>;
  paneSaveDeferred: boolean;
  shell: ShellState;
  facts: Map<string, PhaseFacts>;
  sources: Map<string, SourcesEvent>;
  estimates: Map<string, EstimateView>;
  pages: Map<string, Map<string, PageEvent | null>>;
  /** 図面文書（`gfp:plan`、design 16）。案件ごと */
  plans: Map<string, PlanView>;
  /** 案件ごとに最後に受け取った `gfp:plan` の番号（集め始めた順）。古い配信を捨てるのに使う */
  planSeq: Map<string, number>;
  /** 同じく `gfp:phases`（工程の事実）と `gfp:estimate`（積算の材料）の番号。図面文書と同じ集めで同じ番号が付く */
  factsSeq: Map<string, number>;
  estimateSeq: Map<string, number>;
}

export function emptyProjectView(): ProjectViewState {
  return {
    activeId: null,
    pending: new Map(),
    sequence: 0,
    epoch: Array.from(crypto.getRandomValues(new Uint32Array(4)), (n) =>
      n.toString(16),
    ).join("-"),
    panePending: new Map(),
    paneErrors: new Map(),
    paneRestored: false,
    paneEdits: {},
    paneSaveDeferred: false,
    shell: {
      ...DEFAULT_SHELL,
    },
    facts: new Map(),
    sources: new Map(),
    estimates: new Map(),
    pages: new Map(),
    plans: new Map(),
    planSeq: new Map(),
    factsSeq: new Map(),
    estimateSeq: new Map(),
  };
}
// 人による切替もnative通知による切替も、同じ境界で表示状態を切り替える。
export function activateProject(
  state: ProjectViewState,
  id: string | null,
): ProjectViewState {
  if (state.activeId === id) return state;
  return {
    ...state,
    activeId: id,
    paneRestored: false,
    paneEdits: {},
    paneSaveDeferred: false,
    shell: {
      ...DEFAULT_SHELL,
      companionSide: state.shell.companionSide,
    },
    pages: new Map(),
    pending: new Map(),
  };
}

export function receivePage(
  state: ProjectViewState,
  event: PageEvent,
): ProjectViewState {
  const key = pageKey(event.file, event.page);
  if (
    event.project_id !== state.activeId ||
    event.request_id == null ||
    state.pending.get(key) !== event.request_id
  )
    return state;
  const pending = new Map(state.pending);
  pending.delete(key);
  const pages = new Map(state.pages);
  pages.set(
    event.project_id,
    withPageCapped(
      pages.get(event.project_id) ?? new Map(),
      pageKey(event.file, event.page),
      event,
    ),
  );
  return {
    ...state,
    pages,
    pending,
  };
}

export function receiveSources(
  state: ProjectViewState,
  event: SourcesEvent,
): ProjectViewState {
  const sources = new Map(state.sources);
  const previous = sources.get(event.project_id);
  const next = mergeSourcesEvent(previous, event);
  sources.set(event.project_id, next);
  const changed =
    previous != null && previous.snapshot?.id !== next.snapshot?.id;
  if (event.project_id === state.activeId && changed)
    return {
      ...state,
      sources,
      pages: new Map(),
      pending: new Map(),
    };
  return {
    ...state,
    sources,
  };
}

/**
 * 案件ごとに最後に受け取った番号と比べ、古い配信なら null（捨てる）。受け取るなら、番号を覚えた新しい表。
 * 番号は native が集め始めた順に付ける（増えるだけ）。配り直しは並んで走るので、届く順と読んだ順が入れ替わりうる。
 * 番号の無い配信（番号を付ける前の native）は受け取る。
 */
function fresh(seen: Map<string, number>, event: { project_id: string; seq?: number }): Map<string, number> | null {
  const last = seen.get(event.project_id);
  if (event.seq != null && last != null && event.seq < last) return null;
  const next = new Map(seen);
  if (event.seq != null) next.set(event.project_id, event.seq);
  return next;
}

export function receiveFacts(
  state: ProjectViewState,
  event: PhasesEvent,
): ProjectViewState {
  const factsSeq = fresh(state.factsSeq, event);
  if (!factsSeq) return state;
  const facts = new Map(state.facts);
  facts.set(event.project_id, event.facts);
  return {
    ...state,
    facts,
    factsSeq,
    shell: applyPhases(state.shell, event, state.activeId),
  };
}

export function receiveEstimate(
  state: ProjectViewState,
  event: EstimateEvent,
): ProjectViewState {
  const estimateSeq = fresh(state.estimateSeq, event);
  if (!estimateSeq) return state;
  const estimates = new Map(state.estimates);
  estimates.set(
    event.project_id,
    mergeEstimateEvent(estimates.get(event.project_id), event.view),
  );
  return {
    ...state,
    estimates,
    estimateSeq,
  };
}

/** `gfp:plan`（図面文書の事実、design 16）を案件ごとに置き換える。 */
export function receivePlan(
  state: ProjectViewState,
  event: PlanEvent,
): ProjectViewState {
  // 集め始めた順で古い配信は捨てる。別の配り直し（Agent の turn の完了など）が、画面の採用より前に読み始めて後から届くと、
  // 新しい版を古い版で上書きしてしまう（team-b の deep レビュー、2026-11-20）。
  const planSeq = fresh(state.planSeq, event);
  if (!planSeq) return state;
  const plans = new Map(state.plans);
  plans.set(event.project_id, event.view);
  return { ...state, plans, planSeq };
}

/** 人が操作した項目だけを記録する。false・nullへの明示変更も保持する。 */
export function editPane(state: ProjectViewState, patch: Partial<ShellState>): ProjectViewState {
  return {
    ...state,
    shell: { ...state.shell, ...patch },
    paneEdits: state.paneRestored ? state.paneEdits : { ...state.paneEdits, ...patch },
  };
}

export function receivePane(
  state: ProjectViewState,
  event: PaneStateEvent,
): ProjectViewState {
  if (event.project_id !== state.activeId || state.paneRestored) return state;
  return {
    ...state,
    paneRestored: true,
    paneEdits: {},
    shell: {
      ...applyPaneState(
        state.shell,
        event,
        state.activeId,
        state.facts.get(event.project_id) ?? EMPTY_FACTS,
      ),
      ...state.paneEdits,
    },
  };
}

/** 描画要求を予約する。再試行も新しい要求番号を使う。 */
export function beginPage(
  state: ProjectViewState,
  file: string,
  page: number,
  retry = false,
) {
  const id = state.activeId;
  const key = pageKey(file, page);
  if (id == null || (!retry && state.pages.get(id)?.has(key)))
    return {
      state,
      request: null,
    };
  const request_id = `${state.epoch}:${state.sequence + 1}`;
  const pending = new Map(state.pending);
  pending.set(key, request_id);
  const pages = new Map(state.pages);
  pages.set(id, withPageCapped(pages.get(id) ?? new Map(), key, null));
  return {
    state: {
      ...state,
      pages,
      pending,
      sequence: state.sequence + 1,
    },
    request: {
      type: "render_page",
      project_id: id,
      file,
      page,
      request_id,
    },
  };
}

/** 案件削除時にその案件の表示材料を捨てる。 */
export function forgetProject(
  state: ProjectViewState,
  id: string,
): ProjectViewState {
  const facts = new Map(state.facts);
  facts.delete(id);
  const sources = new Map(state.sources);
  sources.delete(id);
  const estimates = new Map(state.estimates);
  estimates.delete(id);
  const pages = new Map(state.pages);
  pages.delete(id);
  const panePending = new Map(state.panePending);
  panePending.delete(id);
  const paneErrors = new Map(state.paneErrors);
  paneErrors.delete(id);
  const plans = new Map(state.plans);
  plans.delete(id);
  const planSeq = new Map(state.planSeq);
  planSeq.delete(id);
  const factsSeq = new Map(state.factsSeq);
  factsSeq.delete(id);
  const estimateSeq = new Map(state.estimateSeq);
  estimateSeq.delete(id);
  return {
    ...state,
    facts,
    sources,
    estimates,
    pages,
    plans,
    planSeq,
    factsSeq,
    estimateSeq,
    panePending,
    paneErrors,
    pending: state.activeId === id ? new Map() : state.pending,
  };
}

export interface PaneSavedEvent {
  project_id: string;
  request_id?: string | null;
  error: string | null;
}

export function beginPaneSave(state: ProjectViewState) {
  const id = state.activeId;
  if (id == null)
    return {
      state,
      request: null,
    };
  if (!state.paneRestored)
    return {
      state: { ...state, paneSaveDeferred: true },
      request: null,
    };
  const request_id = `${state.epoch}:${state.sequence + 1}`;
  const panePending = new Map(state.panePending);
  panePending.set(id, request_id);
  return {
    state: {
      ...state,
      paneSaveDeferred: false,
      sequence: state.sequence + 1,
      panePending,
    },
    request: {
      project_id: id,
      request_id,
    },
  };
}

export function receivePaneSaved(
  state: ProjectViewState,
  event: PaneSavedEvent,
): ProjectViewState {
  if (
    event.request_id == null ||
    state.panePending.get(event.project_id) !== event.request_id
  )
    return state;
  const panePending = new Map(state.panePending);
  panePending.delete(event.project_id);
  const paneErrors = new Map(state.paneErrors);
  if (event.error != null) paneErrors.set(event.project_id, event.error);
  else paneErrors.delete(event.project_id);
  return {
    ...state,
    panePending,
    paneErrors,
  };
}
