/**
 * CadWorkspace — CAD パッケージの作業場（design 39）。中央に STEP の成果、右に継続チャット（AppShell の Companion）。
 *
 * 図面文書を書くのは Agent（`gfp-plan`）と、利用者がプレビューを見て採用した画面のコマンド（単位 3c）。どちらも同じ保存と版の履歴を通る。
 * ここは STEP ごとに図と検証結果を見せ、対象を添えた頼み方を渡し、選んだ要素の値を直し、図面タスクを残す。
 * STEP は閲覧位置で、図面文書の確定・完了状態ではない。図の上でのドラッグ（単位 3d の一切れ目）は、数値を入れてプレビューを頼むのと同じ道を通る。
 * 要素が増減する編集は後続単位（spec 39）。
 */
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
import { CAD_STEPS, cadDocumentSummary, cadMessage, cadQuickAction, formatM2, stepEmptyText, stepPrompt, viewForStep, type CadStep } from "../workspace";

type Props = {
  /** 図面タスクの台帳（ProjectWorkflow の折りたたみ）。保存・下書きは台帳側が持つ */
  workTasks?: JSX.Element;
  projectId: string;
  projectName: string;
  plan: PlanView;
  /** 案件の資料台帳。下図にする PDF を選ぶのに使う（読むだけ） */
  sources: SourcesEvent | null;
  /** 描画済みの原図・PDF ページキャッシュ */
  pages?: Map<string, PageEvent | null>;
  /** 原図（画像または PDF 1頁目）のプレビュー描画を要求する */
  onRenderPage?: (file: string, page: number) => void;
  /** 原図プレビューの描画を再試行する */
  onRetryPage?: (file: string, page: number) => void;
  step: CadStep;
  onStep: (step: CadStep) => void;
  /** 相談文を入力欄へ入れる。入力中の文章があれば置き換えず false を返す */
  onAsk: (text: string) => boolean;
  /**
   * 選んだ部材の参照を入力欄へ足す（単位 3b）。入力中の文章は置き換えず次の行に足し、空なら閲覧対象を添えた `standalone` を入れる。
   * `line(elsewhere)` は参照の 1 行（足す先の閲覧対象と違う文書の部材なら elsewhere）。同じ行がすでにあれば足さず false を返す
   */
  onMention: (line: (elsewhere: boolean) => string, document: string | null, standalone: string) => boolean;
  /** 案件フォルダの資料台帳を再スキャンする（撮り直し写真を追加した直後に使う） */
  onRescanSources?: () => void;
  /** 積算パッケージの「数量拾い」STEP を開く */
  onOpenEstimateQuantities?: () => void;
  /** 共通パッケージの「成果品・納品」画面を開く */
  onOpenDelivery?: () => void;
};

const ACTOR_LABEL = { gui: "画面", agent: "Agent", external: "外部" } as const;
/** 壁の端の点に吸着させる半径（図の px）。 */
const WALL_SNAP_PX = 12;
/** native からの応答を待つ上限。過ぎたら、書けたか分からないと伝える（書けていれば図面文書の配り直しで分かる） */
const EDIT_TIMEOUT_MS = 15_000;

