/**
 * PlanPane — CadTool の図面パネル（docs/design/16-cad-plan.md）。
 *
 * Agent（利用者の Claude / Codex）が `gfp-plan` で描いた `GFP/plan.gfp` の図 `GFP/plan-<階>.svg` を、
 * `gfp:plan` で届いたまま `<img>` で見せる（inline にしない）。図（階・3D・展開図）はタブ、fit / 実寸を切り替えられる。
 * 文書が無ければ「依頼文を入れる」導線を出す（無反応にしない）。
 */
import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { CUButton } from "@chronista-club/creo-ui/controls";
import { clientToViewBox, DRAG_LABEL_FONT_PX, dragChange, dragLabel, dragLabelPlace, dragOffset, dragTarget, hasChange, isDrag, mmPerPixel, type DragTarget } from "../drag";
import { parseOrbitScene } from "../orbit";
import { formatUpdated, keepSheet, planSheets, sheetAlt, sheetDocument, svgDataUrl, tabLabel, type FloorGeometry, type PlanSheet, type PlanView } from "../plan";
import { GRID_HIT_HALF_WIDTH, POINT_HIT_RADIUS, type EditChange, type SelectedElement, type Selection } from "../select";
import { askPlanGpu, drawingOrigin, planGpuEnabled, viewerSceneKey } from "../viewer";
import OrbitPane from "./OrbitPane";
import PlanViewer from "./PlanViewer";

type Props = {
  view: PlanView;
  onAskCompanion: (prompt: string) => void;
  /** 図の持ち主（案件 ID）。変わったら、立体の視点・表示する階を前の案件から引き継がない */
  scope?: string;
  /** 図が無いときの案内（省略時は 1F の平面図の頼み方）。CAD の STEP が差し替える（design 39） */
  emptyText?: string;
  askPrompt?: string;
  /** 選んでいる要素（単位 3a / 3b）。図面文書と階が今の図と同じときだけ強調する。平面と立体で同じ選択を見せる */
  selection?: SelectedElement | null;
  /** 図の上の要素を選んだ・外した（null）。渡したときだけ選べる（平面と立体の STEP）。平面は幾何がある図、立体は操作できる図だけ */
  onSelect?: (picked: SelectedElement | null) => void;
  /**
   * 図の上の要素をドラッグして離した（単位 3d）。`change` は離した所の値（数値の欄に入れるのと同じ形）。
   * 渡したときだけ掴める。ここでは図面文書に書かない（書くのは、呼び出し側がプレビューを見せて、利用者が採用したとき）
   */
  onDrag?: (target: SelectedElement, change: EditChange) => void;
  /**
   * 開口を置いている間（単位 3d）。壁を押すと、押した点（図の座標）を `onPlace` で渡す。壁のほかを押しても選ばない。
   */
  placing?: boolean;
  onPlace?: (target: { document: string | null; floor: string; wall: string; point: [number, number] }) => void;
  /**
   * 壁の端の点を選んでいる間（単位 3d の三切れ目）。図のどこを押しても、押した点（図の座標）と、図の 1 px が何 mm かを `onPlacePoint` で渡す。
   * 選ばない。どの点に吸着させるかは呼び出し側が決める。
   */
  placingPoint?: boolean;
  onPlacePoint?: (target: { document: string | null; floor: string; point: [number, number]; mmPerPx: number }) => void;
};

/** ドラッグ中に仮に示す図形（掴んだ図形の写し。図の座標） */
type Ghost = { line?: [[number, number], [number, number]]; bubble?: { center: [number, number]; radius: number }; point?: [number, number]; polygon?: [number, number][] };
/** 押した図形。今の値と図の縮尺は、押したときに控える（途中で同じ図が届き直すと、図形は作り直される） */
type Press = { target: DragTarget; element: SelectedElement; ghost: Ghost; viewBox: [number, number, number, number]; pointer: number; start: [number, number]; scale: number; cancelled: boolean };

