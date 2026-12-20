import { createEffect, createMemo, createSignal, For, onCleanup, onSettled, Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import { CUButton } from "@chronista-club/creo-ui/controls";
import CadStepCards from "./CadStepCards";
import PlanPane from "./PlanPane";
import { currentDocument, formatUpdated, type PlanView } from "../plan";
import { editPrompt, gridLine, mentionPrompt, selectionLabel, type EditChange, type SelectedElement } from "../select";
import { applyPreview, areaChanges, commandFor, sameCommand, type PlanEditEvent, type PlanPreviewEvent } from "../edit";
import { begin as beginSession, documentChanged, editReply, IDLE, previewReply, timedOut, type Attempt, type EditSession, type EditStatus } from "../edit-session";
import { OPENING_DEFAULTS, openingCommand, placeOnWall, type OpeningDraft, type OpeningKind } from "../opening";
import { newPoints, pickWallPoint, WALL_DEFAULTS, wallCommand, type SnapPoint, type WallDraft, type WallKind } from "../wall";
import { pickOutlinePoint, splitCommand, splitName, type SplitDraft } from "../room";
import { requestId } from "../../../integrations/agent-chat/ai-settings";
import type { PageEvent } from "../../estimate/estimate";
import type { SourcesEvent } from "../../../workspace/sources";
import {
  CAD_PANELS, CAD_VIEWS, cadDocumentSummary, cadMessage, cadQuickAction, cadStepForLayout,
  formatM2, layoutForCadStep, stepEmptyText, stepPrompt, viewForStep,
  type CadPanelId, type CadStep, type CadViewMode,
} from "../workspace";
import { resolveFloorSketch, sketchPendingCount, sketchReflectPrompt, sketchStatusLabel } from "../sketch-state";

type Props = {
  workTasks?: JSX.Element;
  tasksOpen?: boolean;
  projectId: string;
  projectName: string;
  plan: PlanView;
  sources: SourcesEvent | null;
  pages?: Map<string, PageEvent | null>;
  onRenderPage?: (file: string, page: number) => void;
  onRetryPage?: (file: string, page: number) => void;
  step: CadStep;
  onStep: (step: CadStep) => void;
  onAsk: (text: string) => boolean;
  onMention: (line: (elsewhere: boolean) => string, document: string | null, standalone: string) => boolean;
  onRescanSources?: () => void;
  onOpenEstimateQuantities?: () => void;
  onOpenDelivery?: () => void;
};

const ACTOR_LABEL = { gui: "画面", agent: "Agent", external: "外部" } as const;
const WALL_SNAP_PX = 12;
/** native からの応答を待つ上限。過ぎたら、書けたか分からないと伝える（書けていれば図面文書の配り直しで分かる） */
const EDIT_TIMEOUT_MS = 15_000;

export default function CadWorkspace(props: Props) {
  const initialLayout = createMemo(() => layoutForCadStep(props.step));
  // 主ビュー（平面 / 立体 / 展開図）とボトムパネル（下図・検証・数量・清書・履歴・タスク）を独立して保持する。
  // 立体・展開図を見ている最中に補助パネルを開いても主ビューが平面へ戻らない。
  const [viewMode, setViewMode] = createSignal<CadViewMode>(layoutForCadStep(props.step).view);
  const [panelChoice, setPanelChoice] = createSignal<CadPanelId | "closed" | null>(null);
  let selfSyncedStep: CadStep | null = null;
  createEffect(createMemo(() => !!props.tasksOpen), (open) => {
    if (open) setPanelChoice("tasks");
  });
  createEffect(createMemo(() => props.step), (step, prev) => {
    if (prev === undefined) return;
    if (step !== "plan") setPlacing(null);
    if (selfSyncedStep === step) {
      selfSyncedStep = null;
      return;
    }
    selfSyncedStep = null;
    if (step === "plan" || step === "axo" || step === "elevation") {
      setViewMode(step);
    }
    setPanelChoice(null);
  });
  const activePanel = createMemo<CadPanelId | null>(() => {
    const choice = panelChoice();
    if (choice === "closed") return null;
    if (choice !== null) return choice;
    const fromStep = initialLayout().panel;
    // 初回既定の underlay は空キャンバス起動カードを見せるためドロワーを自動展開しない
    return fromStep === "underlay" ? null : fromStep;
  });
  const selectView = (next: CadViewMode) => {
    setViewMode(next);
    setPanelChoice(prev => (prev === "underlay" || prev === "quantities" || prev === "export" ? "closed" : prev));
    if (props.step !== next) {
      selfSyncedStep = next;
      props.onStep(next);
    }
  };
  const togglePanel = (id: CadPanelId) => {
    if (activePanel() === id) {
      setPanelChoice("closed");
      if (props.step === "underlay" || props.step === "quantities" || props.step === "export") {
        const nextStep = viewMode();
        selfSyncedStep = nextStep;
        props.onStep(nextStep);
      }
      return;
    }
    setPanelChoice(id);
    if (id === "underlay" || id === "quantities" || id === "export") {
      const mapped = cadStepForLayout(viewMode(), id);
      if (mapped !== props.step) {
        selfSyncedStep = mapped;
        props.onStep(mapped);
      }
    }
  };
  const activeContextStep = createMemo<CadStep>(() => cadStepForLayout(viewMode(), activePanel()));

  const [session, setSession] = createSignal<EditSession>(IDLE);
  const preview = createMemo(() => session().preview);
  const setPreview = (next: null) => setSession(s => ({ ...s, preview: next }));
  const shownPlan = createMemo((): PlanView => applyPreview(props.plan, preview()));
  const document = () => currentDocument(shownPlan());
  const parseError = () => document()?.parse_error ?? null;
  const stepView = createMemo((): PlanView => viewForStep(shownPlan(), viewMode()));
  const hasViewportSheets = createMemo(() => stepView().documents.some(d => d.sheets.length > 0));
  const [askStatus, setAskStatus] = createSignal("");
  const ask = (prompt: string, documentPath: string | null = document()?.path ?? null) => {
    const inserted = props.onAsk(cadMessage(prompt, props.projectId, documentPath, activeContextStep()));
    setAskStatus(inserted ? "相談文をチャットの入力欄に入れました。内容を確認して送信してください。" : "入力中の文章を残しています。送信または整理してから、もう一度相談文を入れられます。");
  };
  const stepKey = createMemo(() => `${props.projectId}\u0000${props.step}`);
  createEffect(stepKey, (_, prev) => { if (prev !== undefined) { setAskStatus(""); setEditStatus(null); } });

  const [selected, setSelected] = createSignal<SelectedElement | null>(null);
  const selectable = () => viewMode() === "plan" || viewMode() === "axo";
  const projectKey = createMemo(() => props.projectId);
  createEffect(projectKey, (_, prev) => { if (prev !== undefined) setSelected(null); });
  createEffect(createMemo(selectable), (ok, prev) => { if (prev !== undefined && !ok) setSelected(null); });
  const geometryFor = (s: SelectedElement | null) => {
    if (!s) return null;
    const d = props.plan.documents.find(d => d.path === s.document);
    return d?.floors?.find(f => f.floor === s.floor)?.geometry ?? d?.sheets.find(x => x.floor === s.floor)?.geometry ?? null;
  };
  const selectedGeometry = () => geometryFor(selected());
  const [edit, setEditSignal] = createSignal<EditChange>({});
  let currentEdit: EditChange = {};
  const setEdit = (next: EditChange | ((prev: EditChange) => EditChange)) => {
    const resolved = typeof next === "function" ? next(currentEdit) : next;
    currentEdit = resolved;
    setEditSignal(resolved);
    return resolved;
  };
  const [initial, setInitial] = createSignal<EditChange>({});
  const valuesFor = (s: SelectedElement | null, g = geometryFor(s)): EditChange | null => {
    if (!s || !g) return null;
    switch (s.sel.kind) {
      case "point": { const p = g.points.find(p => p.name === s.sel.name); return p ? { x_mm: p.doc_x, y_mm: p.doc_y } : {}; }
      case "wall": { const w = g.walls.find(w => w.name === s.sel.name); return w ? { thickness_mm: w.thickness_mm, kind: w.kind } : {}; }
      case "opening": { const o = g.openings.find(o => o.name === s.sel.name); return o ? { at_mm: o.at_mm, width_mm: o.width_mm } : {}; }
      case "grid_x": case "grid_y": { const l = gridLine(g, s.sel); return l?.at_mm != null ? { grid_mm: l.at_mm } : {}; }
      default: return {};
    }
  };
  const currentValues = (): EditChange | null => valuesFor(selected(), selectedGeometry());
  let applied = "";
  createEffect(
    () => ({ s: selected(), now: currentValues() }),
    ({ s, now }) => {
      if (!s) { applied = ""; setInitial({}); setEdit({}); return; }
      // 幾何が無い間（読めない文書・値の届かない古い図）は札が名前だけになり、下書きは見えていない。戻ったら値が同じでも今の値に揃え直す（見えていない値で頼ませない）
      if (!now) { applied = ""; return; }
      const key = `${s.document}\u0000${s.floor}\u0000${s.sel.kind}\u0000${s.sel.name}\u0000${JSON.stringify(now)}`;
      if (key === applied) return;
      applied = key;
      setInitial(now);
      setEdit(now);
    },
  );
  const stopRemoving = () => { const k = draft()?.kind; if (k === "remove" || k === "remove-wall") setDraft(null); };
  const number = (key: keyof EditChange) => (e: InputEvent & { currentTarget: HTMLInputElement }) => {
    stopRemoving();
    const v = e.currentTarget.value.trim();
    const n = v === "" ? undefined : Number(v);
    setEdit(c => ({ ...c, [key]: n != null && Number.isFinite(n) ? n : undefined }));
  };
  const proposal = () => { const s = selected(); const g = selectedGeometry(); return s && g ? editPrompt(s.floor, g, s.sel, edit()) : null; };
  const askEdit = () => { const s = selected(); const text = proposal(); if (!s || !text) return; ask(text, s.document); };
  const attempt = () => session().attempt;
  const editStatus = () => session().status;
  const setEditStatus = (status: EditStatus | null) => setSession(s => ({ ...s, status }));
  const selectedDocument = () => { const s = selected(); return s ? props.plan.documents.find(d => d.path === s.document) ?? null : null; };
  const [draft, setDraft] = createSignal<OpeningDraft | WallDraft | SplitDraft | null>(null);
  const draftCommand = (d: OpeningDraft | WallDraft | SplitDraft) =>
    d.kind === "split-room" ? splitCommand(d) : d.kind === "add-wall" || d.kind === "remove-wall" ? wallCommand(d) : openingCommand(d);
  const [placing, setPlacingSignal] = createSignal<OpeningKind | "wall" | "split" | null>(null);
  let activePlacing: OpeningKind | "wall" | "split" | null = null;
  const setPlacing = (next: OpeningKind | "wall" | "split" | null | ((prev: OpeningKind | "wall" | "split" | null) => OpeningKind | "wall" | "split" | null)) => {
    const resolved = typeof next === "function" ? next(activePlacing) : next;
    activePlacing = resolved;
    setPlacingSignal(resolved);
    return resolved;
  };
  const [wallStart, setWallStart] = createSignal<{ document: string | null; floor: string; point: SnapPoint } | null>(null);
  const [splitTarget, setSplitTarget] = createSignal<{ document: string | null; floor: string; room: string } | null>(null);
  createEffect(placing, (p, prev) => { if (prev !== undefined) { setWallStart(null); if (p !== "split") setSplitTarget(null); } });
  const pickingPoints = () => placing() === "wall" || placing() === "split";
  const draftDocument = () => { const d = draft(); return d ? props.plan.documents.find(x => x.path === d.document) ?? null : null; };
  const targetDocument = () => (draft() ? draftDocument() : selectedDocument());
  const command = () => {
    const d = draft();
    if (d) return draftCommand(d);
    const s = selected(); const g = selectedGeometry();
    return s && g ? commandFor(s.floor, g, s.sel, edit()) : null;
  };
  const canPreview = () => !!command() && !!targetDocument()?.version && !attempt() && !!window.ipc;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const begin = (next: Attempt, cmd: Record<string, unknown>) => {
    setPlacing(null);
    setSession(s => beginSession(s, next));
    clearTimeout(timer);
    timer = setTimeout(() => setSession(s => timedOut(s, next.request_id)), EDIT_TIMEOUT_MS);
    window.ipc?.postMessage(JSON.stringify({ kind: "pane", cmd: { ...cmd, project_id: next.project_id, request_id: next.request_id, document: next.document } }));
  };
  const askPreview = (overrideCommand?: ReturnType<typeof command> | MouseEvent, overrideDoc?: ReturnType<typeof targetDocument>) => {
    const hasOverride = arguments.length > 0 && !(overrideCommand && "currentTarget" in (overrideCommand as object));
    const c = hasOverride ? (overrideCommand as ReturnType<typeof command>) : command();
    const d = hasOverride ? overrideDoc : targetDocument();
    if (!c || !d || !d.version || attempt() || !window.ipc) return;
    setPreview(null);
    begin({ kind: "preview", request_id: requestId(), project_id: props.projectId, document: d.path, command: c }, { type: "plan_preview", command: c });
  };
  const adopt = () => {
    const p = preview();
    if (!p || p.report.errors.length || attempt()) return;
    begin({ kind: "adopt", request_id: requestId(), project_id: props.projectId, document: p.document, command: p.command, added: p.added ?? null }, { type: "plan_adopt", base_version: p.base_version, command: p.command });
  };
  const draggable = () => viewMode() === "plan" && !attempt() && !placing();
  const canAdd = () => viewMode() === "plan" && !attempt() && !!currentDocument(props.plan)?.version && !!window.ipc;
  const togglePlacing = (kind: OpeningKind | "wall" | "split") => {
    setEditStatus(null);
    setPreview(null);
    const next = placing() === kind ? null : kind;
    setPlacing(next);
    return next;
  };
  const place = (target: { document: string | null; floor: string; wall: string; point: [number, number] }) => {
    const kind = placing();
    if (!kind || kind === "wall" || kind === "split") return;
    const g = props.plan.documents.find(d => d.path === target.document)?.floors?.find(f => f.floor === target.floor)?.geometry;
    const size = OPENING_DEFAULTS[kind];
    const spot = g ? placeOnWall(g, target.wall, target.point, size.width) : null;
    const label = kind === "door" ? "扉" : "窓";
    if (!spot) {
      const text = g?.walls.some(w => w.name === target.wall && w.axis && Math.hypot(w.axis[1][0] - w.axis[0][0], w.axis[1][1] - w.axis[0][1]) > 0)
        ? `壁 ${target.wall} は${label}の幅（${size.width} mm）より短いので置けません。別の壁を押すか、Escape でやめてください。`
        : `壁 ${target.wall} の形が図面文書から読めないので置けません。図面文書を確かめてください。`;
      setEditStatus({ text, error: true });
      return;
    }
    setPlacing(null);
    setSelected(null);
    const nextDraft: OpeningDraft = { kind: "add", document: target.document, floor: target.floor, opening: kind, wall: target.wall, at: spot.at, ...size };
    setDraft(nextDraft);
    askPreview(draftCommand(nextDraft), props.plan.documents.find(x => x.path === target.document) ?? null);
  };
  const draftNumber = (key: "at" | "width" | "height" | "sill") => (e: InputEvent & { currentTarget: HTMLInputElement }) => {
    const v = e.currentTarget.value.trim();
    const n = v === "" ? Number.NaN : Number(v);
    setDraft(d => (d?.kind === "add" ? { ...d, [key]: n } : d));
  };
  const placePoint = (target: { document: string | null; floor: string; point: [number, number]; mmPerPx: number }) => {
    const mode = placing();
    if (mode !== "wall" && mode !== "split") return;
    const g = props.plan.documents.find(d => d.path === target.document)?.floors?.find(f => f.floor === target.floor)?.geometry;
    const radius = WALL_SNAP_PX * target.mmPerPx;
    const room = splitTarget();
    if (mode === "split") {
      const same = room && room.document === target.document && room.floor === target.floor;
      const p = g && same ? pickOutlinePoint(g, room.room, target.point, radius) : null;
      if (!p || !room) { setEditStatus({ text: `部屋 ${room?.room ?? ""} の輪郭の上の点（角か、辺の上の点）の近くを押してください（Escape でやめる）。`, error: true }); return; }
      const start = wallStart();
      if (!start) { setWallStart({ document: target.document, floor: target.floor, point: p }); setEditStatus(null); return; }
      if (p.name === start.point.name) { setEditStatus({ text: "始まりと同じ点です。終わりの点を押してください。", error: true }); return; }
      const pts = newPoints([start.point, p]);
      setPlacing(null);
      setSelected(null);
      const nextDraft: SplitDraft = { kind: "split-room", document: room.document, floor: room.floor, room: room.room, from: start.point.name, to: p.name, ...(pts.length ? { points: pts } : {}), name: splitName(g!, room.room) };
      setDraft(nextDraft);
      askPreview(draftCommand(nextDraft), props.plan.documents.find(x => x.path === room.document) ?? null);
      return;
    }
    const p = g ? pickWallPoint(g, target.point, radius) : null;
    if (!p) { setEditStatus({ text: "近くに点がありません。通り芯の交点か点の近くを押してください（Escape でやめる）。", error: true }); return; }
    const start = wallStart();
    if (!start || start.document !== target.document || start.floor !== target.floor) {
      setWallStart({ document: target.document, floor: target.floor, point: p });
      setEditStatus(null);
      return;
    }
    if (p.name === start.point.name) { setEditStatus({ text: "始まりと同じ点です。終わりの点を押してください。", error: true }); return; }
    const pts = newPoints([start.point, p]);
    setPlacing(null);
    setSelected(null);
    const nextDraft: WallDraft = { kind: "add-wall", document: target.document, floor: target.floor, from: start.point.name, to: p.name, ...(pts.length ? { points: pts } : {}), wallKind: WALL_DEFAULTS.kind, thickness: WALL_DEFAULTS.thickness };
    setDraft(nextDraft);
    askPreview(draftCommand(nextDraft), props.plan.documents.find(x => x.path === target.document) ?? null);
  };
  const wallThickness = (e: InputEvent & { currentTarget: HTMLInputElement }) => {
    const v = e.currentTarget.value.trim();
    const n = v === "" ? Number.NaN : Number(v);
    setDraft(d => (d?.kind === "add-wall" ? { ...d, thickness: n } : d));
  };
  const beginSplit = () => {
    const s = selected();
    if (!s || s.sel.kind !== "room" || attempt()) return;
    if (togglePlacing("split") === "split") setSplitTarget({ document: s.document, floor: s.floor, room: s.sel.name });
  };
  const typeSplitName = (e: InputEvent & { currentTarget: HTMLInputElement }) => {
    const v = e.currentTarget.value;
    setDraft(d => (d?.kind === "split-room" ? { ...d, name: v } : d));
  };
  const removeWall = () => {
    const s = selected();
    if (!s || s.sel.kind !== "wall" || attempt()) return;
    const nextDraft: WallDraft = { kind: "remove-wall", document: s.document, floor: s.floor, name: s.sel.name };
    setDraft(nextDraft);
    askPreview(draftCommand(nextDraft), props.plan.documents.find(x => x.path === s.document) ?? null);
  };
  const removeOpening = () => {
    const s = selected();
    if (!s || s.sel.kind !== "opening" || attempt()) return;
    const nextDraft: OpeningDraft = { kind: "remove", document: s.document, floor: s.floor, name: s.sel.name };
    setDraft(nextDraft);
    askPreview(draftCommand(nextDraft), props.plan.documents.find(x => x.path === s.document) ?? null);
  };
  const select = (picked: SelectedElement | null) => {
    const d = draft();
    const keeps = (kind: "opening" | "wall", name: string) => !!picked && picked.sel.kind === kind && picked.sel.name === name;
    if (d && !(d.kind === "remove" && keeps("opening", d.name)) && !(d.kind === "remove-wall" && keeps("wall", d.name))) setDraft(null);
    setSelected(picked);
  };
  const escape = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || !activePlacing) return;
    e.preventDefault();
    e.stopPropagation();
    setPlacing(null);
    setEditStatus(null);
  };
  const applyDrag = (target: SelectedElement, change: EditChange) => {
    const prev = selected();
    const sameTarget = !!prev && prev.document === target.document && prev.floor === target.floor && prev.sel.kind === target.sel.kind && prev.sel.name === target.sel.name;
    const g = geometryFor(target);
    const now = valuesFor(target, g) ?? {};
    if (g) applied = `${target.document}\u0000${target.floor}\u0000${target.sel.kind}\u0000${target.sel.name}\u0000${JSON.stringify(now)}`;
    const base = sameTarget ? currentEdit : now;
    const next = { ...base, ...change };
    setDraft(null);
    setSelected(target);
    setInitial({ ...next });
    setEdit(next);
    for (const [k, label] of [["x_mm", "x (mm)"], ["y_mm", "y (mm)"], ["thickness_mm", "厚さ (mm)"], ["at_mm", "位置 (mm)"], ["width_mm", "幅 (mm)"], ["grid_mm", "通り芯の位置 (mm)"]] as const) {
      if (k in next) {
        const el = window.document.querySelector<HTMLInputElement>(`.cad-selection input[aria-label="${label}"]`);
        if (el) el.value = next[k] == null ? "" : String(next[k]);
      }
    }
    const cmd = g ? commandFor(target.floor, g, target.sel, next) : null;
    if (!cmd) setPreview(null);
    const doc = props.plan.documents.find(d => d.path === target.document) ?? null;
    askPreview(cmd, doc);
  };
  const historyDocument = () => selectedDocument() ?? currentDocument(props.plan);
  const moveHistory = (kind: "undo" | "redo") => {
    const d = historyDocument();
    if (!d?.version || attempt() || !window.ipc) return;
    setPreview(null);
    begin({ kind, request_id: requestId(), project_id: props.projectId, document: d.path }, { type: kind === "undo" ? "plan_undo" : "plan_redo", expected_version: d.version });
  };
  const receivePreview = (event: Event) => {
    const before = session().attempt;
    const { session: next } = previewReply(session(), (event as CustomEvent<PlanPreviewEvent>).detail);
    if (next === session()) return;
    if (before && !next.attempt) clearTimeout(timer);
    setSession(next);
  };
  const receiveEdit = (event: Event) => {
    const { session: next, done } = editReply(session(), (event as CustomEvent<PlanEditEvent>).detail);
    if (!done) return;
    if (session().attempt && !next.attempt) clearTimeout(timer);
    setSession(next);
    if (!done.ok) return;
    const a = done.attempt;
    if (a.kind !== "adopt" || !a.command) return;
    const c = a.command;
    const d = draft();
    const dc = d ? draftCommand(d) : null;
    if (d && dc && d.document === a.document && sameCommand(dc, c)) {
      setDraft(null);
      if (c.op === "add_opening" && a.added) setSelected({ document: a.document, floor: c.floor, sel: { kind: "opening", name: a.added } });
      if (c.op === "add_wall" && a.added) setSelected({ document: a.document, floor: c.floor, sel: { kind: "wall", name: a.added } });
      if (c.op === "split_room" && a.added) setSelected({ document: a.document, floor: c.floor, sel: { kind: "room", name: a.added } });
    } else if (!d) {
      if (c.op === "add_opening" && a.added) setSelected({ document: a.document, floor: c.floor, sel: { kind: "opening", name: a.added } });
      if (c.op === "add_wall" && a.added) setSelected({ document: a.document, floor: c.floor, sel: { kind: "wall", name: a.added } });
      if (c.op === "split_room" && a.added) setSelected({ document: a.document, floor: c.floor, sel: { kind: "room", name: a.added } });
    }
    if (c.op === "remove_wall") setSelected(s => (s?.document === a.document && s.floor === c.floor && s.sel.kind === "wall" && s.sel.name === c.name ? null : s));
    if (c.op === "remove_opening") setSelected(s => (s?.document === a.document && s.floor === c.floor && s.sel.kind === "opening" && s.sel.name === c.name ? null : s));
  };
  onSettled(() => {
    window.addEventListener("gfp:plan-preview", receivePreview);
    window.addEventListener("gfp:plan-edit", receiveEdit);
    window.addEventListener("keydown", escape, true);
  });
  onCleanup(() => {
    clearTimeout(timer);
    window.removeEventListener("keydown", escape, true);
    window.removeEventListener("gfp:plan-preview", receivePreview);
    window.removeEventListener("gfp:plan-edit", receiveEdit);
  });
  createEffect(
    () => ({
      p: preview(),
      target: draft()?.document ?? selected()?.document,
      c: command(),
      docs: props.plan.documents,
    }),
    ({ p, target, c, docs }) => {
      if (!p) return;
      if (target === undefined || target !== p.document || !c || !sameCommand(c, p.command)) { setPreview(null); return; }
      const d = docs.find(x => x.path === p.document);
      if (d?.version === p.base_version) return;
      setSession(documentChanged);
    },
  );
  createEffect(projectKey, (_, prev) => { if (prev !== undefined) { clearTimeout(timer); setSession(IDLE); setDraft(null); setPlacing(null); setPanelChoice(null); setViewMode(layoutForCadStep(props.step).view); } });
  createEffect(viewMode, (mode, prev) => { if (prev !== undefined && mode !== "plan") { setPlacing(null); setDraft(null); } });
  const changes = () => { const p = preview(); return p ? areaChanges(props.plan.documents.find(d => d.path === p.document)?.report, p.report) : []; };

  const reference = () => { const s = selected(); return s ? mentionPrompt(s.document, s.floor, selectedGeometry(), s.sel) : null; };
  const mention = () => {
    const s = selected();
    const g = selectedGeometry();
    const own = reference();
    if (!s || !own) return;
    const added = props.onMention(elsewhere => mentionPrompt(s.document, s.floor, g, s.sel, elsewhere) ?? own, s.document, cadMessage(own, props.projectId, s.document, activeContextStep()));
    setAskStatus(added ? "選んだ部材をチャットの入力欄に入れました。頼みたいことを続けて書いて、送信してください。" : "この部材はすでに入力欄にあります。頼みたいことを続けて書いて、送信してください。");
  };


  const previewBlock = () => <>
        <Show when={preview()}>{p => (
          <div class="cad-preview" role="group" aria-label="プレビュー">
            <p><strong>プレビュー中</strong>（まだ図面文書に書いていません）: {p().summary}</p>
            <Show when={p().report.errors.length}>
              <small>違反</small>
              <ul aria-label="プレビューの違反"><For each={p().report.errors}>{issue => <li>{issue.message}</li>}</For></ul>
              <p>違反があるので採用できません。値を直して、もう一度プレビューしてください。</p>
            </Show>
            <Show when={p().report.warnings.length}><small>注意</small><ul aria-label="プレビューの注意"><For each={p().report.warnings}>{issue => <li>{issue.message}</li>}</For></ul></Show>
            <Show when={changes().length} fallback={<p>部屋と階の面積は変わりません。</p>}>
              <small>面積の変化</small>
              <ul aria-label="面積の変化"><For each={changes()}>{c => <li>{c.floor} {c.name ?? "外壁の輪"}: {c.before == null ? "無し" : formatM2(c.before)} → {c.after == null ? "無し" : formatM2(c.after)}</li>}</For></ul>
            </Show>
            <div class="cad-workspace-actions">
              <CUButton variant="secondary" size="s" disabled={p().report.errors.length > 0 || !!attempt()} onClick={adopt}>採用する</CUButton>
              <CUButton variant="ghost" size="s" disabled={!!attempt()} onClick={() => setPreview(null)}>やめる</CUButton>
            </div>
          </div>
        )}</Show>
  </>;

  const docSummary = createMemo(() => cadDocumentSummary(document()));
  const floorNames = createMemo(() => document()?.report?.floors.map(f => f.name) ?? []);
  const primaryFloor = createMemo(() => floorNames()[0] ?? "1F");
  const primarySketch = createMemo(() =>
    resolveFloorSketch(primaryFloor(), props.plan.sketch_state, props.sources?.snapshot?.files),
  );
  const pendingSketches = createMemo(() =>
    sketchPendingCount(floorNames(), props.plan.sketch_state, props.sources?.snapshot?.files),
  );
  const hasFloatingHud = () => !!draft() || (selectable() && !!selected());

  const panelBadge = (id: CadPanelId): { text: string; tone?: "err" | "warn" | "accent" } | null => {
    if (id === "underlay") {
      const n = pendingSketches();
      return n > 0 ? { text: `未反映 ${n}`, tone: "accent" } : null;
    }
    if (id === "validation") {
      const s = docSummary();
      if (!s) return null;
      if (s.errorCount > 0) return { text: `違反 ${s.errorCount}`, tone: "err" };
      if (s.warningCount > 0) return { text: `注意 ${s.warningCount}`, tone: "warn" };
      return null;
    }
    if (id === "export") {
      const s = docSummary();
      return s && s.exportCount > 0 ? { text: `${s.exportCount}` } : null;
    }
    if (id === "history") {
      const h = historyDocument()?.history;
      return h && h.total > 0 ? { text: `${h.total}` } : null;
    }
    return null;
  };

  return <section class="cad-workspace" aria-label="CAD">
    {/* 上部 1 行ツールバー（HUD）: ビュー切替 + 直接作図ツール + Undo/Redo + チャットで頼む */}
    <header class="cad-topbar">
      <nav class="cad-view-tabs" aria-label="CADのビュー">
        <For each={CAD_VIEWS}>{v => (
          <CUButton
            variant={v.id === viewMode() ? "secondary" : "ghost"}
            size="s"
            aria-current={v.id === viewMode() ? "page" : undefined}
            onClick={() => selectView(v.id)}
          >
            {v.label}
          </CUButton>
        )}</For>
      </nav>
      <div class="cad-topbar-doc">
        <Show when={document()} fallback={<span class="cad-topbar-muted">図面未作成</span>}>
          {d => <><code>{d().path}</code><span class="cad-topbar-muted">更新 {formatUpdated(d().mtime_ms)}</span></>}
        </Show>
        <Show when={docSummary()}>{s => (
          <span class="cad-topbar-stats" aria-label="図面文書の状況">
            <span>{s().floorCount}階 · {s().roomCount}室</span>
            <Show when={s().errorCount > 0}><strong class="cad-status-err">違反 {s().errorCount}</strong></Show>
          </span>
        )}</Show>
      </div>
      <div class="cad-topbar-tools">
        <Show when={viewMode() === "plan" && document()}>
          <div class="cad-add-tools" role="group" aria-label="要素を足す">
            <CUButton variant="outline" size="s" aria-pressed={placing() === "door" ? "true" : "false"} disabled={!canAdd()} onClick={() => togglePlacing("door")}>扉を足す</CUButton>
            <CUButton variant="outline" size="s" aria-pressed={placing() === "window" ? "true" : "false"} disabled={!canAdd()} onClick={() => togglePlacing("window")}>窓を足す</CUButton>
            <CUButton variant="outline" size="s" aria-pressed={placing() === "wall" ? "true" : "false"} disabled={!canAdd()} onClick={() => togglePlacing("wall")}>壁を足す</CUButton>
          </div>
        </Show>
        <Show when={historyDocument()?.history}>{h => (
          <div class="cad-undo-tools" role="group" aria-label="履歴操作">
            <CUButton variant="ghost" size="s" disabled={!h().can_undo || !!attempt() || !historyDocument()?.version} onClick={() => moveHistory("undo")}>取り消す</CUButton>
            <CUButton variant="ghost" size="s" disabled={!h().can_redo || !!attempt() || !historyDocument()?.version} onClick={() => moveHistory("redo")}>やり直す</CUButton>
          </div>
        )}</Show>
        <CUButton
          variant="outline"
          size="s"
          onClick={() => ask(activePanel() === "underlay" ? cadQuickAction(props.sources?.snapshot?.files, document()).prompt : stepPrompt(activeContextStep()))}
        >
          チャットで頼む
        </CUButton>
      </div>
    </header>

    {/* 中央フルハイト図面エリア（常時表示） */}
    <div class="cad-viewport">
      <div class="cad-viewport-banners">
        <Show when={placing()}>{k => <p class="cad-hud-pill cad-place-hint" role="status">{k() === "split"
          ? (wallStart() ? `${wallStart()!.floor} の ${wallStart()!.point.name} から。終わりの点を押してください（Escape でやめる）。` : `部屋 ${splitTarget()?.room ?? ""} を分ける線の始まりの点を押してください（Escape でやめる）。`)
          : k() === "wall"
          ? (wallStart() ? `${wallStart()!.floor} の ${wallStart()!.point.name} から。終わりの点を押してください（Escape でやめる）。` : "壁の始まりの点を押してください（Escape でやめる）。")
          : `${k() === "door" ? "扉" : "窓"}を置く壁を押してください。幅 ${OPENING_DEFAULTS[k() as OpeningKind].width} mm（Escape でやめる）。`}</p>}</Show>
        <Show when={askStatus()}><p class="cad-ask-status cad-hud-pill" role="status">{askStatus()}</p></Show>
        <Show when={selectable() && editStatus()}>{status => <p class="cad-ask-status cad-edit-status cad-hud-pill" role={status().error ? "alert" : "status"}>{status().text}</p>}</Show>
        <Show when={preview()}><p class="cad-preview-banner cad-hud-pill" role="status">プレビュー中: 図面文書へまだ書いていません。右下のパネルで採用するか、やめるかを選んでください。</p></Show>
        <Show when={props.plan.error}>{e => <p class="sources-error cad-hud-pill" role="alert">{e()}</p>}</Show>
        <Show when={activePanel() !== "underlay" && props.plan.sketch_state?.error}>{e => <p class="sources-error cad-hud-pill" role="alert">{e()}</p>}</Show>
        <Show when={parseError()}>{e => <p class="sources-error cad-hud-pill" role="alert">図面文書を読めません: {e()}。直すときは plan_read の parse_error を見て plan_patch で（plan_write で書き直さない）。</p>}</Show>
      </div>

      <Show
        when={hasViewportSheets()}
        fallback={
          <div class="cad-empty-stage" aria-label="図面キャンバス（空）">
            <div class="cad-empty-card">
              <p class="workflow-eyebrow">{props.projectName} · CAD</p>
              <h2>{stepEmptyText(viewMode())}</h2>
              <Show when={primarySketch().status !== "empty"}>
                <p class="cad-empty-sketch-status">
                  <span class={`cad-sketch-badge cad-sketch-badge--${primarySketch().status}`}>
                    手書き {sketchStatusLabel(primarySketch().status)}
                  </span>
                  <code>{primarySketch().latest!.path}</code>
                </p>
              </Show>
              <div class="cad-empty-actions">
                <CUButton variant="secondary" size="s" onClick={() => setPanelChoice("underlay")}>
                  写真・PDFを取り込む
                </CUButton>
                <CUButton
                  variant="outline"
                  size="s"
                  onClick={() => {
                    const sketchPrompt = sketchReflectPrompt(primarySketch(), primarySketch().grid_module_mm, floorNames().includes(primaryFloor()));
                    ask(sketchPrompt ?? cadQuickAction(props.sources?.snapshot?.files, document()).prompt);
                  }}
                >
                  {primarySketch().status !== "empty" ? "最新の手書きを反映（チャットで頼む）" : "チャットで頼む"}
                </CUButton>
              </div>
            </div>
          </div>
        }
      >
        <PlanPane
          view={stepView()}
          scope={props.projectId}
          emptyText={stepEmptyText(viewMode())}
          askPrompt={stepPrompt(viewMode())}
          onAskCompanion={prompt => ask(prompt)}
          selection={selected()}
          onSelect={selectable() ? select : undefined}
          onDrag={draggable() ? applyDrag : undefined}
          placing={!!placing() && !pickingPoints()}
          onPlace={place}
          placingPoint={pickingPoints()}
          onPlacePoint={placePoint}
        />
      </Show>

      {/* フローティング選択・ドラフト HUD（選択中または作成ドラフト中のみキャンバス右下に表示） */}
      <Show when={hasFloatingHud()}>
        <aside class="cad-floating-hud" aria-label="選択・編集インスペクタ">
          {/* 新しい開口の札（単位 3d） */}
          <Show when={(() => { const d = draft(); return d?.kind === "add" ? d : null; })()}>{d => (
            <section class="cad-workspace-card cad-opening-draft" aria-label="新しい開口">
              <p class="workflow-eyebrow">新しい開口 · {d().floor} · <code>{d().document ?? "図面文書"}</code></p>
              <h3>新しい{d().opening === "door" ? "扉" : "窓"}（壁 {d().wall}）</h3>
              <div class="cad-trace-form">
                <label>位置 (mm)<input aria-label="新しい開口の位置 (mm)" type="number" step="any" min="0" value={Number.isFinite(d().at) ? d().at : ""} onInput={draftNumber("at")} /></label>
                <label>幅 (mm)<input aria-label="新しい開口の幅 (mm)" type="number" step="any" min="1" value={Number.isFinite(d().width) ? d().width : ""} onInput={draftNumber("width")} /></label>
                <label>高さ (mm)<input aria-label="新しい開口の高さ (mm)" type="number" step="any" min="1" value={Number.isFinite(d().height) ? d().height : ""} onInput={draftNumber("height")} /></label>
                <Show when={d().opening === "window"}>
                  <label>腰高 (mm)<input aria-label="新しい開口の腰高 (mm)" type="number" step="any" min="0" value={d().sill != null && Number.isFinite(d().sill!) ? d().sill! : ""} onInput={draftNumber("sill")} /></label>
                </Show>
              </div>
              <div class="cad-workspace-actions">
                <CUButton variant="secondary" size="s" disabled={!canPreview()} onClick={askPreview}>プレビュー</CUButton>
                <CUButton variant="ghost" size="s" disabled={!!attempt()} onClick={() => setDraft(null)}>足すのをやめる</CUButton>
              </div>
              {previewBlock()}
            </section>
          )}</Show>

          {/* 新しい壁の札（単位 3d） */}
          <Show when={(() => { const d = draft(); return d?.kind === "add-wall" ? d : null; })()}>{d => (
            <section class="cad-workspace-card cad-wall-draft" aria-label="新しい壁">
              <p class="workflow-eyebrow">新しい壁 · {d().floor} · <code>{d().document ?? "図面文書"}</code></p>
              <h3>新しい壁（{d().from} → {d().to}）</h3>
              <div class="cad-trace-form">
                <label>種別<select aria-label="新しい壁の種別" value={d().wallKind} onChange={e => { const v = e.currentTarget.value as WallKind; setDraft(x => (x?.kind === "add-wall" ? { ...x, wallKind: v } : x)); }}>
                  <option value="exterior">exterior（外壁）</option><option value="partition">partition（間仕切）</option></select></label>
                <label>厚さ (mm)<input aria-label="新しい壁の厚さ (mm)" type="number" step="any" min="1" value={Number.isFinite(d().thickness) ? d().thickness : ""} onInput={wallThickness} /></label>
              </div>
              <div class="cad-workspace-actions">
                <CUButton variant="secondary" size="s" disabled={!canPreview()} onClick={askPreview}>プレビュー</CUButton>
                <CUButton variant="ghost" size="s" disabled={!!attempt()} onClick={() => setDraft(null)}>足すのをやめる</CUButton>
              </div>
              {previewBlock()}
            </section>
          )}</Show>

          {/* 部屋を分ける札（単位 3d） */}
          <Show when={(() => { const d = draft(); return d?.kind === "split-room" ? d : null; })()}>{d => (
            <section class="cad-workspace-card cad-split-draft" aria-label="部屋を分ける">
              <p class="workflow-eyebrow">部屋を分ける · {d().floor} · <code>{d().document ?? "図面文書"}</code></p>
              <h3>部屋 {d().room} を分ける（{d().from} → {d().to}）</h3>
              <div class="cad-trace-form">
                <label>新しい部屋の名前<input aria-label="新しい部屋の名前" type="text" value={d().name} onInput={typeSplitName} /></label>
              </div>
              <div class="cad-workspace-actions">
                <CUButton variant="secondary" size="s" disabled={!canPreview()} onClick={askPreview}>プレビュー</CUButton>
                <CUButton variant="ghost" size="s" disabled={!!attempt()} onClick={() => setDraft(null)}>分けるのをやめる</CUButton>
              </div>
              {previewBlock()}
            </section>
          )}</Show>

          {/* 選択した要素（単位 3a / 3b / 3c） */}
          <Show when={selectable() ? selected() : null}>{s => (
            <section class="cad-workspace-card cad-selection" aria-label="選択した要素">
              <p class="workflow-eyebrow">選択 · {s().floor} · <code>{s().document ?? "図面文書"}</code></p>
              <h3>{selectionLabel(selectedGeometry(), s().sel)}</h3>
              <Show when={selectedGeometry()} fallback={<p>今の値は出せません。名前だけをチャットに入れられます。</p>}><div class="cad-trace-form">
                <Show when={s().sel.kind === "point"}>
                  <label>x (mm)<input aria-label="x (mm)" type="number" step="any" value={initial().x_mm ?? ""} onInput={number("x_mm")} /></label>
                  <label>y (mm)<input aria-label="y (mm)" type="number" step="any" value={initial().y_mm ?? ""} onInput={number("y_mm")} /></label>
                </Show>
                <Show when={s().sel.kind === "wall"}>
                  <label>厚さ (mm)<input aria-label="厚さ (mm)" type="number" step="any" min="1" value={initial().thickness_mm ?? ""} onInput={number("thickness_mm")} /></label>
                  <label>種別<select aria-label="種別" value={initial().kind ?? ""} onChange={e => { stopRemoving(); const v = e.currentTarget.value; setEdit(c => ({ ...c, kind: v })); }}>
                    <option value="exterior">exterior（外壁）</option><option value="partition">partition（間仕切）</option></select></label>
                </Show>
                <Show when={s().sel.kind === "opening"}>
                  <label>位置 (mm)<input aria-label="位置 (mm)" type="number" step="any" min="0" value={initial().at_mm ?? ""} onInput={number("at_mm")} /></label>
                  <label>幅 (mm)<input aria-label="幅 (mm)" type="number" step="any" min="1" value={initial().width_mm ?? ""} onInput={number("width_mm")} /></label>
                </Show>
                <Show when={s().sel.kind === "grid_x" || s().sel.kind === "grid_y"}>
                  <label>位置 (mm)<input aria-label="通り芯の位置 (mm)" type="number" step="any" value={initial().grid_mm ?? ""} onInput={number("grid_mm")} /></label>
                  <p>通り芯は全階で共有です。動かすと全階の壁・部屋が一緒に動きます。</p>
                </Show>
                <Show when={s().sel.kind === "room"}><p>「この部屋を分ける」で輪郭の 2 点を結んで分割できます。</p></Show>
              </div></Show>
              <div class="cad-workspace-actions">
                <Show when={selectedGeometry() && s().sel.kind !== "room"}><CUButton variant="secondary" size="s" disabled={!canPreview()} onClick={askPreview}>プレビュー</CUButton></Show>
                <CUButton variant="outline" size="s" disabled={!reference()} onClick={mention}>この部材をチャットに入れる</CUButton>
                <Show when={selectedGeometry()}><CUButton variant="outline" size="s" disabled={!proposal()} onClick={askEdit}>この修正をチャットで頼む</CUButton></Show>
                <Show when={viewMode() === "plan" && selectedGeometry() && s().sel.kind === "opening"}>
                  <CUButton variant="outline" size="s" disabled={!!attempt() || !selectedDocument()?.version} onClick={removeOpening}>この開口を消す</CUButton>
                </Show>
                <Show when={viewMode() === "plan" && selectedGeometry() && s().sel.kind === "room"}>
                  <CUButton variant="outline" size="s" aria-pressed={placing() === "split" ? "true" : "false"} disabled={!!attempt() || !selectedDocument()?.version} onClick={beginSplit}>この部屋を分ける</CUButton>
                </Show>
                <Show when={viewMode() === "plan" && selectedGeometry() && s().sel.kind === "wall"}>
                  <CUButton variant="outline" size="s" disabled={!!attempt() || !selectedDocument()?.version} onClick={removeWall}>この壁を消す</CUButton>
                </Show>
                <CUButton variant="ghost" size="s" onClick={() => select(null)}>選択を外す</CUButton>
              </div>
              {previewBlock()}
            </section>
          )}</Show>
        </aside>
      </Show>
    </div>

    {/* 下端折りたたみボトムドロワー（宣言的 CAD_PANELS レジストリ駆動） */}
    <footer class="cad-dock" data-open={activePanel() ? "true" : "false"}>
      <nav class="cad-dock-bar" aria-label="CADの補助パネル">
        <div class="cad-dock-tabs">
          <For each={CAD_PANELS}>{panel => {
            const badge = () => panelBadge(panel.id);
            return (
              <CUButton
                variant={activePanel() === panel.id ? "secondary" : "ghost"}
                size="s"
                aria-pressed={activePanel() === panel.id ? "true" : "false"}
                onClick={() => togglePanel(panel.id)}
              >
                <span>{panel.label}</span>
                <Show when={badge()}>{b => <span class={`cad-dock-badge${b().tone ? ` cad-dock-badge--${b().tone}` : ""}`}>{b().text}</span>}</Show>
              </CUButton>
            );
          }}</For>
        </div>
        <Show when={activePanel()}>
          <CUButton variant="ghost" size="s" onClick={() => setPanelChoice("closed")}>パネルを閉じる</CUButton>
        </Show>
      </nav>
      <Show when={activePanel()}>{panel => (
        <div class="cad-dock-body">
          <Show when={panel() === "underlay" || panel() === "validation" || panel() === "quantities" || panel() === "export"}>
            <CadStepCards
              projectId={props.projectId}
              step={panel() === "validation" ? (viewMode() === "elevation" ? "elevation" : "plan") : panel() as CadStep}
              document={document()}
              sketchState={props.plan.sketch_state}
              sources={props.sources}
              pages={props.pages}
              onRenderPage={props.onRenderPage}
              onRetryPage={props.onRetryPage}
              onAsk={prompt => ask(prompt)}
              onRescanSources={props.onRescanSources}
              onOpenPlanStep={() => { selectView("plan"); setPanelChoice("closed"); }}
              onOpenEstimateQuantities={props.onOpenEstimateQuantities}
              onOpenDelivery={props.onOpenDelivery}
            />
          </Show>
          <Show when={panel() === "history"}>
            <Show when={historyDocument()}>{d => (
              <Show when={d().history || d().history_error} fallback={<p class="cad-topbar-muted">まだ履歴はありません。</p>}>
                <section class="cad-workspace-card cad-history" aria-label="履歴">
                  <p class="workflow-eyebrow">履歴 · <code>{d().path}</code><Show when={d().history}> · {d().history!.total} 段</Show></p>
                  <Show when={d().history} fallback={<p role="alert">履歴を読めません: {d().history_error}。取り消し・やり直しは使えません（図面文書そのものは変えていません）。</p>}>{h => <>
                    <div class="cad-workspace-actions">
                      <CUButton variant="outline" size="s" disabled={!h().can_undo || !!attempt() || !d().version} onClick={() => moveHistory("undo")}>取り消す</CUButton>
                      <CUButton variant="outline" size="s" disabled={!h().can_redo || !!attempt() || !d().version} onClick={() => moveHistory("redo")}>やり直す</CUButton>
                    </div>
                    <Show when={h().entries.length} fallback={<p>まだ履歴はありません。画面で採用するか、Agent が図面文書を書くと、ここに並びます。</p>}>
                      <ol class="cad-history-list" reversed>
                        <For each={h().entries.map((entry, index) => ({ entry, index })).reverse()}>{({ entry, index }) => (
                          <li class={{ current: index === h().head, undone: index > h().head }}>
                            <small>{formatUpdated(entry.at_ms)} · {ACTOR_LABEL[entry.actor] ?? entry.actor}</small> {entry.label}
                            <Show when={index === h().head}><strong>（いまの版）</strong></Show>
                            <Show when={index > h().head}><small>（取り消し済み）</small></Show>
                          </li>
                        )}</For>
                      </ol>
                      <Show when={h().total > h().entries.length}><small>直近の {h().entries.length} 段を表示しています。</small></Show>
                    </Show>
                    <Show when={h().external_change && h().entries.length}><small>履歴に記録されていない変更があります。次に書くとき「外部で変更」として記録されます。</small></Show>
                  </>}</Show>
                </section>
              </Show>
            )}</Show>
          </Show>
          <Show when={panel() === "tasks"}>{props.workTasks}</Show>
        </div>
      )}</Show>
    </footer>
  </section>;
}