export default function CadWorkspace(props: Props) {
  const step = () => CAD_STEPS.find(s => s.id === props.step)!;
  const stepIndex = () => CAD_STEPS.findIndex(s => s.id === props.step);
  // 単位 3c: プレビュー（コマンドを当てた後の、まだ書いていない形）。当てた view を図・立体・検証結果の表示に使う。
  // 選んだ要素の「今の値」と入力欄は、文書の値（props.plan）のまま。
  // 依頼と応答・プレビュー・知らせは、純関数の状態遷移（`edit-session.ts`）で持つ。ここは IPC と timer と選択の書き換えだけ。
  const [session, setSession] = createSignal<EditSession>(IDLE);
  // 見せているプレビューが変わったときだけ先へ伝える（待つ印や知らせが変わるたびに図を作り直さない）。
  const preview = createMemo(() => session().preview);
  const setPreview = (next: null) => setSession(s => ({ ...s, preview: next }));
  const shownPlan = createMemo((): PlanView => applyPreview(props.plan, preview()));
  const document = () => currentDocument(shownPlan());
  const parseError = () => document()?.parse_error ?? null;
  // STEP の図だけを持つ view（PlanPane は view 単位で描く）。文書の一覧・更新時刻・読取エラーは保つ。立体は文書の形も見せる。
  const stepView = createMemo((): PlanView => viewForStep(shownPlan(), props.step));
  const [askStatus, setAskStatus] = createSignal("");
  const ask = (prompt: string, documentPath: string | null = document()?.path ?? null) => {
    const inserted = props.onAsk(cadMessage(prompt, props.projectId, documentPath, props.step));
    setAskStatus(inserted ? "相談文をチャットの入力欄に入れました。内容を確認して送信してください。" : "入力中の文章を残しています。送信または整理してから、もう一度相談文を入れられます。");
  };
  // 案件と STEP のキー。props.step は shell の memo 越しの getter なので、on() に直接渡すと shell の他の項目（チャットの開閉等）が
  // 変わるたびに発火してしまう。値で重複排除した memo を依存にする。
  const stepKey = createMemo(() => `${props.projectId}\u0000${props.step}`);
  createEffect(stepKey, (_, prev) => { if (prev !== undefined) { setAskStatus(""); setEditStatus(null); } });

  // 単位 3a / 3b: 選んだ要素（図面文書と階で識別。同じ階名の写しと取り違えない）と、新しい値の下書き。
  // 平面と立体は同じ選択を見る（平面で選んだ壁が立体で色づき、立体で選んだ壁の値が札に出る）。
  // 選択は案件が変わったとき、選べない STEP へ移ったときに外す。選ぶだけでは文書を書かない（書くのは、プレビューして採用したとき）。
  const [selected, setSelected] = createSignal<SelectedElement | null>(null);
  const selectable = () => props.step === "plan" || props.step === "axo";
  // props は shell の memo 越しの getter。値で重複排除した memo を依存にする（stepKey と同じ理由）。
  const projectKey = createMemo(() => props.projectId);
  createEffect(projectKey, (_, prev) => { if (prev !== undefined) setSelected(null); });
  createEffect(createMemo(selectable), (ok, prev) => { if (prev !== undefined && !ok) setSelected(null); });
  // 今の値は、選んだ要素の文書・階の幾何から。native が文書から導いた階ごとの値（図の有無・鮮度に依らない）を先に見て、
  // 無ければその階の平面図に付いた幾何。どちらも無い（読めない文書など）なら null（値を作らない）。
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
  // 入力欄に出す値。選び直したとき、または選んだ要素の今の値が変わったとき（Agent の編集、画面の採用・取り消し・やり直しなど）だけ書き換える。
  // 下書き `edit` に結ぶと打つたびに欄へ書き戻され、"1100.50" が "1100.5" に、打ちかけの "12." や "-" が消える。
  // 同じ値の再配信（毎 turn 届く）では触らない。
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
  let applied = ""; // 最後に入力欄へ写した「どの要素の、どの値」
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
  // 消すプレビューの途中で値を直したら、消すのはやめて、値を直す方にする（数値の欄も、壁の種別も）。
  const stopRemoving = () => { const k = draft()?.kind; if (k === "remove" || k === "remove-wall") setDraft(null); };
  // 空欄・数でない入力は undefined（0 にしない。0 は座標として正しい値になってしまう）
  const number = (key: keyof EditChange) => (e: InputEvent & { currentTarget: HTMLInputElement }) => {
    stopRemoving();
    const v = e.currentTarget.value.trim();
    const n = v === "" ? undefined : Number(v);
    setEdit(c => ({ ...c, [key]: n != null && Number.isFinite(n) ? n : undefined }));
  };
  // 頼める相談文（変えた項目があり、要素が図面文書にあるとき）。無ければ null で札を無効にする
  const proposal = () => { const s = selected(); const g = selectedGeometry(); return s && g ? editPrompt(s.floor, g, s.sel, edit()) : null; };
  const askEdit = () => { const s = selected(); const text = proposal(); if (!s || !text) return; ask(text, s.document); };
  // 単位 3c: 画面のコマンドで直す。値からコマンドを作り、プレビューを native に頼み、採用で初めて文書に書く。
  // 取り消し・やり直しは文書の版の履歴を動かす（画面のコマンドも Agent の編集も同じ並び）。応答は依頼と照合する。
  const attempt = () => session().attempt;
  const editStatus = () => session().status;
  const setEditStatus = (status: EditStatus | null) => setSession(s => ({ ...s, status }));
  const selectedDocument = () => { const s = selected(); return s ? props.plan.documents.find(d => d.path === s.document) ?? null : null; };
  // 単位 3d: 開口・壁の新設と削除の作りかけ。あれば、選択の値よりこちらのコマンドを先に使う。
  const [draft, setDraft] = createSignal<OpeningDraft | WallDraft | SplitDraft | null>(null);
  const draftCommand = (d: OpeningDraft | WallDraft | SplitDraft) =>
    d.kind === "split-room" ? splitCommand(d) : d.kind === "add-wall" || d.kind === "remove-wall" ? wallCommand(d) : openingCommand(d);
  // 置いている間（「扉を足す」「窓を足す」を押してから壁を押すまで。「壁を足す」「この部屋を分ける」を押してから終わりの点を押すまで）。
  const [placing, setPlacingSignal] = createSignal<OpeningKind | "wall" | "split" | null>(null);
  let activePlacing: OpeningKind | "wall" | "split" | null = null;
  const setPlacing = (next: OpeningKind | "wall" | "split" | null | ((prev: OpeningKind | "wall" | "split" | null) => OpeningKind | "wall" | "split" | null)) => {
    const resolved = typeof next === "function" ? next(activePlacing) : next;
    activePlacing = resolved;
    setPlacingSignal(resolved);
    return resolved;
  };
  // 壁を足す・部屋を分ける間に選んだ始まりの点（押した図の文書・階と一緒に）。置くのをやめる・切り替えると忘れる。
  const [wallStart, setWallStart] = createSignal<{ document: string | null; floor: string; point: SnapPoint } | null>(null);
  // 分ける部屋（「この部屋を分ける」を押したときに選んでいた部屋）。分けるのをやめると忘れる。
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
  // 直せるのは、本文の版が届いている文書（読める文書）だけ。
  const canPreview = () => !!command() && !!targetDocument()?.version && !attempt() && !!window.ipc;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const begin = (next: Attempt, cmd: Record<string, unknown>) => {
    // 依頼を始めたら、開口を置くのはやめる（応答を待つ間に置いても、プレビューを頼めない）。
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
    // 足した開口の名前は、この採用の依頼に持たせる（遅れて届いた結果でも、その採用が足した開口を選ぶ）。
    begin({ kind: "adopt", request_id: requestId(), project_id: props.projectId, document: p.document, command: p.command, added: p.added ?? null }, { type: "plan_adopt", base_version: p.base_version, command: p.command });
  };
  // 単位 3d: 図の上でドラッグして離した。掴んだ要素を選び、離した所の値を欄に入れて、プレビューを頼む
  // （数値を入れて「プレビュー」を押したのと同じ。図面文書に書くのは、採用したときだけ）。
  // 掴めるのは平面の STEP だけ。下図の STEP にも同じ平面図（同じパス）が出て、図の切り替えではドラッグをやめないので、ここで STEP を見る。
  // 応答を待っている間も掴めない（PlanPane に受け口を渡さない）。
  const draggable = () => props.step === "plan" && !attempt() && !placing();
  // 単位 3d: 開口を置く。壁を押した点から位置を決め、既定の寸法で作りかけを作って、プレビューを頼む。
  const canAdd = () => props.step === "plan" && !attempt() && !!currentDocument(props.plan)?.version && !!window.ipc;
  // 置き始めたら、ほかのプレビューは外す（見えている形と、位置を決める図面文書の形を揃える）。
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
      // 芯に長さがある壁なら、置けないのは短いから。芯が無い・長さ 0 の壁は、形が読めていない。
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
  // 作りかけの寸法を直す。空欄・数でない値は NaN（コマンドを作らない）。
  const draftNumber = (key: "at" | "width" | "height" | "sill") => (e: InputEvent & { currentTarget: HTMLInputElement }) => {
    const v = e.currentTarget.value.trim();
    const n = v === "" ? Number.NaN : Number(v);
    setDraft(d => (d?.kind === "add" ? { ...d, [key]: n } : d));
  };
  // 単位 3d の三切れ目・残り: 壁の端の点を選ぶ。押した所に一番近い既存の点（図で 12 px の中）→ 壁の芯の上（10 mm 刻み）→ 自由な位置（10 mm 刻み）。2 つ目の点で作りかけを作り、プレビューを頼む。
  // 単位 3d の四切れ目・残り: 部屋を分けるときは、その部屋の輪郭の上の点（既存の点か、辺の上の 10 mm 刻みの新しい点）にだけ吸着させる（別の図を押しても使わない）。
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
    // 始まりの点が無い、または別の図（文書・階）を押したなら、そこを始まりにする。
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
  // 選んだ部屋を分け始める。輪郭の上の点を 2 つ押すと、作りかけを作ってプレビューを頼む。もう一度押すとやめる。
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
  // 図の上で選んだ。足している途中なら、足すのをやめる。消すのは、選んだ開口のものだけ残す。
  const select = (picked: SelectedElement | null) => {
    const d = draft();
    const keeps = (kind: "opening" | "wall", name: string) => !!picked && picked.sel.kind === kind && picked.sel.name === name;
    if (d && !(d.kind === "remove" && keeps("opening", d.name)) && !(d.kind === "remove-wall" && keeps("wall", d.name))) setDraft(null);
    setSelected(picked);
  };
  // 置いている間の Escape は、置くのをやめる（ほかの部品に渡さない）。
  const escape = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || !activePlacing) return;
    e.preventDefault();
    e.stopPropagation();
    setPlacing(null);
    setEditStatus(null);
  };
  const applyDrag = (target: SelectedElement, change: EditChange) => {
    // 選び直すと、上の effect が欄と下書きを今の値に揃える（前の要素に打ちかけた値を持ち越さない）。
    // 同じ要素のままなら揃え直さないので、ほかの欄に打った値は残る。その下書きに、離した所の値を重ねる。
    // 足す・消す作りかけはやめる（数値を入れたのと同じく、この要素の値を直す方にする）。
    const prev = selected();
    const sameTarget = !!prev && prev.document === target.document && prev.floor === target.floor && prev.sel.kind === target.sel.kind && prev.sel.name === target.sel.name;
    const g = geometryFor(target);
    const now = valuesFor(target, g) ?? {};
    if (g) applied = `${target.document}\u0000${target.floor}\u0000${target.sel.kind}\u0000${target.sel.name}\u0000${JSON.stringify(now)}`;
    const base = sameTarget ? currentEdit : now;
    const next = { ...base, ...change };
    setDraft(null);
    setSelected(target);
    // 欄にも下書きの値を書き直す（欄は `initial` が変わるたびに書き直されるので、文書の値のままだと、打った値が見た目だけ消える）。
    // 毎回新しい参照に加えてドラッグ回数で欄の value も確実に書き直す。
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
  // 履歴を見せる文書: 選んだ要素の文書、選んでいなければ今の図面文書。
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
    // 待っていた依頼の結果なら timer を止める（遅れて届いた結果なら、今の依頼の timer はそのまま）。
    if (session().attempt && !next.attempt) clearTimeout(timer);
    setSession(next);
    if (!done.ok) return;
    const a = done.attempt;
    if (a.kind !== "adopt" || !a.command) return;
    const c = a.command;
    // 作りかけは、この採用と同じコマンドのときだけ片付ける（時間切れの後に作り直していたら残す）。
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
    // 消した開口を選んでいたら外す（名前は階ごとなので、階も比べる）。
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
  // プレビューは「この文書の、この版に、このコマンドを当てた形」。選び直した・値を変えた・文書が書き換わったら、古い形を見せない。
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
      // 採用の結果を待っている間に版が変わるのは、その採用が書いたから（知らせない）。
      setSession(documentChanged);
    },
  );
  // 別の案件へ移ったら、依頼・プレビュー・結果の表示を持ち越さない。
  createEffect(projectKey, (_, prev) => { if (prev !== undefined) { clearTimeout(timer); setSession(IDLE); setDraft(null); setPlacing(null); } });
  // 平面の STEP を離れたら、置くのも作りかけもやめる。
  createEffect(createMemo(() => props.step), (step, prev) => { if (prev !== undefined && step !== "plan") { setPlacing(null); setDraft(null); } });
  const changes = () => { const p = preview(); return p ? areaChanges(props.plan.documents.find(d => d.path === p.document)?.report, p.report) : []; };

  // 単位 3b: 値を変えなくても、選んだ部材の参照をチャットに入れる。頼みごとは利用者が続けて書く。図面文書に無い名前は入れない（null）
  const reference = () => { const s = selected(); return s ? mentionPrompt(s.document, s.floor, selectedGeometry(), s.sel) : null; };
  const mention = () => {
    const s = selected();
    const g = selectedGeometry();
    const own = reference();
    if (!s || !own) return;
    const added = props.onMention(elsewhere => mentionPrompt(s.document, s.floor, g, s.sel, elsewhere) ?? own, s.document, cadMessage(own, props.projectId, s.document, props.step));
    setAskStatus(added ? "選んだ部材をチャットの入力欄に入れました。頼みたいことを続けて書いて、送信してください。" : "この部材はすでに入力欄にあります。頼みたいことを続けて書いて、送信してください。");
  };


  // プレビュー（単位 3c）: コマンドを当てた後の形を、文書に書く前に確かめる。違反があれば採用できない。選択の札と、新しい開口の札で使う。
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

  return <section class="cad-workspace" aria-label="CAD">
    <header class="cad-workspace-heading">
      <div><span class="workflow-eyebrow">{props.projectName}</span><h1>CAD</h1></div>
      <p class="cad-workspace-document">
        <Show when={document()} fallback={<span>図面文書はまだありません。Agent が plan_write で書くと、ここに出ます。</span>}>
          {d => <><code>{d().path}</code><span>更新 {formatUpdated(d().mtime_ms)}</span></>}
        </Show>
      </p>
    </header>
    <nav class="cad-step-nav" aria-label="CADのSTEP">
      <For each={CAD_STEPS}>{(s, index) => <CUButton variant="ghost" data-step={index() + 1} aria-current={s.id === props.step ? "step" : undefined} onClick={() => props.onStep(s.id)}>{s.label}</CUButton>}</For>
    </nav>
    <div class="cad-step-heading"><div><p class="workflow-eyebrow">STEP {stepIndex() + 1} / {CAD_STEPS.length} · 閲覧中</p><h2>{step().label}</h2><p>{step().handoff}</p></div>
      <CUButton variant="outline" size="s" onClick={() => ask(props.step === "underlay" ? cadQuickAction(props.sources?.snapshot?.files, document()).prompt : stepPrompt(props.step))}>チャットで確認する</CUButton>
    </div>
    <Show when={cadDocumentSummary(document())}>{summary => (
      <div class="cad-workspace-context" aria-label="図面文書の状況">
        <span>階 <strong>{summary().floorCount}</strong> · 部屋 <strong>{summary().roomCount}</strong> · 展開図 <strong>{summary().elevationCount}</strong></span>
        <span>検証 <strong class={{ "cad-status-err": summary().errorCount > 0 }}>{summary().errorCount > 0 ? `違反 ${summary().errorCount} 件` : "違反なし"}</strong>{summary().warningCount > 0 ? ` · 注意 ${summary().warningCount} 件` : ""}</span>
        <Show when={summary().toConfirmCount > 0}><span>要確認 <strong>{summary().toConfirmCount} 件</strong></span></Show>
        <Show when={summary().exportCount > 0}><span>清書物 <strong>{summary().exportCount} 件</strong></span></Show>
        <Show when={summary().historySteps != null}><span>履歴 <strong>{summary().historySteps} 段</strong></span></Show>
      </div>
    )}</Show>
    <Show when={askStatus()}><p class="cad-ask-status" role="status">{askStatus()}</p></Show>
    <Show when={preview()}><p class="cad-preview-banner" role="status">プレビュー中: 下の図と表は、まだ図面文書に書いていない形です。選択の札で採用するか、やめるかを選びます。</p></Show>
    <Show when={parseError()}>{e => <p class="sources-error" role="alert">図面文書を読めません: {e()}。描いた図は残っていれば見せます。直すときは plan_read の parse_error を見て plan_patch で（plan_write で書き直さない）。</p>}</Show>
    <Show when={step().sheets.length > 0} fallback={
      <section class="cad-workspace-card" aria-label="このSTEPでできること"><p class="workflow-eyebrow">このSTEPでできること</p><h3>{step().label}</h3>
        <p>{stepEmptyText(props.step)}</p>
        <p><small>頼み方</small>{stepPrompt(props.step)}</p>
      </section>
    }>
      {/* STEP 1（手書き・下図）でまだ CAD 図面が 1 枚も無いときは、空の図面枠を出さず下の「手書き図面から CAD に落とし込む」カードを最上段の主役にする */}
      <Show when={props.step !== "underlay" || stepView().documents.some(d => d.sheets.length > 0)}>
        <PlanPane view={stepView()} scope={props.projectId} emptyText={stepEmptyText(props.step)} askPrompt={props.step === "underlay" ? cadQuickAction(props.sources?.snapshot?.files, document()).prompt : stepPrompt(props.step)} onAskCompanion={prompt => ask(prompt)}
          selection={selected()} onSelect={selectable() ? select : undefined} onDrag={draggable() ? applyDrag : undefined}
          placing={!!placing() && !pickingPoints()} onPlace={place} placingPoint={pickingPoints()} onPlacePoint={placePoint} />
      </Show>
    </Show>
    {/* 単位 3d: 開口を足す。押してから図の上の壁を押すと、その位置に既定の寸法で置いてプレビューする */}
    <Show when={props.step === "plan" && document()}>
      <div class="cad-workspace-actions cad-add-tools" role="group" aria-label="要素を足す">
        <CUButton variant="outline" size="s" aria-pressed={placing() === "door" ? "true" : "false"} disabled={!canAdd()} onClick={() => togglePlacing("door")}>扉を足す</CUButton>
        <CUButton variant="outline" size="s" aria-pressed={placing() === "window" ? "true" : "false"} disabled={!canAdd()} onClick={() => togglePlacing("window")}>窓を足す</CUButton>
        <CUButton variant="outline" size="s" aria-pressed={placing() === "wall" ? "true" : "false"} disabled={!canAdd()} onClick={() => togglePlacing("wall")}>壁を足す</CUButton>
        <Show when={placing()}>{k => <span class="cad-place-hint" role="status">{k() === "split"
          ? (wallStart() ? `${wallStart()!.floor} の ${wallStart()!.point.name} から。終わりの点を押してください（Escape でやめる）。` : `部屋 ${splitTarget()?.room ?? ""} を分ける線の始まりの点を押してください。輪郭の上の点に吸着し、無ければ辺の上に点を作ります（Escape でやめる）。`)
          : k() === "wall"
          ? (wallStart() ? `${wallStart()!.floor} の ${wallStart()!.point.name} から。終わりの点を押してください（Escape でやめる）。` : "壁の始まりの点を押してください。通り芯の交点や点・壁の芯に吸着し、無ければその場所に点を作ります（Escape でやめる）。")
          : `${k() === "door" ? "扉" : "窓"}を置く壁を押してください。押した所に、幅 ${OPENING_DEFAULTS[k() as OpeningKind].width} mm で置きます（Escape でやめる）。`}</span>}</Show>
      </div>
    </Show>
    {/* 新しい開口の札（単位 3d）: 位置と寸法を直し、プレビューしてから採用する */}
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
          <p>位置は壁の from から開口の中心までの距離です。名前は採用するときに自動で付きます。</p>
        </div>
        <div class="cad-workspace-actions">
          <CUButton variant="secondary" size="s" disabled={!canPreview()} onClick={askPreview}>プレビュー</CUButton>
          <CUButton variant="ghost" size="s" disabled={!!attempt()} onClick={() => setDraft(null)}>足すのをやめる</CUButton>
        </div>
        {previewBlock()}
      </section>
    )}</Show>

    {/* 新しい壁の札（単位 3d の三切れ目）: 種類と厚さを直し、プレビューしてから採用する */}
    <Show when={(() => { const d = draft(); return d?.kind === "add-wall" ? d : null; })()}>{d => (
      <section class="cad-workspace-card cad-wall-draft" aria-label="新しい壁">
        <p class="workflow-eyebrow">新しい壁 · {d().floor} · <code>{d().document ?? "図面文書"}</code></p>
        <h3>新しい壁（{d().from} → {d().to}）</h3>
        <div class="cad-trace-form">
          <label>種別<select aria-label="新しい壁の種別" value={d().wallKind} onChange={e => { const v = e.currentTarget.value as WallKind; setDraft(x => (x?.kind === "add-wall" ? { ...x, wallKind: v } : x)); }}>
            <option value="exterior">exterior（外壁）</option><option value="partition">partition（間仕切）</option></select></label>
          <label>厚さ (mm)<input aria-label="新しい壁の厚さ (mm)" type="number" step="any" min="1" value={Number.isFinite(d().thickness) ? d().thickness : ""} onInput={wallThickness} /></label>
          <p>壁芯は、始まりの点から終わりの点まで。厚さは芯から両側に半分ずつです。名前は採用するときに自動で付きます。</p>
        </div>
        <div class="cad-workspace-actions">
          <CUButton variant="secondary" size="s" disabled={!canPreview()} onClick={askPreview}>プレビュー</CUButton>
          <CUButton variant="ghost" size="s" disabled={!!attempt()} onClick={() => setDraft(null)}>足すのをやめる</CUButton>
        </div>
        {previewBlock()}
      </section>
    )}</Show>

    {/* 部屋を分ける札（単位 3d の四切れ目）: 新しい部屋の名前を直し、プレビューしてから採用する */}
    <Show when={(() => { const d = draft(); return d?.kind === "split-room" ? d : null; })()}>{d => (
      <section class="cad-workspace-card cad-split-draft" aria-label="部屋を分ける">
        <p class="workflow-eyebrow">部屋を分ける · {d().floor} · <code>{d().document ?? "図面文書"}</code></p>
        <h3>部屋 {d().room} を分ける（{d().from} → {d().to}）</h3>
        <div class="cad-trace-form">
          <label>新しい部屋の名前<input aria-label="新しい部屋の名前" type="text" value={d().name} onInput={typeSplitName} /></label>
          <p>片方は {d().room} のまま、もう片方が新しい名前になります。用途は {d().room} から写します。分けた線に沿って、間仕切り・厚さ {WALL_DEFAULTS.thickness} mm の壁も足します（既にあれば足しません）。</p>
        </div>
        <div class="cad-workspace-actions">
          <CUButton variant="secondary" size="s" disabled={!canPreview()} onClick={askPreview}>プレビュー</CUButton>
          <CUButton variant="ghost" size="s" disabled={!!attempt()} onClick={() => setDraft(null)}>分けるのをやめる</CUButton>
        </div>
        {previewBlock()}
      </section>
    )}</Show>

    {/* 平面・立体: 選んだ要素（単位 3a / 3b）。今の値を見せ、そのままチャットに入れるか、新しい値で plan_patch をチャットで頼む。
        札は図の更新で作り直さない（入力中を保つ）。平面図が古い・まだ無い階の要素は名前だけ（値と入力欄を出さない） */}
    <Show when={selectable() ? selected() : null}>{s => (
      <section class="cad-workspace-card cad-selection" aria-label="選択した要素">
        <p class="workflow-eyebrow">選択 · {s().floor} · <code>{s().document ?? "図面文書"}</code></p>
        <h3>{selectionLabel(selectedGeometry(), s().sel)}</h3>
        <Show when={selectedGeometry()} fallback={<p>今の値は出せません（図面文書を読めないか、この階の値が届いていません）。名前だけをチャットに入れられます。</p>}><div class="cad-trace-form">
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
            <p>通り芯は全階で共有です。動かすと、この線に乗る全階の壁・部屋が一緒に動きます。プレビューで階ごとの面積の変化を確かめられます。</p>
          </Show>
          <Show when={s().sel.kind === "room"}><p>部屋は「この部屋を分ける」で、輪郭の上の 2 点を結ぶ線で分けられます。用途の変え方は、Agent に読み直して提案してもらいます。</p></Show>
        </div></Show>
        <div class="cad-workspace-actions">
          <Show when={selectedGeometry() && s().sel.kind !== "room"}><CUButton variant="secondary" size="s" disabled={!canPreview()} onClick={askPreview}>プレビュー</CUButton></Show>
          <CUButton variant="outline" size="s" disabled={!reference()} onClick={mention}>この部材をチャットに入れる</CUButton>
          <Show when={selectedGeometry()}><CUButton variant="outline" size="s" disabled={!proposal()} onClick={askEdit}>この修正をチャットで頼む</CUButton></Show>
          <Show when={props.step === "plan" && selectedGeometry() && s().sel.kind === "opening"}>
            <CUButton variant="outline" size="s" disabled={!!attempt() || !selectedDocument()?.version} onClick={removeOpening}>この開口を消す</CUButton>
          </Show>
          <Show when={props.step === "plan" && selectedGeometry() && s().sel.kind === "room"}>
            <CUButton variant="outline" size="s" aria-pressed={placing() === "split" ? "true" : "false"} disabled={!!attempt() || !selectedDocument()?.version} onClick={beginSplit}>この部屋を分ける</CUButton>
          </Show>
          <Show when={props.step === "plan" && selectedGeometry() && s().sel.kind === "wall"}>
            <CUButton variant="outline" size="s" disabled={!!attempt() || !selectedDocument()?.version} onClick={removeWall}>この壁を消す</CUButton>
          </Show>
          <CUButton variant="ghost" size="s" onClick={() => select(null)}>選択を外す</CUButton>
        </div>
        {previewBlock()}
        <small>{command() ? "プレビューで、図面文書に書く前の形と面積の変化を確かめてから採用できます。チャットで頼む場合は、Agent が plan_patch で直します。" : "チャットに入れると、この部材について自分の言葉で頼めます。値を変えると、プレビューして採用するか、その修正をチャットで頼めます（図面文書に無い要素では直せません）。"}</small>
      </section>
    )}</Show>
    <Show when={selectable() && editStatus()}>{status => <p class="cad-ask-status cad-edit-status" role={status().error ? "alert" : "status"}>{status().text}</p>}</Show>

    {/* 履歴（単位 3c）: 文書の版の並び。画面のコマンドも Agent の編集も同じ履歴。取り消しは一つ前の版へ、やり直しは一つ先の版へ */}
    <Show when={selectable() ? historyDocument() : null}>{d => (
      <Show when={d().history || d().history_error}>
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

    {/* STEP ごとの札（下図・平面の報告・展開図・数量・清書）。表示と頼み方だけで、図面文書は書かない */}
    <CadStepCards
      projectId={props.projectId}
      step={props.step}
      document={document()}
      sources={props.sources}
      pages={props.pages}
      onRenderPage={props.onRenderPage}
      onRetryPage={props.onRetryPage}
      onAsk={prompt => ask(prompt)}
      onRescanSources={props.onRescanSources}
      onOpenPlanStep={() => props.onStep("plan")}
      onOpenEstimateQuantities={props.onOpenEstimateQuantities}
      onOpenDelivery={props.onOpenDelivery}
    />

    {props.workTasks}
    <section class="cad-handoff" aria-label="次へ渡すもの"><p class="workflow-eyebrow">次へ渡すもの</p><p>{step().handoff}</p><small>ここで見た内容を、チャットで確認できます。</small></section>
    <nav class="cad-step-actions" aria-label="STEPを移動">
      <CUButton variant="ghost" disabled={stepIndex() === 0} onClick={() => props.onStep(CAD_STEPS[stepIndex() - 1].id)}>前のSTEP</CUButton>
      <CUButton variant="secondary" disabled={stepIndex() === CAD_STEPS.length - 1} onClick={() => props.onStep(CAD_STEPS[stepIndex() + 1].id)}>次のSTEPを見る</CUButton>
    </nav>
  </section>;
}
