import type { CompanionSide } from "../../shell/components/AppShell";
import { isEstimateStep, type EstimateStep } from "./workspace";
import { SCREENS, type EntryScreen } from "../../shell/packages";
import { isCadStep, type CadStep } from "../cad/workspace";

export type PhaseKind = "sources" | "extract" | "estimate" | "refine" | "deliver";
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

export function isScreenKind(v: unknown): v is ScreenKind {
  return typeof v === "string" && SCREEN_KINDS.has(v);
}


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
  sessions: SessionFacts[];
  deliveries: DeliveryFacts[];
  store_error?: string;
}

export interface PhasesEvent {
  project_id: string;
  facts: PhaseFacts;
  seq?: number;
}

export const EMPTY_FACTS: PhaseFacts = { sources: null, sessions: [], deliveries: [] };


export interface PaneState {
  last_screen: ScreenKind | null;
  companion_open: boolean;
  companion_side: CompanionSide;
  estimate_step?: EstimateStep;
  estimate_session_id?: string | null;
  cad_step?: CadStep;
}

export interface PaneStateEvent {
  project_id: string;
  pane: { last_screen?: string; companion_open?: boolean; companion_side?: string; estimate_step?: string; estimate_session_id?: string | null; cad_step?: string } | null;
  navigate?: boolean;
}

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


export interface ShellState {
  screen: ScreenKind;
  pinned: boolean;
  companionOpen: boolean;
  companionSide: CompanionSide;
  estimateStep?: EstimateStep;
  estimateSessionId?: string | null;
  cadStep?: CadStep;
}

export const DEFAULT_SHELL: ShellState = {
  screen: "project",
  pinned: true,
  companionOpen: true,
  companionSide: "right",
};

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

export function applyPhases(prev: ShellState, ev: PhasesEvent, activeId: string | null): ShellState {
  if (ev.project_id !== activeId || prev.pinned) return prev;
  const next = defaultScreen(ev.facts);
  return next === prev.screen ? prev : { ...prev, screen: next };
}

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


const primary = (f: PhaseFacts): SessionFacts | null => f.sessions[0] ?? null;

function latestDelivery(f: PhaseFacts): DeliveryFacts | null {
  const s = primary(f);
  if (!s) return null;
  return f.deliveries.find((d) => d.session_id === s.id) ?? null;
}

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

export function currentPhase(states: Record<PhaseKind, PhaseState>): PhaseKind {
  return PHASES.find((p) => states[p.kind] !== "done")?.kind ?? "deliver";
}

export function defaultScreen(f: PhaseFacts): ScreenKind {
  if (!f.sources && f.sessions.length === 0) return "sources";
  return currentPhase(phaseStates(f));
}