const ASK = "この案件の 1F 平面図を gfp-plan の plan_write で書き、plan_render で描いてください。通り芯は 910 mm モジュールで、部屋ごとの芯面積と床面積を報告してください。";

export default function PlanPane(props: Props) {
  const sheets = createMemo(() => planSheets(props.view));
  // 利用者が選んだタブ。選んだ案件（scope）の中でだけ効く（別の案件の同じ名前の図へ持ち越さない）。
  const [wanted, setWanted] = createSignal<{ scope: string | undefined; path: string } | null>(null);
  const [zoom, setZoom] = createSignal<"fit" | "actual">("fit");
  // 平面図を大きく開く表示域（design 42）。native が GPU の表示域を使えると答えたときだけ、開くボタンを出す。
  askPlanGpu();
  const [viewerOpen, setViewerOpen] = createSignal(false);
  // 見せる図は、利用者が選んだタブか、いま見えている図を保つ（`keepSheet`）。Agent が直す前に写しを取ると写しの方が新しくなるが、
  // そこで図を移すと、立体の視点も表示する階も戻ってしまう（REQ-CADWS-015）。別の案件へは、見ていた図も前の配信の記録も持ち越さない。
  type Shown = { scope: string | undefined; sheet: PlanSheet | null; document: string | null; seen: Map<string, number> };
  const shown = createMemo<Shown>((previous: Shown = { scope: props.scope, sheet: null, document: null, seen: new Map() }) => {
    const choice = wanted();
    const same = previous.scope === props.scope;
    const kept = same ? { sheet: previous.sheet?.path ?? null, document: previous.document } : { sheet: null, document: null };
    const sheet = keepSheet(props.view, choice && choice.scope === props.scope ? choice.path : null, kept, same ? previous.seen : new Map());
    return { scope: props.scope, sheet, document: sheetDocument(props.view, sheet)?.path ?? null, seen: new Map(props.view.documents.map((d) => [d.path, d.mtime_ms])) };
  });
  const current = () => shown().sheet;
  // 大きく開ける図の鍵。今の文書と合っている平面の図にだけ付いている。
  // 値で比べる。図の値は届くたびに作り直されるので、同じ鍵なら表示域に伝え直さない。
  const viewerKey = createMemo(() => (planGpuEnabled() ? viewerSceneKey(current()) : undefined));
  // 図の原点が、図面文書のどこに当たるか。図面文書が変わって図が左や上へ広がると動く。
  // 同じ値が届き直しても、表示域はカメラを動かさない（動かない原点では、カメラをそのまま返す）。
  const viewerOrigin = () => drawingOrigin(current()?.geometry);
  // 開けない図に切り替わったら、表示域を閉じる（別の図に移ったときに勝手に開き直さない）。
  createEffect(() => viewerKey() ?? "", key => { if (!key) setViewerOpen(false); });
  // 当たり判定の層の箱 = <img> の箱（.planpane-canvas 基準）。CSS で同じ大きさに揃えようとすると fit / 実寸・幅優先 / 高さ優先で
  // ずれるので、<img> を測って重ねる（実 WKWebView で 1280×900 の高さ優先のときにずれたため）。
  let imgEl: HTMLImageElement | undefined;
  // 器は ref で持つ。<img> の ref が呼ばれる時点では器にまだ入っていない（parentElement は null）ので、そこからは取れない。
  let canvasEl: HTMLDivElement | undefined;
  const [box, setBox] = createSignal<{ left: number; top: number; width: number; height: number } | null>(null);
  const measure = () => {
    if (!imgEl) return;
    const next = { left: imgEl.offsetLeft, top: imgEl.offsetTop, width: imgEl.clientWidth, height: imgEl.clientHeight };
    setBox(prev => (prev && prev.left === next.left && prev.top === next.top && prev.width === next.width && prev.height === next.height ? prev : next));
  };
  let observer: ResizeObserver | undefined;
  const watch = (el: HTMLImageElement) => {
    imgEl = el;
    observer?.disconnect();
    // 器（.planpane-canvas）も見る: 図の大きさが変わらないままチャットの開閉で器の幅だけ変わると、
    // <img> は動くが大きさは変わらず、<img> だけの監視では測り直されない（実 WKWebView で小さな図のときにずれた）。
    // 測り直しは次のフレームで。ResizeObserver の中で層の箱を変えると、器（overflow:auto）がはみ出した層でスクロール領域を
    // 変えて同じフレームで再び通知が立ち、「loop completed with undelivered notifications」のエラーになる（実 WKWebView で再現）。
    if (typeof ResizeObserver !== "undefined") {
      observer = new ResizeObserver(() => requestAnimationFrame(measure));
      observer.observe(el);
      if (canvasEl) observer.observe(canvasEl);
    }
    measure();
  };
  onCleanup(() => observer?.disconnect());
  createEffect(() => [current(), zoom()] as const, (_, prev) => { if (prev !== undefined) queueMicrotask(measure); });
  // 単位 3d: 図の上でのドラッグ。押した図形を、決めた量より動かしたらドラッグ。動かす先を仮に示し、離した所の値を渡す。
  // 動きと離す操作は窓で受ける（図形の外へ出ても、図形が作り直されても続く）。受けるのは、押している間だけ。
  let press: Press | null = null;
  const [dragging, setDragging] = createSignal<{ press: Press; change: EditChange; at: [number, number] } | null>(null);
  // ドラッグを離した直後に届くクリックでは、選ばない・選択を外さない。次に押すまで。
  let swallowClick = false;
  let overlayEl: SVGSVGElement | undefined;
  let currentDragging: { press: Press; change: EditChange; at: [number, number] } | null = null;
  const move = (e: PointerEvent) => {
    const p = press;
    if (!p || p.cancelled || e.pointerId !== p.pointer) return;
    // ボタンを離している（離す操作が届かなかった。文脈メニューが出たときなど）。値を渡さずにやめる。
    if ((e.buttons & 1) === 0) { release(); return; }
    const by: [number, number] = [e.clientX - p.start[0], e.clientY - p.start[1]];
    if (!currentDragging && !isDrag(by)) return;
    currentDragging = { press: p, change: dragChange(p.target, [by[0] * p.scale, by[1] * p.scale], p.scale), at: [e.clientX, e.clientY] };
    setDragging(currentDragging);
  };
  const release = () => {
    if (!press) return;
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", cancel);
    window.removeEventListener("keydown", escape, true);
    window.removeEventListener("blur", release);
    window.removeEventListener("contextmenu", release);
    press = null;
    currentDragging = null;
    setDragging(null);
  };
  // ブラウザがポインタを取り上げた（スクロールの開始など）。離す操作は届かないので、ここで終える。
  const cancel = (e: PointerEvent) => { if (press && e.pointerId === press.pointer) release(); };
  const up = (e: PointerEvent) => {
    const p = press, d = currentDragging;
    if (!p || e.pointerId !== p.pointer) return;
    release();
    if (d || p.cancelled) swallowClick = true;
    // やめた後は `d` が無い。値が変わらなかったドラッグ（軸と違う向きに動かしただけ）でも、何も頼まない。
    if (d && hasChange(p.target, d.change)) props.onDrag?.(p.element, d.change);
  };
  // ドラッグ中の Escape は、ドラッグをやめる。ほかの部品（表示域を閉じるなど）には渡さない。押しただけの間は手を出さない。
  const escape = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || !press || !currentDragging) return;
    e.preventDefault();
    e.stopPropagation();
    press.cancelled = true;
    currentDragging = null;
    setDragging(null);
  };
  const grab = (e: PointerEvent, g: FloorGeometry, element: SelectedElement, ghost: Ghost) => {
    if (!props.onDrag || e.button !== 0) return;
    // 前の離す操作が届かなかった（窓の外で離したなど）なら、その続きにしない。
    release();
    const target = dragTarget(g, element.sel);
    const scale = mmPerPixel(g.view_box, box());
    if (!target || scale == null) return;
    press = { target, element, ghost, viewBox: g.view_box, pointer: e.pointerId, start: [e.clientX, e.clientY], scale, cancelled: false };
    // 図形の外へ出ても、この図形に動きが届くようにする。作り物の event では掴めないことがあるので、失敗しても続ける（窓で受ける）。
    try { (e.currentTarget as Element).setPointerCapture?.(e.pointerId); } catch { /* 窓で受ける */ }
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("keydown", escape, true);
    // 窓が前面でなくなったとき、文脈メニューが出たときは、離す操作が届かないことがある。
    window.addEventListener("blur", release);
    window.addEventListener("contextmenu", release);
  };
  onCleanup(release);
  // 受け口が無くなったら（別の STEP へ移った、応答を待ち始めた）、やめる。
  createEffect(() => Boolean(props.onDrag), ok => { if (!ok) release(); });
  // 掴んだ要素の値が、届いた図で変わったら（Agent が動かした）、やめる。掴んだときの値から数え続けると、見えている位置とずれる。
  createEffect(() => current()?.geometry, g => {
    const p = press;
    if (!p) return;
    const now = g ? dragTarget(g, p.element.sel) : null;
    // 図の枠が変わっても、控えた縮尺と仮の図形の位置がずれるので、やめる。
    if (JSON.stringify(now) !== JSON.stringify(p.target) || JSON.stringify(g?.view_box) !== JSON.stringify(p.viewBox)) release();
  });
  // 見ている図が別の図に替わったら、ドラッグをやめる（前の図の値で、次の図を動かさない）。
  // 図は届くたびに作り直されるので、パスの値で比べる（同じ図が届き直しただけでは、やめない）。
  createEffect(createMemo(() => current()?.path), (_, prev) => { if (prev !== undefined) release(); });
  // 見出しは今見ている図の文書（名前順の先頭ではない — Agent が取った写しを指してしまう）
  const doc = () => sheetDocument(props.view, current());
  // 文書から届いた今の形（画面で扱える形のときだけ）。扱えなければ保存済みの図の中の形を見せることになる。
  const liveOrbit = () => { const scene = doc()?.orbit; return scene ? parseOrbitScene(scene) : null; };
  const askRedraw3d = () => props.onAskCompanion(`図面文書 ${doc()?.path ?? "GFP/plan.gfp"} の3Dを、前回と同じ一番上の階・方角で plan_render view="axo" により描き直してください。`);

  return (
    <section class="planpane" aria-label="図面文書">
      <div class="planpane-bar">
        <span class="planpane-title">
          図面文書
          <Show when={doc()}>{(d) => <code>{d().path}</code>}</Show>
        </span>
        <Show when={doc()}>{(d) => <span class="planpane-meta">更新 {formatUpdated(d().mtime_ms)}</span>}</Show>
        {/* Agent が描いた図ではなく、図面文書から描いた今の形（単位 3c）。下図の画像は入らない。プレビュー中は、まだ文書に無い形なのでそう言う */}
        <Show when={current()?.derived}>
          <Show when={doc()?.previewing} fallback={<span class="planpane-meta" title="Agent が描いた図が今の図面文書と合わないので、図面文書から描いています。下図の画像は入りません。">図面文書から描いた図</span>}>
            <span class="planpane-meta" title="コマンドを当てた後の形です。採用するまで、図面文書には書かれていません。">プレビューの形（まだ書いていません）</span>
          </Show>
        </Show>
        <Show when={props.view.error}>
          <span class="planpane-error" role="alert">{props.view.error}</span>
        </Show>
        <Show when={viewerKey()}>
          <button class="drawing-nav-btn zoom" onClick={() => setViewerOpen(true)} title="広い表示域で、動かしたり拡大したりしながら見る">大きく開く</button>
        </Show>
        <Show when={current() && current()?.floor !== "3D"}>
          <button
            class="drawing-nav-btn zoom"
            onClick={() => setZoom((z) => (z === "fit" ? "actual" : "fit"))}
            title={zoom() === "fit" ? "実寸（1 px = 5 mm）で見る" : "全体を収めて見る"}
          >
            {zoom() === "fit" ? "実寸" : "全体"}
          </button>
        </Show>
      </div>
      <Show
        when={sheets().length > 0}
        fallback={
          <p class="planpane-empty">
            {props.emptyText ?? "まだ図面がありません。Agent に「1F を描いて」と頼むと、ここに出ます。"}
            <button onClick={() => props.onAskCompanion(props.askPrompt ?? ASK)}>依頼文を入れる</button>
          </p>
        }
      >
        <div class="drawing-tabs" role="tablist" aria-label="図面">
          <For each={sheets()}>
            {(s) => (
              <button
                class={["drawing-tab", { active: current()?.path === s.path }]}
                role="tab"
                aria-selected={current()?.path === s.path ? "true" : "false"}
                onClick={() => setWanted({ scope: props.scope, path: s.path })}
              >
                <span class="drawing-tab-label">{tabLabel(props.view, s)}</span>
              </button>
            )}
          </For>
        </div>
        {/* 図が図面文書より古い（更新時刻が図面文書より前）。図を選ぶ STEP だけ、理由を示して描き直しを頼める。
            平面: native は幾何を付けないので選べない。立体: 文書から形が届いていれば今の形なので出さない（単位 3b）。
            届いていない・画面で扱えない（文書を読めない、形が大きすぎる）ときだけ、保存済みの古い形を見せていると伝える。 */}
        <Show when={props.onSelect && current()?.stale && !(current()?.floor === "3D" && liveOrbit()) ? current() : null}>{(s) => (
          <div class="planpane-stale" role="status">
            <Show when={s().floor === "3D"} fallback={<>
              <span>この図は図面文書より古いので、図の上で選べません（まだ描き直されていません）。</span>
              <CUButton variant="outline" size="s" onClick={() => props.onAskCompanion(`図面文書 ${doc()?.path ?? "GFP/plan.gfp"} の階 "${s().floor}" の平面図を plan_render で描き直してください。文書は変えないでください。`)}>描き直しをチャットで頼む</CUButton>
            </>}>
              <span>この立体は図面文書より古い形です（まだ描き直されていません）。部材の名前や形が今の文書と違うことがあります。</span>
              <CUButton variant="outline" size="s" onClick={askRedraw3d}>描き直しをチャットで頼む</CUButton>
            </Show>
          </div>
        )}</Show>
        <div ref={el => (canvasEl = el)} class={["planpane-canvas", { actual: zoom() === "actual" && current()?.floor !== "3D" }]}>
          <Show when={current()}>
            {(s) => <Show when={s().floor === "3D"} fallback={<>
                <img ref={watch} class="planpane-img" alt={sheetAlt(s().floor)} src={svgDataUrl(s().svg)} onLoad={measure} />
                {/* 当たり判定の層: native が配った幾何から作る透明な図形だけ。案件フォルダの SVG の中身は入れない（design 16 / 39）。
                    <img> を測った箱に同じ viewBox を重ねる。<img> は幅・高さ auto なので箱の比率は図とほぼ同じ（width/height 属性の丸め分だけ違う）。図の SVG と同じ xMidYMid meet で重ねる。
                    層は選べる STEP（onSelect が渡されたとき）だけ。 */}
                <Show when={props.onSelect ? s().geometry : undefined}>{g => {
                  const here = () => ({ document: doc()?.path ?? null, floor: s().floor });
                  const isSelected = (kind: Selection["kind"], name: string) => {
                    const sel = props.selection;
                    return !!sel && sel.document === here().document && sel.floor === s().floor && sel.sel.kind === kind && sel.sel.name === name;
                  };
                  // 壁の端の点を選んでいる間: 押した点を渡す（何を押しても選ばない）。
                  const placePoint = (e: MouseEvent) => {
                    const scale = mmPerPixel(g().view_box, box());
                    if (scale != null && overlayEl) props.onPlacePoint?.({ ...here(), point: clientToViewBox(g().view_box, overlayEl.getBoundingClientRect(), scale, [e.clientX, e.clientY]), mmPerPx: scale });
                  };
                  const pick = (e: MouseEvent, kind: Selection["kind"], name: string) => {
                    e.stopPropagation();
                    if (swallowClick) return;
                    if (props.placingPoint) { placePoint(e); return; }
                    // 開口を置いている間（単位 3d）: 壁だけを受ける。押した点を図の座標にして渡す。
                    if (props.placing) {
                      const scale = mmPerPixel(g().view_box, box());
                      if (kind === "wall" && scale != null && overlayEl) props.onPlace?.({ ...here(), wall: name, point: clientToViewBox(g().view_box, overlayEl.getBoundingClientRect(), scale, [e.clientX, e.clientY]) });
                      return;
                    }
                    props.onSelect?.({ ...here(), sel: { kind, name } });
                  };
                  const hold = (e: PointerEvent, kind: Selection["kind"], name: string, ghost: Ghost) => grab(e, g(), { ...here(), sel: { kind, name } }, ghost);
                  const style = () => { const b = box(); return b ? { left: `${b.left}px`, top: `${b.top}px`, width: `${b.width}px`, height: `${b.height}px` } : { display: "none" }; };
                  return <svg ref={el => (overlayEl = el)} class={["planpane-overlay", { draggable: !!props.onDrag, dragging: !!dragging(), placing: !!props.placing || !!props.placingPoint }]} style={style()} viewBox={g().view_box.join(" ")} preserveAspectRatio="xMidYMid meet" role="group" aria-label="図の上で選ぶ"
                    onPointerDown={() => { swallowClick = false; }} onClick={e => { if (swallowClick) return; if (props.placingPoint) placePoint(e); else if (!props.placing) props.onSelect?.(null); }}>
                    {/* 大きい面から先に描き、小さいものが上に来る（点 > 開口 > 壁 > 通り芯 > 部屋） */}
                    <For each={g().rooms}>{r => <polygon data-kind="room" data-name={r.name} class={{ selected: isSelected("room", r.name) }} points={r.polygon.map(p => p.join(",")).join(" ")} onClick={e => pick(e, "room", r.name)}><title>部屋 {r.name}</title></polygon>}</For>
                    {/* 通り芯（単位 3c）: cad-plan が返した破線の線分を、太い透明な線にして当たりにする。線分が届いていない通り芯は置かない */}
                    {/* Y を先、X を後に置く。交点では X が上になり、当たり判定（hitTest が X を先に拾う）と同じ優先になる */}
                    {/* 端の丸い記号（単位 3d）も同じ通り芯の当たり。届いた通り芯だけ置く。掴むと、線と丸い記号が一緒に動く */}
                    <For each={(["y", "x"] as const).flatMap(axis => g().grid[axis].filter(l => l.line).map(l => ({ kind: `grid_${axis}` as const, l })))}>{({ kind, l }) => <>
                      <line data-kind={kind} data-name={l.name} class={{ selected: isSelected(kind, l.name) }} x1={l.line![0][0]} y1={l.line![0][1]} x2={l.line![1][0]} y2={l.line![1][1]} stroke-width={GRID_HIT_HALF_WIDTH * 2}
                        onClick={e => pick(e, kind, l.name)} onPointerDown={e => hold(e, kind, l.name, { line: l.line, bubble: l.bubble })}><title>通り芯 {l.name}</title></line>
                      <Show when={l.bubble}>{b => <circle class={["bubble", { selected: isSelected(kind, l.name) }]} data-kind={kind} data-name={l.name} cx={b().center[0]} cy={b().center[1]} r={b().radius}
                        onClick={e => pick(e, kind, l.name)} onPointerDown={e => hold(e, kind, l.name, { line: l.line, bubble: l.bubble })}><title>通り芯 {l.name}</title></circle>}</Show>
                    </>}</For>
                    <For each={g().walls}>{w => <polygon data-kind="wall" data-name={w.name} class={{ selected: isSelected("wall", w.name) }} points={w.polygon.map(p => p.join(",")).join(" ")} onClick={e => pick(e, "wall", w.name)}><title>壁 {w.name}</title></polygon>}</For>
                    <For each={g().openings}>{o => <polygon data-kind="opening" data-name={o.name} class={{ selected: isSelected("opening", o.name) }} points={o.polygon.map(p => p.join(",")).join(" ")}
                      onClick={e => pick(e, "opening", o.name)} onPointerDown={e => hold(e, "opening", o.name, { polygon: o.polygon })}><title>開口 {o.name}</title></polygon>}</For>
                    <For each={g().points}>{p => <circle data-kind="point" data-name={p.name} class={{ selected: isSelected("point", p.name) }} cx={p.x} cy={p.y} r={POINT_HIT_RADIUS}
                      onClick={e => pick(e, "point", p.name)} onPointerDown={e => hold(e, "point", p.name, { point: [p.x, p.y] })}><title>点 {p.name}</title></circle>}</For>
                    {/* ドラッグ中（単位 3d）: 掴んだ図形の写しを、丸めた後の値の位置に仮に示す。見出しは指の近く。どちらも当たりにしない */}
                    <Show when={dragging()}>{d => {
                      const offset = createMemo(() => dragOffset(d().press.target, d().change));
                      const place = createMemo(() => {
                        const p = d().press;
                        return dragLabelPlace(p.viewBox, p.scale, clientToViewBox(p.viewBox, overlayEl!.getBoundingClientRect(), p.scale, d().at));
                      });
                      return <>
                        <g class="planpane-drag" transform={`translate(${offset()[0]} ${offset()[1]})`}>
                          <Show when={d().press.ghost.line}>{l => <line x1={l()[0][0]} y1={l()[0][1]} x2={l()[1][0]} y2={l()[1][1]} />}</Show>
                          <Show when={d().press.ghost.bubble}>{b => <circle cx={b().center[0]} cy={b().center[1]} r={b().radius} />}</Show>
                          <Show when={d().press.ghost.point}>{p => <circle cx={p()[0]} cy={p()[1]} r={POINT_HIT_RADIUS} />}</Show>
                          <Show when={d().press.ghost.polygon}>{p => <polygon points={p().map(v => v.join(",")).join(" ")} />}</Show>
                        </g>
                        <text class="planpane-drag-label" x={place().x} y={place().y} text-anchor={place().anchor} font-size={`${DRAG_LABEL_FONT_PX * d().press.scale}`} stroke-width={3 * d().press.scale}>{dragLabel(d().press.target, d().change)}</text>
                      </>;
                    }}</Show>
                  </svg>;
                }}</Show>
              </>}>
              {/* 立体: 形は文書から届いたもの（無ければ保存済みの図の中の形）。面をクリックして部材を選ぶ（単位 3b）。階は面が持つ。選択はこの図の文書のものだけ示す */}
              <OrbitPane identity={`${props.scope ?? ""}\u0000${doc()?.path ?? ""}`} svg={s().svg} live={liveOrbit()} stale={!!s().stale && !!liveOrbit()} onRegenerate={askRedraw3d}
                selection={props.selection && props.selection.document === (doc()?.path ?? null) ? props.selection : null}
                onSelect={props.onSelect ? (target) => props.onSelect?.(target ? { document: doc()?.path ?? null, ...target } : null) : undefined} />
            </Show>}
          </Show>
        </div>
      </Show>
      <Show when={viewerOpen() && viewerKey() ? current() : null}>{(s) => (
        <PlanViewer sceneKey={viewerKey()!} origin={viewerOrigin()} size={[s().geometry!.view_box[2], s().geometry!.view_box[3]]}
          title={`${doc()?.path ?? "図面文書"} ${s().floor}`} onClose={() => setViewerOpen(false)} />
      )}</Show>
    </section>
  );
}
